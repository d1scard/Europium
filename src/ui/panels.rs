//! Sidebar views: search, bookmarks, backlinks, outgoing links, tags, outline.

use europium::i18n::tr;
use super::icons::{self, Icon};
use super::theme::{self, Palette};
use super::{Action, Jump, LeftView, RightView, Workspace, explorer, modals, results};
use europium::search::{self, Doc, FileResult};
use europium::{links, paths};
use egui::{RichText, Sense, Ui};
use std::collections::BTreeSet;

#[derive(Default)]
pub struct SearchState {
    pub query: String,
    pub results: Vec<FileResult>,
    pub dirty: bool,
    pub focus: bool,
    collapsed: BTreeSet<String>,
    vault_version: u64,
}

pub fn left_body(ui: &mut Ui, ws: &mut Workspace, p: &Palette) {
    match ws.left_view {
        LeftView::Files => explorer::show(ui, ws, p),
        LeftView::Search => search_view(ui, ws, p),
        LeftView::Bookmarks => bookmarks_view(ui, ws, p),
    }
}

pub fn right_body(ui: &mut Ui, ws: &mut Workspace, p: &Palette) {
    match ws.right_view {
        RightView::Backlinks => return backlinks_view(ui, ws, p),
        RightView::Tags => return tags_view(ui, ws, p),
        RightView::Properties => return properties_view(ui, ws, p),
        RightView::FileProperties => return file_properties_view(ui, ws, p),
        RightView::Outline => return outline_view(ui, ws, p),
        RightView::Footnotes => return footnotes_view(ui, ws, p),
        RightView::Outgoing => {}
    }
    egui::ScrollArea::vertical().id_salt("right-pane").auto_shrink([false; 2]).show(ui, |ui| {
        ui.add_space(4.0);
        if ws.right_view == RightView::Outgoing {
            outgoing_view(ui, ws, p);
        }
    });
}

/// "File properties": the active note's properties, editable.
fn file_properties_view(ui: &mut Ui, ws: &mut Workspace, p: &Palette) {
    let Some(f) = ws.active_file().filter(|f| europium::paths::is_markdown(f)) else {
        ui.add_space(12.0);
        ui.vertical_centered(|ui| ui.label(egui::RichText::new(europium::i18n::tr("No file is open.")).color(p.text_muted)));
        return;
    };
    let Some(text) = ws.buffer(&f).map(|b| b.text.clone()) else { return };
    egui::ScrollArea::vertical().id_salt("file-properties").auto_shrink([false; 2]).show(ui, |ui| {
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.add_space(12.0);
            ui.vertical(|ui| {
                ui.set_width(ui.available_width() - 12.0);
                if let Some(new) = super::properties::block_in(ui, ws, p, &f, &text, "sidebar:")
                    && let Some(b) = ws.buffers.get_mut(&f)
                {
                    b.set_text(new);
                }
            });
        });
    });
}

/// "All properties": every frontmatter key in the vault with its use count.
fn properties_view(ui: &mut Ui, ws: &mut Workspace, p: &Palette) {
    let oid = egui::Id::unique("props-opts");
    let (mut sort, mut filter): (u8, Option<String>) = ui.data(|d| d.get_temp(oid)).unwrap_or_default();
    ui.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);
    let rs = results::nav_bar(ui, p, "props", &[(Icon::SortAsc, "Change sort order", false), (Icon::Search, "Show search filter", filter.is_some())]);
    egui::Popup::menu(&rs[0]).show(|ui| {
        for (i, l) in ["Frequency (high to low)", "Frequency (low to high)", "Name (A to Z)", "Name (Z to A)"].iter().enumerate() {
            if ui.radio(sort == i as u8, *l).clicked() {
                sort = i as u8;
                ui.close();
            }
        }
    });
    if rs[1].clicked() {
        filter = if filter.is_some() { None } else { Some(String::new()) };
    }
    if let Some(f) = &mut filter {
        results::filter_box(ui, p, egui::Id::unique("props-filter"), f);
    }
    // Counts and the type each key is used with; the built-in keys are
    // always listed, as in the original.
    let mut counts: std::collections::BTreeMap<String, (usize, bool)> = Default::default();
    for k in ["aliases", "tags", "cssclasses"] {
        counts.insert(k.into(), (0, true));
    }
    for (_, meta) in ws.index.notes() {
        if let Some(fm) = &meta.parsed.frontmatter {
            for (k, v) in &fm.props {
                let e = counts.entry(k.clone()).or_insert((0, false));
                e.0 += 1;
                e.1 |= matches!(v, links::PropValue::List(_));
            }
        }
    }
    let q = filter.as_deref().unwrap_or("").to_lowercase();
    let mut rows: Vec<(String, usize, bool)> = counts.into_iter().filter(|(k, _)| q.is_empty() || k.to_lowercase().contains(&q)).map(|(k, (n, l))| (k, n, l)).collect();
    match sort {
        1 => rows.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.to_lowercase().cmp(&b.0.to_lowercase()))),
        2 => rows.sort_by_key(|a| a.0.to_lowercase()),
        3 => rows.sort_by_key(|a| std::cmp::Reverse(a.0.to_lowercase())),
        _ => rows.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.to_lowercase().cmp(&b.0.to_lowercase()))),
    }
    egui::ScrollArea::vertical().id_salt("props-scroll").auto_shrink([false; 2]).show(ui, |ui| {
        ui.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);
        ui.add_space(4.0);
        for (k, n, list) in rows {
            let icon = match k.as_str() {
                "aliases" => "forward",
                "tags" => "tags",
                "cssclasses" => "list",
                _ if list => "list",
                _ => "text",
            };
            let (r, _) = results::tree_row(ui, p, egui::Id::unique(("prop", k.as_str())), results::TreeRow { depth: 0, open: None, icon: Some(Icon::Named(icon)), text: &k, count: Some(n), active: false });
            if r.clicked() {
                ws.actions.push(Action::Search(format!("[{k}]")));
            }
        }
        ui.add_space(32.0);
    });
    ui.data_mut(|d| d.insert_temp(oid, (sort, filter)));
}

// ---- search -------------------------------------------------------------

fn vault_version(ws: &Workspace) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for e in ws.vault.files() {
        e.path.hash(&mut h);
        e.mtime.hash(&mut h);
    }
    h.finish()
}

fn run_search(ws: &mut Workspace, case: bool) {
    ws.search.results = match search::parse_query_case(&ws.search.query, case) {
        None => vec![],
        Some(node) => {
            let files: Vec<(String, String, Vec<String>)> = ws
                .vault
                .files()
                .filter(|e| paths::is_supported_extension(paths::extension(&e.path)) && !ws.config.is_excluded(&e.path))
                .map(|e| {
                    let p = e.path.clone();
                    if paths::is_markdown(&p) {
                        let tags = ws.index.note(&p).map(|m| m.parsed.all_tags()).unwrap_or_default();
                        let text = ws.index.content(&p).unwrap_or("").to_string();
                        return (p, text, tags);
                    }
                    let text = if p.ends_with(".canvas") { ws.vault.read(&p).unwrap_or_default() } else { String::new() };
                    (p, text, vec![])
                })
                .collect();
            let docs = files.iter().map(|(p, c, t)| Doc { path: p, content: c, tags: t });
            search::search(&node, docs, 50)
        }
    };
}

/// Plain words of a query, for highlighting file names.
fn query_words(q: &str) -> Vec<String> {
    q.split_whitespace()
        .filter(|w| !w.starts_with('-') && !w.contains(':') && !w.eq_ignore_ascii_case("or"))
        .map(|w| w.trim_matches(|c| c == '"' || c == '(' || c == ')').to_lowercase())
        .filter(|w| !w.is_empty())
        .collect()
}

