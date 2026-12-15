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
    LoginDone { email: Option<String>, msg: String },
}

fn apply_material3_theme(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = egui::Color32::TRANSPARENT;
    visuals.window_fill = egui::Color32::from_rgb(0x1c, 0x1c, 0x1e);
    visuals.widgets.noninteractive.bg_fill = egui::Color32::from_rgb(0x25, 0x25, 0x28);
    visuals.widgets.inactive.bg_fill = egui::Color32::from_rgb(0x33, 0x33, 0x37);
    visuals.widgets.hovered.bg_fill = egui::Color32::from_rgb(0x3e, 0x3e, 0x43);
    visuals.widgets.active.bg_fill = egui::Color32::from_rgb(0x4a, 0x4e, 0x54);
    visuals.selection.bg_fill = egui::Color32::from_rgb(0xa8, 0xc7, 0xfa);
    visuals.selection.stroke = egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(0x06, 0x2e, 0x6f));
    visuals.override_text_color = Some(egui::Color32::from_rgb(0xf1, 0xf3, 0xf4));
    ctx.set_visuals(visuals);
    ctx.style_mut(|s| {
        s.spacing.button_padding = egui::vec2(14.0, 7.0);
        s.spacing.item_spacing = egui::vec2(8.0, 8.0);
    });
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

fn format_relative_time(modified_secs: u64) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let diff = now.saturating_sub(modified_secs);
    if diff < 60 {
        "Just now".to_string()
    } else if diff < 3600 {
        format!("{}m ago", diff / 60)
    } else if diff < 86_400 {
        format!("{}h ago", diff / 3600)
    } else if diff < 86_400 * 7 {
        format!("{}d ago", diff / 86_400)
    } else {
        format!("{}w ago", diff / (86_400 * 7))
    }
}

fn draw_file_type_tile(ui: &mut egui::Ui, cat: HistoryFilter, bg: egui::Color32, fg: egui::Color32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(40.0, 40.0), egui::Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, 11.0, bg);
    let c = rect.center();
    let st = egui::Stroke::new(1.6_f32, fg);
    match cat {
        HistoryFilter::Images => {
            let box_r = egui::Rect::from_center_size(c, egui::vec2(18.0, 15.0));
            p.rect_stroke(box_r, 3.0, st, egui::StrokeKind::Inside);
            p.circle_filled(egui::pos2(c.x - 4.0, c.y - 2.8), 1.8, fg);
            p.line_segment([egui::pos2(c.x - 6.5, c.y + 4.5), egui::pos2(c.x - 1.5, c.y - 0.5)], st);
            p.line_segment([egui::pos2(c.x - 1.5, c.y - 0.5), egui::pos2(c.x + 2.0, c.y + 3.0)], st);
            p.line_segment([egui::pos2(c.x + 2.0, c.y + 3.0), egui::pos2(c.x + 4.5, c.y + 0.5)], st);
            p.line_segment([egui::pos2(c.x + 4.5, c.y + 0.5), egui::pos2(c.x + 7.0, c.y + 4.5)], st);
        }
        HistoryFilter::Docs => {
            let box_r = egui::Rect::from_center_size(c, egui::vec2(15.0, 18.0));
            p.rect_stroke(box_r, 2.5, st, egui::StrokeKind::Inside);
            p.line_segment([egui::pos2(c.x - 4.0, c.y - 3.5), egui::pos2(c.x + 4.0, c.y - 3.5)], st);
            p.line_segment([egui::pos2(c.x - 4.0, c.y), egui::pos2(c.x + 4.0, c.y)], st);
            p.line_segment([egui::pos2(c.x - 4.0, c.y + 3.5), egui::pos2(c.x + 2.0, c.y + 3.5)], st);
        }
        _ => {
            let box_r = egui::Rect::from_center_size(c, egui::vec2(15.0, 18.0));
            p.rect_stroke(box_r, 2.5, st, egui::StrokeKind::Inside);
            p.circle_filled(c, 2.0, fg);
        }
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
        .fill(egui::Color32::from_rgb(0x25, 0x25, 0x28))
        .corner_radius(16.0)
        .inner_margin(18.0)
}

fn primary_button(ui: &mut egui::Ui, text: &str) -> egui::Response {
    let btn = egui::Button::new(
        egui::RichText::new(text)
            .size(14.0)
            .color(egui::Color32::from_rgb(0x06, 0x2e, 0x6f))
            .strong(),
    )
    .fill(egui::Color32::from_rgb(0xa8, 0xc7, 0xfa))
    .corner_radius(20.0)
    .min_size(egui::vec2(124.0, 40.0));
    ui.add(btn)
}

fn secondary_button(ui: &mut egui::Ui, text: &str) -> egui::Response {
    let btn = egui::Button::new(
        egui::RichText::new(text)
            .size(13.5)
            .color(egui::Color32::from_rgb(0xf1, 0xf3, 0xf4)),
    )
    .fill(egui::Color32::from_rgb(0x33, 0x33, 0x37))
    .corner_radius(19.0)
    .min_size(egui::vec2(92.0, 36.0));
    ui.add(btn)
}

fn full_width_pill_button(ui: &mut egui::Ui, text: &str) -> egui::Response {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, 38.0), egui::Sense::click());
    let bg = if resp.hovered() {
        egui::Color32::from_rgb(0x3e, 0x3e, 0x43)
    } else {
        egui::Color32::from_rgb(0x33, 0x33, 0x37)
    };
    ui.painter().rect_filled(rect, 19.0, bg);
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        text,
        egui::FontId::proportional(13.5),
        egui::Color32::from_rgb(0xf1, 0xf3, 0xf4),
    );
    resp
}

#[derive(Clone, Copy)]
enum TopIcon {
    History,
    Account,
    Settings,
    Minimize,
    Close,
}

