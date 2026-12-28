//! Quick Share receive state machine for one TCP connection.
//!
//! Android layers three protocols: Nearby Connections (offline frames on the
//! wire), UKEY2/SecureMessage (the encryption), and Quick Share (the file
//! metadata and accept/reject frames, themselves carried inside `BYTES`
//! payloads). This module drives all three from the receiving side.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use anyhow::{Context, Result, anyhow, bail};
use prost::Message;
use rand::Rng;
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufWriter},
    sync::{mpsc, oneshot},
};
use uuid::Uuid;

use crate::models::{ConflictPolicy, OfferDecision, TransferItem, TransferProgressEvent};

use super::{
    proto::{self, nc, share},
    ukey2::{self, SessionKeys},
};

/// A single frame larger than this is treated as a protocol error instead of
/// allocating without bound.
const MAX_FRAME_BYTES: usize = 32 * 1024 * 1024;
/// Upper bound on all `BYTES` payloads buffered while reassembling a frame.
/// A peer that never sends `LAST_CHUNK` must not be able to grow the heap.
const MAX_BUFFERED_BYTES: usize = MAX_FRAME_BYTES;
/// Upper bound on distinct payload ids buffered at once.
const MAX_BUFFERED_PAYLOADS: usize = 64;
/// A single introduction carrying more files than this is rejected outright.
const MAX_FILES_PER_TRANSFER: usize = 4096;
/// Keep this much space free after a completed transfer.
const FREE_SPACE_HEADROOM: u64 = 32 * 1024 * 1024;
/// How long `OfferModal` has to answer before the sender is told no.
const DECISION_TIMEOUT: Duration = Duration::from_secs(60);
/// Android drops a connection that stops answering keep-alives.
const KEEPALIVE_INTERVAL: Duration = Duration::from_secs(10);
/// Minimum gap between `transfer-progress` events while receiving. Matching the
/// sender's cadence keeps a gigabyte-sized file from flooding the event channel
/// with thousands of updates per second.
const PROGRESS_INTERVAL: Duration = Duration::from_millis(120);
/// Buffer writes before touching the file handle so 64 KiB chunks coalesce
/// into far fewer blocking disk operations.
const WRITE_BUFFER_BYTES: usize = 256 * 1024;

/// One file advertised in the Quick Share introduction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IncomingFile {
    pub name: String,
    pub size: u64,
    pub payload_id: i64,
}

/// Everything the UI needs to show an incoming-offer sheet.
#[derive(Debug, Clone)]
pub struct OfferInfo {
    pub transfer_id: String,
    pub sender_id: String,
    pub sender_name: String,
    pub sender_os: String,
    pub files: Vec<IncomingFile>,
    pub total_size: u64,
    /// The four digits derived from the UKEY2 authentication string.
    pub pin: String,
    /// Incoming names that already exist in the download folder.
    pub conflicts: Vec<String>,
}

/// Terminal state of one Quick Share receive, emitted once the offer has been
/// answered so the Tauri bridge can append it to the shared transfer history.
pub struct FinishedTransfer {
    pub transfer_id: String,
    pub peer_name: String,
    pub items: Vec<TransferItem>,
    pub total_size: u64,
    /// Files actually written. Empty unless `status` is `completed`.
    pub saved_paths: Vec<String>,
    /// `"completed"`, `"declined"`, `"cancelled"` or `"failed"`.
    pub status: String,
}

/// Events the transport layer hands to the Tauri bridge.
pub enum ReceiverEvent {
    Offer {
        offer: OfferInfo,
        decision: oneshot::Sender<OfferDecision>,
    },
    Progress(TransferProgressEvent),
    Finished(FinishedTransfer),
}

pub struct ReceiverConfig {
    pub downloads_dir: PathBuf,
}

struct ReceivedFile {
    path: PathBuf,
    file: BufWriter<tokio::fs::File>,
    name: String,
    size: u64,
    received: u64,
    done: bool,
}