fn word_ranges(text: &str, words: &[String]) -> Vec<std::ops::Range<usize>> {
    let lower = text.to_lowercase();
    if lower.len() != text.len() {
        return vec![];
    }
    let mut v: Vec<std::ops::Range<usize>> = vec![];
    for w in words {
        let mut from = 0;
        while let Some(k) = lower[from..].find(w.as_str()) {
            v.push(from + k..from + k + w.len());
            from += k + w.len();
        }
    }
    v.sort_by_key(|r| r.start);
    v.dedup_by(|b, a| b.start < a.end);
    v
}

#[derive(Clone, Default)]
struct SearchOpts {
    match_case: bool,
    sort: u8,
    collapse_all: bool,
    more_context: bool,
}

/// "Search options": the operators, offered while the search box is focused
/// at the start of a term. Picking one inserts it (inside `()` when it
/// takes a group).
fn search_options(ui: &mut Ui, ws: &mut Workspace, p: &Palette, input: &egui::Response, inp: egui::Rect) {
    const OPS: [(&str, &str, &str); 6] = [
        ("path:", "path:", "part of the file’s path"),
        ("file:", "file:", "match file name"),
        ("tag:", "tag:", "search for tags"),
        ("line:", "line:()", "words on one line"),
        ("section:", "section:()", "words under one heading"),
        ("[property]", "[]", "match property"),
    ];
    let hid = egui::Id::unique("search-options-rect");
    let last: Option<egui::Rect> = ui.data(|d| d.get_temp(hid));
    let pointer = ui.input(|i| i.pointer.interact_pos().or(i.pointer.hover_pos()));
    let over = last.is_some_and(|r| pointer.is_some_and(|pt| r.contains(pt)));
    let q = &ws.search.query;
    let at_term = q.is_empty() || q.ends_with(' ');
    if !((input.has_focus() || over) && at_term) {
        ui.data_mut(|d| d.remove::<egui::Rect>(hid));
        return;
    }
    let mut picked = None;
    let area = egui::Area::new(egui::Id::unique("search-options")).order(egui::Order::Foreground).fixed_pos(inp.left_bottom() + egui::vec2(0.0, 4.0)).show(ui.ctx(), |ui| {
        egui::Frame::new().fill(p.bg_primary).stroke(egui::Stroke::new(1.0, p.border_hover)).corner_radius(8).inner_margin(egui::Margin::same(4)).show(ui, |ui| {
            ui.set_width(inp.width().max(220.0));
            ui.label(RichText::new(tr("Search options")).color(p.text_muted).size(theme::UI_SMALLER));
            for (name, token, info) in OPS {
                let r = ui.add(egui::Button::new(egui::text::LayoutJob::default()).frame(false).min_size(egui::vec2(ui.available_width(), 24.0)));
                let r = r.on_hover_cursor(egui::CursorIcon::PointingHand);
                if r.hovered() {
                    ui.painter().rect_filled(r.rect, 4.0, p.hover);
                }
                let g = ui.painter().layout_no_wrap(name.to_string(), theme::body(13.0), p.text_normal);
                let w = g.size().x;
                ui.painter().galley(r.rect.left_top() + egui::vec2(8.0, 4.0), g, p.text_normal);
                let g = ui.painter().layout_no_wrap(tr(info), theme::body(12.0), p.text_faint);
                ui.painter().galley(r.rect.left_top() + egui::vec2(16.0 + w, 5.0), g, p.text_faint);
                r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
                if r.clicked() {
                    picked = Some(token);
                }
            }
        });
    });
    ui.data_mut(|d| d.insert_temp(hid, area.response.rect));
    if let Some(t) = picked {
        ws.search.query.push_str(t);
        ws.search.dirty = true;
        // The cursor goes inside `()` / `[]`.
        let id = egui::Id::unique("search-input");
        let mut st = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
        let n = ws.search.query.chars().count() - usize::from(t.ends_with(')') || t.ends_with(']'));
        st.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(n))));
        st.store(ui.ctx(), id);
        ui.memory_mut(|m| m.request_focus(id));
    }
}

