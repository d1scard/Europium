//! Graph view and local graph: notes as nodes, links as edges,
//! force-directed, with the original's settings panel (filters, colour
//! groups, display and forces) saved to `.obsidian/graph.json`.

use super::icons::{self, Btn, Icon};
use super::theme::{self, Palette};
use super::{Action, View, Workspace, anim};
use europium::graph::{Forces, Local, Sim, Story};
use europium::i18n::tr;
use europium::paths;
use europium::search::{self, Doc};
use egui::{Align2, Color32, Pos2, Rect, Sense, Stroke, Ui, Vec2, pos2, vec2};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::{Arc, Mutex};

/// Slider position (0..1) to force strength, on a log scale (`jne`).
fn strength(slider: f32, min: f32) -> f32 {
    (min.powf(1.0 - slider) - min) / (1.0 - min)
}

/// Force strength to slider position (`Gne`).
fn slider_pos(v: f32, min: f32) -> f32 {
    1.0 - (v * (1.0 - min) + min).ln() / min.ln()
}

/// The graph's settings, as `graph.json` stores them.
#[derive(Debug, Clone, PartialEq)]
pub struct Opts {
    pub search: String,
    pub show_tags: bool,
    pub show_attachments: bool,
    pub hide_unresolved: bool,
    pub show_orphans: bool,
    /// Colour groups: a search query and its colour (0xRRGGBB).
    pub groups: Vec<(String, u32)>,
    pub show_arrow: bool,
    pub text_fade: f32,
    pub node_size: f32,
    pub line_size: f32,
    /// Slider positions (see [`strength`]) for centre and link force.
    pub center: f32,
    pub repel: f32,
    pub link: f32,
    pub distance: f32,
    /// Collapsed sections: filters, groups, display, forces.
    pub collapsed: [bool; 4],
    pub close: bool,
    // Local graph only.
    pub depth: u32,
    pub incoming: bool,
    pub outgoing: bool,
    pub neighbors: bool,
}

impl Default for Opts {
    fn default() -> Self {
        Opts {
            search: String::new(),
            show_tags: false,
            show_attachments: false,
            hide_unresolved: false,
            show_orphans: true,
            groups: vec![],
            show_arrow: false,
            text_fade: 0.0,
            node_size: 1.0,
            line_size: 1.0,
            center: slider_pos(0.1, 0.01),
            repel: 10.0,
            link: slider_pos(1.0, 0.01),
            distance: 250.0,
            collapsed: [true; 4],
            close: true,
            depth: 1,
            incoming: true,
            outgoing: true,
            neighbors: false,
        }
    }
}

const SECTION_KEYS: [&str; 4] = ["collapse-filter", "collapse-color-groups", "collapse-display", "collapse-forces"];

impl Opts {
    pub fn load(v: &Value) -> Self {
        let d = Opts::default();
        let b = |k: &str, def: bool| v[k].as_bool().unwrap_or(def);
        let f = |k: &str, def: f32| v[k].as_f64().map_or(def, |x| x as f32);
        let groups = v["colorGroups"]
            .as_array()
            .map(|a| a.iter().map(|g| (g["query"].as_str().unwrap_or("").to_string(), g["color"]["rgb"].as_u64().unwrap_or(0) as u32)).collect())
            .unwrap_or_default();
        Opts {
            search: v["search"].as_str().unwrap_or("").to_string(),
            show_tags: b("showTags", d.show_tags),
            show_attachments: b("showAttachments", d.show_attachments),
            hide_unresolved: b("hideUnresolved", d.hide_unresolved),
            show_orphans: b("showOrphans", d.show_orphans),
            groups,
            show_arrow: b("showArrow", d.show_arrow),
            text_fade: f("textFadeMultiplier", d.text_fade),
            node_size: f("nodeSizeMultiplier", d.node_size),
            line_size: f("lineSizeMultiplier", d.line_size),
            center: f("centerStrength", d.center),
            repel: f("repelStrength", d.repel),
            link: f("linkStrength", d.link),
            distance: f("linkDistance", d.distance),
            collapsed: SECTION_KEYS.map(|k| b(k, true)),
            close: b("close", true),
            depth: v["localJumps"].as_u64().map_or(d.depth, |x| x.clamp(1, 5) as u32),
            incoming: b("localBacklinks", d.incoming),
            outgoing: b("localForelinks", d.outgoing),
            neighbors: b("localInterlinks", d.neighbors),
        }
    }

    /// Write the options into `v`, keeping keys this view does not use.
    pub fn store(&self, v: &mut Value) {
        if !v.is_object() {
            *v = json!({});
        }
        for (k, c) in SECTION_KEYS.iter().zip(self.collapsed) {
            v[*k] = json!(c);
        }
        // Numbers as they read (1.2, not 1.2000000476837158), and those that
        // did not change as they are.
        let set = |v: &mut Value, k: &str, x: f32| {
            if v[k].as_f64().is_none_or(|y| y as f32 != x) {
                let y: f64 = x.to_string().parse().unwrap_or_default();
                v[k] = if y.fract() == 0.0 { json!(y as i64) } else { json!(y) };
            }
        };
        v["search"] = json!(self.search);
        v["showTags"] = json!(self.show_tags);
        v["showAttachments"] = json!(self.show_attachments);
        v["hideUnresolved"] = json!(self.hide_unresolved);
        v["showOrphans"] = json!(self.show_orphans);
        v["colorGroups"] = json!(self.groups.iter().map(|(q, c)| json!({"query": q, "color": {"a": 1, "rgb": c}})).collect::<Vec<_>>());
        v["showArrow"] = json!(self.show_arrow);
        set(v, "textFadeMultiplier", self.text_fade);
        set(v, "nodeSizeMultiplier", self.node_size);
        set(v, "lineSizeMultiplier", self.line_size);
        set(v, "centerStrength", self.center);
        set(v, "repelStrength", self.repel);
        set(v, "linkStrength", self.link);
        set(v, "linkDistance", self.distance);
        v["close"] = json!(self.close);
    }

    /// The options only a local graph has.
    fn store_local(&self, v: &mut Value) {
        v["localJumps"] = json!(self.depth);
        v["localBacklinks"] = json!(self.incoming);
        v["localForelinks"] = json!(self.outgoing);
        v["localInterlinks"] = json!(self.neighbors);
    }

