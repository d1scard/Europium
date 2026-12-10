//! Vault chooser shown when no vault is open: recent vaults on the left,
//! the brand splash and the open/create card on the right. Geometry follows
//! the original starter window (280 px list, 448 px card, 76.5 px rows).

use europium::i18n::tr;
use super::icons::{self, Icon};
use super::settings::{input_box, interactive};
use super::theme::{self, Palette};
use super::anim;
use europium::config::GlobalConfig;
use egui::{Color32, Id, Rect, Sense, Stroke, Ui, pos2, vec2};
use std::path::PathBuf;

#[derive(Default)]
pub struct StarterState {
    pub error: Option<String>,
    creating: bool,
    name: String,
    location: String,
    /// The vault that is asked about being deleted.
    deleting: Option<PathBuf>,
}

const LIST_W: f32 = 280.0;
const CARD_W: f32 = 448.0;
/// The splash needs this much width beside the vault list.
const MIN_SPLASH: f32 = 380.0;
const ITEM_H: f32 = 76.5;

/// Returns the vault folder to open, if the user picked one.
pub fn show(ui: &mut Ui, st: &mut StarterState, global: &mut GlobalConfig, p: &Palette) -> Option<PathBuf> {
    let mut open = None;
    let splash_bg = if p.dark { Color32::from_rgb(28, 28, 28) } else { p.bg_primary };
    egui::CentralPanel::default().frame(egui::Frame::new().fill(splash_bg)).show(ui, |ui| {
        let full = ui.max_rect();
        // Narrow windows: the vault list moves below the card.
        let side_list = full.width() - LIST_W >= MIN_SPLASH;
        let list_w = if side_list { LIST_W } else { 0.0 };
        let list = Rect::from_min_max(full.min, pos2(full.left() + list_w, full.bottom()));
        if side_list {
            recent_list(ui, list, st, global, p, &mut open);
        }
        let splash = Rect::from_min_max(pos2(list.right(), full.top()), full.max);
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(splash));
        egui::ScrollArea::vertical().id_salt("starter-splash").auto_shrink([false; 2]).show(&mut child, |ui| {
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            let area = ui.max_rect();
            let card_w = (area.width() - 72.0).min(CARD_W);
            let x = area.center().x - card_w / 2.0;
            let (top, _) = ui.allocate_exact_size(vec2(area.width(), 240.4), Sense::hover());
            brand(ui, top, p);
            if st.creating {
                create_page(ui, st, p, x, card_w, &mut open);
            } else {
                main_page(ui, st, p, x, card_w, &mut open);
                if !side_list && !global.vaults.is_empty() {
                    ui.add_space(24.0);
                    let h = 40.0 + global.vaults.len() as f32 * 53.5;
                    let (slot, _) = ui.allocate_exact_size(vec2(area.width(), h), Sense::hover());
                    let r = Rect::from_min_size(pos2(x, slot.top()), vec2(card_w, h));
                    recent_list(ui, r, st, global, p, &mut open);
                }
            }
            ui.add_space(24.0);
        });
    });
    confirm_delete(ui.ctx(), st, global, p);
    open
}

/// "Delete vault": what it does, and whether to.
fn confirm_delete(ctx: &egui::Context, st: &mut StarterState, global: &mut GlobalConfig, p: &Palette) {
    let Some(path) = st.deleting.clone() else { return };
    let name = path.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let r = egui::Modal::new(Id::unique("delete-vault")).show(ctx, |ui| {
        ui.set_width(420.0);
        ui.label(egui::RichText::new(format!("{} \u{201c}{name}\u{201d}", tr("Delete vault"))).size(18.0).strong().color(p.text_normal));
        ui.add_space(8.0);
        ui.label(egui::RichText::new(tr("Everything in this folder will be deleted, with the recovery copies of its notes. This can\u{2019}t be undone.")).color(p.text_normal));
        ui.add_space(6.0);
        ui.label(egui::RichText::new(path.display().to_string()).color(p.text_muted).size(theme::UI_SMALL));
        ui.add_space(12.0);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let no = ui.button(tr("Cancel")).clicked();
            let yes = ui.add(egui::Button::new(egui::RichText::new(tr("Delete forever")).color(Color32::WHITE)).fill(p.red)).clicked();
            (yes, no)
        })
        .inner
    });
    let (yes, no) = r.inner;
    if yes {
        st.error = global.delete_vault(&path).err();
    }
    if yes || no || r.should_close() {
        st.deleting = None;
    }
}

