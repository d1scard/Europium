//! Result lists shared by the backlinks, outgoing links and search panes,
//! drawn with the original's measured geometry:
//!
//! - a 40 px nav header with 28x24 buttons, 2 px apart, centred, at y+8;
//! - pane padding `4px 12px 32px`;
//! - section rows ("Linked mentions") 24.9 px + 2 px margin, 13 px weight
//!   500 text (faint while collapsed) and a 12 px faint count at the right;
//! - result containers padded `4px 1px 16px`; file title rows indented
//!   24 px with a 10 px chevron that turns -90deg when collapsed (100 ms);
//! - match cards: primary background, 4 px radius, a 1 px border ring,
//!   `4px 0 8px` margins, each match padded `8px 20px 8px 12px`, 12 px text
//!   with the matched text highlighted.

use europium::i18n::tr;
use super::anim;
use super::icons::{self, Btn, Icon};
use super::theme::{self, Palette};
use egui::text::{LayoutJob, TextFormat};
use egui::{Id, Rect, Response, Sense, Ui, pos2, vec2};
use std::ops::Range;

pub const ROW_H: f32 = 24.9;
pub const ROW_STEP: f32 = 26.9;
pub const PAD_X: f32 = 12.0;

/// The 40 px header with centred action buttons. `buttons` are
/// (icon, tooltip, active). Returns the index clicked and the responses.
pub fn nav_bar(ui: &mut Ui, p: &Palette, salt: &str, buttons: &[(Icon, &str, bool)]) -> Vec<Response> {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::hover());
    let n = buttons.len() as f32;
    let total = n * 28.0 + (n - 1.0).max(0.0) * 2.0;
    let mut x = rect.left() + ((rect.width() - total) / 2.0).round();
    let mut out = vec![];
    for (icon, tip, active) in buttons {
        let r = Rect::from_min_size(pos2(x, rect.top() + 8.0), vec2(28.0, 24.0));
        let resp = ui.interact(r, Id::unique((salt, *tip)), Sense::click());
        icons::paint_button(ui, &resp, r, *icon, p, Btn::new(p).active(*active));
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, *tip));
        out.push(resp.on_hover_text(tr(tip)));
        x += 30.0;
    }
    out
}

fn flair(ui: &Ui, p: &Palette, rect: Rect, text: &str) {
    let g = ui.painter().layout_no_wrap(text.to_string(), theme::body(12.0), p.text_faint);
    let x = rect.right() - 8.0 - g.size().x;
    theme::paint_line(ui.painter(), g, x, rect.top() + 7.0, 12.0, p.text_faint);
}

/// A section header row ("Linked mentions  2"). Click toggles it.
pub fn section(ui: &mut Ui, p: &Palette, id: Id, title: &str, count: Option<usize>, open: bool) -> Response {
    let (slot, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_STEP), Sense::hover());
    let r = Rect::from_min_size(pos2(slot.left() + PAD_X, slot.top()), vec2(slot.width() - 2.0 * PAD_X, ROW_H));
    let resp = ui.interact(r, id, Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, open, title));
    if resp.hovered() {
        ui.painter().rect_filled(r, 8.0, icons::over(p.bg_secondary, p.hover));
    }
    let c = if open || resp.hovered() { p.text_normal } else { p.text_faint };
    let g = ui.painter().layout_no_wrap(tr(title), theme::weight(ui, "medium", 13.0), c);
    theme::paint_line(&ui.painter().with_clip_rect(r), g, r.left() + 8.0, r.top() + 4.0, 16.9, c);
    if let Some(n) = count {
        flair(ui, p, r, &n.to_string());
    }
    resp
}

/// Space inside a result container (`padding: 4px 1px 16px`).
pub fn container_top(ui: &mut Ui) {
    ui.add_space(4.0);
}

pub fn container_bottom(ui: &mut Ui) {
    ui.add_space(16.0);
}

/// A collapsible file title row inside a result container.
pub fn file_title(ui: &mut Ui, p: &Palette, id: Id, name: &str, count: Option<usize>, open: bool) -> Response {
    file_title_ex(ui, p, id, name, &[], count, open, PAD_X + 1.0)
}

