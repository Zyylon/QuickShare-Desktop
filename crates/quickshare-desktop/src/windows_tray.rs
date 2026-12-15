use anyhow::Result;
use quickshare_core::{FileOffer, QuickShareConfig, Visibility};
use std::sync::{Arc, Mutex};
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{TrayIcon, TrayIconBuilder};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    IDYES, MB_ICONQUESTION, MB_SETFOREGROUND, MB_YESNO, MessageBoxW,
};

pub enum WinTrayEvent {
    SetVisibility(Visibility),
    SignInGoogle,
    SignOutGoogle,
    OpenDownloads,
    ToggleHotspot,
    InstallContextMenu,
    Quit,
}

pub fn run_windows_tray(
    config: Arc<Mutex<QuickShareConfig>>,
    on_event: impl Fn(WinTrayEvent) + Send + 'static,
) -> Result<()> {
    let menu = Menu::new();
    let cfg = config.lock().unwrap();
    let signed_in = cfg.google_account.is_some();
    let header = MenuItem::new(format!("{} • {}", cfg.device_name, cfg.endpoint_id), false, None);
    let account_item = MenuItem::new(
        match &cfg.google_account {
            Some(acc) => format!("Sign out ({})", acc.email),
            None => "Sign in with Google...".to_string(),
        },
        true,
        None,
    );
    let vis_everyone = CheckMenuItem::new("Visible to Everyone", true, cfg.visibility == Visibility::Everyone, None);
    let vis_everyone_10m = CheckMenuItem::new(
        "Visible to Everyone (10 minutes)",
        true,
        cfg.visibility == Visibility::EveryoneFor10Minutes,
        None,
    );
    let vis_contacts = CheckMenuItem::new("Visible to Contacts", signed_in, cfg.visibility == Visibility::Contacts, None);
    let vis_hidden = CheckMenuItem::new("Hidden (Receive off)", true, cfg.visibility == Visibility::Hidden, None);
    let open_dir = MenuItem::new("Open Received Files", true, None);
    let hotspot_item = MenuItem::new("Toggle Ethernet -> Wi-Fi Hotspot", true, None);
    let install_ctx = MenuItem::new("Install Explorer Right-Click Menu", true, None);
    let quit = MenuItem::new("Quit Quick Share", true, None);
    drop(cfg);

    menu.append(&header)?;
    menu.append(&account_item)?;
    menu.append(&PredefinedMenuItem::separator())?;
    menu.append(&vis_everyone)?;
    menu.append(&vis_everyone_10m)?;
    menu.append(&vis_contacts)?;
    menu.append(&vis_hidden)?;
    menu.append(&PredefinedMenuItem::separator())?;
    menu.append(&open_dir)?;
    menu.append(&hotspot_item)?;
    menu.append(&install_ctx)?;
    menu.append(&PredefinedMenuItem::separator())?;
    menu.append(&quit)?;

    let icon = build_windows_tray_icon();
    let mut builder = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_tooltip("Quick Share");
    if let Ok(ic) = icon {
        builder = builder.with_icon(ic);
    }
    let _tray: TrayIcon = builder.build()?;

    let id_account = account_item.id().clone();
    let id_everyone = vis_everyone.id().clone();
    let id_everyone_10m = vis_everyone_10m.id().clone();
    let id_contacts = vis_contacts.id().clone();
    let id_hidden = vis_hidden.id().clone();
    let id_open = open_dir.id().clone();
    let id_hotspot = hotspot_item.id().clone();
    let id_install = install_ctx.id().clone();
    let id_quit = quit.id().clone();

    std::thread::spawn(move || {
        while let Ok(event) = MenuEvent::receiver().recv() {
            if event.id == id_account {
                on_event(if signed_in {
                    WinTrayEvent::SignOutGoogle
                } else {
                    WinTrayEvent::SignInGoogle
                });
            } else if event.id == id_everyone {
                on_event(WinTrayEvent::SetVisibility(Visibility::Everyone));
            } else if event.id == id_everyone_10m {
                on_event(WinTrayEvent::SetVisibility(Visibility::EveryoneFor10Minutes));
            } else if event.id == id_contacts {
                on_event(WinTrayEvent::SetVisibility(Visibility::Contacts));
            } else if event.id == id_hidden {
                on_event(WinTrayEvent::SetVisibility(Visibility::Hidden));
            } else if event.id == id_open {
                on_event(WinTrayEvent::OpenDownloads);
            } else if event.id == id_hotspot {
                on_event(WinTrayEvent::ToggleHotspot);
            } else if event.id == id_install {
                on_event(WinTrayEvent::InstallContextMenu);
            } else if event.id == id_quit {
                on_event(WinTrayEvent::Quit);
                break;
            }
        }
    });

    Ok(())
}

