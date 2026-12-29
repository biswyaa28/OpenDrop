//! Local persistence: permanent Ed25519 identity, settings and paired peers.
//!
//! Everything lives directly in Tauri's `app_data_dir`:
//!
//! * `secret.key`      – 32 raw Ed25519 secret bytes, mode 0600 on Unix
//! * `settings.json`   – [`AppSettings`]
//! * `paired_peers.json` – trusted [`PeerDevice`] records
//! * `transfer_history.json` – the latest [`HISTORY_LIMIT`] [`TransferRecord`]s
//!
//! All in-memory state is guarded by a `tokio::sync::RwLock`, and every write
//! goes through a temp file + rename so a crash cannot leave truncated JSON.

use std::{
    io::Write,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail};
use iroh::SecretKey;
use tokio::sync::RwLock;

use crate::models::{
    AppSettings, ManualEndpoint, PeerDevice, TransferRecord, default_device_name, now_millis,
};

const SETTINGS_FILE: &str = "settings.json";
const PEERS_FILE: &str = "paired_peers.json";
const HISTORY_FILE: &str = "transfer_history.json";
const MANUAL_FILE: &str = "manual_endpoints.json";
const SECRET_FILE: &str = "secret.key";

/// Only the latest transfers are kept so the history file stays small even
/// after months of daily use.
pub const HISTORY_LIMIT: usize = 50;

pub struct Storage {
    data_dir: PathBuf,
    settings: RwLock<AppSettings>,
    paired_peers: RwLock<Vec<PeerDevice>>,
    transfer_history: RwLock<Vec<TransferRecord>>,
    manual_endpoints: RwLock<Vec<ManualEndpoint>>,
}

impl Storage {
    pub async fn load(data_dir: PathBuf) -> Result<Self> {
        tokio::fs::create_dir_all(&data_dir)
            .await
            .with_context(|| format!("creating app data dir {}", data_dir.display()))?;

        let settings_path = data_dir.join(SETTINGS_FILE);
        let settings = match read_json::<AppSettings>(&settings_path).await {
            Ok(Some(mut settings)) => {
                // Migrate only the old hostname default, never a custom nickname.
                if cfg!(any(target_os = "macos", target_os = "android"))
                    && settings.device_name == tauri_plugin_os::hostname().trim()
                {
                    settings.device_name = default_device_name();
                }
                settings
            }
            Ok(None) => {
                let settings = AppSettings::default();
                write_json(&settings_path, &settings).await?;
                settings
            }
            Err(err) => {
                eprintln!(
                    "opendrop: ignoring unreadable {}: {err:#}",
                    settings_path.display()
                );
                quarantine(&settings_path).await;
                let settings = AppSettings::default();
                write_json(&settings_path, &settings).await?;
                settings
            }
        };

        let peers_path = data_dir.join(PEERS_FILE);
        let paired_peers = match read_json::<Vec<PeerDevice>>(&peers_path).await {
            // Trust is per record: `upsert_peer_metadata` also writes peers
            // that were merely seen, and those must never become trusted just
            // because the app restarted.
            Ok(Some(peers)) => peers
                .into_iter()
                .map(|mut peer| {
                    peer.is_nearby_lan = false;
                    peer.is_online = false;
                    peer
                })
                .collect(),
            Ok(None) => Vec::new(),
            Err(err) => {
                eprintln!(
                    "opendrop: ignoring unreadable {}: {err:#}",
                    peers_path.display()
                );
                quarantine(&peers_path).await;
                Vec::new()
            }
        };

        let history_path = data_dir.join(HISTORY_FILE);
        let transfer_history = match read_json::<Vec<TransferRecord>>(&history_path).await {
            Ok(Some(mut history)) => {
                history.sort_by_key(|record| record.timestamp);
                trim_history(&mut history);
                history
            }
            Ok(None) => Vec::new(),
            Err(err) => {
                eprintln!(
                    "opendrop: ignoring unreadable {}: {err:#}",
                    history_path.display()
                );
                quarantine(&history_path).await;
                Vec::new()
            }
        };

        let manual_path = data_dir.join(MANUAL_FILE);
        let manual_endpoints = match read_json::<Vec<ManualEndpoint>>(&manual_path).await {
            Ok(Some(endpoints)) => endpoints
                .into_iter()
                .filter(|endpoint| !endpoint.address.trim().is_empty())
                .take(16)
                .collect(),
            Ok(None) => Vec::new(),
            Err(err) => {
                eprintln!(
                    "opendrop: ignoring unreadable {}: {err:#}",
                    manual_path.display()
                );
                quarantine(&manual_path).await;
                Vec::new()
            }
        };

        Ok(Self {
            data_dir,
            settings: RwLock::new(settings),
            paired_peers: RwLock::new(paired_peers),
            transfer_history: RwLock::new(transfer_history),
            manual_endpoints: RwLock::new(manual_endpoints),
        })
    }

