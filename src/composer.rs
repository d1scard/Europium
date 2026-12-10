//! Note composer: merge one note into another, or move part of a note into
//! another note. Text operations only; the app does the file work.

use crate::links::{self, LinkKind, PropValue};
use std::ops::Range;

/// Top-level frontmatter entries as raw text blocks (`key:` line plus any
/// indented continuation lines), and the body after the closing fence.
fn split_frontmatter(text: &str) -> (Vec<(String, String)>, &str) {
    let Some(r) = links::frontmatter_range(text) else { return (vec![], text) };
    let inner = &text[..r.end];
    let inner = inner.split_once('\n').map_or("", |x| x.1);
    let inner = inner.trim_end_matches('\n').trim_end_matches('\r');
    let inner = inner.strip_suffix("---").unwrap_or(inner);
    let mut out: Vec<(String, String)> = vec![];
    for line in inner.lines() {
        let indented = line.starts_with(' ') || line.starts_with('\t') || line.starts_with('-');
        match (indented, out.last_mut()) {
            (true, Some(last)) => {
                last.1.push('\n');
                last.1.push_str(line);
            }
            _ if line.trim().is_empty() => {}
            _ => {
                let key = line.split(':').next().unwrap_or("").trim().to_string();
                out.push((key, line.to_string()));
            }
        }
    }
    (out, &text[r.end..])
}

fn list_items(block: &str) -> Option<Vec<String>> {
    match links::parse_frontmatter_props(block).into_iter().next()?.1 {
        PropValue::List(v) => Some(v),
        PropValue::Text(s) if s.is_empty() => Some(vec![]),
        PropValue::Text(_) | PropValue::Other(_) => None,
    }
}

/// Merge `add`'s properties into `base`'s: new keys are added; lists present
/// in both are combined without duplicates; for other values the added
/// one wins unless it is empty.
fn merge_props(base: &mut Vec<(String, String)>, add: Vec<(String, String)>) {
    for (k, block) in add {
        match base.iter_mut().find(|(b, _)| b.eq_ignore_ascii_case(&k)) {
            None => base.push((k, block)),
            Some((bk, bblock)) => {
                if let (Some(mut a), Some(b)) = (list_items(bblock), list_items(&block)) {
                    for x in b {
                        if !a.contains(&x) {
                            a.push(x);
                        }
                    }
                    let mut s = format!("{bk}:");
                    for x in a {
                        s.push_str("\n  - ");
                        s.push_str(&crate::props::scalar(&x, crate::props::Kind::Text));
                    }
                    *bblock = s;
                } else if !links::parse_frontmatter_props(&block).first().is_some_and(|(_, v)| v.items().is_empty()) {
                    // Other values: the incoming one wins, unless empty.
                    *bblock = format!("{bk}{}", &block[k.len()..]);
                }
            }
        }
    }
}

/// Put `add` at the end (or start, with `prepend`) of `dest`, a blank line
/// apart, merging properties into the destination's frontmatter.
pub fn insert_into(dest: &str, add: &str, prepend: bool) -> String {
    let (mut props, body) = split_frontmatter(dest);
    let (add_props, add_body) = split_frontmatter(add);
    let (a, b) = if prepend { (add_body, body) } else { (body, add_body) };
    // The last two characters of one part and the first two of the next.
    let tail: String = a.chars().rev().take(2).collect::<Vec<_>>().into_iter().rev().collect();
    let joint = format!("{tail}{}", b.chars().take(2).collect::<String>());
    let joined = if a.is_empty() || b.is_empty() || joint.contains("\n\n") {
        format!("{a}{b}")
    } else if a.ends_with('\n') || b.starts_with('\n') {
        format!("{a}\n{b}")
    } else {
        format!("{a}\n\n{b}")
    };
    if add_props.is_empty() {
        let fm = links::frontmatter_range(dest).map_or("", |r| &dest[r]);
        return format!("{fm}{joined}");
    }
    merge_props(&mut props, add_props);
    let yaml: Vec<&str> = props.iter().map(|(_, b)| b.as_str()).collect();
    format!("---\n{}\n---\n{joined}", yaml.join("\n"))
}

