//! Pure text-editing operations behind the editor commands. Positions are
//! byte offsets; selections are `(start, end)` with `start <= end`.

use crate::links;
use unicode_segmentation::UnicodeSegmentation;

pub type Sel = (usize, usize);

pub fn char_to_byte(s: &str, ci: usize) -> usize {
    s.char_indices().nth(ci).map(|(b, _)| b).unwrap_or(s.len())
}

pub fn byte_to_char(s: &str, bi: usize) -> usize {
    s[..bi.min(s.len())].chars().count()
}

pub fn line_bounds(t: &str, pos: usize) -> (usize, usize) {
    let s = t[..pos].rfind('\n').map(|i| i + 1).unwrap_or(0);
    let e = t[pos..].find('\n').map(|i| pos + i).unwrap_or(t.len());
    (s, e)
}

/// Toggle a symmetric inline marker (`**`, `*`, `~~`, `==`, `` ` ``) around
/// the selection; with an empty selection, the word under the cursor is
/// used, and if there is none the markers are inserted with the cursor
/// between them.
pub fn toggle_wrap(t: &str, sel: Sel, m: &str) -> (String, Sel) {
    let (mut s, mut e) = sel;
    let ml = m.len();
    // Already wrapped outside the selection?
    if s >= ml && t[..s].ends_with(m) && t[e..].starts_with(m) {
        let mut out = String::with_capacity(t.len());
        out.push_str(&t[..s - ml]);
        out.push_str(&t[s..e]);
        out.push_str(&t[e + ml..]);
        return (out, (s - ml, e - ml));
    }
    // Selection includes the markers?
    if e - s >= 2 * ml && t[s..e].starts_with(m) && t[s..e].ends_with(m) {
        let mut out = String::with_capacity(t.len());
        out.push_str(&t[..s]);
        out.push_str(&t[s + ml..e - ml]);
        out.push_str(&t[e..]);
        return (out, (s, e - 2 * ml));
    }
    if s == e {
        let is_word = |c: char| c.is_alphanumeric() || c == '_';
        let ws = t[..s].char_indices().rev().take_while(|(_, c)| is_word(*c)).last().map(|(i, _)| i).unwrap_or(s);
        let we = s + t[s..].chars().take_while(|c| is_word(*c)).map(char::len_utf8).sum::<usize>();
        if ws < we {
            s = ws;
            e = we;
            if s >= ml && t[..s].ends_with(m) && t[e..].starts_with(m) {
                let mut out = String::with_capacity(t.len());
                out.push_str(&t[..s - ml]);
                out.push_str(&t[s..e]);
                out.push_str(&t[e + ml..]);
                let c = sel.0 - ml;
                return (out, (c, c));
            }
            let out = format!("{}{m}{}{m}{}", &t[..s], &t[s..e], &t[e..]);
            let c = sel.0 + ml;
            return (out, (c, c));
        }
    }
    let out = format!("{}{m}{}{m}{}", &t[..s], &t[s..e], &t[e..]);
    (out, (s + ml, e + ml))
}

/// Ctrl+L: plain line -> `- [ ] `, list item -> task, `[ ]` <-> `[x]`.
pub fn toggle_checklist(t: &str, sel: Sel) -> (String, Sel) {
    let (ls, le) = line_bounds(t, sel.0);
    let line = &t[ls..le];
    let indent_len = line.len() - line.trim_start().len();
    let body = &line[indent_len..];
    let (new_body, delta): (String, isize) = if let Some(rest) = body.strip_prefix("- [ ] ") {
        (format!("- [x] {rest}"), 0)
    } else if let Some(rest) = body.strip_prefix("- [x] ").or_else(|| body.strip_prefix("- [X] ")) {
        (format!("- [ ] {rest}"), 0)
    } else if let Some(rest) = body.strip_prefix("- ").or_else(|| body.strip_prefix("* ")).or_else(|| body.strip_prefix("+ ")) {
        (format!("- [ ] {rest}"), 4)
    } else {
        (format!("- [ ] {body}"), 6)
    };
    let mut out = String::with_capacity(t.len() + 6);
    out.push_str(&t[..ls + indent_len]);
    out.push_str(&new_body);
    out.push_str(&t[le..]);
    let shift = |p: usize| if p >= ls + indent_len { (p as isize + delta) as usize } else { p };
    (out, (shift(sel.0), shift(sel.1)))
}

/// Ctrl+D: delete the current line(s).
pub fn delete_lines(t: &str, sel: Sel) -> (String, Sel) {
    let (ls, _) = line_bounds(t, sel.0);
    let (_, le) = line_bounds(t, sel.1);
    let (cut_s, cut_e) = if le < t.len() {
        (ls, le + 1)
    } else if ls > 0 {
        (ls - 1, le)
    } else {
        (ls, le)
    };
    let mut out = String::with_capacity(t.len());
    out.push_str(&t[..cut_s]);
    out.push_str(&t[cut_e..]);
    let c = cut_s.min(out.len());
    let c = if cut_s == ls { c } else { out[..c].rfind('\n').map(|i| i + 1).unwrap_or(0) };
    (out, (c, c))
}

/// Ctrl+/: wrap in `%% %%` or remove them.
pub fn toggle_comment(t: &str, sel: Sel) -> (String, Sel) {
    if sel.0 == sel.1 {
        let (ls, le) = line_bounds(t, sel.0);
        let line = &t[ls..le];
        if line.starts_with("%%") && line.ends_with("%%") && line.len() >= 4 {
            let inner = line[2..line.len() - 2].trim();
            let out = format!("{}{}{}", &t[..ls], inner, &t[le..]);
            let c = (ls + inner.len()).min(sel.0.saturating_sub(3).max(ls));
            return (out, (c, c));
        }
        let out = format!("{}%% {} %%{}", &t[..ls], line, &t[le..]);
        return (out, (sel.0 + 3, sel.0 + 3));
    }
    toggle_wrap_spaced(t, sel)
}

fn toggle_wrap_spaced(t: &str, sel: Sel) -> (String, Sel) {
    let (s, e) = sel;
    let inner = &t[s..e];
    if inner.starts_with("%%") && inner.ends_with("%%") && inner.len() >= 4 {
        let x = inner[2..inner.len() - 2].trim();
        let out = format!("{}{}{}", &t[..s], x, &t[e..]);
        return (out, (s, s + x.len()));
    }
    let out = format!("{}%% {} %%{}", &t[..s], inner, &t[e..]);
    (out, (s + 3, e + 3))
}

/// When the cursor is inside an unfinished `[[query`, return the byte
/// offset of `[[` and the query typed so far.
pub fn link_query_at(t: &str, cursor: usize) -> Option<(usize, String)> {
    let (ls, _) = line_bounds(t, cursor);
    let before = &t[ls..cursor];
    let open = before.rfind("[[")?;
    let q = &before[open + 2..];
    if q.contains("]]") || q.contains("[[") {
        return None;
    }
    Some((ls + open, q.to_string()))
}

/// Replace `[[query` (and an auto-paired `]]` right after the cursor) with
/// the completed link; returns the new text and cursor.
/// A note split into presentation slides at `---` lines (outside code
/// blocks), without its frontmatter. Each slide keeps its first line number.
pub fn slides(t: &str) -> Vec<(usize, String)> {
    let skip = crate::links::frontmatter_range(t).map_or(0, |r| r.end);
    let first_line = t[..skip].matches('\n').count();
    let mut out = vec![(first_line, String::new())];
    let mut fence: Option<String> = None;
    for (i, line) in t[skip..].split('\n').enumerate() {
        let tr = line.trim_start();
        if let Some(f) = &fence {
            if tr.starts_with(f.as_str()) {
                fence = None;
            }
        } else if tr.starts_with("```") || tr.starts_with("~~~") {
            fence = Some(tr[..3].to_string());
        } else if line.trim_end() == "---" {
            out.push((first_line + i + 1, String::new()));
            continue;
        }
        let cur = &mut out.last_mut().expect("never empty").1;
        if !cur.is_empty() {
            cur.push('\n');
        }
        cur.push_str(line);
    }
    out.retain(|(_, s)| !s.trim().is_empty());
    if out.is_empty() {
        out.push((first_line, String::new()));
    }
    out
}

/// The slash-command query before `cursor`: `/word` at the line start or
/// after whitespace. Returns the byte offset of the `/` and the query.
pub fn slash_query_at(t: &str, cursor: usize) -> Option<(usize, String)> {
    let start = t[..cursor].rfind('\n').map_or(0, |i| i + 1);
    let before = &t[start..cursor];
    let slash = before.rfind('/')?;
    let q = &before[slash + 1..];
    if q.contains(char::is_whitespace) || (slash > 0 && !before[..slash].ends_with(char::is_whitespace)) {
        return None;
    }
    Some((start + slash, q.to_string()))
}

pub fn complete_link(t: &str, open: usize, cursor: usize, linktext: &str) -> (String, usize) {
    let mut end = cursor;
    if t[cursor..].starts_with("]]") {
        end += 2;
    }
    let insert = format!("[[{linktext}]]");
    let out = format!("{}{}{}", &t[..open], insert, &t[end..]);
    (out, open + insert.len())
}

/// Find the link (wiki or markdown, including embeds) under `pos`.
pub fn link_at(parsed: &links::ParsedNote, pos: usize) -> Option<&links::LinkRef> {
    parsed.links.iter().find(|l| l.range.start <= pos && pos <= l.range.end)
}

/// How long the web address at the start of `t` is (0: there is none).
pub fn url_len(t: &str) -> usize {
    let Some(scheme) = ["https://", "http://"].iter().find(|x| t.starts_with(**x)).map(|x| x.len()) else { return 0 };
    let end = t.find(|c: char| c.is_whitespace() || "<>\"`".contains(c)).unwrap_or(t.len());
    let mut u = &t[..end];
    // Not what ends the sentence around it.
    loop {
        let cut = u.trim_end_matches(['.', ',', ';', ':', '!', '?', '\'', '*', '_', '~', ']']);
        let unpaired = cut.ends_with(')') && cut.matches(')').count() > cut.matches('(').count();
        let cut = if unpaired { &cut[..cut.len() - 1] } else { cut };
        if cut.len() == u.len() {
            break;
        }
        u = cut;
    }
    if u.len() > scheme { u.len() } else { 0 }
}

