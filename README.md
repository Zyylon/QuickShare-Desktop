<div align="center">

<img src="crates/quickshare-desktop/assets/quickshare.svg" alt="Quick Share Logo" width="88" height="88" />

# QuickShare-Desktop

Cross-platform **Quick Share** (Nearby Sharing) & **AirDrop** (`_airdrop._tcp`) desktop client built in **Rust**, targeting **Ubuntu (Linux)** and **Windows**, modeled after Google's Quick Share for Windows.

![Rust](https://img.shields.io/badge/Rust-2024-orange?logo=rust)
![License](https://img.shields.io/badge/License-Apache--2.0-blue)
![Platform](https://img.shields.io/badge/Platform-Ubuntu%20%7C%20Windows-1a73e8)
![Tests](https://img.shields.io/badge/Tests-15%2F15%20Passing-brightgreen)

</div>

---

## ✨ Features

- 🔐 **Nearby Connections / Quick Share Protocol (`quickshare-core`):**
  - mDNS discovery & advertising (`_FC9F5ED42C8A._tcp.local.`) with binary `EndpointInfo` (`TXT n`).
  - **UKEY2** (`P-256` `GenericPublicKey`, `HKDF-SHA256`) + **`D2DConnectionContextV1`** (`AES-256-CBC` + `HMAC-SHA256` `SecureMessage`).
  - `PairedKeyEncryption` / `PairedKeyResult`, 2-frame `PayloadTransferFrame` (`DATA` + `LAST_CHUNK`), `KeepAliveFrame` ACKs, `PAYLOAD_CANCELED` cleanup, and graceful TCP teardown.
  - Supports **Files** (with `FileMetadata.Type` + `parent_folder` preservation), **Text / URLs** (`TextMetadata` send & receive), and **Wi-Fi Credentials** (`WifiCredentialsMetadata`).
- 🍎 **iOS / Mosey AirDrop Compatibility (`_airdrop._tcp`):**
  - Apple `bplist00` binary plist encode/decode, `070707` CPIO ODC archive encode/decode, `POST /Discover`, `/Ask` (`Files` & `Items`), `/Upload` (`chunked` + `gzip`).
  - Pure-Rust HTTPS/TLS (`rustls` + `tokio-rustls` + `rustls-rustcrypto`) with self-signed ECDSA P-256 identity (`airdrop_cert.pem` / `airdrop_key.pem`).
  - Android Motion Photo (`GCamera:MotionPhoto`) JPEG + MP4 splitting.
- 📡 **No-Wi-Fi & Cross-Network Transports:**
  - **Bluetooth LE & Classic:** BlueZ `0xFEF3` + `0xFE2C` GATT + Apple `0x004C` BLE wakeup, BlueZ RFCOMM `Profile1` (`a82efa21-ae5c-3dde-9bbc-f16da7b16c5a`), and BlueZ BLE L2CAP CoC (`BTPROTO_L2CAP`).
  - **Ethernet-to-Wi-Fi SoftAP Hotspot:** One-click `DIRECT-QS-<ID>` SoftAP hotspot via NetworkManager (`nmcli`) on Ubuntu and `netsh` on Windows, plus `WifiLanSocket` bandwidth upgrade.
- 🖥️ **Desktop UI & OS Integration (`quickshare-desktop`):**
  - **Ubuntu:** `StatusNotifierItem` system tray, Material 3 GTK4/Libadwaita desktop app (Drag & Drop, Received Files History with image thumbnails & category filters, Settings, live `config.json` reload, Minimize-to-tray & Close), Nautilus right-click script, and `.desktop` launcher (`org.quickshare.dashboard`).
  - **Windows:** System tray (`tray-icon`), Explorer right-click integration (`Send with Quick Share`), native prompts, and Hotspot tray toggle.
  - **Google Account:** OAuth 2.0 PKCE sign-in (`Everyone`, `Everyone for 10 minutes`, `Contacts only`, `Hidden`).

---

## 🧪 Testing & Hardware Matrix

### ✅ Verified on Linux (Ubuntu)
- **Host Specs:**
  - **OS:** Ubuntu 26.04.1 LTS
  - **Kernel:** `7.0.0-48-generic` (`x86_64`)
  - **CPU:** Intel(R) Core(TM) i5-8500B CPU @ 3.00GHz
  - **Network / Radios:** Ethernet (`enp4s0`), Wi-Fi (`wlp3s0`, `AP` / `P2P-GO` / `P2P-client` / `P2P-device`), Bluetooth (BlueZ `hci0`)
- **Verified Transfers & Checks:**
  - **Pixel 10 Pro XL → Ubuntu (Receive):** Verified lossless image transfer (SHA-256 matched byte-for-byte).
  - **Ubuntu → Pixel 10 Pro XL (Send):** Verified PDF document transfer via the integrated GTK4/Libadwaita Send view.
  - **Automated Tests:** `cargo test --workspace` — **15/15** unit & loopback integration tests passing (`UKEY2`, `EndpointInfo`, `SecureMessage`, file transfer loopback, text transfer loopback, AirDrop `bplist00`/`cpio`/MotionPhoto/TLS loopback).
  - **UI & Build Checks:** `python3 -m py_compile` on `quickshare_ui.py` passed; `cargo build -p quickshare-desktop` compiled with **0 warnings**.

### ⏳ Not Tested (Hardware / Runtime)
- **Windows (Runtime):** `cargo check --workspace --target x86_64-pc-windows-gnu` compiles with **0 errors and 0 warnings**, but runtime execution on Windows 10/11 is **Not Tested**.
- **iPhone / macOS AirDrop (Real Device):** Tested via loopback; real Apple device transfers over AirDrop are **Not Tested**.
- **Google Account Contacts Sync (Live OAuth):** Unit-tested PKCE & visibility rules; live Google OAuth sign-in is **Not Tested**.

---

## 🚀 Build & Usage

```bash
# Run unit & integration tests
cargo test --workspace

# Build desktop binary
cargo build --release -p quickshare-desktop

# Start background daemon & system tray
./target/release/quickshare-desktop daemon

# Send files or text from CLI
./target/release/quickshare-desktop send /path/to/file.png
./target/release/quickshare-desktop send --text "https://example.com" --to <device>

# Check system dependencies & radio readiness
./target/release/quickshare-desktop doctor
```

---

## 🧱 Architecture

- `crates/quickshare-core` — Protocol, cryptography (`UKEY2`, `D2D`), mDNS discovery, AirDrop (`_airdrop._tcp` + `bplist00` + `cpio` + TLS), config, and OAuth.
- `crates/quickshare-desktop` — CLI, background daemon, Ubuntu tray/BLE/RFCOMM/Wi-Fi/GTK4 UI (`ui/quickshare_ui.py`), and Windows tray/shell/Wi-Fi modules.
- `APK_PROTOCOL_AUDIT.md` — Protocol & feature tracking audit derived from Android Quick Share / Mosey artifacts.

---

## 📄 License

Licensed under the [Apache License, Version 2.0](LICENSE).