/// Fill a composer template: `{{content}}`, `{{fromTitle}}`, `{{newTitle}}`;
/// `other` fills the rest (`{{date:FORMAT}}` and friends). A template
/// without `{{content}}` gets it appended.
pub fn apply_template(template: &str, content: &str, from: &str, new: &str, other: impl Fn(&str) -> String) -> String {
    let mut t = template.to_string();
    if !t.contains("{{content}}") {
        t.push_str("\n\n{{content}}");
    }
    // Content goes in last, so its own `{{...}}` text is left alone.
    let t = t.replace("{{fromTitle}}", from).replace("{{newTitle}}", new);
    let mut parts = t.split("{{content}}").map(other);
    let mut out = parts.next().unwrap_or_default();
    for p in parts {
        out.push_str(content);
        out.push_str(&p);
    }
    out
}

/// A Markdown heading's level and text, if `line` is one.
pub fn heading_of(line: &str) -> Option<(usize, &str)> {
    let t = line.trim_start_matches(' ');
    if line.len() - t.len() > 3 {
        return None;
    }
    let level = t.chars().take_while(|c| *c == '#').count();
    if !(1..=6).contains(&level) {
        return None;
    }
    let rest = &t[level..];
    if !rest.is_empty() && !rest.starts_with([' ', '\t']) {
        return None;
    }
    Some((level, rest.trim().trim_end_matches('#').trim_end()))
}

/// The section under the heading on the line containing `pos`: its text
/// and byte range, up to the next heading of the same or a higher level.
pub fn heading_section(text: &str, pos: usize) -> Option<(String, Range<usize>)> {
    let parsed = links::parse(text);
    let line_start = text[..pos.min(text.len())].rfind('\n').map_or(0, |i| i + 1);
    let i = parsed.headings.iter().position(|h| h.offset == line_start)?;
    let h = &parsed.headings[i];
    let mut end = parsed.headings[i + 1..].iter().find(|n| n.level <= h.level).map_or(text.len(), |n| n.offset);
    if end > h.offset && text.as_bytes()[end - 1] == b'\n' {
        end -= 1;
    }
    Some((h.text.trim().to_string(), h.offset..end))
}

/// Does `subpath` (`#Heading` or `#^block`) point inside `range` of `text`?
fn subpath_within(text: &str, subpath: &str, range: &Range<usize>) -> bool {
    let target = subpath.trim_start_matches('#');
    if let Some(id) = target.strip_prefix('^') {
        return links::find_block(text, id).is_some_and(|i| range.contains(&i));
    }
    let list = links::parse(text).headings;
    links::find_heading(&list, target).is_some_and(|i| range.contains(&list[i].offset))
}

/// Replace a wiki link's target with `new_target`, keeping its alias.
fn rewrite(l: &links::LinkRef, new_target: &str) -> String {
    let embed = if l.embed { "!" } else { "" };
    match l.kind {
        LinkKind::Wiki => match &l.display {
            Some(d) => format!("{embed}[[{new_target}|{d}]]"),
            None => format!("{embed}[[{new_target}]]"),
        },
        LinkKind::Markdown => {
            let d = l.display.clone().unwrap_or_default();
            format!("{embed}[{d}]({})", new_target.replace(' ', "%20"))
        }
    }
}

/// The result of moving `range` of `source` into another note.
pub struct Extraction {
    /// The moved text, with links fixed for its new home.
    pub moved: String,
    /// The source with the range replaced by `replacement`, and its own
    /// links into the moved part pointed at the new note.
    pub source: String,
}

