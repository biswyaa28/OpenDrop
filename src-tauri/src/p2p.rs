//! The OpenDrop P2P engine.
//!
//! Transport stack:
//!
//! * `iroh` 1.4 with `presets::N0` – QUIC, Ed25519 endpoint identity, n0 DNS /
//!   Pkarr discovery, hole punching and free public relays.
//! * `iroh-blobs` 0.104 with the filesystem store – BLAKE3 verified,
//!   disk-backed streaming for arbitrarily large files and collections.
//! * A small JSON control protocol on `/opendrop/control/1` for pairing and
//!   transfer offers. Binary payloads never travel on this channel.
//!
//! The frontend only ever sees Tauri events (`incoming-offer`,
//! `transfer-progress`, `peers-updated`).

use std::{
    collections::{BTreeMap, HashMap, HashSet, VecDeque},
    io::Write,
    net::SocketAddr,
    path::{Component, Path, PathBuf},
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use anyhow::{Context, Result, anyhow, bail};
use futures_util::{StreamExt, stream};
use iroh::{
    Endpoint, EndpointAddr, EndpointId, TransportAddr,
    address_lookup::memory::MemoryLookup,
    endpoint::{Connection, RecvStream, SendStream, presets},
    protocol::{AcceptError, ProtocolHandler, Router},
};
use iroh_blobs::{
    BlobFormat, BlobsProtocol, Hash, HashAndFormat,
    api::{
        Store, TempTag,
        blobs::AddPathOptions,
        downloader::{Downloader, Shuffled},
        proto::{BlobStatus, ImportMode},
    },
    format::collection::Collection,
    store::{
        GcConfig,
        fs::{FsStore, options::Options},
    },
    ticket::BlobTicket,
};
use iroh_tickets::endpoint::EndpointTicket;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Emitter};
use tokio::{
    io::AsyncWriteExt,
    sync::{Mutex as TokioMutex, Notify, RwLock, oneshot},
    task::AbortHandle,
    time::timeout,
};
use uuid::Uuid;
use walkdir::WalkDir;

use crate::{
    discovery,
    models::{
        AppSettings, ClipboardDirection, ClipboardEntry, ClipboardSyncedEvent, ConflictPolicy,
        Identity, OfferDecision, PairPendingEvent, PairRequestEvent, PartialCleanup, PeerDevice,
        PhoneNotification, StorageInfo, TransferItem, TransferOffer, TransferProgressEvent,
        TransferRecord, now_millis, os_name,
    },
    resume,
    storage::Storage,
};

/// Custom control protocol ALPN. Kept separate from the blobs ALPN.
pub const CONTROL_ALPN: &[u8] = b"/opendrop/control/1";

const MAX_CONTROL_FRAME: usize = 8 * 1024 * 1024;
/// Opt-in live clipboard sync accepts larger payloads (a pasted document can
/// be a few hundred kilobytes) but still refuses anything that would bloat
/// every control frame. Values above this are simply skipped.
const MAX_LIVE_CLIPBOARD_BYTES: usize = 256 * 1024;
/// Newest synced clips kept for the Clipboard view. In memory only: clipboard
/// text can hold secrets, so the log is never written to disk.
const CLIPBOARD_LOG_LIMIT: usize = 40;
/// How long a remote clip written to the OS clipboard is remembered for echo
/// suppression. Longer than the poll interval plus a slow clipboard write,
/// short enough that a user deliberately copying the same text again is still
/// treated as a local change.
const REMOTE_CLIPBOARD_ECHO_WINDOW: Duration = Duration::from_secs(15);
/// How long a sync sender waits for the receiver's acknowledgement.
const SYNC_ACK_TIMEOUT: Duration = Duration::from_secs(5);
/// How often the desktop clipboard is polled for changes while live sync is
/// enabled and the app is active. Fast enough to feel immediate, cheap enough
/// that an idle poll is invisible in battery/CPU use.
#[cfg(not(target_os = "android"))]
const CLIPBOARD_POLL_INTERVAL: Duration = Duration::from_millis(800);
/// Newest mirrored phone notifications kept (and persisted) for the Activity
/// feed.
const PHONE_NOTIFICATION_LIMIT: usize = 100;
/// Version gate for the persisted Activity feed and notification outbox.
const PERSISTED_SYNC_FILE_VERSION: u32 = 1;
/// Outbound notification retries stay bounded in both count and age. A phone
/// that is offline for a day does not replay ancient notifications forever.
const NOTIFICATION_OUTBOX_LIMIT: usize = 100;
const NOTIFICATION_OUTBOX_TTL_MS: u64 = 24 * 60 * 60 * 1_000;
const NOTIFICATION_RETRY_BASE_MS: u64 = 5_000;
const NOTIFICATION_RETRY_MAX_MS: u64 = 5 * 60 * 1_000;
/// Inbound clipboard text received on Android while the WebView is not
/// foregrounded is queued for a short bounded window so the next focus can
/// apply it without leaving secrets on disk indefinitely.
const ANDROID_CLIPBOARD_PENDING_LIMIT: usize = 4;
const ANDROID_CLIPBOARD_PENDING_TTL_MS: u64 = 24 * 60 * 60 * 1_000;
/// Per-field caps for mirrored notifications. A notification payload is much
/// smaller than a control frame, and truncating keeps a pathological app from
/// bloating every fan-out.
const NOTIFICATION_TEXT_CHARS: usize = 4096;
const NOTIFICATION_LABEL_CHARS: usize = 128;
/// The initiator waits long enough for a human to read the code and approve on
/// the other device (which itself gives its user 60 s).
const PAIR_TIMEOUT: Duration = Duration::from_secs(75);
// The keep-alive interval and idle timeout that keep a pairing stream alive
// while both humans compare the code live in `crate::transport`, together with
// the rest of the transport config the throughput harness measures.
/// How long an inbound pairing request waits for the local user's decision.
const PAIR_CONFIRM_TIMEOUT: Duration = Duration::from_secs(60);
const CONTROL_OPEN_TIMEOUT: Duration = Duration::from_secs(30);
const OFFER_DECISION_TIMEOUT: Duration = Duration::from_secs(300);
const OFFER_RESPONSE_TIMEOUT: Duration = Duration::from_secs(305);
const TRANSFER_IDLE_TIMEOUT: Duration = Duration::from_secs(180);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(45);
const PROGRESS_INTERVAL: Duration = Duration::from_millis(300);
/// How often paired peers are probed over the control protocol so devices on
/// different networks (or a network that drops LAN discovery) still show online.
const PRESENCE_INTERVAL: Duration = Duration::from_secs(15);
/// How long a successful probe or authenticated message keeps a peer online.
const PRESENCE_TTL: Duration = Duration::from_secs(45);
/// Bound on one presence probe so an unreachable peer cannot stall the round.
const PRESENCE_PROBE_TIMEOUT: Duration = Duration::from_secs(10);
/// The probe is already conclusive once connected; this only bounds the
/// graceful Ping/Pong exchange with older or busy peers.
const PRESENCE_REPLY_TIMEOUT: Duration = Duration::from_secs(4);
/// A dropped socket is retried four times with exponential backoff before the
/// transfer is marked failed. 0.5 + 1 + 2 + 4 seconds keeps the whole budget
/// short while leaving brief Wi-Fi hiccups room to heal; the receiver keeps its
/// partial state, so the first retry is cheap and should not feel like a stall.
const TRANSFER_MAX_RETRIES: u32 = 4;
const RETRY_BASE_DELAY: Duration = Duration::from_millis(500);
/// Sidecar writes during a transfer are throttled: the final acknowledgement
/// is persisted on every completed file, and a long single file only needs a
/// checkpoint once a second.
const RESUME_CHECKPOINT_INTERVAL: Duration = Duration::from_secs(1);
/// How many files are read and hashed at once while preparing a send, or
/// exported at once while finishing a receive.
const IMPORT_CONCURRENCY: usize = 8;
/// How many blob status checks run concurrently when verifying a collection.
const VERIFY_CONCURRENCY: usize = 16;
/// Refuse an absurd selection instead of walking the disk for minutes.
const MAX_SELECTED_FILES: usize = 50_000;
/// How many unanswered pairing sheets may queue before the rest are refused.
const MAX_PENDING_PAIRS: usize = 4;
/// Inbound pairing attempts allowed per peer inside [`PAIR_ATTEMPT_WINDOW`].
const PAIR_ATTEMPT_LIMIT: u32 = 3;
/// Sliding window for the per-peer pairing budget. The global queue cap alone
/// only forces a spammer to wait for a timeout; this bounds the rate itself.
const PAIR_ATTEMPT_WINDOW: Duration = Duration::from_secs(10 * 60);
/// Cap on the attempt map so a spray of random endpoint ids cannot grow it.
const PAIR_ATTEMPT_TRACKED: usize = 1024;
/// Free space kept back so a transfer cannot leave the device with none.
const FREE_SPACE_HEADROOM: u64 = 32 * 1024 * 1024;

/// The congestion controller the app ships with. Decided by the A/B harness in
/// `examples/throughput.rs`; see `transport` for how to re-run it.
const CONGESTION_CONTROLLER: crate::transport::CongestionController =
    crate::transport::CongestionController::Default;

fn presence_fresh(seen: Instant, now: Instant) -> bool {
    now.saturating_duration_since(seen) < PRESENCE_TTL
}

/// Optional phase timing, enabled with `OPENDROP_TIMINGS=1`. Off by default so
/// normal logs stay quiet; when on, each transfer prints how long preparation,
/// network transfer, verification and export took.
fn timings_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var_os("OPENDROP_TIMINGS").is_some())
}

fn log_phase(transfer_id: &str, phase: &str, since: Instant) {
    if timings_enabled() {
        eprintln!(
            "opendrop: timing transfer={transfer_id} phase={phase} elapsed_ms={}",
            since.elapsed().as_millis()
        );
    }
}

/// Who receives an automatically captured clipboard value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClipboardSyncScope {
    /// Only devices the user explicitly paired with. The safe default.
    Paired,
    /// Paired devices plus every OpenDrop peer currently visible on the LAN.
    All,
}

impl ClipboardSyncScope {
    /// Parse the value persisted by the frontend (`"paired"` / `"all"`).
    /// Unknown values fall back to the safe default instead of broadcasting.
    pub fn parse(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "all" | "all_discovered" | "discovered" => Self::All,
            _ => Self::Paired,
        }
    }

    pub fn includes_discovered(self) -> bool {
        matches!(self, Self::All)
    }
}

/// A clipboard digest this device wrote on behalf of a peer, with the moment
/// it was applied. The watcher compares against this instead of a permanent
/// hash so the same text copied again later is still a real local change.
#[derive(Debug, Clone)]
struct AppliedRemoteClip {
    hash: String,
    at: Instant,
}

impl AppliedRemoteClip {
    /// Whether `hash` is still the applied remote clip at `now`. Kept pure so
    /// the short echo window can be tested without sleeping.
    fn matches(&self, hash: &str, now: Instant) -> bool {
        self.hash == hash && now.saturating_duration_since(self.at) < REMOTE_CLIPBOARD_ECHO_WINDOW
    }
}

/// One outbound notification still waiting for one or more paired peers.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct QueuedNotification {
    notification: PhoneNotification,
    pending_peers: Vec<String>,
    attempts: u32,
    next_attempt_at: u64,
    created_at: u64,
}

/// Versioned on-disk Activity feed.
#[derive(Debug, Serialize, Deserialize)]
struct PhoneNotificationFile {
    version: u32,
    entries: Vec<PhoneNotification>,
}

/// Versioned on-disk notification outbox.
#[derive(Debug, Serialize, Deserialize)]
struct NotificationOutboxFile {
    version: u32,
    entries: Vec<QueuedNotification>,
}

/// Clipboard text received for this Android device that still needs applying.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct PendingAndroidClipboard {
    text: String,
    timestamp: u64,
}

/// Versioned on-disk Android inbound clipboard queue.
#[derive(Debug, Serialize, Deserialize)]
struct PendingAndroidClipboardFile {
    version: u32,
    entries: Vec<PendingAndroidClipboard>,
}

/// Shared state injected into Tauri commands and the control protocol handler.
pub struct AppState {
    pub app: AppHandle,
    pub data_dir: PathBuf,
    pub endpoint: Endpoint,
    pub store: Store,
    /// Small persisted cache of file path + size + mtime -> blob hash, so
    /// re-sending an unchanged file skips hashing it again.
    pub hash_cache: crate::hash_cache::HashCache,
    /// Directory holding the filesystem store's `<hash>.data` files. The
    /// receive export uses it for a fast copy-on-write clone on APFS/FICLONE,
    /// so a received file does not need a second full read and write to reach
    /// Downloads.
    pub blob_data_dir: PathBuf,
    /// Files already imported while the user was staging them. Taking one
    /// lets a send skip the whole hashing wait; the entry is dropped when it
    /// is consumed or when it becomes stale.
    warm_tags: Mutex<HashMap<PathBuf, WarmTag>>,
    /// One downloader for the whole process. `Store::downloader` returns a
    /// stateful object that pools connections; creating it per transfer (as
    /// this used to) throws that pool away and re-handshakes every time.
    downloader: OnceLock<Downloader>,
    pub storage: Storage,
    /// Out-of-band addresses learned from mDNS and transfer tickets. iroh's own
    /// address lookup only knows what DNS/Pkarr has published; this lets LAN
    /// and freshly paired peers connect before that data propagates.
    pub address_lookup: MemoryLookup,
    pub lan_peers: RwLock<HashMap<String, PeerDevice>>,
    /// Peers reached through `connect_manual_peer` (or loaded from the saved
    /// endpoint list). Kept separate from mDNS so a blocked multicast network
    /// still shows the device and a restart can probe the same address again.
    pub manual_peers: RwLock<HashMap<String, PeerDevice>>,
    /// Last authenticated reachability proof per endpoint id. Kept separate
    /// from `lan_peers` so relay/WAN peers can be online without being nearby.
    online_peers: RwLock<HashMap<String, Instant>>,
    /// TCP port another device probes to learn this endpoint's QUIC address.
    /// Normally the fixed manual-connect port; an ephemeral fallback when that
    /// port is already taken.
    pub probe_port: u16,
    /// Live outcome of the asynchronous mDNS and UDP-beacon listeners.
    pub discovery: discovery::DiscoveryStatus,
    router: OnceLock<Router>,
    pending_offers: Mutex<HashMap<String, PendingOffer>>,
    /// Inbound pairing requests awaiting the local user's explicit approval.
    pending_pairs: Mutex<HashMap<String, PendingPair>>,
    /// Per-peer pairing budget, so one endpoint cannot keep the approval sheet
    /// (and the window it can raise) in front of the user indefinitely.
    pair_attempts: Mutex<HashMap<String, PairAttempts>>,
    /// In-flight transfer tasks keyed by transfer id, so the UI can cancel
    /// them. Entries are removed when the task ends or is cancelled.
    transfers: Mutex<HashMap<String, ActiveTransfer>>,
    /// Live byte counts per transfer, used for the macOS menu-bar title and the
    /// Dock badge. Terminal events remove their entry.
    progress: Mutex<HashMap<String, (u64, u64)>>,
    /// How many in-flight sends still read each staged cache copy. Fanning one
    /// selection out to several peers must not delete the file under a sibling
    /// transfer, so the copy is unlinked only once the last one releases it.
    staged_refs: Mutex<HashMap<String, usize>>,
    /// Serialises settings saves. Every `update_settings` call carries the whole
    /// settings object, so a call must not be written — or announced — while an
    /// earlier one is still in flight: whichever finished last would otherwise
    /// decide the persisted theme, toggles and device name.
    settings_writes: TokioMutex<()>,
    /// SHA-256 of the clipboard text this device last wrote or saw. Shared by
    /// the desktop watcher and inbound sync so a clip that just arrived is
    /// never echoed back to the peer that sent it.
    last_clipboard_hash: Mutex<Option<String>>,
    /// Short-lived digest of the remote clip this device just applied to the
    /// OS clipboard. The watcher checks it before announcing a local change so
    /// the same value cannot bounce back and forth between two devices.
    last_applied_remote_hash: Mutex<Option<AppliedRemoteClip>>,
    /// Opt-in live clipboard sync. Off until the frontend restores the
    /// localStorage preference and calls `set_live_clipboard_sync`.
    live_clipboard: AtomicBool,
    /// Whether live captures also go to discovered (not just paired) peers.
    clipboard_all_peers: AtomicBool,
    /// Mirrored phone notifications, newest first, capped at
    /// [`PHONE_NOTIFICATION_LIMIT`]. Persisted so the Activity feed survives
    /// closing the app or destroying the Android activity.
    phone_notifications: Mutex<VecDeque<PhoneNotification>>,
    phone_notifications_path: PathBuf,
    /// Serialises feed mutations and durable writes. Synchronous because the
    /// feed must survive an immediate quit/process death after a notification.
    phone_notifications_write: Mutex<()>,
    /// Durable store-and-forward queue for notifications headed to paired
    /// devices, with per-peer acknowledgement and retry backoff.
    notification_outbox: Mutex<VecDeque<QueuedNotification>>,
    notification_outbox_path: PathBuf,
    notification_outbox_write: Mutex<()>,
    notification_inflight: Mutex<HashSet<(String, String)>>,
    notification_outbox_wake: Notify,
    /// Inbound clipboard text waiting to be applied on Android when the
    /// WebView was not foregrounded.
    android_clipboard_pending: Mutex<VecDeque<PendingAndroidClipboard>>,
    android_clipboard_pending_path: PathBuf,
    /// Wakes the desktop clipboard watcher when settings change. The watcher
    /// parks on this while clipboard sync is off, so an idle app does not read
    /// the clipboard or clone the settings object every tick.
    clipboard_wake: Notify,
    /// Newest synced clips in both directions, newest first, capped at
    /// [`CLIPBOARD_LOG_LIMIT`]. Backs the Clipboard view.
    clipboard_log: Mutex<VecDeque<ClipboardEntry>>,
    /// Where the opt-in clipboard log lives (`clipboard-history.json`).
    clipboard_history_path: PathBuf,
    /// Mirrors `settings.clipboard_history_persist`, so the recorder decides
    /// whether to write without awaiting the settings lock on every clip.
    persist_clipboard: AtomicBool,
    /// Mirrors `settings.clipboard_history_ttl_hours`; `0` means never expire.
    clipboard_ttl: AtomicU64,
    /// Serialises persisted-log writes so two snapshots cannot interleave.
    clipboard_write: Arc<TokioMutex<()>>,
    /// Write ticket: only the newest queued snapshot may land, so a slow older
    /// write cannot resurrect a list the user just cleared or switched off.
    clipboard_write_ticket: Arc<AtomicU64>,
}

/// A cancellable in-flight transfer plus the metadata needed to report and
/// persist it when the user aborts it.
pub struct ActiveTransfer {
    abort: AbortHandle,
    direction: String,
    peer_name: String,
    items: Vec<TransferItem>,
    total_size: u64,
    /// Android cache copies created for a send: deleted on cancellation.
    staged_paths: Vec<String>,
    /// Shared write end of the control stream, so a cancel can notify the peer.
    control: ControlStream,
    /// Deterministic resume identity for a receive, used to delete `.part` and
    /// `.meta` state when the user cancels explicitly.
    resume_key: String,
    /// Authenticated endpoint id of the peer. Empty for sends: only an inbound
    /// retry needs it, to recognise "the same transfer, again" from one sender.
    sender_id: String,
}

struct PendingOffer {
    decision: oneshot::Sender<OfferDecision>,
}

struct PendingPair {
    decision: oneshot::Sender<bool>,
}

/// Sliding-window counter for one remote endpoint's pairing attempts.
#[derive(Default)]
struct PairAttempts {
    window_start: Option<Instant>,
    count: u32,
}

/// Write end of a transfer's control stream.
///
/// It is shared with [`AppState::cancel_transfer`] so a local cancel can tell
/// the peer to stop immediately instead of letting it sit in its idle timeout.
pub type ControlStream = Arc<TokioMutex<Option<SendStream>>>;

/// Send one framed message on a transfer control stream.
async fn send_control(control: &ControlStream, message: &ControlMessage) -> Result<()> {
    let mut guard = control.lock().await;
    let stream = guard
        .as_mut()
        .ok_or_else(|| anyhow!("control stream is already closed"))?;
    write_message(stream, message).await
}

/// Close a transfer control stream, if it is still open.
async fn finish_control(control: &ControlStream) {
    if let Some(mut stream) = control.lock().await.take() {
        let _ = stream.finish();
    }
}

impl ActiveTransfer {
    /// A send task. File details are filled in once the payload is prepared.
    pub fn send(
        abort: AbortHandle,
        peer_name: String,
        staged_paths: Vec<String>,
        control: ControlStream,
    ) -> Self {
        Self {
            abort,
            direction: "send".into(),
            peer_name,
            items: Vec::new(),
            total_size: 0,
            staged_paths,
            control,
            resume_key: String::new(),
            sender_id: String::new(),
        }
    }

    /// A receive task, which already knows its full manifest from the offer.
    pub fn receive(
        abort: AbortHandle,
        peer_name: String,
        items: Vec<TransferItem>,
        total_size: u64,
        control: ControlStream,
        resume_key: String,
        sender_id: String,
    ) -> Self {
        Self {
            abort,
            direction: "receive".into(),
            peer_name,
            items,
            total_size,
            staged_paths: Vec::new(),
            control,
            resume_key,
            sender_id,
        }
    }
}

impl AppState {
    pub fn endpoint_id(&self) -> EndpointId {
        self.endpoint.id()
    }

    /// The shared downloader, built on first use.
    pub fn downloader(&self) -> &Downloader {
        self.downloader
            .get_or_init(|| self.store.downloader(&self.endpoint))
    }

    pub async fn identity(&self) -> Identity {
        let settings = self.storage.settings().await;
        let ticket = EndpointTicket::new(self.endpoint.addr()).to_string();
        Identity {
            endpoint_id: self.endpoint_id().to_string(),
            device_name: settings.device_name,
            os: os_name().to_string(),
            ticket,
        }
    }

    /// Persist settings and announce the normalized copy.
    ///
    /// The save and its `settings-updated` event happen under one gate, so two
    /// concurrent callers can neither interleave their writes nor persist in one
    /// order and emit in the other — which would leave the UI showing a snapshot
    /// that is not what is on disk. `tokio`'s mutex is fair, so callers are
    /// served in the order they asked for the lock.
    ///
    /// The frontend already chains its own writes; this covers every other
    /// caller of the IPC command.
    pub async fn update_settings(&self, settings: AppSettings) -> Result<AppSettings> {
        let _guard = self.settings_writes.lock().await;
        let saved = self.storage.save_settings(settings).await?;
        let _ = self.app.emit("settings-updated", saved.clone());
        // Let the clipboard watcher park or resume without polling settings.
        self.clipboard_wake.notify_one();
        self.apply_clipboard_history_settings(
            saved.clipboard_history_persist,
            u64::from(saved.clipboard_history_ttl_hours),
        )
        .await;
        Ok(saved)
    }

    /// Record an authenticated reachability proof for `endpoint_id` and report
    /// whether the peer was not already considered online.
    async fn note_peer_online(&self, endpoint_id: &str) -> bool {
        let now = Instant::now();
        let mut online = self.online_peers.write().await;
        let was_online = online
            .get(endpoint_id)
            .is_some_and(|seen| presence_fresh(*seen, now));
        online.insert(endpoint_id.to_string(), now);
        !was_online
    }

