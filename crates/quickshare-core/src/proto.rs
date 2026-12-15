use prost::Message;

/// Top-level Nearby Connections wire frame (`location.nearby.connections.OfflineFrame`).
#[derive(Clone, PartialEq, Message)]
pub struct OfflineFrame {
    #[prost(int32, optional, tag = "1")]
    pub version: Option<i32>,
    #[prost(message, optional, tag = "2")]
    pub v1: Option<V1Frame>,
}

#[derive(Clone, PartialEq, Message)]
pub struct V1Frame {
    #[prost(int32, optional, tag = "1")]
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
}

#[derive(Clone, PartialEq, Message)]
pub struct KeepAliveFrame {
    #[prost(bool, optional, tag = "1")]
    pub ack: Option<bool>,
    #[prost(int32, optional, tag = "2")]
    pub seq_num: Option<i32>,
}

pub mod frame_type {
    pub const UNKNOWN_FRAME_TYPE: i32 = 0;
    pub const CONNECTION_REQUEST: i32 = 1;
    pub const CONNECTION_RESPONSE: i32 = 2;
    pub const PAYLOAD_TRANSFER: i32 = 3;
    pub const BANDWIDTH_UPGRADE_NEGOTIATION: i32 = 4;
    pub const KEEP_ALIVE: i32 = 5;
    pub const DISCONNECTION: i32 = 6;
}

#[derive(Clone, PartialEq, Message)]
pub struct ConnectionRequestFrame {
    #[prost(string, optional, tag = "1")]
    pub endpoint_id: Option<String>,
    #[prost(bytes = "vec", optional, tag = "2")]
    pub endpoint_name: Option<Vec<u8>>,
    #[prost(bytes = "vec", optional, tag = "3")]
    pub handshake_data: Option<Vec<u8>>,
    #[prost(int32, optional, tag = "4")]
    pub nonce: Option<i32>,
    #[prost(int32, repeated, tag = "5")]
    pub mediums: Vec<i32>,
    #[prost(bytes = "vec", optional, tag = "6")]
    pub endpoint_info: Option<Vec<u8>>,
}

#[derive(Clone, PartialEq, Message)]
pub struct ConnectionResponseFrame {
    #[prost(int32, optional, tag = "1")]
    pub status: Option<i32>,
    #[prost(bytes = "vec", optional, tag = "2")]
    pub handshake_data: Option<Vec<u8>>,
    #[prost(int32, optional, tag = "3")]
    pub response: Option<i32>,
}

#[derive(Clone, PartialEq, Message)]
pub struct PayloadTransferFrame {
    #[prost(int32, optional, tag = "1")]
    pub packet_type: Option<i32>,
    #[prost(message, optional, tag = "2")]
    pub payload_header: Option<PayloadHeader>,
    #[prost(message, optional, tag = "3")]
    pub payload_chunk: Option<PayloadChunk>,
    #[prost(message, optional, tag = "4")]
    pub control_message: Option<ControlMessage>,
}

pub mod packet_type {
    pub const DATA: i32 = 1;
    pub const CONTROL: i32 = 2;
}

#[derive(Clone, PartialEq, Message)]
pub struct PayloadHeader {
    #[prost(int64, optional, tag = "1")]
    pub id: Option<i64>,
    #[prost(int32, optional, tag = "2")]
    pub r#type: Option<i32>,
    #[prost(int64, optional, tag = "3")]
    pub total_size: Option<i64>,
    #[prost(bool, optional, tag = "4")]
    pub is_sensitive: Option<bool>,
    #[prost(string, optional, tag = "5")]
    pub file_name: Option<String>,
    #[prost(string, optional, tag = "6")]
    pub parent_folder: Option<String>,
}

pub mod payload_type {
    pub const BYTES: i32 = 1;
    pub const FILE: i32 = 2;
    pub const STREAM: i32 = 3;
}

#[derive(Clone, PartialEq, Message)]
pub struct PayloadChunk {
    #[prost(int32, optional, tag = "1")]
    pub flags: Option<i32>,
    #[prost(int64, optional, tag = "2")]
    pub offset: Option<i64>,
    #[prost(bytes = "vec", optional, tag = "3")]
    pub body: Option<Vec<u8>>,
}

pub mod chunk_flags {
    pub const LAST_CHUNK: i32 = 1;
}