/// External URL under the cursor in markdown link syntax or bare URL.
pub fn url_at(t: &str, pos: usize) -> Option<String> {
    let (ls, le) = line_bounds(t, pos);
    let line = &t[ls..le];
    let rel = pos - ls;
    for scheme in ["https://", "http://"] {
        let mut from = 0;
        while let Some(i) = line[from..].find(scheme) {
            let s = from + i;
            let e = s + url_len(&line[s..]);
            if s <= rel && rel <= e {
                return Some(line[s..e].to_string());
            }
            from = e.max(s + 1);
        }
    }
    None
}

/// Ctrl+;: ensure a frontmatter block exists and put the cursor on a new
/// empty property line.
pub fn add_property(t: &str) -> (String, usize) {
    if let Some(r) = links::frontmatter_range(t) {
        // Insert before the closing fence.
        let block = &t[r.clone()];
        let close = block.trim_end_matches(['\n', '\r']).rfind('\n').map(|i| i + 1).unwrap_or(0);
        let ins = r.start + close;
        let out = format!("{}\n{}", &t[..ins], &t[ins..]);
        return (out, ins);
    }
    let out = format!("---\n\n---\n{t}");
    (out, 4)
}

/// Case-insensitive find: next match at or after `from` (wrapping).
pub fn find_next(t: &str, needle: &str, from: usize, backwards: bool) -> Option<(usize, usize)> {
    if needle.is_empty() {
        return None;
    }
    let lt = t.to_lowercase();
    let ln = needle.to_lowercase();
    if lt.len() != t.len() {
        // Fall back to exact matching when lowercasing changes lengths.
        return find_exact(t, needle, from, backwards);
    }
    find_exact(&lt, &ln, from, backwards)
}

fn find_exact(t: &str, n: &str, from: usize, backwards: bool) -> Option<(usize, usize)> {
    let from = from.min(t.len());
    if backwards {
        let hit = t[..from].rfind(n).or_else(|| t.rfind(n))?;
        Some((hit, hit + n.len()))
    } else {
        let hit = t[from..].find(n).map(|i| from + i).or_else(|| t.find(n))?;
        Some((hit, hit + n.len()))
    }
}

pub fn count_matches(t: &str, needle: &str) -> usize {
    if needle.is_empty() {
        return 0;
    }
    let lt = t.to_lowercase();
    let ln = needle.to_lowercase();
    if lt.len() == t.len() { lt.matches(&ln).count() } else { t.matches(needle).count() }
}

/// Replace all case-insensitive matches.
pub fn replace_all(t: &str, needle: &str, with: &str) -> (String, usize) {
    let mut out = String::with_capacity(t.len());
    let mut n = 0;
    let mut pos = 0;
    while let Some((s, e)) = find_exact_ci_forward(t, needle, pos) {
        out.push_str(&t[pos..s]);
        out.push_str(with);
        pos = e;
        n += 1;
    }
    out.push_str(&t[pos..]);
    (out, n)
}

fn find_exact_ci_forward(t: &str, needle: &str, from: usize) -> Option<(usize, usize)> {
    if needle.is_empty() || from > t.len() {
        return None;
    }
    let lt = t.to_lowercase();
    let ln = needle.to_lowercase();
    if lt.len() == t.len() {
        lt[from..].find(&ln).map(|i| (from + i, from + i + ln.len()))
    } else {
        t[from..].find(needle).map(|i| (from + i, from + i + needle.len()))
    }
}

/// Toggle the task checkbox whose `[ ]` starts at byte `marker_pos`.
pub fn toggle_task_at(t: &str, marker_pos: usize) -> Option<String> {
    let b = t.as_bytes();
    if marker_pos + 2 >= b.len() || b[marker_pos] != b'[' || b[marker_pos + 2] != b']' {
        return None;
    }
    let new = if b[marker_pos + 1] == b' ' { "x" } else { " " };
    Some(format!("{}{}{}", &t[..marker_pos + 1], new, &t[marker_pos + 2..]))
}

/// Smart list continuation on Enter (`smartIndentList`): returns the text to
/// insert, or `None` to insert a plain newline. On an empty item the bullet
/// is removed instead (signalled by `Some(String::new())` and the range to
/// delete).
pub fn list_continuation(t: &str, cursor: usize) -> Option<(usize, String)> {
    let (ls, _) = line_bounds(t, cursor);
    let line = &t[ls..cursor];
    let indent: String = line.chars().take_while(|c| *c == ' ' || *c == '\t').collect();
    let body = &line[indent.len()..];
    let (marker, rest) = if let Some(r) = body.strip_prefix("- [ ] ").or_else(|| body.strip_prefix("- [x] ")) {
        ("- [ ] ".to_string(), r)
    } else if let Some(r) = body.strip_prefix("- ") {
        ("- ".to_string(), r)
    } else if let Some(r) = body.strip_prefix("* ") {
        ("* ".to_string(), r)
    } else if let Some(r) = body.strip_prefix("+ ") {
        ("+ ".to_string(), r)
    } else if let Some(r) = body.strip_prefix("> ") {
        ("> ".to_string(), r)
    } else {
        let digits: String = body.chars().take_while(|c| c.is_ascii_digit()).collect();
        if digits.is_empty() {
            return None;
        }
        let after = &body[digits.len()..];
        let delim = after.chars().next()?;
        if !(delim == '.' || delim == ')') || !after[1..].starts_with(' ') {
            return None;
        }
        let n: u64 = digits.parse().ok()?;
        (format!("{}{} ", n + 1, delim), &after[2..])
    };
    if rest.trim().is_empty() {
        // Empty item: remove the marker, end the list.
        return Some((ls, String::new()));
    }
    Some((cursor, format!("\n{indent}{marker}")))
}

/// Start and end of the whole lines covered by the selection.
fn lines_span(t: &str, sel: Sel) -> (usize, usize) {
    let (s, _) = line_bounds(t, sel.0);
    // A selection ending at the start of a line does not include that line.
    let end = if sel.1 > sel.0 && sel.1 > 0 && t.as_bytes().get(sel.1 - 1) == Some(&b'\n') { sel.1 - 1 } else { sel.1 };
    let (_, e) = line_bounds(t, end.max(s));
    (s, e)
}

/// Replace the lines of the selection with `f(lines)`, selecting the result.
fn map_lines(t: &str, sel: Sel, f: impl FnOnce(Vec<&str>) -> Vec<String>) -> (String, Sel) {
    let (s, e) = lines_span(t, sel);
    let new = f(t[s..e].split('\n').collect()).join("\n");
    let out = format!("{}{}{}", &t[..s], new, &t[e..]);
    if sel.0 == sel.1 {
        let c = s + new.len();
        (out, (c, c))
    } else {
        (out, (s, s + new.len()))
    }
}

