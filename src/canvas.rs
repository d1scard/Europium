//! Canvas files (`.canvas`, JSON Canvas 1.0): cards, notes, links and
//! groups on an endless board, joined by edges. Fields this module does not
//! know are kept as they were.

use serde_json::{Map, Value, json};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Top,
    Right,
    Bottom,
    Left,
}

impl Side {
    pub const ALL: [Side; 4] = [Side::Top, Side::Right, Side::Bottom, Side::Left];

    fn key(self) -> &'static str {
        match self {
            Side::Top => "top",
            Side::Right => "right",
            Side::Bottom => "bottom",
            Side::Left => "left",
        }
    }

    fn parse(s: &str) -> Option<Side> {
        Some(match s {
            "top" => Side::Top,
            "right" => Side::Right,
            "bottom" => Side::Bottom,
            "left" => Side::Left,
            _ => return None,
        })
    }

    /// Outward direction.
    pub fn normal(self) -> (f64, f64) {
        match self {
            Side::Top => (0.0, -1.0),
            Side::Right => (1.0, 0.0),
            Side::Bottom => (0.0, 1.0),
            Side::Left => (-1.0, 0.0),
        }
    }
}

/// "Align" in a selection's menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
    Top,
    Middle,
    Bottom,
}

/// "Arrange" in a selection's menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Arrange {
    Row,
    Column,
    Grid,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Kind {
    Text(String),
    File { file: String, subpath: String },
    Link(String),
    Group { label: String },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Node {
    pub id: String,
    pub kind: Kind,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    /// `"1"`..`"6"` (preset colours) or `#rrggbb`.
    pub color: Option<String>,
    rest: Map<String, Value>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Edge {
    pub id: String,
    pub from: String,
    pub from_side: Option<Side>,
    pub to: String,
    pub to_side: Option<Side>,
    /// Arrow heads at each end (the default is only at `to`).
    pub from_arrow: bool,
    pub to_arrow: bool,
    pub label: String,
    pub color: Option<String>,
    rest: Map<String, Value>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Canvas {
    pub nodes: Vec<Node>,
    pub edges: Vec<Edge>,
    /// Nodes and edges that make no sense here, written back as they are.
    odd: (Vec<Value>, Vec<Value>),
    rest: Map<String, Value>,
}

/// JSON in lines: what holds only plain values is on one line, and the rest
/// is indented with tabs.
fn write_json(v: &Value) -> Vec<String> {
    let plain = |v: &Value| !v.is_object() && !v.is_array();
    let (open, close, items): (_, _, Vec<(String, &Value)>) = match v {
        Value::Array(a) if !a.iter().all(plain) => ("[", "]", a.iter().map(|v| (String::new(), v)).collect()),
        Value::Object(m) if !m.values().all(plain) => ("{", "}", m.iter().map(|(k, v)| (format!("{}:", Value::from(k.as_str())), v)).collect()),
        v => return vec![v.to_string()],
    };
    let mut out = vec![open.to_string()];
    let n = items.len();
    for (i, (key, v)) in items.into_iter().enumerate() {
        let mut lines = write_json(v);
        lines[0].insert_str(0, &key);
        if i + 1 < n {
            lines.last_mut().expect("a line").push(',');
        }
        out.extend(lines.into_iter().map(|l| format!("\t{l}")));
    }
    out.push(close.into());
    out
}

fn take_str(m: &mut Map<String, Value>, k: &str) -> Option<String> {
    let s = m.get(k)?.as_str()?.to_string();
    m.shift_remove(k);
    Some(s)
}

fn take_num(m: &mut Map<String, Value>, k: &str) -> f64 {
    m.shift_remove(k).and_then(|v| v.as_f64()).unwrap_or(0.0)
}

impl Node {
    pub fn new(id: String, kind: Kind, x: f64, y: f64, w: f64, h: f64) -> Self {
        Node { id, kind, x, y, w, h, color: None, rest: Map::new() }
    }

    fn parse(v: &Value) -> Option<Node> {
        let mut m = v.as_object()?.clone();
        let id = take_str(&mut m, "id")?;
        let ty = take_str(&mut m, "type").unwrap_or_default();
        let kind = match ty.as_str() {
            "text" => Kind::Text(take_str(&mut m, "text").unwrap_or_default()),
            "file" => Kind::File { file: take_str(&mut m, "file").unwrap_or_default(), subpath: take_str(&mut m, "subpath").unwrap_or_default() },
            "link" => Kind::Link(take_str(&mut m, "url").unwrap_or_default()),
            "group" => Kind::Group { label: take_str(&mut m, "label").unwrap_or_default() },
            _ => {
                // Unknown types stay as they are.
                m.insert("type".into(), Value::String(ty));
                Kind::Text(String::new())
            }
        };
        let (x, y, w, h) = (take_num(&mut m, "x"), take_num(&mut m, "y"), take_num(&mut m, "width"), take_num(&mut m, "height"));
        let color = take_str(&mut m, "color");
        Some(Node { id, kind, x, y, w, h, color, rest: m })
    }

    fn to_json(&self) -> Value {
        let mut m = Map::new();
        m.insert("id".into(), json!(self.id));
        match &self.kind {
            // A type of some other app's: its fields are all in `rest`.
            Kind::Text(_) if self.rest.contains_key("type") => {}
            Kind::Text(t) => {
                m.insert("type".into(), json!("text"));
                m.insert("text".into(), json!(t));
            }
            Kind::File { file, subpath } => {
                m.insert("type".into(), json!("file"));
                m.insert("file".into(), json!(file));
                if !subpath.is_empty() {
                    m.insert("subpath".into(), json!(subpath));
                }
            }
            Kind::Link(u) => {
                m.insert("type".into(), json!("link"));
                m.insert("url".into(), json!(u));
            }
            Kind::Group { label } => {
                m.insert("type".into(), json!("group"));
                if !label.is_empty() {
                    m.insert("label".into(), json!(label));
                }
            }
        }
        for (k, v) in &self.rest {
            m.insert(k.clone(), v.clone());
        }
        // Whole numbers, as the original writes them.
        for (k, v) in [("x", self.x), ("y", self.y), ("width", self.w), ("height", self.h)] {
            m.insert(k.into(), json!(v.round() as i64));
        }
        if let Some(c) = &self.color {
            m.insert("color".into(), json!(c));
        }
        Value::Object(m)
    }

    pub fn is_group(&self) -> bool {
        matches!(self.kind, Kind::Group { .. })
    }

    /// A field this module keeps as it is (a group's `background`, ...).
    pub fn extra(&self, k: &str) -> Option<&Value> {
        self.rest.get(k)
    }

    pub fn set_extra(&mut self, k: &str, v: Option<Value>) {
        match v {
            Some(v) => {
                self.rest.insert(k.to_string(), v);
            }
            None => {
                self.rest.shift_remove(k);
            }
        }
    }

    /// The middle of a side, in canvas units.
    pub fn anchor(&self, s: Side) -> (f64, f64) {
        match s {
            Side::Top => (self.x + self.w / 2.0, self.y),
            Side::Right => (self.x + self.w, self.y + self.h / 2.0),
            Side::Bottom => (self.x + self.w / 2.0, self.y + self.h),
            Side::Left => (self.x, self.y + self.h / 2.0),
        }
    }

    pub fn contains(&self, x: f64, y: f64) -> bool {
        x >= self.x && x <= self.x + self.w && y >= self.y && y <= self.y + self.h
    }

    /// Is `o` entirely inside this node?
    pub fn encloses(&self, o: &Node) -> bool {
        o.x >= self.x && o.y >= self.y && o.x + o.w <= self.x + self.w && o.y + o.h <= self.y + self.h
    }
}

impl Edge {
    pub fn new(id: String, from: String, from_side: Side, to: String, to_side: Side) -> Self {
        Edge { id, from, from_side: Some(from_side), to, to_side: Some(to_side), from_arrow: false, to_arrow: true, label: String::new(), color: None, rest: Map::new() }
    }

    fn parse(v: &Value) -> Option<Edge> {
        let mut m = v.as_object()?.clone();
        let id = take_str(&mut m, "id")?;
        let from = take_str(&mut m, "fromNode")?;
        let to = take_str(&mut m, "toNode")?;
        let from_side = take_str(&mut m, "fromSide").and_then(|s| Side::parse(&s));
        let to_side = take_str(&mut m, "toSide").and_then(|s| Side::parse(&s));
        let from_arrow = take_str(&mut m, "fromEnd").is_some_and(|s| s == "arrow");
        let to_arrow = take_str(&mut m, "toEnd").is_none_or(|s| s == "arrow");
        let label = take_str(&mut m, "label").unwrap_or_default();
        let color = take_str(&mut m, "color");
        Some(Edge { id, from, from_side, to, to_side, from_arrow, to_arrow, label, color, rest: m })
    }

    fn to_json(&self) -> Value {
        let mut m = Map::new();
        m.insert("id".into(), json!(self.id));
        m.insert("fromNode".into(), json!(self.from));
        if let Some(s) = self.from_side {
            m.insert("fromSide".into(), json!(s.key()));
        }
        if self.from_arrow {
            m.insert("fromEnd".into(), json!("arrow"));
        }
        m.insert("toNode".into(), json!(self.to));
        if let Some(s) = self.to_side {
            m.insert("toSide".into(), json!(s.key()));
        }
        if !self.to_arrow {
            m.insert("toEnd".into(), json!("none"));
        }
        if !self.label.is_empty() {
            m.insert("label".into(), json!(self.label));
        }
        if let Some(c) = &self.color {
            m.insert("color".into(), json!(c));
        }
        for (k, v) in &self.rest {
            m.insert(k.clone(), v.clone());
        }
        Value::Object(m)
    }
}

impl Canvas {
    /// Read a canvas file; an empty or broken one is an empty canvas.
    pub fn parse(text: &str) -> Canvas {
        let Ok(Value::Object(mut m)) = serde_json::from_str::<Value>(text) else { return Canvas::default() };
        let (mut c, mut take) = (Canvas::default(), |k: &str| match m.shift_remove(k) {
            Some(Value::Array(a)) => a,
            _ => vec![],
        });
        for v in take("nodes") {
            match Node::parse(&v) {
                Some(n) => c.nodes.push(n),
                None => c.odd.0.push(v),
            }
        }
        for v in take("edges") {
            match Edge::parse(&v) {
                Some(e) => c.edges.push(e),
                None => c.odd.1.push(v),
            }
        }
        c.rest = m;
        c
    }

    /// Whether the text is a canvas (or an empty file), so that it may be
    /// written again.
    pub fn readable(text: &str) -> bool {
        text.trim().is_empty() || matches!(serde_json::from_str(text), Ok(Value::Object(_)))
    }

    /// The file text, laid out as the original does: a line for each card.
    pub fn to_text(&self) -> String {
        let mut m = Map::new();
        m.insert("nodes".into(), Value::Array(self.nodes.iter().map(Node::to_json).chain(self.odd.0.iter().cloned()).collect()));
        m.insert("edges".into(), Value::Array(self.edges.iter().map(Edge::to_json).chain(self.odd.1.iter().cloned()).collect()));
        for (k, v) in &self.rest {
            m.insert(k.clone(), v.clone());
        }
        write_json(&Value::Object(m)).join("\n")
    }

    pub fn node(&self, id: &str) -> Option<&Node> {
        self.nodes.iter().find(|n| n.id == id)
    }

    /// A fresh id (16 hex digits, like the original's).
    pub fn new_id(&self, seed: u64) -> String {
        let mut x = seed ^ 0x9e37_79b9_7f4a_7c15;
        loop {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            let id = format!("{x:016x}");
            if !self.nodes.iter().any(|n| n.id == id) && !self.edges.iter().any(|e| e.id == id) {
                return id;
            }
        }
    }

    /// Point file cards at renamed files (`map`: old path to new path).
    /// True when any changed.
    pub fn rename_files(&mut self, map: &std::collections::HashMap<String, String>) -> bool {
        let mut changed = false;
        for n in &mut self.nodes {
            if let Kind::File { file, .. } = &mut n.kind
                && let Some(to) = map.get(file.as_str())
            {
                *file = to.clone();
                changed = true;
            }
            if let Some(to) = n.rest.get("background").and_then(Value::as_str).and_then(|b| map.get(b)) {
                n.rest.insert("background".into(), json!(to));
                changed = true;
            }
        }
        changed
    }

    /// Remove nodes and the edges touching them.
    pub fn remove_nodes(&mut self, ids: &[String]) {
        self.nodes.retain(|n| !ids.contains(&n.id));
        self.edges.retain(|e| !ids.contains(&e.from) && !ids.contains(&e.to) && !ids.contains(&e.id));
    }

    /// Bounds of every node: (min x, min y, max x, max y).
    pub fn bounds(&self) -> Option<(f64, f64, f64, f64)> {
        self.bounds_of(&self.nodes.iter().map(|n| n.id.clone()).collect::<Vec<_>>())
    }

    /// Bounds of the nodes `ids`.
    pub fn bounds_of(&self, ids: &[String]) -> Option<(f64, f64, f64, f64)> {
        let mut it = self.nodes.iter().filter(|n| ids.contains(&n.id));
        let n = it.next()?;
        Some(it.fold((n.x, n.y, n.x + n.w, n.y + n.h), |(a, b, c, d), n| (a.min(n.x), b.min(n.y), c.max(n.x + n.w), d.max(n.y + n.h))))
    }

    /// Copies of the nodes `ids` (and the edges between them), moved by
    /// (dx, dy). Returns the new ids, in order.
    pub fn duplicate(&mut self, ids: &[String], dx: f64, dy: f64, seed: u64) -> Vec<String> {
        let mut map: Vec<(String, String)> = vec![];
        let mut seed = seed;
        for n in self.nodes.clone().iter().filter(|n| ids.contains(&n.id)) {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            let id = self.new_id(seed);
            let mut c = n.clone();
            c.id = id.clone();
            c.x += dx;
            c.y += dy;
            map.push((n.id.clone(), id));
            // Groups stay behind the cards.
            if c.is_group() {
                self.nodes.insert(0, c);
            } else {
                self.nodes.push(c);
            }
        }
        let find = |id: &str| map.iter().find(|(a, _)| a == id).map(|(_, b)| b.clone());
        for e in self.edges.clone() {
            if let (Some(f), Some(t)) = (find(&e.from), find(&e.to)) {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                let mut c = e.clone();
                c.id = self.new_id(seed);
                c.from = f;
                c.to = t;
                self.edges.push(c);
            }
        }
        map.into_iter().map(|(_, b)| b).collect()
    }

    fn picked(&mut self, ids: &[String]) -> Vec<&mut Node> {
        self.nodes.iter_mut().filter(|n| ids.contains(&n.id)).collect()
    }

    /// Line up the nodes `ids` along an edge or their middle.
    pub fn align(&mut self, ids: &[String], how: Align) {
        let Some((x0, y0, x1, y1)) = self.bounds_of(ids) else { return };
        for n in self.picked(ids) {
            match how {
                Align::Left => n.x = x0,
                Align::Center => n.x = (x0 + x1) / 2.0 - n.w / 2.0,
                Align::Right => n.x = x1 - n.w,
                Align::Top => n.y = y0,
                Align::Middle => n.y = (y0 + y1) / 2.0 - n.h / 2.0,
                Align::Bottom => n.y = y1 - n.h,
            }
        }
    }

    /// Equal gaps between the nodes `ids`, across (true) or down.
    pub fn distribute(&mut self, ids: &[String], across: bool) {
        let mut ns = self.picked(ids);
        if ns.len() < 3 {
            return;
        }
        let key = |n: &Node| if across { (n.x, n.w) } else { (n.y, n.h) };
        ns.sort_by(|a, b| key(a).0.total_cmp(&key(b).0));
        let start = key(ns[0]).0;
        let end = ns.iter().map(|n| key(n).0 + key(n).1).fold(f64::MIN, f64::max);
        let total: f64 = ns.iter().map(|n| key(n).1).sum();
        let gap = (end - start - total) / (ns.len() - 1) as f64;
        let mut at = start;
        for n in ns {
            if across {
                n.x = at;
                at += n.w + gap;
            } else {
                n.y = at;
                at += n.h + gap;
            }
        }
    }

    /// Stretch the nodes `ids` to share their outer edges, across (true:
    /// left and right) or down.
    pub fn justify(&mut self, ids: &[String], across: bool) {
        let Some((x0, y0, x1, y1)) = self.bounds_of(ids) else { return };
        for n in self.picked(ids) {
            if across {
                n.x = x0;
                n.w = x1 - x0;
            } else {
                n.y = y0;
                n.h = y1 - y0;
            }
        }
    }

    /// Lay the nodes `ids` out in a row, a column or a grid, from their
    /// top-left corner, `gap` apart.
    pub fn arrange(&mut self, ids: &[String], how: Arrange, gap: f64) {
        let Some((x0, y0, _, _)) = self.bounds_of(ids) else { return };
        let mut ns = self.picked(ids);
        ns.sort_by(|a, b| (a.y, a.x).partial_cmp(&(b.y, b.x)).unwrap_or(std::cmp::Ordering::Equal));
        let cols = match how {
            Arrange::Row => ns.len(),
            Arrange::Column => 1,
            Arrange::Grid => (ns.len() as f64).sqrt().ceil() as usize,
        }
        .max(1);
        let cell_w = ns.iter().map(|n| n.w).fold(0.0, f64::max);
        let cell_h = ns.iter().map(|n| n.h).fold(0.0, f64::max);
        let (mut x, mut y, mut row_h) = (x0, y0, 0.0f64);
        for (i, n) in ns.into_iter().enumerate() {
            if i > 0 && i % cols == 0 {
                x = x0;
                y += row_h + gap;
                row_h = 0.0;
            }
            n.x = x;
            n.y = y;
            row_h = row_h.max(if how == Arrange::Grid { cell_h } else { n.h });
            x += if how == Arrange::Grid { cell_w } else { n.w } + gap;
        }
    }

    /// The side of `n` facing the point (x, y).
    pub fn facing(n: &Node, x: f64, y: f64) -> Side {
        let (cx, cy) = (n.x + n.w / 2.0, n.y + n.h / 2.0);
        let (dx, dy) = ((x - cx) / n.w.max(1.0), (y - cy) / n.h.max(1.0));
        if dx.abs() > dy.abs() {
            if dx > 0.0 { Side::Right } else { Side::Left }
        } else if dy > 0.0 {
            Side::Bottom
        } else {
            Side::Top
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout() {
        let t = "{\n\t\"nodes\":[\n\t\t{\"id\":\"a\",\"type\":\"text\",\"text\":\"Hi\",\"x\":0,\"y\":0,\"width\":10,\"height\":10},\n\t\t{\n\t\t\t\"id\":\"b\",\n\t\t\t\"type\":\"text\",\n\t\t\t\"text\":\"\",\n\t\t\t\"z\":{\n\t\t\t\t\"a\":[1,2]\n\t\t\t},\n\t\t\t\"x\":0,\n\t\t\t\"y\":0,\n\t\t\t\"width\":10,\n\t\t\t\"height\":10\n\t\t}\n\t],\n\t\"edges\":[]\n}";
        assert_eq!(Canvas::parse(t).to_text(), t);
    }

    fn three() -> Canvas {
        Canvas::parse(
            r#"{"nodes":[{"id":"a","type":"text","text":"","x":0,"y":0,"width":100,"height":50},{"id":"b","type":"text","text":"","x":300,"y":40,"width":50,"height":100},{"id":"c","type":"text","text":"","x":150,"y":200,"width":80,"height":80}],"edges":[{"id":"e","fromNode":"a","toNode":"b"}]}"#,
        )
    }

    fn pos(c: &Canvas, id: &str) -> (f64, f64, f64, f64) {
        let n = c.node(id).unwrap();
        (n.x, n.y, n.w, n.h)
    }

    #[test]
    fn arranges_nodes() {
        let ids: Vec<String> = ["a", "b", "c"].iter().map(|s| s.to_string()).collect();
        let mut c = three();
        c.align(&ids, Align::Left);
        assert_eq!([pos(&c, "a").0, pos(&c, "b").0, pos(&c, "c").0], [0.0; 3]);
        let mut c = three();
        c.align(&ids, Align::Bottom);
        assert_eq!([pos(&c, "a").1, pos(&c, "b").1, pos(&c, "c").1], [230.0, 180.0, 200.0]);
        let mut c = three();
        c.align(&ids, Align::Center);
        assert_eq!(pos(&c, "b").0, 150.0);
        let mut c = three();
        c.distribute(&ids, true);
        // a 0..100, c 160..240, b 300..350: gaps of 60.
        assert_eq!([pos(&c, "a").0, pos(&c, "c").0, pos(&c, "b").0], [0.0, 160.0, 300.0]);
        let mut c = three();
        c.justify(&ids, true);
        assert_eq!(pos(&c, "c"), (0.0, 200.0, 350.0, 80.0));
        let mut c = three();
        c.arrange(&ids, Arrange::Row, 20.0);
        assert_eq!([pos(&c, "a").0, pos(&c, "b").0, pos(&c, "c").0], [0.0, 120.0, 190.0]);
        assert!([pos(&c, "a").1, pos(&c, "b").1, pos(&c, "c").1].iter().all(|y| *y == 0.0));
        let mut c = three();
        c.arrange(&ids, Arrange::Column, 20.0);
        assert_eq!([pos(&c, "a").1, pos(&c, "b").1, pos(&c, "c").1], [0.0, 70.0, 190.0]);
        let mut c = three();
        c.arrange(&ids, Arrange::Grid, 10.0);
        assert_eq!(pos(&c, "c").1, 110.0);
        assert_eq!(pos(&c, "b").0, 110.0);
    }

    #[test]
    fn duplicates_nodes_with_their_edges() {
        let mut c = three();
        let new = c.duplicate(&["a".to_string(), "b".to_string()], 10.0, 0.0, 7);
        assert_eq!(new.len(), 2);
        assert_eq!(c.nodes.len(), 5);
        assert_eq!(pos(&c, &new[0]).0, 10.0);
        assert_eq!(c.edges.len(), 2);
        assert!(c.edges.iter().any(|e| e.from == new[0] && e.to == new[1]));
        let mut g = c.nodes[0].clone();
        g.set_extra("background", Some(json!("bg.png")));
        assert_eq!(g.extra("background"), Some(&json!("bg.png")));
    }

    #[test]
    fn renames_file_cards() {
        let mut c = Canvas::parse(r#"{"nodes":[{"id":"a","type":"file","file":"Old.md","x":0,"y":0,"width":10,"height":10}]}"#);
        let map = std::collections::HashMap::from([("Old.md".to_string(), "F/New.md".to_string())]);
        assert!(c.rename_files(&map));
        assert!(c.to_text().contains("\"file\":\"F/New.md\""));
        assert!(!c.rename_files(&map));
    }

    const SAMPLE: &str = r##"{
	"nodes":[
		{"id":"a","type":"text","text":"Hello","x":-10,"y":0,"width":250,"height":60,"color":"1"},
		{"id":"b","type":"file","file":"Note.md","x":300,"y":0,"width":400,"height":400,"styleAttributes":{}},
		{"id":"g","type":"group","label":"G","x":-50,"y":-50,"width":800,"height":500},
		{"id":"l","type":"link","url":"https://example.com","x":0,"y":600,"width":400,"height":300}
	],
	"edges":[
		{"id":"e","fromNode":"a","fromSide":"right","toNode":"b","toSide":"left","label":"to"}
	],
	"metadata":{"version":"1.0"}
}"##;

    #[test]
    fn round_trips_with_unknown_fields() {
        let c = Canvas::parse(SAMPLE);
        assert_eq!(c.nodes.len(), 4);
        assert_eq!(c.nodes[0].kind, Kind::Text("Hello".into()));
        assert_eq!(c.nodes[0].color.as_deref(), Some("1"));
        assert!(c.nodes[2].is_group() && c.nodes[2].encloses(&c.nodes[0]));
        let e = &c.edges[0];
        assert_eq!((e.from_side, e.to_side, e.from_arrow, e.to_arrow), (Some(Side::Right), Some(Side::Left), false, true));
        let text = c.to_text();
        assert!(text.contains("\t\"nodes\"") && text.contains("styleAttributes") && text.contains("\"metadata\""));
        assert_eq!(Canvas::parse(&text), c);
    }

    #[test]
    fn edits() {
        let mut c = Canvas::parse(SAMPLE);
        let id = c.new_id(7);
        assert_eq!(id.len(), 16);
        c.remove_nodes(&["a".into()]);
        assert!(c.edges.is_empty() && c.nodes.len() == 3);
        assert_eq!(c.bounds(), Some((-50.0, -50.0, 750.0, 900.0)));
        let n = c.node("b").unwrap();
        assert_eq!(Canvas::facing(n, 0.0, 200.0), Side::Left);
        assert_eq!(Canvas::facing(n, 500.0, 900.0), Side::Bottom);
        assert_eq!(Canvas::parse("").nodes.len(), 0);
    }
}
