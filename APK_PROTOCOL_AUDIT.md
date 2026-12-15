# Quick Share & AirDrop APK Protocol Audit (REA MCP)

Complete inventory of features, protocols, wire formats, and transports extracted via **REA MCP** from:
- `gms_base.apk` (`com.google.android.gms` — Google Play Services Nearby Sharing / Quick Share)
- `gms_libs/libbetocore.so` (6.1 MB ARM64 Rust/UniFFI `betocore`, `ble`, `mdns`, `nearby_nfc`, `wifi_aware`, `wifi_direct`, `wifi_utilities`)
- `gms_libs/libukey2_jni.so` (UKEY2 key exchange)
- `mosey/base.apk` + `split_config.arm64_v8a.apk` (`com.google.android.mosey` — Quick Share Extension / iOS AirDrop compatibility, `liblivephoto_puller_jni.so`, `libzstd-jni-google.so`)

---

## 1. Discovery (`mdns` + `ble`)
| APK / Module | Extracted Feature | Status | Our Implementation |
|---|---|---|---|
| `gms_base` / `libbetocore::mdns` | `_FC9F5ED42C8A._tcp.local.` mDNS advertise & browse | `[x]` | `quickshare-core/src/discovery.rs` (`DiscoveryManager`) |
| `gms_base` | EndpointInfo binary header (`[version/type][16-byte token][len][UTF-8 name]`) in TXT `n` | `[x]` | `encode_endpoint_info_bytes` / `decode_endpoint_info_bytes` |
| `gms_base` | Base64URL instance name encoding (`I...` + endpoint_id) | `[x]` | `encode_mdns_instance_name` |
| `gms_base` / `libbetocore::ble` | BLE `0xFEF3` + `0xFE2C` GATT service & advertising (23-byte Nearby Fast Init / Sharing beacon) | `[x]` | `quickshare-desktop/src/linux_ble.rs` |
| `mosey` (`NsdManagerCompat`) | `_airdrop._tcp.local.` mDNS advertise & browse (`flags` TXT record) | `[x]` | `DiscoveryManager::update_airdrop_advertising` + `start_browsing` |
| `mosey` (`BleWakeupManager`) | Apple `0x004C` BLE wakeup advertisement (`AirDropWakeupAdvertisement`) | `[x]` | `quickshare-desktop/src/linux_ble.rs` (`ADV_AIRDROP_PATH`, `0x004C`) |
| `libbetocore::nearby_nfc` | NFC Tap-to-Share (`GestureExchangeFfi`) | `[ ]` | Mobile NFC hardware only (not applicable to desktop) |

---

## 2. Transports & No-Wi-Fi Logic
| APK / Module | Extracted Feature | Status | Our Implementation |
|---|---|---|---|
| `gms_base` / `WifiLan` | TCP over LAN (`WifiLan`) IPv4 & routable IPv6 | `[x]` | `quickshare-core/src/transfer.rs` (`start_receiver`, `send_files`) |
| `gms_base` / `libbetocore::ble` | Bluetooth RFCOMM (`a82efa21-ae5c-3dde-9bbc-f16da7b16c5a`) incoming & outgoing | `[x]` | `quickshare-desktop/src/linux_bt.rs` (`start_rfcomm_profile`, `connect_rfcomm_peer`) + `send_files_over_stream` |
| `libbetocore::wifi_utilities` | Wi-Fi Direct / SoftAP Hotspot (`DIRECT-QS-<ID>`) | `[x]` | `quickshare-desktop/src/linux_wifi.rs`, `windows_wifi.rs`, tray toggle |
| `gms_base` | `BandwidthUpgradeNegotiationFrame` (`WifiHotspotCredentials`, `WifiDirectCredentials`, `WifiLanSocket`) | `[x]` | `transfer.rs` + `transport::connect_wifi_lan_upgrade` + Windows/Linux Hotspot tray toggles |
| `libbetocore::ble` | BLE L2CAP CoC sockets (`start_l2cap_server` via `BTPROTO_L2CAP`) | `[x]` | `linux_ble::start_l2cap_coc_server` (`AF_BLUETOOTH`, `BTPROTO_L2CAP`, dynamic LE PSM) |
| `libbetocore::wifi_aware` | Wi-Fi Aware (NAN) & Wi-Fi Direct (P2P) capability probe | `[~]` | `linux_wifi::probe_wifi_p2p_and_nan` (`iw list` surfaced in Health/Doctor); driver NAN socket optional |

---