/// A list or quote marker at the start of a line: (indent, marker).
fn marker(line: &str) -> (&str, &str) {
    let body = line.trim_start_matches([' ', '\t']);
    let indent = &line[..line.len() - body.len()];
    let task = |rest: &str| rest.len() >= 4 && rest.starts_with('[') && rest.as_bytes()[2] == b']' && rest.as_bytes()[3] == b' ';
    for b in ["- ", "* ", "+ "] {
        if let Some(rest) = body.strip_prefix(b) {
            let n = if task(rest) { b.len() + 4 } else { b.len() };
            return (indent, &body[..n]);
        }
    }
    let digits = body.bytes().take_while(u8::is_ascii_digit).count();
    if digits > 0 && (body[digits..].starts_with(". ") || body[digits..].starts_with(") ")) {
        return (indent, &body[..digits + 2]);
    }
    if body.starts_with("> ") {
        return (indent, &body[..2]);
    }
    (indent, "")
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LineKind {
    Bullet,
    Numbered,
    Quote,
}

/// Toggle bullet list, numbered list or blockquote on the selected lines:
/// if every line already has it, it is removed; otherwise every line gets
/// it (replacing another list marker).
pub fn toggle_lines(t: &str, sel: Sel, kind: LineKind) -> (String, Sel) {
    let has = |m: &str| match kind {
        LineKind::Bullet => m.starts_with(['-', '*', '+']) && !m.contains('['),
        LineKind::Numbered => m.starts_with(|c: char| c.is_ascii_digit()),
        LineKind::Quote => m == "> ",
    };
    map_lines(t, sel, |lines| {
        let all = lines.iter().all(|l| has(marker(l).1));
        let mut n = 0;
        lines
            .iter()
            .map(|l| {
                let (indent, m) = marker(l);
                let body = &l[indent.len() + m.len()..];
                if all {
                    format!("{indent}{body}")
                } else {
                    n += 1;
                    let m = match kind {
                        LineKind::Bullet => "- ".to_string(),
                        LineKind::Numbered => format!("{n}. "),
                        LineKind::Quote => "> ".to_string(),
                    };
                    format!("{indent}{m}{body}")
                }
            })
            .collect()
    })
}

/// Plain line → bullet → checkbox → plain.
pub fn cycle_list_checklist(t: &str, sel: Sel) -> (String, Sel) {
    map_lines(t, sel, |lines| {
        lines
            .iter()
            .map(|l| {
                let (indent, m) = marker(l);
                let body = &l[indent.len() + m.len()..];
                if m.is_empty() || m == "> " {
                    format!("{indent}{m}- {body}")
                } else if m.contains('[') {
                    format!("{indent}{body}")
                } else {
                    format!("{indent}- [ ] {body}")
                }
            })
            .collect()
    })
}

/// Indent (or unindent) the selected lines by one level; the selection
/// stays on the same text.
pub fn indent_lines(t: &str, sel: Sel, unit: &str, out: bool) -> (String, Sel) {
    let (s, e) = lines_span(t, sel);
    let mut new = String::new();
    let (mut a, mut b) = sel;
    let mut at = s;
    for (k, l) in t[s..e].split('\n').enumerate() {
        if k > 0 {
            new.push('\n');
        }
        let gone = match out {
            false => 0,
            true if l.starts_with('\t') => 1,
            true => l.bytes().take(unit.len().max(4)).take_while(|b| *b == b' ').count(),
        };
        let start = s + new.len();
        let add = if out { "" } else { unit };
        new.push_str(add);
        new.push_str(&l[gone..]);
        for (pos, old) in [(&mut a, sel.0), (&mut b, sel.1)] {
            if (at..=at + l.len()).contains(&old) {
                *pos = start + add.len() + (old - at).saturating_sub(gone);
            }
        }
        at += l.len() + 1;
    }
    // A selection ending at the start of the next line still does.
    if sel.1 > e {
        b = s + new.len() + (sel.1 - e);
    }
    (format!("{}{}{}", &t[..s], new, &t[e..]), (a, b))
}

/// Move the selected lines one line up or down, keeping them selected.
pub fn swap_lines(t: &str, sel: Sel, up: bool) -> (String, Sel) {
    let (s, e) = lines_span(t, sel);
    let block = &t[s..e];
    if up {
        if s == 0 {
            return (t.to_string(), sel);
        }
        let (ps, _) = line_bounds(t, s - 1);
        let prev = &t[ps..s - 1];
        let out = format!("{}{}\n{}{}", &t[..ps], block, prev, &t[e..]);
        let d = s - ps;
        (out, (sel.0 - d, sel.1 - d))
    } else {
        if e >= t.len() {
            return (t.to_string(), sel);
        }
        let (_, ne) = line_bounds(t, e + 1);
        let next = &t[e + 1..ne];
        let out = format!("{}{}\n{}{}", &t[..s], next, block, &t[ne..]);
        let d = next.len() + 1;
        (out, (sel.0 + d, sel.1 + d))
    }
}

/// Make the current line a heading of `level` (0 removes it); with
/// `level == None`, toggle between heading 1 and none.
pub fn set_heading(t: &str, sel: Sel, level: Option<usize>) -> (String, Sel) {
    let (ls, le) = line_bounds(t, sel.0);
    let line = &t[ls..le];
    let hashes = line.bytes().take_while(|b| *b == b'#').count();
    let is_heading = hashes > 0 && hashes <= 6 && line[hashes..].starts_with(' ');
    let body = if is_heading { line[hashes..].trim_start() } else { line };
    let level = level.unwrap_or(if is_heading { 0 } else { 1 });
    let prefix = if level == 0 { String::new() } else { format!("{} ", "#".repeat(level)) };
    let out = format!("{}{prefix}{body}{}", &t[..ls], &t[le..]);
    let c = ls + prefix.len() + body.len();
    (out, (c, c))
}

/// Wrap the selection in a block (code, math, callout) on its own lines,
/// leaving the cursor inside.
pub fn insert_block(t: &str, sel: Sel, open: &str, close: &str, line_prefix: &str) -> (String, Sel) {
    let inner = &t[sel.0..sel.1];
    let lead = if sel.0 == 0 || t[..sel.0].ends_with('\n') { "" } else { "\n" };
    let trail = if t[sel.1..].starts_with('\n') || sel.1 == t.len() { "" } else { "\n" };
    let body: String = if line_prefix.is_empty() { inner.to_string() } else { inner.split('\n').map(|l| format!("{line_prefix}{l}")).collect::<Vec<_>>().join("\n") };
    let block = if close.is_empty() { format!("{open}\n{body}") } else { format!("{open}\n{body}\n{close}") };
    let out = format!("{}{lead}{block}{trail}{}", &t[..sel.0], &t[sel.1..]);
    let start = sel.0 + lead.len() + open.len() + 1;
    let c = start + body.len();
    (out, (c, c))
}

/// Insert a horizontal rule on its own line.
pub fn insert_rule(t: &str, sel: Sel) -> (String, Sel) {
    let lead = if sel.0 == 0 || t[..sel.0].ends_with('\n') { "" } else { "\n" };
    let ins = format!("{lead}---\n");
    let out = format!("{}{ins}{}", &t[..sel.0], &t[sel.1..]);
    let c = sel.0 + ins.len();
    (out, (c, c))
}

/// Insert an empty 2×2 table with the cursor in the first cell.
pub fn insert_table(t: &str, sel: Sel) -> (String, Sel) {
    let lead = if sel.0 == 0 || t[..sel.0].ends_with('\n') { "" } else { "\n" };
    let table = "|     |     |\n| --- | --- |\n|     |     |\n";
    let out = format!("{}{lead}{table}{}", &t[..sel.0], &t[sel.1..]);
    let c = sel.0 + lead.len() + 2;
    (out, (c, c))
}

/// Insert the next footnote reference at the cursor and its definition at
/// the end of the note, leaving the cursor in the definition.
pub fn insert_footnote(t: &str, sel: Sel) -> (String, Sel) {
    let mut n = 1;
    while t.contains(&format!("[^{n}]")) {
        n += 1;
    }
    let r = format!("[^{n}]");
    let mut out = format!("{}{r}{}", &t[..sel.0], &t[sel.1..]);
    if !out.ends_with('\n') {
        out.push('\n');
    }
    out.push_str(&format!("\n{r}: "));
    let c = out.len();
    (out, (c, c))
}

/// Remove inline formatting markers inside the selection.
pub fn clear_formatting(t: &str, sel: Sel) -> (String, Sel) {
    let inner = &t[sel.0..sel.1];
    let mut cleaned = inner.to_string();
    for m in ["**", "__", "==", "~~", "*", "_", "`"] {
        cleaned = cleaned.replace(m, "");
    }
    let out = format!("{}{cleaned}{}", &t[..sel.0], &t[sel.1..]);
    (out, (sel.0, sel.0 + cleaned.len()))
}

/// Ensure an `aliases` property and put the cursor where a new alias goes.
pub fn add_alias(t: &str) -> (String, usize) {
    if let Some(r) = links::frontmatter_range(t) {
        let block = &t[r.clone()];
        if let Some(i) = block.lines().scan(0usize, |off, l| {
            let start = *off;
            *off += l.len() + 1;
            Some((start, l))
        })
        .find(|(_, l)| l.trim_start().to_ascii_lowercase().starts_with("aliases:"))
        .map(|(start, l)| r.start + start + l.len())
        {
            let out = format!("{}\n  - {}", &t[..i], &t[i..]);
            return (out, i + 5);
        }
        let close = block.trim_end_matches(['\n', '\r']).rfind('\n').map(|i| i + 1).unwrap_or(0);
        let ins = r.start + close;
        let out = format!("{}aliases:\n  - \n{}", &t[..ins], &t[ins..]);
        return (out, ins + "aliases:\n  - ".len());
    }
    let out = format!("---\naliases:\n  - \n---\n{t}");
    (out, "---\naliases:\n  - ".len())
}

/// Remove the frontmatter block.
pub fn clear_properties(t: &str) -> String {
    match links::frontmatter_range(t) {
        Some(r) => format!("{}{}", &t[..r.start], &t[r.end..]),
        None => t.to_string(),
    }
}

/// The heading whose section contains `pos`.
pub fn heading_at(t: &str, pos: usize) -> Option<String> {
    links::parse(t).headings.iter().rev().find(|h| h.offset <= pos).map(|h| h.text.clone())
}

/// The block id (`^id`) of the paragraph at `pos`, adding one when it has
/// none. Returns the new text and the id.
pub fn ensure_block_id(t: &str, pos: usize, fresh: &str) -> (String, String) {
    // The block ends at the next blank line.
    let mut e = line_bounds(t, pos).1;
    while e < t.len() {
        let (_, ne) = line_bounds(t, e + 1);
        if t[e + 1..ne].trim().is_empty() {
            break;
        }
        e = ne;
    }
    let last_line = &t[line_bounds(t, e.saturating_sub(1).max(line_bounds(t, pos).0)).0..e];
    if let Some(i) = last_line.rfind(" ^") {
        let id = &last_line[i + 2..];
        if !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
            return (t.to_string(), id.to_string());
        }
    }
    (format!("{} ^{fresh}{}", &t[..e], &t[e..]), fresh.to_string())
}

// ---- tables ---------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ColAlign {
    None,
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TableOp {
    RowAfter,
    RowBefore,
    RowCopy,
    RowDelete,
    RowUp,
    RowDown,
    ColAfter,
    ColBefore,
    ColCopy,
    ColDelete,
    ColLeft,
    ColRight,
    Align(ColAlign),
    /// Sort the rows by the column: A to Z, or Z to A.
    Sort(bool),
}

/// A pipe table around a position: header row first, then body rows (the
/// delimiter row is kept apart as `aligns`).
#[derive(Debug)]
struct Table {
    start: usize,
    end: usize,
    rows: Vec<Vec<String>>,
    aligns: Vec<ColAlign>,
    row: usize,
    col: usize,
}

fn split_cells(line: &str) -> Vec<String> {
    let s = line.trim();
    let s = s.strip_prefix('|').unwrap_or(s);
    let s = if s.ends_with('|') && !s.ends_with("\\|") { &s[..s.len() - 1] } else { s };
    let mut cells = vec![];
    let mut cur = String::new();
    let mut code = false;
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' if chars.peek() == Some(&'|') => {
                cur.push_str("\\|");
                chars.next();
            }
            '`' => {
                code = !code;
                cur.push(c);
            }
            '|' if !code => cells.push(std::mem::take(&mut cur).trim().to_string()),
            _ => cur.push(c),
        }
    }
    cells.push(cur.trim().to_string());
    cells
}