    /// The part of the options that changes which nodes and links exist.
    fn filter_key(&self) -> String {
        format!(
            "{:?}|{}{}{}{}|{:?}|{}{}{}{}",
            self.search, self.show_tags, self.show_attachments, self.hide_unresolved, self.show_orphans, self.groups, self.depth, self.incoming, self.outgoing, self.neighbors
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    File,
    Unresolved,
    Tag,
    Attachment,
}

/// Nodes and links after filtering.
#[derive(Default)]
struct Data {
    nodes: Vec<String>,
    kind: HashMap<String, Kind>,
    label: HashMap<String, String>,
    color: HashMap<String, Color32>,
    edges: Vec<(String, String)>,
    /// Node sizes by distance, in a local graph.
    weights: Option<BTreeMap<String, f32>>,
    /// Files oldest first with their links, for the timelapse.
    story: Story,
}

impl Data {
    fn label<'a>(&'a self, key: &'a str) -> &'a str {
        self.label.get(key).map(String::as_str).unwrap_or_else(|| paths::display_name(key))
    }
}

/// How a node looks at the moment (it eases towards how it should).
#[derive(Clone, Copy, Default)]
struct NodeFx {
    alpha: f32,
    tint: Option<[f32; 3]>,
    /// How far its label has moved down (while highlighted).
    shift: f32,
}

#[derive(Clone, Copy)]
struct LinkFx {
    alpha: f32,
    arrow: f32,
    tint: Option<[f32; 3]>,
}

/// Links (and arrows) that are not highlighted, next to ones that are.
const FAINT: f32 = 0.2;
const ZOOM: std::ops::RangeInclusive<f32> = (1.0 / 128.0)..=8.0;

/// A picture of the graph on its way to the clipboard.
struct Shot {
    wait: u32,
    image: Arc<Mutex<Option<Arc<egui::ColorImage>>>>,
}

pub struct GraphState {
    sim: Sim,
    /// The links `sim` was given.
    edges: Vec<(String, String)>,
    nodes_fx: Vec<NodeFx>,
    links_fx: Vec<LinkFx>,
    /// Where the graph's middle is, from the middle of the view.
    pan: Vec2,
    glide: Vec2,
    zoom: f32,
    zoom_to: f32,
    /// What stays still while zooming (from the middle of the view).
    zoom_at: Vec2,
    dragging: Option<String>,
    panning: bool,
    hover: Option<String>,
    /// The node whose menu is open.
    menu: Option<String>,
    /// Time not yet simulated.
    owed: f32,
    pub opts: Opts,
    loaded: bool,
    dirty: bool,
    cache: Option<(u64, String, Arc<Data>)>,
    /// Timelapse start time.
    timelapse: Option<f64>,
    shot: Option<Shot>,
    /// Local graph: its note, and the tab it follows.
    file: String,
    linked: Option<u64>,
    #[cfg(test)]
    middle: Pos2,
    #[cfg(test)]
    scale: f32,
}

impl Default for GraphState {
    fn default() -> Self {
        GraphState {
            sim: Sim::default(),
            edges: vec![],
            nodes_fx: vec![],
            links_fx: vec![],
            pan: Vec2::ZERO,
            glide: Vec2::ZERO,
            zoom: 1.0,
            zoom_to: 1.0,
            zoom_at: Vec2::ZERO,
            dragging: None,
            panning: false,
            hover: None,
            menu: None,
            owed: 0.0,
            opts: Opts::default(),
            loaded: false,
            dirty: false,
            cache: None,
            timelapse: None,
            shot: None,
            file: String::new(),
            linked: None,
            #[cfg(test)]
            middle: Pos2::ZERO,
            #[cfg(test)]
            scale: 1.0,
        }
    }
}

impl GraphState {
    /// "Animate": replay the vault growing, file by file.
    pub fn start_timelapse(&mut self, now: f64) {
        self.timelapse = Some(now);
    }

    /// Copy a picture of the graph to the clipboard.
    pub fn copy_screenshot(&mut self) {
        self.shot = Some(Shot { wait: 0, image: Arc::default() });
    }

    /// A local graph's settings, for the session file.
    pub fn save_local(&self) -> Value {
        let mut v = json!({});
        self.opts.store(&mut v);
        self.opts.store_local(&mut v);
        v["scale"] = json!(self.zoom_to);
        v
    }

    /// A local graph with settings from the session file.
    pub fn from_saved(v: &Value) -> Self {
        let zoom = v["scale"].as_f64().map_or(1.0, |s| (s as f32).clamp(*ZOOM.start(), *ZOOM.end()));
        GraphState { opts: Opts::load(v), zoom_to: zoom, loaded: true, ..Default::default() }
    }

    /// A local graph that follows the tab `uid`.
    pub fn following(uid: u64) -> Self {
        GraphState { linked: Some(uid), ..Default::default() }
    }

    /// Where a node is on screen.
    #[cfg(test)]
    pub fn place(&self, key: &str) -> Option<Pos2> {
        let b = self.sim.bodies[*self.sim.at.get(key)?];
        Some(self.middle + self.pan + vec2(b.x, b.y) * self.scale)
    }

    #[cfg(test)]
    pub fn zoom_target(&self) -> f32 {
        self.zoom_to
    }

    #[cfg(test)]
    pub fn pan(&self) -> Vec2 {
        self.pan
    }

    #[cfg(test)]
    pub fn settle(&mut self) {
        while self.sim.moving() {
            self.sim.step();
        }
    }
}

const UNRESOLVED: char = '\u{1}';
const TAG: char = '\u{2}';

fn rgb(c: u32) -> Color32 {
    Color32::from_rgb((c >> 16) as u8, (c >> 8) as u8, c as u8)
}

/// The colour a new group gets: hues spaced around the wheel.
fn group_color(n: usize, dark: bool) -> u32 {
    let h = (n as f32 * 40.0) % 360.0;
    let (s, l) = (if dark { 0.7 } else { 0.6 }, 0.6);
    let c = (1.0 - (2.0 * l - 1.0f32).abs()) * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = l - c / 2.0;
    let (r, g, b) = match (h / 60.0) as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let to = |v: f32| ((v + m) * 255.0).round() as u32;
    (to(r) << 16) | (to(g) << 8) | to(b)
}

fn build(ws: &Workspace, o: &Opts, local: Option<&str>) -> Data {
    let query = search::parse_query(&o.search);
    let groups: Vec<(search::Node, Color32)> = o.groups.iter().filter_map(|(q, c)| Some((search::parse_query(q)?, rgb(*c)))).collect();
    let mut d = Data::default();
    let mut files: Vec<(String, std::time::SystemTime)> = ws
        .vault
        .files()
        .filter(|e| (o.show_attachments || paths::is_markdown(&e.path)) && !ws.config.is_excluded(&e.path))
        .map(|e| (e.path.clone(), e.ctime.min(e.mtime)))
        .collect();
    files.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.cmp(&b.0)));
    let tags_of = |p: &str| ws.index.note(p).map(|m| m.parsed.all_tags()).unwrap_or_default();
    for (path, _) in &files {
        let md = paths::is_markdown(path);
        let tags = if md { tags_of(path) } else { vec![] };
        let doc = Doc { path, content: if md { ws.index.content(path).unwrap_or("") } else { "" }, tags: &tags };
        if local != Some(path.as_str()) && query.as_ref().is_some_and(|q| !search::matches(q, &doc)) {
            continue;
        }
        if md && let Some((_, c)) = groups.iter().find(|(q, _)| search::matches(q, &doc)) {
            d.color.insert(path.clone(), *c);
        }
        d.nodes.push(path.clone());
        d.kind.insert(path.clone(), if md { Kind::File } else { Kind::Attachment });
        if !md {
            d.label.insert(path.clone(), paths::basename(path).to_string());
        }
    }
    let shown: Vec<String> = d.nodes.clone();
    let (resolved, unresolved) = (ws.index.resolved_links(), ws.index.unresolved_links());
    let mut extra: BTreeSet<String> = BTreeSet::new();
    for path in &shown {
        let mut to: Vec<String> = vec![];
        for t in resolved.get(path).into_iter().flatten() {
            if t != path && matches!(d.kind.get(t), Some(Kind::File | Kind::Attachment)) {
                to.push(t.clone());
            }
        }
        if !o.hide_unresolved {
            for t in unresolved.get(path).into_iter().flatten() {
                let key = format!("{UNRESOLVED}{}", t.to_lowercase());
                d.kind.insert(key.clone(), Kind::Unresolved);
                d.label.entry(key.clone()).or_insert_with(|| t.clone());
                extra.insert(key.clone());
                to.push(key);
            }
        }
        if o.show_tags && d.kind[path] == Kind::File {
            for t in tags_of(path) {
                let name = format!("#{}", t.trim_start_matches('#'));
                // A search shows only the tags it matches.
                if query.as_ref().is_some_and(|q| !search::matches_tag(q, &name)) {
                    continue;
                }
                let key = format!("{TAG}{}", name.to_lowercase());
                d.kind.insert(key.clone(), Kind::Tag);
                d.label.entry(key.clone()).or_insert(name);
                extra.insert(key.clone());
                to.push(key);
            }
        }
        to.sort();
        to.dedup();
        d.edges.extend(to.iter().map(|t| (path.clone(), t.clone())));
        d.story.push((path.clone(), to));
    }
    d.nodes.extend(extra);
    if let Some(center) = local {
        let rules = Local { depth: o.depth, incoming: o.incoming, outgoing: o.outgoing, neighbors: o.neighbors };
        let (near, edges) = europium::graph::local_graph(center, &d.edges, |k| d.kind.get(k) == Some(&Kind::Tag), rules);
        d.nodes = near.keys().cloned().collect();
        d.edges = edges;
        d.kind.entry(center.to_string()).or_insert(Kind::File);
        d.weights = Some(near);
    } else if !o.show_orphans {
        let linked: HashSet<&String> = d.edges.iter().flat_map(|(a, b)| [a, b]).collect();
        let keep: Vec<String> = d.nodes.iter().filter(|n| linked.contains(n)).cloned().collect();
        d.nodes = keep;
    }
    d
}

