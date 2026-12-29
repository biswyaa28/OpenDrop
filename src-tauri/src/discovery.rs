//! LAN discovery over mDNS and a UDP broadcast beacon.
//!
//! mDNS advertises `_opendrop._udp.local.` with `id`, `name` and `os` TXT
//! records, browses for other OpenDrop instances and keeps
//! [`AppState::lan_peers`] in sync. Android Personal Hotspots routinely block
//! multicast (`224.0.0.251`), so a second, independent beacon rides plain UDP
//! on [`BEACON_PORT`]: every instance broadcasts a JSON hello to the limited
//! broadcast address, its own subnet broadcast addresses and the common
//! hotspot gateways, and listens for the same packet from peers. Either path
//! updates [`AppState::lan_peers`] and pushes `peers-updated`.

use std::{
    collections::{HashMap, HashSet},
    io,
    net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use anyhow::{Context, Result};
use iroh::{EndpointAddr, EndpointId, TransportAddr};
use mdns_sd::{ServiceDaemon, ServiceEvent, ServiceInfo};
use serde::{Deserialize, Serialize};
use tauri::Emitter;

use crate::{
    models::{PeerDevice, now_millis, os_name},
    p2p::AppState,
};

pub const SERVICE_TYPE: &str = "_opendrop._udp.local.";
const STALE_AFTER_MS: u64 = 10 * 60 * 1000;

/// UDP port for the multicast-proof LAN/hotspot beacon.
///
/// LocalSend owns 53317 (TCP and UDP) and refuses to share it, so OpenDrop
/// uses the adjacent port to let both apps advertise on one host at once.
pub const BEACON_PORT: u16 = 53318;
/// Port LocalSend uses; only referenced by diagnostics.
pub const LOCALSEND_PORT: u16 = 53317;

/// Live listener state for the Connection check screen. Both listeners bind
/// asynchronously after boot, so the UI needs to read their outcome rather
/// than assume discovery is healthy.
pub struct DiscoveryStatus {
    mdns_ready: AtomicBool,
    mdns_error: Mutex<Option<String>>,
    beacon_ready: AtomicBool,
    beacon_error: Mutex<Option<String>>,
}

impl Default for DiscoveryStatus {
    fn default() -> Self {
        Self::new()
    }
}

impl DiscoveryStatus {
    pub fn new() -> Self {
        Self {
            mdns_ready: AtomicBool::new(false),
            mdns_error: Mutex::new(None),
            beacon_ready: AtomicBool::new(false),
            beacon_error: Mutex::new(None),
        }
    }

    pub fn set_mdns(&self, ready: bool, error: Option<String>) {
        self.mdns_ready.store(ready, Ordering::Relaxed);
        if let Ok(mut guard) = self.mdns_error.lock() {
            *guard = error;
        }
    }

    pub fn set_beacon(&self, ready: bool, error: Option<String>) {
        self.beacon_ready.store(ready, Ordering::Relaxed);
        if let Ok(mut guard) = self.beacon_error.lock() {
            *guard = error;
        }
    }

    pub fn mdns_snapshot(&self) -> (bool, Option<String>) {
        let error = self.mdns_error.lock().ok().and_then(|guard| guard.clone());
        (self.mdns_ready.load(Ordering::Relaxed), error)
    }

    pub fn beacon_snapshot(&self) -> (bool, Option<String>) {
        let error = self
            .beacon_error
            .lock()
            .ok()
            .and_then(|guard| guard.clone());
        (self.beacon_ready.load(Ordering::Relaxed), error)
    }
}
/// Fast cadence used while peers are visible. Every tick wakes the Wi-Fi radio,
/// so this is not a period to pay forever on a phone or a parked laptop.
const BEACON_INTERVAL: Duration = Duration::from_millis(2500);
/// Relaxed cadence: an idle app on an empty network does not need to shout five
/// datagrams every 2.5 seconds.
const BEACON_IDLE_INTERVAL: Duration = Duration::from_secs(10);
/// Quiet ticks before the beacon relaxes (24 × 2.5 s = one minute).
const BEACON_QUIET_TICKS: u32 = 24;
/// Probing the routing table binds several UDP sockets, so the resulting
/// address set is cached for this long instead of recomputed every tick.
const ADDRESS_CACHE_TTL: Duration = Duration::from_secs(30);

/// Hard ceiling on [`crate::p2p::AppState::lan_peers`]. Hellos are
/// unauthenticated, so without a cap one host on the L2 segment can grow the map
/// (and the UI repaint that follows each insert) until the process is killed.
const LAN_PEER_LIMIT: usize = 256;
/// At most one hello per source address per cooldown. A real peer beacons every
/// 2.5–10 s, so this is invisible to it and fatal to a flood.
const BEACON_SOURCE_COOLDOWN: Duration = Duration::from_secs(5);
/// Drop a beacon-only peer that has gone quiet for this long.
const BEACON_PEER_TTL: Duration = Duration::from_secs(30);

/// Gateways used by Android/iPhone tethering and Windows Mobile Hotspot. A
/// tethered MacBook often shares no broadcast domain with the phone's Wi-Fi
/// clients, so probing these addresses directly is what makes the phone appear.
const HOTSPOT_GATEWAYS: [Ipv4Addr; 3] = [
    Ipv4Addr::new(192, 168, 43, 1),
    Ipv4Addr::new(192, 168, 137, 1),
    Ipv4Addr::new(172, 20, 10, 1),
];

/// The JSON hello exchanged by the UDP beacon.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Beacon {
    app: String,
    endpoint_id: String,
    name: String,
    os: String,
    /// The sender's bound QUIC port, so a receiver can dial it directly
    /// without waiting for DNS/Pkarr. Older beacons may omit it.
    #[serde(default)]
    port: u16,
}

