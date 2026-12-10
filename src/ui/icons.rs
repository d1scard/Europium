//! Icons, drawn from the Lucide set (ISC license) plus a few of our
//! own, stored as SVG primitives in `assets/icons.txt` and tessellated
//! with the painter. Painting vectors avoids depending on an icon or emoji
//! font being installed, and keeps every icon crisp at any zoom level.
//!
//! Icons follow the clickable-icon conventions of the original UI: 16 px
//! glyphs with a 2-unit stroke on the 24-unit grid, `--icon-color` at
//! `--icon-opacity` (.85), fading to full opacity on hover over 140 ms.

use super::anim;
use super::theme::Palette;
use egui::{Color32, Pos2, Rect, Response, Role, Sense, Shape, Stroke, Ui, Vec2, pos2, vec2};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

const DATA: &str = include_str!("../../assets/icons.txt");

/// Named icons used by the app. `Named` reaches any icon in the set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    SidebarLeft,
    SidebarRight,
    Search,
    FileSearch,
    GitFork,
    Calendar,
    Files,
    Terminal,
    Settings,
    Help,
    Edit,
    FolderPlus,
    FolderClosed,
    SortAsc,
    GalleryVertical,
    ChevronsUpDown,
    ChevronsDownUp,
    Bookmark,
    LinksIn,
    LinksOut,
    Tags,
    Archive,
    List,
    BookOpen,
    MoreVertical,
    Plus,
    X,
    ArrowLeft,
    ArrowRight,
    ChevronRight,
    ChevronDown,
    RightTriangle,
    ExternalLink,
    ArrowUp,
    ArrowDown,
    CornerDownLeft,
    RotateCcw,
    Named(&'static str),
}

impl Icon {
    pub fn name(self) -> &'static str {
        use Icon::*;
        match self {
            SidebarLeft | SidebarRight => "side-panel",
            Search => "search",
            FileSearch => "file-search",
            GitFork => "git-fork",
            Calendar => "calendar",
            Files => "files",
            Terminal => "terminal",
            Settings => "settings",
            Help => "circle-question-mark",
            Edit => "square-pen",
            FolderPlus => "folder-plus",
            FolderClosed => "folder-closed",
            SortAsc => "arrow-up-narrow-wide",
            GalleryVertical => "gallery-vertical",
            ChevronsUpDown => "chevrons-up-down",
            ChevronsDownUp => "chevrons-down-up",
            Bookmark => "bookmark",
            LinksIn => "link-in",
            LinksOut => "link-out",
            Tags => "tags",
            Archive => "archive",
            List => "list",
            BookOpen => "book-open",
            MoreVertical => "ellipsis-vertical",
            Plus => "plus",
            X => "x",
            ArrowLeft => "arrow-left",
            ArrowRight => "arrow-right",
            ChevronRight => "chevron-right",
            ChevronDown => "chevron-down",
            RightTriangle => "fold-arrow",
            ExternalLink => "external-link",
            ArrowUp => "arrow-up",
            ArrowDown => "arrow-down",
            CornerDownLeft => "corner-down-left",
            RotateCcw => "rotate-ccw",
            Named(n) => n,
        }
    }
}

// ---- geometry ---------------------------------------------------------------

enum Prim {
    /// Polyline in icon units; `closed` joins the ends.
    Path { pts: Vec<Pos2>, closed: bool, fill: bool },
    Circle { c: Pos2, r: f32, fill: bool },
}

struct Geom {
    /// viewBox origin and size.
    min: Pos2,
    size: f32,
    prims: Vec<Prim>,
}

