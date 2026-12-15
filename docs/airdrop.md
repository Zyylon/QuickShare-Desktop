# AirDrop Compatibility

`quickshare-core` includes a pure-Rust implementation of the Apple AirDrop HTTP/TLS protocol (`_airdrop._tcp`) for interoperability with iOS and macOS devices.

## Discovery & TLS Identity

- **mDNS Service:** `_airdrop._tcp.local.`
- **Pure-Rust HTTPS/TLS:** Powered by `rustls`, `tokio-rustls`, and `rustls-rustcrypto` with an automatically generated self-signed ECDSA P-256 identity (`airdrop_cert.pem` / `airdrop_key.pem`).

## Wire Formats & Endpoints

- **Binary Plist (`bplist00`):** Custom encoder and decoder for AirDrop request/response payloads.
- **CPIO ODC (`070707`):** Streaming archive encoder and decoder for multi-file transfers.
- **HTTP Endpoints:**
  - `POST /Discover` — Capability and identity negotiation.
  - `POST /Ask` — Transfer offer negotiation (`Files` and `Items`).
  - `POST /Upload` — Chunked + `gzip`-compressed CPIO payload upload.

## Media Handling

- **Motion Photos:** Splits Android `GCamera:MotionPhoto` containers into standalone JPEG + MP4 components when required.

## Source

- **Implementation:** [airdrop.rs](../crates/quickshare-core/src/airdrop.rs)