#[derive(Clone, PartialEq, Message)]
pub struct ControlMessage {
    #[prost(int32, optional, tag = "1")]
    pub event: Option<i32>,
    #[prost(int64, optional, tag = "2")]
    pub offset: Option<i64>,
}

#[derive(Clone, PartialEq, Message)]
pub struct BandwidthUpgradeNegotiationFrame {
    #[prost(int32, optional, tag = "1")]
    pub event_type: Option<i32>,
    #[prost(message, optional, tag = "2")]
    pub upgrade_path_info: Option<UpgradePathInfo>,
    #[prost(message, optional, tag = "3")]
    pub client_introduction: Option<ClientIntroduction>,
}

pub mod upgrade_event_type {
    pub const UNKNOWN_EVENT_TYPE: i32 = 0;
    pub const UPGRADE_PATH_AVAILABLE: i32 = 1;
    pub const LAST_WRITE_TO_PRIOR_CHANNEL: i32 = 2;
    pub const SAFE_TO_CLOSE_PRIOR_CHANNEL: i32 = 3;
    pub const CLIENT_INTRODUCTION: i32 = 4;
    pub const UPGRADE_FAILURE: i32 = 5;
}

pub mod medium {
    pub const UNKNOWN_MEDIUM: i32 = 0;
    pub const BLUETOOTH: i32 = 2;
    pub const WIFI_HOTSPOT: i32 = 4;
    pub const WIFI_LAN: i32 = 5;
    pub const BLE: i32 = 7;
    pub const WIFI_DIRECT: i32 = 8;
}

#[derive(Clone, PartialEq, Message)]
pub struct UpgradePathInfo {
    #[prost(int32, optional, tag = "1")]
    pub medium: Option<i32>,
    #[prost(message, optional, tag = "2")]
    pub wifi_hotspot_credentials: Option<WifiHotspotCredentials>,
    #[prost(message, optional, tag = "3")]
    pub wifi_lan_socket: Option<WifiLanSocket>,
    #[prost(message, optional, tag = "6")]
    pub wifi_direct_credentials: Option<WifiDirectCredentials>,
    #[prost(bool, optional, tag = "7")]
    pub supports_disconnection_acknowledgement: Option<bool>,
    #[prost(bool, optional, tag = "8")]
    pub supports_client_introduction_ack: Option<bool>,
}

#[derive(Clone, PartialEq, Message)]
pub struct WifiHotspotCredentials {
    #[prost(string, optional, tag = "1")]
    pub ssid: Option<String>,
    #[prost(string, optional, tag = "2")]
    pub password: Option<String>,
    #[prost(int32, optional, tag = "3")]
    pub port: Option<i32>,
    #[prost(string, optional, tag = "4")]
    pub gateway: Option<String>,
    #[prost(int32, optional, tag = "5")]
    pub frequency: Option<i32>,
}

#[derive(Clone, PartialEq, Message)]
pub struct WifiLanSocket {
    #[prost(bytes = "vec", optional, tag = "1")]
    pub ip_address: Option<Vec<u8>>,
    #[prost(int32, optional, tag = "2")]
    pub wifi_port: Option<i32>,
}

#[derive(Clone, PartialEq, Message)]
pub struct WifiDirectCredentials {
    #[prost(string, optional, tag = "1")]
    pub ssid: Option<String>,
    #[prost(string, optional, tag = "2")]
    pub password: Option<String>,
    #[prost(int32, optional, tag = "3")]
    pub port: Option<i32>,
    #[prost(int32, optional, tag = "4")]
    pub frequency: Option<i32>,
    #[prost(string, optional, tag = "5")]
    pub gateway: Option<String>,
}

#[derive(Clone, PartialEq, Message)]
pub struct ClientIntroduction {
    #[prost(string, optional, tag = "1")]
    pub endpoint_id: Option<String>,
    #[prost(bool, optional, tag = "2")]
    pub supports_disconnection_acknowledgement: Option<bool>,
}

/// Quick Share application-layer frame (`sharing.nearby.Frame`).
#[derive(Clone, PartialEq, Message)]
pub struct SharingFrame {
    #[prost(int32, optional, tag = "1")]
    pub version: Option<i32>,
    #[prost(message, optional, tag = "2")]
    pub v1: Option<SharingV1Frame>,
}