fn table() -> &'static HashMap<&'static str, &'static str> {
    static T: OnceLock<HashMap<&'static str, &'static str>> = OnceLock::new();
    T.get_or_init(|| {
        let mut m = HashMap::new();
        let mut aliases = Vec::new();
        for line in DATA.lines() {
            let Some((name, spec)) = line.split_once('\t') else { continue };
            match name.strip_prefix('=') {
                Some(alias) => aliases.push((alias, spec)),
                None => {
                    m.insert(name, spec);
                }
            }
        }
        for (alias, target) in aliases {
            if let Some(spec) = m.get(target).copied() {
                m.entry(alias).or_insert(spec);
            }
        }
        // Lucide renamed some icons; keep the names the original uses working.
        for (old, new) in [("edit", "square-pen"), ("more-vertical", "ellipsis-vertical"), ("sort-asc", "arrow-up-narrow-wide"), ("edit-3", "pen-line")] {
            if let Some(spec) = m.get(new).copied() {
                m.entry(old).or_insert(spec);
            }
        }
        m
    })
}

fn geom(name: &str) -> Option<Arc<Geom>> {
    static CACHE: OnceLock<Mutex<HashMap<String, Option<Arc<Geom>>>>> = OnceLock::new();
    let cache = CACHE.get_or_init(Default::default);
    if let Some(g) = cache.lock().unwrap().get(name) {
        return g.clone();
    }
    let g = if name == "dot" {
        Some(Arc::new(Geom { min: Pos2::ZERO, size: 24.0, prims: vec![Prim::Circle { c: pos2(12.0, 12.0), r: 4.0, fill: true }] }))
    } else {
        table().get(name).map(|spec| Arc::new(parse_spec(spec)))
    };
    cache.lock().unwrap().insert(name.to_string(), g.clone());
    g
}

fn nums(s: &str) -> Vec<f32> {
    let mut p = PathLexer::new(s);
    let mut out = Vec::new();
    while let Some(n) = p.number() {
        out.push(n);
    }
    out
}

fn parse_spec(spec: &str) -> Geom {
    let mut g = Geom { min: Pos2::ZERO, size: 24.0, prims: Vec::new() };
    for part in spec.split('|') {
        let (kind, rest) = part.split_once(' ').unwrap_or((part, ""));
        let (rest, fill) = match rest.strip_suffix(" F") {
            Some(r) => (r, true),
            None => (rest, false),
        };
        match kind {
            "VB" => {
                let v = nums(rest);
                if v.len() == 4 {
                    g.min = pos2(v[0], v[1]);
                    g.size = v[2].max(v[3]);
                }
            }
            "P" => {
                for (pts, closed) in flatten_path(rest) {
                    g.prims.push(Prim::Path { pts, closed, fill });
                }
            }
            "C" => {
                let v = nums(rest);
                if v.len() >= 3 {
                    g.prims.push(Prim::Circle { c: pos2(v[0], v[1]), r: v[2], fill });
                }
            }
            "L" => {
                let v = nums(rest);
                if v.len() >= 4 {
                    g.prims.push(Prim::Path { pts: vec![pos2(v[0], v[1]), pos2(v[2], v[3])], closed: false, fill: false });
                }
            }
            "PL" | "PG" => {
                let v = nums(rest);
                let pts = v.as_chunks::<2>().0.iter().map(|c| pos2(c[0], c[1])).collect();
                g.prims.push(Prim::Path { pts, closed: kind == "PG", fill });
            }
            "E" => {
                let v = nums(rest);
                if v.len() >= 4 {
                    let pts = (0..48)
                        .map(|i| {
                            let a = i as f32 / 48.0 * std::f32::consts::TAU;
                            pos2(v[0] + v[2] * a.cos(), v[1] + v[3] * a.sin())
                        })
                        .collect();
                    g.prims.push(Prim::Path { pts, closed: true, fill });
                }
            }
            "R" => {
                let v = nums(rest);
                if v.len() >= 4 {
                    let (rx, ry) = (v.get(4).copied().unwrap_or(0.0), v.get(5).copied().unwrap_or(0.0));
                    g.prims.push(Prim::Path { pts: rounded_rect(v[0], v[1], v[2], v[3], rx, ry), closed: true, fill });
                }
            }
            _ => {}
        }
    }
    g
}

