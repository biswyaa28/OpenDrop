//! mDNS advertisement and TCP accept loop for the Quick Share receiver.
//!
//! Android finds a receiver through the undocumented
//! `_FC9F5ED42C8A._tcp.local.` service, whose instance name and `n` TXT record
//! are both base64url-encoded blobs of the endpoint's identity. The TCP port is
//! an ephemeral port chosen by the OS, which is why the listener must be bound
//! before the service record is registered.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::Duration,
};

use anyhow::{Context, Result};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use mdns_sd::{ServiceDaemon, ServiceInfo};
use rand::RngCore;
use tauri::{AppHandle, Emitter, Manager};
use tokio::{
    net::TcpListener,
    sync::{Mutex as AsyncMutex, mpsc, oneshot},
    task::JoinHandle,
};

use crate::{
    engine::Engine,
    models::{TransferItem, TransferOffer},
};

use super::{
    ble::BleAdvertiser,
    receiver::{self, OfferInfo, ReceiverConfig, ReceiverEvent},
};

pub const SERVICE_TYPE: &str = "_FC9F5ED42C8A._tcp.local.";

struct Running {
    daemon: ServiceDaemon,
    accept: JoinHandle<()>,
    /// Held only for its drop side effect: `None` when Bluetooth is off,
    /// unauthorized or absent. The mDNS record carries discovery either way.
    _ble: Option<BleAdvertiser>,
}

/// Receives Quick Share transfers while the `quick_share_enabled` setting is on.
pub struct QuickShareManager {
    app: AppHandle,
    running: AsyncMutex<Option<Running>>,
    /// Offers shown in `OfferModal`, keyed by the transfer id the UI answers
    /// with. Separate from the P2P engine's map because the two transports can
    /// coincidentally mint the same-looking ids.
    pending: Arc<Mutex<HashMap<String, oneshot::Sender<bool>>>>,
}

impl QuickShareManager {
    pub fn new(app: AppHandle) -> Self {
        Self {
            app,
            running: AsyncMutex::new(None),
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
            let _ = running.daemon.shutdown();
        }
        if let Ok(mut pending) = self.pending.lock() {
            pending.clear();
        }
    }

    /// Answer an offer emitted by this receiver. Returns `false` when the id
    /// belongs to a P2P offer instead, so the command can fall through.
    pub fn resolve_offer(&self, transfer_id: &str, accept: bool) -> bool {
        let decision = self
            .pending
            .lock()
            .ok()
            .and_then(|mut pending| pending.remove(transfer_id));
        match decision {
            Some(decision) => {
                let _ = decision.send(accept);
                true
            }
            None => false,
        }
    }
}

async fn accept_loop(
    listener: TcpListener,
    app: AppHandle,
    pending: Arc<Mutex<HashMap<String, oneshot::Sender<bool>>>>,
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
    pending: Arc<Mutex<HashMap<String, oneshot::Sender<bool>>>>,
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

fn publish_offer(
    app: &AppHandle,
    pending: &Arc<Mutex<HashMap<String, oneshot::Sender<bool>>>>,
    offer: OfferInfo,
    decision: oneshot::Sender<bool>,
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
fn endpoint_info(name: &str) -> Vec<u8> {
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
    normalize_machine_name(&tauri_plugin_os::hostname())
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
    rand::thread_rng().fill_bytes(&mut bytes);
    bytes
        .iter()
        .map(|byte| {
            const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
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