/// Serve one inbound TCP connection until the transfer finishes, is declined
/// or fails. The returned error always leaves the filesystem clean: any file
/// created for this connection is removed unless it completed byte-for-byte.
pub async fn serve<S>(
    stream: S,
    config: ReceiverConfig,
    events: mpsc::UnboundedSender<ReceiverEvent>,
) -> Result<()>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let (mut reader, mut writer) = tokio::io::split(stream);

    // --- plaintext connection request + UKEY2 --------------------------------
    let first = read_frame(&mut reader)
        .await
        .context("reading the first Quick Share frame")?;
    let (sender_id, sender_name, client_init) = match parse_connection_request(&first) {
        Some((id, name)) => (
            id,
            name,
            read_frame(&mut reader)
                .await
                .context("reading UKEY2 ClientInit")?,
        ),
        None => ("quickshare".to_string(), "Nearby Device".to_string(), first),
    };

    let (handshake, server_init) =
        ukey2::ServerHandshake::accept(&client_init).context("parsing UKEY2 ClientInit")?;
    write_frame(&mut writer, &server_init)
        .await
        .context("sending UKEY2 ServerInit")?;
    let finish = read_frame(&mut reader)
        .await
        .context("reading UKEY2 ClientFinish")?;
    let keys = handshake
        .finish(&finish)
        .context("completing the UKEY2 handshake")?;
    let pin = keys.pin.clone();

    // --- plaintext connection response --------------------------------------
    // Android and NearDrop both send this once the keys exist. Sending ours
    // immediately means a client that waits for the server cannot deadlock.
    write_frame(&mut writer, &nc_connection_response().encode_to_vec())
        .await
        .context("sending the Nearby Connections response")?;

    let mut pending_secure = None;
    for _ in 0..4 {
        let raw = read_frame(&mut reader).await?;
        if proto::SecureMessage::decode(raw.as_slice()).is_ok() {
            pending_secure = Some(raw);
            break;
        }
    }
    let pending_secure =
        pending_secure.ok_or_else(|| anyhow!("sender never started the encrypted channel"))?;

    // --- encrypted handshake: paired key encryption/result ------------------
    let mut send_seq = 0i32;
    let mut recv_seq = 0i32;
    let mut encryption_sent = false;
    let mut result_sent = false;

    let mut bytes = HashMap::<i64, Vec<u8>>::new();
    let mut queued = Some(pending_secure);
    let introduction = loop {
        let frame = read_secure_offline(&mut reader, &keys, &mut recv_seq, queued.take()).await?;
        let v1 = frame.v1.unwrap_or_default();

        if v1.keep_alive.is_some() {
            send_offline_frame(&mut writer, &keys, &mut send_seq, &keep_alive_ack()).await?;
            continue;
        }
        if v1.disconnection.is_some() {
            bail!("sender disconnected before the introduction");
        }
        // Bandwidth upgrades and newer frame types are negotiation chatter;
        // they carry no Quick Share payload and must not close the socket.
        if is_ignorable_frame(&v1) {
            continue;
        }

        let Some(transfer) = v1.payload_transfer else {
            continue;
        };
        if transfer.packet_type == Some(nc::PacketType::Control as i32) {
            if let Some(control) = transfer.control_message
                && is_cancel(&control)
            {
                bail!("sender cancelled the transfer");
            }
            continue;
        }
        let Some(header) = transfer.payload_header else {
            continue;
        };
        if header.r#type.unwrap_or(nc::PayloadType::Bytes as i32) != nc::PayloadType::Bytes as i32 {
            continue;
        }
        let Some(chunk) = transfer.payload_chunk else {
            continue;
        };
        let id = header.id.ok_or_else(|| anyhow!("payload without an id"))?;
        let Some(payload) = feed_bytes(
            &mut bytes,
            id,
            chunk.offset.unwrap_or(0),
            chunk.body.as_deref().unwrap_or(&[]),
            chunk.flags.unwrap_or(0) & nc::LAST_CHUNK != 0,
        )?
        else {
            continue;
        };

        let frame =
            share::Frame::decode(payload.as_slice()).context("decoding a Quick Share frame")?;
        let v1 = frame.v1.unwrap_or_default();
        let is_encryption = v1.paired_key_encryption.is_some()
            || v1.r#type == Some(share::FrameType::PairedKeyEncryption as i32);
        let is_result = v1.paired_key_result.is_some()
            || v1.r#type == Some(share::FrameType::PairedKeyResult as i32);
        if is_encryption || is_result {
            // Android waits for both halves before it sends its own result and
            // then the introduction. Encryption goes first so a sender already
            // past its encryption state still recognizes the result.
            if !encryption_sent {
                send_sharing_frame(
                    &mut writer,
                    &keys,
                    &mut send_seq,
                    &sharing_paired_key_encryption(),
                )
                .await?;
                encryption_sent = true;
            }
            if !result_sent {
                send_sharing_frame(
                    &mut writer,
                    &keys,
                    &mut send_seq,
                    &sharing_paired_key_result_unable(),
                )
                .await?;
                result_sent = true;
            }
        } else if let Some(introduction) = v1.introduction {
            break introduction;
        } else if v1.r#type == Some(share::FrameType::Cancel as i32) {
            bail!("sender cancelled the transfer");
        }
    };

    // --- introduction -> user decision --------------------------------------
    let files = parse_files(&introduction)?;
    if files.is_empty() {
        bail!("introduction contained no files");
    }
    let total_size = files
        .iter()
        .fold(0u64, |total, file| total.saturating_add(file.size));
    let label = offer_label(&files);
    let transfer_id = Uuid::new_v4().to_string();
    let items: Vec<TransferItem> = files
        .iter()
        .map(|file| TransferItem {
            relative_path: file.name.clone(),
            size: file.size,
        })
        .collect();
    let peer_name = sender_name.clone();

    emit_progress(
        &events,
        progress_event(&transfer_id, &label, 0, total_size, 0, "offering", None),
    );

    let conflict_dir = config.downloads_dir.clone();
    let conflict_names: Vec<String> = files.iter().map(|file| file.name.clone()).collect();
    let conflicts: Vec<String> = tokio::task::spawn_blocking(move || {
        conflict_names
            .into_iter()
            .filter(|name| std::fs::symlink_metadata(conflict_dir.join(name)).is_ok())
            .collect()
    })
    .await
    .unwrap_or_default();
    let (decision_tx, mut decision_rx) = oneshot::channel();
    if events
        .send(ReceiverEvent::Offer {
            offer: OfferInfo {
                transfer_id: transfer_id.clone(),
                sender_id,
                sender_name,
                sender_os: "android".to_string(),
                files: files.clone(),
                total_size,
                pin,
                conflicts,
            },
            decision: decision_tx,
        })
        .is_err()
    {
        // No UI attached (shutdown in progress); refuse instead of hanging.
        let _ = send_sharing_frame(
            &mut writer,
            &keys,
            &mut send_seq,
            &sharing_connection_response(share::ResponseStatus::Reject),
        )
        .await;
        return Ok(());
    }

    let decision = wait_for_decision(&mut decision_rx, &mut writer, &keys, &mut send_seq).await?;
    if !decision.accepted {
        let _ = send_sharing_frame(
            &mut writer,
            &keys,
            &mut send_seq,
            &sharing_connection_response(share::ResponseStatus::Reject),
        )
        .await;
        let _ = send_disconnection(&mut writer, &keys, &mut send_seq).await;
        emit_finished(
            &events,
            FinishedTransfer {
                transfer_id: transfer_id.clone(),
                peer_name,
                items,
                total_size,
                saved_paths: Vec::new(),
                status: "declined".to_string(),
            },
        );
        emit_progress(
            &events,
            progress_event(&transfer_id, &label, 0, total_size, 0, "declined", None),
        );
        return Ok(());
    }

    let prepared =
        match prepare_files(&config.downloads_dir, &files, decision.conflict_policy).await {
            Ok(prepared) => prepared,
            Err(err) => {
                let _ = send_sharing_frame(
                    &mut writer,
                    &keys,
                    &mut send_seq,
                    &sharing_connection_response(share::ResponseStatus::NotEnoughSpace),
                )
                .await;
                emit_finished(
                    &events,
                    FinishedTransfer {
                        transfer_id: transfer_id.clone(),
                        peer_name,
                        items,
                        total_size,
                        saved_paths: Vec::new(),
                        status: "failed".to_string(),
                    },
                );
                emit_progress(
                    &events,
                    progress_event(
                        &transfer_id,
                        &label,
                        0,
                        total_size,
                        0,
                        "failed",
                        Some(err.to_string()),
                    ),
                );
                return Err(err);
            }
        };
    let (mut sinks, skipped) = prepared;

    send_sharing_frame(
        &mut writer,
        &keys,
        &mut send_seq,
        &sharing_connection_response(share::ResponseStatus::Accept),
    )
    .await?;

    // --- file payloads -------------------------------------------------------
    let mut transfer_bytes = HashMap::<i64, Vec<u8>>::new();
    let mut skipped_done = std::collections::HashSet::new();
    let started = Instant::now();
    let mut received = 0u64;
    let mut last_progress = Instant::now() - PROGRESS_INTERVAL;
    let complete = |sinks: &HashMap<i64, ReceivedFile>,
                    skipped: &std::collections::HashSet<i64>,
                    skipped_done: &std::collections::HashSet<i64>| {
        sinks.values().all(|sink| sink.done) && skipped.iter().all(|id| skipped_done.contains(id))
    };
    let outcome: Result<()> = async {
        loop {
            let frame = read_secure_offline(&mut reader, &keys, &mut recv_seq, None).await?;
            let v1 = frame.v1.unwrap_or_default();

            if v1.keep_alive.is_some() {
                send_offline_frame(&mut writer, &keys, &mut send_seq, &keep_alive_ack()).await?;
                continue;
            }
            if v1.disconnection.is_some() {
                if complete(&sinks, &skipped, &skipped_done) {
                    return Ok(());
                }
                bail!("sender disconnected mid-transfer");
            }
            // Same no-op rule as setup: upgrades and unknown frame types must
            // not tear down an in-progress transfer.
            if is_ignorable_frame(&v1) {
                continue;
            }

            let Some(transfer) = v1.payload_transfer else {
                continue;
            };
            if transfer.packet_type == Some(nc::PacketType::Control as i32) {
                if let Some(control) = transfer.control_message
                    && is_cancel(&control)
                {
                    bail!("sender cancelled the transfer");
                }
                continue;
            }
            let Some(header) = transfer.payload_header else {
                continue;
            };
            let id = header
                .id
                .ok_or_else(|| anyhow!("payload chunk without an id"))?;
            let payload_type = header.r#type.unwrap_or(nc::PayloadType::Bytes as i32);

            if payload_type == nc::PayloadType::Bytes as i32 {
                // Post-accept BYTES payloads are progress/ack chatter we do not
                // consume, but they must still be drained to keep offsets sane.
                if let Some(chunk) = transfer.payload_chunk {
                    let _ = feed_bytes(
                        &mut transfer_bytes,
                        id,
                        chunk.offset.unwrap_or(0),
                        chunk.body.as_deref().unwrap_or(&[]),
                        chunk.flags.unwrap_or(0) & nc::LAST_CHUNK != 0,
                    )?;
                }
                continue;
            }
            if payload_type != nc::PayloadType::File as i32 {
                continue;
            }

            let Some(chunk) = transfer.payload_chunk else {
                continue;
            };
            if skipped.contains(&id) {
                // The user chose Skip for this clashing file; drain its chunks
                // without creating or touching anything on disk, but wait for
                // its final chunk before closing the transfer.
                if chunk.flags.unwrap_or(0) & nc::LAST_CHUNK != 0 {
                    skipped_done.insert(id);
                }
                continue;
            }
            let offset = chunk
                .offset
                .ok_or_else(|| anyhow!("file chunk without an offset"))?;
            let body = chunk.body.as_deref().unwrap_or(&[]);
            let sink = sinks
                .get_mut(&id)
                .ok_or_else(|| anyhow!("unknown file payload id {id}"))?;
            if offset < 0 || offset as u64 != sink.received {
                bail!(
                    "out-of-order chunk for {}: got {offset}, expected {}",
                    sink.name,
                    sink.received
                );
            }
            if sink.received + body.len() as u64 > sink.size {
                bail!("{} exceeded its declared size", sink.name);
            }

            if !body.is_empty() {
                // Chunks are checked to be strictly sequential above, so no
                // seek is needed before each write.
                sink.file.write_all(body).await?;
                sink.received += body.len() as u64;
                received += body.len() as u64;
                if last_progress.elapsed() >= PROGRESS_INTERVAL {
                    last_progress = Instant::now();
                    let elapsed = started.elapsed().as_secs_f64().max(0.001);
                    let speed = (received as f64 / elapsed) as u64;
                    emit_progress(
                        &events,
                        progress_event(
                            &transfer_id,
                            &sink.name,
                            received,
                            total_size,
                            speed,
                            "transferring",
                            None,
                        ),
                    );
                }
            }
            if chunk.flags.unwrap_or(0) & nc::LAST_CHUNK != 0 {
                sink.file.flush().await?;
                sink.done = true;
                // Always land a final per-file byte count, even when it is the
                // only progress event the file produced.
                let elapsed = started.elapsed().as_secs_f64().max(0.001);
                let speed = (received as f64 / elapsed) as u64;
                emit_progress(
                    &events,
                    progress_event(
                        &transfer_id,
                        &sink.name,
                        received,
                        total_size,
                        speed,
                        "transferring",
                        None,
                    ),
                );
                last_progress = Instant::now();
            }

            if complete(&sinks, &skipped, &skipped_done) {
                return Ok(());
            }
        }
    }
    .await;

    let outcome = match outcome {
        Ok(()) => {
            if let Some(short) = sinks
                .values()
                .find(|sink| sink.received != sink.size)
                .map(|sink| (sink.name.clone(), sink.received, sink.size))
            {
                Err(anyhow!(
                    "{} ended at {} of {} bytes",
                    short.0,
                    short.1,
                    short.2
                ))
            } else {
                Ok(())
            }
        }
        Err(err) => Err(err),
    };

    if let Err(err) = outcome {
        cleanup_sinks(&mut sinks).await;
        let message = err.to_string();
        // The sender aborting is the user-facing "cancelled" case; every other
        // error (protocol, disk, short payload) is a failure.
        let status = if message.contains("cancelled") {
            "cancelled"
        } else {
            "failed"
        };
        emit_finished(
            &events,
            FinishedTransfer {
                transfer_id: transfer_id.clone(),
                peer_name,
                items,
                total_size,
                saved_paths: Vec::new(),
                status: status.to_string(),
            },
        );
        emit_progress(
            &events,
            progress_event(
                &transfer_id,
                &label,
                0,
                total_size,
                0,
                status,
                Some(message),
            ),
        );
        return Err(err);
    }

    // Drop the writers without deleting anything: the files are complete.
    let mut saved_paths: Vec<String> = sinks
        .values()
        .map(|sink| sink.path.to_string_lossy().to_string())
        .collect();
    saved_paths.sort();
    sinks.clear();
    emit_finished(
        &events,
        FinishedTransfer {
            transfer_id: transfer_id.clone(),
            peer_name,
            items,
            total_size,
            saved_paths,
            status: "completed".to_string(),
        },
    );
    emit_progress(
        &events,
        progress_event(
            &transfer_id,
            &label,
            total_size,
            total_size,
            0,
            "completed",
            None,
        ),
    );
    let _ = send_disconnection(&mut writer, &keys, &mut send_seq).await;
    Ok(())
}

