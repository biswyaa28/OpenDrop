//! Serializable data model shared by the P2P engine, persistence layer and IPC
//! commands. Field names are part of the frontend contract, so they stay
//! snake_case end-to-end.

use serde::{Deserialize, Serialize};

/// User-facing application settings.
///
/// `#[serde(default)]` makes the on-disk JSON forward/backward compatible: new
/// fields pick up their defaults instead of invalidating an existing file.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    pub device_name: String,
    pub theme: String,
    pub shape_style: String,
    pub surface_style: String,
    pub mono_font: bool,
    pub auto_accept_trusted: bool,
    pub show_telemetry: bool,
    pub sound_effects: bool,
    pub haptics: bool,
    pub download_dir: Option<String>,
    /// Advertise this desktop as an Android Quick Share receiver.
    #[serde(default = "default_true")]
    pub quick_share_enabled: bool,
    /// Decline incoming file offers without showing the approval sheet.
    #[serde(default)]
    pub receiving_paused: bool,
    /// Mirror the OS clipboard across paired devices.
    #[serde(default = "default_true")]
    pub clipboard_sync: bool,
    /// Write recent synced clips to disk so the Clipboard view survives a
    /// restart. Off by default: clipboard text often contains secrets.
    #[serde(default)]
    pub clipboard_history_persist: bool,
    /// How long remembered clips stay available, in hours. `0` never expires
    /// them; anything older is dropped from the view and the saved file.
    #[serde(default = "default_clipboard_ttl_hours")]
    pub clipboard_history_ttl_hours: u32,
    /// Mirror phone notifications onto paired desktop devices.
    #[serde(default = "default_true")]
    pub notification_sync: bool,
    /// Android package names whose notifications are never mirrored.
    #[serde(default)]
    pub muted_notification_apps: Vec<String>,
    /// Download and install newer releases automatically when the updater
    /// finds one; the new version takes effect on the next app launch.
    #[serde(default = "default_true")]
    pub auto_updates: bool,
    /// Pop the update notification when a newer release is available.
    #[serde(default = "default_true")]
    pub remind_updates: bool,
}

/// Default for opt-out sync features: existing installations inherit them
/// enabled instead of silently losing the capability after an upgrade.
fn default_true() -> bool {
    true
}

/// A day is long enough to be useful and short enough that a forgotten clip
/// does not linger on disk.
fn default_clipboard_ttl_hours() -> u32 {
    24
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            device_name: default_device_name(),
            theme: "eink-paper".into(),
            shape_style: "pill".into(),
            surface_style: "tonal".into(),
            mono_font: true,
            auto_accept_trusted: false,
            show_telemetry: false,
            sound_effects: false,
            haptics: true,
            download_dir: None,
            quick_share_enabled: true,
            receiving_paused: false,
            clipboard_sync: true,
            clipboard_history_persist: false,
            clipboard_history_ttl_hours: default_clipboard_ttl_hours(),
            notification_sync: true,
            muted_notification_apps: Vec::new(),
            auto_updates: true,
            remind_updates: true,
        }
    }
}

/// Avoid broadcasting account names and local DNS suffixes by default.
pub fn default_device_name() -> String {
    device_label(std::env::consts::OS, &tauri_plugin_os::hostname())
}

fn device_label(os: &str, hostname: &str) -> String {
    let model: String = hostname
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect::<String>()
        .to_ascii_lowercase();
    match os {
        "android" => "Android phone",
        "macos" if model.contains("macbookair") => "MacBook Air",
        "macos" if model.contains("macbookpro") => "MacBook Pro",
        "macos" if model.contains("macbook") => "MacBook",
        "macos" if model.contains("macmini") => "Mac mini",
        "macos" if model.contains("imac") => "iMac",
        "macos" => "Mac",
        _ if hostname.trim().is_empty() => "OpenDrop Device",
        _ => hostname.trim(),
    }
    .to_string()
}

/// A pending inbound pairing request awaiting the local user's approval.
///
/// `sas_code` is derived from both endpoint ids, so the two devices must show
/// the identical 4-digit code before either side trusts the other.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PairRequestEvent {
    pub request_id: String,
    pub endpoint_id: String,
    pub name: String,
    pub os: String,
    pub sas_code: String,
}

/// Emitted on the initiating device while it waits for the remote approval.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PairPendingEvent {
    pub endpoint_id: String,
    pub sas_code: String,
}

/// The stable identity of this installation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Identity {
    pub endpoint_id: String,
    pub device_name: String,
    pub os: String,
    /// A shareable iroh endpoint ticket, useful for QR-code pairing.
    pub ticket: String,
}