/// [`file_title`] with highlighted ranges in the name and a custom inset
/// (search results sit 12 px in, backlinks 13 px).
#[allow(clippy::too_many_arguments)]
pub fn file_title_ex(ui: &mut Ui, p: &Palette, id: Id, name: &str, ranges: &[Range<usize>], count: Option<usize>, open: bool, inset: f32) -> Response {
    let (slot, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_STEP), Sense::hover());
    let r = Rect::from_min_size(pos2(slot.left() + inset, slot.top()), vec2(slot.width() - 2.0 * inset, ROW_H));
    let resp = ui.interact(r, id, Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::TreeItem, true, open, name));
    if resp.hovered() {
        ui.painter().rect_filled(r, 8.0, icons::over(p.bg_secondary, p.hover));
    }
    let k = anim::ease(ui.ctx(), id.with("chev"), open, 0.1, anim::EASE_IN_OUT);
    let rot = -(1.0 - k) * std::f32::consts::FRAC_PI_2;
    let c = pos2(r.left() + 12.0, r.top() + 12.4);
    let color = if resp.hovered() { p.text_muted } else { p.text_faint };
    icons::paint_full(ui.painter(), Rect::from_center_size(c, vec2(10.0, 10.0)), Icon::RightTriangle, color, 4.0, rot, None);
    let m = Match { text: name, ranges: ranges.to_vec() };
    let mut job = match_job(&m, p, f32::INFINITY);
    for s in &mut job.sections {
        s.format.font_id = theme::body(13.0);
        s.format.line_height = Some(16.9);
        s.format.color = p.text_normal;
    }
    let g = ui.painter().layout_job(job);
    theme::paint_line(&ui.painter().with_clip_rect(r.shrink2(vec2(4.0, 0.0))), g, r.left() + 24.0, r.top() + 4.0, 16.9, p.text_normal);
    if let Some(n) = count {
        flair(ui, p, r, &n.to_string());
    }
    resp
}

/// A link row: 14 px icon, 13 px muted text and an optional faint 11 px
/// subtext line (outgoing links: the folder, or the note of a heading).
pub fn icon_row(ui: &mut Ui, p: &Palette, id: Id, icon: Icon, text: &str, sub: Option<&str>) -> Response {
    let h = if sub.is_some() { 39.3 } else { ROW_H };
    let (slot, _) = ui.allocate_exact_size(vec2(ui.available_width(), h + 2.0), Sense::hover());
    let r = Rect::from_min_size(pos2(slot.left() + PAD_X + 1.0, slot.top()), vec2(slot.width() - 2.0 * PAD_X - 2.0, h));
    let resp = ui.interact(r, id, Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TreeItem, true, text));
    let hover = resp.hovered();
    if hover {
        ui.painter().rect_filled(r, 8.0, icons::over(p.bg_secondary, p.hover));
    }
    let c = if hover { p.text_normal } else { p.text_muted };
    icons::paint(ui.painter(), Rect::from_min_size(pos2(r.left() + 5.0, r.top() + 5.4), vec2(14.0, 14.0)), icon, c);
    let clip = ui.painter().with_clip_rect(r.shrink2(vec2(4.0, 0.0)));
    let g = ui.painter().layout_no_wrap(text.to_string(), theme::body(13.0), c);
    theme::paint_line(&clip, g, r.left() + 24.0, r.top() + 4.0, 16.9, c);
    if let Some(sub) = sub {
        let g = ui.painter().layout_no_wrap(sub.to_string(), theme::body(11.05), p.text_faint);
        theme::paint_line(&clip, g, r.left() + 24.0, r.top() + 20.9, 14.365, p.text_faint);
    }
    resp
}

/// One match: text with highlighted byte ranges.
pub struct Match<'a> {
    pub text: &'a str,
    pub ranges: Vec<Range<usize>>,
}

