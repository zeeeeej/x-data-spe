use serde::{Deserialize, Serialize};

pub const SERVICE_TYPE: &str = "_x-dota-spe._tcp.local.";
pub const PROTOCOL_VERSION: u32 = 1;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub platform: String,
    pub addresses: Vec<String>,
    pub fingerprint: String,
    pub trusted: bool,
    pub online: bool,
    pub protocol_version: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Identity {
    pub id: String,
    pub name: String,
    pub platform: String,
    pub fingerprint: String,
    pub protocol_version: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Share {
    pub id: String,
    pub name: String,
    pub writable: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LocalShare {
    #[serde(flatten)]
    pub share: Share,
    pub path: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FileEntry {
    pub name: String,
    pub path: String,
    pub is_directory: bool,
    pub size: u64,
    pub modified_seconds: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Peer {
    pub identity: Identity,
    pub address: String,
    pub certificate_hex: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PairRequest {
    pub identity: Identity,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PendingPair {
    pub id: String,
    pub identity: Identity,
    pub certificate_hex: String,
    pub expires_at: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PairStatus {
    pub id: String,
    pub status: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TransferRequest {
    pub peer_id: String,
    pub share_id: String,
    pub remote_path: String,
    pub local_path: String,
    pub direction: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TransferTask {
    pub id: String,
    pub request: TransferRequest,
    pub state: String,
    pub transferred: u64,
    pub total: u64,
    pub bytes_per_second: u64,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Receipt {
    pub size: u64,
    pub sha256: String,
}

pub fn unix_time() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
