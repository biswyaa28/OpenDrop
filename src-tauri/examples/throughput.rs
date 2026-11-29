//! LAN download throughput A/B: same payload, same code path, one variable.
//!
//! Both endpoints use `opendrop_lib::transport::build`, which is what the app
//! ships, so a result here reflects the real transport configuration. Each
//! measurement gets a fresh store and a fresh connection, so no run is warmed up
//! by an earlier one.
//!
//! Two shapes, because they answer different questions:
//!
//! * `--ab` (default) runs both endpoints in this process and compares the two
//!   congestion controllers back to back. Fast, but the traffic never touches a
//!   wire: the round trip is far below anything two devices see, so a near-tie
//!   is not evidence of a near-tie on a real link.
//! * `--serve` / `--pull` splits the two ends so the measurement can run between
//!   two physical devices on the link that matters. This is the shape that
//!   settles the question.
//!
//! ```sh
//! # back-to-back A/B on one host
//! cargo run --profile bench --example throughput -- --ab --size-mb 256 --runs 5
//!
//! # two devices, same Wi-Fi/LAN
//! cargo run --profile bench --example throughput -- --serve --size-mb 512 --controller bbr
//! cargo run --profile bench --example throughput -- --pull '<TICKET=...>' --runs 5 --controller bbr
//! ```

use std::{
    net::{Ipv4Addr, SocketAddr, UdpSocket},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail};
use futures_util::StreamExt;
use iroh::{
    Endpoint, EndpointAddr, RelayMode, SecretKey, TransportAddr,
    address_lookup::memory::MemoryLookup, endpoint::presets, protocol::Router,
};
use iroh_blobs::{
    BlobFormat, BlobsProtocol,
    api::{
        Store,
        blobs::AddPathOptions,
        downloader::{DownloadProgressItem, Shuffled},
        proto::ImportMode,
    },
    store::fs::{FsStore, options::Options},
    ticket::BlobTicket,
};
use opendrop_lib::transport::{CongestionController, build};

const MIB: f64 = 1024.0 * 1024.0;

#[tokio::main]
async fn main() -> Result<()> {
    let args = std::env::args().collect::<Vec<_>>();

    if let Some(ticket) = flag_value(&args, "--pull") {
        return pull(&ticket).await;
    }
    if args.iter().any(|arg| arg == "--serve") {
        return serve().await;
    }
    run_ab().await
}

// ---------------------------------------------------------------------------
// Mode 1: both endpoints in this process.
// ---------------------------------------------------------------------------

async fn run_ab() -> Result<()> {
    let size_mb = num_arg("--size-mb").unwrap_or(128);
    let runs = num_arg("--runs").unwrap_or(3).max(1);

    let source = temp_payload(size_mb).await?;
    let size_bytes = size_mb * 1024 * 1024;

    println!(
        "A/B on one host — payload: {size_mb} MiB, runs per config: {runs}\n\
         (one host means no real round trip; see `--serve`/`--pull` for two devices)\n"
    );

    let mut results: Vec<(CongestionController, Vec<f64>)> = Vec::new();
    for controller in [CongestionController::Default, CongestionController::Bbr] {
        // Discard one run so endpoint setup cannot favour the first config.
        let warm = measure_ab(controller, &source).await?;
        println!(
            "{:<8} warm-up   {:>7.1} MiB/s ({} bytes)",
            controller.label(),
            warm.mib_per_second(),
            warm.bytes
        );

        let mut samples = Vec::new();
        for run in 1..=runs {
            let sample = measure_ab(controller, &source).await?;
            if sample.bytes != size_bytes {
                bail!(
                    "{} run {run} transferred {} of {} bytes",
                    controller.label(),
                    sample.bytes,
                    size_bytes
                );
            }
            println!(
                "{:<8} run {run:<4}  {:>7.1} MiB/s in {:.2}s",
                controller.label(),
                sample.mib_per_second(),
                sample.elapsed.as_secs_f64()
            );
            samples.push(sample.mib_per_second());
        }
        results.push((controller, samples));
    }

    println!("\n--- median of {runs} ---");
    let mut medians = Vec::new();
    for (controller, samples) in &results {
        let median = median(samples);
        println!("{:<8} {median:>7.1} MiB/s", controller.label());
        medians.push((*controller, median));
    }

    let (default, bbr) = (medians[0].1, medians[1].1);
    let delta = (bbr - default) / default * 100.0;
    println!("\nbbr3 vs default: {delta:+.1}%");
    if delta.abs() < 5.0 {
        println!(
            "verdict: within noise on this host — do not switch without a \
             two-device measurement over a real link"
        );
    } else if delta > 0.0 {
        println!("verdict: bbr3 is faster here");
    } else {
        println!("verdict: default is faster here");
    }

    let _ = tokio::fs::remove_file(&source).await;
    Ok(())
}