    /// Merge trusted peers with currently visible LAN peers and manual
    /// direct-connect peers.
    pub async fn peers(&self) -> Vec<PeerDevice> {
        let paired = self.storage.paired_peers().await;
        let lan = self.lan_peers.read().await;
        let now = Instant::now();
        let online = self.online_peers.read().await;

        let mut merged: BTreeMap<String, PeerDevice> = BTreeMap::new();
        for mut peer in paired {
            peer.is_nearby_lan = lan.contains_key(&peer.endpoint_id);
            let recent = online
                .get(&peer.endpoint_id)
                .is_some_and(|seen| presence_fresh(*seen, now));
            peer.is_online = peer.is_nearby_lan || recent;
            merged.insert(peer.endpoint_id.clone(), peer);
        }

        for (id, peer) in lan.iter() {
            match merged.get_mut(id) {
                Some(existing) => {
                    existing.is_nearby_lan = true;
                    existing.is_online = true;
                    existing.last_seen = existing.last_seen.max(peer.last_seen);
                    existing.source = peer.source.clone();
                    if !peer.name.trim().is_empty() {
                        existing.name = peer.name.clone();
                    }
                    if !peer.os.trim().is_empty() {
                        existing.os = peer.os.clone();
                    }
                }
                None => {
                    merged.insert(id.clone(), peer.clone());
                }
            }
        }

        for (id, peer) in self.manual_peers.read().await.iter() {
            match merged.get_mut(id) {
                Some(existing) => {
                    existing.is_nearby_lan |= peer.is_nearby_lan;
                    existing.is_online |= peer.is_nearby_lan || peer.is_online;
                    existing.last_seen = existing.last_seen.max(peer.last_seen);
                    existing.source = "manual".into();
                    if !peer.name.trim().is_empty() {
                        existing.name = peer.name.clone();
                    }
                    if !peer.os.trim().is_empty() {
                        existing.os = peer.os.clone();
                    }
                }
                None => {
                    merged.insert(id.clone(), peer.clone());
                }
            }
        }

        let mut peers: Vec<_> = merged.into_values().collect();
        peers.sort_by(|a, b| {
            b.is_paired
                .cmp(&a.is_paired)
                .then_with(|| b.is_online.cmp(&a.is_online))
                .then_with(|| b.is_nearby_lan.cmp(&a.is_nearby_lan))
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
        peers
    }

    pub async fn broadcast_peers(&self) {
        let peers = self.peers().await;
        let _ = self.app.emit("peers-updated", peers);
    }

    /// Record `hash` as the most recent clipboard content and report whether it
    /// is new. Returns false for the hash this device just wrote or received,
    /// which is what stops a Mac ↔ phone echo loop.
    pub fn note_clipboard_hash(&self, hash: &str) -> bool {
        match self.last_clipboard_hash.lock() {
            Ok(mut guard) => note_clipboard_hash(&mut guard, hash),
            Err(_) => false,
        }
    }

    /// Claim a live clipboard capture (up to 256 KB). Also drops the value when
    /// it is the remote clip this device just applied, so a peer cannot make
    /// the watcher echo its own text back.
    pub fn claim_live_clipboard_text(&self, text: &str) -> Option<String> {
        // Reject blank/oversized values before paying for the digest: a pasted
        // multi-megabyte blob must not be hashed on every poll.
        if !clipboard_payload_ok(text) {
            return None;
        }
        let hash = sha256_hex(text);
        if self.is_applied_remote_echo(&hash) {
            return None;
        }
        let mut guard = self.last_clipboard_hash.lock().ok()?;
        take_fresh_live_clipboard(&mut guard, text)
    }

    /// Turn live clipboard capture on/off and choose who receives it. The
    /// frontend persists the choice in localStorage; this mirrors it into the
    /// engine so the watcher can act without reading settings on every tick.
    pub fn set_live_clipboard(&self, enabled: bool, scope: ClipboardSyncScope) {
        self.live_clipboard.store(enabled, Ordering::Relaxed);
        self.clipboard_all_peers
            .store(scope.includes_discovered(), Ordering::Relaxed);
        // Wakes a parked watcher so enabling starts the baseline immediately
        // and disabling stops the polling without waiting for the next tick.
        self.clipboard_wake.notify_one();
    }

    /// Desktop-only: the Android shell drives capture from its own listener.
    #[cfg_attr(target_os = "android", allow(dead_code))]
    pub fn live_clipboard_enabled(&self) -> bool {
        self.live_clipboard.load(Ordering::Relaxed)
    }

    pub fn clipboard_scope(&self) -> ClipboardSyncScope {
        if self.clipboard_all_peers.load(Ordering::Relaxed) {
            ClipboardSyncScope::All
        } else {
            ClipboardSyncScope::Paired
        }
    }

    /// Kept for older frontends that still report visibility. Background
    /// clipboard sync no longer pauses when the window is hidden, so the
    /// watcher ignores this flag; the setter remains for IPC compatibility.
    pub fn set_clipboard_active(&self, active: bool) {
        let _ = active;
        self.clipboard_wake.notify_one();
    }

    /// Remember the digest of a clip received from a peer and written to the
    /// OS clipboard, with the current instant.
    pub fn note_applied_remote_hash(&self, hash: &str) {
        if let Ok(mut guard) = self.last_applied_remote_hash.lock() {
            *guard = Some(AppliedRemoteClip {
                hash: hash.to_string(),
                at: Instant::now(),
            });
        }
    }

    /// True while `hash` is the remote clip this device just applied. The
    /// window is short so a deliberate re-copy of the same text still syncs.
    pub fn is_applied_remote_echo(&self, hash: &str) -> bool {
        let Ok(guard) = self.last_applied_remote_hash.lock() else {
            return false;
        };
        guard
            .as_ref()
            .is_some_and(|applied| applied.matches(hash, Instant::now()))
    }

    /// Whether a sync push from `origin` may write this device's clipboard.
    /// Paired devices always may; with the broad scope a currently discovered
    /// LAN peer may too. The connection itself is already authenticated by
    /// iroh, so the id cannot be spoofed.
    pub async fn allows_clipboard_sync_from(&self, origin: &str) -> bool {
        if self.storage.is_paired(origin).await {
            return true;
        }
        if !self.clipboard_scope().includes_discovered() {
            return false;
        }
        self.lan_peers.read().await.contains_key(origin)
    }

    /// Remember a clip that just crossed the network, newest first.
    ///
    /// Repeating the value already at the head only refreshes its timestamp
    /// instead of filling the log with duplicates. The stored entry is emitted
    /// on `clipboard-entry` so an open Clipboard view updates live.
    pub fn record_clipboard(
        &self,
        direction: ClipboardDirection,
        text: &str,
        peer_id: Option<&str>,
    ) -> Option<ClipboardEntry> {
        if !clipboard_payload_ok(text) {
            return None;
        }

        // Drop anything the retention window already covers, so a new clip
        // never sits beside an expired one.
        self.prune_clipboard();

        let entry = {
            let mut log = self.clipboard_log.lock().ok()?;
            store_clip(&mut log, direction, text, peer_id)
        };

        let _ = self.app.emit("clipboard-entry", &entry);
        if self.persist_clipboard.load(Ordering::Relaxed) {
            self.schedule_clipboard_write();
        }
        Some(entry)
    }

    /// Snapshot the Clipboard view, newest first.
    pub fn clipboard_entries(&self) -> Vec<ClipboardEntry> {
        self.clipboard_log
            .lock()
            .map(|log| log.iter().cloned().collect())
            .unwrap_or_default()
    }

    /// Replace the log with a persisted snapshot, used once at startup.
    pub fn restore_clipboard(&self, entries: Vec<ClipboardEntry>) {
        if let Ok(mut log) = self.clipboard_log.lock() {
            log.clear();
            log.extend(entries.into_iter().take(CLIPBOARD_LOG_LIMIT));
        }
    }

    /// Forget every remembered clip: the in-memory log and, when persistence is
    /// enabled, the file on disk.
    pub async fn clear_clipboard(&self) -> Result<()> {
        if let Ok(mut log) = self.clipboard_log.lock() {
            log.clear();
        }

        // Invalidate queued snapshots before deleting, so a write scheduled a
        // moment ago cannot recreate the file behind the clear.
        self.clipboard_write_ticket.fetch_add(1, Ordering::AcqRel);
        let _guard = self.clipboard_write.lock().await;
        remove_clipboard_file(&self.clipboard_history_path)?;
        let _ = self.app.emit("clipboard-history-cleared", ());
        Ok(())
    }

    /// Drop clips older than the retention window. Returns true when anything
    /// was removed; the remaining list is announced so an open view refreshes.
    fn prune_clipboard(&self) -> bool {
        let ttl_hours = self.clipboard_ttl.load(Ordering::Relaxed);
        let (removed, snapshot) = {
            let Ok(mut log) = self.clipboard_log.lock() else {
                return false;
            };
            let removed = expire_clips(&mut log, ttl_hours, now_millis());
            (removed, log.iter().cloned().collect::<Vec<_>>())
        };

        if removed == 0 {
            return false;
        }
        let _ = self.app.emit("clipboard-history-pruned", snapshot);
        true
    }

    /// Follow the clipboard history switches. Enabling persistence snapshots
    /// what is already in memory; disabling deletes the file. Shortening the
    /// retention window drops expired clips immediately.
    async fn apply_clipboard_history_settings(&self, persist: bool, ttl_hours: u64) {
        // Settings saves are frequent and mostly unrelated (theme, device
        // name); only an actual switch change touches memory or the file.
        let persist_changed = self.persist_clipboard.swap(persist, Ordering::Relaxed) != persist;
        let ttl_changed = self.clipboard_ttl.swap(ttl_hours, Ordering::Relaxed) != ttl_hours;
        if !persist_changed && !ttl_changed {
            return;
        }

        // Prune first so a snapshot written below already reflects the window.
        self.prune_clipboard();

        if persist {
            self.schedule_clipboard_write();
            return;
        }

        if persist_changed {
            // Switching persistence off must not leave text on disk.
            self.clipboard_write_ticket.fetch_add(1, Ordering::AcqRel);
            let _guard = self.clipboard_write.lock().await;
            if let Err(err) = remove_clipboard_file(&self.clipboard_history_path) {
                eprintln!("opendrop: could not delete the clipboard history: {err:#}");
            }
        }
    }

    /// Queue a snapshot write. Writers are serialised and ticketed: only the
    /// newest snapshot lands, so a slow write cannot overwrite a newer list.
    fn schedule_clipboard_write(&self) {
        let entries = self.clipboard_entries();
        let ticket = self.clipboard_write_ticket.fetch_add(1, Ordering::AcqRel) + 1;
        let path = self.clipboard_history_path.clone();
        let lock = self.clipboard_write.clone();
        let tickets = self.clipboard_write_ticket.clone();

        tauri::async_runtime::spawn(async move {
            let _guard = lock.lock_owned().await;
            if tickets.load(Ordering::Acquire) != ticket {
                return;
            }
            if let Err(err) = write_clipboard_file(&path, &entries) {
                eprintln!("opendrop: could not persist clipboard history: {err:#}");
            }
        });
    }

    /// Adopt the current clipboard hash without announcing it, used when the
    /// watcher starts so launch-time clipboard contents are not broadcast.
    #[cfg(not(target_os = "android"))]
    pub fn set_last_clipboard_hash(&self, hash: Option<String>) {
        match self.last_clipboard_hash.lock() {
            Ok(mut guard) => *guard = hash,
            Err(_) => eprintln!("opendrop: clipboard hash state is poisoned"),
        }
    }

    /// Adopt a mirrored notification, replacing an earlier post with the same
    /// id and keeping the newest [`PHONE_NOTIFICATION_LIMIT`] entries. Every
    /// change is written synchronously so the Activity feed survives a restart
    /// or immediate process death.
    pub fn record_phone_notification(&self, notification: PhoneNotification) {
        let Ok(_guard) = self.phone_notifications_write.lock() else {
            eprintln!("opendrop: notification feed write lock is poisoned");
            return;
        };
        let entries = match self.phone_notifications.lock() {
            Ok(mut feed) => {
                feed.retain(|existing| existing.id != notification.id);
                feed.push_front(notification);
                feed.truncate(PHONE_NOTIFICATION_LIMIT);
                feed.iter().cloned().collect::<Vec<_>>()
            }
            Err(_) => {
                eprintln!("opendrop: notification feed is poisoned");
                return;
            }
        };
        let file = PhoneNotificationFile {
            version: PERSISTED_SYNC_FILE_VERSION,
            entries,
        };
        if let Err(err) = write_private_json(&self.phone_notifications_path, &file) {
            eprintln!("opendrop: could not persist notification feed: {err:#}");
        }
    }

    /// Newest-first snapshot for the Activity feed.
    pub fn phone_notifications(&self) -> Vec<PhoneNotification> {
        self.phone_notifications
            .lock()
            .map(|feed| feed.iter().cloned().collect())
            .unwrap_or_default()
    }

    /// Replace the feed with a persisted snapshot, used once at startup.
    fn restore_phone_notifications(&self, entries: Vec<PhoneNotification>) {
        if let Ok(mut feed) = self.phone_notifications.lock() {
            feed.clear();
            feed.extend(entries.into_iter().take(PHONE_NOTIFICATION_LIMIT));
        }
    }

    /// Remove a notification the phone dismissed, refreshing the persisted
    /// Activity feed so it stays gone after a restart.
    #[cfg(target_os = "android")]
    pub fn dismiss_phone_notification(&self, id: &str) {
        let Ok(_guard) = self.phone_notifications_write.lock() else {
            return;
        };
        let entries = match self.phone_notifications.lock() {
            Ok(mut feed) => {
                let before = feed.len();
                feed.retain(|entry| entry.id != id);
                if before == feed.len() {
                    return;
                }
                feed.iter().cloned().collect::<Vec<_>>()
            }
            Err(_) => return,
        };
        let file = PhoneNotificationFile {
            version: PERSISTED_SYNC_FILE_VERSION,
            entries,
        };
        if let Err(err) = write_private_json(&self.phone_notifications_path, &file) {
            eprintln!("opendrop: could not persist dismissed notification: {err:#}");
        }
    }

    /// Forget every mirrored notification: the in-memory feed and the file on
    /// disk.
    pub async fn clear_phone_notifications(&self) -> Result<()> {
        let guard = self
            .phone_notifications_write
            .lock()
            .map_err(|_| anyhow!("notification feed write lock is poisoned"))?;
        if let Ok(mut feed) = self.phone_notifications.lock() {
            feed.clear();
        }
        remove_json_file(&self.phone_notifications_path)?;
        drop(guard);
        let _ = self.app.emit("phone-notifications-cleared", ());
        Ok(())
    }

    /// Replace the outbox with a persisted snapshot at startup.
    fn restore_notification_outbox(&self, entries: Vec<QueuedNotification>) {
        if let Ok(mut outbox) = self.notification_outbox.lock() {
            outbox.clear();
            outbox.extend(entries.into_iter().take(NOTIFICATION_OUTBOX_LIMIT));
        }
    }

    /// Write the current outbox snapshot. Callers hold `notification_outbox_write`.
    fn persist_notification_outbox_locked(&self) {
        let entries: Vec<_> = self
            .notification_outbox
            .lock()
            .map(|outbox| outbox.iter().cloned().collect())
            .unwrap_or_default();
        if entries.is_empty() {
            if let Err(err) = remove_json_file(&self.notification_outbox_path) {
                eprintln!("opendrop: could not remove the notification outbox: {err:#}");
            }
            return;
        }
        let file = NotificationOutboxFile {
            version: PERSISTED_SYNC_FILE_VERSION,
            entries,
        };
        if let Err(err) = write_private_json(&self.notification_outbox_path, &file) {
            eprintln!("opendrop: could not persist notification outbox: {err:#}");
        }
    }

    /// Add one notification to the durable outbox for every currently paired
    /// peer. Returns how many peer deliveries were queued.
    pub async fn enqueue_outbound_notification(&self, notification: PhoneNotification) -> usize {
        let peers: Vec<String> = self
            .storage
            .paired_peers()
            .await
            .into_iter()
            .filter(|peer| peer.is_paired)
            .map(|peer| peer.endpoint_id)
            .filter(|id| id != &self.endpoint_id().to_string())
            .collect();
        if peers.is_empty() {
            return 0;
        }

        let now = now_millis();
        let Ok(write_guard) = self.notification_outbox_write.lock() else {
            return 0;
        };
        let queued = {
            let Ok(mut outbox) = self.notification_outbox.lock() else {
                return 0;
            };
            if let Some(existing) = outbox
                .iter_mut()
                .find(|entry| entry.notification.id == notification.id)
            {
                existing.notification = notification;
                for peer in peers {
                    if !existing.pending_peers.contains(&peer) {
                        existing.pending_peers.push(peer);
                    }
                }
                existing.next_attempt_at = now;
                existing.pending_peers.len()
            } else {
                let count = peers.len();
                outbox.push_back(QueuedNotification {
                    notification,
                    pending_peers: peers,
                    attempts: 0,
                    next_attempt_at: now,
                    created_at: now,
                });
                prune_notification_outbox(&mut outbox, now);
                count
            }
        };
        self.persist_notification_outbox_locked();
        drop(write_guard);
        self.notification_outbox_wake.notify_one();
        queued
    }

    /// Remove stale entries and announce that the outbox changed.
    fn finish_notification_delivery(&self, notification_id: &str, peer_id: &str, ok: bool) {
        let now = now_millis();
        {
            let Ok(mut inflight) = self.notification_inflight.lock() else {
                return;
            };
            if !inflight.remove(&(notification_id.to_string(), peer_id.to_string())) {
                return;
            }
        }
        let Ok(write_guard) = self.notification_outbox_write.lock() else {
            return;
        };
        {
            let Ok(mut outbox) = self.notification_outbox.lock() else {
                return;
            };
            let Some(entry) = outbox
                .iter_mut()
                .find(|entry| entry.notification.id == notification_id)
            else {
                return;
            };
            if ok {
                entry.pending_peers.retain(|peer| peer != peer_id);
                entry.attempts = 0;
                entry.next_attempt_at = now;
                if entry.pending_peers.is_empty() {
                    let id = entry.notification.id.clone();
                    outbox.retain(|item| item.notification.id != id);
                }
            } else {
                entry.attempts = entry.attempts.saturating_add(1);
                entry.next_attempt_at =
                    now.saturating_add(notification_retry_delay(entry.attempts));
            }
            prune_notification_outbox(&mut outbox, now);
        }
        self.persist_notification_outbox_locked();
        drop(write_guard);
        self.notification_outbox_wake.notify_one();
    }

    /// Spawn delivery attempts for every due notification/peer pair.
    pub fn dispatch_due_notifications(self: &Arc<Self>) {
        let now = now_millis();
        let mut tasks: Vec<(PhoneNotification, String)> = Vec::new();
        let pruned = {
            let Ok(mut outbox) = self.notification_outbox.lock() else {
                return;
            };
            let before = outbox.len();
            prune_notification_outbox(&mut outbox, now);
            let mut inflight = match self.notification_inflight.lock() {
                Ok(guard) => guard,
                Err(_) => return,
            };
            for entry in outbox.iter().filter(|entry| entry.next_attempt_at <= now) {
                for peer in &entry.pending_peers {
                    let key = (entry.notification.id.clone(), peer.clone());
                    if inflight.insert(key) {
                        tasks.push((entry.notification.clone(), peer.clone()));
                    }
                }
            }
            outbox.len() != before
        };
        if pruned && let Ok(_write_guard) = self.notification_outbox_write.lock() {
            self.persist_notification_outbox_locked();
        }

        for (notification, peer) in tasks {
            let state = self.clone();
            tauri::async_runtime::spawn(async move {
                let id = notification.id.clone();
                let result = match peer.parse::<EndpointId>() {
                    Ok(remote) => {
                        send_control_message(
                            &state,
                            remote,
                            &ControlMessage::PhoneNotification { notification },
                        )
                        .await
                    }
                    Err(err) => Err(anyhow!("invalid paired endpoint id: {err}")),
                };
                if let Err(err) = &result {
                    eprintln!("opendrop: notification sync to {peer} failed: {err:#}");
                }
                state.finish_notification_delivery(&id, &peer, result.is_ok());
            });
        }
    }

    /// Persist the inbound clipboard queue for Android. An empty queue removes
    /// the file so clipboard text does not linger on disk after it is applied.
    fn write_android_clipboard_pending(&self) {
        let entries: Vec<_> = self
            .android_clipboard_pending
            .lock()
            .map(|queue| queue.iter().cloned().collect())
            .unwrap_or_default();
        if entries.is_empty() {
            if let Err(err) = remove_json_file(&self.android_clipboard_pending_path) {
                eprintln!("opendrop: could not remove pending clipboard: {err:#}");
            }
            return;
        }
        let file = PendingAndroidClipboardFile {
            version: PERSISTED_SYNC_FILE_VERSION,
            entries,
        };
        if let Err(err) = write_private_json(&self.android_clipboard_pending_path, &file) {
            eprintln!("opendrop: could not persist pending clipboard: {err:#}");
        }
    }

    /// Queue inbound clipboard text for Android focus-time application.
    #[cfg(target_os = "android")]
    pub fn queue_android_clipboard(&self, text: &str) {
        if !clipboard_payload_ok(text) {
            return;
        }
        let now = now_millis();
        let queued = match self.android_clipboard_pending.lock() {
            Ok(mut queue) => {
                queue.retain(|entry| entry.timestamp + ANDROID_CLIPBOARD_PENDING_TTL_MS >= now);
                if queue.front().is_some_and(|entry| entry.text == text) {
                    if let Some(entry) = queue.front_mut() {
                        entry.timestamp = now;
                    }
                } else {
                    queue.push_front(PendingAndroidClipboard {
                        text: text.to_string(),
                        timestamp: now,
                    });
                    queue.truncate(ANDROID_CLIPBOARD_PENDING_LIMIT);
                }
                true
            }
            Err(_) => false,
        };
        if queued {
            self.write_android_clipboard_pending();
        }
    }

    /// Newest-first snapshot of queued Android clipboard text.
    pub fn pending_android_clipboard(&self) -> Vec<String> {
        let now = now_millis();
        let mut changed = false;
        let texts = match self.android_clipboard_pending.lock() {
            Ok(mut queue) => {
                let before = queue.len();
                queue.retain(|entry| entry.timestamp + ANDROID_CLIPBOARD_PENDING_TTL_MS >= now);
                changed = before != queue.len();
                queue.iter().map(|entry| entry.text.clone()).collect()
            }
            Err(_) => Vec::new(),
        };
        if changed {
            self.write_android_clipboard_pending();
        }
        texts
    }

    /// Remove every queued copy of `text`, called after the WebView applied a
    /// live `remote-clipboard-sync` event.
    pub fn ack_pending_android_clipboard(&self, text: &str) {
        let changed = match self.android_clipboard_pending.lock() {
            Ok(mut queue) => {
                let before = queue.len();
                queue.retain(|entry| entry.text != text);
                before != queue.len()
            }
            Err(_) => false,
        };
        if changed {
            self.write_android_clipboard_pending();
        }
    }

    /// Apply and clear the newest queued clipboard value.
    pub fn take_pending_android_clipboard(&self) -> Vec<String> {
        let texts = self.pending_android_clipboard();
        if let Ok(mut queue) = self.android_clipboard_pending.lock() {
            queue.clear();
        }
        self.write_android_clipboard_pending();
        texts
    }

    /// Replace the queued clipboard snapshot at startup.
    fn restore_pending_android_clipboard(&self, entries: Vec<PendingAndroidClipboard>) {
        if let Ok(mut queue) = self.android_clipboard_pending.lock() {
            queue.clear();
            queue.extend(entries.into_iter().take(ANDROID_CLIPBOARD_PENDING_LIMIT));
        }
    }

    /// Resolve a pending incoming offer. Returns an error if the offer is no
    /// longer waiting (already answered, expired, or auto-accepted).
    pub fn resolve_offer(
        &self,
        transfer_id: &str,
        accept: bool,
        conflict_policy: ConflictPolicy,
    ) -> Result<()> {
        let pending = self
            .pending_offers
            .lock()
            .map_err(|_| anyhow!("pending-offer state is poisoned"))?
            .remove(transfer_id);

        let Some(pending) = pending else {
            bail!("offer {transfer_id} is not awaiting a decision");
        };
        pending
            .decision
            .send(OfferDecision {
                accepted: accept,
                conflict_policy,
            })
            .map_err(|_| anyhow!("offer {transfer_id} expired before it was answered"))
    }

    /// Current disk usage for the download folder plus leftover partial files.
    pub async fn storage_info(&self) -> Result<StorageInfo> {
        let destination = self.download_dir().await;
        tokio::fs::create_dir_all(&destination)
            .await
            .with_context(|| format!("creating download dir {}", destination.display()))?;
        let total = fs2::total_space(&destination).unwrap_or(0);
        let available = fs2::available_space(&destination).unwrap_or(0);
        let scan_dir = destination.clone();
        let scan = tokio::task::spawn_blocking(move || resume::scan_partials(&scan_dir))
            .await
            .context("scanning partial transfer files")?;
        Ok(StorageInfo {
            path: destination.to_string_lossy().to_string(),
            total_bytes: total,
            used_bytes: total.saturating_sub(available),
            available_bytes: available,
            partial_files: scan.files,
            partial_bytes: scan.bytes,
        })
    }

    /// Remove leftover `.part` / `.meta` artifacts while preserving the resume
    /// state of transfers that are still running.
    pub async fn cleanup_partials(&self) -> Result<PartialCleanup> {
        let destination = self.download_dir().await;
        let mut protected: HashSet<PathBuf> = HashSet::new();
        if let Ok(transfers) = self.transfers.lock() {
            for active in transfers.values() {
                if active.direction != "receive" || active.resume_key.is_empty() {
                    continue;
                }
                if let Ok(meta) = resume::meta_path(&destination, &active.resume_key) {
                    protected.insert(meta);
                }
                for item in &active.items {
                    protected.insert(resume::part_path_for_item(
                        &destination,
                        &item.relative_path,
                    ));
                }
            }
        }
        let scan_dir = destination.clone();
        tokio::task::spawn_blocking(move || resume::cleanup_partials(&scan_dir, &protected))
            .await
            .context("cleaning up partial transfer files")
    }

    /// Charge one inbound pairing attempt to `remote` and report whether it is
    /// still inside its budget.
    ///
    /// Called before a request is queued, so a throttled peer never allocates a
    /// decision channel and never produces a sheet. The map is pruned when it
    /// reaches its cap, so a spray of random endpoint ids cannot grow it.
    fn allow_pair_attempt(&self, remote: &str) -> bool {
        let Ok(mut attempts) = self.pair_attempts.lock() else {
            return false;
        };
        let now = Instant::now();
        if attempts.len() >= PAIR_ATTEMPT_TRACKED {
            attempts.retain(|_, entry| {
                entry
                    .window_start
                    .is_some_and(|start| now.duration_since(start) < PAIR_ATTEMPT_WINDOW)
            });
        }
        let entry = attempts.entry(remote.to_string()).or_default();
        match entry.window_start {
            Some(start) if now.duration_since(start) < PAIR_ATTEMPT_WINDOW => {
                entry.count = entry.count.saturating_add(1);
                entry.count <= PAIR_ATTEMPT_LIMIT
            }
            _ => {
                entry.window_start = Some(now);
                entry.count = 1;
                true
            }
        }
    }

    /// Answer a pending inbound pairing request. Fails when the request already
    /// timed out (60 s) or was answered twice.
    pub fn resolve_pair_request(&self, request_id: &str, approve: bool) -> Result<()> {
        let pending = self
            .pending_pairs
            .lock()
            .map_err(|_| anyhow!("pairing registry is poisoned"))?
            .remove(request_id)
            .ok_or_else(|| anyhow!("pairing request {request_id} is no longer pending"))?;

        pending
            .decision
            .send(approve)
            .map_err(|_| anyhow!("pairing request {request_id} expired"))
    }

    /// Track a spawned transfer task so [`AppState::cancel_transfer`] can find
    /// it. The spawner registers immediately; the task removes its own entry
    /// when it finishes.
    pub fn register_transfer(&self, transfer_id: String, transfer: ActiveTransfer) {
        match self.transfers.lock() {
            Ok(mut map) => {
                map.insert(transfer_id, transfer);
            }
            Err(_) => eprintln!("opendrop: transfer registry is poisoned"),
        }
    }

    /// Drop a finished transfer from the registry (no-op if already removed,
    /// e.g. because it was cancelled).
    pub fn finish_transfer(&self, transfer_id: &str) {
        let _ = self.transfers.lock().map(|mut map| map.remove(transfer_id));
        // A task that ended without a terminal event must still stop counting
        // towards the aggregate menu-bar title.
        if let Ok(mut progress) = self.progress.lock() {
            progress.remove(transfer_id);
        }
        self.refresh_system_status();
    }

    /// Fold one progress event into the aggregate used by the system UI.
    fn note_progress(&self, event: &TransferProgressEvent) {
        if let Ok(mut map) = self.progress.lock() {
            if is_terminal_status(&event.status) {
                map.remove(&event.transfer_id);
            } else {
                map.insert(
                    event.transfer_id.clone(),
                    (event.bytes_transferred, event.total_bytes),
                );
            }
        }
        self.refresh_system_status();
    }

    /// Push the current aggregate to the macOS menu bar and Dock badge. Cheap
    /// (two platform calls) and a no-op on every other platform.
    fn refresh_system_status(&self) {
        let (active, done, total) = self
            .progress
            .lock()
            .map(|map| {
                (
                    map.len(),
                    map.values().map(|(done, _)| *done).sum::<u64>(),
                    map.values().map(|(_, total)| *total).sum::<u64>(),
                )
            })
            .unwrap_or((0, 0, 0));
        update_system_status(&self.app, active, done, total);
    }

    /// Fill in the file list once a send has finished hashing/importing, so a
    /// later cancellation records meaningful history.
    pub fn update_transfer_details(
        &self,
        transfer_id: &str,
        items: Vec<TransferItem>,
        total_size: u64,
    ) {
        if let Ok(mut map) = self.transfers.lock()
            && let Some(active) = map.get_mut(transfer_id)
        {
            active.items = items;
            active.total_size = total_size;
        }
    }

    /// Abort an in-flight send or receive: stop the task, delete any Android
    /// staging copies, emit a terminal progress update and persist the outcome.
    pub async fn cancel_transfer(&self, transfer_id: &str) -> Result<()> {
        let active = self
            .transfers
            .lock()
            .map_err(|_| anyhow!("transfer registry is poisoned"))?
            .remove(transfer_id)
            .ok_or_else(|| anyhow!("transfer {transfer_id} is no longer active"))?;

        // Tell the peer before dropping the stream so it aborts now instead of
        // waiting out `TRANSFER_IDLE_TIMEOUT` and reporting a stall.
        if let Some(stream) = active.control.lock().await.as_mut() {
            let notice = ControlMessage::TransferFailed {
                transfer_id: transfer_id.to_string(),
                error: "Cancelled by peer".into(),
            };
            let _ = timeout(Duration::from_secs(1), write_message(stream, &notice)).await;
        }

        active.abort.abort();

        if active.direction == "send" {
            cleanup_staged_sources(self, &active.staged_paths);
        } else if active.direction == "receive" {
            // An explicit cancel must not leave a resumable `.part` behind: the
            // user asked for the transfer to stop, not to continue later.
            let destination = self.download_dir().await;
            resume::cleanup_best_effort(&destination, &active.resume_key, &active.items).await;
        }

        emit_progress(
            self,
            TransferProgressEvent {
                transfer_id: transfer_id.to_string(),
                direction: active.direction.clone(),
                peer_name: active.peer_name.clone(),
                item_count: active.items.len(),
                file_name: items_label(&active.items),
                bytes_transferred: 0,
                total_bytes: active.total_size,
                speed_bps: 0,
                connection_type: "unknown".into(),
                status: "cancelled".into(),
                error: None,
            },
        );

        record_transfer(
            self,
            TransferRecord {
                transfer_id: transfer_id.to_string(),
                direction: active.direction,
                peer_name: active.peer_name,
                items: active.items,
                total_size: active.total_size,
                saved_path: None,
                saved_paths: Vec::new(),
                status: "cancelled".into(),
                timestamp: now_millis(),
            },
        )
        .await;

        Ok(())
    }

    /// Destination directory for incoming files.
    ///
    /// Always absolute: `iroh-blobs` refuses relative export targets, and a
    /// relative path in settings would otherwise resolve against the process
    /// working directory instead of the app data directory.
    pub async fn download_dir(&self) -> PathBuf {
        let settings = self.storage.settings().await;
        let configured = settings
            .download_dir
            .map(PathBuf::from)
            .filter(|path| !path.as_os_str().is_empty())
            .map(expand_home);

        let path = configured
            .or_else(dirs::download_dir)
            .unwrap_or_else(|| self.data_dir.join("Downloads"));

        if path.is_absolute() {
            path
        } else {
            self.data_dir.join(path)
        }
    }
}

/// Expand a leading `~` so settings can store a portable home-relative path.
fn expand_home(path: PathBuf) -> PathBuf {
    let Some(text) = path.to_str() else {
        return path;
    };
    let Some(home) = dirs::home_dir() else {
        return path;
    };
    if text == "~" {
        return home;
    }
    match text.strip_prefix("~/") {
        Some(rest) => home.join(rest),
        None => path,
    }
}

/// Start the endpoint, disk store, protocol router and mDNS discovery.
pub async fn initialize(app: AppHandle) -> Result<Arc<AppState>> {
    use tauri::Manager;

    let data_dir = app
        .path()
        .app_data_dir()
        .context("Tauri did not provide an app data directory")?;
    let cache_dir = app
        .path()
        .app_cache_dir()
        .context("Tauri did not provide an app cache directory")?
        .join("blobs");

    std::fs::create_dir_all(&data_dir)
        .with_context(|| format!("creating {}", data_dir.display()))?;
    std::fs::create_dir_all(&cache_dir)
        .with_context(|| format!("creating {}", cache_dir.display()))?;

    let secret_key = crate::storage::load_or_create_secret_key(&data_dir)?;
    let storage = Storage::load(data_dir.clone()).await?;
    let settings = storage.settings().await;

    let address_lookup = MemoryLookup::new();
    // A pairing stream stays open while both humans compare the 4-digit SAS, so
    // the stock QUIC idle timeout (30 s) could close it mid-approval and reach
    // the UI as "connection lost". `transport` keeps the connection and every
    // path alive for longer than that window.
    let transport = crate::transport::build(CONGESTION_CONTROLLER)
        .context("building the QUIC transport configuration")?;
    // Relay fallback is always on: two devices behind symmetric NATs or on
    // different networks still connect through the public iroh relays. It used
    // to be a user toggle, but a stalled "connecting forever" transfer is a
    // worse outcome than the extra hop, so it is not configurable any more.
    let builder = Endpoint::builder(presets::N0)
        .secret_key(secret_key)
        .address_lookup(address_lookup.clone())
        .transport_config(transport);
    let endpoint = builder.bind().await.context("binding iroh endpoint")?;

    // `FsStore::load` leaves garbage collection disabled. Enable a periodic
    // sweep so the cache copy of a completed transfer is reclaimed once its
    // temp tags are released, instead of growing forever on mobile devices.
    //
    // The interval is deliberately long. A sweep unlinks blobs with no live
    // reference, and iroh-blobs does not reference data that is still being
    // written, so a sweep landing in the middle of a big download can delete
    // the partial file underneath it. Thirty minutes keeps a multi-gigabyte
    // transfer well clear of the window; the receive path additionally holds a
    // batch open for its whole life.
    let blob_options = Options {
        gc: Some(GcConfig {
            interval: Duration::from_secs(30 * 60),
            add_protected: None,
        }),
        ..Options::new(&cache_dir)
    };
    let fs_store = FsStore::load_with_opts(cache_dir.join("blobs.db"), blob_options)
        .await
        .with_context(|| format!("opening blob store at {}", cache_dir.display()))?;
    let store: Store = fs_store.into();
    let clipboard_history_path = data_dir.join("clipboard-history.json");
    let phone_notifications_path = data_dir.join("phone-notifications.json");
    let notification_outbox_path = data_dir.join("notification-outbox.json");
    let android_clipboard_pending_path = data_dir.join("android-clipboard-pending.json");
    let hash_cache = crate::hash_cache::HashCache::load(&data_dir);

    // Bind the manual-connect probe before the state exists so the advertised
    // address in the UI always points at a live listener.
    let (probe_listener, probe_port) = crate::manual::bind_probe_listener().await?;

    let state = Arc::new(AppState {
        app: app.clone(),
        data_dir,
        endpoint,
        store,
        hash_cache,
        blob_data_dir: cache_dir.join("data"),
        warm_tags: Mutex::new(HashMap::new()),
        downloader: OnceLock::new(),
        storage,
        address_lookup,
        lan_peers: RwLock::new(HashMap::new()),
        manual_peers: RwLock::new(HashMap::new()),
        online_peers: RwLock::new(HashMap::new()),
        probe_port,
        discovery: discovery::DiscoveryStatus::new(),
        router: OnceLock::new(),
        pending_offers: Mutex::new(HashMap::new()),
        pending_pairs: Mutex::new(HashMap::new()),
        pair_attempts: Mutex::new(HashMap::new()),
        transfers: Mutex::new(HashMap::new()),
        progress: Mutex::new(HashMap::new()),
        staged_refs: Mutex::new(HashMap::new()),
        settings_writes: TokioMutex::new(()),
        last_clipboard_hash: Mutex::new(None),
        last_applied_remote_hash: Mutex::new(None),
        // Opt-in: nothing is captured until the frontend restores the user's
        // localStorage preference and calls `set_live_clipboard_sync`.
        live_clipboard: AtomicBool::new(false),
        clipboard_all_peers: AtomicBool::new(false),
        phone_notifications: Mutex::new(VecDeque::new()),
        phone_notifications_path,
        phone_notifications_write: Mutex::new(()),
        notification_outbox: Mutex::new(VecDeque::new()),
        notification_outbox_path,
        notification_outbox_write: Mutex::new(()),
        notification_inflight: Mutex::new(HashSet::new()),
        notification_outbox_wake: Notify::new(),
        android_clipboard_pending: Mutex::new(VecDeque::new()),
        android_clipboard_pending_path,
        clipboard_wake: Notify::new(),
        clipboard_log: Mutex::new(VecDeque::new()),
        clipboard_history_path,
        persist_clipboard: AtomicBool::new(false),
        clipboard_ttl: AtomicU64::new(u64::from(settings.clipboard_history_ttl_hours)),
        clipboard_write: Arc::new(TokioMutex::new(())),
        clipboard_write_ticket: Arc::new(AtomicU64::new(0)),
    });

    let router = Router::builder(state.endpoint.clone())
        .accept(
            CONTROL_ALPN,
            ControlHandler {
                state: state.clone(),
            },
        )
        .accept(iroh_blobs::ALPN, BlobsProtocol::new(&state.store, None))
        .spawn();
    let _ = state.router.set(router);

    // Direct-connect support: keep the probe listener alive for the process and
    // repopulate the saved manual endpoints so a campus/enterprise network that
    // drops multicast still shows the peers after a restart.
    crate::manual::load_saved_peers(&state).await;
    crate::manual::start_probe_listener(state.clone(), probe_listener);
    crate::manual::reconnect_saved(state.clone());

    // Fire-and-forget: Android frequently blocks mDNS multicast sockets, and a
    // discovery failure must never abort setup and take the WebView down with
    // it. `discovery::start` spawns its own task and only logs failures.
    discovery::start(state.clone());
    spawn_presence_probes(state.clone());

    // Android has no background clipboard polling: the Kotlin shell pushes
    // clips from focus changes and the Quick Settings tile instead. Desktop
    // polls the OS clipboard because no cross-platform change notification
    // exists that arboard can subscribe to.
    #[cfg(not(target_os = "android"))]
    spawn_clipboard_watcher(state.clone());

    // Restore the persisted Activity feed, durable notification outbox and any
    // clipboard text that arrived on Android while the WebView was gone.
    let saved_feed = read_phone_notifications_file(&state.phone_notifications_path);
    state.restore_phone_notifications(saved_feed);
    let saved_outbox = read_notification_outbox_file(&state.notification_outbox_path, now_millis());
    state.restore_notification_outbox(saved_outbox);
    let saved_pending_clips =
        read_pending_android_clipboard_file(&state.android_clipboard_pending_path, now_millis());
    state.restore_pending_android_clipboard(saved_pending_clips);
    // Rewrite both queues once so expired entries loaded from disk are purged
    // immediately (and empty outbox/pending-clipboard files are removed).
    if state.notification_outbox_path.exists()
        && let Ok(_guard) = state.notification_outbox_write.lock()
    {
        state.persist_notification_outbox_locked();
    }
    if state.android_clipboard_pending_path.exists() {
        state.write_android_clipboard_pending();
    }
    spawn_notification_outbox(state.clone());
    #[cfg(target_os = "android")]
    crate::android_bridge::attach_app_state(&state);

    // Opt-in clipboard history: restore the last snapshot, drop entries past
    // the retention window, or remove a file left behind after the setting was
    // switched off (or never enabled).
    state.clipboard_ttl.store(
        u64::from(settings.clipboard_history_ttl_hours),
        Ordering::Relaxed,
    );
    if settings.clipboard_history_persist {
        state.persist_clipboard.store(true, Ordering::Relaxed);
        let entries = read_clipboard_file(&state.clipboard_history_path);
        state.restore_clipboard(entries);
        if state.prune_clipboard() {
            state.schedule_clipboard_write();
        }
    } else {
        let _ = remove_clipboard_file(&state.clipboard_history_path);
    }
    spawn_clipboard_expiry(state.clone());
    crate::set_engine_active(true);

    Ok(state)
}

/// Best-effort graceful shutdown, called on application exit.
pub async fn shutdown(state: &AppState) {
    crate::set_engine_active(false);
    if let Some(router) = state.router.get() {
        let _ = router.shutdown().await;
    }
}

// ---------------------------------------------------------------------------
// Control protocol
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum ControlMessage {
    PairRequest {
        endpoint_id: String,
        name: String,
        os: String,
    },
    PairAck {
        endpoint_id: String,
        name: String,
        os: String,
        accepted: bool,
    },
    Offer {
        offer: TransferOffer,
    },
    OfferResponse {
        transfer_id: String,
        accepted: bool,
        /// Bytes the receiver already holds in durable `.part` files. A retry
        /// resumes from here instead of restarting at zero.
        #[serde(default)]
        resume_offset: u64,
    },
    TransferProgress {
        transfer_id: String,
        bytes_transferred: u64,
        total_bytes: u64,
        speed_bps: u64,
    },
    TransferComplete {
        transfer_id: String,
    },
    TransferFailed {
        transfer_id: String,
        error: String,
    },
    /// A clipboard value pushed automatically between paired devices.
    ClipboardSync {
        clip_id: String,
        text: String,
        /// Lowercase hex SHA-256 of `text`, used to suppress echo loops.
        sha256: String,
        origin_id: String,
        timestamp: u64,
    },
    /// One Android notification mirrored to a paired desktop.
    PhoneNotification {
        notification: PhoneNotification,
    },
    /// Presence probe; a running peer answers with [`ControlMessage::PresencePong`].
    PresencePing,
    PresencePong,
}

#[derive(Clone)]
struct ControlHandler {
    state: Arc<AppState>,
}

impl std::fmt::Debug for ControlHandler {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ControlHandler")
            .field("endpoint_id", &self.state.endpoint_id())
            .finish()
    }
}

impl ProtocolHandler for ControlHandler {
    async fn accept(&self, connection: Connection) -> std::result::Result<(), AcceptError> {
        if let Err(err) = self.handle(connection).await {
            eprintln!("opendrop: control connection failed: {err:#}");
        }
        Ok(())
    }
}

impl ControlHandler {
    /// Refuse a pairing request and finish the stream, so the initiator reads a
    /// clean "declined" instead of a dropped connection.
    async fn refuse_pair(&self, send: &mut SendStream) -> Result<()> {
        let identity = self.state.identity().await;
        write_message(
            send,
            &ControlMessage::PairAck {
                endpoint_id: identity.endpoint_id,
                name: identity.device_name,
                os: identity.os,
                accepted: false,
            },
        )
        .await?;
        let _ = send.finish();
        Ok(())
    }

