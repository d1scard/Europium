//! Modal dialogs: quick switcher, command palette, templates, settings and
//! confirmations.

use europium::i18n::tr;
use super::icons::{self, Icon};
use super::theme::{self, Palette};
use super::{Action, Mode, Workspace};
use europium::fuzzy::{self, FuzzyMatch};
use europium::{paths, refactor};
use egui::text::{LayoutJob, TextFormat};
use egui::{Align, Align2, Color32, Id, Key, Layout, Modifiers, RichText, Sense, Ui};
use serde_json::Value;

pub enum Modal {
    Switcher { query: String, selected: usize },
    Palette { query: String, selected: usize },
    Templates { query: String, selected: usize },
    ConfirmDelete { path: String, dont_ask: bool },
    UpdateLinks { from: String, to: String, count: usize },
    Rename { path: String, name: String, focus: bool },
    ExportPdf { path: String, opts: super::export::Options },
    /// "Change theme...": installed themes, previewed while browsing.
    Theme { query: String, selected: usize, initial: String },
    /// Workspaces: "Manage workspace layouts".
    Workspaces { name: String, focus: bool },
    /// Workspaces: pick a layout to load (saving the active one first).
    LoadLayout { query: String, selected: usize, save_first: bool },
    /// "Move file to...": pick a destination folder.
    MoveFile { path: String, query: String, selected: usize },
    /// Add (`edit: None`) or edit the bookmark at `edit`.
    Bookmark { item: Value, edit: Option<europium::bookmarks::Loc>, title: String, group: Option<europium::bookmarks::Loc>, focus: bool },
    /// File recovery: browse and restore snapshots.
    History(Box<super::history::Browser>),
    /// "Clear history": confirm deleting every snapshot.
    ConfirmClearHistory,
    /// Note composer: pick the note to merge into or extract to.
    Compose { job: Compose, query: String, selected: usize },
    /// "Merge file": confirm merging `from` into the chosen note.
    ConfirmMerge { from: String, into: super::composer::Target, prepend: bool, dont_ask: bool },
    /// "Read the changelog": what changed, version by version.
    Changelog,
    /// "Rename heading": the heading at `offset` of `path`.
    RenameHeading { path: String, offset: usize, old: String, name: String, focus: bool },
    /// Every open tab, most recently used first.
    TabSwitcher { query: String, selected: usize },
    /// Pick one of `items` (key, label) for `kind`.
    Pick { kind: PickFor, items: Vec<(String, String)>, query: String, selected: usize },
    /// Canvas "Convert to file...": the name for text card `id`.
    CanvasConvert { path: String, id: String, name: String, focus: bool },
    /// Format converter: frontmatter migration, and its result (processed,
    /// modified, failed) once run.
    Migrate { done: Option<(usize, usize, usize)> },
    /// "Show debug info".
    DebugInfo,
    /// Canvas "Export as image" options: the whole canvas (at 2^zoom) or
    /// the view, and whether text is hidden.
    CanvasExport { path: String, full: bool, zoom: f32, privacy: bool },
    /// "Canvas help": its gestures and keys.
    CanvasHelp { wheel_zooms: bool },
}

/// The debug info text: versions and counts, no paths.
pub fn debug_info(ws: &Workspace) -> String {
    let files = ws.vault.files().count();
    let notes = ws.vault.files().filter(|e| paths::is_markdown(&e.path)).count();
    let core = super::settings::CORE.iter().filter(|c| ws.config.core_plugins.bool(c.0)).count();
    let snippets = ws.config.appearance.get("enabledCssSnippets").as_array().map_or(0, Vec::len);
    let theme = ws.config.appearance.str("cssTheme");
    [
        ("Europium version", env!("CARGO_PKG_VERSION").to_string()),
        ("Operating system", format!("{} {}", std::env::consts::OS, std::env::consts::ARCH)),
        ("Language", europium::i18n::language()),
        ("Theme", if theme.is_empty() { "Default".to_string() } else { theme }),
        (
            "Base color scheme",
            match ws.config.appearance.str("theme").as_str() {
                "moonstone" => "light",
                "system" => "adapt to system",
                _ => "dark",
            }
            .to_string(),
        ),
        ("CSS snippets enabled", snippets.to_string()),
        ("Core plugins enabled", format!("{core} of {}", super::settings::CORE.len())),
        ("Files", format!("{files} ({notes} notes)")),
        ("Live Preview", ws.config.app.bool("livePreview").to_string()),
        ("Vim mode", ws.config.app.bool("vimMode").to_string()),
    ]
    .iter()
    .map(|(k, v)| format!("{k}: {v}"))
    .collect::<Vec<_>>()
    .join("\n")
}

/// Run the frontmatter migration over every note: (processed, modified,
/// failed).
fn migrate_all(ws: &mut Workspace) -> (usize, usize, usize) {
    ws.save_all();
    let types = super::properties::types(ws);
    let notes: Vec<String> = ws.vault.files().map(|e| e.path.clone()).filter(|p| paths::is_markdown(p)).collect();
    let (mut modified, mut failed) = (0, 0);
    for p in &notes {
        let Ok(text) = ws.vault.read(p) else {
            failed += 1;
            continue;
        };
        if let Some(t) = europium::props::migrate_frontmatter(&text, &types) {
            match ws.vault.write(p, &t) {
                Ok(()) => {
                    modified += 1;
                    ws.buffers.remove(p);
                }
                Err(_) => failed += 1,
            }
        }
    }
    ws.index.sync(&ws.vault);
    (notes.len(), modified, failed)
}

/// What a `Pick` dialog picks.
#[derive(Clone, Debug)]
pub enum PickFor {
    /// A group of this canvas to jump to.
    CanvasGroup(String),
    /// A view of this base.
    BaseView(String),
    /// A vault to open.
    Vault,
    /// A page from the web viewer history.
    WebPage,
    /// A heading or block of a file card: (canvas, card id).
    CanvasNarrow(String, String),
}

/// The changelog shipped with the app.
pub const CHANGELOG: &str = include_str!("../../CHANGELOG.md");

#[derive(Clone, Debug)]
pub enum Compose {
    Merge { from: String },
    Extract { source: String, range: std::ops::Range<usize> },
}

impl Modal {
    pub fn switcher() -> Self {
        Modal::Switcher { query: String::new(), selected: 0 }
    }
    pub fn palette() -> Self {
        Modal::Palette { query: String::new(), selected: 0 }
    }
    pub fn templates() -> Self {
        Modal::Templates { query: String::new(), selected: 0 }
    }
    pub fn add_bookmark(item: Value) -> Self {
        Modal::Bookmark { item, edit: None, title: String::new(), group: None, focus: true }
    }
    pub fn edit_bookmark(ws: &Workspace, loc: &[usize]) -> Option<Self> {
        let item = ws.bookmark_tree.get(loc)?.clone();
        let title = item["title"].as_str().unwrap_or("").to_string();
        let group = (loc.len() > 1).then(|| loc[..loc.len() - 1].to_vec());
        Some(Modal::Bookmark { item, edit: Some(loc.to_vec()), title, group, focus: true })
    }
    pub fn compose_merge(from: &str) -> Self {
        Modal::Compose { job: Compose::Merge { from: from.to_string() }, query: String::new(), selected: 0 }
    }
    pub fn compose_extract(source: &str, range: std::ops::Range<usize>, name: String) -> Self {
        Modal::Compose { job: Compose::Extract { source: source.to_string(), range }, query: name, selected: 0 }
    }
    pub fn rename(path: &str) -> Self {
        Modal::Rename { path: path.to_string(), name: paths::stem(path).to_string(), focus: true }
    }
}

#[derive(Default, Clone, Copy)]
struct Keys {
    up: bool,
    down: bool,
    enter: bool,
    enter_mod: bool,
    enter_shift: bool,
    escape: bool,
}

fn nav_keys(ctx: &egui::Context) -> Keys {
    ctx.input_mut(|i| Keys {
        up: i.consume_key(Modifiers::NONE, Key::ArrowUp),
        down: i.consume_key(Modifiers::NONE, Key::ArrowDown),
        enter_mod: i.consume_key(Modifiers::COMMAND, Key::Enter),
        enter_shift: i.consume_key(Modifiers::SHIFT, Key::Enter),
        enter: i.consume_key(Modifiers::NONE, Key::Enter),
        escape: i.consume_key(Modifiers::NONE, Key::Escape),
    })
}

fn highlighted(text: &str, m: &FuzzyMatch, p: &Palette, size: f32) -> LayoutJob {
    let mut job = LayoutJob::default();
    let normal = TextFormat { font_id: theme::body(size), color: p.text_normal, ..Default::default() };
    let hit = TextFormat { color: p.text_accent, ..normal.clone() };
    for (i, c) in text.chars().enumerate() {
        let f = if m.indices.contains(&i) { hit.clone() } else { normal.clone() };
        job.append(&c.to_string(), 0.0, f);
    }
    job
}