fn search_view(ui: &mut Ui, ws: &mut Workspace, p: &Palette) {
    let oid = egui::Id::unique("search-opts");
    let mut o: SearchOpts = ui.data(|d| d.get_temp(oid)).unwrap_or_default();
    ui.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);
    // Search row: input with "Match case" and clear buttons, then the
    // search-settings button.
    let (row, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 50.0), Sense::hover());
    let inp = egui::Rect::from_min_size(row.min + egui::vec2(12.0, 12.0), egui::vec2(row.width() - 56.0, 30.0));
    ui.painter().rect_filled(inp, 5.0, p.form_field);
    icons::paint(ui.painter(), egui::Rect::from_min_size(egui::pos2(inp.left() + 8.0, inp.center().y - 8.0), egui::vec2(16.0, 16.0)), Icon::Search, p.text_muted);
    let has_text = !ws.search.query.is_empty();
    let te = egui::TextEdit::singleline(&mut ws.search.query)
        .id(egui::Id::unique("search-input"))
        .frame(egui::Frame::NONE)
        .font(theme::body(13.0))
        .hint_text(RichText::new(tr("Search...")).color(p.text_faint))
        .align(egui::Align2::LEFT_CENTER);
    let r = ui
        .new_child(egui::UiBuilder::new().max_rect(egui::Rect::from_min_max(egui::pos2(inp.left() + 30.0, inp.top() + 4.0), egui::pos2(inp.right() - 62.0, inp.bottom() - 4.0))))
        .add_sized(egui::vec2(inp.width() - 92.0, 22.0), te)
        .accessible_name("Search");
    let border = if r.has_focus() { p.border_hover } else { p.border };
    ui.painter().rect_stroke(inp, 5.0, egui::Stroke::new(1.0, border), egui::StrokeKind::Inside);
    if r.has_focus() {
        ui.painter().rect_stroke(inp.expand(1.0), 6.0, egui::Stroke::new(2.0, p.accent.gamma_multiply(0.35)), egui::StrokeKind::Outside);
    }
    if ws.search.focus {
        r.request_focus();
        ws.search.focus = false;
    }
    if r.changed() {
        ws.search.dirty = true;
    }
    search_options(ui, ws, p, &r, inp);
    let aa = egui::Rect::from_min_size(egui::pos2(inp.right() - 56.0, inp.top() + 5.0), egui::vec2(24.0, 20.0));
    let aresp = ui.interact(aa, egui::Id::unique("search-case"), Sense::click()).on_hover_text(tr("Match case"));
    icons::paint_button(ui, &aresp, aa, Icon::Named("case-sensitive"), p, icons::Btn::new(p).on(p.form_field).active(o.match_case));
    if aresp.clicked() {
        o.match_case = !o.match_case;
        ws.search.dirty = true;
    }
    if has_text {
        let cl = egui::Rect::from_min_size(egui::pos2(inp.right() - 30.0, inp.top()), egui::vec2(28.0, 30.0));
        let cresp = ui.interact(cl, egui::Id::unique("search-clear"), Sense::click()).on_hover_text(tr("Clear search"));
        let c = if cresp.hovered() { p.text_normal } else { p.text_muted };
        let cc = cl.center();
        ui.painter().circle_filled(cc, 7.0, c);
        let d = 2.6;
        let st = egui::Stroke::new(1.6, p.form_field);
        ui.painter().line_segment([cc + egui::vec2(-d, -d), cc + egui::vec2(d, d)], st);
        ui.painter().line_segment([cc + egui::vec2(-d, d), cc + egui::vec2(d, -d)], st);
        if cresp.clicked() {
            ws.search.query.clear();
            ws.search.dirty = true;
        }
    }
    let sb = egui::Rect::from_min_size(egui::pos2(inp.right() + 4.0, inp.top() + 3.0), egui::vec2(28.0, 24.0));
    let sresp = ui.interact(sb, egui::Id::unique("search-settings"), Sense::click()).on_hover_text(tr("Search settings"));
    icons::paint_button(ui, &sresp, sb, Icon::Named("sliders-horizontal"), p, icons::Btn::new(p));
    egui::Popup::menu(&sresp).show(|ui| {
        ui.checkbox(&mut o.collapse_all, tr("Collapse results"));
        ui.checkbox(&mut o.more_context, tr("Show more context"));
    });

    let ver = vault_version(ws);
    let case_key = o.match_case;
    let cid = egui::Id::unique("search-case-applied");
    let applied: bool = ui.data(|d| d.get_temp(cid)).unwrap_or(false);
    if ws.search.dirty || ver != ws.search.vault_version || applied != case_key {
        ws.search.dirty = false;
        ws.search.vault_version = ver;
        ui.data_mut(|d| d.insert_temp(cid, case_key));
        run_search(ws, o.match_case);
    }
    if ws.search.query.trim().is_empty() {
        ui.data_mut(|d| d.insert_temp(oid, o));
        return;
    }
    // "N results" and the sort dropdown.
    // Each highlighted occurrence counts, plus a file-name hit.
    let words = query_words(&ws.search.query);
    let hits = |r: &search::FileResult| r.lines.iter().map(|l| l.ranges.len().max(1)).sum::<usize>();
    let total: usize = ws.search.results.iter().map(|r| hits(r) + usize::from(!word_ranges(paths::display_name(&r.path), &words).is_empty())).sum();
    let (info, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 33.0), Sense::hover());
    let label = format!("{total} result{}", if total == 1 { "" } else { "s" });
    let g = ui.painter().layout_no_wrap(label, theme::body(12.0), p.text_muted);
    let cr = egui::Rect::from_min_size(egui::pos2(info.left() + 12.0, info.top()), egui::vec2(g.size().x + 12.0 + 17.0, 23.6));
    let cresp = ui.interact(cr, egui::Id::unique("search-count"), Sense::click());
    if cresp.hovered() {
        ui.painter().rect_filled(cr, 4.0, icons::over(p.bg_secondary, p.hover));
    }
    let gw = g.size().x;
    theme::paint_line(ui.painter(), g, cr.left() + 6.0, cr.top() + 4.0, 15.6, p.text_muted);
    let dot = egui::pos2(cr.left() + 6.0 + gw + 6.0 + 5.5, cr.center().y);
    ui.painter().circle_filled(dot, 5.5, p.text_muted);
    for dx in [-2.5, 0.0, 2.5] {
        ui.painter().circle_filled(dot + egui::vec2(dx, 0.0), 0.9, p.bg_secondary);
    }
    egui::Popup::menu(&cresp).show(|ui| {
        if ui.button(tr("Bookmark search...")).clicked() {
            ws.actions.push(Action::BookmarkDialog(europium::bookmarks::search_item(ws.search.query.trim())));
            ui.close();
        }
        if ui.button(tr("Copy search results")).clicked() {
            let list: Vec<String> = ws.search.results.iter().map(|r| format!("[[{}]]", paths::stem(&r.path))).collect();
            ui.ctx().copy_text(list.join("\n"));
            ui.close();
        }
    });
    let sort_label = RESULT_SORTS[o.sort as usize];
    let sg = ui.painter().layout_no_wrap(sort_label.to_string(), theme::body(12.0), p.text_muted);
    let sw = sg.size().x + 9.6 + 28.8;
    let sr = egui::Rect::from_min_size(egui::pos2(info.right() - 12.0 - sw, info.top()), egui::vec2(sw, 24.0));
    let sresp = ui.interact(sr, egui::Id::unique("search-sort"), Sense::click());
    if sresp.hovered() {
        ui.painter().rect_filled(sr, 5.0, icons::over(p.bg_secondary, p.hover));
    }
    theme::paint_line(ui.painter(), sg, sr.left() + 9.6, sr.top() + 4.2, 15.6, p.text_muted);
    icons::paint(ui.painter(), egui::Rect::from_min_size(egui::pos2(sr.right() - 8.0 - 13.0, sr.center().y - 6.5), egui::vec2(13.0, 13.0)), Icon::ChevronsUpDown, p.text_muted);
    egui::Popup::menu(&sresp).show(|ui| {
        for (i, l) in RESULT_SORTS.iter().enumerate() {
            if ui.radio(o.sort == i as u8, *l).clicked() {
                o.sort = i as u8;
                ui.close();
            }
        }
    });
    ui.painter().hline(info.left()..=info.right(), info.bottom() - 0.5, egui::Stroke::new(1.0, p.border));

    let mut order: Vec<usize> = (0..ws.search.results.len()).collect();
    {
        let mut paths_: Vec<String> = ws.search.results.iter().map(|r| r.path.clone()).collect();
        sort_sources(ws, &mut paths_, o.sort);
        order.sort_by_key(|i| paths_.iter().position(|x| *x == ws.search.results[*i].path));
    }
    egui::ScrollArea::vertical().id_salt("search-results").auto_shrink([false; 2]).show(ui, |ui| {
        ui.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);
        ui.add_space(12.0);
        let results = ws.search.results.clone();
        for i in order {
            let r = &results[i];
            let name = paths::display_name(&r.path);
            let open = !o.collapse_all && !ws.search.collapsed.contains(&r.path);
            let fid = egui::Id::unique(("search-file", r.path.as_str()));
            let resp = results::file_title_ex(ui, p, fid, name, &word_ranges(name, &words), Some(hits(r)), open, 12.0).on_hover_text(&r.path);
            if resp.hovered() {
                super::preview::hovering(ui, ws, "search", &r.path, "", resp.rect);
            }
            if resp.clicked() {
                if open {
                    ws.search.collapsed.insert(r.path.clone());
                } else {
                    ws.search.collapsed.remove(&r.path);
                    o.collapse_all = false;
                }
            }
            if !open || r.lines.is_empty() {
                continue;
            }
            let text = if o.more_context { ws.index.content(&r.path).unwrap_or("").to_string() } else { String::new() };
            let shown: Vec<(String, Vec<std::ops::Range<usize>>)> = r
                .lines
                .iter()
                .map(|m| {
                    if o.more_context && !text.is_empty() {
                        let (first, ctx) = context_lines(&text, m.line, true);
                        let shift: usize = text.lines().skip(first).take(m.line - first).map(|l| l.len() + 1).sum();
                        (ctx, m.ranges.iter().map(|x| x.start + shift..x.end + shift).collect())
                    } else {
                        (m.text.trim_end().to_string(), m.ranges.clone())
                    }
                })
                .collect();
            let ms: Vec<results::Match> = shown.iter().map(|(t, rs)| results::Match { text: t.as_str(), ranges: rs.clone() }).collect();
            if let Some(k) = results::match_card_ex(ui, p, fid.with("m"), &ms, 12.0) {
                let new_tab = ui.input(|i| i.modifiers.command);
                ws.actions.push(Action::Open { path: r.path.clone(), new_tab, jump: Some(Jump::Line(r.lines[k].line)) });
            }
        }
        ui.add_space(32.0);
    });
    ui.data_mut(|d| d.insert_temp(oid, o));
}

// ---- bookmarks ----------------------------------------------------------

#[derive(Clone, Default)]
struct BookmarkOpts {
    filter: Option<String>,
    /// Collapsed groups, keyed by [`group_key`].
    closed: BTreeSet<String>,
}