    async fn handle(&self, connection: Connection) -> Result<()> {
        let remote = connection.remote_id();
        let (mut send, mut recv) = timeout(CONTROL_OPEN_TIMEOUT, connection.accept_bi())
            .await
            .context("peer opened no control stream")??;

        let message: ControlMessage = timeout(CONTROL_OPEN_TIMEOUT, read_message(&mut recv))
            .await
            .context("peer sent no control message")??;

        let remote_id = remote.to_string();
        if self.state.storage.is_paired(&remote_id).await
            && self.state.note_peer_online(&remote_id).await
        {
            self.state.broadcast_peers().await;
        }

        match message {
            ControlMessage::PairRequest {
                endpoint_id,
                name,
                os,
            } => {
                let claimed: EndpointId = endpoint_id
                    .parse()
                    .context("pair request carried an invalid endpoint id")?;
                if claimed != remote {
                    bail!("pair request endpoint id does not match the authenticated peer");
                }

                // Per-peer throttle before anything is allocated. The global
                // queue cap alone only makes a spammer wait out the
                // confirmation timeout before repeating.
                if !self.state.allow_pair_attempt(&remote.to_string()) {
                    return self.refuse_pair(&mut send).await;
                }

                // Never pair silently: both humans see the same 4-digit code
                // and this device must approve explicitly.
                let request_id = Uuid::new_v4().to_string();
                let sas_code =
                    compute_sas_code(&self.state.endpoint_id().to_string(), &remote.to_string());

                // Refuse beyond the queue cap instead of stacking sheets the
                // user will never reach.
                let (queue_len, first_pending) = self
                    .state
                    .pending_pairs
                    .lock()
                    .map(|map| (map.len(), map.is_empty()))
                    .map_err(|_| anyhow!("pairing registry is poisoned"))?;
                if queue_len >= MAX_PENDING_PAIRS {
                    return self.refuse_pair(&mut send).await;
                }

                let (decision_tx, decision_rx) = oneshot::channel();
                match self.state.pending_pairs.lock() {
                    Ok(mut map) => {
                        map.insert(
                            request_id.clone(),
                            PendingPair {
                                decision: decision_tx,
                            },
                        );
                    }
                    Err(_) => bail!("pairing registry is poisoned"),
                }

                let _ = self.state.app.emit(
                    "incoming-pair-request",
                    PairRequestEvent {
                        request_id: request_id.clone(),
                        endpoint_id: remote.to_string(),
                        name: name.clone(),
                        os: os.clone(),
                        sas_code,
                    },
                );
                // A window hidden in the tray must surface the approval sheet,
                // but only for the first queued request and only for a peer
                // already trusted: an unpaired endpoint must never be able to
                // pull the app in front of whatever the user is doing.
                if first_pending && self.state.storage.is_paired(&remote.to_string()).await {
                    crate::reveal_window(&self.state.app);
                }

                let approved = match timeout(PAIR_CONFIRM_TIMEOUT, decision_rx).await {
                    Ok(Ok(approved)) => approved,
                    _ => false,
                };
                // `resolve_pair_request` removes the entry; this covers the
                // timeout and client-disconnect paths.
                let _ = self
                    .state
                    .pending_pairs
                    .lock()
                    .map(|mut map| map.remove(&request_id));

                let identity = self.state.identity().await;
                if !approved {
                    return self.refuse_pair(&mut send).await;
                }

                if let Err(err) = self
                    .state
                    .storage
                    .add_paired_peer(&remote.to_string(), &name, &os, None)
                    .await
                {
                    eprintln!("opendrop: failed to persist incoming pair request: {err:#}");
                }
                self.state.note_peer_online(&remote_id).await;

                write_message(
                    &mut send,
                    &ControlMessage::PairAck {
                        endpoint_id: identity.endpoint_id,
                        name: identity.device_name,
                        os: identity.os,
                        accepted: true,
                    },
                )
                .await?;
                let _ = send.finish();
                // Keep the connection and stream alive briefly so initiator reads PairAck cleanly
                tokio::time::sleep(Duration::from_millis(150)).await;
                self.state.broadcast_peers().await;
                let _ = self.state.app.emit("peer-paired", name);
            }
            ControlMessage::Offer { offer } => {
                self.handle_offer(connection.clone(), send, offer).await?;
            }
            ControlMessage::ClipboardSync {
                clip_id,
                text,
                sha256,
                origin_id,
                timestamp,
            } => {
                // Authenticate before trusting: an unpaired endpoint must not
                // be able to claim a paired device's id and slip past the
                // trust check below.
                let claimed: EndpointId = origin_id
                    .parse()
                    .context("clipboard sync carried an invalid origin id")?;
                if claimed != remote {
                    bail!("clipboard sync origin id does not match the authenticated peer");
                }

                // Clipboard sync writes straight into the OS clipboard with no
                // prompt, so it is paired-only by default. The broad scope opts
                // into also accepting a currently discovered LAN peer; the id
                // is already authenticated by iroh either way.
                if !self.state.allows_clipboard_sync_from(&origin_id).await {
                    let err = anyhow!(
                        "clipboard sync is only accepted from paired or discovered peers ({origin_id})"
                    );
                    let _ = write_message(
                        &mut send,
                        &ControlMessage::TransferFailed {
                            transfer_id: clip_id.clone(),
                            error: err.to_string(),
                        },
                    )
                    .await;
                    let _ = send.finish();
                    return Ok(());
                }

                let settings = self.state.storage.settings().await;
                // `note_clipboard_hash` both dedupes and records the hash, so
                // the watcher will not echo the clip this device just wrote.
                let fresh = settings.clipboard_sync
                    && clipboard_payload_ok(&text)
                    && self.state.note_clipboard_hash(&sha256);

                if fresh {
                    // Record the remote digest before the clipboard write so the
                    // next poll (or Android focus event) can recognise it even
                    // if the platform's clipboard event arrives first.
                    self.state.note_applied_remote_hash(&sha256);
                    if let Err(err) = write_local_clipboard(&self.state, &text).await {
                        eprintln!("opendrop: could not write the synced clipboard: {err:#}");
                    }
                    self.state.record_clipboard(
                        ClipboardDirection::Received,
                        &text,
                        Some(&origin_id),
                    );
                    let _ = self.state.app.emit(
                        "clipboard-synced",
                        ClipboardSyncedEvent {
                            text,
                            origin_id,
                            timestamp,
                        },
                    );
                }

                let _ = write_message(
                    &mut send,
                    &ControlMessage::TransferComplete {
                        transfer_id: clip_id,
                    },
                )
                .await;
                let _ = send.finish();
            }
            ControlMessage::PhoneNotification { notification } => {
                let sender_id = remote.to_string();
                let paired = self.state.storage.is_paired(&sender_id).await;
                if let Err(err) = ensure_paired_for_sync(paired, &sender_id) {
                    let _ = write_message(
                        &mut send,
                        &ControlMessage::TransferFailed {
                            transfer_id: notification.id.clone(),
                            error: err.to_string(),
                        },
                    )
                    .await;
                    let _ = send.finish();
                    return Ok(());
                }

                let settings = self.state.storage.settings().await;
                let muted = settings
                    .muted_notification_apps
                    .iter()
                    .any(|package| package == &notification.package_name);
                let notification = normalize_notification(notification);
                let notification_id = notification.id.clone();
                if settings.notification_sync
                    && !muted
                    && !(notification.title.is_empty() && notification.text.is_empty())
                {
                    self.state.record_phone_notification(notification.clone());
                    let _ = self
                        .state
                        .app
                        .emit("phone-notification", notification.clone());
                }

                let _ = write_message(
                    &mut send,
                    &ControlMessage::TransferComplete {
                        transfer_id: notification_id,
                    },
                )
                .await;
                let _ = send.finish();
            }
            ControlMessage::PresencePing => {
                let _ = write_message(&mut send, &ControlMessage::PresencePong).await;
                let _ = send.finish();
            }
            ControlMessage::PresencePong => {}
            other => bail!("unexpected control message: {}", message_name(&other)),
        }

        Ok(())
    }

