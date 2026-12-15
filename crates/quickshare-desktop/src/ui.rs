use eframe::egui;
use quickshare_core::{DiscoveredDevice, FileOffer};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HealthUiItem {
    pub name: String,
    pub priority: String,
    pub ok: bool,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecentFileItem {
    pub name: String,
    pub path: String,
    pub size: u64,
    pub modified: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DashboardPayload {
    pub device_name: String,
    pub endpoint_id: String,
    pub visibility: String,
    pub google_email: Option<String>,
    pub has_client_id: bool,
    pub download_dir: String,
    pub recent_files: Vec<RecentFileItem>,
    pub health: Vec<HealthUiItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PeerUiItem {
    pub key: String,
    pub id: String,
    pub name: String,
    pub transport: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AcceptPromptPayload {
    pub sender: String,
    pub pin: String,
    pub files: Vec<FileOffer>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Page {
    Main,
    Send,
    History,
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HistoryFilter {
    All,
    Images,
    Docs,
    Other,
}

#[derive(Debug, Clone, Deserialize)]
struct HotspotInfo {
    ssid: String,
    password: String,
}

enum BgMsg {
    ScanDone(Vec<PeerUiItem>),
    SendDone { ok: bool, msg: String },
    HotspotDone { started: bool, info: Option<HotspotInfo>, err: Option<String> },
}

fn apply_material3_theme(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = egui::Color32::from_rgb(0x1f, 0x1f, 0x1f);
    visuals.window_fill = egui::Color32::from_rgb(0x1f, 0x1f, 0x1f);
    visuals.widgets.noninteractive.bg_fill = egui::Color32::from_rgb(0x2b, 0x2b, 0x2b);
    visuals.widgets.inactive.bg_fill = egui::Color32::from_rgb(0x30, 0x31, 0x34);
    visuals.widgets.hovered.bg_fill = egui::Color32::from_rgb(0x3c, 0x40, 0x43);
    visuals.widgets.active.bg_fill = egui::Color32::from_rgb(0x4a, 0x4e, 0x54);
    visuals.selection.bg_fill = egui::Color32::from_rgb(0xa8, 0xc7, 0xfa);
    visuals.selection.stroke = egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(0x06, 0x2e, 0x6f));
    visuals.override_text_color = Some(egui::Color32::from_rgb(0xe3, 0xe3, 0xe3));
    ctx.set_visuals(visuals);
}

fn draw_quickshare_logo(ui: &mut egui::Ui, size: f32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
    let p = ui.painter();
    let center = rect.center();
    let r = size * 0.48;
    p.circle_filled(center, r, egui::Color32::from_rgb(0x1a, 0x73, 0xe8));

    let white = egui::Color32::WHITE;
    let light = egui::Color32::from_rgb(0xd3, 0xe3, 0xfd);
    let stroke_w = (size * 0.08).max(1.8);
    // Top right-pointing arrow
    let y1 = center.y - size * 0.13;
    p.line_segment(
        [egui::pos2(center.x - size * 0.22, y1), egui::pos2(center.x + size * 0.20, y1)],
        egui::Stroke::new(stroke_w, white),
    );
    p.line_segment(
        [egui::pos2(center.x + size * 0.06, y1 - size * 0.12), egui::pos2(center.x + size * 0.22, y1)],
        egui::Stroke::new(stroke_w, white),
    );
    p.line_segment(
        [egui::pos2(center.x + size * 0.06, y1 + size * 0.12), egui::pos2(center.x + size * 0.22, y1)],
        egui::Stroke::new(stroke_w, white),
    );
    // Bottom left-pointing arrow
    let y2 = center.y + size * 0.13;
    p.line_segment(
        [egui::pos2(center.x - size * 0.20, y2), egui::pos2(center.x + size * 0.22, y2)],
        egui::Stroke::new(stroke_w, light),
    );
    p.line_segment(
        [egui::pos2(center.x - size * 0.06, y2 - size * 0.12), egui::pos2(center.x - size * 0.22, y2)],
        egui::Stroke::new(stroke_w, light),
    );
    p.line_segment(
        [egui::pos2(center.x - size * 0.06, y2 + size * 0.12), egui::pos2(center.x - size * 0.22, y2)],
        egui::Stroke::new(stroke_w, light),
    );
}

fn format_bytes(size: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let b = size as f64;
    if b >= GB {
        format!("{:.1} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.1} KB", b / KB)
    } else {
        format!("{size} B")
    }
}

fn file_badge(name: &str) -> (&'static str, egui::Color32, egui::Color32) {
    let ext = Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" | "heic" => (
            "IMG",
            egui::Color32::from_rgb(0x13, 0x3b, 0x26),
            egui::Color32::from_rgb(0x81, 0xc9, 0x95),
        ),
        "pdf" => (
            "PDF",
            egui::Color32::from_rgb(0x5c, 0x19, 0x19),
            egui::Color32::from_rgb(0xf2, 0x8b, 0x82),
        ),
        "doc" | "docx" | "txt" | "md" | "rtf" | "csv" | "xlsx" => (
            "DOC",
            egui::Color32::from_rgb(0x17, 0x4e, 0xa6),
            egui::Color32::from_rgb(0xa8, 0xc7, 0xfa),
        ),
        "mp4" | "mkv" | "mov" | "webm" => (
            "VID",
            egui::Color32::from_rgb(0x4a, 0x23, 0x5a),
            egui::Color32::from_rgb(0xd7, 0xae, 0xfb),
        ),
        "mp3" | "wav" | "flac" | "ogg" | "m4a" => (
            "AUD",
            egui::Color32::from_rgb(0x0d, 0x47, 0x46),
            egui::Color32::from_rgb(0x78, 0xd9, 0xec),
        ),
        "zip" | "tar" | "gz" | "7z" => (
            "ZIP",
            egui::Color32::from_rgb(0x4d, 0x38, 0x00),
            egui::Color32::from_rgb(0xfd, 0xd6, 0x63),
        ),
        _ => (
            "FILE",
            egui::Color32::from_rgb(0x3c, 0x40, 0x43),
            egui::Color32::from_rgb(0xe3, 0xe3, 0xe3),
        ),
    }
}

fn file_category(name: &str) -> HistoryFilter {
    let ext = Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" | "heic" | "svg" => HistoryFilter::Images,
        "pdf" | "doc" | "docx" | "txt" | "md" | "rtf" | "odt" | "xlsx" | "csv" | "pptx" => {
            HistoryFilter::Docs
        }
        _ => HistoryFilter::Other,
    }
}

fn open_path_in_os(path: &str) {
    #[cfg(target_os = "linux")]
    let _ = std::process::Command::new("xdg-open").arg(path).spawn();
    #[cfg(target_os = "windows")]
    let _ = std::process::Command::new("explorer").arg(path).spawn();
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("open").arg(path).spawn();
}

fn card_frame() -> egui::Frame {
    egui::Frame::NONE
        .fill(egui::Color32::from_rgb(0x2b, 0x2b, 0x2b))
        .corner_radius(16.0)
        .inner_margin(16.0)
}

fn primary_button(ui: &mut egui::Ui, text: &str) -> egui::Response {
    let btn = egui::Button::new(
        egui::RichText::new(text)
            .color(egui::Color32::from_rgb(0x06, 0x2e, 0x6f))
            .strong(),
    )
    .fill(egui::Color32::from_rgb(0xa8, 0xc7, 0xfa))
    .corner_radius(20.0)
    .min_size(egui::vec2(96.0, 34.0));
    ui.add(btn)
}

fn secondary_button(ui: &mut egui::Ui, text: &str) -> egui::Response {
    let btn = egui::Button::new(egui::RichText::new(text).color(egui::Color32::from_rgb(0xe3, 0xe3, 0xe3)))
        .fill(egui::Color32::from_rgb(0x30, 0x31, 0x34))
        .corner_radius(20.0)
        .min_size(egui::vec2(86.0, 34.0));
    ui.add(btn)
}

fn expand_paths(inputs: &[PathBuf]) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack: Vec<PathBuf> = inputs.iter().rev().cloned().collect();
    while let Some(p) = stack.pop() {
        if p.is_file() {
            out.push(p);
        } else if p.is_dir()
            && let Ok(entries) = std::fs::read_dir(&p)
        {
            let mut children: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
            children.sort();
            for c in children.into_iter().rev() {
                stack.push(c);
            }
        }
    }
    out
}

pub fn run_dashboard(payload: DashboardPayload, exe_path: String) {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([760.0, 500.0])
            .with_min_inner_size([640.0, 440.0])
            .with_decorations(false)
            .with_title("Quick Share"),
        ..Default::default()
    };
    let _ = eframe::run_native(
        "Quick Share",
        options,
        Box::new(move |cc| {
            apply_material3_theme(&cc.egui_ctx);
            Ok(Box::new(DashboardGui::new(payload, exe_path)))
        }),
    );
}