fn rounded_rect(x: f32, y: f32, w: f32, h: f32, rx: f32, ry: f32) -> Vec<Pos2> {
    let rx = rx.min(w / 2.0);
    let ry = ry.min(h / 2.0);
    if rx <= 0.0 || ry <= 0.0 {
        return vec![pos2(x, y), pos2(x + w, y), pos2(x + w, y + h), pos2(x, y + h)];
    }
    let mut pts = Vec::new();
    let corners = [(x + w - rx, y + ry, -90.0f32), (x + w - rx, y + h - ry, 0.0), (x + rx, y + h - ry, 90.0), (x + rx, y + ry, 180.0)];
    for (cx, cy, start) in corners {
        for i in 0..=8 {
            let a = (start + i as f32 * 90.0 / 8.0).to_radians();
            pts.push(pos2(cx + rx * a.cos(), cy + ry * a.sin()));
        }
    }
    pts
}

// ---- SVG path data ----------------------------------------------------------

struct PathLexer<'a> {
    s: &'a [u8],
    i: usize,
}

impl<'a> PathLexer<'a> {
    fn new(s: &'a str) -> Self {
        PathLexer { s: s.as_bytes(), i: 0 }
    }
    fn skip_sep(&mut self) {
        while self.i < self.s.len() && (self.s[self.i].is_ascii_whitespace() || self.s[self.i] == b',') {
            self.i += 1;
        }
    }
    fn command(&mut self) -> Option<u8> {
        self.skip_sep();
        let c = *self.s.get(self.i)?;
        if c.is_ascii_alphabetic() && c != b'e' && c != b'E' {
            self.i += 1;
            Some(c)
        } else {
            None
        }
    }
    fn at_number(&mut self) -> bool {
        self.skip_sep();
        self.s.get(self.i).is_some_and(|c| c.is_ascii_digit() || matches!(c, b'-' | b'+' | b'.'))
    }
    fn number(&mut self) -> Option<f32> {
        if !self.at_number() {
            return None;
        }
        let start = self.i;
        if matches!(self.s[self.i], b'-' | b'+') {
            self.i += 1;
        }
        let mut dot = false;
        while self.i < self.s.len() {
            let c = self.s[self.i];
            if c.is_ascii_digit() {
                self.i += 1;
            } else if c == b'.' && !dot {
                dot = true;
                self.i += 1;
            } else if (c == b'e' || c == b'E') && self.i + 1 < self.s.len() {
                self.i += 1;
                if matches!(self.s[self.i], b'-' | b'+') {
                    self.i += 1;
                }
            } else {
                break;
            }
        }
        std::str::from_utf8(&self.s[start..self.i]).ok()?.parse().ok()
    }
    /// Arc flags may be written without separators ("a1 1 0 011 1").
    fn flag(&mut self) -> Option<bool> {
        self.skip_sep();
        let c = *self.s.get(self.i)?;
        self.i += 1;
        match c {
            b'0' => Some(false),
            b'1' => Some(true),
            _ => None,
        }
    }
}

fn segments(len: f32) -> usize {
    (len * 1.5).ceil().clamp(4.0, 32.0) as usize
}

fn cubic(out: &mut Vec<Pos2>, p0: Pos2, p1: Pos2, p2: Pos2, p3: Pos2) {
    let len = p0.distance(p1) + p1.distance(p2) + p2.distance(p3);
    let n = segments(len);
    for i in 1..=n {
        let t = i as f32 / n as f32;
        let u = 1.0 - t;
        let v = p0.to_vec2() * (u * u * u) + p1.to_vec2() * (3.0 * u * u * t) + p2.to_vec2() * (3.0 * u * t * t) + p3.to_vec2() * (t * t * t);
        out.push(v.to_pos2());
    }
}