## 3. Cryptography & Handshake (`libukey2_jni.so` + `betocore`)
| APK / Module | Extracted Feature | Status | Our Implementation |
|---|---|---|---|
| `libukey2_jni.so` | UKEY2 (`Ukey2ClientInit`, `Ukey2ServerInit`, `Ukey2ClientFinished`, P-256 `GenericPublicKey`) | `[x]` | `quickshare-core/src/protocol.rs` (`perform_ukey2_handshake`) |
| `libukey2_jni.so` | HKDF-SHA256 (`UKEY2 v1 next`, `UKEY2 v1 auth`, `D2D` 4-key derivation) | `[x]` | `quickshare-core/src/protocol.rs` (`derive_session_keys`) |
| `gms_base` | `D2DConnectionContextV1` (`GcmMetadata { type=13, version=1 }` + `DeviceToDeviceMessage` AES-256-CBC + HMAC-SHA256) | `[x]` | `encrypt_d2d_frame` / `decrypt_d2d_frame` |
| `gms_base` | `PairedKeyEncryption` (72-byte `signed_data`, 6-byte `secret_id_hash`) & `PairedKeyResult` | `[x]` | `transfer.rs` (`handle_incoming_stream`, `send_files_over_stream`) |
| `betocore` | `ClientSessionFfi` WebTransport / HTTP-over-D2D mode | `[ ]` | Newer GMS transport (classic `OfflineFrame` remains supported by all Pixel/Android devices) |

---

## 4. Payload Framing, Attachments & Control
| APK / Module | Extracted Feature | Status | Our Implementation |
|---|---|---|---|
| `gms_base` | 2-frame `PayloadTransferFrame` (`flags=0` data + trailing `LAST_CHUNK` `flags=1`) | `[x]` | `protocol.rs`, `transfer.rs` |
| `gms_base` | `FileMetadata.Type` enum (`0=UNKNOWN, 1=IMAGE, 2=VIDEO, 3=APP, 4=AUDIO`) + MIME detection | `[x]` | `transfer.rs` (`detect_mime_and_file_type`) |
| `gms_base` | `IntroductionFrame.text_metadata` (shared text/URLs) | `[x]` | `transfer.rs` (`send_text` + `handle_incoming_stream`) + `send --text` |
| `gms_base` | `IntroductionFrame.wifi_credentials_metadata` (`WifiCredentialsAttachment`) | `[x]` | `proto.rs` (`WifiCredentialsMetadata` tag 4) + `transfer.rs` saves `WiFi_<ssid>.txt` |
| `gms_base` | `KeepAliveFrame` (`V1Frame` tag 6, `ack`, `seq_num`) | `[x]` | `proto.rs`, `transfer.rs` (auto-ACKs during send & receive) |
| `gms_base` | `ControlMessage` `PAYLOAD_CANCELED` (`event=2`) partial-file cleanup | `[x]` | `transfer.rs` (`handle_incoming_stream`) |
| `gms_base` | Graceful TCP `flush()` + `DISCONNECTION` drain before socket shutdown | `[x]` | `transfer.rs` (`send_files_over_stream`) |

---

## 5. iOS AirDrop Compatibility (`com.google.android.mosey`)
| APK / Module | Extracted Feature | Status | Our Implementation |
|---|---|---|---|
| `mosey` (`NSDictionary`) | Apple `bplist00` binary plist encoder & decoder | `[x]` | `quickshare-core/src/airdrop.rs` (`encode_bplist`, `decode_bplist`) |
| `mosey` (`AirDrop/1.0`) | HTTP/1.1 `POST /Discover`, `POST /Ask`, `POST /Upload` | `[x]` | `airdrop.rs` (`start_airdrop_receiver`, `send_files_airdrop`) |
| `mosey` | Portable ASCII CPIO (`070707` ODC) archive encode & decode | `[x]` | `airdrop.rs` (`encode_cpio_odc`, `decode_cpio_odc`) |
| `mosey` (`JdkZlibDecoder`) | `Transfer-Encoding: chunked` + `Content-Encoding: gzip` decoding | `[x]` | `airdrop.rs` (`decode_http_chunked_body`, `decompress_gzip_bytes`) |
| `mosey` (`SslContextProvider`) | Mutual TLS / self-signed ECDSA P-256 HTTPS (`tokio-rustls` + `rustls-rustcrypto`) | `[x]` | `airdrop.rs` (`start_airdrop_receiver` TLS peek + `send_files_airdrop` TLS/HTTP fallback) |
| `mosey` (`liblivephoto_puller_jni.so`) | Android Motion Photo (`GCamera:MotionPhoto`) ↔ JPEG + MP4 splitter | `[x]` | `airdrop.rs` (`extract_motion_photo_parts` + unit test) |

---

## 6. Desktop OS & UI Integration
| Feature | Status | Implementation |
|---|---|---|
| Ubuntu System Tray (`StatusNotifierItem`) + Material 3 GTK4/Libadwaita Dashboard | `[x]` | `linux_tray.rs`, `ui/quickshare_ui.py` |
| Windows System Tray + Explorer Right-Click + SoftAP | `[x]` | `windows_tray.rs`, `windows_shell.rs`, `windows_wifi.rs` |
| Ubuntu `.desktop` launcher & SVG app icon (`org.quickshare.dashboard`) | `[x]` | `linux_tray.rs::ensure_desktop_integration` |
| Live `config.json` reload in daemon (no restart needed after Settings changes) | `[x]` | `main.rs` (`config_tick`) |
| Google OAuth PKCE sign-in & Contacts visibility sync | `[x]` | `quickshare-core/src/account.rs` |
