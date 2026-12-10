//! Link maintenance when files are renamed or moved.

use crate::canvas::{Canvas, Kind};
use crate::index::{self, Index, LinkFormat};
use crate::links::{self, LinkKind};
use crate::paths;
use crate::vault::Vault;
use std::collections::HashMap;
use std::io;

/// Map every file path affected by renaming `from` to `to` (works for files
/// and folders).
pub fn rename_map(vault: &Vault, from: &str, to: &str) -> HashMap<String, String> {
    let mut m = HashMap::new();
    if vault.is_file(from) {
        m.insert(from.to_string(), to.to_string());
    } else {
        let prefix = format!("{from}/");
        for e in vault.files() {
            if let Some(rest) = e.path.strip_prefix(&prefix) {
                m.insert(e.path.clone(), format!("{to}/{rest}"));
            }
        }
    }
    m
}

/// Where the links of each note (and canvas) lead, taken *before* a rename.
pub struct LinkSnapshot {
    /// source -> (link path as written, the file it leads to)
    entries: Vec<(String, HashMap<String, String>)>,
}

pub fn snapshot(vault: &Vault, index: &Index) -> LinkSnapshot {
    let mut entries = Vec::new();
    for (src, meta) in index.notes() {
        // Same-file subpath links (`[[#Heading]]`) never need rewriting.
        let links: HashMap<String, String> =
            meta.parsed.links.iter().zip(&meta.resolved).filter(|(l, _)| !l.path.is_empty()).filter_map(|(l, r)| Some((l.path.clone(), r.clone()?))).collect();
        if !links.is_empty() {
            entries.push((src.clone(), links));
        }
    }
    // The text cards of canvases.
    for e in vault.files().filter(|e| e.extension().eq_ignore_ascii_case("canvas")) {
        let Ok(text) = vault.read(&e.path) else { continue };
        if !text.contains("[[") && !text.contains("](") {
            continue;
        }
        let mut links = HashMap::new();
        for n in &Canvas::parse(&text).nodes {
            let Kind::Text(t) = &n.kind else { continue };
            for l in links::parse(t).links.into_iter().filter(|l| !l.path.is_empty()) {
                if let Some(to) = index::first_linkpath_dest(vault, &l.path, &e.path) {
                    links.insert(l.path, to);
                }
            }
        }
        if !links.is_empty() {
            entries.push((e.path.clone(), links));
        }
    }
    LinkSnapshot { entries }
}

/// Which notes a rename changed, and which it could not.
#[derive(Debug, Default, PartialEq)]
pub struct Updated {
    pub changed: Vec<String>,
    pub failed: Vec<String>,
}

/// `text` (now at `src`) with its links leading where they did before: to
/// the new place of a file that moved, and not to another file that has
/// taken its name. `None` when nothing needs to change.
fn updated_text(vault: &Vault, text: &str, src: &str, leads: &HashMap<String, String>, map: &HashMap<String, String>, format: LinkFormat) -> Option<String> {
    let mut edits: Vec<(std::ops::Range<usize>, String)> = Vec::new();
    for l in links::parse(text).links {
        let Some(target) = leads.get(&l.path) else { continue };
        let new_target = map.get(target).unwrap_or(target);
        if new_target == target && index::first_linkpath_dest(vault, &l.path, src).as_ref() == Some(target) {
            continue;
        }
        let md = l.path.to_lowercase().ends_with(".md");
        let new = index::file_to_linktext(vault, new_target, src, format, l.kind == LinkKind::Wiki && !md);
        let new = if l.kind == LinkKind::Wiki { new } else { links::percent_encode_path(&new) };
        if text.get(l.path_range.clone()).is_some_and(|old| old != new) {
            edits.push((l.path_range, new));
        }
    }
    if edits.is_empty() {
        return None;
    }
    edits.sort_by_key(|(r, _)| std::cmp::Reverse(r.start));
    let mut out = text.to_string();
    for (r, t) in edits {
        out.replace_range(r, &t);
    }
    Some(out)
}

/// After the vault has been renamed on disk, rewrite every link that no
/// longer leads to its file. Only the link path is replaced; subpaths,
/// aliases and link style are kept. A note that can't be changed does not
/// keep the others from it.
pub fn update_links_after_rename(vault: &mut Vault, snap: &LinkSnapshot, map: &HashMap<String, String>, format: LinkFormat) -> Updated {
    let mut out = Updated::default();
    for (src, leads) in &snap.entries {
        let src = map.get(src).unwrap_or(src);
        let done = vault.read(src).and_then(|text| {
            let new = if paths::is_markdown(src) {
                updated_text(vault, &text, src, leads, map, format)
            } else {
                let mut c = Canvas::parse(&text);
                let mut any = false;
                for n in &mut c.nodes {
                    if let Kind::Text(t) = &mut n.kind
                        && let Some(new) = updated_text(vault, t, src, leads, map, format)
                    {
                        *t = new;
                        any = true;
                    }
                }
                any.then(|| c.to_text())
            };
            match new {
                Some(t) => vault.write(src, &t).map(|_| true),
                None => Ok(false),
            }
        });
        match done {
            Ok(true) => out.changed.push(src.clone()),
            Ok(false) => {}
            Err(_) => out.failed.push(src.clone()),
        }
    }
    out
}

