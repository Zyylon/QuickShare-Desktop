use anyhow::{Context, Result};
use clap::{Parser, Subcommand, ValueEnum};
use quickshare_core::{
    DiscoveredDevice, DiscoveryEvent, DiscoveryManager, IncomingTransferPrompt, QuickShareConfig,
    TransferEvent, Visibility, fetch_trusted_contacts, send_files, sign_in_with_google,
    start_receiver,
};
#[cfg(target_os = "linux")]
use quickshare_core::handle_incoming_stream;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::mpsc;
use tracing::{info, warn};

mod health;
mod ui;
#[cfg(target_os = "linux")]
mod linux_ble;
#[cfg(target_os = "linux")]
mod linux_bt;
#[cfg(target_os = "linux")]
mod linux_tray;
#[cfg(target_os = "linux")]
mod linux_wifi;
#[cfg(target_os = "windows")]
mod windows_shell;
#[cfg(target_os = "windows")]
mod windows_tray;
#[cfg(target_os = "windows")]
mod windows_wifi;

#[derive(Parser)]
#[command(name = "quickshare-desktop", about = "Quick Share for Ubuntu and Windows")]
struct Cli {
    #[command(subcommand)]
    command: Option<Commands>,
}

#[derive(Subcommand)]
enum Commands {
    /// Run background Quick Share daemon with OS system tray (default)
    Daemon,
    /// Send files to a nearby Quick Share device
    Send {
        /// Target device name or 4-char endpoint ID (optional if only one peer is found)
        #[arg(long)]
        to: Option<String>,
        /// Direct peer socket address (e.g. 10.42.0.25:53601) when mDNS is blocked across subnets
        #[arg(long)]
        addr: Option<String>,
        /// Bluetooth MAC address (e.g. AA:BB:CC:DD:EE:FF) for no-Wi-Fi RFCOMM transfer
        #[arg(long)]
        bt: Option<String>,
        /// Send a text snippet or URL instead of files
        #[arg(long)]
        text: Option<String>,
        /// Open the graphical Quick Share Send Sheet to pick a device
        #[arg(long)]
        gui: bool,
        /// Files to send
        files: Vec<PathBuf>,
    },
    /// Install OS shell integration (Ubuntu Nautilus script / Windows Explorer right-click)
    InstallIntegration,
    /// Remove OS shell integration (Windows Explorer right-click)
    UninstallIntegration,
    /// Print current Quick Share configuration and status
    Status,
    /// Sign in with a Google account (enables Contacts-only visibility)
    Login {
        /// Google Desktop OAuth Client ID (or set GOOGLE_CLIENT_ID)
        #[arg(long, env = "GOOGLE_CLIENT_ID")]
        client_id: Option<String>,
        /// Optional Google OAuth Client Secret (or set GOOGLE_CLIENT_SECRET)
        #[arg(long, env = "GOOGLE_CLIENT_SECRET")]
        client_secret: Option<String>,
    },
    /// Sign out of the linked Google account
    Logout,
    /// Set Quick Share visibility mode
    Visibility {
        #[arg(value_enum)]
        mode: VisibilityArg,
    },
    /// Rename this device for Quick Share discovery
    Rename {
        /// New device name (leave empty to reset to system hostname)
        name: Option<String>,
    },
    /// Set the receiving folder for incoming Quick Share files
    DownloadDir {
        /// Directory path where received files are saved
        path: PathBuf,
    },
    /// Check required and optional Quick Share system dependencies
    Doctor,
    /// Open the Quick Share desktop window
    Dashboard,
    /// Scan for nearby Quick Share devices
    Discover {
        /// Output discovered devices as JSON
        #[arg(long)]
        json: bool,
    },
    /// Start or stop the Ethernet-to-Wi-Fi SoftAP hotspot for no-Wi-Fi transfers
    Hotspot {
        #[arg(value_enum)]
        action: HotspotAction,
    },
    /// Internal: show native Rust incoming transfer prompt
    #[command(hide = true)]
    UiPrompt {
        #[arg(long)]
        payload: String,
    },
    /// Internal: show native Rust device send sheet
    #[command(hide = true)]
    UiSendSheet {
        #[arg(long)]
        payload: String,
    },
}

#[derive(Clone, ValueEnum)]
enum HotspotAction {
    Start,
    Stop,
}