fn group_key(v: &serde_json::Value) -> String {
    match v["ctime"].as_u64() {
        Some(t) => t.to_string(),
        None => format!("t:{}", v["title"].as_str().unwrap_or("")),
    }
}

fn bookmark_icon(v: &serde_json::Value) -> Icon {
    use europium::bookmarks::kind;
    Icon::Named(match kind(v) {
        "file" if v["subpath"].as_str().is_some_and(|s| s.starts_with('#') && !s.starts_with("#^")) => "heading",
        "file" => "file",
        "folder" => "folder",
        "search" => "search",
        "url" => "globe-2",
        "graph" => "git-fork",
        _ => "bookmark",
    })
}

/// Open a bookmark the way the original does for each type.
fn open_bookmark(ws: &mut Workspace, v: &serde_json::Value, new_tab: bool) {
    use europium::bookmarks::kind;
    let path = v["path"].as_str().unwrap_or("").to_string();
    match kind(v) {
        "file" => {
            let sub = v["subpath"].as_str().unwrap_or("");
            let jump = sub.strip_prefix('#').filter(|h| !h.is_empty()).map(|h| Jump::Heading(h.to_string()));
            if ws.vault.is_file(&path) {
                ws.actions.push(Action::Open { path, new_tab, jump });
            } else {
                ws.notice(format!("\"{path}\" no longer exists."));
            }
        }
        "folder" => ws.actions.push(Action::RevealInExplorer(path)),
        "search" => {
            ws.search.query = v["query"].as_str().unwrap_or("").to_string();
            ws.search.dirty = true;
            ws.left_open = true;
            ws.left_view = LeftView::Search;
        }
        "url" => {
            if let Some(u) = v["url"].as_str() {
                ws.actions.push(Action::OpenExternal(u.to_string()));
            }
        }
        "graph" => ws.actions.push(Action::Command("graph:open")),
        _ => {}
    }
}

fn bookmarks_view(ui: &mut Ui, ws: &mut Workspace, p: &Palette) {
    use europium::bookmarks as bm;
    ui.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);
    let oid = egui::Id::unique("bookmarks-opts");
    let mut o: BookmarkOpts = ui.data(|d| d.get_temp(oid)).unwrap_or_default();
    let active = ws.active_file();
    let groups: Vec<(bm::Loc, String)> = ws.bookmark_tree.groups();
    let any_open = groups.iter().any(|(l, _)| ws.bookmark_tree.get(l).is_some_and(|v| !o.closed.contains(&group_key(v))));
    let rs = results::nav_bar(
        ui,
        p,
        "bookmarks",
        &[
            (Icon::Named("bookmark-plus"), "Bookmark current file", false),
            (Icon::Named("folder-plus"), "New bookmark group", false),
            (if any_open || groups.is_empty() { Icon::ChevronsDownUp } else { Icon::ChevronsUpDown }, if any_open || groups.is_empty() { "Collapse all" } else { "Expand all" }, false),
            (Icon::Search, "Show search filter", o.filter.is_some()),
        ],
    );
    if rs[0].clicked() {
        match &active {
            Some(a) => match ws.bookmark_tree.find_file(a) {
                Some(loc) => ws.modal = modals::Modal::edit_bookmark(ws, &loc),
                None => ws.modal = Some(modals::Modal::add_bookmark(bm::file_item(a, None))),
            },
            None => ws.notice("Open a file to bookmark it."),
        }
    }
    if rs[1].clicked() {
        ws.modal = Some(modals::Modal::add_bookmark(bm::group_item("")));
    }
    if rs[2].clicked() {
        if any_open {
            o.closed = groups.iter().filter_map(|(l, _)| ws.bookmark_tree.get(l)).map(group_key).collect();
        } else {
            o.closed.clear();
        }
    }
    if rs[3].clicked() {
        o.filter = if o.filter.is_some() { None } else { Some(String::new()) };
    }
    if let Some(f) = &mut o.filter {
        results::filter_box(ui, p, egui::Id::unique("bookmarks-filter"), f);
    }
    let q = o.filter.as_deref().unwrap_or("").trim().to_lowercase();
    let drag_id = egui::Id::unique("bookmark-drag");
    let mut dragging: Option<bm::Loc> = ui.data(|d| d.get_temp(drag_id));
    egui::ScrollArea::vertical().id_salt("bookmarks-scroll").auto_shrink([false; 2]).show(ui, |ui| {
        ui.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);
        ui.add_space(4.0);
        if ws.bookmark_tree.items.is_empty() {
            results::message(ui, p, "No bookmarks yet.");
        }
        let walk: Vec<(bm::Loc, serde_json::Value)> = ws.bookmark_tree.walk().into_iter().map(|(l, v)| (l, v.clone())).collect();
        let mut hidden_under: Option<bm::Loc> = None;
        let mut drop: Option<(bm::Loc, bool)> = None; // (target, into group)
        let mut toggle: Option<String> = None;
        let mut open: Option<(serde_json::Value, bool)> = None;
        let mut edit: Option<bm::Loc> = None;
        let mut remove: Option<bm::Loc> = None;
        let mut move_to: Option<(bm::Loc, Option<bm::Loc>)> = None;
        let pointer = ui.ctx().pointer_interact_pos();
        let released = ui.input(|i| i.pointer.any_released());
        for (loc, v) in &walk {
            let is_group = bm::kind(v) == "group";
            let title = bm::title(v);
            if q.is_empty() {
                if let Some(h) = &hidden_under {
                    if loc.starts_with(h) {
                        continue;
                    }
                    hidden_under = None;
                }
            } else if is_group || !title.to_lowercase().contains(&q) {
                continue;
            }
            let depth = if q.is_empty() { loc.len() - 1 } else { 0 };
            let open_g = !o.closed.contains(&group_key(v));
            let is_active = bm::kind(v) == "file" && v["subpath"].is_null() && active.as_deref() == v["path"].as_str();
            let row = results::TreeRow {
                depth,
                open: is_group.then_some(open_g),
                icon: (!is_group).then(|| bookmark_icon(v)),
                text: &title,
                count: None,
                active: is_active,
            };
            let (r, chev) = results::tree_row_ex(ui, p, egui::Id::unique(("bookmark", loc.clone())), row, Sense::click_and_drag());
            let tip = match bm::kind(v) {
                "file" | "folder" => format!("{}{}", v["path"].as_str().unwrap_or(""), v["subpath"].as_str().unwrap_or("")),
                "url" => v["url"].as_str().unwrap_or("").to_string(),
                _ => String::new(),
            };
            let r = if tip.is_empty() || dragging.is_some() { r } else { r.on_hover_text(tip.as_str()) };
            if r.hovered() && bm::kind(v) == "file" && dragging.is_none() {
                super::preview::hovering(ui, ws, "bookmarks", &tip, "", r.rect);
            }
            if r.drag_started() && q.is_empty() {
                dragging = Some(loc.clone());
            }
            // Drop indicator while dragging another item over this row.
            if let (Some(d), Some(pos)) = (&dragging, pointer)
                && d != loc
                && r.rect.expand2(egui::vec2(0.0, 1.0)).contains(pos)
            {
                let into = is_group && (pos.y - r.rect.top()) > r.rect.height() * 0.3;
                if into {
                    ui.painter().rect_stroke(r.rect, 8.0, egui::Stroke::new(1.5, p.accent), egui::StrokeKind::Inside);
                } else {
                    let x0 = r.rect.left() + 4.0 + depth as f32 * 17.0;
                    ui.painter().hline(x0..=r.rect.right(), r.rect.top() - 1.0, egui::Stroke::new(2.0, p.accent));
                }
                if released {
                    drop = Some((loc.clone(), into));
                }
            }
            if chev || (is_group && r.clicked()) {
                toggle = Some(group_key(v));
            } else if r.clicked() {
                open = Some((v.clone(), ui.input(|i| i.modifiers.command)));
            } else if r.middle_clicked() && !is_group {
                open = Some((v.clone(), true));
            }
            r.context_menu(|ui| {
                if !is_group && ui.button(tr("Open in new tab")).clicked() {
                    open = Some((v.clone(), true));
                    ui.close();
                }
                if ui.button(if is_group { "Rename..." } else { "Edit bookmark..." }).clicked() {
                    edit = Some(loc.clone());
                    ui.close();
                }
                ui.menu_button(tr("Move to"), |ui| {
                    if loc.len() > 1 && ui.button(tr("Top level")).clicked() {
                        move_to = Some((loc.clone(), None));
                        ui.close();
                    }
                    for (g, t) in &groups {
                        if g.starts_with(loc) || g[..] == loc[..loc.len() - 1] {
                            continue;
                        }
                        if ui.button(format!("{}{t}", "    ".repeat(g.len() - 1))).clicked() {
                            move_to = Some((loc.clone(), Some(g.clone())));
                            ui.close();
                        }
                    }
                });
                ui.separator();
                if ui.button(if is_group { "Delete group" } else { "Remove bookmark" }).clicked() {
                    remove = Some(loc.clone());
                    ui.close();
                }
            });
            if is_group && !open_g && q.is_empty() {
                hidden_under = Some(loc.clone());
            }
        }
        // Dropping below the last row moves the item to the end of the list.
        let (rest, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), (ui.available_height() - 4.0).max(32.0)), Sense::hover());
        if let (Some(_), Some(pos)) = (&dragging, pointer)
            && rest.contains(pos)
        {
            ui.painter().hline(rest.left() + results::PAD_X + 4.0..=rest.right() - results::PAD_X, rest.top() + 1.0, egui::Stroke::new(2.0, p.accent));
            if released {
                drop = Some((vec![ws.bookmark_tree.items.len()], false));
            }
        }
        let mut changed = false;
        if let (Some(from), Some((target, into))) = (dragging.clone(), drop) {
            changed = if into {
                let n = ws.bookmark_tree.get(&target).and_then(|g| g["items"].as_array()).map_or(0, Vec::len);
                let mut dest = target;
                dest.push(n);
                ws.bookmark_tree.move_item(&from, &dest)
            } else {
                ws.bookmark_tree.move_item(&from, &target)
            };
        }
        if let Some((from, g)) = move_to {
            changed |= ws.bookmark_tree.move_to(&from, g.as_deref());
        }
        if let Some(l) = remove {
            changed |= ws.bookmark_tree.remove(&l).is_some();
        }
        if changed {
            ws.save_bookmarks();
        }
        if let Some(k) = toggle
            && !o.closed.remove(&k)
        {
            o.closed.insert(k);
        }
        if let Some((v, new_tab)) = open {
            open_bookmark(ws, &v, new_tab);
        }
        if let Some(l) = edit {
            ws.modal = modals::Modal::edit_bookmark(ws, &l);
        }
        ui.add_space(4.0);
    });
    if ui.input(|i| !i.pointer.any_down()) {
        dragging = None;
    }
    ui.data_mut(|d| {
        d.insert_temp(oid, o);
        match dragging {
            Some(l) => {
                d.insert_temp(drag_id, l);
            }
            None => d.remove::<bm::Loc>(drag_id),
        }
    });
}

