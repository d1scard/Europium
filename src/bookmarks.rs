//! Bookmarks, stored in `.obsidian/bookmarks.json` as a tree of items:
//! `file` (with an optional `#heading` or `#^block` subpath), `folder`,
//! `search`, `url`, `graph` and `group` (which holds `items`). Items are kept
//! as raw JSON so fields this app does not know about survive a round trip.

use serde_json::{Map, Value, json};
use std::collections::HashMap;

/// Index path from the root to an item: `[2, 0]` is the first child of the
/// third top-level item.
pub type Loc = Vec<usize>;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Bookmarks {
    pub items: Vec<Value>,
    /// Other top-level keys of the file, written back unchanged.
    rest: Map<String, Value>,
}

pub fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

pub fn file_item(path: &str, subpath: Option<&str>) -> Value {
    let mut v = json!({"type": "file", "ctime": now_ms(), "path": path});
    if let Some(s) = subpath.filter(|s| !s.is_empty()) {
        v["subpath"] = Value::String(s.to_string());
    }
    v
}

pub fn folder_item(path: &str) -> Value {
    json!({"type": "folder", "ctime": now_ms(), "path": path})
}

pub fn search_item(query: &str) -> Value {
    json!({"type": "search", "ctime": now_ms(), "query": query})
}

pub fn group_item(title: &str) -> Value {
    json!({"type": "group", "ctime": now_ms(), "items": [], "title": title})
}

pub fn kind(v: &Value) -> &str {
    v["type"].as_str().unwrap_or("")
}

/// The name shown for an item: its title, else derived from the target the
/// way the original does (`Note#Heading`, folder name, search query).
pub fn title(v: &Value) -> String {
    if let Some(t) = v["title"].as_str().filter(|t| !t.is_empty()) {
        return t.to_string();
    }
    let path = v["path"].as_str().unwrap_or("");
    match kind(v) {
        "file" => {
            let base = crate::paths::basename(path);
            let short = if crate::paths::is_markdown(path) { crate::paths::stem(path) } else { base };
            match v["subpath"].as_str() {
                Some(s) if !s.is_empty() => format!("{}{s}", crate::paths::stem(path)),
                _ => short.to_string(),
            }
        }
        "folder" => crate::paths::basename(path).to_string(),
        "search" => v["query"].as_str().unwrap_or("").to_string(),
        "url" => v["url"].as_str().unwrap_or("").to_string(),
        _ => String::new(),
    }
}

impl Bookmarks {
    pub fn parse(s: &str) -> Self {
        let mut rest = serde_json::from_str::<Value>(s).ok().and_then(|v| v.as_object().cloned()).unwrap_or_default();
        let items = rest.shift_remove("items").and_then(|v| v.as_array().cloned()).unwrap_or_default();
        Bookmarks { items, rest }
    }

    pub fn to_json(&self) -> String {
        let mut m = self.rest.clone();
        m.insert("items".into(), Value::Array(self.items.clone()));
        serde_json::to_string_pretty(&Value::Object(m)).unwrap_or_default()
    }

    pub fn get(&self, loc: &[usize]) -> Option<&Value> {
        let (first, rest) = loc.split_first()?;
        let mut v = self.items.get(*first)?;
        for i in rest {
            v = v["items"].as_array()?.get(*i)?;
        }
        Some(v)
    }

    pub fn get_mut(&mut self, loc: &[usize]) -> Option<&mut Value> {
        let (first, rest) = loc.split_first()?;
        let mut v = self.items.get_mut(*first)?;
        for i in rest {
            v = v.get_mut("items")?.as_array_mut()?.get_mut(*i)?;
        }
        Some(v)
    }

    /// The child list of a group, or the top level for `None`.
    fn list_mut(&mut self, group: Option<&[usize]>) -> Option<&mut Vec<Value>> {
        match group {
            None => Some(&mut self.items),
            Some(g) => {
                let v = self.get_mut(g)?;
                if kind(v) != "group" {
                    return None;
                }
                if !v["items"].is_array() {
                    v["items"] = Value::Array(vec![]);
                }
                v.get_mut("items")?.as_array_mut()
            }
        }
    }

    /// Every item, depth first, with its location and depth.
    pub fn walk(&self) -> Vec<(Loc, &Value)> {
        fn go<'a>(items: &'a [Value], prefix: &mut Loc, out: &mut Vec<(Loc, &'a Value)>) {
            for (i, v) in items.iter().enumerate() {
                prefix.push(i);
                out.push((prefix.clone(), v));
                if let Some(kids) = v["items"].as_array() {
                    go(kids, prefix, out);
                }
                prefix.pop();
            }
        }
        let mut out = vec![];
        go(&self.items, &mut vec![], &mut out);
        out
    }