    async fn handle_offer(
        &self,
        connection: Connection,
        mut send: SendStream,
        mut offer: TransferOffer,
    ) -> Result<()> {
        let remote = connection.remote_id();
        let claimed: EndpointId = offer
            .sender_id
            .parse()
            .context("offer carried an invalid sender id")?;
        if claimed != remote {
            bail!("offer sender id does not match the authenticated peer");
        }
        if offer.items.is_empty() {
            bail!("offer contained no files");
        }

        let settings = self.state.storage.settings().await;
        let trusted = self.state.storage.is_paired(&offer.sender_id).await;
        // A retry for the exact same sender + manifest may skip the approval
        // sheet, but only while the durable `.part` state that proves the
        // earlier approval still exists. Anything else is a fresh offer.
        // The resume key is only ever derived locally. It becomes a sidecar
        // *file name*, so honouring a peer-supplied value would hand the sender
        // a path-traversal primitive (`../../…`), and a forged one that matched
        // existing state would also skip the approval sheet below.
        let resume_key = resume::resume_key(&offer.sender_id, &offer.items);
        let destination = self.state.download_dir().await;
        let stored_meta = resume::load_meta(&destination, &resume_key, &offer.items).await;
        let has_resume_state = stored_meta.is_some();
        let resuming = offer.resume && has_resume_state;
        // Stat every manifested path off the async runtime: a 10k-file
        // selection on mobile flash must not stall control heartbeats or the
        // approval sheet while these lookups run.
        let conflict_dir = destination.clone();
        let conflict_items = offer.items.clone();
        offer.conflicts =
            tokio::task::spawn_blocking(move || find_conflicts(&conflict_dir, &conflict_items))
                .await
                .context("checking the download folder for conflicts")?;
        // A trusted sender still needs an explicit Replace/Keep/Skip choice if
        // the incoming names clash, so only skip the sheet when there is no
        // conflict (or when this is just resuming an already approved offer).
        let auto_accept =
            resuming || (settings.auto_accept_trusted && trusted && offer.conflicts.is_empty());
        offer.resume_key = resume_key.clone();

        // A peer chooses the transfer id, so a second offer reusing a live one
        // would overwrite the first pending decision channel: the sheet the
        // user answers could resolve a completely different transfer. Refuse
        // the duplicate instead of silently swapping the target.
        //
        // Only the first queued offer is allowed to steal focus; a flood of
        // offers must not yank the user out of whatever they were doing.
        let first_pending = {
            let pending = self
                .state
                .pending_offers
                .lock()
                .map_err(|_| anyhow!("pending-offer state is poisoned"))?;
            if pending.contains_key(&offer.transfer_id) {
                bail!(
                    "offer {} reuses the id of another pending offer",
                    offer.transfer_id
                );
            }
            pending.is_empty()
        };
        // A retry for a transfer that is already running from the same sender is
        // not a duplicate: answer it so the sender keeps reporting progress
        // instead of failing with "reuses the id of a running transfer". A retry
        // arrives while the first receiver attempt is still in its own backoff
        // loop, which is exactly when both sides must agree the transfer lives.
        // A different sender reusing the id is still refused.
        let running = self.state.transfers.lock().ok().and_then(|map| {
            map.get(&offer.transfer_id)
                .map(|active| active.sender_id == offer.sender_id)
        });
        match running {
            Some(true) => {
                let offset_dir = destination.clone();
                let offset_items = offer.items.clone();
                let resume_offset = tokio::task::spawn_blocking(move || {
                    resume::part_offset(&offset_dir, &offset_items)
                })
                .await
                .unwrap_or(0);
                write_message(
                    &mut send,
                    &ControlMessage::OfferResponse {
                        transfer_id: offer.transfer_id.clone(),
                        accepted: true,
                        resume_offset,
                    },
                )
                .await?;
                let _ = send.finish();
                return Ok(());
            }
            Some(false) => bail!(
                "offer {} reuses the id of a running transfer",
                offer.transfer_id
            ),
            None => {}
        }

        if let Err(err) = self
            .state
            .storage
            .upsert_peer_metadata(&offer.sender_id, &offer.sender_name, &offer.sender_os)
            .await
        {
            eprintln!("opendrop: failed to persist offer sender metadata: {err:#}");
        }
        self.state.broadcast_peers().await;

        // Paused receiving declines straight away: same outcome as a user
        // decline, without raising the approval sheet or auto-accepting.
        let declined = OfferDecision {
            accepted: false,
            conflict_policy: ConflictPolicy::Keep,
        };
        let decision = if settings.receiving_paused {
            declined
        } else if auto_accept {
            OfferDecision {
                accepted: true,
                conflict_policy: ConflictPolicy::Keep,
            }
        } else {
            let (decision_tx, decision_rx) = oneshot::channel();
            {
                let mut pending = self
                    .state
                    .pending_offers
                    .lock()
                    .map_err(|_| anyhow!("pending-offer state is poisoned"))?;
                pending.insert(
                    offer.transfer_id.clone(),
                    PendingOffer {
                        decision: decision_tx,
                    },
                );
            }

            let _ = self.state.app.emit("incoming-offer", offer.clone());
            // Surface a window hidden in the tray so the offer can be answered,
            // but only for the first in the queue.
            if first_pending {
                crate::reveal_window(&self.state.app);
            }

            match timeout(OFFER_DECISION_TIMEOUT, decision_rx).await {
                Ok(Ok(decision)) => decision,
                _ => {
                    let _ = self
                        .state
                        .pending_offers
                        .lock()
                        .map(|mut map| map.remove(&offer.transfer_id));
                    declined
                }
            }
        };
        let accepted = decision.accepted;
        let conflict_policy = decision.conflict_policy;

        // Bytes already durable in `.part` files, computed once off the async
        // runtime and reused by both the response and the receive task below.
        let durable = if accepted {
            let offset_dir = destination.clone();
            let offset_items = offer.items.clone();
            tokio::task::spawn_blocking(move || resume::part_offset(&offset_dir, &offset_items))
                .await
                .unwrap_or(0)
        } else {
            0
        };
        let resume_offset = if accepted {
            // A retry also knows the highest offset the previous attempt
            // acknowledged, even for bytes that are still only in the blob
            // store. Report the larger value so the sender resumes its progress
            // display instead of flashing back to zero.
            if resuming {
                stored_meta
                    .map(|meta| meta.last_acknowledged_offset)
                    .unwrap_or(durable)
                    .max(durable)
                    .min(offer.total_size)
            } else {
                durable
            }
        } else {
            0
        };
        write_message(
            &mut send,
            &ControlMessage::OfferResponse {
                transfer_id: offer.transfer_id.clone(),
                accepted,
                resume_offset,
            },
        )
        .await?;

        if !accepted {
            let _ = send.finish();
            emit_progress(
                &self.state,
                TransferProgressEvent {
                    transfer_id: offer.transfer_id.clone(),
                    direction: "receive".into(),
                    peer_name: offer.sender_name.clone(),
                    item_count: offer.items.len(),
                    file_name: offer_label(&offer),
                    bytes_transferred: 0,
                    total_bytes: offer.total_size,
                    speed_bps: 0,
                    connection_type: connection_type(&connection),
                    status: "declined".into(),
                    error: None,
                },
            );
            record_transfer(
                &self.state,
                TransferRecord {
                    transfer_id: offer.transfer_id.clone(),
                    direction: "receive".into(),
                    peer_name: offer.sender_name.clone(),
                    items: offer.items.clone(),
                    total_size: offer.total_size,
                    saved_path: None,
                    saved_paths: Vec::new(),
                    status: "declined".into(),
                    timestamp: now_millis(),
                },
            )
            .await;
            return Ok(());
        }

        // Run the receive in its own task so the UI can abort it. The task
        // reports its own terminal state; cancellation is reported by
        // `AppState::cancel_transfer`.
        let task_state = self.state.clone();
        let task_offer = offer.clone();
        let task_connection = connection.clone();
        let task_handler = ControlHandler {
            state: self.state.clone(),
        };
        let control: ControlStream = Arc::new(TokioMutex::new(Some(send)));

        let task_control = control.clone();
        let task = tokio::spawn(async move {
            match task_handler
                .receive_transfer(
                    &task_connection,
                    &task_control,
                    &task_offer,
                    conflict_policy,
                    durable,
                )
                .await
            {
                Ok(saved) => {
                    let _ = send_control(
                        &task_control,
                        &ControlMessage::TransferComplete {
                            transfer_id: task_offer.transfer_id.clone(),
                        },
                    )
                    .await;
                    record_transfer(
                        &task_state,
                        TransferRecord {
                            transfer_id: task_offer.transfer_id.clone(),
                            direction: "receive".into(),
                            peer_name: task_offer.sender_name.clone(),
                            items: task_offer.items.clone(),
                            total_size: task_offer.total_size,
                            saved_path: saved.saved_path,
                            saved_paths: saved.saved_paths,
                            status: "completed".into(),
                            timestamp: now_millis(),
                        },
                    )
                    .await;
                    // Persist history first: the Android shell reacts to this
                    // terminal event by looking the record up and mirroring its
                    // saved_paths, which used to race the write and poll.
                    emit_progress(
                        &task_state,
                        TransferProgressEvent {
                            transfer_id: task_offer.transfer_id.clone(),
                            direction: "receive".into(),
                            peer_name: task_offer.sender_name.clone(),
                            item_count: task_offer.items.len(),
                            file_name: offer_label(&task_offer),
                            bytes_transferred: task_offer.total_size,
                            total_bytes: task_offer.total_size,
                            speed_bps: 0,
                            connection_type: connection_type(&task_connection),
                            status: "completed".into(),
                            error: None,
                        },
                    );
                }
                Err(err) => {
                    let message = format!("{err:#}");
                    eprintln!("opendrop: receive failed: {message}");
                    let _ = send_control(
                        &task_control,
                        &ControlMessage::TransferFailed {
                            transfer_id: task_offer.transfer_id.clone(),
                            error: message.clone(),
                        },
                    )
                    .await;
                    emit_progress(
                        &task_state,
                        TransferProgressEvent {
                            transfer_id: task_offer.transfer_id.clone(),
                            direction: "receive".into(),
                            peer_name: task_offer.sender_name.clone(),
                            item_count: task_offer.items.len(),
                            file_name: offer_label(&task_offer),
                            bytes_transferred: 0,
                            total_bytes: task_offer.total_size,
                            speed_bps: 0,
                            connection_type: connection_type(&task_connection),
                            status: "failed".into(),
                            error: Some(message),
                        },
                    );
                    record_transfer(
                        &task_state,
                        TransferRecord {
                            transfer_id: task_offer.transfer_id.clone(),
                            direction: "receive".into(),
                            peer_name: task_offer.sender_name.clone(),
                            items: task_offer.items.clone(),
                            total_size: task_offer.total_size,
                            saved_path: None,
                            saved_paths: Vec::new(),
                            status: "failed".into(),
                            timestamp: now_millis(),
                        },
                    )
                    .await;
                }
            }
            finish_control(&task_control).await;
        });

        // Kept outside the registry entry: `cancel_transfer` takes that copy,
        // and a panicking task still needs a way to tell the peer.
        let notify_control = control.clone();
        self.state.register_transfer(
            offer.transfer_id.clone(),
            ActiveTransfer::receive(
                task.abort_handle(),
                offer.sender_name.clone(),
                offer.items.clone(),
                offer.total_size,
                control,
                resume_key,
                offer.sender_id.clone(),
            ),
        );

        // A panic inside the task skips its own reporting, so the sender would
        // otherwise wait out `TRANSFER_IDLE_TIMEOUT` and this device would keep
        // no history entry. A cancelled task needs nothing here: `cancel_transfer`
        // already removed the entry, reported the cancellation and persisted it,
        // and re-recording would only replace that record with a failure.
        if let Err(err) = task.await
            && !err.is_cancelled()
        {
            eprintln!(
                "opendrop: receive task for {} ended unexpectedly: {err}",
                offer.transfer_id
            );
            let failure = "the receiving device stopped the transfer unexpectedly".to_string();
            let conn_type = connection_type(&connection);
            let _ = send_control(
                &notify_control,
                &ControlMessage::TransferFailed {
                    transfer_id: offer.transfer_id.clone(),
                    error: failure.clone(),
                },
            )
            .await;
            finish_control(&notify_control).await;
            connection.close(0u32.into(), b"receiver-stopped");
            emit_progress(
                &self.state,
                TransferProgressEvent {
                    transfer_id: offer.transfer_id.clone(),
                    direction: "receive".into(),
                    peer_name: offer.sender_name.clone(),
                    item_count: offer.items.len(),
                    file_name: offer_label(&offer),
                    bytes_transferred: 0,
                    total_bytes: offer.total_size,
                    speed_bps: 0,
                    connection_type: conn_type,
                    status: "failed".into(),
                    error: Some(failure),
                },
            );
            record_transfer(
                &self.state,
                TransferRecord {
                    transfer_id: offer.transfer_id.clone(),
                    direction: "receive".into(),
                    peer_name: offer.sender_name.clone(),
                    items: offer.items.clone(),
                    total_size: offer.total_size,
                    saved_path: None,
                    saved_paths: Vec::new(),
                    status: "failed".into(),
                    timestamp: now_millis(),
                },
            )
            .await;
        }
        // A cancelled task was already removed by `cancel_transfer`.
        self.state.finish_transfer(&offer.transfer_id);

        Ok(())
    }

