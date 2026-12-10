//! The base view (`.base` files): the vault's files as a table, cards or a
//! list, filtered and sorted by their properties. Note properties can be
//! edited in place; sorting and columns are written back to the file.

use super::icons::{self, Icon};
use super::theme::{self, Palette};
use super::{Action, Workspace};
use europium::bases::{self, Base, Filter, Row, Val, ViewKind};
use europium::i18n::tr;
use europium::links::PropValue;
use europium::{paths, props};
use egui::{Rect, RichText, Sense, Stroke, Ui, pos2, vec2};
use serde_yaml_ng::Value as Yaml;
use std::cell::RefCell;
use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::rc::Rc;
use std::time::SystemTime;

const ROW_H: f32 = 30.0;
const COL_W: f32 = 180.0;
const NAME_W: f32 = 240.0;

fn ms(t: SystemTime) -> i64 {
    t.duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

/// Every file in the vault, as rows and for looking links up; made anew
/// only when a file has changed.
fn all_rows(ws: &Workspace) -> (Rc<Vec<Row>>, Rc<bases::Files>) {
    type Made = (u64, Rc<Vec<Row>>, Rc<bases::Files>);
    thread_local!(static LAST: RefCell<Option<Made>> = const { RefCell::new(None) });
    let mut h = DefaultHasher::new();
    (&ws.vault.root, ws.index.generation()).hash(&mut h);
    for e in ws.vault.files() {
        (&e.path, e.size, e.mtime).hash(&mut h);
    }
    let key = h.finish();
    LAST.with_borrow_mut(|last| {
        if last.as_ref().is_none_or(|l| l.0 != key) {
            let rows = rows(ws);
            *last = Some((key, rows.clone(), bases::Files::new(rows)));
        }
        let l = last.as_ref().expect("just made");
        (l.1.clone(), l.2.clone())
    })
}

fn rows(ws: &Workspace) -> Rc<Vec<Row>> {
    let notes: HashMap<&String, &europium::index::NoteMeta> = ws.index.notes().collect();
    let rows = ws
        .vault
        .files()
        .map(|e| {
            let mut r = Row { path: e.path.clone(), size: e.size, ctime: ms(e.ctime), mtime: ms(e.mtime), ..Default::default() };
            if let Some(m) = notes.get(&e.path) {
                for t in m.parsed.tags.iter().map(|t| &t.tag).chain(&m.parsed.frontmatter_tags) {
                    let t = t.trim_start_matches('#').to_string();
                    if !r.tags.contains(&t) {
                        r.tags.push(t);
                    }
                }
                // Those in properties, then links, then embeds.
                let mut links: Vec<_> = m.parsed.links.iter().zip(&m.resolved).collect();
                links.sort_by_key(|(l, _)| (!l.in_frontmatter, l.embed));
                r.links = links.into_iter().map(|(l, to)| bases::RowLink { target: format!("{}{}", l.path, l.subpath), display: l.display_text(), path: to.clone(), embed: l.embed && !l.in_frontmatter }).collect();
                if let Some(f) = &m.parsed.frontmatter {
                    r.props = f.props.clone();
                    r.yaml = f.yaml.clone();
                }
            }
            r
        })
        .collect();
    Rc::new(rows)
}

/// A new base next to the active file (`bases:new-file`).
pub fn create(ws: &mut Workspace) {
    create_in(ws, None);
}

/// A new base in `folder`, or in the new note location.
pub fn create_in(ws: &mut Workspace, folder: Option<&str>) {
    let src = ws.active_file();
    let parent = match folder {
        Some(f) => f.to_string(),
        None => ws.vault.new_file_parent(&ws.config.app.str("newFileLocation"), &ws.config.app.str("newFileFolderPath"), src.as_deref()),
    };
    let base = if parent.is_empty() { "Untitled".to_string() } else { format!("{parent}/Untitled") };
    let path = ws.vault.available_path(&base, "base");
    match ws.vault.create(&path, "views:\n  - type: table\n    name: Table\n") {
        Ok(()) => {
            ws.index.sync(&ws.vault);
            ws.open_path(&path, false, None);
            ws.explorer.reveal(&path);
        }
        Err(e) => ws.notice(format!("Could not create base: {e}")),
    }
}

#[derive(Clone, Default)]
struct State {
    view: usize,
    /// The cell being edited: (file, property), and its text.
    editing: Option<(String, String)>,
    buf: String,
    /// An embedded base's sort, chosen by clicking a column (not saved).
    sort: Option<(String, bool)>,
    /// Filters being edited (this view, all views), and the file and view
    /// they were read from.
    drafts: [Option<Filter>; 2],
    drafts_of: u64,
    /// The search field, while open.
    search: Option<String>,
    search_focus: bool,
    /// "Configure view" is open, with the name being typed.
    configure: bool,
    name_buf: Option<String>,
    /// The limit being typed.
    limit_buf: Option<String>,
    /// A formula being added or changed.
    formula: Option<FormulaEdit>,
    /// "Edit property...": the property and its display name being typed.
    prop_edit: Option<(String, String)>,
    /// A column being resized by its edge: the property and its width.
    resize: Option<(String, f32)>,
    /// "Edit groups..." and "Choose property" (group by) are open.
    edit_groups: bool,
    choose_group: bool,
}

#[derive(Clone, Default)]
struct FormulaEdit {
    /// The formula's name before, when changing one.
    old: Option<String>,
    name: String,
    expr: String,
}

/// What the toolbar and views asked for this frame.
#[derive(Default)]
struct Asks {
    new_text: Option<String>,
    add_view: bool,
    more: Option<&'static str>,
    open: Option<String>,
    url: Option<String>,
    sort_by: Option<String>,
    summary: Option<(String, Option<String>)>,
    commit: Option<(String, String, String)>,
    /// A new item in a group: (property, value).
    new_in_group: Option<(String, String)>,
}

/// A `.base` file in its own tab.
pub fn show(ui: &mut Ui, ws: &mut Workspace, p: &Palette, path: &str) {
    let Some(text) = ws.buffer(path).map(|b| b.text.clone()) else {
        ui.label(tr("Could not read file."));
        return;
    };
    if let Some(t) = view(ui, ws, p, path, &text, false)
        && let Some(b) = ws.buffers.get_mut(path)
    {
        b.set_text(t);
        ws.save(path);
    }
}

/// A ```` ```base ```` block in note `this`: no scrolling of its own, and
/// its sort and columns are not written back.
pub fn embedded(ui: &mut Ui, ws: &mut Workspace, p: &Palette, this: &str, code: &str) {
    egui::Frame::NONE.stroke(Stroke::new(1.0, p.border)).corner_radius(6.0).inner_margin(egui::Margin::symmetric(0, 4)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        view(ui, ws, p, this, code, true);
    });
}

/// Every property a base can show: file fields, note properties seen in
/// the vault, and its formulas.
fn all_props(base: &Base, all: &[Row]) -> Vec<String> {
    let mut keys: Vec<String> = ["file.name", "file.path", "file.folder", "file.ext", "file.size", "file.ctime", "file.mtime", "file.tags"].map(String::from).to_vec();
    let mut seen: Vec<String> = all.iter().flat_map(|r| r.props.iter().map(|(k, _)| k.clone())).collect();
    seen.sort_by_key(|k| k.to_lowercase());
    seen.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
    keys.extend(seen);
    keys.extend(base.formula_text.iter().map(|(k, _)| format!("formula.{k}")));
    keys
}

/// Whether a row matches the search: its name or a shown value.
fn matches_search(base: &Base, v: &bases::View, r: &Row, now: i64, q: &str) -> bool {
    let q = q.to_lowercase();
    paths::display_name(&r.path).to_lowercase().contains(&q) || v.order.iter().any(|k| base.value(k, r, now).display().to_lowercase().contains(&q))
}