#[derive(Clone, ValueEnum)]
enum VisibilityArg {
    Everyone,
    Everyone10m,
    Contacts,
    Hidden,
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info".into()),
        )
        .init();

    let cli = Cli::parse();
    match cli.command.unwrap_or(Commands::Daemon) {
        Commands::Daemon => run_daemon().await,
        Commands::Send {
            to,
            addr,
            bt,
            text,
            gui,
            files,
        } => run_send(to, addr, bt, text, gui, files).await,
        Commands::InstallIntegration => install_os_integration(),
        Commands::UninstallIntegration => uninstall_os_integration(),
        Commands::Status => {
            let cfg = QuickShareConfig::load_or_default()?;
            println!("{}", serde_json::to_string_pretty(&cfg)?);
            Ok(())
        }
        Commands::Login {
            client_id,
            client_secret,
        } => run_login(client_id, client_secret).await,
        Commands::Logout => run_logout(),
        Commands::Visibility { mode } => run_set_visibility(mode),
        Commands::Rename { name } => {
            let mut cfg = QuickShareConfig::load_or_default()?;
            cfg.device_name = name
                .map(|n| n.trim().to_string())
                .filter(|n| !n.is_empty())
                .unwrap_or_else(quickshare_core::config::detect_system_device_name);
            cfg.save()?;
            println!("Quick Share device name set to {}", cfg.device_name);
            Ok(())
        }
        Commands::DownloadDir { path } => {
            std::fs::create_dir_all(&path)?;
            let mut cfg = QuickShareConfig::load_or_default()?;
            cfg.download_dir = path.clone();
            cfg.save()?;
            println!("Quick Share receiving folder set to {}", cfg.download_dir.display());
            Ok(())
        }
        Commands::Doctor => {
            let cfg = QuickShareConfig::load_or_default()?;
            let report = health::check_system_health(&cfg).await;
            println!("{}", report.format_summary());
            Ok(())
        }
        Commands::Dashboard => {
            let Ok(_single_instance_guard) = std::net::TcpListener::bind("127.0.0.1:47621") else {
                return Ok(());
            };
            let cfg = QuickShareConfig::load_or_default()?;
            let payload = build_dashboard_payload(&cfg).await;
            let exe = std::env::current_exe()
                .map(|p| p.display().to_string())
                .unwrap_or_default();
            ui::run_dashboard(payload, exe);
            Ok(())
        }
        Commands::Discover { json } => run_discover(json).await,
        Commands::Hotspot { action } => run_hotspot(action).await,
        Commands::UiPrompt { payload } => {
            let parsed: ui::AcceptPromptPayload = serde_json::from_str(&payload)?;
            let accepted = ui::run_accept_prompt(parsed);
            std::process::exit(if accepted { 0 } else { 1 });
        }
        Commands::UiSendSheet { payload } => {
            #[derive(serde::Deserialize)]
            struct SendPayload {
                file_count: usize,
                wifi_peers: Vec<DiscoveredDevice>,
                bt_peers: Vec<(String, String)>,
            }
            let parsed: SendPayload = serde_json::from_str(&payload)?;
            match ui::run_send_sheet(parsed.file_count, &parsed.wifi_peers, &parsed.bt_peers) {
                ui::SendModalResult::SelectedWifi(dev) => {
                    println!("wifi:{}", dev.endpoint_id);
                    std::process::exit(0);
                }
                ui::SendModalResult::SelectedBluetooth { address, .. } => {
                    println!("bt:{address}");
                    std::process::exit(0);
                }
                ui::SendModalResult::Rescan => std::process::exit(2),
                ui::SendModalResult::Cancel => std::process::exit(1),
            }
        }
    }
}

