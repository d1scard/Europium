//! The canvas view (`.canvas` files): cards, notes, links and groups on an
//! endless board. Scroll to pan, Ctrl+scroll to zoom, drag empty space to
//! pan; drag cards to move them, their corner to resize, a side dot to
//! connect them; double-click the board for a new card.

use super::icons::{self, Icon};
use super::theme::{self, Palette};
use super::{Action, Workspace};
use europium::canvas::{Align, Arrange, Canvas, Edge, Kind, Node, Side};
use std::sync::{Arc, Mutex};
use europium::i18n::tr;
use europium::{links, paths};
use egui::{Color32, Id, Pos2, Rect, RichText, Sense, Stroke, Ui, Vec2, pos2, vec2};

#[derive(Clone, Default)]
struct State {
    /// The canvas point at the view's top-left corner, and the scale.
    pan: Vec2,
    zoom: f32,
    fitted: bool,
    selected: Vec<String>,
    /// The text card being edited, and its text so far.
    editing: Option<String>,
    buf: String,
    /// A connection being drawn: from node and side, to a screen point.
    linking: Option<(String, Side, Pos2)>,
    /// Where a selection box started (screen).
    boxing: Option<Pos2>,
    /// The vault picker, what it picks for, and its query.
    picking: Option<Picking>,
    query: String,
    /// Exporting as an image.
    export: Option<Arc<Mutex<ExportJob>>>,
    shot: Arc<Mutex<Option<Arc<egui::ColorImage>>>>,
    /// Cards being dragged.
    drag: Option<Drag>,
    /// A card being resized: id, its size when the drag began, and how far
    /// the pointer has gone.
    resize: Option<(String, f64, f64, Vec2)>,
    /// Mod+drag on the board: where the box began (screen).
    sizing: Option<Pos2>,
    /// Where the next card from the picker or a prompt goes (canvas units).
    place: Option<(f64, f64, f64, f64)>,
    /// After Mod+drag with "Show menu": where to show it, and the box.
    add_menu: Option<(Pos2, (f64, f64, f64, f64))>,
    /// A one-line text prompt (URL, labels) at a screen point.
    prompt: Option<Prompt>,
    readonly: bool,
    /// Undo and redo: the file text before each change.
    undo: Vec<String>,
    redo: Vec<String>,
    /// A change was recorded during the current press (drags record once).
    recorded: bool,
}

/// What the vault picker is for.
#[derive(Clone, Debug, PartialEq)]
enum Picking {
    Note,
    Media,
    /// "Swap file..." on this card.
    Swap(String),
    /// A group's background image.
    Background(String),
}

#[derive(Clone)]
struct Drag {
    /// The card under the pointer (snapping follows it) and every card
    /// moving, with where each began.
    primary: String,
    origin: Vec<(String, f64, f64)>,
    total: Vec2,
}

#[derive(Clone)]
struct Prompt {
    kind: PromptFor,
    text: String,
    at: Pos2,
    focus: bool,
}

#[derive(Clone, PartialEq)]
enum PromptFor {
    /// A web page card: this one ("Change URL..."), or a new one.
    Url(Option<String>),
    GroupLabel(String),
    EdgeLabel(String),
}

/// An export in progress: the canvas area, the scale, the tiles left to
/// take and the picture so far.
pub struct ExportJob {
    origin: Vec2,
    zoom: f32,
    tiles: Vec<Vec2>,
    next: usize,
    /// Frames waited for the current tile.
    wait: u8,
    image: Option<image::RgbaImage>,
    privacy: bool,
    /// The view to go back to.
    restore: (Vec2, f32),
    selected: Vec<String>,
}

/// The canvas settings (`canvas.json`).
struct Cfg {
    wheel_zooms: bool,
    mod_drag: String,
    labels: String,
    snap_grid: bool,
    snap_objects: bool,
    /// Below this zoom, cards show placeholders.
    detail_zoom: f32,
}

fn cfg(ws: &Workspace) -> Cfg {
    let s = ws.plugin_settings("canvas.json");
    let r = s["zoomBreakpoint"].as_f64().unwrap_or(0.0) as f32;
    Cfg {
        wheel_zooms: s["defaultWheelBehavior"].as_str() == Some("zoom"),
        mod_drag: s["defaultModDragBehavior"].as_str().unwrap_or("menu").to_string(),
        labels: s["cardLabelVisibility"].as_str().unwrap_or("always").to_string(),
        snap_grid: s["snapToGrid"].as_bool().unwrap_or(true),
        snap_objects: s["snapToObjects"].as_bool().unwrap_or(true),
        detail_zoom: 0.3 * 1.2f32.powf(-r),
    }
}

/// What a command asks of an open canvas (taken by `show` next frame).
#[derive(Clone, Debug, PartialEq)]
pub enum Request {
    /// Ask how to export.
    ExportPrompt,
    /// Save a picture: the whole canvas (at 2^zoom) or what is in view.
    Export { full: bool, zoom: f32, privacy: bool },
    /// Point file card `id` at a heading or block (`#...`), or the whole
    /// file ("").
    Subpath { id: String, subpath: String },
    /// Ask for a name for the selected text card.
    ConvertPrompt,
    /// Turn text card `id` into note `name`.
    Convert { id: String, name: String },
    /// Show node `id` (a group) and select it.
    Focus(String),
}

/// The groups of a canvas file, as (id, label).
pub fn groups_of(text: &str) -> Vec<(String, String)> {
    Canvas::parse(text)
        .nodes
        .iter()
        .filter_map(|n| match &n.kind {
            Kind::Group { label } => Some((n.id.clone(), if label.is_empty() { "Untitled group".to_string() } else { label.clone() })),
            _ => None,
        })
        .collect()
}

fn color_of(p: &Palette, c: &Option<String>) -> Option<Color32> {
    let c = c.as_deref()?;
    let name = match c {
        "1" => "red",
        "2" => "orange",
        "3" => "yellow",
        "4" => "green",
        "5" => "cyan",
        "6" => "purple",
        h => {
            let h = h.trim_start_matches('#');
            let v = u32::from_str_radix(h, 16).ok().filter(|_| h.len() == 6)?;
            return Some(Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8));
        }
    };
    Some(theme::named_color(p, name))
}

/// A new canvas next to the active file (`canvas:new-file`).
pub fn create(ws: &mut Workspace, new_tab: bool) {
    create_in(ws, None, new_tab);
}

/// A new canvas in `folder`, or where the canvas settings say.
pub fn create_in(ws: &mut Workspace, folder: Option<&str>, new_tab: bool) {
    let parent = match folder {
        Some(f) => f.to_string(),
        None => {
            let set = ws.plugin_settings("canvas.json");
            let loc = set["newFileLocation"].as_str().unwrap_or("root").to_string();
            let dir = set["newFileFolderPath"].as_str().unwrap_or("").to_string();
            let src = ws.active_file();
            ws.vault.new_file_parent(&loc, &dir, src.as_deref())
        }
    };
    let base = if parent.is_empty() { "Untitled".to_string() } else { format!("{parent}/Untitled") };
    let path = ws.vault.available_path(&base, "canvas");
    match ws.vault.create(&path, "{}") {
        Ok(()) => {
            ws.index.sync(&ws.vault);
            ws.open_path(&path, new_tab, None);
            ws.explorer.reveal(&path);
        }
        Err(e) => ws.notice(format!("Could not create canvas: {e}")),
    }
}

