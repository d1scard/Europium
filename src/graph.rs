//! The graph view's model: a force simulation that lays notes out, the
//! neighbourhood a local graph shows, and the order the timelapse reveals
//! things in.
//!
//! The simulation is the usual many-body layout (velocity Verlet, as d3's
//! force module does it): a pull to the centre, springs along links,
//! repulsion between all nodes (Barnes-Hut), and collisions.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

/// The strength of each force.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Forces {
    pub center: f32,
    pub repel: f32,
    pub link: f32,
    pub distance: f32,
}

impl Default for Forces {
    fn default() -> Self {
        Forces { center: 0.1, repel: 1000.0, link: 1.0, distance: 250.0 }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Body {
    pub x: f32,
    pub y: f32,
    vx: f32,
    vy: f32,
    /// Held here (while it is dragged).
    pub held: Option<(f32, f32)>,
}

const ALPHA_MIN: f32 = 0.001;
/// Reaches `ALPHA_MIN` from 1 in 300 steps.
const ALPHA_DECAY: f32 = 0.022_762_777;
const VELOCITY_KEEP: f32 = 0.6;
const COLLIDE: f32 = 60.0;
const COLLIDE_STRENGTH: f32 = 0.5;
const THETA2: f32 = 0.81;
const MIN_DIST2: f32 = 30.0;

/// The simulation: named bodies joined by links.
#[derive(Debug, Clone, Default)]
pub struct Sim {
    pub keys: Vec<String>,
    pub bodies: Vec<Body>,
    /// Links between bodies, from and to.
    pub links: Vec<(usize, usize)>,
    /// How many links each body has.
    pub degree: Vec<usize>,
    pub at: HashMap<String, usize>,
    alpha: f32,
    target: f32,
    pub forces: Forces,
}

/// A number from 0 to 1 that depends only on `key`.
fn chance(key: &str, salt: u64) -> f32 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (key, salt).hash(&mut h);
    (h.finish() >> 40) as f32 / (1u64 << 24) as f32
}

impl Sim {
    /// Show these nodes and links. Nodes already here stay where they are;
    /// new ones start near what they link to, or around the rest. Returns
    /// where each node was before (for anything kept beside the bodies).
    pub fn set(&mut self, keys: Vec<String>, links: &[(String, String)]) -> Vec<Option<usize>> {
        let was: Vec<Option<usize>> = keys.iter().map(|k| self.at.get(k).copied()).collect();
        let first = self.bodies.is_empty();
        let at: HashMap<String, usize> = keys.iter().enumerate().map(|(i, k)| (k.clone(), i)).collect();
        let pairs: Vec<(usize, usize)> = links.iter().filter_map(|(a, b)| Some((*at.get(a)?, *at.get(b)?))).filter(|(a, b)| a != b).collect();
        let mut placed: Vec<Option<Body>> = was.iter().map(|o| o.map(|i| self.bodies[i])).collect();
        // New nodes: in a ring around the old ones, unless linked to some.
        let radius = placed.iter().flatten().map(|b| b.x * b.x + b.y * b.y).fold(0.0, f32::max).sqrt();
        let fresh = placed.iter().filter(|b| b.is_none()).count();
        let room = fresh as f32 * 3600.0;
        let ring = (room / std::f32::consts::PI + radius * radius).sqrt() - radius;
        let near = room.sqrt();
        let mut linked: Vec<Vec<usize>> = vec![vec![]; keys.len()];
        for &(a, b) in &pairs {
            linked[a].push(b);
            linked[b].push(a);
        }
        for i in 0..keys.len() {
            if placed[i].is_some() {
                continue;
            }
            let (c1, c2) = (chance(&keys[i], 1), chance(&keys[i], 2));
            let friends: Vec<Body> = linked[i].iter().filter_map(|&j| placed[j]).collect();
            let (x, y) = if friends.is_empty() {
                let (t, l) = (c1 * std::f32::consts::TAU, radius + c2.sqrt() * ring);
                (l * t.cos(), l * t.sin())
            } else {
                let n = friends.len() as f32;
                let (x, y) = friends.iter().fold((0.0, 0.0), |a, b| (a.0 + b.x, a.1 + b.y));
                (x / n + (c1 - 0.5) * near, y / n + (c2 - 0.5) * near)
            };
            placed[i] = Some(Body { x, y, ..Default::default() });
        }
        self.bodies = placed.into_iter().map(Option::unwrap_or_default).collect();
        self.degree = linked.iter().map(Vec::len).collect();
        self.links = pairs;
        self.keys = keys;
        self.at = at;
        self.heat(if first { 1.0 } else { 0.3 });
        was
    }