fn match_job(m: &Match, p: &Palette, width: f32) -> LayoutJob {
    let mut job = LayoutJob::default();
    job.wrap.max_width = width;
    let normal = TextFormat { font_id: theme::body(12.0), color: p.text_muted, line_height: Some(15.6), ..Default::default() };
    let hl = TextFormat { background: p.highlight, color: p.text_normal, ..normal.clone() };
    let mut pos = 0;
    for r in &m.ranges {
        if r.start < pos || r.end > m.text.len() || !m.text.is_char_boundary(r.start) || !m.text.is_char_boundary(r.end) {
            continue;
        }
        job.append(&m.text[pos..r.start], 0.0, normal.clone());
        job.append(&m.text[r.clone()], 0.0, hl.clone());
        pos = r.end;
    }
    job.append(&m.text[pos..], 0.0, normal);
    job
}

/// A card of matches for one file; returns the index clicked.
pub fn match_card(ui: &mut Ui, p: &Palette, id: Id, matches: &[Match]) -> Option<usize> {
    match_card_ex(ui, p, id, matches, PAD_X + 1.0)
}

pub fn match_card_ex(ui: &mut Ui, p: &Palette, id: Id, matches: &[Match], inset: f32) -> Option<usize> {
    ui.add_space(4.0);
    let full = ui.available_width();
    let x = ui.max_rect().left() + inset;
    let w = full - 2.0 * inset;
    let inner_w = w - 32.0;
    let jobs: Vec<_> = matches.iter().map(|m| ui.painter().layout_job(match_job(m, p, inner_w))).collect();
    let heights: Vec<f32> = jobs.iter().map(|g| g.rows.len() as f32 * 15.6 + 16.0).collect();
    let total: f32 = heights.iter().sum::<f32>();
    let (slot, _) = ui.allocate_exact_size(vec2(full, total), Sense::hover());
    let card = Rect::from_min_size(pos2(x, slot.top()), vec2(w, total));
    ui.painter().rect_filled(card, 4.0, p.bg_primary);
    let mut clicked = None;
    let mut y = card.top();
    for (i, (g, h)) in jobs.into_iter().zip(heights).enumerate() {
        let r = Rect::from_min_size(pos2(card.left(), y), vec2(w, h));
        let resp = ui.interact(r, id.with(i), Sense::click());
        if resp.hovered() {
            let cr = egui::CornerRadius {
                nw: if i == 0 { 4 } else { 0 },
                ne: if i == 0 { 4 } else { 0 },
                sw: if i == matches.len() - 1 { 4 } else { 0 },
                se: if i == matches.len() - 1 { 4 } else { 0 },
            };
            ui.painter().rect_filled(r, cr, icons::over(p.bg_primary, p.hover));
        }
        if i > 0 {
            ui.painter().hline(r.left()..=r.right(), r.top(), egui::Stroke::new(1.0, p.border));
        }
        theme::paint_line(ui.painter(), g, r.left() + 12.0, r.top() + 8.0, 15.6, p.text_muted);
        if resp.clicked() {
            clicked = Some(i);
        }
        y += h;
    }
    // `box-shadow: 0 0 0 1px var(--background-modifier-border)`.
    ui.painter().rect_stroke(card, 4.0, egui::Stroke::new(1.0, p.border), egui::StrokeKind::Outside);
    ui.add_space(8.0);
    clicked
}

/// An italic-free faint message row ("No backlinks found.").
pub fn message(ui: &mut Ui, p: &Palette, text: &str) {
    let (slot, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_STEP), Sense::hover());
    let g = ui.painter().layout_no_wrap(tr(text), theme::body(13.0), p.text_faint);
    theme::paint_line(ui.painter(), g, slot.left() + PAD_X + 9.0, slot.top() + 4.0, 16.9, p.text_faint);
}

/// A tree row (tags, properties, outline): 24 px text inset plus 17 px per
/// level, an optional collapse chevron or 16 px icon at the left, muted
/// text (normal when `active` or hovered) and a faint count on the right.
/// Returns the row response and whether the chevron was clicked.
pub struct TreeRow<'a> {
    pub depth: usize,
    pub open: Option<bool>,
    pub icon: Option<Icon>,
    pub text: &'a str,
    pub count: Option<usize>,
    pub active: bool,
}

pub fn tree_row(ui: &mut Ui, p: &Palette, id: Id, row: TreeRow) -> (Response, bool) {
    tree_row_ex(ui, p, id, row, Sense::click())
}