/// Draw a base from its YAML `text`; `this` is the file showing it. The
/// new YAML when its views were changed.
fn view(ui: &mut Ui, ws: &mut Workspace, p: &Palette, this: &str, text: &str, embed: bool) -> Option<String> {
    let path = this;
    let sid = if embed {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        std::hash::Hash::hash(&text, &mut h);
        super::groups::pane_id(("base-embed", this, std::hash::Hasher::finish(&h)))
    } else {
        super::groups::pane_id(("base", path))
    };
    let mut st: State = ui.data(|d| d.get_temp(sid)).unwrap_or_default();
    let mut base = match Base::parse(text) {
        Ok(b) => b,
        Err(e) => {
            egui::Frame::NONE.inner_margin(if embed { 12.0 } else { 24.0 }).show(ui, |ui| {
                ui.label(RichText::new(tr("This base has a mistake in it:")).color(p.red));
                ui.label(RichText::new(e).color(p.text_muted).monospace());
            });
            return None;
        }
    };
    let views = base.views();
    if !embed {
        st.view = ws.base_views.get(path).copied().unwrap_or(0);
    }
    st.view = st.view.min(views.len() - 1);
    let mut v = views[st.view].clone();
    if embed && let Some(s) = &st.sort {
        v.sort = vec![s.clone()];
    }
    let now = jiff::Timestamp::now().as_millisecond();
    let (all, files) = all_rows(ws);
    base.files = Some(files);
    base.this = all.iter().find(|r| r.path == this).cloned();
    let mut groups = base.query(&v, &all, now);
    let shown_before: usize = groups.iter().map(|g| g.1.len()).sum();
    let query = st.search.clone().unwrap_or_default();
    if !query.trim().is_empty() {
        for g in groups.iter_mut() {
            g.1.retain(|r| matches_search(&base, &v, r, now, query.trim()));
        }
    }
    let count: usize = groups.iter().map(|g| g.1.len()).sum();
    let mut a = Asks::default();

    // ---- toolbar ----------------------------------------------------------
    egui::Frame::NONE.inner_margin(egui::Margin::symmetric(16, 8)).show(ui, |ui| {
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
            icons::paint(ui.painter(), r, Icon::Named(v.kind.icon()), p.text_muted);
            ui.menu_button(RichText::new(&v.name).color(p.text_normal), |ui| {
                ui.set_min_width(200.0);
                for (i, w) in views.iter().enumerate() {
                    ui.horizontal(|ui| {
                        let r = ui.selectable_label(i == st.view, &w.name);
                        if r.clicked() {
                            st.view = i;
                            ui.close();
                        }
                        if !embed {
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                let m = ui.menu_button(RichText::new("···").color(p.text_muted), |ui| {
                                    if let Some(t) = view_actions(ui, &mut base, &mut st, i) {
                                        a.new_text = Some(t);
                                    }
                                });
                                m.response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("View options {}", w.name)));
                            });
                        }
                    });
                }
                if !embed {
                    ui.separator();
                    if ui.button(tr("Configure view")).clicked() {
                        st.configure = true;
                        st.name_buf = None;
                        ui.close();
                    }
                    if ui.button(tr("Add view")).clicked() {
                        a.add_view = true;
                        ui.close();
                    }
                }
            })
            .response
            .on_hover_text(tr("Switch view..."));
            let (cr, _) = ui.allocate_exact_size(vec2(12.0, 12.0), Sense::hover());
            icons::paint(ui.painter(), cr.translate(vec2(-6.0, 0.0)), Icon::Named("chevron-down"), p.text_muted);
            let label = if !query.trim().is_empty() {
                europium::i18n::trf("Showing {{shown}} of {{total}}", &[("shown", &count.to_string()), ("total", &shown_before.to_string())])
            } else if count == 1 {
                tr("1 result")
            } else {
                format!("{count} {}", tr("Results").to_lowercase())
            };
            if embed {
                ui.label(RichText::new(label).color(p.text_faint).size(theme::UI_SMALL));
            } else {
                stay_open(RichText::new(label).color(p.text_faint).size(theme::UI_SMALL)).ui(ui, |ui| {
                    ui.set_min_width(220.0);
                    ui.label(RichText::new(tr("Limit number of results")).size(theme::UI_SMALL).color(p.text_muted));
                    let buf = st.limit_buf.get_or_insert_with(|| v.limit.map(|n| n.to_string()).unwrap_or_default());
                    let r = ui.add(egui::TextEdit::singleline(buf).hint_text(tr("e.g. 10")).desired_width(f32::INFINITY)).accessible_name("Result limit");
                    if r.lost_focus() {
                        let n = buf.trim().parse::<u64>().ok().filter(|n| *n > 0);
                        if n.map(|n| n as usize) != v.limit {
                            a.new_text = Some(base.set_view_key(st.view, "limit", n.map_or(Yaml::Null, |n| Yaml::Number(n.into()))));
                        }
                        st.limit_buf = None;
                    }
                    ui.separator();
                    for (label, id) in [("Copy table to clipboard", "copy"), ("Export CSV...", "csv")] {
                        if ui.button(tr(label)).clicked() {
                            a.more = Some(id);
                            ui.close();
                        }
                    }
                });
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if embed {
                    return;
                }
                let nb = ui.button(RichText::new(tr("New")).color(p.text_normal).size(theme::UI_SMALL)).on_hover_text(tr("Add item"));
                if nb.clicked() {
                    a.more = Some("new");
                }
                let mr = ui.menu_button(RichText::new("···").color(p.text_muted), |ui| {
                    for (label, id) in [("Copy table to clipboard", "copy"), ("Export CSV...", "csv")] {
                        if ui.button(tr(label)).clicked() {
                            a.more = Some(id);
                            ui.close();
                        }
                    }
                });
                mr.response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "More options"));
                // Search.
                if let Some(q) = &mut st.search {
                    let r = ui.add(egui::TextEdit::singleline(q).hint_text(tr("Search")).desired_width(160.0)).accessible_name("Search");
                    if st.search_focus {
                        r.request_focus();
                        st.search_focus = false;
                    }
                    // Escape (which takes the focus away) closes it.
                    if (r.has_focus() || r.lost_focus()) && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                        st.search = None;
                    }
                } else if icons::button_ex(ui, Icon::Named("search"), "Search", p, icons::Btn::new(p)).clicked() {
                    st.search = Some(String::new());
                    st.search_focus = true;
                }
                // Columns.
                stay_open(RichText::new(tr("Properties")).color(p.text_muted).size(theme::UI_SMALL)).ui(ui, |ui| {
                    if let Some(t) = properties_menu(ui, p, &mut base, &mut st, &v, &all) {
                        a.new_text = Some(t);
                    }
                });
                // Filters.
                let fr = stay_open(RichText::new(tr("Filter")).color(p.text_muted).size(theme::UI_SMALL)).ui(ui, |ui| {
                    if let Some(t) = filters_menu(ui, p, &mut base, &mut st, &v, text) {
                        a.new_text = Some(t);
                    }
                });
                fr.0.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Filter"));
                // Sort and group.
                stay_open(RichText::new(tr("Sort")).color(p.text_muted).size(theme::UI_SMALL)).ui(ui, |ui| {
                    if let Some(t) = sort_menu(ui, p, &mut base, &st, &v, &all, now) {
                        a.new_text = Some(t);
                    }
                });
            });
        });
    });
    for (name, err) in &base.errors {
        ui.label(RichText::new(format!("formula.{name}: {err}")).color(p.red).size(theme::UI_SMALL));
    }

    // ---- results ------------------------------------------------------------
    let scroll = if embed { egui::ScrollArea::horizontal().auto_shrink([false, true]) } else { egui::ScrollArea::both().auto_shrink([false, false]) };
    scroll.id_salt(sid.with("scroll")).show(ui, |ui| {
        egui::Frame::NONE.inner_margin(egui::Margin { left: 16, right: 16, top: 0, bottom: if embed { 8 } else { 24 } }).show(ui, |ui| match v.kind {
            ViewKind::Table => {
                if let Some(t) = header(ui, p, &mut base, &v, &mut st, &mut a, embed) {
                    a.new_text = Some(t);
                }
                for (g, rows) in &groups {
                    if v.group_by.is_some() {
                        group_heading(ui, p, g, rows.len());
                    }
                    for r in rows {
                        table_row(ui, ws, p, &base, &v, r, now, sid, &mut st, &mut a);
                    }
                }
                if !v.summaries.is_empty() {
                    let all_rows: Vec<&Row> = groups.iter().flat_map(|g| g.1.iter().copied()).collect();
                    summary_row(ui, p, &base, &v, &st, &all_rows, now, &mut a.summary, embed);
                }
            }
            ViewKind::Cards => {
                let size = v.opt_num("cardSize").filter(|n| *n > 0.0).unwrap_or(200.0) as f32;
                let ratio = v.opt_num("imageAspectRatio").filter(|n| *n > 0.0).unwrap_or(1.0) as f32;
                for (g, rows) in &groups {
                    if v.group_by.is_some() {
                        group_heading(ui, p, g, rows.len());
                    }
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(16.0, 16.0);
                        for r in rows {
                            card(ui, ws, p, &base, &v, r, now, size, ratio, &mut a.open);
                        }
                    });
                }
            }
            ViewKind::List => list(ui, p, &base, &v, &groups, now, &mut a.open),
            ViewKind::Kanban => {
                if let Some(t) = kanban(ui, ws, p, &mut base, &v, &groups, now, &mut st, &mut a, embed) {
                    a.new_text = Some(t);
                }
            }
        });
    });

    // ---- dialogs --------------------------------------------------------------
    if !embed {
        if let Some(t) = configure_view(ui.ctx(), p, &mut base, &mut st, &all) {
            a.new_text = Some(t);
        }
        if let Some(t) = formula_dialog(ui.ctx(), p, &mut base, &mut st) {
            a.new_text = Some(t);
        }
        if let Some(t) = property_dialog(ui.ctx(), p, &mut base, &mut st) {
            a.new_text = Some(t);
        }
        if let Some(t) = groups_dialog(ui.ctx(), p, &mut base, &mut st, &v, &all, now) {
            a.new_text = Some(t);
        }
    }

    // ---- apply --------------------------------------------------------------
    if let Some(k) = a.sort_by {
        let asc = !(v.sort.first().is_some_and(|(s, a)| *s == k && *a));
        if embed {
            st.sort = Some((k, asc));
        } else {
            a.new_text = Some(base.set_sort(st.view, &[(k, asc)]));
        }
    }
    if !embed {
        ws.base_views.insert(path.to_string(), st.view);
    }
    if a.add_view {
        add_view(ws, path);
    }
    match a.more {
        Some("copy") => {
            if let Some(t) = table_text(ws, path, '\t') {
                ui.ctx().copy_text(t);
            }
        }
        Some("csv") => export_csv(ws, path),
        Some("new") => new_item(ws, &base, &v, None),
        _ => {}
    }
    if let Some(g) = a.new_in_group {
        new_item(ws, &base, &v, Some(g));
    }
    if let Some((k, name)) = a.summary {
        let mut sums: Vec<(String, String)> = v.summaries.iter().filter(|(c, _)| bases::normalize(c) != bases::normalize(&k)).cloned().collect();
        if let Some(n) = name {
            sums.push((k, n));
        }
        a.new_text = Some(base.set_summaries(st.view, &sums));
    }
    if let Some((file, key, value)) = a.commit {
        set_prop(ws, &file, &key, &value);
    }
    if let Some(u) = a.url {
        ws.actions.push(Action::OpenExternal(u));
    }
    if let Some(f) = a.open {
        ws.actions.push(Action::OpenLink { linktext: f, source: path.to_string(), new_tab: ui.input(|i| i.modifiers.command) });
    }
    ui.data_mut(|d| d.insert_temp(sid, st));
    a.new_text
}