    /// Get things moving again.
    pub fn heat(&mut self, alpha: f32) {
        self.alpha = self.alpha.max(alpha);
    }

    /// Keep moving at this pace (0 lets it settle).
    pub fn keep_at(&mut self, alpha: f32) {
        self.target = alpha;
    }

    pub fn moving(&self) -> bool {
        self.alpha > ALPHA_MIN
    }

    pub fn set_forces(&mut self, f: Forces) {
        // Too weak a repulsion piles everything up.
        let f = Forces { repel: if f.repel.abs() < 1.0 { 1.0 } else { f.repel }, ..f };
        if f != self.forces {
            self.forces = f;
            self.heat(0.3);
        }
    }

    /// One step (a 60th of a second).
    pub fn step(&mut self) {
        if !self.moving() || self.bodies.is_empty() {
            return;
        }
        self.alpha += (self.target - self.alpha) * ALPHA_DECAY;
        let a = self.alpha;
        for b in &mut self.bodies {
            b.vx -= b.x * self.forces.center * a;
            b.vy -= b.y * self.forces.center * a;
        }
        self.pull(a);
        self.push(a);
        self.collide();
        for b in &mut self.bodies {
            b.vx *= VELOCITY_KEEP;
            b.vy *= VELOCITY_KEEP;
            b.x += b.vx;
            b.y += b.vy;
            if let Some((x, y)) = b.held {
                *b = Body { x, y, vx: 0.0, vy: 0.0, held: b.held };
            }
        }
    }

    /// Springs along links; nodes with many links move less.
    fn pull(&mut self, alpha: f32) {
        for &(s, t) in &self.links {
            let (ds, dt) = (self.degree[s].max(1) as f32, self.degree[t].max(1) as f32);
            let (a, b) = (self.bodies[s], self.bodies[t]);
            let dx = or_tiny(b.x + b.vx - a.x - a.vx, t);
            let dy = or_tiny(b.y + b.vy - a.y - a.vy, s);
            let l = (dx * dx + dy * dy).sqrt();
            let k = (l - self.forces.distance) / l * alpha * self.forces.link / ds.min(dt);
            let bias = ds / (ds + dt);
            let (dx, dy) = (dx * k, dy * k);
            self.bodies[t].vx -= dx * bias;
            self.bodies[t].vy -= dy * bias;
            self.bodies[s].vx += dx * (1.0 - bias);
            self.bodies[s].vy += dy * (1.0 - bias);
        }
    }

    /// Every node pushes every other, far groups taken as one.
    fn push(&mut self, alpha: f32) {
        let tree = Tree::new(&self.bodies);
        let k = -self.forces.repel * alpha;
        let pushes: Vec<(f32, f32)> = (0..self.bodies.len()).map(|i| tree.force(&self.bodies, i)).collect();
        for (b, (fx, fy)) in self.bodies.iter_mut().zip(pushes) {
            b.vx += fx * k;
            b.vy += fy * k;
        }
    }

    /// Nodes keep clear of one another.
    fn collide(&mut self) {
        let reach = COLLIDE * 2.0;
        let ahead: Vec<(f32, f32)> = self.bodies.iter().map(|b| (b.x + b.vx, b.y + b.vy)).collect();
        let cell = |p: (f32, f32)| ((p.0 / reach).floor() as i32, (p.1 / reach).floor() as i32);
        let mut grid: HashMap<(i32, i32), Vec<usize>> = HashMap::new();
        for (i, p) in ahead.iter().enumerate() {
            grid.entry(cell(*p)).or_default().push(i);
        }
        for (i, &me) in ahead.iter().enumerate() {
            let (cx, cy) = cell(me);
            for gx in cx - 1..=cx + 1 {
                for gy in cy - 1..=cy + 1 {
                    for &j in grid.get(&(gx, gy)).into_iter().flatten().filter(|&&j| j > i) {
                        let dx = or_tiny(me.0 - self.bodies[j].x - self.bodies[j].vx, i);
                        let dy = or_tiny(me.1 - self.bodies[j].y - self.bodies[j].vy, j);
                        let l = (dx * dx + dy * dy).sqrt();
                        if l < reach {
                            let k = (reach - l) / l * COLLIDE_STRENGTH * 0.5;
                            self.bodies[i].vx += dx * k;
                            self.bodies[i].vy += dy * k;
                            self.bodies[j].vx -= dx * k;
                            self.bodies[j].vy -= dy * k;
                        }
                    }
                }
            }
        }
    }
}

/// `v`, or a tiny nudge when it is 0, so nodes on one spot come apart.
fn or_tiny(v: f32, n: usize) -> f32 {
    if v == 0.0 { ((n * 7919 % 101) as f32 - 50.5) * 1e-6 } else { v }
}

/// A quadtree over the bodies.
struct Tree {
    cells: Vec<Cell>,
    /// The next body in the same leaf.
    next: Vec<Option<usize>>,
}

struct Cell {
    x: f32,
    y: f32,
    half: f32,
    count: f32,
    sx: f32,
    sy: f32,
    kids: [Option<usize>; 4],
    body: Option<usize>,
    leaf: bool,
}

const MAX_DEPTH: usize = 24;

impl Tree {
    fn cell(x: f32, y: f32, half: f32) -> Cell {
        Cell { x, y, half, count: 0.0, sx: 0.0, sy: 0.0, kids: [None; 4], body: None, leaf: true }
    }

