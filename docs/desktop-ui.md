# Desktop UI & OS Integration

The entire desktop interface and system integration layer is written in **100% Rust** using `eframe`/`egui` and `rfd` (`xdg-portal` + `tokio`), requiring no Python or external GUI runtime.

## User Interface (`ui.rs`)

- **Theme:** Material 3-inspired dark layout with Quick Share branding.
- **Dashboard:**
  - Drag-and-drop file and folder drop zone with native file picker (`rfd`).
  - Integrated Send flow with nearby device scanning, selection, and SoftAP Hotspot toggle.
  - Visibility status card (`Everyone`, `Everyone for 10 minutes`, `Contacts only`, `Hidden`).
  - History view with category filtering (Images, Videos, Documents, Audio, Other) and quick open actions.
  - Settings view with live `config.json` reload, device name customization, and download directory selection.
  - Window controls: Minimize-to-tray and Close (keeps background daemon running).
- **Prompts:** Dedicated `ui-prompt` (incoming transfer accept/decline with verification PIN) and `ui-send-sheet` subprocess windows.
- **Implementation:** [ui.rs](../crates/quickshare-desktop/src/ui.rs)

## Platform Integration

- **Ubuntu (Linux):**
  - `StatusNotifierItem` system tray icon and menu ([linux_tray.rs](../crates/quickshare-desktop/src/linux_tray.rs)).
  - Nautilus right-click script (`Send with Quick Share`) and `.desktop` launcher (`org.quickshare.dashboard`) ([main.rs](../crates/quickshare-desktop/src/main.rs)).
- **Windows:**
  - Native system tray (`tray-icon`) ([windows_tray.rs](../crates/quickshare-desktop/src/windows_tray.rs)).
  - Explorer context-menu integration (`Send with Quick Share`) ([windows_shell.rs](../crates/quickshare-desktop/src/windows_shell.rs)).

## Configuration & Google Account

- **Configuration:** Persisted JSON config with live reload ([config.rs](../crates/quickshare-core/src/config.rs)).
- **Google Account:** OAuth 2.0 PKCE authentication flow for account-aware visibility modes ([account.rs](../crates/quickshare-core/src/account.rs)).
- **Diagnostics:** Built-in `quickshare-desktop doctor` readiness check ([health.rs](../crates/quickshare-desktop/src/health.rs)).