async fn measure_ab(controller: CongestionController, source: &Path) -> Result<Measurement> {
    let dir = std::env::temp_dir().join(format!(
        "opendrop-bench-{}-{}",
        std::process::id(),
        controller.label()
    ));
    let server_dir = dir.join("server");
    let client_dir = dir.join("client");
    tokio::fs::create_dir_all(&server_dir).await?;
    tokio::fs::create_dir_all(&client_dir).await?;

    let (server, _router, tag, addr) = start_server(controller, &server_dir, source).await?;

    let lookup = MemoryLookup::new();
    lookup.add_endpoint_info(addr.clone());
    let client = Endpoint::builder(presets::Minimal)
        .secret_key(SecretKey::generate())
        .relay_mode(RelayMode::Disabled)
        .address_lookup(lookup)
        .transport_config(build(controller)?)
        .bind()
        .await
        .context("binding the bench client")?;
    let client_store = open_store(&client_dir).await?;

    let measurement = download(&client, &client_store, &addr, tag.hash()).await?;

    drop(server);
    let _ = tokio::fs::remove_dir_all(&dir).await;
    Ok(measurement)
}

// ---------------------------------------------------------------------------
// Mode 2: server and client split across two devices.
// ---------------------------------------------------------------------------

async fn serve() -> Result<()> {
    let size_mb = num_arg("--size-mb").unwrap_or(512);
    let controller = controller_arg();

    let source = temp_payload(size_mb).await?;
    let server_dir =
        std::env::temp_dir().join(format!("opendrop-bench-serve-{}", std::process::id()));
    tokio::fs::create_dir_all(&server_dir).await?;

    let (server, _router, tag, addr) = start_server(controller, &server_dir, &source).await?;
    println!(
        "serving {} MiB with the {} transport\n",
        size_mb,
        controller.label()
    );
    println!(
        "TICKET={}",
        BlobTicket::new(addr, tag.hash(), BlobFormat::Raw)
    );
    println!(
        "\nOn the other device:\n  cargo run --profile bench --example throughput -- \
         --pull '<TICKET=...>' --runs 5 --controller {}\n\nCtrl-C to stop.\n",
        controller.label()
    );

    // Ctrl-C terminates the process; there is nothing to shut down gracefully
    // in a bench.
    futures_util::future::pending::<()>().await;
    drop(server);
    let _ = tokio::fs::remove_dir_all(&server_dir).await;
    Ok(())
}

async fn pull(ticket: &str) -> Result<()> {
    let ticket: BlobTicket = ticket
        .trim()
        .trim_start_matches("TICKET=")
        .parse()
        .context("parsing the ticket from --serve")?;
    let controller = controller_arg();
    let runs = num_arg("--runs").unwrap_or(3).max(1);
    let addr = ticket.addr().clone();

    println!(
        "pulling from {} with the {} transport, {runs} runs\n",
        addr.id.fmt_short(),
        controller.label()
    );

    let lookup = MemoryLookup::new();
    lookup.add_endpoint_info(addr.clone());
    let client = Endpoint::builder(presets::Minimal)
        .secret_key(SecretKey::generate())
        .relay_mode(RelayMode::Disabled)
        .address_lookup(lookup)
        .transport_config(build(controller)?)
        .bind()
        .await
        .context("binding the client")?;

    let mut samples = Vec::new();
    for run in 1..=runs {
        // A fresh store per run, otherwise a second pull of the same blob is a
        // cache hit rather than a transfer.
        let dir =
            std::env::temp_dir().join(format!("opendrop-bench-pull-{}-{run}", std::process::id()));
        tokio::fs::create_dir_all(&dir).await?;
        let store = open_store(&dir).await?;

        let sample = download(&client, &store, &addr, ticket.hash()).await?;
        println!(
            "run {run:<4}  {:>7.1} MiB/s in {:.2}s ({} bytes)",
            sample.mib_per_second(),
            sample.elapsed.as_secs_f64(),
            sample.bytes
        );
        samples.push(sample.mib_per_second());

        drop(store);
        let _ = tokio::fs::remove_dir_all(&dir).await;
    }

    println!("\nmedian of {runs}: {:.1} MiB/s", median(&samples));
    Ok(())
}

// ---------------------------------------------------------------------------
// Shared pieces.
// ---------------------------------------------------------------------------

struct Measurement {
    bytes: u64,
    elapsed: Duration,
}

impl Measurement {
    fn mib_per_second(&self) -> f64 {
        self.bytes as f64 / self.elapsed.as_secs_f64() / MIB
    }
}