struct DashboardGui {
    payload: DashboardPayload,
    exe_path: String,
    page: Page,
    history_filter: HistoryFilter,
    name_input: String,
    client_id_input: String,
    selected_files: Vec<PathBuf>,
    peers: Vec<PeerUiItem>,
    selected_peer_key: Option<String>,
    scanning: bool,
    sending: bool,
    send_result: Option<(bool, String)>,
    hotspot: Option<HotspotInfo>,
    toast: Option<(String, Instant)>,
    bg_tx: mpsc::Sender<BgMsg>,
    bg_rx: mpsc::Receiver<BgMsg>,
}

impl DashboardGui {
    fn new(payload: DashboardPayload, exe_path: String) -> Self {
        let (bg_tx, bg_rx) = mpsc::channel();
        let name_input = payload.device_name.clone();
        Self {
            payload,
            exe_path,
            page: Page::Main,
            history_filter: HistoryFilter::All,
            name_input,
            client_id_input: String::new(),
            selected_files: Vec::new(),
            peers: Vec::new(),
            selected_peer_key: None,
            scanning: false,
            sending: false,
            send_result: None,
            hotspot: None,
            toast: None,
            bg_tx,
            bg_rx,
        }
    }

    fn set_toast(&mut self, msg: impl Into<String>) {
        self.toast = Some((msg.into(), Instant::now() + Duration::from_secs(4)));
    }