pub fn show(ui: &mut Ui, ws: &mut Workspace, p: &Palette, path: &str) {
    let Some(text) = ws.buffer(path).map(|b| b.text.clone()) else {
        ui.label(tr("Could not read file."));
        return;
    };
    if !Canvas::readable(&text) {
        // Never to be replaced by an empty one.
        ui.centered_and_justified(|ui| ui.label(RichText::new("This canvas can't be read: its file is not valid JSON.").color(p.text_muted)));
        return;
    }
    let mut c = Canvas::parse(&text);
    let before = c.clone();
    let rect = ui.max_rect();
    let sid = super::groups::pane_id(("canvas", path));
    let mut st: State = ui.data(|d| d.get_temp(sid)).unwrap_or_default();
    if !st.fitted {
        fit(&mut st, &c, rect);
    }
    let req = match &ws.canvas_req {
        Some((p, _)) if p == path => ws.canvas_req.take().map(|x| x.1),
        _ => None,
    };
    match req {
        Some(Request::ExportPrompt) => {
            if c.nodes.is_empty() {
                ws.notice(tr("There is nothing on this canvas to export"));
            } else {
                ws.modal = Some(super::modals::Modal::CanvasExport { path: path.to_string(), full: true, zoom: 0.0, privacy: false });
            }
        }
        Some(Request::Export { full, zoom, privacy }) => {
            st.editing = None;
            st.export = Some(Arc::new(Mutex::new(export_job(&c, &st, rect, full, zoom, privacy, ui.ctx().pixels_per_point()))));
        }
        Some(Request::Subpath { id, subpath }) => {
            if let Some(n) = c.nodes.iter_mut().find(|n| n.id == id)
                && let Kind::File { subpath: sp, .. } = &mut n.kind
            {
                *sp = subpath;
            }
        }
        Some(Request::Focus(id)) => {
            if let Some(n) = c.node(&id) {
                let (w, h) = (n.w as f32 + 160.0, n.h as f32 + 160.0);
                st.zoom = (rect.width() / w).min(rect.height() / h).clamp(0.1, 2.0);
                st.pan = vec2((n.x + n.w / 2.0) as f32, (n.y + n.h / 2.0) as f32) - rect.size() / 2.0 / st.zoom;
                st.selected = vec![id];
            }
        }
        Some(Request::ConvertPrompt) => match st.selected.as_slice() {
            [id] if matches!(c.node(id).map(|n| &n.kind), Some(Kind::Text(_))) => {
                let first = match &c.node(id).unwrap().kind {
                    Kind::Text(t) => t.lines().map(|l| l.trim_start_matches('#').trim()).find(|l| !l.is_empty()).unwrap_or("").to_string(),
                    _ => String::new(),
                };
                let name: String = first.chars().filter(|ch| !r#"\/:*?"<>|#^[]"#.contains(*ch)).take(60).collect();
                ws.modal = Some(super::modals::Modal::CanvasConvert { path: path.to_string(), id: id.clone(), name: if name.trim().is_empty() { "Untitled".into() } else { name.trim().to_string() }, focus: true });
            }
            _ => ws.notice("Select one text card to convert it to a file."),
        },
        Some(Request::Convert { id, name }) => convert(ws, &mut c, path, &id, &name),
        None => {}
    }
    // An export shows each tile in turn, without selection or controls.
    let exporting = st.export.clone();
    let privacy = exporting.as_ref().is_some_and(|j| j.lock().is_ok_and(|j| j.privacy));
    if let Some(job) = &exporting
        && let Ok(j) = job.lock()
        && let Some(t) = j.tiles.get(j.next)
    {
        st.zoom = j.zoom;
        st.pan = j.origin + *t / j.zoom;
        st.selected.clear();
    }
    let cf = cfg(ws);
    let ro = st.readonly || exporting.is_some();
    let bg = ui.interact(rect, sid.with("bg"), Sense::click_and_drag());
    let now_pointer = ui.input(|i| i.pointer.hover_pos());

    // ---- pan and zoom ---------------------------------------------------
    if ui.rect_contains_pointer(rect) {
        let (scroll, zoom_d, ctrl, space_down) = ui.input(|i| (i.smooth_scroll_delta, i.zoom_delta(), i.modifiers.command, i.key_down(egui::Key::Space)));
        let at = now_pointer.unwrap_or(rect.center());
        // Scroll pans and Mod (or Space) + scroll zooms, or the other way
        // round when the settings say so.
        let zooming = (ctrl || space_down) != cf.wheel_zooms;
        // A selected web page scrolls itself.
        let in_page = !ctrl
            && !space_down
            && c.nodes.iter().any(|n| {
                let place = |x: f64, y: f64| rect.min + (vec2(x as f32, y as f32) - st.pan) * st.zoom;
                matches!(n.kind, Kind::Link(_)) && st.selected.contains(&n.id) && Rect::from_min_max(place(n.x, n.y), place(n.x + n.w, n.y + n.h)).contains(at)
            });
        let scroll = if (zoom_d - 1.0).abs() > 1e-3 && cf.wheel_zooms && !ctrl { Vec2::ZERO } else { scroll };
        let factor = if (zoom_d - 1.0).abs() > 1e-3 && !cf.wheel_zooms { zoom_d } else if zooming && scroll.y != 0.0 { (1.0 + scroll.y * 0.002).clamp(0.5, 2.0) } else { 1.0 };
        if in_page {
        } else if factor != 1.0 {
            zoom_at(&mut st, rect, at, factor);
        } else if scroll != Vec2::ZERO {
            st.pan -= scroll / st.zoom;
        }
    }
    // Dragging the board pans with the middle button or Space held, and
    // draws a selection box otherwise.
    let space = ui.input(|i| i.key_down(egui::Key::Space)) && st.editing.is_none();
    let panning = bg.dragged_by(egui::PointerButton::Middle) || bg.dragged_by(egui::PointerButton::Primary) && space;
    if panning && st.linking.is_none() {
        st.pan -= bg.drag_delta() / st.zoom;
    } else if bg.drag_started_by(egui::PointerButton::Primary) && !space {
        let origin = ui.input(|i| i.pointer.press_origin());
        if ui.input(|i| i.modifiers.command) && !ro {
            st.sizing = origin;
        } else {
            st.boxing = origin;
        }
    }
    let (z, pan) = (st.zoom, st.pan);
    let to_screen = |x: f64, y: f64| rect.min + (vec2(x as f32, y as f32) - pan) * z;
    let to_canvas = |s: Pos2| {
        let v = pan + (s - rect.min) / z;
        (v.x as f64, v.y as f64)
    };
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 0.0, p.bg_primary);
    // Dot grid (every 20 units), when not too dense.
    let step = 20.0 * z;
    if step >= 8.0 {
        let dot = icons::mix(p.bg_primary, p.text_faint, 0.35);
        let start = rect.min - vec2((pan.x * z).rem_euclid(step), (pan.y * z).rem_euclid(step));
        let mut y = start.y;
        while y < rect.bottom() {
            let mut x = start.x;
            while x < rect.right() {
                painter.circle_filled(pos2(x, y), (z * 0.9).clamp(0.6, 1.2), dot);
                x += step;
            }
            y += step;
        }
    }

    let screen_rect = |n: &Node| Rect::from_min_max(to_screen(n.x, n.y), to_screen(n.x + n.w, n.y + n.h));
    let mut changed_text: Option<(String, String)> = None;
    let mut open: Option<String> = None;
    let mut begin_drag: Option<(String, bool)> = None;
    let mut begin_resize: Option<String> = None;
    let mut select: Option<(String, bool)> = None;
    let mut menu: Option<MenuPick> = None;
    let look = Look { privacy, detail_zoom: cf.detail_zoom };
    let mut start_edit: Option<String> = None;
    let mut remove: Vec<String> = vec![];
    let was_editing = st.editing.clone();
    let mut edit_lost = false;

    // ---- groups, then edges, then cards -----------------------------------
    let order: Vec<usize> = (0..c.nodes.len()).filter(|&i| c.nodes[i].is_group()).chain((0..c.nodes.len()).filter(|&i| !c.nodes[i].is_group())).collect();
    let mut draw_edges = true;
    for &i in &order {
        if draw_edges && !c.nodes[i].is_group() {
            draw_edges = false;
            edges(ui, p, &c, &st, &screen_rect, &mut remove, &mut select, &mut menu, look, ro);
        }
        let n = c.nodes[i].clone();
        let r = screen_rect(&n);
        if !r.intersects(rect.expand(40.0)) {
            continue;
        }
        let color = color_of(p, &n.color);
        let sel = st.selected.contains(&n.id);
        let nid = sid.with(("node", &n.id));
        // Groups are grabbed by their label and edge only.
        let resp = ui.interact(r, nid, Sense::click_and_drag());
        let edge_c = color.unwrap_or(p.border_hover);
        if n.is_group() {
            let fill = color.map_or(Color32::TRANSPARENT, |c| c.gamma_multiply(0.07));
            painter.rect(r, 8.0 * z.min(1.0), fill, Stroke::NONE, egui::StrokeKind::Inside);
            group_background(ui, ws, &n, r, z);
            painter.rect_stroke(r, 8.0 * z.min(1.0), Stroke::new(2.0, if sel { p.accent } else { edge_c }), egui::StrokeKind::Inside);
            if let Kind::Group { label } = &n.kind
                && !label.is_empty()
            {
                let g = painter.layout_no_wrap(label.clone(), theme::body(theme::UI_SMALL * z.clamp(0.6, 2.0)), p.text_normal);
                let lr = Rect::from_min_size(r.left_top() - vec2(0.0, g.size().y + 10.0), g.size() + vec2(16.0, 8.0));
                painter.rect_filled(lr, 4.0, color.map_or(p.bg_secondary, |c| c.gamma_multiply(0.3)));
                if privacy {
                    painter.rect_filled(Rect::from_min_size(lr.min + vec2(8.0, 4.0), g.size()).shrink2(vec2(0.0, 3.0)), 2.0, p.border);
                } else {
                    painter.galley(lr.min + vec2(8.0, 4.0), g, p.text_normal);
                }
                // Double-click the label to rename the group.
                let lresp = ui.interact(lr, nid.with("label"), Sense::click());
                if lresp.double_clicked() && !ro {
                    st.prompt = Some(Prompt { kind: PromptFor::GroupLabel(n.id.clone()), text: label.clone(), at: lr.left_bottom(), focus: true });
                }
            }
        } else {
            let fill = color.map_or(p.bg_primary, |c| icons::mix(p.bg_primary, c, 0.08));
            painter.rect(r, 8.0 * z.min(1.0), fill, Stroke::new(if sel { 2.0 } else { 1.5 }, if sel { p.accent } else { edge_c }), egui::StrokeKind::Inside);
            // File and web page cards show their name above, as set.
            let named = matches!(n.kind, Kind::File { .. } | Kind::Link(_));
            let show_label = match cf.labels.as_str() {
                "never" => false,
                "hover" => ui.rect_contains_pointer(r.expand(20.0)),
                _ => true,
            };
            if named && show_label && !privacy {
                let label = match &n.kind {
                    Kind::File { file, subpath } => format!("{}{subpath}", paths::display_name(file)),
                    Kind::Link(u) => match ws.web.peek(u) {
                        Some(Ok(pg)) if !pg.title.is_empty() => pg.title,
                        _ => u.clone(),
                    },
                    _ => String::new(),
                };
                ui.painter().text(r.left_top() - vec2(0.0, 4.0), egui::Align2::LEFT_BOTTOM, label, theme::body(theme::UI_SMALL * z.clamp(0.6, 1.5)), p.text_muted);
            }
            edit_lost |= card(ui, ws, p, path, &n, r, z, st.editing.as_deref() == Some(&n.id), &mut st.buf, &mut changed_text, look, sel && !ro);
        }
        let title = match &n.kind {
            Kind::Text(t) => t.lines().next().unwrap_or("").to_string(),
            Kind::File { file, .. } => paths::display_name(file).to_string(),
            Kind::Link(u) => u.clone(),
            Kind::Group { label } => label.clone(),
        };
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Group, true, sel, format!("Canvas card {title}")));
        if resp.drag_started() && st.editing.as_deref() != Some(&n.id) && !ro {
            if !sel {
                select = Some((n.id.clone(), ui.input(|i| i.modifiers.shift)));
            }
            let clone = ui.input(|i| if cfg!(target_os = "macos") { i.modifiers.alt } else { i.modifiers.ctrl });
            begin_drag = Some((n.id.clone(), clone));
        }
        if resp.clicked() {
            select = Some((n.id.clone(), ui.input(|i| i.modifiers.shift)));
        }
        if resp.double_clicked() {
            match &n.kind {
                Kind::Text(_) if ro => {}
                Kind::Text(t) => {
                    start_edit = Some(n.id.clone());
                    st.buf = t.clone();
                }
                Kind::File { file, subpath } => open = Some(format!("{file}{subpath}")),
                Kind::Link(u) => ws.actions.push(Action::OpenExternal(u.clone())),
                Kind::Group { .. } => {}
            }
        }
        if !ro {
            let multi = sel && st.selected.len() > 1;
            resp.context_menu(|ui| {
                ui.set_min_width(180.0);
                let ids = if multi { st.selected.clone() } else { vec![n.id.clone()] };
                if let Some(m) = node_menu(ui, ws, p, &n, &ids) {
                    menu = Some(m);
                    ui.close();
                }
            });
            if resp.secondary_clicked() && !sel {
                select = Some((n.id.clone(), false));
            }
        }
        // Resize from the bottom-right corner of a selected card.
        if sel && !ro {
            let h = Rect::from_center_size(r.right_bottom(), vec2(12.0, 12.0));
            let hr = ui.interact(h, nid.with("resize"), Sense::drag()).on_hover_cursor(egui::CursorIcon::ResizeNwSe);
            painter.rect_filled(Rect::from_center_size(r.right_bottom() - vec2(2.0, 2.0), vec2(6.0, 6.0)), 1.0, p.accent);
            if hr.drag_started() {
                begin_resize = Some(n.id.clone());
            }
        }
        // Connection dots on the hovered or selected card.
        let show_dots = !ro && !n.is_group() && (sel || ui.rect_contains_pointer(r.expand(14.0))) && st.editing.is_none();
        if show_dots {
            for s in Side::ALL {
                let (ax, ay) = n.anchor(s);
                let at = to_screen(ax, ay);
                let dr = ui.interact(Rect::from_center_size(at, vec2(14.0, 14.0)), nid.with(("dot", s as u8)), Sense::drag()).on_hover_cursor(egui::CursorIcon::Crosshair);
                painter.circle(at, if dr.hovered() { 6.0 } else { 4.5 }, p.bg_primary, Stroke::new(1.5, p.accent));
                if dr.drag_started() {
                    st.linking = Some((n.id.clone(), s, at));
                }
                if dr.dragged()
                    && let Some(l) = &mut st.linking
                {
                    l.2 = ui.input(|i| i.pointer.hover_pos()).unwrap_or(l.2);
                }
            }
        }
    }
    if draw_edges {
        edges(ui, p, &c, &st, &screen_rect, &mut remove, &mut select, &mut menu, look, ro);
    }

    // ---- drawing a connection ---------------------------------------------
    if let Some((from, side, to)) = st.linking.clone() {
        if let Some(n) = c.node(&from) {
            let (ax, ay) = n.anchor(side);
            let a = to_screen(ax, ay);
            let (nx, ny) = side.normal();
            let d = (a.distance(to) * 0.4).clamp(20.0, 150.0);
            let shape = egui::epaint::CubicBezierShape::from_points_stroke([a, a + vec2(nx as f32, ny as f32) * d, to, to], false, Color32::TRANSPARENT, Stroke::new(2.0, p.accent));
            painter.add(shape);
        }
        if !ui.input(|i| i.pointer.any_down()) {
            st.linking = None;
            let (cx, cy) = to_canvas(to);
            if let Some(target) = c.nodes.iter().rev().find(|n| n.id != from && !n.is_group() && n.contains(cx, cy)).cloned()
                && let Some(src) = c.node(&from).cloned()
            {
                let (sx, sy) = src.anchor(side);
                let id = c.new_id(seed(ui));
                c.edges.push(Edge::new(id, from, side, target.id.clone(), Canvas::facing(&target, sx, sy)));
            }
        }
    }

    // ---- the selection box --------------------------------------------------
    if let Some(a) = st.boxing {
        let b = now_pointer.unwrap_or(a);
        let r = Rect::from_two_pos(a, b);
        painter.rect(r, 2.0, p.accent.gamma_multiply(0.1), Stroke::new(1.0, p.accent), egui::StrokeKind::Inside);
        if !ui.input(|i| i.pointer.primary_down()) {
            st.boxing = None;
            if !ui.input(|i| i.modifiers.shift) {
                st.selected.clear();
            }
            // Cards the box touches; groups only when inside it.
            for n in &c.nodes {
                let nr = screen_rect(n);
                let hit = if n.is_group() { r.contains_rect(nr) } else { r.intersects(nr) };
                if hit && !st.selected.contains(&n.id) {
                    st.selected.push(n.id.clone());
                }
            }
        }
    }

    // ---- Mod+drag: a box for a new card of that size -------------------------
    if let Some(a) = st.sizing {
        let b = now_pointer.unwrap_or(a);
        let r = Rect::from_two_pos(a, b);
        painter.rect(r, 8.0 * z.min(1.0), p.accent.gamma_multiply(0.05), Stroke::new(1.5, p.accent), egui::StrokeKind::Inside);
        if !ui.input(|i| i.pointer.primary_down()) {
            st.sizing = None;
            let (x0, y0) = to_canvas(r.min);
            let (x1, y1) = to_canvas(r.max);
            let (w, h) = ((x1 - x0).max(60.0), (y1 - y0).max(40.0));
            let boxed = (x0, y0, w, h);
            match cf.mod_drag.as_str() {
                "menu" => st.add_menu = Some((b, boxed)),
                what => add_item(ui, &mut c, &mut st, sid, what, boxed, b),
            }
        }
    }
    if let Some((at, boxed)) = st.add_menu {
        let mut pick = None;
        let area = egui::Area::new(sid.with("add-menu")).order(egui::Order::Foreground).fixed_pos(at).show(ui.ctx(), |ui| {
            egui::Frame::menu(ui.style()).show(ui, |ui| {
                for (what, label) in [("card", "Add card"), ("note", "Add note from vault"), ("media", "Add media from vault"), ("webpage", "Add web page"), ("group", "Create group")] {
                    if ui.button(tr(label)).clicked() {
                        pick = Some(what);
                    }
                }
            });
        });
        if let Some(what) = pick {
            st.add_menu = None;
            add_item(ui, &mut c, &mut st, sid, what, boxed, at);
        } else if area.response.clicked_elsewhere() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            st.add_menu = None;
        }
    }

    // ---- dragging and resizing (with snapping) ------------------------------
    if let Some((id, clone)) = begin_drag {
        let mut ids: Vec<String> = if st.selected.contains(&id) { st.selected.clone() } else { vec![id.clone()] };
        if !ids.contains(&id) {
            ids = vec![id.clone()];
        }
        // A group takes what is inside it along.
        let inside: Vec<String> = c
            .nodes
            .iter()
            .filter(|g| g.is_group() && ids.contains(&g.id))
            .flat_map(|g| c.nodes.iter().filter(|o| o.id != g.id && g.encloses(o)).map(|o| o.id.clone()))
            .collect();
        for o in inside {
            if !ids.contains(&o) {
                ids.push(o);
            }
        }
        let mut primary = id.clone();
        if clone {
            let k = ids.iter().position(|x| *x == id).unwrap_or(0);
            ids = c.duplicate(&ids, 0.0, 0.0, seed(ui));
            primary = ids[k].clone();
            st.selected = ids.clone();
        }
        let origin = c.nodes.iter().filter(|n| ids.contains(&n.id)).map(|n| (n.id.clone(), n.x, n.y)).collect();
        st.drag = Some(Drag { primary, origin, total: Vec2::ZERO });
    }
    if let Some(d) = &mut st.drag {
        if ui.input(|i| i.pointer.primary_down()) {
            d.total += ui.input(|i| i.pointer.delta()) / z;
            let (shift, no_snap) = ui.input(|i| (i.modifiers.shift, if cfg!(target_os = "macos") { i.modifiers.ctrl } else { i.modifiers.alt }));
            let mut dx = d.total.x as f64;
            let mut dy = d.total.y as f64;
            if shift {
                if dx.abs() > dy.abs() { dy = 0.0 } else { dx = 0.0 }
            }
            if !no_snap && let Some(&(_, ox, oy)) = d.origin.iter().find(|o| o.0 == d.primary) {
                let moving: Vec<&String> = d.origin.iter().map(|o| &o.0).collect();
                if let Some(n) = c.node(&d.primary) {
                    let (sx, sy) = snap(&c, &moving, ox + dx, oy + dy, n.w, n.h, (8.0 / z) as f64, cf.snap_grid, cf.snap_objects);
                    if !(shift && dx == 0.0) {
                        dx = sx - ox;
                    }
                    if !(shift && dy == 0.0) {
                        dy = sy - oy;
                    }
                }
            }
            for (id, ox, oy) in d.origin.clone() {
                if let Some(n) = c.nodes.iter_mut().find(|n| n.id == id) {
                    n.x = ox + dx;
                    n.y = oy + dy;
                }
            }
        } else {
            st.drag = None;
        }
    }
    if let Some(id) = begin_resize
        && let Some(n) = c.node(&id)
    {
        st.resize = Some((id, n.w, n.h, Vec2::ZERO));
    }
    if let Some((id, w0, h0, total)) = &mut st.resize {
        if ui.input(|i| i.pointer.primary_down()) {
            *total += ui.input(|i| i.pointer.delta()) / z;
            let no_snap = ui.input(|i| if cfg!(target_os = "macos") { i.modifiers.ctrl } else { i.modifiers.alt });
            if let Some(n) = c.nodes.iter_mut().find(|n| n.id == *id) {
                let (mut w, mut h) = ((*w0 + total.x as f64).max(60.0), (*h0 + total.y as f64).max(40.0));
                if cf.snap_grid && !no_snap {
                    w = ((n.x + w) / GRID).round() * GRID - n.x;
                    h = ((n.y + h) / GRID).round() * GRID - n.y;
                }
                n.w = w.max(60.0);
                n.h = h.max(40.0);
            }
        } else {
            st.resize = None;
        }
    }

    // ---- apply ------------------------------------------------------------
    if let Some((id, add)) = select {
        if add {
            if let Some(i) = st.selected.iter().position(|s| *s == id) {
                st.selected.remove(i);
            } else {
                st.selected.push(id);
            }
        } else {
            st.selected = vec![id];
        }
    }
    if let Some(m) = menu {
        apply_menu(ui, ws, &mut c, &mut st, path, rect, m);
    }
    if let Some((id, t)) = changed_text
        && let Some(n) = c.nodes.iter_mut().find(|n| n.id == id)
    {
        n.kind = Kind::Text(t);
    }
    if let Some(id) = start_edit {
        st.editing = Some(id.clone());
        ui.memory_mut(|m| m.request_focus(sid.with(("edit", &id))));
    }
    // A click on the board ends editing and clears the selection.
    if bg.clicked() {
        st.selected.clear();
        st.editing = None;
        ui.memory_mut(|m| m.request_focus(sid.with("bg")));
    }
    if bg.double_clicked()
        && !ro
        && let Some(at) = now_pointer
    {
        let (x, y) = to_canvas(at);
        let id = c.new_id(seed(ui));
        c.nodes.push(Node::new(id.clone(), Kind::Text(String::new()), x - 125.0, y - 30.0, 250.0, 60.0));
        st.selected = vec![id.clone()];
        st.editing = Some(id.clone());
        st.buf.clear();
        ui.memory_mut(|m| m.request_focus(sid.with(("edit", &id))));
    }
    // Files dropped from the file list become cards.
    let dropped: Vec<String> = bg
        .dnd_release_payload::<String>()
        .map(|s| vec![(*s).clone()])
        .or_else(|| bg.dnd_release_payload::<super::explorer::DraggedFiles>().map(|d| d.0.clone()))
        .unwrap_or_default();
    if let Some(at) = now_pointer.filter(|_| !dropped.is_empty() && !ro) {
        let (mut x, y) = to_canvas(at);
        for f in dropped.into_iter().filter(|f| ws.vault.is_file(f) && f != path) {
            let id = c.new_id(seed(ui) ^ x.to_bits());
            let (w, h) = if paths::is_markdown(&f) { (400.0, 400.0) } else { (400.0, 300.0) };
            c.nodes.push(Node::new(id, Kind::File { file: f, subpath: String::new() }, x, y, w, h));
            x += w + 40.0;
        }
    }
    // Keys: Delete removes the selection, Escape ends editing.
    let typing = ui.ctx().egui_wants_keyboard_input() && st.editing.is_none();
    if st.editing.is_none() && !typing && st.picking.is_none() && ui.rect_contains_pointer(rect) && ui.input(|i| i.modifiers.command && i.key_pressed(egui::Key::A)) {
        st.selected = c.nodes.iter().map(|n| n.id.clone()).collect();
    }
    if st.editing.is_none() && !typing && !ro && ui.rect_contains_pointer(rect) && ui.input(|i| i.key_pressed(egui::Key::Delete) || i.key_pressed(egui::Key::Backspace)) {
        remove.append(&mut st.selected);
    }
    // Shift+1 fits everything, Shift+2 the selection; Mod+Z / Mod+Y undo
    // and redo.
    let mut undid = false;
    if st.editing.is_none() && !typing && ui.rect_contains_pointer(rect) {
        let (k1, k2, undo, redo) = ui.input_mut(|i| {
            (
                i.consume_key(egui::Modifiers::SHIFT, egui::Key::Num1),
                i.consume_key(egui::Modifiers::SHIFT, egui::Key::Num2),
                i.consume_key(egui::Modifiers::COMMAND, egui::Key::Z),
                i.consume_key(egui::Modifiers::COMMAND, egui::Key::Y) || i.consume_key(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, egui::Key::Z),
            )
        });
        if k1 {
            fit(&mut st, &c, rect);
        }
        if k2 {
            let sel = st.selected.clone();
            zoom_to(&mut st, &c, &sel, rect);
        }
        if undo && !ro && let Some(prev) = st.undo.pop() {
            st.redo.push(c.to_text());
            c = Canvas::parse(&prev);
            undid = true;
        }
        if redo && !ro && let Some(next) = st.redo.pop() {
            st.undo.push(c.to_text());
            c = Canvas::parse(&next);
            undid = true;
        }
    }
    if edit_lost || st.editing.is_some() && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        st.editing = None;
    }
    if !remove.is_empty() {
        c.remove_nodes(&remove);
        st.selected.retain(|s| !remove.contains(s));
    }
    // A text card left empty is removed.
    if let Some(id) = was_editing
        && st.editing.as_ref() != Some(&id)
        && c.node(&id).is_some_and(|n| matches!(&n.kind, Kind::Text(t) if t.trim().is_empty()))
    {
        c.remove_nodes(&[id]);
    }

    let (cx, cy) = to_canvas(rect.center());
    let was_picking = st.picking.clone();
    let tool = if exporting.is_some() { None } else { controls(ui, ws, p, rect, &mut st, &c) };
    match tool {
        Some("group") => group_selection(&mut c, &mut st, (cx, cy), seed(ui)),
        Some(what @ ("card" | "note" | "media")) => {
            let (w, h) = if what == "card" { (250.0, 60.0) } else { (400.0, 400.0) };
            add_item(ui, &mut c, &mut st, sid, what, (cx - w / 2.0, cy - h / 2.0, w, h), rect.center());
            if what != "card" && was_picking.is_some() && st.picking == was_picking {
                st.picking = None;
            }
        }
        Some("undo") => {
            if let Some(prev) = st.undo.pop() {
                st.redo.push(c.to_text());
                c = Canvas::parse(&prev);
                undid = true;
            }
        }
        Some("redo") => {
            if let Some(next) = st.redo.pop() {
                st.undo.push(c.to_text());
                c = Canvas::parse(&next);
                undid = true;
            }
        }
        _ => {}
    }
    if let Some(what) = st.picking.clone()
        && let Some(f) = picker(ui, ws, p, rect, &mut st, &what, path, was_picking.as_ref() != Some(&what))
    {
        match what {
            Picking::Swap(id) => {
                if let Some(n) = c.nodes.iter_mut().find(|n| n.id == id) {
                    n.kind = Kind::File { file: f, subpath: String::new() };
                }
            }
            Picking::Background(id) => {
                if let Some(n) = c.nodes.iter_mut().find(|n| n.id == id) {
                    n.set_extra("background", Some(serde_json::Value::String(f)));
                }
            }
            Picking::Note | Picking::Media => {
                let id = c.new_id(seed(ui));
                let (x, y, w, h) = st.place.take().unwrap_or_else(|| {
                    let (w, h) = if paths::is_markdown(&f) { (400.0, 400.0) } else { (400.0, 300.0) };
                    (cx - w / 2.0, cy - h / 2.0, w, h)
                });
                c.nodes.push(Node::new(id.clone(), Kind::File { file: f, subpath: String::new() }, x, y, w, h));
                st.selected = vec![id];
            }
        }
    }
    if st.picking.is_none() && was_picking.is_some() {
        st.place = None;
    }
    if let Some(done) = prompt(ui, p, sid, &mut st) {
        apply_prompt(&mut c, &mut st, done, seed(ui));
    }
    if !ui.input(|i| i.pointer.any_down()) {
        st.recorded = false;
    }
    if c != before {
        // One undo step per press (a drag changes things every frame).
        if !undid && !st.recorded {
            st.undo.push(before.to_text());
            if st.undo.len() > 100 {
                st.undo.remove(0);
            }
            st.redo.clear();
            st.recorded = ui.input(|i| i.pointer.any_down());
        }
        if let Some(b) = ws.buffers.get_mut(path) {
            b.set_text(c.to_text());
            ws.on_edited();
        }
    }
    if let Some(lt) = open {
        ws.actions.push(Action::OpenLink { linktext: lt, source: path.to_string(), new_tab: true });
    }
    // Exporting: each tile is drawn, then pictured, then put in place.
    if let Some(job) = exporting {
        let mut done = None;
        if let Ok(mut j) = job.lock() {
            let shot = st.shot.lock().ok().and_then(|mut s| s.take());
            if let Some(img) = shot {
                let ppp = ui.ctx().pixels_per_point();
                let part = img.region(&rect, Some(ppp));
                let [w, h] = part.resolution();
                let raw: Vec<u8> = part.pixels().iter().flat_map(|c| c.to_srgba_unmultiplied()).collect();
                let at = j.tiles[j.next] * ppp;
                if let (Some(tile), Some(out)) = (image::RgbaImage::from_raw(w as u32, h as u32, raw), j.image.as_mut()) {
                    image::imageops::replace(out, &tile, at.x.round() as i64, at.y.round() as i64);
                }
                j.next += 1;
                j.wait = 0;
                if j.next >= j.tiles.len() {
                    done = j.image.take();
                }
            } else if j.wait == 1 {
                // The tile has been drawn once: picture the next frame.
                let (slot, ctx) = (st.shot.clone(), ui.ctx().clone());
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::ScreenshotCallback::new(move |img| {
                    if let Ok(mut s) = slot.lock() {
                        *s = Some(img);
                    }
                    ctx.request_repaint();
                })));
                j.wait = 2;
            } else if j.wait > 200 {
                done = Some(image::RgbaImage::new(0, 0));
            } else {
                j.wait += 1;
            }
            if done.is_some() {
                (st.pan, st.zoom) = j.restore;
                st.selected = j.selected.clone();
            }
        }
        ui.ctx().request_repaint();
        if let Some(img) = done {
            st.export = None;
            let mut out = std::io::Cursor::new(vec![]);
            if img.width() > 0 && img.write_to(&mut out, image::ImageFormat::Png).is_ok() {
                save_export(ws, path, &out.into_inner());
            } else {
                ws.notice("Could not export the canvas.");
            }
        }
    }
    ui.data_mut(|d| d.insert_temp(sid, st));
}