// ---------------------------------------------------------------------------
// Framing and secure-message helpers
// ---------------------------------------------------------------------------

pub(crate) async fn read_frame<R>(reader: &mut R) -> Result<Vec<u8>>
where
    R: AsyncRead + Unpin,
{
    let mut length = [0u8; 4];
    reader.read_exact(&mut length).await?;
    let length = u32::from_be_bytes(length) as usize;
    if length == 0 || length > MAX_FRAME_BYTES {
        bail!("invalid frame length {length}");
    }
    let mut payload = vec![0u8; length];
    reader.read_exact(&mut payload).await?;
    Ok(payload)
}

pub(crate) async fn write_frame<W>(writer: &mut W, payload: &[u8]) -> Result<()>
where
    W: AsyncWrite + Unpin,
{
    // Length prefix and payload go out through one vectored write instead of
    // two separate stream writes per frame.
    let header = (payload.len() as u32).to_be_bytes();
    let mut header_offset = 0usize;
    let mut payload_offset = 0usize;
    while header_offset < header.len() || payload_offset < payload.len() {
        let slices = [
            std::io::IoSlice::new(&header[header_offset..]),
            std::io::IoSlice::new(&payload[payload_offset..]),
        ];
        let written = writer.write_vectored(&slices).await?;
        if written == 0 {
            return Err(anyhow!("Quick Share write returned zero bytes"));
        }
        let mut remaining = written;
        let head_take = remaining.min(header.len() - header_offset);
        header_offset += head_take;
        remaining -= head_take;
        payload_offset += remaining.min(payload.len() - payload_offset);
    }
    writer.flush().await?;
    Ok(())
}

