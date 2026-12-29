//! mDNS advertisement and TCP accept loop for the Quick Share receiver.
//!
//! Android finds a receiver through the undocumented
//! `_FC9F5ED42C8A._tcp.local.` service, whose instance name and `n` TXT record
//! are both base64url-encoded blobs of the endpoint's identity. The TCP port is
//! an ephemeral port chosen by the OS, which is why the listener must be bound
//! before the service record is registered.

use std::{
    collections::HashMap,
    net::{IpAddr, SocketAddr},
    sync::{Arc, Mutex},
    time::Duration,
};

use anyhow::{Context, Result, anyhow};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use mdns_sd::{Receiver, ResolvedService, ServiceDaemon, ServiceEvent, ServiceInfo};
use rand::Rng;
use tauri::{AppHandle, Emitter, Manager};
use tokio::{
    net::TcpListener,
    sync::{Mutex as AsyncMutex, mpsc, oneshot},
    task::JoinHandle,
};

use crate::{
    engine::Engine,
    models::{
        ConflictPolicy, OfferDecision, OutboundPinEvent, QuickSharePeer, TransferItem,
        TransferOffer, TransferProgressEvent, TransferRecord, now_millis,
    },
};

use super::{
    ble::BleAdvertiser,
    receiver::{self, FinishedTransfer, OfferInfo, ReceiverConfig, ReceiverEvent},
    sender::{self, OutboundFile, SendOutcome, SendRequest, SenderEvent},
};

pub const SERVICE_TYPE: &str = "_FC9F5ED42C8A._tcp.local.";

struct Running {
    daemon: ServiceDaemon,
    accept: JoinHandle<()>,
    browse: JoinHandle<()>,
    /// Held only for its drop side effect: `None` when Bluetooth is off,
    /// unauthorized or absent. The mDNS record carries discovery either way.
    _ble: Option<BleAdvertiser>,
}

/// One mDNS-discovered Android Quick Share receiver.
#[derive(Clone)]
struct Target {
    peer: QuickSharePeer,
    addresses: Vec<IpAddr>,
    fullname: String,
}

/// Receives Quick Share transfers while the `quick_share_enabled` setting is on.
pub struct QuickShareManager {
    app: AppHandle,
    running: AsyncMutex<Option<Running>>,
    /// Discovered Android targets, keyed by their four-byte endpoint id.
    targets: Arc<Mutex<HashMap<String, Target>>>,
    /// Offers shown in `OfferModal`, keyed by the transfer id the UI answers
    /// with. Separate from the P2P engine's map because the two transports can
    /// coincidentally mint the same-looking ids.
    pending: Arc<Mutex<HashMap<String, oneshot::Sender<OfferDecision>>>>,
}

