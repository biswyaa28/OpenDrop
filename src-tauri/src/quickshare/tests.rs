//! End-to-end loopback test for the Quick Share receiver.
//!
//! The "Android" side below speaks the same bytes a phone would: plaintext
//! connection request, UKEY2, plaintext connection responses, paired-key dance,
//! introduction, accept, then file payload chunks. The receiver is the real
//! `serve` entry point with a temporary download directory and an auto-accept
//! responder, so a regression cannot pass by mocking out the protocol.

use std::net::SocketAddr;

use prost::Message;
use tokio::{
    net::{TcpListener, TcpStream},
    sync::mpsc,
};

use super::{
    proto::{nc, share},
    receiver::{self, ReceiverConfig, ReceiverEvent},
    sender::{self, OutboundFile, SendRequest, SenderEvent},
    ukey2::ClientHandshake,
};

use crate::models::{ConflictPolicy, OfferDecision};

fn accept_offer() -> OfferDecision {
    OfferDecision {
        accepted: true,
        conflict_policy: ConflictPolicy::Keep,
    }
}

const FILE_NAME: &str = "note.txt";

#[tokio::test]
async fn receiver_accepts_a_loopback_quick_share_transfer() {
    let directory =
        std::env::temp_dir().join(format!("opendrop-quickshare-test-{}", uuid::Uuid::new_v4()));
    tokio::fs::create_dir_all(&directory).await.unwrap();

    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let address = listener.local_addr().unwrap();

    let server_directory = directory.clone();
    let server = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let (events, mut inbox) = mpsc::unbounded_channel();
        let responder = tokio::spawn(async move {
            while let Some(event) = inbox.recv().await {
                let ReceiverEvent::Offer { offer, decision } = event else {
                    continue;
                };
                assert_eq!(offer.files.len(), 1);
                assert_eq!(offer.files[0].name, FILE_NAME);
                assert_eq!(offer.pin.len(), 4);
                assert!(offer.pin.chars().all(|digit| digit.is_ascii_digit()));
                let _ = decision.send(accept_offer());
            }
        });

        let result = receiver::serve(
            stream,
            ReceiverConfig {
                downloads_dir: server_directory,
            },
            events,
        )
        .await;
        let _ = responder.await;
        result
    });

    // Big enough to exercise more than one TCP segment on the wire.
    let payload = b"OpenDrop Quick Share loopback\n".repeat(4096);
    drive_sender(address, &payload).await;

    server
        .await
        .unwrap()
        .expect("receiver should finish cleanly");
    let saved = tokio::fs::read(directory.join(FILE_NAME))
        .await
        .expect("received file should exist");
    assert_eq!(saved, payload, "received bytes must match byte-for-byte");

    tokio::fs::remove_dir_all(&directory).await.ok();
}

