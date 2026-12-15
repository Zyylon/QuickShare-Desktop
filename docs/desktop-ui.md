# Desktop UI & OS Integration

The entire desktop interface and system integration layer is written in **100% Rust** using `eframe`/`egui` and `rfd` (`xdg-portal` + `tokio`), requiring no Python or external GUI runtime.

## User Interface (`ui.rs`)

- **Theme:** Material 3-inspired dark layout (`18px` transparent-cornered floating window) with Quick Share branding, startup splash animation, and smooth page transitions.
- **Dashboard:**
  - Single-instance window guard (`127.0.0.1:47621`).
  - Drag-and-drop file and folder drop zone with native file picker (`rfd`).
  - Integrated Send flow with nearby device scanning, selection, and SoftAP Hotspot toggle.
  - Visibility status card with an animated side-dropdown popover (`Everyone`, `Everyone for 10 minutes`, `Contacts only`, `Hidden`).
  - History view with live search, relative timestamps, vector file-type tiles, category filtering (`All`, `Images`, `PDFs & Docs`, `Other`), quick **Open**, and **Share** forwarding.
  - Settings view with live `config.json` reload, device name customization, configurable **Receiving directory** (`download-dir`), and **Google Account** sign-in.
  - Window controls: Minimize-to-tray and Close (keeps background daemon running).
- **Prompts:** Dedicated `ui-prompt` (incoming transfer accept/decline with verification PIN) and `ui-send-sheet` subprocess windows.
- **Implementation:** [ui.rs](../crates/quickshare-desktop/src/ui.rs)

## Platform Integration

- **Ubuntu (Linux):**
  - `StatusNotifierItem` system tray icon with startup animation and menu ([linux_tray.rs](../crates/quickshare-desktop/src/linux_tray.rs)).
  - Nautilus right-click script (`Send with Quick Share`) and `.desktop` launcher (`org.quickshare.dashboard`) ([main.rs](../crates/quickshare-desktop/src/main.rs)).
- **Windows:**
  - Native system tray (`tray-icon`) ([windows_tray.rs](../crates/quickshare-desktop/src/windows_tray.rs)).
  - Explorer context-menu integration (`Send with Quick Share`) ([windows_shell.rs](../crates/quickshare-desktop/src/windows_shell.rs)).

## Configuration & Google Account

- **Configuration:** Persisted JSON config with live reload ([config.rs](../crates/quickshare-core/src/config.rs)).
- **Google Account:** OAuth 2.0 PKCE authentication flow for account-aware visibility modes ([account.rs](../crates/quickshare-core/src/account.rs)).
- **Diagnostics:** Built-in `quickshare-desktop doctor` readiness check ([health.rs](../crates/quickshare-desktop/src/health.rs)).
