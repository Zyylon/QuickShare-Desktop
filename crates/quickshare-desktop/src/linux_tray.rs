use anyhow::Result;
use ksni::menu::{RadioGroup, RadioItem, StandardItem};
use ksni::{Icon, MenuItem, Tray, TrayMethods};
use quickshare_core::{DiscoveredDevice, FileOffer, QuickShareConfig, Visibility};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tokio::sync::mpsc;
use tracing::{info, warn};

/// Commands sent from the Ubuntu system tray to the async runtime.
#[derive(Debug, Clone)]
pub enum TrayCommand {
    OpenDashboard,
    SetVisibility(Visibility),
    SendFiles,
    ToggleHotspot,
    CheckHealth,
    SignInGoogle,
    SignOutGoogle,
    OpenDownloads,
    Quit,
}

pub struct QuickShareLinuxTray {
    pub config: Arc<Mutex<QuickShareConfig>>,
    pub cmd_tx: mpsc::UnboundedSender<TrayCommand>,
    pub anim_frame: Option<usize>,
}

impl Tray for QuickShareLinuxTray {
    fn id(&self) -> String {
        "org.quickshare.desktop".to_string()
    }

    fn title(&self) -> String {
        let cfg = self.config.lock().unwrap();
        format!("Quick Share ({})", cfg.visibility.label())
    }

    fn icon_name(&self) -> String {
        String::new()
    }

    fn icon_pixmap(&self) -> Vec<Icon> {
        vec![quickshare_tray_icon(self.anim_frame)]
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        let cfg = self.config.lock().unwrap();
        let selected = match cfg.visibility {
            Visibility::Everyone => 0,
            Visibility::EveryoneFor10Minutes => 1,
            Visibility::Contacts => 2,
            Visibility::Hidden => 3,
        };
        let header = cfg.device_name.clone();
        let account_label = match &cfg.google_account {
            Some(acc) => format!("Sign out ({})", acc.email),
            None => "Sign in with Google...".to_string(),
        };
        let signed_in = cfg.google_account.is_some();
        let ten_min_label = match cfg.everyone_remaining_secs() {
            Some(secs) => format!("Visible to Everyone ({}:{:02} left)", secs / 60, secs % 60),
            None => "Visible to Everyone (10 minutes)".to_string(),
        };
        drop(cfg);

        vec![
            MenuItem::Standard(StandardItem {
                label: header,
                enabled: false,
                ..Default::default()
            }),
            MenuItem::Standard(StandardItem {
                label: "Open Quick Share".into(),
                activate: Box::new(|this: &mut Self| {
                    let _ = this.cmd_tx.send(TrayCommand::OpenDashboard);
                }),
                ..Default::default()
            }),
            MenuItem::Standard(StandardItem {
                label: account_label,
                activate: Box::new(move |this: &mut Self| {
                    let cmd = if signed_in {
                        TrayCommand::SignOutGoogle
                    } else {
                        TrayCommand::SignInGoogle
                    };
                    let _ = this.cmd_tx.send(cmd);
                }),
                ..Default::default()
            }),
            MenuItem::Separator,
            MenuItem::RadioGroup(RadioGroup {
                selected,
                select: Box::new(|this: &mut Self, idx| {
                    let vis = match idx {
                        0 => Visibility::Everyone,
                        1 => Visibility::EveryoneFor10Minutes,
                        2 => Visibility::Contacts,
                        _ => Visibility::Hidden,
                    };
                    let _ = this.cmd_tx.send(TrayCommand::SetVisibility(vis));
                }),
                options: vec![
                    RadioItem {
                        label: "Visible to Everyone".into(),
                        ..Default::default()
                    },
                    RadioItem {
                        label: ten_min_label,
                        ..Default::default()
                    },
                    RadioItem {
                        label: if signed_in {
                            "Visible to Contacts".into()
                        } else {
                            "Visible to Contacts (sign in required)".into()
                        },
                        enabled: signed_in,
                        ..Default::default()
                    },
                    RadioItem {
                        label: "Hidden (Receive off)".into(),
                        ..Default::default()
                    },
                ],
            }),
            MenuItem::Separator,
            MenuItem::Standard(StandardItem {
                label: "Send Files...".into(),
                activate: Box::new(|this: &mut Self| {
                    let _ = this.cmd_tx.send(TrayCommand::SendFiles);
                }),
                ..Default::default()
            }),
            MenuItem::Standard(StandardItem {
                label: "Toggle Ethernet → Wi-Fi Hotspot".into(),
                activate: Box::new(|this: &mut Self| {
                    let _ = this.cmd_tx.send(TrayCommand::ToggleHotspot);
                }),
                ..Default::default()
            }),
            MenuItem::Standard(StandardItem {
                label: "Open Received Files".into(),
                activate: Box::new(|this: &mut Self| {
                    let _ = this.cmd_tx.send(TrayCommand::OpenDownloads);
                }),
                ..Default::default()
            }),
            MenuItem::Standard(StandardItem {
                label: "Check Device Status".into(),
                activate: Box::new(|this: &mut Self| {
                    let _ = this.cmd_tx.send(TrayCommand::CheckHealth);
                }),
                ..Default::default()
            }),
            MenuItem::Separator,
            MenuItem::Standard(StandardItem {
                label: "Quit Quick Share".into(),
                activate: Box::new(|this: &mut Self| {
                    let _ = this.cmd_tx.send(TrayCommand::Quit);
                }),
                ..Default::default()
            }),
        ]
    }
}

