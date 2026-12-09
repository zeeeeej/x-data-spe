use crate::{config::Store, model::*};
use anyhow::Result;
use mdns_sd::{ServiceDaemon, ServiceEvent, ServiceInfo};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

pub struct Discovery {
    daemon: ServiceDaemon,
    registration: Option<String>,
    devices: Arc<Mutex<HashMap<String, Device>>>,
    task: tokio::task::JoinHandle<()>,
}

impl Discovery {
    pub fn start(store: Store, port: Option<u16>) -> Result<Self> {
        let daemon = ServiceDaemon::new()?;
        let local = store.load()?.identity;
        let mut registration = None;
        if let Some(port) = port {
            let properties = [
                ("id", local.id.as_str()),
                ("name", local.name.as_str()),
                ("platform", local.platform.as_str()),
                ("version", "1"),
            ];
            let host = format!("x-dota-spe-{}.local.", &local.id[..12]);
            let info = ServiceInfo::new(
                SERVICE_TYPE,
                &format!("x-dota-spe-{}", &local.id[..12]),
                &host,
                "",
                port,
                &properties[..],
            )?
            .enable_addr_auto();
            registration = Some(info.get_fullname().to_string());
            daemon.register(info)?;
        }
        let events = daemon.browse(SERVICE_TYPE)?;
        let devices = Arc::new(Mutex::new(HashMap::new()));
        let items = devices.clone();
        let task = tokio::spawn(async move {
            let mut names: HashMap<String, String> = HashMap::new();
            while let Ok(event) = events.recv_async().await {
                match event {
                    ServiceEvent::ServiceResolved(info) => {
                        let Some(id) = info.get_property_val_str("id") else {
                            continue;
                        };
                        if id == local.id || id.len() != 64 || hex::decode(id).is_err() {
                            continue;
                        }
                        // The first release listens on IPv4 by default. Do not
                        // offer link-local IPv6 endpoints without scope handling.
                        let mut addresses: Vec<_> = info
                            .get_addresses_v4()
                            .iter()
                            .map(|ip| format!("{ip}:{}", info.get_port()))
                            .collect();
                        addresses.sort();
                        names.insert(info.get_fullname().into(), id.into());
                        items.lock().unwrap().insert(
                            id.into(),
                            Device {
                                id: id.into(),
                                name: info
                                    .get_property_val_str("name")
                                    .unwrap_or("X-Dota device")
                                    .into(),
                                platform: info
                                    .get_property_val_str("platform")
                                    .unwrap_or("unknown")
                                    .into(),
                                fingerprint: id.into(),
                                addresses,
                                trusted: store.trusted(id),
                                online: true,
                                protocol_version: info
                                    .get_property_val_str("version")
                                    .and_then(|v| v.parse().ok())
                                    .unwrap_or(0),
                            },
                        );
                    }
                    ServiceEvent::ServiceRemoved(_, name) => {
                        if let Some(id) = names.remove(&name) {
                            if let Some(device) = items.lock().unwrap().get_mut(&id) {
                                device.online = false;
                            }
                        }
                    }
                    _ => {}
                }
            }
        });
        Ok(Self {
            daemon,
            registration,
            devices,
            task,
        })
    }

    pub fn devices(&self) -> Vec<Device> {
        self.devices.lock().unwrap().values().cloned().collect()
    }
}

impl Drop for Discovery {
    fn drop(&mut self) {
        self.task.abort();
        if let Some(name) = &self.registration {
            let _ = self.daemon.unregister(name);
        }
        let _ = self.daemon.shutdown();
    }
}