fn quad(out: &mut Vec<Pos2>, p0: Pos2, p1: Pos2, p2: Pos2) {
    let n = segments(p0.distance(p1) + p1.distance(p2));
    for i in 1..=n {
        let t = i as f32 / n as f32;
        let u = 1.0 - t;
        out.push((p0.to_vec2() * (u * u) + p1.to_vec2() * (2.0 * u * t) + p2.to_vec2() * (t * t)).to_pos2());
    }
}

/// Elliptical arc from `p0` to `p1` (SVG implementation notes, F.6.5).
#[allow(clippy::too_many_arguments)]
fn arc(out: &mut Vec<Pos2>, p0: Pos2, mut rx: f32, mut ry: f32, phi_deg: f32, large: bool, sweep: bool, p1: Pos2) {
    if p0 == p1 {
        return;
    }
    rx = rx.abs();
    ry = ry.abs();
    if rx < 1e-6 || ry < 1e-6 {
        out.push(p1);
        return;
    }
    let phi = phi_deg.to_radians();
    let (sin, cos) = phi.sin_cos();
    let dx = (p0.x - p1.x) / 2.0;
    let dy = (p0.y - p1.y) / 2.0;
    let x1 = cos * dx + sin * dy;
    let y1 = -sin * dx + cos * dy;
    let lambda = (x1 * x1) / (rx * rx) + (y1 * y1) / (ry * ry);
    if lambda > 1.0 {
        let s = lambda.sqrt();
        rx *= s;
        ry *= s;
    }
    let num = (rx * rx * ry * ry - rx * rx * y1 * y1 - ry * ry * x1 * x1).max(0.0);
    let den = rx * rx * y1 * y1 + ry * ry * x1 * x1;
    let mut coef = if den > 0.0 { (num / den).sqrt() } else { 0.0 };
    if large == sweep {
        coef = -coef;
    }
    let cx1 = coef * rx * y1 / ry;
    let cy1 = -coef * ry * x1 / rx;
    let cx = cos * cx1 - sin * cy1 + (p0.x + p1.x) / 2.0;
    let cy = sin * cx1 + cos * cy1 + (p0.y + p1.y) / 2.0;
    let angle = |ux: f32, uy: f32, vx: f32, vy: f32| {
        
        (ux * vy - uy * vx).atan2(ux * vx + uy * vy)
    };
    let theta1 = angle(1.0, 0.0, (x1 - cx1) / rx, (y1 - cy1) / ry);
    let mut dtheta = angle((x1 - cx1) / rx, (y1 - cy1) / ry, (-x1 - cx1) / rx, (-y1 - cy1) / ry);
    if !sweep && dtheta > 0.0 {
        dtheta -= std::f32::consts::TAU;
    } else if sweep && dtheta < 0.0 {
        dtheta += std::f32::consts::TAU;
    }
    let n = segments(dtheta.abs() * rx.max(ry));
    for i in 1..=n {
        let t = theta1 + dtheta * i as f32 / n as f32;
        let (st, ct) = t.sin_cos();
        out.push(pos2(cx + cos * rx * ct - sin * ry * st, cy + sin * rx * ct + cos * ry * st));
    }
    if let Some(last) = out.last_mut() {
        *last = p1;
    }
}