pub fn start(state: Arc<AppState>) {
    let mdns_state = state.clone();
    let mdns_status = state.clone();
    tauri::async_runtime::spawn(async move {
        if let Err(err) = run(mdns_state).await {
            eprintln!("opendrop: mDNS discovery stopped: {err:#}");
            mdns_status
                .discovery
                .set_mdns(false, Some(format!("{err:#}")));
        }
    });

    let beacon_status = state.clone();
    tauri::async_runtime::spawn(async move {
        if let Err(err) = run_beacon(state).await {
            eprintln!("opendrop: LAN beacon stopped: {err:#}");
            beacon_status
                .discovery
                .set_beacon(false, Some(format!("{err:#}")));
        }
    });
}

async fn run(state: Arc<AppState>) -> Result<()> {
    let endpoint_id = state.endpoint_id().to_string();
    let settings = state.storage.settings().await;
    let mut advertised_name = settings.device_name;

    // Instance names must be unique; the human-friendly name travels in TXT.
    let instance = format!("opendrop-{}", short(&endpoint_id));
    let hostname = format!("{instance}.local.");
    let port = quic_port(&state);

    // Built through a closure so a rename can re-advertise the same service
    // instance with a fresh TXT record instead of keeping the boot-time name.
    let build_service = |device_name: &str| -> Result<ServiceInfo> {
        let properties = [
            ("id", endpoint_id.clone()),
            ("name", device_name.to_string()),
            ("os", os_name().to_string()),
        ];

        Ok(ServiceInfo::new(
            SERVICE_TYPE,
            &instance,
            &hostname,
            // Empty address + enable_addr_auto() lets mdns-sd track all
            // interface addresses, including Wi-Fi network changes.
            "",
            port,
            &properties[..],
        )
        .context("building mDNS service record")?
        .enable_addr_auto())
    };

    let service = build_service(&advertised_name)?;
    let mut service_fullname = service.get_fullname().to_string();

    let daemon = ServiceDaemon::new().context("starting mDNS daemon")?;
    daemon
        .register(service)
        .context("registering mDNS service")?;
    let events = daemon
        .browse(SERVICE_TYPE)
        .context("browsing for OpenDrop peers")?;
    state.discovery.set_mdns(true, None);

    let mut fullnames: HashMap<String, String> = HashMap::new();
    let mut sweep = tokio::time::interval(Duration::from_secs(60));
    let mut name_check = tokio::time::interval(Duration::from_secs(5));
    name_check.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

    loop {
        tokio::select! {
            event = events.recv_async() => {
                let event = match event {
                    Ok(event) => event,
                    Err(_) => break,
                };
                match event {
                    ServiceEvent::ServiceResolved(info) => {
                        let Some(id) = info.get_property_val_str("id") else {
                            continue;
                        };
                        if id == endpoint_id || id.parse::<EndpointId>().is_err() {
                            continue;
                        }
                        let id = id.to_string();

                        // Feed the resolved LAN addresses to iroh's address
                        // lookup so dialing this peer bypasses relay/DNS.
                        let service_port = info.get_port();
                        if service_port != 0 {
                            let remote: EndpointId = id.parse().expect("id validated above");
                            let addrs = info
                                .get_addresses()
                                .iter()
                                .map(|ip| ip.to_ip_addr())
                                .filter(|ip| !ip.is_unspecified() && !ip.is_loopback())
                                .map(|ip| {
                                    TransportAddr::Ip(SocketAddr::new(ip, service_port))
                                });
                            let addr = EndpointAddr::from_parts(remote, addrs);
                            if !addr.addrs.is_empty() {
                                state.address_lookup.add_endpoint_info(addr);
                            }
                        }

                        let name = info
                            .get_property_val_str("name")
                            .unwrap_or("OpenDrop Device")
                            .to_string();
                        let os = info
                            .get_property_val_str("os")
                            .unwrap_or("unknown")
                            .to_string();
                        let is_paired = state.storage.is_paired(&id).await;
                        let peer = PeerDevice {
                            endpoint_id: id.clone(),
                            name,
                            os,
                            is_paired,
                            is_nearby_lan: true,
                            is_online: true,
                            source: "lan".into(),
                            last_seen: now_millis(),
                        };

                        fullnames.insert(info.get_fullname().to_string(), id.clone());
                        // mDNS refreshes re-resolve the same service repeatedly;
                        // repaint only when the device itself changed.
                        let changed = {
                            let mut peers = state.lan_peers.write().await;
                            match peers.get_mut(&id) {
                                Some(existing) => {
                                    let changed = existing.name != peer.name
                                        || existing.os != peer.os
                                        || existing.is_paired != peer.is_paired;
                                    *existing = peer;
                                    changed
                                }
                                None => {
                                    if peers.len() >= LAN_PEER_LIMIT {
                                        false
                                    } else {
                                        peers.insert(id, peer);
                                        true
                                    }
                                }
                            }
                        };
                        if changed {
                            broadcast(&state).await;
                        }
                    }
                    ServiceEvent::ServiceRemoved(_, fullname) => {
                        if let Some(id) = fullnames.remove(&fullname) {
                            let removed = state.lan_peers.write().await.remove(&id).is_some();
                            if removed {
                                broadcast(&state).await;
                            }
                        }
                    }
                    _ => {}
                }
            }
            _ = sweep.tick() => {
                // mdns-sd drops an entry from `fullnames` when the service is
                // removed, so anything still listed here is considered alive.
                // Refreshing those keeps an mDNS-only peer from being evicted
                // after ten minutes of silence on a network where multicast
                // works but the UDP beacon is filtered.
                let now = now_millis();
                let live: HashSet<String> = fullnames.values().cloned().collect();
                let cutoff = now.saturating_sub(STALE_AFTER_MS);
                let mut peers = state.lan_peers.write().await;
                for id in &live {
                    if let Some(peer) = peers.get_mut(id) {
                        peer.last_seen = now;
                    }
                }
                let before = peers.len();
                peers.retain(|_, peer| peer.last_seen >= cutoff);
                let changed = peers.len() != before;
                drop(peers);
                if changed {
                    broadcast(&state).await;
                }
            }
            _ = name_check.tick() => {
                let current = state.storage.settings().await.device_name;
                if current == advertised_name {
                    continue;
                }

                match build_service(&current) {
                    Ok(updated) => {
                        let next_fullname = updated.get_fullname().to_string();
                        // The instance name is unchanged, so the old record has
                        // to go first or the second register collides.
                        let _ = daemon.unregister(&service_fullname);
                        match daemon.register(updated) {
                            Ok(()) => {
                                service_fullname = next_fullname;
                                advertised_name = current;
                            }
                            Err(err) => eprintln!(
                                "opendrop: could not re-advertise the new device name: {err}"
                            ),
                        }
                    }
                    Err(err) => eprintln!(
                        "opendrop: could not build the renamed mDNS record: {err:#}"
                    ),
                }
            }
        }
    }

    state
        .discovery
        .set_mdns(false, Some("mDNS browser stopped".into()));
    let _ = daemon.shutdown();
    Ok(())
}