/// A device known to OpenDrop, either through pairing or mDNS discovery.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PeerDevice {
    pub endpoint_id: String,
    pub name: String,
    pub os: String,
    /// Trust is per record. Older files may omit it, and an absent flag must
    /// never be read as "trusted".
    #[serde(default)]
    pub is_paired: bool,
    #[serde(default)]
    pub is_nearby_lan: bool,
    /// Reachable right now through LAN/manual discovery or a recent
    /// authenticated relay presence probe. Runtime only; persisted records
    /// reload as offline.
    #[serde(default)]
    pub is_online: bool,
    /// How this peer became known: `"lan"` (mDNS/beacon), `"manual"` (direct
    /// IP/Tailscale probe) or `"paired"` (loaded from the trust store). Empty
    /// for records written before the field existed.
    #[serde(default)]
    pub source: String,
    /// Unix epoch milliseconds.
    #[serde(default)]
    pub last_seen: u64,
}

/// A `host:port` the user typed into the manual connect field, remembered so
/// the peer reappears after a restart even when multicast discovery is blocked.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ManualEndpoint {
    /// Normalized `ip:port` of the peer's OpenDrop probe listener.
    pub address: String,
    pub endpoint_id: String,
    pub name: String,
    pub os: String,
    /// Unix epoch milliseconds of the last successful probe.
    #[serde(default)]
    pub last_connected: u64,
}

/// One address another device can use to reach this OpenDrop instance without
/// mDNS. `address` is already `ip:port` and ready for the copy button.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DirectAddress {
    pub address: String,
    pub ip: String,
    pub port: u16,
    /// `"tailscale"` for 100.64.0.0/10, otherwise `"lan"`.
    pub kind: String,
}

/// The direct-connect panel in Devices/Studio: which port the probe listener
/// uses and every reachable LAN/Tailscale address for it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DirectInfo {
    pub port: u16,
    /// Port assumed when the user types a bare IP (the probe tries this first).
    pub default_port: u16,
    pub addresses: Vec<DirectAddress>,
}

/// One file inside a transfer offer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TransferItem {
    /// Path relative to the transfer root, always using `/` separators.
    pub relative_path: String,
    pub size: u64,
}

/// An offer sent over the OpenDrop control protocol.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TransferOffer {
    pub transfer_id: String,
    pub sender_id: String,
    pub sender_name: String,
    pub sender_os: String,
    pub items: Vec<TransferItem>,
    pub total_size: u64,
    /// `iroh-blobs` ticket for the collection (endpoint address + hash).
    pub ticket: String,
    /// Four-digit verification PIN shown by Quick Share. `None` for OpenDrop's
    /// own P2P transfers, which authenticate with a paired-device trust model
    /// instead of an out-of-band code.
    #[serde(default)]
    pub pin: Option<String>,
    /// Deterministic identity of this exact selection (sender + ordered
    /// manifest). The receiver uses it to find an interrupted `.part` transfer
    /// and answer with `resume_offset`.
    #[serde(default)]
    pub resume_key: String,
    /// True on a sender retry. A receiver with matching resume state accepts
    /// without showing a second approval sheet for the same files.
    #[serde(default)]
    pub resume: bool,
    /// Offered paths that already exist in the receiver's download folder.
    /// Filled in locally by the receiver before the offer is shown; empty on
    /// the wire from the sender.
    #[serde(default)]
    pub conflicts: Vec<String>,
}

/// What to do when an incoming file would overwrite an existing path.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConflictPolicy {
    /// Keep the existing file and write the incoming one under a `(n)` suffix.
    #[default]
    Keep,
    /// Overwrite the existing file with the incoming contents.
    Replace,
    /// Leave the existing file alone and do not write the clashing incoming file.
    Skip,
}

/// A user's answer to an incoming offer, including any clash policy chosen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OfferDecision {
    pub accepted: bool,
    pub conflict_policy: ConflictPolicy,
}

/// Disk usage for the download folder, plus any leftover partial artifacts.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StorageInfo {
    pub path: String,
    pub total_bytes: u64,
    pub used_bytes: u64,
    pub available_bytes: u64,
    /// Leftover `.opendrop.part` and `.opendrop-*.meta` files.
    pub partial_files: usize,
    pub partial_bytes: u64,
}

/// Result of removing leftover partial artifacts.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PartialCleanup {
    pub files: usize,
    pub bytes: u64,
}

/// One completed (or declined/failed) transfer, persisted for the history
/// list. `saved_path` is only meaningful for received transfers: the exported
/// file for a single-item transfer, or the destination directory for a
/// collection.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TransferRecord {
    pub transfer_id: String,
    /// `"send"` or `"receive"`.
    pub direction: String,
    pub peer_name: String,
    pub items: Vec<TransferItem>,
    pub total_size: u64,
    pub saved_path: Option<String>,
    /// Top-level paths a received transfer wrote: the received file, or the
    /// folder(s) it created. The Android mirror copies exactly these into
    /// `Download/OpenDrop`; deriving it from `saved_path` alone meant a
    /// completed multi-file transfer copied every earlier download that shared
    /// the download directory. Empty for sends and for old records.
    #[serde(default)]
    pub saved_paths: Vec<String>,
    /// `"completed"`, `"declined"`, `"failed"` or `"cancelled"`.
    pub status: String,
    /// Unix epoch milliseconds.
    pub timestamp: u64,
}