pub(crate) async fn send_offline_frame<W>(
    writer: &mut W,
    keys: &SessionKeys,
    sequence: &mut i32,
    frame: &nc::OfflineFrame,
) -> Result<()>
where
    W: AsyncWrite + Unpin,
{
    *sequence += 1;
    let sealed = ukey2::seal(keys, *sequence, &frame.encode_to_vec())?;
    write_frame(writer, &sealed).await
}

pub(crate) async fn read_secure_offline<R>(
    reader: &mut R,
    keys: &SessionKeys,
    sequence: &mut i32,
    queued: Option<Vec<u8>>,
) -> Result<nc::OfflineFrame>
where
    R: AsyncRead + Unpin,
{
    let raw = match queued {
        Some(raw) => raw,
        None => read_frame(reader).await?,
    };
    *sequence += 1;
    let plain = ukey2::open(keys, *sequence, &raw)?;
    nc::OfflineFrame::decode(plain.as_slice()).context("decoding a Nearby Connections frame")
}

/// Send a Quick Share frame the way Android does: the serialized frame travels
/// as a `BYTES` payload split into a data chunk and an empty `LAST_CHUNK`.
pub(crate) async fn send_sharing_frame<W>(
    writer: &mut W,
    keys: &SessionKeys,
    sequence: &mut i32,
    frame: &share::Frame,
) -> Result<()>
where
    W: AsyncWrite + Unpin,
{
    let payload_id = i64::from(rand::random::<u32>());
    let body = frame.encode_to_vec();
    let header = nc::PayloadHeader {
        id: Some(payload_id),
        r#type: Some(nc::PayloadType::Bytes as i32),
        total_size: Some(body.len() as i64),
        ..Default::default()
    };

    let data = nc::PayloadTransferFrame {
        packet_type: Some(nc::PacketType::Data as i32),
        payload_header: Some(header.clone()),
        payload_chunk: Some(nc::PayloadChunk {
            flags: Some(0),
            offset: Some(0),
            body: Some(body.clone()),
            index: None,
        }),
        control_message: None,
    };
    send_offline_frame(writer, keys, sequence, &offline_frame(payload(data))).await?;

    let last = nc::PayloadTransferFrame {
        packet_type: Some(nc::PacketType::Data as i32),
        payload_header: Some(header),
        payload_chunk: Some(nc::PayloadChunk {
            flags: Some(nc::LAST_CHUNK),
            offset: Some(body.len() as i64),
            body: None,
            index: None,
        }),
        control_message: None,
    };
    send_offline_frame(writer, keys, sequence, &offline_frame(payload(last))).await
}