#[tokio::test]
async fn sender_and_receiver_complete_a_loopback_transfer() {
    let directory = std::env::temp_dir().join(format!(
        "opendrop-quickshare-loopback-{}",
        uuid::Uuid::new_v4()
    ));
    let send_file = directory.join("out").join("payload.bin");
    let downloads = directory.join("in");
    tokio::fs::create_dir_all(send_file.parent().unwrap())
        .await
        .unwrap();
    tokio::fs::create_dir_all(&downloads).await.unwrap();

    // More than one 64 KiB chunk, so the offset accounting and LAST_CHUNK
    // terminator are both exercised.
    let payload: Vec<u8> = (0..200 * 1024).map(|index| (index % 251) as u8).collect();
    tokio::fs::write(&send_file, &payload).await.unwrap();

    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let address = listener.local_addr().unwrap();
    let (offer_tx, mut offer_rx) = mpsc::unbounded_channel::<String>();
    let server_downloads = downloads.clone();

    let server = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let (events, mut inbox) = mpsc::unbounded_channel();
        let responder = tokio::spawn(async move {
            while let Some(event) = inbox.recv().await {
                let ReceiverEvent::Offer { offer, decision } = event else {
                    continue;
                };
                assert_eq!(offer.files.len(), 1);
                assert_eq!(offer.files[0].name, "payload.bin");
                assert_eq!(offer.pin.len(), 4);
                let _ = offer_tx.send(offer.pin.clone());
                let _ = decision.send(accept_offer());
            }
        });

        let result = receiver::serve(
            stream,
            ReceiverConfig {
                downloads_dir: server_downloads,
            },
            events,
        )
        .await;
        let _ = responder.await;
        result
    });

    let stream = TcpStream::connect(address).await.unwrap();
    let (events, mut inbox) = mpsc::unbounded_channel();
    let request = SendRequest {
        transfer_id: "loopback-send".to_string(),
        device_name: "Loopback Sender".to_string(),
        endpoint_id: "abcd".to_string(),
        files: vec![OutboundFile {
            path: send_file,
            name: "payload.bin".to_string(),
            size: payload.len() as u64,
            mime_type: "application/octet-stream".to_string(),
            payload_id: 1,
        }],
        text: None,
    };
    let sender = tokio::spawn(async move { sender::send(stream, request, events).await });

    let mut sender_pin = None;
    let mut completed = false;
    while let Some(event) = inbox.recv().await {
        match event {
            SenderEvent::Pin(pin) => sender_pin = Some(pin),
            SenderEvent::Progress(progress) => {
                if progress.status == "completed" {
                    completed = true;
                }
            }
        }
    }
    sender.await.unwrap().expect("sender should finish cleanly");

    let receiver_pin = offer_rx
        .recv()
        .await
        .expect("receiver should publish a PIN");
    assert_eq!(
        sender_pin.as_deref(),
        Some(receiver_pin.as_str()),
        "both sides must derive the same UKEY2 digits"
    );
    assert!(completed, "sender should report a completed transfer");

    server
        .await
        .unwrap()
        .expect("receiver should finish cleanly");
    let saved = tokio::fs::read(downloads.join("payload.bin"))
        .await
        .expect("received file should exist");
    assert_eq!(saved, payload, "received bytes must match byte-for-byte");

    tokio::fs::remove_dir_all(&directory).await.ok();
}