/// The global graph.
pub fn show(ui: &mut Ui, ws: &mut Workspace, p: &Palette) {
    let mut g = std::mem::take(&mut ws.graph);
    if !g.loaded {
        let v = ws.plugin_settings("graph.json");
        g.opts = Opts::load(&v);
        if let Some(s) = v["scale"].as_f64() {
            g.zoom_to = (s as f32).clamp(*ZOOM.start(), *ZOOM.end());
        }
        g.loaded = true;
    }
    if std::mem::take(&mut ws.graph_shot) {
        g.copy_screenshot();
    }
    view(ui, ws, p, &mut g, None);
    // Settings are saved once a drag or edit settles.
    if g.dirty && !ui.input(|i| i.pointer.any_down()) {
        g.dirty = false;
        let r = europium::config::edit_object(&ws.vault.config_dir().join("graph.json"), |m| {
            let mut v = Value::Object(std::mem::take(m));
            g.opts.store(&mut v);
            v["scale"] = json!(g.zoom_to);
            if let Value::Object(v) = v {
                *m = v;
            }
        });
        if let Err(e) = r {
            ws.notice(format!("Could not save settings: {e}"));
        }
    }
    ws.graph = g;
}

/// The local graph of `file` (in the tab `uid`).
pub fn show_local(ui: &mut Ui, ws: &mut Workspace, p: &Palette, uid: u64, file: &str) {
    let mut g = ws.local_graphs.remove(&uid).unwrap_or_default();
    g.loaded = true;
    if g.file != file {
        if !g.file.is_empty() {
            g.pan = Vec2::ZERO;
        }
        g.file = file.to_string();
        g.hover = None;
        g.cache = None;
    }
    if std::mem::take(&mut ws.graph_shot) {
        g.copy_screenshot();
    }
    view(ui, ws, p, &mut g, Some(file));
    ws.local_graphs.insert(uid, g);
}

fn ease3(from: &mut Option<[f32; 3]>, to: Color32, k: f32) -> Color32 {
    let to = [to.r() as f32, to.g() as f32, to.b() as f32];
    let c = from.get_or_insert(to);
    for (c, t) in c.iter_mut().zip(to) {
        *c = *c * k + t * (1.0 - k);
    }
    Color32::from_rgb(c[0].round() as u8, c[1].round() as u8, c[2].round() as u8)
}