fn recent_list(ui: &mut Ui, list: Rect, st: &mut StarterState, global: &mut GlobalConfig, p: &Palette, open: &mut Option<PathBuf>) {
    let painter = ui.painter();
    painter.rect_filled(list, 0.0, p.bg_secondary);
    painter.vline(list.right() - 0.5, list.y_range(), Stroke::new(1.0, p.border));
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_max(list.min + vec2(0.0, 32.0), list.max - vec2(1.0, 0.0))));
    let mut remove = None;
    egui::ScrollArea::vertical().id_salt("starter-recent").auto_shrink([false; 2]).show(&mut child, |ui| {
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
        ui.add_space(8.0);
        for (i, v) in global.vaults.iter().enumerate() {
            let name = v.path.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            let path = v.path.display().to_string();
            let (slot, _) = ui.allocate_exact_size(vec2(ui.available_width(), 53.5), Sense::hover());
            let r = Rect::from_min_max(pos2(slot.left() + 8.0, slot.top()), pos2(slot.right() - 8.0, slot.bottom()));
            let id = Id::unique(("starter-vault", &path));
            let resp = ui.interact(r, id, Sense::click());
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &name));
            let opt = Rect::from_min_size(pos2(r.right() - 34.0, r.top() + 12.0), vec2(30.0, 30.0));
            let oresp = ui.interact(opt, id.with("opt"), Sense::click()).on_hover_text(tr("More options"));
            if resp.hovered() || oresp.hovered() {
                ui.painter().rect_filled(r, 4.0, p.hover);
            }
            let clip = ui.painter().with_clip_rect(Rect::from_min_max(r.min, pos2(r.right() - 24.0, r.bottom())));
            let g = clip.layout_no_wrap(name, theme::body(15.0), p.text_normal);
            theme::paint_line(&clip, g, r.left() + 12.0, r.top() + 9.0, 19.5, p.text_normal);
            let g = clip.layout_no_wrap(path.clone(), theme::body(12.0), p.text_muted);
            theme::paint_line(&clip, g, r.left() + 12.0, r.top() + 29.5, 16.0, p.text_muted);
            let oc = if oresp.hovered() { p.text_muted } else { p.text_faint };
            icons::paint(ui.painter(), Rect::from_center_size(opt.center(), vec2(16.0, 16.0)), Icon::Named("more-vertical"), oc);
            egui::Popup::menu(&oresp).show(|ui| {
                if ui.button(tr("Remove from list")).clicked() {
                    remove = Some(i);
                    ui.close();
                }
                if ui.button(egui::RichText::new(tr("Delete vault...")).color(p.red)).clicked() {
                    st.deleting = Some(v.path.clone());
                    ui.close();
                }
            });
            if resp.clicked() {
                *open = Some(v.path.clone());
            }
        }
    });
    if let Some(i) = remove {
        global.vaults.remove(i);
        let _ = global.save();
    }
}

/// The Europium logo (`assets/logo.png`), fitted into `r` and centred,
/// sitting on its bottom edge.
fn logo(ui: &Ui, r: Rect) {
    let img = egui::Image::new(egui::include_image!("../../assets/logo.png"));
    let aspect = 512.0 / 414.0;
    let (w, h) = if r.width() / r.height() > aspect { (r.height() * aspect, r.height()) } else { (r.width(), r.width() / aspect) };
    img.paint_at(ui, Rect::from_min_size(pos2(r.center().x - w / 2.0, r.bottom() - h), vec2(w, h)));
}

fn brand(ui: &mut Ui, top: Rect, p: &Palette) {
    let cx = top.center().x;
    logo(ui, Rect::from_min_size(pos2(cx - 50.0, top.top() + 56.0), vec2(100.0, 90.0)));
    let painter = ui.painter();
    let title_c = if p.dark { Color32::WHITE } else { p.text_normal };
    let g = painter.layout_no_wrap("Europium".into(), theme::weight(ui, "bold", 26.0), title_c);
    let w = g.size().x;
    theme::paint_line(painter, g, cx - w / 2.0, top.top() + 168.0, 25.0, title_c);
    let g = painter.layout_no_wrap(format!("Version {}", env!("CARGO_PKG_VERSION")), theme::body(13.0), p.text_muted);
    let w = g.size().x;
    theme::paint_line(painter, g, cx - w / 2.0, top.top() + 203.5, 16.9, p.text_muted);
}

