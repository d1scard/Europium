//! Tab groups: the main area split into groups side by side or one above
//! the other, each with its own tabs. The focused group's tabs live in
//! `Workspace::tabs`, `active`, `stacked` and `editor`; the other groups
//! are parked here until they are focused (or drawn).

use super::editor::EditorState;
use super::{Tab, Workspace};
use egui::{Rect, pos2};
use std::cell::Cell;
use std::collections::BTreeMap;

#[derive(Default)]
pub struct Group {
    pub tabs: Vec<Tab>,
    pub active: usize,
    pub stacked: bool,
    pub editor: EditorState,
}

/// The split tree. `across` splits lay their children side by side.
#[derive(Clone, Debug, PartialEq)]
pub enum Node {
    Leaf(usize),
    Split { across: bool, kids: Vec<(Node, f32)> },
}

pub struct Groups {
    pub root: Node,
    pub parked: BTreeMap<usize, Group>,
    pub focused: usize,
    /// Groups shown in windows of their own, outside the split tree.
    pub windows: Vec<usize>,
    next: usize,
}

impl Default for Groups {
    fn default() -> Self {
        Groups { root: Node::Leaf(0), parked: BTreeMap::new(), focused: 0, windows: vec![], next: 1 }
    }
}

thread_local! {
    /// The group being drawn: widget ids of its views are salted with it.
    static PANE: Cell<usize> = const { Cell::new(0) };
}

/// A widget id for something in a group's tab header or view. The first
/// group's ids are the plain `Id::unique` ones.
pub fn pane_id(source: impl std::hash::Hash + std::fmt::Debug) -> egui::Id {
    match PANE.get() {
        0 => egui::Id::unique(source),
        g => egui::Id::unique((source, "pane", g)),
    }
}

pub fn set_pane(g: usize) {
    PANE.set(g);
}

/// The group being drawn.
pub fn current_pane() -> usize {
    PANE.get()
}

/// A tab header being dragged.
#[derive(Clone, Copy, Debug)]
pub struct DraggedTab {
    pub group: usize,
    pub index: usize,
}

impl Node {
    pub fn leaves(&self, out: &mut Vec<usize>) {
        match self {
            Node::Leaf(g) => out.push(*g),
            Node::Split { kids, .. } => kids.iter().for_each(|(k, _)| k.leaves(out)),
        }
    }

    /// Put `new` beside `target`, after it.
    fn insert_beside(&mut self, target: usize, new: usize, across: bool) -> bool {
        match self {
            Node::Leaf(g) if *g == target => {
                *self = Node::Split { across, kids: vec![(Node::Leaf(target), 0.5), (Node::Leaf(new), 0.5)] };
                true
            }
            Node::Leaf(_) => false,
            Node::Split { across: a, kids } => {
                if *a == across
                    && let Some(i) = kids.iter().position(|(k, _)| *k == Node::Leaf(target))
                {
                    let half = kids[i].1 / 2.0;
                    kids[i].1 = half;
                    kids.insert(i + 1, (Node::Leaf(new), half));
                    return true;
                }
                kids.iter_mut().any(|(k, _)| k.insert_beside(target, new, across))
            }
        }
    }

    /// Take `target` out; a split left with one child becomes that child.
    fn remove(&mut self, target: usize) -> bool {
        let Node::Split { kids, .. } = self else { return false };
        let found = if let Some(i) = kids.iter().position(|(k, _)| *k == Node::Leaf(target)) {
            let (_, share) = kids.remove(i);
            // Its room goes to the neighbour before it (or after).
            let j = i.saturating_sub(1).min(kids.len().saturating_sub(1));
            if let Some(k) = kids.get_mut(j) {
                k.1 += share;
            }
            true
        } else {
            kids.iter_mut().any(|(k, _)| k.remove(target))
        };
        if kids.len() == 1 {
            *self = kids.remove(0).0;
        }
        found
    }

    /// Each group's rectangle within `rect`.
    pub fn layout(&self, rect: Rect, out: &mut Vec<(usize, Rect)>) {
        match self {
            Node::Leaf(g) => out.push((*g, rect)),
            Node::Split { across, kids } => {
                let total: f32 = kids.iter().map(|k| k.1).sum::<f32>().max(1e-6);
                let len = if *across { rect.width() } else { rect.height() };
                let mut at = 0.0;
                for (k, share) in kids {
                    let size = len * share / total;
                    let r = if *across {
                        Rect::from_min_max(pos2((rect.left() + at).round(), rect.top()), pos2((rect.left() + at + size).round(), rect.bottom()))
                    } else {
                        Rect::from_min_max(pos2(rect.left(), (rect.top() + at).round()), pos2(rect.right(), (rect.top() + at + size).round()))
                    };
                    k.layout(r, out);
                    at += size;
                }
            }
        }
    }