/// Move `range` out of `source` (a note called `from`) into a note called
/// `to`, leaving `replacement` behind.
pub fn extract(source: &str, range: Range<usize>, from: &str, to: &str, replacement: &str) -> Extraction {
    let parsed = links::parse(source);
    let mut moved = source[range.clone()].to_string();
    let mut edits_moved = vec![];
    let mut edits_source = vec![];
    for l in &parsed.links {
        if l.subpath.is_empty() || !(l.path.is_empty() || l.path.eq_ignore_ascii_case(from)) {
            continue;
        }
        let inside = range.start <= l.range.start && l.range.end <= range.end;
        let to_moved = subpath_within(source, &l.subpath, &range);
        if inside {
            // `[[#H]]` in the moved text: still local if H moved too,
            // otherwise it now needs the source's name.
            let t = if to_moved { l.subpath.clone() } else { format!("{from}{}", l.subpath) };
            if t != format!("{}{}", l.path, l.subpath) {
                edits_moved.push((l.range.start - range.start..l.range.end - range.start, rewrite(l, &t)));
            }
        } else if to_moved && (l.range.end <= range.start || l.range.start >= range.end) {
            edits_source.push((l.range.clone(), rewrite(l, &format!("{to}{}", l.subpath))));
        }
    }
    for (r, t) in edits_moved.into_iter().rev() {
        moved.replace_range(r, &t);
    }
    edits_source.push((range, replacement.to_string()));
    edits_source.sort_by_key(|e| std::cmp::Reverse(e.0.start));
    let mut src = source.to_string();
    for (r, t) in edits_source {
        src.replace_range(r, &t);
    }
    Extraction { moved, source: src }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn insert_joins_with_a_blank_line() {
        assert_eq!(insert_into("a", "b", false), "a\n\nb");
        assert_eq!(insert_into("a\n", "b", false), "a\n\nb");
        assert_eq!(insert_into("a\n\n", "b", false), "a\n\nb");
        assert_eq!(insert_into("a", "b", true), "b\n\na");
        assert_eq!(insert_into("", "b", false), "b");
        assert_eq!(insert_into("äö", "ü", false), "äö\n\nü");
        assert_eq!(insert_into("---\nx: 1\n---\na", "b", true), "---\nx: 1\n---\nb\n\na");
    }

    #[test]
    fn insert_merges_properties() {
        let d = "---\ntags:\n  - a\nx: 1\n---\nbody";
        let s = "---\ntags: [b, a]\ny: 2\nx: 9\n---\nmore";
        assert_eq!(insert_into(d, s, false), "---\ntags:\n  - a\n  - b\nx: 9\ny: 2\n---\nbody\n\nmore");
        assert_eq!(insert_into("body", "---\ny: 2\n---\nmore", false), "---\ny: 2\n---\nbody\n\nmore");
    }

    #[test]
    fn templates() {
        let f = |s: &str| s.replace("{{date}}", "D");
        assert_eq!(apply_template("# {{newTitle}} from {{fromTitle}} {{date}}\n{{content}}", "C {{date}}", "A", "B", f), "# B from A D\nC {{date}}");
        assert_eq!(apply_template("T", "C", "A", "B", |s| s.to_string()), "T\n\nC");
    }

    #[test]
    fn heading_sections() {
        let t = "# A\na\n## B\nb\n### C\nc\n## D\nd\n";
        let (h, r) = heading_section(t, 7).unwrap();
        assert_eq!(h, "B");
        assert_eq!(&t[r], "## B\nb\n### C\nc");
        assert!(heading_section(t, 5).is_none());
        let (_, r) = heading_section(t, 0).unwrap();
        assert_eq!(&t[r], t.trim_end());
    }

    #[test]
    fn extraction_fixes_links() {
        let t = "# Top\nsee [[#Moved]] and [[#Top]]\n## Moved\nback to [[#Top]], here [[#Moved|me]]\n";
        let start = t.find("## Moved").unwrap();
        let e = extract(t, start..t.len() - 1, "Src", "New", "[[New]]");
        assert_eq!(e.moved, "## Moved\nback to [[Src#Top]], here [[#Moved|me]]");
        assert_eq!(e.source, "# Top\nsee [[New#Moved]] and [[#Top]]\n[[New]]\n");
    }
}