/// Save an exported picture: where the user picks (next to the canvas in
/// tests).
fn save_export(ws: &mut Workspace, path: &str, png: &[u8]) {
    let name = format!("{}.png", paths::stem(path));
    if cfg!(test) {
        let dest = ws.vault.available_path(path.trim_end_matches(".canvas"), "png");
        match ws.vault.write_bytes(&dest, png) {
            Ok(()) => ws.index.sync(&ws.vault),
            Err(e) => ws.notice(format!("Could not export: {e}")),
        }
        return;
    }
    if let Some(dest) = rfd::FileDialog::new().set_title(tr("Export as image")).set_file_name(&name).add_filter("PNG", &["png"]).save_file() {
        match std::fs::write(&dest, png) {
            Ok(()) => ws.notice(format!("Exported to {}", dest.display())),
            Err(e) => ws.notice(format!("Could not export: {e}")),
        }
    }
}

/// Turn text card `id` into note `name` (in the new note location), and
/// the card into a card of that note.
fn convert(ws: &mut Workspace, c: &mut Canvas, path: &str, id: &str, name: &str) {
    let Some(Kind::Text(text)) = c.node(id).map(|n| n.kind.clone()) else { return };
    if let Err(m) = paths::validate_name(name) {
        ws.notice(m);
        return;
    }
    let parent = ws.vault.new_file_parent(&ws.config.app.str("newFileLocation"), &ws.config.app.str("newFileFolderPath"), Some(path));
    let stem = if parent.is_empty() { name.to_string() } else { format!("{parent}/{name}") };
    let file = ws.vault.available_path(&stem, "md");
    match ws.vault.create(&file, &text) {
        Ok(()) => {
            ws.index.sync(&ws.vault);
            if let Some(n) = c.nodes.iter_mut().find(|n| n.id == id) {
                n.kind = Kind::File { file, subpath: String::new() };
            }
        }
        Err(e) => ws.notice(format!("Could not create note: {e}")),
    }
}