    /// The borders between children: (path to the split, child index
    /// before the border, split direction, border position, split rect).
    pub fn borders(&self, rect: Rect, path: &mut Vec<usize>, out: &mut Vec<(Vec<usize>, usize, bool, f32, Rect)>) {
        let Node::Split { across, kids } = self else { return };
        let total: f32 = kids.iter().map(|k| k.1).sum::<f32>().max(1e-6);
        let len = if *across { rect.width() } else { rect.height() };
        let mut at = 0.0;
        for (i, (k, share)) in kids.iter().enumerate() {
            let size = len * share / total;
            let r = if *across {
                Rect::from_min_max(pos2(rect.left() + at, rect.top()), pos2(rect.left() + at + size, rect.bottom()))
            } else {
                Rect::from_min_max(pos2(rect.left(), rect.top() + at), pos2(rect.right(), rect.top() + at + size))
            };
            path.push(i);
            k.borders(r, path, out);
            path.pop();
            at += size;
            if i + 1 < kids.len() {
                let pos = if *across { rect.left() + at } else { rect.top() + at };
                out.push((path.clone(), i, *across, pos.round(), rect));
            }
        }
    }

    /// Move the border after child `i` of the split at `path` by `delta`
    /// points of a `len`-point split.
    pub fn drag(&mut self, path: &[usize], i: usize, delta: f32, len: f32) {
        let mut n = self;
        for &p in path {
            let Node::Split { kids, .. } = n else { return };
            n = &mut kids[p].0;
        }
        let Node::Split { kids, .. } = n else { return };
        let total: f32 = kids.iter().map(|k| k.1).sum();
        let d = delta / len.max(1.0) * total;
        let min = total * 0.1;
        let d = d.clamp(min - kids[i].1, kids[i + 1].1 - min);
        kids[i].1 += d;
        kids[i + 1].1 -= d;
    }
}

impl Groups {
    /// Is the main window split into several groups?
    pub fn is_split(&self) -> bool {
        matches!(self.root, Node::Split { .. })
    }

    pub fn in_window(&self, g: usize) -> bool {
        self.windows.contains(&g)
    }

    /// Can the focused group close (leaving others)?
    pub fn can_close_focused(&self) -> bool {
        self.is_split() || self.in_window(self.focused)
    }

    pub fn leaves(&self) -> Vec<usize> {
        let mut v = vec![];
        self.root.leaves(&mut v);
        v
    }
}

impl Workspace {
    /// Every tab of every group.
    pub fn all_tabs(&self) -> impl Iterator<Item = &Tab> {
        self.tabs.iter().chain(self.groups.parked.values().flat_map(|g| g.tabs.iter()))
    }

    /// Every open tab as (group, index, tab), most recently used first.
    pub fn tabs_by_recency(&self) -> Vec<(usize, usize, &Tab)> {
        let mut v: Vec<(usize, usize, &Tab)> = self.tabs.iter().enumerate().map(|(i, t)| (self.groups.focused, i, t)).collect();
        for (g, grp) in &self.groups.parked {
            v.extend(grp.tabs.iter().enumerate().map(|(i, t)| (*g, i, t)));
        }
        let rank = |uid: u64| self.tab_mru.iter().position(|u| *u == uid).unwrap_or(usize::MAX);
        v.sort_by_key(|(_, _, t)| rank(t.uid));
        v
    }

    /// Show tab `i` of group `g`.
    pub fn activate_tab(&mut self, g: usize, i: usize) {
        self.focus_group(g);
        if i < self.tabs.len() {
            self.active = i;
            self.editor.reset_for_new_view();
        }
    }

    /// Show the tab `uid`, in whichever group it is; false when it is gone.
    pub fn focus_tab(&mut self, uid: u64) -> bool {
        let Some((g, i)) = self.tabs_by_recency().into_iter().find(|(_, _, t)| t.uid == uid).map(|(g, i, _)| (g, i)) else { return false };
        self.activate_tab(g, i);
        true
    }

    pub fn each_tab_mut(&mut self, mut f: impl FnMut(&mut Tab)) {
        self.tabs.iter_mut().for_each(&mut f);
        for g in self.groups.parked.values_mut() {
            g.tabs.iter_mut().for_each(&mut f);
        }
    }

