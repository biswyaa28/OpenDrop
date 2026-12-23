//! Connection check: a read-only snapshot of everything that can stop two
//! devices from finding each other, turned into plain-language checks.
//!
//! The screen built on this answers the most common support question ("why
//! doesn't the other device show up?") without requiring logs: is there a
//! network, are the discovery listeners bound, is the direct-connect probe on
//! its default port, are peers visible, and is receiving paused?

use std::{
    net::{SocketAddr, TcpStream},
    time::Duration,
};

use serde::Serialize;

use crate::{
    discovery::{BEACON_PORT, LOCALSEND_PORT},
    manual::DEFAULT_PORT as DEFAULT_PROBE_PORT,
    models::{DirectAddress, now_millis, os_name},
    p2p::AppState,
};

const LOCALSEND_PROBE_TIMEOUT: Duration = Duration::from_millis(150);

/// One row in the Connection check screen.
#[derive(Debug, Clone, Serialize)]
pub struct ConnectionCheckItem {
    pub id: String,
    pub title: String,
    /// `ok`, `warn` or `fail`.
    pub status: String,
    pub detail: String,
    pub fix: Option<String>,
}

/// Payload of `get_connection_check`.
#[derive(Debug, Clone, Serialize)]
pub struct ConnectionCheckReport {
    pub generated_at: u64,
    pub device_name: String,
    pub os: String,
    pub endpoint_id: String,
    pub quic_port: u16,
    pub beacon_port: u16,
    pub probe_port: u16,
    pub default_probe_port: u16,
    pub mdns_active: bool,
    pub beacon_active: bool,
    pub addresses: Vec<DirectAddress>,
    pub nearby_peers: usize,
    pub paired_peers: usize,
    pub receiving_paused: bool,
    pub checks: Vec<ConnectionCheckItem>,
}

struct CheckFacts<'a> {
    addresses: &'a [DirectAddress],
    beacon_ready: bool,
    beacon_error: Option<&'a str>,
    mdns_ready: bool,
    mdns_error: Option<&'a str>,
    probe_port: u16,
    nearby_peers: usize,
    receiving_paused: bool,
    localsend_detected: bool,
}

pub async fn report(state: &AppState) -> ConnectionCheckReport {
    let settings = state.storage.settings().await;
    let identity = state.identity().await;
    let direct = crate::manual::direct_addresses(state);
    let peers = state.peers().await;
    let paired_peers = peers.iter().filter(|peer| peer.is_paired).count();
    let nearby_peers = peers.iter().filter(|peer| peer.is_nearby_lan).count();
    let (mdns_ready, mdns_error) = state.discovery.mdns_snapshot();
    let (beacon_ready, beacon_error) = state.discovery.beacon_snapshot();
    let localsend_detected = localsend_listening();

    let facts = CheckFacts {
        addresses: &direct.addresses,
        beacon_ready,
        beacon_error: beacon_error.as_deref(),
        mdns_ready,
        mdns_error: mdns_error.as_deref(),
        probe_port: state.probe_port,
        nearby_peers,
        receiving_paused: settings.receiving_paused,
        localsend_detected,
    };
    let checks = build_checks(&facts);

    ConnectionCheckReport {
        generated_at: now_millis(),
        device_name: identity.device_name,
        os: os_name().to_string(),
        endpoint_id: identity.endpoint_id,
        quic_port: crate::discovery::quic_port(state),
        beacon_port: BEACON_PORT,
        probe_port: state.probe_port,
        default_probe_port: DEFAULT_PROBE_PORT,
        mdns_active: mdns_ready,
        beacon_active: beacon_ready,
        addresses: direct.addresses,
        nearby_peers,
        paired_peers,
        receiving_paused: settings.receiving_paused,
        checks,
    }
}

/// LocalSend serves its HTTP API on 53317. A successful loopback connect is a
/// cheap hint that it (or another app using the same port) is running; the
/// check stays informational either way because OpenDrop no longer uses it.
fn localsend_listening() -> bool {
    let addr = SocketAddr::from(([127, 0, 0, 1], LOCALSEND_PORT));
    TcpStream::connect_timeout(&addr, LOCALSEND_PROBE_TIMEOUT).is_ok()
}

fn item(
    id: &str,
    title: &str,
    status: &str,
    detail: impl Into<String>,
    fix: Option<&str>,
) -> ConnectionCheckItem {
    ConnectionCheckItem {
        id: id.to_string(),
        title: title.to_string(),
        status: status.to_string(),
        detail: detail.into(),
        fix: fix.map(str::to_string),
    }
}