/// Number of links in other files pointing at `path` (or into a folder),
/// shown in the "update links?" prompt.
pub fn incoming_link_count(index: &Index, map: &HashMap<String, String>) -> usize {
    index.notes().map(|(_, m)| m.resolved.iter().flatten().filter(|t| map.contains_key(*t)).count()).sum()
}

/// Rename helper used by the UI: performs the rename and, when requested,
/// the link updates. The index must reflect the vault before the call.
pub fn rename_with_links(vault: &mut Vault, index: &Index, from: &str, to: &str, update_links: bool, format: LinkFormat) -> io::Result<Updated> {
    let map = rename_map(vault, from, to);
    let snap = snapshot(vault, index);
    vault.rename(from, to)?;
    Ok(if update_links { update_links_after_rename(vault, &snap, &map, format) } else { Updated::default() })
}

/// New path for renaming `path` to `new_name` (name without extension for
/// files; the extension is preserved).
pub fn renamed_path(path: &str, new_name: &str, is_folder: bool) -> String {
    let ext = paths::extension(path);
    let name = if is_folder || ext.is_empty() { new_name.to_string() } else { format!("{new_name}.{ext}") };
    paths::join(paths::dirname(path), &name)
}

/// Links to heading `old` of `target` rewritten to heading `new`: for each
/// note that changes, its new text. Matches the last heading of a subpath,
/// ignoring case, as following a link does.
pub fn heading_link_edits(index: &Index, target: &str, old: &str, new: &str) -> Vec<(String, String)> {
    let mut out = vec![];
    for (src, meta) in index.notes() {
        let Some(text) = index.content(src) else { continue };
        let mut edits: Vec<(std::ops::Range<usize>, String)> = vec![];
        for (l, res) in meta.parsed.links.iter().zip(&meta.resolved) {
            let to_target = res.as_deref() == Some(target) || l.path.is_empty() && src == target;
            if !to_target || l.subpath.is_empty() {
                continue;
            }
            let last = l.subpath.rsplit('#').next().unwrap_or("");
            if links::heading_key(last) != links::heading_key(old) {
                continue;
            }
            // The subpath's text sits right after the path, up to the alias,
            // the closing brackets or the closing parenthesis.
            let start = l.path_range.end;
            if !text[start..].starts_with('#') {
                continue;
            }
            let rest = &text[start..l.range.end];
            let stop = match l.kind {
                LinkKind::Wiki => rest.find(['|', ']']).unwrap_or(rest.len()),
                LinkKind::Markdown => rest.find([')', ' ']).unwrap_or(rest.len()),
            };
            let raw = &rest[..stop];
            let cut = raw.rfind('#').unwrap_or(0);
            let replacement = match l.kind {
                LinkKind::Wiki => links::heading_linktext(new),
                LinkKind::Markdown => links::heading_linktext(new).replace('%', "%25").replace(' ', "%20"),
            };
            edits.push((start + cut + 1..start + stop, replacement));
        }
        if edits.is_empty() {
            continue;
        }
        let mut t = text.to_string();
        edits.sort_by_key(|e| std::cmp::Reverse(e.0.start));
        for (r, rep) in edits {
            t.replace_range(r, &rep);
        }
        out.push((src.clone(), t));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn heading_rename_updates_links() {
        let d = tempfile::tempdir().unwrap();
        let w = |p: &str, c: &str| fs::write(d.path().join(p), c).unwrap();
        w("Old.md", "# Plan A\nsee [[#plan a]] and [[#Other]]");
        w("a.md", "x [[Old#Plan A|alias]] y [[Old#Top#Plan A]] [m](Old.md#Plan%20A) [[Old]] [[Other#Plan A]]");
        w("Other.md", "# Plan A");
        let v = Vault::open(d.path()).unwrap();
        let idx = Index::build(&v);
        let mut edits = heading_link_edits(&idx, "Old.md", "Plan A", "Plan B");
        edits.sort();
        assert_eq!(edits.len(), 2);
        assert_eq!(edits[0].1, "# Plan A\nsee [[#Plan B]] and [[#Other]]");
        assert_eq!(edits[1].1, "x [[Old#Plan B|alias]] y [[Old#Top#Plan B]] [m](Old.md#Plan%20B) [[Old]] [[Other#Plan A]]");
    }

    #[test]
    fn rename_updates_links() {
        let d = tempfile::tempdir().unwrap();
        let w = |p: &str, c: &str| {
            let p = d.path().join(p);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, c).unwrap();
        };
        w("Old.md", "self [[#H]]");
        w("a.md", "x [[Old]] y [[Old#H|alias]] ![[Old]] [m](Old.md#H) [[Other]]");
        w("Other.md", "");
        w("F/inner.md", "[[../Old]] and [[Old]]");
        let mut v = Vault::open(d.path()).unwrap();
        let idx = Index::build(&v);
        let to = renamed_path("Old.md", "New Name", false);
        assert_eq!(to, "New Name.md");
        let changed = rename_with_links(&mut v, &idx, "Old.md", &to, true, LinkFormat::Shortest).unwrap().changed;
        assert_eq!(changed.len(), 2);
        assert_eq!(v.read("a.md").unwrap(), "x [[New Name]] y [[New Name#H|alias]] ![[New Name]] [m](New%20Name.md#H) [[Other]]");
        assert_eq!(v.read("F/inner.md").unwrap(), "[[New Name]] and [[New Name]]");
        assert_eq!(v.read("New Name.md").unwrap(), "self [[#H]]");
    }

    #[test]
    fn folder_move_updates_relative_and_ambiguous_links() {
        let d = tempfile::tempdir().unwrap();
        let w = |p: &str, c: &str| {
            let p = d.path().join(p);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, c).unwrap();
        };
        w("Dir/Note.md", "[[Sib]]");
        w("Dir/Sib.md", "");
        w("Note.md", "");
        w("x.md", "[[Dir/Note]] [[Note]]");
        let mut v = Vault::open(d.path()).unwrap();
        let idx = Index::build(&v);
        let changed = rename_with_links(&mut v, &idx, "Dir", "Moved", true, LinkFormat::Shortest).unwrap().changed;
        assert_eq!(changed, vec!["x.md".to_string()]);
        assert_eq!(v.read("x.md").unwrap(), "[[Moved/Note]] [[Note]]");
        assert_eq!(v.read("Moved/Note.md").unwrap(), "[[Sib]]");
    }

    #[test]
    fn links_keep_leading_to_their_file() {
        let d = tempfile::tempdir().unwrap();
        let w = |p: &str, c: &[u8]| {
            let p = d.path().join(p);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, c).unwrap();
        };
        w("A/Note.md", b"[up](../x.md)");
        w("x.md", b"[[Note]] [[A/Note|n]]");
        w("bad.md", b"caf\xe9 [[A/Note]]");
        w("z.md", b"[[A/Note]]");
        w("b.canvas", br##"{"nodes":[{"id":"1","type":"text","text":"see [[A/Note#H]]","x":0,"y":0,"width":1,"height":1}],"edges":[]}"##);
        w("Other.md", b"");
        let mut v = Vault::open(d.path()).unwrap();
        // Another file takes the name: the link still means the first.
        let idx = Index::build(&v);
        rename_with_links(&mut v, &idx, "Other.md", "Note.md", true, LinkFormat::Shortest).unwrap();
        assert_eq!(v.read("x.md").unwrap(), "[[A/Note]] [[A/Note|n]]");
        // A folder whose new name ends like the old; a note that can't be
        // rewritten does not stop the rest.
        let idx = Index::build(&v);
        let u = rename_with_links(&mut v, &idx, "A", "In/BA", true, LinkFormat::Shortest).unwrap();
        assert_eq!(u.failed, vec!["bad.md".to_string()]);
        assert_eq!(v.read("x.md").unwrap(), "[[In/BA/Note]] [[In/BA/Note|n]]");
        assert_eq!(v.read("z.md").unwrap(), "[[In/BA/Note]]");
        assert_eq!(v.read("In/BA/Note.md").unwrap(), "[up](x.md)");
        assert!(v.read("b.canvas").unwrap().contains("see [[In/BA/Note#H]]"));
    }

    #[test]
    fn counts_incoming() {
        let d = tempfile::tempdir().unwrap();
        fs::write(d.path().join("t.md"), "").unwrap();
        fs::write(d.path().join("a.md"), "[[t]] [[t]]").unwrap();
        let v = Vault::open(d.path()).unwrap();
        let idx = Index::build(&v);
        assert_eq!(incoming_link_count(&idx, &rename_map(&v, "t.md", "u.md")), 2);
    }
}
