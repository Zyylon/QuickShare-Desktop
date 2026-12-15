# Multi-Stage Transports (Bluetooth, BLE & Hotspot)

QuickShare-Desktop supports peer discovery and data transfer even when devices are on different networks or lack a shared Wi-Fi router.

## Bluetooth Low Energy & Classic (Linux / BlueZ)

- **BLE GATT & Advertising:** Registers Quick Share `0xFEF3` and `0xFE2C` GATT services and beacons via BlueZ, plus Apple `0x004C` BLE wakeup advertising.
- **BLE L2CAP CoC:** Connection-oriented L2CAP (`BTPROTO_L2CAP`) listener for direct BLE data channels.
- **Bluetooth Classic RFCOMM:** Registers `Profile1` (`a82efa21-ae5c-3dde-9bbc-f16da7b16c5a`) via BlueZ D-Bus.
- **Implementation:** [linux_ble.rs](../crates/quickshare-desktop/src/linux_ble.rs), [linux_bt.rs](../crates/quickshare-desktop/src/linux_bt.rs)

## Ethernet-to-Wi-Fi SoftAP Hotspot & Bandwidth Upgrade

- **SoftAP Hotspot (`DIRECT-QS-<ID>`):** One-click hotspot creation from the dashboard or system tray so nearby phones can connect directly to a desktop over Ethernet.
  - **Ubuntu:** Managed via NetworkManager (`nmcli`). ([linux_wifi.rs](../crates/quickshare-desktop/src/linux_wifi.rs))
  - **Windows:** Managed via `netsh` hostednetwork. ([windows_wifi.rs](../crates/quickshare-desktop/src/windows_wifi.rs))
- **Bandwidth Upgrade:** `WifiLanSocket` upgrade negotiation to promote active transfers onto higher-throughput LAN/SoftAP sockets.
