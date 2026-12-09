use crate::{config::Store, model::*};
use anyhow::Result;
use mdns_sd::{IfKind, ServiceDaemon, ServiceEvent, ServiceInfo};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

pub struct Discovery {
    daemon: ServiceDaemon,
    registration: Option<String>,
    store: Store,
    browse: Browse,
}

struct Browse {
    devices: Arc<Mutex<DiscoveredDevices>>,
    task: tokio::task::JoinHandle<()>,
}

#[derive(Default)]
struct DiscoveredDevices {
    instances: HashMap<String, Device>,
    devices: HashMap<String, Device>,
}

impl DiscoveredDevices {
    fn resolved(&mut self, name: String, device: Device) {
        let id = device.id.clone();
        self.devices.insert(id.clone(), device.clone());
        if let Some(previous) = self.instances.insert(name, device) {
            if previous.id != id {
                self.update_addresses(&previous.id);
            }
        }
        self.update_addresses(&id);
    }

    fn removed(&mut self, name: &str) {
        if let Some(device) = self.instances.remove(name) {
            self.update_addresses(&device.id);
        }
    }

    fn update_addresses(&mut self, id: &str) {
        let Some(device) = self.devices.get_mut(id) else {
            return;
        };
        let active: Vec<_> = self
            .instances
            .values()
            .filter(|entry| entry.id == id)
            .collect();
        device.online = !active.is_empty();
        if device.online {
            device.addresses = active
                .into_iter()
                .flat_map(|entry| entry.addresses.clone())
                .collect();
            device.addresses.sort();
            device.addresses.dedup();
        }
    }
}

impl Discovery {
    pub fn start(store: Store, port: Option<u16>) -> Result<Self> {
        let daemon = ServiceDaemon::new()?;
        // Newer mdns-sd releases enable loopback by default. Never advertise
        // loopback addresses as endpoints for other computers on the LAN.
        daemon.disable_interface(IfKind::LoopbackV4)?;
        daemon.disable_interface(IfKind::LoopbackV6)?;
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
        let browse = Self::browse(&daemon, store.clone())?;
        Ok(Self {
            daemon,
            registration,
            store,
            browse,
        })
    }

    // Renew the query and clear its cache without withdrawing our own service
    // or overlapping old/new daemons on the same multicast socket.
    pub fn refresh(&mut self) -> Result<()> {
        self.daemon.stop_browse(SERVICE_TYPE)?;
        self.browse = Self::browse(&self.daemon, self.store.clone())?;
        Ok(())
    }

    fn browse(daemon: &ServiceDaemon, store: Store) -> Result<Browse> {
        let local = store.load()?.identity;
        let events = daemon.browse(SERVICE_TYPE)?;
        let devices = Arc::new(Mutex::new(DiscoveredDevices::default()));
        let items = devices.clone();
        let task = tokio::spawn(async move {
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
                        items.lock().unwrap().resolved(
                            info.get_fullname().into(),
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
                        // An old name can disappear after a conflict rename while
                        // another live instance still advertises this identity.
                        items.lock().unwrap().removed(&name);
                    }
                    _ => {}
                }
            }
        });
        Ok(Browse { devices, task })
    }

    pub fn devices(&self) -> Vec<Device> {
        self.browse
            .devices
            .lock()
            .unwrap()
            .devices
            .values()
            .cloned()
            .collect()
    }
}

#[cfg(test)]
mod tests;

impl Drop for Browse {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Drop for Discovery {
    fn drop(&mut self) {
        if let Some(name) = &self.registration {
            let _ = self.daemon.unregister(name);
        }
        let _ = self.daemon.shutdown();
    }
}