fn delimiter_aligns(line: &str) -> Option<Vec<ColAlign>> {
    let cells = split_cells(line);
    cells
        .iter()
        .map(|c| {
            let l = c.starts_with(':');
            let r = c.ends_with(':');
            let dashes = c.trim_matches(':');
            if dashes.is_empty() || !dashes.chars().all(|x| x == '-') {
                return None;
            }
            Some(match (l, r) {
                (true, true) => ColAlign::Center,
                (true, false) => ColAlign::Left,
                (false, true) => ColAlign::Right,
                _ => ColAlign::None,
            })
        })
        .collect()
}

/// Which cell of `line` the byte offset `at` falls in.
fn cell_index(line: &str, at: usize) -> usize {
    let lead = line.trim_start().starts_with('|');
    let mut n: usize = 0;
    let mut code = false;
    let b = line.as_bytes();
    for i in 0..at.min(line.len()) {
        match b[i] {
            b'`' => code = !code,
            b'|' if !code && (i == 0 || b[i - 1] != b'\\') => n += 1,
            _ => {}
        }
    }
    if lead { n.saturating_sub(1) } else { n }
}

fn table_at(t: &str, pos: usize) -> Option<Table> {
    let is_row = |l: &str| l.contains('|') && !l.trim().is_empty();
    let (ls, le) = line_bounds(t, pos);
    if !is_row(&t[ls..le]) {
        return None;
    }
    let mut start = ls;
    while start > 0 {
        let (ps, pe) = line_bounds(t, start - 1);
        if !is_row(&t[ps..pe]) {
            break;
        }
        start = ps;
    }
    let mut end = le;
    while end < t.len() {
        let (ns, ne) = line_bounds(t, end + 1);
        if !is_row(&t[ns..ne]) {
            break;
        }
        end = ne;
    }
    let lines: Vec<&str> = t[start..end].split('\n').collect();
    if lines.len() < 2 {
        return None;
    }
    let aligns = delimiter_aligns(lines[1])?;
    let line_no = t[start..ls].matches('\n').count();
    if line_no == 1 {
        return None;
    }
    let mut rows: Vec<Vec<String>> = lines.iter().enumerate().filter(|(i, _)| *i != 1).map(|(_, l)| split_cells(l)).collect();
    let ncols = rows.iter().map(Vec::len).max().unwrap_or(1).max(aligns.len());
    for r in &mut rows {
        r.resize(ncols, String::new());
    }
    let mut aligns = aligns;
    aligns.resize(ncols, ColAlign::None);
    let row = if line_no == 0 { 0 } else { line_no - 1 };
    let col = cell_index(&t[ls..le], pos - ls).min(ncols - 1);
    Some(Table { start, end, rows, aligns, row, col })
}

/// Lay a table out with padded columns; returns the text and the byte
/// offset (within it) of the start of cell (`row`, `col`).
fn format_table(rows: &[Vec<String>], aligns: &[ColAlign], row: usize, col: usize) -> (String, usize) {
    let w = |s: &str| s.chars().count();
    let widths: Vec<usize> = (0..aligns.len()).map(|c| rows.iter().map(|r| w(&r[c])).max().unwrap_or(0).max(3)).collect();
    let mut out = String::new();
    let mut at = 0;
    let line = |out: &mut String, cells: &[String], mark: Option<usize>, at: &mut usize| {
        out.push('|');
        for (c, cell) in cells.iter().enumerate() {
            let pad = widths[c] - w(cell);
            let (l, r) = match aligns[c] {
                ColAlign::Right => (pad, 0),
                ColAlign::Center => (pad / 2, pad - pad / 2),
                _ => (0, pad),
            };
            out.push(' ');
            out.push_str(&" ".repeat(l));
            if mark == Some(c) {
                *at = out.len();
            }
            out.push_str(cell);
            out.push_str(&" ".repeat(r));
            out.push_str(" |");
        }
    };
    for (i, r) in rows.iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        line(&mut out, r, (i == row).then_some(col), &mut at);
        if i == 0 {
            out.push_str("\n|");
            for (c, a) in aligns.iter().enumerate() {
                let n = widths[c];
                let d = match a {
                    ColAlign::None => "-".repeat(n),
                    ColAlign::Left => format!(":{}", "-".repeat(n - 1)),
                    ColAlign::Right => format!("{}:", "-".repeat(n - 1)),
                    ColAlign::Center => format!(":{}:", "-".repeat(n - 2)),
                };
                out.push(' ');
                out.push_str(&d);
                out.push_str(" |");
            }
        }
    }
    (out, at)
}

/// The table `raw` starts with: its rows (header first), alignments, and
/// how much of `raw` it takes.
pub fn table_rows(raw: &str) -> Option<(Vec<Vec<String>>, Vec<ColAlign>, usize)> {
    let t = table_at(raw, 0)?;
    Some((t.rows, t.aligns, t.end))
}

/// A table's source, its columns lined up.
pub fn table_source(rows: &[Vec<String>], aligns: &[ColAlign]) -> String {
    format_table(rows, aligns, 0, 0).0
}

/// The cell at a position: its table's start, row and column.
pub fn cell_at(t: &str, pos: usize) -> Option<(usize, usize, usize)> {
    table_at(t, pos).map(|x| (x.start, x.row, x.col))
}

/// Where a cell of the table `raw` starts with is.
pub fn cell_start(raw: &str, row: usize, col: usize) -> usize {
    let line_no = if row == 0 { 0 } else { row + 1 };
    let mut at = 0;
    for (i, line) in raw.split('\n').enumerate() {
        if i == line_no {
            let lead = usize::from(line.trim_start().starts_with('|'));
            let hit = (0..=line.len()).find(|&b| line.is_char_boundary(b) && (b > 0 || lead == 0) && cell_index(line, b) == col && (lead == 0 || line[..b].contains('|')));
            let b = hit.unwrap_or(line.len());
            return at + b + usize::from(line[b..].starts_with(' ') && line[b..].len() > 1);
        }
        at += line.len() + 1;
    }
    raw.len()
}

/// Apply a table command to the table under the cursor. `None` when the
/// cursor is not in a table or the operation does not apply.
pub fn table_op(t: &str, sel: Sel, op: TableOp) -> Option<(String, Sel)> {
    let Table { start, end, mut rows, mut aligns, mut row, mut col } = table_at(t, sel.0)?;
    let ncols = aligns.len();
    let blank = vec![String::new(); ncols];
    match op {
        TableOp::RowAfter => {
            rows.insert(row + 1, blank);
            row += 1;
        }
        TableOp::RowBefore => {
            if row == 0 {
                return None;
            }
            rows.insert(row, blank);
        }
        TableOp::RowCopy => {
            if row == 0 {
                return None;
            }
            rows.insert(row + 1, rows[row].clone());
            row += 1;
        }
        TableOp::RowDelete => {
            if row == 0 {
                return None;
            }
            rows.remove(row);
            row = row.min(rows.len() - 1);
        }
        TableOp::RowUp => {
            if row <= 1 {
                return None;
            }
            rows.swap(row, row - 1);
            row -= 1;
        }
        TableOp::RowDown => {
            if row == 0 || row + 1 >= rows.len() {
                return None;
            }
            rows.swap(row, row + 1);
            row += 1;
        }
        TableOp::ColAfter | TableOp::ColBefore | TableOp::ColCopy => {
            let at = if op == TableOp::ColBefore { col } else { col + 1 };
            for r in &mut rows {
                let v = if op == TableOp::ColCopy { r[col].clone() } else { String::new() };
                r.insert(at, v);
            }
            aligns.insert(at, if op == TableOp::ColCopy { aligns[col] } else { ColAlign::None });
            col = at;
        }
        TableOp::ColDelete => {
            if ncols == 1 {
                return None;
            }
            for r in &mut rows {
                r.remove(col);
            }
            aligns.remove(col);
            col = col.min(ncols - 2);
        }
        TableOp::ColLeft | TableOp::ColRight => {
            let other = if op == TableOp::ColLeft { col.checked_sub(1)? } else { col + 1 };
            if other >= ncols {
                return None;
            }
            for r in &mut rows {
                r.swap(col, other);
            }
            aligns.swap(col, other);
            col = other;
        }
        TableOp::Align(a) => aligns[col] = a,
        TableOp::Sort(down) => {
            let mut body = rows.split_off(1);
            // Numbers by value, before text; empty cells last.
            let key = |r: &Vec<String>| {
                let s = r[col].trim();
                let n = s.parse::<f64>().ok();
                (if s.is_empty() { 2 } else if n.is_some() { 0 } else { 1 }, n.unwrap_or(0.0), s.to_lowercase())
            };
            body.sort_by(|a, b| {
                let (x, y) = (key(a), key(b));
                let empty = (x.0 == 2).cmp(&(y.0 == 2));
                let by = x.0.cmp(&y.0).then(x.1.total_cmp(&y.1)).then(x.2.cmp(&y.2));
                empty.then(if down { by.reverse() } else { by })
            });
            rows.extend(body);
        }
    }
    let (table, at) = format_table(&rows, &aligns, row, col);
    let out = format!("{}{}{}", &t[..start], table, &t[end..]);
    let c = start + at;
    Some((out, (c, c)))
}

// ---- folding --------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FoldKind {
    Heading,
    Indent,
    Properties,
}

/// A foldable region: its header is line `line`; folding hides
/// `from..to` (from the end of the header line to the end of the last
/// line it covers, so the line break after it stays).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct FoldRegion {
    pub line: usize,
    pub from: usize,
    pub to: usize,
    pub kind: FoldKind,
    /// How many other regions contain this one.
    pub depth: usize,
}

fn indent_width(l: &str) -> usize {
    l.chars().take_while(|c| *c == ' ' || *c == '\t').map(|c| if c == '\t' { 4 } else { 1 }).sum()
}