pub(crate) fn offline_frame(v1: nc::V1Frame) -> nc::OfflineFrame {
    nc::OfflineFrame {
        version: Some(nc::Version::V1 as i32),
        v1: Some(v1),
    }
}

pub(crate) fn sharing_frame(v1: share::V1Frame) -> share::Frame {
    share::Frame {
        version: Some(share::Version::V1 as i32),
        v1: Some(v1),
    }
}

fn payload(frame: nc::PayloadTransferFrame) -> nc::V1Frame {
    nc::V1Frame {
        r#type: Some(nc::FrameType::PayloadTransfer as i32),
        payload_transfer: Some(frame),
        ..Default::default()
    }
}

fn nc_connection_response() -> nc::OfflineFrame {
    offline_frame(nc::V1Frame {
        r#type: Some(nc::FrameType::ConnectionResponse as i32),
        connection_response: Some(nc::ConnectionResponseFrame {
            status: Some(0),
            handshake_data: None,
            response: Some(nc::ResponseStatus::Accept as i32),
        }),
        ..Default::default()
    })
}

fn keep_alive_ack() -> nc::OfflineFrame {
    offline_frame(nc::V1Frame {
        r#type: Some(nc::FrameType::KeepAlive as i32),
        keep_alive: Some(nc::KeepAliveFrame {
            ack: Some(true),
            seq_num: None,
        }),
        ..Default::default()
    })
}