    fn new(bodies: &[Body]) -> Tree {
        let (mut lo, mut hi) = ((f32::MAX, f32::MAX), (f32::MIN, f32::MIN));
        for b in bodies {
            lo = (lo.0.min(b.x), lo.1.min(b.y));
            hi = (hi.0.max(b.x), hi.1.max(b.y));
        }
        let half = ((hi.0 - lo.0).max(hi.1 - lo.1) / 2.0).max(1.0);
        let mut t = Tree { cells: vec![Tree::cell((lo.0 + hi.0) / 2.0, (lo.1 + hi.1) / 2.0, half)], next: vec![None; bodies.len()] };
        for i in 0..bodies.len() {
            t.insert(bodies, 0, i, 0);
        }
        t
    }

    fn insert(&mut self, bodies: &[Body], c: usize, i: usize, depth: usize) {
        let b = bodies[i];
        let cell = &mut self.cells[c];
        cell.count += 1.0;
        cell.sx += b.x;
        cell.sy += b.y;
        if cell.leaf {
            match cell.body {
                Some(j) if depth < MAX_DEPTH => {
                    cell.leaf = false;
                    cell.body = None;
                    self.put(bodies, c, j, depth);
                }
                old => {
                    self.next[i] = old;
                    cell.body = Some(i);
                    return;
                }
            }
        }
        self.put(bodies, c, i, depth);
    }

    /// Insert into the right quarter of cell `c`.
    fn put(&mut self, bodies: &[Body], c: usize, i: usize, depth: usize) {
        let b = bodies[i];
        let Cell { x, y, half, .. } = self.cells[c];
        let (right, below) = (b.x >= x, b.y >= y);
        let q = right as usize + 2 * below as usize;
        let k = match self.cells[c].kids[q] {
            Some(k) => k,
            None => {
                let h = half / 2.0;
                self.cells.push(Tree::cell(if right { x + h } else { x - h }, if below { y + h } else { y - h }, h));
                let k = self.cells.len() - 1;
                self.cells[c].kids[q] = Some(k);
                k
            }
        };
        self.insert(bodies, k, i, depth + 1);
    }

