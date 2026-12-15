# Testing & Hardware Matrix

## Verified on Linux (Ubuntu)

### Host Specifications
- **OS:** Ubuntu 26.04.1 LTS
- **Kernel:** `7.0.0-48-generic` (`x86_64`)
- **CPU:** Intel(R) Core(TM) i5-8500B CPU @ 3.00GHz
- **Network / Radios:** Ethernet (`enp4s0`), Wi-Fi (`wlp3s0`, `AP` / `P2P-GO` / `P2P-client` / `P2P-device`), Bluetooth (BlueZ `hci0`)

### Verified Transfers & Checks
- **Pixel 10 Pro XL to Ubuntu (Receive):** Verified lossless image transfer (SHA-256 matched byte-for-byte).
- **Ubuntu to Pixel 10 Pro XL (Send):** Verified PDF document transfer from the desktop Send flow.
- **Automated Test Suite (`cargo test --workspace`):** **15/15** unit and loopback integration tests passing (covering `UKEY2`, `EndpointInfo`, `SecureMessage`, file transfer loopback, text transfer loopback, AirDrop `bplist00`, `cpio`, Motion Photo splitting, and TLS loopback).
- **Compilation Checks:**
  - `cargo build -p quickshare-desktop` — **0 warnings**
  - `cargo check --workspace --target x86_64-pc-windows-gnu` — **0 errors, 0 warnings**

## Not Tested (Hardware / Runtime)

- **Windows (Runtime):** Cross-compilation to `x86_64-pc-windows-gnu` passes cleanly, but runtime execution on Windows 10/11 is **Not Tested**.
- **iPhone / macOS AirDrop (Real Device):** Verified via loopback integration tests; live transfers with physical Apple hardware are **Not Tested**.
- **Google Account Contacts Sync (Live OAuth):** PKCE and visibility rules are unit-tested; live Google OAuth sign-in is **Not Tested**.