async fn run_daemon() -> Result<()> {
    let config = QuickShareConfig::load_or_default()?;
    let startup_report = health::check_system_health(&config).await;
    health::log_health_report(&startup_report);
    #[cfg(target_os = "linux")]
    if !startup_report.bluetooth_on {
        linux_tray::notify(
            "Quick Share",
            "Bluetooth is off — kindly turn on Bluetooth for cross-network discovery.",
        );
    }

    let config_arc = Arc::new(Mutex::new(config.clone()));

    let (prompt_tx, mut prompt_rx) = mpsc::channel::<IncomingTransferPrompt>(16);
    let (event_tx, mut event_rx) = mpsc::channel::<TransferEvent>(32);

    let port = start_receiver(config.clone(), prompt_tx.clone(), event_tx.clone()).await?;
    if let Some(cfg_dir) = QuickShareConfig::config_path().parent() {
        let _ = quickshare_core::airdrop::ensure_airdrop_tls_identity(cfg_dir).await;
    }
    let airdrop_port =
        quickshare_core::start_airdrop_receiver(config.clone(), prompt_tx.clone(), event_tx.clone())
            .await?;

    let mut discovery = DiscoveryManager::new()?;
    discovery.update_advertising(&config, port)?;
    if let Err(err) = discovery.update_airdrop_advertising(&config, airdrop_port) {
        warn!(?err, "AirDrop mDNS advertising unavailable");
    }

    let (disc_tx, mut disc_rx) = mpsc::channel::<DiscoveryEvent>(64);
    discovery.start_browsing(config.endpoint_id.clone(), disc_tx)?;

    let discovery_arc = Arc::new(Mutex::new(discovery));
    let peers_arc: Arc<Mutex<HashMap<String, DiscoveredDevice>>> = Arc::new(Mutex::new(HashMap::new()));

    #[cfg(target_os = "linux")]
    {
        linux_tray::ensure_desktop_integration();
        let _ = linux_tray::install_default_file_manager_integration();
    }

    #[cfg(target_os = "linux")]
    let _l2cap_guard = match linux_ble::start_l2cap_coc_server() {
        Ok((psm, fd)) => {
            info!(psm, "Quick Share BLE L2CAP CoC listener ready");
            Some(fd)
        }
        Err(err) => {
            warn!(?err, "BLE L2CAP CoC listener unavailable");
            None
        }
    };

    #[cfg(target_os = "linux")]
    let mut direct_wifi = linux_wifi::LinuxDirectWifi::new();
    #[cfg(target_os = "linux")]
    let mut hotspot_active = false;

    #[cfg(target_os = "linux")]
    let ble_arc = {
        let mut ble = linux_ble::BleAdvertiser::new().await.ok();
        if let Some(ref mut b) = ble {
            if let Err(err) = b
                .set_advertising(
                    config.visibility != Visibility::Hidden,
                    &config.endpoint_id,
                    &config.device_name,
                )
                .await
            {
                warn!(?err, "BLE 0xFEF3 advertising unavailable");
            }
        }
        Arc::new(tokio::sync::Mutex::new(ble))
    };

    #[cfg(target_os = "linux")]
    let bt_conn = {
        let (bt_tx, mut bt_rx) = mpsc::unbounded_channel::<linux_bt::BtEvent>();
        let conn = match linux_bt::start_rfcomm_profile(bt_tx).await {
            Ok(c) => Some(c),
            Err(err) => {
                warn!(?err, "Bluetooth RFCOMM Profile1 unavailable");
                None
            }
        };
        let bt_cfg = config_arc.clone();
        let bt_prompt_tx = prompt_tx.clone();
        let bt_event_tx = event_tx.clone();
        tokio::spawn(async move {
            while let Some(ev) = bt_rx.recv().await {
                if let linux_bt::BtEvent::IncomingRfcomm { device_path, fd } = ev {
                    info!(%device_path, "Accepted incoming Quick Share RFCOMM channel; starting transfer session");
                    let std_stream = std::os::unix::net::UnixStream::from(fd);
                    if std_stream.set_nonblocking(true).is_ok()
                        && let Ok(tokio_stream) = tokio::net::UnixStream::from_std(std_stream)
                    {
                        let cfg = bt_cfg.lock().unwrap().clone();
                        let p_tx = bt_prompt_tx.clone();
                        let e_tx = bt_event_tx.clone();
                        tokio::spawn(async move {
                            if let Err(err) =
                                handle_incoming_stream(tokio_stream, cfg, p_tx, e_tx.clone()).await
                            {
                                warn!(?err, "RFCOMM transfer session ended with error");
                                let _ = e_tx.send(TransferEvent::Error(err.to_string())).await;
                            }
                        });
                    }
                }
            }
        });
        Arc::new(conn)
    };

    #[cfg(target_os = "linux")]
    let (tray_cmd_tx, mut tray_cmd_rx) = mpsc::unbounded_channel::<linux_tray::TrayCommand>();
    #[cfg(not(target_os = "linux"))]
    let (_tray_cmd_tx, mut tray_cmd_rx) = mpsc::unbounded_channel::<()>();
    #[cfg(target_os = "linux")]
    let tray_handle = linux_tray::spawn_tray(config_arc.clone(), tray_cmd_tx).await;
    #[cfg(target_os = "windows")]
    {
        let win_cfg = config_arc.clone();
        let win_disc = discovery_arc.clone();
        let rt = tokio::runtime::Handle::current();
        let win_wifi = Arc::new(tokio::sync::Mutex::new((
            windows_wifi::WindowsDirectWifi::new(),
            false,
        )));
        std::thread::spawn(move || {
            let _ = windows_tray::run_windows_tray(win_cfg.clone(), move |ev| match ev {
                windows_tray::WinTrayEvent::SetVisibility(vis) => {
                    let mut cfg = win_cfg.lock().unwrap();
                    if cfg.set_visibility(vis).is_ok() {
                        let _ = cfg.save();
                        let _ = win_disc.lock().unwrap().update_advertising(&cfg, port);
                    }
                }
                windows_tray::WinTrayEvent::OpenDownloads => {
                    let dir = win_cfg.lock().unwrap().download_dir.clone();
                    let _ = std::fs::create_dir_all(&dir);
                    let _ = std::process::Command::new("explorer").arg(&dir).spawn();
                }
                windows_tray::WinTrayEvent::ToggleHotspot => {
                    let eid = win_cfg.lock().unwrap().endpoint_id.clone();
                    let wifi_arc = win_wifi.clone();
                    rt.spawn(async move {
                        let mut guard = wifi_arc.lock().await;
                        if guard.1 {
                            guard.0.teardown().await;
                            guard.1 = false;
                        } else if guard.0.start_hotspot(&eid, port).await.is_ok() {
                            guard.1 = true;
                        }
                    });
                }
                windows_tray::WinTrayEvent::InstallContextMenu => {
                    let _ = windows_shell::install_context_menu();
                }
                windows_tray::WinTrayEvent::SignOutGoogle => {
                    let mut cfg = win_cfg.lock().unwrap();
                    cfg.google_account = None;
                    cfg.trusted_contacts.clear();
                    let _ = cfg.save();
                }
                windows_tray::WinTrayEvent::SignInGoogle => {}
                windows_tray::WinTrayEvent::Quit => {
                    let wifi_arc = win_wifi.clone();
                    rt.block_on(async {
                        let mut guard = wifi_arc.lock().await;
                        if guard.1 {
                            guard.0.teardown().await;
                        }
                    });
                    std::process::exit(0);
                }
            });
        });
    }

    let peers_for_disc = peers_arc.clone();
    tokio::spawn(async move {
        while let Some(ev) = disc_rx.recv().await {
            match ev {
                DiscoveryEvent::Found(dev) => {
                    let is_new = {
                        let mut map = peers_for_disc.lock().unwrap();
                        let prev = map.insert(dev.endpoint_id.clone(), dev.clone());
                        prev.is_none()
                    };
                    if is_new {
                        info!(name = %dev.device_name, id = %dev.endpoint_id, port = dev.port, "Nearby device found");
                    }
                }
                DiscoveryEvent::Lost(fullname) => {
                    peers_for_disc.lock().unwrap().retain(|_, v| v.fullname != fullname);
                    info!(%fullname, "Nearby device lost");
                }
            }
        }
    });

    tokio::spawn(async move {
        while let Some(ev) = event_rx.recv().await {
            match ev {
                TransferEvent::IncomingCompleted {
                    sender_name,
                    saved_paths,
                } => {
                    let names: Vec<String> = saved_paths
                        .iter()
                        .filter_map(|p| p.file_name().map(|n| n.to_string_lossy().to_string()))
                        .collect();
                    info!(%sender_name, ?names, "Incoming transfer saved");
                    #[cfg(target_os = "linux")]
                    {
                        let body = if names.len() == 1 {
                            format!("Saved {} from {sender_name}", names[0])
                        } else {
                            format!("Saved {} files from {sender_name}", saved_paths.len())
                        };
                        linux_tray::notify("Quick Share received", &body);
                    }
                }
                TransferEvent::IncomingDeclined { sender_name } => {
                    info!(%sender_name, "Declined incoming transfer");
                }
                TransferEvent::OutgoingProgress {
                    file_name,
                    bytes_sent,
                    total_bytes,
                } => {
                    if total_bytes > 0 && bytes_sent >= total_bytes {
                        info!(%file_name, total_bytes, "Finished sending file");
                    }
                }
                TransferEvent::OutgoingCompleted {
                    target_name,
                    file_count,
                } => {
                    info!(%target_name, file_count, "Outgoing transfer completed");
                }
                TransferEvent::Error(err) => {
                    warn!(%err, "Transfer error");
                }
            }
        }
    });

    info!(
        device = %config.device_name,
        endpoint_id = %config.endpoint_id,
        visibility = ?config.visibility,
        port,
        "Quick Share daemon running"
    );

    let mut expiry_tick = tokio::time::interval(Duration::from_secs(5));
    let mut health_tick = tokio::time::interval(Duration::from_secs(15));
    let mut config_tick = tokio::time::interval(Duration::from_secs(2));
    let config_path = QuickShareConfig::config_path();
    let mut last_config_mtime = std::fs::metadata(&config_path)
        .ok()
        .and_then(|m| m.modified().ok());
    let mut warned_bt_off = !startup_report.bluetooth_on;
    let mut warned_wifi_unavail = false;

    loop {
        tokio::select! {
            _ = config_tick.tick() => {
                let current_mtime = std::fs::metadata(&config_path)
                    .ok()
                    .and_then(|m| m.modified().ok());
                if current_mtime.is_some() && current_mtime != last_config_mtime {
                    last_config_mtime = current_mtime;
                    if let Ok(reloaded) = QuickShareConfig::load_or_default() {
                        let changed = {
                            let mut cfg = config_arc.lock().unwrap();
                            let diff = cfg.device_name != reloaded.device_name
                                || cfg.visibility != reloaded.visibility
                                || cfg.google_account.as_ref().map(|a| &a.email)
                                    != reloaded.google_account.as_ref().map(|a| &a.email);
                            *cfg = reloaded.clone();
                            diff
                        };
                        if changed {
                            info!(
                                device = %reloaded.device_name,
                                visibility = ?reloaded.visibility,
                                "Reloaded updated Quick Share configuration"
                            );
                            if let Err(err) = discovery_arc.lock().unwrap().update_advertising(&reloaded, port) {
                                warn!(?err, "Failed to update mDNS after config reload");
                            }
                            #[cfg(target_os = "linux")]
                            {
                                if let Some(ref mut ble) = *ble_arc.lock().await {
                                    let _ = ble
                                        .set_advertising(
                                            reloaded.visibility != Visibility::Hidden,
                                            &reloaded.endpoint_id,
                                            &reloaded.device_name,
                                        )
                                        .await;
                                }
                                if let Some(ref handle) = tray_handle {
                                    handle.update(|_| {}).await;
                                }
                            }
                        }
                    }
                }
            }
            _ = health_tick.tick() => {
                let cfg_snap = config_arc.lock().unwrap().clone();
                let report = health::check_system_health(&cfg_snap).await;
                if !report.bluetooth_on && !warned_bt_off {
                    warned_bt_off = true;
                    warn!("Background check: Bluetooth is off");
                    #[cfg(target_os = "linux")]
                    linux_tray::notify(
                        "Quick Share",
                        "Bluetooth is off — kindly turn on Bluetooth.",
                    );
                } else if report.bluetooth_on && warned_bt_off {
                    warned_bt_off = false;
                    info!("Background check: Bluetooth restored");
                }
                if !report.wifi_available && !report.network_available && !warned_wifi_unavail {
                    warned_wifi_unavail = true;
                    warn!("Background check: Wi-Fi and network are unavailable");
                    #[cfg(target_os = "linux")]
                    linux_tray::notify(
                        "Quick Share",
                        "Wi-Fi is not available and no network connection was found.",
                    );
                } else if (report.wifi_available || report.network_available) && warned_wifi_unavail {
                    warned_wifi_unavail = false;
                }
            }
            _ = expiry_tick.tick() => {
                let expired_to = {
                    let mut cfg = config_arc.lock().unwrap();
                    let reverted = cfg.check_everyone_expiry();
                    if reverted.is_some() {
                        let _ = cfg.save();
                    }
                    reverted.map(|v| (v, cfg.clone()))
                };
                if let Some((new_vis, updated_cfg)) = expired_to {
                    info!(?new_vis, "10-minute Everyone visibility expired; reverted");
                    let _ = discovery_arc.lock().unwrap().update_advertising(&updated_cfg, port);
                    #[cfg(target_os = "linux")]
                    {
                        if let Some(ref mut ble) = *ble_arc.lock().await {
                            let _ = ble
                                .set_advertising(
                                    new_vis != Visibility::Hidden,
                                    &updated_cfg.endpoint_id,
                                    &updated_cfg.device_name,
                                )
                                .await;
                        }
                        if let Some(ref handle) = tray_handle {
                            handle.update(|_| {}).await;
                        }
                        linux_tray::notify(
                            "Quick Share",
                            &format!("10-minute visibility expired; reverted to {}", new_vis.label()),
                        );
                    }
                }
            }
            Some(prompt) = prompt_rx.recv() => {
                info!(
                    sender = %prompt.sender_name,
                    pin = %prompt.pin_code,
                    files = prompt.files.len(),
                    "Incoming transfer request; prompting user"
                );
                tokio::spawn(async move {
                    let sender = prompt.sender_name.clone();
                    let pin = prompt.pin_code.clone();
                    let files = prompt.files.clone();
                    let accepted = tokio::task::spawn_blocking(move || {
                        #[cfg(target_os = "linux")]
                        {
                            linux_tray::prompt_accept_transfer(&sender, &pin, &files)
                        }
                        #[cfg(target_os = "windows")]
                        {
                            windows_tray::prompt_accept_transfer(&sender, &pin, &files)
                        }
                        #[cfg(not(any(target_os = "linux", target_os = "windows")))]
                        {
                            let _ = (sender, pin, files);
                            false
                        }
                    })
                    .await
                    .unwrap_or(false);
                    let _ = prompt.decision_tx.send(accepted);
                });
            }
            Some(cmd) = recv_linux_cmd(&mut tray_cmd_rx) => {
                #[cfg(not(target_os = "linux"))]
                let _ = cmd;
                #[cfg(target_os = "linux")]
                match cmd {
                    linux_tray::TrayCommand::SetVisibility(vis) => {
                        let res = {
                            let mut cfg = config_arc.lock().unwrap();
                            let r = cfg.set_visibility(vis);
                            if r.is_ok() {
                                let _ = cfg.save();
                            }
                            r.map(|_| cfg.clone())
                        };
                        match res {
                            Ok(updated) => {
                                if let Err(err) = discovery_arc.lock().unwrap().update_advertising(&updated, port) {
                                    warn!(?err, "Failed to update mDNS visibility");
                                }
                                if let Some(ref mut ble) = *ble_arc.lock().await {
                                    if let Err(err) = ble
                                        .set_advertising(
                                            updated.visibility != Visibility::Hidden,
                                            &updated.endpoint_id,
                                            &updated.device_name,
                                        )
                                        .await
                                    {
                                        warn!(?err, "Failed to update BLE visibility");
                                    }
                                }
                                if let Some(ref handle) = tray_handle {
                                    handle.update(|_| {}).await;
                                }
                            }
                            Err(err) => {
                                linux_tray::notify("Quick Share", &err.to_string());
                            }
                        }
                    }
                    linux_tray::TrayCommand::SendFiles => {
                        let cfg_snap = config_arc.lock().unwrap().clone();
                        let peers_ref = peers_arc.clone();
                        let bt_ref = bt_conn.clone();
                        let ev_tx = event_tx.clone();
                        tokio::spawn(async move {
                            let files = tokio::task::spawn_blocking(linux_tray::pick_files_to_send)
                                .await
                                .unwrap_or_default();
                            if files.is_empty() {
                                return;
                            }

                            loop {
                                // Best-effort ensure Wi-Fi & Bluetooth radios are enabled, never failing if unavailable.
                                let _ = tokio::process::Command::new("nmcli")
                                    .args(["radio", "wifi", "on"])
                                    .output()
                                    .await;

                                // Probe mDNS peers so stale/refused entries (e.g., closed ports) are filtered out.
                                let raw_wifi: Vec<DiscoveredDevice> =
                                    peers_ref.lock().unwrap().values().cloned().collect();
                                let mut reachable_wifi = Vec::new();
                                for peer in raw_wifi {
                                    if is_peer_tcp_reachable(&peer).await {
                                        reachable_wifi.push(peer);
                                    }
                                }

                                let bt_peers = if let Some(ref conn) = *bt_ref {
                                    linux_bt::scan_bluetooth_peers(conn).await
                                } else {
                                    Vec::new()
                                };

                                let file_count = files.len();
                                let w_clone = reachable_wifi.clone();
                                let b_clone = bt_peers.clone();
                                let action = tokio::task::spawn_blocking(move || {
                                    linux_tray::show_send_modal(file_count, &w_clone, &b_clone)
                                })
                                .await
                                .unwrap_or(linux_tray::SendModalAction::Cancel);

                                match action {
                                    linux_tray::SendModalAction::Rescan => continue,
                                    linux_tray::SendModalAction::Cancel => break,
                                    linux_tray::SendModalAction::SelectedWifi(target) => {
                                        match send_files(&cfg_snap, &target, &files, Some(ev_tx)).await {
                                            Ok(()) => linux_tray::notify(
                                                "Quick Share",
                                                &format!("Sent {} file(s) to {}", files.len(), target.device_name),
                                            ),
                                            Err(err) => linux_tray::notify(
                                                "Quick Share send failed",
                                                &err.to_string(),
                                            ),
                                        }
                                        break;
                                    }
                                    linux_tray::SendModalAction::SelectedBluetooth { name, .. } => {
                                        linux_tray::notify(
                                            "Quick Share",
                                            &format!("Discovered {name} over Bluetooth; connect Wi-Fi or open Quick Share on {name} to complete transfer."),
                                        );
                                        break;
                                    }
                                }
                            }
                        });
                    }
                    linux_tray::TrayCommand::SignInGoogle => {
                        let client_id = config_arc.lock().unwrap().google_client_id.clone()
                            .or_else(|| std::env::var("GOOGLE_CLIENT_ID").ok());
                        match client_id {
                            Some(cid) => {
                                let cfg_clone = config_arc.clone();
                                let tray_clone = tray_handle.clone();
                                tokio::spawn(async move {
                                    match sign_in_with_google(&cid, None).await {
                                        Ok(acc) => {
                                            let email = acc.email.clone();
                                            let contacts = fetch_trusted_contacts(&acc).await.unwrap_or_default();
                                            {
                                                let mut cfg = cfg_clone.lock().unwrap();
                                                cfg.google_account = Some(acc);
                                                cfg.trusted_contacts = contacts;
                                                let _ = cfg.set_visibility(Visibility::Contacts);
                                                let _ = cfg.save();
                                            }
                                            if let Some(ref h) = tray_clone {
                                                h.update(|_| {}).await;
                                            }
                                            linux_tray::notify("Quick Share", &format!("Signed in as {email}"));
                                        }
                                        Err(err) => {
                                            linux_tray::notify("Quick Share sign-in failed", &err.to_string());
                                        }
                                    }
                                });
                            }
                            None => {
                                linux_tray::notify(
                                    "Google Sign-In",
                                    "Set GOOGLE_CLIENT_ID or run `quickshare-desktop login --client-id <ID>`",
                                );
                            }
                        }
                    }
                    linux_tray::TrayCommand::SignOutGoogle => {
                        let updated = {
                            let mut cfg = config_arc.lock().unwrap();
                            cfg.google_account = None;
                            cfg.trusted_contacts.clear();
                            if cfg.visibility == Visibility::Contacts {
                                let _ = cfg.set_visibility(Visibility::Hidden);
                            }
                            let _ = cfg.save();
                            cfg.clone()
                        };
                        let _ = discovery_arc.lock().unwrap().update_advertising(&updated, port);
                        if let Some(ref handle) = tray_handle {
                            handle.update(|_| {}).await;
                        }
                    }
                    linux_tray::TrayCommand::ToggleHotspot => {
                        if hotspot_active {
                            direct_wifi.teardown().await;
                            hotspot_active = false;
                            linux_tray::notify("Quick Share", "Stopped Ethernet → Wi-Fi Hotspot");
                        } else {
                            let eid = config_arc.lock().unwrap().endpoint_id.clone();
                            match direct_wifi.start_hotspot(&eid, port).await {
                                Ok(link) => {
                                    hotspot_active = true;
                                    linux_tray::notify(
                                        "Quick Share Hotspot Active",
                                        &format!("SSID: {}  •  Password: {}", link.ssid, link.password),
                                    );
                                }
                                Err(err) => {
                                    linux_tray::notify("Hotspot Failed", &err.to_string());
                                }
                            }
                        }
                    }
                    linux_tray::TrayCommand::OpenDashboard | linux_tray::TrayCommand::CheckHealth => {
                        if let Ok(exe) = std::env::current_exe() {
                            let _ = std::process::Command::new(exe).arg("dashboard").spawn();
                        }
                    }
                    linux_tray::TrayCommand::OpenDownloads => {
                        let dir = config_arc.lock().unwrap().download_dir.clone();
                        let _ = std::fs::create_dir_all(&dir);
                        let _ = std::process::Command::new("xdg-open").arg(&dir).spawn();
                    }
                    linux_tray::TrayCommand::Quit => {
                        info!("Quit requested from tray");
                        break;
                    }
                }
            }
            _ = tokio::signal::ctrl_c() => {
                info!("Shutting down Quick Share daemon");
                #[cfg(target_os = "linux")]
                direct_wifi.teardown().await;
                break;
            }
        }
    }

    #[cfg(target_os = "linux")]
    direct_wifi.teardown().await;

    Ok(())
}

