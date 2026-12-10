//! Metadata cache: parsed notes, link resolution and backlinks.

use crate::links::{self, LinkRef, ParsedNote};
use crate::paths::{self, basename, dirname};
use crate::vault::Vault;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::time::SystemTime;
use unicode_normalization::UnicodeNormalization;

/// Port of `getLinkpathDest(linkpath, sourcePath)`. Returns candidates in
/// priority order; the first is the link target.
pub fn linkpath_dest(vault: &Vault, linkpath: &str, source: &str) -> Vec<String> {
    let linkpath: String = linkpath.nfc().collect();
    if linkpath.is_empty() {
        return if vault.is_file(source) { vec![source.to_string()] } else { vec![] };
    }
    let mut r = linkpath.to_lowercase();
    let mut n = basename(&r).to_string();
    let mut a: &[String] = &[];
    if n.contains('.') {
        a = vault.lookup_name(&n);
    }
    if a.is_empty() {
        r = format!("{linkpath}.md").to_lowercase();
        n = basename(&r).to_string();
        a = vault.lookup_name(&n);
    }
    if a.is_empty() {
        return vec![];
    }
    if n == r && a.len() == 1 {
        return a.to_vec();
    }
    let mut s = dirname(source).to_lowercase();
    if r.starts_with("./") || r.starts_with("../") {
        if r.starts_with("./../") {
            r = r[2..].to_string();
        }
        if let Some(rest) = r.strip_prefix("./") {
            r = if s.is_empty() { rest.to_string() } else { format!("{s}/{rest}") };
        } else {
            while let Some(rest) = r.strip_prefix("../") {
                r = rest.to_string();
                s = dirname(&s).to_string();
            }
            if !s.is_empty() {
                r = format!("{s}/{r}");
            }
        }
        if let Some(d) = a.iter().find(|d| d.to_lowercase() == r) {
            return vec![d.clone()];
        }
    }
    if let Some(rest) = r.strip_prefix('/') {
        r = rest.to_string();
    }
    if let Some(d) = a.iter().find(|d| d.to_lowercase() == r) {
        return vec![d.clone()];
    }
    if linkpath.starts_with('/') {
        return vec![];
    }
    let mut near: Vec<String> = Vec::new();
    let mut far: Vec<String> = Vec::new();
    for d in a {
        let h = d.to_lowercase();
        if h.ends_with(&r) {
            if h.starts_with(&s) { near.push(d.clone()) } else { far.push(d.clone()) }
        }
    }
    near.sort_by_key(String::len);
    far.sort_by_key(String::len);
    near.extend(far);
    near
}