/// A view's menu: Default view, Duplicate view, Delete view.
fn view_actions(ui: &mut Ui, base: &mut Base, st: &mut State, i: usize) -> Option<String> {
    let mut out = None;
    let mut default = i == 0;
    if ui.checkbox(&mut default, tr("Default view")).clicked() && i != 0 {
        out = Some(base.make_default_view(i));
        st.view = 0;
        ui.close();
    }
    if ui.button(tr("Duplicate view")).clicked() {
        let (t, j) = base.duplicate_view(i);
        out = Some(t);
        st.view = j;
        ui.close();
    }
    if base.views().len() > 1 && ui.button(RichText::new(tr("Delete view")).color(ui.visuals().error_fg_color)).clicked() {
        out = Some(base.delete_view(i));
        st.view = i.saturating_sub(1);
        ui.close();
    }
    out
}

/// "Properties": which columns show, and the formulas.
fn properties_menu(ui: &mut Ui, p: &Palette, base: &mut Base, st: &mut State, v: &bases::View, all: &[Row]) -> Option<String> {
    ui.set_min_width(220.0);
    let mut out = None;
    let mut order = v.order.clone();
    let keys = all_props(base, all);
    let mut changed = false;
    ui.horizontal(|ui| {
        if ui.button(tr("Hide all")).clicked() {
            order.clear();
            changed = true;
        }
        if ui.button(tr("Show all")).clicked() {
            for k in &keys {
                if !order.iter().any(|o| bases::normalize(o) == *k) {
                    order.push(k.clone());
                }
            }
            changed = true;
        }
    });
    egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
        for k in &keys {
            ui.horizontal(|ui| {
                let mut on = order.iter().any(|o| bases::normalize(o) == *k);
                if ui.checkbox(&mut on, base.title(k)).changed() {
                    changed = true;
                    if on {
                        order.push(k.clone());
                    } else {
                        order.retain(|o| bases::normalize(o) != *k);
                    }
                }
                if let Some(name) = k.strip_prefix("formula.")
                    && icons::button_ex(ui, Icon::Named("pencil"), "Edit formula...", p, icons::Btn::new(p).size(20.0, 20.0)).clicked()
                {
                    let expr = base.formula_text.iter().find(|f| f.0 == name).map(|f| f.1.clone()).unwrap_or_default();
                    st.formula = Some(FormulaEdit { old: Some(name.to_string()), name: name.to_string(), expr });
                    ui.close();
                }
            });
        }
    });
    ui.separator();
    if ui.button(tr("Add formula")).clicked() {
        st.formula = Some(FormulaEdit::default());
        ui.close();
    }
    if changed {
        out = Some(base.set_order(st.view, &order));
    }
    out
}

/// "Filter": this view's filters and those of every view, as trees.
fn filters_menu(ui: &mut Ui, p: &Palette, base: &mut Base, st: &mut State, v: &bases::View, text: &str) -> Option<String> {
    ui.set_min_width(380.0);
    let mut out = None;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    std::hash::Hash::hash(&(text, st.view), &mut h);
    let of = std::hash::Hasher::finish(&h);
    if st.drafts_of != of {
        st.drafts_of = of;
        st.drafts = [Filter::parse(&v.filters), Filter::parse(&base.filters)];
    }
    let mut moved: Option<(usize, Filter)> = None;
    let mut commit = [false, false];
    for (i, (label, title)) in [("This view", "View filters"), ("All views", "Global filters")].into_iter().enumerate() {
        if i == 1 {
            ui.separator();
        }
        ui.label(RichText::new(tr(title)).strong().size(theme::UI_SMALL).color(p.text_normal));
        let Some(f) = st.drafts[i].as_mut() else {
            ui.label(RichText::new(tr("This filter is too complex to edit here.")).size(theme::UI_SMALL).color(p.text_muted));
            continue;
        };
        let mut ev = FilterEv::default();
        filter_group_ui(ui, p, f, label, "", 0, i == 0, &mut ev);
        commit[i] |= ev.commit;
        if let Some(e) = ev.moved {
            moved = Some((1 - i, e));
            commit[i] = true;
        }
    }
    if let Some((to, e)) = moved
        && let Some(Filter::Group(_, items)) = st.drafts[to].as_mut()
    {
        items.push(e);
        commit[to] = true;
    }
    for (i, scope) in [Some(st.view), None].into_iter().enumerate() {
        if commit[i]
            && let Some(f) = &st.drafts[i]
        {
            out = Some(base.set_filter_tree(scope, f));
        }
    }
    out
}

#[derive(Default)]
struct FilterEv {
    commit: bool,
    /// A top-level filter moved to the other scope.
    moved: Option<Filter>,
}

/// One filter group: how it combines, its filters and groups, and buttons
/// to add more. `at` numbers nested filters ("2.1").
#[allow(clippy::too_many_arguments)]
fn filter_group_ui(ui: &mut Ui, p: &Palette, f: &mut Filter, label: &str, at: &str, depth: usize, this_view: bool, ev: &mut FilterEv) -> bool {
    let Filter::Group(conj, items) = f else { return false };
    let mut remove_me = false;
    ui.horizontal(|ui| {
        egui::ComboBox::from_id_salt(("filter-conj", label, at)).selected_text(tr(conj.label())).show_ui(ui, |ui| {
            for c in bases::Conj::ALL {
                if ui.selectable_label(*conj == c, tr(c.label())).clicked() && *conj != c {
                    *conj = c;
                    ev.commit = true;
                }
            }
        });
        if depth > 0 && ui.small_button(tr("Remove")).on_hover_text(tr("Remove filter")).clicked() {
            remove_me = true;
        }
    });
    let mut drop = None;
    for (k, item) in items.iter_mut().enumerate() {
        let here = if at.is_empty() { format!("{}", k + 1) } else { format!("{at}.{}", k + 1) };
        match item {
            Filter::Expr(d) => {
                ui.horizontal(|ui| {
                    ui.add_space(depth as f32 * 16.0);
                    let bad = !d.trim().is_empty() && bases::parse_expr(d).is_err();
                    let mut te = egui::TextEdit::singleline(d).desired_width(260.0 - depth as f32 * 16.0).font(theme::mono(theme::UI_SMALL)).hint_text("file.hasTag(\"book\")");
                    if bad {
                        te = te.text_color(p.red);
                    }
                    let r = ui.add(te).accessible_name(format!("{} {here}", tr(label)));
                    if r.lost_focus() {
                        ev.commit = true;
                    }
                    let mr = ui.menu_button(RichText::new("···").color(p.text_muted), |ui| {
                        if depth == 0 && ui.button(tr(if this_view { "Move to all views" } else { "Move to this view" })).clicked() {
                            ev.moved = Some(Filter::Expr(d.clone()));
                            drop = Some(k);
                            ui.close();
                        }
                        if ui.button(tr("Remove filter")).clicked() {
                            drop = Some(k);
                            ui.close();
                        }
                    });
                    mr.response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Filter options {here}")));
                });
            }
            g @ Filter::Group(..) => {
                let inner = egui::Frame::NONE.stroke(Stroke::new(1.0, p.border)).corner_radius(6.0).inner_margin(6.0).show(ui, |ui| filter_group_ui(ui, p, g, label, &here, depth + 1, this_view, ev)).inner;
                if inner {
                    drop = Some(k);
                }
            }
        }
    }
    if let Some(k) = drop {
        items.remove(k);
        ev.commit = true;
    }
    ui.horizontal(|ui| {
        ui.add_space(depth as f32 * 16.0);
        if ui.button(tr("Add filter")).clicked() {
            items.push(Filter::Expr(String::new()));
        }
        if depth < 3 && ui.button(tr("Add filter group")).clicked() {
            items.push(Filter::Group(bases::Conj::And, vec![Filter::Expr(String::new())]));
        }
    });
    if remove_me {
        ev.commit = true;
    }
    remove_me
}