    /// The pull of all the others on body `i`, at strength 1.
    fn force(&self, bodies: &[Body], i: usize) -> (f32, f32) {
        let me = bodies[i];
        let mut f = (0.0, 0.0);
        let mut add = |dx: f32, dy: f32, n: f32| {
            let (dx, dy) = (or_tiny(dx, i), or_tiny(dy, i + 1));
            let mut l = dx * dx + dy * dy;
            if l < MIN_DIST2 {
                l = (MIN_DIST2 * l).sqrt();
            }
            f.0 += dx * n / l;
            f.1 += dy * n / l;
        };
        let mut todo = vec![0usize];
        while let Some(c) = todo.pop() {
            let c = &self.cells[c];
            if c.count == 0.0 {
                continue;
            }
            if c.leaf {
                let mut b = c.body;
                while let Some(j) = b {
                    if j != i {
                        add(bodies[j].x - me.x, bodies[j].y - me.y, 1.0);
                    }
                    b = self.next[j];
                }
                continue;
            }
            let (dx, dy) = (c.sx / c.count - me.x, c.sy / c.count - me.y);
            let w = c.half * 2.0;
            if w * w / THETA2 < dx * dx + dy * dy {
                add(dx, dy, c.count);
            } else {
                todo.extend(c.kids.iter().flatten());
            }
        }
        f
    }
}

/// What a local graph follows out from its note.
#[derive(Debug, Clone, Copy)]
pub struct Local {
    pub depth: u32,
    /// Links from other files.
    pub incoming: bool,
    /// Links to other files.
    pub outgoing: bool,
    /// Links among the files shown, too.
    pub neighbors: bool,
}

/// A local graph: each node with the weight that sets its size, and the
/// links between them. Tags end the trail (`is_tag`).
pub fn local_graph(center: &str, links: &[(String, String)], is_tag: impl Fn(&str) -> bool, o: Local) -> (BTreeMap<String, f32>, Vec<(String, String)>) {
    let mut seen: BTreeMap<String, f32> = BTreeMap::from([(center.to_string(), 30.0)]);
    let mut kept: BTreeSet<(String, String)> = BTreeSet::new();
    let fall = 30.0 / o.depth.max(1) as f32;
    for d in 0..o.depth {
        let mut found: BTreeSet<&str> = BTreeSet::new();
        for (a, b) in links {
            let (ha, hb) = (seen.contains_key(a), seen.contains_key(b));
            if o.outgoing && ha && !hb && !is_tag(a) {
                found.insert(b);
                kept.insert((a.clone(), b.clone()));
            } else if o.incoming && hb && !ha && !is_tag(b) {
                found.insert(a);
                kept.insert((a.clone(), b.clone()));
            }
        }
        seen.extend(found.into_iter().map(|k| (k.to_string(), 30.0 - fall * (d + 1) as f32)));
    }
    if o.neighbors {
        kept.extend(links.iter().filter(|(a, b)| seen.contains_key(a) && seen.contains_key(b)).cloned());
    }
    (seen, kept.into_iter().collect())
}

/// The timelapse: files oldest first, each with what it links to.
pub type Story = Vec<(String, Vec<String>)>;

/// How many steps a timelapse has: one per file (when files without links
/// show) and one per link.
pub fn story_len(story: &Story, orphans: bool) -> usize {
    story.iter().map(|(_, l)| l.len() + orphans as usize).sum()
}

/// The nodes and links shown at step `n` of the timelapse.
pub fn story_at(story: &Story, orphans: bool, n: usize) -> (HashSet<String>, Vec<(String, String)>) {
    let files: HashSet<&String> = story.iter().map(|s| &s.0).collect();
    let mut nodes: HashSet<String> = HashSet::new();
    let mut links = vec![];
    let mut left = n;
    'all: for (f, to) in story {
        if orphans {
            nodes.insert(f.clone());
            if left == 0 {
                break;
            }
            left -= 1;
        }
        for t in to {
            if left == 0 {
                break 'all;
            }
            left -= 1;
            links.push((f.clone(), t.clone()));
        }
    }
    if !orphans {
        nodes.extend(links.iter().map(|l| l.0.clone()));
    }
    // Tags and missing notes come with the first link to them; a file
    // that has not been written yet does not.
    nodes.extend(links.iter().filter(|l| !orphans || !files.contains(&l.1)).map(|l| l.1.clone()));
    links.retain(|(a, b)| nodes.contains(a) && nodes.contains(b));
    (nodes, links)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn l(v: &[(&str, &str)]) -> Vec<(String, String)> {
        v.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
    }

    fn sim(keys: &[&str], links: &[(&str, &str)]) -> Sim {
        let mut s = Sim::default();
        s.set(keys.iter().map(|k| k.to_string()).collect(), &l(links));
        s
    }

    fn dist(s: &Sim, a: &str, b: &str) -> f32 {
        let (a, b) = (s.bodies[s.at[a]], s.bodies[s.at[b]]);
        ((a.x - b.x).powi(2) + (a.y - b.y).powi(2)).sqrt()
    }

    #[test]
    fn settles_with_links_at_their_length() {
        let mut s = sim(&["a", "b", "c", "d"], &[("a", "b"), ("c", "d")]);
        let mut n = 0;
        while s.moving() && n < 2000 {
            s.step();
            n += 1;
        }
        assert!((295..=310).contains(&n), "{n} steps");
        assert!(s.bodies.iter().all(|b| b.x.is_finite() && b.y.is_finite()));
        // Links come out about as long as asked, and nothing overlaps.
        for (a, b) in [("a", "b"), ("c", "d")] {
            assert!((200.0..320.0).contains(&dist(&s, a, b)), "{}", dist(&s, a, b));
        }
        assert!(dist(&s, "a", "c") > 100.0 && dist(&s, "b", "d") > 100.0);
    }