#[derive(Clone, PartialEq, Message)]
pub struct SharingV1Frame {
    #[prost(int32, optional, tag = "1")]
    pub r#type: Option<i32>,
    #[prost(message, optional, tag = "2")]
    pub introduction: Option<IntroductionFrame>,
    #[prost(message, optional, tag = "3")]
    pub connection_response: Option<SharingConnectionResponseFrame>,
    #[prost(message, optional, tag = "4")]
    pub paired_key_encryption: Option<PairedKeyEncryptionFrame>,
    #[prost(message, optional, tag = "5")]
    pub paired_key_result: Option<PairedKeyResultFrame>,
}

pub mod sharing_frame_type {
    pub const INTRODUCTION: i32 = 1;
    pub const RESPONSE: i32 = 2;
    pub const PAIRED_KEY_ENCRYPTION: i32 = 3;
    pub const PAIRED_KEY_RESULT: i32 = 4;
    pub const CANCEL: i32 = 6;
}

#[derive(Clone, PartialEq, Message)]
pub struct IntroductionFrame {
    #[prost(message, repeated, tag = "1")]
    pub file_metadata: Vec<FileMetadata>,
    #[prost(message, repeated, tag = "2")]
    pub text_metadata: Vec<TextMetadata>,
    #[prost(bool, optional, tag = "3")]
    pub start_transfer: Option<bool>,
    #[prost(message, repeated, tag = "4")]
    pub wifi_credentials_metadata: Vec<WifiCredentialsMetadata>,
}

#[derive(Clone, PartialEq, Message)]
pub struct WifiCredentialsMetadata {
    #[prost(string, optional, tag = "1")]
    pub ssid: Option<String>,
    #[prost(int32, optional, tag = "2")]
    pub security_type: Option<i32>,
    #[prost(int64, optional, tag = "3")]
    pub payload_id: Option<i64>,
}

#[derive(Clone, PartialEq, Message)]
pub struct FileMetadata {
    #[prost(string, optional, tag = "1")]
    pub name: Option<String>,
    #[prost(int32, optional, tag = "2")]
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
}

#[derive(Clone, PartialEq, Message)]
pub struct TextMetadata {
    #[prost(string, optional, tag = "1")]
    pub text_title: Option<String>,
    #[prost(int32, optional, tag = "2")]
    pub r#type: Option<i32>,
    #[prost(int64, optional, tag = "3")]
    pub payload_id: Option<i64>,
    #[prost(int64, optional, tag = "4")]
    pub size: Option<i64>,
}

#[derive(Clone, PartialEq, Message)]
pub struct SharingConnectionResponseFrame {
    #[prost(int32, optional, tag = "1")]
    pub status: Option<i32>,
}

pub mod sharing_response_status {
    pub const ACCEPT: i32 = 1;
    pub const REJECT: i32 = 2;
    pub const NOT_ENOUGH_SPACE: i32 = 3;
    pub const UNSUPPORTED_ATTACHMENT_TYPE: i32 = 4;
    pub const TIMED_OUT: i32 = 5;
}

#[derive(Clone, PartialEq, Message)]
pub struct PairedKeyEncryptionFrame {
    #[prost(bytes = "vec", optional, tag = "1")]
    pub signed_data: Option<Vec<u8>>,
    #[prost(bytes = "vec", optional, tag = "2")]
    pub secret_id_hash: Option<Vec<u8>>,
    #[prost(bytes = "vec", optional, tag = "3")]
    pub optional_signed_data: Option<Vec<u8>>,
}

#[derive(Clone, PartialEq, Message)]
pub struct PairedKeyResultFrame {
    #[prost(int32, optional, tag = "1")]
    pub status: Option<i32>,
}

/// UKEY2 handshake envelope (`securegcm.Ukey2Message`).
#[derive(Clone, PartialEq, Message)]
pub struct Ukey2Message {
    #[prost(int32, optional, tag = "1")]
    pub message_type: Option<i32>,
    #[prost(bytes = "vec", optional, tag = "2")]
    pub message_data: Option<Vec<u8>>,
}

pub mod ukey2_type {
    pub const ALERT: i32 = 1;
    pub const CLIENT_INIT: i32 = 2;
    pub const SERVER_INIT: i32 = 3;
    pub const CLIENT_FINISH: i32 = 4;
}