async fn drive_sender(address: SocketAddr, payload: &[u8]) {
    let mut stream = TcpStream::connect(address).await.unwrap();

    // 1. Plaintext Nearby Connections connection request.
    let request = nc::OfflineFrame {
        version: Some(nc::Version::V1 as i32),
        v1: Some(nc::V1Frame {
            r#type: Some(nc::FrameType::ConnectionRequest as i32),
            connection_request: Some(nc::ConnectionRequestFrame {
                endpoint_id: Some("abcd".to_string()),
                endpoint_name: Some("Loopback Phone".to_string()),
                endpoint_info: Some(endpoint_info("Loopback Phone")),
                nonce: Some(7),
                ..Default::default()
            }),
            ..Default::default()
        }),
    };
    receiver::write_frame(&mut stream, &request.encode_to_vec())
        .await
        .unwrap();

    // 2. UKEY2 client half.
    let client = ClientHandshake::start().unwrap();
    receiver::write_frame(&mut stream, client.init())
        .await
        .unwrap();
    let server_init = receiver::read_frame(&mut stream).await.unwrap();
    receiver::write_frame(&mut stream, client.finish())
        .await
        .unwrap();
    let keys = client.derive(&server_init).unwrap();

    // 3. Plaintext connection responses, one from each side.
    let raw = receiver::read_frame(&mut stream).await.unwrap();
    let response = nc::OfflineFrame::decode(raw.as_slice()).unwrap();
    assert!(response.v1.unwrap().connection_response.is_some());

    let response = nc::OfflineFrame {
        version: Some(nc::Version::V1 as i32),
        v1: Some(nc::V1Frame {
            r#type: Some(nc::FrameType::ConnectionResponse as i32),
            connection_response: Some(nc::ConnectionResponseFrame {
                response: Some(nc::ResponseStatus::Accept as i32),
                ..Default::default()
            }),
            ..Default::default()
        }),
    };
    receiver::write_frame(&mut stream, &response.encode_to_vec())
        .await
        .unwrap();

    let mut send_sequence = 0i32;
    let mut recv_sequence = 0i32;

    // 4a. A bandwidth upgrade offer is negotiation chatter: the receiver must
    // ignore it and keep the connection open.
    let upgrade = receiver::offline_frame(nc::V1Frame {
        r#type: Some(nc::FrameType::BandwidthUpgradeNegotiation as i32),
        bandwidth_upgrade_negotiation: Some(nc::BandwidthUpgradeNegotiationFrame {
            event_type: Some(1),
        }),
        ..Default::default()
    });
    receiver::send_offline_frame(&mut stream, &keys, &mut send_sequence, &upgrade)
        .await
        .unwrap();

    // 4b. Paired-key dance: encryption travels as a two-frame BYTES payload
    // whose terminal LAST_CHUNK has neither a body nor an offset.
    let encryption = paired_key_encryption();
    send_bytes_payload(
        &mut stream,
        &keys,
        &mut send_sequence,
        11,
        &encryption.encode_to_vec(),
    )
    .await;

    let mut saw_encryption = false;
    let mut saw_result = false;
    while !(saw_encryption && saw_result) {
        let frame = read_setup_frame(&mut stream, &keys, &mut recv_sequence).await;
        if let Some(encryption) = frame.paired_key_encryption {
            assert_eq!(
                encryption.secret_id_hash.as_deref().map(<[u8]>::len),
                Some(6)
            );
            assert_eq!(encryption.signed_data.as_deref().map(<[u8]>::len), Some(72));
            saw_encryption = true;
        } else if let Some(result) = frame.paired_key_result {
            assert_eq!(result.status, Some(share::PairedKeyStatus::Unable as i32));
            saw_result = true;
        }
    }

    // The sender acknowledges the receiver's encryption once it has both
    // halves, then waits for the receiver's result before introducing files.
    let result = paired_key_result();
    send_bytes_payload(
        &mut stream,
        &keys,
        &mut send_sequence,
        12,
        &result.encode_to_vec(),
    )
    .await;

    // 5. Introduction with one file.
    let introduction = receiver::sharing_frame(share::V1Frame {
        r#type: Some(share::FrameType::Introduction as i32),
        introduction: Some(share::IntroductionFrame {
            file_metadata: vec![share::FileMetadata {
                name: Some(FILE_NAME.to_string()),
                size: Some(payload.len() as i64),
                payload_id: Some(42),
                mime_type: Some("text/plain".to_string()),
                ..Default::default()
            }],
            ..Default::default()
        }),
        ..Default::default()
    });
    receiver::send_sharing_frame(&mut stream, &keys, &mut send_sequence, &introduction)
        .await
        .unwrap();

    // 6. Wait for ACCEPT before sending bytes.
    loop {
        let frame = read_setup_frame(&mut stream, &keys, &mut recv_sequence).await;
        if frame
            .connection_response
            .and_then(|response| response.status)
            == Some(share::ResponseStatus::Accept as i32)
        {
            break;
        }
    }

    // 7. File payload: one data chunk plus the empty LAST_CHUNK Android sends.
    let header = nc::PayloadHeader {
        id: Some(42),
        r#type: Some(nc::PayloadType::File as i32),
        total_size: Some(payload.len() as i64),
        ..Default::default()
    };
    let data = nc::OfflineFrame {
        version: Some(nc::Version::V1 as i32),
        v1: Some(nc::V1Frame {
            r#type: Some(nc::FrameType::PayloadTransfer as i32),
            payload_transfer: Some(nc::PayloadTransferFrame {
                packet_type: Some(nc::PacketType::Data as i32),
                payload_header: Some(header.clone()),
                payload_chunk: Some(nc::PayloadChunk {
                    offset: Some(0),
                    flags: Some(0),
                    body: Some(payload.to_vec()),
                    ..Default::default()
                }),
                ..Default::default()
            }),
            ..Default::default()
        }),
    };
    receiver::send_offline_frame(&mut stream, &keys, &mut send_sequence, &data)
        .await
        .unwrap();

    let last = nc::OfflineFrame {
        version: Some(nc::Version::V1 as i32),
        v1: Some(nc::V1Frame {
            r#type: Some(nc::FrameType::PayloadTransfer as i32),
            payload_transfer: Some(nc::PayloadTransferFrame {
                packet_type: Some(nc::PacketType::Data as i32),
                payload_header: Some(header),
                payload_chunk: Some(nc::PayloadChunk {
                    offset: Some(payload.len() as i64),
                    flags: Some(nc::LAST_CHUNK),
                    body: None,
                    ..Default::default()
                }),
                ..Default::default()
            }),
            ..Default::default()
        }),
    };
    receiver::send_offline_frame(&mut stream, &keys, &mut send_sequence, &last)
        .await
        .unwrap();
}