/// "Sort": group by and sort by.
fn sort_menu(ui: &mut Ui, p: &Palette, base: &mut Base, st: &State, v: &bases::View, all: &[Row], now: i64) -> Option<String> {
    ui.set_min_width(260.0);
    let mut out = None;
    let keys = all_props(base, all);
    // Group by.
    ui.label(RichText::new(tr("Group by")).strong().size(theme::UI_SMALL).color(p.text_normal));
    ui.horizontal(|ui| {
        let cur = v.group_by.clone();
        let label = cur.as_ref().map_or_else(|| tr("None"), |g| base.title(&g.0));
        let mut pick: Option<Option<String>> = None;
        egui::ComboBox::from_id_salt("base-group-by").selected_text(label).show_ui(ui, |ui| {
            if ui.selectable_label(cur.is_none(), tr("None")).clicked() {
                pick = Some(None);
            }
            for k in &keys {
                if ui.selectable_label(cur.as_ref().is_some_and(|g| bases::normalize(&g.0) == *k), base.title(k)).clicked() {
                    pick = Some(Some(k.clone()));
                }
            }
        });
        if let Some(g) = pick {
            out = Some(base.set_group_by(st.view, g.as_deref().map(|g| (g, true))));
        }
        if let Some((g, asc)) = cur {
            let manual = v.group_order.is_some();
            for (label, a, m) in [("Ascending", true, false), ("Descending", false, false), ("Manual", asc, true)] {
                let on = if m { manual } else { !manual && asc == a };
                if ui.selectable_label(on, tr(label)).clicked() && !on {
                    if m {
                        let keys: Vec<String> = base.all_groups(v, all, now).iter().map(bases::group_key).collect();
                        out = Some(base.set_group_order(st.view, Some(&keys)));
                    } else {
                        base.set_group_order(st.view, None);
                        out = Some(base.set_group_by(st.view, Some((&g, a))));
                    }
                }
            }
        }
    });
    ui.separator();
    // Sort by.
    ui.label(RichText::new(tr("Sort by")).strong().size(theme::UI_SMALL).color(p.text_normal));
    let mut sort = v.sort.clone();
    let mut changed = false;
    let mut drop = None;
    for (i, (k, asc)) in sort.iter_mut().enumerate() {
        ui.horizontal(|ui| {
            ui.label(base.title(k));
            if ui.selectable_label(*asc, tr("Ascending")).clicked() {
                *asc = true;
                changed = true;
            }
            if ui.selectable_label(!*asc, tr("Descending")).clicked() {
                *asc = false;
                changed = true;
            }
            if ui.small_button(tr("Remove")).clicked() {
                drop = Some(i);
            }
        });
    }
    if let Some(i) = drop {
        sort.remove(i);
        changed = true;
    }
    ui.menu_button(tr("Add sort"), |ui| {
        egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
            for k in &keys {
                if !sort.iter().any(|(s, _)| bases::normalize(s) == *k) && ui.button(base.title(k)).clicked() {
                    sort.push((k.clone(), true));
                    changed = true;
                    ui.close();
                }
            }
        });
    });
    if changed {
        out = Some(base.set_sort(st.view, &sort));
    }
    out
}

/// A layout option's control in "Configure view"; the value when changed.
enum Opt {
    Choice(&'static str, &'static str, &'static [(&'static str, &'static str)]),
    Slider(&'static str, &'static str, f32, f32, f32, f32),
    Toggle(&'static str, &'static str),
    Text(&'static str, &'static str, &'static str),
    Property(&'static str, &'static str),
}

fn layout_options(kind: ViewKind, v: &bases::View) -> Vec<Opt> {
    let image = [Opt::Property("Image property", "image"), Opt::Choice("Image fit", "imageFit", &[("", "Cover"), ("contain", "Contain")])];
    match kind {
        ViewKind::Table => vec![Opt::Choice("Row height", "rowHeight", &[("", "Short"), ("medium", "Medium"), ("tall", "Tall"), ("extra", "Extra tall")])],
        ViewKind::Cards => {
            let mut o = vec![Opt::Slider("Card size", "cardSize", 50.0, 800.0, 10.0, 200.0)];
            o.extend(image);
            o.push(Opt::Slider("Image aspect ratio", "imageAspectRatio", 0.25, 2.5, 0.05, 1.0));
            o
        }
        ViewKind::Kanban => {
            let mut o = vec![Opt::Slider("Column width", "columnWidth", 200.0, 500.0, 10.0, 280.0)];
            o.extend(image);
            o.push(Opt::Slider("Image aspect ratio", "imageAspectRatio", 0.25, 2.5, 0.05, 0.5));
            o
        }
        ViewKind::List => {
            let mut o = vec![Opt::Choice("Markers", "markers", &[("bullet", "Bullet"), ("number", "Number"), ("none", "None")]), Opt::Toggle("Indent properties", "indentProperties")];
            if !v.opt_bool("indentProperties") {
                o.push(Opt::Text("Property separator", "separator", ", "));
            }
            o
        }
    }
}

/// "Configure view": its name, layout and the layout's options, and where
/// new items go.
fn configure_view(ctx: &egui::Context, p: &Palette, base: &mut Base, st: &mut State, all: &[Row]) -> Option<String> {
    if !st.configure {
        return None;
    }
    let mut out = None;
    let views = base.views();
    let i = st.view.min(views.len() - 1);
    let v = views[i].clone();
    let others: Vec<String> = views.iter().enumerate().filter(|(j, _)| *j != i).map(|(_, w)| w.name.clone()).collect();
    let keys = all_props(base, all);
    let r = egui::Modal::new(egui::Id::unique("base-configure")).show(ctx, |ui| {
        ui.set_width(420.0);
        ui.label(RichText::new(tr("Configure view")).size(18.0).strong());
        ui.add_space(8.0);
        let row = |ui: &mut Ui, name: &str, ctl: &mut dyn FnMut(&mut Ui)| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(tr(name)).color(p.text_normal));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| ctl(ui));
            });
            ui.add_space(4.0);
        };
        // Name.
        let buf = st.name_buf.get_or_insert_with(|| v.name.clone());
        let err = bases::view_name_error(buf, &others);
        let r = ui.add(egui::TextEdit::singleline(buf).hint_text(tr("View name")).desired_width(f32::INFINITY)).accessible_name("View name");
        if let Some(e) = &err {
            ui.label(RichText::new(tr(e)).color(p.red).size(theme::UI_SMALL));
        } else if r.lost_focus() && buf.trim() != v.name {
            out = Some(base.set_view_key(i, "name", Yaml::String(buf.trim().to_string())));
        }
        ui.add_space(6.0);
        // Layout.
        row(ui, "Layout", &mut |ui| {
            let r = egui::ComboBox::from_id_salt("base-layout").selected_text(tr(v.kind.label())).show_ui(ui, |ui| {
                for k in ViewKind::ALL {
                    if ui.selectable_label(v.kind == k, tr(k.label())).clicked() && v.kind != k {
                        out = Some(base.set_view_key(i, "type", Yaml::String(k.key().into())));
                    }
                }
            });
            r.response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ComboBox, true, "Layout"));
        });
        for o in layout_options(v.kind, &v) {
            match o {
                Opt::Choice(name, key, list) => row(ui, name, &mut |ui| {
                    let cur = v.opt_str(key);
                    let label = list.iter().find(|x| x.0 == cur).unwrap_or(&list[0]).1;
                    egui::ComboBox::from_id_salt(("base-opt", key)).selected_text(tr(label)).show_ui(ui, |ui| {
                        for (val, label) in list {
                            if ui.selectable_label(cur == *val, tr(label)).clicked() && cur != *val {
                                out = Some(base.set_view_key(i, key, if val.is_empty() { Yaml::Null } else { Yaml::String(val.to_string()) }));
                            }
                        }
                    });
                }),
                Opt::Slider(name, key, min, max, step, default) => row(ui, name, &mut |ui| {
                    let mut x = v.opt_num(key).map_or(default, |n| n as f32);
                    let r = ui.add(egui::Slider::new(&mut x, min..=max).step_by(step as f64));
                    if r.changed() {
                        let y = if step >= 1.0 { Yaml::Number((x.round() as i64).into()) } else { Yaml::Number((((x * 100.0).round() / 100.0) as f64).into()) };
                        out = Some(base.set_view_key(i, key, y));
                    }
                }),
                Opt::Toggle(name, key) => row(ui, name, &mut |ui| {
                    let mut on = v.opt_bool(key);
                    if super::settings::switch(ui, &mut on, p, name).clicked() {
                        out = Some(base.set_view_key(i, key, if on { Yaml::Bool(true) } else { Yaml::Null }));
                    }
                }),
                Opt::Text(name, key, default) => row(ui, name, &mut |ui| {
                    let mut t = v.raw.get(key).and_then(|x| x.as_str()).unwrap_or(default).to_string();
                    let r = ui.add(egui::TextEdit::singleline(&mut t).desired_width(120.0)).accessible_name(name);
                    if r.changed() {
                        out = Some(base.set_view_key(i, key, if t == default { Yaml::Null } else { Yaml::String(t) }));
                    }
                }),
                Opt::Property(name, key) => row(ui, name, &mut |ui| {
                    let cur = v.opt_str(key);
                    let label = if cur.is_empty() { tr("None") } else { base.title(&cur) };
                    egui::ComboBox::from_id_salt(("base-opt", key)).selected_text(label).show_ui(ui, |ui| {
                        if ui.selectable_label(cur.is_empty(), tr("None")).clicked() && !cur.is_empty() {
                            out = Some(base.set_view_key(i, key, Yaml::Null));
                        }
                        for k in keys.iter().filter(|k| *k == "file.file" || !k.starts_with("file.")) {
                            if ui.selectable_label(cur == *k, base.title(k)).clicked() {
                                out = Some(base.set_view_key(i, key, Yaml::String(k.clone())));
                            }
                        }
                    });
                }),
            }
        }
        ui.separator();
        for (name, key) in [("New item template file", "newItemTemplate"), ("New item folder", "newItemFolder")] {
            row(ui, name, &mut |ui| {
                let mut t = if key == "newItemFolder" { base.new_item_folder.clone() } else { base.new_item_template.clone() }.unwrap_or_default();
                let r = ui.add(egui::TextEdit::singleline(&mut t).desired_width(180.0)).accessible_name(name);
                if r.changed() {
                    out = Some(base.set_key(key, (!t.trim().is_empty()).then(|| Yaml::String(t.clone()))));
                }
            });
        }
        ui.separator();
        ui.horizontal(|ui| {
            if let Some(t) = view_actions(ui, base, st, i) {
                out = Some(t);
                st.name_buf = None;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button(tr("Done")).clicked() {
                    st.configure = false;
                }
            });
        });
    });
    if r.should_close() {
        st.configure = false;
    }
    if !st.configure {
        st.name_buf = None;
    }
    out
}