fn top_icon_button(ui: &mut egui::Ui, icon: TopIcon, active: bool, tooltip: &str) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(34.0, 34.0), egui::Sense::click());
    let p = ui.painter();
    let c = rect.center();
    let bg = if active {
        egui::Color32::from_rgb(0x1a, 0x73, 0xe8)
    } else if resp.hovered() {
        egui::Color32::from_rgb(0x38, 0x38, 0x3d)
    } else {
        egui::Color32::from_rgb(0x2a, 0x2a, 0x2e)
    };
    p.circle_filled(c, 17.0, bg);
    let fg = egui::Color32::from_rgb(0xe8, 0xea, 0xed);
    let stroke = egui::Stroke::new(1.6_f32, fg);

    match icon {
        TopIcon::Close => {
            let d = 4.8;
            p.line_segment([egui::pos2(c.x - d, c.y - d), egui::pos2(c.x + d, c.y + d)], stroke);
            p.line_segment([egui::pos2(c.x + d, c.y - d), egui::pos2(c.x - d, c.y + d)], stroke);
        }
        TopIcon::Minimize => {
            p.line_segment([egui::pos2(c.x - 5.5, c.y), egui::pos2(c.x + 5.5, c.y)], stroke);
        }
        TopIcon::History => {
            let r = 6.8;
            let pts: Vec<egui::Pos2> = (0..=20)
                .map(|i| {
                    let a = std::f32::consts::PI * (-0.75 + 1.55 * (i as f32 / 20.0));
                    egui::pos2(c.x + r * a.cos(), c.y + r * a.sin())
                })
                .collect();
            p.add(egui::Shape::line(pts, stroke));
            // Clock hands
            p.line_segment([c, egui::pos2(c.x, c.y - 3.8)], stroke);
            p.line_segment([c, egui::pos2(c.x + 2.8, c.y + 1.8)], stroke);
        }
        TopIcon::Account => {
            p.circle_stroke(egui::pos2(c.x, c.y - 2.6), 3.0, stroke);
            let arc: Vec<egui::Pos2> = (0..=12)
                .map(|i| {
                    let a = std::f32::consts::PI * (1.1 + 0.8 * (i as f32 / 12.0));
                    egui::pos2(c.x + 5.8 * a.cos(), c.y + 7.2 + 4.2 * a.sin())
                })
                .collect();
            p.add(egui::Shape::line(arc, stroke));
        }
        TopIcon::Settings => {
            p.circle_stroke(c, 3.2, stroke);
            for i in 0..8 {
                let a = (i as f32) * std::f32::consts::FRAC_PI_4;
                let p1 = egui::pos2(c.x + 4.6 * a.cos(), c.y + 4.6 * a.sin());
                let p2 = egui::pos2(c.x + 7.0 * a.cos(), c.y + 7.0 * a.sin());
                p.line_segment([p1, p2], egui::Stroke::new(2.0_f32, fg));
            }
        }
    }
    resp.on_hover_text(tooltip)
}

fn back_icon_button(ui: &mut egui::Ui) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(34.0, 34.0), egui::Sense::click());
    let bg = if resp.hovered() {
        egui::Color32::from_rgb(0x38, 0x38, 0x3d)
    } else {
        egui::Color32::from_rgb(0x2a, 0x2a, 0x2e)
    };
    ui.painter().circle_filled(rect.center(), 17.0, bg);
    let c = rect.center();
    let stroke = egui::Stroke::new(1.8_f32, egui::Color32::from_rgb(0xe8, 0xea, 0xed));
    ui.painter().line_segment([egui::pos2(c.x + 2.5, c.y - 5.0), egui::pos2(c.x - 2.5, c.y)], stroke);
    ui.painter().line_segment([egui::pos2(c.x - 2.5, c.y), egui::pos2(c.x + 2.5, c.y + 5.0)], stroke);
    resp.on_hover_text("Back")
}

fn draw_paper_plane_icon(ui: &mut egui::Ui, size: f32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
    let p = ui.painter();
    let c = rect.center();
    let s = size * 0.42;
    let stroke = egui::Stroke::new(2.0_f32, egui::Color32::from_rgb(0xe8, 0xea, 0xed));
    let tip = egui::pos2(c.x + s, c.y - s * 0.85);
    let left = egui::pos2(c.x - s, c.y - s * 0.05);
    let mid = egui::pos2(c.x - s * 0.1, c.y + s * 0.25);
    let bottom = egui::pos2(c.x + s * 0.25, c.y + s);
    p.add(egui::Shape::closed_line(vec![left, tip, bottom, mid], stroke));
    p.line_segment([mid, tip], stroke);
}