fn disconnection() -> nc::OfflineFrame {
    offline_frame(nc::V1Frame {
        r#type: Some(nc::FrameType::Disconnection as i32),
        disconnection: Some(nc::DisconnectionFrame {
            request_safe_to_disconnect: None,
            ack_safe_to_disconnect: None,
        }),
        ..Default::default()
    })
}

async fn send_disconnection<W>(writer: &mut W, keys: &SessionKeys, sequence: &mut i32) -> Result<()>
where
    W: AsyncWrite + Unpin,
{
    send_offline_frame(writer, keys, sequence, &disconnection()).await
}

fn sharing_paired_key_encryption() -> share::Frame {
    let mut signed = [0u8; 72];
    let mut secret = [0u8; 6];
    let mut rng = rand::rng();
    rng.fill_bytes(&mut signed);
    rng.fill_bytes(&mut secret);
    sharing_frame(share::V1Frame {
        r#type: Some(share::FrameType::PairedKeyEncryption as i32),
        paired_key_encryption: Some(share::PairedKeyEncryptionFrame {
            signed_data: Some(signed.to_vec()),
            secret_id_hash: Some(secret.to_vec()),
            ..Default::default()
        }),
        ..Default::default()
    })
}

fn sharing_paired_key_result_unable() -> share::Frame {
    sharing_frame(share::V1Frame {
        r#type: Some(share::FrameType::PairedKeyResult as i32),
        paired_key_result: Some(share::PairedKeyResultFrame {
            status: Some(share::PairedKeyStatus::Unable as i32),
            os_type: None,
        }),
        ..Default::default()
    })
}

fn sharing_connection_response(status: share::ResponseStatus) -> share::Frame {
    sharing_frame(share::V1Frame {
        r#type: Some(share::FrameType::Response as i32),
        connection_response: Some(share::ConnectionResponseFrame {
            status: Some(status as i32),
        }),
        ..Default::default()
    })
}

// ---------------------------------------------------------------------------
// Parsing helpers
// ---------------------------------------------------------------------------

fn parse_connection_request(raw: &[u8]) -> Option<(String, String)> {
    let frame = nc::OfflineFrame::decode(raw).ok()?;
    let request = frame.v1?.connection_request?;
    let name = request
        .endpoint_info
        .as_deref()
        .and_then(endpoint_name)
        .or(request.endpoint_name)
        .unwrap_or_else(|| "Nearby Device".to_string());
    let id = request
        .endpoint_id
        .filter(|id| !id.is_empty())
        .unwrap_or_else(|| "quickshare".to_string());
    Some((id, name))
}

/// Byte 0 is a type bitfield, bytes 1..17 are identification material, byte 17
/// is the name length and the name follows. Same layout as the mDNS `n` TXT.
fn endpoint_name(info: &[u8]) -> Option<String> {
    if info.len() < 18 {
        return None;
    }
    let length = info[17] as usize;
    let name = info.get(18..18 + length)?;
    let name = std::str::from_utf8(name).ok()?.trim();
    (!name.is_empty()).then(|| name.to_string())
}

fn parse_files(introduction: &share::IntroductionFrame) -> Result<Vec<IncomingFile>> {
    if introduction.file_metadata.len() > MAX_FILES_PER_TRANSFER {
        bail!(
            "introduction advertised {} files (limit {MAX_FILES_PER_TRANSFER})",
            introduction.file_metadata.len()
        );
    }
    let mut files = Vec::with_capacity(introduction.file_metadata.len());
    let mut seen = std::collections::HashSet::new();
    for metadata in &introduction.file_metadata {
        let Some(name) = metadata.name.as_deref().and_then(sanitize_file_name) else {
            continue;
        };
        let payload_id = metadata
            .payload_id
            .ok_or_else(|| anyhow!("file metadata without a payload id"))?;
        if !seen.insert(payload_id) {
            bail!("duplicate file payload id {payload_id}");
        }
        files.push(IncomingFile {
            name,
            size: metadata.size.unwrap_or(0).max(0) as u64,
            payload_id,
        });
    }
    Ok(files)
}

fn sanitize_file_name(name: &str) -> Option<String> {
    crate::file_names::sanitize_component(name)
}

fn offer_label(files: &[IncomingFile]) -> String {
    match files {
        [only] => only.name.clone(),
        [] => "Transfer".to_string(),
        many => format!("{} files", many.len()),
    }
}

fn is_cancel(control: &nc::ControlMessage) -> bool {
    matches!(
        control.event,
        Some(event)
            if event == nc::ControlEvent::PayloadCanceled as i32
                || event == nc::ControlEvent::PayloadError as i32
    )
}