    #[test]
    fn nodes_on_one_spot_come_apart() {
        let mut s = sim(&["a", "b", "c"], &[]);
        for b in &mut s.bodies {
            (b.x, b.y) = (5.0, 5.0);
        }
        for _ in 0..60 {
            s.step();
        }
        assert!(s.bodies.iter().all(|b| b.x.is_finite()));
        assert!(dist(&s, "a", "b") > 10.0 && dist(&s, "b", "c") > 10.0);
    }

    #[test]
    fn far_groups_push_like_their_members() {
        // The quadtree's answer is close to adding every pair up.
        let keys: Vec<String> = (0..300).map(|i| format!("n{i}")).collect();
        let mut s = Sim::default();
        s.set(keys, &[]);
        let t = Tree::new(&s.bodies);
        for i in [0, 57, 299] {
            let me = s.bodies[i];
            let (mut x, mut y) = (0.0, 0.0);
            for (j, b) in s.bodies.iter().enumerate().filter(|(j, _)| *j != i) {
                let (dx, dy) = (b.x - me.x, b.y - me.y);
                let d = (dx * dx + dy * dy).max((MIN_DIST2 * (dx * dx + dy * dy)).sqrt().min(MIN_DIST2));
                x += dx / d;
                y += dy / d;
                assert!(j < 300);
            }
            let f = t.force(&s.bodies, i);
            let err = ((f.0 - x).powi(2) + (f.1 - y).powi(2)).sqrt();
            assert!(err < 0.2 * (x * x + y * y).sqrt() + 0.02, "{f:?} vs {x},{y}");
        }
    }

    #[test]
    fn held_nodes_and_kept_places() {
        let mut s = sim(&["a", "b"], &[("a", "b")]);
        s.bodies[0].held = Some((40.0, -7.0));
        s.step();
        assert_eq!((s.bodies[0].x, s.bodies[0].y), (40.0, -7.0));
        // A new node starts by its neighbour; the others do not jump.
        let b = s.bodies[1];
        let was = s.set(vec!["b".into(), "new".into(), "a".into()], &l(&[("a", "b"), ("a", "new")]));
        assert_eq!(was, vec![Some(1), None, Some(0)]);
        assert_eq!((s.bodies[0].x, s.bodies[2].x), (b.x, 40.0));
        assert!(dist(&s, "a", "new") < 60.0);
        assert_eq!(s.degree, vec![1, 1, 2]);
    }

    #[test]
    fn local_neighbourhoods() {
        let links = l(&[("hub", "a"), ("hub", "b"), ("b", "hub"), ("a", "b"), ("a", "far"), ("in", "hub"), ("hub", "#t"), ("other", "#t")]);
        let go = |o| local_graph("hub", &links, |k| k.starts_with('#'), o);
        let o = Local { depth: 1, incoming: true, outgoing: true, neighbors: false };
        let (n, e) = go(o);
        assert_eq!(n.keys().collect::<Vec<_>>(), ["#t", "a", "b", "hub", "in"]);
        assert_eq!((n["hub"], n["a"]), (30.0, 0.0));
        assert!(!e.contains(&("a".into(), "b".into())));
        assert!(go(Local { neighbors: true, ..o }).1.contains(&("a".into(), "b".into())));
        assert!(!go(Local { incoming: false, ..o }).0.contains_key("in"));
        assert_eq!(go(Local { outgoing: false, ..o }).0.keys().collect::<Vec<_>>(), ["b", "hub", "in"]);
        // Two steps out reaches `far`, but not through a tag.
        let n = go(Local { depth: 2, ..o }).0;
        assert!(n.contains_key("far") && !n.contains_key("other"));
        assert_eq!((n["a"], n["far"]), (15.0, 0.0));
    }

    #[test]
    fn timelapse_order() {
        let s: Story = vec![("old".into(), vec!["new".into(), "missing".into()]), ("new".into(), vec!["old".into()])];
        assert_eq!(story_len(&s, true), 5);
        let names = |n| {
            let mut v: Vec<String> = story_at(&s, true, n).0.into_iter().collect();
            v.sort();
            v.join(" ")
        };
        assert_eq!(names(0), "old");
        assert_eq!(names(2), "old");
        assert_eq!(names(3), "missing new old");
        let (_, e) = story_at(&s, true, 5);
        assert_eq!(e.len(), 3);
    }
}