#[derive(Clone, PartialEq, Message)]
pub struct Ukey2ClientInit {
    #[prost(int32, optional, tag = "1")]
    pub version: Option<i32>,
    #[prost(bytes = "vec", optional, tag = "2")]
    pub random: Option<Vec<u8>>,
    #[prost(message, repeated, tag = "3")]
    pub cipher_commitments: Vec<CipherCommitment>,
    #[prost(string, optional, tag = "4")]
    pub next_protocol: Option<String>,
}

#[derive(Clone, PartialEq, Message)]
pub struct CipherCommitment {
    #[prost(int32, optional, tag = "1")]
    pub handshake_cipher: Option<i32>,
    #[prost(bytes = "vec", optional, tag = "2")]
    pub commitment: Option<Vec<u8>>,
}

#[derive(Clone, PartialEq, Message)]
pub struct Ukey2ServerInit {
    #[prost(int32, optional, tag = "1")]
    pub version: Option<i32>,
    #[prost(bytes = "vec", optional, tag = "2")]
    pub random: Option<Vec<u8>>,
    #[prost(int32, optional, tag = "3")]
    pub handshake_cipher: Option<i32>,
    #[prost(bytes = "vec", optional, tag = "4")]
    pub public_key: Option<Vec<u8>>,
}

#[derive(Clone, PartialEq, Message)]
pub struct Ukey2ClientFinished {
    #[prost(bytes = "vec", optional, tag = "1")]
    pub public_key: Option<Vec<u8>>,
}

/// `securemessage.GenericPublicKey` used inside UKEY2 `public_key` fields.
#[derive(Clone, PartialEq, Message)]
pub struct GenericPublicKey {
    #[prost(int32, optional, tag = "1")]
    pub r#type: Option<i32>,
    #[prost(message, optional, tag = "2")]
    pub ec_p256_public_key: Option<EcP256PublicKey>,
}

#[derive(Clone, PartialEq, Message)]
pub struct EcP256PublicKey {
    #[prost(bytes = "vec", optional, tag = "1")]
    pub x: Option<Vec<u8>>,
    #[prost(bytes = "vec", optional, tag = "2")]
    pub y: Option<Vec<u8>>,
}

/// Encrypted SecureMessage envelope (`securemessage.SecureMessage`).
#[derive(Clone, PartialEq, Message)]
pub struct SecureMessage {
    #[prost(bytes = "vec", optional, tag = "1")]
    pub header_and_body: Option<Vec<u8>>,
    #[prost(bytes = "vec", optional, tag = "2")]
    pub signature: Option<Vec<u8>>,
}

#[derive(Clone, PartialEq, Message)]
pub struct HeaderAndBody {
    #[prost(message, optional, tag = "1")]
    pub header: Option<SecureMessageHeader>,
    #[prost(bytes = "vec", optional, tag = "2")]
    pub body: Option<Vec<u8>>,
}

#[derive(Clone, PartialEq, Message)]
pub struct SecureMessageHeader {
    #[prost(int32, optional, tag = "1")]
    pub signature_scheme: Option<i32>,
    #[prost(int32, optional, tag = "2")]
    pub encryption_scheme: Option<i32>,
    #[prost(bytes = "vec", optional, tag = "3")]
    pub verification_key_id: Option<Vec<u8>>,
    #[prost(bytes = "vec", optional, tag = "4")]
    pub decryption_key_id: Option<Vec<u8>>,
    #[prost(bytes = "vec", optional, tag = "5")]
    pub iv: Option<Vec<u8>>,
    #[prost(bytes = "vec", optional, tag = "6")]
    pub public_metadata: Option<Vec<u8>>,
    #[prost(uint32, optional, tag = "7")]
    pub associated_data_length: Option<u32>,
}

/// `securegcm.DeviceToDeviceMessage` inside `HeaderAndBody.body` for `D2DConnectionContextV1`.
#[derive(Clone, PartialEq, Message)]
pub struct DeviceToDeviceMessage {
    #[prost(bytes = "vec", optional, tag = "1")]
    pub message: Option<Vec<u8>>,
    #[prost(int32, optional, tag = "2")]
    pub sequence_number: Option<i32>,
}

/// `securegcm.GcmMetadata` placed in `SecureMessageHeader.public_metadata`.
#[derive(Clone, PartialEq, Message)]
pub struct GcmMetadata {
    #[prost(int32, optional, tag = "1")]
    pub r#type: Option<i32>,
    #[prost(int32, optional, tag = "2")]
    pub version: Option<i32>,
}