    fn vis_label(vis: &str) -> &'static str {
        match vis {
            "everyone" => "Visible to Everyone",
            "everyone10m" | "everyone_for10_minutes" => "Visible for 10 min",
            "contacts" => "Contacts only",
            "hidden" => "Hidden",
            _ => "Visible to Everyone",
        }
    }

    fn add_selected_files(&mut self, raw: Vec<PathBuf>, ctx: &egui::Context) {
        let expanded = expand_paths(&raw);
        for p in expanded {
            if !self.selected_files.contains(&p) {
                self.selected_files.push(p);
            }
        }
        if self.selected_files.is_empty() {
            self.set_toast("No files found in selection");
            return;
        }
        self.send_result = None;
        self.page = Page::Send;
        if self.peers.is_empty() && !self.scanning {
            self.start_scan(ctx);
        }
    }

    fn start_scan(&mut self, ctx: &egui::Context) {
        if self.scanning {
            return;
        }
        self.scanning = true;
        self.peers.clear();
        self.selected_peer_key = None;
        let exe = self.exe_path.clone();
        let tx = self.bg_tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let mut found = Vec::new();
            if let Ok(out) = std::process::Command::new(&exe)
                .args(["discover", "--json"])
                .output()
                && out.status.success()
            {
                let stdout = String::from_utf8_lossy(&out.stdout);
                for line in stdout.lines().rev() {
                    let trimmed = line.trim();
                    if trimmed.starts_with('{')
                        && let Ok(v) = serde_json::from_str::<serde_json::Value>(trimmed)
                        && let Some(arr) = v.get("peers").and_then(|p| p.as_array())
                    {
                        for item in arr {
                            if let Ok(p) = serde_json::from_value::<PeerUiItem>(item.clone()) {
                                found.push(p);
                            }
                        }
                        break;
                    }
                }
            }
            found.sort_by_key(|p| (if p.transport == "Wi-Fi" || p.transport == "AirDrop" { 0 } else { 1 }, p.name.clone()));
            let _ = tx.send(BgMsg::ScanDone(found));
            ctx.request_repaint();
        });
    }

    fn start_send(&mut self, ctx: &egui::Context) {
        let Some(key) = self.selected_peer_key.clone() else {
            return;
        };
        let Some(peer) = self.peers.iter().find(|p| p.key == key).cloned() else {
            return;
        };
        if self.selected_files.is_empty() {
            return;
        }
        self.sending = true;
        self.send_result = None;
        let exe = self.exe_path.clone();
        let files = self.selected_files.clone();
        let tx = self.bg_tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let mut cmd = std::process::Command::new(&exe);
            cmd.arg("send");
            if peer.transport == "Wi-Fi" || peer.transport == "AirDrop" {
                cmd.arg("--to").arg(&peer.id);
            } else {
                cmd.arg("--bt").arg(&peer.id);
            }
            cmd.args(&files);
            let res = cmd.output();
            let (ok, msg) = match res {
                Ok(out) if out.status.success() => {
                    let noun = if files.len() == 1 { "file" } else { "files" };
                    (true, format!("Sent {} {noun} successfully to {}", files.len(), peer.name))
                }
                Ok(out) => {
                    let err = String::from_utf8_lossy(&out.stderr);
                    let last = err.lines().last().unwrap_or("Transfer failed");
                    (false, format!("Send failed: {last}"))
                }
                Err(e) => (false, format!("Send failed: {e}")),
            };
            let _ = tx.send(BgMsg::SendDone { ok, msg });
            ctx.request_repaint();
        });
    }

    fn toggle_hotspot(&mut self, ctx: &egui::Context) {
        let action = if self.hotspot.is_some() { "stop" } else { "start" };
        self.set_toast(if action == "stop" {
            "Stopping Quick Share Hotspot..."
        } else {
            "Starting Quick Share Wi-Fi Hotspot..."
        });
        let exe = self.exe_path.clone();
        let tx = self.bg_tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let out = std::process::Command::new(&exe).args(["hotspot", action]).output();
            let msg = match out {
                Ok(o) if o.status.success() && action == "start" => {
                    let text = String::from_utf8_lossy(&o.stdout);
                    let info = text
                        .lines()
                        .rev()
                        .find(|l| l.trim().starts_with('{'))
                        .and_then(|l| serde_json::from_str::<HotspotInfo>(l.trim()).ok());
                    BgMsg::HotspotDone {
                        started: true,
                        info,
                        err: None,
                    }
                }
                Ok(o) if o.status.success() => BgMsg::HotspotDone {
                    started: false,
                    info: None,
                    err: None,
                },
                Ok(o) => BgMsg::HotspotDone {
                    started: false,
                    info: None,
                    err: Some(String::from_utf8_lossy(&o.stderr).trim().to_string()),
                },
                Err(e) => BgMsg::HotspotDone {
                    started: false,
                    info: None,
                    err: Some(e.to_string()),
                },
            };
            let _ = tx.send(msg);
            ctx.request_repaint();
        });
    }

    fn poll_bg(&mut self) {
        while let Ok(msg) = self.bg_rx.try_recv() {
            match msg {
                BgMsg::ScanDone(peers) => {
                    self.scanning = false;
                    self.selected_peer_key = peers.first().map(|p| p.key.clone());
                    self.peers = peers;
                }
                BgMsg::SendDone { ok, msg } => {
                    self.sending = false;
                    self.send_result = Some((ok, msg.clone()));
                    self.set_toast(msg);
                }
                BgMsg::HotspotDone { started, info, err } => {
                    if let Some(e) = err {
                        self.set_toast(format!("Hotspot failed: {e}"));
                    } else if started {
                        if let Some(ref hs) = info {
                            self.set_toast(format!("Hotspot ready: {}", hs.ssid));
                        }
                        self.hotspot = info;
                    } else {
                        self.hotspot = None;
                        self.set_toast("Hotspot stopped");
                    }
                }
            }
        }
    }
}

