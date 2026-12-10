//! Slides core plugin: a note shown as a full-window presentation, one
//! slide per `---`-separated section, in the style of the reveal.js
//! black (or, under a light theme, white) theme it uses.

use europium::i18n::tr;
use super::icons::{self, Btn, Icon};
use super::reader;
use super::theme::Palette;
use super::Workspace;
use europium::editing;
use egui::{pos2, vec2, Color32, Id, Key, Rect, Sense, Ui};

/// The running presentation.
pub struct SlideShow {
    pub path: String,
    pub index: usize,
}

/// reveal.js lays slides out at 960×700 and scales them to the window.
const SLIDE_W: f32 = 960.0;
const SLIDE_H: f32 = 700.0;
const LINK: Color32 = Color32::from_rgb(0x42, 0xaf, 0xfa);
const LINK_LIGHT: Color32 = Color32::from_rgb(0x2a, 0x76, 0xdd);

fn slide_palette(p: &Palette) -> Palette {
    let mut s = *p;
    if p.dark {
        s.bg_primary = Color32::from_rgb(0x19, 0x19, 0x19);
        s.text_normal = Color32::WHITE;
        s.text_muted = Color32::from_gray(0xc8);
        s.text_accent = LINK;
        s.accent = LINK;
    } else {
        s.bg_primary = Color32::WHITE;
        s.text_normal = Color32::from_gray(0x22);
        s.text_muted = Color32::from_gray(0x55);
        s.text_accent = LINK_LIGHT;
        s.accent = LINK_LIGHT;
    }
    s
}

/// Draw the presentation over the whole window. Returns false once closed.
pub fn show(ui: &mut Ui, ws: &mut Workspace, p: &Palette) -> bool {
    let Some((path, start)) = ws.slides.as_ref().map(|s| (s.path.clone(), s.index)) else { return false };
    let text = ws.buffer(&path).map(|b| b.text.clone()).or_else(|| ws.vault.read(&path).ok()).unwrap_or_default();
    let slides = editing::slides(&text);
    let n = slides.len();
    let mut index = start.min(n - 1);
    let sp = slide_palette(p);
    let full = ui.max_rect();
    ui.painter().rect_filled(full, 0.0, sp.bg_primary);

    // Keys, as reveal.js binds them.
    let mut close = false;
    ui.input_mut(|i| {
        for k in [Key::ArrowRight, Key::ArrowDown, Key::Space, Key::PageDown, Key::N, Key::L, Key::J] {
            if i.consume_key(egui::Modifiers::NONE, k) {
                index = (index + 1).min(n - 1);
            }
        }
        for k in [Key::ArrowLeft, Key::ArrowUp, Key::PageUp, Key::Backspace, Key::P, Key::H, Key::K] {
            if i.consume_key(egui::Modifiers::NONE, k) {
                index = index.saturating_sub(1);
            }
        }
        if i.consume_key(egui::Modifiers::NONE, Key::Home) {
            index = 0;
        }
        if i.consume_key(egui::Modifiers::NONE, Key::End) {
            index = n - 1;
        }
        if i.consume_key(egui::Modifiers::NONE, Key::Escape) {
            close = true;
        }
    });

    // The slide, scaled to fit and centred; its height from the last frame.
    let scale = (full.width() / SLIDE_W).min(full.height() / SLIDE_H).max(0.2);
    let w = SLIDE_W * scale * 0.9;
    let hid = Id::unique(("slide-height", &path, index));
    let (last_w, last_h): (f32, f32) = ui.data(|d| d.get_temp(hid)).unwrap_or((w, 0.0));
    let top = full.top() + ((full.height() - last_h) / 2.0).max(16.0 * scale);
    let left = full.center().x - last_w.min(w) / 2.0;
    let area = Rect::from_min_size(pos2(left, top), vec2(w, full.bottom() - top));
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(area).id_salt(("slide", index)).layout(egui::Layout::top_down(egui::Align::Min)));
    child.set_clip_rect(full);
    child.set_max_width(w);
    reader::render_fragment(&mut child, ws, &sp, &path, &slides[index].1, 42.0 * scale * 0.75);
    let (cw, h) = (child.min_rect().width(), child.min_rect().height());
    if (h - last_h).abs() > 0.5 || (cw - last_w).abs() > 0.5 {
        ui.data_mut(|d| d.insert_temp(hid, (cw, h)));
        ui.ctx().request_repaint();
    }

    // Progress bar along the bottom.
    let bar = Rect::from_min_size(pos2(full.left(), full.bottom() - 3.0), vec2(full.width(), 3.0));
    ui.painter().rect_filled(bar, 0.0, sp.text_normal.gamma_multiply(0.2));
    let done = if n > 1 { index as f32 / (n - 1) as f32 } else { 1.0 };
    ui.painter().rect_filled(Rect::from_min_size(bar.min, vec2(bar.width() * done, 3.0)), 0.0, sp.accent);

    // Controls: previous/next arrows bottom right, close top right.
    let arrow = |ui: &mut Ui, at: egui::Pos2, icon: Icon, label: &str, enabled: bool| -> bool {
        let r = Rect::from_center_size(at, vec2(36.0, 36.0));
        let resp = ui.interact(r, Id::unique(("slide-ctl", label)), if enabled { Sense::click() } else { Sense::hover() });
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
        let c = if !enabled { sp.accent.gamma_multiply(0.2) } else if resp.hovered() { sp.text_normal } else { sp.accent };
        icons::paint(ui.painter(), r.shrink(6.0), icon, c);
        enabled && resp.clicked()
    };
    let br = pos2(full.right() - 30.0, full.bottom() - 30.0);
    if arrow(ui, br - vec2(44.0, 0.0), Icon::Named("chevron-left"), "Previous slide", index > 0) {
        index -= 1;
    }
    if arrow(ui, br, Icon::Named("chevron-right"), "Next slide", index + 1 < n) {
        index += 1;
    }
    let cr = Rect::from_min_size(pos2(full.right() - 44.0, full.top() + 12.0), vec2(28.0, 28.0));
    let resp = ui.interact(cr, Id::unique("slides-close"), Sense::click()).on_hover_text(tr("Close"));
    icons::paint_button(ui, &resp, cr, Icon::Named("x-square"), &sp, Btn::new(&sp));
    if resp.clicked() {
        close = true;
    }

    if close {
        ws.slides = None;
        return false;
    }
    if let Some(s) = &mut ws.slides {
        s.index = index;
    }
    true
}