fn view(ui: &mut Ui, ws: &mut Workspace, p: &Palette, g: &mut GraphState, local: Option<&str>) {
    let key = g.opts.filter_key();
    let fresh = g.cache.as_ref().is_some_and(|(generation, k, _)| *generation == ws.index.generation() && *k == key);
    if !fresh {
        g.cache = Some((ws.index.generation(), key, Arc::new(build(ws, &g.opts, local))));
    }
    let data = g.cache.as_ref().map(|c| c.2.clone()).unwrap_or_default();
    let (now, dt) = ui.input(|i| (i.time, i.stable_dt.min(0.05)));
    // Easing: how much of the old value is left after this frame.
    let k = 0.9f32.powf(dt * 60.0);

    // The timelapse reveals files and links one by one, oldest first.
    let step = g.timelapse.filter(|_| local.is_none()).and_then(|start| {
        let total = europium::graph::story_len(&data.story, g.opts.show_orphans);
        let speed = (0.5 * (total as f64).sqrt()).clamp(5.0, 100.0);
        let n = 1 + ((now - start) * speed) as usize;
        (n <= total).then_some(n)
    });
    if step.is_none() {
        g.timelapse = None;
    }
    let told = step.map(|n| europium::graph::story_at(&data.story, g.opts.show_orphans, n));
    let nodes: Vec<String> = match &told {
        Some((seen, _)) => data.nodes.iter().filter(|n| seen.contains(*n)).cloned().collect(),
        None => data.nodes.clone(),
    };
    let edges: &Vec<(String, String)> = told.as_ref().map_or(&data.edges, |t| &t.1);
    if g.sim.keys != nodes || g.edges != *edges {
        let old_links: HashMap<(String, String), LinkFx> = g
            .sim
            .links
            .iter()
            .zip(&g.links_fx)
            .map(|(&(a, b), fx)| ((g.sim.keys[a].clone(), g.sim.keys[b].clone()), *fx))
            .collect();
        let was = g.sim.set(nodes, edges);
        g.nodes_fx = was.iter().map(|o| o.map(|i| g.nodes_fx[i]).unwrap_or_default()).collect();
        g.links_fx = g
            .sim
            .links
            .iter()
            .map(|&(a, b)| old_links.get(&(g.sim.keys[a].clone(), g.sim.keys[b].clone())).copied().unwrap_or(LinkFx { alpha: FAINT, arrow: FAINT, tint: None }))
            .collect();
        g.edges = edges.clone();
        for h in [&mut g.hover, &mut g.dragging] {
            if h.as_ref().is_some_and(|h| !g.sim.at.contains_key(h)) {
                *h = None;
            }
        }
    }
    let repel = g.opts.repel;
    g.sim.set_forces(Forces { center: strength(g.opts.center, 0.01), repel: repel * repel * repel, link: strength(g.opts.link, 0.01), distance: g.opts.distance });

    // The simulation runs at 60 steps a second whatever the frame rate.
    g.owed = (g.owed + dt).min(3.0 / 60.0);
    while g.owed >= 1.0 / 60.0 - 1e-4 {
        g.owed -= 1.0 / 60.0;
        g.sim.step();
    }
    let mut alive = g.sim.moving() || step.is_some();

    // Canvas. Sizes are the original's, in physical pixels.
    let ppp = ui.ctx().pixels_per_point();
    let (rect, resp) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 0.0, p.bg_primary);
    let middle = rect.center();
    let panel_id = super::groups::pane_id(("graph-controls", local));
    let hover_pos = resp.hover_pos();
    let over_panel = ui.data(|d| d.get_temp::<Rect>(panel_id)).zip(hover_pos).is_some_and(|(r, pt)| r.contains(pt));
    let pointer = hover_pos.filter(|_| !over_panel);

    // Zooming: the wheel and pinching, or + and -.
    let mut zoomed = false;
    if let Some(ptr) = pointer {
        let by: f32 = ui.input(|i| {
            i.events
                .iter()
                .map(|e| match e {
                    egui::Event::MouseWheel { unit, delta, .. } => {
                        let lines = match unit {
                            egui::MouseWheelUnit::Point => delta.y / 120.0,
                            egui::MouseWheelUnit::Line => delta.y,
                            egui::MouseWheelUnit::Page => delta.y * 800.0 / 120.0,
                        };
                        1.5f32.powf(lines)
                    }
                    egui::Event::Zoom(z) => *z,
                    _ => 1.0,
                })
                .product()
        });
        if by != 1.0 {
            g.zoom_to = (g.zoom_to * by).clamp(*ZOOM.start(), *ZOOM.end());
            // Out from the middle, in to the pointer.
            g.zoom_at = if g.zoom_to < g.zoom { Vec2::ZERO } else { ptr - middle };
            zoomed = true;
        }
    }
    let focused = super::groups::current_pane() == ws.groups.focused && ws.modal.is_none() && !ws.settings_open && ui.memory(|m| m.focused().is_none());
    let mut push = Vec2::ZERO;
    if focused {
        ui.input(|i| {
            if i.modifiers.command || i.modifiers.alt {
                return;
            }
            let down = |k| i.key_down(k) as i32 as f32;
            push = vec2(down(egui::Key::ArrowLeft) - down(egui::Key::ArrowRight), down(egui::Key::ArrowUp) - down(egui::Key::ArrowDown));
            let z = down(egui::Key::Equals).max(down(egui::Key::Plus)) - down(egui::Key::Minus);
            if z != 0.0 {
                let pace = if i.modifiers.shift { 1.1f32 } else { 1.03 };
                g.zoom_to = (g.zoom_to * pace.powf(z * dt * 60.0)).clamp(*ZOOM.start(), *ZOOM.end());
                g.zoom_at = Vec2::ZERO;
                zoomed = true;
            }
            if i.modifiers.shift {
                push *= 3.0;
            }
        });
    }
    if zoomed && local.is_none() {
        g.dirty = true;
    }
    if (g.zoom_to / g.zoom).max(g.zoom / g.zoom_to) - 1.0 >= 0.01 {
        let z = 0.85f32.powf(dt * 60.0);
        let new = g.zoom * z + g.zoom_to * (1.0 - z);
        g.pan = g.zoom_at - (g.zoom_at - g.pan) * (new / g.zoom);
        g.zoom = new;
        alive = true;
    }
    // Panning goes on a little after a flick, and follows the arrow keys
    // (a physical pixel per millisecond).
    if !g.panning {
        g.pan += g.glide * dt;
        g.glide = g.glide * k + push * (1000.0 / ppp) * (1.0 - k);
        if push != Vec2::ZERO || g.glide.length() > 1.0 {
            alive = true;
        } else {
            g.glide = Vec2::ZERO;
        }
    }
    let scale = g.zoom / ppp;
    // Nodes and labels shrink half as fast as the distances between them.
    let small = g.zoom.sqrt() / ppp;
    #[cfg(test)]
    {
        (g.middle, g.scale) = (middle, scale);
    }

    let sizes: Vec<f32> = (0..g.sim.keys.len())
        .map(|i| {
            let w = data.weights.as_ref().map_or(g.sim.degree[i] as f32, |w| w.get(&g.sim.keys[i]).copied().unwrap_or(0.0));
            g.opts.node_size * ((w + 1.0).sqrt() * 3.0).clamp(8.0, 30.0)
        })
        .collect();
    let place = |g: &GraphState, i: usize| middle + g.pan + vec2(g.sim.bodies[i].x, g.sim.bodies[i].y) * scale;
    let under = |g: &GraphState, pt: Pos2| (0..g.sim.keys.len()).rev().find(|&i| place(g, i).distance(pt) <= sizes[i] * small);

    // Dragging a node carries it along; anywhere else moves the view.
    if resp.drag_started() {
        let from = ui.input(|i| i.pointer.press_origin()).filter(|_| !over_panel);
        let node = from.and_then(|pt| under(g, pt)).filter(|_| resp.drag_started_by(egui::PointerButton::Primary));
        g.panning = from.is_some() && node.is_none();
        g.dragging = node.map(|i| g.sim.keys[i].clone());
        g.glide = Vec2::ZERO;
    }
    let dragged = g.dragging.as_ref().and_then(|k| g.sim.at.get(k).copied());
    if resp.dragged() {
        if let (Some(i), Some(pt)) = (dragged, resp.interact_pointer_pos()) {
            let at = (pt - middle - g.pan) / scale;
            g.sim.bodies[i].held = Some((at.x, at.y));
            (g.sim.bodies[i].x, g.sim.bodies[i].y) = (at.x, at.y);
            g.sim.heat(0.3);
            g.sim.keep_at(0.3);
        } else if g.panning {
            g.pan += resp.drag_delta();
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        }
        alive = true;
    }
    if resp.drag_stopped() {
        if let Some(i) = dragged {
            g.sim.bodies[i].held = None;
        }
        if g.panning {
            g.glide = ui.input(|i| i.pointer.velocity());
        }
        g.sim.keep_at(0.0);
        g.dragging = None;
        g.panning = false;
        alive = true;
    }
    let hovered = pointer.filter(|_| !g.panning).and_then(|pt| under(g, pt));
    let hover = hovered.map(|i| g.sim.keys[i].clone());
    if hover != g.hover {
        g.hover = hover;
        alive = true;
    }
    if let Some(i) = hovered {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        let key = &g.sim.keys[i];
        if data.kind.get(key) == Some(&Kind::File) && g.dragging.is_none() {
            let r = Rect::from_center_size(place(g, i), Vec2::splat(sizes[i] * small * 2.0));
            super::preview::hovering(ui, ws, "graph", &key.clone(), "", r);
        }
    }

    // Clicking opens; Ctrl opens in a new tab, with Alt to the right, and
    // with Shift too in a window.
    let middle_click = resp.middle_clicked();
    if resp.clicked() || middle_click || resp.secondary_clicked() {
        let key = hovered.map(|i| g.sim.keys[i].clone());
        let kind = key.as_ref().and_then(|k| data.kind.get(k).copied());
        if resp.secondary_clicked() {
            g.menu = None;
        }
        if let (Some(key), Some(kind)) = (key, kind) {
            let m = ui.input(|i| i.modifiers);
            let new_tab = m.command || middle_click;
            match kind {
                Kind::Tag => ws.actions.push(Action::Search(format!("tag:{}", data.label(&key)))),
                _ if resp.secondary_clicked() => g.menu = (kind != Kind::Unresolved).then_some(key),
                // Clicking a note that does not exist yet creates it.
                Kind::Unresolved => ws.actions.push(match g.linked.filter(|_| !new_tab) {
                    Some(uid) => Action::OpenInTab { uid, linktext: data.label(&key).to_string() },
                    None => Action::OpenLink { linktext: data.label(&key).to_string(), source: String::new(), new_tab },
                }),
                _ if m.command && m.alt && m.shift => ws.actions.push(Action::OpenPopout(key)),
                _ if m.command && m.alt => ws.actions.push(Action::OpenRight(key)),
                _ => ws.actions.push(match g.linked.filter(|_| !new_tab) {
                    Some(uid) => Action::OpenInTab { uid, linktext: key },
                    None => Action::Open { path: key, new_tab: new_tab || local.is_some(), jump: None },
                }),
            }
        }
    }
    if let Some(path) = g.menu.clone() {
        let open = egui::Popup::context_menu(&resp).show(|ui| node_menu(ui, ws, p, &path));
        if open.is_none() {
            g.menu = None;
        }
    }

    // ---- drawing ---------------------------------------------------------
    let focus = dragged.or(hovered);
    let near: Option<HashSet<usize>> = focus.map(|f| g.sim.links.iter().filter_map(|&(a, b)| if a == f { Some(b) } else if b == f { Some(a) } else { None }).chain([f]).collect());
    let line_w = g.opts.line_size;
    let both: HashSet<(usize, usize)> = g.sim.links.iter().copied().collect();
    // Arrows fade in as you zoom in.
    let arrows = ((g.zoom - 0.3) * 2.0).clamp(0.0, 1.0);
    let mut settling = false;
    for (n, &(a, b)) in g.sim.links.iter().enumerate() {
        let lit = focus.is_some_and(|f| f == a || f == b);
        let want = if focus.is_none() || lit { 1.0 } else { FAINT };
        let fx = &mut g.links_fx[n];
        fx.alpha = fx.alpha * k + want * (1.0 - k);
        fx.arrow = fx.arrow * k + want * arrows * 0.5 * (1.0 - k);
        settling |= (fx.alpha - want).abs() > 0.01;
        let tint = ease3(&mut fx.tint, if lit { p.accent } else { p.border_hover }, k);
        let (alpha, arrow) = (fx.alpha, fx.arrow);
        let at = |i: usize| middle + g.pan + vec2(g.sim.bodies[i].x, g.sim.bodies[i].y) * scale;
        let (pa, pb) = (at(a), at(b));
        if !rect.intersects(Rect::from_two_pos(pa, pb).expand(2.0)) {
            continue;
        }
        let len = pa.distance(pb);
        let (ra, rb) = (sizes[a] * small, sizes[b] * small);
        let dir = (pb - pa) / len.max(1e-3);
        // Links both ways are drawn once.
        if (a < b || !both.contains(&(b, a))) && len > ra + rb {
            painter.line_segment([pa + dir * ra, pb - dir * rb], Stroke::new(line_w / ppp, tint.gamma_multiply(alpha)));
        }
        if g.opts.show_arrow && arrow > 0.001 && len > line_w / ppp {
            let tip = pb - dir * (rb + scale);
            let u = 2.0 * line_w.sqrt() / ppp;
            let side = vec2(-dir.y, dir.x) * 2.0 * u;
            let (back, notch) = (tip - dir * 4.0 * u, tip - dir * 3.0 * u);
            let c = p.text_normal.gamma_multiply(arrow);
            painter.add(egui::Shape::convex_polygon(vec![tip, back + side, notch], c, Stroke::NONE));
            painter.add(egui::Shape::convex_polygon(vec![tip, notch, back - side], c, Stroke::NONE));
        }
    }
    let active_file = local.map(str::to_string).or_else(|| ws.graph_file.clone());
    let (green, yellow) = (theme::named_color(p, "green"), theme::named_color(p, "yellow"));
    let labels_on = (g.zoom.log2() + 1.0 - g.opts.text_fade).clamp(0.0, 1.0);
    let mut labels = vec![];
    for (i, &size) in sizes.iter().enumerate() {
        let s = place(g, i);
        let key = &g.sim.keys[i];
        let lit = focus == Some(i);
        let want = if near.as_ref().is_none_or(|n| n.contains(&i)) { 1.0 } else { FAINT };
        let is_active = active_file.as_deref() == Some(key.as_str());
        let kind = data.kind.get(key).copied().unwrap_or(Kind::File);
        let grouped = data.color.get(key).copied();
        let (fill, solid) = if lit {
            (p.accent, 1.0)
        } else if is_active {
            (p.text_accent, 1.0)
        } else {
            match (grouped, kind) {
                (Some(c), _) => (c, 1.0),
                (_, Kind::Unresolved) => (p.text_faint, 0.5),
                (_, Kind::Tag) => (green, 1.0),
                (_, Kind::Attachment) => (yellow, 1.0),
                _ => (p.text_muted, 1.0),
            }
        };
        let fx = &mut g.nodes_fx[i];
        fx.alpha = fx.alpha * k + want * (1.0 - k);
        let shift = if lit { 15.0 } else { 0.0 };
        fx.shift = fx.shift * k + shift * (1.0 - k);
        settling |= (fx.alpha - want).abs() > 0.01 || (fx.shift - shift).abs() > 0.1;
        let tint = ease3(&mut fx.tint, fill, k);
        let (alpha, shift) = (fx.alpha, fx.shift);
        let r = size * small;
        if rect.expand(r + 2.0).contains(s) {
            painter.circle_filled(s, r, tint.gamma_multiply(alpha * solid));
            if lit {
                let w = g.zoom.sqrt().max(1.0) / ppp;
                painter.circle_stroke(s, r + w / 2.0, Stroke::new(w, p.text_accent));
            }
        }
        let ink = if lit { 1.0 } else { alpha * labels_on };
        if ink > 0.004 && rect.expand(300.0).contains(s) {
            let font = 14.0 + size / 4.0;
            // A highlighted label keeps its size however far out you are.
            let k = if lit && g.zoom < 1.0 { 1.0 / ppp } else { small };
            labels.push((s + vec2(0.0, (size + 5.0) * small + shift / ppp), key.clone(), font * k, 300.0 * k, ink));
        }
    }
    for (at, key, size, wrap, ink) in labels {
        if size < 1.0 {
            continue;
        }
        let mut job = egui::text::LayoutJob::simple(data.label(&key).to_string(), theme::body((size * 4.0).round() / 4.0), Color32::PLACEHOLDER, wrap);
        job.halign = egui::Align::Center;
        let galley = ui.fonts_mut(|f| f.layout_job(job));
        painter.galley(at, galley, p.text_normal.gamma_multiply(ink));
    }
    if g.sim.keys.is_empty() && g.timelapse.is_none() {
        painter.text(rect.center(), Align2::CENTER_CENTER, tr("No notes to show."), theme::body(14.0), p.text_faint);
    }
    let summary = format!("{} notes · {} links", g.sim.keys.len(), g.sim.links.len());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, &summary));
    if alive || settling {
        ui.ctx().request_repaint();
    }
    if g.shot.is_none() {
        controls(ui, ws, p, g, rect, panel_id, local.is_some());
    } else {
        screenshot(ui, ws, g, rect);
    }
}