impl eframe::App for DashboardGui {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_bg();

        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .filter_map(|f| f.path.clone())
                .collect()
        });
        if !dropped.is_empty() {
            self.add_selected_files(dropped, ctx);
        }

        // Top Bar (draggable via StartDrag)
        egui::TopBottomPanel::top("qs_topbar")
            .frame(egui::Frame::NONE.fill(egui::Color32::from_rgb(0x1f, 0x1f, 0x1f)).inner_margin(egui::Margin::symmetric(20, 14)))
            .show(ctx, |ui| {
                let top_resp = ui.horizontal(|ui| {
                    draw_quickshare_logo(ui, 30.0);
                    ui.add_space(6.0);
                    ui.label(egui::RichText::new("Quick Share").size(20.0).strong());

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        // Close window (keep daemon running in tray)
                        let close_btn = ui.add(
                            egui::Button::new(egui::RichText::new("✕").size(15.0))
                                .fill(egui::Color32::from_rgb(0x2b, 0x2b, 0x2b))
                                .corner_radius(16.0)
                                .min_size(egui::vec2(32.0, 32.0)),
                        );
                        if close_btn.on_hover_text("Close window (keep running in tray)").clicked() {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }

                        // Minimize to tray
                        let min_btn = ui.add(
                            egui::Button::new(egui::RichText::new("—").size(14.0))
                                .fill(egui::Color32::from_rgb(0x2b, 0x2b, 0x2b))
                                .corner_radius(16.0)
                                .min_size(egui::vec2(32.0, 32.0)),
                        );
                        if min_btn.on_hover_text("Minimize to tray").clicked() {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }

                        ui.separator();

                        if ui
                            .add(
                                egui::Button::new(egui::RichText::new("⚙").size(16.0))
                                    .fill(egui::Color32::from_rgb(0x2b, 0x2b, 0x2b))
                                    .corner_radius(16.0)
                                    .min_size(egui::vec2(32.0, 32.0)),
                            )
                            .on_hover_text("Settings")
                            .clicked()
                        {
                            self.page = if self.page == Page::Settings {
                                Page::Main
                            } else {
                                Page::Settings
                            };
                        }

                        let acct_label = self
                            .payload
                            .google_email
                            .as_ref()
                            .and_then(|e| e.chars().next())
                            .map(|c| c.to_uppercase().to_string())
                            .unwrap_or_else(|| "👤".to_string());
                        if ui
                            .add(
                                egui::Button::new(egui::RichText::new(acct_label).size(14.0).strong())
                                    .fill(if self.payload.google_email.is_some() {
                                        egui::Color32::from_rgb(0x1a, 0x73, 0xe8)
                                    } else {
                                        egui::Color32::from_rgb(0x2b, 0x2b, 0x2b)
                                    })
                                    .corner_radius(16.0)
                                    .min_size(egui::vec2(32.0, 32.0)),
                            )
                            .on_hover_text("Google Account")
                            .clicked()
                        {
                            self.page = Page::Settings;
                        }

                        if ui
                            .add(
                                egui::Button::new(egui::RichText::new("🕒").size(15.0))
                                    .fill(egui::Color32::from_rgb(0x2b, 0x2b, 0x2b))
                                    .corner_radius(16.0)
                                    .min_size(egui::vec2(32.0, 32.0)),
                            )
                            .on_hover_text("Received files history")
                            .clicked()
                        {
                            self.page = if self.page == Page::History {
                                Page::Main
                            } else {
                                Page::History
                            };
                        }
                    });
                });

                if top_resp.response.interact(egui::Sense::drag()).drag_started() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                }
            });

        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(egui::Color32::from_rgb(0x1f, 0x1f, 0x1f)).inner_margin(egui::Margin::symmetric(20, 8)))
            .show(ctx, |ui| {
                match self.page {
                    Page::Main => self.ui_main(ui, ctx),
                    Page::Send => self.ui_send(ui, ctx),
                    Page::History => self.ui_history(ui),
                    Page::Settings => self.ui_settings(ui),
                }
            });

        // Toast overlay
        if let Some((msg, until)) = &self.toast {
            if Instant::now() < *until {
                egui::Area::new(egui::Id::new("qs_toast"))
                    .anchor(egui::Align2::CENTER_BOTTOM, egui::vec2(0.0, -18.0))
                    .show(ctx, |ui| {
                        egui::Frame::NONE
                            .fill(egui::Color32::from_rgb(0x30, 0x31, 0x34))
                            .corner_radius(18.0)
                            .inner_margin(egui::Margin::symmetric(16, 8))
                            .show(ui, |ui| {
                                ui.label(egui::RichText::new(msg).size(13.0));
                            });
                    });
            } else {
                self.toast = None;
            }
        }
    }
}