async fn build_dashboard_payload(cfg_snap: &QuickShareConfig) -> ui::DashboardPayload {
    let report = health::check_system_health(cfg_snap).await;
    let health = report
        .items
        .iter()
        .map(|item| ui::HealthUiItem {
            name: item.name.to_string(),
            priority: match item.requirement {
                health::Requirement::Required => "Required".to_string(),
                health::Requirement::Optional => "Optional".to_string(),
            },
            ok: item.ok,
            detail: item.detail.clone(),
        })
        .collect();
    let mut recent_entries: Vec<(std::time::SystemTime, String, PathBuf, u64)> =
        std::fs::read_dir(&cfg_snap.download_dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                let meta = e.metadata().ok()?;
                if !meta.is_file() {
                    return None;
                }
                let mtime = meta.modified().unwrap_or(std::time::UNIX_EPOCH);
                Some((
                    mtime,
                    e.file_name().to_string_lossy().to_string(),
                    e.path(),
                    meta.len(),
                ))
            })
            .collect();
    recent_entries.sort_by(|a, b| b.0.cmp(&a.0));
    let recent_files = recent_entries
        .into_iter()
        .take(25)
        .map(|(mtime, name, path, size)| {
            let modified = mtime
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            ui::RecentFileItem {
                name,
                path: path.display().to_string(),
                size,
                modified,
            }
        })
        .collect();
    let vis = serde_json::to_value(cfg_snap.visibility)
        .ok()
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_else(|| "everyone".to_string());
    ui::DashboardPayload {
        device_name: cfg_snap.device_name.clone(),
        endpoint_id: cfg_snap.endpoint_id.clone(),
        visibility: vis,
        google_email: cfg_snap.google_account.as_ref().map(|a| a.email.clone()),
        has_client_id: cfg_snap.google_client_id.is_some()
            || std::env::var("GOOGLE_CLIENT_ID").is_ok(),
        download_dir: cfg_snap.download_dir.display().to_string(),
        recent_files,
        health,
    }
}

