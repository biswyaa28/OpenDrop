//! Outbound Quick Share: UKEY2 initiator over an mDNS-discovered TCP socket.
//!
//! The receiver module is the server half of the same stack. This module sends
//! the plaintext Nearby Connections handshake, runs UKEY2 as the client, then
//! speaks the encrypted Quick Share application frames: paired-key negotiation,
//! the introduction, and the file payloads. Android shows a four-digit UKEY2
//! PIN while it waits for the user to accept, so the sender emits that PIN to
//! the frontend as soon as the keys exist.

use std::{
    collections::HashMap,
    path::PathBuf,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail};
use prost::Message;
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite},
    sync::mpsc,
};

use crate::models::TransferProgressEvent;

use super::{
    mdns::endpoint_info,
    proto::{self, nc, share},
    receiver::{
        offline_frame, read_frame, read_secure_offline, send_offline_frame, send_sharing_frame,
        sharing_frame, write_frame,
    },
    ukey2::{ClientHandshake, SessionKeys},
};

/// Android's `PayloadChunk` bodies stay well below the mDNS/UDP MTU once split;
/// 64 KiB is the same chunk size NearDrop and Quick Share use.
/// Payload size per Quick Share data frame. 256 KiB fits comfortably inside
/// both ends' frame limits while cutting protobuf/crypto/write overhead by 4x
/// compared with the old 64 KiB chunks.
pub const CHUNK_SIZE: usize = 256 * 1024;

/// A receiver that never sends `LAST_CHUNK` must not grow the reassembly map
/// without bound. A Quick Share application frame is small; this headroom is
/// generous while still finite.
const MAX_SHARE_BUFFER_BYTES: usize = 32 * 1024 * 1024;
const MAX_SHARE_BUFFER_PAYLOADS: usize = 64;

const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(30);
const SETUP_TIMEOUT: Duration = Duration::from_secs(45);
/// The Android user has to see the PIN and tap Accept. Giving them three
/// minutes matches the Quick Share sheet's own patience and still guarantees
/// that a dead connection cannot pin the sender forever.
const DECISION_TIMEOUT: Duration = Duration::from_secs(180);
const PROGRESS_INTERVAL: Duration = Duration::from_millis(120);

/// Nearby Connections medium id for Wi-Fi LAN.
const WIFI_LAN: i32 = 5;

/// One file offered in the introduction.
#[derive(Debug, Clone)]
pub struct OutboundFile {
    pub path: PathBuf,
    pub name: String,
    pub size: u64,
    pub mime_type: String,
    /// Matches `FileMetadata.payload_id` and the later `PayloadHeader.id`.
    pub payload_id: i64,
}

/// Everything one outbound session needs.
#[derive(Debug, Clone)]
pub struct SendRequest {
    pub transfer_id: String,
    pub device_name: String,
    /// This endpoint's own mDNS/connection identity.
    pub endpoint_id: String,
    pub files: Vec<OutboundFile>,
    pub text: Option<String>,
}

/// Events the transport layer hands to the Tauri bridge.
pub enum SenderEvent {
    Pin(String),
    Progress(TransferProgressEvent),
}

/// How a session ended. A deliberate rejection is still `Ok`, so the caller can
/// tell "Android declined" apart from a transport failure when writing history.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendOutcome {
    Completed,
    Declined,
    Failed,
}

/// Drive one outbound Quick Share session to completion.
///
/// The caller owns the TCP connection; this function owns everything above it.
/// Terminal progress (`completed`, `declined`, `failed`) is emitted here so a
/// rejection from Android is not re-reported as a transport failure.
pub async fn send<S>(
    stream: S,
    request: SendRequest,
    events: mpsc::UnboundedSender<SenderEvent>,
) -> Result<SendOutcome>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let (mut reader, mut writer) = tokio::io::split(stream);
    let result = run_session(&mut reader, &mut writer, &request, &events).await;
    if let Err(err) = &result {
        let label = request_label(&request);
        let total = request.files.iter().map(|file| file.size).sum();
        emit_progress(
            &events,
            progress_event(
                &request.transfer_id,
                &label,
                0,
                total,
                0,
                "failed",
                Some(format!("{err:#}")),
            ),
        );
    }
    result
}

