<div align="center">

<img src="crates/quickshare-desktop/assets/quickshare.svg" alt="Quick Share Logo" width="84" height="84" />

# QuickShare-Desktop

**Cross-platform Quick Share and AirDrop desktop client built in 100% Rust.**

[![Rust](https://img.shields.io/badge/Rust-100%25-orange?logo=rust)](Cargo.toml)
[![License](https://img.shields.io/badge/License-Apache--2.0-blue)](LICENSE)
[![Platform](https://img.shields.io/badge/Platform-Ubuntu%20%7C%20Windows-1a73e8)](docs/testing.md)
[![Tests](https://img.shields.io/badge/Tests-15%2F15%20Passing-brightgreen)](docs/testing.md)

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

| Target / Flow | Status | Details |
| :--- | :--- | :--- |
| **Ubuntu 26.04.1 LTS (Pixel 10 Pro XL)** | Verified | Lossless image receive (SHA-256 verified) & PDF send |
| **Workspace Test Suite** | Passing (15/15) | Unit & loopback integration tests (`cargo test --workspace`) |
| **Windows Cross-Compile** | Builds (0 warnings) | `x86_64-pc-windows-gnu` compiles cleanly; runtime not tested |
| **Real Apple Hardware (AirDrop)** | Not Tested | Verified via loopback; live iPhone/macOS transfers untested |

Full hardware specs and check details are documented in [docs/testing.md](docs/testing.md).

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