#[cfg(target_os = "linux")]
async fn is_peer_tcp_reachable(peer: &DiscoveredDevice) -> bool {
    for addr in peer.addresses.iter().filter(|ip| ip.is_ipv4()) {
        if tokio::time::timeout(
            Duration::from_millis(350),
            tokio::net::TcpStream::connect((*addr, peer.port)),
        )
        .await
        .is_ok_and(|r| r.is_ok())
        {
            return true;
        }
    }
    false
}

#[cfg(target_os = "linux")]
async fn recv_linux_cmd(
    rx: &mut mpsc::UnboundedReceiver<linux_tray::TrayCommand>,
) -> Option<linux_tray::TrayCommand> {
    rx.recv().await
}

#[cfg(not(target_os = "linux"))]
async fn recv_linux_cmd(_rx: &mut mpsc::UnboundedReceiver<()>) -> Option<()> {
    std::future::pending().await
}

fn expand_send_paths(inputs: &[PathBuf]) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack: Vec<PathBuf> = inputs.iter().rev().cloned().collect();
    while let Some(path) = stack.pop() {
        if path.is_file() {
            out.push(path);
        } else if path.is_dir()
            && let Ok(entries) = std::fs::read_dir(&path)
        {
            let mut children: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
            children.sort();
            for child in children.into_iter().rev() {
                stack.push(child);
            }
        }
    }
    out
}