/// "Add formula" / "Edit formula...": a name and an expression.
fn formula_dialog(ctx: &egui::Context, p: &Palette, base: &mut Base, st: &mut State) -> Option<String> {
    let f = st.formula.as_mut()?;
    let mut out = None;
    let mut close = false;
    let taken = base.formula_text.iter().any(|(n, _)| *n == f.name.trim() && Some(n) != f.old.as_ref());
    let parsed = bases::parse_expr(&f.expr);
    let r = egui::Modal::new(egui::Id::unique("base-formula")).show(ctx, |ui| {
        ui.set_width(440.0);
        ui.label(RichText::new(tr(if f.old.is_some() { "Edit formula..." } else { "Add formula" }).trim_end_matches('.').to_string()).size(18.0).strong());
        ui.add_space(8.0);
        ui.label(RichText::new(tr("Display name")).color(p.text_muted).size(theme::UI_SMALL));
        ui.add(egui::TextEdit::singleline(&mut f.name).desired_width(f32::INFINITY)).accessible_name("Formula name");
        if taken {
            ui.label(RichText::new(tr("Another formula has this name.")).color(p.red).size(theme::UI_SMALL));
        }
        ui.add_space(6.0);
        ui.label(RichText::new(tr("Formula")).color(p.text_muted).size(theme::UI_SMALL));
        ui.add(egui::TextEdit::multiline(&mut f.expr).font(theme::mono(theme::UI_SMALL)).desired_rows(3).desired_width(f32::INFINITY)).accessible_name("Formula expression");
        if let Err(e) = &parsed
            && !f.expr.trim().is_empty()
        {
            ui.label(RichText::new(e).color(p.red).size(theme::UI_SMALL));
        }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if let Some(old) = f.old.clone()
                && ui.button(RichText::new(tr("Delete formula")).color(p.red)).clicked()
            {
                out = Some(base.set_formula(Some(&old), &old, None));
                close = true;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let ok = !f.name.trim().is_empty() && !taken && parsed.is_ok();
                if ui.add_enabled(ok, egui::Button::new(RichText::new(tr("Save")).color(egui::Color32::WHITE)).fill(p.accent)).clicked() {
                    out = Some(base.set_formula(f.old.as_deref(), f.name.trim(), Some(f.expr.trim())));
                    close = true;
                }
                if ui.button(tr("Cancel")).clicked() {
                    close = true;
                }
            });
        });
    });
    if close || r.should_close() {
        st.formula = None;
    }
    out
}

/// "Edit property...": its display name in this base.
fn property_dialog(ctx: &egui::Context, p: &Palette, base: &mut Base, st: &mut State) -> Option<String> {
    let (prop, buf) = st.prop_edit.as_mut()?;
    let mut out = None;
    let mut close = false;
    let r = egui::Modal::new(egui::Id::unique("base-property")).show(ctx, |ui| {
        ui.set_width(380.0);
        ui.label(RichText::new(europium::i18n::trf("Edit {{name}}", &[("name", prop)])).size(18.0).strong());
        ui.add_space(8.0);
        ui.label(RichText::new(tr("Display name")).color(p.text_muted).size(theme::UI_SMALL));
        let r = ui.add(egui::TextEdit::singleline(buf).hint_text(prop.clone()).desired_width(f32::INFINITY)).accessible_name("Property display name");
        let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        ui.add_space(8.0);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.add(egui::Button::new(RichText::new(tr("Save")).color(egui::Color32::WHITE)).fill(p.accent)).clicked() || enter {
                out = Some(base.set_display_name(prop, Some(buf.as_str())));
                close = true;
            }
            if ui.button(tr("Cancel")).clicked() {
                close = true;
            }
        });
    });
    if close || r.should_close() {
        st.prop_edit = None;
    }
    out
}

/// "Edit groups..." (which groups show, in what order) and "Choose
/// property" (what to group by).
fn groups_dialog(ctx: &egui::Context, p: &Palette, base: &mut Base, st: &mut State, v: &bases::View, all: &[Row], now: i64) -> Option<String> {
    let mut out = None;
    if st.choose_group {
        let keys = all_props(base, all);
        let r = egui::Modal::new(egui::Id::unique("base-choose-group")).show(ctx, |ui| {
            ui.set_width(300.0);
            ui.label(RichText::new(tr("Group by")).size(18.0).strong());
            ui.add_space(6.0);
            egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
                for k in &keys {
                    if ui.selectable_label(false, base.title(k)).clicked() {
                        out = Some(base.set_group_by(st.view, Some((k, true))));
                        st.choose_group = false;
                    }
                }
            });
        });
        if r.should_close() {
            st.choose_group = false;
        }
    }
    if st.edit_groups {
        let every: Vec<String> = base.all_groups(v, all, now).iter().map(bases::group_key).collect();
        let mut order: Vec<String> = v.group_order.clone().unwrap_or_else(|| every.clone());
        let mut changed = false;
        let r = egui::Modal::new(egui::Id::unique("base-edit-groups")).show(ctx, |ui| {
            ui.set_width(320.0);
            ui.label(RichText::new(tr("Edit groups...").trim_end_matches('.').to_string()).size(18.0).strong());
            ui.add_space(6.0);
            // Shown groups first, in order, then the rest.
            let mut list: Vec<String> = order.clone();
            list.extend(every.iter().filter(|g| !order.contains(g)).cloned());
            let mut swap = None;
            for (k, g) in list.iter().enumerate() {
                ui.horizontal(|ui| {
                    let mut on = order.contains(g);
                    let label = if g.is_empty() { tr("None") } else { g.clone() };
                    if ui.checkbox(&mut on, label).changed() {
                        if on {
                            order.push(g.clone());
                        } else {
                            order.retain(|x| x != g);
                        }
                        changed = true;
                    }
                    if order.contains(g) {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let pos = order.iter().position(|x| x == g).unwrap_or(0);
                            if pos + 1 < order.len() && icons::button_ex(ui, Icon::Named("arrow-down"), "Move down", p, icons::Btn::new(p).size(20.0, 20.0)).clicked() {
                                swap = Some((pos, pos + 1));
                            }
                            if pos > 0 && icons::button_ex(ui, Icon::Named("arrow-up"), "Move up", p, icons::Btn::new(p).size(20.0, 20.0)).clicked() {
                                swap = Some((pos, pos - 1));
                            }
                        });
                    }
                });
                let _ = k;
            }
            if let Some((a, b)) = swap {
                order.swap(a, b);
                changed = true;
            }
            ui.add_space(6.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button(tr("Done")).clicked() {
                    st.edit_groups = false;
                }
            });
        });
        if r.should_close() {
            st.edit_groups = false;
        }
        if changed {
            out = Some(base.set_group_order(st.view, Some(&order)));
        }
    }
    out
}

/// A menu button whose menu stays open while it is used (it holds fields
/// and checkboxes).
fn stay_open<'a>(label: RichText) -> egui::containers::menu::MenuButton<'a> {
    egui::containers::menu::MenuButton::new(label).config(egui::containers::menu::MenuConfig::new().close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside))
}

/// The rows of a base's current view as text: tab-separated, or CSV.
pub fn table_text(ws: &mut Workspace, path: &str, sep: char) -> Option<String> {
    let text = ws.buffer(path)?.text.clone();
    let mut base = Base::parse(&text).ok()?;
    let views = base.views();
    let v = &views[ws.base_views.get(path).copied().unwrap_or(0).min(views.len() - 1)];
    let now = jiff::Timestamp::now().as_millisecond();
    let (all, files) = all_rows(ws);
    base.files = Some(files);
    base.this = all.iter().find(|r| r.path == path).cloned();
    let cell = |s: String| {
        if sep == ',' && s.contains([',', '"', '\n']) {
            format!("\"{}\"", s.replace('"', "\"\""))
        } else {
            s.replace(['\t', '\n'], " ")
        }
    };
    let mut out = v.order.iter().map(|k| cell(base.title(k))).collect::<Vec<_>>().join(&sep.to_string());
    for (_, rs) in base.query(v, &all, now) {
        for r in rs {
            out.push('\n');
            let vals: Vec<String> = v
                .order
                .iter()
                .map(|k| match base.value(k, r, now) {
                    Val::Str(s) if bases::normalize(k) == "file.name" => paths::stem(&s).to_string(),
                    val => val.display(),
                })
                .map(cell)
                .collect();
            out.push_str(&vals.join(&sep.to_string()));
        }
    }
    Some(out)
}

fn export_csv(ws: &mut Workspace, path: &str) {
    let Some(csv) = table_text(ws, path, ',') else { return };
    let name = format!("{}.csv", paths::stem(path));
    if let Some(dest) = rfd::FileDialog::new().set_title(tr("Export CSV...").trim_end_matches('.')).set_file_name(&name).add_filter("CSV", &["csv"]).save_file()
        && let Err(e) = std::fs::write(&dest, csv)
    {
        ws.notice(format!("Could not export: {e}"));
    }
}

