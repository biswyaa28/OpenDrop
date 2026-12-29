//! Manual IP / Tailscale connect.
//!
//! Campus and enterprise Wi-Fi commonly drop multicast, which takes mDNS (and
//! the UDP beacon) out of play even though two devices can still reach each
//! other over TCP and QUIC. Every OpenDrop instance therefore runs a tiny TCP
//! probe listener on a stable port. Given `host:port`, the initiator asks that
//! listener for the peer's iroh `EndpointId` and bound QUIC port, registers the
//! direct address with iroh's lookup and remembers the endpoint for the next
//! launch.
//!
//! The probe carries only information mDNS already advertises (`EndpointId`,
//! display name, OS, QUIC port). It never transfers files or authorizes a
//! connection; pairing and QUIC authentication remain unchanged.

use std::{
    net::{IpAddr, Ipv4Addr, SocketAddr},
    sync::Arc,
    time::Duration,
};

use anyhow::{Context, Result, anyhow, bail};
use iroh::{EndpointAddr, EndpointId, TransportAddr};
use serde::{Deserialize, Serialize};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::{TcpListener, TcpStream},
    time::timeout,
};

use crate::{
    models::{DirectAddress, DirectInfo, ManualEndpoint, PeerDevice, now_millis, os_name},
    p2p::AppState,
};

/// Default probe port. The UDP beacon uses the same number; TCP and UDP port
/// spaces are independent, so it doubles as the human-friendly "OpenDrop port"
/// a user can type after a bare Tailscale/LAN IP. Kept off 53317, which
/// LocalSend owns.
pub const DEFAULT_PORT: u16 = 53318;
const PROBE_MAGIC: &str = "OPENDROP/1 PROBE";
/// Every step of a manual connection is bounded by this. Four seconds is long
/// enough for a slow Tailscale handshake but short enough that a mistyped
/// address cannot pin the UI for the old five-second wait.
const PROBE_TIMEOUT: Duration = Duration::from_secs(4);
const MAX_PROBE_LINE: usize = 2048;
/// Saved endpoints older than this are still probed; a stale entry simply
/// costs one failed connect at startup.
const RECONNECT_DELAY: Duration = Duration::from_secs(2);

#[derive(Debug, Serialize, Deserialize)]
struct ProbeHello {
    app: String,
    endpoint_id: String,
    name: String,
    os: String,
    quic_port: u16,
}

/// Bind the probe listener. The fixed port is preferred so a bare IP can use
/// the documented default; an ephemeral fallback keeps the feature working
/// when another app already owns the port.
pub async fn bind_probe_listener() -> Result<(TcpListener, u16)> {
    match TcpListener::bind(("0.0.0.0", DEFAULT_PORT)).await {
        Ok(listener) => Ok((listener, DEFAULT_PORT)),
        Err(err) => {
            eprintln!(
                "opendrop: direct-connect port {DEFAULT_PORT} unavailable ({err}); \
                 using an ephemeral port"
            );
            let listener = TcpListener::bind(("0.0.0.0", 0))
                .await
                .context("binding the direct-connect listener")?;
            let port = listener.local_addr()?.port();
            Ok((listener, port))
        }
    }
}

/// Serve identity probes until the process exits.
pub fn start_probe_listener(state: Arc<AppState>, listener: TcpListener) {
    tauri::async_runtime::spawn(async move {
        loop {
            match listener.accept().await {
                Ok((stream, addr)) => {
                    let state = state.clone();
                    tokio::spawn(async move {
                        if let Err(err) = serve_probe(stream, &state).await {
                            eprintln!("opendrop: direct-connect probe from {addr} failed: {err:#}");
                        }
                    });
                }
                Err(err) => {
                    eprintln!("opendrop: direct-connect listener stopped: {err}");
                    break;
                }
            }
        }
    });
}

