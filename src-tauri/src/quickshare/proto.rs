//! Hand-written protobuf schemas for the two wire protocols Quick Share stacks.
//!
//! Writing the `prost::Message` impls by hand keeps the build free of a
//! `protoc` dependency while still matching the field numbers Google ships in
//! `offline_wire_formats.proto` (Nearby Connections) and
//! `sharing/proto/wire_format.proto` (Quick Share). Only the fields this
//! receiver actually reads or writes are declared; unknown fields are skipped
//! by `prost` exactly like a generated message would.
#![allow(dead_code)]
// The enum names are copied verbatim from Google's `.proto` files, so the
// `UnknownFrameType`-style members keep the schema searchable.
#![allow(clippy::enum_variant_names)]

use prost::Message;

// ---------------------------------------------------------------------------
// UKEY2 / SecureMessage (securegcm + securemessage)
// ---------------------------------------------------------------------------

#[derive(Clone, PartialEq, Message)]
pub struct Ukey2Message {
    #[prost(enumeration = "UkeyType", optional, tag = "1")]
    pub message_type: Option<i32>,
    #[prost(bytes, optional, tag = "2")]
    pub message_data: Option<Vec<u8>>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, prost::Enumeration)]
#[repr(i32)]
pub enum UkeyType {
    Unknown = 0,
    Alert = 1,
    ClientInit = 2,
    ServerInit = 3,
    ClientFinish = 4,
}
#[derive(Clone, PartialEq, Message)]
pub struct ClientInit {
    #[prost(int32, optional, tag = "1")]
    pub version: Option<i32>,
    #[prost(bytes, optional, tag = "2")]
    pub random: Option<Vec<u8>>,
    #[prost(message, repeated, tag = "3")]
    pub commitments: Vec<CipherCommitment>,
    #[prost(string, optional, tag = "4")]
    pub next_protocol: Option<String>,
}
#[derive(Clone, PartialEq, Message)]
pub struct CipherCommitment {
    #[prost(enumeration = "HandshakeCipher", optional, tag = "1")]
    pub cipher: Option<i32>,
    #[prost(bytes, optional, tag = "2")]
    pub commitment: Option<Vec<u8>>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, prost::Enumeration)]
#[repr(i32)]
pub enum HandshakeCipher {
    Reserved = 0,
    P256Sha512 = 100,
}
#[derive(Clone, PartialEq, Message)]
pub struct ServerInit {
    #[prost(int32, optional, tag = "1")]
    pub version: Option<i32>,
    #[prost(bytes, optional, tag = "2")]
    pub random: Option<Vec<u8>>,
    #[prost(enumeration = "HandshakeCipher", optional, tag = "3")]
    pub cipher: Option<i32>,
    #[prost(bytes, optional, tag = "4")]
    pub public_key: Option<Vec<u8>>,
}
#[derive(Clone, PartialEq, Message)]
pub struct ClientFinish {
    #[prost(bytes, optional, tag = "1")]
    pub public_key: Option<Vec<u8>>,
}
#[derive(Clone, PartialEq, Message)]
pub struct GenericPublicKey {
    #[prost(enumeration = "PublicKeyType", optional, tag = "1")]
    pub key_type: Option<i32>,
    #[prost(message, optional, tag = "2")]
    pub ec: Option<EcP256PublicKey>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, prost::Enumeration)]
#[repr(i32)]
pub enum PublicKeyType {
    EcP256 = 1,
}
#[derive(Clone, PartialEq, Message)]
pub struct EcP256PublicKey {
    #[prost(bytes, optional, tag = "1")]
    pub x: Option<Vec<u8>>,
    #[prost(bytes, optional, tag = "2")]
    pub y: Option<Vec<u8>>,
}
#[derive(Clone, PartialEq, Message)]
pub struct SecureMessage {
    #[prost(bytes, required, tag = "1")]
    pub header_and_body: Vec<u8>,
    #[prost(bytes, required, tag = "2")]
    pub signature: Vec<u8>,
}
#[derive(Clone, PartialEq, Message)]
pub struct HeaderAndBody {
    #[prost(message, required, tag = "1")]
    pub header: Header,
    #[prost(bytes, required, tag = "2")]
    pub body: Vec<u8>,
}
#[derive(Clone, PartialEq, Message)]
pub struct Header {
    #[prost(enumeration = "SigScheme", required, tag = "1")]
    pub signature_scheme: i32,
    #[prost(enumeration = "EncScheme", required, tag = "2")]
    pub encryption_scheme: i32,
    #[prost(bytes, optional, tag = "5")]
    pub iv: Option<Vec<u8>>,
    #[prost(bytes, optional, tag = "6")]
    pub public_metadata: Option<Vec<u8>>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, prost::Enumeration)]