// ---------------------------------------------------------------------------
// UDP beacon (works where multicast is filtered, e.g. Android hotspots)
// ---------------------------------------------------------------------------

async fn run_beacon(state: Arc<AppState>) -> Result<()> {
    let listener = match tokio::net::UdpSocket::bind(("0.0.0.0", BEACON_PORT)).await {
        Ok(socket) => {
            state.discovery.set_beacon(true, None);
            Some(socket)
        }
        Err(err) => {
            // A second instance (or a dev build beside the release app) may own
            // the port. Broadcasting still lets peers find this device.
            eprintln!("opendrop: LAN beacon listener unavailable on {BEACON_PORT}: {err}");
            state
                .discovery
                .set_beacon(false, Some(format!("UDP {BEACON_PORT} unavailable: {err}")));
            None
        }
    };

    let sender = tokio::net::UdpSocket::bind(("0.0.0.0", 0))
        .await
        .context("binding UDP beacon sender")?;
    sender
        .set_broadcast(true)
        .context("enabling UDP broadcast")?;

    let endpoint_id = state.endpoint_id().to_string();
    let mut buffer = vec![0u8; 4096];
    // Unauthenticated input state: per-source cooldown, and the peer ids (plus
    // the `last_seen` value) each beacon is responsible for, so eviction never
    // touches a peer that mDNS is actively refreshing.
    let mut sources: HashMap<IpAddr, Instant> = HashMap::new();
    let mut tracked: HashMap<String, (Instant, u64)> = HashMap::new();
    let mut interval = BEACON_INTERVAL;
    let mut ticker = tokio::time::interval(interval);
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut targets = beacon_targets();
    let mut targets_at = Instant::now();
    let mut quiet_ticks = 0u32;

    loop {
        tokio::select! {
            datagram = next_datagram(listener.as_ref(), &mut buffer) => {
                if let Some(Ok((len, from))) = datagram {
                    // A peer just spoke: resume the fast cadence immediately.
                    quiet_ticks = 0;
                    if interval != BEACON_INTERVAL {
                        interval = BEACON_INTERVAL;
                        ticker = tokio::time::interval(interval);
                        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
                    }
                    handle_beacon(&state, &endpoint_id, &buffer[..len], from, &mut sources, &mut tracked)
                        .await;
                }
            }
            _ = ticker.tick() => {
                if targets_at.elapsed() >= ADDRESS_CACHE_TTL {
                    targets = beacon_targets();
                    targets_at = Instant::now();
                }
                send_beacons(&state, &sender, &endpoint_id, &targets).await;
                prune_beacon_peers(&state, &mut tracked).await;

                if state.lan_peers.read().await.is_empty() {
                    quiet_ticks = quiet_ticks.saturating_add(1);
                } else {
                    quiet_ticks = 0;
                }
                let wanted = if quiet_ticks >= BEACON_QUIET_TICKS {
                    BEACON_IDLE_INTERVAL
                } else {
                    BEACON_INTERVAL
                };
                if wanted != interval {
                    interval = wanted;
                    ticker = tokio::time::interval(interval);
                    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
                }
            }
        }
    }
}