pub async fn spawn_tray(
    config: Arc<Mutex<QuickShareConfig>>,
    cmd_tx: mpsc::UnboundedSender<TrayCommand>,
) -> Option<ksni::Handle<QuickShareLinuxTray>> {
    let tray = QuickShareLinuxTray {
        config,
        cmd_tx,
        anim_frame: Some(0),
    };
    match tray.spawn().await {
        Ok(handle) => {
            info!("Ubuntu StatusNotifierItem tray spawned");
            let anim_handle = handle.clone();
            tokio::spawn(async move {
                for frame in 1..16 {
                    tokio::time::sleep(std::time::Duration::from_millis(95)).await;
                    let _ = anim_handle.update(|t| t.anim_frame = Some(frame)).await;
                }
                tokio::time::sleep(std::time::Duration::from_millis(95)).await;
                let _ = anim_handle.update(|t| t.anim_frame = None).await;
            });
            Some(handle)
        }
        Err(err) => {
            warn!(?err, "Could not spawn Ubuntu tray (no D-Bus session?); continuing headless");
            None
        }
    }
}

/// Shows an Ubuntu desktop notification for incoming/completed Quick Share events.
pub fn notify(summary: &str, body: &str) {
    if let Err(err) = std::process::Command::new("notify-send")
        .args(["-a", "Quick Share", summary, body])
        .spawn()
    {
        warn!(?err, %summary, %body, "Failed to display desktop notification");
    }
}

/// Prompts the user on Ubuntu to Accept or Decline an incoming Quick Share transfer,
/// using the native Rust `eframe`/`egui` UI (with `zenity` fallback).
pub fn prompt_accept_transfer(sender_name: &str, pin_code: &str, files: &[FileOffer]) -> bool {
    if let Ok(exe) = std::env::current_exe() {
        let payload = serde_json::json!({
            "sender": sender_name,
            "pin": pin_code,
            "files": files,
        })
        .to_string();
        if let Ok(status) = std::process::Command::new(exe)
            .args(["ui-prompt", "--payload", &payload])
            .status()
        {
            return status.success();
        }
    }

    let summary_list: Vec<String> = files
        .iter()
        .take(5)
        .map(|f| format!("• {} ({})", f.name, format_bytes(f.size)))
        .collect();
    let more = if files.len() > 5 {
        format!("\n...and {} more", files.len() - 5)
    } else {
        String::new()
    };
    let noun = if files.len() == 1 { "file" } else { "files" };
    let text = format!(
        "{sender_name} wants to share {} {noun}\nPIN: {pin_code}\n\n{}{more}",
        files.len(),
        summary_list.join("\n")
    );

    match std::process::Command::new("zenity")
        .args([
            "--question",
            "--title=Quick Share",
            "--width=420",
            "--ok-label=Accept",
            "--cancel-label=Decline",
            &format!("--text={text}"),
        ])
        .status()
    {
        Ok(status) => status.success(),
        Err(err) => {
            warn!(?err, "zenity unavailable; declining incoming transfer");
            false
        }
    }
}

fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.2} MB", b / MB)
    } else if b >= KB {
        format!("{:.1} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

/// Opens a file chooser dialog on Ubuntu and returns the selected file paths.
pub fn pick_files_to_send() -> Vec<PathBuf> {
    let output = match std::process::Command::new("zenity")
        .args([
            "--file-selection",
            "--multiple",
            "--separator=\n",
            "--title=Send with Quick Share",
        ])
        .output()
    {
        Ok(o) if o.status.success() => o,
        _ => return Vec::new(),
    };

    String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .collect()
}

/// Choice returned by the mobile-style Quick Share Send Modal.
#[allow(dead_code)]
pub enum SendModalAction {
    SelectedWifi(DiscoveredDevice),
    SelectedBluetooth { address: String, name: String },
    Rescan,
    Cancel,
}

/// Mobile-style Quick Share Send Modal: shows discovered Wi-Fi & Bluetooth peers
/// using the native Rust `eframe`/`egui` Send Sheet (with `zenity` fallback).
pub fn show_send_modal(
    file_count: usize,
    wifi_peers: &[DiscoveredDevice],
    bt_peers: &[(String, String)],
) -> SendModalAction {
    if let Ok(exe) = std::env::current_exe() {
        let payload = serde_json::json!({
            "file_count": file_count,
            "wifi_peers": wifi_peers,
            "bt_peers": bt_peers,
        })
        .to_string();

        if let Ok(out) = std::process::Command::new(exe)
            .args(["ui-send-sheet", "--payload", &payload])
            .output()
        {
            match out.status.code() {
                Some(2) => return SendModalAction::Rescan,
                Some(0) => {
                    let chosen = String::from_utf8_lossy(&out.stdout).trim().to_string();
                    if let Some(id) = chosen.strip_prefix("wifi:")
                        && let Some(dev) = wifi_peers.iter().find(|p| p.endpoint_id == id)
                    {
                        return SendModalAction::SelectedWifi(dev.clone());
                    }
                    if let Some(addr) = chosen.strip_prefix("bt:")
                        && let Some((_, name)) = bt_peers.iter().find(|(a, _)| a == addr)
                    {
                        return SendModalAction::SelectedBluetooth {
                            address: addr.to_string(),
                            name: name.clone(),
                        };
                    }
                    return SendModalAction::Cancel;
                }
                _ => return SendModalAction::Cancel,
            }
        }
    }

    if wifi_peers.is_empty() && bt_peers.is_empty() {
        let res = std::process::Command::new("zenity")
            .args([
                "--question",
                "--title=Quick Share",
                "--ok-label=Scan Again",
                "--cancel-label=Cancel",
                &format!(
                    "--text=Looking for nearby devices to share {file_count} file(s)...\n\nNo reachable devices found yet. Make sure Quick Share is open on your phone."
                ),
            ])
            .status();
        return match res {
            Ok(s) if s.success() => SendModalAction::Rescan,
            _ => SendModalAction::Cancel,
        };
    }

    let mut cmd = std::process::Command::new("zenity");
    cmd.args([
        "--list",
        "--title=Quick Share",
        "--ok-label=Send",
        "--cancel-label=Cancel",
        "--extra-button=Scan Again",
        &format!("--text=Sharing {file_count} file(s) • Select a nearby device:"),
        "--column=Key",
        "--column=Transport",
        "--column=Device",
        "--hide-column=1",
    ]);

    for peer in wifi_peers {
        cmd.arg(format!("wifi:{}", peer.endpoint_id))
            .arg("Wi-Fi")
            .arg(&peer.device_name);
    }
    for (addr, name) in bt_peers {
        cmd.arg(format!("bt:{addr}"))
            .arg("Bluetooth")
            .arg(name);
    }

    let Ok(out) = cmd.output() else {
        return SendModalAction::Cancel;
    };
    let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if stdout == "Scan Again" {
        return SendModalAction::Rescan;
    }
    if !out.status.success() || stdout.is_empty() {
        return SendModalAction::Cancel;
    }

    if let Some(id) = stdout.strip_prefix("wifi:")
        && let Some(dev) = wifi_peers.iter().find(|p| p.endpoint_id == id)
    {
        return SendModalAction::SelectedWifi(dev.clone());
    }
    if let Some(addr) = stdout.strip_prefix("bt:")
        && let Some((_, name)) = bt_peers.iter().find(|(a, _)| a == addr)
    {
        return SendModalAction::SelectedBluetooth {
            address: addr.to_string(),
            name: name.clone(),
        };
    }
    SendModalAction::Cancel
}

/// Auto-installs right-click integration for the user's default Linux file manager
/// (detected via `xdg-mime query default inode/directory`).
pub fn install_default_file_manager_integration() -> Result<PathBuf> {
    let exe = std::env::current_exe()?;
    let data_dir = dirs::data_local_dir().unwrap_or_else(|| PathBuf::from("."));

    let default_fm = std::process::Command::new("xdg-mime")
        .args(["query", "default", "inode/directory"])
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_lowercase())
        .unwrap_or_default();

    let script_path = if default_fm.contains("nemo") {
        data_dir.join("nemo").join("scripts").join("Send with Quick Share")
    } else if default_fm.contains("caja") {
        data_dir.join("caja").join("scripts").join("Send with Quick Share")
    } else {
        // GNOME Files (Nautilus) and compatible
        data_dir.join("nautilus").join("scripts").join("Send with Quick Share")
    };

    if let Some(parent) = script_path.parent() {
        std::fs::create_dir_all(parent)?;
    }

    let script = format!(
        "#!/usr/bin/env bash\nset -euo pipefail\n\"{}\" send \"$@\"\n",
        exe.display()
    );
    std::fs::write(&script_path, script)?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = std::fs::metadata(&script_path)?.permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(&script_path, perms)?;
    }

    info!(?script_path, %default_fm, "Installed default file manager right-click script");
    Ok(script_path)
}