#[repr(i32)]
pub enum SigScheme {
    HmacSha256 = 1,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, prost::Enumeration)]
#[repr(i32)]
pub enum EncScheme {
    Aes256Cbc = 2,
}
#[derive(Clone, PartialEq, Message)]
pub struct DeviceToDeviceMessage {
    #[prost(bytes, optional, tag = "1")]
    pub message: Option<Vec<u8>>,
    #[prost(int32, optional, tag = "2")]
    pub sequence_number: Option<i32>,
}
#[derive(Clone, PartialEq, Message)]
pub struct GcmMetadata {
    #[prost(enumeration = "GcmType", optional, tag = "1")]
    pub r#type: Option<i32>,
    #[prost(int32, optional, tag = "2")]
    pub version: Option<i32>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, prost::Enumeration)]
#[repr(i32)]
pub enum GcmType {
    Unknown = 0,
    DeviceToDeviceMessage = 13,
}

// ---------------------------------------------------------------------------
// location.nearby.connections (the transport layer)
// ---------------------------------------------------------------------------

pub mod nc {
    //! `offline_wire_formats.proto`.

    #[derive(Clone, PartialEq, prost::Message)]
    pub struct OfflineFrame {
        #[prost(enumeration = "Version", optional, tag = "1")]
        pub version: Option<i32>,
        #[prost(message, optional, tag = "2")]
        pub v1: Option<V1Frame>,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq, prost::Enumeration)]
    #[repr(i32)]
    pub enum Version {
        UnknownVersion = 0,
        V1 = 1,
    }

    #[derive(Clone, PartialEq, prost::Message)]
    pub struct V1Frame {
        #[prost(enumeration = "FrameType", optional, tag = "1")]
        pub r#type: Option<i32>,
        #[prost(message, optional, tag = "2")]
        pub connection_request: Option<ConnectionRequestFrame>,
        #[prost(message, optional, tag = "3")]
        pub connection_response: Option<ConnectionResponseFrame>,
        #[prost(message, optional, tag = "4")]
        pub payload_transfer: Option<PayloadTransferFrame>,
        #[prost(message, optional, tag = "5")]
        pub bandwidth_upgrade_negotiation: Option<BandwidthUpgradeNegotiationFrame>,
        #[prost(message, optional, tag = "6")]
        pub keep_alive: Option<KeepAliveFrame>,
        #[prost(message, optional, tag = "7")]
        pub disconnection: Option<DisconnectionFrame>,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq, prost::Enumeration)]
    #[repr(i32)]
    pub enum FrameType {
        UnknownFrameType = 0,
        ConnectionRequest = 1,
        ConnectionResponse = 2,
        PayloadTransfer = 3,
        BandwidthUpgradeNegotiation = 4,
        KeepAlive = 5,
        Disconnection = 6,
    }

    #[derive(Clone, PartialEq, prost::Message)]
    pub struct BandwidthUpgradeNegotiationFrame {
        #[prost(int32, optional, tag = "1")]
        pub event_type: Option<i32>,
    }

    #[derive(Clone, PartialEq, prost::Message)]
    pub struct ConnectionRequestFrame {
        #[prost(string, optional, tag = "1")]
        pub endpoint_id: Option<String>,
        #[prost(string, optional, tag = "2")]
        pub endpoint_name: Option<String>,
        #[prost(bytes, optional, tag = "3")]
        pub handshake_data: Option<Vec<u8>>,
        #[prost(int32, optional, tag = "4")]
        pub nonce: Option<i32>,
        #[prost(int32, repeated, packed = "true", tag = "5")]
        pub mediums: Vec<i32>,
        #[prost(bytes, optional, tag = "6")]
        pub endpoint_info: Option<Vec<u8>>,
        #[prost(int32, optional, tag = "8")]
        pub keep_alive_interval_millis: Option<i32>,
        #[prost(int32, optional, tag = "9")]
        pub keep_alive_timeout_millis: Option<i32>,
        #[prost(int32, optional, tag = "10")]
        pub device_type: Option<i32>,
    }

    #[derive(Clone, PartialEq, prost::Message)]
    pub struct ConnectionResponseFrame {
        #[prost(int32, optional, tag = "1")]
        pub status: Option<i32>,
        #[prost(bytes, optional, tag = "2")]
        pub handshake_data: Option<Vec<u8>>,
        #[prost(enumeration = "ResponseStatus", optional, tag = "3")]
        pub response: Option<i32>,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq, prost::Enumeration)]
    #[repr(i32)]
    pub enum ResponseStatus {
        UnknownResponseStatus = 0,
        Accept = 1,
        Reject = 2,
    }

    #[derive(Clone, PartialEq, prost::Message)]
    pub struct PayloadTransferFrame {
        #[prost(enumeration = "PacketType", optional, tag = "1")]
        pub packet_type: Option<i32>,
        #[prost(message, optional, tag = "2")]
        pub payload_header: Option<PayloadHeader>,
        #[prost(message, optional, tag = "3")]
        pub payload_chunk: Option<PayloadChunk>,
        #[prost(message, optional, tag = "4")]
        pub control_message: Option<ControlMessage>,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq, prost::Enumeration)]
    #[repr(i32)]
    pub enum PacketType {
        UnknownPacketType = 0,
        Data = 1,
        Control = 2,
        PayloadAck = 3,
    }

    #[derive(Clone, PartialEq, prost::Message)]
    pub struct PayloadHeader {
        #[prost(int64, optional, tag = "1")]
        pub id: Option<i64>,
        #[prost(enumeration = "PayloadType", optional, tag = "2")]
        pub r#type: Option<i32>,
        #[prost(int64, optional, tag = "3")]
        pub total_size: Option<i64>,
        #[prost(bool, optional, tag = "4")]
        pub is_sensitive: Option<bool>,
        #[prost(string, optional, tag = "5")]
        pub file_name: Option<String>,
        #[prost(string, optional, tag = "6")]
        pub parent_folder: Option<String>,
        #[prost(int64, optional, tag = "7")]
        pub last_modified_timestamp_millis: Option<i64>,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq, prost::Enumeration)]
    #[repr(i32)]
    pub enum PayloadType {
        UnknownPayloadType = 0,
        Bytes = 1,
        File = 2,
        Stream = 3,
    }

    #[derive(Clone, PartialEq, prost::Message)]
    pub struct PayloadChunk {
        #[prost(int32, optional, tag = "1")]
        pub flags: Option<i32>,
        #[prost(int64, optional, tag = "2")]
        pub offset: Option<i64>,
        #[prost(bytes, optional, tag = "3")]
        pub body: Option<Vec<u8>>,
        #[prost(int32, optional, tag = "4")]
        pub index: Option<i32>,
    }

    /// Bit 0 of [`PayloadChunk::flags`].
    pub const LAST_CHUNK: i32 = 1;

    #[derive(Clone, PartialEq, prost::Message)]
    pub struct ControlMessage {
        #[prost(enumeration = "ControlEvent", optional, tag = "1")]
        pub event: Option<i32>,
        #[prost(int64, optional, tag = "2")]
        pub offset: Option<i64>,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq, prost::Enumeration)]
    #[repr(i32)]
    pub enum ControlEvent {
        UnknownEventType = 0,
        PayloadError = 1,
        PayloadCanceled = 2,
        PayloadReceivedAck = 3,
    }

    #[derive(Clone, PartialEq, prost::Message)]
    pub struct KeepAliveFrame {
        #[prost(bool, optional, tag = "1")]
        pub ack: Option<bool>,
        #[prost(uint32, optional, tag = "2")]
        pub seq_num: Option<u32>,
    }

    #[derive(Clone, PartialEq, prost::Message)]
    pub struct DisconnectionFrame {
        #[prost(bool, optional, tag = "1")]
        pub request_safe_to_disconnect: Option<bool>,
        #[prost(bool, optional, tag = "2")]
        pub ack_safe_to_disconnect: Option<bool>,
    }
}