// ---- backlinks ----------------------------------------------------------

/// Backlinks pane options (nav buttons), kept per session.
#[derive(Clone, Default)]
struct BacklinkOpts {
    collapse_all: bool,
    more_context: bool,
    sort: u8,
    filter: Option<String>,
    closed: BTreeSet<String>,
    linked_closed: bool,
    unlinked_open: bool,
}

const RESULT_SORTS: [&str; 4] = ["File name (A to Z)", "File name (Z to A)", "Modified time (new to old)", "Modified time (old to new)"];

fn sort_sources(ws: &Workspace, v: &mut [String], sort: u8) {
    let mtime = |p: &str| ws.vault.get(p).map(|e| e.mtime).unwrap_or(std::time::UNIX_EPOCH);
    match sort {
        1 => v.sort_by_key(|a| std::cmp::Reverse(paths::display_name(a).to_lowercase())),
        2 => v.sort_by_key(|a| std::cmp::Reverse(mtime(a))),
        3 => v.sort_by_key(|a| mtime(a)),
        _ => v.sort_by_key(|a| paths::display_name(a).to_lowercase()),
    }
}

/// Nav buttons shared by the backlinks pane; returns whether options changed.
fn result_nav(ui: &mut Ui, p: &Palette, salt: &str, o: &mut BacklinkOpts) {
    let rs = results::nav_bar(
        ui,
        p,
        salt,
        &[
            (Icon::List, if o.collapse_all { "Expand results" } else { "Collapse results" }, o.collapse_all),
            (Icon::Named("move-vertical"), if o.more_context { "Show less context" } else { "Show more context" }, o.more_context),
            (Icon::SortAsc, "Change sort order", false),
            (Icon::Search, "Show search filter", o.filter.is_some()),
        ],
    );
    if rs[0].clicked() {
        o.collapse_all = !o.collapse_all;
        o.closed.clear();
    }
    if rs[1].clicked() {
        o.more_context = !o.more_context;
    }
    egui::Popup::menu(&rs[2]).show(|ui| {
        for (i, l) in RESULT_SORTS.iter().enumerate() {
            if ui.radio(o.sort == i as u8, *l).clicked() {
                o.sort = i as u8;
                ui.close();
            }
        }
    });
    if rs[3].clicked() {
        o.filter = if o.filter.is_some() { None } else { Some(String::new()) };
    }
    if let Some(f) = &mut o.filter {
        results::filter_box(ui, p, egui::Id::unique((salt, "filter")), f);
    }
}

/// Context lines around `line` (the original's "Show more context").
fn context_lines(text: &str, line: usize, more: bool) -> (usize, String) {
    let lines: Vec<&str> = text.lines().collect();
    let (a, b) = if more { (line.saturating_sub(1), (line + 2).min(lines.len())) } else { (line, (line + 1).min(lines.len())) };
    let a = a.min(b);
    (a, lines[a..b].join("\n"))
}

/// Backlinks at the bottom of a note ("Show backlinks at the bottom of
/// notes"), with their own collapse state.
pub fn backlinks_in_document(ui: &mut Ui, ws: &mut Workspace, p: &Palette, target: &str) {
    let oid = egui::Id::unique(("backlink-doc-opts", target));
    let mut o: BacklinkOpts = ui.data(|d| d.get_temp(oid)).unwrap_or_default();
    ui.add_space(32.0);
    let r = ui.available_rect_before_wrap();
    ui.painter().hline(r.x_range(), r.top(), egui::Stroke::new(1.0, p.border));
    ui.add_space(12.0);
    ui.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);
    ui.vertical(|ui| backlink_sections(ui, ws, p, target, &mut o));
    ui.data_mut(|d| d.insert_temp(oid, o));
}