    async fn receive_transfer(
        &self,
        connection: &Connection,
        control: &ControlStream,
        offer: &TransferOffer,
        conflict_policy: ConflictPolicy,
        resume_offset: u64,
    ) -> Result<ReceivedFiles> {
        let timing_start = Instant::now();
        let ticket: BlobTicket = offer
            .ticket
            .parse()
            .map_err(|err| anyhow!("invalid transfer ticket: {err}"))?;
        let sender: EndpointId = offer
            .sender_id
            .parse()
            .context("invalid sender endpoint id")?;
        // The payload must come from the peer that made the offer; otherwise a
        // ticket could point this device at an unrelated endpoint.
        verify_ticket_sender(ticket.addr().id, sender)?;
        let request = ticket.hash_and_format();

        // The ticket carries the sender's current direct addresses and relay
        // URL. Register them so the download can use the LAN path immediately
        // instead of waiting for DNS/Pkarr to converge.
        self.state
            .address_lookup
            .add_endpoint_info(ticket.addr().clone());

        let destination = self.state.download_dir().await;
        tokio::fs::create_dir_all(&destination)
            .await
            .with_context(|| format!("creating download dir {}", destination.display()))?;

        // Refuse a transfer that cannot fit rather than filling the device and
        // failing halfway through. The total is peer-supplied, but a wrong
        // value only costs the sender a failed transfer: the manifest check
        // still runs before anything is written outside the blob store.
        let space_dir = destination.clone();
        if let Ok(Ok(available)) =
            tokio::task::spawn_blocking(move || fs2::available_space(&space_dir)).await
            && offer.total_size.saturating_add(FREE_SPACE_HEADROOM) > available
        {
            bail!(
                "not enough free space in {}: the transfer needs {} but only {} is available",
                destination.display(),
                offer.total_size,
                available
            );
        }

        let label = offer_label(offer);
        let conn_type = connection_type(connection);
        let resume_key = resume::resume_key(&offer.sender_id, &offer.items);

        // `resume_offset` is the durable `.part` byte count the offer handler
        // already computed and reported to the sender in its response.
        let meta = resume::ResumeMeta {
            version: 1,
            resume_key: resume_key.clone(),
            transfer_id: offer.transfer_id.clone(),
            sender_id: offer.sender_id.clone(),
            total_size: offer.total_size,
            last_acknowledged_offset: resume_offset,
            items: offer.items.clone(),
            collection_hash: ticket.hash().to_hex().to_string(),
            created_at: now_millis(),
            updated_at: now_millis(),
        };
        resume::save_meta(&destination, &meta)
            .await
            .context("saving receive resume state")?;

        emit_progress(
            &self.state,
            TransferProgressEvent {
                transfer_id: offer.transfer_id.clone(),
                direction: "receive".into(),
                peer_name: offer.sender_name.clone(),
                item_count: offer.items.len(),
                file_name: label.clone(),
                bytes_transferred: resume_offset,
                total_bytes: offer.total_size,
                speed_bps: 0,
                connection_type: conn_type.clone(),
                status: "transferring".into(),
                error: None,
            },
        );

        let downloader = self.state.downloader();
        let mut last_time = Instant::now();
        let mut last_bytes = resume_offset;
        let mut highest = resume_offset;
        let total = offer.total_size.max(1);
        let mut checkpoint_at = Instant::now();
        let mut meta = meta;

        // Retry the transport, not the verification. Each new downloader stream
        // asks the sender only for ranges the store is still missing, so the
        // interrupted bytes are never fetched twice.
        let mut attempt = 0u32;
        loop {
            let result: Result<()> = async {
                // Open a batch for the download. GC only sees references, and a
                // partially written blob has none yet, so without this a sweep
                // landing mid-transfer can unlink the data underneath it.
                let _batch = self
                    .state
                    .store
                    .batch()
                    .await
                    .context("opening a blob batch for the download")?;
                let _pin = self
                    .state
                    .store
                    .tags()
                    .temp_tag(request)
                    .await
                    .context("pinning incoming collection")?;
                let mut stream = downloader
                    .download(request, Shuffled::new(vec![sender]))
                    .stream()
                    .await
                    .context("starting collection download")?;

                while let Some(item) = stream.next().await {
                    match item {
                        iroh_blobs::api::downloader::DownloadProgressItem::Progress(offset) => {
                            let now = Instant::now();
                            // A retried stream starts its counter over. Never
                            // move the bar backwards when that happens.
                            let done = offset.min(offer.total_size).max(highest);
                            highest = done;
                            if now.duration_since(last_time) >= PROGRESS_INTERVAL || done >= total {
                                let elapsed =
                                    now.duration_since(last_time).as_secs_f64().max(0.001);
                                let speed =
                                    ((done.saturating_sub(last_bytes)) as f64 / elapsed) as u64;
                                last_time = now;
                                last_bytes = done;

                                emit_progress(
                                    &self.state,
                                    TransferProgressEvent {
                                        transfer_id: offer.transfer_id.clone(),
                                        direction: "receive".into(),
                                        peer_name: offer.sender_name.clone(),
                                        item_count: offer.items.len(),
                                        file_name: label.clone(),
                                        bytes_transferred: done,
                                        total_bytes: offer.total_size,
                                        speed_bps: speed,
                                        connection_type: conn_type.clone(),
                                        status: "transferring".into(),
                                        error: None,
                                    },
                                );
                                // Progress ticks are best effort. A control
                                // stream that is busy must never hold up the
                                // byte stream, so skip the tick instead of
                                // awaiting the lock.
                                if let Ok(mut guard) = control.try_lock()
                                    && let Some(stream) = guard.as_mut()
                                {
                                    let _ = write_message(
                                        stream,
                                        &ControlMessage::TransferProgress {
                                            transfer_id: offer.transfer_id.clone(),
                                            bytes_transferred: done,
                                            total_bytes: offer.total_size,
                                            speed_bps: speed,
                                        },
                                    )
                                    .await;
                                }

                                // Remember how far this attempt got. It is
                                // advisory until the file lands in a `.part`,
                                // but it lets a restarted app show a sensible
                                // percentage instead of zero.
                                if now.duration_since(checkpoint_at) >= RESUME_CHECKPOINT_INTERVAL {
                                    checkpoint_at = now;
                                    meta.last_acknowledged_offset = done.max(resume_offset);
                                    let _ = resume::save_meta(&destination, &meta).await;
                                }
                            }
                        }
                        iroh_blobs::api::downloader::DownloadProgressItem::Error(err) => {
                            return Err(anyhow!("download error: {err}"));
                        }
                        iroh_blobs::api::downloader::DownloadProgressItem::DownloadError => {
                            return Err(anyhow!("peer failed to provide the collection"));
                        }
                        _ => {}
                    }
                }
                Ok(())
            }
            .await;

            match result {
                Ok(()) => break,
                Err(err) if attempt < TRANSFER_MAX_RETRIES => {
                    attempt += 1;
                    let delay = retry_delay(attempt);
                    let percent = percent_of(highest, offer.total_size);
                    eprintln!(
                        "opendrop: receive interrupted ({err:#}); retry {attempt}/{TRANSFER_MAX_RETRIES} in {delay:?}"
                    );
                    meta.last_acknowledged_offset = highest.max(resume_offset);
                    let _ = resume::save_meta(&destination, &meta).await;
                    emit_progress(
                        &self.state,
                        TransferProgressEvent {
                            transfer_id: offer.transfer_id.clone(),
                            direction: "receive".into(),
                            peer_name: offer.sender_name.clone(),
                            item_count: offer.items.len(),
                            file_name: label.clone(),
                            bytes_transferred: highest.max(resume_offset),
                            total_bytes: offer.total_size,
                            speed_bps: 0,
                            connection_type: conn_type.clone(),
                            status: "reconnecting".into(),
                            error: Some(format!("Reconnecting & resuming from {percent}%…")),
                        },
                    );
                    tokio::time::sleep(delay).await;
                }
                Err(err) => {
                    return Err(err).with_context(|| {
                        format!(
                            "the transfer failed after {TRANSFER_MAX_RETRIES} retries; partial data is kept for the next attempt"
                        )
                    });
                }
            }
        }

        log_phase(&offer.transfer_id, "download", timing_start);

        // The temp tag created before the download keeps the collection and its
        // children protected until this function drops it after export.
        let collection = Collection::load(ticket.hash(), &self.state.store)
            .await
            .context("loading downloaded collection")?;

        // Verify the payload against the manifest the user approved before a
        // single byte is written outside the blob store, and remember each
        // verified blob's size so the export loop does not query it again.
        let store_ref = &self.state.store;
        let collection_entries: Vec<(String, Hash)> = collection
            .iter()
            .map(|(relative_name, hash)| (relative_name.to_string(), *hash))
            .collect();
        let status_results = stream::iter(collection_entries.into_iter().enumerate().map(
            |(index, (relative_name, hash))| async move {
                let relative = safe_relative_path(&relative_name)?;
                let size = match store_ref.blobs().status(hash).await {
                    Ok(BlobStatus::Complete { size }) => size,
                    _ => bail!("downloaded blob for {} is incomplete", relative.display()),
                };
                Ok::<_, anyhow::Error>((index, relative_name, relative, hash, size))
            },
        ))
        .buffer_unordered(VERIFY_CONCURRENCY)
        .collect::<Vec<_>>()
        .await;

        let mut verified = Vec::with_capacity(status_results.len());
        for outcome in status_results {
            verified.push(outcome?);
        }
        verified.sort_by_key(|(index, _, _, _, _)| *index);

        let mut entries: Vec<(PathBuf, Hash, u64)> = Vec::with_capacity(verified.len());
        let mut actual: Vec<(String, u64)> = Vec::with_capacity(verified.len());
        for (_, _, relative, hash, size) in verified {
            actual.push((manifest_name(&relative.to_string_lossy()), size));
            entries.push((relative, hash, size));
        }
        verify_offer_manifest(&offer.items, &actual, offer.total_size)?;
        log_phase(&offer.transfer_id, "verify", timing_start);

        // Phase 1: export every missing file to its `.part` path concurrently.
        // Keeping promotion (conflict check + `unique_path` + rename) serial in
        // phase 2 avoids any filename race while still saturating disk I/O for
        // multi-file transfers.
        enum StagedExport {
            AlreadyFinal(PathBuf),
            Skipped,
            PartReady { base: PathBuf, part: PathBuf },
        }

        let check_existing_final = conflict_policy != ConflictPolicy::Keep || offer.resume;
        let dest_ref = &destination;
        let export_results = stream::iter(entries.into_iter().enumerate().map(
            |(index, (relative, hash, size))| async move {
                let base = dest_ref.join(relative);
                if let Some(parent) = base.parent() {
                    tokio::fs::create_dir_all(parent)
                        .await
                        .with_context(|| format!("creating {}", parent.display()))?;
                }

                // Skip means never touching an existing target; do this before
                // exporting or hashing so skipped bytes are untouched.
                if conflict_policy == ConflictPolicy::Skip
                    && tokio::fs::symlink_metadata(&base).await.is_ok()
                {
                    return Ok::<_, anyhow::Error>((index, StagedExport::Skipped));
                }

                let part = resume::part_path(&base);
                let expected = hash.to_hex().to_string();

                // A retry that failed mid-export may already have promoted this
                // file. On a fresh `Keep` transfer we never overwrite `base`, so
                // skip hashing an unrelated existing file in Downloads.
                if check_existing_final && resume::part_is_complete(&base, size, &expected).await {
                    return Ok((index, StagedExport::AlreadyFinal(base)));
                }

                if !resume::part_is_complete(&part, size, &expected).await {
                    let _ = tokio::fs::remove_file(&part).await;
                    // Prefer a copy-on-write clone/in-kernel copy of the blob
                    // store's data file. That avoids writing every received
                    // byte a second time before the file reaches Downloads.
                    let blob_path = crate::fast_export::blob_data_path(
                        &self.state.blob_data_dir,
                        &hash.to_hex(),
                    );
                    let blob_ready = tokio::fs::metadata(&blob_path)
                        .await
                        .map(|meta| meta.is_file() && meta.len() == size)
                        .unwrap_or(false);
                    let fast_done = if blob_ready {
                        let part_for_copy = part.clone();
                        tokio::task::spawn_blocking(move || {
                            crate::fast_export::fast_export(&blob_path, &part_for_copy)
                        })
                        .await
                        .unwrap_or(false)
                    } else {
                        false
                    };
                    if !fast_done {
                        let _ = tokio::fs::remove_file(&part).await;
                        store_ref
                            .blobs()
                            .export(hash, &part)
                            .await
                            .with_context(|| format!("exporting {}", part.display()))?;
                    }
                    // The blob was verified by the downloader and `status` above
                    // confirmed it is complete, so export copies authenticated
                    // bytes. Only check the length here: re-hashing the entire
                    // freshly exported file doubled the disk reads of every large
                    // receive and delayed "completed" for no integrity gain.
                    match tokio::fs::metadata(&part).await {
                        Ok(metadata) if metadata.is_file() && metadata.len() == size => {}
                        _ => {
                            let _ = tokio::fs::remove_file(&part).await;
                            bail!("exported size mismatch for {}", base.display());
                        }
                    }
                }

                Ok((index, StagedExport::PartReady { base, part }))
            },
        ))
        .buffer_unordered(IMPORT_CONCURRENCY)
        .collect::<Vec<_>>()
        .await;

        let mut staged = Vec::with_capacity(export_results.len());
        for outcome in export_results {
            staged.push(outcome?);
        }
        staged.sort_by_key(|(index, _)| *index);

        // Phase 2: atomic promotion in manifest order.
        let mut written: Vec<PathBuf> = Vec::new();
        for (_, item) in staged {
            let (base, part) = match item {
                StagedExport::AlreadyFinal(base) => {
                    written.push(base);
                    continue;
                }
                StagedExport::Skipped => continue,
                StagedExport::PartReady { base, part } => (base, part),
            };

            let target = match conflict_policy {
                ConflictPolicy::Keep => unique_path(base),
                ConflictPolicy::Replace => {
                    match tokio::fs::symlink_metadata(&base).await {
                        Ok(meta) if meta.is_dir() => {
                            let _ = tokio::fs::remove_file(&part).await;
                            bail!(
                                "cannot replace existing folder {} with an incoming file",
                                base.display()
                            );
                        }
                        Ok(_) => {
                            tokio::fs::remove_file(&base).await.with_context(|| {
                                format!("replacing existing file {}", base.display())
                            })?;
                        }
                        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                        Err(err) => {
                            return Err(err).with_context(|| {
                                format!("checking existing file {}", base.display())
                            });
                        }
                    }
                    base
                }
                ConflictPolicy::Skip => {
                    // A concurrent writer created the path while exporting.
                    if tokio::fs::symlink_metadata(&base).await.is_ok() {
                        let _ = tokio::fs::remove_file(&part).await;
                        continue;
                    }
                    base
                }
            };
            tokio::fs::rename(&part, &target)
                .await
                .with_context(|| format!("publishing {}", target.display()))?;
            written.push(target);
        }
        log_phase(&offer.transfer_id, "export", timing_start);
        resume::cleanup_best_effort(&destination, &resume_key, &offer.items).await;

        // A single received file can be opened directly; a collection points
        // at its destination folder. If every clashing file was skipped there
        // is nothing new to open or mirror.
        let saved_path = match written.as_slice() {
            [only] => Some(only.to_string_lossy().to_string()),
            [] => None,
            _ => Some(destination.to_string_lossy().to_string()),
        };

        // Report the top-level entries this transfer wrote — the received file,
        // or the folder(s) it created — so the Android mirror copies those and
        // nothing else. Handing it the download directory instead made every
        // completed multi-file transfer re-copy every earlier download stored
        // there.
        let mut saved_paths: Vec<String> = Vec::new();
        for target in &written {
            let root = target
                .strip_prefix(&destination)
                .ok()
                .and_then(|relative| relative.components().next())
                .map(|component| destination.join(component.as_os_str()))
                .unwrap_or_else(|| target.clone())
                .to_string_lossy()
                .to_string();
            if !saved_paths.contains(&root) {
                saved_paths.push(root);
            }
        }

        // The terminal "completed" event is emitted by the caller after it has
        // persisted the history record, so frontends that read the record in
        // response to completion never race the write.
        Ok(ReceivedFiles {
            saved_path,
            saved_paths,
        })
    }
}

/// What a finished receive produced, for history and the Android mirror.
struct ReceivedFiles {
    /// Open/Reveal target: the received file, or the download directory.
    saved_path: Option<String>,
    /// Top-level entries the transfer wrote, so a mirror copies only those.
    saved_paths: Vec<String>,
}

fn message_name(message: &ControlMessage) -> &'static str {
    match message {
        ControlMessage::PairRequest { .. } => "pair_request",
        ControlMessage::PairAck { .. } => "pair_ack",
        ControlMessage::Offer { .. } => "offer",
        ControlMessage::OfferResponse { .. } => "offer_response",
        ControlMessage::TransferProgress { .. } => "transfer_progress",
        ControlMessage::TransferComplete { .. } => "transfer_complete",
        ControlMessage::TransferFailed { .. } => "transfer_failed",
        ControlMessage::ClipboardSync { .. } => "clipboard_sync",
        ControlMessage::PhoneNotification { .. } => "phone_notification",
        ControlMessage::PresencePing => "presence_ping",
        ControlMessage::PresencePong => "presence_pong",
    }
}

async fn write_message<T: Serialize>(send: &mut SendStream, message: &T) -> Result<()> {
    // Serialise length + payload into one buffer so the frame goes out in a
    // single QUIC stream write instead of two.
    let mut frame = Vec::with_capacity(4 + 256);
    frame.extend_from_slice(&[0u8; 4]);
    serde_json::to_writer(&mut frame, message)?;
    let length = frame.len() - 4;
    if length > MAX_CONTROL_FRAME {
        bail!("control message too large ({length} bytes)");
    }
    frame[..4].copy_from_slice(&(length as u32).to_be_bytes());
    send.write_all(&frame).await?;
    send.flush().await?;
    Ok(())
}

async fn read_message<T: DeserializeOwned>(recv: &mut RecvStream) -> Result<T> {
    let mut length = [0u8; 4];
    recv.read_exact(&mut length).await?;
    let length = u32::from_be_bytes(length) as usize;
    if length == 0 || length > MAX_CONTROL_FRAME {
        bail!("invalid control frame length {length}");
    }
    let mut bytes = vec![0u8; length];
    recv.read_exact(&mut bytes).await?;
    serde_json::from_slice(&bytes).context("decoding control message")
}

// ---------------------------------------------------------------------------
// Pairing
// ---------------------------------------------------------------------------

/// On-link `ip:port` pairs a peer can dial directly, without relay or DNS.
///
/// `bound_sockets` only reports the wildcard bind address, so the local
/// interface addresses are paired with the endpoint's bound port.
pub fn local_dial_addrs(state: &AppState) -> Vec<String> {
    let port = state
        .endpoint
        .bound_sockets()
        .first()
        .map(|addr| addr.port())
        .unwrap_or(0);
    if port == 0 {
        return Vec::new();
    }
    discovery::local_ipv4_addresses()
        .into_iter()
        .map(|ip| SocketAddr::new(ip.into(), port).to_string())
        .collect()
}

/// Register `ip:port` hints handed over by a pairing QR code.
///
/// Scanning a QR on a Personal Hotspot happens before any relay, DNS or mDNS
/// lookup has had a chance to succeed, so the direct addresses are what make
/// the dial instant (and possible at all when the hotspot has no internet).
fn register_direct_addrs(state: &AppState, remote: EndpointId, addrs: &[String]) {
    let parsed: Vec<SocketAddr> = addrs
        .iter()
        .filter_map(|addr| addr.trim().parse::<SocketAddr>().ok())
        .filter(|addr| !addr.ip().is_unspecified() && !addr.ip().is_loopback())
        .collect();
    if parsed.is_empty() {
        return;
    }
    let addr = EndpointAddr::from_parts(remote, parsed.into_iter().map(TransportAddr::Ip));
    state.address_lookup.add_endpoint_info(addr);
}

pub async fn pair_with_peer(
    state: Arc<AppState>,
    endpoint_id: String,
    addrs: Vec<String>,
    nickname: Option<String>,
) -> Result<PeerDevice> {
    let remote: EndpointId = endpoint_id.trim().parse().context("invalid endpoint id")?;
    if remote == state.endpoint_id() {
        bail!("cannot pair a device with itself");
    }

    register_direct_addrs(&state, remote, &addrs);

    let identity = state.identity().await;
    let connection = timeout(
        CONNECT_TIMEOUT,
        state.endpoint.connect(remote, CONTROL_ALPN),
    )
    .await
    .context("pairing connection timed out")?
    .context("connecting to peer")?;
    let (mut send, mut recv) = connection
        .open_bi()
        .await
        .context("opening pairing stream")?;

    write_message(
        &mut send,
        &ControlMessage::PairRequest {
            endpoint_id: identity.endpoint_id.clone(),
            name: identity.device_name.clone(),
            os: identity.os.clone(),
        },
    )
    .await?;

    // Show the initiator the same code the remote approval sheet displays.
    let _ = state.app.emit(
        "outgoing-pair-pending",
        PairPendingEvent {
            endpoint_id: remote.to_string(),
            sas_code: compute_sas_code(&identity.endpoint_id, &remote.to_string()),
        },
    );

    let response: ControlMessage = timeout(PAIR_TIMEOUT, read_message(&mut recv))
        .await
        .map_err(|_| anyhow!("pairing timed out — the other device never approved the code"))??;

    let ControlMessage::PairAck {
        endpoint_id,
        name,
        os,
        accepted,
    } = response
    else {
        bail!("peer did not acknowledge pairing");
    };

    if !accepted {
        bail!("the other device declined pairing");
    }
    let acknowledged: EndpointId = endpoint_id
        .parse()
        .context("peer sent an invalid endpoint id")?;
    if acknowledged != remote {
        bail!("pair acknowledgement came from the wrong endpoint");
    }

    let mut peer = state
        .storage
        .add_paired_peer(&remote.to_string(), &name, &os, nickname)
        .await?;
    peer.is_online = true;
    state.note_peer_online(&remote.to_string()).await;
    let _ = send.finish();
    // Allow the remote endpoint to process and close cleanly rather than
    // abruptly resetting the QUIC connection underneath in-flight ACKs.
    tokio::time::sleep(Duration::from_millis(150)).await;
    connection.close(0u32.into(), b"paired");
    state.broadcast_peers().await;
    Ok(peer)
}

// ---------------------------------------------------------------------------
// Sending
// ---------------------------------------------------------------------------

struct PreparedTransfer {
    items: Vec<TransferItem>,
    collection_hash: iroh_blobs::Hash,
    total_size: u64,
    /// Kept alive until the receiver confirms completion (or the transfer
    /// fails), otherwise the blob store may garbage-collect the payload.
    _tags: Vec<TempTag>,
}

/// How an answered offer ended, for cache cleanup purposes. Transport errors
/// are still surfaced as `Err` and cleaned up by the caller.
enum SendOutcome {
    Completed,
    Declined,
    Failed,
}

pub async fn send_transfer(
    state: Arc<AppState>,
    remote: EndpointId,
    paths: Vec<String>,
    transfer_id: String,
    control: ControlStream,
) -> Result<()> {
    let timing_start = Instant::now();
    let peer_name = peer_display_name(&state, remote).await;

    // Hashing/importing a large selection can take minutes with no other visible
    // activity, so report a non-terminal "preparing" state before it starts.
    emit_progress(
        &state,
        TransferProgressEvent {
            transfer_id: transfer_id.clone(),
            direction: "send".into(),
            peer_name: peer_name.clone(),
            item_count: 0,
            file_name: "Preparing files…".into(),
            bytes_transferred: 0,
            total_bytes: 0,
            speed_bps: 0,
            connection_type: "connecting".into(),
            status: "preparing".into(),
            error: None,
        },
    );

    // Start the control connection while the selection is hashed/imported, so
    // the first offer does not wait for preparation and the handshake one after
    // the other. A failure here is ignored: the send path reconnects itself.
    let warm_task = {
        let endpoint = state.endpoint.clone();
        tokio::spawn(async move {
            timeout(CONNECT_TIMEOUT, endpoint.connect(remote, CONTROL_ALPN)).await
        })
    };

    let prepared = match prepare_transfer(&state, &paths).await {
        Ok(prepared) => prepared,
        Err(err) => {
            warm_task.abort();
            record_transfer(
                &state,
                TransferRecord {
                    transfer_id: transfer_id.clone(),
                    direction: "send".into(),
                    peer_name: peer_name.clone(),
                    items: Vec::new(),
                    total_size: 0,
                    saved_path: None,
                    saved_paths: Vec::new(),
                    status: "failed".into(),
                    timestamp: now_millis(),
                },
            )
            .await;
            emit_failed(&state, &transfer_id, "send", &format!("{err:#}"));
            // Preparation failed, so this transfer will never stream the
            // staged copies: release them now instead of leaking the cache.
            cleanup_staged_sources(&state, &paths);
            return Err(err);
        }
    };

    log_phase(&transfer_id, "prepare", timing_start);

    // Record the manifest as soon as it is known, so cancelling mid-transfer
    // still writes a meaningful history entry.
    state.update_transfer_details(&transfer_id, prepared.items.clone(), prepared.total_size);

    let identity = state.identity().await;
    let ticket = BlobTicket::new(
        state.endpoint.addr(),
        prepared.collection_hash,
        BlobFormat::HashSeq,
    );
    let resume_key = resume::resume_key(&identity.endpoint_id, &prepared.items);
    let offer = TransferOffer {
        transfer_id: transfer_id.clone(),
        sender_id: identity.endpoint_id,
        sender_name: identity.device_name,
        sender_os: identity.os,
        items: prepared.items.clone(),
        total_size: prepared.total_size,
        ticket: ticket.to_string(),
        pin: None,
        resume_key,
        resume: false,
        conflicts: Vec::new(),
    };

    let label = offer_label(&offer);
    emit_progress(
        &state,
        TransferProgressEvent {
            transfer_id: transfer_id.clone(),
            direction: "send".into(),
            peer_name: peer_name.clone(),
            item_count: prepared.items.len(),
            file_name: label.clone(),
            bytes_transferred: 0,
            total_bytes: prepared.total_size,
            speed_bps: 0,
            connection_type: "connecting".into(),
            status: "offering".into(),
            error: None,
        },
    );

    let warm_connection = match warm_task.await {
        Ok(Ok(Ok(connection))) => Some(connection),
        _ => None,
    };

    let outcome = match send_offer(
        &state,
        remote,
        &offer,
        &label,
        &peer_name,
        &control,
        warm_connection,
    )
    .await
    {
        Ok(outcome) => outcome,
        Err(err) => {
            record_transfer(
                &state,
                TransferRecord {
                    transfer_id: transfer_id.clone(),
                    direction: "send".into(),
                    peer_name: peer_name.clone(),
                    items: offer.items.clone(),
                    total_size: offer.total_size,
                    saved_path: None,
                    saved_paths: Vec::new(),
                    status: "failed".into(),
                    timestamp: now_millis(),
                },
            )
            .await;
            emit_failed(&state, &transfer_id, "send", &format!("{err:#}"));
            cleanup_staged_sources(&state, &paths);
            return Err(err);
        }
    };

    log_phase(&transfer_id, "send_offer", timing_start);

    // Every answer is terminal for this transfer: the staged cache copies are
    // no longer needed by anyone, so do not leave them on mobile storage.
    if matches!(
        outcome,
        SendOutcome::Completed | SendOutcome::Failed | SendOutcome::Declined
    ) {
        cleanup_staged_sources(&state, &paths);
    }

    Ok(())
}

