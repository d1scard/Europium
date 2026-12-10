//! Page preview: hovering an internal link shows the note in a popover
//! (`.popover.hover-popover`, 450 x 400). In reading view a plain hover
//! does it; elsewhere Ctrl/Cmd must be held (`page-preview.json` can
//! change that per source).

use super::theme::Palette;
use super::Workspace;
use europium::{index, links, paths};
use egui::{Pos2, Rect, Ui};

/// How long a link must be hovered before its preview shows, and how long
/// the preview stays once the pointer leaves it.
const DELAY: f64 = 0.3;
const WIDTH: f32 = 450.0;
const HEIGHT: f32 = 400.0;

pub struct Hover {
    /// The note shown and the subpath within it.
    target: String,
    sub: String,
    /// The link that was hovered: where, and since when.
    anchor: Rect,
    since: f64,
    /// The last time the link or the popover was under the pointer.
    seen: f64,
    /// Where the popover was drawn last frame.
    rect: Option<Rect>,
}

/// Where links can be hovered, as `page-preview.json` and the settings
/// name them.
pub const SOURCES: [(&str, &str); 7] = [
    ("search", "Search, Backlinks, and Outgoing links"),
    ("preview", "Reading view"),
    ("editor", "Editing view"),
    ("tab-header", "Tab header"),
    ("graph", "Graph view"),
    ("bookmarks", "Bookmarks"),
    ("file-explorer", "Files"),
];

/// Does `source` ("preview", "editor", "file-explorer", ...) need Ctrl/Cmd?
pub fn needs_mod(ws: &Workspace, source: &str) -> bool {
    match ws.plugin_settings("page-preview.json")[source].as_bool() {
        Some(b) => b,
        None => source != "preview",
    }
}

/// A link to `linktext` (from note `from`) is under the pointer at `anchor`.
pub fn hovering(ui: &Ui, ws: &mut Workspace, source: &str, linktext: &str, from: &str, anchor: Rect) {
    if !ws.core_plugin("page-preview") {
        return;
    }
    if needs_mod(ws, source) && !ui.input(|i| i.modifiers.command) {
        return;
    }
    let (path, sub) = links::split_subpath(linktext);
    let Some(target) = index::first_linkpath_dest(&ws.vault, path, from).or_else(|| path.is_empty().then(|| from.to_string())) else { return };
    if !paths::is_markdown(&target) {
        return;
    }
    let now = ui.input(|i| i.time);
    // Links inside the preview itself do not replace it.
    if let Some(r) = ws.hover.as_ref().and_then(|h| h.rect)
        && ui.input(|i| i.pointer.hover_pos()).is_some_and(|pt| r.contains(pt))
    {
        return;
    }
    match &mut ws.hover {
        Some(h) if h.target == target && h.sub == sub => {
            h.seen = now;
            h.anchor = anchor;
        }
        // A link hovered while another preview is up replaces it, unless
        // the pointer is on its way into that preview.
        _ => ws.hover = Some(Hover { target, sub: sub.to_string(), anchor, since: now, seen: now, rect: None }),
    }
    ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(DELAY));
}

/// Draw the preview, if one is up.
pub fn show(ctx: &egui::Context, ws: &mut Workspace, p: &Palette) {
    let Some(h) = &ws.hover else { return };
    let now = ctx.input(|i| i.time);
    let pointer = ctx.input(|i| i.pointer.hover_pos());
    let over = |r: Option<Rect>| r.zip(pointer).is_some_and(|(r, pt)| r.expand(4.0).contains(pt));
    let (seen, since, anchor, rect) = (h.seen, h.since, h.anchor, h.rect);
    let seen = if over(rect) || over(Some(anchor)) { now } else { seen };
    if now - seen > DELAY {
        ws.hover = None;
        return;
    }
    if now - since < DELAY {
        ctx.request_repaint_after(std::time::Duration::from_secs_f64(DELAY - (now - since)));
        if let Some(h) = &mut ws.hover {
            h.seen = seen;
        }
        return;
    }
    let screen = ctx.content_rect();
    // Below the link, or above it when there is no room; inside the window.
    let below = anchor.bottom() + 6.0 + HEIGHT <= screen.bottom();
    // Above, it hangs from its bottom edge so it touches the link.
    let (y, pivot) = if below { (anchor.bottom() + 6.0, egui::Align2::LEFT_TOP) } else { (anchor.top() - 6.0, egui::Align2::LEFT_BOTTOM) };
    let x = anchor.left().min(screen.right() - WIDTH - 8.0).max(screen.left() + 8.0);
    let (target, sub) = {
        let h = ws.hover.as_ref().expect("checked");
        (h.target.clone(), h.sub.clone())
    };
    let text = ws.buffers.get(&target).map(|b| b.text.clone()).or_else(|| ws.vault.read(&target).ok()).unwrap_or_default();
    let (section, _) = super::reader::extract_section(&text, &sub);
    let base = super::editor::base_size(ws);
    let area = egui::Area::new(egui::Id::unique("page-preview")).order(egui::Order::Foreground).pivot(pivot).fixed_pos(Pos2::new(x, y)).constrain(true).show(ctx, |ui| {
        egui::Frame::new()
            .fill(p.bg_primary)
            .stroke(egui::Stroke::new(1.0, p.border_hover))
            .corner_radius(8)
            .shadow(egui::Shadow { offset: [0, 4], blur: 18, spread: 0, color: egui::Color32::from_black_alpha(if p.dark { 110 } else { 40 }) })
            .inner_margin(egui::Margin::symmetric(24, 16))
            .show(ui, |ui| {
                ui.set_width(WIDTH - 48.0);
                ui.set_max_height(HEIGHT - 32.0);
                egui::ScrollArea::vertical().id_salt(("page-preview-scroll", &target, &sub)).auto_shrink([false, true]).show(ui, |ui| {
                    let body = links::frontmatter_range(&section).map_or(section.as_str(), |r| &section[r.end..]);
                    super::reader::render_fragment(ui, ws, p, &target, body, base);
                });
            })
            .response
    });
    let r = area.response.rect;
    area.response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Tooltip, true, paths::display_name(&target)));
    if let Some(h) = &mut ws.hover {
        h.rect = Some(r);
        h.seen = seen;
    }
    ctx.request_repaint_after(std::time::Duration::from_secs_f64(DELAY));
}