fn build_checks(facts: &CheckFacts<'_>) -> Vec<ConnectionCheckItem> {
    let mut checks = Vec::new();

    if let Some(first) = facts.addresses.first() {
        let extra = facts.addresses.len().saturating_sub(1);
        let suffix = if extra > 0 {
            format!(" (+{extra} more)")
        } else {
            String::new()
        };
        checks.push(item(
            "network",
            "Local network",
            "ok",
            format!("Reachable at {}{suffix}.", first.address),
            None,
        ));
    } else {
        checks.push(item(
            "network",
            "Local network",
            "fail",
            "This device has no LAN or Tailscale IPv4 address.",
            Some("Connect to Wi-Fi or turn on Tailscale, then refresh."),
        ));
    }

    if facts.beacon_ready {
        checks.push(item(
            "beacon",
            "UDP beacon",
            "ok",
            format!("Listening and broadcasting on UDP {BEACON_PORT}."),
            None,
        ));
    } else {
        let detail = match facts.beacon_error {
            Some(error) => format!("UDP {BEACON_PORT} is not listening: {error}"),
            None => format!("UDP {BEACON_PORT} is not listening."),
        };
        checks.push(item(
            "beacon",
            "UDP beacon",
            "fail",
            detail,
            Some("Close the app using that port and restart OpenDrop."),
        ));
    }

    if facts.mdns_ready {
        checks.push(item(
            "mdns",
            "mDNS advertising",
            "ok",
            "Advertising _opendrop._udp.local. on port 5353.",
            None,
        ));
    } else {
        let detail = match facts.mdns_error {
            Some(error) => format!("mDNS is unavailable: {error}"),
            None => "mDNS is not running yet.".to_string(),
        };
        checks.push(item(
            "mdns",
            "mDNS advertising",
            if facts.beacon_ready { "warn" } else { "fail" },
            detail,
            Some("If devices stay hidden, check that multicast is allowed on this network or use Direct connect."),
        ));
    }

    if facts.probe_port == DEFAULT_PROBE_PORT {
        checks.push(item(
            "direct_connect",
            "Direct connect listener",
            "ok",
            format!("Listening on TCP {DEFAULT_PROBE_PORT} for IP / Tailscale connections."),
            None,
        ));
    } else {
        let fix = format!(
            "Enter host:{} when connecting manually, or close the app using TCP {DEFAULT_PROBE_PORT} and restart OpenDrop.",
            facts.probe_port
        );
        checks.push(item(
            "direct_connect",
            "Direct connect listener",
            "warn",
            format!(
                "TCP {DEFAULT_PROBE_PORT} was busy, so direct connect uses fallback port {}.",
                facts.probe_port
            ),
            Some(&fix),
        ));
    }

    checks.push(item(
        "localsend",
        "LocalSend compatibility",
        "ok",
        if facts.localsend_detected {
            format!(
                "LocalSend is using port {LOCALSEND_PORT}. OpenDrop uses {BEACON_PORT}, so both can run together."
            )
        } else {
            format!(
                "OpenDrop uses port {BEACON_PORT} and leaves LocalSend's port {LOCALSEND_PORT} free."
            )
        },
        None,
    ));

    if facts.nearby_peers > 0 {
        checks.push(item(
            "nearby",
            "Nearby devices",
            "ok",
            format!(
                "{} OpenDrop device{} visible on this network.",
                facts.nearby_peers,
                if facts.nearby_peers == 1 { "" } else { "s" }
            ),
            None,
        ));
    } else {
        checks.push(item(
            "nearby",
            "Nearby devices",
            "warn",
            "No OpenDrop device is visible on this network yet.",
            Some("Open OpenDrop on the other device and join the same Wi-Fi. If the network blocks multicast or you are on a hotspot, use Connect by IP / Tailscale in Devices."),
        ));
    }

    if facts.receiving_paused {
        checks.push(item(
            "receiving",
            "Receiving",
            "warn",
            "Receiving is paused, so incoming offers are declined automatically.",
            Some("Unpause receiving from the menu bar or Settings."),
        ));
    } else {
        checks.push(item(
            "receiving",
            "Receiving",
            "ok",
            "Ready to receive offers from paired and nearby devices.",
            None,
        ));
    }

    checks
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base_facts<'a>(addresses: &'a [DirectAddress]) -> CheckFacts<'a> {
        CheckFacts {
            addresses,
            beacon_ready: true,
            beacon_error: None,
            mdns_ready: true,
            mdns_error: None,
            probe_port: DEFAULT_PROBE_PORT,
            nearby_peers: 1,
            receiving_paused: false,
            localsend_detected: false,
        }
    }

    fn status<'a>(checks: &'a [ConnectionCheckItem], id: &str) -> &'a str {
        checks
            .iter()
            .find(|check| check.id == id)
            .map(|check| check.status.as_str())
            .unwrap()
    }

    #[test]
    fn healthy_device_passes_every_check() {
        let addresses = vec![DirectAddress {
            address: "192.168.1.4:53318".into(),
            ip: "192.168.1.4".into(),
            port: DEFAULT_PROBE_PORT,
            kind: "lan".into(),
        }];
        let checks = build_checks(&base_facts(&addresses));
        assert!(checks.iter().all(|check| check.status == "ok"));
        assert!(status(&checks, "localsend") == "ok");
    }

    #[test]
    fn port_clash_and_missing_network_surface_actionable_failures() {
        assert_ne!(BEACON_PORT, LOCALSEND_PORT);
        assert_ne!(DEFAULT_PROBE_PORT, LOCALSEND_PORT);

        let mut facts = base_facts(&[]);
        facts.beacon_ready = false;
        facts.beacon_error = Some("address already in use");
        facts.mdns_ready = false;
        facts.probe_port = 54321;
        facts.nearby_peers = 0;
        facts.receiving_paused = true;

        let checks = build_checks(&facts);
        assert_eq!(status(&checks, "network"), "fail");
        assert_eq!(status(&checks, "beacon"), "fail");
        assert_eq!(status(&checks, "mdns"), "fail");
        assert_eq!(status(&checks, "direct_connect"), "warn");
        assert_eq!(status(&checks, "nearby"), "warn");
        assert_eq!(status(&checks, "receiving"), "warn");
        let direct = checks
            .iter()
            .find(|check| check.id == "direct_connect")
            .unwrap();
        assert!(direct.detail.contains("54321"));
        assert!(direct.fix.as_deref().unwrap().contains("host:54321"));
    }
}