pub fn first_linkpath_dest(vault: &Vault, linkpath: &str, source: &str) -> Option<String> {
    linkpath_dest(vault, linkpath, source).into_iter().next()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkFormat {
    Shortest,
    Relative,
    Absolute,
}

impl LinkFormat {
    pub fn from_config(s: &str) -> Self {
        match s {
            "relative" => LinkFormat::Relative,
            "absolute" => LinkFormat::Absolute,
            _ => LinkFormat::Shortest,
        }
    }
}

fn relative_path(from_dir: &str, to: &str) -> String {
    let from: Vec<&str> = from_dir.split('/').filter(|s| !s.is_empty()).collect();
    let to_parts: Vec<&str> = to.split('/').collect();
    let common = from.iter().zip(&to_parts).take_while(|(a, b)| a == b).count();
    let mut out: Vec<&str> = vec![".."; from.len() - common];
    out.extend(&to_parts[common..]);
    out.join("/")
}

/// `fileToLinktext`: the link path to write for `target` from `source`.
pub fn file_to_linktext(vault: &Vault, target: &str, source: &str, format: LinkFormat, omit_md: bool) -> String {
    let strip = |p: &str| -> String { if omit_md && paths::is_markdown(p) { p[..p.len() - 3].to_string() } else { p.to_string() } };
    match format {
        LinkFormat::Absolute => strip(target),
        LinkFormat::Relative => strip(&relative_path(dirname(source), target)),
        LinkFormat::Shortest => {
            let name = strip(basename(target));
            // The name alone, only while no other file answers to it.
            if matches!(linkpath_dest(vault, &name, source).as_slice(), [only] if only == target) { name } else { strip(target) }
        }
    }
}

/// Build the full link markup for inserting a link to `target`.
/// An embed for an attachment: `![[file.png]]`, or `![](file.png)` with
/// Markdown links.
pub fn make_embed(vault: &Vault, target: &str, source: &str, format: LinkFormat, use_markdown: bool) -> String {
    if use_markdown {
        format!("![]({})", links::percent_encode_path(&file_to_linktext(vault, target, source, format, false)))
    } else {
        format!("![[{}]]", file_to_linktext(vault, target, source, format, true))
    }
}

pub fn make_link(vault: &Vault, target: &str, source: &str, subpath: &str, alias: Option<&str>, format: LinkFormat, use_markdown: bool) -> String {
    // Within a note, the place is enough.
    let here = target == source && paths::is_markdown(target) && !subpath.is_empty();
    if use_markdown {
        let p = if here { String::new() } else { file_to_linktext(vault, target, source, format, false) };
        let text = alias.map(str::to_string).unwrap_or_else(|| paths::display_name(target).to_string());
        let sub = match subpath.strip_prefix('#') {
            Some(rest) => format!("#{}", links::percent_encode_path(rest)),
            None => String::new(),
        };
        format!("[{}]({}{})", text, links::percent_encode_path(&p), sub)
    } else {
        let p = if here { String::new() } else { file_to_linktext(vault, target, source, format, true) };
        match alias {
            Some(a) => format!("[[{p}{subpath}|{a}]]"),
            None => format!("[[{p}{subpath}]]"),
        }
    }
}

#[derive(Debug, Clone)]
pub struct NoteMeta {
    pub parsed: ParsedNote,
    pub mtime: SystemTime,
    /// Resolved target for each entry in `parsed.links` (same order).
    pub resolved: Vec<Option<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Backlink {
    pub source: String,
    pub link: LinkRef,
    /// The line of text containing the link, for display.
    pub context: String,
    pub line: usize,
}

#[derive(Default)]
pub struct Index {
    notes: HashMap<String, NoteMeta>,
    /// Cached file contents for markdown notes (used by search).
    contents: HashMap<String, String>,
    /// What the cards of each canvas lead to.
    canvases: HashMap<String, (SystemTime, Vec<Backlink>)>,
    /// Bumped on every change, so views can cache what they derive.
    generation: u64,
}

/// The links of a canvas: its file cards, and those in its text cards.
fn canvas_links(path: &str, text: &str) -> Vec<Backlink> {
    use crate::canvas::Kind;
    let mut out = vec![];
    for n in crate::canvas::Canvas::parse(text).nodes {
        match n.kind {
            Kind::File { file, subpath } => {
                let inner = format!("[[{file}{subpath}]]");
                out.extend(links::parse(&inner).links.into_iter().map(|link| Backlink { source: path.to_string(), link, context: format!("{file}{subpath}"), line: 0 }));
            }
            Kind::Text(t) => {
                out.extend(links::parse(&t).links.into_iter().map(|link| {
                    let at = link.range.start;
                    Backlink { source: path.to_string(), context: links::line_text(&t, at).to_string(), line: links::line_of(&t, at), link }
                }));
            }
            _ => {}
        }
    }
    out
}

impl Index {
    pub fn build(vault: &Vault) -> Self {
        let mut idx = Index::default();
        idx.sync(vault);
        idx
    }

    /// Bring the index in line with the vault: re-parse changed notes, drop
    /// removed ones and re-resolve every link.
    pub fn sync(&mut self, vault: &Vault) {
        let present: BTreeSet<String> = vault.markdown_files().map(|e| e.path.clone()).collect();
        self.notes.retain(|p, _| present.contains(p));
        self.contents.retain(|p, _| present.contains(p));
        for e in vault.markdown_files() {
            let fresh = self.notes.get(&e.path).is_some_and(|m| m.mtime == e.mtime);
            if !fresh && let Ok(text) = vault.read(&e.path) {
                let parsed = links::parse(&text);
                self.notes.insert(e.path.clone(), NoteMeta { parsed, mtime: e.mtime, resolved: vec![] });
                self.contents.insert(e.path.clone(), text);
            }
        }
        let canvas = |e: &crate::vault::Entry| !e.is_folder && e.extension().eq_ignore_ascii_case("canvas");
        self.canvases.retain(|p, _| vault.get(p).is_some());
        for e in vault.entries().filter(|e| canvas(e)) {
            let fresh = self.canvases.get(&e.path).is_some_and(|c| c.0 == e.mtime);
            if !fresh && let Ok(text) = vault.read(&e.path) {
                self.canvases.insert(e.path.clone(), (e.mtime, canvas_links(&e.path, &text)));
            }
        }
        self.resolve_all(vault);
    }

    /// Update one note from in-memory text (e.g. unsaved editor contents).
    pub fn update_note(&mut self, vault: &Vault, path: &str, text: &str) {
        let mtime = vault.get(path).map(|e| e.mtime).unwrap_or(SystemTime::UNIX_EPOCH);
        let parsed = links::parse(text);
        self.notes.insert(path.to_string(), NoteMeta { parsed, mtime, resolved: vec![] });
        self.contents.insert(path.to_string(), text.to_string());
        self.resolve_all(vault);
    }

    /// Changes whenever the index does.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    fn resolve_all(&mut self, vault: &Vault) {
        self.generation += 1;
        for (path, meta) in self.notes.iter_mut() {
            meta.resolved = meta.parsed.links.iter().map(|l| first_linkpath_dest(vault, &l.path, path)).collect();
        }
    }

    pub fn note(&self, path: &str) -> Option<&NoteMeta> {
        self.notes.get(path)
    }

    pub fn content(&self, path: &str) -> Option<&str> {
        self.contents.get(path).map(String::as_str)
    }

    pub fn notes(&self) -> impl Iterator<Item = (&String, &NoteMeta)> {
        self.notes.iter()
    }

    /// Linked mentions of `target`, grouped by source in path order.
    pub fn backlinks(&self, vault: &Vault, target: &str) -> BTreeMap<String, Vec<Backlink>> {
        let mut out: BTreeMap<String, Vec<Backlink>> = BTreeMap::new();
        for (src, meta) in &self.notes {
            for (l, r) in meta.parsed.links.iter().zip(&meta.resolved) {
                if r.as_deref() == Some(target) && !(src == target && l.path.is_empty()) {
                    let text = self.contents.get(src).map(String::as_str).unwrap_or("");
                    out.entry(src.clone()).or_default().push(Backlink {
                        source: src.clone(),
                        link: l.clone(),
                        context: links::line_text(text, l.range.start).to_string(),
                        line: links::line_of(text, l.range.start),
                    });
                }
            }
        }
        for (src, (_, links)) in &self.canvases {
            for b in links {
                if first_linkpath_dest(vault, &b.link.path, src).as_deref() == Some(target) {
                    out.entry(src.clone()).or_default().push(b.clone());
                }
            }
        }
        out
    }

    /// Unlinked mentions: the target's name (or an alias) appearing as a
    /// whole word outside of links in other notes. Case-insensitive.
    pub fn unlinked_mentions(&self, target: &str) -> BTreeMap<String, Vec<(usize, String)>> {
        let mut needles: Vec<String> = vec![paths::stem(target).to_lowercase()];
        if let Some(m) = self.notes.get(target) {
            needles.extend(m.parsed.aliases.iter().map(|a| a.to_lowercase()));
        }
        needles.retain(|n| !n.trim().is_empty());
        let mut out: BTreeMap<String, Vec<(usize, String)>> = BTreeMap::new();
        for (src, meta) in &self.notes {
            if src == target {
                continue;
            }
            let Some(text) = self.contents.get(src) else { continue };
            let lower = text.to_lowercase();
            if lower.len() != text.len() {
                // Lowercasing changed byte lengths; offsets would not line up.
                continue;
            }
            let fm_end = meta.parsed.body_start;
            let mut seen_lines = BTreeSet::new();
            for needle in &needles {
                let mut from = 0;
                while let Some(off) = lower[from..].find(needle.as_str()) {
                    let s = from + off;
                    let e = s + needle.len();
                    from = e;
                    let before_ok = lower[..s].chars().next_back().is_none_or(|c| !c.is_alphanumeric());
                    let after_ok = lower[e..].chars().next().is_none_or(|c| !c.is_alphanumeric());
                    let in_link = meta.parsed.links.iter().any(|l| l.range.start <= s && e <= l.range.end);
                    if before_ok && after_ok && !in_link && s >= fm_end {
                        let line = links::line_of(text, s);
                        if seen_lines.insert(line) {
                            out.entry(src.clone()).or_default().push((line, links::line_text(text, s).to_string()));
                        }
                    }
                }
            }
        }
        out
    }

    /// Outgoing links of `source`: (link, resolved target).
    pub fn outgoing(&self, source: &str) -> Vec<(LinkRef, Option<String>)> {
        self.notes.get(source).map(|m| m.parsed.links.iter().cloned().zip(m.resolved.iter().cloned()).collect()).unwrap_or_default()
    }

    /// Tag -> number of occurrences across the vault (`getTags`).
    pub fn tag_counts(&self) -> BTreeMap<String, usize> {
        self.tag_counts_in(|_| true)
    }

    /// The same, for the notes `shown` picks.
    pub fn tag_counts_in(&self, shown: impl Fn(&str) -> bool) -> BTreeMap<String, usize> {
        // Tags are the same whatever their case; the spelling used most is
        // the one shown.
        let mut by: HashMap<String, BTreeMap<String, usize>> = HashMap::new();
        for (_, meta) in self.notes.iter().filter(|(p, _)| shown(p)) {
            for t in meta.parsed.all_tags() {
                let t = t.strip_suffix('/').map(str::to_string).unwrap_or(t);
                *by.entry(t.to_lowercase()).or_default().entry(t).or_default() += 1;
            }
        }
        let named = |v: BTreeMap<String, usize>| Some((v.iter().max_by_key(|x| x.1)?.0.clone(), v.values().sum()));
        by.into_values().filter_map(named).collect()
    }

    /// Resolved link graph: source -> set of targets (files of any type).
    pub fn resolved_links(&self) -> BTreeMap<String, BTreeSet<String>> {
        self.notes.iter().map(|(p, m)| (p.clone(), m.resolved.iter().flatten().cloned().collect())).collect()
    }

    /// Unresolved link paths per source.
    pub fn unresolved_links(&self) -> BTreeMap<String, BTreeSet<String>> {
        let mut out: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for (p, m) in &self.notes {
            for (l, r) in m.parsed.links.iter().zip(&m.resolved) {
                if r.is_none() && !l.path.is_empty() {
                    out.entry(p.clone()).or_default().insert(l.path.clone());
                }
            }
        }
        out
    }

    pub fn aliases(&self, path: &str) -> &[String] {
        self.notes.get(path).map(|m| m.parsed.aliases.as_slice()).unwrap_or(&[])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn vault(files: &[&str]) -> (tempfile::TempDir, Vault) {
        let d = tempfile::tempdir().unwrap();
        for f in files {
            let p = d.path().join(f);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, "").unwrap();
        }
        let v = Vault::open(d.path()).unwrap();
        (d, v)
    }

    #[test]
    fn resolves_like_original() {
        let (_d, v) = vault(&["Note.md", "A/Note.md", "A/B/Note.md", "Unique.md", "img.png", "A/x.v2.md"]);
        // unique basename
        assert_eq!(first_linkpath_dest(&v, "unique", "A/B/z.md").as_deref(), Some("Unique.md"));
        // non-md with extension
        assert_eq!(first_linkpath_dest(&v, "IMG.png", "").as_deref(), Some("img.png"));
        // ambiguous: an exact path from the vault root wins first ...
        assert_eq!(first_linkpath_dest(&v, "Note", "A/B/src.md").as_deref(), Some("Note.md"));
        assert_eq!(first_linkpath_dest(&v, "Note", "C/src.md").as_deref(), Some("Note.md"));
        // explicit path
        assert_eq!(first_linkpath_dest(&v, "A/B/Note", "").as_deref(), Some("A/B/Note.md"));
        assert_eq!(first_linkpath_dest(&v, "/Note", "A/src.md").as_deref(), Some("Note.md"));
        // relative
        assert_eq!(first_linkpath_dest(&v, "../Note", "A/B/src.md").as_deref(), Some("A/Note.md"));
        assert_eq!(first_linkpath_dest(&v, "./Note", "A/B/src.md").as_deref(), Some("A/B/Note.md"));
        // name containing a dot that is not an extension
        assert_eq!(first_linkpath_dest(&v, "x.v2", "").as_deref(), Some("A/x.v2.md"));
        // missing
        assert_eq!(first_linkpath_dest(&v, "Nope", ""), None);
        assert_eq!(first_linkpath_dest(&v, "/B/Note", ""), None);
        // partial-path suffix match
        assert_eq!(first_linkpath_dest(&v, "B/Note", "").as_deref(), Some("A/B/Note.md"));
        // empty linkpath = self (for [[#Heading]])
        assert_eq!(first_linkpath_dest(&v, "", "Unique.md").as_deref(), Some("Unique.md"));
    }

    #[test]
    fn prefers_source_folder_without_root_match() {
        let (_d, v) = vault(&["X/Note.md", "A/Note.md", "A/B/Note.md", "A/BC/Note.md"]);
        // ... otherwise files under the source's folder, shortest path first.
        assert_eq!(first_linkpath_dest(&v, "Note", "A/B/src.md").as_deref(), Some("A/B/Note.md"));
        assert_eq!(first_linkpath_dest(&v, "Note", "A/src.md").as_deref(), Some("A/Note.md"));
        assert_eq!(first_linkpath_dest(&v, "Note", "Z/src.md").as_deref(), Some("A/Note.md"));
        assert_eq!(linkpath_dest(&v, "Note", "A/B/src.md"), vec!["A/B/Note.md", "A/BC/Note.md", "A/Note.md", "X/Note.md"]);
    }

    #[test]
    fn linktext_generation() {
        let (_d, v) = vault(&["Note.md", "A/Note.md", "Unique.md", "A/B/c.md"]);
        assert_eq!(file_to_linktext(&v, "Unique.md", "A/x.md", LinkFormat::Shortest, true), "Unique");
        // ambiguous from root -> root Note wins with shortest name
        assert_eq!(file_to_linktext(&v, "Note.md", "x.md", LinkFormat::Shortest, true), "Note");
        assert_eq!(file_to_linktext(&v, "A/Note.md", "x.md", LinkFormat::Shortest, true), "A/Note");
        assert_eq!(file_to_linktext(&v, "A/B/c.md", "A/x.md", LinkFormat::Relative, true), "B/c");
        assert_eq!(file_to_linktext(&v, "Note.md", "A/B/x.md", LinkFormat::Relative, true), "../../Note");
        assert_eq!(file_to_linktext(&v, "A/B/c.md", "", LinkFormat::Absolute, false), "A/B/c.md");
        assert_eq!(make_link(&v, "A/B/c.md", "", "#H", None, LinkFormat::Shortest, true), "[c](c.md#H)");
        assert_eq!(make_link(&v, "Unique.md", "", "", Some("u"), LinkFormat::Shortest, false), "[[Unique|u]]");
    }

    #[test]
    fn canvases_link_to_their_cards() {
        let d = tempfile::tempdir().unwrap();
        fs::write(d.path().join("Target.md"), "x").unwrap();
        fs::write(d.path().join("b.canvas"), r#"{"nodes":[{"id":"1","type":"file","file":"Target.md","x":0,"y":0,"width":1,"height":1},{"id":"2","type":"text","text":"see [[Target]]","x":0,"y":0,"width":1,"height":1}],"edges":[]}"#).unwrap();
        let v = Vault::open(d.path()).unwrap();
        assert_eq!(Index::build(&v).backlinks(&v, "Target.md")["b.canvas"].len(), 2);
    }

    #[test]
    fn backlinks_and_mentions() {
        let d = tempfile::tempdir().unwrap();
        fs::write(d.path().join("Target.md"), "---\naliases: [TG]\n---\nself").unwrap();
        fs::write(d.path().join("a.md"), "line one\nsee [[Target]] here\nTarget again\n").unwrap();
        fs::write(d.path().join("b.md"), "about tg and targets\n![[Target#Sec]]").unwrap();
        let v = Vault::open(d.path()).unwrap();
        let idx = Index::build(&v);
        let bl = idx.backlinks(&v, "Target.md");
        assert_eq!(bl.len(), 2);
        assert_eq!(bl["a.md"][0].line, 1);
        assert_eq!(bl["a.md"][0].context, "see [[Target]] here");
        let um = idx.unlinked_mentions("Target.md");
        assert_eq!(um["a.md"], vec![(2, "Target again".to_string())]);
        assert_eq!(um["b.md"], vec![(0, "about tg and targets".to_string())]);
        assert!(idx.unresolved_links().is_empty());
    }
}