/// Await one datagram, or forever when the listener could not bind.
async fn next_datagram(
    listener: Option<&tokio::net::UdpSocket>,
    buffer: &mut [u8],
) -> Option<io::Result<(usize, SocketAddr)>> {
    match listener {
        Some(socket) => Some(socket.recv_from(buffer).await),
        None => std::future::pending().await,
    }
}

async fn handle_beacon(
    state: &AppState,
    self_id: &str,
    payload: &[u8],
    from: SocketAddr,
    sources: &mut HashMap<IpAddr, Instant>,
    tracked: &mut HashMap<String, (Instant, u64)>,
) {
    // The datagram is unauthenticated, so bound the work one host can cause
    // before parsing anything: one hello per source address per cooldown.
    let received = Instant::now();
    if sources
        .get(&from.ip())
        .is_some_and(|last| received.duration_since(*last) < BEACON_SOURCE_COOLDOWN)
    {
        return;
    }
    if sources.len() >= LAN_PEER_LIMIT {
        sources.retain(|_, last| received.duration_since(*last) < BEACON_SOURCE_COOLDOWN);
    }
    sources.insert(from.ip(), received);

    let Ok(beacon) = serde_json::from_slice::<Beacon>(payload) else {
        return;
    };
    if beacon.app != "opendrop" || beacon.endpoint_id == self_id {
        return;
    }
    let Ok(remote) = beacon.endpoint_id.parse::<EndpointId>() else {
        return;
    };
    let id = beacon.endpoint_id.clone();

    // The datagram's source IP is on-link by definition, so register it for
    // iroh's address lookup and dialing skips relay/DNS entirely.
    if beacon.port != 0 && !from.ip().is_unspecified() {
        let addr = EndpointAddr::from_parts(
            remote,
            [TransportAddr::Ip(SocketAddr::new(from.ip(), beacon.port))],
        );
        state.address_lookup.add_endpoint_info(addr);
    }

    let seen_at = now_millis();
    let peer = PeerDevice {
        endpoint_id: id.clone(),
        name: beacon.name,
        os: beacon.os,
        is_paired: state.storage.is_paired(&id).await,
        is_nearby_lan: true,
        is_online: true,
        source: "lan".into(),
        last_seen: seen_at,
    };

    // Hello packets arrive every couple of seconds; only repaint the UI when
    // the peer is new or its advertised details actually changed.
    let (changed, present) = {
        let mut peers = state.lan_peers.write().await;
        match peers.get_mut(&id) {
            Some(existing) => {
                let changed = existing.name != peer.name
                    || existing.os != peer.os
                    || existing.is_paired != peer.is_paired;
                *existing = peer;
                (changed, true)
            }
            None => {
                // Refuse new entries at the ceiling instead of growing the map.
                if peers.len() >= LAN_PEER_LIMIT {
                    (false, false)
                } else {
                    peers.insert(id.clone(), peer);
                    (true, true)
                }
            }
        }
    };

    // Only ids actually held need a lease; a refused beacon must not grow the
    // bookkeeping map either.
    if present {
        if tracked.len() >= LAN_PEER_LIMIT * 4 {
            tracked.retain(|_, (seen, _)| received.duration_since(*seen) < BEACON_PEER_TTL);
        }
        tracked.insert(id, (received, seen_at));
    }
    if changed {
        broadcast(state).await;
    }
}