impl QuickShareManager {
    pub fn new(app: AppHandle) -> Self {
        Self {
            app,
            running: AsyncMutex::new(None),
            targets: Arc::new(Mutex::new(HashMap::new())),
            pending: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// Bind a port, advertise the service and begin accepting connections.
    /// Calling this while already running is a no-op.
    pub async fn start(&self) -> Result<()> {
        let mut running = self.running.lock().await;
        if running.is_some() {
            return Ok(());
        }

        let listener = TcpListener::bind(("0.0.0.0", 0))
            .await
            .context("binding the Quick Share listener")?;
        let port = listener.local_addr()?.port();

        let endpoint_id = random_endpoint_id();
        let instance = instance_name(endpoint_id.as_bytes());
        let hostname = machine_name();
        let txt = URL_SAFE_NO_PAD.encode(endpoint_info(&hostname));
        let host = format!("{instance}.local.");

        let service = ServiceInfo::new(
            SERVICE_TYPE,
            &instance,
            &host,
            // Empty address + auto tracking keeps the record valid across Wi-Fi
            // changes instead of pinning the boot-time interface.
            "",
            port,
            &[("n", txt.as_str())][..],
        )
        .context("building the Quick Share mDNS record")?
        .enable_addr_auto();

        let daemon = ServiceDaemon::new().context("starting the mDNS daemon")?;
        daemon
            .register(service)
            .context("registering the Quick Share mDNS service")?;

        // Browse for other Quick Share receivers on the same daemon. The
        // advertisement and the browser share one socket, so enabling Quick
        // Share costs no extra multicast listener. The browser must filter our
        // own instance name or macOS would list itself in its own Send view.
        let receiver = daemon
            .browse(SERVICE_TYPE)
            .context("browsing for Quick Share receivers")?;
        let app_for_browse = self.app.clone();
        let targets = self.targets.clone();
        let own_instance = instance.clone();
        let browse = tokio::spawn(async move {
            browse_loop(receiver, app_for_browse, targets, own_instance).await;
        });

        let app = self.app.clone();
        let pending = self.pending.clone();
        let accept = tokio::spawn(async move { accept_loop(listener, app, pending).await });

        // Not fatal: the BLE beacon is a wake-up hint, and several supported
        // configurations (Bluetooth off, permission denied, an old Mac) cannot
        // carry it. Android still finds the mDNS record over Wi-Fi.
        let ble = match BleAdvertiser::start().await {
            Ok(advertiser) => Some(advertiser),
            Err(err) => {
                eprintln!("opendrop: Quick Share BLE advertising unavailable: {err:#}");
                None
            }
        };

        *running = Some(Running {
            daemon,
            accept,
            browse,
            _ble: ble,
        });
        Ok(())
    }

    /// Withdraw the service, stop accepting and forget pending offers.
    pub async fn stop(&self) {
        let mut running = self.running.lock().await;
        // Dropping `Running` drops the advertiser, which withdraws the BLE
        // beacon and waits for its worker thread.
        if let Some(running) = running.take() {
            running.accept.abort();
            running.browse.abort();
            let _ = running.daemon.shutdown();
        }
        if let Ok(mut targets) = self.targets.lock() {
            targets.clear();
        }
        let _ = self
            .app
            .emit("quickshare-peers-updated", Vec::<QuickSharePeer>::new());
        if let Ok(mut pending) = self.pending.lock() {
            pending.clear();
        }
    }

    /// Current Quick Share neighbours, sorted for a stable UI.
    pub fn peers(&self) -> Vec<QuickSharePeer> {
        let mut peers: Vec<QuickSharePeer> = self
            .targets
            .lock()
            .map(|targets| targets.values().map(|target| target.peer.clone()).collect())
            .unwrap_or_default();
        peers.sort_by(|left, right| {
            left.name
                .to_ascii_lowercase()
                .cmp(&right.name.to_ascii_lowercase())
        });
        peers
    }

    /// Send files and/or text to a discovered Android Quick Share device.
    ///
    /// Returns the transfer id immediately; progress and the verification PIN
    /// arrive on the usual event channels.
    pub async fn send_to_quickshare(
        &self,
        peer_id: &str,
        paths: Vec<String>,
        text: Option<String>,
    ) -> Result<String> {
        let target = self
            .targets
            .lock()
            .ok()
            .and_then(|targets| targets.get(peer_id).cloned())
            .ok_or_else(|| anyhow!("that Quick Share device is no longer nearby"))?;

        if paths.is_empty() && text.as_deref().unwrap_or_default().is_empty() {
            return Err(anyhow!("select at least one file or folder"));
        }

        let transfer_id = uuid::Uuid::new_v4().to_string();
        let engine = self.app.state::<Arc<Engine>>().inner().clone();
        let device_name = engine
            .state()
            .await
            .map_err(|err| anyhow!("{err}"))?
            .identity()
            .await
            .device_name;
        let cache_dir = self
            .app
            .path()
            .app_cache_dir()
            .context("Tauri did not provide an app cache directory")?
            .join("staged_archives");

        let app = self.app.clone();
        let task_transfer_id = transfer_id.clone();
        let task_peer_name = target.peer.name.clone();

        tokio::spawn(async move {
            // Report preparing immediately so zipping a folder does not leave
            // the UI sitting on a bare spinner with no progress banner.
            let _ = app.emit(
                "transfer-progress",
                TransferProgressEvent {
                    transfer_id: task_transfer_id.clone(),
                    direction: "send".into(),
                    peer_name: task_peer_name.clone(),
                    item_count: paths.len(),
                    file_name: "Preparing files…".into(),
                    bytes_transferred: 0,
                    total_bytes: 0,
                    speed_bps: 0,
                    connection_type: "direct".into(),
                    status: "preparing".into(),
                    error: None,
                },
            );

            // A folder has to become a file before Android can receive it.
            // `prepare_for_transfer` marks any created ZIP as owned solely by
            // this task so `release` removes it when the transfer finishes.
            let prepared = match tauri::async_runtime::spawn_blocking(move || {
                crate::staging::prepare_for_transfer(paths, &cache_dir)
            })
            .await
            {
                Ok(Ok(prepared)) => prepared,
                Ok(Err(err)) => {
                    let _ = app.emit(
                        "transfer-progress",
                        TransferProgressEvent {
                            transfer_id: task_transfer_id,
                            direction: "send".into(),
                            peer_name: task_peer_name,
                            item_count: 0,
                            file_name: "Transfer".into(),
                            bytes_transferred: 0,
                            total_bytes: 0,
                            speed_bps: 0,
                            connection_type: "direct".into(),
                            status: "failed".into(),
                            error: Some(format!("{err:#}")),
                        },
                    );
                    return;
                }
                Err(err) => {
                    let _ = app.emit(
                        "transfer-progress",
                        TransferProgressEvent {
                            transfer_id: task_transfer_id,
                            direction: "send".into(),
                            peer_name: task_peer_name,
                            item_count: 0,
                            file_name: "Transfer".into(),
                            bytes_transferred: 0,
                            total_bytes: 0,
                            speed_bps: 0,
                            connection_type: "direct".into(),
                            status: "failed".into(),
                            error: Some(format!("folder staging task failed: {err}")),
                        },
                    );
                    return;
                }
            };

            let staged_paths: Vec<String> = prepared.iter().map(|item| item.path.clone()).collect();
            let files: Vec<OutboundFile> = prepared
                .iter()
                .enumerate()
                .map(|(index, item)| OutboundFile {
                    path: std::path::PathBuf::from(&item.path),
                    name: item.name.clone(),
                    size: item.size,
                    mime_type: sender::mime_for_name(&item.name),
                    payload_id: index as i64 + 1,
                })
                .collect();

            // History mirrors the real files on the wire, so a folder shows up
            // as the `.zip` archive that was actually transferred.
            let record_items: Vec<TransferItem> = prepared
                .iter()
                .map(|item| TransferItem {
                    relative_path: item.name.clone(),
                    size: item.size,
                })
                .collect();
            let record_total: u64 = record_items.iter().map(|item| item.size).sum();

            let request = SendRequest {
                transfer_id: task_transfer_id.clone(),
                device_name,
                endpoint_id: random_endpoint_id(),
                files,
                text,
            };
            let task_record = TransferRecord {
                transfer_id: task_transfer_id.clone(),
                direction: "send".into(),
                peer_name: task_peer_name.clone(),
                items: record_items,
                total_size: record_total,
                saved_path: None,
                saved_paths: Vec::new(),
                status: "failed".into(),
                timestamp: now_millis(),
            };

            let (events, mut inbox) = mpsc::unbounded_channel();
            let pump_app = app.clone();
            let pump_transfer = task_transfer_id.clone();
            let pump_peer_name = task_peer_name.clone();
            let pump = tokio::spawn(async move {
                while let Some(event) = inbox.recv().await {
                    match event {
                        SenderEvent::Pin(pin) => {
                            let _ = pump_app.emit(
                                "outbound-pin",
                                OutboundPinEvent {
                                    transfer_id: pump_transfer.clone(),
                                    peer_name: pump_peer_name.clone(),
                                    pin,
                                },
                            );
                        }
                        SenderEvent::Progress(progress) => {
                            let _ = pump_app.emit("transfer-progress", progress);
                        }
                    }
                }
            });

            let stream = match connect_any(&target).await {
                Ok(stream) => stream,
                Err(err) => {
                    let _ = app.emit(
                        "transfer-progress",
                        TransferProgressEvent {
                            transfer_id: task_transfer_id.clone(),
                            direction: "send".into(),
                            peer_name: task_peer_name.clone(),
                            item_count: 1,
                            file_name: task_peer_name.clone(),
                            bytes_transferred: 0,
                            total_bytes: 0,
                            speed_bps: 0,
                            connection_type: "direct".into(),
                            status: "failed".into(),
                            error: Some(format!("connecting to {task_peer_name}: {err:#}")),
                        },
                    );
                    record_quick_share(&app, &task_record).await;
                    crate::staging::release(&staged_paths);
                    return;
                }
            };

            let status = match sender::send(stream, request, events).await {
                Ok(SendOutcome::Completed) => "completed",
                Ok(SendOutcome::Declined) => "declined",
                Ok(SendOutcome::Failed) => "failed",
                Err(err) => {
                    eprintln!(
                        "opendrop: Quick Share send to {} failed: {err:#}",
                        task_peer_name
                    );
                    "failed"
                }
            };
            let _ = pump.await;
            let mut record = task_record;
            record.status = status.to_string();
            record.timestamp = now_millis();
            record_quick_share(&app, &record).await;
            crate::staging::release(&staged_paths);
        });

        Ok(transfer_id)
    }

    /// Answer an offer emitted by this receiver. Returns `false` when the id
    /// belongs to a P2P offer instead, so the command can fall through.
    pub fn resolve_offer(
        &self,
        transfer_id: &str,
        accept: bool,
        conflict_policy: ConflictPolicy,
    ) -> bool {
        let decision = self
            .pending
            .lock()
            .ok()
            .and_then(|mut pending| pending.remove(transfer_id));
        match decision {
            Some(decision) => {
                let _ = decision.send(OfferDecision {
                    accepted: accept,
                    conflict_policy,
                });
                true
            }
            None => false,
        }
    }
}

async fn browse_loop(
    receiver: Receiver<ServiceEvent>,
    app: AppHandle,
    targets: Arc<Mutex<HashMap<String, Target>>>,
    own_instance: String,
) {
    while let Ok(event) = receiver.recv_async().await {
        match event {
            ServiceEvent::ServiceResolved(info) => {
                // The browser sees our own advertisement like any other
                // receiver. Matching the instance name is enough to hide it;
                // comparing the fullname prefix also works when the daemon
                // appends a `.local.` suffix.
                if info.get_fullname().starts_with(&own_instance) {
                    continue;
                }
                let Some(target) = target_from_service(&info) else {
                    continue;
                };
                let changed = {
                    let Ok(mut map) = targets.lock() else {
                        continue;
                    };
                    let previous = map.get(&target.peer.endpoint_id);
                    let changed = previous.is_none_or(|old| {
                        old.peer.name != target.peer.name
                            || old.peer.address != target.peer.address
                            || old.peer.port != target.peer.port
                    });
                    map.insert(target.peer.endpoint_id.clone(), target);
                    changed
                };
                if changed {
                    publish_peers(&app, &targets);
                }
            }
            ServiceEvent::ServiceRemoved(_, fullname) => {
                let removed = targets
                    .lock()
                    .map(|mut map| {
                        let key = map
                            .iter()
                            .find(|(_, target)| target.fullname == fullname)
                            .map(|(key, _)| key.clone());
                        key.and_then(|key| map.remove(&key)).is_some()
                    })
                    .unwrap_or(false);
                if removed {
                    publish_peers(&app, &targets);
                }
            }
            _ => {}
        }
    }
}

/// Parse the base64url `n` TXT record Android publishes.
///
/// Layout: one version/device-type byte, four endpoint-id bytes, twelve
/// reserved bytes, then a length-prefixed UTF-8 name at offset 17/18.
fn target_from_service(info: &ResolvedService) -> Option<Target> {
    let encoded = info.get_property_val_str("n")?;
    let raw = URL_SAFE_NO_PAD.decode(encoded).ok()?;
    if raw.len() < 18 {
        return None;
    }

    let name_length = raw[17] as usize;
    let name = std::str::from_utf8(raw.get(18..18 + name_length)?)
        .ok()?
        .trim();
    if name.is_empty() {
        return None;
    }

    let mut addresses: Vec<IpAddr> = info
        .get_addresses()
        .iter()
        .map(|ip| ip.to_ip_addr())
        .collect();
    // IPv4 first: a dual-stack Android record often carries a link-local IPv6
    // address that is unreachable from a Mac on a different interface.
    addresses.sort_by_key(|address| address.is_ipv6());
    addresses.dedup();
    let address = addresses.first()?.to_string();

    Some(Target {
        peer: QuickSharePeer {
            endpoint_id: URL_SAFE_NO_PAD.encode(&raw[1..5]),
            name: name.to_string(),
            os: "android".to_string(),
            address,
            port: info.get_port(),
            device_type: device_type(raw[0]),
            kind: "quickshare".to_string(),
            last_seen: crate::models::now_millis(),
        },
        addresses,
        fullname: info.get_fullname().to_string(),
    })
}

/// Nearby Share device-type bits: bits 1..3 of the first `n` byte.
fn device_type(flags: u8) -> String {
    match (flags >> 1) & 0x07 {
        1 => "Phone",
        2 => "Tablet",
        3 => "Laptop",
        _ => "Android",
    }
    .to_string()
}

fn publish_peers(app: &AppHandle, targets: &Arc<Mutex<HashMap<String, Target>>>) {
    let mut peers: Vec<QuickSharePeer> = targets
        .lock()
        .map(|targets| targets.values().map(|target| target.peer.clone()).collect())
        .unwrap_or_default();
    peers.sort_by(|left, right| {
        left.name
            .to_ascii_lowercase()
            .cmp(&right.name.to_ascii_lowercase())
    });
    let _ = app.emit("quickshare-peers-updated", peers);
}

async fn connect_any(target: &Target) -> Result<tokio::net::TcpStream> {
    let mut last = None;
    for address in &target.addresses {
        let socket = SocketAddr::new(*address, target.peer.port);
        match tokio::time::timeout(
            Duration::from_secs(10),
            tokio::net::TcpStream::connect(socket),
        )
        .await
        {
            Ok(Ok(stream)) => {
                let _ = stream.set_nodelay(true);
                return Ok(stream);
            }
            Ok(Err(err)) => last = Some(anyhow!("{socket}: {err}")),
            Err(_) => last = Some(anyhow!("{socket}: connection timed out")),
        }
    }
    Err(last.unwrap_or_else(|| anyhow!("the receiver published no usable address")))
}

async fn accept_loop(
    listener: TcpListener,
    app: AppHandle,
    pending: Arc<Mutex<HashMap<String, oneshot::Sender<OfferDecision>>>>,
) {
    loop {
        let (stream, addr) = match listener.accept().await {
            Ok(accepted) => accepted,
            Err(err) => {
                eprintln!("opendrop: Quick Share listener stopped: {err}");
                break;
            }
        };

        let app = app.clone();
        let pending = pending.clone();
        tokio::spawn(async move {
            if let Err(err) = handle_connection(stream, app, pending).await {
                eprintln!("opendrop: Quick Share connection from {addr} failed: {err:#}");
            }
        });
    }
}

async fn handle_connection(
    stream: tokio::net::TcpStream,
    app: AppHandle,
    pending: Arc<Mutex<HashMap<String, oneshot::Sender<OfferDecision>>>>,
) -> Result<()> {
    // The configured download directory lives behind the lazily booted engine.
    // A Quick Share connection is the one path that could arrive before the UI
    // has ever asked for anything, so booting here is the intended fallback.
    let downloads_dir = resolve_download_dir(&app).await;

    let (events, mut inbox) = mpsc::unbounded_channel();
    let pump_app = app.clone();
    let pump_pending = pending.clone();
    let pump = tokio::spawn(async move {
        while let Some(event) = inbox.recv().await {
            match event {
                ReceiverEvent::Offer { offer, decision } => {
                    publish_offer(&pump_app, &pump_pending, offer, decision);
                }
                ReceiverEvent::Progress(progress) => {
                    let _ = pump_app.emit("transfer-progress", progress);
                }
                ReceiverEvent::Finished(finished) => {
                    record_finished(&pump_app, finished).await;
                }
            }
        }
    });

    let result = receiver::serve(stream, ReceiverConfig { downloads_dir }, events).await;
    // Dropping the sender inside `serve` closes the channel, so the pump drains
    // its last event and exits on its own.
    let _ = pump.await;
    result
}

async fn resolve_download_dir(app: &AppHandle) -> std::path::PathBuf {
    let engine = app.state::<Arc<Engine>>().inner().clone();
    match engine.state().await {
        Ok(state) => state.download_dir().await,
        Err(err) => {
            eprintln!("opendrop: Quick Share could not resolve the download dir: {err}");
            dirs::download_dir().unwrap_or_else(std::env::temp_dir)
        }
    }
}

/// Append a Quick Share transfer to the shared history file. Quick Share does
/// not run through the iroh engine, so the storage it writes into is resolved
/// here rather than borrowed from a caller.
async fn record_quick_share(app: &AppHandle, record: &TransferRecord) {
    let engine = app.state::<Arc<Engine>>().inner().clone();
    match engine.state().await {
        Ok(state) => crate::p2p::record_transfer(&state, record.clone()).await,
        Err(err) => eprintln!("opendrop: failed to record Quick Share history: {err}"),
    }
}

async fn record_finished(app: &AppHandle, finished: FinishedTransfer) {
    // Quick Share writes every file straight into the download directory. A
    // single file opens directly; a collection opens the directory that holds
    // all of them, matching the P2P receive history.
    let saved_path = match finished.saved_paths.as_slice() {
        [only] => Some(only.clone()),
        [first, ..] => std::path::Path::new(first)
            .parent()
            .map(|parent| parent.to_string_lossy().to_string()),
        [] => None,
    };
    let record = TransferRecord {
        transfer_id: finished.transfer_id,
        direction: "receive".into(),
        peer_name: finished.peer_name,
        items: finished.items,
        total_size: finished.total_size,
        saved_path,
        saved_paths: finished.saved_paths,
        status: finished.status,
        timestamp: now_millis(),
    };
    record_quick_share(app, &record).await;
}

fn publish_offer(
    app: &AppHandle,
    pending: &Arc<Mutex<HashMap<String, oneshot::Sender<OfferDecision>>>>,
    offer: OfferInfo,
    decision: oneshot::Sender<OfferDecision>,
) {
    let transfer_id = offer.transfer_id.clone();
    if let Ok(mut pending) = pending.lock() {
        pending.insert(transfer_id.clone(), decision);
    }

    let event = TransferOffer {
        transfer_id: transfer_id.clone(),
        sender_id: offer.sender_id,
        sender_name: offer.sender_name,
        sender_os: offer.sender_os,
        items: offer
            .files
            .iter()
            .map(|file| TransferItem {
                relative_path: file.name.clone(),
                size: file.size,
            })
            .collect(),
        total_size: offer.total_size,
        ticket: String::new(),
        pin: Some(offer.pin),
        // Quick Share offers carry no resume state; the receiver derives the
        // key from the authenticated sender and manifest if it ever needs one.
        resume_key: String::new(),
        resume: false,
        conflicts: offer.conflicts,
    };
    let _ = app.emit("incoming-offer", event);
    crate::reveal_window(app);

    // The receiver gives the user sixty seconds. Drop the channel just after so
    // a sheet nobody ever answered cannot pin a sender in the map forever.
    let pending = pending.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(61)).await;
        if let Ok(mut pending) = pending.lock() {
            pending.remove(&transfer_id);
        }
    });
}