/// A new note that shows in view `v` (its folder and properties come from
/// the filters, or the base's new item settings), opened in a new tab
/// (`bases:add-item`); `group` puts it in a group: (property, value).
fn new_item(ws: &mut Workspace, base: &Base, v: &bases::View, group: Option<(String, String)>) {
    let (folder, mut ps) = base.new_item(v);
    if let Some((k, val)) = group
        && !k.starts_with("file.")
        && !k.starts_with("formula.")
    {
        let k = bases::normalize(&k);
        ps.retain(|(x, _)| !x.eq_ignore_ascii_case(&k));
        if !val.is_empty() {
            ps.push((k, PropValue::Text(val)));
        }
    }
    let folder = folder.filter(|f| ws.vault.is_folder(f)).unwrap_or_else(|| {
        let src = ws.active_file();
        ws.vault.new_file_parent(&ws.config.app.str("newFileLocation"), &ws.config.app.str("newFileFolderPath"), src.as_deref())
    });
    let stem = if folder.is_empty() { "Untitled".to_string() } else { format!("{folder}/Untitled") };
    let path = ws.vault.available_path(&stem, "md");
    let types = super::properties::types(ws);
    // The template file, as a path or a link.
    let body = base
        .new_item_template
        .as_deref()
        .map(|t| t.trim().trim_start_matches("[[").trim_end_matches("]]").to_string())
        .filter(|t| !t.is_empty())
        .and_then(|t| europium::index::first_linkpath_dest(&ws.vault, &t, "").or(Some(t)))
        .and_then(|f| ws.vault.read(&f).ok())
        .unwrap_or_default();
    let text = if ps.is_empty() {
        body
    } else {
        let mut merged = props::read(&body).unwrap_or_default();
        for (k, v) in ps {
            match merged.iter_mut().find(|(x, _)| x.eq_ignore_ascii_case(&k)) {
                Some(e) => e.1 = v,
                None => merged.push((k, v)),
            }
        }
        props::write(&body, &merged, &types)
    };
    match ws.vault.create(&path, &text) {
        Ok(()) => {
            ws.index.sync(&ws.vault);
            ws.open_path(&path, true, None);
        }
        Err(e) => ws.notice(format!("Could not create note: {e}")),
    }
}

/// Add an item to the base in the active tab (`bases:add-item`).
pub fn add_item(ws: &mut Workspace, path: &str) {
    let Some(text) = ws.buffer(path).map(|b| b.text.clone()) else { return };
    let Ok(base) = Base::parse(&text) else { return };
    let views = base.views();
    let v = views[ws.base_views.get(path).copied().unwrap_or(0).min(views.len() - 1)].clone();
    new_item(ws, &base, &v, None);
}

/// Add a table view to a base and show it (`bases:add-view`).
pub fn add_view(ws: &mut Workspace, path: &str) {
    let Some(text) = ws.buffer(path).map(|b| b.text.clone()) else { return };
    let Ok(mut base) = Base::parse(&text) else {
        ws.notice("This base has a mistake in it:");
        return;
    };
    let views = base.views();
    let n = if base.views.is_empty() { 1 } else { views.len() };
    let name = (1..).map(|k| if k == 1 { "Table".to_string() } else { format!("Table {k}") }).find(|nm| !views.iter().any(|w| w.name == *nm)).unwrap_or_default();
    let t = base.set_view_key(n, "name", name.into());
    if let Some(b) = ws.buffers.get_mut(path) {
        b.set_text(t);
        ws.save(path);
    }
    ws.base_views.insert(path.to_string(), n);
}

/// Write one property of a note (removing it when empty), and save.
fn set_prop(ws: &mut Workspace, file: &str, key: &str, value: &str) {
    let types = super::properties::types(ws);
    let Some(b) = ws.buffer(file) else { return };
    let mut ps = props::read(&b.text).unwrap_or_default();
    let old = ps.iter().position(|(k, _)| k.eq_ignore_ascii_case(key));
    if old.is_some_and(|i| matches!(ps[i].1, PropValue::Other(_))) {
        ws.notice("This property holds nested values, which can only be edited in the note.");
        return;
    }
    let is_list = old.is_some_and(|i| matches!(ps[i].1, PropValue::List(_))) || props::kind_of(key, &PropValue::Text(String::new()), &types).is_list();
    let v = if is_list { PropValue::List(value.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect()) } else { PropValue::Text(value.trim().to_string()) };
    match old {
        Some(i) => ps[i].1 = v,
        None if !value.trim().is_empty() => ps.push((key.to_string(), v)),
        None => return,
    }
    let text = props::write(&b.text, &ps, &types);
    b.set_text(text);
    ws.save(file);
}

fn link(ui: &mut Ui, p: &Palette, s: &str) -> egui::Response {
    ui.add(egui::Label::new(RichText::new(s).color(p.text_accent)).sense(Sense::click()).truncate()).on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn group_heading(ui: &mut Ui, p: &Palette, g: &Val, n: usize) {
    ui.add_space(12.0);
    ui.horizontal(|ui| {
        let label = if matches!(g, Val::Null) { tr("None") } else { g.display() };
        ui.label(RichText::new(label).strong().color(p.text_normal));
        ui.label(RichText::new(n.to_string()).color(p.text_faint).size(theme::UI_SMALL));
    });
    ui.add_space(4.0);
}

/// A column's width: being dragged, set by hand, or the default.
fn width(v: &bases::View, st: &State, k: &str) -> f32 {
    if let Some((rk, w)) = &st.resize
        && rk == k
    {
        return *w;
    }
    v.column_size(k).unwrap_or(if bases::normalize(k) == "file.name" { NAME_W } else { COL_W })
}

/// Rows are 1, 2, 4 or 8 lines tall ("Row height").
fn row_h(v: &bases::View) -> f32 {
    ROW_H
        * match v.opt_str("rowHeight").as_str() {
            "medium" => 2.0,
            "tall" => 4.0,
            "extra" => 8.0,
            _ => 1.0,
        }
}

/// The summary menu of column `k`: pick one, or remove it.
fn summary_menu(ui: &mut Ui, v: &bases::View, k: &str, out: &mut Option<(String, Option<String>)>) {
    let current = v.summaries.iter().find(|(c, _)| bases::normalize(c) == bases::normalize(k)).map(|x| x.1.clone());
    for name in bases::SUMMARIES {
        if ui.selectable_label(current.as_deref() == Some(name), tr(name)).clicked() {
            *out = Some((k.to_string(), Some(name.to_string())));
            ui.close();
        }
    }
    if current.is_some() {
        ui.separator();
        if ui.button(tr("Delete summary")).clicked() {
            *out = Some((k.to_string(), None));
            ui.close();
        }
    }
}

/// The summaries under a table, one per column that has one.
#[allow(clippy::too_many_arguments)]
fn summary_row(ui: &mut Ui, p: &Palette, base: &Base, v: &bases::View, st: &State, rows: &[&Row], now: i64, out: &mut Option<(String, Option<String>)>, embed: bool) {
    let total: f32 = v.order.iter().map(|k| width(v, st, k)).sum();
    let (rect, _) = ui.allocate_exact_size(vec2(total, ROW_H), Sense::hover());
    let mut x = rect.left();
    for k in &v.order {
        let cell = Rect::from_min_size(pos2(x, rect.top()), vec2(width(v, st, k), ROW_H));
        x += width(v, st, k);
        let Some((_, name)) = v.summaries.iter().find(|(c, _)| bases::normalize(c) == bases::normalize(k)) else { continue };
        let vals: Vec<Val> = rows.iter().map(|r| base.value(k, r, now)).collect();
        let value = base.summary(name, &vals).display();
        let painter = ui.painter();
        let g = painter.text(cell.right_center() - vec2(8.0, 0.0), egui::Align2::RIGHT_CENTER, &value, theme::body(theme::UI_SMALL), p.text_normal);
        painter.text(pos2(g.left() - 6.0, cell.center().y), egui::Align2::RIGHT_CENTER, tr(name), theme::body(theme::UI_SMALLER), p.text_faint);
        let resp = ui.interact(cell, ui.scope_id().with(("base-sum", k)), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Cell, true, format!("{} {name} {value}", base.title(k))));
        if !embed {
            egui::Popup::menu(&resp).show(|ui| summary_menu(ui, v, k, out));
        }
    }
    ui.painter().hline(rect.x_range(), rect.top(), Stroke::new(1.0, p.border));
}