/// Evict peers that only ever arrived as UDP hellos and have gone quiet.
///
/// A peer whose `last_seen` still equals the value this beacon wrote has had no
/// other refresh, so it is genuinely stale. An mDNS-refreshed peer carries a
/// newer `last_seen` and is left to the mDNS sweep.
async fn prune_beacon_peers(state: &AppState, tracked: &mut HashMap<String, (Instant, u64)>) {
    let now = Instant::now();
    let mut stale = Vec::new();
    tracked.retain(|id, (seen, written)| {
        if now.duration_since(*seen) < BEACON_PEER_TTL {
            return true;
        }
        stale.push((id.clone(), *written));
        false
    });
    if stale.is_empty() {
        return;
    }

    let mut peers = state.lan_peers.write().await;
    let mut removed = false;
    for (id, written) in stale {
        if peers.get(&id).is_some_and(|peer| peer.last_seen == written) {
            peers.remove(&id);
            removed = true;
        }
    }
    drop(peers);
    if removed {
        broadcast(state).await;
    }
}

async fn send_beacons(
    state: &AppState,
    socket: &tokio::net::UdpSocket,
    endpoint_id: &str,
    targets: &[Ipv4Addr],
) {
    let settings = state.storage.settings().await;
    let beacon = Beacon {
        app: "opendrop".to_string(),
        endpoint_id: endpoint_id.to_string(),
        name: settings.device_name,
        os: os_name().to_string(),
        port: quic_port(state),
    };
    let Ok(payload) = serde_json::to_vec(&beacon) else {
        return;
    };

    for target in targets {
        // Best-effort: an unreachable gateway is expected on most networks.
        let _ = socket.send_to(&payload, (*target, BEACON_PORT)).await;
    }
}