/// Before drawing: local graphs follow the tabs they were opened from, and
/// graphs learn which file was looked at last. (While a tab group is drawn
/// the other groups' tabs are not all at hand.)
pub fn follow(ws: &mut Workspace) {
    let restored: Vec<(u64, String, Value)> = ws
        .all_tabs()
        .filter(|t| !ws.local_graphs.contains_key(&t.uid))
        .filter_map(|t| match (t.view(), &t.saved) {
            (View::LocalGraph(f), Some(v)) => Some((t.uid, f.clone(), v.clone())),
            _ => None,
        })
        .collect();
    for (uid, file, v) in restored {
        let mut g = GraphState::from_saved(&v);
        g.linked = ws.all_tabs().find(|t| t.view().path() == Some(file.as_str())).map(|t| t.uid);
        ws.local_graphs.insert(uid, g);
    }
    let mut to: HashMap<u64, String> = HashMap::new();
    for t in ws.all_tabs() {
        if let View::LocalGraph(f) = t.view()
            && let Some(l) = ws.local_graphs.get(&t.uid).and_then(|g| g.linked)
            && let Some(p) = ws.all_tabs().find(|t| t.uid == l).and_then(|t| t.view().path())
            && paths::is_markdown(p)
            && p != f
        {
            to.insert(t.uid, p.to_string());
        }
    }
    if !to.is_empty() {
        ws.each_tab_mut(|t| {
            if let Some(f) = to.remove(&t.uid) {
                t.history[t.pos] = View::LocalGraph(f);
            }
        });
    }
    ws.graph_file = ws.tab_mru.iter().find_map(|u| ws.all_tabs().find(|t| t.uid == *u)?.view().path().map(str::to_string));
}

