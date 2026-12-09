pub mod client;
pub mod config;
mod discovery;
pub mod files;
pub mod model;
pub mod path_guard;
pub mod server;
pub mod tls;
mod upload;

use anyhow::{Context, Result};
use config::Store;
use discovery::Discovery;
use model::*;
use serde::Serialize;
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::sync::Semaphore;
use tokio_util::sync::CancellationToken;

#[derive(Serialize)]
pub struct Snapshot {
    pub identity: Identity,
    pub shares: Vec<LocalShare>,
    pub peers: Vec<Peer>,
    pub pending: Vec<PendingPair>,
    pub devices: Vec<Device>,
    pub tasks: Vec<TransferTask>,
    pub port: Option<u16>,
    pub discovery_error: Option<String>,
}

pub struct Engine {
    pub store: Store,
    server: tokio::sync::Mutex<Option<server::ServerHandle>>,
    discovery: Mutex<Option<Discovery>>,
    discovery_error: Mutex<Option<String>>,
    tasks: Mutex<HashMap<String, TransferTask>>,
    cancellations: Mutex<HashMap<String, CancellationToken>>,
    slots: Arc<Semaphore>,
}

pub fn default_profile() -> PathBuf {
    #[cfg(target_os = "macos")]
    {
        PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
            .join("Library/Application Support/x-dota-spe/default")
    }
    #[cfg(windows)]
    {
        std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("USERPROFILE")
                    .map(|home| PathBuf::from(home).join("AppData/Roaming"))
            })
            .unwrap_or_else(|| PathBuf::from("."))
            .join("x-dota-spe/default")
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        PathBuf::from(
            std::env::var_os("APPDATA")
                .or_else(|| std::env::var_os("XDG_CONFIG_HOME"))
                .unwrap_or_else(|| ".".into()),
        )
        .join("x-dota-spe/default")
    }
}

impl Engine {
    pub fn open(profile: PathBuf, name: &str) -> Result<Arc<Self>> {
        Ok(Arc::new(Self {
            store: Store::open(profile, name)?,
            server: tokio::sync::Mutex::new(None),
            discovery: Mutex::new(None),
            discovery_error: Mutex::new(None),
            tasks: Mutex::new(HashMap::new()),
            cancellations: Mutex::new(HashMap::new()),
            slots: Arc::new(Semaphore::new(2)),
        }))
    }

    pub async fn start(&self, bind: &str) -> Result<u16> {
        let mut server = self.server.lock().await;
        if let Some(server) = &*server {
            return Ok(server.port);
        }
        let handle = server::start(self.store.clone(), bind).await?;
        let port = handle.port;
        *server = Some(handle);
        let _ = self.restart_discovery(Some(port));
        Ok(port)
    }

    pub async fn discover(&self) {
        let needs_discovery = self.discovery.lock().unwrap().is_none();
        if needs_discovery {
            let port = self.server.lock().await.as_ref().map(|s| s.port);
            let _ = self.restart_discovery(port);
        }
    }

    pub async fn refresh_discovery(&self) -> Result<()> {
        // Keep the receiving service and its port alive while renewing mDNS.
        let server = self.server.lock().await;
        let mut discovery = self.discovery.lock().unwrap();
        if let Some(service) = discovery.as_mut() {
            let result = service.refresh();
            *self.discovery_error.lock().unwrap() = result.as_ref().err().map(ToString::to_string);
            result
        } else {
            drop(discovery);
            self.restart_discovery(server.as_ref().map(|s| s.port))
        }
    }

    fn restart_discovery(&self, port: Option<u16>) -> Result<()> {
        let mut discovery = self.discovery.lock().unwrap();
        *discovery = None;
        match Discovery::start(self.store.clone(), port) {
            Ok(service) => {
                *discovery = Some(service);
                *self.discovery_error.lock().unwrap() = None;
            }
            Err(error) => {
                *self.discovery_error.lock().unwrap() = Some(error.to_string());
                return Err(error);
            }
        }
        Ok(())
    }