/// Generates a crisp 32x32 ARGB32 Quick Share badge icon matching `assets/quickshare.svg`,
/// with optional startup pulse & arrow glide animation frames.
fn quickshare_tray_icon(anim_frame: Option<usize>) -> Icon {
    const SIZE: i32 = 32;
    let mut data = Vec::with_capacity((SIZE * SIZE * 4) as usize);
    let center = 15.5_f32;
    let phase = anim_frame.map(|f| (f as f32 / 15.0) * std::f32::consts::TAU).unwrap_or(0.0);
    let pulse = anim_frame.map(|_| 0.5 - 0.5 * phase.cos()).unwrap_or(0.0);
    let arrow_shift = anim_frame.map(|_| phase.sin() * 4.5).unwrap_or(0.0);
    let badge_radius = if anim_frame.is_some() { 13.0_f32 } else { 14.5_f32 };
    let ring_radius = 13.5_f32 + pulse * 1.8_f32;

    for y in 0..SIZE {
        for x in 0..SIZE {
            let fx = x as f32;
            let fy = y as f32;
            let dx = fx - center;
            let dy = fy - center;
            let dist = (dx * dx + dy * dy).sqrt();

            if dist > badge_radius + 0.5 {
                if anim_frame.is_some() && (dist - ring_radius).abs() <= 0.9 {
                    let ring_alpha = ((1.0 - (dist - ring_radius).abs() / 0.9) * (1.0 - pulse * 0.55) * 190.0) as u8;
                    data.extend_from_slice(&[ring_alpha, 0xA8, 0xC7, 0xFA]);
                } else {
                    data.extend_from_slice(&[0x00, 0x00, 0x00, 0x00]);
                }
                continue;
            }

            // Top right-pointing arrow (scaled from 96x96 SVG: 28..72 x 27..53)
            let sx_top = fx * 3.0 - arrow_shift;
            let sx_bot = fx * 3.0 + arrow_shift;
            let sy = fy * 3.0;
            let in_top_arrow = ((28.0..=56.0).contains(&sx_top) && (36.0..=44.0).contains(&sy))
                || ((56.0..=72.0).contains(&sx_top)
                    && (40.0 - (72.0 - sx_top) * (13.0 / 16.0)..=40.0 + (72.0 - sx_top) * (13.0 / 16.0))
                        .contains(&sy));

            // Bottom left-pointing arrow (scaled from 96x96 SVG: 24..68 x 43..69)
            let in_bot_arrow = ((40.0..=68.0).contains(&sx_bot) && (52.0..=60.0).contains(&sy))
                || ((24.0..=40.0).contains(&sx_bot)
                    && (56.0 - (sx_bot - 24.0) * (13.0 / 16.0)..=56.0 + (sx_bot - 24.0) * (13.0 / 16.0))
                        .contains(&sy));

            let alpha = ((badge_radius + 0.5 - dist).clamp(0.0, 1.0) * 255.0) as u8;
            if in_top_arrow {
                data.extend_from_slice(&[alpha, 0xFF, 0xFF, 0xFF]);
            } else if in_bot_arrow {
                data.extend_from_slice(&[alpha, 0xD3, 0xE3, 0xFD]);
            } else {
                data.extend_from_slice(&[alpha, 0x1A, 0x73, 0xE8]);
            }
        }
    }
    Icon {
        width: SIZE,
        height: SIZE,
        data,
    }
}