    /// Swap group `g`'s tabs and editor state with the workspace's.
    fn swap_group(&mut self, g: &mut Group) {
        std::mem::swap(&mut self.tabs, &mut g.tabs);
        std::mem::swap(&mut self.active, &mut g.active);
        std::mem::swap(&mut self.stacked, &mut g.stacked);
        std::mem::swap(&mut self.editor, &mut g.editor);
    }

    /// Make `g` the group commands and new tabs go to.
    pub fn focus_group(&mut self, g: usize) {
        if g == self.groups.focused {
            return;
        }
        let Some(mut next) = self.groups.parked.remove(&g) else { return };
        next.editor.folds = std::mem::take(&mut self.editor.folds);
        self.swap_group(&mut next);
        let old = std::mem::replace(&mut self.groups.focused, g);
        self.groups.parked.insert(old, next);
        self.editor.reset_for_new_view();
        set_pane(g);
    }

    /// Run `f` with group `g` swapped in as if it were focused, without
    /// touching the focused group's jumps or title focus.
    pub fn with_group<R>(&mut self, g: usize, f: impl FnOnce(&mut Self) -> R) -> R {
        if g == self.groups.focused {
            set_pane(g);
            return f(self);
        }
        let Some(mut grp) = self.groups.parked.remove(&g) else { return f(self) };
        grp.editor.folds = self.editor.folds.clone();
        self.swap_group(&mut grp);
        let jump = self.jump.take();
        let title = std::mem::take(&mut self.focus_title);
        set_pane(g);
        let r = f(self);
        set_pane(self.groups.focused);
        self.focus_title = title;
        self.jump = jump;
        self.swap_group(&mut grp);
        self.groups.parked.insert(g, grp);
        r
    }

    /// "Split right" (`across`) or "Split down": a new group beside the
    /// focused one, showing the same view.
    pub fn split(&mut self, across: bool) {
        // Windows hold one group; their splits open in the main window.
        if self.groups.in_window(self.groups.focused) {
            let main = self.groups.leaves()[0];
            self.focus_group(main);
        }
        let view = self.active_view().clone();
        let new = self.groups.next;
        self.groups.next += 1;
        let cur = self.groups.focused;
        self.groups.root.insert_beside(cur, new, across);
        self.groups.parked.insert(new, Group { tabs: vec![Tab::new(view)], ..Default::default() });
        self.focus_group(new);
    }

    /// Close the focused group (the last one stays).
    pub fn close_group(&mut self) {
        if self.groups.in_window(self.groups.focused) {
            self.close_window(self.groups.focused);
            return;
        }
        if !self.groups.is_split() {
            return;
        }
        self.save_all();
        let leaves = self.groups.leaves();
        let cur = self.groups.focused;
        let i = leaves.iter().position(|g| *g == cur).unwrap_or(0);
        let next = if i > 0 { leaves[i - 1] } else { leaves[1] };
        self.focus_group(next);
        self.groups.root.remove(cur);
        self.groups.parked.remove(&cur);
        self.gc_buffers();
    }

    /// Move tab `from` (group, index) to before index `to.1` of group `to.0`.
    pub fn move_tab(&mut self, from: (usize, usize), to: (usize, usize)) {
        let known = |ws: &Self, g: usize| g == ws.groups.focused || ws.groups.parked.contains_key(&g);
        if !known(self, from.0) || !known(self, to.0) {
            return;
        }
        let Some(tab) = self.with_group(from.0, |ws| {
            if from.1 >= ws.tabs.len() {
                return None;
            }
            let t = ws.tabs.remove(from.1);
            if ws.active > from.1 || ws.active >= ws.tabs.len() {
                ws.active = ws.active.saturating_sub(1);
            }
            Some(t)
        }) else {
            return;
        };
        let at = if from.0 == to.0 && to.1 > from.1 { to.1 - 1 } else { to.1 };
        // A group left without tabs closes.
        let emptied = self.with_group(from.0, |ws| ws.tabs.is_empty());
        if emptied && from.0 != to.0 {
            self.focus_group(from.0);
            self.close_group();
        }
        self.focus_group(to.0);
        let at = at.min(self.tabs.len());
        self.tabs.insert(at, tab);
        self.active = at;
        self.editor.reset_for_new_view();
    }

    /// A new window showing `tabs`, focused.
    pub fn open_window(&mut self, tabs: Vec<Tab>) {
        if tabs.is_empty() {
            return;
        }
        let g = self.groups.next;
        self.groups.next += 1;
        self.groups.parked.insert(g, Group { tabs, ..Default::default() });
        self.groups.windows.push(g);
        self.focus_group(g);
    }