fn seed(ui: &Ui) -> u64 {
    (ui.input(|i| i.time) * 1e6) as u64
}

fn fit(st: &mut State, c: &Canvas, rect: Rect) {
    st.fitted = true;
    let Some((x0, y0, x1, y1)) = c.bounds() else {
        st.zoom = 1.0;
        st.pan = -rect.size() / 2.0;
        return;
    };
    let (w, h) = ((x1 - x0) as f32 + 160.0, (y1 - y0) as f32 + 160.0);
    st.zoom = (rect.width() / w).min(rect.height() / h).clamp(0.1, 1.0);
    let center = vec2((x0 + x1) as f32 / 2.0, (y0 + y1) as f32 / 2.0);
    st.pan = center - rect.size() / 2.0 / st.zoom;
}

fn zoom_at(st: &mut State, rect: Rect, at: Pos2, factor: f32) {
    let before = st.pan + (at - rect.min) / st.zoom;
    st.zoom = (st.zoom * factor).clamp(0.1, 4.0);
    st.pan = before - (at - rect.min) / st.zoom;
}

/// A card's content.
#[allow(clippy::too_many_arguments)]
/// Returns true when the card being edited lost focus.
fn card(ui: &mut Ui, ws: &mut Workspace, p: &Palette, path: &str, n: &Node, r: Rect, z: f32, editing: bool, buf: &mut String, changed: &mut Option<(String, String)>, look: Look, live: bool) -> bool {
    let inner = r.shrink2(vec2(12.0 * z, 8.0 * z));
    if inner.width() < 4.0 || inner.height() < 4.0 {
        return false;
    }
    let sid = super::groups::pane_id(("canvas", path));
    if editing {
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(inner));
        let te = egui::TextEdit::multiline(buf).id(sid.with(("edit", &n.id))).frame(egui::Frame::NONE).font(theme::text(16.0 * z)).desired_width(inner.width()).desired_rows(1);
        let out = child.add(te).accessible_name("Card text");
        if out.changed() {
            *changed = Some((n.id.clone(), buf.clone()));
        }
        return out.lost_focus();
    }
    let base = 16.0 * z;
    let rough = z < look.detail_zoom || look.privacy;
    match &n.kind {
        Kind::Text(t) => {
            if rough {
                placeholder(ui, p, inner, t.lines().count().max(1));
                return false;
            }
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(inner).id_salt(("card", &n.id)));
            child.set_clip_rect(inner.intersect(ui.clip_rect()));
            super::reader::render_fragment(&mut child, ws, p, path, t, base);
        }
        Kind::File { file, subpath } => {
            if paths::is_image(file) {
                let uri = paths::file_uri(&ws.vault.abs(file));
                egui::Image::new(uri).fit_to_exact_size(r.size()).corner_radius(8.0 * z.min(1.0)).paint_at(ui, r.shrink(1.0));
            } else if paths::is_markdown(file) {
                if rough {
                    placeholder(ui, p, inner, 6);
                    return false;
                }
                let text = ws.buffers.get(file).map(|b| b.text.clone()).or_else(|| ws.vault.read(file).ok()).unwrap_or_default();
                let (section, _) = super::reader::extract_section(&text, subpath);
                let body = links::frontmatter_range(&section).map_or(section.as_str(), |r| &section[r.end..]).to_string();
                let mut child = ui.new_child(egui::UiBuilder::new().max_rect(inner).id_salt(("card", &n.id)));
                child.set_clip_rect(inner.intersect(ui.clip_rect()));
                // The whole note comes with its title and properties.
                if subpath.is_empty() {
                    if ws.config.app.bool("showInlineTitle") {
                        child.label(RichText::new(paths::stem(file)).font(egui::FontId::new(base * theme::HEADING_SCALE[0], super::editor::bold_family(&child))).color(p.text_normal));
                        child.add_space(base * 0.5);
                    }
                    if ws.config.app.str("propertiesInDocument") == "visible" {
                        super::properties::still(&mut child, ws, p, &text, base);
                    }
                }
                super::reader::render_fragment(&mut child, ws, p, file, &body, base);
            } else {
                ui.painter().text(inner.center(), egui::Align2::CENTER_CENTER, paths::basename(file), theme::body(base), p.text_muted);
            }
        }
        Kind::Link(u) => {
            if rough {
                placeholder(ui, p, inner, 6);
                return false;
            }
            // The page itself, or in reader mode if it can't be drawn.
            let page = if cfg!(test) { ws.web.peek(u) } else { ws.web.get(u, ui.ctx()) };
            if let Some(Ok(pg)) = &page {
                // Its edge moves the card.
                let mut child = ui.new_child(egui::UiBuilder::new().max_rect(r.shrink(if live { 5.0 } else { 2.0 })).id_salt(("web", &n.id)));
                child.set_clip_rect(r.intersect(ui.clip_rect()));
                if super::web::card(&mut child, ws, p, (path, &n.id), u, pg, z, live) {
                    return false;
                }
            }
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(inner).id_salt(("card", &n.id)));
            child.set_clip_rect(inner.intersect(ui.clip_rect()));
            match page {
                Some(Ok(pg)) => {
                    if !pg.title.is_empty() {
                        child.label(RichText::new(&pg.title).strong().size(base * 1.2).color(p.text_normal));
                    }
                    super::reader::render_fragment(&mut child, ws, p, "", &pg.markdown, base);
                }
                Some(Err(_)) => {
                    child.label(RichText::new(tr("This page didn’t load.")).size(base).color(p.text_muted));
                }
                None => {
                    icons::paint(child.painter(), Rect::from_min_size(inner.min, vec2(16.0 * z, 16.0 * z)), Icon::Named("globe"), p.text_muted);
                    child.painter().text(inner.min + vec2(22.0 * z, 0.0), egui::Align2::LEFT_TOP, u, theme::body(base * 0.9), p.text_accent);
                }
            }
        }
        Kind::Group { .. } => {}
    }
    false
}