impl DashboardGui {
    fn ui_main(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.columns(2, |cols| {
            // Left column: Receiving status + Received files
            cols[0].set_max_width(275.0);
            card_frame().show(&mut cols[0], |ui| {
                ui.set_width(ui.available_width());
                ui.label(egui::RichText::new("Receiving status").size(13.0).color(egui::Color32::from_rgb(0x9a, 0xa0, 0xa6)));
                ui.add_space(4.0);
                ui.label(egui::RichText::new(Self::vis_label(&self.payload.visibility)).size(16.0).strong());
                ui.add_space(2.0);
                ui.label(
                    egui::RichText::new(format!(
                        "Visible as {} • ID {}",
                        self.payload.device_name, self.payload.endpoint_id
                    ))
                    .size(13.0)
                    .color(egui::Color32::from_rgb(0x9a, 0xa0, 0xa6)),
                );
                ui.add_space(10.0);
                if secondary_button(ui, "Change visibility").clicked() {
                    self.page = Page::Settings;
                }
            });

            cols[0].add_space(12.0);
            card_frame().show(&mut cols[0], |ui| {
                ui.set_width(ui.available_width());
                ui.label(egui::RichText::new("Received files").size(16.0).strong());
                ui.add_space(4.0);
                let count = self.payload.recent_files.len();
                let sub = if count > 0 {
                    format!("{count} file{} in Downloads/Quick Share", if count == 1 { "" } else { "s" })
                } else {
                    "Saved to Downloads/Quick Share".to_string()
                };
                ui.label(egui::RichText::new(sub).size(13.0).color(egui::Color32::from_rgb(0x9a, 0xa0, 0xa6)));
                ui.add_space(10.0);
                if secondary_button(ui, "Open Folder").clicked() {
                    open_path_in_os(&self.payload.download_dir);
                }
            });

            // Right column: Drop zone
            let avail = cols[1].available_size();
            let hovering = ctx.input(|i| !i.raw.hovered_files.is_empty());
            let border_color = if hovering {
                egui::Color32::from_rgb(0xa8, 0xc7, 0xfa)
            } else {
                egui::Color32::from_rgb(0x5f, 0x63, 0x68)
            };
            let bg_color = if hovering {
                egui::Color32::from_rgb(0x28, 0x35, 0x4d)
            } else {
                egui::Color32::from_rgb(0x25, 0x26, 0x28)
            };
            egui::Frame::NONE
                .fill(bg_color)
                .stroke(egui::Stroke::new(2.0_f32, border_color))
                .corner_radius(20.0)
                .inner_margin(24.0)
                .show(&mut cols[1], |ui| {
                    ui.set_min_size(egui::vec2(avail.x - 4.0, (avail.y - 16.0).max(280.0)));
                    ui.vertical_centered(|ui| {
                        ui.add_space(70.0);
                        ui.label(egui::RichText::new("📤").size(38.0));
                        ui.add_space(8.0);
                        ui.label(egui::RichText::new("Drop files or folders to send").size(17.0).strong());
                        ui.add_space(4.0);
                        ui.label(
                            egui::RichText::new("Share photos, videos, or documents with nearby devices")
                                .size(13.0)
                                .color(egui::Color32::from_rgb(0x9a, 0xa0, 0xa6)),
                        );
                        ui.add_space(16.0);
                        if primary_button(ui, "Select files").clicked()
                            && let Some(files) = rfd::FileDialog::new().set_title("Select files to share").pick_files()
                        {
                            self.add_selected_files(files, ctx);
                        }
                    });
                });
        });
    }