    pub async fn settings(&self) -> AppSettings {
        self.settings.read().await.clone()
    }

    /// Persist validated settings and return the normalized copy.
    pub async fn save_settings(&self, mut settings: AppSettings) -> Result<AppSettings> {
        settings.device_name = normalize_device_name(&settings.device_name);
        settings.theme = normalize_choice(&settings.theme, "eink-paper");
        settings.shape_style = normalize_choice(&settings.shape_style, "pill");
        settings.surface_style = normalize_choice(&settings.surface_style, "tonal");
        settings.download_dir = settings
            .download_dir
            .map(|dir| dir.trim().to_string())
            .filter(|dir| !dir.is_empty());
        // Mute entries come from a package name the UI picked, but settings
        // are user-editable JSON: trim, drop blanks and duplicates, and cap the
        // list so a hand-edited file cannot grow without bound.
        let mut seen = std::collections::HashSet::new();
        settings.muted_notification_apps = settings
            .muted_notification_apps
            .into_iter()
            .map(|app| app.trim().to_string())
            .filter(|app| !app.is_empty() && seen.insert(app.clone()))
            .take(200)
            .collect();

        let mut guard = self.settings.write().await;
        write_json(&self.data_dir.join(SETTINGS_FILE), &settings).await?;
        *guard = settings.clone();
        Ok(settings)
    }

    pub async fn paired_peers(&self) -> Vec<PeerDevice> {
        self.paired_peers.read().await.clone()
    }

    pub async fn is_paired(&self, endpoint_id: &str) -> bool {
        self.paired_peers
            .read()
            .await
            .iter()
            .any(|peer| peer.endpoint_id == endpoint_id && peer.is_paired)
    }

    /// Add or refresh a trusted peer.
    ///
    /// `nickname` is what the user typed during pairing; it becomes the display
    /// name for this device instead of the name the peer advertises.
    pub async fn add_paired_peer(
        &self,
        endpoint_id: &str,
        name: &str,
        os: &str,
        nickname: Option<String>,
    ) -> Result<PeerDevice> {
        let nickname = nickname
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty());
        let display_name = nickname.as_deref().unwrap_or(name);