async fn run_send(
    to: Option<String>,
    addr: Option<String>,
    bt: Option<String>,
    text: Option<String>,
    gui: bool,
    files: Vec<PathBuf>,
) -> Result<()> {
    let config = QuickShareConfig::load_or_default()?;
    let files = expand_send_paths(&files);
    if files.is_empty() && text.is_none() {
        anyhow::bail!("no files or --text provided to send");
    }

    #[cfg(target_os = "linux")]
    if gui
        || (to.is_none()
            && addr.is_none()
            && bt.is_none()
            && text.is_none()
            && !std::io::IsTerminal::is_terminal(&std::io::stdin()))
    {
        return run_send_gui(&config, &files).await;
    }

    #[cfg(target_os = "linux")]
    if let Some(bt_addr) = bt {
        println!("Connecting over Bluetooth RFCOMM to {bt_addr}...");
        let stream = linux_bt::connect_rfcomm_peer(&bt_addr).await?;
        quickshare_core::send_files_over_stream(&config, &bt_addr, stream, &files, None).await?;
        println!("Bluetooth transfer complete.");
        return Ok(());
    }
    #[cfg(not(target_os = "linux"))]
    let _ = (bt, gui);

    if let Some(addr_str) = addr {
        let sock: std::net::SocketAddr = addr_str
            .parse()
            .with_context(|| format!("invalid --addr '{addr_str}', expected IP:PORT"))?;
        let target = DiscoveredDevice {
            endpoint_id: "DIR0".to_string(),
            device_name: sock.to_string(),
            device_type: quickshare_core::DeviceType::Unknown,
            addresses: vec![sock.ip()],
            port: sock.port(),
            fullname: "direct".to_string(),
        };
        println!("Sending {} file(s) directly to {sock}...", files.len());
        send_files(&config, &target, &files, None).await?;
        println!("Transfer complete.");
        return Ok(());
    }

    let discovery = DiscoveryManager::new()?;
    let (disc_tx, mut disc_rx) = mpsc::channel::<DiscoveryEvent>(64);
    discovery.start_browsing(config.endpoint_id.clone(), disc_tx)?;

    println!("Scanning for nearby Quick Share devices (3s)...");
    let mut peers: HashMap<String, DiscoveredDevice> = HashMap::new();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(3);

    while tokio::time::Instant::now() < deadline {
        match tokio::time::timeout(Duration::from_millis(250), disc_rx.recv()).await {
            Ok(Some(DiscoveryEvent::Found(dev))) => {
                peers.insert(dev.endpoint_id.clone(), dev);
            }
            Ok(Some(DiscoveryEvent::Lost(fullname))) => {
                peers.retain(|_, v| v.fullname != fullname);
            }
            _ => {}
        }
    }

    let target = if let Some(query) = to {
        let q = query.to_lowercase();
        peers
            .values()
            .find(|d| d.endpoint_id.to_lowercase() == q || d.device_name.to_lowercase().contains(&q))
            .cloned()
            .with_context(|| format!("no matching device found for '{query}'"))?
    } else if peers.len() == 1 {
        peers.values().next().unwrap().clone()
    } else if peers.is_empty() {
        anyhow::bail!("no nearby Quick Share devices discovered");
    } else {
        println!("Multiple devices found; re-run with --to <name|id>:");
        for d in peers.values() {
            println!("  {} ({})", d.device_name, d.endpoint_id);
        }
        return Ok(());
    };

    if let Some(txt) = text {
        println!("Sending text to {}...", target.device_name);
        quickshare_core::send_text(&config, &target, &txt).await?;
        println!("Text transfer complete.");
        return Ok(());
    }
    println!("Sending {} file(s) to {}...", files.len(), target.device_name);
    if target.fullname.ends_with("_airdrop._tcp.local.") {
        quickshare_core::send_files_airdrop(&config, &target, &files, None).await?;
    } else {
        send_files(&config, &target, &files, None).await?;
    }
    println!("Transfer complete.");
    Ok(())
}