fn placeholder(ui: &Ui, p: &Palette, r: Rect, lines: usize) {
    let h = (r.height() / (lines as f32 * 2.0)).clamp(2.0, 10.0);
    for k in 0..lines.min(12) {
        let y = r.top() + k as f32 * h * 2.0;
        if y + h > r.bottom() {
            break;
        }
        ui.painter().rect_filled(Rect::from_min_size(pos2(r.left(), y), vec2(r.width() * if k % 3 == 2 { 0.6 } else { 0.9 }, h)), 2.0, p.border);
    }
}

/// Edges as curves between card sides, with arrow heads and labels.
#[allow(clippy::too_many_arguments)]
fn edges(ui: &mut Ui, p: &Palette, c: &Canvas, st: &State, screen: &dyn Fn(&Node) -> Rect, remove: &mut Vec<String>, select: &mut Option<(String, bool)>, menu: &mut Option<MenuPick>, look: Look, ro: bool) {
    let z = st.zoom;
    for e in &c.edges {
        let (Some(a), Some(b)) = (c.node(&e.from), c.node(&e.to)) else { continue };
        let (ra, rb) = (screen(a), screen(b));
        let fs = e.from_side.unwrap_or_else(|| Canvas::facing(a, b.x + b.w / 2.0, b.y + b.h / 2.0));
        let ts = e.to_side.unwrap_or_else(|| Canvas::facing(b, a.x + a.w / 2.0, a.y + a.h / 2.0));
        let pt = |r: Rect, s: Side| match s {
            Side::Top => r.center_top(),
            Side::Right => r.right_center(),
            Side::Bottom => r.center_bottom(),
            Side::Left => r.left_center(),
        };
        let (p0, p3) = (pt(ra, fs), pt(rb, ts));
        let d = (p0.distance(p3) * 0.4).clamp(20.0 * z, 150.0 * z.max(0.5));
        let n = |s: Side| {
            let (x, y) = s.normal();
            vec2(x as f32, y as f32)
        };
        let (c1, c2) = (p0 + n(fs) * d, p3 + n(ts) * d);
        let color = color_of(p, &e.color).unwrap_or(p.text_muted);
        let selected = st.selected.contains(&e.id);
        let stroke = Stroke::new(if selected { 3.0 } else { 2.0 } * z.clamp(0.5, 1.5), if selected { p.accent } else { color });
        ui.painter().add(egui::epaint::CubicBezierShape::from_points_stroke([p0, c1, c2, p3], false, Color32::TRANSPARENT, stroke));
        let head = |tip: Pos2, from: Pos2| {
            let dir = (tip - from).normalized();
            let s = 10.0 * z.clamp(0.5, 1.5);
            let side = vec2(-dir.y, dir.x) * s * 0.5;
            ui.painter().add(egui::Shape::convex_polygon(vec![tip, tip - dir * s + side, tip - dir * s - side], stroke.color, Stroke::NONE));
        };
        if e.to_arrow {
            head(p3, c2);
        }
        if e.from_arrow {
            head(p0, c1);
        }
        // The middle of the curve: its label, and where it is picked.
        let mid = egui::epaint::CubicBezierShape::from_points_stroke([p0, c1, c2, p3], false, Color32::TRANSPARENT, stroke).sample(0.5);
        let mut hit = Rect::from_center_size(mid, vec2(20.0, 20.0));
        if !e.label.is_empty() {
            let g = ui.painter().layout_no_wrap(e.label.clone(), theme::body(theme::UI_SMALL * z.clamp(0.6, 1.5)), p.text_normal);
            let lr = Rect::from_center_size(mid, g.size() + vec2(12.0, 6.0));
            ui.painter().rect_filled(lr, 4.0, p.bg_primary);
            if look.privacy {
                ui.painter().rect_filled(lr.shrink2(vec2(6.0, 6.0)), 2.0, p.border);
            } else {
                ui.painter().galley(lr.min + vec2(6.0, 3.0), g, p.text_normal);
            }
            hit = hit.union(lr);
        }
        let r = ui.interact(hit, super::groups::pane_id(("canvas-edge", &e.id)), Sense::click());
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Connection {}", e.label).trim_end()));
        if r.clicked() {
            *select = Some((e.id.clone(), ui.input(|i| i.modifiers.shift)));
        }
        if r.double_clicked() && !ro {
            *menu = Some(MenuPick::EdgeLabel(e.id.clone()));
        }
        if ro {
            continue;
        }
        r.context_menu(|ui| {
            ui.set_min_width(180.0);
            if let Some(col) = color_row(ui, p) {
                *menu = Some(MenuPick::Recolor(vec![e.id.clone()], col));
                ui.close();
            }
            ui.separator();
            if ui.button(tr("Edit label")).clicked() {
                *menu = Some(MenuPick::EdgeLabel(e.id.clone()));
                ui.close();
            }
            if !e.label.is_empty() && ui.button(tr("Remove label")).clicked() {
                *menu = Some(MenuPick::RemoveEdgeLabel(e.id.clone()));
                ui.close();
            }
            ui.menu_button(tr("Line direction"), |ui| {
                for (label, from, to) in [("Nondirectional", false, false), ("Unidirectional", false, true), ("Bidirectional", true, true)] {
                    if ui.radio(e.from_arrow == from && e.to_arrow == to, tr(label)).clicked() {
                        *menu = Some(MenuPick::Direction(e.id.clone(), from, to));
                        ui.close();
                    }
                }
            });
            if ui.button(tr("Follow connection")).clicked() {
                *menu = Some(MenuPick::Follow(e.id.clone()));
                ui.close();
            }
            ui.separator();
            if ui.button(tr("Remove")).clicked() {
                remove.push(e.id.clone());
                ui.close();
            }
        });
    }
}