    fn ui_send(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.horizontal(|ui| {
            if secondary_button(ui, "← Back").clicked() {
                self.page = Page::Main;
            }
            ui.label(egui::RichText::new("Send Files").size(19.0).strong());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if secondary_button(ui, "Add files").clicked()
                    && let Some(files) = rfd::FileDialog::new().set_title("Add files").pick_files()
                {
                    self.add_selected_files(files, ctx);
                }
            });
        });
        ui.add_space(10.0);

        egui::ScrollArea::vertical().show(ui, |ui| {
            if let Some((ok, msg)) = &self.send_result {
                card_frame().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        let (bg, fg, lbl) = if *ok {
                            (
                                egui::Color32::from_rgb(0x13, 0x3b, 0x26),
                                egui::Color32::from_rgb(0x81, 0xc9, 0x95),
                                "Sent",
                            )
                        } else {
                            (
                                egui::Color32::from_rgb(0x4d, 0x2f, 0x16),
                                egui::Color32::from_rgb(0xfd, 0xd6, 0x63),
                                "Failed",
                            )
                        };
                        egui::Frame::NONE.fill(bg).corner_radius(10.0).inner_margin(egui::Margin::symmetric(10, 4)).show(ui, |ui| {
                            ui.label(egui::RichText::new(lbl).color(fg).strong());
                        });
                        ui.label(msg);
                    });
                });
                ui.add_space(8.0);
            }

            // Selected files card
            let total: u64 = self
                .selected_files
                .iter()
                .filter_map(|p| std::fs::metadata(p).ok().map(|m| m.len()))
                .sum();
            let noun = if self.selected_files.len() == 1 { "file" } else { "files" };
            card_frame().show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(
                    egui::RichText::new(format!(
                        "Selected {noun} ({}) • {}",
                        self.selected_files.len(),
                        format_bytes(total)
                    ))
                    .size(15.0)
                    .strong(),
                );
                ui.add_space(6.0);
                let mut to_remove = None;
                for path in &self.selected_files {
                    let name = path.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                    let sz = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
                    let (tag, bg, fg) = file_badge(&name);
                    ui.horizontal(|ui| {
                        egui::Frame::NONE.fill(bg).corner_radius(8.0).inner_margin(egui::Margin::symmetric(8, 4)).show(ui, |ui| {
                            ui.label(egui::RichText::new(tag).color(fg).size(11.0).strong());
                        });
                        ui.vertical(|ui| {
                            ui.label(egui::RichText::new(&name).strong());
                            ui.label(egui::RichText::new(format_bytes(sz)).size(12.0).color(egui::Color32::from_rgb(0x9a, 0xa0, 0xa6)));
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button("✕").clicked() {
                                to_remove = Some(path.clone());
                            }
                        });
                    });
                }
                if let Some(rm) = to_remove {
                    self.selected_files.retain(|p| p != &rm);
                    if self.selected_files.is_empty() {
                        self.page = Page::Main;
                    }
                }
            });

            ui.add_space(10.0);
            // Nearby devices card
            card_frame().show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("Nearby devices").size(15.0).strong());
                    if self.scanning || self.sending {
                        ui.spinner();
                    }
                });
                ui.add_space(6.0);
                if self.sending {
                    ui.label("Sending files...");
                } else if self.scanning {
                    ui.label(
                        egui::RichText::new("Scanning Wi-Fi & Bluetooth for nearby Quick Share devices...")
                            .color(egui::Color32::from_rgb(0x9a, 0xa0, 0xa6)),
                    );
                } else if self.peers.is_empty() {
                    ui.label(
                        egui::RichText::new("No reachable devices found yet. Keep Quick Share open on your phone on the same Wi-Fi, or start Hotspot below.")
                            .color(egui::Color32::from_rgb(0x9a, 0xa0, 0xa6)),
                    );
                } else {
                    for p in &self.peers {
                        ui.horizontal(|ui| {
                            let selected = self.selected_peer_key.as_deref() == Some(&p.key);
                            if ui.radio(selected, &p.name).clicked() {
                                self.selected_peer_key = Some(p.key.clone());
                            }
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.label(egui::RichText::new(&p.transport).size(12.0).color(egui::Color32::from_rgb(0x9a, 0xa0, 0xa6)));
                            });
                        });
                    }
                }
            });

            if let Some(hs) = &self.hotspot {
                ui.add_space(8.0);
                card_frame().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(
                        egui::RichText::new(format!("Hotspot Active • SSID: {}  •  Password: {}", hs.ssid, hs.password))
                            .strong(),
                    );
                });
            }

            ui.add_space(12.0);
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let can_send = !self.selected_files.is_empty()
                        && self.selected_peer_key.is_some()
                        && !self.scanning
                        && !self.sending;
                    ui.add_enabled_ui(can_send, |ui| {
                        if primary_button(ui, if self.sending { "Sending..." } else { "Send" }).clicked() {
                            self.start_send(ctx);
                        }
                    });
                    if ui.add_enabled(!self.scanning && !self.sending, egui::Button::new("Scan Again").corner_radius(20.0).min_size(egui::vec2(96.0, 34.0))).clicked() {
                        self.start_scan(ctx);
                    }
                    let hs_lbl = if self.hotspot.is_some() { "Stop Hotspot" } else { "Start Hotspot" };
                    if secondary_button(ui, hs_lbl).clicked() {
                        self.toggle_hotspot(ctx);
                    }
                });
            });
        });
    }

    fn ui_history(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            if secondary_button(ui, "← Back").clicked() {
                self.page = Page::Main;
            }
            ui.label(egui::RichText::new("Received Files").size(19.0).strong());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if secondary_button(ui, "Open Folder").clicked() {
                    open_path_in_os(&self.payload.download_dir);
                }
            });
        });
        ui.add_space(8.0);

        ui.horizontal(|ui| {
            for (f, lbl) in [
                (HistoryFilter::All, "All"),
                (HistoryFilter::Images, "Images"),
                (HistoryFilter::Docs, "PDFs & Docs"),
                (HistoryFilter::Other, "Other"),
            ] {
                let active = self.history_filter == f;
                let btn = egui::Button::new(
                    egui::RichText::new(lbl).color(if active {
                        egui::Color32::from_rgb(0x06, 0x2e, 0x6f)
                    } else {
                        egui::Color32::from_rgb(0xc4, 0xc7, 0xc5)
                    }),
                )
                .fill(if active {
                    egui::Color32::from_rgb(0xa8, 0xc7, 0xfa)
                } else {
                    egui::Color32::from_rgb(0x2b, 0x2b, 0x2b)
                })
                .corner_radius(16.0);
                if ui.add(btn).clicked() {
                    self.history_filter = f;
                }
            }
        });
        ui.add_space(10.0);

        egui::ScrollArea::vertical().show(ui, |ui| {
            let filtered: Vec<&RecentFileItem> = self
                .payload
                .recent_files
                .iter()
                .filter(|rf| self.history_filter == HistoryFilter::All || file_category(&rf.name) == self.history_filter)
                .collect();
            if filtered.is_empty() {
                card_frame().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(egui::RichText::new("No matching received files").strong());
                });
            } else {
                for rf in filtered {
                    let (tag, bg, fg) = file_badge(&rf.name);
                    card_frame().show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            egui::Frame::NONE.fill(bg).corner_radius(10.0).inner_margin(egui::Margin::symmetric(10, 8)).show(ui, |ui| {
                                ui.label(egui::RichText::new(tag).color(fg).strong());
                            });
                            ui.vertical(|ui| {
                                ui.label(egui::RichText::new(&rf.name).strong());
                                ui.label(egui::RichText::new(format_bytes(rf.size)).size(12.0).color(egui::Color32::from_rgb(0x9a, 0xa0, 0xa6)));
                            });
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if secondary_button(ui, "Open").clicked() {
                                    open_path_in_os(&rf.path);
                                }
                            });
                        });
                    });
                    ui.add_space(6.0);
                }
            }
        });
    }

    fn ui_settings(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            if secondary_button(ui, "← Back").clicked() {
                self.page = Page::Main;
            }
            ui.label(egui::RichText::new("Settings").size(19.0).strong());
        });
        ui.add_space(10.0);

        egui::ScrollArea::vertical().show(ui, |ui| {
            // Google Account card
            card_frame().show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(
                            egui::RichText::new(self.payload.google_email.as_deref().unwrap_or("Google Account"))
                                .size(15.0)
                                .strong(),
                        );
                        ui.label(
                            egui::RichText::new(if self.payload.google_email.is_some() {
                                "Signed in • Contacts visibility enabled"
                            } else {
                                "Not signed in • Sign in to enable Contacts visibility"
                            })
                            .size(12.0)
                            .color(egui::Color32::from_rgb(0x9a, 0xa0, 0xa6)),
                        );
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if self.payload.google_email.is_some() {
                            if secondary_button(ui, "Sign out").clicked() {
                                let _ = std::process::Command::new(&self.exe_path).arg("logout").spawn();
                                self.set_toast("Signed out of Google account");
                            }
                        } else if primary_button(ui, "Sign in").clicked() {
                            if !self.payload.has_client_id && self.client_id_input.trim().is_empty() {
                                self.set_toast("Enter a Google OAuth Client ID first");
                            } else {
                                let mut cmd = std::process::Command::new(&self.exe_path);
                                cmd.arg("login");
                                if !self.client_id_input.trim().is_empty() {
                                    cmd.args(["--client-id", self.client_id_input.trim()]);
                                }
                                let _ = cmd.spawn();
                                self.set_toast("Opening Google Sign-In in browser...");
                            }
                        }
                    });
                });
                if self.payload.google_email.is_none() && !self.payload.has_client_id {
                    ui.add_space(6.0);
                    ui.add(
                        egui::TextEdit::singleline(&mut self.client_id_input)
                            .hint_text("Google OAuth Client ID (for Contacts visibility)")
                            .desired_width(ui.available_width()),
                    );
                }
            });

            ui.add_space(10.0);
            // Device name card
            card_frame().show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(egui::RichText::new("Device name (visible to others as)").size(15.0).strong());
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut self.name_input).desired_width(ui.available_width() - 110.0));
                    if primary_button(ui, "Save").clicked() && !self.name_input.trim().is_empty() {
                        let new_name = self.name_input.trim().to_string();
                        let _ = std::process::Command::new(&self.exe_path)
                            .args(["rename", &new_name])
                            .spawn();
                        self.payload.device_name = new_name.clone();
                        self.set_toast(format!("Device name updated to {new_name}"));
                    }
                });
            });

            ui.add_space(10.0);
            // Visibility card
            card_frame().show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(egui::RichText::new("Who can share with you").size(15.0).strong());
                ui.add_space(6.0);
                let signed_in = self.payload.google_email.is_some();
                for (key, label) in [
                    ("everyone", "Everyone — Anyone nearby can share with you"),
                    ("everyone10m", "Everyone for 10 minutes — Temporarily visible"),
                    ("contacts", "Contacts only — Requires Google account sign-in"),
                    ("hidden", "Hidden — No one can see this device"),
                ] {
                    let active = self.payload.visibility == key
                        || (self.payload.visibility == "everyone_for10_minutes" && key == "everyone10m");
                    let enabled = key != "contacts" || signed_in;
                    ui.add_enabled_ui(enabled, |ui| {
                        if ui.radio(active, label).clicked() {
                            self.payload.visibility = key.to_string();
                            let _ = std::process::Command::new(&self.exe_path)
                                .args(["visibility", key])
                                .spawn();
                            self.set_toast(format!("Visibility set to {}", Self::vis_label(key)));
                        }
                    });
                }
            });

            ui.add_space(10.0);
            // Health card
            card_frame().show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(egui::RichText::new("System & Radio Status").size(15.0).strong());
                ui.add_space(6.0);
                for item in &self.payload.health {
                    ui.horizontal(|ui| {
                        ui.label(&item.name);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let (bg, fg, txt) = if item.ok {
                                (
                                    egui::Color32::from_rgb(0x13, 0x3b, 0x26),
                                    egui::Color32::from_rgb(0x81, 0xc9, 0x95),
                                    "Ready",
                                )
                            } else {
                                (
                                    egui::Color32::from_rgb(0x4d, 0x2f, 0x16),
                                    egui::Color32::from_rgb(0xfd, 0xd6, 0x63),
                                    "Unavailable",
                                )
                            };
                            egui::Frame::NONE.fill(bg).corner_radius(10.0).inner_margin(egui::Margin::symmetric(8, 2)).show(ui, |ui| {
                                ui.label(egui::RichText::new(txt).color(fg).size(12.0));
                            });
                            ui.label(egui::RichText::new(&item.priority).size(12.0).color(egui::Color32::from_rgb(0x9a, 0xa0, 0xa6)));
                        });
                    });
                }
            });
        });
    }
}