async fn run_discover(json: bool) -> Result<()> {
    let config = QuickShareConfig::load_or_default()?;
    let discovery = DiscoveryManager::new()?;
    let (disc_tx, mut disc_rx) = mpsc::channel::<DiscoveryEvent>(64);
    discovery.start_browsing(config.endpoint_id.clone(), disc_tx)?;

    let mdns_fut = async {
        let mut peers: HashMap<String, DiscoveredDevice> = HashMap::new();
        let deadline = tokio::time::Instant::now() + Duration::from_millis(3000);
        while tokio::time::Instant::now() < deadline {
            match tokio::time::timeout(Duration::from_millis(200), disc_rx.recv()).await {
                Ok(Some(DiscoveryEvent::Found(dev))) => {
                    peers.insert(dev.endpoint_id.clone(), dev);
                }
                Ok(Some(DiscoveryEvent::Lost(fullname))) => {
                    peers.retain(|_, v| v.fullname != fullname);
                }
                _ => {}
            }
        }
        peers
    };

    #[cfg(target_os = "linux")]
    let bt_fut = async {
        if let Ok(conn) = zbus::Connection::system().await {
            linux_bt::scan_bluetooth_peers(&conn).await
        } else {
            Vec::new()
        }
    };
    #[cfg(not(target_os = "linux"))]
    let bt_fut = async { Vec::<(String, String)>::new() };

    let (peers, bt_peers) = tokio::join!(mdns_fut, bt_fut);

    let mut out = Vec::new();
    for peer in peers.values() {
        #[cfg(target_os = "linux")]
        let reachable = is_peer_tcp_reachable(peer).await;
        #[cfg(not(target_os = "linux"))]
        let reachable = true;
        if reachable {
            let transport = if peer.fullname.ends_with("_airdrop._tcp.local.") {
                "AirDrop"
            } else {
                "Wi-Fi"
            };
            out.push(serde_json::json!({
                "key": format!("wifi:{}", peer.endpoint_id),
                "id": peer.endpoint_id,
                "name": peer.device_name,
                "transport": transport,
            }));
        }
    }

    for (addr, name) in bt_peers {
        out.push(serde_json::json!({
            "key": format!("bt:{addr}"),
            "id": addr,
            "name": name,
            "transport": "Bluetooth LE",
        }));
    }

    if json {
        println!("{}", serde_json::json!({ "peers": out }));
    } else if out.is_empty() {
        println!("No nearby Quick Share devices found.");
    } else {
        for p in out {
            println!("{} [{}] ({})", p["name"], p["transport"], p["id"]);
        }
    }
    Ok(())
}

