//! The QUIC transport configuration, shared by the app and the throughput
//! harness in `examples/throughput.rs` so both measure the same thing.
//!
//! iroh's stock configuration is tuned for a 100 Mbps, 100 ms-RTT link. OpenDrop
//! mostly runs on a LAN, where the round trip is a fraction of a millisecond and
//! the link may be a gigabit. Which congestion controller wins in that regime is
//! an empirical question, so it lives behind one switch that the harness can
//! flip.

use std::time::Duration;

use anyhow::{Context, Result};
use iroh::endpoint::{IdleTimeout, QuicTransportConfig};

/// Keep-alive interval for an open pairing stream. Both the connection and the
/// individual QUIC paths get one, so hotspot NATs never see a silent flow.
pub const KEEP_ALIVE: Duration = Duration::from_secs(5);

/// Idle timeout for a pairing stream, deliberately longer than the 75 s the
/// initiator waits: a stream that waits for a human to compare a 4-digit code
/// must not be closed underneath that wait by the stock 30 s default.
pub const IDLE_TIMEOUT: Duration = Duration::from_secs(90);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CongestionController {
    /// Whatever iroh ships. This is the baseline the harness compares against.
    Default,
    /// BBRv3, which is what the upstream reports suggest for high-bandwidth,
    /// low-latency paths.
    Bbr,
}

impl CongestionController {
    pub fn label(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::Bbr => "bbr3",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.to_ascii_lowercase().as_str() {
            "default" => Some(Self::Default),
            "bbr" | "bbr3" => Some(Self::Bbr),
            _ => None,
        }
    }
}

pub fn build(controller: CongestionController) -> Result<QuicTransportConfig> {
    let idle = IdleTimeout::try_from(IDLE_TIMEOUT).context("configuring the QUIC idle timeout")?;
    let mut builder = QuicTransportConfig::builder()
        .keep_alive_interval(KEEP_ALIVE)
        .default_path_keep_alive_interval(KEEP_ALIVE)
        .max_idle_timeout(Some(idle))
        .default_path_max_idle_timeout(IDLE_TIMEOUT);

    if controller == CongestionController::Bbr {
        builder = builder.congestion_controller_factory(std::sync::Arc::new(
            noq_proto::congestion::Bbr3Config::default(),
        ));
    }

    Ok(builder.build())
}