fn draw_dashed_rounded_rect(painter: &egui::Painter, rect: egui::Rect, r: f32, stroke: egui::Stroke) {
    let left = rect.left();
    let right = rect.right();
    let top = rect.top();
    let bottom = rect.bottom();
    let dash = 8.0_f32;
    let gap = 6.0_f32;

    let draw_seg = |a: egui::Pos2, b: egui::Pos2| {
        painter.add(egui::Shape::dashed_line(&[a, b], stroke, dash, gap));
    };
    draw_seg(egui::pos2(left + r, top), egui::pos2(right - r, top));
    draw_seg(egui::pos2(right, top + r), egui::pos2(right, bottom - r));
    draw_seg(egui::pos2(right - r, bottom), egui::pos2(left + r, bottom));
    draw_seg(egui::pos2(left, bottom - r), egui::pos2(left, top + r));

    // Rounded corners
    let corners = [
        (egui::pos2(left + r, top + r), std::f32::consts::PI, 1.5 * std::f32::consts::PI),
        (egui::pos2(right - r, top + r), 1.5 * std::f32::consts::PI, 2.0 * std::f32::consts::PI),
        (egui::pos2(right - r, bottom - r), 0.0, 0.5 * std::f32::consts::PI),
        (egui::pos2(left + r, bottom - r), 0.5 * std::f32::consts::PI, std::f32::consts::PI),
    ];
    for (center, a0, a1) in corners {
        let pts: Vec<egui::Pos2> = (0..=8)
            .map(|i| {
                let a = a0 + (a1 - a0) * (i as f32 / 8.0);
                egui::pos2(center.x + r * a.cos(), center.y + r * a.sin())
            })
            .collect();
        painter.add(egui::Shape::line(pts, stroke));
    }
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

fn quickshare_window_icon() -> egui::IconData {
    const SIZE: u32 = 64;
    let mut rgba = Vec::with_capacity((SIZE * SIZE * 4) as usize);
    let center = 31.5_f32;
    let radius = 29.5_f32;
    for y in 0..SIZE {
        for x in 0..SIZE {
            let fx = x as f32;
            let fy = y as f32;
            let dx = fx - center;
            let dy = fy - center;
            let dist = (dx * dx + dy * dy).sqrt();
            if dist > radius + 0.5 {
                rgba.extend_from_slice(&[0, 0, 0, 0]);
                continue;
            }
            let sx = fx * 1.5;
            let sy = fy * 1.5;
            let in_top_arrow = ((28.0..=56.0).contains(&sx) && (36.0..=44.0).contains(&sy))
                || ((56.0..=72.0).contains(&sx)
                    && (40.0 - (72.0 - sx) * (13.0 / 16.0)..=40.0 + (72.0 - sx) * (13.0 / 16.0))
                        .contains(&sy));
            let in_bot_arrow = ((40.0..=68.0).contains(&sx) && (52.0..=60.0).contains(&sy))
                || ((24.0..=40.0).contains(&sx)
                    && (56.0 - (sx - 24.0) * (13.0 / 16.0)..=56.0 + (sx - 24.0) * (13.0 / 16.0))
                        .contains(&sy));
            let alpha = ((radius + 0.5 - dist).clamp(0.0, 1.0) * 255.0) as u8;
            if in_top_arrow {
                rgba.extend_from_slice(&[0xFF, 0xFF, 0xFF, alpha]);
            } else if in_bot_arrow {
                rgba.extend_from_slice(&[0xD3, 0xE3, 0xFD, alpha]);
            } else {
                rgba.extend_from_slice(&[0x1A, 0x73, 0xE8, alpha]);
            }
        }
    }
    egui::IconData {
        rgba,
        width: SIZE,
        height: SIZE,
    }
}

pub fn run_dashboard(payload: DashboardPayload, exe_path: String) {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([740.0, 480.0])
            .with_min_inner_size([640.0, 440.0])
            .with_decorations(false)
            .with_transparent(true)
            .with_app_id("org.quickshare.dashboard")
            .with_icon(std::sync::Arc::new(quickshare_window_icon()))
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
    splash_start: Option<Instant>,
    page_anim_start: Option<Instant>,
    page_anim_dir: f32,
    vis_dropdown_open: bool,
    vis_dropdown_pos: egui::Pos2,
    history_filter: HistoryFilter,
    history_search: String,
    name_input: String,
    client_id_input: String,
    selected_files: Vec<PathBuf>,
    peers: Vec<PeerUiItem>,
    selected_peer_key: Option<String>,
    scanning: bool,
    sending: bool,
    logging_in: bool,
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
            splash_start: Some(Instant::now()),
            page_anim_start: None,
            page_anim_dir: 1.0,
            vis_dropdown_open: false,
            vis_dropdown_pos: egui::pos2(296.0, 74.0),
            history_filter: HistoryFilter::All,
            history_search: String::new(),
            name_input,
            client_id_input: String::new(),
            selected_files: Vec::new(),
            peers: Vec::new(),
            selected_peer_key: None,
            scanning: false,
            sending: false,
            logging_in: false,
            send_result: None,
            hotspot: None,
            toast: None,
            bg_tx,
            bg_rx,
        }
    }

    fn set_page(&mut self, next: Page) {
        self.vis_dropdown_open = false;
        if self.page != next {
            self.page_anim_dir = if next == Page::Main { -1.0 } else { 1.0 };
            self.page = next;
            self.page_anim_start = Some(Instant::now());
        }
    }

    fn set_visibility(&mut self, key: &str) {
        self.payload.visibility = key.to_string();
        let _ = std::process::Command::new(&self.exe_path)
            .args(["visibility", key])
            .spawn();
        self.vis_dropdown_open = false;
        self.set_toast(format!("Visibility set to {}", Self::vis_label(key)));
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
        self.set_page(Page::Send);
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

    fn start_login(&mut self, ctx: &egui::Context) {
        if self.logging_in {
            return;
        }
        self.logging_in = true;
        self.set_toast("Opening Google Sign-In in browser...");
        let exe = self.exe_path.clone();
        let client_id = self.client_id_input.trim().to_string();
        let tx = self.bg_tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let mut cmd = std::process::Command::new(&exe);
            cmd.arg("login");
            if !client_id.is_empty() {
                cmd.args(["--client-id", &client_id]);
            }
            let out = cmd.output();
            let msg = match out {
                Ok(o) if o.status.success() => {
                    let email = quickshare_core::QuickShareConfig::load_or_default()
                        .ok()
                        .and_then(|c| c.google_account.map(|a| a.email));
                    let toast = match &email {
                        Some(em) => format!("Signed in as {em}"),
                        None => "Signed in with Google".to_string(),
                    };
                    BgMsg::LoginDone { email, msg: toast }
                }
                Ok(o) => {
                    let err = String::from_utf8_lossy(&o.stderr);
                    let last = err.lines().last().unwrap_or("Google sign-in failed");
                    BgMsg::LoginDone {
                        email: None,
                        msg: format!("Sign-in failed: {last}"),
                    }
                }
                Err(e) => BgMsg::LoginDone {
                    email: None,
                    msg: format!("Sign-in failed: {e}"),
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
                BgMsg::LoginDone { email, msg } => {
                    self.logging_in = false;
                    if let Some(em) = email {
                        self.payload.google_email = Some(em);
                        self.payload.has_client_id = true;
                        self.payload.visibility = "contacts".to_string();
                    }
                    self.set_toast(msg);
                }
            }
        }
    }
}

