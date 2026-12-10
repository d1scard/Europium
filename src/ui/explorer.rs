//! File explorer tree (left sidebar "Files" view).

use europium::i18n::tr;
use super::anim;
use super::icons::{self, Icon};
use super::theme::{self, Palette};
use super::{Action, Workspace};
use europium::paths;
use europium::vault::{SortOrder, sort_entries};
use egui::{Id, Key, RichText, Sense, Stroke, Ui, vec2};
use std::collections::BTreeSet;

#[derive(Default)]
pub struct ExplorerState {
    pub expanded: BTreeSet<String>,
    pub sort: SortOrder,
    renaming: Option<Rename>,
    scroll_to: Option<String>,
    last_active: Option<String>,
    /// Multi-selection (Alt+click toggles, Shift+click extends).
    pub selected: BTreeSet<String>,
    /// Where a Shift+click range starts.
    anchor: Option<String>,
}

/// Several files dragged at once.
#[derive(Clone)]
pub struct DraggedFiles(pub Vec<String>);

struct Rename {
    path: String,
    text: String,
    focus: bool,
}

impl ExplorerState {
    /// Expand all ancestors of `path` and scroll it into view.
    pub fn reveal(&mut self, path: &str) {
        let mut d = paths::dirname(path).to_string();
        while !d.is_empty() {
            self.expanded.insert(d.clone());
            d = paths::dirname(&d).to_string();
        }
        self.scroll_to = Some(path.to_string());
    }

    pub fn start_rename(&mut self, path: &str) {
        let name = if paths::is_markdown(path) { paths::stem(path) } else { paths::basename(path) };
        self.renaming = Some(Rename { path: path.to_string(), text: name.to_string(), focus: true });
    }

    pub fn clear_selection(&mut self) {
        self.selected.clear();
    }

    pub fn on_rename(&mut self, from: &str, to: &str) {
        let prefix = format!("{from}/");
        let moved: Vec<String> = self.expanded.iter().filter(|e| *e == from || e.starts_with(&prefix)).cloned().collect();
        for m in moved {
            self.expanded.remove(&m);
            self.expanded.insert(format!("{to}{}", &m[from.len()..]));
        }
    }
}

/// Row box (`--nav-item-size` 13px, 4px padding) and its 2px bottom margin.
const ROW_H: f32 = 24.9;
const ROW_STEP: f32 = 26.9;
/// Per-level indent (`--nav-item-children-margin-start`).
const INDENT: f32 = 17.0;
/// Tree container padding (`4px 12px 24px`).
const PAD_X: f32 = 12.0;