/// Every address a hello should be sent to: the limited broadcast, the /24
/// broadcast of each local IPv4 interface and the known hotspot gateways.
fn beacon_targets() -> Vec<Ipv4Addr> {
    let mut targets = vec![Ipv4Addr::BROADCAST];

    for ip in local_ipv4_addresses() {
        let octets = ip.octets();
        targets.push(Ipv4Addr::new(octets[0], octets[1], octets[2], 255));
    }
    targets.extend(HOTSPOT_GATEWAYS);

    targets.sort();
    targets.dedup();
    targets
}

/// Local IPv4 addresses, found by scanning local interfaces via `getifaddrs`
/// and supplementing with UDP routing probes.
pub(crate) fn local_ipv4_addresses() -> Vec<Ipv4Addr> {
    let mut found = Vec::new();

    #[cfg(unix)]
    unsafe {
        let mut ifap: *mut libc::ifaddrs = std::ptr::null_mut();
        if libc::getifaddrs(&mut ifap) == 0 && !ifap.is_null() {
            let mut curr = ifap;
            while !curr.is_null() {
                let ifa = &*curr;
                if !ifa.ifa_addr.is_null() {
                    let family = (*ifa.ifa_addr).sa_family;
                    if family == libc::AF_INET as libc::sa_family_t {
                        let sin = &*(ifa.ifa_addr as *const libc::sockaddr_in);
                        let ip = Ipv4Addr::from(u32::from_be(sin.sin_addr.s_addr));
                        if !ip.is_unspecified() && !ip.is_loopback() && !ip.is_link_local() {
                            found.push(ip);
                        }
                    }
                }
                curr = ifa.ifa_next;
            }
            libc::freeifaddrs(ifap);
        }
    }

    let mut probes: Vec<String> = vec!["8.8.8.8:80".into(), "1.1.1.1:80".into()];
    for gateway in HOTSPOT_GATEWAYS {
        probes.push(format!("{gateway}:80"));
    }

    for probe in probes {
        let Ok(socket) = UdpSocket::bind(("0.0.0.0", 0)) else {
            continue;
        };
        if socket.connect(&probe).is_err() {
            continue;
        }
        let Ok(local) = socket.local_addr() else {
            continue;
        };
        if let IpAddr::V4(ip) = local.ip()
            && !ip.is_unspecified()
            && !ip.is_loopback()
            && !ip.is_link_local()
        {
            found.push(ip);
        }
    }

    found.sort();
    found.dedup();
    found
}

/// The bound QUIC port of this device's iroh endpoint.
pub(crate) fn quic_port(state: &AppState) -> u16 {
    // `endpoint.addr()` can still be empty until networking settles, so prefer
    // the bound socket.
    state
        .endpoint
        .bound_sockets()
        .first()
        .map(|addr| addr.port())
        .or_else(|| {
            state
                .endpoint
                .addr()
                .ip_addrs()
                .next()
                .map(|addr| addr.port())
        })
        .unwrap_or(0)
}

async fn broadcast(state: &AppState) {
    let peers = state.peers().await;
    let _ = state.app.emit("peers-updated", peers);
}

fn short(id: &str) -> &str {
    &id[..id.len().min(8)]
}