/// Installs the Quick Share SVG app icon and `.desktop` launcher so GNOME/Ubuntu Dock
/// displays the official Quick Share icon and name instead of `org.quickshare.dashboard`.
pub fn ensure_desktop_integration() {
    let Some(data_dir) = dirs::data_local_dir() else {
        return;
    };
    let icon_dir = data_dir.join("icons/hicolor/scalable/apps");
    if std::fs::create_dir_all(&icon_dir).is_ok() {
        let svg = include_str!("../assets/quickshare.svg");
        let _ = std::fs::write(icon_dir.join("org.quickshare.dashboard.svg"), svg);
        let _ = std::fs::write(icon_dir.join("quickshare.svg"), svg);
        let _ = std::process::Command::new("gtk-update-icon-cache")
            .arg("-f")
            .arg("-t")
            .arg(data_dir.join("icons/hicolor"))
            .status();
    }

    let apps_dir = data_dir.join("applications");
    if std::fs::create_dir_all(&apps_dir).is_ok() {
        let exe = std::env::current_exe()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|_| "quickshare-desktop".to_string());
        let desktop = format!(
            "[Desktop Entry]\n\
             Type=Application\n\
             Name=Quick Share\n\
             Comment=Share files seamlessly with nearby devices\n\
             Exec=\"{exe}\" dashboard\n\
             Icon=org.quickshare.dashboard\n\
             Terminal=false\n\
             Categories=Utility;Network;FileTransfer;\n\
             StartupWMClass=org.quickshare.dashboard\n"
        );
        let _ = std::fs::write(apps_dir.join("org.quickshare.dashboard.desktop"), desktop);
    }
}