pub fn run_accept_prompt(payload: AcceptPromptPayload) -> bool {
    let accepted = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let acc_clone = accepted.clone();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([430.0, 290.0])
            .with_resizable(false)
            .with_title("Quick Share"),
        ..Default::default()
    };
    let _ = eframe::run_native(
        "Quick Share",
        options,
        Box::new(move |cc| {
            apply_material3_theme(&cc.egui_ctx);
            Ok(Box::new(AcceptPromptGui {
                payload,
                accepted: acc_clone,
            }))
        }),
    );
    accepted.load(std::sync::atomic::Ordering::SeqCst)
}

struct AcceptPromptGui {
    payload: AcceptPromptPayload,
    accepted: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl eframe::App for AcceptPromptGui {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(egui::Color32::from_rgb(0x1f, 0x1f, 0x1f)).inner_margin(22.0))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    draw_quickshare_logo(ui, 36.0);
                    ui.vertical(|ui| {
                        ui.label(egui::RichText::new("Quick Share").size(18.0).strong());
                        let noun = if self.payload.files.len() == 1 { "file" } else { "files" };
                        ui.label(
                            egui::RichText::new(format!(
                                "{} wants to share {} {noun} • PIN {}",
                                self.payload.sender,
                                self.payload.files.len(),
                                self.payload.pin
                            ))
                            .color(egui::Color32::from_rgb(0x9a, 0xa0, 0xa6)),
                        );
                    });
                });
                ui.add_space(14.0);
                card_frame().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    for f in self.payload.files.iter().take(4) {
                        ui.label(format!("• {} ({})", f.name, format_bytes(f.size)));
                    }
                });
                ui.add_space(16.0);
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if primary_button(ui, "Accept").clicked() {
                            self.accepted.store(true, std::sync::atomic::Ordering::SeqCst);
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                        if secondary_button(ui, "Decline").clicked() {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                    });
                });
            });
    }
}