    /// Close window group `g` and its tabs.
    pub fn close_window(&mut self, g: usize) {
        if !self.groups.in_window(g) {
            return;
        }
        self.save_all();
        if self.groups.focused == g {
            let main = self.groups.leaves()[0];
            self.focus_group(main);
        }
        self.groups.windows.retain(|w| *w != g);
        self.groups.parked.remove(&g);
        self.gc_buffers();
    }

    /// "Move to new window": the active tab leaves its group for a window.
    pub fn move_to_window(&mut self) {
        if self.tabs.len() == 1 && !self.groups.can_close_focused() {
            // The main window keeps a tab: the window gets a copy.
            let t = Tab::new(self.active_view().clone());
            self.tabs[self.active] = Tab::new(super::View::Empty);
            self.open_window(vec![t]);
            return;
        }
        let t = self.tabs.remove(self.active);
        self.active = self.active.min(self.tabs.len().saturating_sub(1));
        if self.tabs.is_empty() {
            self.close_group();
        }
        self.open_window(vec![t]);
    }

    /// Drop every group but one of the main window's, and every window.
    pub fn merge_groups(&mut self) {
        if self.groups.in_window(self.groups.focused) {
            let main = self.groups.leaves()[0];
            self.focus_group(main);
        }
        let cur = self.groups.focused;
        self.groups.parked.clear();
        self.groups.windows.clear();
        self.groups.root = Node::Leaf(cur);
    }

    /// "Focus on tab group to the left" and friends: the nearest group in
    /// direction (`dx`, `dy`).
    pub fn focus_toward(&mut self, dx: f32, dy: f32) {
        let mut rects = vec![];
        self.groups.root.layout(Rect::from_min_max(pos2(0.0, 0.0), pos2(1000.0, 1000.0)), &mut rects);
        let Some(&(_, cur)) = rects.iter().find(|(g, _)| *g == self.groups.focused) else { return };
        let best = rects
            .iter()
            .filter(|(g, r)| {
                *g != self.groups.focused
                    && if dx < 0.0 {
                        r.right() <= cur.left() + 0.5 && r.bottom() > cur.top() && r.top() < cur.bottom()
                    } else if dx > 0.0 {
                        r.left() >= cur.right() - 0.5 && r.bottom() > cur.top() && r.top() < cur.bottom()
                    } else if dy < 0.0 {
                        r.bottom() <= cur.top() + 0.5 && r.right() > cur.left() && r.left() < cur.right()
                    } else {
                        r.top() >= cur.bottom() - 0.5 && r.right() > cur.left() && r.left() < cur.right()
                    }
            })
            .min_by(|a, b| a.1.center().distance(cur.center()).total_cmp(&b.1.center().distance(cur.center())))
            .map(|(g, _)| *g);
        if let Some(g) = best {
            self.focus_group(g);
        }
    }

    /// The layout of every group, for the session file.
    pub fn groups_json(&self) -> Option<serde_json::Value> {
        if !self.groups.is_split() {
            return None;
        }
        fn node(ws: &Workspace, n: &Node) -> serde_json::Value {
            match n {
                Node::Leaf(g) => {
                    let (tabs, active, stacked) = match ws.groups.parked.get(g) {
                        Some(gr) => (&gr.tabs, gr.active, gr.stacked),
                        None => (&ws.tabs, ws.active, ws.stacked),
                    };
                    serde_json::json!({
                        "tabs": tabs.iter().map(|t| ws.tab_json(t)).collect::<Vec<_>>(),
                        "active": active,
                        "stacked": stacked,
                        "focused": *g == ws.groups.focused,
                    })
                }
                Node::Split { across, kids } => serde_json::json!({
                    "direction": if *across { "vertical" } else { "horizontal" },
                    "children": kids.iter().map(|(k, _)| node(ws, k)).collect::<Vec<_>>(),
                    "sizes": kids.iter().map(|(_, s)| *s).collect::<Vec<_>>(),
                }),
            }
        }
        Some(node(self, &self.groups.root))
    }

    /// The windows' groups, for the session file.
    pub fn windows_json(&self) -> serde_json::Value {
        let w: Vec<serde_json::Value> = self
            .groups
            .windows
            .iter()
            .map(|g| {
                let (tabs, active) = match self.groups.parked.get(g) {
                    Some(gr) => (&gr.tabs, gr.active),
                    None => (&self.tabs, self.active),
                };
                serde_json::json!({"tabs": tabs.iter().map(|t| self.tab_json(t)).collect::<Vec<_>>(), "active": active})
            })
            .collect();
        serde_json::Value::Array(w)
    }