fn backlink_sections(ui: &mut Ui, ws: &mut Workspace, p: &Palette, target: &str, o: &mut BacklinkOpts) {
    let filter = o.filter.as_deref().unwrap_or("").trim().to_lowercase();
    // A note's links to itself are not backlinks.
    let mut linked = ws.index.backlinks(&ws.vault, target);
    linked.remove(target);
    let mut srcs: Vec<String> = linked.keys().filter(|s| filter.is_empty() || paths::display_name(s).to_lowercase().contains(&filter) || linked[*s].iter().any(|b| b.context.to_lowercase().contains(&filter))).cloned().collect();
    sort_sources(ws, &mut srcs, o.sort);
    let n: usize = srcs.iter().map(|s| linked[s].len()).sum();
    if results::section(ui, p, egui::Id::unique("bl-linked"), "Linked mentions", Some(n), !o.linked_closed).clicked() {
        o.linked_closed = !o.linked_closed;
    }
    if !o.linked_closed {
        results::container_top(ui);
        if srcs.is_empty() {
            results::message(ui, p, "No backlinks found.");
        }
        for src in &srcs {
            let items = &linked[src];
            let open = !o.collapse_all && !o.closed.contains(src);
            let fid = egui::Id::unique(("bl-file", src.as_str()));
            let title = results::file_title(ui, p, fid, paths::display_name(src), Some(items.len()), open);
            if title.hovered() {
                super::preview::hovering(ui, ws, "search", src, "", title.rect);
            }
            if title.clicked() {
                if open {
                    o.closed.insert(src.clone());
                } else {
                    o.closed.remove(src);
                    o.collapse_all = false;
                }
            }
            if !open {
                continue;
            }
            let text = ws.index.content(src).unwrap_or("").to_string();
            let mut shown: Vec<(usize, String, Vec<std::ops::Range<usize>>)> = vec![];
            for b in items {
                if !paths::is_markdown(src) {
                    let r = if b.context.get(b.link.range.clone()).is_some_and(|t| t.starts_with("[[")) { vec![b.link.range.clone()] } else { vec![] };
                    shown.push((0, b.context.clone(), r));
                    continue;
                }
                let (first, ctx) = context_lines(&text, b.line, o.more_context);
                let ctx_start = text.lines().take(first).map(|l| l.len() + 1).sum::<usize>();
                let off = b.link.range.start.saturating_sub(ctx_start);
                let r = off..off + b.link.range.len();
                // More links in a line already there.
                if let Some(last) = shown.last_mut().filter(|l| l.0 == b.line) {
                    last.2.push(r);
                    continue;
                }
                shown.push((b.line, ctx, if r.end <= text.len() { vec![r] } else { vec![] }));
            }
            let ms: Vec<results::Match> = shown.iter().map(|(_, t, r)| results::Match { text: t.as_str(), ranges: r.clone() }).collect();
            if let Some(i) = results::match_card(ui, p, fid.with("m"), &ms) {
                let new_tab = ui.input(|i| i.modifiers.command);
                ws.actions.push(Action::Open { path: src.clone(), new_tab, jump: Some(Jump::Line(shown[i].0)) });
            }
        }
        results::container_bottom(ui);
    }
    // Unlinked mentions scan every note, so only while expanded.
    let unlinked = if o.unlinked_open && paths::is_markdown(target) { ws.index.unlinked_mentions(target) } else { Default::default() };
    let count = o.unlinked_open.then(|| unlinked.values().map(Vec::len).sum::<usize>());
    if results::section(ui, p, egui::Id::unique("bl-unlinked"), "Unlinked mentions", count, o.unlinked_open).clicked() {
        o.unlinked_open = !o.unlinked_open;
    }
    if o.unlinked_open {
        results::container_top(ui);
        if unlinked.is_empty() {
            results::message(ui, p, "No unlinked mentions found.");
        }
        let mut srcs: Vec<String> = unlinked.keys().cloned().collect();
        sort_sources(ws, &mut srcs, o.sort);
        let needle = paths::stem(target).to_lowercase();
        for src in &srcs {
            let items = &unlinked[src];
            let key = format!("unlinked:{src}");
            let open = !o.collapse_all && !o.closed.contains(&key);
            let fid = egui::Id::unique(("bl-unlinked-file", src.as_str()));
            let title = results::file_title(ui, p, fid, paths::display_name(src), Some(items.len()), open);
            if title.hovered() {
                super::preview::hovering(ui, ws, "search", src, "", title.rect);
            }
            if title.clicked() {
                if open {
                    o.closed.insert(key);
                } else {
                    o.closed.remove(&key);
                }
            }
            if !open {
                continue;
            }
            let texts: Vec<String> = items.iter().map(|(_, t)| t.trim().to_string()).collect();
            let ms: Vec<results::Match> = texts
                .iter()
                .map(|t| {
                    let lower = t.to_lowercase();
                    let ranges = lower.find(&needle).filter(|_| lower.len() == t.len()).map(|i| std::iter::once(i..i + needle.len()).collect::<Vec<_>>()).unwrap_or_default();
                    results::Match { text: t.as_str(), ranges }
                })
                .collect();
            if let Some(i) = results::match_card(ui, p, fid.with("m"), &ms) {
                ws.actions.push(Action::Open { path: src.clone(), new_tab: false, jump: Some(Jump::Line(items[i].0)) });
            }
        }
        results::container_bottom(ui);
    }
    ui.add_space(32.0);
}

fn backlinks_view(ui: &mut Ui, ws: &mut Workspace, p: &Palette) {
    let oid = egui::Id::unique("backlink-opts");
    let mut o: BacklinkOpts = ui.data(|d| d.get_temp(oid)).unwrap_or_default();
    ui.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);
    result_nav(ui, p, "backlinks", &mut o);
    let Some(target) = ws.active_file() else {
        ui.data_mut(|d| d.insert_temp(oid, o));
        return;
    };
    egui::ScrollArea::vertical().id_salt("backlinks-scroll").auto_shrink([false; 2]).show(ui, |ui| {
        ui.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);
        ui.add_space(4.0);
        backlink_sections(ui, ws, p, &target, &mut o);
    });
    ui.data_mut(|d| d.insert_temp(oid, o));
}

// ---- outgoing links -----------------------------------------------------

/// Other notes whose names appear in `text` without being linked
/// (the outgoing pane's "Unlinked mentions"), as (target, line, line text).
fn unlinked_outgoing(ws: &Workspace, src: &str, text: &str) -> Vec<(String, usize, String)> {
    let linked: BTreeSet<String> = ws.index.outgoing(src).into_iter().filter_map(|(_, r)| r).collect();
    let link_ranges: Vec<std::ops::Range<usize>> = ws.index.outgoing(src).into_iter().map(|(l, _)| l.range).collect();
    let lower = text.to_lowercase();
    let mut out = vec![];
    if lower.len() != text.len() {
        return out;
    }
    for e in ws.vault.markdown_files() {
        if e.path == src || linked.contains(&e.path) || ws.config.is_excluded(&e.path) {
            continue;
        }
        let name = paths::stem(&e.path).to_lowercase();
        if name.chars().count() < 3 {
            continue;
        }
        let word = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
        let mut from = 0;
        while let Some(k) = lower[from..].find(&name) {
            let at = from + k;
            let end = at + name.len();
            from = end;
            if word(lower[..at].chars().next_back()) || word(lower[end..].chars().next()) || link_ranges.iter().any(|r| r.contains(&at)) {
                continue;
            }
            let line = text[..at].matches('\n').count();
            out.push((e.path.clone(), line, text.lines().nth(line).unwrap_or("").to_string()));
            break;
        }
    }
    out
}