pub fn show(ui: &mut Ui, ws: &mut Workspace, p: &Palette) {
    // Auto-reveal follows the active file.
    let active = ws.active_file();
    if ws.auto_reveal && active != ws.explorer.last_active
        && let Some(a) = &active {
            ws.explorer.reveal(a);
        }
    ws.explorer.last_active = active.clone();

    // Navigation buttons: 28x24 icons, 2px apart, centred, 8px from the top.
    let top = ui.max_rect().top();
    let all_collapsed = ws.explorer.expanded.is_empty();
    let n = 5.0;
    let total = n * 28.0 + (n - 1.0) * 2.0;
    let mut x = ui.max_rect().left() + ((ui.max_rect().width() - total) / 2.0).round();
    let y = top + 8.0;
    let mut btn = |ui: &mut Ui, icon: Icon, tip: &str, active: bool| -> egui::Response {
        let r = egui::Rect::from_min_size(egui::pos2(x, y), vec2(28.0, 24.0));
        x += 30.0;
        let resp = ui.interact(r, Id::unique(("nav-btn", tip)), Sense::click());
        icons::paint_button(ui, &resp, r, icon, p, icons::Btn::new(p).active(active));
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tip));
        resp.on_hover_text(tip)
    };
    if btn(ui, Icon::Edit, "New note", false).clicked() {
        ws.actions.push(Action::NewNote { parent: Some(String::new()), new_tab: false });
    }
    if btn(ui, Icon::FolderPlus, "New folder", false).clicked() {
        ws.actions.push(Action::NewFolder { parent: String::new() });
    }
    let r = btn(ui, Icon::SortAsc, "Change sort order", false);
    let sort = &mut ws.explorer.sort;
    egui::Popup::menu(&r).show(|ui| {
        for o in SortOrder::ALL {
            if ui.radio(*sort == o, o.label()).clicked() {
                *sort = o;
                ui.close();
            }
        }
    });
    if btn(ui, Icon::GalleryVertical, "Auto-reveal current file", ws.auto_reveal).clicked() {
        ws.auto_reveal = !ws.auto_reveal;
        if ws.auto_reveal
            && let Some(a) = ws.active_file()
        {
            ws.explorer.reveal(&a);
        }
    }
    let (icon, tip) = if all_collapsed { (Icon::ChevronsUpDown, "Expand all") } else { (Icon::ChevronsDownUp, "Collapse all") };
    if btn(ui, icon, tip, false).clicked() {
        if all_collapsed {
            ws.explorer.expanded = ws.vault.folders().map(|f| f.path.clone()).collect();
        } else {
            ws.explorer.expanded.clear();
        }
    }

    let tree = egui::Rect::from_min_max(egui::pos2(ui.max_rect().left(), top + 40.0), ui.max_rect().max);
    if !ws.explorer.selected.is_empty() && ui.memory(|m| m.focused().is_none()) && ws.modal.is_none() {
        if ui.input(|i| i.key_pressed(Key::Escape)) {
            ws.explorer.clear_selection();
        } else if ui.input(|i| i.key_pressed(Key::Delete)) {
            let items = top_level(&ws.explorer.selected);
            ws.actions.push(Action::AskDeleteMany(items));
            ws.explorer.clear_selection();
        }
    }
    let mut tui = ui.new_child(egui::UiBuilder::new().max_rect(tree).id_salt("explorer-tree"));
    tui.set_clip_rect(tree.intersect(ui.clip_rect()));
    egui::ScrollArea::vertical().id_salt("explorer").auto_shrink([false; 2]).show(&mut tui, |ui| {
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
        ui.add_space(4.0);
        folder_children(ui, ws, p, "", 0, active.as_deref());
        // Remaining space acts as the vault root (drop target and context menu).
        let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), ui.available_height().max(60.0)), Sense::click());
        if let Some(src) = r.dnd_release_payload::<String>() {
            ws.actions.push(Action::Move { from: (*src).clone(), to_folder: String::new() });
        } else if let Some(list) = r.dnd_release_payload::<DraggedFiles>() {
            ws.actions.push(Action::MoveMany { from: list.0.clone(), to_folder: String::new() });
            ws.explorer.clear_selection();
        } else if r.dnd_hover_payload::<String>().is_some() || r.dnd_hover_payload::<DraggedFiles>().is_some() {
            ui.painter().rect_stroke(rect.shrink2(vec2(PAD_X, 0.0)), 8.0, Stroke::new(1.0, p.accent), egui::StrokeKind::Inside);
        }
        r.context_menu(|ui| {
            if ui.button(tr("New note")).clicked() {
                ws.actions.push(Action::NewNote { parent: Some(String::new()), new_tab: false });
                ui.close();
            }
            if ui.button(tr("New folder")).clicked() {
                ws.actions.push(Action::NewFolder { parent: String::new() });
                ui.close();
            }
        });
    });
}

/// Selected items without those inside a selected folder.
pub fn top_level(sel: &BTreeSet<String>) -> Vec<String> {
    sel.iter().filter(|p| !sel.iter().any(|q| p.starts_with(&format!("{q}/")))).cloned().collect()
}