    /// Paths of whole-file bookmarks (no subpath), anywhere in the tree.
    pub fn file_paths(&self) -> Vec<String> {
        self.walk().into_iter().filter(|(_, v)| kind(v) == "file" && v["subpath"].as_str().is_none_or(str::is_empty)).filter_map(|(_, v)| v["path"].as_str().map(str::to_string)).collect()
    }

    pub fn find(&self, pred: impl Fn(&Value) -> bool) -> Option<Loc> {
        self.walk().into_iter().find(|(_, v)| pred(v)).map(|(l, _)| l)
    }

    pub fn find_file(&self, path: &str) -> Option<Loc> {
        self.find(|v| kind(v) == "file" && v["path"] == path && v["subpath"].as_str().is_none_or(str::is_empty))
    }

    /// Groups as (location, title), depth first, for a group picker.
    pub fn groups(&self) -> Vec<(Loc, String)> {
        self.walk().into_iter().filter(|(_, v)| kind(v) == "group").map(|(l, v)| (l, title(v))).collect()
    }

    pub fn add(&mut self, item: Value, group: Option<&[usize]>) -> bool {
        match self.list_mut(group) {
            Some(l) => {
                l.push(item);
                true
            }
            None => false,
        }
    }

    pub fn remove(&mut self, loc: &[usize]) -> Option<Value> {
        let (last, parent) = loc.split_last()?;
        let list = if parent.is_empty() { Some(&mut self.items) } else { self.list_mut(Some(parent)) }?;
        (*last < list.len()).then(|| list.remove(*last))
    }

    /// Bookmark a whole file, or remove every whole-file bookmark of it.
    /// Returns whether the file is bookmarked afterwards.
    pub fn toggle_file(&mut self, path: &str) -> bool {
        if self.find_file(path).is_some() {
            while let Some(l) = self.find_file(path) {
                self.remove(&l);
            }
            false
        } else {
            self.items.push(file_item(path, None));
            true
        }
    }

    /// Move an item to the end of `group` (or the top level). A group cannot
    /// move into itself or its descendants.
    pub fn move_to(&mut self, loc: &[usize], group: Option<&[usize]>) -> bool {
        if let Some(g) = group
            && g.starts_with(loc)
        {
            return false;
        }
        if self.get(loc).is_none() || group.is_some_and(|g| self.get(g).is_none_or(|v| kind(v) != "group")) {
            return false;
        }
        // Removing the item shifts later siblings; fix up the target path.
        let mut target: Option<Loc> = group.map(<[usize]>::to_vec);
        if let Some(t) = &mut target {
            let depth = loc.len() - 1;
            if t.len() > depth && t[..depth] == loc[..depth] && t[depth] > loc[depth] {
                t[depth] -= 1;
            }
        }
        let Some(item) = self.remove(loc) else { return false };
        self.add(item, target.as_deref())
    }

    /// Move an item so it lands at `dest` (a location in the tree as it is
    /// before the move: its parent group and the index to insert at).
    pub fn move_item(&mut self, loc: &[usize], dest: &[usize]) -> bool {
        let Some((&idx, parent)) = dest.split_last() else { return false };
        if dest.starts_with(loc) || self.get(loc).is_none() {
            return false;
        }
        if !parent.is_empty() && self.get(parent).is_none_or(|v| kind(v) != "group") {
            return false;
        }
        let mut parent = parent.to_vec();
        let mut idx = idx;
        let depth = loc.len() - 1;
        if parent.len() > depth && parent[..depth] == loc[..depth] && parent[depth] > loc[depth] {
            parent[depth] -= 1;
        } else if parent.len() == depth && parent[..] == loc[..depth] && idx > loc[depth] {
            idx -= 1;
        }
        let Some(item) = self.remove(loc) else { return false };
        let list = if parent.is_empty() { Some(&mut self.items) } else { self.list_mut(Some(&parent)) };
        match list {
            Some(l) => {
                l.insert(idx.min(l.len()), item);
                true
            }
            None => false,
        }
    }