// ---------------------------------------------------------------------------
// sharing.nearby (the Quick Share application layer)
// ---------------------------------------------------------------------------

pub mod share {
    //! `sharing/proto/wire_format.proto`.

    #[derive(Clone, PartialEq, prost::Message)]
    pub struct Frame {
        #[prost(enumeration = "Version", optional, tag = "1")]
        pub version: Option<i32>,
        #[prost(message, optional, tag = "2")]
        pub v1: Option<V1Frame>,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq, prost::Enumeration)]
    #[repr(i32)]
    pub enum Version {
        UnknownVersion = 0,
        V1 = 1,
    }

    #[derive(Clone, PartialEq, prost::Message)]
    pub struct V1Frame {
        #[prost(enumeration = "FrameType", optional, tag = "1")]
        pub r#type: Option<i32>,
        #[prost(message, optional, tag = "2")]
        pub introduction: Option<IntroductionFrame>,
        #[prost(message, optional, tag = "3")]
        pub connection_response: Option<ConnectionResponseFrame>,
        #[prost(message, optional, tag = "4")]
        pub paired_key_encryption: Option<PairedKeyEncryptionFrame>,
        #[prost(message, optional, tag = "5")]
        pub paired_key_result: Option<PairedKeyResultFrame>,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq, prost::Enumeration)]
    #[repr(i32)]
    pub enum FrameType {
        UnknownFrameType = 0,
        Introduction = 1,
        Response = 2,
        PairedKeyEncryption = 3,
        PairedKeyResult = 4,
        CertificateInfo = 5,
        Cancel = 6,
    }

    #[derive(Clone, PartialEq, prost::Message)]
    pub struct FileMetadata {
        #[prost(string, optional, tag = "1")]
        pub name: Option<String>,
        #[prost(enumeration = "FileType", optional, tag = "2")]
        pub r#type: Option<i32>,
        #[prost(int64, optional, tag = "3")]
        pub payload_id: Option<i64>,
        #[prost(int64, optional, tag = "4")]
        pub size: Option<i64>,
        #[prost(string, optional, tag = "5")]
        pub mime_type: Option<String>,
        #[prost(int64, optional, tag = "6")]
        pub id: Option<i64>,
        #[prost(string, optional, tag = "7")]
        pub parent_folder: Option<String>,
        #[prost(int64, optional, tag = "8")]
        pub attachment_hash: Option<i64>,
        #[prost(bool, optional, tag = "9")]
        pub is_sensitive_content: Option<bool>,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq, prost::Enumeration)]
    #[repr(i32)]
    pub enum FileType {
        Unknown = 0,
        Image = 1,
        Video = 2,
        AndroidApp = 3,
        Audio = 4,
        Document = 5,
        ContactCard = 6,
    }

    /// A plain-text snippet carried inside an introduction instead of a file.
    #[derive(Clone, PartialEq, prost::Message)]
    pub struct TextMetadata {
        #[prost(string, optional, tag = "1")]
        pub text: Option<String>,
        #[prost(enumeration = "TextType", optional, tag = "2")]
        pub r#type: Option<i32>,
        #[prost(int64, optional, tag = "3")]
        pub id: Option<i64>,
        #[prost(int64, optional, tag = "4")]
        pub payload_id: Option<i64>,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq, prost::Enumeration)]
    #[repr(i32)]
    pub enum TextType {
        Unknown = 0,
        PlainText = 1,
        Url = 2,
        Address = 3,
        PhoneNumber = 4,
    }

    #[derive(Clone, PartialEq, prost::Message)]
    pub struct IntroductionFrame {
        #[prost(message, repeated, tag = "1")]
        pub file_metadata: Vec<FileMetadata>,
        #[prost(message, repeated, tag = "2")]
        pub text_metadata: Vec<TextMetadata>,
        #[prost(string, optional, tag = "3")]
        pub required_package: Option<String>,
        #[prost(bool, optional, tag = "6")]
        pub start_transfer: Option<bool>,
        #[prost(enumeration = "SharingUseCase", optional, tag = "8")]
        pub use_case: Option<i32>,
        #[prost(string, optional, tag = "10")]
        pub transfer_id: Option<String>,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq, prost::Enumeration)]
    #[repr(i32)]
    pub enum SharingUseCase {
        Unknown = 0,
        NearbyShare = 1,
        RemoteCopy = 2,
        TapToShare = 9,
        FileSync = 10,
    }

    #[derive(Clone, PartialEq, prost::Message)]
    pub struct ConnectionResponseFrame {
        #[prost(enumeration = "ResponseStatus", optional, tag = "1")]
        pub status: Option<i32>,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq, prost::Enumeration)]
    #[repr(i32)]
    pub enum ResponseStatus {
        Unknown = 0,
        Accept = 1,
        Reject = 2,
        NotEnoughSpace = 3,
        UnsupportedAttachmentType = 4,
        TimedOut = 5,
    }

    #[derive(Clone, PartialEq, prost::Message)]
    pub struct PairedKeyEncryptionFrame {
        #[prost(bytes, optional, tag = "1")]
        pub signed_data: Option<Vec<u8>>,
        #[prost(bytes, optional, tag = "2")]
        pub secret_id_hash: Option<Vec<u8>>,
        #[prost(bytes, optional, tag = "3")]
        pub optional_signed_data: Option<Vec<u8>>,
        #[prost(bytes, optional, tag = "4")]
        pub qr_code_handshake_data: Option<Vec<u8>>,
        #[prost(bool, optional, tag = "5")]
        pub supports_provisioning: Option<bool>,
    }

    #[derive(Clone, PartialEq, prost::Message)]
    pub struct PairedKeyResultFrame {
        #[prost(enumeration = "PairedKeyStatus", optional, tag = "1")]
        pub status: Option<i32>,
        #[prost(int32, optional, tag = "2")]
        pub os_type: Option<i32>,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq, prost::Enumeration)]
    #[repr(i32)]
    pub enum PairedKeyStatus {
        Unknown = 0,
        Success = 1,
        Fail = 2,
        Unable = 3,
        ShouldProvision = 4,
    }
}