/// Take the picture (the settings panel is out of the way meanwhile) and
/// put it on the clipboard.
fn screenshot(ui: &Ui, ws: &mut Workspace, g: &mut GraphState, rect: Rect) {
    let Some(shot) = &mut g.shot else { return };
    shot.wait += 1;
    let done = shot.image.lock().ok().and_then(|mut s| s.take());
    if let Some(img) = done {
        ui.ctx().copy_image(img.region(&rect, Some(ui.ctx().pixels_per_point())));
        ws.notice(tr("Copied a picture of the graph."));
        g.shot = None;
    } else if shot.wait == 2 {
        let (slot, ctx) = (shot.image.clone(), ui.ctx().clone());
        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::ScreenshotCallback::new(move |img| {
            if let Ok(mut s) = slot.lock() {
                *s = Some(img);
            }
            ctx.request_repaint();
        })));
    } else if shot.wait > 200 {
        g.shot = None;
    }
    ui.ctx().request_repaint();
}

/// A node's right-click menu.
fn node_menu(ui: &mut Ui, ws: &mut Workspace, p: &Palette, path: &str) {
    ui.set_min_width(180.0);
    ui.label(egui::RichText::new(paths::display_name(path)).color(p.text_muted).size(theme::UI_SMALL));
    let mut item = |ui: &mut Ui, label: &str, a: Action| {
        if ui.button(tr(label)).clicked() {
            ws.actions.push(a);
            ui.close();
        }
    };
    let f = || path.to_string();
    item(ui, "Open in new tab", Action::Open { path: f(), new_tab: true, jump: None });
    item(ui, "Open to the right", Action::OpenRight(f()));
    item(ui, "Open in new window", Action::OpenPopout(f()));
    ui.separator();
    item(ui, "Make a copy", Action::Duplicate(f()));
    item(ui, "Move file to...", Action::MoveDialog(f()));
    item(ui, "Bookmark...", Action::BookmarkDialog(europium::bookmarks::file_item(path, None)));
    ui.separator();
    item(ui, "Copy path", Action::CopyText(f()));
    item(ui, "Open in default app", Action::OpenInDefaultApp(f()));
    item(ui, "Show in system explorer", Action::ShowInFolder(f()));
    item(ui, "Reveal file in navigation", Action::RevealInExplorer(f()));
    ui.separator();
    if ui.button(egui::RichText::new(tr("Delete file")).color(p.red)).clicked() {
        ws.actions.push(Action::AskDelete(path.to_string()));
        ui.close();
    }
}

// ---- settings panel ----------------------------------------------------------

/// A toggle row; returns true when flipped.
fn toggle(ui: &mut Ui, p: &Palette, label: &str, tip: &str, on: &mut bool) -> bool {
    let w = ui.available_width();
    let (row, _) = ui.allocate_exact_size(vec2(w, 30.0), Sense::hover());
    let g = ui.painter().layout_no_wrap(tr(label), theme::body(theme::UI_SMALL), p.text_normal);
    ui.painter().galley(pos2(row.left(), row.center().y - g.size().y / 2.0), g, p.text_normal);
    let r = Rect::from_min_size(pos2(row.right() - 40.0, row.center().y - 11.0), vec2(40.0, 22.0));
    let id = egui::Id::unique(("graph-toggle", label));
    let resp = ui.interact(r, id, Sense::click()).on_hover_text(tr(tip));
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Switch, true, *on, tr(label)));
    let k = anim::ease(ui.ctx(), id, *on, 0.15, anim::EASE_IN_OUT);
    ui.painter().rect_filled(r, 18.0, icons::mix(super::settings::track(p), p.accent, k));
    let thumb = Rect::from_min_size(pos2(r.left() + 2.0 + 18.0 * k, r.top() + 2.0), vec2(18.0, 18.0));
    ui.painter().rect_filled(thumb.translate(vec2(0.0, 1.0)), 18.0, Color32::from_black_alpha(38));
    ui.painter().rect_filled(thumb, 18.0, Color32::WHITE);
    if resp.clicked() {
        *on = !*on;
        return true;
    }
    false
}