/// Offer a prepared transfer, retrying a dropped transport with exponential
/// backoff. The receiver keeps its `.part` sidecar, so a retry carries
/// `resume: true` and is answered without a second approval sheet.
async fn send_offer(
    state: &Arc<AppState>,
    remote: EndpointId,
    offer: &TransferOffer,
    label: &str,
    peer_name: &str,
    control: &ControlStream,
    warm: Option<Connection>,
) -> Result<SendOutcome> {
    let progress = Arc::new(AtomicU64::new(0));
    let mut attempt = 0u32;
    let mut warm = warm;

    loop {
        let mut attempt_offer = offer.clone();
        // Only a retry is allowed to skip the approval sheet, and only if the
        // receiver still has matching resume state.
        attempt_offer.resume = attempt > 0;
        match send_offer_once(
            state,
            remote,
            &attempt_offer,
            label,
            peer_name,
            control,
            &progress,
            warm.take(),
        )
        .await
        {
            Ok(outcome) => return Ok(outcome),
            Err(err) if attempt < TRANSFER_MAX_RETRIES => {
                attempt += 1;
                let delay = retry_delay(attempt);
                let done = progress.load(Ordering::Relaxed);
                let percent = percent_of(done, offer.total_size);
                eprintln!(
                    "opendrop: send interrupted ({err:#}); retry {attempt}/{TRANSFER_MAX_RETRIES} in {delay:?}"
                );
                finish_control(control).await;
                emit_progress(
                    state,
                    TransferProgressEvent {
                        transfer_id: offer.transfer_id.clone(),
                        direction: "send".into(),
                        peer_name: peer_name.to_string(),
                        item_count: offer.items.len(),
                        file_name: label.to_string(),
                        bytes_transferred: done,
                        total_bytes: offer.total_size,
                        speed_bps: 0,
                        connection_type: "connecting".into(),
                        status: "reconnecting".into(),
                        error: Some(format!("Reconnecting & resuming from {percent}%…")),
                    },
                );
                tokio::time::sleep(delay).await;
            }
            Err(err) => {
                return Err(err).with_context(|| {
                    format!(
                        "the transfer failed after {TRANSFER_MAX_RETRIES} retries; the receiver keeps its partial data"
                    )
                });
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn send_offer_once(
    state: &Arc<AppState>,
    remote: EndpointId,
    offer: &TransferOffer,
    label: &str,
    peer_name: &str,
    control: &ControlStream,
    progress: &Arc<AtomicU64>,
    warm: Option<Connection>,
) -> Result<SendOutcome> {
    let connection = match warm {
        Some(connection) => connection,
        None => timeout(
            CONNECT_TIMEOUT,
            state.endpoint.connect(remote, CONTROL_ALPN),
        )
        .await
        .context("transfer connection timed out")?
        .context("connecting to peer")?,
    };
    let (send, mut recv) = connection.open_bi().await.context("opening offer stream")?;
    // Publish the stream so a local cancel can report itself to the peer.
    *control.lock().await = Some(send);

    send_control(
        control,
        &ControlMessage::Offer {
            offer: offer.clone(),
        },
    )
    .await?;

    let conn_type = connection_type(&connection);
    let mut accepted = false;

    loop {
        let wait = if accepted {
            TRANSFER_IDLE_TIMEOUT
        } else {
            OFFER_RESPONSE_TIMEOUT
        };

        let incoming = match timeout(wait, read_message::<ControlMessage>(&mut recv)).await {
            Ok(Ok(message)) => message,
            Ok(Err(err)) => bail!("control stream closed: {err:#}"),
            Err(_) if accepted => bail!("transfer stalled: no progress for {wait:?}"),
            Err(_) => bail!("peer did not answer the offer in time"),
        };

        match incoming {
            ControlMessage::OfferResponse {
                transfer_id,
                accepted: decision,
                resume_offset,
            } => {
                if transfer_id != offer.transfer_id {
                    bail!("peer answered for a different transfer");
                }
                if !decision {
                    record_transfer(
                        state,
                        TransferRecord {
                            transfer_id: offer.transfer_id.clone(),
                            direction: "send".into(),
                            peer_name: peer_name.to_string(),
                            items: offer.items.clone(),
                            total_size: offer.total_size,
                            saved_path: None,
                            saved_paths: Vec::new(),
                            status: "declined".into(),
                            timestamp: now_millis(),
                        },
                    )
                    .await;
                    emit_progress(
                        state,
                        TransferProgressEvent {
                            transfer_id: offer.transfer_id.clone(),
                            direction: "send".into(),
                            peer_name: peer_name.to_string(),
                            item_count: offer.items.len(),
                            file_name: label.to_string(),
                            bytes_transferred: 0,
                            total_bytes: offer.total_size,
                            speed_bps: 0,
                            connection_type: conn_type.clone(),
                            status: "declined".into(),
                            error: None,
                        },
                    );
                    finish_control(control).await;
                    connection.close(0u32.into(), b"declined");
                    return Ok(SendOutcome::Declined);
                }
                accepted = true;
                progress.store(resume_offset.min(offer.total_size), Ordering::Relaxed);
                emit_progress(
                    state,
                    TransferProgressEvent {
                        transfer_id: offer.transfer_id.clone(),
                        direction: "send".into(),
                        peer_name: peer_name.to_string(),
                        item_count: offer.items.len(),
                        file_name: label.to_string(),
                        bytes_transferred: resume_offset.min(offer.total_size),
                        total_bytes: offer.total_size,
                        speed_bps: 0,
                        connection_type: conn_type.clone(),
                        status: "transferring".into(),
                        error: None,
                    },
                );
            }
            ControlMessage::TransferProgress {
                transfer_id,
                bytes_transferred,
                total_bytes,
                speed_bps,
            } => {
                if transfer_id != offer.transfer_id {
                    continue;
                }
                progress.store(bytes_transferred, Ordering::Relaxed);
                emit_progress(
                    state,
                    TransferProgressEvent {
                        transfer_id: offer.transfer_id.clone(),
                        direction: "send".into(),
                        peer_name: peer_name.to_string(),
                        item_count: offer.items.len(),
                        file_name: label.to_string(),
                        bytes_transferred,
                        total_bytes,
                        speed_bps,
                        connection_type: conn_type.clone(),
                        status: "transferring".into(),
                        error: None,
                    },
                );
            }
            ControlMessage::TransferComplete { transfer_id } => {
                if transfer_id != offer.transfer_id {
                    continue;
                }
                record_transfer(
                    state,
                    TransferRecord {
                        transfer_id: offer.transfer_id.clone(),
                        direction: "send".into(),
                        peer_name: peer_name.to_string(),
                        items: offer.items.clone(),
                        total_size: offer.total_size,
                        saved_path: None,
                        saved_paths: Vec::new(),
                        status: "completed".into(),
                        timestamp: now_millis(),
                    },
                )
                .await;
                emit_progress(
                    state,
                    TransferProgressEvent {
                        transfer_id: offer.transfer_id.clone(),
                        direction: "send".into(),
                        peer_name: peer_name.to_string(),
                        item_count: offer.items.len(),
                        file_name: label.to_string(),
                        bytes_transferred: offer.total_size,
                        total_bytes: offer.total_size,
                        speed_bps: 0,
                        connection_type: conn_type.clone(),
                        status: "completed".into(),
                        error: None,
                    },
                );
                finish_control(control).await;
                connection.close(0u32.into(), b"complete");
                return Ok(SendOutcome::Completed);
            }
            ControlMessage::TransferFailed { transfer_id, error } => {
                if transfer_id != offer.transfer_id {
                    continue;
                }
                record_transfer(
                    state,
                    TransferRecord {
                        transfer_id: offer.transfer_id.clone(),
                        direction: "send".into(),
                        peer_name: peer_name.to_string(),
                        items: offer.items.clone(),
                        total_size: offer.total_size,
                        saved_path: None,
                        saved_paths: Vec::new(),
                        status: "failed".into(),
                        timestamp: now_millis(),
                    },
                )
                .await;
                emit_failed(state, &offer.transfer_id, "send", &error);
                finish_control(control).await;
                connection.close(0u32.into(), b"receiver-failed");
                return Ok(SendOutcome::Failed);
            }
            other => bail!(
                "unexpected control message during transfer: {}",
                message_name(&other)
            ),
        }
    }
}

// ---------------------------------------------------------------------------
// Clipboard & phone-notification sync
// ---------------------------------------------------------------------------

/// Lowercase hex SHA-256 of `text`, identical to the digest the Android shell
/// computes so both sides agree on what "the same clip" means.
fn sha256_hex(text: &str) -> String {
    use std::fmt::Write as _;

    let digest = Sha256::digest(text.as_bytes());
    let mut hex = String::with_capacity(digest.len() * 2);
    for byte in digest {
        let _ = write!(hex, "{byte:02x}");
    }
    hex
}

/// Insert `text` at the head of the Clipboard log, refreshing the head instead
/// of duplicating a repeated value. Returns the stored entry.
fn store_clip(
    log: &mut VecDeque<ClipboardEntry>,
    direction: ClipboardDirection,
    text: &str,
    peer_id: Option<&str>,
) -> ClipboardEntry {
    let repeat = matches!(
        log.front(),
        Some(head)
            if head.text == text
                && head.direction == direction
                && head.peer_id.as_deref() == peer_id
    );
    if repeat && let Some(head) = log.front_mut() {
        head.timestamp = now_millis();
        return head.clone();
    }

    let entry = ClipboardEntry {
        id: new_transfer_id(),
        text: text.to_string(),
        direction,
        peer_id: peer_id.map(str::to_string),
        timestamp: now_millis(),
    };
    log.push_front(entry.clone());
    log.truncate(CLIPBOARD_LOG_LIMIT);
    entry
}

/// Remove entries older than `ttl_hours` (0 keeps everything) and report how
/// many went away.
fn expire_clips(log: &mut VecDeque<ClipboardEntry>, ttl_hours: u64, now: u64) -> usize {
    if ttl_hours == 0 {
        return 0;
    }
    let cutoff = now.saturating_sub(ttl_hours.saturating_mul(3_600_000));
    let before = log.len();
    log.retain(|entry| entry.timestamp >= cutoff);
    before - log.len()
}

/// On-disk shape of the opt-in clipboard log. The version gate means a future
/// format change is ignored instead of being misread.
#[derive(Debug, Serialize, Deserialize)]
struct ClipboardFile {
    version: u32,
    entries: Vec<ClipboardEntry>,
}

/// Bumped when the persisted shape changes; older files are discarded.
const CLIPBOARD_FILE_VERSION: u32 = 1;

/// Replace the persisted log atomically: the snapshot goes to a sibling temp
/// file which is then renamed, so a crash cannot leave half a JSON document.
/// The file is owner-only on Unix.
fn write_clipboard_file(path: &Path, entries: &[ClipboardEntry]) -> Result<()> {
    let payload = serde_json::to_vec_pretty(&ClipboardFile {
        version: CLIPBOARD_FILE_VERSION,
        entries: entries.to_vec(),
    })
    .context("serializing clipboard history")?;

    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("creating {}", parent.display()))?;
    }

    let temp = path.with_extension("json.tmp");
    {
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options
            .open(&temp)
            .with_context(|| format!("opening {}", temp.display()))?;
        file.write_all(&payload)
            .with_context(|| format!("writing {}", temp.display()))?;
    }

    std::fs::rename(&temp, path).with_context(|| format!("replacing {}", path.display()))
}

/// Read the persisted log, dropping values that no longer fit the current
/// rules (blank, oversized, unknown version).
fn read_clipboard_file(path: &Path) -> Vec<ClipboardEntry> {
    let Ok(bytes) = std::fs::read(path) else {
        return Vec::new();
    };
    let Ok(file) = serde_json::from_slice::<ClipboardFile>(&bytes) else {
        return Vec::new();
    };
    if file.version != CLIPBOARD_FILE_VERSION {
        return Vec::new();
    }
    file.entries
        .into_iter()
        .filter(|entry| clipboard_payload_ok(&entry.text))
        .take(CLIPBOARD_LOG_LIMIT)
        .collect()
}

/// Delete the persisted log, tolerating its absence.
fn remove_clipboard_file(path: &Path) -> Result<()> {
    remove_json_file(path)
}

/// Delete a persisted JSON file, tolerating its absence.
fn remove_json_file(path: &Path) -> Result<()> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err).with_context(|| format!("deleting {}", path.display())),
    }
}

/// Atomically write a private JSON snapshot (owner-only on Unix via a sibling
/// temp file and rename). Shared by the notification feed, outbox and pending
/// Android clipboard queue.
fn write_private_json<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    let payload = serde_json::to_vec_pretty(value).context("serializing persisted state")?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("creating {}", parent.display()))?;
    }
    let temp = path.with_extension("json.tmp");
    {
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options
            .open(&temp)
            .with_context(|| format!("opening {}", temp.display()))?;
        file.write_all(&payload)
            .with_context(|| format!("writing {}", temp.display()))?;
    }
    std::fs::rename(&temp, path).with_context(|| format!("replacing {}", path.display()))
}

/// Read the persisted Activity feed, dropping entries whose normalized shape
/// is unusable and capping at the current in-memory limit.
fn read_phone_notifications_file(path: &Path) -> Vec<PhoneNotification> {
    let Ok(bytes) = std::fs::read(path) else {
        return Vec::new();
    };
    let Ok(file) = serde_json::from_slice::<PhoneNotificationFile>(&bytes) else {
        return Vec::new();
    };
    if file.version != PERSISTED_SYNC_FILE_VERSION {
        return Vec::new();
    }
    file.entries
        .into_iter()
        .take(PHONE_NOTIFICATION_LIMIT)
        .collect()
}

/// Read the persisted notification outbox, pruning expired entries.
fn read_notification_outbox_file(path: &Path, now: u64) -> Vec<QueuedNotification> {
    let Ok(bytes) = std::fs::read(path) else {
        return Vec::new();
    };
    let Ok(file) = serde_json::from_slice::<NotificationOutboxFile>(&bytes) else {
        return Vec::new();
    };
    if file.version != PERSISTED_SYNC_FILE_VERSION {
        return Vec::new();
    }
    let mut entries: VecDeque<QueuedNotification> = file.entries.into();
    prune_notification_outbox(&mut entries, now);
    entries.into_iter().collect()
}

/// Drop notifications past their retention window, with no pending peers, or
/// beyond the bounded outbox size.
fn prune_notification_outbox(outbox: &mut VecDeque<QueuedNotification>, now: u64) {
    outbox.retain(|entry| {
        !entry.pending_peers.is_empty()
            && now.saturating_sub(entry.created_at) < NOTIFICATION_OUTBOX_TTL_MS
    });
    while outbox.len() > NOTIFICATION_OUTBOX_LIMIT {
        outbox.pop_front();
    }
}

/// Exponential retry delay for an outbound notification, capped so a phone
/// that stays offline keeps retrying occasionally instead of hammering.
fn notification_retry_delay(attempts: u32) -> u64 {
    let shift = attempts.min(6);
    let delay = NOTIFICATION_RETRY_BASE_MS.saturating_mul(1u64 << shift);
    delay.min(NOTIFICATION_RETRY_MAX_MS)
}

/// Read queued Android clipboard text, pruning expired entries.
fn read_pending_android_clipboard_file(path: &Path, now: u64) -> Vec<PendingAndroidClipboard> {
    let Ok(bytes) = std::fs::read(path) else {
        return Vec::new();
    };
    let Ok(file) = serde_json::from_slice::<PendingAndroidClipboardFile>(&bytes) else {
        return Vec::new();
    };
    if file.version != PERSISTED_SYNC_FILE_VERSION {
        return Vec::new();
    }
    file.entries
        .into_iter()
        .filter(|entry| {
            clipboard_payload_ok(&entry.text)
                && now.saturating_sub(entry.timestamp) < ANDROID_CLIPBOARD_PENDING_TTL_MS
        })
        .take(ANDROID_CLIPBOARD_PENDING_LIMIT)
        .collect()
}

/// Read the newest pending Android clipboard text directly from disk, used by
/// the JNI notification action when no WebView is attached. Returns `None`
/// when nothing valid is queued and clears only the newest entry's queue once
/// consumed.
#[cfg(target_os = "android")]
pub fn take_pending_android_clipboard_file(data_dir: &Path) -> Option<String> {
    let path = data_dir.join("android-clipboard-pending.json");
    let now = now_millis();
    let entries = read_pending_android_clipboard_file(&path, now);
    let newest = entries.first()?.text.clone();
    let _ = remove_json_file(&path);
    Some(newest)
}

/// Record `hash` as the newest clipboard digest and report whether it differs
/// from the previous one. A repeated hash means this device already wrote or
/// received that exact text, so rebroadcasting it would start an echo loop.
fn note_clipboard_hash(last: &mut Option<String>, hash: &str) -> bool {
    if last.as_deref() == Some(hash) {
        return false;
    }
    *last = Some(hash.to_string());
    true
}

/// Clipboard and notification pushes are paired-only. They bypass the offer
/// sheet and act on the user's clipboard/feed directly, so a stranger must
/// never reach them.
///
/// The inbound clipboard arm now uses [`AppState::allows_clipboard_sync_from`],
/// which extends this rule to discovered peers only when the user selected the
/// broad live-sync scope; the plain guard remains for notification mirroring
/// and for the unit test that pins the default trust boundary.
fn ensure_paired_for_sync(is_paired: bool, sender: &str) -> Result<()> {
    if !is_paired {
        bail!("cross-device sync is only accepted from paired devices ({sender})");
    }
    Ok(())
}

/// Write `text` to the local OS clipboard.
///
/// Desktop owns the clipboard in Rust. Android does not: the WebView's Kotlin
/// shell is the only component allowed to touch `ClipboardManager`, so the
/// event below asks the frontend bridge to perform the write.
async fn write_local_clipboard(state: &AppState, text: &str) -> Result<()> {
    #[cfg(target_os = "android")]
    {
        // Always persist a bounded pending copy: the WebView may be hidden or
        // destroyed, and Android only lets a focused app write the clipboard.
        state.queue_android_clipboard(text);
        if !crate::android_bridge::sync_paused() {
            let _ = state.app.emit("remote-clipboard-sync", text.to_string());
            crate::android_bridge::notify_clipboard_available();
        }
        Ok(())
    }
    #[cfg(not(target_os = "android"))]
    {
        use tauri_plugin_clipboard_manager::ClipboardExt;

        state
            .app
            .clipboard()
            .write_text(text.to_string())
            .context("writing the system clipboard")
    }
}

/// macOS password managers and apps that ask the OS to hide a pasteboard
/// value mark it with a conventional pasteboard type. `arboard` only exposes
/// the text, so inspect `NSPasteboard.types` first and skip those values.
#[cfg(target_os = "macos")]
fn clipboard_has_concealed_marker() -> bool {
    use objc2::msg_send;
    use objc2::runtime::{AnyClass, AnyObject};

    const MARKERS: &[&str] = &[
        "org.nspasteboard.ConcealedType",
        "org.nspasteboard.TransientType",
        "org.nspasteboard.AutoGeneratedType",
        "com.agilebits.onepassword",
        "de.petermaurer.TransientPasteboardType",
        "com.typeit4me.clipping",
        "Pasteboard generator type",
    ];

    unsafe {
        let Some(cls) = AnyClass::get(c"NSPasteboard") else {
            return false;
        };
        let pasteboard: *mut AnyObject = msg_send![cls, generalPasteboard];
        if pasteboard.is_null() {
            return false;
        }
        let types: *mut AnyObject = msg_send![pasteboard, types];
        if types.is_null() {
            return false;
        }
        let count: usize = msg_send![types, count];
        for index in 0..count {
            let item: *mut AnyObject = msg_send![types, objectAtIndex: index];
            if item.is_null() {
                continue;
            }
            let utf8: *const std::os::raw::c_char = msg_send![item, UTF8String];
            if utf8.is_null() {
                continue;
            }
            if let Ok(name) = std::ffi::CStr::from_ptr(utf8).to_str()
                && MARKERS
                    .iter()
                    .any(|marker| name.eq_ignore_ascii_case(marker))
            {
                return true;
            }
        }
    }
    false
}

/// Read plain text from the desktop clipboard, or `None` when it is empty,
/// holds a non-text payload, is concealed/sensitive, or the platform refuses
/// access.
#[cfg(not(target_os = "android"))]
fn read_system_clipboard_text(state: &AppState) -> Option<String> {
    #[cfg(target_os = "macos")]
    if clipboard_has_concealed_marker() {
        return None;
    }

    use tauri_plugin_clipboard_manager::ClipboardExt;

    state.app.clipboard().read_text().ok()
}

/// Whether a text payload is safe to put on the clipboard sync channel.
/// Empty/whitespace-only values carry no information, and anything above the
/// 256 KB budget would bloat every control frame for little benefit.
fn clipboard_payload_ok(text: &str) -> bool {
    !text.trim().is_empty() && text.len() <= MAX_LIVE_CLIPBOARD_BYTES
}

/// Whether `text` is a new clipboard value worth announcing, returning its
/// digest when it is.
///
/// Empty, oversized and already-seen values are rejected. An accepted value's
/// digest is recorded, so the next poll — and a peer echoing the same clip
/// back — cannot announce it twice.
fn take_fresh_live_clipboard(last: &mut Option<String>, text: &str) -> Option<String> {
    if !clipboard_payload_ok(text) {
        return None;
    }
    let hash = sha256_hex(text);
    note_clipboard_hash(last, &hash).then_some(hash)
}

/// Poll the desktop clipboard while live sync is enabled, then fan each new
/// value out to the selected peers. Polling continues while the window or app
/// is hidden so clipboard history keeps syncing in the background.
///
/// `arboard` exposes no cross-platform change notification, so a poll is the
/// portable option. While live sync is off the task parks on `clipboard_wake`
/// instead of ticking, so an idle app performs no clipboard reads and no digest
/// work. Re-enabling re-baselines against the clipboard, so text copied while
/// sync was off (a password, say) is not pushed the moment it comes back on.
#[cfg(not(target_os = "android"))]
fn spawn_clipboard_watcher(state: Arc<AppState>) {
    tauri::async_runtime::spawn(async move {
        let mut ticker = tokio::time::interval(CLIPBOARD_POLL_INTERVAL);
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut watching = false;

        loop {
            if !state.live_clipboard_enabled() {
                watching = false;
                // Nothing to do until the user opts in.
                state.clipboard_wake.notified().await;
                continue;
            }

            if !watching {
                // Adopt whatever is already on the clipboard instead of
                // broadcasting it: only changes made while live sync is on are
                // sent. This also runs after a disable/enable cycle.
                state.set_last_clipboard_hash(
                    read_system_clipboard_text(&state)
                        .filter(|text| clipboard_payload_ok(text))
                        .map(|text| sha256_hex(&text)),
                );
                watching = true;
                ticker.reset();
            }

            tokio::select! {
                _ = ticker.tick() => {
                    let Some(text) = read_system_clipboard_text(&state) else {
                        continue;
                    };
                    let Some(hash) = state.claim_live_clipboard_text(&text) else {
                        continue;
                    };

                    let message = ControlMessage::ClipboardSync {
                        clip_id: new_transfer_id(),
                        sha256: hash,
                        origin_id: state.endpoint_id().to_string(),
                        timestamp: now_millis(),
                        text: text.clone(),
                    };
                    let scope = state.clipboard_scope();
                    if broadcast_clipboard(&state, message, scope).await > 0 {
                        state.record_clipboard(ClipboardDirection::Sent, &text, None);
                    }
                }
                _ = state.clipboard_wake.notified() => {
                    // Scope/visibility/enabled changed; re-evaluate at the top
                    // of the loop without waiting for the next tick.
                }
            }
        }
    });
}

/// Open one encrypted control stream and push `message` to `remote`.
async fn send_control_message(
    state: &AppState,
    remote: EndpointId,
    message: &ControlMessage,
) -> Result<()> {
    let connection = timeout(
        CONNECT_TIMEOUT,
        state.endpoint.connect(remote, CONTROL_ALPN),
    )
    .await
    .context("sync connection timed out")?
    .context("connecting to peer")?;
    let (mut send, mut recv) = connection.open_bi().await.context("opening sync stream")?;

    write_message(&mut send, message).await?;
    let _ = send.finish();
    // The payload already arrived; the acknowledgement only lets the peer
    // close cleanly, so a slow reader must not hold this task open.
    let _ = timeout(SYNC_ACK_TIMEOUT, read_message::<ControlMessage>(&mut recv)).await;
    connection.close(0u32.into(), b"sync");
    Ok(())
}

/// Fan a clipboard value out to the peers selected by the live-sync scope.
///
/// `Paired` is the default and keeps the same trust boundary as the rest of
/// device sync. `All` additionally includes every OpenDrop peer currently
/// visible over the LAN; the receiving side still applies its own scope before
/// touching its clipboard, so this is a send-side widening only.
async fn broadcast_clipboard(
    state: &Arc<AppState>,
    message: ControlMessage,
    scope: ClipboardSyncScope,
) -> usize {
    let peers = state.peers().await;
    let message = std::sync::Arc::new(message);
    let mut sent = 0;

    for peer in peers
        .into_iter()
        .filter(|peer| peer.is_paired || (scope.includes_discovered() && peer.is_nearby_lan))
    {
        let Ok(remote) = peer.endpoint_id.parse::<EndpointId>() else {
            continue;
        };
        if remote == state.endpoint_id() {
            continue;
        }

        sent += 1;
        let state = state.clone();
        let message = message.clone();
        tauri::async_runtime::spawn(async move {
            if let Err(err) = send_control_message(&state, remote, message.as_ref()).await {
                eprintln!("opendrop: clipboard push to {} failed: {err:#}", remote);
            }
        });
    }

    sent
}

/// Probe one paired peer over the control protocol. A running OpenDrop
/// answers `PresencePing` with `PresencePong`, proving both the endpoint and
/// the relay/direct path work even when LAN discovery is unavailable.
async fn probe_peer_online(state: &Arc<AppState>, endpoint_id: &str, remote: EndpointId) -> bool {
    let Ok(Ok(connection)) = timeout(
        PRESENCE_PROBE_TIMEOUT,
        state.endpoint.connect(remote, CONTROL_ALPN),
    )
    .await
    else {
        return false;
    };

    // Update presence as soon as the QUIC handshake succeeds rather than
    // waiting for slower offline peers in the same round to time out.
    if state.note_peer_online(endpoint_id).await {
        state.broadcast_peers().await;
    }

    // A completed handshake already proves the paired OpenDrop endpoint is
    // running. Try the Ping/Pong so the remote side can also mark us online
    // and the stream closes cleanly; older peers may not know the message.
    let exchange = async {
        let (mut send, mut recv) = connection.open_bi().await?;
        write_message(&mut send, &ControlMessage::PresencePing).await?;
        let _ = send.finish();
        match read_message::<ControlMessage>(&mut recv).await? {
            ControlMessage::PresencePong => Ok::<(), anyhow::Error>(()),
            other => bail!("unexpected presence reply: {}", message_name(&other)),
        }
    };
    let _ = timeout(PRESENCE_REPLY_TIMEOUT, exchange).await;
    connection.close(0u32.into(), b"presence");
    true
}

async fn probe_presence_once(state: &Arc<AppState>) {
    let peers = state.storage.paired_peers().await;
    let targets: Vec<(String, EndpointId)> = peers
        .into_iter()
        .filter(|peer| peer.is_paired)
        .filter_map(|peer| {
            let remote = peer.endpoint_id.parse::<EndpointId>().ok()?;
            Some((peer.endpoint_id, remote))
        })
        .collect();
    let probes = targets.into_iter().map(|(id, remote)| {
        let state = Arc::clone(state);
        async move { probe_peer_online(&state, &id, remote).await }
    });
    futures_util::future::join_all(probes).await;

    let now = Instant::now();
    let expired = {
        let mut online = state.online_peers.write().await;
        let before = online.len();
        online.retain(|_, seen| presence_fresh(*seen, now));
        online.len() != before
    };
    if expired {
        state.broadcast_peers().await;
    }
}

fn spawn_presence_probes(state: Arc<AppState>) {
    tauri::async_runtime::spawn(async move {
        let mut ticker = tokio::time::interval(PRESENCE_INTERVAL);
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            ticker.tick().await;
            probe_presence_once(&state).await;
        }
    });
}

/// Keep retrying queued outbound notifications. Entries wake immediately when
/// a new notification is queued; the ticker retries failed peers with backoff.
fn spawn_notification_outbox(state: Arc<AppState>) {
    tauri::async_runtime::spawn(async move {
        let mut ticker = tokio::time::interval(Duration::from_secs(5));
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                _ = ticker.tick() => {}
                _ = state.notification_outbox_wake.notified() => {}
            }
            state.dispatch_due_notifications();
        }
    });
}

/// Drop clips past the retention window while the app stays open, so neither
/// the Clipboard view nor the saved file keeps expired text.
fn spawn_clipboard_expiry(state: Arc<AppState>) {
    tauri::async_runtime::spawn(async move {
        let mut ticker = tokio::time::interval(Duration::from_secs(60));
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            ticker.tick().await;
            if state.clipboard_ttl.load(Ordering::Relaxed) == 0 {
                continue;
            }
            if state.prune_clipboard() && state.persist_clipboard.load(Ordering::Relaxed) {
                state.schedule_clipboard_write();
            }
        }
    });
}

