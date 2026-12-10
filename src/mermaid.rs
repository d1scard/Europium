//! Mermaid diagrams: flowcharts and sequence diagrams, parsed and laid out
//! into drawing primitives. Layout is UI-free; text sizes come from a
//! [`Measure`]. Other diagram types return an error, and the caller shows
//! the source.

pub trait Measure {
    /// Width and height of (possibly multi-line) text.
    fn text(&self, s: &str, size: f32, bold: bool) -> (f32, f32);
}

/// Fills, named after the original's diagram variables.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fill {
    None,
    /// `--mermaid-surface`: nodes, actors.
    Surface,
    /// `--mermaid-surface-alt` at half opacity: subgraphs, blocks, notes.
    SurfaceAlt,
    /// `--mermaid-line-color`: arrowheads.
    Line,
    /// `--mermaid-background`: behind edge labels.
    Background,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Prim {
    Rect { x: f32, y: f32, w: f32, h: f32, r: f32, fill: Fill, stroke: bool },
    /// A closed outline.
    Poly { pts: Vec<(f32, f32)>, fill: Fill, stroke: bool },
    /// A stroked open path in the line colour.
    Line { pts: Vec<(f32, f32)>, width: f32, dashed: bool },
    /// Text centred on (x, y), or starting at x when `left`.
    Text { x: f32, y: f32, text: String, size: f32, bold: bool, muted: bool, left: bool },
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Diagram {
    pub w: f32,
    pub h: f32,
    pub prims: Vec<Prim>,
}

/// Lay out a diagram, or say why not.
pub fn render(src: &str, font: f32, m: &dyn Measure) -> Result<Diagram, String> {
    let body: Vec<&str> = src.lines().filter(|l| !l.trim().starts_with("%%") && !l.trim().is_empty()).collect();
    let head = body.first().map(|l| l.trim()).unwrap_or("");
    let kind = head.split_whitespace().next().unwrap_or("");
    match kind {
        "graph" | "flowchart" | "flowchart-elk" => {
            let dir = head.split_whitespace().nth(1).unwrap_or("TB").trim_end_matches(';');
            let f = parse_flowchart(&body[1..]);
            Ok(layout_flowchart(&f, dir, font, m))
        }
        "sequenceDiagram" => Ok(layout_sequence(&parse_sequence(&body[1..]), font, m)),
        "" => Err("Empty diagram".into()),
        other => Err(format!("Unsupported diagram type: {other}")),
    }
}

/// Labels: `<br>` breaks lines, quotes and simple tags go.
fn clean_label(s: &str) -> String {
    let s = s.trim();
    let s = s.strip_prefix('"').and_then(|x| x.strip_suffix('"')).unwrap_or(s);
    let s = s.strip_prefix('`').and_then(|x| x.strip_suffix('`')).unwrap_or(s);
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find('<') {
        out.push_str(&rest[..i]);
        let Some(j) = rest[i..].find('>') else {
            out.push_str(&rest[i..]);
            rest = "";
            break;
        };
        let tag = rest[i + 1..i + j].trim().to_ascii_lowercase();
        if tag.starts_with("br") {
            out.push('\n');
        }
        rest = &rest[i + j + 1..];
    }
    out.push_str(rest);
    out.replace("#quot;", "\"").replace("&quot;", "\"").replace("&amp;", "&").replace("&lt;", "<").replace("&gt;", ">").replace("#59;", ";").replace("\\n", "\n").replace("**", "")
}

// ---- flowcharts -------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    Rect,
    Round,
    Stadium,
    Subroutine,
    Cylinder,
    Circle,
    DoubleCircle,
    Asym,
    Rhombus,
    Hexagon,
    Parallelogram,
    ParallelogramAlt,
    Trapezoid,
    TrapezoidAlt,
}

#[derive(Debug, Clone, PartialEq)]
struct FNode {
    id: String,
    label: String,
    shape: Shape,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Head {
    None,
    Arrow,
    Circle,
    Cross,
}

#[derive(Debug, Clone, PartialEq)]
struct FEdge {
    from: usize,
    to: usize,
    label: String,
    start: Head,
    end: Head,
    dotted: bool,
    thick: bool,
    invisible: bool,
    len: usize,
}

#[derive(Debug, Clone, PartialEq)]
struct Cluster {
    title: String,
    nodes: Vec<usize>,
    parent: Option<usize>,
}

#[derive(Debug, Default)]
struct Flowchart {
    nodes: Vec<FNode>,
    edges: Vec<FEdge>,
    clusters: Vec<Cluster>,
}

impl Flowchart {
    fn node(&mut self, id: &str, label: Option<String>, shape: Option<Shape>, cluster: Option<usize>) -> usize {
        let i = match self.nodes.iter().position(|n| n.id == id) {
            Some(i) => i,
            None => {
                self.nodes.push(FNode { id: id.into(), label: id.into(), shape: Shape::Rect });
                if let Some(c) = cluster {
                    self.clusters[c].nodes.push(self.nodes.len() - 1);
                }
                self.nodes.len() - 1
            }
        };
        if let Some(l) = label {
            self.nodes[i].label = l;
        }
        if let Some(s) = shape {
            self.nodes[i].shape = s;
        }
        i
    }
}

const SHAPES: &[(&str, &str, Shape)] = &[
    ("(((", ")))", Shape::DoubleCircle),
    ("([", "])", Shape::Stadium),
    ("[[", "]]", Shape::Subroutine),
    ("[(", ")]", Shape::Cylinder),
    ("((", "))", Shape::Circle),
    ("{{", "}}", Shape::Hexagon),
    ("[/", "/]", Shape::Parallelogram),
    ("[\\", "\\]", Shape::ParallelogramAlt),
    ("[/", "\\]", Shape::Trapezoid),
    ("[\\", "/]", Shape::TrapezoidAlt),
    ("[", "]", Shape::Rect),
    ("(", ")", Shape::Round),
    ("{", "}", Shape::Rhombus),
    (">", "]", Shape::Asym),
];

struct Cur<'a> {
    s: &'a str,
    i: usize,
}

