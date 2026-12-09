use std::sync::Arc;
use x_dota_spe_core::{client, default_profile, Engine};

uniffi::setup_scaffolding!();

#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum SpeError {
    #[error("{detail}")]
    Operation { detail: String },
}

fn error(e: impl std::fmt::Display) -> SpeError {
    SpeError::Operation {
        detail: e.to_string(),
    }
}
type Result<T> = std::result::Result<T, SpeError>;

#[derive(uniffi::Object)]
pub struct SpeEngine {
    engine: Arc<Engine>,
    runtime: tokio::runtime::Runtime,
}

#[uniffi::export]
impl SpeEngine {
    #[uniffi::constructor]
    pub fn new(profile: String, name: String) -> Result<Arc<Self>> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .map_err(error)?;
        let path = if profile.is_empty() {
            default_profile()
        } else {
            profile.into()
        };
        let engine = Engine::open(path, &name).map_err(error)?;
        Ok(Arc::new(Self { engine, runtime }))
    }

    pub fn start(&self, bind: String) -> Result<u16> {
        self.runtime
            .block_on(self.engine.start(&bind))
            .map_err(error)
    }

    pub fn stop(&self) {
        self.runtime.block_on(self.engine.stop());
    }

    pub fn refresh_discovery(&self) -> Result<()> {
        self.runtime
            .block_on(self.engine.refresh_discovery())
            .map_err(error)
    }

    pub fn snapshot(&self) -> Result<String> {
        let snapshot = self
            .runtime
            .block_on(self.engine.snapshot())
            .map_err(error)?;
        serde_json::to_string(&snapshot).map_err(error)
    }

    pub fn inspect(&self, address: String) -> Result<String> {
        let peer = self
            .runtime
            .block_on(client::inspect(&self.engine.store, &address))
            .map_err(error)?;
        serde_json::to_string(&peer.identity).map_err(error)
    }

    pub fn pair(&self, address: String, fingerprint: String) -> Result<()> {
        self.runtime
            .block_on(self.engine.pair(&address, &fingerprint))
            .map_err(error)?;
        Ok(())
    }

    pub fn approve(&self, request: String, fingerprint: String) -> Result<()> {
        self.engine
            .store
            .approve(&request, &fingerprint)
            .map_err(error)
    }
    pub fn reject(&self, request: String) -> Result<()> {
        self.engine.store.reject(&request).map_err(error)
    }
    pub fn unpair(&self, peer: String) -> Result<()> {
        self.engine.unpair(&peer).map_err(error)
    }
    pub fn set_address(&self, peer: String, address: String) -> Result<()> {
        self.engine.set_address(&peer, &address).map_err(error)
    }

    pub fn add_share(&self, path: String, name: String, writable: bool) -> Result<()> {
        self.engine
            .store
            .add_share(&path, &name, writable)
            .map_err(error)?;
        Ok(())
    }
    pub fn remove_share(&self, id: String) -> Result<()> {
        self.engine.store.remove_share(&id).map_err(error)
    }
    pub fn set_share_writable(&self, id: String, writable: bool) -> Result<()> {
        self.engine
            .store
            .set_share_writable(&id, writable)
            .map_err(error)
    }

    pub fn shares(&self, peer: String) -> Result<String> {
        let shares = self
            .runtime
            .block_on(self.engine.shares(&peer))
            .map_err(error)?;
        serde_json::to_string(&shares).map_err(error)
    }
    pub fn list_files(&self, peer: String, share: String, path: String) -> Result<String> {
        let files = self
            .runtime
            .block_on(self.engine.list(&peer, &share, &path))
            .map_err(error)?;
        serde_json::to_string(&files).map_err(error)
    }
    pub fn enqueue(&self, request_json: String) -> Result<String> {
        let request = serde_json::from_str(&request_json).map_err(error)?;
        let _guard = self.runtime.enter();
        self.engine.enqueue(request).map_err(error)
    }
    pub fn cancel(&self, task: String) {
        self.engine.cancel(&task);
    }
    pub fn retry(&self, task: String) -> Result<String> {
        let _guard = self.runtime.enter();
        self.engine.retry(&task).map_err(error)
    }
}

impl Drop for SpeEngine {
    fn drop(&mut self) {
        self.runtime.block_on(self.engine.stop());
    }
}