fn outgoing_view(ui: &mut Ui, ws: &mut Workspace, p: &Palette) {
    let oid = egui::Id::unique("outgoing-opts");
    let (mut links_closed, mut unlinked_open): (bool, bool) = ui.data(|d| d.get_temp(oid)).unwrap_or_default();
    ui.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);
    ui.add_space(8.0);
    let Some(src) = ws.active_note() else {
        return;
    };
    // Unique links in document order.
    let mut items: Vec<(links::LinkRef, Option<String>)> = vec![];
    for (l, r) in ws.index.outgoing(&src) {
        if l.path.is_empty() {
            continue;
        }
        if !items.iter().any(|(x, _)| x.path == l.path && x.subpath == l.subpath) {
            items.push((l, r));
        }
    }
    if results::section(ui, p, egui::Id::unique("og-links"), "Links", Some(items.len()), !links_closed).clicked() {
        links_closed = !links_closed;
    }
    if !links_closed {
        results::container_top(ui);
        if items.is_empty() {
            results::message(ui, p, "No links found.");
        }
        for (i, (l, r)) in items.iter().enumerate() {
            let id = egui::Id::unique(("og-item", i));
            let heading = l.subpath.trim_start_matches('#');
            let (icon, text, sub) = match r {
                None => (Icon::Named("file-plus"), l.path.clone(), None),
                Some(t) if !heading.is_empty() => (Icon::Named("heading"), heading.trim_start_matches('^').to_string(), Some(paths::display_name(t).to_string())),
                Some(t) => {
                    let parent = t.rsplit_once('/').map(|(a, _)| a.to_string());
                    (Icon::Named("link"), l.path.clone(), parent)
                }
            };
            let resp = results::icon_row(ui, p, id, icon, &text, sub.as_deref());
            let resp = if r.is_none() { resp.on_hover_text(tr("Not created yet")) } else { resp };
            if resp.hovered() && r.is_some() {
                super::preview::hovering(ui, ws, "search", &format!("{}{}", l.path, l.subpath), &src, resp.rect);
            }
            if resp.clicked() {
                let new_tab = ui.input(|i| i.modifiers.command);
                ws.actions.push(Action::OpenLink { linktext: format!("{}{}", l.path, l.subpath), source: src.clone(), new_tab });
            }
        }
        results::container_bottom(ui);
    }
    let unlinked = if unlinked_open { ws.index.content(&src).map(|t| t.to_string()).map(|t| unlinked_outgoing(ws, &src, &t)).unwrap_or_default() } else { vec![] };
    if results::section(ui, p, egui::Id::unique("og-unlinked"), "Unlinked mentions", unlinked_open.then_some(unlinked.len()), unlinked_open).clicked() {
        unlinked_open = !unlinked_open;
    }
    if unlinked_open {
        results::container_top(ui);
        if unlinked.is_empty() {
            results::message(ui, p, "No unlinked mentions found.");
        }
        for (i, (t, line, _)) in unlinked.iter().enumerate() {
            let resp = results::icon_row(ui, p, egui::Id::unique(("og-unlinked-item", i)), Icon::Named("link"), paths::display_name(t), None).on_hover_text(tr("Unlinked mention. Click to jump to it."));
            if resp.clicked() {
                ws.actions.push(Action::Open { path: src.clone(), new_tab: false, jump: Some(Jump::Line(*line)) });
            }
        }
        results::container_bottom(ui);
    }
    ui.data_mut(|d| d.insert_temp(oid, (links_closed, unlinked_open)));
}

// ---- tags ---------------------------------------------------------------

#[derive(Clone, Default)]
struct TagOpts {
    sort: u8,
    flat: bool,
    filter: Option<String>,
    open: BTreeSet<String>,
}

fn tags_view(ui: &mut Ui, ws: &mut Workspace, p: &Palette) {
    let oid = egui::Id::unique("tag-opts");
    let mut o: TagOpts = ui.data(|d| d.get_temp(oid)).unwrap_or_default();
    ui.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);
    let counts = ws.index.tag_counts_in(|p| !ws.config.is_excluded(p));
    // Each tag also counts toward its parents in the nested view.
    let mut tree: std::collections::BTreeMap<String, usize> = Default::default();
    for (t, c) in &counts {
        let parts: Vec<&str> = t.trim_start_matches('#').split('/').collect();
        for i in 1..=parts.len() {
            *tree.entry(parts[..i].join("/")).or_default() += c;
        }
    }
    let parents: BTreeSet<String> = tree.keys().filter_map(|k| k.rsplit_once('/').map(|(a, _)| a.to_string())).collect();
    let all_open = !parents.is_empty() && parents.iter().all(|k| o.open.contains(k));
    let rs = results::nav_bar(
        ui,
        p,
        "tags",
        &[
            (Icon::SortAsc, "Change sort order", false),
            (Icon::Named("folder-tree"), "Show nested tags", !o.flat),
            (if all_open { Icon::ChevronsDownUp } else { Icon::ChevronsUpDown }, if all_open { "Collapse all" } else { "Expand all" }, false),
            (Icon::Search, "Show search filter", o.filter.is_some()),
        ],
    );
    egui::Popup::menu(&rs[0]).show(|ui| {
        for (i, l) in ["Frequency (high to low)", "Frequency (low to high)", "Tag name (A to Z)", "Tag name (Z to A)"].iter().enumerate() {
            if ui.radio(o.sort == i as u8, *l).clicked() {
                o.sort = i as u8;
                ui.close();
            }
        }
    });
    if rs[1].clicked() {
        o.flat = !o.flat;
    }
    if rs[2].clicked() {
        if all_open {
            o.open.clear();
        } else {
            o.open = parents.clone();
        }
    }
    if rs[3].clicked() {
        o.filter = if o.filter.is_some() { None } else { Some(String::new()) };
    }
    if let Some(f) = &mut o.filter {
        results::filter_box(ui, p, egui::Id::unique("tags-filter"), f);
    }
    let q = o.filter.as_deref().unwrap_or("").trim().trim_start_matches('#').to_lowercase();
    let sort = o.sort;
    let order = |v: &mut Vec<(String, usize)>| match sort {
        1 => v.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| europium::vault::collate(&a.0, &b.0))),
        2 => v.sort_by(|a, b| europium::vault::collate(&a.0, &b.0)),
        3 => v.sort_by(|a, b| europium::vault::collate(&b.0, &a.0)),
        _ => v.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| europium::vault::collate(&a.0, &b.0))),
    };
    egui::ScrollArea::vertical().id_salt("tags-scroll").auto_shrink([false; 2]).show(ui, |ui| {
        ui.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);
        ui.add_space(12.0);
        if counts.is_empty() {
            results::message(ui, p, "No tags found.");
        }
        let mut clicked: Option<String> = None;
        let mut toggle: Option<String> = None;
        if o.flat {
            let mut items: Vec<(String, usize)> = counts.iter().map(|(t, c)| (t.trim_start_matches('#').to_string(), *c)).filter(|(t, _)| q.is_empty() || t.to_lowercase().contains(&q)).collect();
            order(&mut items);
            for (t, c) in items {
                let (r, _) = results::tree_row(ui, p, egui::Id::unique(("tag", t.as_str())), results::TreeRow { depth: 0, open: None, icon: None, text: &t, count: Some(c), active: false });
                if r.clicked() {
                    clicked = Some(t);
                }
            }
        } else {
            // Depth-first walk of the tag tree.
            #[allow(clippy::too_many_arguments, clippy::type_complexity)]
            fn walk(ui: &mut Ui, p: &Palette, tree: &std::collections::BTreeMap<String, usize>, parents: &BTreeSet<String>, o: &TagOpts, q: &str, prefix: Option<&str>, depth: usize, order: &dyn Fn(&mut Vec<(String, usize)>), clicked: &mut Option<String>, toggle: &mut Option<String>) {
                let mut kids: Vec<(String, usize)> = tree
                    .iter()
                    .filter(|(k, _)| match prefix {
                        None => !k.contains('/'),
                        Some(pre) => k.strip_prefix(pre).and_then(|r| r.strip_prefix('/')).is_some_and(|r| !r.contains('/')),
                    })
                    .map(|(k, c)| (k.clone(), *c))
                    .filter(|(k, _)| q.is_empty() || tree.keys().any(|t| (t == k || t.starts_with(&format!("{k}/"))) && t.to_lowercase().contains(q)))
                    .collect();
                order(&mut kids);
                for (k, c) in kids {
                    let has_kids = parents.contains(&k);
                    let open = o.open.contains(&k) || !q.is_empty();
                    let label = k.rsplit('/').next().unwrap_or(&k).to_string();
                    let (r, chev) = results::tree_row(ui, p, egui::Id::unique(("tag", k.as_str())), results::TreeRow { depth, open: has_kids.then_some(open), icon: None, text: &label, count: Some(c), active: false });
                    if chev {
                        *toggle = Some(k.clone());
                    } else if r.clicked() {
                        *clicked = Some(k.clone());
                    }
                    if has_kids && open {
                        walk(ui, p, tree, parents, o, q, Some(&k), depth + 1, order, clicked, toggle);
                    }
                }
            }
            walk(ui, p, &tree, &parents, &o, &q, None, 0, &order, &mut clicked, &mut toggle);
        }
        if let Some(t) = toggle
            && !o.open.remove(&t)
        {
            o.open.insert(t);
        }
        if let Some(t) = clicked {
            ws.actions.push(Action::Search(format!("tag:#{t}")));
        }
        ui.add_space(32.0);
    });
    ui.data_mut(|d| d.insert_temp(oid, o));
}