/// A slider row (label above, full-width track); returns true while changing.
fn slider(ui: &mut Ui, p: &Palette, label: &str, v: &mut f32, min: f32, max: f32, step: f32) -> bool {
    let w = ui.available_width();
    let (row, _) = ui.allocate_exact_size(vec2(w, 44.0), Sense::hover());
    let g = ui.painter().layout_no_wrap(tr(label), theme::body(theme::UI_SMALL), p.text_normal);
    ui.painter().galley(row.left_top() + vec2(0.0, 4.0), g, p.text_normal);
    let tr_ = Rect::from_min_size(pos2(row.left(), row.bottom() - 14.0), vec2(w, 4.0));
    let id = egui::Id::unique(("graph-slider", label));
    let resp = ui.interact(tr_.expand2(vec2(0.0, 9.0)), id, Sense::click_and_drag());
    resp.widget_info(|| egui::WidgetInfo::slider(true, *v as f64, tr(label)));
    let mut changed = false;
    if (resp.dragged() || resp.clicked())
        && let Some(pt) = resp.interact_pointer_pos()
    {
        let t = ((pt.x - tr_.left() - 9.0) / (tr_.width() - 18.0)).clamp(0.0, 1.0);
        let mut nv = min + t * (max - min);
        if step > 0.0 {
            nv = (nv / step).round() * step;
        }
        nv = nv.clamp(min, max);
        if (nv - *v).abs() > f32::EPSILON {
            *v = nv;
            changed = true;
        }
    }
    let t = ((*v - min) / (max - min)).clamp(0.0, 1.0);
    let cx = tr_.left() + 9.0 + (tr_.width() - 18.0) * t;
    ui.painter().rect_filled(tr_, 4.0, super::settings::track(p));
    ui.painter().rect_filled(Rect::from_min_max(tr_.min, pos2(cx, tr_.bottom())), 4.0, p.accent);
    let c = pos2(cx, tr_.center().y);
    ui.painter().circle_filled(c + vec2(0.0, 1.0), 8.0, Color32::from_black_alpha(40));
    ui.painter().circle(c, 8.0, Color32::WHITE, Stroke::new(0.5, super::settings::track(p)));
    if resp.hovered() || resp.dragged() {
        resp.on_hover_text(format!("{:.2}", *v).trim_end_matches('0').trim_end_matches('.').to_string());
    }
    changed
}

/// A full-width accent button (`.mod-cta`).
fn cta(ui: &mut Ui, p: &Palette, label: &str) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tr(label)));
    let fill = if resp.hovered() { p.text_accent } else { p.accent };
    ui.painter().rect_filled(r, 4.0, fill);
    ui.painter().text(r.center(), Align2::CENTER_CENTER, tr(label), theme::body(theme::UI_SMALL), Color32::WHITE);
    resp
}

fn section(ui: &mut Ui, p: &Palette, title: &str, collapsed: &mut bool) -> bool {
    let w = ui.available_width();
    let (row, _) = ui.allocate_exact_size(vec2(w, 30.0), Sense::hover());
    let id = egui::Id::unique(("graph-section", title));
    let resp = ui.interact(row, id, Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tr(title)));
    if resp.hovered() {
        ui.painter().rect_filled(row.expand2(vec2(4.0, 0.0)), 4.0, p.hover);
    }
    let ir = Rect::from_center_size(pos2(row.left() + 8.0, row.center().y), vec2(14.0, 14.0));
    icons::paint_stroke(ui.painter(), ir, if *collapsed { Icon::ChevronRight } else { Icon::ChevronDown }, p.text_muted, 1.75);
    let g = ui.painter().layout_no_wrap(tr(title), theme::weight(ui, "medium", theme::UI_SMALL), p.text_normal);
    ui.painter().galley(pos2(row.left() + 22.0, row.center().y - g.size().y / 2.0), g, p.text_normal);
    if resp.clicked() {
        *collapsed = !*collapsed;
        return true;
    }
    false
}