/// Rows in display order, through expanded folders.
fn visible_order(ws: &Workspace, folder: &str, out: &mut Vec<String>) {
    for (path, is_folder) in visible_entries(ws, folder) {
        out.push(path.clone());
        if is_folder && ws.explorer.expanded.contains(&path) {
            visible_order(ws, &path, out);
        }
    }
}

fn visible_entries(ws: &Workspace, folder: &str) -> Vec<(String, bool)> {
    let show_all = ws.config.app.bool("showUnsupportedFiles");
    let mut c = ws.vault.children(folder);
    c.retain(|e| e.is_folder || show_all || paths::is_supported_extension(e.extension()));
    sort_entries(&mut c, ws.explorer.sort);
    c.iter().map(|e| (e.path.clone(), e.is_folder)).collect()
}

/// Rows a folder's children take when fully shown.
fn rows_under(ws: &Workspace, folder: &str) -> usize {
    visible_entries(ws, folder).iter().map(|(p, is_folder)| 1 + if *is_folder && ws.explorer.expanded.contains(p) { rows_under(ws, p) } else { 0 }).sum()
}

fn folder_children(ui: &mut Ui, ws: &mut Workspace, p: &Palette, folder: &str, depth: usize, active: Option<&str>) {
    for (path, is_folder) in visible_entries(ws, folder) {
        row(ui, ws, p, &path, is_folder, depth, active);
        if !is_folder {
            continue;
        }
        // Children slide open/closed over 100 ms.
        let open = ws.explorer.expanded.contains(&path);
        let id = Id::unique(("tree-open", path.as_str()));
        let curve = if open { anim::TREE_OPEN } else { anim::TREE_CLOSE };
        let f = anim::value(ui.ctx(), id, if open { 1.0 } else { 0.0 }, 0.1, curve);
        if f <= 0.0 {
            continue;
        }
        let full_h = rows_under(ws, &path) as f32 * ROW_STEP;
        if full_h <= 0.0 {
            continue;
        }
        let shown = (full_h * f).round();
        let top = ui.cursor().top();
        let block = egui::Rect::from_min_size(egui::pos2(ui.max_rect().left(), top), vec2(ui.max_rect().width(), full_h));
        let clip = egui::Rect::from_min_size(block.min, vec2(block.width(), shown)).intersect(ui.clip_rect());
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(block).id_salt(("children", path.as_str())));
        child.set_clip_rect(clip);
        child.spacing_mut().item_spacing = vec2(0.0, 0.0);
        folder_children(&mut child, ws, p, &path, depth + 1, active);
        // Indentation guide for this level, spanning its child rows.
        let gx = block.left() + PAD_X + 12.0 + depth as f32 * INDENT;
        let gb = (top + full_h - 2.0).min(top + shown);
        child.painter().rect_filled(egui::Rect::from_min_max(egui::pos2(gx, top), egui::pos2(gx + 1.0, gb)), 0.0, p.guide);
        ui.allocate_exact_size(vec2(block.width(), shown), Sense::hover());
    }
}