/// [`tree_row`] with a custom sense (bookmarks rows can be dragged).
pub fn tree_row_ex(ui: &mut Ui, p: &Palette, id: Id, row: TreeRow, sense: Sense) -> (Response, bool) {
    let (slot, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_STEP), Sense::hover());
    let r = Rect::from_min_size(pos2(slot.left() + PAD_X, slot.top()), vec2(slot.width() - 2.0 * PAD_X, ROW_H));
    let resp = ui.interact(r, id, sense);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TreeItem, true, row.text));
    let hover = resp.hovered();
    if hover || row.active {
        ui.painter().rect_filled(r, 8.0, icons::over(p.bg_secondary, p.hover));
    }
    let indent = row.depth as f32 * 17.0;
    // Indentation guides for each ancestor level, spanning the row slot so
    // consecutive children draw one continuous line.
    for lvl in 0..row.depth {
        let gx = r.left() + 12.0 + lvl as f32 * 17.0;
        ui.painter().rect_filled(Rect::from_min_max(pos2(gx, slot.top()), pos2(gx + 1.0, slot.bottom())), 0.0, p.guide);
    }
    let mut chevron = false;
    if let Some(open) = row.open {
        let cr = Rect::from_min_size(pos2(r.left() + 4.0 + indent, r.top() + 4.0), vec2(16.0, 16.9));
        let cresp = ui.interact(cr, id.with("chev"), Sense::click());
        chevron = cresp.clicked();
        let k = anim::ease(ui.ctx(), id.with("chev-anim"), open, 0.1, anim::EASE_IN_OUT);
        let rot = -(1.0 - k) * std::f32::consts::FRAC_PI_2;
        let color = if hover || cresp.hovered() { p.text_muted } else { p.text_faint };
        icons::paint_full(ui.painter(), Rect::from_center_size(pos2(cr.center().x, r.top() + 12.4), vec2(10.0, 10.0)), Icon::RightTriangle, color, 4.0, rot, None);
    } else if let Some(icon) = row.icon {
        icons::paint(ui.painter(), Rect::from_min_size(pos2(r.left() + 5.0 + indent, r.top() + 5.4), vec2(14.0, 14.0)), icon, p.text_muted);
    }
    let c = if row.active || hover { p.text_normal } else { p.text_muted };
    let g = ui.painter().layout_no_wrap(row.text.to_string(), theme::body(13.0), c);
    theme::paint_line(&ui.painter().with_clip_rect(r.shrink2(vec2(4.0, 0.0))), g, r.left() + 24.0 + indent, r.top() + 4.0, 16.9, c);
    if let Some(n) = row.count {
        flair(ui, p, r, &n.to_string());
    }
    (resp, chevron)
}

/// The optional filter box under a nav bar ("Show search filter").
pub fn filter_box(ui: &mut Ui, p: &Palette, id: Id, text: &mut String) {
    let (slot, _) = ui.allocate_exact_size(vec2(ui.available_width(), 38.0), Sense::hover());
    let r = Rect::from_min_size(pos2(slot.left() + PAD_X, slot.top() + 2.0), vec2(slot.width() - 2.0 * PAD_X, 30.0));
    ui.painter().rect_filled(r, 5.0, p.form_field);
    icons::paint(ui.painter(), Rect::from_min_size(pos2(r.left() + 8.0, r.center().y - 8.0), vec2(16.0, 16.0)), Icon::Search, p.text_faint);
    let te = egui::TextEdit::singleline(text)
        .id(id)
        .frame(egui::Frame::NONE)
        .font(theme::body(13.0))
        .hint_text(egui::RichText::new(tr("Search...")).color(p.text_faint))
        .align(egui::Align2::LEFT_CENTER);
    let inner = Rect::from_min_max(pos2(r.left() + 30.0, r.top() + 4.0), pos2(r.right() - 8.0, r.bottom() - 4.0));
    let resp = ui.new_child(egui::UiBuilder::new().max_rect(inner)).add_sized(inner.size(), te);
    let border = if resp.has_focus() { p.border_hover } else { p.border };
    ui.painter().rect_stroke(r, 5.0, egui::Stroke::new(1.0, border), egui::StrokeKind::Inside);
}