async fn serve_probe(stream: TcpStream, state: &AppState) -> Result<()> {
    let _ = stream.set_nodelay(true);
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    timeout(PROBE_TIMEOUT, reader.read_line(&mut line))
        .await
        .context("timed out reading the probe request")??;
    if line.len() > MAX_PROBE_LINE || line.trim() != PROBE_MAGIC {
        bail!("unexpected probe request");
    }

    let settings = state.storage.settings().await;
    let hello = ProbeHello {
        app: "opendrop".to_string(),
        endpoint_id: state.endpoint_id().to_string(),
        name: settings.device_name,
        os: os_name().to_string(),
        quic_port: crate::discovery::quic_port(state),
    };
    let mut payload = serde_json::to_vec(&hello).context("encoding the probe response")?;
    payload.push(b'\n');

    let mut stream = reader.into_inner();
    timeout(PROBE_TIMEOUT, stream.write_all(&payload))
        .await
        .context("timed out writing the probe response")??;
    timeout(PROBE_TIMEOUT, stream.shutdown())
        .await
        .context("timed out closing the probe response")??;
    Ok(())
}

/// Probe `address` and add the reachable peer to the active peer list.
pub async fn connect_manual_peer(state: Arc<AppState>, address: String) -> Result<PeerDevice> {
    let (host, port) = parse_manual_address(&address)?;

    let mut stream = timeout(PROBE_TIMEOUT, TcpStream::connect((host.as_str(), port)))
        .await
        .map_err(|_| anyhow!("connecting to {host}:{port} timed out"))?
        .with_context(|| format!("connecting to {host}:{port}"))?;
    let _ = stream.set_nodelay(true);
    let peer_ip = stream
        .peer_addr()
        .with_context(|| format!("reading the address of {host}:{port}"))?
        .ip();

    timeout(
        PROBE_TIMEOUT,
        stream.write_all(format!("{PROBE_MAGIC}\n").as_bytes()),
    )
    .await
    .map_err(|_| anyhow!("sending the OpenDrop probe to {host}:{port} timed out"))??;

    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    let read = timeout(PROBE_TIMEOUT, reader.read_line(&mut line))
        .await
        .map_err(|_| anyhow!("{host}:{port} did not answer the OpenDrop probe"))?;
    read.with_context(|| format!("reading the OpenDrop probe response from {host}:{port}"))?;
    if line.len() > MAX_PROBE_LINE {
        bail!("{host}:{port} sent an oversized probe response");
    }

    let hello: ProbeHello = serde_json::from_str(line.trim()).with_context(|| {
        format!("{host}:{port} is reachable but is not an OpenDrop direct-connect listener")
    })?;
    if hello.app != "opendrop" {
        bail!("{host}:{port} did not identify as OpenDrop");
    }
    let remote: EndpointId = hello
        .endpoint_id
        .trim()
        .parse()
        .context("the peer sent an invalid OpenDrop endpoint id")?;
    if remote == state.endpoint_id() {
        bail!("that address belongs to this device");
    }
    if hello.quic_port == 0 {
        bail!("the peer did not advertise a QUIC port");
    }

    // Make iroh dial the peer directly on the port the probe reported instead
    // of waiting for DNS/Pkarr. The probe address itself is only the identity
    // channel; file data still travels over authenticated QUIC.
    let quic_addr = SocketAddr::new(peer_ip, hello.quic_port);
    state
        .address_lookup
        .add_endpoint_info(EndpointAddr::from_parts(
            remote,
            [TransportAddr::Ip(quic_addr)],
        ));

    let endpoint_id = remote.to_string();
    let name = display_name(&hello.name, &endpoint_id);
    let os = normalize_os(&hello.os);
    let is_paired = state.storage.is_paired(&endpoint_id).await;
    let peer = PeerDevice {
        endpoint_id: endpoint_id.clone(),
        name: name.clone(),
        os: os.clone(),
        is_paired,
        is_nearby_lan: true,
        is_online: true,
        source: "manual".into(),
        last_seen: now_millis(),
    };

    state
        .manual_peers
        .write()
        .await
        .insert(endpoint_id.clone(), peer.clone());

    let remembered = ManualEndpoint {
        address: SocketAddr::new(peer_ip, port).to_string(),
        endpoint_id,
        name,
        os,
        last_connected: now_millis(),
    };
    if let Err(err) = state.storage.remember_manual_endpoint(remembered).await {
        // Discovery still succeeded; only the restart hint was lost.
        eprintln!("opendrop: could not save the manual endpoint: {err:#}");
    }

    state.broadcast_peers().await;
    Ok(peer)
}