impl Cur<'_> {
    fn rest(&self) -> &str {
        &self.s[self.i..]
    }
    fn ws(&mut self) {
        while self.rest().starts_with([' ', '\t']) {
            self.i += 1;
        }
    }
    fn done(&self) -> bool {
        self.rest().trim().is_empty()
    }
    /// A node id, with its shape and label if given.
    fn node(&mut self) -> Option<(String, Option<String>, Option<Shape>)> {
        self.ws();
        let r = self.rest();
        let mut end = 0;
        for (k, c) in r.char_indices() {
            let ok = c.is_alphanumeric() || c == '_' || c == '.' && !r[k..].starts_with(".-") || (c == '-' && !r[k + 1..].starts_with(['-', '.', '>', '=']) && k > 0 && !r[..k].ends_with('-'));
            if !ok {
                break;
            }
            end = k + c.len_utf8();
        }
        if end == 0 {
            return None;
        }
        let id = r[..end].to_string();
        self.i += end;
        // Shape: try longer openers first, then find the matching closer.
        let r = self.rest();
        for (open, close, shape) in SHAPES {
            if !r.starts_with(open) {
                continue;
            }
            let inner = &r[open.len()..];
            // Quoted labels may contain closers.
            let (text, used) = if inner.trim_start().starts_with('"') {
                let lead = inner.len() - inner.trim_start().len();
                let q = &inner[lead + 1..];
                match q.find('"') {
                    Some(e) if q[e + 1..].trim_start().starts_with(close) => {
                        let after = &q[e + 1..];
                        let gap = after.len() - after.trim_start().len();
                        (q[..e].to_string(), lead + 1 + e + 1 + gap + close.len())
                    }
                    _ => continue,
                }
            } else {
                match inner.find(close) {
                    Some(e) => (inner[..e].to_string(), e + close.len()),
                    None => continue,
                }
            };
            // `[/a/]` vs `[/a\]`: the closer must be the first one found.
            if matches!(shape, Shape::Parallelogram | Shape::ParallelogramAlt | Shape::Trapezoid | Shape::TrapezoidAlt) && text.contains(['/', '\\']) {
                continue;
            }
            self.i += open.len() + used;
            // `:::class`
            if self.rest().starts_with(":::") {
                let r = self.rest();
                let e = r[3..].find(|c: char| c.is_whitespace() || c == '&' || c == '-' || c == ';').map_or(r.len(), |e| e + 3);
                self.i += e;
            }
            return Some((id, Some(clean_label(&text)), Some(*shape)));
        }
        if self.rest().starts_with(":::") {
            let r = self.rest();
            let e = r[3..].find(|c: char| c.is_whitespace() || c == '&' || c == '-' || c == ';').map_or(r.len(), |e| e + 3);
            self.i += e;
        }
        Some((id, None, None))
    }
    /// An edge, if one starts here.
    fn edge(&mut self) -> Option<(Head, Head, bool, bool, bool, usize, String)> {
        self.ws();
        let save = self.i;
        let r = self.rest();
        let mut k = 0;
        let start = match r.as_bytes().first() {
            Some(b'<') => {
                k = 1;
                Head::Arrow
            }
            Some(b'o') if r[1..].starts_with("--") || r[1..].starts_with("==") => {
                k = 1;
                Head::Circle
            }
            Some(b'x') if r[1..].starts_with("--") || r[1..].starts_with("==") => {
                k = 1;
                Head::Cross
            }
            _ => Head::None,
        };
        let body_start = k;
        while r[k..].starts_with(['-', '=', '.']) {
            k += 1;
        }
        let body = r[body_start..k].to_string();
        if r[body_start..].starts_with("~~~") {
            self.i += body_start + 3;
            let label = self.pipe_label();
            return Some((Head::None, Head::None, false, false, true, 1, label));
        }
        if body.len() < 2 && !(body == "-" && r[k..].starts_with('>')) {
            self.i = save;
            return None;
        }
        let mut end = Head::None;
        let after = &r[k..];
        if after.starts_with('>') {
            end = Head::Arrow;
            k += 1;
        } else if (after.starts_with('o') || after.starts_with('x')) && after[1..].starts_with([' ', '\t']) {
            end = if after.starts_with('o') { Head::Circle } else { Head::Cross };
            k += 1;
        }
        let dotted = body.contains('.');
        let thick = body.contains('=');
        let dashes = body.chars().filter(|c| *c == '-' || *c == '=').count();
        self.i += k;
        // `A -- text --> B`
        if end == Head::None && matches!(body.as_str(), "--" | "==" | "-.") {
            let rest = self.rest();
            let closers = ["-->", "---", "==>", "===", ".->", ".-", "--o", "--x"];
            if let Some((pos, c)) = closers.iter().filter_map(|c| rest.find(c).map(|p| (p, *c))).min_by_key(|(p, _)| *p) {
                let label = clean_label(rest[..pos].trim());
                self.i += pos + c.len();
                // Consume a longer run of the line (`-- text ---->`).
                while self.rest().starts_with(['-', '=', '.']) {
                    self.i += 1;
                }
                let e = if c.ends_with('>') || self.rest().starts_with('>') {
                    if self.rest().starts_with('>') {
                        self.i += 1;
                    }
                    Head::Arrow
                } else if c.ends_with('o') {
                    Head::Circle
                } else if c.ends_with('x') {
                    Head::Cross
                } else {
                    Head::None
                };
                return Some((start, e, dotted || c.contains('.'), thick || c.contains('='), false, 1, label));
            }
        }
        let len = if end != Head::None { dashes.saturating_sub(1) } else { dashes.saturating_sub(2) }.max(1);
        let label = self.pipe_label();
        Some((start, end, dotted, thick, false, len, label))
    }
    fn pipe_label(&mut self) -> String {
        self.ws();
        if self.rest().starts_with('|') {
            let r = &self.rest()[1..];
            if let Some(e) = r.find('|') {
                let l = clean_label(&r[..e]);
                self.i += e + 2;
                return l;
            }
        }
        String::new()
    }
}

