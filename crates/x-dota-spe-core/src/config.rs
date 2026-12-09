use crate::model::*;
use anyhow::{bail, Context, Result};
use fs2::FileExt;
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File, OpenOptions},
    path::{Path, PathBuf},
};
use uuid::Uuid;

#[derive(Clone, Serialize, Deserialize)]
pub struct Config {
    pub identity: Identity,
    pub certificate_hex: String,
    pub private_key_hex: String,
    pub shares: Vec<LocalShare>,
    pub peers: Vec<Peer>,
    pub pending: Vec<PendingPair>,
}

#[derive(Clone, Debug)]
pub struct Store {
    pub directory: PathBuf,
}

impl Store {
    pub fn open(directory: impl AsRef<Path>, name: &str) -> Result<Self> {
        let directory = directory.as_ref().to_path_buf();
        fs::create_dir_all(&directory)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&directory, fs::Permissions::from_mode(0o700))?;
        }
        let store = Self { directory };
        let _guard = store.lock("config.lock")?;
        if !store.directory.join("config.json").exists() {
            let rcgen::CertifiedKey { cert, key_pair } =
                rcgen::generate_simple_self_signed(vec!["x-dota-spe.local".into()])?;
            let der = cert.der();
            let fingerprint = crate::tls::fingerprint(der);
            store.save(&Config {
                identity: Identity {
                    id: fingerprint.clone(),
                    name: name.to_owned(),
                    platform: std::env::consts::OS.into(),
                    fingerprint,
                    protocol_version: PROTOCOL_VERSION,
                },
                certificate_hex: hex::encode(der),
                private_key_hex: hex::encode(key_pair.serialize_der()),
                shares: vec![],
                peers: vec![],
                pending: vec![],
            })?;
        }
        Ok(store)
    }

    fn lock(&self, name: &str) -> Result<File> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.directory.join(name))?;
        file.lock_exclusive()?;
        Ok(file)
    }

    pub fn service_lock(&self) -> Result<File> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.directory.join("service.lock"))?;
        file.try_lock_exclusive()
            .context("this profile already has a running App or CLI service")?;
        Ok(file)
    }

    pub fn load(&self) -> Result<Config> {
        let _guard = self.lock("config.lock")?;
        self.read()
    }

    fn read(&self) -> Result<Config> {
        Ok(serde_json::from_slice(&fs::read(
            self.directory.join("config.json"),
        )?)?)
    }

    fn save(&self, config: &Config) -> Result<()> {
        use std::io::Write;
        let temp = self
            .directory
            .join(format!("config-{}.tmp", Uuid::new_v4()));
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&temp)?;
        let result = (|| -> Result<()> {
            file.write_all(&serde_json::to_vec_pretty(config)?)?;
            file.sync_all()?;
            // Release the Windows file handle before replacing the config.
            drop(file);
            fs::rename(&temp, self.directory.join("config.json"))?;
            Ok(())
        })();
        if result.is_err() {
            let _ = fs::remove_file(temp);
        }
        result
    }

    pub fn update<T>(&self, operation: impl FnOnce(&mut Config) -> Result<T>) -> Result<T> {
        let _guard = self.lock("config.lock")?;
        let mut config = self.read()?;
        let result = operation(&mut config)?;
        self.save(&config)?;
        Ok(result)
    }

    pub fn add_share(&self, path: &str, name: &str, writable: bool) -> Result<LocalShare> {
        let path = fs::canonicalize(path)?;
        if !path.is_dir() {
            bail!("share must be a directory");
        }
        let share = LocalShare {
            share: Share {
                id: Uuid::new_v4().to_string(),
                name: name.into(),
                writable,
            },
            path: path.to_str().context("share path must be UTF-8")?.into(),
        };
        self.update(|c| {
            c.shares.push(share.clone());
            Ok(share)
        })
    }

    pub fn remove_share(&self, id: &str) -> Result<()> {
        self.update(|c| {
            c.shares.retain(|s| s.share.id != id);
            Ok(())
        })
    }

    pub fn set_share_writable(&self, id: &str, writable: bool) -> Result<()> {
        self.update(|c| {
            c.shares
                .iter_mut()
                .find(|s| s.share.id == id)
                .context("unknown share")?
                .share
                .writable = writable;
            Ok(())
        })
    }

    pub fn trust(&self, peer: Peer) -> Result<()> {
        self.update(|c| {
            c.peers.retain(|p| p.identity.id != peer.identity.id);
            c.peers.push(peer);
            Ok(())
        })
    }

    pub fn unpair(&self, id: &str) -> Result<()> {
        self.update(|c| {
            c.peers.retain(|p| p.identity.id != id);
            c.pending.retain(|p| p.identity.id != id);
            Ok(())
        })
    }

    pub fn approve(&self, id: &str, fingerprint: &str) -> Result<()> {
        self.update(|c| {
            let request = c
                .pending
                .iter()
                .find(|p| p.id == id && p.expires_at > unix_time())
                .context("pair request missing or expired")?
                .clone();
            if request.identity.fingerprint != fingerprint.to_lowercase() {
                bail!("fingerprint does not match the requesting device");
            }
            c.peers.retain(|p| p.identity.id != request.identity.id);
            c.peers.push(Peer {
                identity: request.identity,
                address: String::new(),
                certificate_hex: request.certificate_hex,
            });
            c.pending.retain(|p| p.id != id);
            Ok(())
        })
    }

    pub fn reject(&self, id: &str) -> Result<()> {
        self.update(|c| {
            c.pending.retain(|p| p.id != id);
            Ok(())
        })
    }

    pub fn trusted(&self, fingerprint: &str) -> bool {
        self.load()
            .map(|c| {
                c.peers
                    .iter()
                    .any(|p| p.identity.fingerprint == fingerprint)
            })
            .unwrap_or(false)
    }
}