/// Flatten SVG path data into polylines (closed flag per subpath).
fn flatten_path(d: &str) -> Vec<(Vec<Pos2>, bool)> {
    let mut lx = PathLexer::new(d);
    let mut subs: Vec<(Vec<Pos2>, bool)> = Vec::new();
    let mut cur: Vec<Pos2> = Vec::new();
    let mut pen = Pos2::ZERO;
    let mut start = Pos2::ZERO;
    let mut last_ctrl: Option<(u8, Pos2)> = None;
    let mut cmd = 0u8;
    let finish = |cur: &mut Vec<Pos2>, subs: &mut Vec<(Vec<Pos2>, bool)>, closed: bool| {
        if cur.len() > 1 {
            subs.push((std::mem::take(cur), closed));
        } else {
            cur.clear();
        }
    };
    loop {
        if let Some(c) = lx.command() {
            cmd = c;
            if c == b'Z' || c == b'z' {
                finish(&mut cur, &mut subs, true);
                pen = start;
                last_ctrl = None;
                continue;
            }
        } else if !lx.at_number() {
            break;
        }
        let rel = cmd.is_ascii_lowercase();
        let base = if rel { pen.to_vec2() } else { Vec2::ZERO };
        let pt = |lx: &mut PathLexer| -> Option<Pos2> { Some(pos2(lx.number()?, lx.number()?) + base) };
        match cmd.to_ascii_uppercase() {
            b'M' => {
                let Some(p) = pt(&mut lx) else { break };
                finish(&mut cur, &mut subs, false);
                pen = p;
                start = p;
                cur.push(p);
                // Further pairs are implicit line-tos.
                cmd = if rel { b'l' } else { b'L' };
                last_ctrl = None;
            }
            b'L' => {
                let Some(p) = pt(&mut lx) else { break };
                if cur.is_empty() {
                    cur.push(pen);
                }
                cur.push(p);
                pen = p;
                last_ctrl = None;
            }
            b'H' => {
                let Some(x) = lx.number() else { break };
                let p = pos2(if rel { pen.x + x } else { x }, pen.y);
                if cur.is_empty() {
                    cur.push(pen);
                }
                cur.push(p);
                pen = p;
                last_ctrl = None;
            }
            b'V' => {
                let Some(y) = lx.number() else { break };
                let p = pos2(pen.x, if rel { pen.y + y } else { y });
                if cur.is_empty() {
                    cur.push(pen);
                }
                cur.push(p);
                pen = p;
                last_ctrl = None;
            }
            b'C' | b'S' => {
                let c1 = if cmd.eq_ignore_ascii_case(&b'C') {
                    let Some(c1) = pt(&mut lx) else { break };
                    c1
                } else {
                    match last_ctrl {
                        Some((b'C', c)) => pen + (pen - c),
                        _ => pen,
                    }
                };
                let (Some(c2), Some(p)) = (pt(&mut lx), pt(&mut lx)) else { break };
                if cur.is_empty() {
                    cur.push(pen);
                }
                cubic(&mut cur, pen, c1, c2, p);
                last_ctrl = Some((b'C', c2));
                pen = p;
            }
            b'Q' | b'T' => {
                let c1 = if cmd.eq_ignore_ascii_case(&b'Q') {
                    let Some(c1) = pt(&mut lx) else { break };
                    c1
                } else {
                    match last_ctrl {
                        Some((b'Q', c)) => pen + (pen - c),
                        _ => pen,
                    }
                };
                let Some(p) = pt(&mut lx) else { break };
                if cur.is_empty() {
                    cur.push(pen);
                }
                quad(&mut cur, pen, c1, p);
                last_ctrl = Some((b'Q', c1));
                pen = p;
            }
            b'A' => {
                let (Some(rx), Some(ry), Some(rot), Some(large), Some(sweep)) = (lx.number(), lx.number(), lx.number(), lx.flag(), lx.flag()) else { break };
                let Some(p) = pt(&mut lx) else { break };
                if cur.is_empty() {
                    cur.push(pen);
                }
                arc(&mut cur, pen, rx, ry, rot, large, sweep, p);
                pen = p;
                last_ctrl = None;
            }
            _ => break,
        }
    }
    finish(&mut cur, &mut subs, false);
    subs
}

// ---- painting ---------------------------------------------------------------

/// Paint `icon` into `rect` with an opaque `color` and the default stroke
/// (2 units on the 24-unit grid).
pub fn paint(painter: &egui::Painter, rect: Rect, icon: Icon, color: Color32) {
    paint_stroke(painter, rect, icon, color, 2.0);
}

/// Paint with an explicit stroke width in icon units.
pub fn paint_stroke(painter: &egui::Painter, rect: Rect, icon: Icon, color: Color32, stroke_units: f32) {
    paint_full(painter, rect, icon, color, stroke_units, 0.0, None);
}