/// Push a clipboard value captured on Android to the peers selected by the
/// live-sync scope (the Quick Settings tile is a deliberate manual push, so it
/// works even when live capture is off).
///
/// The hash is recorded before the fan-out so the local focus/tile path cannot
/// immediately re-announce the same text.
pub async fn push_clipboard_text(state: &Arc<AppState>, text: String) -> Result<usize> {
    if text.trim().is_empty() {
        bail!("nothing to sync: the clipboard is empty");
    }
    if text.len() > MAX_LIVE_CLIPBOARD_BYTES {
        bail!(
            "clipboard text is larger than the {} KB limit",
            MAX_LIVE_CLIPBOARD_BYTES / 1024
        );
    }

    let settings = state.storage.settings().await;
    if !settings.clipboard_sync {
        return Ok(0);
    }

    // The Kotlin focus/tile path can report the same clip more than once, and
    // a clip just applied from a peer must not be echoed back.
    let Some(hash) = state.claim_live_clipboard_text(&text) else {
        return Ok(0);
    };

    let message = ControlMessage::ClipboardSync {
        clip_id: new_transfer_id(),
        text: text.clone(),
        sha256: hash,
        origin_id: state.endpoint_id().to_string(),
        timestamp: now_millis(),
    };
    let sent = broadcast_clipboard(state, message, state.clipboard_scope()).await;
    if sent > 0 {
        state.record_clipboard(ClipboardDirection::Sent, &text, None);
    }
    Ok(sent)
}

/// Cap every notification field before it is serialized onto the wire.
fn normalize_notification(mut notification: PhoneNotification) -> PhoneNotification {
    fn truncate(value: String, max: usize) -> String {
        value.chars().take(max).collect()
    }

    notification.id = truncate(notification.id.trim().to_string(), NOTIFICATION_LABEL_CHARS);
    notification.package_name = truncate(
        notification.package_name.trim().to_string(),
        NOTIFICATION_LABEL_CHARS,
    );
    notification.app_name = truncate(
        notification.app_name.trim().to_string(),
        NOTIFICATION_LABEL_CHARS,
    );
    notification.title = truncate(
        notification.title.trim().to_string(),
        NOTIFICATION_TEXT_CHARS,
    );
    notification.text = truncate(
        notification.text.trim().to_string(),
        NOTIFICATION_TEXT_CHARS,
    );

    if notification.id.is_empty() {
        notification.id = format!("{}:{}", notification.package_name, notification.timestamp);
    }
    notification
}

/// Record and reliably forward one notification produced on this phone.
///
/// The local Activity feed is updated and persisted even when mirroring is
/// switched off; the outbound copy goes through the durable retrying outbox
/// for every paired peer.
pub async fn push_phone_notification(
    state: &Arc<AppState>,
    notification: PhoneNotification,
) -> Result<usize> {
    let notification = normalize_notification(notification);
    if notification.title.is_empty() && notification.text.is_empty() {
        return Ok(0);
    }
    state.record_phone_notification(notification.clone());

    let settings = state.storage.settings().await;
    if !settings.notification_sync {
        return Ok(0);
    }
    if settings
        .muted_notification_apps
        .iter()
        .any(|package| package == &notification.package_name)
    {
        return Ok(0);
    }

    Ok(state.enqueue_outbound_notification(notification).await)
}

/// Deliver one notification captured by the headless Android listener: record
/// it in the persisted local feed, enqueue outbound retries, and announce it
/// to a WebView if one is attached.
#[cfg(target_os = "android")]
pub async fn android_deliver_notification(
    state: &Arc<AppState>,
    notification: PhoneNotification,
) -> Result<()> {
    let notification = normalize_notification(notification);
    if notification.title.is_empty() && notification.text.is_empty() {
        return Ok(());
    }
    state.record_phone_notification(notification.clone());

    let settings = state.storage.settings().await;
    let muted = settings
        .muted_notification_apps
        .iter()
        .any(|package| package == &notification.package_name);
    if settings.notification_sync && !muted {
        state
            .enqueue_outbound_notification(notification.clone())
            .await;
    }
    let _ = state.app.emit("phone-notification", notification.clone());
    Ok(())
}

/// Remove a notification the phone dismissed from the persisted feed.
#[cfg(target_os = "android")]
pub fn android_dismiss_notification(state: &AppState, id: &str) {
    state.dismiss_phone_notification(id);
    let _ = state.app.emit("phone-notification-removed", id.to_string());
}

async fn prepare_transfer(state: &AppState, paths: &[String]) -> Result<PreparedTransfer> {
    let files = collect_files(paths)?;
    if files.is_empty() {
        bail!("selection contained no files");
    }

    // Import a bounded window of files at once. Hashing is CPU bound and every
    // file is independent, so the serial loop this replaces left both the cores
    // and the disk idle most of the time — which is what "Preparing files…" was
    // actually waiting on.
    let state_ref = state;
    let imported = stream::iter(
        files
            .into_iter()
            .enumerate()
            .map(|(index, file)| async move {
                let outcome = import_selected_file(state_ref, &file)
                    .await
                    .with_context(|| format!("importing {}", file.absolute.display()));
                (index, outcome.map(|tag| (file, tag)))
            }),
    )
    .buffer_unordered(IMPORT_CONCURRENCY)
    .collect::<Vec<_>>()
    .await;
    // Persist any newly computed hashes once per selection on a blocking thread.
    state.hash_cache.persist_async().await;

    // Restore the selection order, so the manifest the receiver verifies is the
    // one the user was shown.
    let mut entries = Vec::with_capacity(imported.len());
    for (index, outcome) in imported {
        entries.push((index, outcome?));
    }
    entries.sort_by_key(|(index, _)| *index);

    let mut collection = Collection::default();
    let mut items = Vec::with_capacity(entries.len());
    let mut tags = Vec::with_capacity(entries.len() + 1);
    let mut total_size = 0u64;

    for (_, (file, tag)) in entries {
        collection.push(file.relative.clone(), tag.hash());
        items.push(TransferItem {
            relative_path: file.relative,
            size: file.size,
        });
        total_size = total_size.saturating_add(file.size);
        tags.push(tag);
    }

    let collection_tag = collection
        .store(&state.store)
        .await
        .context("storing collection metadata")?;
    let collection_hash = collection_tag.hash();
    tags.push(collection_tag);

    Ok(PreparedTransfer {
        items,
        collection_hash,
        total_size,
        _tags: tags,
    })
}

struct SelectedFile {
    absolute: PathBuf,
    relative: String,
    size: u64,
    /// Modification time used to validate the hash cache entry.
    mtime_ns: u64,
}

/// A file already imported while it sat in the staging tray. The tag keeps the
/// blob alive until a send takes it, and the fingerprint rejects it if the file
/// changed on disk.
struct WarmTag {
    size: u64,
    mtime_ns: u64,
    at: Instant,
    tag: TempTag,
}

/// How many pre-imported staging files are kept alive at once.
const WARM_TAG_LIMIT: usize = 512;
/// Unused pre-imports are dropped after this long, so staging a file and never
/// sending it does not pin blob-store space for the whole session.
const WARM_TAG_TTL: Duration = Duration::from_secs(15 * 60);

fn take_warm_tag(state: &AppState, file: &SelectedFile) -> Option<TempTag> {
    let mut map = state.warm_tags.lock().ok()?;
    let fresh = map.get(&file.absolute).is_some_and(|entry| {
        entry.size == file.size
            && entry.mtime_ns == file.mtime_ns
            && entry.at.elapsed() < WARM_TAG_TTL
    });
    let entry = map.remove(&file.absolute)?;
    fresh.then_some(entry.tag)
}

fn stash_warm_tag(state: &AppState, file: &SelectedFile, tag: TempTag) {
    let Ok(mut map) = state.warm_tags.lock() else {
        return;
    };
    map.retain(|_, entry| entry.at.elapsed() < WARM_TAG_TTL);
    if map.len() >= WARM_TAG_LIMIT
        && !map.contains_key(&file.absolute)
        && let Some(oldest) = map
            .iter()
            .min_by_key(|(_, entry)| entry.at)
            .map(|(path, _)| path.clone())
    {
        map.remove(&oldest);
    }
    map.insert(
        file.absolute.clone(),
        WarmTag {
            size: file.size,
            mtime_ns: file.mtime_ns,
            at: Instant::now(),
            tag,
        },
    );
}

/// Import a staging selection in the background. Hashing starts while the user
/// is still choosing a peer, so the later send finds warm blobs and offers
/// almost immediately. Best effort: every failure is ignored here and the
/// normal send path reports real errors.
pub async fn prewarm_paths(state: &AppState, paths: &[String]) -> Result<usize> {
    let files = collect_files(paths)?;
    let imported = stream::iter(files.into_iter().map(|file| async move {
        match import_selected_file(state, &file).await {
            Ok(tag) => {
                stash_warm_tag(state, &file, tag);
                true
            }
            Err(_) => false,
        }
    }))
    .buffer_unordered(IMPORT_CONCURRENCY)
    .collect::<Vec<_>>()
    .await;
    state.hash_cache.persist_async().await;
    Ok(imported.into_iter().filter(|ok| *ok).count())
}

/// Import one selected file, reusing a cached hash when the file and the blob
/// store both still match. A stale cache entry just falls through to a normal
/// import and overwrites the entry.
async fn import_selected_file(state: &AppState, file: &SelectedFile) -> Result<TempTag> {
    #[cfg(target_os = "android")]
    register_android_document_descriptor(state, file)?;

    if let Some(tag) = take_warm_tag(state, file) {
        return Ok(tag);
    }
    if let Some(hash) = state
        .hash_cache
        .lookup(&file.absolute, file.size, file.mtime_ns)
        && let Ok(BlobStatus::Complete { size }) = state.store.blobs().status(hash).await
        && size == file.size
        && let Ok(tag) = state
            .store
            .tags()
            .temp_tag(HashAndFormat {
                hash,
                format: BlobFormat::Raw,
            })
            .await
    {
        return Ok(tag);
    }

    let tag = state
        .store
        .blobs()
        .add_path_with_opts(AddPathOptions {
            path: file.absolute.clone(),
            format: BlobFormat::Raw,
            // Reference files in place instead of duplicating multi-GB
            // content inside the cache. The store may fall back to copying.
            mode: ImportMode::TryReference,
        })
        .temp_tag()
        .await?;
    state
        .hash_cache
        .record(&file.absolute, file.size, file.mtime_ns, tag.hash());
    Ok(tag)
}

/// Register the descriptor encoded by Android's app-cache link directory.
///
/// Scoped storage allows opening the picker URI in Kotlin, but reopening its
/// backing path from Rust can fail with EACCES. iroh-blobs uses this registered
/// file handle for both hashing and later reads while keeping the ordinary path
/// as the stable key for the transfer.
#[cfg(target_os = "android")]
fn register_android_document_descriptor(state: &AppState, file: &SelectedFile) -> Result<()> {
    use std::os::fd::FromRawFd;

    let Some(fd) = file
        .absolute
        .parent()
        .and_then(Path::file_name)
        .and_then(|name| name.to_str())
        .and_then(|name| name.strip_prefix("staged_fd_"))
        .and_then(|raw| raw.parse::<i32>().ok())
    else {
        return Ok(());
    };

    // The Rust blob store owns its duplicate; Kotlin keeps the original
    // ParcelFileDescriptor alive until this staged source is released.
    let duplicated = unsafe { libc::dup(fd) };
    if duplicated < 0 {
        return Err(std::io::Error::last_os_error())
            .with_context(|| format!("duplicating Android document descriptor {fd}"));
    }
    let source = unsafe { std::fs::File::from_raw_fd(duplicated) };
    state
        .store
        .blobs()
        .register_external_file(&file.absolute, source)
        .with_context(|| format!("registering Android document {}", file.absolute.display()))
}

fn collect_files(paths: &[String]) -> Result<Vec<SelectedFile>> {
    let mut files = Vec::new();
    let mut seen = HashSet::new();

    for raw in paths {
        // A flat selection (thousands of individually chosen files) bypasses the
        // directory-walk counter, so cap the result set here as well.
        if files.len() >= MAX_SELECTED_FILES {
            bail!(
                "that selection contains more than {MAX_SELECTED_FILES} files; send it in smaller batches"
            );
        }
        let root = PathBuf::from(raw);
        let metadata = std::fs::metadata(&root)
            .with_context(|| format!("reading selection {}", root.display()))?;

        if metadata.is_file() {
            let name = root
                .file_name()
                .map(|name| name.to_string_lossy().to_string())
                .filter(|name| !name.is_empty())
                .ok_or_else(|| anyhow!("cannot derive a file name from {}", root.display()))?;
            let relative = dedupe_name(name, &mut seen);
            let (size, mtime_ns) = crate::hash_cache::fingerprint(&metadata);
            files.push(SelectedFile {
                absolute: root,
                relative,
                size,
                mtime_ns,
            });
            continue;
        }

        if !metadata.is_dir() {
            bail!("{} is neither a file nor a directory", root.display());
        }

        let root_name = root
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| "folder".to_string());

        // A symlinked folder root would otherwise yield no files at all:
        // WalkDir does not descend through a link (and must not, for
        // descendants), so resolve just this one entry.
        let walk_root = if std::fs::symlink_metadata(&root)
            .map(|meta| meta.file_type().is_symlink())
            .unwrap_or(false)
        {
            std::fs::canonicalize(&root)
                .with_context(|| format!("resolving symlink {}", root.display()))?
        } else {
            root.clone()
        };

        for entry in WalkDir::new(&walk_root).follow_links(false) {
            let entry = entry.with_context(|| format!("walking {}", walk_root.display()))?;
            if !entry.file_type().is_file() {
                continue;
            }
            if files.len() >= MAX_SELECTED_FILES {
                bail!(
                    "that selection contains more than {MAX_SELECTED_FILES} files; send it in smaller batches"
                );
            }
            let relative = match entry.path().strip_prefix(&walk_root) {
                Ok(relative) => relative,
                Err(_) => continue,
            };
            let relative = format!(
                "{}/{}",
                root_name,
                relative.to_string_lossy().replace('\\', "/")
            );
            let relative = dedupe_name(relative, &mut seen);
            let (size, mtime_ns) = entry
                .path()
                .metadata()
                .map(|meta| crate::hash_cache::fingerprint(&meta))
                .unwrap_or((0, 0));
            files.push(SelectedFile {
                absolute: entry.path().to_path_buf(),
                relative,
                size,
                mtime_ns,
            });
        }
    }

    Ok(files)
}

fn dedupe_name(name: String, seen: &mut HashSet<String>) -> String {
    // Two names that differ only by case or Unicode composition collide on
    // APFS and Windows, where the filesystem folds them to one entry. Key the
    // set on that folded form so the second file is renamed, never overwritten.
    if seen.insert(fold_name(&name)) {
        return name;
    }

    let (base, extension) = match name.rsplit_once('.') {
        Some((base, extension)) if !base.ends_with('/') => {
            (base.to_string(), format!(".{extension}"))
        }
        _ => (name.clone(), String::new()),
    };

    for index in 2u32.. {
        let candidate = format!("{base} ({index}){extension}");
        if seen.insert(fold_name(&candidate)) {
            return candidate;
        }
    }
    unreachable!("u32 name suffixes are finite")
}

/// The comparison key for [`dedupe_name`]: NFC-normalised and case-folded, so
/// `café.txt` written as precomposed and as decomposed characters (or `A.JPG`
/// vs `a.jpg`) is recognised as the same on-disk entry.
fn fold_name(name: &str) -> String {
    if name.is_ascii() {
        return name.to_ascii_lowercase();
    }
    use unicode_normalization::UnicodeNormalization;
    name.to_lowercase().nfc().collect()
}

fn offer_label(offer: &TransferOffer) -> String {
    items_label(&offer.items)
}

fn items_label(items: &[TransferItem]) -> String {
    match items {
        [only] => only.relative_path.clone(),
        [] => "Transfer".to_string(),
        many => format!("{} files", many.len()),
    }
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

/// App cache directory, the only place Android staging copies ever live.
fn staged_cache_dir(state: &AppState) -> Option<PathBuf> {
    use tauri::Manager;

    state.app.path().app_cache_dir().ok()
}

/// The cache copy behind a staged item (`staged_*` from the picker or anything
/// inside `shared_in/`), or `None` for a file the user picked from normal
/// storage, which OpenDrop must never delete.
fn staged_cache_path(cache_dir: &Path, raw: &str) -> Option<PathBuf> {
    // Canonicalise before comparing: a `staged_*` symlink inside the cache
    // could otherwise point at a real user file outside it, and the result of
    // this function is deleted.
    let cache_dir = std::fs::canonicalize(cache_dir).ok()?;
    let raw_path = Path::new(raw);
    if raw_path.is_absolute()
        && let Some(parent) = raw_path.parent()
        && let Ok(parent) = std::fs::canonicalize(parent)
        && parent.parent() == Some(cache_dir.as_path())
        && parent
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.starts_with("staged_fd_"))
        && std::fs::symlink_metadata(raw_path)
            .is_ok_and(|metadata| metadata.file_type().is_symlink())
    {
        // This is an app-owned link in one direct cache child. Deleting the
        // link cannot reach its /proc/self/fd target or the user's source file.
        return Some(raw_path.to_owned());
    }

    let path = std::fs::canonicalize(raw).ok()?;
    if !path.starts_with(&cache_dir) || !path.is_file() {
        return None;
    }

    let shared_dir = cache_dir.join("shared_in");
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("");
    let is_staged = file_name.starts_with("staged_") || path.parent() == Some(shared_dir.as_path());
    is_staged.then_some(path)
}

/// Note that one more transfer is reading these staged copies. Paired with
/// [`cleanup_staged_sources`], this keeps a fan-out send from deleting an
/// Android cache file that a sibling transfer has not finished streaming.
///
/// Non-staged paths (regular user files) are never counted.
pub fn retain_staged_paths(state: &AppState, paths: &[String]) {
    // Temp folder archives use the same fan-out rule as Android cache copies:
    // a sibling transfer must not delete the ZIP a first transfer is reading.
    crate::staging::retain(paths);
    let Some(cache_dir) = staged_cache_dir(state) else {
        return;
    };
    let Ok(mut refs) = state.staged_refs.lock() else {
        return;
    };

    for raw in paths {
        if staged_cache_path(&cache_dir, raw).is_none() {
            continue;
        }
        *refs.entry(raw.clone()).or_insert(0) += 1;
    }
}

/// Release the staged copies one transfer used and delete each file only once
/// its last reader is gone. A transfer that never retained a path still deletes
/// it immediately, which covers a preparation failure before the retain.
fn cleanup_staged_sources(state: &AppState, paths: &[String]) {
    // A transfer is done with any temp folder archives it was streaming.
    crate::staging::release(paths);
    cleanup_staged_cache(state, paths, true);
}

/// Release the Android cache copies, without touching temp folder archives.
///
/// `release_active` distinguishes the two callers: a finished transfer gives up
/// one reference and deletes the copy when the last one is gone, while a user
/// removing an item from the tray must not delete a file a running transfer is
/// still streaming. The transfer's own release will remove it afterwards.
fn cleanup_staged_cache(state: &AppState, paths: &[String], release_active: bool) {
    let Some(cache_dir) = staged_cache_dir(state) else {
        return;
    };

    let mut doomed = Vec::new();
    match state.staged_refs.lock() {
        Ok(mut refs) => {
            for raw in paths {
                let Some(path) = staged_cache_path(&cache_dir, raw) else {
                    continue;
                };

                let remaining = refs
                    .get_mut(raw)
                    .map(|count| {
                        if release_active {
                            *count = count.saturating_sub(1);
                        }
                        *count
                    })
                    .unwrap_or(0);
                if remaining > 0 {
                    continue;
                }

                refs.remove(raw);
                doomed.push(path);
            }
        }
        Err(_) => {
            // A poisoned registry must not leak cache copies forever.
            doomed = paths
                .iter()
                .filter_map(|raw| staged_cache_path(&cache_dir, raw))
                .collect();
        }
    }

    for path in doomed {
        let is_android_descriptor = path
            .parent()
            .and_then(Path::file_name)
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.starts_with("staged_fd_"));
        if is_android_descriptor {
            if let Err(err) = state.store.blobs().unregister_external_file(&path) {
                eprintln!(
                    "opendrop: could not release Android document {}: {err}",
                    path.display()
                );
            }
        }
        if let Err(err) = std::fs::remove_file(&path) {
            eprintln!(
                "opendrop: could not remove staged file {}: {err}",
                path.display()
            );
        }
        if is_android_descriptor && let Some(parent) = path.parent() {
            let _ = std::fs::remove_dir(parent);
        }
    }
}

/// Delete the cache copies behind staged items the user removed or cleared.
/// Only app-cache `staged_*` / `shared_in/` files are eligible, so a normal
/// user file can never be removed by this command.
pub fn cleanup_staged_paths(state: &AppState, paths: &[String]) {
    // The user removed these items from the tray. Any archive or cache copy a
    // running transfer still holds stays on disk until that transfer releases
    // its own reference; otherwise it is deleted now.
    crate::staging::remove(paths);
    cleanup_staged_cache(state, paths, false);
}

/// Persist a terminal transfer state for the frontend history list. History is
/// a convenience, so a disk error must never fail the transfer itself.
pub(crate) async fn record_transfer(state: &AppState, record: TransferRecord) {
    if let Err(err) = state.storage.append_transfer_record(record).await {
        eprintln!("opendrop: failed to persist transfer history: {err:#}");
    }
}

/// Best display name for the endpoint we are sending to.
async fn peer_display_name(state: &AppState, remote: EndpointId) -> String {
    let endpoint_id = remote.to_string();
    state
        .peers()
        .await
        .into_iter()
        .find(|peer| peer.endpoint_id == endpoint_id)
        .map(|peer| peer.name)
        .unwrap_or_else(|| short_peer_id(&endpoint_id))
}

fn short_peer_id(endpoint_id: &str) -> String {
    let head: String = endpoint_id.chars().take(8).collect();
    format!("Device {head}")
}

pub fn emit_progress(state: &AppState, event: TransferProgressEvent) {
    // Every progress path funnels through here, so the system UI can never
    // drift out of sync with what the frontend banner shows.
    state.note_progress(&event);
    let _ = state.app.emit("transfer-progress", event);
}

fn is_terminal_status(status: &str) -> bool {
    matches!(status, "completed" | "declined" | "failed" | "cancelled")
}

/// Exponential backoff for transfer retries: 1 s, 2 s, 4 s, 8 s.
fn retry_delay(attempt: u32) -> Duration {
    RETRY_BASE_DELAY * 2u32.saturating_pow(attempt.saturating_sub(1))
}

/// Whole percent used in the "resuming from XX%" status line.
fn percent_of(done: u64, total: u64) -> u64 {
    done.min(total)
        .saturating_mul(100)
        .checked_div(total)
        .unwrap_or(0)
}

/// Reflect active transfers in the macOS menu bar and Dock badge: the title
/// shows the aggregate percentage and the badge shows how many transfers are in
/// flight. Every other platform is a no-op.
fn update_system_status(app: &AppHandle, active: usize, done: u64, total: u64) {
    #[cfg(target_os = "macos")]
    {
        use tauri::Manager;

        if let Some(tray) = app.tray_by_id(crate::TRAY_ID) {
            let title = match (active, total) {
                (0, _) => None,
                // Preparing/offering: active but not measurable yet.
                (_, 0) => Some("…".to_string()),
                _ => Some(format!("{}%", (done.saturating_mul(100) / total).min(100))),
            };
            let _ = tray.set_title(title);
        }

        if let Some(window) = app.get_webview_window("main") {
            let _ = window.set_badge_count((active > 0).then_some(active as i64));
        }
    }

    #[cfg(not(target_os = "macos"))]
    let _ = (app, active, done, total);
}

pub fn emit_failed(state: &AppState, transfer_id: &str, direction: &str, error: &str) {
    emit_progress(
        state,
        TransferProgressEvent {
            transfer_id: transfer_id.to_string(),
            direction: direction.to_string(),
            peer_name: String::new(),
            item_count: 0,
            file_name: "Transfer".into(),
            bytes_transferred: 0,
            total_bytes: 0,
            speed_bps: 0,
            connection_type: "unknown".into(),
            status: "failed".into(),
            error: Some(error.to_string()),
        },
    );
}

fn connection_type(connection: &Connection) -> String {
    let paths = connection.paths();
    if let Some(path) = paths.iter().find(|path| path.is_selected()) {
        return if path.is_ip() { "direct" } else { "relay" }.to_string();
    }
    if paths.iter().any(|path| path.is_ip()) {
        "direct".to_string()
    } else if paths.iter().any(|path| path.is_relay()) {
        "relay".to_string()
    } else {
        "unknown".to_string()
    }
}

/// The ticket must belong to the peer that sent the offer, otherwise the
/// payload could be pulled from an unrelated endpoint.
fn verify_ticket_sender(ticket_id: EndpointId, sender: EndpointId) -> Result<()> {
    if ticket_id != sender {
        bail!("offer ticket points at a different endpoint than the sender");
    }
    Ok(())
}

