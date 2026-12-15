# Quick Share Protocol Specification

`quickshare-core` implements Google's Nearby Connections / Quick Share wire protocol in pure Rust.

## Discovery & Advertising

- **Service Type:** `_FC9F5ED42C8A._tcp.local.`
- **TXT Record (`n`):** Binary `EndpointInfo` containing the 4-byte endpoint ID, visibility/type flags, and UTF-8 device name.
- **Implementation:** [discovery.rs](../crates/quickshare-core/src/discovery.rs)

## Cryptographic Handshake

1. **UKEY2 Key Exchange:** Ephemeral `P-256` (`GenericPublicKey`) ECDH exchange with `HKDF-SHA256` session key derivation and 4-digit verification PIN generation.
2. **Encrypted Framing:** `D2DConnectionContextV1` wrapping payloads in `SecureMessage` (`AES-256-CBC` + `HMAC-SHA256`).
3. **Peer Authentication:** `PairedKeyEncryption` and `PairedKeyResult` frames exchanged prior to file metadata offers.
- **Implementation:** [protocol.rs](../crates/quickshare-core/src/protocol.rs)

## Transfer Framing & Payloads

- **Protobuf Wire Types:** [proto.rs](../crates/quickshare-core/src/proto.rs)
- **Chunked Transfer:** 2-frame `PayloadTransferFrame` sequence (`DATA` chunks followed by `LAST_CHUNK`), `KeepAliveFrame` ACKs, `PAYLOAD_CANCELED` cleanup, and graceful TCP teardown.
- **Supported Payloads:**
  - **Files & Folders:** Preserves `FileMetadata.Type` (image, video, audio, document, app, unknown) and `parent_folder` hierarchy.
  - **Text & URLs:** Bidirectional `TextMetadata` send and receive.
  - **Wi-Fi Credentials:** `WifiCredentialsMetadata` support.
- **Implementation:** [transfer.rs](../crates/quickshare-core/src/transfer.rs), [transport.rs](../crates/quickshare-core/src/transport.rs)