/// Full control: `rotate` turns the glyph (radians) around its center and
/// `toggle_inner` overrides the inner-bar width (in units) of the sidebar
/// toggle glyph, which the original animates when a sidebar opens.
pub fn paint_full(painter: &egui::Painter, rect: Rect, icon: Icon, color: Color32, stroke_units: f32, rotate: f32, toggle_inner: Option<f32>) {
    paint_impl(painter, rect, icon, color, stroke_units, rotate, toggle_inner, false);
}

/// Paint with every closed outline filled (e.g. the bookmarked state).
pub fn paint_filled(painter: &egui::Painter, rect: Rect, icon: Icon, color: Color32) {
    paint_impl(painter, rect, icon, color, 2.0, 0.0, None, true);
}

#[allow(clippy::too_many_arguments)]
fn paint_impl(painter: &egui::Painter, rect: Rect, icon: Icon, color: Color32, stroke_units: f32, rotate: f32, toggle_inner: Option<f32>, fill_all: bool) {
    let Some(g) = geom(icon.name()) else { return };
    let side = rect.width().min(rect.height());
    let scale = side / g.size;
    let center = rect.center();
    let mirror = icon == Icon::SidebarRight;
    let (rs, rc) = rotate.sin_cos();
    let map = |p: Pos2| -> Pos2 {
        let mut v = (p - g.min) - Vec2::splat(g.size / 2.0);
        if mirror {
            v.x = -v.x;
        }
        let v = vec2(v.x * rc - v.y * rs, v.x * rs + v.y * rc);
        center + v * scale
    };
    let w = stroke_units * scale;
    let stroke = Stroke::new(w, color);
    for (i, prim) in g.prims.iter().enumerate() {
        match prim {
            Prim::Circle { c, r, fill } => {
                if *fill {
                    painter.circle_filled(map(*c), r * scale, color);
                } else {
                    painter.circle_stroke(map(*c), r * scale, stroke);
                }
            }
            Prim::Path { pts, closed, fill } => {
                // The toggle glyph's second rect is its animated inner bar.
                if let (Some(inner), true, 1) = (toggle_inner, matches!(icon, Icon::SidebarLeft | Icon::SidebarRight), i) {
                    let bar = rounded_rect(5.0, 6.0, inner.max(0.5), 12.0, (inner / 2.0).min(2.0), (inner / 2.0).min(2.0));
                    painter.add(Shape::convex_polygon(bar.into_iter().map(map).collect(), color, Stroke::NONE));
                    continue;
                }
                let mapped: Vec<Pos2> = pts.iter().map(|p| map(*p)).collect();
                if *fill || (fill_all && *closed) {
                    fill_polygon(painter, &mapped, color);
                    // The outline antialiases the mesh edge.
                    painter.add(Shape::closed_line(mapped, Stroke::new(if *fill { 0.75 } else { w }, color)));
                } else if *closed {
                    painter.add(Shape::closed_line(mapped, stroke));
                } else {
                    // Round caps, as the original's `stroke-linecap: round`.
                    if let (Some(a), Some(b)) = (mapped.first().copied(), mapped.last().copied()) {
                        painter.circle_filled(a, w / 2.0, color);
                        painter.circle_filled(b, w / 2.0, color);
                    }
                    painter.add(Shape::line(mapped, stroke));
                }
            }
        }
    }
}