pub enum SendModalResult {
    SelectedWifi(DiscoveredDevice),
    SelectedBluetooth { address: String },
    Rescan,
    Cancel,
}

pub fn run_send_sheet(
    file_count: usize,
    wifi_peers: &[DiscoveredDevice],
    bt_peers: &[(String, String)],
) -> SendModalResult {
    let mut items = Vec::new();
    for p in wifi_peers {
        items.push(PeerUiItem {
            key: format!("wifi:{}", p.endpoint_id),
            id: p.endpoint_id.clone(),
            name: p.device_name.clone(),
            transport: "Wi-Fi".to_string(),
        });
    }
    for (addr, name) in bt_peers {
        items.push(PeerUiItem {
            key: format!("bt:{addr}"),
            id: addr.clone(),
            name: name.clone(),
            transport: "Bluetooth".to_string(),
        });
    }
    let choice = std::sync::Arc::new(std::sync::Mutex::new((false, String::new())));
    let choice_clone = choice.clone();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([440.0, 300.0])
            .with_resizable(false)
            .with_title("Quick Share"),
        ..Default::default()
    };
    let selected_default = items.first().map(|p| p.key.clone()).unwrap_or_default();
    let _ = eframe::run_native(
        "Quick Share",
        options,
        Box::new(move |cc| {
            apply_material3_theme(&cc.egui_ctx);
            Ok(Box::new(SendSheetGui {
                file_count,
                peers: items,
                selected: selected_default,
                out: choice_clone,
            }))
        }),
    );
    let (rescan, key) = choice.lock().unwrap().clone();
    if rescan {
        return SendModalResult::Rescan;
    }
    if let Some(id) = key.strip_prefix("wifi:")
        && let Some(dev) = wifi_peers.iter().find(|p| p.endpoint_id == id)
    {
        return SendModalResult::SelectedWifi(dev.clone());
    }
    if let Some(addr) = key.strip_prefix("bt:")
        && bt_peers.iter().any(|(a, _)| a == addr)
    {
        return SendModalResult::SelectedBluetooth {
            address: addr.to_string(),
        };
    }
    SendModalResult::Cancel
}

struct SendSheetGui {
    file_count: usize,
    peers: Vec<PeerUiItem>,
    selected: String,
    out: std::sync::Arc<std::sync::Mutex<(bool, String)>>,
}

impl eframe::App for SendSheetGui {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(egui::Color32::from_rgb(0x1f, 0x1f, 0x1f)).inner_margin(22.0))
            .show(ctx, |ui| {
                let noun = if self.file_count == 1 { "file" } else { "files" };
                ui.horizontal(|ui| {
                    draw_quickshare_logo(ui, 36.0);
                    ui.vertical(|ui| {
                        ui.label(egui::RichText::new(format!("Share {} {noun}", self.file_count)).size(18.0).strong());
                        ui.label(
                            egui::RichText::new(if self.peers.is_empty() {
                                "Looking for nearby devices..."
                            } else {
                                "Select a nearby device"
                            })
                            .color(egui::Color32::from_rgb(0x9a, 0xa0, 0xa6)),
                        );
                    });
                });
                ui.add_space(12.0);
                card_frame().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    if self.peers.is_empty() {
                        ui.label("No reachable devices found yet.\nMake sure Quick Share is open on your phone.");
                    } else {
                        for p in &self.peers {
                            ui.horizontal(|ui| {
                                if ui.radio(self.selected == p.key, &p.name).clicked() {
                                    self.selected = p.key.clone();
                                }
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    ui.label(&p.transport);
                                });
                            });
                        }
                    }
                });
                ui.add_space(16.0);
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if !self.peers.is_empty() && primary_button(ui, "Send").clicked() {
                            *self.out.lock().unwrap() = (false, self.selected.clone());
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                        if secondary_button(ui, "Scan Again").clicked() {
                            *self.out.lock().unwrap() = (true, String::new());
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                        if secondary_button(ui, "Cancel").clicked() {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                    });
                });
            });
    }
}