/// A settings-style card of `n` rows; returns the rects of each row.
fn card(ui: &mut Ui, p: &Palette, x: f32, w: f32, n: usize) -> Vec<Rect> {
    let (slot, _) = ui.allocate_exact_size(vec2(ui.available_width(), ITEM_H * n as f32), Sense::hover());
    let r = Rect::from_min_size(pos2(x, slot.top()), vec2(w, slot.height()));
    ui.painter().rect_filled(r, 12.0, p.bg_primary_alt);
    (0..n)
        .map(|i| {
            let row = Rect::from_min_size(pos2(x, r.top() + i as f32 * ITEM_H), vec2(w, ITEM_H));
            if i > 0 {
                ui.painter().hline(row.left() + 20.0..=row.right() - 20.0, row.top() + 0.5, Stroke::new(1.0, p.border));
            }
            row
        })
        .collect()
}

fn row_text(ui: &Ui, p: &Palette, row: Rect, name: &str, desc: &str, max_w: f32) {
    let painter = ui.painter().with_clip_rect(Rect::from_min_size(row.min, vec2(20.0 + max_w, row.height())));
    let g = painter.layout_no_wrap(name.into(), theme::body(13.0), p.text_normal);
    theme::paint_line(&painter, g, row.left() + 20.0, row.top() + 20.0, 16.9, p.text_normal);
    let g = painter.layout_no_wrap(desc.into(), theme::body(12.0), p.text_muted);
    theme::paint_line(&painter, g, row.left() + 20.0, row.top() + 40.9, 15.6, p.text_muted);
}

fn button(ui: &mut Ui, p: &Palette, r: Rect, label: &str, cta: bool) -> bool {
    let id = Id::unique(("starter-btn", label));
    let resp = ui.interact(r, id, Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    let hover = anim::ease(ui.ctx(), id, resp.hovered(), 0.15, anim::EASE_IN_OUT);
    let (bg, fg) = if cta { (icons::mix(p.accent, p.text_accent, hover), Color32::WHITE) } else { (icons::mix(interactive(p, false), interactive(p, true), hover), p.text_normal) };
    input_box(ui, r, bg);
    let g = ui.painter().layout_no_wrap(label.into(), theme::body(13.0), fg);
    let gx = r.center().x - g.size().x / 2.0;
    theme::paint_line(ui.painter(), g, gx, r.top() + 6.5, 16.9, fg);
    resp.clicked()
}

fn error_line(ui: &mut Ui, st: &StarterState, p: &Palette, x: f32, w: f32) {
    if let Some(e) = &st.error {
        let (slot, _) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::hover());
        let g = ui.painter().layout(e.clone(), theme::body(13.0), p.red, w);
        let gw = g.size().x;
        theme::paint_line(ui.painter(), g, x + (w - gw) / 2.0, slot.top() + 8.0, 16.9, p.red);
    }
}

fn main_page(ui: &mut Ui, st: &mut StarterState, p: &Palette, x: f32, w: f32, open: &mut Option<PathBuf>) {
    ui.add_space(12.0);
    let rows = card(ui, p, x, w, 2);
    let items = [("Create new vault", "Start with an empty one.", "Create", true), ("Open folder as vault", "Use notes you already have.", "Open", false)];
    for (i, (row, (name, desc, label, cta))) in rows.iter().zip(items).enumerate() {
        row_text(ui, p, *row, name, desc, w - 160.0);
        let br = Rect::from_min_size(pos2(row.right() - 120.0, row.top() + 20.0), vec2(100.0, 30.0));
        if button(ui, p, br, label, cta) {
            st.error = None;
            if i == 0 {
                st.creating = true;
            } else if let Some(dir) = rfd::FileDialog::new().set_title("Open folder as vault").pick_folder() {
                *open = Some(dir);
            }
        }
    }
    error_line(ui, st, p, x, w);
}

