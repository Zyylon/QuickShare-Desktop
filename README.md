<div align="center">

<img src="crates/quickshare-desktop/assets/quickshare.svg" alt="Quick Share Logo" width="84" height="84" />

# QuickShare-Desktop

**Cross-platform Quick Share and AirDrop desktop client built in 100% Rust.**

[![Rust](https://img.shields.io/badge/Rust-100%25-orange?logo=rust)](Cargo.toml)
[![License](https://img.shields.io/badge/License-Apache--2.0-blue)](LICENSE)
[![Platform](https://img.shields.io/badge/Platform-Ubuntu%20%7C%20Windows-1a73e8)](docs/testing.md)
[![Tests](https://img.shields.io/badge/Tests-16%2F16%20Passing-brightgreen)](docs/testing.md)

[Protocol](docs/protocol.md) · [AirDrop](docs/airdrop.md) · [Transports](docs/transports.md) · [Desktop UI](docs/desktop-ui.md) · [Testing Matrix](docs/testing.md)

</div>

---

## Overview

**QuickShare-Desktop** brings native Android Quick Share and Apple AirDrop interoperability to **Ubuntu (Linux)** and **Windows** desktops in a single pure-Rust workspace—no Python runtime or external GUI toolkit required.

## Capabilities

| Area | Summary | Details |
| :--- | :--- | :--- |
| **Quick Share Core** | Peer discovery, encrypted key exchange, and chunked file, folder, text, and Wi-Fi credential transfers. | [Protocol Specification](docs/protocol.md) |
| **AirDrop Compatibility** | Pure-Rust HTTPS/TLS server and client supporting Apple binary plists, CPIO archives, and Motion Photos. | [AirDrop Guide](docs/airdrop.md) |
| **Multi-Stage Transports** | Bluetooth LE/Classic discovery and channels alongside Ethernet-to-Wi-Fi SoftAP hotspot sharing. | [Transports & Hotspot](docs/transports.md) |
| **100% Rust Desktop UI** | Native Material 3 dark interface (`eframe`/`egui`), system tray, drag-and-drop, history, and file manager integration. | [Desktop UI & Integration](docs/desktop-ui.md) |
| **Diagnostics & Testing** | Built-in `doctor` readiness check and verified Android-to-Ubuntu / Ubuntu-to-Android transfers. | [Testing & Hardware Matrix](docs/testing.md) |

---

## Quick Start

```bash
# Run unit and loopback integration tests
cargo test --workspace

# Build the release binary
cargo build --release -p quickshare-desktop

# Start the background daemon and system tray
./target/release/quickshare-desktop daemon

# Send files, folders, or text from the CLI
./target/release/quickshare-desktop send /path/to/file.png
./target/release/quickshare-desktop send --text "https://example.com" --to <device>

# Check radio and system dependencies
./target/release/quickshare-desktop doctor
```

---

## Testing Summary

- **Automated Suite:** `16/16` unit & loopback integration tests passing (`cargo test --workspace`).
- **Builds:** Ubuntu Linux (`quickshare-desktop`) and Windows cross-compile (`x86_64-pc-windows-gnu`) build with **0 warnings**.
- **Live Hardware:** Bidirectional transfers verified on Ubuntu with **Pixel 10 Pro XL**; **Samsung Galaxy A56** and **iPhone 14 Pro** are lined up for upcoming device tests.

### Test Devices

| Device | Platform / Protocol | Role / Status |
| :--- | :--- | :--- |
| **Ubuntu 26.04.1 LTS Desktop** | Linux (`x86_64`) · Quick Share & AirDrop | Primary host (`enp4s0`, `wlp3s0`, BlueZ `hci0`) |
| **Google Pixel 10 Pro XL** | Android 17 QPR 2 Public Release (December Update) · Quick Share | Verified (Send & Receive) |
| **Samsung Galaxy A56** | Android · Quick Share | Planned / Pending test |
| **Apple iPhone 14 Pro** | iOS · AirDrop (`_airdrop._tcp`) | Planned / Pending live test (loopback verified) |

### Sent & Received

| Direction | Devices | Result |
| :--- | :--- | :--- |
| **Receive (Phone → Desktop)** | Pixel 10 Pro XL → Ubuntu | Verified — lossless image transfer (SHA-256 matched byte-for-byte) |
| **Send (Desktop → Phone)** | Ubuntu → Pixel 10 Pro XL | Verified — PDF document transfer from the integrated Send flow |
| **Samsung Galaxy A56 ↔ Ubuntu** | Samsung Galaxy A56 ↔ Ubuntu | Not tested yet |
| **iPhone 14 Pro ↔ Ubuntu** | iPhone 14 Pro ↔ Ubuntu | Not tested yet (AirDrop loopback verified) |

Full hardware specs, Windows cross-compile status, and automated test coverage are documented in [docs/testing.md](docs/testing.md).

---

## Architecture & Documentation

- **[crates/quickshare-core](crates/quickshare-core)** — Core protocol, cryptography, mDNS discovery, AirDrop, configuration, and OAuth.
- **[crates/quickshare-desktop](crates/quickshare-desktop)** — CLI, background daemon, 100% Rust `eframe`/`egui` UI, system tray, Bluetooth/BLE, and OS integration.
- **Documentation:**
  - [docs/protocol.md](docs/protocol.md) — Quick Share wire protocol, cryptography, and payload framing
  - [docs/airdrop.md](docs/airdrop.md) — AirDrop TLS, `bplist00`, `cpio`, and Motion Photo handling
  - [docs/transports.md](docs/transports.md) — BLE, RFCOMM, L2CAP, SoftAP hotspot, and bandwidth upgrades
  - [docs/desktop-ui.md](docs/desktop-ui.md) — Desktop UI, tray menus, file manager actions, and OAuth
  - [docs/testing.md](docs/testing.md) — Verified hardware specs, test matrix, and build targets

---

## License

Licensed under the [Apache License, Version 2.0](LICENSE).