/// The colour swatches of a menu: Some(the colour) when one is picked
/// (Some(None) for none).
fn color_row(ui: &mut Ui, p: &Palette) -> Option<Option<String>> {
    let mut out = None;
    ui.label(egui::RichText::new(tr("Set color")).color(p.text_muted).size(theme::UI_SMALLER));
    ui.horizontal(|ui| {
        let (r, resp) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::click());
        ui.painter().circle_stroke(r.center(), 6.5, Stroke::new(1.0, p.text_muted));
        if resp.on_hover_text(tr("No color")).clicked() {
            out = Some(None);
        }
        for c in ["1", "2", "3", "4", "5", "6"] {
            let col = color_of(p, &Some(c.into())).unwrap_or(p.text_normal);
            let (r, resp) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::click());
            ui.painter().circle_filled(r.center(), 7.0, col);
            if resp.clicked() {
                out = Some(Some(c.to_string()));
            }
        }
    });
    out
}

/// How cards are drawn: text hidden (export privacy) and the zoom below
/// which content gives way to placeholders.
#[derive(Clone, Copy)]
struct Look {
    privacy: bool,
    detail_zoom: f32,
}

/// The board's grid, in canvas units.
const GRID: f64 = 20.0;

/// What a card or connection menu asked for.
enum MenuPick {
    Recolor(Vec<String>, Option<String>),
    Remove(Vec<String>),
    Duplicate(Vec<String>),
    ZoomTo(Vec<String>),
    Align(Vec<String>, Align),
    Distribute(Vec<String>, bool),
    Justify(Vec<String>, bool),
    Arrange(Vec<String>, Arrange),
    Group(Vec<String>),
    Convert(String),
    /// Narrow a file card to a heading (true) or a block.
    Narrow(String, bool),
    Swap(String),
    ChangeUrl(String),
    Reload(String),
    GroupLabel(String),
    SetBackground(String),
    RemoveBackground(String),
    BackgroundStyle(String, &'static str),
    EdgeLabel(String),
    RemoveEdgeLabel(String),
    Direction(String, bool, bool),
    Follow(String),
}

/// A card's menu (for `ids`: the card, or the selection it is in).
fn node_menu(ui: &mut Ui, ws: &Workspace, p: &Palette, n: &Node, ids: &[String]) -> Option<MenuPick> {
    let ids = ids.to_vec();
    let mut out = None;
    let mut pick = |m: MenuPick| out = Some(m);
    if let Some(col) = color_row(ui, p) {
        pick(MenuPick::Recolor(ids.clone(), col));
    }
    ui.separator();
    if ids.len() > 1 {
        ui.menu_button(tr("Align"), |ui| {
            for (label, a) in [("Align left", Align::Left), ("Align center", Align::Center), ("Align right", Align::Right), ("Align top", Align::Top), ("Align middle", Align::Middle), ("Align bottom", Align::Bottom)] {
                if ui.button(tr(label)).clicked() {
                    pick(MenuPick::Align(ids.clone(), a));
                }
            }
        });
        if ids.len() > 2 {
            ui.menu_button(tr("Distribute"), |ui| {
                if ui.button(tr("Distribute horizontal spacing")).clicked() {
                    pick(MenuPick::Distribute(ids.clone(), true));
                }
                if ui.button(tr("Distribute vertical spacing")).clicked() {
                    pick(MenuPick::Distribute(ids.clone(), false));
                }
            });
        }
        ui.menu_button(tr("Justify"), |ui| {
            if ui.button(tr("Justify horizontally")).clicked() {
                pick(MenuPick::Justify(ids.clone(), true));
            }
            if ui.button(tr("Justify vertically")).clicked() {
                pick(MenuPick::Justify(ids.clone(), false));
            }
        });
        ui.menu_button(tr("Arrange"), |ui| {
            for (label, a) in [("Arrange in a row", Arrange::Row), ("Arrange in a column", Arrange::Column), ("Arrange in a grid", Arrange::Grid)] {
                if ui.button(tr(label)).clicked() {
                    pick(MenuPick::Arrange(ids.clone(), a));
                }
            }
        });
        if ui.button(tr("Create group")).clicked() {
            pick(MenuPick::Group(ids.clone()));
        }
    } else {
        match &n.kind {
            Kind::Text(_) => {
                if ui.button(tr("Convert to file...")).clicked() {
                    pick(MenuPick::Convert(n.id.clone()));
                }
            }
            Kind::File { file, .. } => {
                if paths::is_markdown(file) {
                    if ui.button(tr("Narrow to heading...")).clicked() {
                        pick(MenuPick::Narrow(n.id.clone(), true));
                    }
                    if ui.button(tr("Narrow to block...")).clicked() {
                        pick(MenuPick::Narrow(n.id.clone(), false));
                    }
                }
                if ui.button(tr("Swap file...")).clicked() {
                    pick(MenuPick::Swap(n.id.clone()));
                }
            }
            Kind::Link(u) => {
                if ui.button(tr("Change URL...")).clicked() {
                    pick(MenuPick::ChangeUrl(n.id.clone()));
                }
                if ui.button(tr("Reload page")).clicked() {
                    pick(MenuPick::Reload(u.clone()));
                }
            }
            Kind::Group { .. } => {
                if ui.button(tr("Edit label")).clicked() {
                    pick(MenuPick::GroupLabel(n.id.clone()));
                }
                let has_bg = n.extra("background").is_some();
                if ui.button(tr(if has_bg { "Replace background" } else { "Set background" })).clicked() {
                    pick(MenuPick::SetBackground(n.id.clone()));
                }
                if has_bg {
                    let cur = n.extra("backgroundStyle").and_then(|v| v.as_str()).unwrap_or("cover").to_string();
                    ui.menu_button(tr("Edit background"), |ui| {
                        for (label, style) in [("Cover", "cover"), ("Keep aspect ratio", "ratio"), ("Repeat", "repeat")] {
                            if ui.radio(cur == style, tr(label)).clicked() {
                                pick(MenuPick::BackgroundStyle(n.id.clone(), style));
                            }
                        }
                    });
                    if ui.button(tr("Remove background")).clicked() {
                        pick(MenuPick::RemoveBackground(n.id.clone()));
                    }
                }
            }
        }
    }
    let _ = ws;
    if ui.button(tr("Zoom to selection")).clicked() {
        pick(MenuPick::ZoomTo(ids.clone()));
    }
    if ui.button(tr("Duplicate")).clicked() {
        pick(MenuPick::Duplicate(ids.clone()));
    }
    ui.separator();
    if ui.button(tr("Remove")).clicked() {
        pick(MenuPick::Remove(ids.clone()));
    }
    out
}

/// Carry out a menu pick.
fn apply_menu(ui: &Ui, ws: &mut Workspace, c: &mut Canvas, st: &mut State, path: &str, rect: Rect, m: MenuPick) {
    let screen_of = |st: &State, x: f64, y: f64| rect.min + (vec2(x as f32, y as f32) - st.pan) * st.zoom;
    match m {
        MenuPick::Recolor(ids, col) => {
            for n in c.nodes.iter_mut().filter(|n| ids.contains(&n.id)) {
                n.color = col.clone();
            }
            for e in c.edges.iter_mut().filter(|e| ids.contains(&e.id)) {
                e.color = col.clone();
            }
        }
        MenuPick::Remove(ids) => {
            c.remove_nodes(&ids);
            st.selected.retain(|s| !ids.contains(s));
        }
        MenuPick::Duplicate(ids) => {
            if let Some((x0, _, x1, _)) = c.bounds_of(&ids) {
                st.selected = c.duplicate(&ids, x1 - x0 + 40.0, 0.0, seed(ui));
            }
        }
        MenuPick::ZoomTo(ids) => zoom_to(st, c, &ids, rect),
        MenuPick::Align(ids, a) => c.align(&ids, a),
        MenuPick::Distribute(ids, across) => c.distribute(&ids, across),
        MenuPick::Justify(ids, across) => c.justify(&ids, across),
        MenuPick::Arrange(ids, a) => c.arrange(&ids, a, 20.0),
        MenuPick::Group(ids) => {
            st.selected = ids;
            group_selection(c, st, (0.0, 0.0), seed(ui));
        }
        MenuPick::Convert(id) => {
            st.selected = vec![id];
            ws.canvas_req = Some((path.to_string(), Request::ConvertPrompt));
        }
        MenuPick::Narrow(id, headings) => {
            let Some(Kind::File { file, .. }) = c.node(&id).map(|n| n.kind.clone()) else { return };
            let text = ws.buffers.get(&file).map(|b| b.text.clone()).or_else(|| ws.vault.read(&file).ok()).unwrap_or_default();
            let mut items = vec![(String::new(), tr("Show entire file"))];
            if headings {
                items.extend(links::parse(&text).headings.iter().map(|h| (format!("#{}", h.text), format!("{} {}", "#".repeat(h.level as usize), h.text))));
            } else {
                items.extend(block_ids(&text).into_iter().map(|(id, line)| (format!("#^{id}"), format!("{line}  ^{id}"))));
            }
            if items.len() == 1 {
                ws.notice(tr("No section found"));
            }
            ws.modal = Some(super::modals::Modal::Pick { kind: super::modals::PickFor::CanvasNarrow(path.to_string(), id), items, query: String::new(), selected: 0 });
        }
        MenuPick::Swap(id) => {
            st.picking = Some(Picking::Swap(id));
            st.query.clear();
        }
        MenuPick::ChangeUrl(id) => {
            if let Some(n) = c.node(&id)
                && let Kind::Link(u) = &n.kind
            {
                st.prompt = Some(Prompt { kind: PromptFor::Url(Some(id.clone())), text: u.clone(), at: screen_of(st, n.x, n.y), focus: true });
            }
        }
        MenuPick::Reload(u) => ws.web.reload(&u),
        MenuPick::GroupLabel(id) => {
            if let Some(n) = c.node(&id)
                && let Kind::Group { label } = &n.kind
            {
                st.prompt = Some(Prompt { kind: PromptFor::GroupLabel(id.clone()), text: label.clone(), at: screen_of(st, n.x, n.y), focus: true });
            }
        }
        MenuPick::SetBackground(id) => {
            st.picking = Some(Picking::Background(id));
            st.query.clear();
        }
        MenuPick::RemoveBackground(id) => {
            if let Some(n) = c.nodes.iter_mut().find(|n| n.id == id) {
                n.set_extra("background", None);
                n.set_extra("backgroundStyle", None);
            }
        }
        MenuPick::BackgroundStyle(id, style) => {
            if let Some(n) = c.nodes.iter_mut().find(|n| n.id == id) {
                n.set_extra("backgroundStyle", Some(serde_json::Value::String(style.into())));
            }
        }
        MenuPick::EdgeLabel(id) => {
            if let Some(e) = c.edges.iter().find(|e| e.id == id) {
                let at = ui.input(|i| i.pointer.interact_pos()).unwrap_or(rect.center());
                st.prompt = Some(Prompt { kind: PromptFor::EdgeLabel(id.clone()), text: e.label.clone(), at, focus: true });
            }
        }
        MenuPick::RemoveEdgeLabel(id) => {
            if let Some(e) = c.edges.iter_mut().find(|e| e.id == id) {
                e.label.clear();
            }
        }
        MenuPick::Direction(id, from, to) => {
            if let Some(e) = c.edges.iter_mut().find(|e| e.id == id) {
                e.from_arrow = from;
                e.to_arrow = to;
            }
        }
        MenuPick::Follow(id) => {
            if let Some(e) = c.edges.iter().find(|e| e.id == id) {
                // Go to the far end: the target, or the source when the
                // target is the one in view.
                let in_view = |nid: &str| c.node(nid).is_some_and(|n| rect.contains(screen_of(st, n.x + n.w / 2.0, n.y + n.h / 2.0)));
                let to = if in_view(&e.to) && !in_view(&e.from) { e.from.clone() } else { e.to.clone() };
                zoom_to(st, c, std::slice::from_ref(&to), rect);
                st.selected = vec![to];
            }
        }
    }
}

/// Block ids in a note: (id, the line's text without it).
fn block_ids(text: &str) -> Vec<(String, String)> {
    text.lines()
        .filter_map(|l| {
            let t = l.trim_end();
            let i = t.rfind(" ^")?;
            let id = &t[i + 2..];
            (!id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')).then(|| (id.to_string(), t[..i].trim().chars().take(60).collect()))
        })
        .collect()
}

/// Add a card of kind `what` in the box (canvas units): straight away, or
/// by asking which file or page.
#[allow(clippy::too_many_arguments)]
fn add_item(ui: &Ui, c: &mut Canvas, st: &mut State, sid: Id, what: &str, (x, y, w, h): (f64, f64, f64, f64), at: Pos2) {
    match what {
        "card" => {
            let id = c.new_id(seed(ui));
            c.nodes.push(Node::new(id.clone(), Kind::Text(String::new()), x, y, w, h));
            st.selected = vec![id.clone()];
            st.editing = Some(id.clone());
            st.buf.clear();
            ui.memory_mut(|m| m.request_focus(sid.with(("edit", &id))));
        }
        "note" | "media" => {
            let want = if what == "note" { Picking::Note } else { Picking::Media };
            st.place = Some((x, y, w, h));
            st.picking = Some(want);
            st.query.clear();
        }
        "webpage" => {
            st.place = Some((x, y, w, h));
            st.prompt = Some(Prompt { kind: PromptFor::Url(None), text: String::new(), at, focus: true });
        }
        "group" => {
            let id = c.new_id(seed(ui));
            c.nodes.insert(0, Node::new(id.clone(), Kind::Group { label: String::new() }, x, y, w, h));
            st.selected = vec![id];
        }
        _ => {}
    }
}

/// "Create group": around the selection (30 units out), or an empty group
/// at `center`.
fn group_selection(c: &mut Canvas, st: &mut State, (cx, cy): (f64, f64), seed: u64) {
    let id = c.new_id(seed);
    let g = match c.bounds_of(&st.selected) {
        None => Node::new(id.clone(), Kind::Group { label: String::new() }, cx - 200.0, cy - 150.0, 400.0, 300.0),
        Some((x0, y0, x1, y1)) => Node::new(id.clone(), Kind::Group { label: String::new() }, x0 - 30.0, y0 - 30.0, x1 - x0 + 60.0, y1 - y0 + 60.0),
    };
    c.nodes.insert(0, g);
    st.selected = vec![id];
}

/// Where a card dragged to (x, y) settles: next to another card's edge or
/// middle within `tol`, else on the grid.
#[allow(clippy::too_many_arguments)]
fn snap(c: &Canvas, moving: &[&String], x: f64, y: f64, w: f64, h: f64, tol: f64, grid: bool, objects: bool) -> (f64, f64) {
    let mut best: [Option<(f64, f64)>; 2] = [None, None];
    if objects {
        for o in c.nodes.iter().filter(|o| !moving.contains(&&o.id)) {
            for (axis, mine, size, other, osize) in [(0, x, w, o.x, o.w), (1, y, h, o.y, o.h)] {
                for off in [0.0, size, size / 2.0] {
                    for edge in [other, other + osize, other + osize / 2.0] {
                        // Middles only line up with middles.
                        if (off == size / 2.0) != (edge == other + osize / 2.0) {
                            continue;
                        }
                        let to = edge - off;
                        let d = (to - mine).abs();
                        if d <= tol && best[axis].is_none_or(|(_, bd)| d < bd) {
                            best[axis] = Some((to, d));
                        }
                    }
                }
            }
        }
    }
    let on_grid = |v: f64| if grid { (v / GRID).round() * GRID } else { v };
    (best[0].map_or_else(|| on_grid(x), |b| b.0), best[1].map_or_else(|| on_grid(y), |b| b.0))
}

/// Fit the nodes `ids` in view.
fn zoom_to(st: &mut State, c: &Canvas, ids: &[String], rect: Rect) {
    let Some((x0, y0, x1, y1)) = c.bounds_of(ids) else { return };
    let (w, h) = ((x1 - x0) as f32 + 160.0, (y1 - y0) as f32 + 160.0);
    st.zoom = (rect.width() / w).min(rect.height() / h).clamp(0.1, 2.0);
    st.pan = vec2((x0 + x1) as f32 / 2.0, (y0 + y1) as f32 / 2.0) - rect.size() / 2.0 / st.zoom;
}

/// The tiles of an export: the whole canvas at 2^`zoom`, or the view.
fn export_job(c: &Canvas, st: &State, rect: Rect, full: bool, zoom: f32, privacy: bool, ppp: f32) -> ExportJob {
    let (origin, size, z) = match (full, c.bounds()) {
        (true, Some((x0, y0, x1, y1))) => {
            let size = vec2((x1 - x0) as f32 + 80.0, (y1 - y0) as f32 + 80.0);
            // At most 16384 pixels a side.
            let z = 2f32.powf(zoom).min(16384.0 / (size.max_elem() * ppp));
            (vec2(x0 as f32 - 40.0, y0 as f32 - 40.0), size, z)
        }
        _ => (st.pan, rect.size() / st.zoom, st.zoom),
    };
    let px = size * z;
    let (nx, ny) = ((px.x / rect.width()).ceil().max(1.0) as usize, (px.y / rect.height()).ceil().max(1.0) as usize);
    let tiles = (0..ny).flat_map(|j| (0..nx).map(move |i| vec2(i as f32 * rect.width(), j as f32 * rect.height()))).collect();
    let out = px * ppp;
    ExportJob {
        origin,
        zoom: z,
        tiles,
        next: 0,
        wait: 0,
        image: Some(image::RgbaImage::new(out.x.ceil() as u32, out.y.ceil() as u32)),
        privacy,
        restore: (st.pan, st.zoom),
        selected: st.selected.clone(),
    }
}

/// A group's background image, as its style says (cover, keep aspect
/// ratio, repeat).
fn group_background(ui: &Ui, ws: &Workspace, n: &Node, r: Rect, z: f32) {
    let Some(bg) = n.extra("background").and_then(|v| v.as_str()) else { return };
    let style = n.extra("backgroundStyle").and_then(|v| v.as_str()).unwrap_or("cover");
    let uri = paths::file_uri(&ws.vault.abs(bg));
    let tex = match ui.ctx().try_load_texture(&uri, egui::TextureOptions::LINEAR, egui::SizeHint::default()) {
        Ok(egui::load::TexturePoll::Ready { texture }) => texture,
        _ => {
            ui.ctx().request_repaint();
            return;
        }
    };
    let rr = r.shrink(1.0);
    let painter = ui.painter_at(rr.intersect(ui.clip_rect()));
    let isz = tex.size;
    let full = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    match style {
        "ratio" => {
            let k = (rr.width() / isz.x).min(rr.height() / isz.y);
            painter.image(tex.id, Rect::from_center_size(rr.center(), isz * k), full, Color32::WHITE);
        }
        "repeat" => {
            let t = isz * z;
            if t.x < 2.0 || t.y < 2.0 {
                return;
            }
            let mut y = rr.top();
            let mut count = 0;
            while y < rr.bottom() && count < 2000 {
                let mut x = rr.left();
                while x < rr.right() && count < 2000 {
                    painter.image(tex.id, Rect::from_min_size(pos2(x, y), t), full, Color32::WHITE);
                    x += t.x;
                    count += 1;
                }
                y += t.y;
            }
        }
        _ => {
            let k = (rr.width() / isz.x).max(rr.height() / isz.y);
            let shown = rr.size() / (isz * k);
            painter.image(tex.id, rr, Rect::from_center_size(pos2(0.5, 0.5), shown), Color32::WHITE);
        }
    }
}

/// The one-line prompt (URL, labels): its text when entered.
fn prompt(ui: &mut Ui, p: &Palette, sid: Id, st: &mut State) -> Option<(PromptFor, String)> {
    let pr = st.prompt.as_mut()?;
    let mut out = None;
    let mut close = false;
    egui::Area::new(sid.with("prompt")).order(egui::Order::Foreground).fixed_pos(pr.at).show(ui.ctx(), |ui| {
        egui::Frame::popup(ui.style()).show(ui, |ui| {
            ui.set_width(320.0);
            let hint = match pr.kind {
                PromptFor::Url(_) => tr("Enter URL"),
                _ => tr("Label"),
            };
            let r = ui.add(egui::TextEdit::singleline(&mut pr.text).desired_width(f32::INFINITY).hint_text(hint.clone())).accessible_name(hint);
            if pr.focus {
                pr.focus = false;
                r.request_focus();
            }
            if r.lost_focus() {
                if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    out = Some((pr.kind.clone(), pr.text.trim().to_string()));
                }
                close = true;
            }
        });
    });
    let _ = p;
    if close {
        st.prompt = None;
    }
    out
}

fn apply_prompt(c: &mut Canvas, st: &mut State, (kind, text): (PromptFor, String), seed: u64) {
    match kind {
        PromptFor::Url(target) => {
            if text.is_empty() {
                st.place = None;
                return;
            }
            let url = if text.contains("://") { text } else { format!("https://{text}") };
            match target {
                Some(id) => {
                    if let Some(n) = c.nodes.iter_mut().find(|n| n.id == id) {
                        n.kind = Kind::Link(url);
                    }
                }
                None => {
                    let (x, y, w, h) = st.place.take().unwrap_or((0.0, 0.0, 400.0, 400.0));
                    let id = c.new_id(seed);
                    c.nodes.push(Node::new(id.clone(), Kind::Link(url), x, y, w, h));
                    st.selected = vec![id];
                }
            }
        }
        PromptFor::GroupLabel(id) => {
            if let Some(n) = c.nodes.iter_mut().find(|n| n.id == id)
                && let Kind::Group { label } = &mut n.kind
            {
                *label = text;
            }
        }
        PromptFor::EdgeLabel(id) => {
            if let Some(e) = c.edges.iter_mut().find(|e| e.id == id) {
                e.label = text;
            }
        }
    }
}

fn is_media(f: &str) -> bool {
    paths::is_image(f) || ["pdf", "mp3", "wav", "ogg", "m4a", "flac", "mp4", "webm", "mov", "mkv"].iter().any(|e| paths::extension(f).eq_ignore_ascii_case(e))
}

/// The vault picker above the toolbar: a search field and matching notes
/// (or media). The file picked, if any.
/// `fresh`: opened this frame (by a click that is not a click away).
#[allow(clippy::too_many_arguments)]
fn picker(ui: &mut Ui, ws: &Workspace, p: &Palette, rect: Rect, st: &mut State, what: &Picking, path: &str, fresh: bool) -> Option<String> {
    let mut picked = None;
    let files: Vec<String> = ws
        .vault
        .files()
        .map(|e| e.path.clone())
        .filter(|f| match what {
            Picking::Note => paths::is_markdown(f),
            Picking::Media => is_media(f),
            Picking::Swap(_) => f != path,
            Picking::Background(_) => paths::is_image(f),
        })
        .collect();
    let hint = match what {
        Picking::Note => "Find a note...",
        Picking::Media => "Find media...",
        Picking::Swap(_) => "Search for file",
        Picking::Background(_) => "Find an image...",
    };
    let empty = if matches!(what, Picking::Background(_)) { "No images found." } else { "No matches found." };
    let area = egui::Area::new(super::groups::pane_id("canvas-picker"))
        .order(egui::Order::Foreground)
        .pivot(egui::Align2::CENTER_BOTTOM)
        .fixed_pos(pos2(rect.center().x, rect.bottom() - 60.0))
        .show(ui.ctx(), |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.set_width(360.0);
                let te = ui.add(egui::TextEdit::singleline(&mut st.query).desired_width(f32::INFINITY).hint_text(tr(hint))).accessible_name("Find a file");
                if !te.has_focus() && !te.lost_focus() {
                    te.request_focus();
                }
                let ranked = europium::fuzzy::rank(&st.query, files, |f| f.clone());
                let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
                if ranked.is_empty() {
                    ui.label(RichText::new(tr(empty)).color(p.text_muted));
                }
                for (k, (f, _)) in ranked.into_iter().take(12).enumerate() {
                    let r = ui.add(egui::Button::new(RichText::new(paths::display_name(&f)).color(p.text_normal)).frame(false).selected(k == 0).min_size(vec2(340.0, 24.0)));
                    if r.on_hover_text(&f).clicked() || k == 0 && enter {
                        picked = Some(f);
                    }
                }
            });
        });
    if picked.is_some() || ui.input(|i| i.key_pressed(egui::Key::Escape)) || area.response.clicked_elsewhere() && !fresh {
        st.picking = None;
    }
    picked
}