/// `0x23` + 4-byte endpoint id + the fixed Nearby Share service id + two pad
/// bytes, encoded without padding as Android does.
fn instance_name(endpoint_id: &[u8]) -> String {
    let mut raw = Vec::with_capacity(10);
    raw.push(0x23);
    raw.extend_from_slice(&endpoint_id[..4]);
    raw.extend_from_slice(&[0xFC, 0x9F, 0x5E, 0x00, 0x00]);
    URL_SAFE_NO_PAD.encode(raw)
}

/// Version 0 + laptop/desktop device type (`2 << 1`), sixteen identification
/// bytes, then the length-prefixed UTF-8 name.
pub(crate) fn endpoint_info(name: &str) -> Vec<u8> {
    let name = name.as_bytes();
    let mut name_len = name.len().min(u8::MAX as usize);
    // A truncated name must still be valid UTF-8 or the receiver would echo
    // mojibake back to Android: back off from any continuation byte.
    while name_len > 0 && name_len < name.len() && (name[name_len] & 0xC0) == 0x80 {
        name_len -= 1;
    }
    let mut info = Vec::with_capacity(18 + name_len);
    info.push(0x04);
    info.extend_from_slice(&[0u8; 16]);
    info.push(name_len as u8);
    info.extend_from_slice(&name[..name_len]);
    info
}