impl eframe::App for DashboardGui {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        egui::Rgba::TRANSPARENT.to_array()
    }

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

        // Outer rounded Material 3 window container
        let outer_frame = egui::Frame::NONE
            .fill(egui::Color32::from_rgb(0x1c, 0x1c, 0x1e))
            .stroke(egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(0x2f, 0x30, 0x34)))
            .corner_radius(18.0)
            .inner_margin(egui::Margin::symmetric(20, 16));

        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(egui::Color32::TRANSPARENT))
            .show(ctx, |ui| {
                outer_frame.show(ui, |ui| {
                    ui.set_min_size(ui.available_size());
                    // Top Bar (only empty header space is draggable, never overlapping buttons)
                    ui.horizontal(|ui| {
                        draw_quickshare_logo(ui, 28.0);
                        ui.add_space(6.0);
                        ui.label(egui::RichText::new("Quick Share").size(19.0).strong());

                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if top_icon_button(ui, TopIcon::Close, false, "Close window (keep running in tray)").clicked() {
                                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                            }
                            ui.add_space(4.0);
                            if top_icon_button(ui, TopIcon::Minimize, false, "Minimize to tray").clicked() {
                                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                            }
                            ui.add_space(6.0);
                            let (sep_rect, _) = ui.allocate_exact_size(egui::vec2(1.0, 20.0), egui::Sense::hover());
                            ui.painter().line_segment(
                                [sep_rect.center_top(), sep_rect.center_bottom()],
                                egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(0x36, 0x37, 0x3b)),
                            );
                            ui.add_space(6.0);
                            if top_icon_button(ui, TopIcon::Settings, self.page == Page::Settings, "Settings").clicked() {
                                let target = if self.page == Page::Settings {
                                    Page::Main
                                } else {
                                    Page::Settings
                                };
                                self.set_page(target);
                            }
                            ui.add_space(4.0);
                            if self.payload.google_email.is_some() {
                                let initial = self
                                    .payload
                                    .google_email
                                    .as_ref()
                                    .and_then(|e| e.chars().next())
                                    .map(|c| c.to_uppercase().to_string())
                                    .unwrap_or_else(|| "G".to_string());
                                let (rect, resp) = ui.allocate_exact_size(egui::vec2(34.0, 34.0), egui::Sense::click());
                                ui.painter().circle_filled(rect.center(), 17.0, egui::Color32::from_rgb(0x1a, 0x73, 0xe8));
                                ui.painter().text(
                                    rect.center(),
                                    egui::Align2::CENTER_CENTER,
                                    initial,
                                    egui::FontId::proportional(14.0),
                                    egui::Color32::WHITE,
                                );
                                if resp.on_hover_text("Google Account").clicked() {
                                    self.set_page(Page::Settings);
                                }
                            } else if top_icon_button(ui, TopIcon::Account, false, "Google Account").clicked() {
                                self.set_page(Page::Settings);
                            }
                            ui.add_space(4.0);
                            if top_icon_button(ui, TopIcon::History, self.page == Page::History, "Received files history").clicked() {
                                let target = if self.page == Page::History {
                                    Page::Main
                                } else {
                                    Page::History
                                };
                                self.set_page(target);
                            }

                            let drag_w = ui.available_width().max(1.0);
                            let (_, drag_resp) = ui.allocate_exact_size(egui::vec2(drag_w, 34.0), egui::Sense::drag());
                            if drag_resp.drag_started() {
                                ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                            }
                        });
                    });

                    ui.add_space(14.0);

                    // Smooth cubic-out page transition (slide + fade)
                    let (anim_alpha, anim_slide) = if let Some(start) = self.page_anim_start {
                        let t = (start.elapsed().as_secs_f32() / 0.18_f32).clamp(0.0, 1.0);
                        let ease = 1.0_f32 - (1.0_f32 - t).powi(3);
                        if t < 1.0 {
                            ctx.request_repaint();
                        } else {
                            self.page_anim_start = None;
                        }
                        (ease, (1.0_f32 - ease) * 18.0_f32 * self.page_anim_dir)
                    } else {
                        (1.0_f32, 0.0_f32)
                    };

                    let splash_elapsed = self.splash_start.map(|s| s.elapsed().as_secs_f32());
                    if splash_elapsed.is_none_or(|e| e >= 0.85) {
                        let page_rect = ui.available_rect_before_wrap().translate(egui::vec2(anim_slide, 0.0));
                        ui.scope_builder(egui::UiBuilder::new().max_rect(page_rect), |ui| {
                            ui.set_opacity(anim_alpha);
                            match self.page {
                                Page::Main => self.ui_main(ui, ctx),
                                Page::Send => self.ui_send(ui, ctx),
                                Page::History => self.ui_history(ui, ctx),
                                Page::Settings => self.ui_settings(ui, ctx),
                            }
                        });
                    }
                });
            });

        // First-open Splash Screen overlay (Foreground layer so nothing bleeds through)
        if let Some(start) = self.splash_start {
            let elapsed = start.elapsed().as_secs_f32();
            if elapsed >= 1.25 {
                self.splash_start = None;
            } else {
                ctx.request_repaint();
                let fade_out = if elapsed > 0.85 {
                    1.0_f32 - ((elapsed - 0.85) / 0.40_f32).clamp(0.0, 1.0)
                } else {
                    1.0_f32
                };
                let scale_t = (elapsed / 0.38_f32).clamp(0.0, 1.0);
                let scale_ease = 1.0_f32 - (1.0_f32 - scale_t).powi(3);
                let text_t = ((elapsed - 0.16) / 0.30_f32).clamp(0.0, 1.0);
                let pulse = 0.5_f32 - 0.5_f32 * (elapsed * std::f32::consts::TAU * 1.4_f32).cos();
                let screen = ctx.screen_rect();

                egui::Area::new(egui::Id::new("qs_splash_overlay"))
                    .order(egui::Order::Foreground)
                    .fixed_pos(screen.min)
                    .show(ctx, |ui| {
                        ui.set_opacity(fade_out);
                        let (full_rect, resp) = ui.allocate_exact_size(screen.size(), egui::Sense::click());
                        ui.painter().rect_filled(
                            full_rect,
                            18.0,
                            egui::Color32::from_rgb(0x1c, 0x1c, 0x1e),
                        );
                        ui.painter().rect_stroke(
                            full_rect,
                            18.0,
                            egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(0x2f, 0x30, 0x34)),
                            egui::StrokeKind::Inside,
                        );

                        let c = full_rect.center() - egui::vec2(0.0, 18.0);
                        let halo_r = (42.0_f32 + pulse * 14.0_f32) * scale_ease;
                        let halo_alpha = (55.0_f32 * (1.0_f32 - pulse * 0.5_f32)) as u8;
                        ui.painter().circle_filled(
                            c,
                            halo_r,
                            egui::Color32::from_rgba_unmultiplied(0x1a, 0x73, 0xe8, halo_alpha),
                        );

                        let logo_size = 64.0_f32 * (0.68_f32 + 0.32_f32 * scale_ease);
                        let logo_rect = egui::Rect::from_center_size(c, egui::vec2(logo_size, logo_size));
                        ui.scope_builder(egui::UiBuilder::new().max_rect(logo_rect), |ui| {
                            draw_quickshare_logo(ui, logo_size);
                        });

                        let text_alpha = (255.0_f32 * text_t) as u8;
                        ui.painter().text(
                            c + egui::vec2(0.0, 56.0),
                            egui::Align2::CENTER_CENTER,
                            "Quick Share",
                            egui::FontId::proportional(22.0),
                            egui::Color32::from_rgba_unmultiplied(0xf1, 0xf3, 0xf4, text_alpha),
                        );
                        ui.painter().text(
                            c + egui::vec2(0.0, 82.0),
                            egui::Align2::CENTER_CENTER,
                            "Preparing nearby sharing...",
                            egui::FontId::proportional(13.0),
                            egui::Color32::from_rgba_unmultiplied(0x9a, 0xa0, 0xa6, text_alpha),
                        );

                        if resp.clicked() {
                            self.splash_start = None;
                        }
                    });
            }
        }

        // Side / anchored visibility dropdown popover
        let dd_t = ctx.animate_bool(egui::Id::new("qs_vis_dd_anim"), self.vis_dropdown_open);
        if dd_t > 0.01 {
            if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                self.vis_dropdown_open = false;
            }
            let dd_pos = self.vis_dropdown_pos + egui::vec2((1.0_f32 - dd_t) * -10.0_f32, 0.0);
            let dd_resp = egui::Area::new(egui::Id::new("qs_vis_dropdown"))
                .order(egui::Order::Foreground)
                .fixed_pos(dd_pos)
                .show(ctx, |ui| {
                    ui.set_opacity(dd_t);
                    egui::Frame::NONE
                        .fill(egui::Color32::from_rgb(0x2b, 0x2b, 0x2f))
                        .stroke(egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(0x3e, 0x3e, 0x43)))
                        .corner_radius(16.0)
                        .inner_margin(12.0)
                        .shadow(egui::Shadow {
                            offset: [0, 8],
                            blur: 20,
                            spread: 2,
                            color: egui::Color32::from_black_alpha(120),
                        })
                        .show(ui, |ui| {
                            ui.set_width(276.0);
                            ui.label(
                                egui::RichText::new("Who can share with you")
                                    .size(12.5)
                                    .color(egui::Color32::from_rgb(0x9a, 0xa0, 0xa6))
                                    .strong(),
                            );
                            ui.add_space(6.0);
                            let signed_in = self.payload.google_email.is_some();
                            for (key, title, subtitle) in [
                                ("everyone", "Everyone", "Anyone nearby can share"),
                                ("everyone10m", "Everyone for 10 min", "Temporarily visible, then reverts"),
                                ("contacts", "Contacts only", "Requires Google account sign-in"),
                                ("hidden", "Hidden", "No one can see this device"),
                            ] {
                                let active = self.payload.visibility == key
                                    || (self.payload.visibility == "everyone_for10_minutes" && key == "everyone10m");
                                let enabled = key != "contacts" || signed_in;
                                let (row_rect, row_resp) = ui.allocate_exact_size(
                                    egui::vec2(276.0, 44.0),
                                    if enabled { egui::Sense::click() } else { egui::Sense::hover() },
                                );
                                if enabled && (row_resp.hovered() || active) {
                                    let fill = if active {
                                        egui::Color32::from_rgb(0x33, 0x3a, 0x48)
                                    } else {
                                        egui::Color32::from_rgb(0x35, 0x35, 0x3a)
                                    };
                                    ui.painter().rect_filled(row_rect, 10.0, fill);
                                }
                                let radio_c = egui::pos2(row_rect.left() + 16.0, row_rect.center().y);
                                if active {
                                    ui.painter().circle_filled(radio_c, 8.0, egui::Color32::from_rgb(0x1a, 0x73, 0xe8));
                                    ui.painter().circle_filled(radio_c, 3.2, egui::Color32::WHITE);
                                } else {
                                    let col = if enabled {
                                        egui::Color32::from_rgb(0x74, 0x77, 0x7f)
                                    } else {
                                        egui::Color32::from_rgb(0x4a, 0x4d, 0x52)
                                    };
                                    ui.painter().circle_stroke(radio_c, 7.5, egui::Stroke::new(1.6_f32, col));
                                }
                                let t_col = if enabled {
                                    egui::Color32::from_rgb(0xf1, 0xf3, 0xf4)
                                } else {
                                    egui::Color32::from_rgb(0x74, 0x77, 0x7f)
                                };
                                let s_col = if enabled {
                                    egui::Color32::from_rgb(0x9a, 0xa0, 0xa6)
                                } else {
                                    egui::Color32::from_rgb(0x5f, 0x63, 0x68)
                                };
                                ui.painter().text(
                                    egui::pos2(row_rect.left() + 36.0, row_rect.center().y - 7.5),
                                    egui::Align2::LEFT_CENTER,
                                    title,
                                    egui::FontId::proportional(13.5),
                                    t_col,
                                );
                                ui.painter().text(
                                    egui::pos2(row_rect.left() + 36.0, row_rect.center().y + 8.5),
                                    egui::Align2::LEFT_CENTER,
                                    subtitle,
                                    egui::FontId::proportional(11.5),
                                    s_col,
                                );
                                if enabled && row_resp.clicked() {
                                    self.set_visibility(key);
                                }
                            }
                        });
                });
            if self.vis_dropdown_open
                && ctx.input(|i| i.pointer.any_click())
                && !dd_resp.response.hovered()
                && dd_t > 0.5
            {
                self.vis_dropdown_open = false;
            }
        }

        // Animated Toast overlay
        let toast_active = self.toast.as_ref().is_some_and(|(_, until)| Instant::now() < *until);
        if !toast_active {
            self.toast = None;
        }
        let toast_t = ctx.animate_bool(egui::Id::new("qs_toast_anim"), toast_active);
        if toast_t > 0.01
            && let Some((msg, _)) = &self.toast
        {
            let y_off = -18.0_f32 + (1.0_f32 - toast_t) * 14.0_f32;
            egui::Area::new(egui::Id::new("qs_toast"))
                .order(egui::Order::Tooltip)
                .anchor(egui::Align2::CENTER_BOTTOM, egui::vec2(0.0, y_off))
                .show(ctx, |ui| {
                    ui.set_opacity(toast_t);
                    egui::Frame::NONE
                        .fill(egui::Color32::from_rgb(0x30, 0x31, 0x34))
                        .stroke(egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(0x45, 0x47, 0x4c)))
                        .corner_radius(18.0)
                        .inner_margin(egui::Margin::symmetric(16, 8))
                        .show(ui, |ui| {
                            ui.label(egui::RichText::new(msg).size(13.0));
                        });
                });
        }
    }
}