fn controls(ui: &mut Ui, ws: &mut Workspace, p: &Palette, g: &mut GraphState, canvas: Rect, panel_id: egui::Id, local: bool) {
    let o0 = g.opts.clone();
    let o = &mut g.opts;
    let mut reset = false;
    let mut animate = false;
    if o.close {
        let box_h = if local { 34.0 } else { 66.0 };
        let r = Rect::from_min_size(pos2(canvas.right() - 12.0 - 38.0, canvas.top() + 12.0), vec2(38.0, box_h));
        ui.painter().rect_filled(r, 8.0, p.bg_primary);
        let button = |ui: &mut Ui, y: f32, icon: &'static str, tip: &'static str| {
            let b = Rect::from_min_size(pos2(r.left() + 5.0, r.top() + y), vec2(28.0, 24.0));
            let resp = ui.interact(b, panel_id.with(tip), Sense::click()).on_hover_text(tr(tip));
            icons::paint_button(ui, &resp, b, Icon::Named(icon), p, Btn::new(p).on(p.bg_primary));
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tip));
            resp.clicked()
        };
        if button(ui, 5.0, "settings", "Open graph settings") {
            o.close = false;
        }
        if !local && button(ui, 37.0, "wand-2", "Start timelapse animation") {
            animate = true;
        }
        ui.data_mut(|d| d.insert_temp(panel_id, r));
    } else {
        let width = 240.0;
        let max_h = canvas.height() - 24.0;
        let area = Rect::from_min_size(pos2(canvas.right() - 12.0 - width, canvas.top() + 12.0), vec2(width, max_h));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(area).layout(egui::Layout::top_down(egui::Align::Min)));
        let frame = egui::Frame::new()
            .fill(p.bg_secondary)
            .stroke(Stroke::new(1.0, p.border))
            .corner_radius(8)
            .inner_margin(egui::Margin { left: 12, right: 12, top: 4, bottom: 10 })
            .shadow(egui::Shadow { offset: [0, 2], blur: 8, spread: 0, color: Color32::from_black_alpha(40) });
        let inner = frame.show(&mut child, |ui| {
            ui.set_width(width - 24.0);
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            egui::ScrollArea::vertical().max_height(max_h - 20.0).id_salt(panel_id.with("scroll")).show(ui, |ui| {
                ui.set_max_width(width - 24.0);
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if icons::button_ex(ui, Icon::Named("x"), "Close", p, Btn::new(p).on(p.bg_secondary)).clicked() {
                            o.close = true;
                        }
                        if icons::button_ex(ui, Icon::Named("rotate-ccw"), "Restore default settings", p, Btn::new(p).on(p.bg_secondary)).clicked() {
                            reset = true;
                        }
                    });
                });
                if !section(ui, p, "Filters", &mut o.collapsed[0]) && !o.collapsed[0] {
                    let te = egui::TextEdit::singleline(&mut o.search).hint_text(tr("Search files...")).desired_width(ui.available_width()).margin(vec2(8.0, 5.0));
                    ui.add(te).accessible_name("Search files");
                    ui.add_space(4.0);
                    if local {
                        let mut d = o.depth as f32;
                        if slider(ui, p, "Depth", &mut d, 1.0, 5.0, 1.0) {
                            o.depth = d as u32;
                        }
                        toggle(ui, p, "Incoming links", "Show links from other files", &mut o.incoming);
                        toggle(ui, p, "Outgoing links", "Show links to other files", &mut o.outgoing);
                        toggle(ui, p, "Neighbor links", "Show links between neighbors", &mut o.neighbors);
                    }
                    toggle(ui, p, "Tags", "Show each tag as a dot joined to its notes", &mut o.show_tags);
                    toggle(ui, p, "Attachments", "Show attachments", &mut o.show_attachments);
                    toggle(ui, p, "Existing files only", "Leave out links to notes you haven’t made yet", &mut o.hide_unresolved);
                    if !local {
                        toggle(ui, p, "Orphans", "Show notes without any links", &mut o.show_orphans);
                    }
                }
                if !section(ui, p, "Groups", &mut o.collapsed[1]) && !o.collapsed[1] {
                    let mut remove = None;
                    let mut rows: Vec<Rect> = vec![];
                    let mut moved: Option<(usize, Pos2, bool)> = None;
                    for (i, (q, c)) in o.groups.iter_mut().enumerate() {
                        ui.add_space(4.0);
                        let row = ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing = vec2(6.0, 0.0);
                            let te = egui::TextEdit::singleline(q).hint_text(tr("Enter query...")).desired_width(ui.available_width() - 28.0 - ui.spacing().interact_size.x - 12.0 - 16.0).margin(vec2(8.0, 4.0));
                            ui.add(te).accessible_name(format!("Group {} query", i + 1));
                            let mut col = [(*c >> 16) as u8, (*c >> 8) as u8, *c as u8];
                            let r = egui::widgets::color_picker::color_edit_button_srgb(ui, &mut col).on_hover_text(tr("Click for another color\nDrag to move this group"));
                            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Group {} color", i + 1)));
                            *c = ((col[0] as u32) << 16) | ((col[1] as u32) << 8) | col[2] as u32;
                            let grip = ui.interact(r.rect, panel_id.with(("group-drag", i)), Sense::drag());
                            if (grip.dragged() || grip.drag_stopped())
                                && let Some(pt) = grip.interact_pointer_pos()
                            {
                                moved = Some((i, pt, grip.drag_stopped()));
                            }
                            if icons::button_ex(ui, Icon::Named("x"), "Delete group", p, Btn::new(p).on(p.bg_secondary)).clicked() {
                                remove = Some(i);
                            }
                        });
                        rows.push(row.response.rect);
                    }
                    if let Some((from, pt, dropped)) = moved {
                        let to = rows.iter().take_while(|r| r.center().y < pt.y).count();
                        if dropped {
                            let g = o.groups.remove(from);
                            o.groups.insert(if to > from { to - 1 } else { to }, g);
                        } else if let Some(y) = rows.get(to).map(|r| r.top() - 2.0).or_else(|| rows.last().map(|r| r.bottom() + 2.0)) {
                            ui.painter().hline(rows[0].x_range(), y, Stroke::new(2.0, p.accent));
                        }
                    }
                    if let Some(i) = remove {
                        o.groups.remove(i);
                    }
                    ui.add_space(8.0);
                    if cta(ui, p, "New group").clicked() {
                        let n = o.groups.len();
                        o.groups.push((String::new(), group_color(n, p.dark)));
                    }
                    ui.add_space(4.0);
                }
                if !section(ui, p, "Display", &mut o.collapsed[2]) && !o.collapsed[2] {
                    toggle(ui, p, "Arrows", "Show arrows when zoomed in", &mut o.show_arrow);
                    slider(ui, p, "Text fade threshold", &mut o.text_fade, -3.0, 3.0, 0.1);
                    slider(ui, p, "Node size", &mut o.node_size, 0.1, 5.0, 0.0);
                    slider(ui, p, "Link thickness", &mut o.line_size, 0.1, 5.0, 0.0);
                    if !local {
                        ui.add_space(6.0);
                        if cta(ui, p, "Animate").on_hover_text(tr("Start timelapse animation")).clicked() {
                            animate = true;
                        }
                    }
                }
                if !section(ui, p, "Forces", &mut o.collapsed[3]) && !o.collapsed[3] {
                    slider(ui, p, "Center force", &mut o.center, 0.0, 1.0, 0.0);
                    slider(ui, p, "Repel force", &mut o.repel, 0.0, 20.0, 0.0);
                    slider(ui, p, "Link force", &mut o.link, 0.0, 1.0, 0.0);
                    slider(ui, p, "Link distance", &mut o.distance, 30.0, 500.0, 1.0);
                }
            });
        });
        ui.data_mut(|d| d.insert_temp(panel_id, inner.response.rect));
    }
    if reset {
        // Defaults for everything but the search and the panel's own state.
        g.opts = Opts { collapsed: g.opts.collapsed, close: g.opts.close, search: g.opts.search.clone(), ..Opts::default() };
    }
    if animate {
        g.start_timelapse(ui.input(|i| i.time));
    }
    if g.opts != o0 {
        if !local {
            g.dirty = true;
        }
        ui.ctx().request_repaint();
    }
    let _ = ws;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn force_scale_round_trips() {
        assert!((strength(slider_pos(0.1, 0.01), 0.01) - 0.1).abs() < 1e-5);
        assert!((slider_pos(0.1, 0.01) - 0.518_713_25).abs() < 1e-5);
        assert!((strength(1.0, 0.01) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn options_round_trip_through_json() {
        let mut o = Opts { search: "path:a".into(), show_tags: true, groups: vec![("tag:#x".into(), 0x12ab34)], node_size: 2.5, close: false, ..Opts::default() };
        o.collapsed[1] = false;
        let mut v = json!({"other": 1});
        o.store(&mut v);
        assert_eq!(v["other"], 1);
        assert_eq!(v["colorGroups"][0]["color"]["rgb"], 0x12ab34);
        assert_eq!(v["collapse-color-groups"], false);
        let back = Opts::load(&v);
        assert_eq!(Opts { depth: o.depth, ..back }, o);
    }

    #[test]
    fn group_colors_are_spaced() {
        assert_ne!(group_color(0, true), group_color(1, true));
        // The first group is red: hue 0 at 70% saturation, 60% lightness.
        let c = group_color(0, true);
        assert_eq!(c, 0xe0_52_52);
    }
}