async fn run_hotspot(action: HotspotAction) -> Result<()> {
    let config = QuickShareConfig::load_or_default()?;
    #[cfg(target_os = "linux")]
    {
        match action {
            HotspotAction::Start => {
                let mut wifi = linux_wifi::LinuxDirectWifi::new();
                let link = wifi.start_hotspot(&config.endpoint_id, 0).await?;
                println!(
                    "{}",
                    serde_json::json!({
                        "ssid": link.ssid,
                        "password": link.password,
                        "gateway": link.gateway,
                    })
                );
            }
            HotspotAction::Stop => {
                let con_name = format!("QuickShare-Hotspot-{}", config.endpoint_id);
                let _ = tokio::process::Command::new("nmcli")
                    .args(["connection", "delete", &con_name])
                    .status()
                    .await;
                println!("{{\"stopped\":true}}");
            }
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (config, action);
        println!("{{\"error\":\"hotspot CLI only implemented on Linux\"}}");
    }
    Ok(())
}

#[cfg(target_os = "linux")]
async fn run_send_gui(config: &QuickShareConfig, files: &[PathBuf]) -> Result<()> {
    let discovery = DiscoveryManager::new()?;
    let (disc_tx, mut disc_rx) = mpsc::channel::<DiscoveryEvent>(64);
    discovery.start_browsing(config.endpoint_id.clone(), disc_tx)?;
    let bt_conn = zbus::Connection::system().await.ok();
    let mut peers: HashMap<String, DiscoveredDevice> = HashMap::new();

    loop {
        let deadline = tokio::time::Instant::now() + Duration::from_millis(2500);
        while tokio::time::Instant::now() < deadline {
            match tokio::time::timeout(Duration::from_millis(200), disc_rx.recv()).await {
                Ok(Some(DiscoveryEvent::Found(dev))) => {
                    peers.insert(dev.endpoint_id.clone(), dev);
                }
                Ok(Some(DiscoveryEvent::Lost(fullname))) => {
                    peers.retain(|_, v| v.fullname != fullname);
                }
                _ => {}
            }
        }

        let mut reachable_wifi = Vec::new();
        for peer in peers.values() {
            if is_peer_tcp_reachable(peer).await {
                reachable_wifi.push(peer.clone());
            }
        }
        let bt_peers = if let Some(ref conn) = bt_conn {
            linux_bt::scan_bluetooth_peers(conn).await
        } else {
            Vec::new()
        };

        let file_count = files.len();
        let w_clone = reachable_wifi.clone();
        let b_clone = bt_peers.clone();
        let action = tokio::task::spawn_blocking(move || {
            linux_tray::show_send_modal(file_count, &w_clone, &b_clone)
        })
        .await
        .unwrap_or(linux_tray::SendModalAction::Cancel);

        match action {
            linux_tray::SendModalAction::Rescan => continue,
            linux_tray::SendModalAction::Cancel => return Ok(()),
            linux_tray::SendModalAction::SelectedWifi(target) => {
                match send_files(config, &target, files, None).await {
                    Ok(()) => linux_tray::notify(
                        "Quick Share",
                        &format!("Sent {} file(s) to {}", files.len(), target.device_name),
                    ),
                    Err(err) => {
                        linux_tray::notify("Quick Share send failed", &err.to_string());
                        return Err(err);
                    }
                }
                return Ok(());
            }
            linux_tray::SendModalAction::SelectedBluetooth { name, .. } => {
                linux_tray::notify(
                    "Quick Share",
                    &format!("Discovered {name} over Bluetooth; connect Wi-Fi or open Quick Share on {name} to complete transfer."),
                );
                return Ok(());
            }
        }
    }
}

fn install_os_integration() -> Result<()> {
    #[cfg(target_os = "linux")]
    {
        let path = linux_tray::install_default_file_manager_integration()?;
        println!("Installed default file manager right-click script: {}", path.display());
        Ok(())
    }
    #[cfg(target_os = "windows")]
    {
        windows_shell::install_context_menu()?;
        println!("Installed Windows Explorer right-click 'Send with Quick Share' menu.");
        Ok(())
    }
    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    {
        anyhow::bail!("OS integration is only implemented for Linux (Ubuntu) and Windows");
    }
}

fn uninstall_os_integration() -> Result<()> {
    #[cfg(target_os = "windows")]
    {
        windows_shell::uninstall_context_menu()?;
        println!("Removed Windows Explorer right-click 'Send with Quick Share' menu.");
    }
    #[cfg(not(target_os = "windows"))]
    {
        println!("Nothing to uninstall on this OS.");
    }
    Ok(())
}

async fn run_login(client_id: Option<String>, client_secret: Option<String>) -> Result<()> {
    let mut cfg = QuickShareConfig::load_or_default()?;
    let cid = client_id
        .or_else(|| cfg.google_client_id.clone())
        .context("provide --client-id <ID> or set GOOGLE_CLIENT_ID")?;
    let account = sign_in_with_google(&cid, client_secret.as_deref()).await?;
    let contacts = fetch_trusted_contacts(&account).await.unwrap_or_default();
    println!("Signed in as {} ({} contacts synced)", account.email, contacts.len());
    cfg.google_client_id = Some(cid);
    cfg.google_account = Some(account);
    cfg.trusted_contacts = contacts;
    let _ = cfg.set_visibility(Visibility::Contacts);
    cfg.save()?;
    Ok(())
}

fn run_logout() -> Result<()> {
    let mut cfg = QuickShareConfig::load_or_default()?;
    cfg.google_account = None;
    cfg.trusted_contacts.clear();
    if cfg.visibility == Visibility::Contacts {
        cfg.set_visibility(Visibility::Hidden)?;
    }
    cfg.save()?;
    println!("Signed out of Google account.");
    Ok(())
}

fn run_set_visibility(mode: VisibilityArg) -> Result<()> {
    let mut cfg = QuickShareConfig::load_or_default()?;
    let vis = match mode {
        VisibilityArg::Everyone => Visibility::Everyone,
        VisibilityArg::Everyone10m => Visibility::EveryoneFor10Minutes,
        VisibilityArg::Contacts => Visibility::Contacts,
        VisibilityArg::Hidden => Visibility::Hidden,
    };
    cfg.set_visibility(vis)?;
    cfg.save()?;
    println!("Quick Share visibility set to {}", vis.label());
    Ok(())
}