        let mut guard = self.paired_peers.write().await;
        let mut peer = upsert(
            &mut guard,
            endpoint_id,
            display_name,
            os,
            Some(true),
            now_millis(),
        );
        peer.is_paired = true;
        write_json(&self.data_dir.join(PEERS_FILE), &*guard).await?;
        Ok(peer)
    }

    /// Record metadata for a peer discovered via mDNS or an incoming request,
    /// without changing its trusted state.
    pub async fn upsert_peer_metadata(
        &self,
        endpoint_id: &str,
        name: &str,
        os: &str,
    ) -> Result<PeerDevice> {
        let mut guard = self.paired_peers.write().await;
        let existing_trust = guard
            .iter()
            .find(|peer| peer.endpoint_id == endpoint_id)
            .map(|peer| peer.is_paired);
        let peer = upsert(
            &mut guard,
            endpoint_id,
            name,
            os,
            existing_trust,
            now_millis(),
        );
        write_json(&self.data_dir.join(PEERS_FILE), &*guard).await?;
        Ok(peer)
    }

    pub async fn remove_paired_peer(&self, endpoint_id: &str) -> Result<bool> {
        let mut guard = self.paired_peers.write().await;
        let before = guard.len();
        guard.retain(|peer| peer.endpoint_id != endpoint_id);
        let removed = guard.len() != before;
        if removed {
            write_json(&self.data_dir.join(PEERS_FILE), &*guard).await?;
        }
        Ok(removed)
    }

    /// Transfer history, newest first.
    pub async fn transfer_history(&self) -> Vec<TransferRecord> {
        let mut history = self.transfer_history.read().await.clone();
        history.sort_by_key(|entry| std::cmp::Reverse(entry.timestamp));
        history
    }

    /// Append a terminal transfer state. Re-recording the same
    /// transfer/direction replaces the earlier entry instead of duplicating it.
    pub async fn append_transfer_record(&self, record: TransferRecord) -> Result<()> {
        let mut guard = self.transfer_history.write().await;
        guard.retain(|existing| {
            !(existing.transfer_id == record.transfer_id && existing.direction == record.direction)
        });
        guard.push(record);
        guard.sort_by_key(|entry| entry.timestamp);
        trim_history(&mut guard);
        write_json(&self.data_dir.join(HISTORY_FILE), &*guard).await
    }

    pub async fn clear_transfer_history(&self) -> Result<()> {
        let mut guard = self.transfer_history.write().await;
        guard.clear();
        write_json(&self.data_dir.join(HISTORY_FILE), &*guard).await
    }

    /// Recently typed direct endpoints, newest first.
    pub async fn manual_endpoints(&self) -> Vec<ManualEndpoint> {
        let mut endpoints = self.manual_endpoints.read().await.clone();
        endpoints.sort_by_key(|entry| std::cmp::Reverse(entry.last_connected));
        endpoints
    }

    /// Remember (or refresh) a direct endpoint so startup can probe it again.
    ///
    /// The list is capped: a user testing many addresses must not grow the
    /// config file without bound. Only the newest sixteen survive.
    pub async fn remember_manual_endpoint(&self, mut endpoint: ManualEndpoint) -> Result<()> {
        endpoint.address = endpoint.address.trim().to_string();
        if endpoint.address.is_empty() {
            return Ok(());
        }
        endpoint.name = truncate_chars(endpoint.name.trim(), 64);
        endpoint.os = truncate_chars(endpoint.os.trim(), 32);

        let mut guard = self.manual_endpoints.write().await;
        guard.retain(|existing| {
            existing.address != endpoint.address && existing.endpoint_id != endpoint.endpoint_id
        });
        guard.push(endpoint);
        guard.sort_by_key(|entry| std::cmp::Reverse(entry.last_connected));
        guard.truncate(16);
        write_json(&self.data_dir.join(MANUAL_FILE), &*guard).await
    }

    /// Forget a direct endpoint by endpoint id, used when the peer is removed.
    pub async fn remove_manual_endpoint(&self, endpoint_id: &str) -> Result<bool> {
        let mut guard = self.manual_endpoints.write().await;
        let before = guard.len();
        guard.retain(|entry| entry.endpoint_id != endpoint_id);
        let removed = guard.len() != before;
        if removed {
            write_json(&self.data_dir.join(MANUAL_FILE), &*guard).await?;
        }
        Ok(removed)
    }
}

/// Keep only the newest [`HISTORY_LIMIT`] entries in place.
fn trim_history(history: &mut Vec<TransferRecord>) {
    let excess = history.len().saturating_sub(HISTORY_LIMIT);
    if excess > 0 {
        history.drain(0..excess);
    }
}