    /// Reopen the windows saved by `windows_json`.
    pub fn apply_windows(&mut self, v: &serde_json::Value) {
        let main = self.groups.focused;
        for w in v.as_array().into_iter().flatten() {
            let tabs: Vec<Tab> = w["tabs"].as_array().into_iter().flatten().filter_map(|t| self.tab_from_json(t)).collect();
            if tabs.is_empty() {
                continue;
            }
            let active = (w["active"].as_u64().unwrap_or(0) as usize).min(tabs.len() - 1);
            self.open_window(tabs);
            self.active = active;
        }
        self.focus_group(main);
    }

    /// Restore the groups saved by `groups_json`.
    pub fn apply_groups(&mut self, v: &serde_json::Value) {
        let mut groups: Vec<(Group, bool)> = vec![];
        fn node(ws: &Workspace, v: &serde_json::Value, groups: &mut Vec<(Group, bool)>) -> Option<Node> {
            if let Some(kids) = v["children"].as_array() {
                let sizes = v["sizes"].as_array();
                let kids: Vec<(Node, f32)> = kids
                    .iter()
                    .enumerate()
                    .filter_map(|(i, k)| Some((node(ws, k, groups)?, sizes.and_then(|s| s.get(i)).and_then(|x| x.as_f64()).unwrap_or(1.0) as f32)))
                    .collect();
                return match kids.len() {
                    0 => None,
                    1 => kids.into_iter().next().map(|k| k.0),
                    _ => Some(Node::Split { across: v["direction"] != "horizontal", kids }),
                };
            }
            let tabs: Vec<Tab> = v["tabs"].as_array()?.iter().filter_map(|t| ws.tab_from_json(t)).collect();
            if tabs.is_empty() {
                return None;
            }
            let active = (v["active"].as_u64().unwrap_or(0) as usize).min(tabs.len() - 1);
            groups.push((Group { tabs, active, stacked: v["stacked"].as_bool().unwrap_or(false), ..Default::default() }, v["focused"].as_bool().unwrap_or(false)));
            Some(Node::Leaf(groups.len() - 1))
        }
        let Some(root) = node(self, v, &mut groups) else { return };
        if groups.len() < 2 {
            return;
        }
        let focused = groups.iter().position(|g| g.1).unwrap_or(0);
        self.groups = Groups { root, parked: BTreeMap::new(), focused, windows: vec![], next: groups.len() };
        for (i, (mut g, _)) in groups.into_iter().enumerate() {
            if i == focused {
                self.swap_group(&mut g);
            } else {
                self.groups.parked.insert(i, g);
            }
        }
        set_pane(focused);
        self.gc_buffers();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_tree_inserts_and_removes() {
        let mut n = Node::Leaf(0);
        assert!(n.insert_beside(0, 1, true));
        assert!(n.insert_beside(1, 2, true));
        assert!(n.insert_beside(2, 3, false));
        let mut l = vec![];
        n.leaves(&mut l);
        assert_eq!(l, vec![0, 1, 2, 3]);
        let mut r = vec![];
        n.layout(Rect::from_min_max(pos2(0.0, 0.0), pos2(400.0, 100.0)), &mut r);
        assert_eq!(r[0].1, Rect::from_min_max(pos2(0.0, 0.0), pos2(200.0, 100.0)));
        assert_eq!(r[3].1, Rect::from_min_max(pos2(300.0, 50.0), pos2(400.0, 100.0)));
        assert!(n.remove(3));
        assert!(n.remove(1));
        assert_eq!(n, Node::Split { across: true, kids: vec![(Node::Leaf(0), 0.75), (Node::Leaf(2), 0.25)] });
        assert!(n.remove(2));
        assert_eq!(n, Node::Leaf(0));
    }

    #[test]
    fn borders_drag_within_limits() {
        let mut n = Node::Leaf(0);
        n.insert_beside(0, 1, true);
        let mut b = vec![];
        n.borders(Rect::from_min_max(pos2(0.0, 0.0), pos2(400.0, 100.0)), &mut vec![], &mut b);
        assert_eq!(b.len(), 1);
        assert_eq!(b[0].3, 200.0);
        n.drag(&[], 0, 100.0, 400.0);
        n.drag(&[], 0, 1000.0, 400.0);
        let Node::Split { kids, .. } = &n else { panic!() };
        assert!((kids[0].1 - 0.9).abs() < 1e-4 && (kids[1].1 - 0.1).abs() < 1e-4);
    }
}