impl DashboardGui {
    fn ui_main(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let total_avail = ui.available_size();
        ui.horizontal_top(|ui| {
            // Left column: fixed 265px width
            ui.allocate_ui_with_layout(
                egui::vec2(265.0, total_avail.y),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    let vis_card = card_frame().show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(egui::RichText::new("Receiving status").size(12.5).color(egui::Color32::from_rgb(0x9a, 0xa0, 0xa6)));
                        ui.add_space(4.0);
                        ui.label(egui::RichText::new(Self::vis_label(&self.payload.visibility)).size(16.5).strong());
                        ui.add_space(2.0);
                        ui.label(
                            egui::RichText::new(format!("Visible as {}", self.payload.device_name))
                                .size(12.5)
                                .color(egui::Color32::from_rgb(0x9a, 0xa0, 0xa6)),
                        );
                        ui.add_space(14.0);
                        full_width_pill_button(ui, "Change visibility")
                    });
                    if vis_card.inner.clicked() {
                        self.vis_dropdown_pos = egui::pos2(vis_card.response.rect.right() + 14.0, vis_card.response.rect.top());
                        self.vis_dropdown_open = !self.vis_dropdown_open;
                    }

                    ui.add_space(14.0);
                    card_frame().show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(egui::RichText::new("Received files").size(16.0).strong());
                        ui.add_space(4.0);
                        let count = self.payload.recent_files.len();
                        let dir_name = Path::new(&self.payload.download_dir)
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or("Quick Share");
                        let sub = if count > 0 {
                            format!("{count} file{} in {dir_name}", if count == 1 { "" } else { "s" })
                        } else {
                            format!("Saved to {dir_name}")
                        };
                        ui.label(egui::RichText::new(sub).size(12.5).color(egui::Color32::from_rgb(0x9a, 0xa0, 0xa6)));
                        ui.add_space(14.0);
                        if full_width_pill_button(ui, "Open Folder").clicked() {
                            open_path_in_os(&self.payload.download_dir);
                        }
                    });
                },
            );

            ui.add_space(16.0);

            // Right column: Dashed Drop Zone filling remaining width & height
            let drop_size = egui::vec2(ui.available_width(), total_avail.y.max(300.0));
            let (drop_rect, _) = ui.allocate_exact_size(drop_size, egui::Sense::hover());
            let hovering = ctx.input(|i| !i.raw.hovered_files.is_empty());
            let hover_t = ctx.animate_bool(egui::Id::new("qs_drop_hover"), hovering);
            let lerp = |a: u8, b: u8| -> u8 { ((a as f32) + ((b as f32) - (a as f32)) * hover_t).round() as u8 };
            let border_color = egui::Color32::from_rgb(lerp(0x4a, 0xa8), lerp(0x4d, 0xc7), lerp(0x52, 0xfa));
            let bg_color = egui::Color32::from_rgb(lerp(0x22, 0x28), lerp(0x22, 0x35), lerp(0x25, 0x4d));
            ui.painter().rect_filled(drop_rect, 18.0, bg_color);
            draw_dashed_rounded_rect(ui.painter(), drop_rect, 18.0, egui::Stroke::new(1.8_f32, border_color));

            let content_rect = drop_rect.shrink(24.0);
            ui.scope_builder(egui::UiBuilder::new().max_rect(content_rect), |ui| {
                ui.vertical_centered(|ui| {
                    let top_pad = ((content_rect.height() - 175.0) * 0.45).max(32.0);
                    ui.add_space(top_pad);
                    draw_paper_plane_icon(ui, 44.0);
                    ui.add_space(14.0);
                    ui.label(egui::RichText::new("Drop files or folders to send").size(16.5).strong());
                    ui.add_space(4.0);
                    ui.label(
                        egui::RichText::new("Share photos, videos, or documents with nearby devices")
                            .size(12.5)
                            .color(egui::Color32::from_rgb(0x9a, 0xa0, 0xa6)),
                    );
                    ui.add_space(18.0);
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
            if back_icon_button(ui).clicked() {
                self.set_page(Page::Main);
            }
            ui.add_space(6.0);
            ui.label(egui::RichText::new("Send Files").size(18.5).strong());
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
                        self.set_page(Page::Main);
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

    fn ui_history(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.horizontal(|ui| {
            if back_icon_button(ui).clicked() {
                self.set_page(Page::Main);
            }
            ui.add_space(6.0);
            ui.label(egui::RichText::new("Received Files").size(18.5).strong());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if secondary_button(ui, "Open Folder").clicked() {
                    open_path_in_os(&self.payload.download_dir);
                }
            });
        });
        ui.add_space(10.0);

        // Filter chips + inline search box
        ui.horizontal(|ui| {
            ui.spacing_mut().button_padding = egui::vec2(14.0, 7.0);
            ui.spacing_mut().item_spacing.x = 8.0;
            for (f, lbl) in [
                (HistoryFilter::All, "All"),
                (HistoryFilter::Images, "Images"),
                (HistoryFilter::Docs, "PDFs & Docs"),
                (HistoryFilter::Other, "Other"),
            ] {
                let count = self
                    .payload
                    .recent_files
                    .iter()
                    .filter(|rf| f == HistoryFilter::All || file_category(&rf.name) == f)
                    .count();
                let chip_text = if count > 0 {
                    format!("{lbl} ({count})")
                } else {
                    lbl.to_string()
                };
                let active = self.history_filter == f;
                let btn = egui::Button::new(
                    egui::RichText::new(chip_text)
                        .size(12.5)
                        .color(if active {
                            egui::Color32::from_rgb(0x06, 0x2e, 0x6f)
                        } else {
                            egui::Color32::from_rgb(0xc4, 0xc7, 0xc5)
                        })
                        .strong(),
                )
                .fill(if active {
                    egui::Color32::from_rgb(0xa8, 0xc7, 0xfa)
                } else {
                    egui::Color32::from_rgb(0x2a, 0x2a, 0x2e)
                })
                .corner_radius(16.0)
                .min_size(egui::vec2(0.0, 32.0));
                if ui.add(btn).clicked() {
                    self.history_filter = f;
                }
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let search_w = ui.available_width().clamp(130.0, 210.0);
                egui::Frame::NONE
                    .fill(egui::Color32::from_rgb(0x1c, 0x1c, 0x1e))
                    .stroke(egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(0x3c, 0x40, 0x43)))
                    .corner_radius(16.0)
                    .inner_margin(egui::Margin::symmetric(12, 6))
                    .show(ui, |ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut self.history_search)
                                .frame(false)
                                .hint_text("Search files...")
                                .desired_width(search_w - 24.0),
                        );
                    });
            });
        });
        ui.add_space(12.0);

        let query = self.history_search.trim().to_ascii_lowercase();
        let filtered: Vec<RecentFileItem> = self
            .payload
            .recent_files
            .iter()
            .filter(|rf| self.history_filter == HistoryFilter::All || file_category(&rf.name) == self.history_filter)
            .filter(|rf| query.is_empty() || rf.name.to_ascii_lowercase().contains(&query))
            .cloned()
            .collect();

        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            if filtered.is_empty() {
                card_frame().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.vertical_centered(|ui| {
                        ui.add_space(18.0);
                        ui.label(egui::RichText::new("No matching received files").size(15.0).strong());
                        ui.add_space(4.0);
                        ui.label(
                            egui::RichText::new(if query.is_empty() {
                                "Files you receive via Quick Share or AirDrop will appear here"
                            } else {
                                "Try a different search term or category filter"
                            })
                            .size(12.5)
                            .color(egui::Color32::from_rgb(0x9a, 0xa0, 0xa6)),
                        );
                        ui.add_space(18.0);
                    });
                });
            } else {
                for rf in &filtered {
                    let (_, bg, fg) = file_badge(&rf.name);
                    let cat = file_category(&rf.name);
                    let rel = format_relative_time(rf.modified);
                    card_frame().show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            draw_file_type_tile(ui, cat, bg, fg);
                            ui.add_space(10.0);
                            ui.vertical(|ui| {
                                ui.add(
                                    egui::Label::new(egui::RichText::new(&rf.name).size(14.5).strong())
                                        .truncate(),
                                );
                                ui.add_space(2.0);
                                ui.label(
                                    egui::RichText::new(format!("{} • {rel}", format_bytes(rf.size)))
                                        .size(12.0)
                                        .color(egui::Color32::from_rgb(0x9a, 0xa0, 0xa6)),
                                );
                            });
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if secondary_button(ui, "Open").clicked() {
                                    open_path_in_os(&rf.path);
                                }
                                ui.add_space(6.0);
                                let share_btn = egui::Button::new(
                                    egui::RichText::new("Share")
                                        .size(13.0)
                                        .color(egui::Color32::from_rgb(0xa8, 0xc7, 0xfa)),
                                )
                                .fill(egui::Color32::from_rgb(0x28, 0x35, 0x4d))
                                .corner_radius(18.0)
                                .min_size(egui::vec2(72.0, 34.0));
                                if ui.add(share_btn).on_hover_text("Forward to a nearby device").clicked() {
                                    self.selected_files.clear();
                                    self.add_selected_files(vec![PathBuf::from(&rf.path)], ctx);
                                }
                            });
                        });
                    });
                    ui.add_space(8.0);
                }
            }
        });
    }

    fn ui_settings(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.horizontal(|ui| {
            if back_icon_button(ui).clicked() {
                self.set_page(Page::Main);
            }
            ui.add_space(6.0);
            ui.label(egui::RichText::new("Settings").size(18.5).strong());
        });
        ui.add_space(12.0);

        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            // Google Account card
            card_frame().show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(
                            egui::RichText::new(self.payload.google_email.as_deref().unwrap_or("Google Account"))
                                .size(15.5)
                                .strong(),
                        );
                        ui.add_space(2.0);
                        ui.label(
                            egui::RichText::new(if self.payload.google_email.is_some() {
                                "Signed in • Contacts visibility enabled"
                            } else {
                                "Not signed in • Sign in to enable Contacts visibility"
                            })
                            .size(12.5)
                            .color(egui::Color32::from_rgb(0x9a, 0xa0, 0xa6)),
                        );
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if self.payload.google_email.is_some() {
                            if secondary_button(ui, "Sign out").clicked() {
                                let _ = std::process::Command::new(&self.exe_path).arg("logout").spawn();
                                self.payload.google_email = None;
                                if self.payload.visibility == "contacts" {
                                    self.payload.visibility = "everyone".to_string();
                                }
                                self.set_toast("Signed out of Google account");
                            }
                        } else if self.logging_in {
                            ui.spinner();
                            ui.label(
                                egui::RichText::new("Waiting for browser...")
                                    .size(12.5)
                                    .color(egui::Color32::from_rgb(0x9a, 0xa0, 0xa6)),
                            );
                        } else if primary_button(ui, "Sign in").clicked() {
                            if !self.payload.has_client_id && self.client_id_input.trim().is_empty() {
                                self.set_toast("Paste a Google OAuth Client ID below first");
                            } else {
                                self.start_login(ctx);
                            }
                        }
                    });
                });
                if self.payload.google_email.is_none() && !self.payload.has_client_id {
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        let input_w = (ui.available_width() - 142.0).max(160.0);
                        egui::Frame::NONE
                            .fill(egui::Color32::from_rgb(0x1c, 0x1c, 0x1e))
                            .stroke(egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(0x3c, 0x40, 0x43)))
                            .corner_radius(10.0)
                            .inner_margin(egui::Margin::symmetric(12, 8))
                            .show(ui, |ui| {
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.client_id_input)
                                        .frame(false)
                                        .hint_text("Google OAuth Desktop Client ID (*.apps.googleusercontent.com)")
                                        .desired_width(input_w - 24.0),
                                );
                            });
                        ui.add_space(8.0);
                        if secondary_button(ui, "Get Client ID").clicked() {
                            open_path_in_os("https://console.cloud.google.com/apis/credentials");
                        }
                    });
                }
            });

            ui.add_space(12.0);
            // Device name card
            card_frame().show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(egui::RichText::new("Device name").size(15.5).strong());
                ui.add_space(2.0);
                ui.label(
                    egui::RichText::new("Shown to nearby devices when sharing")
                        .size(12.5)
                        .color(egui::Color32::from_rgb(0x9a, 0xa0, 0xa6)),
                );
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    let input_w = (ui.available_width() - 106.0).max(160.0);
                    egui::Frame::NONE
                        .fill(egui::Color32::from_rgb(0x1c, 0x1c, 0x1e))
                        .stroke(egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(0x3c, 0x40, 0x43)))
                        .corner_radius(10.0)
                        .inner_margin(egui::Margin::symmetric(12, 8))
                        .show(ui, |ui| {
                            ui.add(
                                egui::TextEdit::singleline(&mut self.name_input)
                                    .frame(false)
                                    .desired_width(input_w - 24.0),
                            );
                        });
                    ui.add_space(8.0);
                    let save_btn = egui::Button::new(
                        egui::RichText::new("Save")
                            .size(13.5)
                            .color(egui::Color32::from_rgb(0x06, 0x2e, 0x6f))
                            .strong(),
                    )
                    .fill(egui::Color32::from_rgb(0xa8, 0xc7, 0xfa))
                    .corner_radius(18.0)
                    .min_size(egui::vec2(88.0, 36.0));
                    if ui.add(save_btn).clicked() && !self.name_input.trim().is_empty() {
                        let new_name = self.name_input.trim().to_string();
                        let _ = std::process::Command::new(&self.exe_path)
                            .args(["rename", &new_name])
                            .spawn();
                        self.payload.device_name = new_name.clone();
                        self.set_toast(format!("Device name updated to {new_name}"));
                    }
                });
            });

            ui.add_space(12.0);
            // Visibility card (compact dropdown selector)
            card_frame().show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(egui::RichText::new("Who can share with you").size(15.5).strong());
                        ui.add_space(2.0);
                        ui.label(
                            egui::RichText::new("Choose who can discover this device")
                                .size(12.5)
                                .color(egui::Color32::from_rgb(0x9a, 0xa0, 0xa6)),
                        );
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let label = Self::vis_label(&self.payload.visibility);
                        let (btn_rect, btn_resp) = ui.allocate_exact_size(egui::vec2(196.0, 38.0), egui::Sense::click());
                        let bg = if self.vis_dropdown_open || btn_resp.hovered() {
                            egui::Color32::from_rgb(0x3e, 0x3e, 0x43)
                        } else {
                            egui::Color32::from_rgb(0x33, 0x33, 0x37)
                        };
                        ui.painter().rect_filled(btn_rect, 19.0, bg);
                        ui.painter().text(
                            egui::pos2(btn_rect.left() + 16.0, btn_rect.center().y),
                            egui::Align2::LEFT_CENTER,
                            label,
                            egui::FontId::proportional(13.5),
                            egui::Color32::from_rgb(0xf1, 0xf3, 0xf4),
                        );
                        // Chevron down
                        let cx = btn_rect.right() - 18.0;
                        let cy = btn_rect.center().y;
                        let st = egui::Stroke::new(1.6_f32, egui::Color32::from_rgb(0xe8, 0xea, 0xed));
                        ui.painter().line_segment([egui::pos2(cx - 4.0, cy - 2.0), egui::pos2(cx, cy + 2.5)], st);
                        ui.painter().line_segment([egui::pos2(cx, cy + 2.5), egui::pos2(cx + 4.0, cy - 2.0)], st);
                        if btn_resp.clicked() {
                            self.vis_dropdown_pos = egui::pos2(btn_rect.right() - 296.0, btn_rect.bottom() + 6.0);
                            self.vis_dropdown_open = !self.vis_dropdown_open;
                        }
                    });
                });
            });

            ui.add_space(12.0);
            // Receiving folder card
            card_frame().show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(egui::RichText::new("Receiving directory").size(15.5).strong());
                ui.add_space(2.0);
                ui.label(
                    egui::RichText::new("Folder where incoming files are saved")
                        .size(12.5)
                        .color(egui::Color32::from_rgb(0x9a, 0xa0, 0xa6)),
                );
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    let path_w = (ui.available_width() - 196.0).max(140.0);
                    egui::Frame::NONE
                        .fill(egui::Color32::from_rgb(0x1c, 0x1c, 0x1e))
                        .stroke(egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(0x3c, 0x40, 0x43)))
                        .corner_radius(10.0)
                        .inner_margin(egui::Margin::symmetric(12, 8))
                        .show(ui, |ui| {
                            ui.set_width(path_w - 24.0);
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(&self.payload.download_dir)
                                        .size(13.0)
                                        .color(egui::Color32::from_rgb(0xe8, 0xea, 0xed)),
                                )
                                .truncate(),
                            );
                        });
                    ui.add_space(8.0);
                    if secondary_button(ui, "Open").clicked() {
                        open_path_in_os(&self.payload.download_dir);
                    }
                    ui.add_space(6.0);
                    let browse_btn = egui::Button::new(
                        egui::RichText::new("Browse")
                            .size(13.5)
                            .color(egui::Color32::from_rgb(0x06, 0x2e, 0x6f))
                            .strong(),
                    )
                    .fill(egui::Color32::from_rgb(0xa8, 0xc7, 0xfa))
                    .corner_radius(18.0)
                    .min_size(egui::vec2(88.0, 36.0));
                    if ui.add(browse_btn).clicked()
                        && let Some(folder) = rfd::FileDialog::new()
                            .set_title("Choose receiving folder")
                            .set_directory(&self.payload.download_dir)
                            .pick_folder()
                    {
                        let path_str = folder.display().to_string();
                        let _ = std::process::Command::new(&self.exe_path)
                            .args(["download-dir", &path_str])
                            .spawn();
                        self.payload.download_dir = path_str.clone();
                        self.set_toast(format!("Receiving directory set to {path_str}"));
                    }
                });
            });

            ui.add_space(12.0);
            // Health card
            card_frame().show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(egui::RichText::new("System & Radio Status").size(15.5).strong());
                ui.add_space(10.0);
                for (idx, item) in self.payload.health.iter().enumerate() {
                    if idx > 0 {
                        ui.add_space(6.0);
                    }
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(&item.name).size(13.5));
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
                            egui::Frame::NONE
                                .fill(bg)
                                .corner_radius(10.0)
                                .inner_margin(egui::Margin::symmetric(10, 3))
                                .show(ui, |ui| {
                                    ui.label(egui::RichText::new(txt).color(fg).size(11.5).strong());
                                });
                            ui.add_space(6.0);
                            egui::Frame::NONE
                                .fill(egui::Color32::from_rgb(0x2f, 0x30, 0x34))
                                .corner_radius(10.0)
                                .inner_margin(egui::Margin::symmetric(10, 3))
                                .show(ui, |ui| {
                                    ui.label(
                                        egui::RichText::new(&item.priority)
                                            .color(egui::Color32::from_rgb(0x9a, 0xa0, 0xa6))
                                            .size(11.5),
                                    );
                                });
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
            .with_app_id("org.quickshare.dashboard")
            .with_icon(std::sync::Arc::new(quickshare_window_icon()))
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
            .with_app_id("org.quickshare.dashboard")
            .with_icon(std::sync::Arc::new(quickshare_window_icon()))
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