fn upsert(
    peers: &mut Vec<PeerDevice>,
    endpoint_id: &str,
    name: &str,
    os: &str,
    is_paired: Option<bool>,
    last_seen: u64,
) -> PeerDevice {
    let name = name.trim();
    let os = os.trim();

    if let Some(peer) = peers
        .iter_mut()
        .find(|peer| peer.endpoint_id == endpoint_id)
    {
        if !name.is_empty() {
            peer.name = truncate_chars(name, 64);
        }
        if !os.is_empty() {
            peer.os = truncate_chars(os, 32);
        }
        if let Some(is_paired) = is_paired {
            peer.is_paired = is_paired;
        }
        peer.last_seen = last_seen;
        peer.is_nearby_lan = false;
        peer.is_online = false;
        return peer.clone();
    }

    let peer = PeerDevice {
        endpoint_id: endpoint_id.to_string(),
        name: if name.is_empty() {
            short_id(endpoint_id)
        } else {
            truncate_chars(name, 64)
        },
        os: truncate_chars(os, 32),
        is_paired: is_paired.unwrap_or(false),
        is_nearby_lan: false,
        is_online: false,
        source: if is_paired.unwrap_or(false) {
            "paired".into()
        } else {
            String::new()
        },
        last_seen,
    };
    peers.push(peer.clone());
    peer
}

fn truncate_chars(value: &str, max: usize) -> String {
    value.chars().take(max).collect()
}

fn short_id(endpoint_id: &str) -> String {
    let head: String = endpoint_id.chars().take(8).collect();
    format!("Device {head}")
}

fn normalize_device_name(name: &str) -> String {
    let mut name = name.trim().to_string();
    if name.is_empty() {
        return default_device_name();
    }
    if name.chars().count() > 64 {
        name = name.chars().take(64).collect();
    }
    name
}

fn normalize_choice(value: &str, fallback: &str) -> String {
    let value = value.trim();
    if value.is_empty() {
        fallback.to_string()
    } else {
        value.to_string()
    }
}

/// Load the permanent secret key, creating it on first launch.
///
/// A corrupt key file is a hard error: silently generating a new key would
/// change the device's `EndpointId` and break every saved pairing.
pub fn load_or_create_secret_key(data_dir: &Path) -> Result<SecretKey> {
    std::fs::create_dir_all(data_dir)
        .with_context(|| format!("creating app data dir {}", data_dir.display()))?;
    let path = data_dir.join(SECRET_FILE);

    if path.exists() {
        return read_secret_key(&path);
    }

    let key = SecretKey::generate();
    let tmp = data_dir.join(format!("{SECRET_FILE}.tmp"));
    write_private(&tmp, &key.to_bytes())?;

    match std::fs::rename(&tmp, &path) {
        Ok(()) => Ok(key),
        Err(err) if path.exists() => {
            // Another process won the race; keep the key that is already there.
            let _ = std::fs::remove_file(&tmp);
            eprintln!("opendrop: secret key race resolved in favor of existing key: {err}");
            read_secret_key(&path)
        }
        Err(err) => Err(err).with_context(|| format!("installing {}", path.display())),
    }
}

fn read_secret_key(path: &Path) -> Result<SecretKey> {
    let bytes = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    if bytes.len() != 32 {
        bail!(
            "{} is corrupt: expected 32 secret-key bytes, found {}. Refusing to rotate the device identity automatically.",
            path.display(),
            bytes.len()
        );
    }
    let mut key = [0u8; 32];
    key.copy_from_slice(&bytes);
    Ok(SecretKey::from_bytes(&key))
}