/// Rebuild the peer list from saved endpoints so Devices shows them before the
/// background probe completes. Reachability is false until a probe succeeds.
pub async fn load_saved_peers(state: &AppState) {
    let endpoints = state.storage.manual_endpoints().await;
    let mut manual = state.manual_peers.write().await;
    for endpoint in endpoints {
        let is_paired = state.storage.is_paired(&endpoint.endpoint_id).await;
        manual.insert(
            endpoint.endpoint_id.clone(),
            PeerDevice {
                endpoint_id: endpoint.endpoint_id,
                name: endpoint.name,
                os: endpoint.os,
                is_paired,
                is_nearby_lan: false,
                is_online: false,
                source: "manual".into(),
                last_seen: endpoint.last_connected,
            },
        );
    }
}

/// Probe every remembered endpoint once the engine has settled. Runs after a
/// short delay so startup networking is not competing with the first probe.
pub fn reconnect_saved(state: Arc<AppState>) {
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(RECONNECT_DELAY).await;
        let endpoints = state.storage.manual_endpoints().await;
        for endpoint in endpoints {
            if let Err(err) = connect_manual_peer(state.clone(), endpoint.address.clone()).await {
                eprintln!(
                    "opendrop: could not reconnect manual endpoint {}: {err:#}",
                    endpoint.address
                );
            }
        }
    });
}

/// Drop a manual endpoint when the user removes the peer.
pub async fn forget_peer(state: &AppState, endpoint_id: &str) {
    state.manual_peers.write().await.remove(endpoint_id);
    if let Err(err) = state.storage.remove_manual_endpoint(endpoint_id).await {
        eprintln!("opendrop: could not forget the manual endpoint: {err:#}");
    }
}

/// The direct-address panel: every private/Tailscale IPv4 of this device paired
/// with the live probe port. Public addresses are deliberately omitted so the
/// UI never advertises an internet-facing IP.
pub fn direct_addresses(state: &AppState) -> DirectInfo {
    let mut addresses: Vec<DirectAddress> = crate::discovery::local_ipv4_addresses()
        .into_iter()
        .filter(|ip| is_usable(*ip))
        .map(|ip| DirectAddress {
            address: format!("{ip}:{}", state.probe_port),
            ip: ip.to_string(),
            port: state.probe_port,
            kind: if is_tailscale(ip) {
                "tailscale".to_string()
            } else {
                "lan".to_string()
            },
        })
        .collect();

    // Tailscale first: on a campus network it is usually the one route that
    // keeps working when the local subnet filters peer-to-peer traffic.
    addresses.sort_by(|left, right| {
        let left_rank = u8::from(left.kind != "tailscale");
        let right_rank = u8::from(right.kind != "tailscale");
        left_rank
            .cmp(&right_rank)
            .then_with(|| left.ip.cmp(&right.ip))
    });

    DirectInfo {
        port: state.probe_port,
        default_port: DEFAULT_PORT,
        addresses,
    }
}

/// Parse what a user may type: a bare IPv4/Tailscale address, `ip:port`, or a
/// hostname with an explicit port.
pub fn parse_manual_address(raw: &str) -> Result<(String, u16)> {
    let value = raw.trim();
    if value.is_empty() {
        bail!("enter an IP address or host:port");
    }
    let value = value
        .strip_prefix("opendrop://")
        .unwrap_or(value)
        .split(['/', '?', '#'])
        .next()
        .unwrap_or(value)
        .trim();

    if let Ok(addr) = value.parse::<SocketAddr>() {
        if addr.port() == 0 {
            bail!("port 0 is not a usable OpenDrop port");
        }
        return Ok((addr.ip().to_string(), addr.port()));
    }
    // A bracketed IPv6 literal without a port is not a `SocketAddr` but is
    // unambiguous; accept it and apply the default probe port.
    if let Some(inner) = value
        .strip_prefix('[')
        .and_then(|rest| rest.strip_suffix(']'))
    {
        let ip: IpAddr = inner.parse().map_err(|_| anyhow!("invalid IPv6 address"))?;
        return Ok((ip.to_string(), DEFAULT_PORT));
    }
    if let Ok(ip) = value.parse::<IpAddr>() {
        return Ok((ip.to_string(), DEFAULT_PORT));
    }
    if let Some((host, port)) = value.rsplit_once(':') {
        let host = host.trim();
        if host.is_empty() || host.contains(':') {
            bail!("incomplete address");
        }
        let port: u16 = port
            .trim()
            .parse()
            .map_err(|_| anyhow!("the port must be a number between 1 and 65535"))?;
        if port == 0 {
            bail!("port 0 is not a usable OpenDrop port");
        }
        return Ok((host.to_string(), port));
    }

    bail!("expected an IP address or host:port");
}