/// Frames that are part of Nearby Connections negotiation rather than the Quick
/// Share payload. Android emits bandwidth-upgrade offers (and newer frame types)
/// on some connections; they are safe to silently drop.
fn is_ignorable_frame(v1: &nc::V1Frame) -> bool {
    v1.bandwidth_upgrade_negotiation.is_some()
        || matches!(v1.r#type, Some(frame_type) if !(0..=6).contains(&frame_type))
}

fn feed_bytes(
    buffers: &mut HashMap<i64, Vec<u8>>,
    id: i64,
    offset: i64,
    body: &[u8],
    last: bool,
) -> Result<Option<Vec<u8>>> {
    // Android terminates every payload with a body-less LAST_CHUNK whose offset
    // is zero or omitted, so only chunks that actually carry data are checked.
    if !body.is_empty() {
        if offset < 0 {
            bail!("negative payload offset");
        }
        let expected = buffers.get(&id).map_or(0, |buffer| buffer.len() as i64);
        if expected != offset {
            buffers.remove(&id);
            bail!("out-of-order payload chunk");
        }
        if !buffers.contains_key(&id) && buffers.len() >= MAX_BUFFERED_PAYLOADS {
            bail!("too many concurrently buffered payloads");
        }
        let buffered: usize = buffers
            .values()
            .fold(0usize, |total, buffer| total.saturating_add(buffer.len()));
        if buffered.saturating_add(body.len()) > MAX_BUFFERED_BYTES {
            buffers.remove(&id);
            bail!("buffered payload data exceeds {MAX_BUFFERED_BYTES} bytes");
        }
        buffers.entry(id).or_default().extend_from_slice(body);
    }
    if last {
        Ok(Some(buffers.remove(&id).unwrap_or_default()))
    } else {
        Ok(None)
    }
}

fn progress_event(
    transfer_id: &str,
    file_name: &str,
    bytes_transferred: u64,
    total_bytes: u64,
    speed_bps: u64,
    status: &str,
    error: Option<String>,
) -> TransferProgressEvent {
    TransferProgressEvent {
        transfer_id: transfer_id.to_string(),
        direction: "receive".to_string(),
        peer_name: String::new(),
        item_count: 1,
        file_name: file_name.to_string(),
        bytes_transferred,
        total_bytes,
        speed_bps,
        connection_type: "direct".to_string(),
        status: status.to_string(),
        error,
    }
}

fn emit_progress(events: &mpsc::UnboundedSender<ReceiverEvent>, event: TransferProgressEvent) {
    let _ = events.send(ReceiverEvent::Progress(event));
}

fn emit_finished(events: &mpsc::UnboundedSender<ReceiverEvent>, finished: FinishedTransfer) {
    let _ = events.send(ReceiverEvent::Finished(finished));
}

async fn wait_for_decision<W>(
    decision: &mut oneshot::Receiver<OfferDecision>,
    writer: &mut W,
    keys: &SessionKeys,
    sequence: &mut i32,
) -> Result<OfferDecision>
where
    W: AsyncWrite + Unpin,
{
    let declined = OfferDecision {
        accepted: false,
        conflict_policy: ConflictPolicy::Keep,
    };
    let mut ticker = tokio::time::interval(KEEPALIVE_INTERVAL);
    ticker.tick().await; // the first tick is immediate; skip it
    let deadline = tokio::time::sleep(DECISION_TIMEOUT);
    tokio::pin!(deadline);

    loop {
        tokio::select! {
            answer = &mut *decision => return Ok(answer.unwrap_or(declined)),
            _ = ticker.tick() => {
                if send_offline_frame(writer, keys, sequence, &keep_alive_ack()).await.is_err() {
                    return Ok(declined);
                }
            }
            _ = &mut deadline => return Ok(declined),
        }
    }
}

// ---------------------------------------------------------------------------
// Destination files
// ---------------------------------------------------------------------------

async fn prepare_files(
    directory: &Path,
    files: &[IncomingFile],
    conflict_policy: ConflictPolicy,
) -> Result<(HashMap<i64, ReceivedFile>, std::collections::HashSet<i64>)> {
    tokio::fs::create_dir_all(directory)
        .await
        .with_context(|| format!("creating {}", directory.display()))?;

    // Refuse a transfer that cannot plausibly fit instead of creating files
    // until the disk fills. Metadata may omit sizes (older senders), in which
    // case there is nothing to preflight and the per-chunk write check remains.
    let declared: u64 = files
        .iter()
        .fold(0u64, |total, file| total.saturating_add(file.size));
    if declared > 0
        && let Ok(available) = fs2::available_space(directory)
        && declared.saturating_add(FREE_SPACE_HEADROOM) > available
    {
        bail!(
            "not enough free space in {}: the transfer needs {declared} but only {available} is available",
            directory.display()
        );
    }

    let mut sinks = HashMap::with_capacity(files.len());
    let mut skipped = std::collections::HashSet::new();
    let mut claimed = std::collections::HashSet::new();
    let prepared: Result<()> = async {
        for file in files {
            let base = directory.join(&file.name);
            let base_exists = tokio::fs::symlink_metadata(&base).await.is_ok();
            let target = match conflict_policy {
                ConflictPolicy::Keep => unique_path(directory, &file.name, &mut claimed).await,
                ConflictPolicy::Replace => {
                    if claimed.contains(&base) {
                        unique_path(directory, &file.name, &mut claimed).await
                    } else if base_exists {
                        let meta = tokio::fs::symlink_metadata(&base).await?;
                        if meta.is_dir() {
                            bail!(
                                "cannot replace existing folder {} with an incoming file",
                                base.display()
                            );
                        }
                        tokio::fs::remove_file(&base).await.with_context(|| {
                            format!("replacing existing file {}", base.display())
                        })?;
                        claimed.insert(base.clone());
                        base
                    } else {
                        claimed.insert(base.clone());
                        base
                    }
                }
                ConflictPolicy::Skip => {
                    if base_exists || claimed.contains(&base) {
                        skipped.insert(file.payload_id);
                        continue;
                    }
                    claimed.insert(base.clone());
                    base
                }
            };
            claimed.insert(target.clone());
            let handle = tokio::fs::File::create(&target)
                .await
                .with_context(|| format!("creating {}", target.display()))?;
            sinks.insert(
                file.payload_id,
                ReceivedFile {
                    path: target,
                    file: BufWriter::with_capacity(WRITE_BUFFER_BYTES, handle),
                    name: file.name.clone(),
                    size: file.size,
                    received: 0,
                    done: false,
                },
            );
        }
        Ok(())
    }
    .await;

    if let Err(err) = prepared {
        // A failure half-way through must not leave the earlier empty files
        // behind: the sender is about to be told the transfer was declined.
        cleanup_sinks(&mut sinks).await;
        return Err(err);
    }
    Ok((sinks, skipped))
}

/// `name`, then `name (1).ext`, `name (2).ext`, ... Neither an existing file on
/// disk nor another file in the same introduction may be overwritten.
async fn unique_path(
    directory: &Path,
    name: &str,
    claimed: &mut std::collections::HashSet<PathBuf>,
) -> PathBuf {
    let candidate = directory.join(name);
    if !claimed.contains(&candidate) && !tokio::fs::try_exists(&candidate).await.unwrap_or(false) {
        claimed.insert(candidate.clone());
        return candidate;
    }

    let path = Path::new(name);
    let stem = path
        .file_stem()
        .map(|stem| stem.to_string_lossy().to_string())
        .unwrap_or_else(|| "file".to_string());
    let extension = path
        .extension()
        .map(|extension| format!(".{}", extension.to_string_lossy()))
        .unwrap_or_default();
    for index in 1u32.. {
        let candidate = directory.join(format!("{stem} ({index}){extension}"));
        if !claimed.contains(&candidate)
            && !tokio::fs::try_exists(&candidate).await.unwrap_or(false)
        {
            claimed.insert(candidate.clone());
            return candidate;
        }
    }
    unreachable!("u32 name suffixes are finite")
}

async fn cleanup_sinks(sinks: &mut HashMap<i64, ReceivedFile>) {
    let files: Vec<ReceivedFile> = sinks.drain().map(|(_, sink)| sink).collect();
    for sink in files {
        drop(sink.file);
        let _ = tokio::fs::remove_file(&sink.path).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn peer_names_are_reduced_to_a_safe_component() {
        assert_eq!(
            sanitize_file_name("../../etc/passwd").as_deref(),
            Some("passwd")
        );
        assert_eq!(sanitize_file_name(".."), None);
        assert_eq!(sanitize_file_name("a\0b"), None);
        assert_eq!(sanitize_file_name("CON.txt").as_deref(), Some("_CON.txt"));
        assert_eq!(
            sanitize_file_name("report?.pdf").as_deref(),
            Some("report_.pdf")
        );
    }

    #[test]
    fn feed_bytes_rejects_an_unbounded_payload() {
        let mut buffers = HashMap::new();
        let block = vec![0u8; 1024 * 1024];
        let mut offset = 0usize;
        while offset < MAX_BUFFERED_BYTES {
            let body = &block[..(MAX_BUFFERED_BYTES - offset).min(block.len())];
            feed_bytes(&mut buffers, 1, offset as i64, body, false).expect("within the cap");
            offset += body.len();
        }
        assert!(
            feed_bytes(&mut buffers, 1, offset as i64, b"x", false).is_err(),
            "one byte past the cap must be rejected"
        );
    }

    #[test]
    fn feed_bytes_limits_distinct_payloads() {
        let mut buffers = HashMap::new();
        for id in 0..MAX_BUFFERED_PAYLOADS as i64 {
            feed_bytes(&mut buffers, id, 0, b"x", false).expect("small payload");
        }
        assert!(
            feed_bytes(&mut buffers, MAX_BUFFERED_PAYLOADS as i64, 0, b"x", false).is_err(),
            "an extra payload id must be rejected"
        );
    }
}