/// The mDNS suffix that `hostname()` appends on macOS. Android renders the name
/// from `endpoint_info` verbatim in its share sheet, so it must not leak here.
const LOCAL_SUFFIX: &str = ".local";

fn machine_name() -> String {
    normalize_machine_name(&crate::models::default_device_name())
}

/// Strip the trailing `.local` and any stray dots, then fall back to a name
/// Android can show when the hostname was nothing but a suffix.
fn normalize_machine_name(hostname: &str) -> String {
    let hostname = hostname.trim().trim_end_matches('.');
    let name = match hostname.len().checked_sub(LOCAL_SUFFIX.len()) {
        Some(cut)
            if hostname.is_char_boundary(cut)
                && hostname[cut..].eq_ignore_ascii_case(LOCAL_SUFFIX) =>
        {
            hostname[..cut].trim_end_matches('.')
        }
        _ => hostname,
    };
    if name.is_empty() {
        "OpenDrop".to_string()
    } else {
        name.to_string()
    }
}

/// Four random ASCII alphanumerics, matching what Android puts in the mDNS
/// instance name and its logs.
pub fn random_endpoint_id() -> String {
    let mut bytes = [0u8; 4];
    rand::rng().fill_bytes(&mut bytes);
    bytes
        .iter()
        .map(|byte| {
            const ALPHABET: &[u8] =
                b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
            ALPHABET[*byte as usize % ALPHABET.len()] as char
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn txt_record_decodes_to_endpoint_info_carrying_the_name() {
        let hostname = normalize_machine_name("biswyaa-mac.local.");

        // Android base64url-decodes `n` before it even looks at the record, so
        // an encoding bug here is invisible until discovery silently fails.
        let txt = URL_SAFE_NO_PAD.encode(endpoint_info(&hostname));
        let decoded = URL_SAFE_NO_PAD.decode(txt).expect("n is valid base64url");

        // 1 version byte + 16 identification bytes + 1 length byte.
        assert!(decoded.len() >= 19, "decoded {decoded:?}");
        assert_eq!(decoded[0], 0x04);

        let name_len = decoded[17] as usize;
        assert!(name_len > 0, "Android drops records with an empty name");
        assert_eq!(decoded.len(), 18 + name_len);

        let name = std::str::from_utf8(&decoded[18..]).expect("name is UTF-8");
        assert_eq!(name, "biswyaa-mac");
    }

    #[test]
    fn normalize_machine_name_drops_the_suffix_and_keeps_a_fallback() {
        assert_eq!(normalize_machine_name("Biswyaa-Mac.LOCAL"), "Biswyaa-Mac");
        assert_eq!(normalize_machine_name("biswyaa-mac.local."), "biswyaa-mac");
        assert_eq!(normalize_machine_name(".local"), "OpenDrop");
        assert_eq!(normalize_machine_name("   "), "OpenDrop");
        assert_eq!(normalize_machine_name("Plain"), "Plain");
    }
}