// ---- outline ------------------------------------------------------------

#[derive(Clone, Default)]
struct OutlineOpts {
    filter: Option<String>,
    closed: BTreeSet<usize>,
    auto_scroll: bool,
    last_current: Option<usize>,
}

/// Footnotes of the active note; a click jumps to the definition (or the
/// first reference of an inline note).
fn footnotes_view(ui: &mut Ui, ws: &mut Workspace, p: &Palette) {
    ui.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);
    let text = ws.active_note().and_then(|p| ws.buffer(&p).map(|b| b.text.clone())).unwrap_or_default();
    let notes = europium::editing::footnotes(&text);
    egui::ScrollArea::vertical().id_salt("footnotes-scroll").auto_shrink([false; 2]).show(ui, |ui| {
        ui.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);
        ui.add_space(4.0);
        if notes.is_empty() {
            results::message(ui, p, "No footnotes found.");
        }
        let mut n = 0;
        for (i, f) in notes.iter().enumerate() {
            if !f.ref_lines.is_empty() {
                n += 1;
            }
            let num = if f.ref_lines.is_empty() { format!("[^{}]", f.label) } else { format!("{n}.") };
            let body = if f.text.is_empty() { "(No definition)".to_string() } else { f.text.replace('\n', " ") };
            let r = results::icon_row(ui, p, egui::Id::unique(("footnote", i)), Icon::Named("file-signature"), &body, Some(&num));
            if r.clicked()
                && let Some(line) = f.def_line.or(f.ref_lines.first().copied())
            {
                ws.jump = Some(Jump::Line(line));
            }
        }
        ui.add_space(32.0);
    });
}

fn outline_view(ui: &mut Ui, ws: &mut Workspace, p: &Palette) {
    let oid = egui::Id::unique("outline-opts");
    let mut o: OutlineOpts = ui.data(|d| d.get_temp(oid)).unwrap_or_default();
    ui.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);
    let path = ws.active_note();
    let text = path.as_ref().and_then(|p| ws.buffer(p).map(|b| b.text.clone())).unwrap_or_default();
    let heads = links::parse(&text).headings;
    // The section the editor cursor is in.
    let cursor = path.as_ref().and_then(|p| egui::TextEdit::load_state(ui.ctx(), super::editor::editor_id(p))).and_then(|s| s.cursor.char_range()).map(|r| r.primary.index);
    let cursor_byte = cursor.map(|c| text.char_indices().nth(c.0).map(|(b, _)| b).unwrap_or(text.len()));
    let current = cursor_byte.and_then(|b| heads.iter().rposition(|h| h.offset <= b));
    // Parent of each heading: nearest earlier heading with a lower level.
    let parent: Vec<Option<usize>> = (0..heads.len()).map(|i| (0..i).rev().find(|&j| heads[j].level < heads[i].level)).collect();
    let has_kids: Vec<bool> = (0..heads.len()).map(|i| parent.contains(&Some(i))).collect();
    let any_open = (0..heads.len()).any(|i| has_kids[i] && !o.closed.contains(&i));
    let rs = results::nav_bar(
        ui,
        p,
        "outline",
        &[
            (Icon::Search, "Show search filter", o.filter.is_some()),
            (Icon::GalleryVertical, "Auto-scroll to current section", o.auto_scroll),
            (if any_open { Icon::ChevronsDownUp } else { Icon::ChevronsUpDown }, if any_open { "Collapse all" } else { "Expand all" }, false),
        ],
    );
    if rs[0].clicked() {
        o.filter = if o.filter.is_some() { None } else { Some(String::new()) };
    }
    if rs[1].clicked() {
        o.auto_scroll = !o.auto_scroll;
    }
    if rs[2].clicked() {
        o.closed = if any_open { (0..heads.len()).filter(|i| has_kids[*i]).collect() } else { BTreeSet::new() };
    }
    if let Some(f) = &mut o.filter {
        results::filter_box(ui, p, egui::Id::unique("outline-filter"), f);
    }
    let q = o.filter.as_deref().unwrap_or("").trim().to_lowercase();
    egui::ScrollArea::vertical().id_salt("outline-scroll").auto_shrink([false; 2]).show(ui, |ui| {
        ui.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);
        ui.add_space(4.0);
        if heads.is_empty() {
            results::message(ui, p, "No headings found.");
        }
        let mut toggle = None;
        for (i, h) in heads.iter().enumerate() {
            // Hidden while an ancestor is collapsed (not while filtering).
            let mut a = parent[i];
            let mut hidden = false;
            while let Some(j) = a {
                hidden |= o.closed.contains(&j);
                a = parent[j];
            }
            if q.is_empty() && hidden {
                continue;
            }
            if !q.is_empty() && !h.text.to_lowercase().contains(&q) {
                continue;
            }
            let depth = if q.is_empty() {
                let mut d = 0;
                let mut a = parent[i];
                while let Some(j) = a {
                    d += 1;
                    a = parent[j];
                }
                d
            } else {
                0
            };
            let open = has_kids[i].then_some(!o.closed.contains(&i)).filter(|_| q.is_empty());
            let active = current == Some(i);
            let (r, chev) = results::tree_row(ui, p, egui::Id::unique(("outline", i)), results::TreeRow { depth, open, icon: None, text: &h.text, count: None, active });
            if active && o.auto_scroll && o.last_current != current {
                ui.scroll_to_rect(r.rect, None);
            }
            if chev {
                toggle = Some(i);
            } else if r.clicked() {
                ws.jump = Some(Jump::Line(text[..h.offset].matches('\n').count()));
            }
            r.context_menu(|ui| {
                if let Some(p) = &path
                    && ui.button(tr("Bookmark heading...")).clicked()
                {
                    ws.actions.push(Action::BookmarkDialog(europium::bookmarks::file_item(p, Some(&format!("#{}", h.text)))));
                    ui.close();
                }
            });
        }
        if let Some(i) = toggle
            && !o.closed.remove(&i)
        {
            o.closed.insert(i);
        }
        o.last_current = current;
        ui.add_space(32.0);
    });
    ui.data_mut(|d| d.insert_temp(oid, o));
}