    /// Follow renames: `files` maps old to new file paths; `folder` is an
    /// old/new folder prefix pair. Returns whether anything changed.
    pub fn rename(&mut self, files: &HashMap<String, String>, folder: Option<(&str, &str)>) -> bool {
        fn go(items: &mut [Value], files: &HashMap<String, String>, folder: Option<(&str, &str)>) -> bool {
            let mut changed = false;
            for v in items.iter_mut() {
                if matches!(kind(v), "file" | "folder")
                    && let Some(p) = v["path"].as_str()
                {
                    let new = files.get(p).cloned().or_else(|| {
                        let (from, to) = folder?;
                        if p == from {
                            Some(to.to_string())
                        } else {
                            p.strip_prefix(from).and_then(|r| r.strip_prefix('/')).map(|r| format!("{to}/{r}"))
                        }
                    });
                    if let Some(n) = new {
                        v["path"] = Value::String(n);
                        changed = true;
                    }
                }
                if let Some(kids) = v.get_mut("items").and_then(Value::as_array_mut) {
                    changed |= go(kids, files, folder);
                }
            }
            changed
        }
        go(&mut self.items, files, folder)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r##"{"items":[
        {"type":"file","path":"Ideas.md"},
        {"type":"file","path":"Ideas.md","subpath":"#Later"},
        {"type":"search","query":"plan"},
        {"type":"folder","path":"Projects/Alpha"},
        {"type":"group","title":"Reading","items":[{"type":"file","path":"Projects/Alpha/Plan.md","extra":1}]},
        {"type":"url","url":"https://example.com","title":"Example"},
        {"type":"graph","title":"Graph"}
    ],"other":true}"##;

    #[test]
    fn titles_follow_the_original() {
        let b = Bookmarks::parse(SAMPLE);
        let t: Vec<String> = b.walk().iter().map(|(_, v)| title(v)).collect();
        assert_eq!(t, ["Ideas", "Ideas#Later", "plan", "Alpha", "Reading", "Plan", "Example", "Graph"]);
    }

    #[test]
    fn round_trip_keeps_unknown_fields() {
        let b = Bookmarks::parse(SAMPLE);
        let again = Bookmarks::parse(&b.to_json());
        assert_eq!(b, again);
        assert!(b.to_json().contains("\"extra\": 1"));
        assert!(b.to_json().contains("\"other\": true"));
    }

    #[test]
    fn file_paths_and_toggle() {
        let mut b = Bookmarks::parse(SAMPLE);
        assert_eq!(b.file_paths(), ["Ideas.md", "Projects/Alpha/Plan.md"]);
        assert!(!b.toggle_file("Projects/Alpha/Plan.md"));
        assert_eq!(b.get(&[4]).unwrap()["items"].as_array().unwrap().len(), 0);
        // The heading bookmark of Ideas stays when the file one is removed.
        assert!(!b.toggle_file("Ideas.md"));
        assert_eq!(title(&b.items[0]), "Ideas#Later");
        assert!(b.toggle_file("New.md"));
        assert_eq!(b.file_paths(), ["New.md"]);
    }

    #[test]
    fn move_between_groups() {
        let mut b = Bookmarks::parse(SAMPLE);
        // Top-level file into the group that sits after it.
        assert!(b.move_to(&[0], Some(&[4])));
        assert_eq!(kind(&b.items[3]), "group");
        assert_eq!(b.get(&[3, 1]).unwrap()["path"], "Ideas.md");
        // A group cannot move into itself.
        assert!(!b.move_to(&[3], Some(&[3])));
        // Back out to the top level.
        assert!(b.move_to(&[3, 0], None));
        assert_eq!(title(b.items.last().unwrap()), "Plan");
        assert_eq!(b.groups(), vec![(vec![3], "Reading".to_string())]);
    }

    #[test]
    fn move_item_to_position() {
        let mut b = Bookmarks::parse(SAMPLE);
        // "plan" (index 2) before "Ideas" (index 0).
        assert!(b.move_item(&[2], &[0]));
        assert_eq!(title(&b.items[0]), "plan");
        // "plan" after "Alpha": dest index 4 in the old tree.
        assert!(b.move_item(&[0], &[4]));
        let t: Vec<String> = b.items.iter().map(title).collect();
        assert_eq!(t[..4], ["Ideas", "Ideas#Later", "Alpha", "plan"]);
        // Into the group, before its only child.
        assert!(b.move_item(&[0], &[4, 0]));
        assert_eq!(title(b.get(&[3, 0]).unwrap()), "Ideas");
        assert_eq!(title(b.get(&[3, 1]).unwrap()), "Plan");
        // Not into itself.
        assert!(!b.move_item(&[3], &[3, 0]));
    }

    #[test]
    fn renames_files_and_folders() {
        let mut b = Bookmarks::parse(SAMPLE);
        let files = HashMap::from([("Ideas.md".to_string(), "Thoughts.md".to_string())]);
        assert!(b.rename(&files, None));
        assert_eq!(b.items[0]["path"], "Thoughts.md");
        assert_eq!(b.items[1]["path"], "Thoughts.md");
        assert!(b.rename(&HashMap::new(), Some(("Projects", "Work"))));
        assert_eq!(b.items[3]["path"], "Work/Alpha");
        assert_eq!(b.get(&[4, 0]).unwrap()["path"], "Work/Alpha/Plan.md");
        assert!(!b.rename(&HashMap::new(), Some(("Proj", "X"))));
    }
}