    pub async fn stop(&self) {
        for cancel in self.cancellations.lock().unwrap().values() {
            cancel.cancel();
        }
        self.discovery.lock().unwrap().take();
        if let Some(server) = self.server.lock().await.take() {
            server.stop().await;
        }
        // Wait for outgoing task futures to drop their partial-file guards.
        loop {
            if self.cancellations.lock().unwrap().is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    pub async fn snapshot(&self) -> Result<Snapshot> {
        let config = self.store.load()?;
        let mut devices = self
            .discovery
            .lock()
            .unwrap()
            .as_ref()
            .map(|d| d.devices())
            .unwrap_or_default();
        for device in &mut devices {
            device.trusted = config.peers.iter().any(|p| p.identity.id == device.id);
        }
        devices.sort_by(|a, b| a.name.cmp(&b.name));
        let mut tasks: Vec<_> = self.tasks.lock().unwrap().values().cloned().collect();
        tasks.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(Snapshot {
            identity: config.identity,
            shares: config.shares,
            peers: config.peers,
            pending: config
                .pending
                .into_iter()
                .filter(|p| p.expires_at > unix_time())
                .collect(),
            devices,
            tasks,
            port: self.server.lock().await.as_ref().map(|s| s.port),
            discovery_error: self.discovery_error.lock().unwrap().clone(),
        })
    }

    pub async fn pair(&self, address: &str, fingerprint: &str) -> Result<Peer> {
        client::pair(&self.store, address, fingerprint).await
    }

    pub fn unpair(&self, id: &str) -> Result<()> {
        self.store.unpair(id)?;
        let ids: Vec<_> = self
            .tasks
            .lock()
            .unwrap()
            .values()
            .filter(|t| t.request.peer_id == id)
            .map(|t| t.id.clone())
            .collect();
        for id in ids {
            self.cancel(&id);
        }
        Ok(())
    }

    pub fn peer(&self, id: &str) -> Result<Peer> {
        let config = self.store.load()?;
        let mut peer = config
            .peers
            .into_iter()
            .find(|p| p.identity.id == id)
            .context("device not paired")?;
        if let Some(device) = self
            .discovery
            .lock()
            .unwrap()
            .as_ref()
            .and_then(|d| d.devices().into_iter().find(|d| d.id == id && d.online))
        {
            if let Some(address) = device
                .addresses
                .iter()
                .find(|a| !a.starts_with('['))
                .or(device.addresses.first())
            {
                peer.address = address.clone();
            }
        }
        anyhow::ensure!(
            !peer.address.is_empty(),
            "device address unavailable; discover it or set its current IP:port"
        );
        Ok(peer)
    }

    pub fn set_address(&self, id: &str, address: &str) -> Result<()> {
        client::base_url(address)?;
        self.store.update(|c| {
            c.peers
                .iter_mut()
                .find(|p| p.identity.id == id)
                .context("device not paired")?
                .address = address.trim_start_matches("https://").into();
            Ok(())
        })
    }

    async fn reachable_peer(&self, id: &str) -> Result<Peer> {
        let mut peer = self.peer(id)?;
        let config = self.store.load()?;
        let mut addresses = vec![peer.address.clone()];
        if let Some(saved) = config.peers.iter().find(|p| p.identity.id == id) {
            if !saved.address.is_empty() {
                addresses.push(saved.address.clone());
            }
        }
        if let Some(device) = self
            .discovery
            .lock()
            .unwrap()
            .as_ref()
            .and_then(|d| d.devices().into_iter().find(|d| d.id == id && d.online))
        {
            addresses.extend(device.addresses);
        }
        let client = tls::client(&config, &peer.identity.fingerprint)?;
        let mut seen = std::collections::HashSet::new();
        for address in addresses
            .into_iter()
            .filter(|a| seen.insert(a.clone()))
            .take(16)
        {
            let Ok(base) = client::base_url(&address) else {
                continue;
            };
            let request = client
                .get(format!("{base}/v1/identity"))
                .timeout(Duration::from_secs(2))
                .send();
            if let Ok(response) = request.await {
                if response.status().is_success() {
                    peer.address = address;
                    return Ok(peer);
                }
            }
        }
        anyhow::bail!("device is unreachable or its certificate changed; check its current IP:port and local-network permissions")
    }

    pub async fn shares(&self, id: &str) -> Result<Vec<Share>> {
        let peer = self.reachable_peer(id).await?;
        client::json(
            tls::client(&self.store.load()?, &peer.identity.fingerprint)?
                .get(format!("{}/v1/shares", client::base_url(&peer.address)?))
                .send()
                .await?,
        )
        .await
    }

    pub async fn list(&self, id: &str, share: &str, path: &str) -> Result<Vec<FileEntry>> {
        let peer = self.reachable_peer(id).await?;
        client::json(
            tls::client(&self.store.load()?, &peer.identity.fingerprint)?
                .get(format!(
                    "{}/v1/shares/{share}/entries",
                    client::base_url(&peer.address)?
                ))
                .query(&[("path", path)])
                .send()
                .await?,
        )
        .await
    }

    pub fn enqueue(self: &Arc<Self>, request: TransferRequest) -> Result<String> {
        self.peer(&request.peer_id)?;
        anyhow::ensure!(
            request.direction == "upload" || request.direction == "download",
            "invalid direction"
        );
        path_guard::components(&request.remote_path).map_err(anyhow::Error::msg)?;
        let id = uuid::Uuid::new_v4().to_string();
        let cancel = CancellationToken::new();
        self.cancellations
            .lock()
            .unwrap()
            .insert(id.clone(), cancel.clone());
        self.tasks.lock().unwrap().insert(
            id.clone(),
            TransferTask {
                id: id.clone(),
                request: request.clone(),
                state: "queued".into(),
                transferred: 0,
                total: 0,
                bytes_per_second: 0,
                error: None,
            },
        );
        let engine = self.clone();
        let task_id = id.clone();
        tokio::spawn(async move {
            let run = async {
                let _permit = engine.slots.clone().acquire_owned().await?;
                let peer = engine.reachable_peer(&request.peer_id).await?;
                let started = Instant::now();
                let observer = engine.clone();
                let progress_id = task_id.clone();
                let progress: client::Progress = Arc::new(move |done, total, state| {
                    if let Some(task) = observer.tasks.lock().unwrap().get_mut(&progress_id) {
                        task.transferred = done;
                        task.total = total;
                        task.state = state.into();
                        task.bytes_per_second =
                            (done as f64 / started.elapsed().as_secs_f64().max(0.001)) as u64;
                    }
                });
                let transfer =
                    client::transfer(engine.store.clone(), peer, request.clone(), progress);
                tokio::pin!(transfer);
                let mut tick = tokio::time::interval(Duration::from_millis(250));
                loop {
                    tokio::select! {
                        result = &mut transfer => return result,
                        _ = tick.tick() => anyhow::ensure!(engine.store.trusted(&request.peer_id), "trust was revoked"),
                    }
                }
            };
            let (state, error) = tokio::select! {
                biased;
                _ = cancel.cancelled() => ("cancelled", None),
                result = run => match result {
                    Ok(()) => ("completed", None),
                    Err(error) => ("failed", Some(format!("{error:#}"))),
                }
            };
            if let Some(task) = engine.tasks.lock().unwrap().get_mut(&task_id) {
                task.state = state.into();
                task.error = error;
            }
            engine.cancellations.lock().unwrap().remove(&task_id);
        });
        Ok(id)
    }

    pub fn cancel(&self, id: &str) {
        if let Some(token) = self.cancellations.lock().unwrap().get(id) {
            token.cancel();
        }
    }

    pub fn retry(self: &Arc<Self>, id: &str) -> Result<String> {
        let task = self
            .tasks
            .lock()
            .unwrap()
            .get(id)
            .context("unknown task")?
            .clone();
        anyhow::ensure!(
            task.state == "failed" || task.state == "cancelled",
            "only failed or cancelled tasks can be retried"
        );
        self.enqueue(task.request)
    }
}