/// Foldable regions of a note, by header line. Headings fold up to the
/// next heading of the same or a higher level; with `indent`, lines fold
/// the more-indented lines below them; frontmatter folds to its fence.
pub fn fold_regions(t: &str, heading: bool, indent: bool) -> Vec<FoldRegion> {
    // (start, end, text) per line.
    let mut lines: Vec<(usize, usize)> = vec![];
    let mut s = 0;
    for l in t.split('\n') {
        lines.push((s, s + l.len()));
        s += l.len() + 1;
    }
    let text = |i: usize| &t[lines[i].0..lines[i].1];
    let blank = |i: usize| text(i).trim().is_empty();
    // Lines inside fenced code (fence lines included) and frontmatter.
    let mut skip = vec![false; lines.len()];
    let mut out = vec![];
    let mut first = 0;
    if let Some(r) = links::frontmatter_range(t) {
        let last = lines.iter().position(|(a, b)| r.end <= *b + 1 && r.end > *a).unwrap_or(0).max(1);
        let last = if text(last).trim() == "---" || text(last).trim() == "..." { last } else { last.saturating_sub(1) };
        for v in skip.iter_mut().take(last + 1) {
            *v = true;
        }
        out.push(FoldRegion { line: 0, from: lines[0].1, to: lines[last].1, kind: FoldKind::Properties, depth: 0 });
        first = last + 1;
    }
    let mut fence: Option<&str> = None;
    #[allow(clippy::needless_range_loop)]
    for i in first..lines.len() {
        let tl = text(i).trim_start();
        match fence {
            Some(f) => {
                skip[i] = true;
                if tl.starts_with(f) && tl.trim_start_matches(f.chars().next().unwrap()).trim().is_empty() {
                    fence = None;
                }
            }
            None => {
                for f in ["```", "~~~"] {
                    if tl.starts_with(f) {
                        let n = tl.chars().take_while(|c| *c == f.chars().next().unwrap()).count();
                        fence = Some(&tl[..n]);
                        skip[i] = true;
                    }
                }
            }
        }
    }
    let level = |i: usize| -> Option<usize> {
        if skip[i] {
            return None;
        }
        let l = text(i);
        let n = l.bytes().take_while(|b| *b == b'#').count();
        ((1..=6).contains(&n) && (l.len() == n || l.as_bytes()[n] == b' ')).then_some(n)
    };
    let mut regions = vec![];
    if heading {
        for i in first..lines.len() {
            let Some(n) = level(i) else { continue };
            let mut j = i + 1;
            while j < lines.len() && level(j).is_none_or(|m| m > n) {
                j += 1;
            }
            let mut last = j - 1;
            while last > i && blank(last) {
                last -= 1;
            }
            if last > i {
                regions.push(FoldRegion { line: i, from: lines[i].1, to: lines[last].1, kind: FoldKind::Heading, depth: 0 });
            }
        }
    }
    if indent {
        for i in first..lines.len() {
            if skip[i] || blank(i) || level(i).is_some() {
                continue;
            }
            let w = indent_width(text(i));
            let mut last = i;
            let mut j = i + 1;
            while j < lines.len() && (blank(j) || indent_width(text(j)) > w) && level(j).is_none() {
                if !blank(j) {
                    last = j;
                }
                j += 1;
            }
            if last > i {
                regions.push(FoldRegion { line: i, from: lines[i].1, to: lines[last].1, kind: FoldKind::Indent, depth: 0 });
            }
        }
    }
    let spans: Vec<(usize, usize)> = regions.iter().map(|r| (r.from, r.to)).collect();
    for r in &mut regions {
        r.depth = spans.iter().filter(|(a, b)| *a < r.from && r.from <= *b).count();
    }
    out.extend(regions);
    out.sort_by_key(|r| r.line);
    out
}

/// Byte ranges hidden by the folded header lines (nested folds merged).
pub fn hidden_ranges(regions: &[FoldRegion], folded: &std::collections::BTreeSet<usize>) -> Vec<std::ops::Range<usize>> {
    let mut v: Vec<std::ops::Range<usize>> = regions.iter().filter(|r| folded.contains(&r.line)).map(|r| r.from..r.to).collect();
    v.sort_by_key(|r| r.start);
    let mut out: Vec<std::ops::Range<usize>> = vec![];
    for r in v {
        match out.last_mut() {
            Some(l) if r.start <= l.end => l.end = l.end.max(r.end),
            _ => out.push(r),
        }
    }
    out
}

/// Keep folded line numbers in step with an edit from `old` to `new`:
/// lines after the edited line move by the change in line count, and
/// folds on lines the edit removed are dropped.
pub fn shift_folds(old: &str, new: &str, folded: &mut std::collections::BTreeSet<usize>) {
    if folded.is_empty() || old == new {
        return;
    }
    let p = old.bytes().zip(new.bytes()).take_while(|(a, b)| a == b).count();
    let max_s = old.len().min(new.len()) - p;
    let s = old.bytes().rev().zip(new.bytes().rev()).take(max_s).take_while(|(a, b)| a == b).count();
    let edit_line = old[..p].matches('\n').count();
    let removed = old[p..old.len() - s].matches('\n').count();
    let added = new[p..new.len() - s].matches('\n').count();
    let shifted: std::collections::BTreeSet<usize> = folded
        .iter()
        .filter_map(|&l| {
            if l <= edit_line {
                Some(l)
            } else if l <= edit_line + removed {
                None
            } else {
                Some(l + added - removed)
            }
        })
        .collect();
    *folded = shifted;
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FoldCmd {
    /// Fold or unfold the region at (or around) the cursor.
    Toggle,
    All,
    None,
    /// Fold the deepest visible unfolded level.
    More,
    /// Unfold the outermost folds.
    Less,
    Properties,
}

/// Apply a fold command to the set of folded header lines.
pub fn fold_command(cmd: FoldCmd, regions: &[FoldRegion], folded: &mut std::collections::BTreeSet<usize>, t: &str, pos: usize) {
    let hidden_by = |r: &FoldRegion, folded: &std::collections::BTreeSet<usize>| regions.iter().any(|a| a.line != r.line && folded.contains(&a.line) && a.from < r.from && r.from <= a.to);
    match cmd {
        FoldCmd::Toggle => {
            let line = t[..pos.min(t.len())].matches('\n').count();
            let target = regions.iter().find(|r| r.line == line).or_else(|| regions.iter().filter(|r| r.from < pos && pos <= r.to).max_by_key(|r| r.depth));
            if let Some(r) = target
                && !folded.remove(&r.line)
            {
                folded.insert(r.line);
            }
        }
        FoldCmd::All => folded.extend(regions.iter().map(|r| r.line)),
        FoldCmd::None => folded.clear(),
        FoldCmd::More => {
            let open: Vec<&FoldRegion> = regions.iter().filter(|r| !folded.contains(&r.line) && !hidden_by(r, folded)).collect();
            if let Some(d) = open.iter().map(|r| r.depth).max() {
                let lines: Vec<usize> = open.iter().filter(|r| r.depth == d).map(|r| r.line).collect();
                folded.extend(lines);
            }
        }
        FoldCmd::Less => {
            let outer: Vec<usize> = regions.iter().filter(|r| folded.contains(&r.line) && !hidden_by(r, folded)).map(|r| r.line).collect();
            for l in outer {
                folded.remove(&l);
            }
        }
        FoldCmd::Properties => {
            if let Some(r) = regions.iter().find(|r| r.kind == FoldKind::Properties)
                && !folded.remove(&r.line)
            {
                folded.insert(r.line);
            }
        }
    }
}

// ---- multiple cursors -------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MultiOp {
    /// Type at every cursor. With one piece per cursor (a paste with as
    /// many lines as cursors), each cursor gets its own piece.
    Insert(Vec<String>),
    Backspace,
    Delete,
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
}

/// Where the character before `p` starts. An emoji of several parts (👩‍🚀),
/// or a letter and its accents, is one character.
pub fn prev_char(t: &str, p: usize) -> usize {
    match t[..p].chars().next_back() {
        None => 0,
        Some(c) if c.is_ascii() => p - 1,
        Some(c) => {
            let (ls, _) = line_bounds(t, p);
            t[ls..p].graphemes(true).next_back().map_or(p - c.len_utf8(), |g| p - g.len())
        }
    }
}

/// Where the character at `p` ends.
pub fn next_char(t: &str, p: usize) -> usize {
    match t.as_bytes().get(p..) {
        None | Some([]) => p,
        Some([a, rest @ ..]) if a.is_ascii() && rest.first().is_none_or(u8::is_ascii) => p + 1,
        _ => t[p..].graphemes(true).next().map_or(p, |g| p + g.len()),
    }
}

/// The character `p` is inside of, between its parts.
pub fn char_around(t: &str, p: usize) -> Option<std::ops::Range<usize>> {
    if t.as_bytes().get(p).is_none_or(u8::is_ascii) {
        return None;
    }
    let (ls, le) = line_bounds(t, p);
    let (at, g) = t[ls..le].grapheme_indices(true).take_while(|(i, _)| ls + i < p).last()?;
    let end = ls + at + g.len();
    (p < end).then_some(ls + at..end)
}

/// The position `dy` lines away at the same character column (clamped).
pub fn vertical(t: &str, p: usize, dy: isize) -> Option<usize> {
    let (ls, _) = line_bounds(t, p);
    let col = t[ls..p].chars().count();
    let mut s = ls;
    if dy < 0 {
        for _ in 0..-dy {
            if s == 0 {
                return None;
            }
            s = line_bounds(t, s - 1).0;
        }
    } else {
        for _ in 0..dy {
            let e = line_bounds(t, s).1;
            if e >= t.len() {
                return None;
            }
            s = e + 1;
        }
    }
    let e = line_bounds(t, s).1;
    Some(t[s..e].char_indices().nth(col).map(|(i, _)| s + i).unwrap_or(e))
}

