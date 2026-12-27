use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gtk4 as gtk;
use gtk4::cairo;
use gtk4::gdk_pixbuf::{Pixbuf, PixbufLoader};
use gtk4::glib;
use gtk4::prelude::*;
use serde_json::{json, Value};
use tokio::sync::mpsc;

use crate::audio::AudioPlayer;
use crate::bridge::{BridgeRequest, BridgeShared, UiMessage};
use crate::controller::{AppEvent, Controller};
use crate::ffmpeg;
use crate::net::APP_NAME;

const CSS: &str = r#"
window, .root { background-color: #05080f; color: #f8fafc; font-family: sans-serif; }
.modal-win { background-color: #0b1220; }
.topbar { background-color: #0b1220; padding: 7px 12px; border-bottom: 1px solid rgba(56,189,248,0.25); }
.brand { font-weight: 700; font-size: 14px; color: #f8fafc; }
.status-text { color: #cbd5e1; font-size: 12px; }
.status-dot { min-width: 9px; min-height: 9px; border-radius: 99px; background-color: #94a3b8; }
.status-dot.connected { background-color: #10b981; }
.status-dot.error { background-color: #f43f5e; }
.status-dot.searching { background-color: #f59e0b; }
button { border-radius: 9px; padding: 6px 10px; background-image: none; background-color: #172033; color: #f8fafc; border: 1px solid rgba(56,189,248,0.25); box-shadow: none; text-shadow: none; min-height: 0; }
button:hover { background-color: #1e3a5f; border-color: #38bdf8; }
.top-btn { padding: 6px 12px; font-size: 12px; font-weight: 600; }
.stage { background-color: #000; }
.picture { background-color: #000; }
.no-signal { padding: 20px; }
.no-signal-title { font-size: 19px; font-weight: 700; color: #f8fafc; }
.no-signal-text { color: #94a3b8; font-size: 12px; }
.chip { background-color: #0f172a; border: 1px solid rgba(56,189,248,0.3); border-radius: 99px; padding: 4px 12px; color: #7dd3fc; font-size: 11px; }
.paused { background-color: rgba(0,0,0,0.72); color: #f8fafc; padding: 8px 18px; border-radius: 10px; font-weight: 600; }
.dock { background-color: rgba(9,13,22,0.97); padding: 6px 8px; border-top: 1px solid rgba(56,189,248,0.25); }
.dock-row { margin: 0; }
.dock-btn { padding: 5px 4px; font-size: 11px; font-weight: 600; min-width: 0; min-height: 46px; }
.dock-btn.active { background-color: rgba(56,189,248,0.25); border-color: #38bdf8; color: #7dd3fc; }
.dock-btn.danger { border-color: rgba(244,63,94,0.5); color: #fda4af; }
.dock-btn.danger:hover { background-color: rgba(244,63,94,0.25); }
.dock-btn.density-compact { padding: 4px 3px; min-height: 40px; }
.dock-btn.density-tiny { padding: 3px 2px; min-height: 34px; }
.dock-label { font-size: 12px; font-weight: 600; }
.dock-label.density-compact-label { font-size: 11px; }
.dock-label.density-tiny-label { font-size: 9px; }
.dock-select { min-width: 0; min-height: 46px; }
.dock-select button { padding: 5px 6px; font-size: 12px; min-height: 44px; }
.dock-select.density-compact, .dock-select.density-compact button { min-height: 40px; }
.dock-select.density-compact button { padding: 4px 4px; font-size: 11px; }
.dock-select.density-tiny, .dock-select.density-tiny button { min-height: 34px; }
.dock-select.density-tiny button { padding: 3px 3px; font-size: 10px; }
.top-btn { padding: 5px 9px; font-size: 12px; font-weight: 600; min-width: 0; }
.top-label { font-size: 12px; font-weight: 600; }
.top-label.density-compact-label { font-size: 11px; }
.top-label.density-tiny-label { font-size: 10px; }
.top-btn.density-compact { padding: 4px 7px; }
.top-btn.density-tiny { padding: 3px 5px; }
popover > contents { background-color: #0b1220; color: #f8fafc; border: 1px solid rgba(56,189,248,0.3); border-radius: 14px; padding: 12px; box-shadow: none; }
popover { background-color: transparent; }
.panel-title { color: #38bdf8; font-weight: 700; font-size: 13px; }
.panel-box { background-color: #0f172a; border: 1px solid rgba(56,189,248,0.2); border-radius: 10px; padding: 10px; }
.hint { color: #94a3b8; font-size: 11px; }
.info { color: #94a3b8; font-size: 11px; }
.device-btn { padding: 8px 10px; font-size: 12px; font-weight: 500; }
.row-label { font-size: 12px; font-weight: 600; color: #e2e8f0; }
.value-label { font-size: 12px; font-weight: 700; color: #7dd3fc; }
.toast { background-color: rgba(15,23,42,0.96); border: 1px solid #38bdf8; border-radius: 99px; padding: 6px 16px; color: #e2e8f0; font-size: 12px; }
scale trough { background-color: #1e293b; min-height: 6px; border-radius: 99px; }
scale highlight { background-color: #38bdf8; border-radius: 99px; }
scale slider { background-color: #f8fafc; min-width: 14px; min-height: 14px; border-radius: 99px; }
entry { background-color: #05080f; color: #f8fafc; border: 1px solid rgba(56,189,248,0.3); border-radius: 8px; padding: 6px 9px; }
switch { background-color: #1e293b; border: 1px solid rgba(148,163,184,0.35); border-radius: 99px; }
switch:checked { background-color: rgba(56,189,248,0.35); border-color: #38bdf8; }
switch slider { background-color: #94a3b8; border-radius: 99px; min-width: 16px; min-height: 16px; }
switch:checked slider { background-color: #38bdf8; }
.modal-title { font-size: 16px; font-weight: 700; color: #f8fafc; }
.modal-text { font-size: 12.5px; color: #cbd5e1; }
.btn-primary { background-color: #38bdf8; color: #05080f; border-color: #38bdf8; font-weight: 700; }
.btn-primary:hover { background-color: #7dd3fc; }
.btn-danger { background-color: #f43f5e; color: #ffffff; border-color: #f43f5e; font-weight: 700; }
.btn-danger:hover { background-color: #fb7185; }
.link-btn { padding: 10px 12px; font-size: 12px; font-weight: 600; }
"#;

const LOGO_PNG: &[u8] = include_bytes!("../ui/logo.png");

fn pixbuf_from_bytes(bytes: &[u8]) -> Option<Pixbuf> {
    let loader = PixbufLoader::new();
    loader.write(bytes).ok()?;
    loader.close().ok()?;
    loader.pixbuf()
}

#[derive(Clone, Copy)]
enum IconKind {
    SwitchCamera,
    Video,
    Mic,
    Focus,
    AutoRotate,
    FlipH,
    FlipV,
    Fit,
    Exit,
    Connect,
    Settings,
}

#[allow(unused_must_use)]
fn rounded_rect_path(cr: &cairo::Context, x: f64, y: f64, w: f64, h: f64, r: f64) {
    let r = r.min(w / 2.0).min(h / 2.0);
    cr.new_sub_path();
    cr.arc(x + w - r, y + r, r, -std::f64::consts::FRAC_PI_2, 0.0);
    cr.arc(x + w - r, y + h - r, r, 0.0, std::f64::consts::FRAC_PI_2);
    cr.arc(x + r, y + h - r, r, std::f64::consts::FRAC_PI_2, std::f64::consts::PI);
    cr.arc(x + r, y + r, r, std::f64::consts::PI, 3.0 * std::f64::consts::FRAC_PI_2);
    cr.close_path();
}

#[allow(unused_must_use)]
fn arrow_head(cr: &cairo::Context, x: f64, y: f64, direction: f64, len: f64) {
    let a1 = direction + 2.65;
    let a2 = direction - 2.65;
    cr.move_to(x, y);
    cr.line_to(x + len * a1.cos(), y + len * a1.sin());
    cr.move_to(x, y);
    cr.line_to(x + len * a2.cos(), y + len * a2.sin());
}

/// Desenha ícones vetoriais minimalistas em uma grade 24x24 com traço
/// proporcional ao tamanho final — nítidos em qualquer escala da janela.
#[allow(unused_must_use)]
fn draw_icon(cr: &cairo::Context, kind: IconKind) {
    let pi = std::f64::consts::PI;
    cr.set_line_width(1.85);
    cr.set_line_cap(cairo::LineCap::Round);
    cr.set_line_join(cairo::LineJoin::Round);
    match kind {
        IconKind::SwitchCamera => {
            let r = 7.4;
            let end_top = -pi * 0.10;
            cr.arc(12.0, 12.0, r, -pi * 0.90, end_top);
            cr.stroke();
            arrow_head(
                cr,
                12.0 + r * end_top.cos(),
                12.0 + r * end_top.sin(),
                end_top + pi / 2.0,
                3.2,
            );
            cr.stroke();
            let end_bottom = pi * 0.90;
            cr.arc(12.0, 12.0, r, pi * 0.10, end_bottom);
            cr.stroke();
            arrow_head(
                cr,
                12.0 + r * end_bottom.cos(),
                12.0 + r * end_bottom.sin(),
                end_bottom + pi / 2.0,
                3.2,
            );
            cr.stroke();
        }
        IconKind::Video => {
            rounded_rect_path(cr, 3.0, 6.5, 12.5, 11.0, 2.4);
            cr.move_to(15.5, 10.5);
            cr.line_to(21.0, 7.5);
            cr.line_to(21.0, 16.5);
            cr.line_to(15.5, 13.5);
            cr.close_path();
            cr.stroke();
        }
        IconKind::Mic => {
            rounded_rect_path(cr, 9.0, 2.8, 6.0, 10.8, 3.0);
            cr.stroke();
            cr.move_to(5.5, 11.2);
            cr.curve_to(5.5, 14.8, 8.4, 17.5, 12.0, 17.5);
            cr.curve_to(15.6, 17.5, 18.5, 14.8, 18.5, 11.2);
            cr.stroke();
            cr.move_to(12.0, 17.5);
            cr.line_to(12.0, 21.0);
            cr.move_to(8.5, 21.0);
            cr.line_to(15.5, 21.0);
            cr.stroke();
        }
        IconKind::Focus => {
            cr.move_to(3.5, 8.0);
            cr.line_to(3.5, 5.5);
            cr.line_to(5.5, 3.5);
            cr.line_to(8.0, 3.5);
            cr.move_to(16.0, 3.5);
            cr.line_to(18.5, 3.5);
            cr.line_to(20.5, 5.5);
            cr.line_to(20.5, 8.0);
            cr.move_to(20.5, 16.0);
            cr.line_to(20.5, 18.5);
            cr.line_to(18.5, 20.5);
            cr.line_to(16.0, 20.5);
            cr.move_to(8.0, 20.5);
            cr.line_to(5.5, 20.5);
            cr.line_to(3.5, 18.5);
            cr.line_to(3.5, 16.0);
            cr.stroke();
            cr.arc(12.0, 12.0, 2.8, 0.0, 2.0 * pi);
            cr.stroke();
        }
        IconKind::AutoRotate => {
            rounded_rect_path(cr, 8.2, 3.4, 7.6, 14.2, 1.8);
            cr.stroke();
            let r = 9.0;
            let start = pi * 0.18;
            let end = pi * 0.82;
            cr.arc(12.0, 11.5, r, start, end);
            cr.stroke();
            arrow_head(
                cr,
                12.0 + r * end.cos(),
                11.5 + r * end.sin(),
                end + pi / 2.0,
                3.0,
            );
            cr.stroke();
        }
        IconKind::FlipH => {
            cr.move_to(12.0, 3.0);
            cr.line_to(12.0, 21.0);
            cr.stroke();
            cr.move_to(9.0, 8.0);
            cr.line_to(5.0, 12.0);
            cr.line_to(9.0, 16.0);
            cr.move_to(15.0, 8.0);
            cr.line_to(19.0, 12.0);
            cr.line_to(15.0, 16.0);
            cr.stroke();
        }
        IconKind::FlipV => {
            cr.move_to(3.0, 12.0);
            cr.line_to(21.0, 12.0);
            cr.stroke();
            cr.move_to(8.0, 9.0);
            cr.line_to(12.0, 5.0);
            cr.line_to(16.0, 9.0);
            cr.move_to(8.0, 15.0);
            cr.line_to(12.0, 19.0);
            cr.line_to(16.0, 15.0);
            cr.stroke();
        }
        IconKind::Fit => {
            cr.move_to(3.5, 8.0);
            cr.line_to(3.5, 5.5);
            cr.line_to(5.5, 3.5);
            cr.line_to(8.0, 3.5);
            cr.move_to(16.0, 3.5);
            cr.line_to(18.5, 3.5);
            cr.line_to(20.5, 5.5);
            cr.line_to(20.5, 8.0);
            cr.move_to(20.5, 16.0);
            cr.line_to(20.5, 18.5);
            cr.line_to(18.5, 20.5);
            cr.line_to(16.0, 20.5);
            cr.move_to(8.0, 20.5);
            cr.line_to(5.5, 20.5);
            cr.line_to(3.5, 18.5);
            cr.line_to(3.5, 16.0);
            cr.stroke();
        }
        IconKind::Exit => {
            let start = -pi / 2.0 + 0.55;
            let end = 3.0 * pi / 2.0 - 0.55;
            cr.arc(12.0, 12.5, 7.2, start, end);
            cr.stroke();
            cr.move_to(12.0, 3.2);
            cr.line_to(12.0, 11.0);
            cr.stroke();
        }
        IconKind::Connect => {
            cr.set_line_width(1.75);
            let center_y = 18.5;
            for r in [3.8, 7.6, 11.4] {
                cr.arc(12.0, center_y, r, -pi * 0.78, -pi * 0.22);
                cr.stroke();
            }
            cr.arc(12.0, center_y, 1.15, 0.0, 2.0 * pi);
            cr.fill();
        }
        IconKind::Settings => {
            for (y, knob_x) in [(6.5, 8.0), (12.0, 16.0), (17.5, 10.0)] {
                cr.move_to(3.0, y);
                cr.line_to(21.0, y);
                cr.stroke();
                cr.arc(knob_x, y, 2.1, 0.0, 2.0 * pi);
                cr.stroke();
            }
        }
    }
}

fn icon_widget(kind: IconKind) -> gtk::DrawingArea {
    let area = gtk::DrawingArea::new();
    area.set_content_width(24);
    area.set_content_height(24);
    area.set_halign(gtk::Align::Center);
    area.set_valign(gtk::Align::Center);
    area.set_draw_func(move |area, cr, width, height| {
        let color = area.style_context().color();
        let size = (width.min(height) as f64) * 0.86;
        if size <= 1.0 {
            return;
        }
        let offset_x = (width as f64 - size) / 2.0;
        let offset_y = (height as f64 - size) / 2.0;
        cr.save().ok();
        cr.translate(offset_x, offset_y);
        cr.scale(size / 24.0, size / 24.0);
        cr.set_source_rgba(
            color.red() as f64,
            color.green() as f64,
            color.blue() as f64,
            color.alpha() as f64,
        );
        draw_icon(cr, kind);
        cr.restore().ok();
    });
    area
}

#[derive(Clone)]
enum DensityWidget {
    Button(gtk::Button),
    Combo(gtk::ComboBoxText),
}

impl DensityWidget {
    fn add_class(&self, class: &str) {
        match self {
            DensityWidget::Button(w) => w.add_css_class(class),
            DensityWidget::Combo(w) => w.add_css_class(class),
        }
    }
    fn remove_class(&self, class: &str) {
        match self {
            DensityWidget::Button(w) => w.remove_css_class(class),
            DensityWidget::Combo(w) => w.remove_css_class(class),
        }
    }
}

struct DensityItem {
    widget: DensityWidget,
    icon: Option<gtk::DrawingArea>,
    label: Option<gtk::Label>,
}

fn icon_button(
    kind: IconKind,
    text: &str,
    button_class: &str,
    label_class: &str,
    horizontal: bool,
    icon_size: i32,
) -> (gtk::Button, gtk::DrawingArea, gtk::Label) {
    let button = gtk::Button::new();
    button.add_css_class(button_class);
    button.set_valign(gtk::Align::Fill);
    let content = gtk::Box::new(
        if horizontal {
            gtk::Orientation::Horizontal
        } else {
            gtk::Orientation::Vertical
        },
        3,
    );
    content.set_halign(gtk::Align::Center);
    content.set_valign(gtk::Align::Center);
    let icon = icon_widget(kind);
    icon.set_content_width(icon_size);
    icon.set_content_height(icon_size);
    let label = gtk::Label::new(Some(text));
    label.add_css_class(label_class);
    label.set_ellipsize(gtk::pango::EllipsizeMode::End);
    label.set_justify(gtk::Justification::Center);
    label.set_max_width_chars(12);
    content.append(&icon);
    content.append(&label);
    button.set_child(Some(&content));
    (button, icon, label)
}

fn apply_density(items: &[DensityItem], width: i32) {
    let bucket = if width < 560 {
        0
    } else if width < 860 {
        1
    } else {
        2
    };
    let icon_px = [16, 20, 24][bucket];
    let density_class = match bucket {
        0 => Some("density-tiny"),
        1 => Some("density-compact"),
        _ => None,
    };
    let label_class = match bucket {
        0 => Some("density-tiny-label"),
        1 => Some("density-compact-label"),
        _ => None,
    };
    for item in items {
        for class in ["density-tiny", "density-compact"] {
            if density_class == Some(class) {
                item.widget.add_class(class);
            } else {
                item.widget.remove_class(class);
            }
        }
        if let Some(icon) = &item.icon {
            icon.set_content_width(icon_px);
            icon.set_content_height(icon_px);
            icon.queue_draw();
        }
        if let Some(label) = &item.label {
            for class in ["density-tiny-label", "density-compact-label"] {
                if label_class == Some(class) {
                    label.add_css_class(class);
                } else {
                    label.remove_css_class(class);
                }
            }
        }
    }
}

fn known_resolution(value: &str) -> bool {
    matches!(value, "480p" | "720p" | "1080p" | "2k" | "4k")
}

fn infer_resolution_label(width: u64, height: u64) -> Option<&'static str> {
    let max_side = width.max(height);
    if max_side >= 3000 {
        Some("4k")
    } else if max_side >= 2000 {
        Some("2k")
    } else if max_side >= 1600 {
        Some("1080p")
    } else if max_side >= 1000 {
        Some("720p")
    } else if max_side > 0 {
        Some("480p")
    } else {
        None
    }
}

pub struct Ui {
    app: gtk::Application,
    window: gtk::ApplicationWindow,
    cmd_tx: mpsc::UnboundedSender<BridgeRequest>,
    next_id: u64,
    local_info_req: Option<u64>,
    audio: AudioPlayer,
    quitting: Rc<Cell<bool>>,

    picture: gtk::Picture,
    icons: Vec<gtk::DrawingArea>,
    no_signal: gtk::Box,
    no_signal_title: gtk::Label,
    no_signal_text: gtk::Label,
    no_signal_chip: gtk::Label,
    paused_label: gtk::Label,
    status_dot: gtk::Label,
    status_text: gtk::Label,
    res_combo: gtk::ComboBoxText,
    fps_combo: gtk::ComboBoxText,
    btn_video: gtk::Button,
    btn_mic: gtk::Button,
    btn_auto_rot: gtk::Button,
    btn_flip_h: gtk::Button,
    btn_flip_v: gtk::Button,
    btn_fit: gtk::Button,
    auto_switch: gtk::Switch,
    auto_mode_label: gtk::Label,
    device_list: gtk::Box,
    manual_entry: gtk::Entry,
    local_info: gtk::Label,
    connect_popover: gtk::Popover,
    gear_popover: gtk::Popover,
    volume_val: gtk::Label,
    mute_btn: gtk::Button,
    vcam_state: gtk::Label,
    vcam_msg: gtk::Label,
    vcam_btn: gtk::Button,
    stats_res: gtk::Label,
    stats_line: gtk::Label,
    update_status: gtk::Label,
    update_period: gtk::ComboBoxText,
    update_notify: gtk::Switch,
    update_action_btn: gtk::Button,
    update_check_btn: gtk::Button,
    update_syncing: bool,
    last_update_phase: String,
    toast: gtk::Label,
    toast_token: u64,

    resolution: String,
    fps: u32,
    video_enabled: bool,
    audio_enabled: bool,
    auto_rotate: bool,
    flip_h: bool,
    flip_v: bool,
    fit_contain: bool,
    volume: u8,
    muted: bool,
    auto_connect: bool,
    syncing: bool,
}

impl Ui {
    fn send(&self, method: &str, params: Value) {
        let _ = self.cmd_tx.send(BridgeRequest {
            id: None,
            method: method.to_string(),
            params,
        });
    }

    fn invoke(&mut self, method: &str, params: Value) -> u64 {
        self.next_id = self.next_id.wrapping_add(1).max(1);
        let id = self.next_id;
        let _ = self.cmd_tx.send(BridgeRequest {
            id: Some(id),
            method: method.to_string(),
            params,
        });
        id
    }

    fn control(&self, payload: Value) {
        self.send("control", json!({ "payload": payload }));
    }

    fn show_toast(&mut self, text: &str) {
        self.toast_token = self.toast_token.wrapping_add(1);
        let token = self.toast_token;
        self.toast.set_text(text);
        self.toast.set_visible(true);
        let ui = CURRENT.with(|c| c.borrow().clone());
        if let Some(ui) = ui {
            glib::timeout_add_seconds_local_once(3, move || {
                let Ok(u) = ui.try_borrow() else { return; };
                if u.toast_token == token {
                    u.toast.set_visible(false);
                }
            });
        }
    }

    fn update_toggles(&self) {
        for (button, active) in [
            (&self.btn_video, self.video_enabled),
            (&self.btn_mic, self.audio_enabled),
            (&self.btn_auto_rot, self.auto_rotate),
            (&self.btn_flip_h, self.flip_h),
            (&self.btn_flip_v, self.flip_v),
            (&self.btn_fit, self.fit_contain),
        ] {
            if active {
                button.add_css_class("active");
            } else {
                button.remove_css_class("active");
            }
        }
        self.picture.set_content_fit(if self.fit_contain {
            gtk::ContentFit::Contain
        } else {
            gtk::ContentFit::Cover
        });
        for icon in &self.icons {
            icon.queue_draw();
        }
        self.paused_label.set_visible(!self.video_enabled);
        self.mute_btn
            .set_label(if self.muted { "Ativar som" } else { "Mudo" });
    }

    fn sync_resolution_combo(&mut self) {
        self.syncing = true;
        self.res_combo.set_active_id(Some(&self.resolution));
        self.syncing = false;
    }

    fn sync_fps_combo(&mut self) {
        self.syncing = true;
        self.fps_combo.set_active_id(Some(&self.fps.to_string()));
        self.syncing = false;
    }

    fn handle_status(&mut self, value: &Value) {
        let state = value
            .get("state")
            .and_then(|v| v.as_str())
            .unwrap_or("idle");
        let text = value
            .get("text")
            .and_then(|v| v.as_str())
            .unwrap_or("Pronto");
        let detail = value.get("detail").and_then(|v| v.as_str()).unwrap_or("");
        let transport = value
            .get("transport")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let device = value
            .get("deviceName")
            .and_then(|v| v.as_str())
            .unwrap_or("");

        for cls in ["connected", "error", "searching"] {
            self.status_dot.remove_css_class(cls);
        }
        let cls = match state {
            "connected" => "connected",
            "error" => "error",
            _ => "searching",
        };
        self.status_dot.add_css_class(cls);
        self.status_text.set_text(text);
        let mut tip = detail.to_string();
        if !transport.is_empty() {
            if !tip.is_empty() {
                tip.push_str(" • ");
            }
            tip.push_str(&transport.to_uppercase());
        }
        if !device.is_empty() {
            if !tip.is_empty() {
                tip.push_str(" • ");
            }
            tip.push_str(device);
        }
        self.status_text.set_tooltip_text(Some(&tip));

        match state {
            "connected" => {
                self.no_signal_title.set_text("Aguardando vídeo...");
                self.no_signal_text.set_text(detail);
                self.no_signal_chip.set_text(
                    device
                        .is_empty()
                        .then_some("Conectado")
                        .unwrap_or(device),
                );
            }
            "connecting" => {
                self.no_signal_title.set_text("Conectando...");
                self.no_signal_text.set_text(text);
                self.no_signal_chip.set_text("Conectando");
                self.no_signal.set_visible(true);
            }
            "error" => {
                self.no_signal_title.set_text("Não foi possível conectar");
                self.no_signal_text.set_text(if detail.is_empty() { text } else { detail });
                self.no_signal_chip.set_text("Erro");
                self.no_signal.set_visible(true);
            }
            _ => {
                self.no_signal_title.set_text("Procurando dispositivo...");
                self.no_signal_text
                    .set_text("Conecte via USB, Wi-Fi ou informe o IP do Android.");
                self.no_signal_chip.set_text("Aguardando dispositivo");
                self.no_signal.set_visible(true);
            }
        }
    }

    fn handle_devices(&mut self, value: &Value) {
        while let Some(child) = self.device_list.first_child() {
            self.device_list.remove(&child);
        }
        let Some(list) = value.as_array() else {
            return;
        };
        if list.is_empty() {
            let empty = gtk::Label::new(Some("Nenhum dispositivo encontrado ainda..."));
            empty.add_css_class("hint");
            empty.set_margin_top(4);
            empty.set_margin_bottom(4);
            self.device_list.append(&empty);
            return;
        }
        for d in list {
            let id = d
                .get("id")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            if id.is_empty() {
                continue;
            }
            let name = d
                .get("name")
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
                .or_else(|| d.get("ip").and_then(|v| v.as_str()))
                .unwrap_or("Dispositivo");
            let ip = d.get("ip").and_then(|v| v.as_str()).unwrap_or("");
            let transport = d
                .get("transport")
                .and_then(|v| v.as_str())
                .unwrap_or("ip")
                .to_uppercase();
            let label = if name == ip || ip.is_empty() {
                format!("{name} ({transport})")
            } else {
                format!("{name} • {ip} ({transport})")
            };
            let btn = gtk::Button::with_label(&label);
            btn.add_css_class("device-btn");
            btn.set_halign(gtk::Align::Fill);
            let cmd_tx = self.cmd_tx.clone();
            let popover = self.connect_popover.clone();
            btn.connect_clicked(move |_| {
                let _ = cmd_tx.send(BridgeRequest {
                    id: None,
                    method: "connect".into(),
                    params: json!({ "target": id }),
                });
                popover.popdown();
            });
            self.device_list.append(&btn);
        }
    }

    fn handle_virtual_cam(&mut self, value: &Value) {
        let running = value
            .get("running")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let available = value
            .get("available")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let device = value
            .get("device")
            .and_then(|v| v.as_str())
            .unwrap_or("/dev/video10");
        let message = value
            .get("message")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        self.vcam_state
            .set_text(if running { "Ativa" } else if available { "Pronta" } else { "Inativa" });
        let detail = if message.is_empty() {
            device.to_string()
        } else {
            format!("{device} • {message}")
        };
        self.vcam_msg.set_text(&detail);
        self.vcam_btn.set_label(if running {
            "Câmera Virtual Ativa"
        } else {
            "Ativar Câmera Virtual"
        });
    }

    fn handle_stats(&mut self, value: &Value) {
        let width = value.get("width").and_then(|v| v.as_u64()).unwrap_or(0);
        let height = value.get("height").and_then(|v| v.as_u64()).unwrap_or(0);
        if width > 0 && height > 0 {
            self.stats_res.set_text(&format!("{width}×{height}"));
        }
        let fps = value.get("fps").and_then(|v| v.as_f64()).unwrap_or(0.0);
        let kbps = value.get("kbps").and_then(|v| v.as_u64()).unwrap_or(0);
        if fps > 0.0 {
            self.stats_line
                .set_text(&format!("{fps:.1} fps • {kbps} kbps"));
        } else {
            self.stats_line.set_text("Sem sinal");
        }
    }

    fn handle_producer_status(&mut self, value: &Value) {
        let mut changed = false;
        if let Some(video) = value.get("videoEnabled").and_then(|v| v.as_bool()) {
            self.video_enabled = video;
            changed = true;
        }
        if let Some(audio) = value.get("audioEnabled").and_then(|v| v.as_bool()) {
            self.audio_enabled = audio;
            changed = true;
        }
        let width = value.get("width").and_then(|v| v.as_u64()).unwrap_or(0);
        let height = value.get("height").and_then(|v| v.as_u64()).unwrap_or(0);
        // Prefere a resolução/FPS solicitados: logo após um controle o servidor
        // transmite primeiro o estado antigo do stream enquanto a câmera reinicia.
        let next_res = value
            .get("requestedResolution")
            .and_then(|v| v.as_str())
            .filter(|s| known_resolution(s))
            .or_else(|| {
                value
                    .get("resolution")
                    .and_then(|v| v.as_str())
                    .filter(|s| known_resolution(s))
            })
            .map(String::from)
            .or_else(|| infer_resolution_label(width, height).map(String::from));
        if let Some(res) = next_res {
            if res != self.resolution {
                self.resolution = res;
                self.sync_resolution_combo();
                changed = true;
            }
        }
        let requested_fps = value.get("requestedFps").and_then(|v| {
            v.as_u64()
                .or_else(|| v.as_f64().map(|f| f.round() as u64))
        });
        let current_fps = value.get("fps").and_then(|v| {
            v.as_u64()
                .or_else(|| v.as_f64().map(|f| f.round() as u64))
        });
        if let Some(fps) = requested_fps.or(current_fps) {
            let fps = (fps as u32).clamp(1, 60);
            if fps != self.fps && (fps == 30 || fps == 60) {
                self.fps = fps;
                self.sync_fps_combo();
                changed = true;
            }
        }
        if changed {
            self.update_toggles();
        }
    }

    fn handle_local_info(&mut self, value: &Value) {
        let hostname = value
            .get("hostname")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let ws_port = value.get("wsPort").and_then(|v| v.as_u64()).unwrap_or(8765);
        let ips = value
            .get("ips")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            })
            .unwrap_or_default();
        let text = if ips.is_empty() {
            format!("Host {hostname} • WS {ws_port}")
        } else {
            format!("Rede local: {ips} • WS {ws_port}")
        };
        self.local_info.set_text(&text);
    }

    fn handle_response(&mut self, value: &Value) {
        let id = value.get("id").and_then(|v| v.as_u64()).unwrap_or(0);
        let ok = value.get("ok").and_then(|v| v.as_bool()).unwrap_or(false);
        if !ok {
            let error = value
                .get("error")
                .and_then(|v| v.as_str())
                .unwrap_or("Falha no comando");
            self.show_toast(error);
            return;
        }
        if self.local_info_req == Some(id) {
            if let Some(result) = value.get("result") {
                self.handle_local_info(result);
            }
        }
    }

    fn handle_update(&mut self, value: &Value) {
        let phase = value
            .get("phase")
            .and_then(|v| v.as_str())
            .unwrap_or("idle");
        let message = value
            .get("message")
            .and_then(|v| v.as_str())
            .unwrap_or("Ainda não verificado");
        let checking = value
            .get("checking")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let downloading = value
            .get("downloading")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let frequency = value
            .get("frequency")
            .and_then(|v| v.as_str())
            .unwrap_or("daily");
        let notify = value
            .get("notify")
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
        let current_version = value
            .get("currentVersion")
            .and_then(|v| v.as_str())
            .unwrap_or(crate::net::APP_VERSION);
        let available_version = value
            .get("availableVersion")
            .and_then(|v| v.as_str())
            .map(String::from);
        let available_tag = value
            .get("availableTag")
            .and_then(|v| v.as_str())
            .map(String::from)
            .or_else(|| available_version.as_ref().map(|v| format!("v{v}")));
        let notes = value
            .get("notes")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let prompt = value
            .get("prompt")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let manual = value
            .get("manual")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);

        self.update_status.set_text(message);
        self.update_syncing = true;
        self.update_period.set_active_id(Some(frequency));
        self.update_notify.set_active(notify);
        self.update_syncing = false;
        self.update_action_btn
            .set_visible(available_version.is_some() && !downloading);
        self.update_action_btn.set_sensitive(!downloading);
        self.update_check_btn.set_sensitive(!checking && !downloading);

        let previous_phase = self.last_update_phase.clone();
        self.last_update_phase = phase.to_string();

        if prompt {
            if let (Some(version), Some(tag)) = (available_version.clone(), available_tag.clone()) {
                show_update_modal(
                    &self.window,
                    &self.cmd_tx,
                    current_version,
                    tag.as_str(),
                    version.as_str(),
                    notes,
                );
            }
        }
        if manual && phase == "up_to_date" {
            self.show_toast(message);
        } else if manual && phase == "error" {
            self.show_toast("Não foi possível verificar atualizações");
        } else if phase == "ready" && previous_phase != "ready" {
            self.show_toast("Atualização pronta");
        } else if phase == "error" && previous_phase == "downloading" {
            self.show_toast("Falha ao baixar atualização");
        }
    }

    fn handle_text(&mut self, text: &str) {
        let Ok(value) = serde_json::from_str::<Value>(text) else {
            return;
        };
        if let Some(event) = value.get("event").and_then(|v| v.as_str()) {
            let args = value
                .get("args")
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default();
            let first = args.first().cloned().unwrap_or(Value::Null);
            match event {
                "camcore:status" => self.handle_status(&first),
                "camcore:devices" => self.handle_devices(&first),
                "camcore:virtualcam" => self.handle_virtual_cam(&first),
                "camcore:stats" => self.handle_stats(&first),
                "camcore:producer-status" => self.handle_producer_status(&first),
                "camcore:auto" => {
                    self.auto_connect = first.as_bool().unwrap_or(false);
                    self.syncing = true;
                    self.auto_switch.set_active(self.auto_connect);
                    self.syncing = false;
                    self.auto_mode_label.set_text(if self.auto_connect {
                        "Automático"
                    } else {
                        "Manual"
                    });
                }
                "camcore:update" => self.handle_update(&first),
                "camcore:remote-shutdown" => {
                    self.show_toast("Sessão encerrada pelo celular");
                }
                "camcore:stream-orientation" | "camcore:active" => {}
                _ => {}
            }
            return;
        }
        if value.get("id").is_some() {
            self.handle_response(&value);
        }
    }

    fn handle_video(&mut self, data: Vec<u8>) {
        if let Some(pb) = pixbuf_from_bytes(&data) {
            self.picture.set_pixbuf(Some(&pb));
            self.no_signal.set_visible(false);
        }
        self.send("ackFrame", Value::Null);
    }

    fn quit_now(&mut self) {
        self.quitting.set(true);
        self.app.quit();
    }
}

thread_local! {
    static CURRENT: RefCell<Option<Rc<RefCell<Ui>>>> = const { RefCell::new(None) };
}

pub fn start(app: &gtk::Application) {
    let settings = gtk::Settings::default();
    if let Some(settings) = settings {
        settings.set_gtk_application_prefer_dark_theme(true);
    }
    if let Some(display) = gtk::gdk::Display::default() {
        let provider = gtk::CssProvider::new();
        provider.load_from_data(CSS);
        gtk::style_context_add_provider_for_display(
            &display,
            &provider,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
    }

    gtk::Window::set_default_icon_name("com.camcore.client");
    let window = gtk::ApplicationWindow::builder()
        .application(app)
        .title(APP_NAME)
        .default_width(1120)
        .default_height(700)
        .build();
    window.set_resizable(true);
    window.set_size_request(320, 300);

    let (cmd_tx, cmd_rx) = mpsc::unbounded_channel::<BridgeRequest>();
    let (ev_tx, ev_rx) = mpsc::unbounded_channel::<AppEvent>();
    let (ff_tx, mut ff_rx) = mpsc::unbounded_channel::<ffmpeg::FfmpegEvent>();
    let (bridge, ui_rx) = BridgeShared::new();
    let mut density_items: Vec<DensityItem> = Vec::new();
    let mut all_icons: Vec<gtk::DrawingArea> = Vec::new();

    // ----- Barra superior -----
    let topbar = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    topbar.add_css_class("topbar");

    let brand_logo = match pixbuf_from_bytes(LOGO_PNG) {
        Some(pb) => gtk::Image::from_pixbuf(Some(&pb)),
        None => gtk::Image::from_icon_name("camera-web"),
    };
    brand_logo.set_pixel_size(24);
    topbar.append(&brand_logo);

    let brand = gtk::Label::new(Some("Camcore"));
    brand.add_css_class("brand");
    topbar.append(&brand);

    let status_dot = gtk::Label::new(None);
    status_dot.add_css_class("status-dot");
    status_dot.add_css_class("searching");
    status_dot.set_valign(gtk::Align::Center);
    topbar.append(&status_dot);

    let status_text = gtk::Label::new(Some("Pronto"));
    status_text.add_css_class("status-text");
    status_text.set_ellipsize(gtk::pango::EllipsizeMode::End);
    status_text.set_hexpand(true);
    status_text.set_halign(gtk::Align::Start);
    status_text.set_max_width_chars(50);
    topbar.append(&status_text);

    let (connect_btn, connect_icon, connect_label) =
        icon_button(IconKind::Connect, "Conexão", "top-btn", "top-label", true, 18);
    connect_btn.set_tooltip_text(Some("Conexão"));
    let (gear_btn, gear_icon, gear_label) =
        icon_button(IconKind::Settings, "Ajustes", "top-btn", "top-label", true, 18);
    gear_btn.set_tooltip_text(Some("Configurações"));
    density_items.push(DensityItem {
        widget: DensityWidget::Button(connect_btn.clone()),
        icon: Some(connect_icon.clone()),
        label: Some(connect_label),
    });
    density_items.push(DensityItem {
        widget: DensityWidget::Button(gear_btn.clone()),
        icon: Some(gear_icon.clone()),
        label: Some(gear_label),
    });
    all_icons.push(connect_icon);
    all_icons.push(gear_icon);
    topbar.append(&connect_btn);
    topbar.append(&gear_btn);

    // ----- Palco de vídeo -----
    let stage = gtk::Overlay::new();
    stage.add_css_class("stage");
    stage.set_hexpand(true);
    stage.set_vexpand(true);

    let picture = gtk::Picture::new();
    picture.add_css_class("picture");
    picture.set_content_fit(gtk::ContentFit::Cover);
    picture.set_can_shrink(true);
    picture.set_halign(gtk::Align::Fill);
    picture.set_valign(gtk::Align::Fill);
    picture.set_hexpand(true);
    picture.set_vexpand(true);
    stage.set_child(Some(&picture));

    let no_signal = gtk::Box::new(gtk::Orientation::Vertical, 8);
    no_signal.add_css_class("no-signal");
    no_signal.set_halign(gtk::Align::Center);
    no_signal.set_valign(gtk::Align::Center);
    let no_signal_logo = match pixbuf_from_bytes(LOGO_PNG) {
        Some(pb) => gtk::Image::from_pixbuf(Some(&pb)),
        None => gtk::Image::from_icon_name("camera-web"),
    };
    no_signal_logo.set_pixel_size(64);
    no_signal.append(&no_signal_logo);
    let no_signal_title = gtk::Label::new(Some("Procurando dispositivo..."));
    no_signal_title.add_css_class("no-signal-title");
    no_signal.append(&no_signal_title);
    let no_signal_text = gtk::Label::new(Some(
        "Conecte via USB, Wi-Fi ou informe o IP do Android.",
    ));
    no_signal_text.add_css_class("no-signal-text");
    no_signal_text.set_wrap(true);
    no_signal_text.set_justify(gtk::Justification::Center);
    no_signal.append(&no_signal_text);
    let no_signal_chip = gtk::Label::new(Some("Aguardando dispositivo"));
    no_signal_chip.add_css_class("chip");
    no_signal.append(&no_signal_chip);
    stage.add_overlay(&no_signal);

    let paused_label = gtk::Label::new(Some("Vídeo pausado"));
    paused_label.add_css_class("paused");
    paused_label.set_halign(gtk::Align::Center);
    paused_label.set_valign(gtk::Align::Center);
    paused_label.set_visible(false);
    stage.add_overlay(&paused_label);

    // ----- Barra inferior (duas linhas horizontais responsivas) -----
    let res_combo = gtk::ComboBoxText::new();
    res_combo.add_css_class("dock-select");
    res_combo.set_tooltip_text(Some("Resolução"));
    res_combo.set_hexpand(true);
    res_combo.set_valign(gtk::Align::Fill);
    for (id, label) in [
        ("480p", "480p"),
        ("720p", "720p"),
        ("1080p", "1080p"),
        ("2k", "2K"),
        ("4k", "4K"),
    ] {
        res_combo.append(Some(id), label);
    }
    res_combo.set_active_id(Some("720p"));
    density_items.push(DensityItem {
        widget: DensityWidget::Combo(res_combo.clone()),
        icon: None,
        label: None,
    });

    let fps_combo = gtk::ComboBoxText::new();
    fps_combo.add_css_class("dock-select");
    fps_combo.set_tooltip_text(Some("FPS"));
    fps_combo.set_hexpand(true);
    fps_combo.set_valign(gtk::Align::Fill);
    fps_combo.append(Some("30"), "30 fps");
    fps_combo.append(Some("60"), "60 fps");
    fps_combo.set_active_id(Some("30"));
    density_items.push(DensityItem {
        widget: DensityWidget::Combo(fps_combo.clone()),
        icon: None,
        label: None,
    });

    let (btn_switch, i_switch, l_switch) =
        icon_button(IconKind::SwitchCamera, "Trocar", "dock-btn", "dock-label", false, 24);
    btn_switch.set_tooltip_text(Some("Alternar Câmera"));
    all_icons.push(i_switch.clone());
    density_items.push(DensityItem {
        widget: DensityWidget::Button(btn_switch.clone()),
        icon: Some(i_switch),
        label: Some(l_switch),
    });

    let (btn_video, i_video, l_video) =
        icon_button(IconKind::Video, "Vídeo", "dock-btn", "dock-label", false, 24);
    btn_video.set_tooltip_text(Some("Ligar/desligar vídeo"));
    all_icons.push(i_video.clone());
    density_items.push(DensityItem {
        widget: DensityWidget::Button(btn_video.clone()),
        icon: Some(i_video),
        label: Some(l_video),
    });

    let (btn_mic, i_mic, l_mic) =
        icon_button(IconKind::Mic, "Microfone", "dock-btn", "dock-label", false, 24);
    btn_mic.set_tooltip_text(Some("Ligar/desligar microfone"));
    all_icons.push(i_mic.clone());
    density_items.push(DensityItem {
        widget: DensityWidget::Button(btn_mic.clone()),
        icon: Some(i_mic),
        label: Some(l_mic),
    });

    let (btn_af, i_af, l_af) =
        icon_button(IconKind::Focus, "Foco", "dock-btn", "dock-label", false, 24);
    btn_af.set_tooltip_text(Some("Foco Automático"));
    all_icons.push(i_af.clone());
    density_items.push(DensityItem {
        widget: DensityWidget::Button(btn_af.clone()),
        icon: Some(i_af),
        label: Some(l_af),
    });

    let (btn_auto_rot, i_auto_rot, l_auto_rot) =
        icon_button(IconKind::AutoRotate, "Auto", "dock-btn", "dock-label", false, 24);
    btn_auto_rot.set_tooltip_text(Some("Auto Rotação"));
    all_icons.push(i_auto_rot.clone());
    density_items.push(DensityItem {
        widget: DensityWidget::Button(btn_auto_rot.clone()),
        icon: Some(i_auto_rot),
        label: Some(l_auto_rot),
    });

    let (btn_flip_h, i_flip_h, l_flip_h) =
        icon_button(IconKind::FlipH, "Esp. H", "dock-btn", "dock-label", false, 24);
    btn_flip_h.set_tooltip_text(Some("Espelhar Horizontal"));
    all_icons.push(i_flip_h.clone());
    density_items.push(DensityItem {
        widget: DensityWidget::Button(btn_flip_h.clone()),
        icon: Some(i_flip_h),
        label: Some(l_flip_h),
    });

    let (btn_flip_v, i_flip_v, l_flip_v) =
        icon_button(IconKind::FlipV, "Esp. V", "dock-btn", "dock-label", false, 24);
    btn_flip_v.set_tooltip_text(Some("Espelhar Vertical"));
    all_icons.push(i_flip_v.clone());
    density_items.push(DensityItem {
        widget: DensityWidget::Button(btn_flip_v.clone()),
        icon: Some(i_flip_v),
        label: Some(l_flip_v),
    });

    let (btn_fit, i_fit, l_fit) =
        icon_button(IconKind::Fit, "Ajustar", "dock-btn", "dock-label", false, 24);
    btn_fit.set_tooltip_text(Some("Ajustar Proporção"));
    all_icons.push(i_fit.clone());
    density_items.push(DensityItem {
        widget: DensityWidget::Button(btn_fit.clone()),
        icon: Some(i_fit),
        label: Some(l_fit),
    });

    let (btn_exit, i_exit, l_exit) =
        icon_button(IconKind::Exit, "Sair", "dock-btn", "dock-label", false, 24);
    btn_exit.add_css_class("danger");
    btn_exit.set_tooltip_text(Some("Fechar / Encerrar"));
    all_icons.push(i_exit.clone());
    density_items.push(DensityItem {
        widget: DensityWidget::Button(btn_exit.clone()),
        icon: Some(i_exit),
        label: Some(l_exit),
    });

    let dock_row1 = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    dock_row1.add_css_class("dock-row");
    // Sem homogeneidade: em janelas estreitas os combos e botões podem
    // encolher até o próprio mínimo sem forçar toda a linha a 6 colunas largas.
    dock_row1.set_homogeneous(false);
    for w in [
        res_combo.upcast_ref::<gtk::Widget>(),
        fps_combo.upcast_ref(),
        btn_switch.upcast_ref(),
        btn_video.upcast_ref(),
        btn_mic.upcast_ref(),
        btn_af.upcast_ref(),
    ] {
        w.set_hexpand(true);
        dock_row1.append(w);
    }

    let dock_row2 = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    dock_row2.add_css_class("dock-row");
    dock_row2.set_homogeneous(false);
    for w in [
        btn_auto_rot.upcast_ref::<gtk::Widget>(),
        btn_flip_h.upcast_ref(),
        btn_flip_v.upcast_ref(),
        btn_fit.upcast_ref(),
        btn_exit.upcast_ref(),
    ] {
        w.set_hexpand(true);
        dock_row2.append(w);
    }

    let dock = gtk::Box::new(gtk::Orientation::Vertical, 5);
    dock.add_css_class("dock");
    dock.set_halign(gtk::Align::Fill);
    dock.append(&dock_row1);
    dock.append(&dock_row2);

    let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
    root.add_css_class("root");
    root.append(&topbar);
    root.append(&stage);
    root.append(&dock);
    window.set_child(Some(&root));

    // ----- Painel de conexão (Popover) -----
    let connect_popover = gtk::Popover::new();
    connect_popover.set_has_arrow(false);
    connect_popover.set_autohide(true);
    let connect_panel = gtk::Box::new(gtk::Orientation::Vertical, 9);
    connect_panel.set_size_request(330, -1);
    let connect_header = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    let connect_title = gtk::Label::new(Some("Conexão"));
    connect_title.add_css_class("panel-title");
    connect_title.set_hexpand(true);
    connect_title.set_halign(gtk::Align::Start);
    let auto_mode_label = gtk::Label::new(Some("Automático"));
    auto_mode_label.add_css_class("hint");
    connect_header.append(&connect_title);
    connect_header.append(&auto_mode_label);
    connect_panel.append(&connect_header);

    let auto_box = gtk::Box::new(gtk::Orientation::Vertical, 4);
    auto_box.add_css_class("panel-box");
    let auto_row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let auto_label = gtk::Label::new(Some("Conexão automática ao abrir"));
    auto_label.add_css_class("row-label");
    auto_label.set_hexpand(true);
    auto_label.set_halign(gtk::Align::Start);
    let auto_switch = gtk::Switch::new();
    auto_switch.set_active(true);
    auto_switch.set_valign(gtk::Align::Center);
    auto_row.append(&auto_label);
    auto_row.append(&auto_switch);
    auto_box.append(&auto_row);
    connect_panel.append(&auto_box);

    let device_scroll = gtk::ScrolledWindow::new();
    device_scroll.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    device_scroll.set_max_content_height(190);
    device_scroll.set_propagate_natural_height(true);
    let device_list = gtk::Box::new(gtk::Orientation::Vertical, 6);
    device_scroll.set_child(Some(&device_list));
    connect_panel.append(&device_scroll);

    let refresh_btn = gtk::Button::with_label("Procurar novamente");
    refresh_btn.add_css_class("device-btn");
    connect_panel.append(&refresh_btn);

    let manual_box = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    manual_box.add_css_class("panel-box");
    let manual_entry = gtk::Entry::new();
    manual_entry.set_placeholder_text(Some("192.168.0.25:8765"));
    manual_entry.set_hexpand(true);
    let manual_btn = gtk::Button::with_label("Conectar IP");
    manual_box.append(&manual_entry);
    manual_box.append(&manual_btn);
    connect_panel.append(&manual_box);

    let disconnect_btn = gtk::Button::with_label("Desconectar");
    disconnect_btn.add_css_class("device-btn");
    connect_panel.append(&disconnect_btn);

    let local_info = gtk::Label::new(Some("Verificando rede..."));
    local_info.add_css_class("info");
    local_info.set_wrap(true);
    local_info.set_halign(gtk::Align::Start);
    connect_panel.append(&local_info);

    connect_popover.set_child(Some(&connect_panel));
    connect_popover.set_parent(&connect_btn);

    // ----- Painel de configurações (Popover) -----
    let gear_popover = gtk::Popover::new();
    gear_popover.set_has_arrow(false);
    gear_popover.set_autohide(true);
    let gear_panel = gtk::Box::new(gtk::Orientation::Vertical, 9);
    gear_panel.set_size_request(330, -1);
    let gear_title = gtk::Label::new(Some("Configurações • Camcore V1.16"));
    gear_title.add_css_class("panel-title");
    gear_title.set_halign(gtk::Align::Start);
    gear_panel.append(&gear_title);

    let volume_box = gtk::Box::new(gtk::Orientation::Vertical, 6);
    volume_box.add_css_class("panel-box");
    let volume_row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    let volume_title = gtk::Label::new(Some("Volume"));
    volume_title.add_css_class("row-label");
    volume_title.set_hexpand(true);
    volume_title.set_halign(gtk::Align::Start);
    let volume_val = gtk::Label::new(Some("100%"));
    volume_val.add_css_class("value-label");
    volume_row.append(&volume_title);
    volume_row.append(&volume_val);
    volume_box.append(&volume_row);
    let volume_scale = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, 100.0, 1.0);
    volume_scale.set_value(100.0);
    volume_scale.set_draw_value(false);
    volume_box.append(&volume_scale);
    let mute_btn = gtk::Button::with_label("Mudo");
    let mute_btn = mute_btn;
    mute_btn.add_css_class("device-btn");
    volume_box.append(&mute_btn);
    gear_panel.append(&volume_box);

    let vcam_box = gtk::Box::new(gtk::Orientation::Vertical, 6);
    vcam_box.add_css_class("panel-box");
    let vcam_row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    let vcam_title = gtk::Label::new(Some("Câmera Virtual"));
    vcam_title.add_css_class("row-label");
    vcam_title.set_hexpand(true);
    vcam_title.set_halign(gtk::Align::Start);
    let vcam_state = gtk::Label::new(Some("Verificando"));
    vcam_state.add_css_class("value-label");
    vcam_row.append(&vcam_title);
    vcam_row.append(&vcam_state);
    vcam_box.append(&vcam_row);
    let vcam_msg = gtk::Label::new(Some("/dev/video10"));
    vcam_msg.add_css_class("hint");
    vcam_msg.set_wrap(true);
    vcam_msg.set_halign(gtk::Align::Start);
    vcam_box.append(&vcam_msg);
    let vcam_btn = gtk::Button::with_label("Ativar Câmera Virtual");
    vcam_btn.add_css_class("device-btn");
    vcam_box.append(&vcam_btn);
    gear_panel.append(&vcam_box);

    let stats_box = gtk::Box::new(gtk::Orientation::Vertical, 5);
    stats_box.add_css_class("panel-box");
    let stats_row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    let stats_title = gtk::Label::new(Some("Estatísticas"));
    stats_title.add_css_class("row-label");
    stats_title.set_hexpand(true);
    stats_title.set_halign(gtk::Align::Start);
    let stats_res = gtk::Label::new(Some("—"));
    stats_res.add_css_class("value-label");
    stats_row.append(&stats_title);
    stats_row.append(&stats_res);
    stats_box.append(&stats_row);
    let stats_line = gtk::Label::new(Some("Sem sinal"));
    stats_line.add_css_class("hint");
    stats_line.set_halign(gtk::Align::Start);
    stats_box.append(&stats_line);
    gear_panel.append(&stats_box);

    let update_box = gtk::Box::new(gtk::Orientation::Vertical, 6);
    update_box.add_css_class("panel-box");
    let update_head = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    let update_title = gtk::Label::new(Some("Atualizações"));
    update_title.add_css_class("row-label");
    update_title.set_hexpand(true);
    update_title.set_halign(gtk::Align::Start);
    let update_badge = gtk::Label::new(Some("GitHub"));
    update_badge.add_css_class("hint");
    update_head.append(&update_title);
    update_head.append(&update_badge);
    update_box.append(&update_head);
    let update_status = gtk::Label::new(Some("Ainda não verificado"));
    update_status.add_css_class("hint");
    update_status.set_wrap(true);
    update_status.set_halign(gtk::Align::Start);
    update_box.append(&update_status);

    let update_period_row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    let update_period_label = gtk::Label::new(Some("Verificar atualizações"));
    update_period_label.add_css_class("row-label");
    update_period_label.set_hexpand(true);
    update_period_label.set_halign(gtk::Align::Start);
    let update_period = gtk::ComboBoxText::new();
    for (id, label) in [
        ("daily", "Diariamente"),
        ("weekly", "Semanalmente"),
        ("monthly", "Mensalmente"),
        ("never", "Nunca"),
    ] {
        update_period.append(Some(id), label);
    }
    update_period.set_active_id(Some("daily"));
    update_period_row.append(&update_period_label);
    update_period_row.append(&update_period);
    update_box.append(&update_period_row);

    let update_notify_row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    let update_notify_label = gtk::Label::new(Some("Avisar sobre novas versões"));
    update_notify_label.add_css_class("row-label");
    update_notify_label.set_hexpand(true);
    update_notify_label.set_halign(gtk::Align::Start);
    let update_notify = gtk::Switch::new();
    update_notify.set_active(true);
    update_notify.set_valign(gtk::Align::Center);
    update_notify_row.append(&update_notify_label);
    update_notify_row.append(&update_notify);
    update_box.append(&update_notify_row);

    let update_action_btn = gtk::Button::with_label("Baixar e instalar atualização");
    update_action_btn.add_css_class("device-btn");
    update_action_btn.add_css_class("btn-primary");
    update_action_btn.set_visible(false);
    update_box.append(&update_action_btn);
    let update_check_btn = gtk::Button::with_label("Procurar atualização agora");
    update_check_btn.add_css_class("device-btn");
    update_box.append(&update_check_btn);
    let update_page_btn = gtk::Button::with_label("Baixar arquivo de instalação");
    update_page_btn.add_css_class("device-btn");
    update_box.append(&update_page_btn);
    gear_panel.append(&update_box);

    let contrib_btn = gtk::Button::with_label("Contribuir • Nubank");
    contrib_btn.add_css_class("link-btn");
    let report_btn = gtk::Button::with_label("Reportar • GitHub");
    report_btn.add_css_class("link-btn");
    let about_btn = gtk::Button::with_label("Sobre • V1.15");
    about_btn.add_css_class("link-btn");
    let readme_btn = gtk::Button::with_label("Leia-me • Guia");
    readme_btn.add_css_class("link-btn");
    for b in [&contrib_btn, &report_btn, &about_btn, &readme_btn] {
        gear_panel.append(b);
    }

    let gear_scroll = gtk::ScrolledWindow::new();
    gear_scroll.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    gear_scroll.set_max_content_height(560);
    gear_scroll.set_propagate_natural_height(true);
    gear_scroll.set_child(Some(&gear_panel));
    gear_popover.set_child(Some(&gear_scroll));
    gear_popover.set_parent(&gear_btn);

    // ----- Toast -----
    let toast = gtk::Label::new(None);
    toast.add_css_class("toast");
    toast.set_halign(gtk::Align::Center);
    toast.set_valign(gtk::Align::Start);
    toast.set_margin_top(14);
    toast.set_visible(false);
    stage.add_overlay(&toast);

    let quitting = Rc::new(Cell::new(false));
    let ui = Rc::new(RefCell::new(Ui {
        app: app.clone(),
        window: window.clone(),
        cmd_tx: cmd_tx.clone(),
        next_id: 0,
        local_info_req: None,
        audio: AudioPlayer::new(),
        quitting: quitting.clone(),
        picture,
        icons: all_icons,
        no_signal,
        no_signal_title,
        no_signal_text,
        no_signal_chip,
        paused_label,
        status_dot,
        status_text,
        res_combo: res_combo.clone(),
        fps_combo: fps_combo.clone(),
        btn_video: btn_video.clone(),
        btn_mic: btn_mic.clone(),
        btn_auto_rot: btn_auto_rot.clone(),
        btn_flip_h: btn_flip_h.clone(),
        btn_flip_v: btn_flip_v.clone(),
        btn_fit: btn_fit.clone(),
        auto_switch: auto_switch.clone(),
        auto_mode_label,
        device_list,
        manual_entry: manual_entry.clone(),
        local_info,
        connect_popover,
        gear_popover,
        volume_val,
        mute_btn: mute_btn.clone(),
        vcam_state,
        vcam_msg,
        vcam_btn: vcam_btn.clone(),
        stats_res,
        stats_line,
        update_status: update_status.clone(),
        update_period: update_period.clone(),
        update_notify: update_notify.clone(),
        update_action_btn: update_action_btn.clone(),
        update_check_btn: update_check_btn.clone(),
        update_syncing: false,
        last_update_phase: String::new(),
        toast,
        toast_token: 0,
        resolution: "720p".into(),
        fps: 30,
        video_enabled: true,
        audio_enabled: true,
        auto_rotate: true,
        flip_h: false,
        flip_v: false,
        fit_contain: false,
        volume: 100,
        muted: false,
        auto_connect: true,
        syncing: false,
    }));
    CURRENT.with(|c| *c.borrow_mut() = Some(ui.clone()));
    ui.borrow().update_toggles();

    apply_density(&density_items, 1120);
    let density_items = Rc::new(density_items);
    let density_items_tick = density_items.clone();
    let window_for_density = window.clone();
    let last_density_width = Rc::new(Cell::new(-1i32));
    let last_width_tick = last_density_width.clone();
    glib::timeout_add_local(Duration::from_millis(120), move || {
        let width = window_for_density.width();
        if width > 0 && width != last_width_tick.get() {
            last_width_tick.set(width);
            apply_density(&density_items_tick, width);
        }
        glib::ControlFlow::Continue
    });

    // ----- Callbacks da interface -----
    {
        let ui = ui.clone();
        res_combo.connect_changed(move |combo| {
            let Ok(mut u) = ui.try_borrow_mut() else { return; };
            if u.syncing {
                return;
            }
            if let Some(id) = combo.active_id() {
                let value = id.to_string();
                if known_resolution(&value) && value != u.resolution {
                    u.resolution = value.clone();
                    u.control(json!({ "action": "resolution", "value": value }));
                }
            }
        });
    }
    {
        let ui = ui.clone();
        fps_combo.connect_changed(move |combo| {
            let Ok(mut u) = ui.try_borrow_mut() else { return; };
            if u.syncing {
                return;
            }
            if let Some(id) = combo.active_id() {
                if let Ok(fps) = id.to_string().parse::<u32>() {
                    if fps != u.fps {
                        u.fps = fps;
                        u.control(json!({ "action": "fps", "value": fps }));
                    }
                }
            }
        });
    }
    {
        let ui = ui.clone();
        btn_switch.connect_clicked(move |_| {
            let Ok(u) = ui.try_borrow() else { return; };
            u.control(json!({ "action": "switch_camera" }));
        });
    }
    {
        let ui = ui.clone();
        btn_video.connect_clicked(move |_| {
            let Ok(mut u) = ui.try_borrow_mut() else { return; };
            u.video_enabled = !u.video_enabled;
            u.update_toggles();
            u.control(json!({ "action": "toggle_video" }));
        });
    }
    {
        let ui = ui.clone();
        btn_mic.connect_clicked(move |_| {
            let Ok(mut u) = ui.try_borrow_mut() else { return; };
            u.audio_enabled = !u.audio_enabled;
            u.update_toggles();
            u.control(json!({ "action": "toggle_audio" }));
        });
    }
    {
        let ui = ui.clone();
        btn_af.connect_clicked(move |_| {
            let Ok(mut u) = ui.try_borrow_mut() else { return; };
            u.control(json!({ "action": "autofocus" }));
            u.show_toast("Foco automático");
        });
    }
    {
        let ui = ui.clone();
        btn_auto_rot.connect_clicked(move |_| {
            let Ok(mut u) = ui.try_borrow_mut() else { return; };
            u.auto_rotate = !u.auto_rotate;
            u.update_toggles();
            let value = u.auto_rotate;
            u.control(json!({ "action": "auto_rotate", "value": value }));
        });
    }
    {
        let ui = ui.clone();
        btn_flip_h.connect_clicked(move |_| {
            let Ok(mut u) = ui.try_borrow_mut() else { return; };
            u.flip_h = !u.flip_h;
            u.update_toggles();
            let value = u.flip_h;
            u.control(json!({ "action": "flip_h", "value": value }));
        });
    }
    {
        let ui = ui.clone();
        btn_flip_v.connect_clicked(move |_| {
            let Ok(mut u) = ui.try_borrow_mut() else { return; };
            u.flip_v = !u.flip_v;
            u.update_toggles();
            let value = u.flip_v;
            u.control(json!({ "action": "flip_v", "value": value }));
        });
    }
    {
        let ui = ui.clone();
        btn_fit.connect_clicked(move |_| {
            let Ok(mut u) = ui.try_borrow_mut() else { return; };
            u.fit_contain = !u.fit_contain;
            u.update_toggles();
            let value = u.fit_contain;
            u.control(json!({ "action": "fit", "value": value }));
        });
    }
    {
        let ui = ui.clone();
        let window = window.clone();
        btn_exit.connect_clicked(move |_| {
            let Ok(u) = ui.try_borrow() else { return; };
            show_exit_modal(&u.window, &u.cmd_tx);
            let _ = &window;
        });
    }

    {
        let ui = ui.clone();
        connect_btn.connect_clicked(move |_| {
            let Ok(u) = ui.try_borrow() else { return; };
            if u.gear_popover.is_visible() {
                u.gear_popover.popdown();
            }
            if u.connect_popover.is_visible() {
                u.connect_popover.popdown();
            } else {
                u.connect_popover.popup();
            }
        });
    }
    {
        let ui = ui.clone();
        gear_btn.connect_clicked(move |_| {
            let Ok(u) = ui.try_borrow() else { return; };
            if u.connect_popover.is_visible() {
                u.connect_popover.popdown();
            }
            if u.gear_popover.is_visible() {
                u.gear_popover.popdown();
            } else {
                u.gear_popover.popup();
            }
        });
    }
    {
        let ui = ui.clone();
        auto_switch.connect_active_notify(move |sw| {
            let Ok(mut u) = ui.try_borrow_mut() else { return; };
            if u.syncing {
                return;
            }
            let value = sw.is_active();
            if value != u.auto_connect {
                u.auto_connect = value;
                u.auto_mode_label
                    .set_text(if value { "Automático" } else { "Manual" });
                u.send("setAutoConnect", json!({ "value": value }));
            }
        });
    }
    {
        let ui = ui.clone();
        refresh_btn.connect_clicked(move |_| {
            let Ok(mut u) = ui.try_borrow_mut() else { return; };
            u.send("refresh", Value::Null);
            u.show_toast("Procurando dispositivos...");
        });
    }
    {
        let ui = ui.clone();
        let connect_manual = move || {
            let Ok(mut u) = ui.try_borrow_mut() else { return; };
            let value = u.manual_entry.text().trim().to_string();
            if value.is_empty() {
                return;
            }
            u.invoke("connectManual", json!({ "value": value }));
            u.connect_popover.popdown();
        };
        manual_btn.connect_clicked({
            let connect_manual = connect_manual.clone();
            move |_| connect_manual()
        });
        manual_entry.connect_activate(move |_| connect_manual());
    }
    {
        let ui = ui.clone();
        disconnect_btn.connect_clicked(move |_| {
            let Ok(u) = ui.try_borrow() else { return; };
            u.send("disconnect", Value::Null);
            u.connect_popover.popdown();
        });
    }
    {
        let ui = ui.clone();
        volume_scale.connect_value_changed(move |scale| {
            let Ok(mut u) = ui.try_borrow_mut() else { return; };
            let value = scale.value().round().clamp(0.0, 100.0) as u8;
            if value != u.volume {
                u.volume = value;
                u.volume_val.set_text(&format!("{value}%"));
                u.audio.set_volume(value);
            }
        });
    }
    {
        let ui = ui.clone();
        mute_btn.connect_clicked(move |_| {
            let Ok(mut u) = ui.try_borrow_mut() else { return; };
            u.muted = !u.muted;
            u.audio.set_muted(u.muted);
            u.update_toggles();
            let msg = if u.muted { "Áudio silenciado" } else { "Áudio ativado" };
            u.show_toast(msg);
        });
    }
    {
        let ui = ui.clone();
        vcam_btn.connect_clicked(move |_| {
            let Ok(mut u) = ui.try_borrow_mut() else { return; };
            let id = u.invoke("enableVirtualCam", Value::Null);
            let _ = id;
            u.gear_popover.popdown();
        });
    }
    {
        let ui = ui.clone();
        update_period.connect_changed(move |combo| {
            let Ok(u) = ui.try_borrow() else { return; };
            if u.update_syncing {
                return;
            }
            if let Some(id) = combo.active_id() {
                let value = id.to_string();
                if matches!(value.as_str(), "daily" | "weekly" | "monthly" | "never") {
                    u.send("setUpdateFrequency", json!({ "value": value }));
                }
            }
        });
    }
    {
        let ui = ui.clone();
        update_notify.connect_active_notify(move |sw| {
            let Ok(u) = ui.try_borrow() else { return; };
            if u.update_syncing {
                return;
            }
            u.send(
                "setUpdateNotify",
                json!({ "value": sw.is_active() }),
            );
        });
    }
    {
        let ui = ui.clone();
        update_check_btn.connect_clicked(move |_| {
            let Ok(mut u) = ui.try_borrow_mut() else { return; };
            u.send("checkUpdate", json!({ "manual": true }));
            u.show_toast("Verificando atualizações...");
        });
    }
    {
        let ui = ui.clone();
        update_action_btn.connect_clicked(move |_| {
            let Ok(mut u) = ui.try_borrow_mut() else { return; };
            let id = u.invoke("downloadUpdate", Value::Null);
            let _ = id;
            u.show_toast("Baixando atualização...");
        });
    }
    {
        let ui = ui.clone();
        update_page_btn.connect_clicked(move |_| {
            let Ok(u) = ui.try_borrow() else { return; };
            u.send(
                "openExternal",
                json!({ "url": "https://github.com/Solmus/Camcore-Suite/releases/latest" }),
            );
        });
    }
    {
        let ui = ui.clone();
        contrib_btn.connect_clicked(move |_| {
            let Ok(u) = ui.try_borrow() else { return; };
            u.send(
                "openExternal",
                json!({ "url": "https://nubank.com.br/cobrar/d3f480/6afa139c-effe-4354-b8ea-a24f342aba33" }),
            );
        });
    }
    {
        let ui = ui.clone();
        report_btn.connect_clicked(move |_| {
            let Ok(u) = ui.try_borrow() else { return; };
            u.send(
                "openExternal",
                json!({ "url": "https://github.com/Solmus/Camcore-Suite" }),
            );
        });
    }
    {
        let ui = ui.clone();
        about_btn.connect_clicked(move |_| {
            let Ok(u) = ui.try_borrow() else { return; };
            show_about_modal(&u.window);
            u.gear_popover.popdown();
        });
    }
    {
        let ui = ui.clone();
        readme_btn.connect_clicked(move |_| {
            let Ok(u) = ui.try_borrow() else { return; };
            show_readme_modal(&u.window, &u.cmd_tx);
            u.gear_popover.popdown();
        });
    }

    // Fechar a janela limpa sessão/processos antes de encerrar.
    let cmd_tx_close = cmd_tx.clone();
    let quitting_close = quitting.clone();
    window.connect_close_request(move |_| {
        if quitting_close.get() {
            return glib::Propagation::Proceed;
        }
        let _ = cmd_tx_close.send(BridgeRequest {
            id: None,
            method: "closeApp".into(),
            params: Value::Null,
        });
        glib::Propagation::Stop
    });

    // ----- Backend Rust/Tokio em thread separada -----
    let bridge_shared = Arc::new(bridge);
    let bridge_for_runtime = bridge_shared.clone();
    let ev_tx_ff = ev_tx.clone();
    let backend_audio = ui.borrow().audio.clone();
    std::thread::Builder::new()
        .name("camcore-backend".into())
        .spawn(move || {
            let rt = match tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()
            {
                Ok(rt) => rt,
                Err(err) => {
                    eprintln!("falha ao iniciar runtime: {err}");
                    return;
                }
            };
            rt.block_on(async move {
                let controller =
                    Controller::new(bridge_for_runtime.clone(), ev_tx, ff_tx, backend_audio)
                        .await;
                let forward = tokio::spawn(async move {
                    while let Some(ev) = ff_rx.recv().await {
                        if ev_tx_ff.send(AppEvent::Ffmpeg(ev)).is_err() {
                            break;
                        }
                    }
                });
                controller.run(cmd_rx, ev_rx).await;
                forward.abort();
                // Garante que a UI encerre mesmo se o controlador sair sem Quit.
                bridge_for_runtime.quit();
            });
        })
        .expect("falha ao criar thread do backend");

    // Diz ao controlador que a UI está pronta (dispara snapshot inicial/pareamento).
    let _ = cmd_tx.send(BridgeRequest {
        id: None,
        method: "__client_connected".into(),
        params: Value::Null,
    });
    {
        let mut u = ui.borrow_mut();
        let id = u.invoke("getLocalInfo", Value::Null);
        u.local_info_req = Some(id);
    }

    // ----- Recebe eventos/mídia do backend na thread principal GTK -----
    let ui_loop = ui.clone();
    glib::spawn_future_local(async move {
        let mut ui_rx = ui_rx;
        while let Some(msg) = ui_rx.recv().await {
            let quit = match msg {
                UiMessage::Text(text) => {
                    let mut u = ui_loop.borrow_mut();
                    u.handle_text(&text);
                    false
                }
                UiMessage::Media { kind, data } => {
                    let mut u = ui_loop.borrow_mut();
                    match kind {
                        crate::net::MEDIA_VIDEO => u.handle_video(data),
                        crate::net::MEDIA_AUDIO => u.audio.enqueue_pcm(data),
                        _ => {}
                    }
                    false
                }
                UiMessage::Quit => {
                    ui_loop.borrow_mut().quit_now();
                    true
                }
            };
            if quit {
                break;
            }
        }
        if !quitting.get() {
            ui_loop.borrow_mut().quit_now();
        }
    });

    window.present();
}

fn modal_window(parent: &gtk::ApplicationWindow, title: &str) -> (gtk::Window, gtk::Box) {
    let win = gtk::Window::new();
    win.add_css_class("modal-win");
    win.set_title(Some(title));
    win.set_transient_for(Some(parent));
    win.set_modal(true);
    win.set_default_size(360, -1);
    win.set_resizable(false);
    let bx = gtk::Box::new(gtk::Orientation::Vertical, 12);
    bx.set_margin_top(18);
    bx.set_margin_bottom(18);
    bx.set_margin_start(18);
    bx.set_margin_end(18);
    win.set_child(Some(&bx));
    (win, bx)
}

fn show_update_modal(
    parent: &gtk::ApplicationWindow,
    cmd_tx: &mpsc::UnboundedSender<BridgeRequest>,
    current_version: &str,
    tag: &str,
    version: &str,
    notes: &str,
) {
    let (win, bx) = modal_window(parent, "Atualização disponível");
    win.set_default_size(430, -1);
    let title = gtk::Label::new(Some("Nova versão disponível"));
    title.add_css_class("modal-title");
    title.set_halign(gtk::Align::Start);
    let versions = gtk::Label::new(Some(&format!(
        "Instalada: V{current_version}  •  Disponível: {tag}"
    )));
    versions.add_css_class("hint");
    versions.set_halign(gtk::Align::Start);
    bx.append(&title);
    bx.append(&versions);
    let notes_text = crate::update::shorten_notes(notes, 1800);
    let notes_view = gtk::Label::new(Some(if notes_text.is_empty() {
        "Sem notas de versão informadas."
    } else {
        &notes_text
    }));
    notes_view.add_css_class("modal-text");
    notes_view.set_wrap(true);
    notes_view.set_halign(gtk::Align::Start);
    notes_view.set_xalign(0.0);
    let scroll = gtk::ScrolledWindow::new();
    scroll.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    scroll.set_max_content_height(240);
    scroll.set_propagate_natural_height(true);
    scroll.set_child(Some(&notes_view));
    bx.append(&scroll);
    let hint = gtk::Label::new(Some(
        "O download só começa após confirmar. O arquivo é verificado por SHA-256.",
    ));
    hint.add_css_class("hint");
    hint.set_wrap(true);
    hint.set_halign(gtk::Align::Start);
    bx.append(&hint);
    let actions = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    actions.set_homogeneous(true);
    let later = gtk::Button::with_label("Agora não");
    let update = gtk::Button::with_label("Atualizar");
    update.add_css_class("btn-primary");
    actions.append(&later);
    actions.append(&update);
    bx.append(&actions);
    {
        let win = win.clone();
        let cmd_tx = cmd_tx.clone();
        let version = version.to_string();
        later.connect_clicked(move |_| {
            let _ = cmd_tx.send(BridgeRequest {
                id: None,
                method: "skipUpdate".into(),
                params: json!({ "version": version }),
            });
            win.close();
        });
    }
    {
        let win = win.clone();
        let cmd_tx = cmd_tx.clone();
        update.connect_clicked(move |_| {
            let _ = cmd_tx.send(BridgeRequest {
                id: None,
                method: "downloadUpdate".into(),
                params: Value::Null,
            });
            win.close();
        });
    }
    win.present();
}

fn show_exit_modal(parent: &gtk::ApplicationWindow, cmd_tx: &mpsc::UnboundedSender<BridgeRequest>) {
    let (win, bx) = modal_window(parent, "Encerrar Camcore");
    let title = gtk::Label::new(Some("Encerrar o Camcore?"));
    title.add_css_class("modal-title");
    title.set_halign(gtk::Align::Start);
    let text = gtk::Label::new(Some(
        "A sessão atual será desconectada e a câmera virtual será encerrada.",
    ));
    text.add_css_class("modal-text");
    text.set_wrap(true);
    text.set_halign(gtk::Align::Start);
    bx.append(&title);
    bx.append(&text);
    let actions = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    actions.set_homogeneous(true);
    let cancel = gtk::Button::with_label("Cancelar");
    let confirm = gtk::Button::with_label("Sim, encerrar");
    confirm.add_css_class("btn-danger");
    actions.append(&cancel);
    actions.append(&confirm);
    bx.append(&actions);
    {
        let win = win.clone();
        cancel.connect_clicked(move |_| win.close());
    }
    {
        let win = win.clone();
        let cmd_tx = cmd_tx.clone();
        confirm.connect_clicked(move |_| {
            let _ = cmd_tx.send(BridgeRequest {
                id: None,
                method: "shutdownSession".into(),
                params: Value::Null,
            });
            win.close();
        });
    }
    win.present();
}

fn show_about_modal(parent: &gtk::ApplicationWindow) {
    let (win, bx) = modal_window(parent, "Sobre o Camcore");
    let title = gtk::Label::new(Some("Camcore Suite V1.16"));
    title.add_css_class("modal-title");
    title.set_halign(gtk::Align::Start);
    let text = gtk::Label::new(Some(
        "Cliente Linux nativo em Rust + GTK4.\n\
         Interface leve, sem WebKitGTK/Tauri, com preview e câmera virtual via ffmpeg.\n\
         Servidor Android transmite câmera e microfone por Wi-Fi ou USB.\n\
         Atualizações verificam as releases oficiais no GitHub.",
    ));
    text.add_css_class("modal-text");
    text.set_wrap(true);
    text.set_halign(gtk::Align::Start);
    bx.append(&title);
    bx.append(&text);
    let close = gtk::Button::with_label("Fechar");
    close.add_css_class("btn-primary");
    let win_c = win.clone();
    close.connect_clicked(move |_| win_c.close());
    bx.append(&close);
    win.present();
}

fn show_readme_modal(
    parent: &gtk::ApplicationWindow,
    cmd_tx: &mpsc::UnboundedSender<BridgeRequest>,
) {
    let (win, bx) = modal_window(parent, "Leia-me");
    let title = gtk::Label::new(Some("Guia rápido"));
    title.add_css_class("modal-title");
    title.set_halign(gtk::Align::Start);
    let text = gtk::Label::new(Some(
        "1. Instale o Camcore Server no Android e abra o app.\n\
         2. Conecte o celular via USB (ADB) ou na mesma rede Wi-Fi.\n\
         3. O cliente encontra o aparelho automaticamente; ou informe o IP.\n\
         4. Escolha a resolução (480p, 720p, 1080p, 2K ou 4K) e os FPS.\n\
         5. Ative a Câmera Virtual em Ajustes para usar no OBS, Meet e Discord.",
    ));
    text.add_css_class("modal-text");
    text.set_wrap(true);
    text.set_halign(gtk::Align::Start);
    bx.append(&title);
    bx.append(&text);
    let actions = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    actions.set_homogeneous(true);
    let open = gtk::Button::with_label("Abrir README.md");
    let close = gtk::Button::with_label("Fechar");
    close.add_css_class("btn-primary");
    actions.append(&open);
    actions.append(&close);
    bx.append(&actions);
    {
        let win = win.clone();
        let cmd_tx = cmd_tx.clone();
        open.connect_clicked(move |_| {
            let _ = cmd_tx.send(BridgeRequest {
                id: None,
                method: "openReadme".into(),
                params: Value::Null,
            });
            win.close();
        });
    }
    {
        let win = win.clone();
        close.connect_clicked(move |_| win.close());
    }
    win.present();
}