/// Manifest names are authored with `/`, but a sanitized path round-trips
/// through `PathBuf` and comes back with `\` on Windows. Compare both sides in
/// one canonical form so a nested collection is not rejected there.
fn manifest_name(name: &str) -> String {
    name.replace('\\', "/")
}

/// Check the downloaded collection against the manifest the user approved.
///
/// `actual` holds the sanitized relative path and size of every downloaded
/// entry. The offer is rejected unless the file count, names and per-file sizes
/// match and the sum does not exceed the offered total.
fn verify_offer_manifest(
    expected: &[TransferItem],
    actual: &[(String, u64)],
    offered_total: u64,
) -> Result<()> {
    if expected.len() != actual.len() {
        bail!(
            "offer listed {} file(s) but the payload contains {}",
            expected.len(),
            actual.len()
        );
    }

    let mut remaining: BTreeMap<String, u64> = BTreeMap::new();
    for item in expected {
        let entry = remaining
            .entry(manifest_name(&item.relative_path))
            .or_default();
        *entry = entry.saturating_add(item.size);
    }

    let mut total = 0u64;
    for (path, size) in actual {
        let path = manifest_name(path);
        let Some(expected_size) = remaining.remove(&path) else {
            bail!("payload contains a file that was not offered: {path}");
        };
        if expected_size != *size {
            bail!("size mismatch for {path}: offered {expected_size} bytes, received {size}");
        }
        total = total.saturating_add(*size);
    }

    if let Some(name) = remaining.keys().next() {
        bail!("payload is missing an offered file: {name}");
    }
    if total > offered_total {
        bail!("payload ({total} bytes) exceeds the offered total ({offered_total} bytes)");
    }

    Ok(())
}

/// Turn a peer-supplied collection name into a path that cannot escape the
/// download directory.
fn safe_relative_path(name: &str) -> Result<PathBuf> {
    if name.contains('\0') {
        bail!("collection contained a NUL byte in a file name");
    }

    let normalized = name.replace('\\', "/");
    let mut relative = PathBuf::new();
    for segment in normalized.split('/') {
        if segment.is_empty() || segment == "." {
            continue;
        }
        if segment == ".." {
            bail!("collection contained a parent-directory escape");
        }
        if !crate::file_names::is_safe_component(segment) {
            bail!("collection contained an unsafe file name");
        }
        relative.push(segment);
    }

    if relative.as_os_str().is_empty() {
        bail!("collection contained an empty file name");
    }
    if !relative
        .components()
        .all(|component| matches!(component, Component::Normal(_)))
    {
        bail!("collection contained an unsafe path component");
    }

    Ok(relative)
}

/// Offered paths that already exist in `destination`, in manifest order.
fn find_conflicts(destination: &Path, items: &[TransferItem]) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut conflicts = Vec::new();
    for item in items {
        let Ok(relative) = safe_relative_path(&item.relative_path) else {
            continue;
        };
        let target = destination.join(relative);
        if std::fs::symlink_metadata(&target).is_ok() && seen.insert(target) {
            conflicts.push(item.relative_path.clone());
        }
    }
    conflicts
}

fn unique_path(path: PathBuf) -> PathBuf {
    if !path.exists() {
        return path;
    }

    let parent = path.parent().map(Path::to_path_buf).unwrap_or_default();
    let stem = path
        .file_stem()
        .map(|stem| stem.to_string_lossy().to_string())
        .unwrap_or_else(|| "file".to_string());
    let extension = path
        .extension()
        .map(|extension| format!(".{}", extension.to_string_lossy()))
        .unwrap_or_default();

    for index in 1u32.. {
        let candidate = parent.join(format!("{stem} ({index}){extension}"));
        if !candidate.exists() {
            return candidate;
        }
    }
    unreachable!("u32 name suffixes are finite")
}

/// Create a new transfer id for IPC responses.
pub fn new_transfer_id() -> String {
    Uuid::new_v4().to_string()
}

/// Deterministic 4-digit short authentication string for a pairing.
///
/// Endpoint ids are case-insensitive; sorting them makes the code identical on
/// both devices no matter who initiated the pairing, so each human can confirm
/// the digits match before approving.
pub fn compute_sas_code(id_a: &str, id_b: &str) -> String {
    let mut ids = [id_a.trim().to_lowercase(), id_b.trim().to_lowercase()];
    ids.sort();

    let mut hasher = blake3::Hasher::new();
    hasher.update(ids[0].as_bytes());
    hasher.update(b"\0");
    hasher.update(ids[1].as_bytes());
    let digest = hasher.finalize();
    let bytes = digest.as_bytes();
    let value = u16::from_be_bytes([bytes[0], bytes[1]]) as u32;
    format!("{:04}", value % 10_000)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presence_expires_after_the_ttl() {
        let now = Instant::now();
        assert!(presence_fresh(now, now));
        assert!(presence_fresh(
            now,
            now + PRESENCE_TTL - Duration::from_secs(1)
        ));
        assert!(!presence_fresh(now, now + PRESENCE_TTL));
    }

    #[test]
    fn clipboard_log_is_bounded_and_collapses_repeats() {
        let mut log = VecDeque::new();
        let limit = CLIPBOARD_LOG_LIMIT;

        for index in 0..(limit + 5) {
            store_clip(
                &mut log,
                ClipboardDirection::Sent,
                &format!("clip {index}"),
                None,
            );
        }

        let newest = format!("clip {}", limit + 4);
        assert_eq!(log.len(), limit, "the log is capped");
        assert_eq!(
            log.front().map(|entry| entry.text.as_str()),
            Some(newest.as_str()),
            "newest clip is first"
        );

        let head_id = log
            .front()
            .map(|entry| entry.id.clone())
            .unwrap_or_default();
        let repeated = store_clip(&mut log, ClipboardDirection::Sent, &newest, None);
        assert_eq!(log.len(), limit, "a repeat does not grow the log");
        assert_eq!(
            repeated.id, head_id,
            "the head row is refreshed, not replaced"
        );

        let received = store_clip(
            &mut log,
            ClipboardDirection::Received,
            &newest,
            Some("peer"),
        );
        assert_eq!(received.direction, ClipboardDirection::Received);
        assert_eq!(log.len(), limit, "the log stays capped in both directions");
    }

    #[test]
    fn persisted_clipboard_history_round_trips_and_ignores_bad_files() {
        let dir = std::env::temp_dir().join(format!("opendrop-clip-{}", Uuid::new_v4()));
        let path = dir.join("clipboard-history.json");

        let entries = vec![
            ClipboardEntry {
                id: "newest".into(),
                text: "second value".into(),
                direction: ClipboardDirection::Received,
                peer_id: Some("peer".into()),
                timestamp: 2,
            },
            ClipboardEntry {
                id: "older".into(),
                text: "first value".into(),
                direction: ClipboardDirection::Sent,
                peer_id: None,
                timestamp: 1,
            },
        ];
        write_clipboard_file(&path, &entries).expect("history is written");

        let loaded = read_clipboard_file(&path);
        assert_eq!(loaded.len(), 2, "every entry survives a round trip");
        assert_eq!(loaded[0].text, "second value");
        assert_eq!(loaded[1].direction, ClipboardDirection::Sent);

        // A newer format is ignored rather than misread.
        let wrong_version = ClipboardFile {
            version: CLIPBOARD_FILE_VERSION + 1,
            entries: entries.clone(),
        };
        std::fs::write(&path, serde_json::to_vec(&wrong_version).unwrap()).unwrap();
        assert!(read_clipboard_file(&path).is_empty());

        // Blank and oversized values never come back.
        let junk = ClipboardFile {
            version: CLIPBOARD_FILE_VERSION,
            entries: vec![
                ClipboardEntry {
                    id: "blank".into(),
                    text: "   ".into(),
                    direction: ClipboardDirection::Sent,
                    peer_id: None,
                    timestamp: 3,
                },
                ClipboardEntry {
                    id: "huge".into(),
                    text: "a".repeat(MAX_LIVE_CLIPBOARD_BYTES + 1),
                    direction: ClipboardDirection::Sent,
                    peer_id: None,
                    timestamp: 4,
                },
            ],
        };
        std::fs::write(&path, serde_json::to_vec(&junk).unwrap()).unwrap();
        assert!(read_clipboard_file(&path).is_empty());

        // Corrupt JSON does not take the engine down.
        std::fs::write(&path, b"not json").unwrap();
        assert!(read_clipboard_file(&path).is_empty());

        remove_clipboard_file(&path).expect("history is removed");
        assert!(!path.exists());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn clips_expire_past_the_retention_window() {
        let now = 1_800_000_000_000u64;
        let hour = 3_600_000u64;
        let mut log = VecDeque::from(vec![
            ClipboardEntry {
                id: "recent".into(),
                text: "recent".into(),
                direction: ClipboardDirection::Sent,
                peer_id: None,
                timestamp: now - hour,
            },
            ClipboardEntry {
                id: "old".into(),
                text: "old".into(),
                direction: ClipboardDirection::Received,
                peer_id: Some("peer".into()),
                timestamp: now - 25 * hour,
            },
        ]);

        assert_eq!(expire_clips(&mut log, 24, now), 1);
        assert_eq!(log.len(), 1, "only the clip inside the window remains");
        assert_eq!(log.front().map(|entry| entry.text.as_str()), Some("recent"));

        assert_eq!(
            expire_clips(&mut log, 0, now),
            0,
            "zero hours never expires"
        );
        assert_eq!(log.len(), 1);

        // Everything can expire, leaving an empty view.
        assert_eq!(expire_clips(&mut log, 1, now + 48 * hour), 1);
        assert!(log.is_empty());
    }

    #[test]
    fn safe_relative_path_accepts_nested_files() {
        assert_eq!(
            safe_relative_path("folder/sub/file.txt").unwrap(),
            PathBuf::from("folder").join("sub").join("file.txt")
        );
    }

    #[test]
    fn safe_relative_path_normalizes_windows_separators() {
        assert_eq!(
            safe_relative_path("folder\\file.txt").unwrap(),
            PathBuf::from("folder").join("file.txt")
        );
    }

    #[test]
    fn safe_relative_path_strips_leading_root() {
        assert_eq!(
            safe_relative_path("/etc/passwd").unwrap(),
            PathBuf::from("etc").join("passwd")
        );
    }

    #[test]
    fn safe_relative_path_rejects_escapes() {
        for bad in [
            "..",
            "../secret",
            "folder/../../secret",
            "folder/..",
            "folder/../..",
        ] {
            assert!(
                safe_relative_path(bad).is_err(),
                "expected rejection: {bad}"
            );
        }
    }

    #[test]
    fn safe_relative_path_rejects_empty_and_nul() {
        assert!(safe_relative_path("").is_err());
        assert!(safe_relative_path(".").is_err());
        assert!(safe_relative_path("./").is_err());
        assert!(safe_relative_path("folder/\0file").is_err());
    }

    #[test]
    fn find_conflicts_reports_only_existing_offered_paths() {
        let dir = std::env::temp_dir().join(format!("opendrop-conflicts-{}", Uuid::new_v4()));
        std::fs::create_dir_all(dir.join("folder")).unwrap();
        std::fs::write(dir.join("folder/existing.txt"), b"old").unwrap();
        std::fs::write(dir.join("other.txt"), b"other").unwrap();

        let items = vec![
            item("new.txt", 3),
            item("folder/existing.txt", 5),
            item("folder/new.txt", 3),
            item("folder\\existing.txt", 5),
        ];
        assert_eq!(
            find_conflicts(&dir, &items),
            vec!["folder/existing.txt".to_string()]
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn dedupe_name_adds_numeric_suffixes() {
        let mut seen = HashSet::new();
        assert_eq!(dedupe_name("report.pdf".into(), &mut seen), "report.pdf");
        assert_eq!(
            dedupe_name("report.pdf".into(), &mut seen),
            "report (2).pdf"
        );
        assert_eq!(
            dedupe_name("report.pdf".into(), &mut seen),
            "report (3).pdf"
        );
    }

    #[test]
    fn dedupe_name_keeps_distinct_directories() {
        let mut seen = HashSet::new();
        assert_eq!(
            dedupe_name("folder/a.txt".into(), &mut seen),
            "folder/a.txt"
        );
        assert_eq!(dedupe_name("other/a.txt".into(), &mut seen), "other/a.txt");
    }

    #[test]
    fn sas_code_is_symmetric_and_four_digits() {
        let a = "AbCd1234Ef567890";
        let b = "deadbeef99aabbcc";

        assert_eq!(compute_sas_code(a, b), compute_sas_code(b, a));
        assert_eq!(
            compute_sas_code(a, b),
            compute_sas_code(" abcd1234ef567890 ", b)
        );

        let code = compute_sas_code(a, b);
        assert_eq!(code.len(), 4);
        assert!(code.chars().all(|c| c.is_ascii_digit()));
        assert_ne!(code, compute_sas_code(a, "another-endpoint"));
    }

    #[test]
    fn dedupe_name_handles_extensionless_files() {
        let mut seen = HashSet::new();
        assert_eq!(dedupe_name("README".into(), &mut seen), "README");
        assert_eq!(dedupe_name("README".into(), &mut seen), "README (2)");
    }

    fn item(path: &str, size: u64) -> TransferItem {
        TransferItem {
            relative_path: path.to_string(),
            size,
        }
    }

    #[test]
    fn offer_manifest_accepts_the_offered_payload() {
        let expected = vec![item("photo.jpg", 10), item("folder/a.txt", 5)];
        let actual = vec![
            ("folder/a.txt".to_string(), 5),
            ("photo.jpg".to_string(), 10),
        ];

        assert!(verify_offer_manifest(&expected, &actual, 15).is_ok());
    }

    #[test]
    fn offer_manifest_compares_paths_independently_of_separators() {
        // On Windows the sanitized `PathBuf` renders `folder/a.txt` as
        // `folder\a.txt`; the offer still uses forward slashes.
        let expected = vec![item("folder/a.txt", 5), item("folder\\b.txt", 6)];
        let actual = vec![
            ("folder\\a.txt".to_string(), 5),
            ("folder/b.txt".to_string(), 6),
        ];
        assert!(verify_offer_manifest(&expected, &actual, 11).is_ok());
    }

    #[test]
    fn offer_manifest_rejects_altered_payloads() {
        let expected = vec![item("photo.jpg", 10)];

        // Different size.
        assert!(verify_offer_manifest(&expected, &[("photo.jpg".to_string(), 11)], 10).is_err());
        // Extra file that was never offered.
        assert!(
            verify_offer_manifest(
                &expected,
                &[("photo.jpg".to_string(), 10), ("extra.sh".to_string(), 1)],
                10
            )
            .is_err()
        );
        // Missing file.
        assert!(verify_offer_manifest(&expected, &[], 10).is_err());
        // Renamed file.
        assert!(verify_offer_manifest(&expected, &[("other.jpg".to_string(), 10)], 10).is_err());
        // Total larger than what was offered (identical entries summed).
        assert!(
            verify_offer_manifest(
                &[item("a", 6), item("b", 6)],
                &[("a".to_string(), 6), ("b".to_string(), 6)],
                11
            )
            .is_err()
        );
    }

    #[test]
    fn ticket_must_belong_to_the_offering_sender() {
        let sender = iroh::SecretKey::generate().public();
        let other = iroh::SecretKey::generate().public();

        assert!(verify_ticket_sender(sender, sender).is_ok());
        assert!(verify_ticket_sender(other, sender).is_err());
    }

    #[test]
    fn clipboard_and_notification_sync_reject_unpaired_senders() {
        // Both inbound arms (ClipboardSync and PhoneNotification) call this
        // guard with the authenticated sender id before touching the clipboard
        // or the notification feed.
        assert!(ensure_paired_for_sync(true, "paired-peer").is_ok());
        assert!(ensure_paired_for_sync(false, "stranger").is_err());
    }

    #[test]
    fn duplicate_clipboard_hashes_are_suppressed() {
        let mut last = None;

        assert!(note_clipboard_hash(&mut last, "hash-a"));
        assert!(
            !note_clipboard_hash(&mut last, "hash-a"),
            "the same clip must not be echoed back"
        );

        assert!(note_clipboard_hash(&mut last, "hash-b"));
        assert!(!note_clipboard_hash(&mut last, "hash-b"));

        // Returning to an older value is a real change, not a duplicate.
        assert!(note_clipboard_hash(&mut last, "hash-a"));
    }

    #[test]
    fn live_clipboard_accepts_larger_payloads_and_dedupes() {
        let mut last = None;
        let document = "x".repeat(MAX_LIVE_CLIPBOARD_BYTES);

        assert!(
            take_fresh_live_clipboard(&mut last, &document).is_some(),
            "the 256 KB budget must accept a payload at the limit"
        );
        assert!(
            take_fresh_live_clipboard(&mut last, &document).is_none(),
            "the same live payload must not be announced twice"
        );

        let oversized = "x".repeat(MAX_LIVE_CLIPBOARD_BYTES + 1);
        assert!(take_fresh_live_clipboard(&mut last, &oversized).is_none());
        assert!(take_fresh_live_clipboard(&mut last, " \n\t").is_none());
    }

    #[test]
    fn clipboard_scope_parsing_defaults_to_paired() {
        assert_eq!(ClipboardSyncScope::parse("all"), ClipboardSyncScope::All);
        assert_eq!(
            ClipboardSyncScope::parse(" ALL_DISCOVERED "),
            ClipboardSyncScope::All
        );
        assert_eq!(
            ClipboardSyncScope::parse("paired"),
            ClipboardSyncScope::Paired
        );
        // Anything a future/older frontend writes must not widen the audience.
        assert_eq!(
            ClipboardSyncScope::parse("everyone-on-the-internet"),
            ClipboardSyncScope::Paired
        );
        assert!(!ClipboardSyncScope::Paired.includes_discovered());
        assert!(ClipboardSyncScope::All.includes_discovered());
    }

    #[test]
    fn applied_remote_hash_only_suppresses_echoes_inside_the_window() {
        let applied = AppliedRemoteClip {
            hash: "abc".into(),
            at: Instant::now(),
        };

        assert!(applied.matches("abc", Instant::now()));
        assert!(applied.matches("abc", applied.at + Duration::from_secs(5)));
        assert!(!applied.matches("abc", applied.at + Duration::from_secs(30)));
        assert!(!applied.matches("other", Instant::now()));
    }

    #[test]
    fn sha256_matches_the_standard_vector() {
        assert_eq!(
            sha256_hex("abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn persisted_notification_feed_round_trips_and_ignores_bad_files() {
        let dir = std::env::temp_dir().join(format!("opendrop-feed-{}", Uuid::new_v4()));
        let path = dir.join("phone-notifications.json");

        let entries = vec![
            PhoneNotification {
                id: "newest".into(),
                package_name: "com.example.chat".into(),
                app_name: "Chat".into(),
                title: "Newest".into(),
                text: "hello".into(),
                timestamp: 2,
                dismissed: false,
            },
            PhoneNotification {
                id: "older".into(),
                package_name: "com.example.mail".into(),
                app_name: "Mail".into(),
                title: "Older".into(),
                text: "world".into(),
                timestamp: 1,
                dismissed: false,
            },
        ];
        write_private_json(
            &path,
            &PhoneNotificationFile {
                version: PERSISTED_SYNC_FILE_VERSION,
                entries: entries.clone(),
            },
        )
        .expect("feed is written");
        let loaded = read_phone_notifications_file(&path);
        assert_eq!(loaded.len(), 2);
        assert_eq!(loaded[0].id, "newest");

        // Future versions are ignored instead of misread.
        write_private_json(
            &path,
            &PhoneNotificationFile {
                version: PERSISTED_SYNC_FILE_VERSION + 1,
                entries: entries.clone(),
            },
        )
        .unwrap();
        assert!(read_phone_notifications_file(&path).is_empty());

        // A huge file is capped.
        let many: Vec<_> = (0..PHONE_NOTIFICATION_LIMIT + 10)
            .map(|index| PhoneNotification {
                id: format!("id-{index}"),
                package_name: "pkg".into(),
                app_name: "App".into(),
                title: "t".into(),
                text: "x".into(),
                timestamp: index as u64,
                dismissed: false,
            })
            .collect();
        write_private_json(
            &path,
            &PhoneNotificationFile {
                version: PERSISTED_SYNC_FILE_VERSION,
                entries: many,
            },
        )
        .unwrap();
        assert_eq!(
            read_phone_notifications_file(&path).len(),
            PHONE_NOTIFICATION_LIMIT
        );

        // Corrupt JSON does not take the engine down.
        std::fs::write(&path, b"not json").unwrap();
        assert!(read_phone_notifications_file(&path).is_empty());
        remove_json_file(&path).expect("feed is removed");
        assert!(!path.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn notification_outbox_prunes_and_backoff_is_bounded() {
        let now = 1_800_000_000_000u64;
        let make = |id: &str, created: u64, pending: Vec<String>| QueuedNotification {
            notification: PhoneNotification {
                id: id.into(),
                package_name: "pkg".into(),
                app_name: "App".into(),
                title: "t".into(),
                text: "x".into(),
                timestamp: created,
                dismissed: false,
            },
            pending_peers: pending,
            attempts: 0,
            next_attempt_at: now,
            created_at: created,
        };
        let mut outbox = VecDeque::from(vec![
            make("fresh", now, vec!["peer".into()]),
            make(
                "expired",
                now - NOTIFICATION_OUTBOX_TTL_MS - 1,
                vec!["peer".into()],
            ),
            make("no-peers", now, vec![]),
        ]);
        prune_notification_outbox(&mut outbox, now);
        assert_eq!(outbox.len(), 1);
        assert_eq!(outbox[0].notification.id, "fresh");

        let mut many = VecDeque::new();
        for index in 0..(NOTIFICATION_OUTBOX_LIMIT + 5) {
            many.push_back(make(&format!("id-{index}"), now, vec!["peer".into()]));
        }
        prune_notification_outbox(&mut many, now);
        assert_eq!(many.len(), NOTIFICATION_OUTBOX_LIMIT);

        assert_eq!(notification_retry_delay(0), NOTIFICATION_RETRY_BASE_MS);
        assert!(notification_retry_delay(2) > notification_retry_delay(0));
        assert_eq!(
            notification_retry_delay(20),
            NOTIFICATION_RETRY_MAX_MS,
            "backoff must cap"
        );
    }

    #[test]
    fn pending_android_clipboard_file_is_bounded_and_expires() {
        let dir = std::env::temp_dir().join(format!("opendrop-pending-{}", Uuid::new_v4()));
        let path = dir.join("android-clipboard-pending.json");
        let now = 1_800_000_000_000u64;

        let entries = vec![
            PendingAndroidClipboard {
                text: "newest".into(),
                timestamp: now,
            },
            PendingAndroidClipboard {
                text: "old".into(),
                timestamp: now - ANDROID_CLIPBOARD_PENDING_TTL_MS - 1,
            },
            PendingAndroidClipboard {
                text: "   ".into(),
                timestamp: now,
            },
        ];
        write_private_json(
            &path,
            &PendingAndroidClipboardFile {
                version: PERSISTED_SYNC_FILE_VERSION,
                entries,
            },
        )
        .unwrap();
        let loaded = read_pending_android_clipboard_file(&path, now);
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].text, "newest");

        // More than the limit only keeps the first few.
        let many = (0..ANDROID_CLIPBOARD_PENDING_LIMIT + 3)
            .map(|index| PendingAndroidClipboard {
                text: format!("clip-{index}"),
                timestamp: now,
            })
            .collect();
        write_private_json(
            &path,
            &PendingAndroidClipboardFile {
                version: PERSISTED_SYNC_FILE_VERSION,
                entries: many,
            },
        )
        .unwrap();
        assert_eq!(
            read_pending_android_clipboard_file(&path, now).len(),
            ANDROID_CLIPBOARD_PENDING_LIMIT
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn notification_fields_are_capped_and_ids_are_filled() {
        let notification = normalize_notification(PhoneNotification {
            id: "   ".into(),
            package_name: " com.example.chat ".into(),
            app_name: "Chat".into(),
            title: "x".repeat(NOTIFICATION_TEXT_CHARS + 10),
            text: String::new(),
            timestamp: 42,
            dismissed: false,
        });

        assert_eq!(notification.package_name, "com.example.chat");
        assert_eq!(notification.id, "com.example.chat:42");
        assert_eq!(notification.title.chars().count(), NOTIFICATION_TEXT_CHARS);
    }
}
