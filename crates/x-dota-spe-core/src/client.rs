use crate::{config::Store, files, model::*, tls};
use anyhow::{bail, Context, Result};
use futures_util::StreamExt;
use sha2::{Digest, Sha256};
use std::{path::Path, sync::Arc, time::Duration};
use tokio::io::AsyncWriteExt;
use tokio_util::io::ReaderStream;

pub fn base_url(address: &str) -> Result<String> {
    let address = address.strip_prefix("https://").unwrap_or(address);
    let url = reqwest::Url::parse(&format!("https://{address}"))?;
    anyhow::ensure!(
        url.host_str().is_some()
            && url.port().is_some()
            && url.username().is_empty()
            && url.password().is_none()
            && url.path() == "/"
            && url.query().is_none()
            && url.fragment().is_none(),
        "use a host or IP address with a port, for example 192.168.1.2:52680"
    );
    Ok(url.as_str().trim_end_matches('/').into())
}

pub async fn checked(response: reqwest::Response) -> Result<reqwest::Response> {
    if !response.status().is_success() {
        let status = response.status();
        // Bound error reads so a peer cannot force an unbounded allocation.
        let mut bytes = Vec::new();
        let mut chunks = response.bytes_stream();
        while let Some(chunk) = chunks.next().await {
            let chunk = chunk?;
            bytes.extend_from_slice(
                &chunk[..chunk.len().min(4096usize.saturating_sub(bytes.len()))],
            );
            if bytes.len() >= 4096 {
                break;
            }
        }
        bail!(
            "peer returned {status}: {}",
            String::from_utf8_lossy(&bytes)
        );
    }
    Ok(response)
}

pub async fn json<T: serde::de::DeserializeOwned>(response: reqwest::Response) -> Result<T> {
    let mut chunks = checked(response).await?.bytes_stream();
    let mut bytes = Vec::new();
    while let Some(chunk) = chunks.next().await {
        let chunk = chunk?;
        anyhow::ensure!(
            bytes.len() + chunk.len() <= 8 * 1024 * 1024,
            "peer metadata exceeds 8 MiB limit"
        );
        bytes.extend_from_slice(&chunk);
    }
    Ok(serde_json::from_slice(&bytes)?)
}

/// Inspection is not trust. Callers must compare this fingerprint out-of-band
/// before pairing; all subsequent requests use the exact certificate pin.
pub async fn inspect(store: &Store, address: &str) -> Result<Peer> {
    let config = store.load()?;
    let client = reqwest::Client::builder()
        .use_preconfigured_tls(tls::client_config(&config, None)?)
        .tls_info(true)
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(10))
        .http1_only()
        .build()?;
    let response = checked(
        client
            .get(format!("{}/v1/identity", base_url(address)?))
            .send()
            .await?,
    )
    .await?;
    let certificate = response
        .extensions()
        .get::<reqwest::tls::TlsInfo>()
        .and_then(|info| info.peer_certificate())
        .context("peer did not present a TLS certificate")?
        .to_vec();
    let identity: Identity = json(response).await?;
    let fingerprint = tls::fingerprint(&certificate);
    anyhow::ensure!(
        identity.id == fingerprint && identity.fingerprint == fingerprint,
        "peer identity does not match its certificate"
    );
    anyhow::ensure!(
        identity.protocol_version == PROTOCOL_VERSION,
        "incompatible protocol version"
    );
    Ok(Peer {
        identity,
        address: address.trim_start_matches("https://").into(),
        certificate_hex: hex::encode(certificate),
    })
}

pub async fn pair(store: &Store, address: &str, expected: &str) -> Result<Peer> {
    anyhow::ensure!(
        expected.len() == 64 && hex::decode(expected).is_ok(),
        "confirm the complete 64-character SHA-256 fingerprint"
    );
    let peer = inspect(store, address).await?;
    anyhow::ensure!(
        peer.identity.fingerprint == expected.to_lowercase(),
        "fingerprint mismatch; pairing stopped"
    );
    let config = store.load()?;
    anyhow::ensure!(
        config.identity.id != peer.identity.id,
        "cannot pair a device with itself"
    );
    let client = tls::client(&config, &peer.identity.fingerprint)?;
    let base = base_url(address)?;
    let mut status: PairStatus = json(
        client
            .post(format!("{base}/v1/pair"))
            .json(&PairRequest {
                identity: config.identity,
            })
            .send()
            .await?,
    )
    .await?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(125);
    while status.status == "pending" && tokio::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(500)).await;
        status = json(
            client
                .get(format!("{base}/v1/pair/{}", status.id))
                .send()
                .await?,
        )
        .await?;
    }
    anyhow::ensure!(
        status.status == "approved",
        "pairing was rejected or expired"
    );
    store.trust(peer.clone())?;
    Ok(peer)
}

