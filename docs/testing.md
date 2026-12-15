# Testing & Hardware Matrix

## Test Devices

| Device | OS / Hardware | Protocol | Status |
| :--- | :--- | :--- | :--- |
| **Desktop Host** | Ubuntu 26.04.1 LTS (`7.0.0-48-generic`, `x86_64`, Intel Core i5-8500B @ 3.00GHz) | Quick Share & AirDrop | Active test host |
| **Google Pixel 10 Pro XL** | Android 17 QPR 2 Public Release (December Update) | Quick Share | Verified (Send & Receive) |
| **Samsung Galaxy A56** | Android | Quick Share | Pending live test |
| **Apple iPhone 14 Pro** | iOS | AirDrop (`_airdrop._tcp`) | Pending live test |

### Host Network & Radio Capabilities
- **Ethernet:** `enp4s0`
- **Wi-Fi:** `wlp3s0` (`AP` / `P2P-GO` / `P2P-client` / `P2P-device`)
- **Bluetooth:** BlueZ (`hci0`)

---

## Sent & Received

### Verified Transfers
- **Receive (Pixel 10 Pro XL → Ubuntu):** Lossless image transfer verified with matching byte-for-byte SHA-256 checksums.
- **Send (Ubuntu → Pixel 10 Pro XL):** PDF document transfer verified through the integrated desktop Send flow.

### Pending Live Device Transfers
- **Samsung Galaxy A56 ↔ Ubuntu:** Device queued for Quick Share send/receive verification.
- **iPhone 14 Pro ↔ Ubuntu:** Device queued for live AirDrop (`_airdrop._tcp`) send/receive verification (protocol verified via automated loopback tests).

---

## Automated & Build Checks

- **Workspace Tests (`cargo test --workspace`):** **16/16** unit and loopback integration tests passing (`UKEY2`, `EndpointInfo`, `SecureMessage`, file transfer loopback, text transfer loopback, AirDrop `bplist00`, `cpio`, Motion Photo splitting, phone normalization, and TLS loopback).
- **Linux Build (`cargo build -p quickshare-desktop`):** **0 warnings**.
- **Windows Cross-Compile (`cargo check --workspace --target x86_64-pc-windows-gnu`):** **0 errors, 0 warnings** (Windows 10/11 runtime execution **Not Tested**).
- **Google Account Contacts Sync (Live OAuth):** PKCE and visibility rules unit-tested; live Google OAuth sign-in **Not Tested**.