/// Apply an edit at every cursor. Returns the new text and the cursors in
/// the same order as given (cursors that end up together are merged, so
/// the list can get shorter; the first stays first).
pub fn multi_edit(t: &str, sels: &[Sel], op: &MultiOp) -> (String, Vec<Sel>) {
    if !matches!(op, MultiOp::Insert(_) | MultiOp::Backspace | MultiOp::Delete) {
        return (t.to_string(), multi_move(t, sels, op, false));
    }
    let sels: Vec<Sel> = sels.iter().map(|&(a, b)| (a.min(b), a.max(b))).collect();
    let sels = &sels[..];
    let mut order: Vec<usize> = (0..sels.len()).collect();
    order.sort_by_key(|&i| sels[i].0);
    let mut out_sels = vec![(0, 0); sels.len()];
    let text = {
        let mut out = String::with_capacity(t.len() + 16);
        let mut last = 0;
        for (k, &i) in order.iter().enumerate() {
            let (mut a, mut b) = sels[i];
            if a == b {
                match op {
                    MultiOp::Backspace => a = prev_char(t, a),
                    MultiOp::Delete => b = next_char(t, b),
                    _ => {}
                }
            }
            // Overlapping ranges (cursors next to each other) shrink.
            a = a.max(last);
            b = b.max(a);
            out.push_str(&t[last..a]);
            if let MultiOp::Insert(pieces) = op {
                let piece = if pieces.len() == sels.len() { &pieces[k] } else { &pieces[0] };
                out.push_str(piece);
            }
            let c = out.len();
            out_sels[i] = (c, c);
            last = b;
        }
        out.push_str(&t[last..]);
        out
    };
    // Merge cursors that landed on the same spot, keeping the first.
    let mut merged: Vec<Sel> = vec![];
    for s in out_sels {
        if !merged.contains(&s) {
            merged.push(s);
        }
    }
    (text, merged)
}

/// Move every cursor; selections are `(anchor, head)`. With `extend` the
/// heads move and the anchors stay (Shift+arrows), otherwise selections
/// collapse as a single editor's do. Merges cursors that coincide.
pub fn multi_move(t: &str, sels: &[Sel], op: &MultiOp, extend: bool) -> Vec<Sel> {
    let mut out: Vec<Sel> = vec![];
    for &(anchor, head) in sels {
        let (lo, hi) = (anchor.min(head), anchor.max(head));
        let from = if extend { head } else { match op {
            MultiOp::Left | MultiOp::Up | MultiOp::Home => lo,
            _ => hi,
        } };
        let p = match op {
            MultiOp::Left if !extend && lo != hi => lo,
            MultiOp::Right if !extend && lo != hi => hi,
            MultiOp::Left => prev_char(t, from),
            MultiOp::Right => next_char(t, from),
            MultiOp::Up => vertical(t, from, -1).unwrap_or(0),
            MultiOp::Down => vertical(t, from, 1).unwrap_or(t.len()),
            MultiOp::Home => line_bounds(t, from).0,
            MultiOp::End => line_bounds(t, from).1,
            _ => from,
        };
        let s = if extend { (anchor, p) } else { (p, p) };
        if !out.contains(&s) {
            out.push(s);
        }
    }
    out
}

/// The selected text of every cursor, in document order, one per line
/// (what copying with several cursors puts on the clipboard).
pub fn multi_copy(t: &str, sels: &[Sel]) -> String {
    let mut v: Vec<Sel> = sels.iter().map(|&(a, b)| (a.min(b), a.max(b))).filter(|(a, b)| a != b).collect();
    v.sort();
    v.iter().map(|&(a, b)| &t[a..b]).collect::<Vec<_>>().join("\n")
}

/// A footnote of a note: its label, where it is defined, its text and the
/// lines that refer to it.
#[derive(Debug, Clone, PartialEq)]
pub struct Footnote {
    pub label: String,
    /// Line of the `[^label]: …` definition, if any.
    pub def_line: Option<usize>,
    pub text: String,
    /// Lines with a `[^label]` reference (inline `^[…]` notes get their own entry).
    pub ref_lines: Vec<usize>,
}

