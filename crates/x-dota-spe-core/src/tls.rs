use crate::config::Config;
use anyhow::Result;
use rustls::{
    client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
    crypto::{verify_tls12_signature, verify_tls13_signature, CryptoProvider},
    pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName, UnixTime},
    server::danger::{ClientCertVerified, ClientCertVerifier},
    DigitallySignedStruct, DistinguishedName, Error, SignatureScheme,
};
use sha2::{Digest, Sha256};
use std::sync::Arc;

pub fn fingerprint(certificate: &[u8]) -> String {
    hex::encode(Sha256::digest(certificate))
}

// This release deliberately uses ring for its compact native dependency set.
// Rustls 0.23.48 deprecates this constructor because it has no post-quantum
// algorithms; the TLS 1.3 suites and signature verification remain supported.
#[allow(deprecated)]
fn crypto_provider() -> Arc<CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

pub fn certificate(config: &Config) -> Result<CertificateDer<'static>> {
    Ok(CertificateDer::from(hex::decode(&config.certificate_hex)?))
}

fn key(config: &Config) -> Result<PrivateKeyDer<'static>> {
    Ok(PrivatePkcs8KeyDer::from(hex::decode(&config.private_key_hex)?).into())
}

#[derive(Debug)]
struct Verifier {
    expected: Option<String>,
    provider: Arc<CryptoProvider>,
    hints: Vec<DistinguishedName>,
}

impl ServerCertVerifier for Verifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        if self
            .expected
            .as_ref()
            .is_some_and(|e| e != &fingerprint(end_entity))
        {
            return Err(Error::General(
                "x-dota-spe: peer certificate fingerprint changed".into(),
            ));
        }
        // No public CA is involved. Trust is the locally confirmed certificate pin.
        // None is used ONLY by identity inspection, never by a file request.
        Ok(ServerCertVerified::assertion())
    }
    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        verify_tls12_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }
    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        verify_tls13_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}

impl ClientCertVerifier for Verifier {
    fn root_hint_subjects(&self) -> &[DistinguishedName] {
        &self.hints
    }
    fn verify_client_cert(
        &self,
        _: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: UnixTime,
    ) -> Result<ClientCertVerified, Error> {
        // Require proof of possession in the TLS handshake; authorize the fingerprint
        // separately for EVERY HTTP request. Unknown certificates can only pair.
        Ok(ClientCertVerified::assertion())
    }
    fn verify_tls12_signature(
        &self,
        m: &[u8],
        c: &CertificateDer<'_>,
        s: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        ServerCertVerifier::verify_tls12_signature(self, m, c, s)
    }
    fn verify_tls13_signature(
        &self,
        m: &[u8],
        c: &CertificateDer<'_>,
        s: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        ServerCertVerifier::verify_tls13_signature(self, m, c, s)
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        ServerCertVerifier::supported_verify_schemes(self)
    }
}

pub fn server_config(config: &Config) -> Result<rustls::ServerConfig> {
    let provider = crypto_provider();
    let verifier = Verifier {
        expected: None,
        provider: provider.clone(),
        hints: vec![],
    };
    let mut tls = rustls::ServerConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])?
        .with_client_cert_verifier(Arc::new(verifier))
        .with_single_cert(vec![certificate(config)?], key(config)?)?;
    tls.alpn_protocols = vec![b"http/1.1".to_vec()];
    Ok(tls)
}

pub fn client_config(config: &Config, expected: Option<&str>) -> Result<rustls::ClientConfig> {
    let provider = crypto_provider();
    let verifier = Verifier {
        expected: expected.map(str::to_lowercase),
        provider: provider.clone(),
        hints: vec![],
    };
    let tls = rustls::ClientConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(verifier))
        .with_client_auth_cert(vec![certificate(config)?], key(config)?)?;
    Ok(tls)
}

fn client_builder(config: &Config, expected: &str) -> Result<reqwest::ClientBuilder> {
    Ok(reqwest::Client::builder()
        .use_preconfigured_tls(client_config(config, Some(expected))?)
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(std::time::Duration::from_secs(10))
        .http1_only())
}

pub fn client(config: &Config, expected: &str) -> Result<reqwest::Client> {
    Ok(client_builder(config, expected)?
        // Download headers include a digest computed before streaming. Allow time
        // for large files on slower disks; explicit cancellation remains immediate.
        .read_timeout(std::time::Duration::from_secs(300))
        .build()?)
}

pub(crate) fn upload_client(config: &Config, expected: &str) -> Result<reqwest::Client> {
    // A read timeout also limits the wait for the first response, including all
    // time spent uploading. Uploads instead use progress/receipt deadlines.
    Ok(client_builder(config, expected)?.build()?)
}