/// Bind a blobs server on this host, import `source`, and hand back the address
/// a client can dial directly (no discovery, no relay).
async fn start_server(
    controller: CongestionController,
    store_dir: &Path,
    source: &Path,
) -> Result<(Endpoint, Router, iroh_blobs::api::TempTag, EndpointAddr)> {
    let server = Endpoint::builder(presets::Minimal)
        .secret_key(SecretKey::generate())
        .relay_mode(RelayMode::Disabled)
        .transport_config(build(controller)?)
        .bind()
        .await
        .context("binding the bench server")?;
    let store = open_store(store_dir).await?;
    let router = Router::builder(server.clone())
        .accept(iroh_blobs::ALPN, BlobsProtocol::new(&store, None))
        .spawn();

    let tag = store
        .blobs()
        .add_path_with_opts(AddPathOptions {
            path: source.to_path_buf(),
            format: BlobFormat::Raw,
            mode: ImportMode::TryReference,
        })
        .temp_tag()
        .await
        .context("importing the payload")?;

    let port = server
        .bound_sockets()
        .first()
        .map(|socket| socket.port())
        .context("the bench server reported no bound socket")?;
    let ip = lan_ipv4().unwrap_or(Ipv4Addr::LOCALHOST);
    let addr = EndpointAddr::from_parts(
        server.id(),
        [TransportAddr::Ip(SocketAddr::new(ip.into(), port))],
    );

    Ok((server, router, tag, addr))
}

/// Time one full blob download into `store`.
async fn download(
    client: &Endpoint,
    store: &Store,
    server: &EndpointAddr,
    hash: iroh_blobs::Hash,
) -> Result<Measurement> {
    let request = BlobTicket::new(server.clone(), hash, BlobFormat::Raw).hash_and_format();
    let downloader = store.downloader(client);

    let started = Instant::now();
    let mut stream = downloader
        .download(request, Shuffled::new(vec![server.id]))
        .stream()
        .await
        .context("starting the download")?;

    let mut bytes = 0u64;
    while let Some(item) = stream.next().await {
        match item {
            DownloadProgressItem::Progress(offset) => bytes = bytes.max(offset),
            DownloadProgressItem::Error(err) => bail!("download error: {err}"),
            DownloadProgressItem::DownloadError => bail!("the peer failed to serve the payload"),
            _ => {}
        }
    }

    Ok(Measurement {
        bytes,
        elapsed: started.elapsed(),
    })
}

async fn open_store(dir: &Path) -> Result<Store> {
    let options = Options::new(dir);
    let store: Store = FsStore::load_with_opts(dir.join("blobs.db"), options)
        .await
        .with_context(|| format!("opening a store at {}", dir.display()))?
        .into();
    Ok(store)
}

/// The host's outbound IPv4 address, so the transfer crosses the LAN interface
/// rather than loopback when one is available.
fn lan_ipv4() -> Option<Ipv4Addr> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    socket.connect((Ipv4Addr::new(8, 8, 8, 8), 80)).ok()?;
    match socket.local_addr().ok()?.ip() {
        std::net::IpAddr::V4(ip) if !ip.is_loopback() && !ip.is_unspecified() => Some(ip),
        _ => None,
    }
}

async fn temp_payload(size_mb: u64) -> Result<PathBuf> {
    use tokio::io::AsyncWriteExt;

    let path = std::env::temp_dir().join(format!("opendrop-bench-{}.bin", std::process::id()));

    // Pseudo-random so the payload is not a run of zero pages that an SSD
    // controller could shortcut.
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    let mut block = vec![0u8; 1024 * 1024];
    let mut file = tokio::fs::File::create(&path).await?;
    for _ in 0..size_mb {
        for chunk in block.chunks_mut(8) {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            chunk.copy_from_slice(&seed.to_le_bytes()[..chunk.len()]);
        }
        file.write_all(&block).await?;
    }
    file.flush().await?;
    Ok(path)
}

fn num_arg(flag: &str) -> Option<u64> {
    let args = std::env::args().collect::<Vec<_>>();
    flag_value(&args, flag)?.parse().ok()
}

fn flag_value(args: &[String], flag: &str) -> Option<String> {
    let mut iter = args.iter().skip(1);
    while let Some(arg) = iter.next() {
        if arg == flag {
            return iter.next().cloned();
        }
    }
    None
}

fn controller_arg() -> CongestionController {
    let args = std::env::args().collect::<Vec<_>>();
    flag_value(&args, "--controller")
        .and_then(|value| CongestionController::parse(&value))
        .unwrap_or(CongestionController::Default)
}

fn median(samples: &[f64]) -> f64 {
    if samples.is_empty() {
        return 0.0;
    }
    let mut sorted = samples.to_vec();
    sorted.sort_by(|a, b| a.total_cmp(b));
    let mid = sorted.len() / 2;
    if sorted.len().is_multiple_of(2) {
        (sorted[mid - 1] + sorted[mid]) / 2.0
    } else {
        sorted[mid]
    }
}