/// Footnotes in order of first reference (then unreferenced definitions),
/// as the footnotes view lists them. Code blocks are skipped.
pub fn footnotes(t: &str) -> Vec<Footnote> {
    let mut out: Vec<Footnote> = vec![];
    let mut fence: Option<&str> = None;
    let mut defs: Vec<(String, usize, String)> = vec![];
    let lines: Vec<&str> = t.split('\n').collect();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        let trimmed = line.trim_start();
        if let Some(f) = fence {
            if trimmed.starts_with(f) {
                fence = None;
            }
            i += 1;
            continue;
        }
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            fence = Some(&trimmed[..3]);
            i += 1;
            continue;
        }
        // Definition: `[^label]: text`, continued by indented lines.
        if let Some(rest) = line.strip_prefix("[^")
            && let Some(end) = rest.find("]:")
            && end > 0
            && !rest[..end].contains(char::is_whitespace)
        {
            let label = rest[..end].to_string();
            let mut text = rest[end + 2..].trim().to_string();
            let start = i;
            while i + 1 < lines.len() && (lines[i + 1].starts_with("    ") || lines[i + 1].starts_with('\t')) {
                i += 1;
                text.push('\n');
                text.push_str(lines[i].trim());
            }
            defs.push((label, start, text));
            i += 1;
            continue;
        }
        // References and inline notes; skip inline code.
        let b = line.as_bytes();
        let mut j = 0;
        let mut in_code = false;
        while j < b.len() {
            match b[j] {
                b'`' => in_code = !in_code,
                b'[' if !in_code && b.get(j + 1) == Some(&b'^') => {
                    if let Some(e) = line[j + 2..].find(']') {
                        let label = &line[j + 2..j + 2 + e];
                        if !label.is_empty() && !label.contains(char::is_whitespace) {
                            match out.iter_mut().find(|f| f.label == label) {
                                Some(f) => {
                                    if !f.ref_lines.contains(&i) {
                                        f.ref_lines.push(i);
                                    }
                                }
                                None => out.push(Footnote { label: label.to_string(), def_line: None, text: String::new(), ref_lines: vec![i] }),
                            }
                            j += 2 + e;
                        }
                    }
                }
                b'^' if !in_code && b.get(j + 1) == Some(&b'[') => {
                    let mut depth = 0;
                    let mut end = None;
                    for (k, c) in line[j + 1..].char_indices() {
                        match c {
                            '[' => depth += 1,
                            ']' => {
                                depth -= 1;
                                if depth == 0 {
                                    end = Some(j + 1 + k);
                                    break;
                                }
                            }
                            _ => {}
                        }
                    }
                    if let Some(e) = end {
                        out.push(Footnote { label: String::new(), def_line: None, text: line[j + 2..e].to_string(), ref_lines: vec![i] });
                        j = e;
                    }
                }
                _ => {}
            }
            j += 1;
        }
        i += 1;
    }
    for (label, line, text) in defs {
        match out.iter_mut().find(|f| f.label == label && f.def_line.is_none()) {
            Some(f) => {
                f.def_line = Some(line);
                f.text = text;
            }
            None => out.push(Footnote { label, def_line: Some(line), text, ref_lines: vec![] }),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_emoji_of_several_parts_is_one_character() {
        let t = "a👩\u{200d}🚀b\né\u{301}🇺🇦🇺🇦";
        let one = 1..1 + "👩\u{200d}🚀".len();
        assert_eq!(next_char(t, 0), 1);
        assert_eq!(next_char(t, one.start), one.end);
        assert_eq!(prev_char(t, one.end), one.start);
        assert_eq!(char_around(t, one.start), None);
        assert_eq!(char_around(t, one.end), None);
        assert_eq!(char_around(t, 1 + "👩".len()), Some(one));
        // Two flags are two characters.
        assert_eq!(t.len() - prev_char(t, t.len()), "🇺🇦".len());
        assert_eq!(char_around(t, t.len() - "🇦".len()), Some(t.len() - 8..t.len()));
    }

    #[test]
    fn web_addresses_end() {
        let u = |t: &str| t[..url_len(t)].to_string();
        assert_eq!(u("https://a.org/x."), "https://a.org/x");
        assert_eq!(u("http://a.org/w_(x) y"), "http://a.org/w_(x)");
        assert_eq!(u("http://a.org) y"), "http://a.org");
        assert_eq!(u("https://a.org>"), "https://a.org");
        assert_eq!(u("https://"), "");
        assert_eq!(u("http"), "");
    }

    #[test]
    fn wrap_toggles() {
        assert_eq!(toggle_wrap("a word b", (2, 6), "**"), ("a **word** b".into(), (4, 8)));
        assert_eq!(toggle_wrap("a **word** b", (4, 8), "**"), ("a word b".into(), (2, 6)));
        assert_eq!(toggle_wrap("a **word** b", (2, 10), "**"), ("a word b".into(), (2, 6)));
        // empty selection inside a word wraps the word, cursor stays on the same char
        assert_eq!(toggle_wrap("a word b", (4, 4), "*"), ("a *word* b".into(), (5, 5)));
        assert_eq!(toggle_wrap("a *word* b", (5, 5), "*"), ("a word b".into(), (4, 4)));
        // empty selection on whitespace inserts markers
        assert_eq!(toggle_wrap("a  b", (2, 2), "=="), ("a ==== b".into(), (4, 4)));
    }

    #[test]
    fn checklist() {
        assert_eq!(toggle_checklist("task", (2, 2)), ("- [ ] task".into(), (8, 8)));
        assert_eq!(toggle_checklist("  - item", (5, 5)), ("  - [ ] item".into(), (9, 9)));
        assert_eq!(toggle_checklist("- [ ] x", (6, 6)).0, "- [x] x");
        assert_eq!(toggle_checklist("- [x] x", (6, 6)).0, "- [ ] x");
        assert_eq!(toggle_checklist("a\nb", (2, 2)).0, "a\n- [ ] b");
    }

    #[test]
    fn delete_line() {
        assert_eq!(delete_lines("a\nb\nc", (2, 2)), ("a\nc".into(), (2, 2)));
        assert_eq!(delete_lines("a\nb", (2, 2)), ("a".into(), (0, 0)));
        assert_eq!(delete_lines("only", (1, 1)), ("".into(), (0, 0)));
    }

    #[test]
    fn comments() {
        assert_eq!(toggle_comment("hello", (1, 1)).0, "%% hello %%");
        assert_eq!(toggle_comment("%% hello %%", (5, 5)).0, "hello");
        assert_eq!(toggle_comment("a b c", (2, 3)), ("a %% b %% c".into(), (5, 6)));
    }

    #[test]
    fn link_completion() {
        let t = "see [[No";
        assert_eq!(link_query_at(t, t.len()), Some((4, "No".into())));
        assert_eq!(link_query_at("[[a]] b", 7), None);
        assert_eq!(complete_link("x [[No]] y", 2, 6, "Note"), ("x [[Note]] y".into(), 10));
        assert_eq!(complete_link("x [[No", 2, 6, "Note"), ("x [[Note]]".into(), 10));
    }

    #[test]
    fn link_and_url_lookup() {
        let t = "a [[Target|x]] b https://ex.com/p c";
        let p = links::parse(t);
        assert_eq!(link_at(&p, 5).unwrap().path, "Target");
        assert!(link_at(&p, 0).is_none());
        assert_eq!(url_at(t, 20).as_deref(), Some("https://ex.com/p"));
        assert_eq!(url_at(t, 0), None);
    }

    #[test]
    fn properties() {
        assert_eq!(add_property("body"), ("---\n\n---\nbody".into(), 4));
        assert_eq!(add_property("---\na: 1\n---\nbody"), ("---\na: 1\n\n---\nbody".into(), 9));
    }

    #[test]
    fn find_replace() {
        assert_eq!(find_next("aXa xa", "xa", 0, false), Some((1, 3)));
        assert_eq!(find_next("aXa xa", "xa", 2, false), Some((4, 6)));
        assert_eq!(find_next("aXa xa", "xa", 5, false), Some((1, 3)));
        assert_eq!(find_next("aXa xa", "xa", 4, true), Some((1, 3)));
        assert_eq!(count_matches("aXa xa", "xa"), 2);
        assert_eq!(replace_all("aXa xa", "xa", "Q"), ("aQ Q".into(), 2));
    }

    #[test]
    fn tasks_and_lists() {
        assert_eq!(toggle_task_at("- [ ] x", 2).as_deref(), Some("- [x] x"));
        assert_eq!(toggle_task_at("- [x] x", 2).as_deref(), Some("- [ ] x"));
        assert_eq!(toggle_task_at("- x", 0), None);
        assert_eq!(list_continuation("- a", 3), Some((3, "\n- ".into())));
        assert_eq!(list_continuation("  9. a", 6), Some((6, "\n  10. ".into())));
        assert_eq!(list_continuation("- [x] done", 10), Some((10, "\n- [ ] ".into())));
        assert_eq!(list_continuation("- ", 2), Some((0, "".into())));
        assert_eq!(list_continuation("plain", 5), None);
    }

    #[test]
    fn index_conversion() {
        let s = "aé日b";
        assert_eq!(char_to_byte(s, 2), 3);
        assert_eq!(byte_to_char(s, 6), 3);
        assert_eq!(char_to_byte(s, 99), s.len());
    }

    #[test]
    fn toggles_list_and_quote_lines() {
        let t = "a\nb\nc";
        let (o, sel) = toggle_lines(t, (0, 3), LineKind::Bullet);
        assert_eq!(o, "- a\n- b\nc");
        assert_eq!(sel, (0, 7));
        let (o, _) = toggle_lines(&o, (0, 7), LineKind::Bullet);
        assert_eq!(o, "a\nb\nc");
        let (o, _) = toggle_lines("- a\n- [ ] b", (0, 11), LineKind::Numbered);
        assert_eq!(o, "1. a\n2. b");
        let (o, _) = toggle_lines("  x", (0, 0), LineKind::Quote);
        assert_eq!(o, "  > x");
        let (o, _) = cycle_list_checklist("x", (0, 0));
        assert_eq!(o, "- x");
        let (o, _) = cycle_list_checklist(&o, (0, 0));
        assert_eq!(o, "- [ ] x");
        let (o, _) = cycle_list_checklist(&o, (0, 0));
        assert_eq!(o, "x");
    }

    #[test]
    fn moves_and_indents_lines() {
        let t = "one\ntwo\nthree";
        let (o, sel) = swap_lines(t, (5, 5), true);
        assert_eq!((o.as_str(), sel), ("two\none\nthree", (1, 1)));
        let (o, sel) = swap_lines(t, (5, 5), false);
        assert_eq!((o.as_str(), sel), ("one\nthree\ntwo", (11, 11)));
        assert_eq!(swap_lines(t, (0, 0), true).0, t);
        assert_eq!(swap_lines(t, (9, 9), false).0, t);
        let (o, _) = indent_lines("- a\n- b", (0, 7), "\t", false);
        assert_eq!(o, "\t- a\n\t- b");
        assert_eq!(indent_lines(&o, (0, o.len()), "\t", true).0, "- a\n- b");
        assert_eq!(indent_lines("    - a", (0, 0), "\t", true).0, "- a");
        // The cursor and the selection stay on their text.
        assert_eq!(indent_lines("ab\ncd", (4, 4), "\t", false), ("ab\n\tcd".into(), (5, 5)));
        assert_eq!(indent_lines("ab\ncd", (1, 4), "  ", false), ("  ab\n  cd".into(), (3, 8)));
        assert_eq!(indent_lines("ab\ncd", (0, 3), "\t", false), ("\tab\ncd".into(), (1, 4)));
        assert_eq!(indent_lines("    ab", (1, 5), "\t", true), ("ab".into(), (0, 1)));
    }

    #[test]
    fn headings_and_blocks() {
        assert_eq!(set_heading("## Title", (3, 3), Some(4)).0, "#### Title");
        assert_eq!(set_heading("Title", (0, 0), None).0, "# Title");
        assert_eq!(set_heading("# Title", (0, 0), None).0, "Title");
        let (o, sel) = insert_block("x code y", (2, 6), "```", "```", "");
        assert_eq!(o, "x \n```\ncode\n```\n y");
        assert_eq!(&o[..sel.0], "x \n```\ncode");
        let (o, _) = insert_block("a\nb", (0, 3), "> [!note]", "", "> ");
        assert_eq!(o, "> [!note]\n> a\n> b");
        assert_eq!(insert_rule("ab", (1, 1)).0, "a\n---\nb");
        let (o, sel) = insert_table("", (0, 0));
        assert!(o.starts_with("|     |     |\n| --- | --- |") && sel == (2, 2));
        let (o, sel) = insert_footnote("A[^1] b", (7, 7));
        assert_eq!(o, "A[^1] b[^2]\n\n[^2]: ");
        assert_eq!(sel.0, o.len());
        assert_eq!(clear_formatting("**a** _b_ `c`", (0, 13)).0, "a b c");
    }

    #[test]
    fn properties_and_block_ids() {
        let (o, c) = add_alias("Body");
        assert_eq!(o, "---\naliases:\n  - \n---\nBody");
        assert_eq!(&o[..c], "---\naliases:\n  - ");
        let (o2, c2) = add_alias("---\naliases:\n  - A\n---\nx");
        assert_eq!(o2, "---\naliases:\n  - \n  - A\n---\nx");
        assert_eq!(&o2[c2 - 4..c2], "  - ");
        let (o3, _) = add_alias("---\ntags: x\n---\n");
        assert_eq!(o3, "---\ntags: x\naliases:\n  - \n---\n");
        assert_eq!(clear_properties("---\na: 1\n---\nText"), "Text");
        assert_eq!(heading_at("# A\nx\n## B\ny", 11), Some("B".into()));
        let (t, id) = ensure_block_id("p1 line\nmore\n\nnext", 2, "abc123");
        assert_eq!((t.as_str(), id.as_str()), ("p1 line\nmore ^abc123\n\nnext", "abc123"));
        let (t2, id2) = ensure_block_id(&t, 0, "zzz");
        assert_eq!((t2, id2), (t, "abc123".to_string()));
    }

    #[test]
    fn table_rows_columns_and_alignment() {
        let t = "Intro\n\n| A | B |\n|---|---|\n| 1 | two |\n| 3 | four |\n\nAfter";
        let at = t.find("two").unwrap();
        let (o, sel) = table_op(t, (at, at), TableOp::RowAfter).unwrap();
        assert_eq!(o, "Intro\n\n| A   | B    |\n| --- | ---- |\n| 1   | two  |\n|     |      |\n| 3   | four |\n\nAfter");
        // The cursor lands in the new row's cell.
        assert_eq!(&o[sel.0 - 2..sel.0], "| ");
        assert_eq!(o[..sel.0].matches('\n').count(), 5);
        let (o, _) = table_op(t, (at, at), TableOp::ColBefore).unwrap();
        assert!(o.contains("| A   |     | B    |"), "{o}");
        let (o, _) = table_op(t, (at, at), TableOp::Align(ColAlign::Center)).unwrap();
        assert!(o.contains("| --- | :--: |") && o.contains("| 3   | four |") && o.contains("| 1   | two  |"), "{o}");
        let (o, _) = table_op(t, (at, at), TableOp::Align(ColAlign::Right)).unwrap();
        assert!(o.contains("|  two |"), "{o}");
        let (o, _) = table_op(t, (at, at), TableOp::RowDown).unwrap();
        assert!(o.find("four").unwrap() < o.find("two").unwrap());
        assert!(table_op(t, (at, at), TableOp::ColRight).is_none());
        let (o, _) = table_op(t, (at, at), TableOp::ColLeft).unwrap();
        assert!(o.contains("| B    | A   |") && o.contains("| two  | 1   |"), "{o}");
        let (o, _) = table_op(t, (at, at), TableOp::ColDelete).unwrap();
        assert!(o.contains("| A   |\n| --- |\n| 1   |"), "{o}");
        let (o, _) = table_op(t, (at, at), TableOp::RowDelete).unwrap();
        assert!(!o.contains("two") && o.contains("four"));
        let (o, _) = table_op(t, (at, at), TableOp::RowCopy).unwrap();
        assert_eq!(o.matches("two").count(), 2);
        // Header rows cannot be deleted or moved; outside tables nothing happens.
        let h = t.find("| A").unwrap() + 2;
        assert!(table_op(t, (h, h), TableOp::RowDelete).is_none());
        assert!(table_op(t, (0, 0), TableOp::RowAfter).is_none());
        // Escaped pipes and code spans stay in their cell.
        let t2 = "| a \\| b | `x|y` |\n|:--|--:|\n| c | d |";
        let (o, _) = table_op(t2, (0, 0), TableOp::ColAfter).unwrap();
        assert!(o.starts_with("| a \\| b |     | `x|y` |\n| :----- | --- | ----: |"), "{o}");
    }

    #[test]
    fn fold_regions_for_headings_lists_and_properties() {
        let t = "---\na: 1\n---\n# A\ntext\n- item\n  - child\n  - child 2\n\n## B\nb text\n```\n# not heading\n```\n# C\nc";
        let r = fold_regions(t, true, true);
        let by_line = |l: usize| r.iter().find(|x| x.line == l).copied().unwrap();
        let p = by_line(0);
        assert_eq!((p.kind, &t[p.from..p.to]), (FoldKind::Properties, "\na: 1\n---"));
        let a = by_line(3);
        assert_eq!(a.kind, FoldKind::Heading);
        assert!(t[a.from..a.to].ends_with("```") && !t[a.from..a.to].contains("# C"));
        let item = by_line(5);
        assert_eq!((&t[item.from..item.to], item.depth), ("\n  - child\n  - child 2", 1));
        let b = by_line(9);
        assert_eq!((b.depth, &t[b.from..b.to]), (1, "\nb text\n```\n# not heading\n```"));
        assert!(r.iter().all(|x| x.line != 12), "headings in code are not foldable");
        let c = by_line(14);
        assert_eq!((c.depth, &t[c.from..c.to]), (0, "\nc"));
        // Turning indent folding off leaves headings and properties.
        assert!(fold_regions(t, true, false).iter().all(|x| x.kind != FoldKind::Indent));
        // Trailing blank lines stay visible.
        let t2 = "# A\nx\n\n\n# B";
        let a2 = fold_regions(t2, true, true)[0];
        assert_eq!(&t2[a2.from..a2.to], "\nx");
        // Nested folds merge into one hidden range.
        let folded: std::collections::BTreeSet<usize> = [3, 5].into();
        assert_eq!(hidden_ranges(&r, &folded), vec![a.from..a.to]);
    }

    #[test]
    fn folds_follow_edits() {
        let mut f: std::collections::BTreeSet<usize> = [1, 4].into();
        shift_folds("a\nb\nc\nd\ne", "a\nb\nNEW\nc\nd\ne", &mut f);
        assert_eq!(f, [1, 5].into());
        shift_folds("a\nb\nNEW\nc\nd\ne", "a\nb\nd\ne", &mut f);
        assert_eq!(f, [1, 3].into());
        // A fold on a deleted line goes away.
        let mut f: std::collections::BTreeSet<usize> = [2].into();
        shift_folds("a\nb\nc\nd", "a\nd", &mut f);
        assert!(f.is_empty());
    }

    #[test]
    fn fold_commands() {
        let t = "# A\n## A1\nx\n## A2\ny\n# B\nz";
        let r = fold_regions(t, true, true);
        let mut f = std::collections::BTreeSet::new();
        // Toggle from inside a section folds the innermost region around it.
        fold_command(FoldCmd::Toggle, &r, &mut f, t, t.find('x').unwrap());
        assert_eq!(f, [1].into());
        fold_command(FoldCmd::Toggle, &r, &mut f, t, t.find('x').unwrap());
        assert!(f.is_empty());
        fold_command(FoldCmd::More, &r, &mut f, t, 0);
        assert_eq!(f, [1, 3].into());
        fold_command(FoldCmd::More, &r, &mut f, t, 0);
        assert_eq!(f, [0, 1, 3, 5].into());
        fold_command(FoldCmd::Less, &r, &mut f, t, 0);
        assert_eq!(f, [1, 3].into());
        fold_command(FoldCmd::None, &r, &mut f, t, 0);
        fold_command(FoldCmd::All, &r, &mut f, t, 0);
        assert_eq!(f.len(), 4);
        let t2 = "---\na: 1\n---\nbody";
        let mut f = std::collections::BTreeSet::new();
        fold_command(FoldCmd::Properties, &fold_regions(t2, true, true), &mut f, t2, 0);
        assert_eq!(f, [0].into());
    }

    #[test]
    fn edits_at_many_cursors() {
        let t = "one\ntwo\nthree";
        let cur = [(3, 3), (7, 7), (13, 13)];
        let (o, c) = multi_edit(t, &cur, &MultiOp::Insert(vec!["!".into()]));
        assert_eq!((o.as_str(), c.as_slice()), ("one!\ntwo!\nthree!", &[(4, 4), (9, 9), (16, 16)][..]));
        let (o, c) = multi_edit(&o, &c, &MultiOp::Backspace);
        assert_eq!((o.as_str(), c.as_slice()), (t, &cur[..]));
        // A paste with one line per cursor spreads out.
        let (o, _) = multi_edit(t, &cur, &MultiOp::Insert(vec!["1".into(), "2".into(), "3".into()]));
        assert_eq!(o, "one1\ntwo2\nthree3");
        // The first cursor keeps its place in the list even when not topmost.
        let (_, c) = multi_edit(t, &[(7, 7), (3, 3)], &MultiOp::Insert(vec!["x".into()]));
        assert_eq!(c, vec![(9, 9), (4, 4)]);
        let (o, c) = multi_edit(t, &[(0, 0), (4, 4)], &MultiOp::Delete);
        assert_eq!((o.as_str(), c), ("ne\nwo\nthree", vec![(0, 0), (3, 3)]));
        // Moves; cursors that meet merge.
        let (_, c) = multi_edit(t, &[(1, 1), (5, 5)], &MultiOp::Down);
        assert_eq!(c, vec![(5, 5), (9, 9)]);
        let (_, c) = multi_edit(t, &[(1, 1), (2, 2)], &MultiOp::Home);
        assert_eq!(c, vec![(0, 0)]);
        let (_, c) = multi_edit(t, &[(0, 0), (4, 4)], &MultiOp::End);
        assert_eq!(c, vec![(3, 3), (7, 7)]);
        let (_, c) = multi_edit(t, &[(13, 13)], &MultiOp::Up);
        assert_eq!(c, vec![(7, 7)]);
        assert_eq!(vertical(t, 1, -1), None);
        // Adjacent backspaces do not overlap.
        let (o, _) = multi_edit("ab", &[(1, 1), (2, 2)], &MultiOp::Backspace);
        assert_eq!(o, "");
    }

    #[test]
    fn footnotes_in_reference_order() {
        let t = "Intro[^b] and[^a].\nInline^[quick [note]] here.\n```\n[^c]\n```\n\n[^a]: First def\n    continued\n[^b]: Second\n[^z]: Unused";
        let f = footnotes(t);
        let labels: Vec<&str> = f.iter().map(|f| f.label.as_str()).collect();
        assert_eq!(labels, ["b", "a", "", "z"]);
        assert_eq!(f[0].text, "Second");
        assert_eq!(f[0].def_line, Some(8));
        assert_eq!(f[1].text, "First def\ncontinued");
        assert_eq!(f[2].text, "quick [note]");
        assert_eq!(f[2].ref_lines, [1]);
        assert!(f[3].ref_lines.is_empty());
    }

    #[test]
    fn slash_queries() {
        assert_eq!(slash_query_at("/bo", 3), Some((0, "bo".into())));
        assert_eq!(slash_query_at("a\nsee /tab", 10), Some((6, "tab".into())));
        assert_eq!(slash_query_at("a/b", 3), None);
        assert_eq!(slash_query_at("/bold now", 9), None);
        assert_eq!(slash_query_at("x /", 3), Some((2, String::new())));
    }

    #[test]
    fn slides_split_at_rules() {
        let t = "---\ntitle: x\n---\n# One\n\n---\n# Two\n```\n---\n```\n---\n\n---\nThree";
        let v = slides(t);
        let texts: Vec<&str> = v.iter().map(|(_, s)| s.trim()).collect();
        assert_eq!(texts, ["# One", "# Two\n```\n---\n```", "Three"]);
        assert_eq!(v[0].0, 3);
        assert_eq!(v[1].0, 6);
    }

    #[test]
    fn multi_cursor_selections() {
        let t = "abc\ndef\nghi";
        // Shift+Right twice from three carets selects two chars each.
        let mut s = vec![(0, 0), (4, 4), (8, 8)];
        s = multi_move(t, &s, &MultiOp::Right, true);
        s = multi_move(t, &s, &MultiOp::Right, true);
        assert_eq!(s, [(0, 2), (4, 6), (8, 10)]);
        assert_eq!(multi_copy(t, &s), "ab\nde\ngh");
        // Typing replaces each selection.
        let (t2, s2) = multi_edit(t, &s, &MultiOp::Insert(vec!["X".into()]));
        assert_eq!(t2, "Xc\nXf\nXi");
        assert_eq!(s2, [(1, 1), (4, 4), (7, 7)]);
        // Backward selections (head before anchor) work the same.
        let (t3, _) = multi_edit(t, &[(2, 0), (6, 4)], &MultiOp::Backspace);
        assert_eq!(t3, "c\nf\nghi");
        // Plain Left collapses to the start; Shift+Home extends to line start.
        assert_eq!(multi_move(t, &[(0, 2), (6, 4)], &MultiOp::Left, false), [(0, 0), (4, 4)]);
        assert_eq!(multi_move(t, &[(6, 6)], &MultiOp::Home, true), [(6, 4)]);
    }
}