/// Frame + area used by the switcher-style prompts (top-center like the original).
fn prompt<R>(ctx: &egui::Context, p: &Palette, id: &str, add: impl FnOnce(&mut Ui) -> R) -> (R, bool) {
    let mid = Id::unique(id);
    let top = if ctx.content_rect().height() < 600.0 { 24.0 } else { 90.0 };
    let area = egui::Modal::default_area(mid).anchor(Align2::CENTER_TOP, egui::vec2(0.0, top));
    let resp = egui::Modal::new(mid)
        .area(area)
        .backdrop_color(Color32::from_black_alpha(if p.dark { 100 } else { 40 }))
        .frame(egui::Frame::new().fill(p.bg_primary).stroke(egui::Stroke::new(1.0, p.border_hover)).corner_radius(10).inner_margin(egui::Margin::same(0)))
        .show(ctx, |ui| {
            ui.set_width(640.0_f32.min(ctx.content_rect().width() - 40.0));
            add(ui)
        });
    let close = resp.should_close();
    (resp.inner, close)
}

fn query_field(ui: &mut Ui, q: &mut String, hint: &str, p: &Palette) -> egui::Response {
    let r = egui::Frame::new().inner_margin(egui::Margin::symmetric(14, 12)).show(ui, |ui| {
        ui.add(
            egui::TextEdit::singleline(q)
                .hint_text(tr(hint))
                .frame(egui::Frame::NONE)
                .font(theme::body(16.0))
                .text_color(p.text_normal)
                .desired_width(f32::INFINITY),
        )
        .accessible_name(hint)
    });
    ui.separator();
    r.inner.request_focus();
    r.inner
}

fn instructions(ui: &mut Ui, p: &Palette, items: &[(&str, &str)]) {
    ui.separator();
    egui::Frame::new().inner_margin(egui::Margin::symmetric(14, 8)).show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            for (k, d) in items {
                // Arrow keys are drawn as icons: system fonts often lack them.
                ui.spacing_mut().item_spacing.x = 2.0;
                for part in k.split(' ') {
                    let icons: Vec<Icon> = part
                        .chars()
                        .filter_map(|c| match c {
                            '↑' => Some(Icon::ArrowUp),
                            '↓' => Some(Icon::ArrowDown),
                            '↵' => Some(Icon::CornerDownLeft),
                            _ => None,
                        })
                        .collect();
                    if icons.is_empty() {
                        ui.label(RichText::new(part).color(p.text_muted).size(theme::UI_SMALLER).strong());
                    } else {
                        for i in icons {
                            icons::show(ui, i, 13.0, p.text_muted);
                        }
                    }
                }
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.label(RichText::new(tr(d)).color(p.text_faint).size(theme::UI_SMALLER));
                ui.add_space(10.0);
            }
        });
    });
}

/// A dialog's width: `w`, or less on narrow windows.
fn dialog_width(ui: &Ui, w: f32) -> f32 {
    w.min(ui.ctx().content_rect().width() - 64.0).max(200.0)
}

/// Text fields beside labels in a dialog grid.
fn field_width(ui: &Ui) -> f32 {
    (dialog_width(ui, 460.0) - 140.0).clamp(120.0, 300.0)
}

/// A selectable list; returns the clicked index.
fn result_list<T>(ui: &mut Ui, p: &Palette, items: &[T], selected: usize, row: impl Fn(&mut Ui, &T, bool)) -> Option<usize> {
    let mut clicked = None;
    // Prompts sit 90 px from the top; leave room for the query and
    // instructions on short windows.
    let max_h = (ui.ctx().content_rect().height() - 220.0).clamp(120.0, 420.0);
    egui::ScrollArea::vertical().max_height(max_h).auto_shrink([false, true]).show(ui, |ui| {
        ui.add_space(4.0);
        for (i, it) in items.iter().enumerate() {
            let sel = i == selected;
            let r = egui::Frame::new()
                .fill(if sel { p.hover } else { Color32::TRANSPARENT })
                .corner_radius(6)
                .inner_margin(egui::Margin::symmetric(12, 6))
                .outer_margin(egui::Margin::symmetric(6, 0))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    row(ui, it, sel);
                })
                .response
                .interact(Sense::click());
            if sel {
                r.scroll_to_me(None);
            }
            if r.clicked() {
                clicked = Some(i);
            }
        }
        ui.add_space(4.0);
    });
    clicked
}

#[derive(Clone)]
enum SwitchItem {
    File { path: String, m: FuzzyMatch, alias: Option<String> },
    Unresolved { name: String },
    Create { name: String },
}

fn switcher_items(ws: &Workspace, query: &str) -> Vec<SwitchItem> {
    let q = query.trim();
    if q.is_empty() {
        let mut v: Vec<SwitchItem> = ws
            .recent
            .iter()
            .filter(|p| ws.vault.is_file(p))
            .map(|p| SwitchItem::File { path: p.clone(), m: FuzzyMatch { score: 0.0, indices: vec![] }, alias: None })
            .collect();
        if v.is_empty() {
            let mut files: Vec<_> = ws.vault.markdown_files().filter(|e| !ws.config.is_excluded(&e.path)).collect();
            files.sort_by_key(|e| std::cmp::Reverse(e.mtime));
            v = files
                .into_iter()
                .take(20)
                .map(|e| SwitchItem::File { path: e.path.clone(), m: FuzzyMatch { score: 0.0, indices: vec![] }, alias: None })
                .collect();
        }
        return v;
    }
    // Quick switcher options (`switcher.json`).
    let opts = read_plugin(ws, "switcher.json");
    let opt = |k: &str, d: bool| opts.get(k).and_then(Value::as_bool).unwrap_or(d);
    let show_all = opt("showAllFileTypes", false);
    let show_attachments = opt("showAttachments", true);
    let existing_only = opt("showExistingOnly", false);
    let mut cands: Vec<(String, String, Option<String>)> = vec![];
    for e in ws.vault.files() {
        let ext = e.extension();
        let ok = if ext.eq_ignore_ascii_case("md") {
            true
        } else if paths::is_supported_extension(ext) {
            show_attachments || show_all
        } else {
            show_all
        };
        if ws.config.is_excluded(&e.path) || !ok {
            continue;
        }
        let key = if q.contains('/') { e.path.trim_end_matches(".md").to_string() } else { paths::display_name(&e.path).to_string() };
        cands.push((key, e.path.clone(), None));
        for a in ws.index.aliases(&e.path) {
            cands.push((a.clone(), e.path.clone(), Some(a.clone())));
        }
    }
    let mut out: Vec<SwitchItem> =
        fuzzy::rank(q, cands, |c| c.0.clone()).into_iter().map(|((_, path, alias), m)| SwitchItem::File { path, m, alias }).collect();
    // Unresolved link targets ("not created yet").
    let mut seen = std::collections::BTreeSet::new();
    for set in ws.index.unresolved_links().values().filter(|_| !existing_only) {
        for u in set {
            if seen.insert(u.to_lowercase()) && fuzzy::fuzzy_match(q, u).is_some() {
                out.push(SwitchItem::Unresolved { name: u.clone() });
            }
        }
    }
    out.truncate(100);
    let exact = out.iter().any(|i| match i {
        SwitchItem::File { path, .. } => paths::display_name(path).eq_ignore_ascii_case(q) || path.trim_end_matches(".md").eq_ignore_ascii_case(q),
        _ => false,
    });
    if !exact && paths::validate_name(paths::basename(q)).is_ok() {
        out.push(SwitchItem::Create { name: q.to_string() });
    }
    out
}