fn row(ui: &mut Ui, ws: &mut Workspace, p: &Palette, path: &str, is_folder: bool, depth: usize, active: Option<&str>) {
    let width = ui.available_width();
    let (slot, _) = ui.allocate_exact_size(vec2(width, ROW_STEP), Sense::hover());
    let rect = egui::Rect::from_min_size(egui::pos2(slot.left() + PAD_X, slot.top()), vec2(slot.width() - 2.0 * PAD_X, ROW_H));
    let resp = ui.interact(rect, Id::unique(("nav-row", path)), Sense::click_and_drag());
    let is_active = active == Some(path);

    if ws.explorer.scroll_to.as_deref() == Some(path) {
        ui.scroll_to_rect(rect, Some(egui::Align::Center));
        ws.explorer.scroll_to = None;
    }

    let drop_hover = is_folder && (resp.dnd_hover_payload::<String>().is_some_and(|s| s.as_str() != path) || resp.dnd_hover_payload::<DraggedFiles>().is_some_and(|l| !l.0.iter().any(|s| s == path)));
    let hovered = resp.hovered() || drop_hover;
    if resp.hovered() && !is_folder && !ui.input(|i| i.pointer.any_down()) {
        super::preview::hovering(ui, ws, "file-explorer", path, "", rect);
    }
    let selected = ws.explorer.selected.contains(path);
    if selected {
        // `--nav-item-background-selected`: accent at 15%.
        ui.painter().rect_filled(rect, 8.0, icons::over(p.bg_secondary, p.accent.gamma_multiply(0.15)));
    } else if is_active || hovered {
        ui.painter().rect_filled(rect, 8.0, icons::over(p.bg_secondary, p.hover));
    }
    if drop_hover {
        ui.painter().rect_stroke(rect, 8.0, Stroke::new(1.0, p.accent), egui::StrokeKind::Inside);
    }

    let indent = depth as f32 * INDENT;
    let x = rect.left() + 24.0 + indent;
    if is_folder {
        // `right-triangle` (a chevron) pointing down when open, turned -90deg
        // when collapsed, rotating over 100 ms; 10px at a 4-unit stroke.
        let open = ws.explorer.expanded.contains(path);
        let k = anim::ease(ui.ctx(), Id::unique(("chevron", path)), open, 0.1, anim::EASE_IN_OUT);
        let rot = -(1.0 - k) * std::f32::consts::FRAC_PI_2;
        let c = egui::pos2(rect.left() + 12.0 + indent, rect.top() + 12.4);
        let color = if hovered { p.text_muted } else { p.text_faint };
        icons::paint_full(ui.painter(), egui::Rect::from_center_size(c, vec2(10.0, 10.0)), Icon::RightTriangle, color, 4.0, rot, None);
    }

    let renaming = ws.explorer.renaming.as_ref().is_some_and(|r| r.path == path);
    if renaming {
        let edit_rect = egui::Rect::from_min_max(egui::pos2(x - 4.0, rect.top() + 1.0), egui::pos2(rect.right() - 4.0, rect.bottom() - 1.0));
        let id = Id::unique(("explorer-rename", path));
        let r = ws.explorer.renaming.as_mut().unwrap();
        let te = ui.put(edit_rect, egui::TextEdit::singleline(&mut r.text).id(id).font(theme::body(theme::UI_SMALL))).accessible_name("File name");
        if r.focus {
            te.request_focus();
            r.focus = false;
        }
        if te.lost_focus() {
            let r = ws.explorer.renaming.take().unwrap();
            let cancelled = ui.input(|i| i.key_pressed(Key::Escape));
            let name = r.text.trim().to_string();
            let current = if paths::is_markdown(path) { paths::stem(path) } else { paths::basename(path) };
            if !cancelled && name != current {
                match paths::validate_name(&name) {
                    Ok(()) => {
                        if let Some(w) = paths::link_safety_warning(&name) {
                            ws.notice(w);
                        }
                        let to = if is_folder || !paths::is_markdown(path) {
                            paths::join(paths::dirname(path), &name)
                        } else {
                            europium::refactor::renamed_path(path, &name, false)
                        };
                        ws.actions.push(Action::Rename { from: path.to_string(), to });
                    }
                    Err(m) => ws.notice(m),
                }
            }
        }
        return;
    }

    let name = if is_folder { paths::basename(path) } else { paths::stem(path) };
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::TreeItem, true, selected, name));
    let color = if is_active || hovered || selected { p.text_normal } else { p.text_muted };
    let galley = ui.painter().layout_no_wrap(name.to_string(), theme::body(theme::UI_SMALL), color);
    let badge = if is_folder || paths::is_markdown(path) { 0.0 } else { 40.0 };
    theme::paint_line(&ui.painter().with_clip_rect(egui::Rect::from_min_max(rect.min + vec2(4.0, 0.0), rect.max - vec2(4.0 + badge, 0.0)).intersect(ui.clip_rect())), galley, x, rect.top() + 4.0, 16.9, color);
    // Non-markdown files show their extension as a badge.
    if !is_folder && !paths::is_markdown(path) {
        let ext = paths::extension(path).to_uppercase();
        if !ext.is_empty() {
            let g = ui.painter().layout_no_wrap(ext, theme::body(10.0), p.text_faint);
            let bx = rect.right() - g.size().x - 14.0;
            let br = egui::Rect::from_min_size(egui::pos2(bx, rect.center().y - 8.0), vec2(g.size().x + 8.0, 16.0));
            ui.painter().galley(br.min + vec2(4.0, (16.0 - g.size().y) / 2.0), g, p.text_faint);
        }
    }

    // Interaction
    if resp.drag_started() {
        // Dragging part of a multi-selection drags all of it.
        if selected && ws.explorer.selected.len() > 1 {
            resp.dnd_set_drag_payload(DraggedFiles(top_level(&ws.explorer.selected)));
        } else {
            ws.explorer.clear_selection();
            resp.dnd_set_drag_payload(path.to_string());
        }
    }
    if is_folder
        && let Some(src) = resp.dnd_release_payload::<String>()
        && src.as_str() != path
    {
        ws.actions.push(Action::Move { from: (*src).clone(), to_folder: path.to_string() });
    }
    if is_folder && let Some(list) = resp.dnd_release_payload::<DraggedFiles>() {
        let from: Vec<String> = list.0.iter().filter(|s| s.as_str() != path && !path.starts_with(&format!("{s}/"))).cloned().collect();
        ws.actions.push(Action::MoveMany { from, to_folder: path.to_string() });
        ws.explorer.clear_selection();
    }
    let mods = ui.input(|i| i.modifiers);
    if resp.clicked() && mods.shift {
        // Shift+click: everything between the anchor and here.
        let mut order = vec![];
        visible_order(ws, "", &mut order);
        let anchor = ws.explorer.anchor.clone().or_else(|| active.map(str::to_string));
        let (a, b) = (anchor.and_then(|x| order.iter().position(|o| *o == x)), order.iter().position(|o| o == path));
        match (a, b) {
            (Some(a), Some(b)) => ws.explorer.selected.extend(order[a.min(b)..=a.max(b)].iter().cloned()),
            _ => {
                ws.explorer.selected.insert(path.to_string());
            }
        }
    } else if resp.clicked() && mods.alt {
        // Alt+click: toggle this item.
        if !ws.explorer.selected.remove(path) {
            ws.explorer.selected.insert(path.to_string());
        }
        ws.explorer.anchor = Some(path.to_string());
    } else if resp.clicked() {
        ws.explorer.clear_selection();
        ws.explorer.anchor = Some(path.to_string());
        if is_folder {
            if !ws.explorer.expanded.remove(path) {
                ws.explorer.expanded.insert(path.to_string());
            }
        } else {
            let new_tab = ui.input(|i| i.modifiers.command);
            ws.actions.push(Action::Open { path: path.to_string(), new_tab, jump: None });
        }
    }
    if resp.middle_clicked() && !is_folder {
        ws.actions.push(Action::Open { path: path.to_string(), new_tab: true, jump: None });
    }
    let multi = selected && ws.explorer.selected.len() > 1;
    resp.context_menu(|ui| {
        if multi {
            let items = top_level(&ws.explorer.selected);
            let label = europium::i18n::trf(if items.len() == 1 { "New folder with selection ({{count}} item)" } else { "New folder with selection ({{count}} items)" }, &[("count", &items.len().to_string())]);
            if ui.button(label).clicked() {
                let parent = if is_folder { path.to_string() } else { paths::dirname(path).to_string() };
                ws.actions.push(Action::NewFolderWith { parent, items });
                ws.explorer.clear_selection();
                ui.close();
            }
            ui.separator();
            if ui.button(RichText::new(tr("Delete")).color(p.red)).clicked() {
                ws.actions.push(Action::AskDeleteMany(top_level(&ws.explorer.selected)));
                ws.explorer.clear_selection();
                ui.close();
            }
            return;
        }
        if is_folder {
            if ui.button(tr("New note")).clicked() {
                ws.actions.push(Action::NewNote { parent: Some(path.to_string()), new_tab: false });
                ui.close();
            }
            if ui.button(tr("New folder")).clicked() {
                ws.actions.push(Action::NewFolder { parent: path.to_string() });
                ui.close();
            }
            if ws.core_plugin("canvas") && ui.button(tr("New canvas")).clicked() {
                ws.actions.push(Action::NewCanvasIn(path.to_string()));
                ui.close();
            }
            if ws.core_plugin("bases") && ui.button(tr("New base")).clicked() {
                ws.actions.push(Action::NewBaseIn(path.to_string()));
                ui.close();
            }
            ui.separator();
            if ui.button(tr("Move folder to...")).clicked() {
                ws.actions.push(Action::MoveDialog(path.to_string()));
                ui.close();
            }
            if ws.core_plugin("global-search") && ui.button(tr("Search in folder")).clicked() {
                ws.actions.push(Action::Search(format!("path:\"{path}/\" ")));
                ui.close();
            }
            if ui.button(tr("Bookmark...")).clicked() {
                ws.actions.push(Action::BookmarkDialog(europium::bookmarks::folder_item(path)));
                ui.close();
            }
            ui.separator();
        } else {
            if ui.button(tr("Open in new tab")).clicked() {
                ws.actions.push(Action::Open { path: path.to_string(), new_tab: true, jump: None });
                ui.close();
            }
            if ui.button(tr("Open to the right")).clicked() {
                ws.actions.push(Action::OpenRight(path.to_string()));
                ui.close();
            }
            if ui.button(tr("Open in new window")).clicked() {
                ws.actions.push(Action::OpenPopout(path.to_string()));
                ui.close();
            }
            ui.separator();
            if ws.bookmarks.iter().any(|b| b == path) {
                if ui.button(tr("Remove bookmark")).clicked() {
                    ws.actions.push(Action::ToggleBookmark(path.to_string()));
                    ui.close();
                }
            } else if ui.button(tr("Bookmark...")).clicked() {
                ws.actions.push(Action::BookmarkDialog(europium::bookmarks::file_item(path, None)));
                ui.close();
            }
            ui.separator();
        }
        if ui.button(tr("Rename...")).clicked() {
            ws.explorer.start_rename(path);
            ui.close();
        }
        if !is_folder && paths::is_markdown(path) && ws.core_plugin("note-composer") && ui.button(tr("Merge entire file with...")).clicked() {
            ws.save_all();
            ws.modal = Some(super::modals::Modal::compose_merge(path));
            ui.close();
        }
        if !is_folder {
            if ui.button(tr("Make a copy")).clicked() {
                ws.actions.push(Action::Duplicate(path.to_string()));
                ui.close();
            }
            if ui.button(tr("Move file to...")).clicked() {
                ws.actions.push(Action::MoveDialog(path.to_string()));
                ui.close();
            }
        }
        ui.separator();
        if ui.button(tr("Copy path")).clicked() {
            ws.actions.push(Action::CopyText(path.to_string()));
            ui.close();
        }
        if !is_folder && ui.button(tr("Open in default app")).clicked() {
            ws.actions.push(Action::OpenInDefaultApp(path.to_string()));
            ui.close();
        }
        if ui.button(tr(if cfg!(target_os = "macos") { "Reveal in Finder" } else { "Show in system explorer" })).clicked() {
            ws.actions.push(Action::ShowInFolder(path.to_string()));
            ui.close();
        }
        ui.separator();
        if ui.button(RichText::new(tr("Delete")).color(p.red)).clicked() {
            ws.actions.push(Action::AskDelete(path.to_string()));
            ui.close();
        }
    });
}