fn create_page(ui: &mut Ui, st: &mut StarterState, p: &Palette, x: f32, w: f32, open: &mut Option<PathBuf>) {
    ui.add_space(12.0);
    // "← Back"
    let (slot, _) = ui.allocate_exact_size(vec2(ui.available_width(), 24.9), Sense::hover());
    let g = ui.painter().layout_no_wrap("Back".into(), theme::body(13.0), p.text_muted);
    let back = Rect::from_min_size(pos2(x + 12.0, slot.top()), vec2(16.0 + g.size().x, 16.9));
    let bresp = ui.interact(back, Id::unique("starter-back"), Sense::click());
    bresp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Back"));
    let bc = if bresp.hovered() { p.text_normal } else { p.text_muted };
    icons::paint(ui.painter(), Rect::from_min_size(pos2(x + 12.0, slot.top() + 0.4), vec2(16.0, 16.0)), Icon::Named("arrow-left"), bc);
    theme::paint_line(ui.painter(), g, x + 28.0, slot.top() + 0.4, 16.9, bc);
    let esc = ui.input(|i| i.key_pressed(egui::Key::Escape));
    if bresp.clicked() || esc {
        st.creating = false;
        st.error = None;
        return;
    }
    // Heading.
    let (slot, _) = ui.allocate_exact_size(vec2(ui.available_width(), 19.5 + 16.0), Sense::hover());
    let g = ui.painter().layout_no_wrap("Create local vault".into(), theme::weight(ui, "bold", 15.0), p.text_normal);
    theme::paint_line(ui.painter(), g, x + 16.0, slot.top(), 19.5, p.text_normal);

    let rows = card(ui, p, x, w, 2);
    // Vault name.
    row_text(ui, p, rows[0], "Vault name", "What its folder is called.", w - 210.0);
    let ir = Rect::from_min_size(pos2(rows[0].right() - 170.0, rows[0].top() + 20.0), vec2(150.0, 30.0));
    ui.painter().rect_filled(ir, 5.0, p.form_field);
    let te = egui::TextEdit::singleline(&mut st.name)
        .id(Id::unique("starter-vault-name"))
        .frame(egui::Frame::NONE)
        .font(theme::body(13.0))
        .hint_text(egui::RichText::new(tr("Vault name")).color(p.text_faint))
        .text_color(p.text_normal)
        .align(egui::Align2::LEFT_CENTER);
    let inner = ir.shrink2(vec2(8.0, 4.0));
    let resp = ui.new_child(egui::UiBuilder::new().max_rect(inner)).add_sized(inner.size(), te).on_hover_cursor(egui::CursorIcon::Text);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Vault name"));
    let focused = resp.has_focus();
    let border = if focused || resp.hovered() { p.border_hover } else { p.border };
    ui.painter().rect_stroke(ir, 5.0, Stroke::new(1.0, border), egui::StrokeKind::Inside);
    if focused {
        ui.painter().rect_stroke(ir.expand(1.0), 6.0, Stroke::new(2.0, p.accent.gamma_multiply(0.35)), egui::StrokeKind::Outside);
    }
    let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
    // Location.
    let desc = if st.location.trim().is_empty() { "Where its folder goes.".to_string() } else { format!("The vault will be in: {}", st.location) };
    row_text(ui, p, rows[1], "Location", &desc, w - 160.0);
    let br = Rect::from_min_size(pos2(rows[1].right() - 120.0, rows[1].top() + 20.0), vec2(100.0, 30.0));
    if button(ui, p, br, "Browse", false)
        && let Some(dir) = rfd::FileDialog::new().set_title("Where the vault goes").pick_folder()
    {
        st.location = dir.display().to_string();
    }
    // Create.
    ui.add_space(12.0);
    let (slot, _) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::hover());
    let g = ui.painter().layout_no_wrap("Create".into(), theme::body(13.0), Color32::WHITE);
    let bw = g.size().x + 24.0;
    let cr = Rect::from_min_size(pos2(x + (w - bw) / 2.0, slot.top()), vec2(bw, 30.0));
    if button(ui, p, cr, "Create", true) || enter {
        match create_vault(&st.name, &st.location) {
            Ok(dir) => {
                st.creating = false;
                st.error = None;
                st.name.clear();
                *open = Some(dir);
            }
            Err(e) => st.error = Some(e),
        }
    }
    error_line(ui, st, p, x, w);
}

fn create_vault(name: &str, location: &str) -> Result<PathBuf, String> {
    let name = name.trim();
    europium::paths::validate_name(name).map_err(|e| format!("Vault name: {e}"))?;
    let loc = PathBuf::from(location.trim());
    if location.trim().is_empty() || !loc.is_dir() {
        return Err("Choose an existing folder as the location.".into());
    }
    let dir = loc.join(name);
    if dir.exists() {
        return Err("A folder with that name already exists at this location.".into());
    }
    std::fs::create_dir_all(dir.join(".obsidian")).map_err(|e| e.to_string())?;
    Ok(dir)
}