async fn run_session<R, W>(
    reader: &mut R,
    writer: &mut W,
    request: &SendRequest,
    events: &mpsc::UnboundedSender<SenderEvent>,
) -> Result<SendOutcome>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    // --- plaintext connection request + UKEY2 --------------------------------
    write_frame(writer, &connection_request(request).encode_to_vec())
        .await
        .context("sending the Nearby Connections request")?;

    let client = ClientHandshake::start()?;
    write_frame(writer, client.init())
        .await
        .context("sending UKEY2 ClientInit")?;
    let server_init = read_frame_timed(reader, HANDSHAKE_TIMEOUT)
        .await
        .context("reading UKEY2 ServerInit")?;
    write_frame(writer, client.finish())
        .await
        .context("sending UKEY2 ClientFinish")?;
    let keys = client
        .derive(&server_init)
        .context("completing the UKEY2 handshake")?;

    // Android derives the same four digits from the authentication string.
    // Emitting before the introduction gives the user time to compare screens
    // while the receiver is still preparing the offer sheet.
    let _ = events.send(SenderEvent::Pin(keys.pin.clone()));

    // --- plaintext Nearby Connections responses -----------------------------
    // The receiver writes its response as soon as the keys exist. Sending ours
    // immediately keeps a peer that waits for the client from deadlocking.
    write_frame(writer, &nc_connection_response().encode_to_vec())
        .await
        .context("sending the Nearby Connections response")?;

    let mut queued = None;
    for _ in 0..4 {
        let raw = read_frame_timed(reader, SETUP_TIMEOUT)
            .await
            .context("reading the Nearby Connections response")?;
        if let Ok(frame) = nc::OfflineFrame::decode(raw.as_slice())
            && frame.v1.and_then(|v1| v1.connection_response).is_some()
        {
            break;
        }
        if proto::SecureMessage::decode(raw.as_slice()).is_ok() {
            queued = Some(raw);
            break;
        }
    }

    // --- encrypted paired-key negotiation -----------------------------------
    let mut send_sequence = 0i32;
    let mut recv_sequence = 0i32;

    send_sharing_frame(
        writer,
        &keys,
        &mut send_sequence,
        &sharing_paired_key_encryption(),
    )
    .await
    .context("sending the Quick Share paired-key encryption")?;

    let mut saw_encryption = false;
    let mut saw_result = false;
    while !(saw_encryption && saw_result) {
        let frame = read_share_frame(reader, &keys, &mut recv_sequence, queued.take()).await?;
        if frame.paired_key_encryption.is_some() {
            saw_encryption = true;
        }
        if frame.paired_key_result.is_some() {
            saw_result = true;
        }
    }

    // This desktop has no provisioning/certificate material, so it cannot
    // participate in Android's paired-device verification. UNABLE tells the
    // phone to fall back to the manual PIN confirmation.
    send_sharing_frame(
        writer,
        &keys,
        &mut send_sequence,
        &sharing_paired_key_result_unable(),
    )
    .await
    .context("sending the Quick Share paired-key result")?;

    // --- introduction -------------------------------------------------------
    let total_size = request.files.iter().map(|file| file.size).sum::<u64>();
    let label = request_label(request);
    let introduction = sharing_introduction(request);
    send_sharing_frame(writer, &keys, &mut send_sequence, &introduction)
        .await
        .context("sending the Quick Share introduction")?;

    emit_progress(
        events,
        progress_event(
            &request.transfer_id,
            &label,
            0,
            total_size,
            0,
            "offering",
            None,
        ),
    );

    // --- wait for ACCEPT ----------------------------------------------------
    let deadline = tokio::time::sleep(DECISION_TIMEOUT);
    tokio::pin!(deadline);

    loop {
        let frame = tokio::select! {
            frame = read_share_frame(reader, &keys, &mut recv_sequence, None) => frame?,
            _ = &mut deadline => {
                emit_progress(
                    events,
                    progress_event(
                        &request.transfer_id,
                        &label,
                        0,
                        total_size,
                        0,
                        "declined",
                        Some("the receiver did not answer in time".into()),
                    ),
                );
                let _ = send_disconnection(writer, &keys, &mut send_sequence).await;
                return Ok(SendOutcome::Declined);
            }
        };

        if frame.r#type == Some(share::FrameType::Cancel as i32) {
            emit_progress(
                events,
                progress_event(
                    &request.transfer_id,
                    &label,
                    0,
                    total_size,
                    0,
                    "declined",
                    Some("the receiver cancelled the transfer".into()),
                ),
            );
            let _ = send_disconnection(writer, &keys, &mut send_sequence).await;
            return Ok(SendOutcome::Declined);
        }

        let Some(response) = frame.connection_response else {
            continue;
        };
        match response.status.map(share::ResponseStatus::try_from) {
            Some(Ok(share::ResponseStatus::Accept)) => break,
            Some(Ok(share::ResponseStatus::Reject)) => {
                emit_progress(
                    events,
                    progress_event(
                        &request.transfer_id,
                        &label,
                        0,
                        total_size,
                        0,
                        "declined",
                        Some("the receiver declined the transfer".into()),
                    ),
                );
                let _ = send_disconnection(writer, &keys, &mut send_sequence).await;
                return Ok(SendOutcome::Declined);
            }
            Some(Ok(share::ResponseStatus::NotEnoughSpace)) => {
                emit_progress(
                    events,
                    progress_event(
                        &request.transfer_id,
                        &label,
                        0,
                        total_size,
                        0,
                        "failed",
                        Some("the receiver does not have enough free space".into()),
                    ),
                );
                let _ = send_disconnection(writer, &keys, &mut send_sequence).await;
                return Ok(SendOutcome::Failed);
            }
            Some(Ok(share::ResponseStatus::TimedOut)) => {
                emit_progress(
                    events,
                    progress_event(
                        &request.transfer_id,
                        &label,
                        0,
                        total_size,
                        0,
                        "declined",
                        Some("the receiver timed out".into()),
                    ),
                );
                let _ = send_disconnection(writer, &keys, &mut send_sequence).await;
                return Ok(SendOutcome::Declined);
            }
            Some(Ok(other)) => {
                emit_progress(
                    events,
                    progress_event(
                        &request.transfer_id,
                        &label,
                        0,
                        total_size,
                        0,
                        "declined",
                        Some(format!("the receiver rejected the transfer ({other:?})")),
                    ),
                );
                let _ = send_disconnection(writer, &keys, &mut send_sequence).await;
                return Ok(SendOutcome::Declined);
            }
            _ => continue,
        }
    }

    // --- file payloads ------------------------------------------------------
    emit_progress(
        events,
        progress_event(
            &request.transfer_id,
            &label,
            0,
            total_size,
            0,
            "transferring",
            None,
        ),
    );

    let started = Instant::now();
    let mut transferred = 0u64;
    let mut last_emit = Instant::now() - PROGRESS_INTERVAL;

    for file in &request.files {
        let mut handle = tokio::fs::File::open(&file.path)
            .await
            .with_context(|| format!("opening {}", file.path.display()))?;
        let header = nc::PayloadHeader {
            id: Some(file.payload_id),
            r#type: Some(nc::PayloadType::File as i32),
            total_size: Some(file.size as i64),
            file_name: Some(file.name.clone()),
            ..Default::default()
        };

        let mut offset = 0i64;
        let mut buffer = vec![0u8; CHUNK_SIZE];
        loop {
            let read = handle
                .read(&mut buffer)
                .await
                .with_context(|| format!("reading {}", file.path.display()))?;
            if read == 0 {
                break;
            }

            let data = nc::PayloadTransferFrame {
                packet_type: Some(nc::PacketType::Data as i32),
                payload_header: Some(header.clone()),
                payload_chunk: Some(nc::PayloadChunk {
                    flags: Some(0),
                    offset: Some(offset),
                    body: Some(buffer[..read].to_vec()),
                    index: None,
                }),
                control_message: None,
            };
            send_offline_frame(
                writer,
                &keys,
                &mut send_sequence,
                &offline_frame(nc_frame(data)),
            )
            .await
            .context("sending a file chunk")?;

            offset += read as i64;
            transferred += read as u64;

            if last_emit.elapsed() >= PROGRESS_INTERVAL {
                emit_progress(
                    events,
                    progress_event(
                        &request.transfer_id,
                        &file.name,
                        transferred,
                        total_size,
                        speed(started, transferred),
                        "transferring",
                        None,
                    ),
                );
                last_emit = Instant::now();
            }
        }

        if offset as u64 != file.size {
            bail!(
                "{} changed while it was being sent ({} of {} bytes)",
                file.name,
                offset,
                file.size
            );
        }

        // Android terminates every payload with a body-less LAST_CHUNK.
        let last = nc::PayloadTransferFrame {
            packet_type: Some(nc::PacketType::Data as i32),
            payload_header: Some(header),
            payload_chunk: Some(nc::PayloadChunk {
                flags: Some(nc::LAST_CHUNK),
                offset: Some(offset),
                body: None,
                index: None,
            }),
            control_message: None,
        };
        send_offline_frame(
            writer,
            &keys,
            &mut send_sequence,
            &offline_frame(nc_frame(last)),
        )
        .await
        .context("sending the final file chunk")?;

        emit_progress(
            events,
            progress_event(
                &request.transfer_id,
                &file.name,
                transferred,
                total_size,
                speed(started, transferred),
                "transferring",
                None,
            ),
        );
        last_emit = Instant::now();
    }

    emit_progress(
        events,
        progress_event(
            &request.transfer_id,
            &label,
            total_size,
            total_size,
            speed(started, transferred),
            "completed",
            None,
        ),
    );

    // The receiver often closes as soon as the last payload lands, so a failed
    // goodbye write is expected and must not turn a completed transfer red.
    let _ = send_disconnection(writer, &keys, &mut send_sequence).await;
    Ok(SendOutcome::Completed)
}