fn write_private(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options
        .open(path)
        .with_context(|| format!("opening {}", path.display()))?;
    file.write_all(bytes)
        .with_context(|| format!("writing {}", path.display()))?;
    file.sync_all()
        .with_context(|| format!("syncing {}", path.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
            .with_context(|| format!("chmod 0600 {}", path.display()))?;
    }
    Ok(())
}

async fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Result<Option<T>> {
    match tokio::fs::read(path).await {
        Ok(bytes) => {
            let value = serde_json::from_slice(&bytes)
                .with_context(|| format!("parsing {}", path.display()))?;
            Ok(Some(value))
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err).with_context(|| format!("reading {}", path.display())),
    }
}

async fn write_json<T: serde::Serialize>(path: &Path, value: &T) -> Result<()> {
    let bytes = serde_json::to_vec_pretty(value)?;
    let tmp = path.with_extension("json.tmp");
    tokio::fs::write(&tmp, &bytes)
        .await
        .with_context(|| format!("writing {}", tmp.display()))?;

    if let Err(err) = tokio::fs::rename(&tmp, path).await {
        // Windows cannot atomically replace an existing file.
        if tokio::fs::remove_file(path).await.is_ok() {
            tokio::fs::rename(&tmp, path)
                .await
                .with_context(|| format!("replacing {}", path.display()))?;
        } else {
            return Err(err).with_context(|| format!("renaming {}", tmp.display()));
        }
    }
    Ok(())
}

async fn quarantine(path: &Path) {
    let backup = path.with_extension("corrupt");
    let _ = tokio::fs::rename(path, backup).await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::TransferItem;

    fn record(index: usize) -> TransferRecord {
        TransferRecord {
            transfer_id: format!("transfer-{index}"),
            direction: "receive".into(),
            peer_name: "Peer".into(),
            items: vec![TransferItem {
                relative_path: "file.txt".into(),
                size: 1,
            }],
            total_size: 1,
            saved_path: None,
            saved_paths: Vec::new(),
            status: "completed".into(),
            timestamp: index as u64,
        }
    }

    #[test]
    fn history_is_capped_to_the_latest_entries() {
        let mut history: Vec<_> = (0..HISTORY_LIMIT + 7).map(record).collect();
        trim_history(&mut history);

        assert_eq!(history.len(), HISTORY_LIMIT);
        assert_eq!(history.first().map(|entry| entry.timestamp), Some(7));
        assert_eq!(
            history.last().map(|entry| entry.timestamp),
            Some((HISTORY_LIMIT + 6) as u64)
        );
    }

    #[test]
    fn trimming_a_short_history_is_a_no_op() {
        let mut history: Vec<_> = (0..3).map(record).collect();
        trim_history(&mut history);
        assert_eq!(history.len(), 3);
    }

    fn temp_dir(label: &str) -> PathBuf {
        std::env::temp_dir().join(format!("opendrop-{label}-{}", uuid::Uuid::new_v4()))
    }

    fn peer(endpoint_id: &str, is_paired: bool) -> PeerDevice {
        PeerDevice {
            endpoint_id: endpoint_id.into(),
            name: endpoint_id.into(),
            os: "macos".into(),
            is_paired,
            is_nearby_lan: true,
            is_online: true,
            source: "paired".into(),
            last_seen: 1,
        }
    }

    #[tokio::test]
    async fn load_preserves_untrusted_peer_metadata() {
        let dir = temp_dir("storage-trust");
        tokio::fs::create_dir_all(&dir).await.unwrap();
        let peers = vec![peer("trusted", true), peer("stranger", false)];
        tokio::fs::write(dir.join(PEERS_FILE), serde_json::to_vec(&peers).unwrap())
            .await
            .unwrap();

        let storage = Storage::load(dir.clone()).await.unwrap();

        assert!(storage.is_paired("trusted").await);
        assert!(
            !storage.is_paired("stranger").await,
            "a metadata-only peer must not become trusted after a restart"
        );
        let loaded = storage.paired_peers().await;
        let stranger = loaded
            .iter()
            .find(|entry| entry.endpoint_id == "stranger")
            .expect("metadata peer is kept");
        assert!(!stranger.is_paired);
        assert!(!stranger.is_nearby_lan);
        assert!(!stranger.is_online, "presence is never restored from disk");

        let _ = tokio::fs::remove_dir_all(&dir).await;
    }

    #[tokio::test]
    async fn add_paired_peer_uses_the_nickname_and_marks_trust() {
        let dir = temp_dir("storage-nickname");
        let storage = Storage::load(dir.clone()).await.unwrap();

        let peer = storage
            .add_paired_peer("abc", "Advertised Name", "macos", Some("Studio Mac".into()))
            .await
            .unwrap();

        assert_eq!(peer.name, "Studio Mac");
        assert!(peer.is_paired);
        assert!(storage.is_paired("abc").await);

        // A blank nickname falls back to the advertised name.
        let peer = storage
            .add_paired_peer("def", "Phone", "android", Some("   ".into()))
            .await
            .unwrap();
        assert_eq!(peer.name, "Phone");

        let _ = tokio::fs::remove_dir_all(&dir).await;
    }
}