/// Prompts the user on Windows to Accept or Decline an incoming Quick Share transfer.
pub fn prompt_accept_transfer(sender_name: &str, pin_code: &str, files: &[FileOffer]) -> bool {
    let summary_list: Vec<String> = files
        .iter()
        .take(5)
        .map(|f| format!("- {} ({})", f.name, format_bytes(f.size)))
        .collect();
    let noun = if files.len() == 1 { "file" } else { "files" };
    let body = format!(
        "{sender_name} wants to share {} {noun}.\nPIN: {pin_code}\n\n{}\n\nAccept transfer?",
        files.len(),
        summary_list.join("\n")
    );
    let mut wide_body: Vec<u16> = body.encode_utf16().collect();
    wide_body.push(0);
    let mut wide_title: Vec<u16> = "Quick Share".encode_utf16().collect();
    wide_title.push(0);

    let res = unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            wide_body.as_ptr(),
            wide_title.as_ptr(),
            MB_YESNO | MB_ICONQUESTION | MB_SETFOREGROUND,
        )
    };
    res == IDYES
}

fn build_windows_tray_icon() -> Result<tray_icon::Icon> {
    const SIZE: u32 = 32;
    let mut rgba = Vec::with_capacity((SIZE * SIZE * 4) as usize);
    let center = 15.5_f32;
    let radius = 14.5_f32;
    for y in 0..SIZE {
        for x in 0..SIZE {
            let fx = x as f32;
            let fy = y as f32;
            let dist = ((fx - center).powi(2) + (fy - center).powi(2)).sqrt();
            if dist > radius + 0.5 {
                rgba.extend_from_slice(&[0, 0, 0, 0]);
                continue;
            }
            let sx = fx * 3.0;
            let sy = fy * 3.0;
            let in_top = ((28.0..=56.0).contains(&sx) && (36.0..=44.0).contains(&sy))
                || ((56.0..=72.0).contains(&sx)
                    && (40.0 - (72.0 - sx) * (13.0 / 16.0)..=40.0 + (72.0 - sx) * (13.0 / 16.0))
                        .contains(&sy));
            let in_bot = ((40.0..=68.0).contains(&sx) && (52.0..=60.0).contains(&sy))
                || ((24.0..=40.0).contains(&sx)
                    && (56.0 - (sx - 24.0) * (13.0 / 16.0)..=56.0 + (sx - 24.0) * (13.0 / 16.0))
                        .contains(&sy));
            let alpha = ((radius + 0.5 - dist).clamp(0.0, 1.0) * 255.0) as u8;
            if in_top {
                rgba.extend_from_slice(&[0xFF, 0xFF, 0xFF, alpha]);
            } else if in_bot {
                rgba.extend_from_slice(&[0xD3, 0xE3, 0xFD, alpha]);
            } else {
                rgba.extend_from_slice(&[0x1A, 0x73, 0xE8, alpha]);
            }
        }
    }
    Ok(tray_icon::Icon::from_rgba(rgba, SIZE, SIZE)?)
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