// ---------------------------------------------------------------------------
// Nearby Connections / Quick Share frames
// ---------------------------------------------------------------------------

fn connection_request(request: &SendRequest) -> nc::OfflineFrame {
    offline_frame(nc::V1Frame {
        r#type: Some(nc::FrameType::ConnectionRequest as i32),
        connection_request: Some(nc::ConnectionRequestFrame {
            endpoint_id: Some(request.endpoint_id.clone()),
            endpoint_name: Some(request.device_name.clone()),
            handshake_data: None,
            nonce: Some(rand::random::<i32>()),
            mediums: vec![WIFI_LAN],
            endpoint_info: Some(endpoint_info(&request.device_name)),
            keep_alive_interval_millis: Some(10_000),
            keep_alive_timeout_millis: Some(30_000),
            // Nearby Connections device type: 2 is a laptop/desktop.
            device_type: Some(2),
        }),
        ..Default::default()
    })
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

fn nc_frame(data: nc::PayloadTransferFrame) -> nc::V1Frame {
    nc::V1Frame {
        r#type: Some(nc::FrameType::PayloadTransfer as i32),
        payload_transfer: Some(data),
        ..Default::default()
    }
}

fn sharing_paired_key_encryption() -> share::Frame {
    let mut signed = [0u8; 72];
    let mut secret = [0u8; 6];
    rand::Rng::fill_bytes(&mut rand::rng(), &mut signed);
    rand::Rng::fill_bytes(&mut rand::rng(), &mut secret);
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

fn sharing_introduction(request: &SendRequest) -> share::Frame {
    let file_metadata = request
        .files
        .iter()
        .enumerate()
        .map(|(index, file)| share::FileMetadata {
            name: Some(file.name.clone()),
            r#type: Some(file_type_for(&file.mime_type) as i32),
            payload_id: Some(file.payload_id),
            size: Some(file.size as i64),
            mime_type: Some(file.mime_type.clone()),
            id: Some(index as i64 + 1),
            is_sensitive_content: Some(false),
            ..Default::default()
        })
        .collect();

    let text_metadata = request
        .text
        .as_ref()
        .map(|text| {
            vec![share::TextMetadata {
                text: Some(text.clone()),
                r#type: Some(share::TextType::PlainText as i32),
                id: Some(1),
                payload_id: Some(rand::random::<u32>() as i64),
            }]
        })
        .unwrap_or_default();

    sharing_frame(share::V1Frame {
        r#type: Some(share::FrameType::Introduction as i32),
        introduction: Some(share::IntroductionFrame {
            file_metadata,
            text_metadata,
            use_case: Some(share::SharingUseCase::NearbyShare as i32),
            ..Default::default()
        }),
        ..Default::default()
    })
}

/// Read one complete `sharing.nearby.Frame` from its `BYTES` payload.
///
/// Bandwidth-upgrade negotiation is ignored: Android can offer a Wi-Fi Direct
/// upgrade that this TCP-only sender does not take, and dropping the offer
/// keeps the current socket usable.
async fn read_share_frame<R>(
    reader: &mut R,
    keys: &SessionKeys,
    sequence: &mut i32,
    queued: Option<Vec<u8>>,
) -> Result<share::V1Frame>
where
    R: AsyncRead + Unpin,
{
    let mut buffers = HashMap::<i64, Vec<u8>>::new();
    let mut queued = queued;

    loop {
        let frame = read_secure_offline(reader, keys, sequence, queued.take()).await?;
        let v1 = frame.v1.unwrap_or_default();

        if v1.keep_alive.is_some() {
            continue;
        }
        if v1.disconnection.is_some() {
            bail!("the receiver disconnected");
        }
        if v1.bandwidth_upgrade_negotiation.is_some() {
            continue;
        }
        let Some(transfer) = v1.payload_transfer else {
            continue;
        };
        if transfer.packet_type == Some(nc::PacketType::Control as i32) {
            if let Some(control) = transfer.control_message
                && matches!(
                    control.event,
                    Some(event)
                        if event == nc::ControlEvent::PayloadCanceled as i32
                            || event == nc::ControlEvent::PayloadError as i32
                )
            {
                bail!("the receiver cancelled the payload");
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
        let id = header.id.unwrap_or(0);
        if let Some(body) = chunk.body {
            if !buffers.contains_key(&id) && buffers.len() >= MAX_SHARE_BUFFER_PAYLOADS {
                bail!("receiver buffered too many payloads");
            }
            let buffered: usize = buffers
                .values()
                .fold(0usize, |total, buffer| total.saturating_add(buffer.len()));
            if buffered.saturating_add(body.len()) > MAX_SHARE_BUFFER_BYTES {
                bail!("receiver payload exceeds {MAX_SHARE_BUFFER_BYTES} bytes");
            }
            buffers.entry(id).or_default().extend_from_slice(&body);
        }
        if chunk.flags.unwrap_or(0) & nc::LAST_CHUNK != 0 {
            let payload = buffers.remove(&id).unwrap_or_default();
            let frame =
                share::Frame::decode(payload.as_slice()).context("decoding a Quick Share frame")?;
            return Ok(frame.v1.unwrap_or_default());
        }
    }
}

async fn send_disconnection<W>(writer: &mut W, keys: &SessionKeys, sequence: &mut i32) -> Result<()>
where
    W: AsyncWrite + Unpin,
{
    let frame = offline_frame(nc::V1Frame {
        r#type: Some(nc::FrameType::Disconnection as i32),
        disconnection: Some(nc::DisconnectionFrame {
            request_safe_to_disconnect: Some(true),
            ack_safe_to_disconnect: None,
        }),
        ..Default::default()
    });
    send_offline_frame(writer, keys, sequence, &frame).await
}

async fn read_frame_timed<R>(reader: &mut R, wait: Duration) -> Result<Vec<u8>>
where
    R: AsyncRead + Unpin,
{
    tokio::time::timeout(wait, read_frame(reader))
        .await
        .with_context(|| format!("no frame arrived within {wait:?}"))?
}

fn request_label(request: &SendRequest) -> String {
    match request.files.as_slice() {
        [only] if request.text.is_none() => only.name.clone(),
        [] if request.text.is_some() => "Text".into(),
        [] => "Transfer".into(),
        many => format!("{} files", many.len()),
    }
}

fn file_type_for(mime: &str) -> share::FileType {
    let mime = mime.to_ascii_lowercase();
    if mime.starts_with("image/") {
        share::FileType::Image
    } else if mime.starts_with("video/") {
        share::FileType::Video
    } else if mime.starts_with("audio/") {
        share::FileType::Audio
    } else {
        share::FileType::Document
    }
}

/// Best-effort MIME type from the extension; Android only uses it to pick an
/// icon and an open-with intent.
pub fn mime_for_name(name: &str) -> String {
    let extension = name
        .rsplit_once('.')
        .map(|(_, extension)| extension.to_ascii_lowercase())
        .unwrap_or_default();
    let mime = match extension.as_str() {
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "heic" => "image/heic",
        "mp4" => "video/mp4",
        "mov" => "video/quicktime",
        "mkv" => "video/x-matroska",
        "mp3" => "audio/mpeg",
        "m4a" => "audio/mp4",
        "wav" => "audio/wav",
        "pdf" => "application/pdf",
        "txt" | "md" => "text/plain",
        "zip" => "application/zip",
        "apk" => "application/vnd.android.package-archive",
        _ => "application/octet-stream",
    };
    mime.to_string()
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
        direction: "send".to_string(),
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

fn emit_progress(events: &mpsc::UnboundedSender<SenderEvent>, event: TransferProgressEvent) {
    let _ = events.send(SenderEvent::Progress(event));
}

fn speed(started: Instant, bytes: u64) -> u64 {
    let elapsed = started.elapsed().as_secs_f64().max(0.001);
    (bytes as f64 / elapsed) as u64
}