/// The table's column headers: click to sort, drag an edge to resize, and
/// a menu of what can be done with the column.
fn header(ui: &mut Ui, p: &Palette, base: &mut Base, v: &bases::View, st: &mut State, a: &mut Asks, embed: bool) -> Option<String> {
    let mut out = None;
    let total: f32 = v.order.iter().map(|k| width(v, st, k)).sum();
    let (rect, _) = ui.allocate_exact_size(vec2(total, ROW_H), Sense::hover());
    let mut x = rect.left();
    for k in &v.order {
        let w = width(v, st, k);
        let r = Rect::from_min_size(pos2(x, rect.top()), vec2(w, ROW_H));
        x += w;
        let resp = ui.interact(r, ui.scope_id().with(("base-head", k)), Sense::click());
        if resp.hovered() {
            ui.painter().rect_filled(r, 0.0, p.hover);
        }
        let title = base.title(k);
        let tr_ = ui.painter().text(r.left_center() + vec2(8.0, 0.0), egui::Align2::LEFT_CENTER, &title, theme::body(theme::UI_SMALL), p.text_muted);
        let sorted = v.sort.first().filter(|(s, _)| s == k).map(|s| s.1);
        if let Some(asc) = sorted {
            let ar = Rect::from_center_size(pos2(tr_.right() + 10.0, r.center().y), vec2(12.0, 12.0));
            icons::paint(ui.painter(), ar, Icon::Named(if asc { "arrow-up" } else { "arrow-down" }), p.text_faint);
        }
        ui.painter().vline(r.right(), r.y_range(), Stroke::new(1.0, p.border));
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ColumnHeader, true, &title));
        if resp.clicked() {
            a.sort_by = Some(k.clone());
        }
        if embed {
            continue;
        }
        // The right edge resizes.
        let edge = Rect::from_center_size(r.right_center(), vec2(8.0, ROW_H));
        let er = ui.interact(edge, ui.scope_id().with(("base-head-edge", k)), Sense::drag()).on_hover_cursor(egui::CursorIcon::ResizeColumn).on_hover_text(tr("Drag to resize"));
        if er.dragged() {
            let cur = st.resize.as_ref().filter(|r| r.0 == *k).map_or(w, |r| r.1);
            st.resize = Some((k.clone(), (cur + er.drag_delta().x).max(60.0)));
        }
        if er.drag_stopped()
            && let Some((rk, nw)) = st.resize.take()
        {
            out = Some(base.set_column_size(st.view, &rk, Some(nw)));
        }
        resp.context_menu(|ui| {
            ui.set_min_width(200.0);
            // "→" where the font has it.
            let has = ui.ctx().fonts_mut(|f| f.has_glyph(&theme::body(theme::UI_SMALL), '→'));
            let arrow = |s: &str| if has { tr(s) } else { tr(s).replace('→', "->") };
            if ui.button(arrow("Sort A → Z")).clicked() {
                out = Some(base.set_sort(st.view, &[(k.clone(), true)]));
                ui.close();
            }
            if ui.button(arrow("Sort Z → A")).clicked() {
                out = Some(base.set_sort(st.view, &[(k.clone(), false)]));
                ui.close();
            }
            if v.sort.iter().any(|(s, _)| s == k) && ui.button(tr("Clear sort")).clicked() {
                let rest: Vec<(String, bool)> = v.sort.iter().filter(|(s, _)| s != k).cloned().collect();
                out = Some(base.set_sort(st.view, &rest));
                ui.close();
            }
            ui.separator();
            if ui.button(tr("Group by this property")).clicked() {
                out = Some(base.set_group_by(st.view, Some((k, true))));
                ui.close();
            }
            ui.menu_button(tr("Summarize..."), |ui| summary_menu(ui, v, k, &mut a.summary));
            ui.separator();
            ui.menu_button(tr("Resize column..."), |ui| {
                let mut nw = w;
                if ui.add(egui::DragValue::new(&mut nw).range(60.0..=1200.0).suffix(" px")).changed() {
                    out = Some(base.set_column_size(st.view, k, Some(nw)));
                }
            });
            if v.column_size(k).is_some() && ui.button(tr("Reset column size")).clicked() {
                out = Some(base.set_column_size(st.view, k, None));
                ui.close();
            }
            if let Some(name) = bases::normalize(k).strip_prefix("formula.") {
                if ui.button(tr("Edit formula...")).clicked() {
                    let expr = base.formula_text.iter().find(|f| f.0 == name).map(|f| f.1.clone()).unwrap_or_default();
                    st.formula = Some(FormulaEdit { old: Some(name.to_string()), name: name.to_string(), expr });
                    ui.close();
                }
            } else if ui.button(tr("Edit property...")).clicked() {
                st.prop_edit = Some((bases::normalize(k), base.display.get(&bases::normalize(k)).cloned().unwrap_or_default()));
                ui.close();
            }
            if ui.button(tr("Hide column")).clicked() {
                let order: Vec<String> = v.order.iter().filter(|o| *o != k).cloned().collect();
                out = Some(base.set_order(st.view, &order));
                ui.close();
            }
        });
    }
    ui.painter().hline(rect.x_range(), rect.bottom(), Stroke::new(1.0, p.border));
    out
}

#[allow(clippy::too_many_arguments)]
fn table_row(ui: &mut Ui, ws: &Workspace, p: &Palette, base: &Base, v: &bases::View, r: &Row, now: i64, sid: egui::Id, st: &mut State, a: &mut Asks) {
    let h = row_h(v);
    let tall = h > ROW_H;
    let total: f32 = v.order.iter().map(|k| width(v, st, k)).sum();
    let (rect, row_resp) = ui.allocate_exact_size(vec2(total, h), Sense::hover());
    if row_resp.hovered() {
        ui.painter().rect_filled(rect, 0.0, p.hover.gamma_multiply(0.5));
    }
    let mut x = rect.left();
    for k in &v.order {
        let cw = width(v, st, k);
        let cell = Rect::from_min_size(pos2(x, rect.top()), vec2(cw, h));
        x += cw;
        ui.painter().vline(cell.right(), cell.y_range(), Stroke::new(1.0, p.border));
        let key = bases::normalize(k);
        let inner = cell.shrink2(vec2(8.0, 4.0));
        let layout = if tall { egui::Layout::left_to_right(egui::Align::Min).with_main_wrap(true) } else { egui::Layout::left_to_right(egui::Align::Center) };
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(inner).layout(layout).id_salt(("cell", &r.path, k)));
        child.set_clip_rect(inner.intersect(ui.clip_rect()));
        if key == "file.name" {
            let resp = link(&mut child, p, paths::display_name(&r.path)).on_hover_text(&r.path);
            if resp.clicked() {
                a.open = Some(r.path.clone());
            }
            continue;
        }
        let editable = !key.starts_with("file.") && !key.starts_with("formula.") && paths::is_markdown(&r.path);
        let here = st.editing.as_ref().is_some_and(|(f, p)| *f == r.path && *p == key);
        if here {
            let te = egui::TextEdit::singleline(&mut st.buf).id(sid.with(("cell", &r.path, &key))).frame(egui::Frame::NONE).desired_width(inner.width());
            let out = child.add(te).accessible_name(format!("{} {}", paths::display_name(&r.path), base.title(k)));
            if !out.has_focus() && !out.gained_focus() {
                out.request_focus();
            }
            let enter = out.lost_focus() || child.input(|i| i.key_pressed(egui::Key::Enter));
            if child.input(|i| i.key_pressed(egui::Key::Escape)) {
                st.editing = None;
            } else if enter {
                a.commit = Some((r.path.clone(), key.clone(), st.buf.clone()));
                st.editing = None;
            }
            continue;
        }
        let val = base.value(k, r, now);
        match &val {
            Val::Bool(b) if editable => {
                let mut on = *b;
                if child.checkbox(&mut on, "").on_hover_text(base.title(k)).changed() {
                    a.commit = Some((r.path.clone(), key.clone(), on.to_string()));
                }
            }
            Val::List(items) => {
                for it in items {
                    pill(&mut child, p, &it.display());
                }
            }
            Val::Link(_) | Val::File(_) => {
                let to = match &val {
                    Val::Link(l) => l.path.clone().unwrap_or_else(|| l.target.clone()),
                    v => v.written(),
                };
                if link(&mut child, p, &val.display()).clicked() {
                    a.open = Some(to);
                }
            }
            Val::Url(u) => {
                if link(&mut child, p, u).clicked() {
                    a.url = Some(u.clone());
                }
            }
            Val::Num(_) => {
                child.with_layout(egui::Layout::right_to_left(if tall { egui::Align::Min } else { egui::Align::Center }), |ui| ui.label(RichText::new(val.display()).color(p.text_normal)));
            }
            _ if tall => {
                child.add(egui::Label::new(RichText::new(val.display()).color(p.text_normal)).wrap());
            }
            _ => {
                child.add(egui::Label::new(RichText::new(val.display()).color(p.text_normal)).truncate());
            }
        }
        if editable && !matches!(val, Val::Bool(_)) {
            let resp = ui.interact(cell, sid.with(("cell-hit", &r.path, &key)), Sense::click());
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Cell, true, format!("{} {}", paths::display_name(&r.path), base.title(k))));
            if resp.clicked() {
                st.editing = Some((r.path.clone(), key.clone()));
                st.buf = match ws.index.notes().find(|(f, _)| **f == r.path).and_then(|(_, m)| m.parsed.frontmatter.as_ref()?.get(&key).cloned()) {
                    Some(PropValue::List(v)) => v.join(", "),
                    Some(PropValue::Text(s) | PropValue::Other(s)) => s,
                    None => String::new(),
                };
            }
        }
    }
    ui.painter().hline(rect.x_range(), rect.bottom(), Stroke::new(1.0, p.border));
}

fn pill(ui: &mut Ui, p: &Palette, s: &str) {
    egui::Frame::NONE.fill(p.bg_secondary_alt).corner_radius(10.0).inner_margin(egui::Margin::symmetric(8, 1)).show(ui, |ui| {
        ui.label(RichText::new(s).size(theme::UI_SMALL).color(p.text_normal));
    });
}