/// Zoom, read-only, undo and help buttons on the right, adding tools at the
/// bottom; the tool used.
fn controls(ui: &mut Ui, ws: &mut Workspace, p: &Palette, rect: Rect, st: &mut State, c: &Canvas) -> Option<&'static str> {
    let x = rect.right() - 44.0;
    let mut y = rect.top() + 12.0;
    let mut out = None;
    let groups: [&[(&str, &str)]; 4] = [
        &[("zoom-in", "Zoom in"), ("zoom-out", "Zoom out"), ("maximize", "Zoom to fit")],
        &[(if st.readonly { "lock" } else { "lock-open" }, if st.readonly { "Disable read-only" } else { "Read-only" })],
        &[("undo-2", "Undo"), ("redo-2", "Redo")],
        &[("circle-help", "Canvas help"), ("settings", "Canvas settings")],
    ];
    for g in groups {
        let frame = Rect::from_min_size(pos2(x - 4.0, y - 4.0), vec2(36.0, g.len() as f32 * 32.0 + 8.0));
        ui.painter().rect(frame, 8.0, p.bg_primary, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
        for &(icon, tip) in g {
            let r = Rect::from_min_size(pos2(x, y), vec2(28.0, 28.0));
            let resp = ui.interact(r, Id::unique(("canvas-ctl", tip, super::groups::current_pane())), Sense::click()).on_hover_text(tr(tip));
            let on = tip == "Disable read-only";
            icons::paint_button(ui, &resp, r, Icon::Named(icon), p, icons::Btn::new(p).on(p.bg_primary).size(28.0, 28.0).active(on));
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tip));
            if resp.clicked() {
                match tip {
                    "Zoom in" => zoom_at(st, rect, rect.center(), 1.25),
                    "Zoom out" => zoom_at(st, rect, rect.center(), 0.8),
                    "Zoom to fit" => fit(st, c, rect),
                    "Read-only" | "Disable read-only" => {
                        st.readonly = !st.readonly;
                        st.editing = None;
                        st.picking = None;
                    }
                    "Undo" => out = Some("undo"),
                    "Redo" => out = Some("redo"),
                    "Canvas help" => ws.modal = Some(super::modals::Modal::CanvasHelp { wheel_zooms: cfg(ws).wheel_zooms }),
                    _ => {
                        super::settings::open_at(ui.ctx(), "canvas");
                        ws.settings_open = true;
                    }
                }
            }
            y += 32.0;
        }
        y += 12.0;
    }
    // Zoom level, bottom right.
    ui.painter().text(rect.right_bottom() - vec2(12.0, 34.0), egui::Align2::RIGHT_BOTTOM, format!("{:.0}%", st.zoom * 100.0), theme::body(theme::UI_SMALLER), p.text_faint);
    // Adding things, bottom middle.
    let tools = [("card", "sticky-note", "Add card"), ("note", "file-text", "Add note from vault"), ("media", "image", "Add media from vault"), ("group", "box-select", "Create group")];
    if st.readonly {
        return out;
    }
    let w = tools.len() as f32 * 32.0 + 8.0;
    let bar = Rect::from_center_size(pos2(rect.center().x, rect.bottom() - 32.0), vec2(w, 40.0));
    ui.painter().rect(bar, 8.0, p.bg_primary, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
    for (k, (id, icon, tip)) in tools.into_iter().enumerate() {
        let r = Rect::from_min_size(pos2(bar.left() + 6.0 + k as f32 * 32.0, bar.top() + 6.0), vec2(28.0, 28.0));
        let resp = ui.interact(r, Id::unique(("canvas-tool", id, super::groups::current_pane())), Sense::click()).on_hover_text(tr(tip));
        let on = matches!((id, &st.picking), ("note", Some(Picking::Note)) | ("media", Some(Picking::Media)));
        icons::paint_button(ui, &resp, r, Icon::Named(icon), p, icons::Btn::new(p).on(p.bg_primary).size(28.0, 28.0).active(on));
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tip));
        if resp.clicked() {
            out = Some(id);
        }
    }
    out
}