fn display_name(name: &str, endpoint_id: &str) -> String {
    let name = name.trim();
    if name.is_empty() {
        let head: String = endpoint_id.chars().take(8).collect();
        format!("Device {head}")
    } else {
        name.chars().take(64).collect()
    }
}

fn normalize_os(os: &str) -> String {
    let os = os.trim();
    if os.is_empty() {
        "unknown".to_string()
    } else {
        os.chars().take(32).collect()
    }
}

/// 100.64.0.0/10, the shared address space Tailscale hands out by default.
pub fn is_tailscale(ip: Ipv4Addr) -> bool {
    let octets = ip.octets();
    octets[0] == 100 && (64..=127).contains(&octets[1])
}

fn is_usable(ip: Ipv4Addr) -> bool {
    !ip.is_unspecified()
        && !ip.is_loopback()
        && !ip.is_link_local()
        && (ip.is_private() || is_tailscale(ip))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bare_ips_use_the_default_open_drop_port() {
        assert_ne!(DEFAULT_PORT, 53317, "53317 belongs to LocalSend");
        assert_eq!(
            parse_manual_address("100.101.102.103").unwrap(),
            ("100.101.102.103".to_string(), DEFAULT_PORT)
        );
        assert_eq!(
            parse_manual_address("192.168.1.40").unwrap(),
            ("192.168.1.40".to_string(), DEFAULT_PORT)
        );
    }

    #[test]
    fn explicit_ports_and_hostnames_are_accepted() {
        assert_eq!(
            parse_manual_address("100.64.0.7:41234").unwrap(),
            ("100.64.0.7".to_string(), 41234)
        );
        assert_eq!(
            parse_manual_address("peer.tailnet.ts.net:53318").unwrap(),
            ("peer.tailnet.ts.net".to_string(), 53318)
        );
        assert_eq!(
            parse_manual_address(" opendrop://10.0.0.2:4000/ignored ").unwrap(),
            ("10.0.0.2".to_string(), 4000)
        );
    }

    #[test]
    fn ipv6_literals_are_accepted_in_every_form() {
        assert_eq!(
            parse_manual_address("[::1]:4000").unwrap(),
            ("::1".to_string(), 4000)
        );
        assert_eq!(
            parse_manual_address("[::1]").unwrap(),
            ("::1".to_string(), DEFAULT_PORT)
        );
        assert_eq!(
            parse_manual_address("2001:db8::1").unwrap(),
            ("2001:db8::1".to_string(), DEFAULT_PORT)
        );
        assert_eq!(
            parse_manual_address("[2001:db8::1]:53318").unwrap(),
            ("2001:db8::1".to_string(), 53318)
        );
    }

    #[test]
    fn blank_and_malformed_addresses_are_rejected() {
        assert!(parse_manual_address("   ").is_err());
        assert!(parse_manual_address("10.0.0.1:0").is_err());
        assert!(parse_manual_address("10.0.0.1:99999").is_err());
        assert!(parse_manual_address("just-a-host").is_err());
        assert!(parse_manual_address(":53318").is_err());
    }

    #[test]
    fn tailscale_range_matches_100_64_0_0_slash_10() {
        assert!(is_tailscale(Ipv4Addr::new(100, 64, 0, 1)));
        assert!(is_tailscale(Ipv4Addr::new(100, 127, 255, 254)));
        assert!(!is_tailscale(Ipv4Addr::new(100, 63, 255, 255)));
        assert!(!is_tailscale(Ipv4Addr::new(100, 128, 0, 1)));
        assert!(!is_tailscale(Ipv4Addr::new(192, 168, 1, 2)));
    }
}