/// The list layout: markers, and properties after the name or below it.
fn list(ui: &mut Ui, p: &Palette, base: &Base, v: &bases::View, groups: &[(Val, Vec<&Row>)], now: i64, open: &mut Option<String>) {
    let markers = match v.opt_str("markers").as_str() {
        "number" => "number",
        "none" => "none",
        _ => "bullet",
    };
    let indent = v.opt_bool("indentProperties");
    let sep = v.raw.get("separator").and_then(|s| s.as_str()).unwrap_or(", ").to_string();
    for (g, rows) in groups {
        if v.group_by.is_some() {
            group_heading(ui, p, g, rows.len());
        }
        for (n, r) in rows.iter().enumerate() {
            let vals: Vec<(String, String)> = v
                .order
                .iter()
                .filter(|k| bases::normalize(k) != "file.name")
                .filter_map(|k| {
                    let val = base.value(k, r, now);
                    (!matches!(val, Val::Null)).then(|| (base.title(k), val.display()))
                })
                .collect();
            ui.horizontal(|ui| {
                match markers {
                    "number" => ui.label(RichText::new(format!("{}.", n + 1)).color(p.text_muted)),
                    "none" => ui.label(""),
                    _ => ui.label(RichText::new("•").color(p.text_muted)),
                };
                if link(ui, p, paths::display_name(&r.path)).clicked() {
                    *open = Some(r.path.clone());
                }
                if !indent && !vals.is_empty() {
                    let line = vals.iter().map(|v| v.1.clone()).collect::<Vec<_>>().join(&sep);
                    ui.add(egui::Label::new(RichText::new(line).color(p.text_muted)).truncate());
                }
            });
            if indent {
                for (k, val) in vals {
                    ui.horizontal(|ui| {
                        ui.add_space(28.0);
                        ui.label(RichText::new(k).color(p.text_faint).size(theme::UI_SMALL));
                        ui.label(RichText::new(val).color(p.text_muted));
                    });
                }
            }
        }
    }
}

/// The kanban layout: a column per group, cards that move between them
/// (changing the grouped property), and the column menu.
#[allow(clippy::too_many_arguments)]
fn kanban(ui: &mut Ui, ws: &Workspace, p: &Palette, base: &mut Base, v: &bases::View, groups: &[(Val, Vec<&Row>)], now: i64, st: &mut State, a: &mut Asks, embed: bool) -> Option<String> {
    let mut out = None;
    let placeholder = |ui: &mut Ui, title: &str, text: &str, action: &str| -> bool {
        let mut clicked = false;
        ui.vertical_centered(|ui| {
            ui.add_space(60.0);
            ui.label(RichText::new(tr(title)).strong().size(16.0).color(p.text_normal));
            ui.label(RichText::new(tr(text)).color(p.text_muted));
            ui.add_space(8.0);
            clicked = !embed && ui.button(tr(action)).clicked();
        });
        clicked
    };
    let Some((prop, _)) = v.group_by.clone() else {
        if placeholder(ui, "Add columns", "Pick the property that makes the columns.", "Choose property") {
            st.choose_group = true;
        }
        return None;
    };
    if v.group_order.is_some() && groups.is_empty() {
        if placeholder(ui, "No columns", "Pick which columns to show.", "Edit groups...") {
            st.edit_groups = true;
        }
        return None;
    }
    let cw = v.opt_num("columnWidth").filter(|n| *n > 0.0).unwrap_or(280.0) as f32;
    let ratio = v.opt_num("imageAspectRatio").filter(|n| *n > 0.0).unwrap_or(0.5) as f32;
    let movable = !embed && !prop.starts_with("file.") && !prop.starts_with("formula.");
    let shown: Vec<String> = groups.iter().map(|g| bases::group_key(&g.0)).collect();
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing = vec2(12.0, 8.0);
        for (g, rows) in groups {
            let key = bases::group_key(g);
            let frame = egui::Frame::NONE.fill(p.bg_secondary).corner_radius(8.0).inner_margin(8.0);
            let (resp, dropped) = ui.dnd_drop_zone::<String, _>(frame, |ui| ui.vertical(|ui| {
                ui.set_width(cw - 16.0);
                ui.set_min_height(120.0);
                let head = ui
                    .horizontal(|ui| {
                        ui.set_width(cw - 16.0);
                        let label = if matches!(g, Val::Null) { tr("None") } else { g.display() };
                        ui.label(RichText::new(label).strong().color(p.text_normal));
                        ui.label(RichText::new(rows.len().to_string()).color(p.text_faint).size(theme::UI_SMALL));
                    })
                    .response;
                let head = ui.interact(head.rect, ui.scope_id().with(("kanban-head", &key)), Sense::click());
                head.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Group, true, format!("Column {}", if key.is_empty() { tr("None") } else { key.clone() })));
                ui.add_space(4.0);
                for r in rows {
                    if movable {
                        let id = ui.scope_id().with(("kanban-card", &r.path));
                        ui.dnd_drag_source(id, r.path.clone(), |ui| card(ui, ws, p, base, v, r, now, cw - 16.0, ratio, &mut a.open));
                    } else {
                        card(ui, ws, p, base, v, r, now, cw - 16.0, ratio, &mut a.open);
                    }
                }
                if !embed && ui.button(RichText::new(format!("+ {}", tr("New"))).color(p.text_muted)).on_hover_text(tr("Add item")).clicked() {
                    a.new_in_group = Some((prop.clone(), key.clone()));
                }
                head
            }).inner);
            let col = resp.inner;
            if let Some(file) = dropped
                && movable
            {
                a.commit = Some(((*file).clone(), bases::normalize(&prop), key.clone()));
            }
            if !embed {
                col.context_menu(|ui| {
                    if ui.button(tr("Add item")).clicked() {
                        a.new_in_group = Some((prop.clone(), key.clone()));
                        ui.close();
                    }
                    ui.separator();
                    if ui.button(tr("Hide column")).clicked() {
                        let rest: Vec<String> = shown.iter().filter(|k| **k != key).cloned().collect();
                        out = Some(base.set_group_order(st.view, Some(&rest)));
                        ui.close();
                    }
                    if ui.button(tr("Edit groups...")).clicked() {
                        st.edit_groups = true;
                        ui.close();
                    }
                });
            }
        }
    });
    out
}

/// A picture filling `r`: cropped to cover it, or whole inside it.
fn cover(ui: &Ui, uri: &str, r: Rect, contain: bool, round: egui::CornerRadius) {
    let tex = match ui.ctx().try_load_texture(uri, egui::TextureOptions::LINEAR, egui::SizeHint::default()) {
        Ok(egui::load::TexturePoll::Ready { texture }) => texture,
        Ok(_) => {
            ui.ctx().request_repaint();
            return;
        }
        Err(_) => return,
    };
    let isz = tex.size;
    if isz.x <= 0.0 || isz.y <= 0.0 {
        return;
    }
    let full = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    if contain {
        let k = (r.width() / isz.x).min(r.height() / isz.y);
        egui::Image::from_texture(egui::load::SizedTexture::new(tex.id, isz)).uv(full).paint_at(ui, Rect::from_center_size(r.center(), isz * k));
    } else {
        let k = (r.width() / isz.x).max(r.height() / isz.y);
        let shown = r.size() / (isz * k);
        egui::Image::from_texture(egui::load::SizedTexture::new(tex.id, isz)).uv(Rect::from_center_size(pos2(0.5, 0.5), shown)).corner_radius(round).paint_at(ui, r);
    }
}

#[allow(clippy::too_many_arguments)]
fn card(ui: &mut Ui, ws: &Workspace, p: &Palette, base: &Base, v: &bases::View, r: &Row, now: i64, w: f32, ratio: f32, open: &mut Option<String>) {
    let contain = v.opt_str("imageFit") == "contain";
    let src = v.image.as_ref().and_then(|k| match base.value(k, r, now) {
        Val::Null => None,
        val => {
            let s = val.written();
            let s = s.trim_start_matches("![[").trim_start_matches("[[").trim_end_matches("]]").to_string();
            if s.starts_with("http") { Some(s) } else { europium::index::first_linkpath_dest(&ws.vault, &s, &r.path).map(|f| paths::file_uri(&ws.vault.abs(&f))) }
        }
    });
    let round = egui::CornerRadius { nw: 8, ne: 8, sw: 0, se: 0 };
    let resp = egui::Frame::NONE
        .fill(p.bg_primary)
        .stroke(Stroke::new(1.0, p.border))
        .corner_radius(8.0)
        .show(ui, |ui| {
            ui.set_width(w);
            ui.vertical(|ui| {
                if v.image.is_some() {
                    let (rr, _) = ui.allocate_exact_size(vec2(w, (w * ratio).round()), Sense::hover());
                    ui.painter().rect_filled(rr, round, p.bg_secondary);
                    if let Some(uri) = &src {
                        cover(ui, uri, rr, contain, round);
                    }
                }
                egui::Frame::NONE.inner_margin(egui::Margin::symmetric(12, 10)).show(ui, |ui| {
                    ui.set_width(w - 24.0);
                    ui.spacing_mut().item_spacing = vec2(8.0, 2.0);
                    ui.add(egui::Label::new(RichText::new(paths::display_name(&r.path)).strong().color(p.text_normal)).truncate());
                    for k in v.order.iter().filter(|k| bases::normalize(k) != "file.name") {
                        let val = base.value(k, r, now);
                        if matches!(val, Val::Null) {
                            continue;
                        }
                        ui.label(RichText::new(base.title(k)).size(theme::UI_SMALLER).color(p.text_faint));
                        ui.add(egui::Label::new(RichText::new(val.display()).size(theme::UI_SMALL).color(p.text_muted)).truncate());
                    }
                });
            });
        })
        .response;
    let resp = ui.interact(resp.rect, ui.scope_id().with(("base-card", &r.path)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    if resp.hovered() {
        ui.painter().rect_stroke(resp.rect, 8.0, Stroke::new(1.0, p.border_hover), egui::StrokeKind::Inside);
    }
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Card {}", paths::display_name(&r.path))));
    if resp.clicked() {
        *open = Some(r.path.clone());
    }
}