/// Fill a simple (possibly concave) polygon by ear clipping.
fn fill_polygon(painter: &egui::Painter, pts: &[Pos2], color: Color32) {
    let mut idx: Vec<usize> = (0..pts.len()).collect();
    if idx.len() < 3 {
        return;
    }
    // Work counter-clockwise.
    let area: f32 = (0..pts.len()).map(|i| {
        let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
        a.x * b.y - b.x * a.y
    }).sum();
    if area < 0.0 {
        idx.reverse();
    }
    let cross = |a: Pos2, b: Pos2, c: Pos2| (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
    let inside = |p: Pos2, a: Pos2, b: Pos2, c: Pos2| cross(a, b, p) >= 0.0 && cross(b, c, p) >= 0.0 && cross(c, a, p) >= 0.0;
    let mut mesh = egui::Mesh::default();
    for p in pts {
        mesh.colored_vertex(*p, color);
    }
    let mut guard = 0;
    while idx.len() > 3 && guard < 10_000 {
        guard += 1;
        let n = idx.len();
        let mut clipped = false;
        for i in 0..n {
            let (ia, ib, ic) = (idx[(i + n - 1) % n], idx[i], idx[(i + 1) % n]);
            let (a, b, c) = (pts[ia], pts[ib], pts[ic]);
            if cross(a, b, c) <= 0.0 {
                continue;
            }
            if idx.iter().any(|&j| j != ia && j != ib && j != ic && inside(pts[j], a, b, c)) {
                continue;
            }
            mesh.add_triangle(ia as u32, ib as u32, ic as u32);
            idx.remove(i);
            clipped = true;
            break;
        }
        if !clipped {
            break;
        }
    }
    if idx.len() == 3 {
        mesh.add_triangle(idx[0] as u32, idx[1] as u32, idx[2] as u32);
    }
    painter.add(Shape::mesh(mesh));
}

/// Mix `fg` over `bg` at `alpha` into an opaque color (the original applies
/// icon opacity to the whole glyph, so overlapping strokes don't darken).
pub fn mix(bg: Color32, fg: Color32, alpha: f32) -> Color32 {
    let a = alpha.clamp(0.0, 1.0);
    let ch = |b: u8, f: u8| (b as f32 + (f as f32 - b as f32) * a).round() as u8;
    Color32::from_rgb(ch(bg.r(), fg.r()), ch(bg.g(), fg.g()), ch(bg.b(), fg.b()))
}

/// Composite a translucent overlay (like `--background-modifier-hover`) onto
/// an opaque surface.
pub fn over(bg: Color32, overlay: Color32) -> Color32 {
    let [r, g, b, a] = overlay.to_srgba_unmultiplied();
    mix(bg, Color32::from_rgb(r, g, b), a as f32 / 255.0)
}

/// Options for [`button_ex`].
#[derive(Clone, Copy)]
pub struct Btn {
    /// Clickable area (the original's `.clickable-icon` is 28x24: 4px/6px padding).
    pub size: Vec2,
    pub icon_size: f32,
    pub stroke: f32,
    /// The surface the button sits on (used to resolve icon opacity).
    pub surface: Color32,
    /// "is-active" (a toggled nav button): hover background, normal-color icon.
    pub active: bool,
    /// Selected sidebar tab: hover background, full-opacity icon.
    pub selected: bool,
    pub color: Option<Color32>,
}

impl Btn {
    pub fn new(p: &Palette) -> Self {
        Btn { size: vec2(28.0, 24.0), icon_size: 16.0, stroke: 2.0, surface: p.bg_secondary, active: false, selected: false, color: None }
    }
    pub fn on(mut self, surface: Color32) -> Self {
        self.surface = surface;
        self
    }
    pub fn size(mut self, w: f32, h: f32) -> Self {
        self.size = vec2(w, h);
        self
    }
    pub fn selected(mut self, s: bool) -> Self {
        self.selected = s;
        self
    }
    pub fn active(mut self, a: bool) -> Self {
        self.active = a;
        self
    }
}

pub fn button_sized(ui: &mut Ui, icon: Icon, tooltip: &str, p: &Palette, selected: bool, size: f32) -> Response {
    let mut b = Btn::new(p).selected(selected);
    b.icon_size = size;
    b.size = vec2(size + 12.0, size + 8.0);
    button_ex(ui, icon, tooltip, p, b)
}

pub fn button_ex(ui: &mut Ui, icon: Icon, tooltip: &str, p: &Palette, b: Btn) -> Response {
    let (rect, resp) = ui.allocate_exact_size(b.size, Sense::click());
    paint_button(ui, &resp, rect, icon, p, b);
    let label = tooltip.lines().next().unwrap_or(tooltip).to_string();
    resp.widget_info(|| egui::WidgetInfo::labeled(Role::Button, ui.is_enabled(), &label));
    if tooltip.is_empty() { resp } else { resp.on_hover_text(europium::i18n::tr(tooltip)) }
}

/// Paint an icon button's states into an already-allocated `rect`.
pub fn paint_button(ui: &Ui, resp: &Response, rect: Rect, icon: Icon, p: &Palette, b: Btn) {
    if !ui.is_rect_visible(rect) {
        return;
    }
    let enabled = ui.is_enabled();
    let hovered = enabled && resp.hovered();
    let bg = if b.active || hovered || b.selected {
        over(b.surface, p.hover)
    } else {
        b.surface
    };
    if bg != b.surface {
        ui.painter().rect_filled(rect, 4.0, bg);
    }
    // Icon opacity eases from .85 to 1 on hover (`transition: opacity 140ms`).
    let lit = anim::ease(ui.ctx(), resp.id.with("icon-op"), hovered || b.active || b.selected, 0.14, anim::EASE_IN_OUT);
    let opacity = if enabled { 0.85 + 0.15 * lit } else { 0.5 };
    let base = b.color.unwrap_or(if b.active { p.text_normal } else { p.icon });
    let color = mix(bg, base, opacity);
    let icon_rect = Rect::from_center_size(rect.center(), Vec2::splat(b.icon_size));
    paint_stroke(ui.painter(), icon_rect, icon, color, b.stroke);
}

/// A non-interactive icon of `size` points, inline in the current layout.
pub fn show(ui: &mut Ui, icon: Icon, size: f32, color: Color32) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    paint(ui.painter(), rect, icon, color);
    resp
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_named_icon_exists() {
        use Icon::*;
        for i in [
            SidebarLeft, Search, FileSearch, GitFork, Calendar, Files, Terminal, Settings, Help, Edit, FolderPlus, FolderClosed,
            SortAsc, GalleryVertical, ChevronsUpDown, ChevronsDownUp, Bookmark, LinksIn, LinksOut, Tags, Archive, List, BookOpen, MoreVertical, Plus, X,
            ArrowLeft, ArrowRight, ChevronRight, ChevronDown, RightTriangle, ExternalLink, ArrowUp, ArrowDown, CornerDownLeft, RotateCcw,
        ] {
            assert!(geom(i.name()).is_some_and(|g| !g.prims.is_empty()), "missing icon {:?} ({})", i, i.name());
        }
    }

    #[test]
    fn path_parsing() {
        // Relative commands, implicit line-tos, compact numbers and arcs.
        let subs = flatten_path("M6 22a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h8a2.4 2.4 0 0 1 1.704.706z");
        assert_eq!(subs.len(), 1);
        let (pts, closed) = &subs[0];
        assert!(closed);
        assert_eq!(pts[0], pos2(6.0, 22.0));
        assert!(pts.iter().any(|p| (p.x - 4.0).abs() < 1e-3 && (p.y - 4.0).abs() < 1e-3));
        let m = flatten_path("M3 8L12 17L21 8");
        assert_eq!(m[0].0, vec![pos2(3.0, 8.0), pos2(12.0, 17.0), pos2(21.0, 8.0)]);
        // An arc ends exactly on its endpoint.
        let a = flatten_path("M0 0A5 5 0 0 1 10 0");
        assert_eq!(*a[0].0.last().unwrap(), pos2(10.0, 0.0));
        assert!(a[0].0.iter().any(|p| p.y < -4.0), "sweep goes through the top half");
    }

    #[test]
    fn whole_set_parses() {
        let mut n = 0;
        for name in table().keys() {
            let g = geom(name).unwrap();
            assert!(!g.prims.is_empty(), "{name} has no shapes");
            n += 1;
        }
        assert!(n > 1900);
    }
}