pub type Progress = Arc<dyn Fn(u64, u64, &str) + Send + Sync>;

pub async fn transfer(
    store: Store,
    peer: Peer,
    request: TransferRequest,
    progress: Progress,
) -> Result<()> {
    let config = store.load()?;
    let client = tls::client(&config, &peer.identity.fingerprint)?;
    let url = format!(
        "{}/v1/shares/{}/file",
        base_url(&peer.address)?,
        request.share_id
    );
    crate::path_guard::components(&request.remote_path).map_err(anyhow::Error::msg)?;
    if request.direction == "upload" {
        let source = request.local_path.clone();
        progress(0, 0, "hashing");
        let (file, size, digest) = tokio::task::spawn_blocking(move || -> Result<_> {
            let path = Path::new(&source);
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .context("invalid source file name")?;
            let parent = std::fs::canonicalize(
                path.parent()
                    .filter(|p| !p.as_os_str().is_empty())
                    .unwrap_or(Path::new(".")),
            )?;
            let mut file = files::open_file(&parent, name)?;
            let (size, digest) = files::digest(&mut file)?;
            Ok((file, size, digest))
        })
        .await??;
        let mut reader = ReaderStream::with_capacity(tokio::fs::File::from_std(file), 128 * 1024);
        progress(0, size, "transferring");
        let on_progress = progress.clone();
        let stream = async_stream::try_stream! {
            let mut sent = 0u64;
            while let Some(chunk) = reader.next().await {
                let chunk = chunk?;
                sent += chunk.len() as u64;
                on_progress(sent, size, "transferring");
                yield chunk;
            }
        };
        fn upload_body(
            stream: impl futures_util::Stream<Item = std::io::Result<axum::body::Bytes>>
                + Send
                + 'static,
        ) -> reqwest::Body {
            reqwest::Body::wrap_stream(stream)
        }
        let response = client
            .put(url)
            .query(&[("path", request.remote_path)])
            .header("content-length", size)
            .header("x-dota-sha256", &digest)
            .body(upload_body(stream))
            .send()
            .await?;
        let receipt: Receipt = json(response).await?;
        anyhow::ensure!(
            receipt.size == size && receipt.sha256 == digest,
            "peer returned an invalid integrity receipt"
        );
        progress(size, size, "completed");
    } else if request.direction == "download" {
        let response = checked(
            client
                .get(url)
                .query(&[("path", request.remote_path)])
                .send()
                .await?,
        )
        .await?;
        let size = response
            .content_length()
            .context("peer omitted file size")?;
        let expected = response
            .headers()
            .get("x-dota-sha256")
            .and_then(|v| v.to_str().ok())
            .context("peer omitted SHA-256")?
            .to_lowercase();
        anyhow::ensure!(
            expected.len() == 64 && hex::decode(&expected).is_ok(),
            "invalid peer checksum"
        );
        let destination = Path::new(&request.local_path);
        let name = destination
            .file_name()
            .and_then(|n| n.to_str())
            .context("invalid destination name")?;
        let parent = std::fs::canonicalize(
            destination
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or(Path::new(".")),
        )?;
        let mut incoming = files::Incoming::create(&parent, name)?;
        let mut file =
            tokio::fs::File::from_std(incoming.file.take().context("missing temporary file")?);
        let mut stream = response.bytes_stream();
        let mut hash = Sha256::new();
        let mut received = 0u64;
        progress(0, size, "transferring");
        while let Some(chunk) = stream.next().await {
            let chunk = chunk?;
            received = received
                .checked_add(chunk.len() as u64)
                .context("size overflow")?;
            anyhow::ensure!(received <= size, "peer sent more data than advertised");
            file.write_all(&chunk)
                .await
                .context("cannot write destination (check disk space)")?;
            hash.update(&chunk);
            progress(received, size, "transferring");
        }
        anyhow::ensure!(
            received == size && hex::encode(hash.finalize()) == expected,
            "download integrity check failed"
        );
        file.flush().await?;
        file.sync_all().await?;
        drop(file);
        anyhow::ensure!(
            store.trusted(&peer.identity.fingerprint),
            "trust was revoked"
        );
        incoming.commit()?;
        progress(size, size, "completed");
    } else {
        bail!("direction must be upload or download");
    }
    Ok(())
}