/// Send an arbitrary chunk of bytes as an encrypted `BYTES` payload split into
/// a data frame and an empty `LAST_CHUNK`. The terminator deliberately omits
/// the offset, matching what a phone puts on the wire.
async fn send_bytes_payload(
    stream: &mut TcpStream,
    keys: &super::ukey2::SessionKeys,
    sequence: &mut i32,
    payload_id: i64,
    payload: &[u8],
) {
    let header = nc::PayloadHeader {
        id: Some(payload_id),
        r#type: Some(nc::PayloadType::Bytes as i32),
        total_size: Some(payload.len() as i64),
        ..Default::default()
    };
    let data = receiver::offline_frame(nc::V1Frame {
        r#type: Some(nc::FrameType::PayloadTransfer as i32),
        payload_transfer: Some(nc::PayloadTransferFrame {
            packet_type: Some(nc::PacketType::Data as i32),
            payload_header: Some(header.clone()),
            payload_chunk: Some(nc::PayloadChunk {
                flags: Some(0),
                offset: Some(0),
                body: Some(payload.to_vec()),
                ..Default::default()
            }),
            ..Default::default()
        }),
        ..Default::default()
    });
    receiver::send_offline_frame(stream, keys, sequence, &data)
        .await
        .unwrap();

    let last = receiver::offline_frame(nc::V1Frame {
        r#type: Some(nc::FrameType::PayloadTransfer as i32),
        payload_transfer: Some(nc::PayloadTransferFrame {
            packet_type: Some(nc::PacketType::Data as i32),
            payload_header: Some(header),
            payload_chunk: Some(nc::PayloadChunk {
                flags: Some(nc::LAST_CHUNK),
                offset: None,
                body: None,
                ..Default::default()
            }),
            ..Default::default()
        }),
        ..Default::default()
    });
    receiver::send_offline_frame(stream, keys, sequence, &last)
        .await
        .unwrap();
}

/// Read one complete `sharing.nearby.Frame` from its `BYTES` payload, consuming
/// both the data chunk and the empty `LAST_CHUNK`. Keep-alives are acknowledged
/// implicitly by draining them, which also keeps the receive sequence aligned.
async fn read_setup_frame(
    stream: &mut TcpStream,
    keys: &super::ukey2::SessionKeys,
    sequence: &mut i32,
) -> share::V1Frame {
    let mut buffer = Vec::new();
    loop {
        let frame = receiver::read_secure_offline(stream, keys, sequence, None)
            .await
            .unwrap();
        let v1 = frame.v1.unwrap_or_default();
        if v1.keep_alive.is_some() {
            continue;
        }
        let transfer = v1
            .payload_transfer
            .expect("setup frames are BYTES payloads");
        let chunk = transfer.payload_chunk.expect("setup payload has a chunk");
        if let Some(body) = chunk.body {
            buffer.extend_from_slice(&body);
        }
        if chunk.flags.unwrap_or(0) & nc::LAST_CHUNK != 0 {
            let frame = share::Frame::decode(buffer.as_slice()).unwrap();
            return frame.v1.unwrap_or_default();
        }
    }
}

fn paired_key_encryption() -> share::Frame {
    receiver::sharing_frame(share::V1Frame {
        r#type: Some(share::FrameType::PairedKeyEncryption as i32),
        paired_key_encryption: Some(share::PairedKeyEncryptionFrame {
            signed_data: Some(vec![0u8; 72]),
            secret_id_hash: Some(vec![0u8; 6]),
            ..Default::default()
        }),
        ..Default::default()
    })
}

fn paired_key_result() -> share::Frame {
    receiver::sharing_frame(share::V1Frame {
        r#type: Some(share::FrameType::PairedKeyResult as i32),
        paired_key_result: Some(share::PairedKeyResultFrame {
            status: Some(share::PairedKeyStatus::Unable as i32),
            os_type: None,
        }),
        ..Default::default()
    })
}

fn endpoint_info(name: &str) -> Vec<u8> {
    let name = name.as_bytes();
    let mut info = Vec::with_capacity(18 + name.len());
    info.push(0x04);
    info.extend_from_slice(&[0u8; 16]);
    info.push(name.len() as u8);
    info.extend_from_slice(name);
    info
}