pub fn show(ctx: &egui::Context, ws: &mut Workspace, p: &Palette) {
    let Some(modal) = ws.modal.take() else { return };
    match modal {
        Modal::Switcher { mut query, mut selected } => {
            let keys = nav_keys(ctx);
            let items = switcher_items(ws, &query);
            if keys.down && !items.is_empty() {
                selected = (selected + 1) % items.len();
            }
            if keys.up && !items.is_empty() {
                selected = (selected + items.len() - 1) % items.len();
            }
            selected = selected.min(items.len().saturating_sub(1));
            let ((clicked, changed), closed) = prompt(ctx, p, "switcher", |ui| {
                let r = query_field(ui, &mut query, "Find or create a note...", p);
                let clicked = result_list(ui, p, &items, selected, |ui, it, _| match it {
                    SwitchItem::File { path, m, alias } => {
                        let name = alias.clone().unwrap_or_else(|| {
                            if query.contains('/') { path.trim_end_matches(".md").to_string() } else { paths::display_name(path).to_string() }
                        });
                        ui.label(highlighted(&name, m, p, 15.0));
                        let dir = paths::dirname(path);
                        if alias.is_some() || !dir.is_empty() {
                            let sub = if alias.is_some() { path.clone() } else { format!("{dir}/") };
                            ui.label(RichText::new(sub).color(p.text_faint).size(theme::UI_SMALLER));
                        }
                    }
                    SwitchItem::Unresolved { name } => {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(name).color(p.text_muted).size(15.0));
                            ui.label(RichText::new(tr("Not created yet")).color(p.text_faint).size(theme::UI_SMALLER));
                        });
                    }
                    SwitchItem::Create { name } => {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(name).color(p.text_normal).size(15.0));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.label(RichText::new(tr("Enter to create")).color(p.text_faint).size(theme::UI_SMALLER));
                            });
                        });
                    }
                });
                if items.is_empty() {
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.add_space(14.0);
                        ui.label(RichText::new(tr("No matches.")).color(p.text_faint));
                    });
                    ui.add_space(8.0);
                }
                instructions(
                    ui,
                    p,
                    &[("↑↓", "to navigate"), ("↵", "to open"), ("ctrl ↵", "to open in new tab"), ("shift ↵", "to create"), ("esc", "to dismiss")],
                );
                (clicked, r.changed())
            });
            if changed {
                selected = 0;
            }
            let choose = clicked.or(if keys.enter || keys.enter_mod { Some(selected) } else { None });
            if keys.escape || closed {
                false
            } else if keys.enter_shift && !query.trim().is_empty() {
                create_from_query(ws, query.trim(), false);
                false
            } else if let Some(i) = choose {
                let new_tab = keys.enter_mod || ctx.input(|i| i.modifiers.command);
                match items.get(i) {
                    Some(SwitchItem::File { path, .. }) => {
                        ws.actions.push(Action::Open { path: path.clone(), new_tab, jump: None });
                    }
                    Some(SwitchItem::Unresolved { name }) => create_from_query(ws, name, new_tab),
                    Some(SwitchItem::Create { name }) => create_from_query(ws, name, new_tab),
                    None if !query.trim().is_empty() => create_from_query(ws, query.trim(), new_tab),
                    None => {}
                }
                false
            } else {
                ws.modal = Some(Modal::Switcher { query, selected });
                true
            }
        }
        Modal::Palette { mut query, mut selected } => {
            let keys = nav_keys(ctx);
            let has_editor = ws.active_note().is_some();
            let mut cands: Vec<(usize, FuzzyMatch)> = if query.trim().is_empty() {
                // Pinned commands, then recently used, then alphabetical.
                let mut idx: Vec<usize> = (0..ws.commands.len()).filter(|i| (!ws.commands[*i].editor || has_editor) && ws.command_enabled(ws.commands[*i].id)).collect();
                idx.sort_by(|a, b| ws.commands[*a].name.cmp(ws.commands[*b].name));
                let pinned: Vec<String> = read_plugin(ws, "command-palette.json")
                    .get("pinned")
                    .and_then(|v| v.as_array().cloned())
                    .map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect())
                    .unwrap_or_default();
                let mut out: Vec<usize> = pinned.iter().filter_map(|id| idx.iter().copied().find(|i| ws.commands[*i].id == id)).collect();
                for id in &ws.recent_commands {
                    if let Some(i) = idx.iter().copied().find(|i| ws.commands[*i].id == *id)
                        && !out.contains(&i)
                    {
                        out.push(i);
                    }
                }
                out.extend(idx.into_iter().filter(|i| !out.contains(i)).collect::<Vec<_>>());
                out.into_iter().map(|i| (i, FuzzyMatch { score: 0.0, indices: vec![] })).collect()
            } else {
                let idx: Vec<usize> = (0..ws.commands.len()).filter(|i| (!ws.commands[*i].editor || has_editor) && ws.command_enabled(ws.commands[*i].id)).collect();
                fuzzy::rank(&query, idx, |i| ws.commands[*i].name.to_string())
            };
            cands.truncate(200);
            if keys.down && !cands.is_empty() {
                selected = (selected + 1) % cands.len();
            }
            if keys.up && !cands.is_empty() {
                selected = (selected + cands.len() - 1) % cands.len();
            }
            selected = selected.min(cands.len().saturating_sub(1));
            let ((clicked, changed), closed) = prompt(ctx, p, "palette", |ui| {
                let r = query_field(ui, &mut query, "Select a command...", p);
                let clicked = result_list(ui, p, &cands, selected, |ui, (i, m), _| {
                    let c = &ws.commands[*i];
                    ui.horizontal(|ui| {
                        ui.label(highlighted(c.name, m, p, 15.0));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            for k in c.keys.iter().take(1) {
                                egui::Frame::new().fill(p.bg_secondary_alt).corner_radius(4).inner_margin(egui::Margin::symmetric(6, 1)).show(ui, |ui| {
                                    ui.label(RichText::new(super::commands::shortcut_text(k)).color(p.text_muted).size(theme::UI_SMALLER));
                                });
                            }
                        });
                    });
                });
                instructions(ui, p, &[("↑↓", "to navigate"), ("↵", "to use"), ("esc", "to dismiss")]);
                (clicked, r.changed())
            });
            if changed {
                selected = 0;
            }
            let choose = clicked.or(if keys.enter { Some(selected) } else { None });
            if keys.escape || closed {
                false
            } else if let Some(i) = choose {
                if let Some((ci, _)) = cands.get(i) {
                    ws.actions.push(Action::Command(ws.commands[*ci].id));
                }
                false
            } else {
                ws.modal = Some(Modal::Palette { query, selected });
                true
            }
        }
        Modal::Templates { mut query, mut selected } => {
            let keys = nav_keys(ctx);
            let folder = ws.template_folder().unwrap_or_default();
            let prefix = format!("{folder}/");
            let files: Vec<String> = ws.vault.markdown_files().filter(|e| e.path.starts_with(&prefix)).map(|e| e.path.clone()).collect();
            let ranked = fuzzy::rank(&query, files, |p| paths::stem(p).to_string());
            if keys.down && !ranked.is_empty() {
                selected = (selected + 1) % ranked.len();
            }
            if keys.up && !ranked.is_empty() {
                selected = (selected + ranked.len() - 1) % ranked.len();
            }
            selected = selected.min(ranked.len().saturating_sub(1));
            let ((clicked, changed), closed) = prompt(ctx, p, "templates", |ui| {
                let r = query_field(ui, &mut query, "Find a template...", p);
                let c = result_list(ui, p, &ranked, selected, |ui, (path, m), _| {
                    ui.label(highlighted(paths::stem(path), m, p, 15.0));
                });
                if ranked.is_empty() {
                    ui.add_space(8.0);
                    ui.label(RichText::new(tr("   No templates found.")).color(p.text_faint));
                    ui.add_space(8.0);
                }
                (c, r.changed())
            });
            if changed {
                selected = 0;
            }
            let choose = clicked.or(if keys.enter { Some(selected) } else { None });
            if keys.escape || closed {
                false
            } else if let Some(i) = choose {
                if let (Some((tp, _)), Some(note)) = (ranked.get(i), ws.active_note()) {
                    let raw = ws.vault.read(tp).unwrap_or_default();
                    let formats = |key: &str, default: &str| ws.plugin_settings_str("templates.json", key).unwrap_or_else(|| default.to_string());
                    let (date, time) = (formats("dateFormat", "YYYY-MM-DD"), formats("timeFormat", "HH:mm"));
                    let filled = super::apply_template_formats(&raw, paths::stem(&note), &jiff::ZonedDateTime::now(), &date, &time);
                    ws.pending_template = Some(filled);
                    ws.editor.pending_command = Some("__insert_template");
                    ws.actions.push(Action::SetMode(Mode::Edit));
                }
                false
            } else {
                ws.modal = Some(Modal::Templates { query, selected });
                true
            }
        }
        Modal::Theme { mut query, mut selected, initial } => {
            let keys = nav_keys(ctx);
            let mut items: Vec<(String, String)> = vec![(String::new(), "Default".into())];
            items.extend(europium::themecss::installed(&ws.vault.config_dir()).into_iter().map(|(n, _, legacy)| (n.clone(), if legacy { format!("{n} (Legacy)") } else { n })));
            let ranked = fuzzy::rank(&query, items, |(_, d)| d.clone());
            let before = selected;
            if keys.down && !ranked.is_empty() {
                selected = (selected + 1) % ranked.len();
            }
            if keys.up && !ranked.is_empty() {
                selected = (selected + ranked.len() - 1) % ranked.len();
            }
            selected = selected.min(ranked.len().saturating_sub(1));
            // Moving through the list with the keyboard previews the theme.
            if selected != before
                && let Some(((name, _), _)) = ranked.get(selected)
            {
                ws.theme_preview = Some(name.clone());
            }
            let ((clicked, changed), closed) = prompt(ctx, p, "theme", |ui| {
                let r = query_field(ui, &mut query, "Type to search...", p);
                let c = result_list(ui, p, &ranked, selected, |ui, ((name, display), m), _| {
                    ui.horizontal(|ui| {
                        ui.label(highlighted(display, m, p, 15.0));
                        if *name == initial {
                            active_flair(ui, p);
                        }
                    });
                });
                (c, r.changed())
            });
            if changed {
                selected = 0;
            }
            let choose = clicked.or(if keys.enter { Some(selected) } else { None });
            if keys.escape || closed {
                ws.theme_preview = None;
                false
            } else if let Some(i) = choose {
                if let Some(((name, _), _)) = ranked.get(i) {
                    let _ = ws.config.appearance.set("cssTheme", Value::String(name.clone()));
                }
                ws.theme_preview = None;
                false
            } else {
                ws.modal = Some(Modal::Theme { query, selected, initial });
                true
            }
        }
        Modal::Workspaces { mut name, mut focus } => {
            let (list, active) = ws.workspaces();
            let now = jiff::Timestamp::now().as_millisecond();
            let mut close = false;
            let mut save = false;
            let mut load: Option<String> = None;
            let mut delete: Option<String> = None;
            let r = egui::Modal::new(Id::unique("workspaces")).show(ctx, |ui| {
                ui.set_width(dialog_width(ui, 520.0));
                ui.label(RichText::new(tr("Manage workspace layouts")).size(18.0).strong());
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    let te = ui.add(egui::TextEdit::singleline(&mut name).hint_text(tr("Save current workspace layout as...")).desired_width(ui.available_width() - 64.0));
                    if focus {
                        te.request_focus();
                        focus = false;
                    }
                    if te.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                        save = true;
                    }
                    if ui.button(tr("Save")).clicked() {
                        save = true;
                    }
                });
                ui.add_space(8.0);
                egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
                    for (n, mtime) in &list {
                        ui.separator();
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new(n).color(p.text_normal));
                                    if *n == active {
                                        active_flair(ui, p);
                                    }
                                });
                                if let Some(t) = mtime {
                                    ui.label(RichText::new(format!("Modified {}", super::from_now(*t, now))).size(12.0).color(p.text_muted));
                                }
                            });
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let (r, x) = ui.allocate_exact_size(egui::vec2(28.0, 24.0), Sense::click());
                                icons::paint_button(ui, &x, r, Icon::X, p, icons::Btn::new(p).on(p.bg_primary));
                                let x = x.on_hover_text(tr("Delete layout"));
                                x.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Delete layout"));
                                if x.clicked() {
                                    delete = Some(n.clone());
                                }
                                if ui.button(tr("Load")).clicked() {
                                    load = Some(n.clone());
                                }
                            });
                        });
                    }
                });
            });
            if r.should_close() {
                close = true;
            }
            if save {
                let n = name.trim().to_string();
                if n.is_empty() {
                    ws.notice("Name the new layout first.");
                } else {
                    ws.save_workspace(&n);
                    ws.notice(format!("Successfully saved layout \u{201c}{n}\u{201d}"));
                    name.clear();
                }
            }
            if let Some(n) = delete {
                ws.delete_workspace(&n);
            }
            if let Some(n) = load {
                ws.load_workspace(&n);
                close = true;
            }
            if close {
                false
            } else {
                ws.modal = Some(Modal::Workspaces { name, focus });
                true
            }
        }
        Modal::LoadLayout { mut query, mut selected, save_first } => {
            let keys = nav_keys(ctx);
            let (list, active) = ws.workspaces();
            let names: Vec<String> = list.into_iter().map(|(n, _)| n).collect();
            let ranked = fuzzy::rank(&query, names, |n| n.clone());
            if keys.down && !ranked.is_empty() {
                selected = (selected + 1) % ranked.len();
            }
            if keys.up && !ranked.is_empty() {
                selected = (selected + ranked.len() - 1) % ranked.len();
            }
            selected = selected.min(ranked.len().saturating_sub(1));
            let ((clicked, changed), closed) = prompt(ctx, p, "load-layout", |ui| {
                let r = query_field(ui, &mut query, "Type layout name...", p);
                let c = result_list(ui, p, &ranked, selected, |ui, (n, m), _| {
                    ui.horizontal(|ui| {
                        ui.label(highlighted(n, m, p, 15.0));
                        if *n == active {
                            active_flair(ui, p);
                        }
                    });
                });
                if ranked.is_empty() {
                    ui.add_space(8.0);
                    ui.label(RichText::new(tr("   No saved layout found.")).color(p.text_faint));
                    ui.add_space(8.0);
                }
                (c, r.changed())
            });
            if changed {
                selected = 0;
            }
            let choose = clicked.or(if keys.enter { Some(selected) } else { None });
            if keys.escape || closed {
                false
            } else if let Some(i) = choose {
                if let Some((n, _)) = ranked.get(i) {
                    if save_first && !active.is_empty() && ws.workspaces().0.iter().any(|(x, _)| *x == active) {
                        ws.save_workspace(&active);
                    }
                    let n = n.clone();
                    ws.load_workspace(&n);
                }
                false
            } else {
                ws.modal = Some(Modal::LoadLayout { query, selected, save_first });
                true
            }
        }
        Modal::Compose { job, mut query, mut selected } => {
            let keys = nav_keys(ctx);
            let own = match &job {
                Compose::Merge { from } => from.clone(),
                Compose::Extract { source, .. } => source.clone(),
            };
            let merge = matches!(job, Compose::Merge { .. });
            let items: Vec<SwitchItem> = switcher_items(ws, &query)
                .into_iter()
                .filter(|i| match i {
                    SwitchItem::File { path, .. } => paths::is_markdown(path) && *path != own,
                    SwitchItem::Create { .. } => !merge,
                    SwitchItem::Unresolved { .. } => true,
                })
                .collect();
            if keys.down && !items.is_empty() {
                selected = (selected + 1) % items.len();
            }
            if keys.up && !items.is_empty() {
                selected = (selected + items.len() - 1) % items.len();
            }
            selected = selected.min(items.len().saturating_sub(1));
            let ((clicked, changed), closed) = prompt(ctx, p, "note-composer", |ui| {
                let r = query_field(ui, &mut query, "Select file to merge into...", p);
                let clicked = result_list(ui, p, &items, selected, |ui, it, _| match it {
                    SwitchItem::File { path, m, alias } => {
                        let name = alias.clone().unwrap_or_else(|| paths::display_name(path).to_string());
                        ui.label(highlighted(&name, m, p, 15.0));
                        let dir = paths::dirname(path);
                        if !dir.is_empty() {
                            ui.label(RichText::new(format!("{dir}/")).color(p.text_faint).size(theme::UI_SMALLER));
                        }
                    }
                    SwitchItem::Unresolved { name } => {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(name).color(p.text_muted).size(15.0));
                            ui.label(RichText::new(tr("Not created yet")).color(p.text_faint).size(theme::UI_SMALLER));
                        });
                    }
                    SwitchItem::Create { name } => {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(name).color(p.text_normal).size(15.0));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.label(RichText::new(tr("Enter to create")).color(p.text_faint).size(theme::UI_SMALLER));
                            });
                        });
                    }
                });
                if items.is_empty() {
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.add_space(14.0);
                        ui.label(RichText::new(tr("No files found.")).color(p.text_faint));
                    });
                    ui.add_space(8.0);
                }
                let shift = if merge { "to merge at top" } else { "to move to top" };
                instructions(ui, p, &[("ctrl ↵", "to create new"), ("shift ↵", shift)]);
                (clicked, r.changed())
            });
            if changed {
                selected = 0;
            }
            let shift = keys.enter_shift || ctx.input(|i| i.modifiers.shift);
            let choose = clicked.or(if keys.enter || keys.enter_shift { Some(selected) } else { None });
            let target = if keys.enter_mod && !query.trim().is_empty() {
                Some(super::composer::Target::New(query.trim().to_string()))
            } else {
                choose.and_then(|i| match items.get(i) {
                    Some(SwitchItem::File { path, .. }) => Some(super::composer::Target::File(path.clone())),
                    Some(SwitchItem::Unresolved { name } | SwitchItem::Create { name }) => Some(super::composer::Target::New(name.clone())),
                    None if !query.trim().is_empty() => Some(super::composer::Target::New(query.trim().to_string())),
                    None => None,
                })
            };
            if keys.escape || closed {
                false
            } else if let Some(t) = target {
                match job {
                    Compose::Merge { from } if ws.ask_before_merging() => {
                        ws.modal = Some(Modal::ConfirmMerge { from, into: t, prepend: shift, dont_ask: false });
                        return;
                    }
                    Compose::Merge { from } => ws.actions.push(Action::Merge { from, into: t, prepend: shift }),
                    Compose::Extract { source, range } => ws.actions.push(Action::Extract { source, range, into: t, prepend: shift }),
                }
                false
            } else {
                ws.modal = Some(Modal::Compose { job, query, selected });
                true
            }
        }
        Modal::History(mut b) => {
            if super::history::show(ctx, ws, p, &mut b) {
                ws.modal = Some(Modal::History(b));
            }
            true
        }
        Modal::TabSwitcher { mut query, mut selected } => {
            let keys = nav_keys(ctx);
            // (group, index, title, path), filtered by the query.
            let all: Vec<(usize, usize, String, Option<String>)> = ws.tabs_by_recency().into_iter().map(|(g, i, t)| (g, i, t.view().title(), t.view().path().map(str::to_string))).collect();
            let items: Vec<(usize, usize, String, Option<String>)> = if query.trim().is_empty() {
                all
            } else {
                fuzzy::rank(&query, all, |t| t.2.clone()).into_iter().map(|(t, _)| t).collect()
            };
            if keys.down && !items.is_empty() {
                selected = (selected + 1) % items.len();
            }
            if keys.up && !items.is_empty() {
                selected = (selected + items.len() - 1) % items.len();
            }
            selected = selected.min(items.len().saturating_sub(1));
            let ((clicked, changed), closed) = prompt(ctx, p, "tab-switcher", |ui| {
                let r = query_field(ui, &mut query, "Find an open tab...", p);
                let clicked = result_list(ui, p, &items, selected, |ui, (_, _, title, path), _| {
                    ui.label(RichText::new(title).color(p.text_normal).size(15.0));
                    if let Some(pth) = path {
                        let dir = paths::dirname(pth);
                        if !dir.is_empty() {
                            ui.label(RichText::new(format!("{dir}/")).color(p.text_faint).size(theme::UI_SMALLER));
                        }
                    }
                });
                if items.is_empty() {
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.add_space(14.0);
                        ui.label(RichText::new(tr("No matches.")).color(p.text_faint));
                    });
                    ui.add_space(8.0);
                }
                instructions(ui, p, &[("↑↓", "to navigate"), ("↵", "to open"), ("esc", "to dismiss")]);
                (clicked, r.changed())
            });
            if changed {
                selected = 0;
            }
            let choose = clicked.or(if keys.enter || keys.enter_mod { Some(selected) } else { None });
            if keys.escape || closed {
                false
            } else if let Some(i) = choose {
                if let Some((g, idx, _, _)) = items.get(i) {
                    ws.activate_tab(*g, *idx);
                }
                false
            } else {
                ws.modal = Some(Modal::TabSwitcher { query, selected });
                true
            }
        }
        Modal::Pick { kind, items, mut query, mut selected } => {
            let keys = nav_keys(ctx);
            let shown: Vec<(String, String)> =
                if query.trim().is_empty() { items.clone() } else { fuzzy::rank(&query, items.clone(), |t| t.1.clone()).into_iter().map(|(t, _)| t).collect() };
            if keys.down && !shown.is_empty() {
                selected = (selected + 1) % shown.len();
            }
            if keys.up && !shown.is_empty() {
                selected = (selected + shown.len() - 1) % shown.len();
            }
            selected = selected.min(shown.len().saturating_sub(1));
            let hint = match kind {
                PickFor::CanvasGroup(_) => "Jump to group...",
                PickFor::BaseView(_) => "Switch view...",
                PickFor::Vault => "Open vault...",
                PickFor::WebPage => "Search history...",
                PickFor::CanvasNarrow(..) => "Find a note, a heading or a block",
            };
            let ((clicked, changed), closed) = prompt(ctx, p, "pick", |ui| {
                let r = query_field(ui, &mut query, hint, p);
                let web = matches!(kind, PickFor::WebPage);
                let clicked = result_list(ui, p, &shown, selected, |ui, (key, label), _| {
                    ui.label(RichText::new(label).color(p.text_normal).size(15.0));
                    if web && key != label {
                        ui.label(RichText::new(key).color(p.text_muted).size(theme::UI_SMALLER));
                    }
                });
                instructions(ui, p, &[("↑↓", "to navigate"), ("↵", "to choose"), ("esc", "to dismiss")]);
                (clicked, r.changed())
            });
            if changed {
                selected = 0;
            }
            let choose = clicked.or(if keys.enter || keys.enter_mod { Some(selected) } else { None });
            if keys.escape || closed {
                false
            } else if let Some(i) = choose {
                if let Some((key, _)) = shown.get(i) {
                    match &kind {
                        PickFor::CanvasGroup(path) => ws.canvas_req = Some((path.clone(), super::canvas::Request::Focus(key.clone()))),
                        PickFor::BaseView(path) => {
                            ws.base_views.insert(path.clone(), key.parse().unwrap_or(0));
                        }
                        PickFor::Vault => ws.actions.push(Action::SwitchVault(key.into())),
                        PickFor::WebPage => ws.actions.push(Action::OpenWeb { url: key.clone(), new_tab: false }),
                        PickFor::CanvasNarrow(path, id) => ws.canvas_req = Some((path.clone(), super::canvas::Request::Subpath { id: id.clone(), subpath: key.clone() })),
                    }
                }
                false
            } else {
                ws.modal = Some(Modal::Pick { kind, items, query, selected });
                true
            }
        }
        Modal::CanvasConvert { path, id, mut name, mut focus } => {
            let mut done: Option<bool> = None;
            let r = egui::Modal::new(Id::unique("canvas-convert")).show(ctx, |ui| {
                ui.set_width(dialog_width(ui, 420.0));
                ui.label(RichText::new(tr("Convert to file...")).size(18.0).strong());
                ui.add_space(8.0);
                let te = ui.add(egui::TextEdit::singleline(&mut name).desired_width(f32::INFINITY)).accessible_name("File name");
                if focus {
                    te.request_focus();
                    focus = false;
                }
                if te.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                    done = Some(true);
                }
                ui.add_space(8.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.button(tr("Cancel")).clicked() {
                        done = Some(false);
                    }
                    if ui.button(tr("Save")).clicked() {
                        done = Some(true);
                    }
                });
            });
            if r.should_close() && done.is_none() {
                done = Some(false);
            }
            match done {
                Some(true) => {
                    ws.canvas_req = Some((path, super::canvas::Request::Convert { id, name: name.trim().to_string() }));
                    false
                }
                Some(false) => false,
                None => {
                    ws.modal = Some(Modal::CanvasConvert { path, id, name, focus });
                    true
                }
            }
        }
        Modal::CanvasExport { path, mut full, mut zoom, mut privacy } => {
            let mut done: Option<bool> = None;
            let bounds = ws.buffer(&path).and_then(|b| europium::canvas::Canvas::parse(&b.text).bounds());
            let ppp = ctx.pixels_per_point();
            let r = egui::Modal::new(Id::unique("canvas-export")).show(ctx, |ui| {
                ui.set_width(dialog_width(ui, 460.0));
                ui.label(RichText::new(tr("Export as image")).size(18.0).strong());
                ui.add_space(10.0);
                let row = |ui: &mut Ui, name: &str, desc: &str, ctl: &mut dyn FnMut(&mut Ui)| {
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.set_width(ui.available_width() - 170.0);
                            ui.label(RichText::new(tr(name)).color(p.text_normal));
                            ui.label(RichText::new(desc).color(p.text_muted).size(theme::UI_SMALLER));
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| ctl(ui));
                    });
                    ui.add_space(8.0);
                };
                row(ui, "Viewport", &tr("All of the canvas, or only what you can see now."), &mut |ui| {
                    egui::ComboBox::from_id_salt("canvas-export-frame")
                        .selected_text(tr(if full { "Full canvas" } else { "Viewport only" }))
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut full, true, tr("Full canvas"));
                            ui.selectable_value(&mut full, false, tr("Viewport only"));
                        });
                });
                if full {
                    let dims = bounds.map(|(x0, y0, x1, y1)| {
                        let k = 2f32.powf(zoom) * ppp;
                        format!("{}px x {}px", (((x1 - x0) as f32 + 80.0) * k).ceil() as i64, (((y1 - y0) as f32 + 80.0) * k).ceil() as i64)
                    });
                    let desc = format!("{}\n{}", tr("More zoom makes a larger, sharper picture."), europium::i18n::trf("Estimated image dimensions: {{dimensions}}", &[("dimensions", &dims.unwrap_or_default())]));
                    row(ui, "Zoom", &desc, &mut |ui| {
                        ui.add(egui::Slider::new(&mut zoom, -1.0..=2.0).step_by(0.25).custom_formatter(|v, _| format!("{:.2}", 2f64.powf(v))));
                    });
                }
                row(ui, "Privacy mode", &tr("Make the words on the canvas unreadable."), &mut |ui| {
                    super::settings::switch(ui, &mut privacy, p, "Privacy mode");
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.add(egui::Button::new(RichText::new(tr("Save")).color(Color32::WHITE)).fill(p.accent)).clicked() {
                        done = Some(true);
                    }
                    if ui.button(tr("Cancel")).clicked() {
                        done = Some(false);
                    }
                });
            });
            if r.should_close() && done.is_none() {
                done = Some(false);
            }
            match done {
                Some(true) => {
                    ws.canvas_req = Some((path, super::canvas::Request::Export { full, zoom, privacy }));
                    false
                }
                Some(false) => false,
                None => {
                    ws.modal = Some(Modal::CanvasExport { path, full, zoom, privacy });
                    true
                }
            }
        }
        Modal::CanvasHelp { wheel_zooms } => {
            let mut close = false;
            type Keys<'a> = Vec<&'a [&'a str]>;
            let (scroll, pan_h, zoom): (Keys, Keys, Keys) = if wheel_zooms {
                (vec![&["Ctrl", "Scroll"], &["Space", "Scroll"]], vec![&["Ctrl", "Shift", "Scroll"], &["Shift", "Space", "Scroll"]], vec![&["Scroll"]])
            } else {
                (vec![&["Scroll"]], vec![&["Shift", "Scroll"]], vec![&["Ctrl", "Scroll"], &["Space", "Scroll"]])
            };
            let clone_k: &[&str] = if cfg!(target_os = "macos") { &["Alt", "Drag"] } else { &["Ctrl", "Drag"] };
            let snap_k: &[&str] = if cfg!(target_os = "macos") { &["Ctrl"] } else { &["Alt"] };
            let mut pan: Vec<&[&str]> = vec![&["Space", "Drag"]];
            pan.extend(scroll);
            let rows: Vec<(&str, Vec<&[&str]>)> = vec![
                ("Pan", pan),
                ("Pan horizontally", pan_h),
                ("Zoom", zoom),
                ("Zoom to fit", vec![&["Shift", "1"]]),
                ("Zoom to selection", vec![&["Shift", "2"]]),
                ("Select all", vec![&["Ctrl", "A"]]),
                ("Add to / remove from selection", vec![&["Shift", "Click"], &["Shift", "Drag to select"]]),
                ("Create a card with specific size", vec![&["Ctrl", "Drag to select"]]),
                ("Clone card", vec![clone_k]),
                ("Constrain card movement to axis", vec![&["Shift", "Drag"]]),
                ("Disable snapping while dragging", vec![snap_k]),
                ("Remove card", vec![&["Backspace"], &["Delete"]]),
                ("Undo", vec![&["Ctrl", "Z"]]),
                ("Redo", vec![&["Ctrl", "Y"], &["Ctrl", "Shift", "Z"]]),
            ];
            let r = egui::Modal::new(Id::unique("canvas-help")).show(ctx, |ui| {
                ui.set_width(dialog_width(ui, 520.0));
                ui.horizontal(|ui| {
                    ui.label(RichText::new(tr("Canvas help")).size(18.0).strong());
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if super::icons::button_ex(ui, super::icons::Icon::Named("x"), "Close", p, super::icons::Btn::new(p).on(p.bg_primary)).clicked() {
                            close = true;
                        }
                    });
                });
                ui.add_space(8.0);
                for (label, keys) in rows {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(tr(label)).color(p.text_normal));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            for (k, combo) in keys.iter().enumerate().rev() {
                                if k + 1 < keys.len() {
                                    ui.add_space(6.0);
                                }
                                egui::Frame::new().fill(p.bg_secondary).corner_radius(4).inner_margin(egui::Margin::symmetric(6, 2)).show(ui, |ui| {
                                    ui.label(RichText::new(combo.iter().map(|k| tr(k)).collect::<Vec<_>>().join(" + ")).color(p.text_muted).size(theme::UI_SMALLER));
                                });
                            }
                        });
                    });
                    ui.add_space(4.0);
                }
            });
            if !close && !ctx.input(|i| i.key_pressed(Key::Escape)) && !r.should_close() {
                ws.modal = Some(Modal::CanvasHelp { wheel_zooms });
            }
            true
        }
        Modal::Migrate { mut done } => {
            let mut close = false;
            let r = egui::Modal::new(Id::unique("migrate")).show(ctx, |ui| {
                ui.set_width(dialog_width(ui, 480.0));
                ui.label(RichText::new(tr("Format converter")).size(18.0).strong());
                ui.add_space(8.0);
                ui.label(RichText::new(tr("Frontmatter migration")).strong().color(p.text_normal));
                ui.label(RichText::new(tr("Write the tags, aliases and cssclasses of every note as lists.")).color(p.text_muted));
                ui.add_space(8.0);
                match done {
                    None => {
                        ui.label(RichText::new(tr("This changes every note in the vault, not only the open one.")).color(p.text_normal));
                        ui.label(RichText::new(tr("It can’t be undone, so make a copy of the vault first.")).color(p.red));
                        ui.add_space(8.0);
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.add(egui::Button::new(RichText::new(tr("Start conversion")).color(Color32::WHITE)).fill(p.accent)).clicked() {
                                done = Some(migrate_all(ws));
                            }
                            if ui.button(tr("Go back")).clicked() {
                                close = true;
                            }
                        });
                    }
                    Some((processed, modified, failed)) => {
                        ui.label(RichText::new(tr("Finished!")).strong().color(p.text_normal));
                        ui.label(format!("{}: {processed}", tr("Processed files")));
                        ui.label(format!("{}: {modified}", tr("Modified files")));
                        if failed > 0 {
                            ui.label(RichText::new(format!("{}: {failed}", tr("Failed"))).color(p.red));
                        }
                        ui.add_space(8.0);
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.button(tr("Done")).clicked() {
                                close = true;
                            }
                        });
                    }
                }
            });
            if !close && !ctx.input(|i| i.key_pressed(Key::Escape)) && !r.should_close() {
                ws.modal = Some(Modal::Migrate { done });
            }
            true
        }
        Modal::DebugInfo => {
            let mut close = false;
            let info = debug_info(ws);
            let r = egui::Modal::new(Id::unique("debug-info")).show(ctx, |ui| {
                ui.set_width(dialog_width(ui, 480.0));
                ui.label(RichText::new(tr("Debug info")).size(18.0).strong());
                ui.add_space(8.0);
                egui::Frame::new().fill(p.code_bg).corner_radius(4).inner_margin(12).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new(&info).monospace().color(p.text_normal));
                });
                ui.add_space(8.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.button(tr("Close")).clicked() {
                        close = true;
                    }
                    if ui.button(tr("Copy debug info")).clicked() {
                        ctx.copy_text(info.clone());
                        ws.notice(tr("Copied to clipboard."));
                    }
                });
            });
            if !close && !ctx.input(|i| i.key_pressed(Key::Escape)) && !r.should_close() {
                ws.modal = Some(Modal::DebugInfo);
            }
            true
        }
        Modal::Changelog => {
            let mut close = false;
            let r = egui::Modal::new(Id::unique("changelog")).show(ctx, |ui| {
                ui.set_width(dialog_width(ui, 620.0));
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("{} {}", tr("What's new in Europium"), env!("CARGO_PKG_VERSION"))).size(18.0).strong().color(p.text_normal));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let x = icons::button_ex(ui, Icon::Named("x"), "Close", p, icons::Btn::new(p).on(p.bg_primary));
                        if x.clicked() {
                            close = true;
                        }
                    });
                });
                ui.add_space(6.0);
                let body = CHANGELOG.split_once('\n').map_or(CHANGELOG, |x| x.1);
                let max_h = (ui.ctx().content_rect().height() * 0.65).max(200.0);
                // A fixed height, so the dialog does not move as its text lays out.
                egui::ScrollArea::vertical().max_height(max_h).min_scrolled_height(max_h).auto_shrink([false, false]).show(ui, |ui| {
                    super::reader::render_fragment(ui, ws, p, "", body, 15.0);
                });
                ui.add_space(8.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.button(tr("Close")).clicked() {
                        close = true;
                    }
                    if ui.button(tr("View all changes")).on_hover_text("github.com/d1scard/Europium").clicked() {
                        ws.actions.push(Action::OpenExternal("https://github.com/d1scard/Europium/commits".into()));
                    }
                });
            });
            if !close && !ctx.input(|i| i.key_pressed(Key::Escape)) && !r.should_close() {
                ws.modal = Some(Modal::Changelog);
            }
            true
        }
        Modal::ConfirmClearHistory => {
            let mut result: Option<bool> = None;
            let r = egui::Modal::new(Id::unique("confirm-clear-history")).show(ctx, |ui| {
                ui.set_width(dialog_width(ui, 440.0));
                ui.label(RichText::new(tr("Clear history")).size(18.0).strong());
                ui.add_space(8.0);
                ui.label(tr("Delete every earlier version? The notes themselves stay as they are."));
                ui.add_space(8.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.button(tr("Cancel")).clicked() {
                        result = Some(false);
                    }
                    if ui.add(egui::Button::new(RichText::new(tr("Clear")).color(Color32::WHITE)).fill(p.red)).clicked() {
                        result = Some(true);
                    }
                });
            });
            if ctx.input(|i| i.key_pressed(Key::Escape)) || r.should_close() {
                result = result.or(Some(false));
            }
            match result {
                Some(true) => ws.clear_history(),
                Some(false) => {}
                None => ws.modal = Some(Modal::ConfirmClearHistory),
            }
            true
        }
        Modal::ConfirmMerge { from, into, prepend, mut dont_ask } => {
            let mut result: Option<bool> = None;
            let dest = match &into {
                super::composer::Target::File(p) => paths::stem(p).to_string(),
                super::composer::Target::New(n) => paths::basename(n).trim_end_matches(".md").to_string(),
            };
            let r = egui::Modal::new(Id::unique("confirm-merge")).show(ctx, |ui| {
                ui.set_width(dialog_width(ui, 440.0));
                ui.label(RichText::new(tr("Merge file")).size(18.0).strong());
                ui.add_space(8.0);
                let file = paths::stem(&from);
                ui.label(europium::i18n::trf(
                    "Add “{{file}}” to the end of “{{destination}}”? “{{file}}” itself is then deleted.",
                    &[("file", file), ("destination", &dest)],
                ));
                ui.add_space(8.0);
                ui.checkbox(&mut dont_ask, tr("Don't ask again"));
                ui.add_space(8.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.button(tr("Cancel")).clicked() {
                        result = Some(false);
                    }
                    if ui.add(egui::Button::new(RichText::new(tr("Merge")).color(Color32::WHITE)).fill(p.red)).clicked() {
                        result = Some(true);
                    }
                });
            });
            if ctx.input(|i| i.key_pressed(Key::Escape)) || r.should_close() {
                result = result.or(Some(false));
            }
            match result {
                Some(true) => {
                    if dont_ask {
                        ws.set_plugin_setting("note-composer.json", "askBeforeMerging", Value::Bool(false));
                    }
                    ws.actions.push(Action::Merge { from, into, prepend });
                    false
                }
                Some(false) => false,
                None => {
                    ws.modal = Some(Modal::ConfirmMerge { from, into, prepend, dont_ask });
                    true
                }
            }
        }
        Modal::MoveFile { path, mut query, mut selected } => {
            let keys = nav_keys(ctx);
            let here = paths::dirname(&path).to_string();
            let mut folders: Vec<String> = vec![String::new()];
            folders.extend(ws.vault.folders().map(|e| e.path.clone()));
            folders.retain(|f| *f != here && !paths::is_within(f, &path));
            let ranked = fuzzy::rank(&query, folders, |f| if f.is_empty() { "/".to_string() } else { f.clone() });
            if keys.down && !ranked.is_empty() {
                selected = (selected + 1) % ranked.len();
            }
            if keys.up && !ranked.is_empty() {
                selected = (selected + ranked.len() - 1) % ranked.len();
            }
            selected = selected.min(ranked.len().saturating_sub(1));
            let ((clicked, changed), closed) = prompt(ctx, p, "move-file", |ui| {
                let r = query_field(ui, &mut query, "Type a folder", p);
                let c = result_list(ui, p, &ranked, selected, |ui, (f, m), _| {
                    let shown = if f.is_empty() { "/" } else { f.as_str() };
                    ui.label(highlighted(shown, m, p, 15.0));
                });
                if ranked.is_empty() {
                    ui.add_space(8.0);
                    ui.label(RichText::new(tr("   No folder found.")).color(p.text_faint));
                    ui.add_space(8.0);
                }
                (c, r.changed())
            });
            if changed {
                selected = 0;
            }
            let choose = clicked.or(if keys.enter { Some(selected) } else { None });
            if keys.escape || closed {
                false
            } else if let Some(i) = choose {
                if let Some((f, _)) = ranked.get(i) {
                    ws.actions.push(Action::Move { from: path, to_folder: f.clone() });
                }
                false
            } else {
                ws.modal = Some(Modal::MoveFile { path, query, selected });
                true
            }
        }
        Modal::ConfirmDelete { path, mut dont_ask } => {
            let mut result: Option<bool> = None;
            let is_folder = ws.vault.is_folder(&path);
            let where_ = match ws.trash_option() {
                europium::vault::TrashOption::System => "It goes to your system’s trash.",
                europium::vault::TrashOption::Local => "It goes to the hidden \".trash\" folder of this vault.",
                europium::vault::TrashOption::None => "There is no way to get it back.",
            };
            let r = egui::Modal::new(Id::unique("confirm-delete")).show(ctx, |ui| {
                ui.set_width(dialog_width(ui, 440.0));
                ui.label(RichText::new(if is_folder { "Delete folder" } else { "Delete file" }).size(18.0).strong());
                ui.add_space(8.0);
                let what = if is_folder {
                    format!("the folder \"{}\" and all its contents", paths::basename(&path))
                } else {
                    format!("\"{}\"", paths::basename(&path))
                };
                ui.label(format!("Delete {what}?"));
                ui.label(RichText::new(where_).color(p.text_muted));
                ui.add_space(8.0);
                ui.checkbox(&mut dont_ask, tr("Don't ask again"));
                ui.add_space(8.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.button(tr("Cancel")).clicked() {
                        result = Some(false);
                    }
                    if ui.add(egui::Button::new(RichText::new(tr("Delete")).color(Color32::WHITE)).fill(p.red)).clicked() {
                        result = Some(true);
                    }
                });
            });
            if ctx.input(|i| i.key_pressed(Key::Escape)) || r.should_close() {
                result = result.or(Some(false));
            }
            match result {
                Some(true) => {
                    if dont_ask {
                        let _ = ws.config.app.set("promptDelete", Value::Bool(false));
                    }
                    ws.actions.push(Action::Delete(path));
                    false
                }
                Some(false) => false,
                None => {
                    ws.modal = Some(Modal::ConfirmDelete { path, dont_ask });
                    true
                }
            }
        }
        Modal::UpdateLinks { from, to, count } => {
            let mut result: Option<Option<bool>> = None;
            let files = {
                let map = refactor::rename_map(&ws.vault, &from, &to);
                ws.index.notes().filter(|(_, m)| m.resolved.iter().flatten().any(|t| map.contains_key(t))).count()
            };
            let r = egui::Modal::new(Id::unique("update-links")).show(ctx, |ui| {
                ui.set_width(dialog_width(ui, 460.0));
                ui.label(RichText::new(tr("Update links?")).size(18.0).strong());
                ui.add_space(8.0);
                ui.label(format!(
                    "Do you want to update {count} link{} in {files} file{}?",
                    if count == 1 { "" } else { "s" },
                    if files == 1 { "" } else { "s" }
                ));
                ui.add_space(12.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.button(tr("Don't update")).clicked() {
                        result = Some(Some(false));
                    }
                    if ui.button(tr("Update")).clicked() {
                        result = Some(Some(true));
                    }
                    if ui.add(egui::Button::new(RichText::new(tr("Always update")).color(Color32::WHITE)).fill(p.accent)).clicked() {
                        let _ = ws.config.app.set("alwaysUpdateLinks", Value::Bool(true));
                        result = Some(Some(true));
                    }
                });
            });
            if r.should_close() && result.is_none() {
                result = Some(None);
            }
            match result {
                Some(Some(u)) => {
                    ws.rename(&from, &to, Some(u));
                    false
                }
                Some(None) => false,
                None => {
                    ws.modal = Some(Modal::UpdateLinks { from, to, count });
                    true
                }
            }
        }
        Modal::ExportPdf { path, mut opts } => {
            use super::export::{MARGINS, PAGES};
            let mut done: Option<bool> = None;
            let r = egui::Modal::new(Id::unique("export-pdf")).show(ctx, |ui| {
                ui.set_width(dialog_width(ui, 440.0));
                ui.label(RichText::new(tr("Export to PDF")).size(18.0).strong());
                ui.add_space(10.0);
                egui::Grid::new("export-grid").num_columns(2).spacing([24.0, 12.0]).show(ui, |ui| {
                    ui.label(tr("Include file name as title"));
                    ui.checkbox(&mut opts.include_name, "");
                    ui.end_row();
                    ui.label(tr("Page size"));
                    egui::ComboBox::from_id_salt("pdf-page-size").selected_text(opts.page_size.clone()).show_ui(ui, |ui| {
                        for (name, _, _) in PAGES {
                            ui.selectable_value(&mut opts.page_size, name.to_string(), name);
                        }
                    });
                    ui.end_row();
                    ui.label(tr("Landscape"));
                    ui.checkbox(&mut opts.landscape, "");
                    ui.end_row();
                    ui.label(tr("Margin"));
                    let cur = MARGINS.iter().find(|m| m.0 == opts.margin).map_or("Default", |m| m.1);
                    egui::ComboBox::from_id_salt("pdf-margin").selected_text(cur).show_ui(ui, |ui| {
                        for (key, label, _) in MARGINS {
                            ui.selectable_value(&mut opts.margin, key.to_string(), label);
                        }
                    });
                    ui.end_row();
                    ui.label(tr("Downscale percent"));
                    ui.add(egui::Slider::new(&mut opts.downscale, 10..=100).suffix("%"));
                    ui.end_row();
                });
                ui.add_space(14.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.add(egui::Button::new(RichText::new(tr("Export to PDF")).color(Color32::WHITE)).fill(p.accent)).clicked() {
                        done = Some(true);
                    }
                    if ui.button(tr("Cancel")).clicked() {
                        done = Some(false);
                    }
                });
            });
            if r.should_close() && done.is_none() {
                done = Some(false);
            }
            match done {
                Some(true) => {
                    opts.save(ws);
                    let text = ws.buffer(&path).map(|b| b.text.clone()).unwrap_or_default();
                    match super::export::export(ctx, ws, &path, &text, &opts) {
                        Ok(bytes) => {
                            let name = format!("{}.pdf", paths::stem(&path));
                            let dest = rfd::FileDialog::new().set_title("Export to PDF").set_file_name(&name).add_filter("PDF", &["pdf"]).save_file();
                            if let Some(dest) = dest {
                                match std::fs::write(&dest, bytes) {
                                    Ok(()) => ws.notice(format!("Exported to {}", dest.display())),
                                    Err(e) => ws.notice(format!("Could not save the PDF: {e}")),
                                }
                            }
                        }
                        Err(e) => ws.notice(format!("Export failed: {e}")),
                    }
                    false
                }
                Some(false) => false,
                None => {
                    ws.modal = Some(Modal::ExportPdf { path, opts });
                    true
                }
            }
        }
        Modal::Bookmark { item, edit, mut title, mut group, mut focus } => {
            use europium::bookmarks as bm;
            let mut done: Option<bool> = None;
            let groups: Vec<(bm::Loc, String)> = ws.bookmark_tree.groups().into_iter().filter(|(g, _)| edit.as_ref().is_none_or(|e| !g.starts_with(e))).collect();
            let is_group = bm::kind(&item) == "group";
            let r = egui::Modal::new(Id::unique("bookmark")).show(ctx, |ui| {
                ui.set_width(dialog_width(ui, 460.0));
                let heading = match (is_group, edit.is_some()) {
                    (true, _) => "Rename group",
                    (false, true) => "Edit bookmark",
                    (false, false) => "Add bookmark",
                };
                ui.label(RichText::new(heading).size(18.0).strong());
                ui.add_space(10.0);
                let target = match bm::kind(&item) {
                    "file" => Some(("Path", format!("{}{}", item["path"].as_str().unwrap_or(""), item["subpath"].as_str().unwrap_or("")))),
                    "folder" => Some(("Path", item["path"].as_str().unwrap_or("").to_string())),
                    "search" => Some(("Search query", item["query"].as_str().unwrap_or("").to_string())),
                    "url" => Some(("URL", item["url"].as_str().unwrap_or("").to_string())),
                    _ => None,
                };
                egui::Grid::new("bookmark-grid").num_columns(2).spacing([16.0, 10.0]).show(ui, |ui| {
                    if let Some((label, mut value)) = target {
                        ui.label(label);
                        ui.add_enabled(false, egui::TextEdit::singleline(&mut value).desired_width(field_width(ui)));
                        ui.end_row();
                    }
                    let l = ui.label(tr("Title"));
                    let mut default = item.clone();
                    default["title"] = Value::Null;
                    let hint = if is_group { "Group name".to_string() } else { bm::title(&default) };
                    let te = ui.add(egui::TextEdit::singleline(&mut title).hint_text(hint).desired_width(field_width(ui))).labelled_by(l.id);
                    if focus {
                        te.request_focus();
                        focus = false;
                    }
                    if te.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                        done = Some(true);
                    }
                    ui.end_row();
                    let l = ui.label(tr("Bookmark group"));
                    let current = group.as_ref().and_then(|g| groups.iter().find(|(x, _)| x == g)).map(|(_, t)| t.clone()).unwrap_or_else(|| "None".into());
                    egui::ComboBox::from_id_salt("bookmark-group").selected_text(current).width(field_width(ui)).show_ui(ui, |ui| {
                        if ui.selectable_label(group.is_none(), "None").clicked() {
                            group = None;
                        }
                        for (g, t) in &groups {
                            let indent = "    ".repeat(g.len() - 1);
                            if ui.selectable_label(group.as_ref() == Some(g), format!("{indent}{t}")).clicked() {
                                group = Some(g.clone());
                            }
                        }
                    })
                    .response
                    .labelled_by(l.id);
                    ui.end_row();
                });
                ui.add_space(12.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.add(egui::Button::new(RichText::new(tr("Save")).color(Color32::WHITE)).fill(p.accent)).clicked() {
                        done = Some(true);
                    }
                    if ui.button(tr("Cancel")).clicked() {
                        done = Some(false);
                    }
                });
            });
            if r.should_close() && done.is_none() {
                done = Some(false);
            }
            match done {
                Some(true) => {
                    let mut item = item;
                    let t = title.trim();
                    if t.is_empty() && !is_group {
                        if let Some(o) = item.as_object_mut() {
                            o.remove("title");
                        }
                    } else {
                        item["title"] = Value::String(if t.is_empty() { "New group".into() } else { t.to_string() });
                    }
                    let tree = &mut ws.bookmark_tree;
                    match edit {
                        Some(loc) => {
                            if let Some(v) = tree.get_mut(&loc) {
                                *v = item;
                            }
                            let parent = (loc.len() > 1).then(|| loc[..loc.len() - 1].to_vec());
                            if parent != group {
                                tree.move_to(&loc, group.as_deref());
                            }
                        }
                        None => {
                            tree.add(item, group.as_deref());
                        }
                    }
                    ws.save_bookmarks();
                    false
                }
                Some(false) => false,
                None => {
                    ws.modal = Some(Modal::Bookmark { item, edit, title, group, focus });
                    true
                }
            }
        }
        Modal::RenameHeading { path, offset, old, mut name, mut focus } => {
            let mut done: Option<bool> = None;
            let r = egui::Modal::new(Id::unique("rename-heading")).show(ctx, |ui| {
                ui.set_width(dialog_width(ui, 420.0));
                ui.label(RichText::new(tr("Rename heading")).size(18.0).strong());
                ui.add_space(8.0);
                let te = ui.add(egui::TextEdit::singleline(&mut name).desired_width(f32::INFINITY)).accessible_name("Heading");
                if focus {
                    te.request_focus();
                    focus = false;
                }
                if te.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                    done = Some(true);
                }
                ui.label(RichText::new(tr("Links to this heading are updated too.")).color(p.text_muted).size(theme::UI_SMALL));
                ui.add_space(8.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.button(tr("Cancel")).clicked() {
                        done = Some(false);
                    }
                    if ui.button(tr("Save")).clicked() {
                        done = Some(true);
                    }
                });
            });
            if r.should_close() && done.is_none() {
                done = Some(false);
            }
            match done {
                Some(true) => {
                    ws.actions.push(Action::RenameHeading { path, offset, old, new: name });
                    false
                }
                Some(false) => false,
                None => {
                    ws.modal = Some(Modal::RenameHeading { path, offset, old, name, focus });
                    true
                }
            }
        }
        Modal::Rename { path, mut name, mut focus } => {
            let mut done: Option<bool> = None;
            let r = egui::Modal::new(Id::unique("rename")).show(ctx, |ui| {
                ui.set_width(dialog_width(ui, 420.0));
                ui.label(RichText::new(tr("Rename file")).size(18.0).strong());
                ui.add_space(8.0);
                let te = ui.add(egui::TextEdit::singleline(&mut name).desired_width(f32::INFINITY)).accessible_name("File name");
                if focus {
                    te.request_focus();
                    focus = false;
                }
                if te.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                    done = Some(true);
                }
                ui.add_space(8.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.button(tr("Cancel")).clicked() {
                        done = Some(false);
                    }
                    if ui.button(tr("Save")).clicked() {
                        done = Some(true);
                    }
                });
            });
            if r.should_close() && done.is_none() {
                done = Some(false);
            }
            match done {
                Some(true) => {
                    let n = name.trim();
                    match paths::validate_name(n) {
                        Ok(()) => ws.actions.push(Action::Rename { from: path.clone(), to: refactor::renamed_path(&path, n, false) }),
                        Err(m) => ws.notice(m),
                    }
                    false
                }
                Some(false) => false,
                None => {
                    ws.modal = Some(Modal::Rename { path, name, focus });
                    true
                }
            }
        }
    };
}

fn create_from_query(ws: &mut Workspace, q: &str, new_tab: bool) {
    let source = ws.active_file().unwrap_or_default();
    // The switcher creates relative to the vault root when a path is typed,
    // otherwise in the default new-note location.
    ws.actions.push(Action::OpenLink { linktext: q.trim_end_matches(".md").to_string(), source, new_tab });
}

// ---- settings -----------------------------------------------------------

/// The "Currently active" pill.
fn active_flair(ui: &mut Ui, p: &Palette) {
    egui::Frame::new().fill(p.accent).corner_radius(4.0).inner_margin(egui::Margin::symmetric(5, 1)).show(ui, |ui| {
        ui.label(RichText::new(tr("Currently active")).size(11.0).color(Color32::WHITE));
    });
}

fn read_plugin(ws: &Workspace, f: &str) -> serde_json::Map<String, Value> {
    europium::config::read_object(&ws.vault.config_dir().join(f)).unwrap_or_default()
}