/// Event payload emitted on the `transfer-progress` Tauri channel.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TransferProgressEvent {
    pub transfer_id: String,
    /// `"send"` or `"receive"`.
    pub direction: String,
    /// Device on the other end, used by the Android foreground notification.
    #[serde(default)]
    pub peer_name: String,
    /// How many files/folders the transfer carries; `0` until an offer exists.
    #[serde(default)]
    pub item_count: usize,
    pub file_name: String,
    pub bytes_transferred: u64,
    pub total_bytes: u64,
    pub speed_bps: u64,
    /// `"direct"`, `"relay"`, `"connecting"` or `"unknown"`.
    pub connection_type: String,
    /// `"preparing"`, `"offering"`, `"transferring"`, `"reconnecting"`,
    /// `"completed"`, `"declined"`, `"cancelled"` or `"failed"`.
    pub status: String,
    pub error: Option<String>,
}

/// A Quick Share receiver discovered over mDNS.
///
/// These are *not* OpenDrop peers: there is no pairing record, no iroh
/// endpoint and no ticket. `endpoint_id` is the four-byte id encoded in the
/// mDNS `n` TXT record, which is all the sender needs to address the target.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QuickSharePeer {
    pub endpoint_id: String,
    pub name: String,
    pub os: String,
    /// First usable address from the resolved service record.
    pub address: String,
    pub port: u16,
    /// `"Phone"`, `"Tablet"`, `"Laptop"` or `"Android"`, decoded from the
    /// device-type bits in the mDNS `n` record.
    pub device_type: String,
    /// Always `"quickshare"`; lets one frontend list mix both transports.
    pub kind: String,
    /// Unix epoch milliseconds.
    pub last_seen: u64,
}

/// Payload of the `outbound-pin` event. The user compares `pin` with the code
/// Android shows before accepting the transfer.
///
/// Only the desktop Quick Share sender constructs this; the type stays visible
/// on mobile so the IPC model surface does not fork by platform.
#[cfg_attr(not(desktop), allow(dead_code))]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OutboundPinEvent {
    pub transfer_id: String,
    pub peer_name: String,
    pub pin: String,
}

/// One path handed back by `prepare_staged_paths`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PreparedStagedPath {
    pub path: String,
    pub name: String,
    pub size: u64,
    /// True when `path` is a temporary archive created for a folder.
    pub is_temp_archive: bool,
}

/// One path measured for the staging tray.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MeasuredPath {
    pub path: String,
    pub name: String,
    /// `"file"` or `"folder"`.
    pub kind: String,
    pub size: u64,
    /// False when the filesystem walk hit the entry cap or an unreadable path.
    pub complete: bool,
}

/// One notification mirrored from an Android phone.
///
/// The payload is deliberately flat and JSON-only: it crosses three boundaries
/// (Kotlin listener → WebView → iroh → Rust feed) without a schema registry.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PhoneNotification {
    /// Stable Android notification key, used to replace an updated post.
    pub id: String,
    pub package_name: String,
    pub app_name: String,
    pub title: String,
    pub text: String,
    /// Unix epoch milliseconds, as reported by `StatusBarNotification.postTime`.
    pub timestamp: u64,
    /// True when the phone reports the notification was removed.
    #[serde(default)]
    pub dismissed: bool,
}

/// Event payload emitted on the `clipboard-synced` Tauri channel.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClipboardSyncedEvent {
    /// Full clipboard text. The transport is QUIC/TLS encrypted end to end.
    pub text: String,
    /// Endpoint that originally copied the text.
    pub origin_id: String,
    /// Unix epoch milliseconds.
    pub timestamp: u64,
}

/// Which way a synced clipboard value travelled.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ClipboardDirection {
    /// This device copied the text and pushed it to paired peers.
    Sent,
    /// A paired peer copied the text and this device wrote it locally.
    Received,
}

/// One recently synced clipboard value, shown in the Clipboard view.
///
/// The log exists only in memory: clipboard text frequently contains secrets,
/// so it is never written to the settings or history files.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClipboardEntry {
    pub id: String,
    /// Full clipboard text, capped at the clipboard sync limit when it was recorded.
    pub text: String,
    pub direction: ClipboardDirection,
    /// Authenticated endpoint id of the peer involved, when there is one.
    pub peer_id: Option<String>,
    /// Unix epoch milliseconds.
    pub timestamp: u64,
}

/// The OS label advertised to peers.
pub fn os_name() -> &'static str {
    std::env::consts::OS
}

/// Current Unix time in milliseconds.
pub fn now_millis() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::{AppSettings, device_label};

    #[test]
    fn default_labels_exclude_personal_and_network_suffixes() {
        assert_eq!(
            device_label("macos", "macbook.air-local.mac"),
            "MacBook Air"
        );
        assert_eq!(
            device_label("macos", "Sam-MacBook-Pro.local"),
            "MacBook Pro"
        );
        assert_eq!(device_label("android", "android-a42d"), "Android phone");
    }

    #[test]
    fn older_settings_enable_update_defaults() {
        let settings: AppSettings = serde_json::from_str("{}").expect("default settings");
        assert!(settings.auto_updates);
        assert!(settings.remind_updates);
    }
}