fn split_statements(line: &str) -> Vec<&str> {
    // `;` ends statements, except inside quotes and brackets.
    let mut out = vec![];
    let (mut depth, mut quote, mut start) = (0i32, false, 0);
    for (i, c) in line.char_indices() {
        match c {
            '"' => quote = !quote,
            '[' | '(' | '{' if !quote => depth += 1,
            ']' | ')' | '}' if !quote => depth -= 1,
            ';' if !quote && depth <= 0 => {
                out.push(&line[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    out.push(&line[start..]);
    out
}

fn parse_flowchart(lines: &[&str]) -> Flowchart {
    let mut f = Flowchart::default();
    let mut stack: Vec<usize> = vec![];
    for raw in lines {
        for st in split_statements(raw) {
            let st = st.trim();
            if st.is_empty() {
                continue;
            }
            let word = st.split_whitespace().next().unwrap_or("");
            match word {
                "classDef" | "class" | "style" | "linkStyle" | "click" | "direction" | "accTitle" | "accDescr" | "accTitle:" | "accDescr:" => continue,
                "subgraph" => {
                    let rest = st["subgraph".len()..].trim();
                    let title = match rest.find('[') {
                        Some(b) if rest.ends_with(']') => clean_label(&rest[b + 1..rest.len() - 1]),
                        _ => clean_label(rest),
                    };
                    f.clusters.push(Cluster { title, nodes: vec![], parent: stack.last().copied() });
                    stack.push(f.clusters.len() - 1);
                    continue;
                }
                "end" => {
                    stack.pop();
                    continue;
                }
                _ => {}
            }
            let cl = stack.last().copied();
            let mut c = Cur { s: st, i: 0 };
            let group = |c: &mut Cur, f: &mut Flowchart| -> Vec<usize> {
                let mut g = vec![];
                while let Some((id, label, shape)) = c.node() {
                    g.push(f.node(&id, label, shape, cl));
                    c.ws();
                    if c.rest().starts_with('&') {
                        c.i += 1;
                    } else {
                        break;
                    }
                }
                g
            };
            let mut left = group(&mut c, &mut f);
            if left.is_empty() {
                continue;
            }
            while let Some((start, end, dotted, thick, invisible, len, label)) = c.edge() {
                let right = group(&mut c, &mut f);
                for &a in &left {
                    for &b in &right {
                        f.edges.push(FEdge { from: a, to: b, label: label.clone(), start, end, dotted, thick, invisible, len });
                    }
                }
                left = right;
                if c.done() {
                    break;
                }
            }
        }
    }
    f
}

/// One node in the layered layout (real or a bend point of a long edge).
#[derive(Debug, Clone)]
struct LNode {
    /// Size across ranks and along them.
    across: f32,
    along: f32,
    rank: usize,
    pos: f32,
}

fn node_size(n: &FNode, font: f32, m: &dyn Measure) -> (f32, f32) {
    let (tw, th) = m.text(&n.label, font, false);
    let (px, py) = (16.0, 10.0);
    let (w, h) = (tw + 2.0 * px, th + 2.0 * py);
    match n.shape {
        Shape::Circle | Shape::DoubleCircle => {
            let d = tw.max(th) + 2.0 * py + if n.shape == Shape::DoubleCircle { 10.0 } else { 0.0 };
            (d, d)
        }
        Shape::Rhombus => {
            let s = (tw + th) + 2.0 * py;
            (s.max(w), s.max(h) * 0.8)
        }
        Shape::Hexagon => (w + h * 0.5, h),
        Shape::Parallelogram | Shape::ParallelogramAlt | Shape::Trapezoid | Shape::TrapezoidAlt => (w + h * 0.6, h),
        Shape::Stadium => (w + h * 0.3, h),
        Shape::Subroutine => (w + 16.0, h),
        Shape::Cylinder => (w, h + 16.0),
        Shape::Asym => (w + 12.0, h),
        _ => (w, h),
    }
}

/// Clip the segment from the centre of a node towards `to` at its outline.
fn clip(shape: Shape, c: (f32, f32), w: f32, h: f32, to: (f32, f32)) -> (f32, f32) {
    let (dx, dy) = (to.0 - c.0, to.1 - c.1);
    if dx.abs() < 1e-3 && dy.abs() < 1e-3 {
        return c;
    }
    let (hw, hh) = (w / 2.0, h / 2.0);
    let t = match shape {
        Shape::Circle | Shape::DoubleCircle => {
            let r = hw;
            r / (dx * dx + dy * dy).sqrt()
        }
        Shape::Rhombus => 1.0 / (dx.abs() / hw + dy.abs() / hh),
        _ => {
            let tx = if dx.abs() > 1e-6 { hw / dx.abs() } else { f32::INFINITY };
            let ty = if dy.abs() > 1e-6 { hh / dy.abs() } else { f32::INFINITY };
            tx.min(ty)
        }
    };
    (c.0 + dx * t, c.1 + dy * t)
}

/// The point half way along a path.
fn halfway(pts: &[(f32, f32)]) -> (f32, f32) {
    let seg = |i: usize| ((pts[i + 1].0 - pts[i].0).powi(2) + (pts[i + 1].1 - pts[i].1).powi(2)).sqrt();
    let total: f32 = (0..pts.len().saturating_sub(1)).map(seg).sum();
    let mut left = total / 2.0;
    for i in 0..pts.len().saturating_sub(1) {
        let l = seg(i);
        if l >= left && l > 0.0 {
            let t = left / l;
            return (pts[i].0 + (pts[i + 1].0 - pts[i].0) * t, pts[i].1 + (pts[i + 1].1 - pts[i].1) * t);
        }
        left -= l;
    }
    pts.first().copied().unwrap_or((0.0, 0.0))
}

/// A smooth curve through points (Catmull-Rom, sampled).
fn smooth(pts: &[(f32, f32)]) -> Vec<(f32, f32)> {
    if pts.len() < 3 {
        return pts.to_vec();
    }
    let mut out = vec![pts[0]];
    for i in 0..pts.len() - 1 {
        let p0 = if i == 0 { pts[0] } else { pts[i - 1] };
        let (p1, p2) = (pts[i], pts[i + 1]);
        let p3 = if i + 2 < pts.len() { pts[i + 2] } else { pts[i + 1] };
        for s in 1..=8 {
            let t = s as f32 / 8.0;
            let (t2, t3) = (t * t, t * t * t);
            let f = |a: f32, b: f32, c: f32, d: f32| 0.5 * (2.0 * b + (-a + c) * t + (2.0 * a - 5.0 * b + 4.0 * c - d) * t2 + (-a + 3.0 * b - 3.0 * c + d) * t3);
            out.push((f(p0.0, p1.0, p2.0, p3.0), f(p0.1, p1.1, p2.1, p3.1)));
        }
    }
    out
}

fn arrowhead(tip: (f32, f32), from: (f32, f32), head: Head, out: &mut Vec<Prim>) -> (f32, f32) {
    let (dx, dy) = (tip.0 - from.0, tip.1 - from.1);
    let len = (dx * dx + dy * dy).sqrt().max(1e-3);
    let (ux, uy) = (dx / len, dy / len);
    match head {
        Head::None => tip,
        Head::Arrow => {
            let (l, w) = (9.0, 4.5);
            let base = (tip.0 - ux * l, tip.1 - uy * l);
            out.push(Prim::Poly { pts: vec![tip, (base.0 - uy * w, base.1 + ux * w), (base.0 + uy * w, base.1 - ux * w)], fill: Fill::Line, stroke: false });
            base
        }
        Head::Circle => {
            let r = 4.0;
            let c = (tip.0 - ux * r, tip.1 - uy * r);
            out.push(Prim::Poly { pts: ellipse(c.0, c.1, r, r, 0.0, std::f32::consts::TAU, 16), fill: Fill::Line, stroke: false });
            (c.0 - ux * r, c.1 - uy * r)
        }
        Head::Cross => {
            let c = (tip.0 - ux * 5.0, tip.1 - uy * 5.0);
            let d = 4.0;
            out.push(Prim::Line { pts: vec![(c.0 - d, c.1 - d), (c.0 + d, c.1 + d)], width: 2.0, dashed: false });
            out.push(Prim::Line { pts: vec![(c.0 - d, c.1 + d), (c.0 + d, c.1 - d)], width: 2.0, dashed: false });
            tip
        }
    }
}

fn ellipse(cx: f32, cy: f32, rx: f32, ry: f32, from: f32, to: f32, n: usize) -> Vec<(f32, f32)> {
    (0..=n).map(|i| from + (to - from) * i as f32 / n as f32).map(|a| (cx + rx * a.cos(), cy + ry * a.sin())).collect()
}

fn shape_prims(shape: Shape, cx: f32, cy: f32, w: f32, h: f32, out: &mut Vec<Prim>) {
    let (x, y) = (cx - w / 2.0, cy - h / 2.0);
    let poly = |pts: Vec<(f32, f32)>| Prim::Poly { pts, fill: Fill::Surface, stroke: true };
    use std::f32::consts::PI;
    match shape {
        Shape::Rect => out.push(Prim::Rect { x, y, w, h, r: 4.0, fill: Fill::Surface, stroke: true }),
        Shape::Round => out.push(Prim::Rect { x, y, w, h, r: 10.0, fill: Fill::Surface, stroke: true }),
        Shape::Stadium => out.push(Prim::Rect { x, y, w, h, r: h / 2.0, fill: Fill::Surface, stroke: true }),
        Shape::Subroutine => {
            out.push(Prim::Rect { x, y, w, h, r: 0.0, fill: Fill::Surface, stroke: true });
            out.push(Prim::Line { pts: vec![(x + 8.0, y), (x + 8.0, y + h)], width: 1.0, dashed: false });
            out.push(Prim::Line { pts: vec![(x + w - 8.0, y), (x + w - 8.0, y + h)], width: 1.0, dashed: false });
        }
        Shape::Circle => out.push(poly(ellipse(cx, cy, w / 2.0, h / 2.0, 0.0, 2.0 * PI, 48))),
        Shape::DoubleCircle => {
            out.push(poly(ellipse(cx, cy, w / 2.0, h / 2.0, 0.0, 2.0 * PI, 48)));
            out.push(Prim::Poly { pts: ellipse(cx, cy, w / 2.0 - 5.0, h / 2.0 - 5.0, 0.0, 2.0 * PI, 48), fill: Fill::None, stroke: true });
        }
        Shape::Cylinder => {
            let ry = 7.0;
            let mut pts = ellipse(cx, y + ry, w / 2.0, ry, PI, 2.0 * PI, 24);
            pts.extend(ellipse(cx, y + h - ry, w / 2.0, ry, 0.0, PI, 24));
            out.push(poly(pts));
            out.push(Prim::Poly { pts: ellipse(cx, y + ry, w / 2.0, ry, 0.0, PI, 24), fill: Fill::None, stroke: true });
        }
        Shape::Rhombus => out.push(poly(vec![(cx, y), (x + w, cy), (cx, y + h), (x, cy)])),
        Shape::Hexagon => {
            let d = h / 4.0;
            out.push(poly(vec![(x + d, y), (x + w - d, y), (x + w, cy), (x + w - d, y + h), (x + d, y + h), (x, cy)]))
        }
        Shape::Parallelogram => {
            let d = h * 0.3;
            out.push(poly(vec![(x + d, y), (x + w, y), (x + w - d, y + h), (x, y + h)]))
        }
        Shape::ParallelogramAlt => {
            let d = h * 0.3;
            out.push(poly(vec![(x, y), (x + w - d, y), (x + w, y + h), (x + d, y + h)]))
        }
        Shape::Trapezoid => {
            let d = h * 0.3;
            out.push(poly(vec![(x + d, y), (x + w - d, y), (x + w, y + h), (x, y + h)]))
        }
        Shape::TrapezoidAlt => {
            let d = h * 0.3;
            out.push(poly(vec![(x, y), (x + w, y), (x + w - d, y + h), (x + d, y + h)]))
        }
        Shape::Asym => out.push(poly(vec![(x, y), (x + w, y), (x + w, y + h), (x, y + h), (x + 12.0, cy)])),
    }
}

fn layout_flowchart(f: &Flowchart, dir: &str, font: f32, m: &dyn Measure) -> Diagram {
    let n = f.nodes.len();
    let horizontal = matches!(dir, "LR" | "RL");
    let reversed = matches!(dir, "BT" | "RL");
    const NODE_SEP: f32 = 40.0;
    const RANK_SEP: f32 = 48.0;
    let sizes: Vec<(f32, f32)> = f.nodes.iter().map(|x| node_size(x, font, m)).collect();
    // Edges for ranking: drop self loops, reverse back edges (DFS).
    let mut adj: Vec<Vec<usize>> = vec![vec![]; n];
    for (k, e) in f.edges.iter().enumerate() {
        if e.from != e.to {
            adj[e.from].push(k);
        }
    }
    let mut reversed_edge = vec![false; f.edges.len()];
    let mut state = vec![0u8; n];
    for root in 0..n {
        if state[root] != 0 {
            continue;
        }
        let mut stack = vec![(root, 0usize)];
        state[root] = 1;
        while let Some(&mut (v, ref mut i)) = stack.last_mut() {
            if *i < adj[v].len() {
                let k = adj[v][*i];
                *i += 1;
                let w = f.edges[k].to;
                match state[w] {
                    0 => {
                        state[w] = 1;
                        stack.push((w, 0));
                    }
                    1 => reversed_edge[k] = true,
                    _ => {}
                }
            } else {
                state[v] = 2;
                stack.pop();
            }
        }
    }
    let dag: Vec<(usize, usize, usize, usize)> = f
        .edges
        .iter()
        .enumerate()
        .filter(|(_, e)| e.from != e.to)
        .map(|(k, e)| if reversed_edge[k] { (e.to, e.from, e.len, k) } else { (e.from, e.to, e.len, k) })
        .collect();
    // Longest-path ranks.
    let mut rank = vec![0usize; n];
    for _ in 0..n {
        let mut changed = false;
        for &(a, b, len, _) in &dag {
            if rank[b] < rank[a] + len {
                rank[b] = rank[a] + len;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    // Pull sources down next to their first child (tighter graphs).
    for v in 0..n {
        if dag.iter().all(|&(_, b, _, _)| b != v) {
            let kids: Vec<usize> = dag.iter().filter(|&&(a, _, _, _)| a == v).map(|&(_, b, len, _)| rank[b].saturating_sub(len)).collect();
            if let Some(&mn) = kids.iter().min() {
                rank[v] = mn;
            }
        }
    }
    // Layered nodes: real ones, then bend points for long edges.
    let mut ln: Vec<LNode> = (0..n)
        .map(|i| {
            let (w, h) = sizes[i];
            let (across, along) = if horizontal { (h, w) } else { (w, h) };
            LNode { across, along, rank: rank[i], pos: 0.0 }
        })
        .collect();
    // Each edge's chain of layered nodes, from its DAG source to target.
    let mut chains: Vec<(usize, Vec<usize>)> = vec![];
    for &(a, b, _, k) in &dag {
        let mut chain = vec![a];
        let label = &f.edges[k].label;
        let (lw, lh) = if label.is_empty() { (0.0, 0.0) } else { m.text(label, font * 0.875, false) };
        for r in rank[a] + 1..rank[b] {
            ln.push(LNode { across: if horizontal { lh } else { lw }.max(4.0), along: 0.0, rank: r, pos: 0.0 });
            chain.push(ln.len() - 1);
        }
        chain.push(b);
        chains.push((k, chain));
    }
    let maxr = ln.iter().map(|x| x.rank).max().unwrap_or(0);
    let mut layers: Vec<Vec<usize>> = vec![vec![]; maxr + 1];
    for (i, x) in ln.iter().enumerate() {
        layers[x.rank].push(i);
    }
    let mut up: Vec<Vec<usize>> = vec![vec![]; ln.len()];
    let mut down: Vec<Vec<usize>> = vec![vec![]; ln.len()];
    for (_, c) in &chains {
        for w in c.windows(2) {
            down[w[0]].push(w[1]);
            up[w[1]].push(w[0]);
        }
    }
    // Ordering: barycenter sweeps, keeping subgraph members together.
    let cluster_of: Vec<Option<usize>> = (0..ln.len()).map(|i| f.clusters.iter().rposition(|c| c.nodes.contains(&i))).collect();
    let mut order: Vec<f32> = vec![0.0; ln.len()];
    for l in &layers {
        for (k, &v) in l.iter().enumerate() {
            order[v] = k as f32;
        }
    }
    for sweep in 0..8 {
        let downwards = sweep % 2 == 0;
        let range: Vec<usize> = if downwards { (1..=maxr).collect() } else { (0..maxr).rev().collect() };
        for r in range {
            let mut keyed: Vec<(f32, f32, usize)> = layers[r]
                .iter()
                .map(|&v| {
                    let nb = if downwards { &up[v] } else { &down[v] };
                    let bc = if nb.is_empty() { order[v] } else { nb.iter().map(|&u| order[u]).sum::<f32>() / nb.len() as f32 };
                    (bc, order[v], v)
                })
                .collect();
            keyed.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
            // Group by cluster at the position of its first member.
            let mut grouped: Vec<usize> = vec![];
            let mut seen: Vec<Option<usize>> = vec![];
            for &(_, _, v) in &keyed {
                let c = cluster_of[v];
                if c.is_some() && seen.contains(&c) {
                    continue;
                }
                if c.is_some() {
                    seen.push(c);
                    grouped.extend(keyed.iter().filter(|x| cluster_of[x.2] == c).map(|x| x.2));
                } else {
                    grouped.push(v);
                }
            }
            for (k, &v) in grouped.iter().enumerate() {
                order[v] = k as f32;
            }
            layers[r] = grouped;
        }
    }
    // Positions across: pack, then pull towards neighbours.
    let gap = |a: usize, b: usize| -> f32 {
        let base = if a < n && b < n { NODE_SEP } else { NODE_SEP / 2.0 };
        // Leave room for subgraph borders between different groups.
        base + if cluster_of[a] != cluster_of[b] { 16.0 } else { 0.0 }
    };
    for l in &layers {
        let mut x = 0.0;
        for (k, &v) in l.iter().enumerate() {
            if k > 0 {
                x += gap(l[k - 1], v);
            }
            ln[v].pos = x + ln[v].across / 2.0;
            x += ln[v].across;
        }
    }
    for it in 0..12 {
        let downwards = it % 2 == 0;
        let range: Vec<usize> = if downwards { (0..=maxr).collect() } else { (0..=maxr).rev().collect() };
        for r in range {
            let l = layers[r].clone();
            let want: Vec<f32> = l
                .iter()
                .map(|&v| {
                    let nb: Vec<usize> = up[v].iter().chain(down[v].iter()).copied().collect();
                    if nb.is_empty() { ln[v].pos } else { nb.iter().map(|&u| ln[u].pos).sum::<f32>() / nb.len() as f32 }
                })
                .collect();
            for (k, &v) in l.iter().enumerate() {
                ln[v].pos = want[k];
            }
            // Resolve overlaps from the middle out.
            for k in 1..l.len() {
                let (a, b) = (l[k - 1], l[k]);
                let min = ln[a].pos + ln[a].across / 2.0 + gap(a, b) + ln[b].across / 2.0;
                if ln[b].pos < min {
                    ln[b].pos = min;
                }
            }
            for k in (0..l.len().saturating_sub(1)).rev() {
                let (a, b) = (l[k], l[k + 1]);
                let max = ln[b].pos - ln[b].across / 2.0 - gap(a, b) - ln[a].across / 2.0;
                if ln[a].pos > max {
                    ln[a].pos = max;
                }
            }
        }
    }
    // Along: rank bands.
    let mut band = vec![0.0f32; maxr + 1];
    for x in &ln {
        band[x.rank] = band[x.rank].max(x.along);
    }
    let mut start = vec![0.0f32; maxr + 1];
    for r in 1..=maxr {
        start[r] = start[r - 1] + band[r - 1] + RANK_SEP;
    }
    let total_along = start[maxr] + band[maxr];
    let min_across = ln.iter().map(|x| x.pos - x.across / 2.0).fold(f32::INFINITY, f32::min);
    let margin = 8.0 + if f.clusters.is_empty() { 0.0 } else { 16.0 };
    let top_margin = 8.0 + if f.clusters.is_empty() { 0.0 } else { 32.0 };
    let center = |i: usize| -> (f32, f32) {
        let x = &ln[i];
        let a = x.pos - min_across + margin;
        let mut b = start[x.rank] + band[x.rank] / 2.0;
        if reversed {
            b = total_along - b;
        }
        let b = b + top_margin;
        if horizontal { (b, a) } else { (a, b) }
    };
    let mut prims = vec![];
    // Subgraphs: boxes around their members (and nested subgraphs).
    let mut boxes: Vec<Option<(f32, f32, f32, f32)>> = vec![None; f.clusters.len()];
    for ci in (0..f.clusters.len()).rev() {
        let mut bb: Option<(f32, f32, f32, f32)> = None;
        let mut grow = |r: (f32, f32, f32, f32)| {
            bb = Some(match bb {
                None => r,
                Some(b) => (b.0.min(r.0), b.1.min(r.1), b.2.max(r.2), b.3.max(r.3)),
            })
        };
        for &v in &f.clusters[ci].nodes {
            let (cx, cy) = center(v);
            let (w, h) = sizes[v];
            grow((cx - w / 2.0 - 16.0, cy - h / 2.0 - 32.0, cx + w / 2.0 + 16.0, cy + h / 2.0 + 16.0));
        }
        for (cj, c) in f.clusters.iter().enumerate() {
            if c.parent == Some(ci)
                && let Some(b) = boxes[cj]
            {
                grow((b.0 - 12.0, b.1 - 28.0, b.2 + 12.0, b.3 + 12.0));
            }
        }
        boxes[ci] = bb;
    }
    for (ci, c) in f.clusters.iter().enumerate() {
        if let Some((x0, y0, x1, y1)) = boxes[ci] {
            prims.push(Prim::Rect { x: x0, y: y0, w: x1 - x0, h: y1 - y0, r: 4.0, fill: Fill::SurfaceAlt, stroke: true });
            prims.push(Prim::Text { x: (x0 + x1) / 2.0, y: y0 + 14.0, text: c.title.clone(), size: font * 0.875, bold: true, muted: false, left: false });
        }
    }
    // Edges.
    let mut labels = vec![];
    for (k, chain) in &chains {
        let e = &f.edges[*k];
        if e.invisible {
            continue;
        }
        let mut pts: Vec<(f32, f32)> = chain.iter().map(|&v| center(v)).collect();
        if reversed_edge[*k] {
            pts.reverse();
        }
        let (a, b) = (e.from, e.to);
        // Edges between the same two nodes bow apart.
        let twins: Vec<usize> = chains.iter().filter(|(j, _)| {
            let o = &f.edges[*j];
            !o.invisible && ((o.from == a && o.to == b) || (o.from == b && o.to == a))
        }).map(|(j, _)| *j).collect();
        if twins.len() > 1 && pts.len() == 2 {
            let k = twins.iter().position(|j| j == k).unwrap_or(0) as f32 - (twins.len() - 1) as f32 / 2.0;
            // Perpendicular to a canonical direction, so opposite edges
            // separate instead of mirroring each other.
            let (p0, p1) = if a < b { (pts[0], pts[1]) } else { (pts[1], pts[0]) };
            let (dx, dy) = (p1.0 - p0.0, p1.1 - p0.1);
            let l = (dx * dx + dy * dy).sqrt().max(1.0);
            let off = 18.0 * k;
            let mid = ((pts[0].0 + pts[1].0) / 2.0 - dy / l * off, (pts[0].1 + pts[1].1) / 2.0 + dx / l * off);
            pts.insert(1, mid);
        }
        let next = pts[1];
        let prev = pts[pts.len() - 2];
        pts[0] = clip(f.nodes[a].shape, pts[0], sizes[a].0, sizes[a].1, next);
        let last = pts.len() - 1;
        pts[last] = clip(f.nodes[b].shape, pts[last], sizes[b].0, sizes[b].1, prev);
        let mut curve = smooth(&pts);
        let cl = curve.len();
        let mut heads = vec![];
        let end_base = arrowhead(curve[cl - 1], curve[cl - 2], e.end, &mut heads);
        let start_base = arrowhead(curve[0], curve[1], e.start, &mut heads);
        curve[cl - 1] = end_base;
        curve[0] = start_base;
        prims.push(Prim::Line { pts: curve.clone(), width: if e.thick { 3.0 } else { 1.0 }, dashed: e.dotted });
        prims.extend(heads);
        if !e.label.is_empty() {
            labels.push((halfway(&curve), e.label.clone()));
        }
    }
    // Self loops: a small arc on the node's right.
    for e in f.edges.iter().filter(|e| e.from == e.to && !e.invisible) {
        let (cx, cy) = center(e.from);
        let (w, h) = sizes[e.from];
        let x = cx + w / 2.0;
        let pts = vec![(x, cy - h / 4.0), (x + 20.0, cy - h / 2.0 - 6.0), (x + 32.0, cy), (x + 20.0, cy + h / 2.0 + 6.0), (x, cy + h / 4.0)];
        let mut c = smooth(&pts);
        let cl = c.len();
        let mut heads = vec![];
        let base = arrowhead(c[cl - 1], c[cl - 2], e.end, &mut heads);
        c[cl - 1] = base;
        prims.push(Prim::Line { pts: c, width: if e.thick { 3.0 } else { 1.0 }, dashed: e.dotted });
        prims.extend(heads);
        if !e.label.is_empty() {
            labels.push(((x + 40.0, cy), e.label.clone()));
        }
    }
    // Nodes over edges, labels over everything.
    for (i, node) in f.nodes.iter().enumerate() {
        let (cx, cy) = center(i);
        let (w, h) = sizes[i];
        shape_prims(node.shape, cx, cy, w, h, &mut prims);
        prims.push(Prim::Text { x: cx, y: cy, text: node.label.clone(), size: font, bold: false, muted: false, left: false });
    }
    for ((x, y), t) in labels {
        let (tw, th) = m.text(&t, font * 0.875, false);
        prims.push(Prim::Rect { x: x - tw / 2.0 - 4.0, y: y - th / 2.0 - 2.0, w: tw + 8.0, h: th + 4.0, r: 2.0, fill: Fill::Background, stroke: false });
        prims.push(Prim::Text { x, y, text: t, size: font * 0.875, bold: false, muted: false, left: false });
    }
    bounds(prims)
}

/// Size the diagram to its content, with a margin.
fn bounds(prims: Vec<Prim>) -> Diagram {
    let (mut x1, mut y1) = (0.0f32, 0.0f32);
    for p in &prims {
        match p {
            Prim::Rect { x, y, w, h, .. } => {
                x1 = x1.max(x + w);
                y1 = y1.max(y + h);
            }
            Prim::Poly { pts, .. } | Prim::Line { pts, .. } => {
                for (x, y) in pts {
                    x1 = x1.max(*x);
                    y1 = y1.max(*y);
                }
            }
            Prim::Text { x, y, size, .. } => {
                x1 = x1.max(*x);
                y1 = y1.max(y + size);
            }
        }
    }
    Diagram { w: x1 + 8.0, h: y1 + 8.0, prims }
}

// ---- sequence diagrams ------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
enum SeqItem {
    Message { from: usize, to: usize, text: String, dashed: bool, head: Head, open: bool },
    Note { from: usize, to: usize, side: i8, text: String },
    BlockStart { kind: String, label: String },
    BlockElse { label: String },
    BlockEnd,
}

#[derive(Debug, Default)]
struct Sequence {
    actors: Vec<(String, String, bool)>,
    items: Vec<SeqItem>,
    autonumber: bool,
    title: Option<String>,
}

impl Sequence {
    fn actor(&mut self, id: &str) -> usize {
        let id = id.trim();
        match self.actors.iter().position(|a| a.0 == id) {
            Some(i) => i,
            None => {
                self.actors.push((id.into(), id.into(), false));
                self.actors.len() - 1
            }
        }
    }
}

const ARROWS: &[(&str, bool, Head, bool)] = &[
    ("-->>", true, Head::Arrow, false),
    ("->>", false, Head::Arrow, false),
    ("<<-->>", true, Head::Arrow, false),
    ("<<->>", false, Head::Arrow, false),
    ("--x", true, Head::Cross, false),
    ("-x", false, Head::Cross, false),
    ("--)", true, Head::Arrow, true),
    ("-)", false, Head::Arrow, true),
    ("-->", true, Head::None, false),
    ("->", false, Head::None, false),
];

fn parse_sequence(lines: &[&str]) -> Sequence {
    let mut s = Sequence::default();
    for raw in lines {
        let l = raw.trim();
        let word = l.split_whitespace().next().unwrap_or("");
        let rest = l[word.len()..].trim();
        match word {
            "participant" | "actor" => {
                let (id, alias) = match rest.split_once(" as ") {
                    Some((a, b)) => (a.trim(), clean_label(b)),
                    None => (rest, clean_label(rest)),
                };
                let i = s.actor(id);
                s.actors[i].1 = alias;
                s.actors[i].2 = word == "actor";
            }
            "autonumber" => s.autonumber = true,
            "title" => s.title = Some(clean_label(rest.trim_start_matches(':'))),
            "activate" | "deactivate" | "create" | "destroy" | "box" | "link" | "links" | "properties" | "details" => {}
            "Note" | "note" => {
                let (pos, text) = rest.split_once(':').unwrap_or((rest, ""));
                let pos = pos.trim();
                let (side, who) = if let Some(w) = pos.strip_prefix("right of") {
                    (1, w)
                } else if let Some(w) = pos.strip_prefix("left of") {
                    (-1, w)
                } else {
                    (0, pos.strip_prefix("over").unwrap_or(pos))
                };
                let ids: Vec<usize> = who.split(',').map(|w| s.actor(w)).collect();
                let (a, b) = (ids[0], *ids.last().unwrap_or(&ids[0]));
                s.items.push(SeqItem::Note { from: a.min(b), to: a.max(b), side, text: clean_label(text) });
            }
            "loop" | "alt" | "opt" | "par" | "critical" | "break" | "rect" => s.items.push(SeqItem::BlockStart { kind: word.into(), label: if word == "rect" { String::new() } else { clean_label(rest) } }),
            "else" | "and" | "option" => s.items.push(SeqItem::BlockElse { label: clean_label(rest) }),
            "end" => s.items.push(SeqItem::BlockEnd),
            _ => {
                let (lhs, text) = l.split_once(':').unwrap_or((l, ""));
                let found = ARROWS.iter().filter_map(|a| lhs.find(a.0).map(|p| (p, a))).min_by_key(|(p, a)| (*p, std::cmp::Reverse(a.0.len())));
                if let Some((p, (tok, dashed, head, open))) = found {
                    let from = lhs[..p].trim();
                    let to = lhs[p + tok.len()..].trim().trim_start_matches(['+', '-']);
                    if from.is_empty() || to.is_empty() {
                        continue;
                    }
                    let (f, t) = (s.actor(from), s.actor(to));
                    s.items.push(SeqItem::Message { from: f, to: t, text: clean_label(text), dashed: *dashed, head: *head, open: *open });
                }
            }
        }
    }
    s
}

/// An open `loop`/`alt`/… frame: top, touched actor range, kind, label
/// and its `else` dividers.
type Frame = (f32, usize, usize, String, String, Vec<(f32, String)>);

fn layout_sequence(s: &Sequence, font: f32, m: &dyn Measure) -> Diagram {
    let n = s.actors.len().max(1);
    const BOX_H: f32 = 40.0;
    const MIN_W: f32 = 100.0;
    const MARGIN: f32 = 50.0;
    let small = font * 0.875;
    let widths: Vec<f32> = s.actors.iter().map(|a| (m.text(&a.1, font, false).0 + 32.0).max(MIN_W)).collect();
    // Gaps between neighbours: wide enough for the messages between them.
    let mut gap = vec![MARGIN; n];
    for it in &s.items {
        match it {
            SeqItem::Message { from, to, text, .. } if from != to => {
                let (a, b) = (*from.min(to), *from.max(to));
                let need = m.text(text, small, false).0 + 24.0;
                let have: f32 = (a..b).map(|i| widths[i] / 2.0 + gap[i] + widths[i + 1] / 2.0).sum();
                if need > have {
                    gap[b - 1] += need - have;
                }
            }
            SeqItem::Message { from, text, .. } => {
                let need = m.text(text, small, false).0 + 50.0;
                if *from + 1 < n && need > widths[*from] / 2.0 + gap[*from] + widths[*from + 1] / 2.0 {
                    gap[*from] += need - (widths[*from] / 2.0 + gap[*from] + widths[*from + 1] / 2.0);
                }
            }
            _ => {}
        }
    }
    let mut cx = vec![0.0f32; n];
    let mut x = 8.0;
    for i in 0..s.actors.len() {
        cx[i] = x + widths[i] / 2.0;
        x += widths[i] + gap[i];
    }
    let mut prims = vec![];
    let mut y = 8.0;
    if let Some(t) = &s.title {
        prims.push(Prim::Text { x: 0.0, y: y + font * 0.7, text: t.clone(), size: font * 1.1, bold: true, muted: false, left: true });
        y += font * 2.0;
    }
    let top = y;
    let mut body = vec![];
    y += BOX_H + 20.0;
    let mut stack: Vec<Frame> = vec![];
    let mut number = 0;
    let note_w = |t: &str| (m.text(t, small, false).0 + 20.0).max(80.0);
    let touch = |stack: &mut Vec<Frame>, a: usize, b: usize| {
        for f in stack.iter_mut() {
            f.1 = f.1.min(a);
            f.2 = f.2.max(b);
        }
    };
    for it in &s.items {
        match it {
            SeqItem::Message { from, to, text, dashed, head, open } => {
                touch(&mut stack, *from.min(to), *from.max(to));
                let (_, th) = if text.is_empty() { (0.0, 0.0) } else { m.text(text, small, false) };
                y += th + 6.0;
                let (x0, x1) = (cx[*from], cx[*to]);
                let label = if s.autonumber {
                    number += 1;
                    format!("{number}. {text}").trim_end().to_string()
                } else {
                    text.clone()
                };
                if from == to {
                    body.push(Prim::Text { x: x0 + 8.0, y: y - th / 2.0 - 2.0, text: label, size: small, bold: false, muted: false, left: true });
                    let pts = smooth(&[(x0, y), (x0 + 36.0, y + 2.0), (x0 + 40.0, y + 14.0), (x0 + 36.0, y + 26.0), (x0, y + 28.0)]);
                    let mut pts = pts;
                    let cl = pts.len();
                    let base = arrowhead(pts[cl - 1], pts[cl - 2], if *head == Head::None { Head::Arrow } else { *head }, &mut body);
                    pts[cl - 1] = base;
                    body.push(Prim::Line { pts, width: 1.0, dashed: *dashed });
                    y += 40.0;
                } else {
                    body.push(Prim::Text { x: (x0 + x1) / 2.0, y: y - th / 2.0 - 4.0, text: label, size: small, bold: false, muted: false, left: false });
                    let mut heads = vec![];
                    let tip = (x1, y);
                    let base = if *open {
                        // Open arrowhead `-)`: two strokes.
                        let d = if x1 > x0 { -9.0 } else { 9.0 };
                        heads.push(Prim::Line { pts: vec![(x1 + d, y - 5.0), tip, (x1 + d, y + 5.0)], width: 1.0, dashed: false });
                        tip
                    } else if *head == Head::None {
                        tip
                    } else {
                        arrowhead(tip, (x0, y), *head, &mut heads)
                    };
                    body.push(Prim::Line { pts: vec![(x0, y), base], width: 1.0, dashed: *dashed });
                    body.extend(heads);
                    y += 16.0;
                }
            }
            SeqItem::Note { from, to, side, text } => {
                touch(&mut stack, *from, *to);
                let (tw, th) = m.text(text, small, false);
                let w = note_w(text).max(tw + 20.0);
                let (x0, x1) = match side {
                    1 => (cx[*from] + 10.0, cx[*from] + 10.0 + w),
                    -1 => (cx[*from] - 10.0 - w, cx[*from] - 10.0),
                    _ => {
                        let (a, b) = (cx[*from], cx[*to]);
                        let span = (b - a + 50.0).max(w);
                        ((a + b) / 2.0 - span / 2.0, (a + b) / 2.0 + span / 2.0)
                    }
                };
                y += 6.0;
                let h = th + 16.0;
                body.push(Prim::Rect { x: x0, y, w: x1 - x0, h, r: 4.0, fill: Fill::SurfaceAlt, stroke: true });
                body.push(Prim::Text { x: (x0 + x1) / 2.0, y: y + h / 2.0, text: text.clone(), size: small, bold: false, muted: false, left: false });
                y += h + 12.0;
            }
            SeqItem::BlockStart { kind, label } => {
                y += 8.0;
                stack.push((y, usize::MAX, 0, kind.clone(), label.clone(), vec![]));
                y += 34.0;
            }
            SeqItem::BlockElse { label } => {
                if let Some(f) = stack.last_mut() {
                    y += 6.0;
                    f.5.push((y, label.clone()));
                    y += 30.0;
                }
            }
            SeqItem::BlockEnd => {
                if let Some((y0, a, b, kind, label, elses)) = stack.pop() {
                    y += 6.0;
                    let (a, b) = if a == usize::MAX { (0, n - 1) } else { (a, b) };
                    let x0 = cx[a] - widths[a] / 2.0 - 8.0 - 8.0 * stack.len() as f32;
                    let x1 = cx[b] + widths[b] / 2.0 + 8.0 + 8.0 * stack.len() as f32;
                    // Outer frames widen the touched range of their parent.
                    touch(&mut stack, a, b);
                    let mut frame = vec![Prim::Rect { x: x0, y: y0, w: x1 - x0, h: y - y0, r: 4.0, fill: Fill::SurfaceAlt, stroke: true }];
                    if kind != "rect" {
                        let (kw, kh) = m.text(&kind, small, true);
                        frame.push(Prim::Poly { pts: vec![(x0, y0), (x0 + kw + 16.0, y0), (x0 + kw + 16.0, y0 + kh + 4.0), (x0 + kw + 10.0, y0 + kh + 10.0), (x0, y0 + kh + 10.0)], fill: Fill::Surface, stroke: true });
                        frame.push(Prim::Text { x: x0 + 8.0, y: y0 + (kh + 10.0) / 2.0, text: kind.clone(), size: small, bold: true, muted: false, left: true });
                        if !label.is_empty() {
                            frame.push(Prim::Text { x: (x0 + x1) / 2.0 + kw / 2.0, y: y0 + (kh + 10.0) / 2.0, text: format!("[{label}]"), size: small, bold: false, muted: true, left: false });
                        }
                    }
                    for (ey, el) in elses {
                        frame.push(Prim::Line { pts: vec![(x0, ey), (x1, ey)], width: 1.0, dashed: true });
                        if !el.is_empty() {
                            frame.push(Prim::Text { x: (x0 + x1) / 2.0, y: ey + 14.0, text: format!("[{el}]"), size: small, bold: false, muted: true, left: false });
                        }
                    }
                    // Frames go under what they contain.
                    body.splice(0..0, frame);
                    y += 12.0;
                }
            }
        }
    }
    y += 12.0;
    let bottom = y;
    // Lifelines, then actor boxes at the top and bottom.
    for &x in cx.iter().take(s.actors.len()) {
        prims.push(Prim::Line { pts: vec![(x, top + BOX_H), (x, bottom)], width: 0.5, dashed: false });
    }
    prims.extend(body);
    for (i, a) in s.actors.iter().enumerate() {
        for by in [top, bottom] {
            if a.2 {
                // Stick figure for `actor`.
                let c = (cx[i], by + 8.0);
                prims.push(Prim::Poly { pts: ellipse(c.0, c.1, 6.0, 6.0, 0.0, std::f32::consts::TAU, 20), fill: Fill::Surface, stroke: true });
                prims.push(Prim::Line { pts: vec![(c.0, c.1 + 6.0), (c.0, c.1 + 18.0)], width: 1.0, dashed: false });
                prims.push(Prim::Line { pts: vec![(c.0 - 9.0, c.1 + 10.0), (c.0 + 9.0, c.1 + 10.0)], width: 1.0, dashed: false });
                prims.push(Prim::Line { pts: vec![(c.0 - 8.0, c.1 + 28.0), (c.0, c.1 + 18.0), (c.0 + 8.0, c.1 + 28.0)], width: 1.0, dashed: false });
                prims.push(Prim::Text { x: cx[i], y: by + BOX_H + 6.0, text: a.1.clone(), size: font, bold: false, muted: false, left: false });
            } else {
                prims.push(Prim::Rect { x: cx[i] - widths[i] / 2.0, y: by, w: widths[i], h: BOX_H, r: 4.0, fill: Fill::Surface, stroke: true });
                prims.push(Prim::Text { x: cx[i], y: by + BOX_H / 2.0, text: a.1.clone(), size: font, bold: false, muted: false, left: false });
            }
        }
    }
    // Shift right if anything (left notes, frames) went past the edge.
    let min_x = prims
        .iter()
        .map(|p| match p {
            Prim::Rect { x, .. } => *x,
            Prim::Poly { pts, .. } | Prim::Line { pts, .. } => pts.iter().map(|p| p.0).fold(f32::INFINITY, f32::min),
            Prim::Text { x, left: true, .. } => *x,
            Prim::Text { .. } => f32::INFINITY,
        })
        .fold(f32::INFINITY, f32::min);
    if min_x < 8.0 {
        let d = 8.0 - min_x;
        for p in &mut prims {
            match p {
                Prim::Rect { x, .. } | Prim::Text { x, .. } => *x += d,
                Prim::Poly { pts, .. } | Prim::Line { pts, .. } => pts.iter_mut().for_each(|p| p.0 += d),
            }
        }
    }
    let mut d = bounds(prims);
    d.h = d.h.max(bottom + BOX_H + 8.0);
    d
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fixed;
    impl Measure for Fixed {
        fn text(&self, s: &str, size: f32, _: bool) -> (f32, f32) {
            let lines: Vec<&str> = s.split('\n').collect();
            (lines.iter().map(|l| l.chars().count()).max().unwrap_or(0) as f32 * size * 0.5, lines.len() as f32 * size * 1.2)
        }
    }

    fn texts(d: &Diagram) -> Vec<(f32, f32, String)> {
        d.prims
            .iter()
            .filter_map(|p| match p {
                Prim::Text { x, y, text, .. } => Some((*x, *y, text.clone())),
                _ => None,
            })
            .collect()
    }

    fn at(d: &Diagram, t: &str) -> (f32, f32) {
        texts(d).into_iter().find(|x| x.2 == t).map(|x| (x.0, x.1)).unwrap_or_else(|| panic!("no {t:?} in {:?}", texts(d)))
    }

    #[test]
    fn parses_flowchart_syntax() {
        let f = parse_flowchart(&[
            "A[Start] --> B{Is it?}",
            "B -->|Yes| C(Round)",
            "B -- No --> D([Stadium]) & E((Circle))",
            "C -.-> F[(DB)]; D ==> F",
            "F --- G[[Sub]]",
            "subgraph one [Group one]",
            "  H>Flag] --x I{{Hex}}",
            "end",
            "classDef x fill:#f00",
            "J[\"Quoted [with] brackets\"] --o K[/Para/]",
        ]);
        let ids: Vec<&str> = f.nodes.iter().map(|n| n.id.as_str()).collect();
        assert_eq!(ids, vec!["A", "B", "C", "D", "E", "F", "G", "H", "I", "J", "K"]);
        let shape = |id: &str| f.nodes.iter().find(|n| n.id == id).unwrap().shape;
        assert_eq!(shape("B"), Shape::Rhombus);
        assert_eq!(shape("D"), Shape::Stadium);
        assert_eq!(shape("E"), Shape::Circle);
        assert_eq!(shape("F"), Shape::Cylinder);
        assert_eq!(shape("G"), Shape::Subroutine);
        assert_eq!(shape("H"), Shape::Asym);
        assert_eq!(shape("I"), Shape::Hexagon);
        assert_eq!(shape("K"), Shape::Parallelogram);
        assert_eq!(f.nodes[9].label, "Quoted [with] brackets");
        let e = |a: &str, b: &str| f.edges.iter().find(|e| f.nodes[e.from].id == a && f.nodes[e.to].id == b).unwrap_or_else(|| panic!("{a}->{b}"));
        assert_eq!(e("B", "C").label, "Yes");
        assert_eq!(e("B", "D").label, "No");
        assert_eq!(e("B", "E").label, "No");
        assert!(e("C", "F").dotted);
        assert!(e("D", "F").thick);
        assert_eq!(e("F", "G").end, Head::None);
        assert_eq!(e("H", "I").end, Head::Cross);
        assert_eq!(e("J", "K").end, Head::Circle);
        assert_eq!(f.clusters[0].title, "Group one");
        assert_eq!(f.clusters[0].nodes.len(), 2);
    }

    #[test]
    fn flowchart_layout_directions() {
        let d = render("graph TD\nA --> B\nA --> C\nB --> D\nC --> D", 16.0, &Fixed).unwrap();
        let (a, b, c, dd) = (at(&d, "A"), at(&d, "B"), at(&d, "C"), at(&d, "D"));
        assert!(b.1 > a.1 && c.1 > a.1 && dd.1 > b.1);
        assert!((b.1 - c.1).abs() < 0.1 && (b.0 - c.0).abs() > 40.0);
        // Centred: A sits between its children.
        assert!((a.0 - (b.0 + c.0) / 2.0).abs() < 1.0);
        let d = render("flowchart LR\nA --> B --> C", 16.0, &Fixed).unwrap();
        let (a, b, c) = (at(&d, "A"), at(&d, "B"), at(&d, "C"));
        assert!(a.0 < b.0 && b.0 < c.0 && (a.1 - c.1).abs() < 0.1);
        let d = render("graph BT\nA --> B", 16.0, &Fixed).unwrap();
        assert!(at(&d, "A").1 > at(&d, "B").1);
        // Cycles still lay out.
        let d = render("graph TD\nA --> B --> C --> A\nB --> B", 16.0, &Fixed).unwrap();
        assert!(at(&d, "C").1 > at(&d, "A").1);
        // Arrowheads are drawn as filled triangles.
        assert!(d.prims.iter().any(|p| matches!(p, Prim::Poly { fill: Fill::Line, .. })));
        assert!(render("pie\n\"a\": 1", 16.0, &Fixed).is_err());
    }

    #[test]
    fn sequence_diagrams() {
        let s = parse_sequence(&[
            "participant A as Alice",
            "actor B as Bob",
            "A->>B: Hello",
            "B-->>A: Hi!",
            "A-)B: async",
            "Note right of B: thinks",
            "loop Every minute",
            "  A->>A: self",
            "alt ok",
            "  B->>A: yes",
            "else not ok",
            "  B-xA: no",
            "end",
            "end",
        ]);
        assert_eq!(s.actors.iter().map(|a| a.1.as_str()).collect::<Vec<_>>(), vec!["Alice", "Bob"]);
        assert!(s.actors[1].2);
        assert!(matches!(&s.items[1], SeqItem::Message { dashed: true, from: 1, to: 0, .. }));
        assert!(matches!(&s.items[2], SeqItem::Message { open: true, .. }));
        let d = layout_sequence(&s, 16.0, &Fixed);
        let hello = at(&d, "Hello");
        let hi = at(&d, "Hi!");
        assert!(hi.1 > hello.1);
        assert!(texts(&d).iter().any(|t| t.2 == "loop"));
        assert!(texts(&d).iter().any(|t| t.2 == "[not ok]"));
        // Alice and Bob appear at the top and bottom.
        assert_eq!(texts(&d).iter().filter(|t| t.2 == "Alice").count(), 2);
        let d = render("sequenceDiagram\nautonumber\nA->>B: one\nB->>A: two", 16.0, &Fixed).unwrap();
        assert!(texts(&d).iter().any(|t| t.2 == "2. two"));
    }
}
