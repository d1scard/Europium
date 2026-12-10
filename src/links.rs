//! Markdown note parsing: links, embeds, tags, headings and frontmatter.
//!
//! Block structure (code blocks, inline code, link syntax) comes from
//! pulldown-cmark, so links inside code are left alone.

use pulldown_cmark::{Event, LinkType, Options, Parser, Tag, TagEnd};
use serde_yaml_ng::Value as Yaml;
use std::ops::Range;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkKind {
    Wiki,
    Markdown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkRef {
    pub kind: LinkKind,
    pub embed: bool,
    /// Byte range of the whole link syntax, including `!` for embeds.
    pub range: Range<usize>,
    /// Byte range of the link *path* in the source (before `#subpath`).
    /// For markdown links this is the raw (possibly percent-encoded) text.
    pub path_range: Range<usize>,
    /// Decoded link path (`Note` in `[[Note#H|alias]]`).
    pub path: String,
    /// Subpath including the leading `#`, or empty.
    pub subpath: String,
    /// Alias / link text if present.
    pub display: Option<String>,
    pub in_frontmatter: bool,
}

impl LinkRef {
    /// Text shown for the link in reading view.
    pub fn display_text(&self) -> String {
        if let Some(d) = &self.display
            && !d.is_empty()
        {
            return d.clone();
        }
        let mut s = self.path.clone();
        if !self.subpath.is_empty() {
            let sub = self.subpath.trim_start_matches('#').replace('#', " > ");
            if s.is_empty() {
                s = sub;
            } else {
                s = format!("{s} > {sub}");
            }
        }
        s
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TagRef {
    /// Tag including the leading `#`.
    pub tag: String,
    pub range: Range<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Heading {
    pub level: u8,
    pub text: String,
    /// The same as written, with its markup.
    pub raw: String,
    pub offset: usize,
}

/// What links to a heading are matched by: its text without punctuation,
/// whatever its case.
pub fn heading_key(s: &str) -> String {
    let s: String = s.chars().map(|c| if "!\"#$%&()*+,.:;<=>?@^`{|}~/[]\\".contains(c) { ' ' } else { c }).collect();
    s.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

/// A heading's text as links to it are written.
pub fn heading_linktext(s: &str) -> String {
    let s = s.replace("%%", " ").replace("[[", " ").replace("]]", " ").replace([':', '#', '|', '^', '\\'], " ");
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Which heading `#Heading` or `#Heading#Below it` is about.
pub fn find_heading(list: &[Heading], subpath: &str) -> Option<usize> {
    let want: Vec<String> = subpath.split('#').filter(|s| !s.is_empty()).map(heading_key).collect();
    let find = |key: &dyn Fn(&Heading) -> String| {
        let (mut n, mut level) = (0, 0);
        for (i, h) in list.iter().enumerate() {
            if h.level > level && want.get(n).is_some_and(|w| *w == key(h)) {
                n += 1;
                level = h.level;
                if n == want.len() {
                    return Some(i);
                }
            }
        }
        None
    };
    find(&|h| heading_key(&h.raw)).or_else(|| find(&|h| heading_key(&h.text)))
}

/// Where the block `id` starts.
pub fn find_block(text: &str, id: &str) -> Option<usize> {
    let mut at = 0;
    for l in text.split_inclusive('\n') {
        if let Some(i) = l.trim_end().rfind('^')
            && l.trim_end()[i + 1..].eq_ignore_ascii_case(id)
        {
            return Some(at);
        }
        at += l.len();
    }
    None
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PropValue {
    Text(String),
    List(Vec<String>),
    /// Anything these can't hold (nested properties): shown as JSON, and
    /// never edited here.
    Other(String),
}

impl PropValue {
    pub fn items(&self) -> Vec<String> {
        match self {
            PropValue::Text(s) if s.is_empty() => vec![],
            PropValue::Text(s) => vec![s.clone()],
            PropValue::List(v) => v.clone(),
            PropValue::Other(s) => vec![s.clone()],
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Frontmatter {
    /// Byte range of the whole block including both `---` fences.
    pub range: Range<usize>,
    pub props: Vec<(String, PropValue)>,
    /// The same, with their types.
    pub yaml: Vec<(String, Yaml)>,
    /// Whether the YAML could be read.
    pub valid: bool,
}

impl Frontmatter {
    pub fn get(&self, key: &str) -> Option<&PropValue> {
        self.props.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v)
    }
}

#[derive(Debug, Clone, Default)]
pub struct ParsedNote {
    pub links: Vec<LinkRef>,
    pub tags: Vec<TagRef>,
    pub headings: Vec<Heading>,
    pub frontmatter: Option<Frontmatter>,
    /// Tags from the `tags` property, with `#` prepended.
    pub frontmatter_tags: Vec<String>,
    pub aliases: Vec<String>,
    /// Byte offset where the body (after frontmatter) starts.
    pub body_start: usize,
}

impl ParsedNote {
    pub fn all_tags(&self) -> Vec<String> {
        let mut v: Vec<String> = self.frontmatter_tags.clone();
        v.extend(self.tags.iter().map(|t| t.tag.clone()));
        v
    }
}

/// A link's path, and the place in it (from the first `#` on).
pub fn split_subpath(linktext: &str) -> (&str, &str) {
    linktext.split_at(linktext.find('#').unwrap_or(linktext.len()))
}

/// What is between `[[` and `]]`: the path, the place in it, and the text to
/// show, if any. In a table the bar before that text is written `\\|`.
pub fn split_wikilink_inner(inner: &str) -> (String, String, Option<String>) {
    let (target, shown) = match inner.split_once('|') {
        Some((target, shown)) => (target.strip_suffix('\\').unwrap_or(target), Some(shown.to_string())),
        None => (inner, None),
    };
    let (path, place) = split_subpath(target.trim());
    (path.to_string(), place.to_string(), shown)
}

/// Decode `%XX` escapes; invalid sequences are kept verbatim.
pub fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            let h = std::str::from_utf8(&b[i + 1..i + 3]).ok();
            if let Some(v) = h.and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| s.to_string())
}

/// Encode a vault path for use inside a markdown link URL.
pub fn percent_encode_path(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            ' ' => out.push_str("%20"),
            '(' => out.push_str("%28"),
            ')' => out.push_str("%29"),
            '<' => out.push_str("%3C"),
            '>' => out.push_str("%3E"),
            '%' => out.push_str("%25"),
            '#' => out.push_str("%23"),
            '^' => out.push_str("%5E"),
            '[' => out.push_str("%5B"),
            ']' => out.push_str("%5D"),
            '|' => out.push_str("%7C"),
            _ => out.push(c),
        }
    }
    out
}

/// True for URLs with a scheme (`https:`, `mailto:`, `obsidian:` ...).
pub fn is_external_url(url: &str) -> bool {
    let mut chars = url.char_indices();
    match chars.next() {
        Some((_, c)) if c.is_ascii_alphabetic() => {}
        _ => return false,
    }
    for (i, c) in chars {
        if c == ':' {
            // A single letter before ':' is a Windows drive, not a scheme.
            return i > 1;
        }
        if !(c.is_ascii_alphanumeric() || c == '+' || c == '-' || c == '.') {
            return false;
        }
    }
    false
}

/// Whether a tag can have `c` in it: letters, numbers, `_`, `-`, `/`, and
/// from beyond ASCII anything that isn't punctuation or a space.
pub fn is_tag_char(c: char) -> bool {
    if c.is_ascii() {
        return c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '/');
    }
    // The blocks General Punctuation and Supplemental Punctuation.
    let punctuation = matches!(c, '\u{2000}'..='\u{206f}' | '\u{2e00}'..='\u{2e7f}');
    !punctuation && !c.is_whitespace() && !c.is_control()
}

/// Find the frontmatter block: the file must start with a `---` line and the
/// block ends at the next line that is exactly `---`.
pub fn frontmatter_range(text: &str) -> Option<Range<usize>> {
    let first_end = text.find('\n')?;
    if text[..first_end].trim_end_matches('\r') != "---" {
        return None;
    }
    let mut pos = first_end + 1;
    while pos <= text.len() {
        let line_end = text[pos..].find('\n').map(|i| pos + i).unwrap_or(text.len());
        let line = text[pos..line_end].trim_end_matches('\r');
        if line == "---" {
            let end = if line_end < text.len() { line_end + 1 } else { line_end };
            return Some(0..end);
        }
        if line_end >= text.len() {
            break;
        }
        pos = line_end + 1;
    }
    None
}

/// The YAML between the `---` lines of a frontmatter block at `r`.
pub fn frontmatter_inner(text: &str, r: &Range<usize>) -> Range<usize> {
    let start = text[r.clone()].find('\n').map_or(r.end, |i| r.start + i + 1);
    let closing = text[..r.end].trim_end_matches(['\n', '\r']);
    start..closing.rfind('\n').map_or(start, |i| i + 1).max(start)
}

/// A property's value as text: `None` for lists and nested values.
pub fn yaml_scalar(v: &Yaml) -> Option<String> {
    Some(match v {
        Yaml::Null => String::new(),
        Yaml::Bool(b) => b.to_string(),
        Yaml::Number(n) => n.to_string(),
        Yaml::String(s) => s.clone(),
        Yaml::Tagged(t) => return yaml_scalar(&t.value),
        _ => return None,
    })
}

pub fn yaml_prop(v: &Yaml) -> PropValue {
    if let Some(s) = yaml_scalar(v) {
        return PropValue::Text(s);
    }
    if let Yaml::Sequence(l) = v
        && let Some(items) = l.iter().map(yaml_scalar).collect::<Option<Vec<String>>>()
    {
        return PropValue::List(items);
    }
    PropValue::Other(serde_json::to_string(v).unwrap_or_default())
}

/// The properties in a frontmatter block's YAML; `None` when it is not
/// valid (the note then has no properties, and the block is only text).
pub fn parse_yaml(yaml: &str) -> Option<Vec<(String, Yaml)>> {
    match serde_yaml_ng::from_str::<Yaml>(yaml).ok()? {
        Yaml::Null => Some(vec![]),
        Yaml::Mapping(m) => m.into_iter().map(|(k, v)| Some((yaml_scalar(&k)?, v))).collect(),
        _ => None,
    }
}

/// Note properties from YAML, empty when it is not valid.
pub fn parse_frontmatter_props(yaml: &str) -> Vec<(String, PropValue)> {
    parse_yaml(yaml).unwrap_or_default().iter().map(|(k, v)| (k.clone(), yaml_prop(v))).collect()
}

/// `tags` and `aliases`: one text, or the texts in a list.
fn yaml_texts(props: &[(String, Yaml)], key: &str) -> Vec<String> {
    match props.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v) {
        Some(Yaml::String(s)) => vec![s.trim().to_string()],
        Some(Yaml::Sequence(l)) => l.iter().filter_map(Yaml::as_str).map(|s| s.trim().to_string()).collect(),
        _ => vec![],
    }
}

/// Does `v` hold `[[`...`]]` as text (rather than as nested lists)?
fn yaml_has_link(v: &Yaml) -> bool {
    match v {
        Yaml::String(s) => s.contains("[["),
        Yaml::Sequence(l) => l.iter().any(yaml_has_link),
        Yaml::Mapping(m) => m.values().any(yaml_has_link),
        _ => false,
    }
}

/// Scan `[[...]]` wikilinks in a plain text region (used for frontmatter,
/// where the markdown parser does not run).
fn scan_wikilinks(text: &str, base: usize, out: &mut Vec<LinkRef>) {
    let mut i = 0;
    while let Some(off) = text[i..].find("[[") {
        let start = i + off;
        let Some(close) = text[start + 2..].find("]]") else { break };
        let inner_start = start + 2;
        let inner_end = inner_start + close;
        let inner = &text[inner_start..inner_end];
        if inner.contains('\n') || inner.contains("[[") {
            i = start + 2;
            continue;
        }
        let embed = start > 0 && text.as_bytes()[start - 1] == b'!';
        let lstart = if embed { start - 1 } else { start };
        out.push(make_wikilink(text, inner_start, inner_end, base, lstart..inner_end + 2, embed, true));
        i = inner_end + 2;
    }
}

fn make_wikilink(text: &str, inner_start: usize, inner_end: usize, base: usize, range: Range<usize>, embed: bool, in_frontmatter: bool) -> LinkRef {
    let inner = &text[inner_start..inner_end];
    let (path, subpath, display) = split_wikilink_inner(inner);
    // Locate the trimmed path inside `inner` for in-place rewriting.
    let lead = inner.len() - inner.trim_start().len();
    let p_start = inner_start + lead;
    let p_end = p_start + path.len();
    LinkRef {
        kind: LinkKind::Wiki,
        embed,
        range: base + range.start..base + range.end,
        path_range: base + p_start..base + p_end,
        path,
        subpath,
        display,
        in_frontmatter,
    }
}

/// `text` with `%% comments %%` (outside code) blanked out, keeping byte
/// offsets and line breaks, as the reading view hides them.
pub fn strip_comments(text: &str) -> String {
    if !text.contains("%%") {
        return text.to_string();
    }
    let mut code: Vec<Range<usize>> = Vec::new();
    let mut start: Option<usize> = None;
    for (ev, r) in Parser::new_ext(text, markdown_options()).into_offset_iter() {
        match ev {
            Event::Start(Tag::CodeBlock(_)) => start = Some(r.start),
            Event::End(TagEnd::CodeBlock) => {
                if let Some(s) = start.take() {
                    code.push(s..r.end);
                }
            }
            Event::Code(_) | Event::InlineMath(_) | Event::DisplayMath(_) => code.push(r.clone()),
            _ => {}
        }
    }
    let mut out = text.to_string();
    for r in comment_ranges(text, &code).iter().rev() {
        out = blank_range(&out, r);
    }
    out
}

/// Byte ranges of `%% comments %%` outside code.
fn comment_ranges(text: &str, code: &[Range<usize>]) -> Vec<Range<usize>> {
    let in_code = |p: usize| code.iter().any(|r| r.contains(&p));
    let mut out = Vec::new();
    let mut i = 0;
    let mut open: Option<usize> = None;
    while let Some(off) = text[i..].find("%%") {
        let p = i + off;
        i = p + 2;
        if in_code(p) {
            continue;
        }
        match open {
            None => open = Some(p),
            Some(s) => {
                out.push(s..p + 2);
                open = None;
            }
        }
    }
    if let Some(s) = open {
        out.push(s..text.len());
    }
    out
}

fn markdown_options() -> Options {
    Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_WIKILINKS
        | Options::ENABLE_MATH
}

pub fn parser_options() -> Options {
    markdown_options()
}

/// Replace the frontmatter with spaces (keeping newlines) so byte offsets
/// in the markdown pass match the original text.
pub fn blank_range(text: &str, r: &Range<usize>) -> String {
    let mut s = String::with_capacity(text.len());
    s.push_str(&text[..r.start]);
    for c in text[r.clone()].chars() {
        if c == '\n' || c == '\r' {
            s.push(c);
        } else {
            for _ in 0..c.len_utf8() {
                s.push(' ');
            }
        }
    }
    s.push_str(&text[r.end..]);
    s
}

/// Parse the markdown-link remainder after `](`: returns the raw URL range
/// relative to `rest`.
fn markdown_url_range(rest: &str) -> Option<Range<usize>> {
    let lead = rest.len() - rest.trim_start().len();
    let r = &rest[lead..];
    if let Some(stripped) = r.strip_prefix('<') {
        let end = stripped.find('>')?;
        return Some(lead + 1..lead + 1 + end);
    }
    let mut depth = 0i32;
    for (i, c) in r.char_indices() {
        match c {
            '(' => depth += 1,
            ')' if depth == 0 => return Some(lead..lead + i),
            ')' => depth -= 1,
            c if c.is_whitespace() => return Some(lead..lead + i),
            _ => {}
        }
    }
    Some(lead..lead + r.len())
}

pub fn parse(text: &str) -> ParsedNote {
    let mut note = ParsedNote::default();
    let fm_range = frontmatter_range(text);
    let owned;
    let md_text: &str = if let Some(r) = &fm_range {
        let inner = frontmatter_inner(text, r);
        let yaml = &text[inner.clone()];
        let parsed = parse_yaml(yaml);
        let valid = parsed.is_some();
        let values = parsed.unwrap_or_default();
        let props: Vec<(String, PropValue)> = values.iter().map(|(k, v)| (k.clone(), yaml_prop(v))).collect();
        for t in yaml_texts(&values, "tags") {
            let t = t.trim_start_matches('#');
            if !t.is_empty() && t.chars().all(is_tag_char) && !t.bytes().all(|b| b.is_ascii_digit()) {
                note.frontmatter_tags.push(format!("#{t}"));
            }
        }
        note.aliases = yaml_texts(&values, "aliases").into_iter().filter(|s| !s.is_empty()).collect();
        if values.iter().any(|(_, v)| yaml_has_link(v)) {
            scan_wikilinks(yaml, inner.start, &mut note.links);
        }
        note.frontmatter = Some(Frontmatter { range: r.clone(), props, yaml: values, valid });
        note.body_start = r.end;
        owned = blank_range(text, r);
        &owned
    } else {
        text
    };

    let events: Vec<(Event, Range<usize>)> = Parser::new_ext(md_text, markdown_options()).into_offset_iter().collect();

    let mut code: Vec<Range<usize>> = Vec::new();
    let mut code_block_start: Option<usize> = None;
    for (ev, r) in &events {
        match ev {
            Event::Start(Tag::CodeBlock(_)) => code_block_start = Some(r.start),
            Event::End(TagEnd::CodeBlock) => {
                if let Some(s) = code_block_start.take() {
                    code.push(s..r.end);
                }
            }
            Event::Code(_) | Event::InlineMath(_) | Event::DisplayMath(_) => code.push(r.clone()),
            _ => {}
        }
    }
    let comments = comment_ranges(md_text, &code);
    let in_comment = |p: usize| comments.iter().any(|r| r.contains(&p));

    let mut heading: Option<(u8, Range<usize>, String)> = None;
    let mut in_code_block = false;
    let mut in_wikilink = false;
    let mut run: Option<Range<usize>> = None;
    for (ev, r) in &events {
        match ev {
            Event::Start(Tag::CodeBlock(_)) => in_code_block = true,
            Event::End(TagEnd::CodeBlock) => in_code_block = false,
            Event::End(TagEnd::Link | TagEnd::Image) => in_wikilink = false,
            Event::Start(Tag::Heading { level, .. }) => {
                heading = Some((*level as u8, r.clone(), String::new()));
            }
            Event::End(TagEnd::Heading(_)) => {
                if let Some((level, at, t)) = heading.take()
                    && !in_comment(at.start)
                {
                    let raw = md_text[at.clone()].lines().next().unwrap_or("");
                    let raw = crate::composer::heading_of(raw).map_or(raw.trim(), |h| h.1);
                    note.headings.push(Heading { level, text: t.trim().to_string(), raw: raw.to_string(), offset: at.start });
                }
            }
            Event::Text(t) | Event::Code(t) => {
                if let Some((_, _, h)) = heading.as_mut() {
                    h.push_str(t);
                }
                if matches!(ev, Event::Text(_)) && !in_code_block && !in_wikilink {
                    // Text comes in pieces; a tag may run over several.
                    match &mut run {
                        Some(t) if t.end == r.start => t.end = r.end,
                        _ => {
                            if let Some(t) = run.replace(r.clone()) {
                                scan_tags(md_text, t, &mut note.tags);
                            }
                        }
                    }
                }
            }
            Event::Start(Tag::Link { link_type, dest_url, .. }) | Event::Start(Tag::Image { link_type, dest_url, .. }) => {
                let is_image = matches!(ev, Event::Start(Tag::Image { .. }));
                in_wikilink = matches!(link_type, LinkType::WikiLink { .. });
                match link_type {
                    LinkType::WikiLink { .. } => {
                        let raw = &md_text[r.clone()];
                        let Some(open) = raw.find("[[") else { continue };
                        let Some(close) = raw.rfind("]]") else { continue };
                        if close < open + 2 {
                            continue;
                        }
                        let embed = is_image || raw[..open].ends_with('!') || (r.start > 0 && md_text.as_bytes()[r.start - 1] == b'!' && open == 0);
                        let lstart = if embed && open == 0 && !raw.starts_with('!') { r.start - 1 } else { r.start };
                        let inner_start = r.start + open + 2;
                        let inner_end = r.start + close;
                        if md_text[inner_start..inner_end].contains('\n') {
                            continue;
                        }
                        note.links.push(make_wikilink(md_text, inner_start, inner_end, 0, lstart..r.start + close + 2, embed, false));
                    }
                    LinkType::Inline => {
                        let url = dest_url.to_string();
                        if is_external_url(&url) || url.is_empty() {
                            continue;
                        }
                        let raw = &md_text[r.clone()];
                        let Some(sep) = raw.rfind("](") else { continue };
                        let rest = &raw[sep + 2..];
                        let Some(ur) = markdown_url_range(rest) else { continue };
                        let url_start = r.start + sep + 2 + ur.start;
                        let url_raw = &md_text[url_start..r.start + sep + 2 + ur.end];
                        let hash = url_raw.find('#').unwrap_or(url_raw.len());
                        let decoded = percent_decode(url_raw);
                        let (p, s) = split_subpath(&decoded);
                        let text_part = &raw[if is_image { 2 } else { 1 }..sep];
                        note.links.push(LinkRef {
                            kind: LinkKind::Markdown,
                            embed: is_image,
                            range: r.clone(),
                            path_range: url_start..url_start + hash,
                            path: p.to_string(),
                            subpath: s.to_string(),
                            display: Some(text_part.to_string()),
                            in_frontmatter: false,
                        });
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
    if let Some(t) = run {
        scan_tags(md_text, t, &mut note.tags);
    }
    note
}

/// Tags in a run of plain text. One starts after a space, right after
/// another tag, or where markup ends (`**#tag**`, `==#tag==`, `[#tag]`).
fn scan_tags(text: &str, r: Range<usize>, out: &mut Vec<TagRef>) {
    let seg = &text[r.clone()];
    let mut tag_end = usize::MAX;
    for (i, c) in seg.char_indices() {
        if c != '#' {
            continue;
        }
        let abs = r.start + i;
        let before = &text[..abs];
        let opens = match before.chars().next_back() {
            None => true,
            Some('\\') => false,
            Some(c) => i == 0 || abs == tag_end || c.is_whitespace() || c == '[' || before.ends_with("==") || before.ends_with("%%"),
        };
        if !opens {
            continue;
        }
        let rest = &seg[i + 1..];
        let len: usize = rest.chars().take_while(|c| is_tag_char(*c)).map(char::len_utf8).sum();
        let body = &rest[..len];
        if body.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        tag_end = abs + 1 + len;
        out.push(TagRef { tag: format!("#{body}"), range: abs..tag_end });
    }
}

/// Byte offset -> 0-based line number.
pub fn line_of(text: &str, offset: usize) -> usize {
    text[..offset.min(text.len())].bytes().filter(|b| *b == b'\n').count()
}

/// The full line containing `offset`.
pub fn line_text(text: &str, offset: usize) -> &str {
    let o = offset.min(text.len());
    let s = text[..o].rfind('\n').map(|i| i + 1).unwrap_or(0);
    let e = text[o..].find('\n').map(|i| o + i).unwrap_or(text.len());
    text[s..e].trim_end_matches('\r')
}

/// Words and characters in a note, without its properties. Chinese and
/// Japanese aren't written with spaces, so there each character is a word.
pub fn count_words_chars(text: &str) -> (usize, usize) {
    let body = &text[frontmatter_range(text).map_or(0, |r| r.end)..];
    let own_word = |c: char| matches!(c, '\u{3041}'..='\u{30ff}' | '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}' | '\u{f900}'..='\u{faff}' | '\u{20000}'..='\u{323af}');
    let mut words = 0;
    let mut inside = false;
    let mut chars = body.chars().peekable();
    let mut last = ' ';
    while let Some(c) = chars.next() {
        // 1,000.5 is one.
        let in_number = matches!(c, '.' | ',') && last.is_ascii_digit() && chars.peek().is_some_and(char::is_ascii_digit);
        let part = c.is_alphanumeric() || matches!(c, '-' | '\'' | '\u{2019}') || in_number;
        if own_word(c) {
            words += 1;
            inside = false;
        } else {
            words += usize::from(part && !inside);
            inside = part;
        }
        last = c;
    }
    (words, body.chars().count())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(n: &ParsedNote) -> Vec<(String, String, Option<String>, bool)> {
        n.links.iter().map(|l| (l.path.clone(), l.subpath.clone(), l.display.clone(), l.embed)).collect()
    }

    #[test]
    fn word_count() {
        // Frontmatter excluded; markup splits words; numbers keep separators.
        assert_eq!(count_words_chars("---\ntags: [a]\n---\nHello [[World|big world]] v1 1,000.5 x.y"), (8, 40));
        assert_eq!(count_words_chars("don't re-use"), (2, 12));
        assert_eq!(count_words_chars("日本語"), (3, 3));
        assert_eq!(count_words_chars(""), (0, 0));
    }

    #[test]
    fn wikilinks_basic() {
        let t = "See [[Note]], [[Folder/Other#Head|alias]] and ![[img.png]].";
        let n = parse(t);
        assert_eq!(
            paths(&n),
            vec![
                ("Note".into(), "".into(), None, false),
                ("Folder/Other".into(), "#Head".into(), Some("alias".into()), false),
                ("img.png".into(), "".into(), None, true),
            ]
        );
        for l in &n.links {
            assert_eq!(&t[l.path_range.clone()], l.path);
        }
        assert_eq!(&t[n.links[2].range.clone()], "![[img.png]]");
        assert_eq!(&t[n.links[0].range.clone()], "[[Note]]");
    }

    #[test]
    fn markdown_links() {
        let t = "[a](My%20Note.md) [b](<Other Note.md#x>) [web](https://x.y) ![i](pic.png)";
        let n = parse(t);
        assert_eq!(
            paths(&n),
            vec![
                ("My Note.md".into(), "".into(), Some("a".into()), false),
                ("Other Note.md".into(), "#x".into(), Some("b".into()), false),
                ("pic.png".into(), "".into(), Some("i".into()), true),
            ]
        );
        assert_eq!(&t[n.links[0].path_range.clone()], "My%20Note.md");
        assert_eq!(&t[n.links[1].path_range.clone()], "Other Note.md");
    }

    #[test]
    fn code_and_comments_excluded() {
        let t = "```\n[[InCode]] #nottag\n```\n`[[Inline]]` %% [[Hidden]] #x %% [[Real]] #yes";
        let stripped = strip_comments(t);
        assert_eq!(stripped.len(), t.len());
        assert!(!stripped.contains("Hidden") && stripped.contains("[[Real]]") && stripped.contains("`[[Inline]]`"));
        let n = parse(t);
        // What is in a comment is hidden, but still counts.
        assert_eq!(n.links.iter().map(|l| l.path.as_str()).collect::<Vec<_>>(), vec!["Hidden", "Real"]);
        assert_eq!(n.tags.iter().map(|t| t.tag.as_str()).collect::<Vec<_>>(), vec!["#x", "#yes"]);
    }

    #[test]
    fn tags() {
        let t = "#start a#no #123 #1a #tag/nested-x_y, #日本 (#paren";
        let n = parse(t);
        let v: Vec<&str> = n.tags.iter().map(|t| t.tag.as_str()).collect();
        assert_eq!(v, vec!["#start", "#1a", "#tag/nested-x_y", "#日本"]);
    }

    #[test]
    fn tags_next_to_markup() {
        for (t, want) in [
            ("_#a_", "#a"), ("*#a*", "#a"), ("**#a**", "#a"), ("==#a==", "#a"), ("~~#a~~", "#a"), ("(#a)", ""), ("[#a]", "#a"), ("[#a](x)", "#a"),
            ("x #a#b", "#a#b"), ("#a_", "#a_"), ("#_a", "#_a"), ("#a_b_", "#a_b_"), ("\"#a\"", ""), ("-#a", ""), ("> #a", "#a"), ("%%#a%%", "#a"),
            ("<b>#a</b>", "#a"), ("[[x|#a]]", ""), ("\\#a", ""), ("`x`#a", "#a"), ("[[x]]#a", "#a"), ("#a[[x]]", "#a"), ("^[#a]", "#a"), ("a#b", ""),
            ("| #a |\n|---|\n| #b |", "#a#b"), ("https://x.y/#z", ""), ("&#39; x", ""), ("#12 #1a", "#1a"),
        ] {
            assert_eq!(parse(t).tags.iter().map(|t| t.tag.as_str()).collect::<String>(), want, "{t}");
        }
    }

    #[test]
    fn frontmatter_yaml() {
        let p = |y: &str| parse(&format!("---\n{y}\n---\nx"));
        let n = p("tags: [2024, true, \"a b\", a/b, \"#c\"]\naliases: X, Y\nauthor:\n  name: Ann\nm: [[1, 2]]\nq: \"say \\\"hi\\\"\"\nl: [\"x, y\", z]");
        assert_eq!(n.frontmatter_tags, vec!["#a/b", "#c"]);
        assert_eq!(n.aliases, vec!["X, Y"]);
        let f = n.frontmatter.unwrap();
        assert_eq!(f.get("author"), Some(&PropValue::Other("{\"name\":\"Ann\"}".into())));
        assert_eq!(f.get("q"), Some(&PropValue::Text("say \"hi\"".into())));
        assert_eq!(f.get("l"), Some(&PropValue::List(vec!["x, y".into(), "z".into()])));
        assert!(n.links.is_empty());
        let bad = p("a: b: c\ntags: [x]").frontmatter.unwrap();
        assert!(!bad.valid && bad.props.is_empty());
    }

    #[test]
    fn heading_links() {
        let t = "# A\n## *Some* `code`: x\n# B\n## Same\n# C\n## Same\ntext\n\npara ^id1\n";
        let h = parse(t).headings;
        let f = |s: &str| find_heading(&h, s);
        assert_eq!(f("some code x"), Some(1));
        assert_eq!(f("#*Some* `code`: x"), Some(1));
        assert_eq!((f("Same"), f("#C#Same"), f("B#C")), (Some(3), Some(5), None));
        assert_eq!(heading_linktext("a: b|c #d"), "a b c d");
        assert_eq!(find_block(t, "ID1"), t.find("para"));
    }

    #[test]
    fn headings() {
        let n = parse("# One\ntext\n## Two *b*\n");
        assert_eq!(n.headings.len(), 2);
        assert_eq!(n.headings[0].text, "One");
        assert_eq!(n.headings[1].level, 2);
        assert_eq!(n.headings[1].text, "Two b");
    }

    #[test]
    fn frontmatter() {
        let t = "---\ntags: [a, b]\naliases:\n  - Alt Name\n  - \"Other\"\nup: \"[[Parent]]\"\n---\n# Body #c\n";
        let n = parse(t);
        assert_eq!(n.frontmatter_tags, vec!["#a", "#b"]);
        assert_eq!(n.aliases, vec!["Alt Name", "Other"]);
        assert_eq!(n.links.len(), 1);
        assert!(n.links[0].in_frontmatter);
        assert_eq!(&t[n.links[0].path_range.clone()], "Parent");
        assert_eq!(n.headings[0].text, "Body #c");
        assert_eq!(n.all_tags(), vec!["#a", "#b", "#c"]);
    }

    #[test]
    fn frontmatter_needs_closing() {
        assert!(frontmatter_range("---\na: b\n").is_none());
        assert_eq!(frontmatter_range("---\na: b\n---\nx"), Some(0..13));
        assert!(frontmatter_range("x\n---\n---\n").is_none());
    }

    #[test]
    fn escaped_pipe_in_table() {
        let (p, s, d) = split_wikilink_inner("Note#H\\|Alias");
        assert_eq!((p.as_str(), s.as_str(), d.as_deref()), ("Note", "#H", Some("Alias")));
    }

    #[test]
    fn external_detection() {
        assert!(is_external_url("https://a"));
        assert!(is_external_url("mailto:x@y"));
        assert!(is_external_url("obsidian://open"));
        assert!(!is_external_url("C:/x"));
        assert!(!is_external_url("Note.md"));
        assert!(!is_external_url("a b:c"));
    }

    #[test]
    fn percent() {
        assert_eq!(percent_decode("a%20b%zz%"), "a b%zz%");
        assert_eq!(percent_decode(&percent_encode_path("A (b) #c.md")), "A (b) #c.md");
    }

    #[test]
    fn counts() {
        // A "-" alone counts.
        assert_eq!(count_words_chars("---\na: b\n---\nhello world - x"), (4, 15));
    }
}
