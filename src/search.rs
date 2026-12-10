//! Global search, with the original's query language: words (all of them
//! have to match), `OR`, `-not`, `"exact phrases"`, `/regex/`, `(groups)`,
//! the operators `file:`, `path:`, `content:`, `tag:`, `line:`, `block:`,
//! `section:`, `task:`, `task-todo:`, `task-done:`, `match-case:` and
//! `ignore-case:`, and properties: `[key]`, `[key:value]`, `[key:>5]`,
//! `[key:TRUE]`.

use crate::links::PropValue;
use crate::paths;
use fancy_regex::Regex;
use std::ops::Range;
use unicode_normalization::UnicodeNormalization;

/// The unit a scoped query must match within.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    Line,
    /// A paragraph, list item or other block.
    Block,
    /// A heading and the text up to the next heading.
    Section,
    Task,
    TaskTodo,
    TaskDone,
}

#[derive(Debug, Clone)]
pub enum Node {
    And(Vec<Node>),
    Or(Vec<Node>),
    Not(Box<Node>),
    Text(String),
    Quoted(String),
    Regex { any: Regex, exact: Regex },
    /// `//`, which says nothing either way.
    EmptyRegex,
    /// The property's value is this: true, false or nothing.
    Is(Option<bool>),
    Less(String),
    Greater(String),
    Case(bool, Box<Node>),
    /// `file:`, `path:` and `content:`.
    In(Key, Box<Node>),
    Tag(String),
    Scoped(Scope, Box<Node>),
    Property(Box<Node>, Option<Box<Node>>),
}

/// What a term is looked for in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Content,
    Name,
    Path,
    Property,
    Tag,
}

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Text(String),
    Quote(String),
    Regex(String),
    Sign(char),
    Or,
    Is(Option<bool>),
}

fn tokenize(q: &str) -> Vec<Tok> {
    let c: Vec<char> = q.chars().collect();
    let mut out = vec![];
    let mut i = 0;
    let word = |out: &mut Vec<Tok>, s: &mut String| {
        match s.as_str() {
            "" => return,
            "TRUE" => out.push(Tok::Is(Some(true))),
            "FALSE" => out.push(Tok::Is(Some(false))),
            "EMPTY" => out.push(Tok::Is(None)),
            "OR" => out.push(Tok::Or),
            _ => out.push(Tok::Text(s.clone())),
        }
        s.clear();
    };
    while i < c.len() {
        match c[i] {
            '"' => {
                let mut s = String::new();
                i += 1;
                while i < c.len() && c[i] != '"' {
                    if c[i] == '\\' && i + 1 < c.len() {
                        i += 1;
                    }
                    s.push(c[i]);
                    i += 1;
                }
                i += 1;
                out.push(Tok::Quote(s));
            }
            '/' => {
                let mut s = String::new();
                i += 1;
                while i < c.len() && c[i] != '/' {
                    match (c[i], c.get(i + 1)) {
                        ('\\', Some('/')) => {
                            s.push('/');
                            i += 1;
                        }
                        ('\\', Some('\\')) => {
                            s.push_str("\\\\");
                            i += 1;
                        }
                        (x, _) => s.push(x),
                    }
                    i += 1;
                }
                i += 1;
                out.push(Tok::Regex(s));
            }
            '-' => {
                i += 1;
                out.push(Tok::Sign('-'));
            }
            _ => {
                let mut s = String::new();
                while i < c.len() {
                    let x = c[i];
                    i += 1;
                    if matches!(x, '[' | ']' | '(' | ')' | ':' | '<' | '>') {
                        word(&mut out, &mut s);
                        out.push(Tok::Sign(x));
                        break;
                    }
                    if x.is_whitespace() {
                        if !s.is_empty() {
                            break;
                        }
                        continue;
                    }
                    s.push(x);
                }
                word(&mut out, &mut s);
            }
        }
    }
    out
}

struct P {
    toks: Vec<Tok>,
    pos: usize,
    /// The operators the term is inside of.
    inside: Vec<String>,
}

/// A query that can't be read finds nothing.
type Parsed = Result<Option<Node>, String>;

impl P {
    fn sign(&self, c: char) -> bool {
        self.toks.get(self.pos) == Some(&Tok::Sign(c))
    }

    fn any(&mut self) -> Parsed {
        let mut alts = vec![];
        while self.pos < self.toks.len() {
            let Some(n) = self.all()? else { break };
            alts.push(n);
            if self.toks.get(self.pos) != Some(&Tok::Or) {
                break;
            }
            self.pos += 1;
        }
        Ok(if alts.len() > 1 { Some(Node::Or(alts)) } else { alts.pop() })
    }

    fn all(&mut self) -> Parsed {
        let mut items = vec![];
        while let Some(n) = self.term()? {
            items.push(n);
        }
        Ok(if items.len() > 1 { Some(Node::And(items)) } else { items.pop() })
    }

    fn term(&mut self) -> Parsed {
        let Some(t) = self.toks.get(self.pos).cloned() else { return Ok(None) };
        let operator = self.toks.get(self.pos + 1) == Some(&Tok::Sign(':')) && !self.inside.iter().any(|s| s == "[");
        match t {
            Tok::Text(name) if operator => {
                let name = name.to_lowercase();
                let exclusive = !name.ends_with("-case");
                if let Some(d) = self.inside.iter().find(|d| !d.ends_with("-case") && exclusive && !(name == "section" && **d == name)) {
                    return Err(format!("Operator \"{name}\" cannot be nested within \"{d}\""));
                }
                self.inside.push(name.clone());
                self.pos += 2;
                let inner = self.term()?.unwrap_or(Node::Text(String::new()));
                self.inside.pop();
                let b = Box::new(inner);
                Ok(Some(match name.as_str() {
                    "file" => Node::In(Key::Name, b),
                    "path" => Node::In(Key::Path, b),
                    "content" => Node::In(Key::Content, b),
                    "line" => Node::Scoped(Scope::Line, b),
                    "block" => Node::Scoped(Scope::Block, b),
                    "section" => Node::Scoped(Scope::Section, b),
                    "task" => Node::Scoped(Scope::Task, b),
                    "task-todo" => Node::Scoped(Scope::TaskTodo, b),
                    "task-done" => Node::Scoped(Scope::TaskDone, b),
                    "match-case" => Node::Case(true, b),
                    "ignore-case" => Node::Case(false, b),
                    "tag" => match *b {
                        Node::Text(t) => Node::Tag(t.trim_start_matches('#').to_lowercase()),
                        _ => return Err("Operator \"tag\" can only be followed by text".into()),
                    },
                    _ => return Err(format!("Operator \"{name}\" not recognized")),
                }))
            }
            Tok::Text(t) => {
                self.pos += 1;
                Ok(Some(Node::Text(t)))
            }
            Tok::Quote(t) => {
                self.pos += 1;
                Ok(Some(Node::Quoted(t)))
            }
            Tok::Regex(r) => {
                self.pos += 1;
                if r.is_empty() {
                    return Ok(Some(Node::EmptyRegex));
                }
                let re = |flags: &str| Regex::new(&format!("(?{flags}){r}")).map_err(|e| format!("Failed to parse regular expression. {e}"));
                Ok(Some(Node::Regex { any: re("mi")?, exact: re("m")? }))
            }
            Tok::Is(v) => {
                self.pos += 1;
                Ok(Some(Node::Is(v)))
            }
            Tok::Sign('[') => {
                if self.inside.iter().any(|s| s == "[") {
                    return Err("Property cannot be nested within a property.".into());
                }
                self.inside.push("[".into());
                self.pos += 1;
                let key = self.any()?.unwrap_or(Node::Text(String::new()));
                let mut value = None;
                if self.sign(':') {
                    self.pos += 1;
                    value = self.any()?.map(Box::new);
                }
                self.inside.pop();
                if self.sign(']') {
                    self.pos += 1;
                }
                Ok(Some(Node::Property(Box::new(key), value)))
            }
            Tok::Sign('(') => {
                self.pos += 1;
                let n = self.any()?;
                if self.sign(')') {
                    self.pos += 1;
                }
                Ok(Some(n.unwrap_or(Node::Text(String::new()))))
            }
            Tok::Sign('-') => {
                self.pos += 1;
                Ok(self.term()?.map(|n| Node::Not(Box::new(n))))
            }
            Tok::Sign(c @ ('<' | '>')) => {
                self.pos += 1;
                Ok(match self.term()? {
                    None => None,
                    Some(Node::Text(t) | Node::Quoted(t)) => Some(if c == '<' { Node::Less(t) } else { Node::Greater(t) }),
                    Some(_) => return Err(format!("\"{c}\" can only be followed by text")),
                })
            }
            Tok::Sign(_) | Tok::Or => Ok(None),
        }
    }
}

/// The query, or `None` when there is nothing to look for (or it can't be
/// read).
pub fn parse_query(q: &str) -> Option<Node> {
    parse_query_case(q, false)
}

/// [`parse_query`], telling capitals from small letters unless the query
/// says otherwise.
pub fn parse_query_case(q: &str, case: bool) -> Option<Node> {
    let n = P { toks: tokenize(q), pos: 0, inside: vec![] }.any().ok()??;
    Some(if case { Node::Case(true, Box::new(n)) } else { n })
}

pub struct Doc<'a> {
    pub path: &'a str,
    /// A note's text, or a canvas's file.
    pub content: &'a str,
    pub tags: &'a [String],
}

/// `c` without its accent, when it is a Latin or Greek letter (or `ё`).
fn unaccented(c: char) -> String {
    match c {
        '\u{300}'..='\u{36f}' => String::new(),
        'ı' => "i".into(),
        'Ø' => "O".into(),
        'ø' => "o".into(),
        'Ł' => "L".into(),
        'ł' => "l".into(),
        'Đ' | 'Ð' => "D".into(),
        'đ' | 'ð' => "d".into(),
        'Ħ' => "H".into(),
        'ħ' => "h".into(),
        'ẞ' => "SS".into(),
        'ß' => "ss".into(),
        'Æ' => "AE".into(),
        'æ' => "ae".into(),
        'Œ' => "OE".into(),
        'œ' => "oe".into(),
        'Þ' => "TH".into(),
        'þ' => "th".into(),
        'Ё' | 'ё' | '\u{c0}'..='\u{24f}' | '\u{386}'..='\u{3d4}' | '\u{1e00}'..='\u{1fff}' | '\u{212b}' => std::iter::once(c).nfd().filter(|m| !matches!(m, '\u{300}'..='\u{36f}')).collect(),
        _ => c.into(),
    }
}

/// Text made comparable, and where each of its bytes was.
struct Folded {
    text: String,
    at: Vec<usize>,
}

fn fold(s: &str, case: bool) -> Folded {
    let mut f = Folded { text: String::with_capacity(s.len()), at: Vec::with_capacity(s.len() + 1) };
    for (i, c) in s.char_indices() {
        let n = f.text.len();
        if c.is_ascii() {
            f.text.push(if case { c } else { c.to_ascii_lowercase() });
        } else {
            let plain = unaccented(c);
            if case { f.text.push_str(&plain) } else { f.text.push_str(&plain.to_lowercase()) }
        }
        f.at.resize(f.at.len() + f.text.len() - n, i);
    }
    f.at.push(s.len());
    f
}

/// Part of a word, where quoted text has to end with one.
fn wordy(c: char) -> bool {
    let unspaced = matches!(c, '\u{f00}'..='\u{f8c}' | '\u{3041}'..='\u{30ff}' | '\u{4e00}'..='\u{9fd5}' | '\u{ac00}'..='\u{d7c6}' | '\u{a960}'..='\u{a97c}');
    (c.is_alphanumeric() && !unspaced) || matches!(c, '\u{300}'..='\u{36f}')
}

fn find_all(hay: &str, needle: &str, case: bool, words: bool) -> Vec<Range<usize>> {
    let mut n = fold(needle, case).text;
    if n.is_empty() {
        n = needle.to_string();
    }
    if n.is_empty() {
        return vec![];
    }
    let h = fold(hay, case);
    let (first, last) = (words && n.starts_with(wordy), words && n.ends_with(wordy));
    let mut out = vec![];
    let mut from = 0;
    while let Some(i) = h.text[from..].find(&n).map(|i| from + i) {
        let r = h.at[i]..h.at[i + n.len()];
        let whole = !(first && hay[..r.start].ends_with(wordy)) && !(last && hay[r.end..].starts_with(wordy));
        if whole && r.start < r.end {
            out.push(r);
            from = i + n.len();
        } else {
            from = i + h.text[i..].chars().next().map_or(1, char::len_utf8);
        }
    }
    out
}

/// A property's value, as compared with `>` and `<`.
#[derive(Clone)]
enum Raw {
    Text(String),
    /// A list or an object.
    Json,
}

/// What a query is matched against.
#[derive(Clone)]
struct Cx<'a> {
    path: &'a str,
    content: Option<&'a str>,
    tags: &'a [String],
    /// A tag alone, in the graph.
    tag: Option<&'a str>,
    property: Option<&'a str>,
    value: Option<Raw>,
    keys: &'a [Key],
    case: bool,
}

impl Cx<'_> {
    fn text(&self, k: Key) -> Option<&str> {
        match k {
            Key::Content => self.content,
            Key::Name if self.tag.is_none() => Some(paths::basename(self.path)),
            Key::Path if self.tag.is_none() => Some(self.path),
            Key::Property => self.property,
            Key::Tag => self.tag,
            _ => None,
        }
    }
}

/// The places in the text a query is at.
type Hits = Vec<Range<usize>>;

/// How a query comes out.
enum Match {
    /// It has nothing to say about what it's matched against.
    Moot,
    No,
    Yes(Hits),
}
use Match::{Moot, No, Yes};

fn in_keys(cx: &Cx, find: impl Fn(&str, Key) -> Hits) -> Match {
    let mut hits = vec![];
    let mut found = false;
    for k in cx.keys {
        let h = find(cx.text(*k).unwrap_or(""), *k);
        found |= !h.is_empty();
        if *k == Key::Content {
            hits.extend(h);
        }
    }
    if found { Yes(hits) } else { No }
}

fn eval(n: &Node, cx: &Cx) -> Match {
    match n {
        Node::And(v) => {
            let mut all = Moot;
            for x in v {
                match (eval(x, cx), &mut all) {
                    (No, _) => return No,
                    (Yes(h), Yes(a)) => a.extend(h),
                    (m, Moot) => all = m,
                    _ => {}
                }
            }
            all
        }
        Node::Or(v) => {
            let mut any = Moot;
            for x in v {
                match (eval(x, cx), &mut any) {
                    (Yes(h), Yes(a)) => a.extend(h),
                    (m @ Yes(_), _) | (m @ No, Moot) => any = m,
                    _ => {}
                }
            }
            any
        }
        Node::Not(x) => match eval(x, cx) {
            Moot => Moot,
            No => Yes(vec![]),
            Yes(_) => No,
        },
        Node::Text(t) => in_keys(cx, |s, _| find_all(s, t, cx.case, false)),
        Node::Quoted(t) if t.is_empty() => Moot,
        Node::Quoted(t) => in_keys(cx, |s, k| match k {
            Key::Property if fold(s, false).text == fold(t, false).text => std::iter::once(0..s.len()).collect(),
            Key::Property => vec![],
            _ => find_all(s, t, cx.case, k == Key::Content),
        }),
        Node::EmptyRegex => Moot,
        Node::Regex { any, exact } => in_keys(cx, |s, _| {
            let re = if cx.case { exact } else { any };
            re.find_iter(s).map_while(Result::ok).map(|m| m.start()..m.end()).filter(|r| !r.is_empty()).collect()
        }),
        Node::Is(want) => {
            let yes = match (&cx.value, want) {
                (Some(Raw::Text(t)), Some(b)) => t == if *b { "true" } else { "false" },
                (Some(Raw::Text(t)), None) => t.is_empty(),
                _ => false,
            };
            if yes { Yes(std::iter::once(0..1).collect()) } else { No }
        }
        Node::Less(t) | Node::Greater(t) => {
            let Some(Raw::Text(v)) = &cx.value else { return No };
            let order = match (v.trim().parse::<f64>(), t.trim().parse::<f64>()) {
                (Ok(a), Ok(b)) => a.partial_cmp(&b),
                _ => Some(v.as_str().cmp(t.as_str())),
            };
            let want = if matches!(n, Node::Less(_)) { std::cmp::Ordering::Less } else { std::cmp::Ordering::Greater };
            if !v.is_empty() && order == Some(want) { Yes(std::iter::once(0..1).collect()) } else { No }
        }
        Node::Case(case, x) => eval(x, &Cx { case: *case, ..cx.clone() }),
        Node::In(k, x) => match cx.text(*k) {
            None => Moot,
            Some(_) => eval(x, &Cx { keys: std::slice::from_ref(k), ..cx.clone() }),
        },
        Node::Tag(q) => {
            let is = |t: &str| {
                let t = t.trim_start_matches('#').to_lowercase();
                t.strip_prefix(q.as_str()).is_some_and(|r| r.is_empty() || r.starts_with('/'))
            };
            let yes = match cx.tag {
                Some(t) => is(t),
                None => cx.tags.iter().any(|t| is(t)),
            };
            if !yes {
                return No;
            }
            let at = cx.content.map(|c| find_all(c, &format!("#{q}"), false, false)).unwrap_or_default();
            Yes(at)
        }
        Node::Scoped(scope, x) => {
            let Some(content) = cx.content else { return Moot };
            let every = matches!(scope, Scope::Task | Scope::TaskTodo | Scope::TaskDone) && matches!(&**x, Node::Quoted(t) if t.is_empty());
            let starts = line_starts(content);
            let (mut hits, mut found, mut moot) = (vec![], false, false);
            for u in units(content, *scope) {
                let at = starts[u.lines.start];
                let m = if every { Yes(vec![]) } else { eval(x, &Cx { keys: &[Key::Content], content: Some(&u.text), ..cx.clone() }) };
                match m {
                    Moot => moot = true,
                    No => {}
                    Yes(h) => {
                        found = true;
                        if h.is_empty() {
                            hits.push(at..at);
                        }
                        hits.extend(h.into_iter().map(|r| r.start + at..r.end + at));
                    }
                }
            }
            match (found, moot) {
                (true, _) => Yes(hits),
                (_, true) => Moot,
                _ => No,
            }
        }
        Node::Property(key, value) => {
            let Some(content) = cx.content else { return Moot };
            let fm = if content.starts_with("---") { crate::links::parse(content).frontmatter } else { None };
            let mut found = false;
            for (k, v) in fm.iter().flat_map(|f| &f.props) {
                if !matches!(eval(key, &Cx { keys: &[Key::Property], property: Some(k), ..cx.clone() }), Yes(_)) {
                    continue;
                }
                let Some(value) = value else {
                    found = true;
                    break;
                };
                let items = match v {
                    PropValue::Text(t) => vec![t.clone()],
                    PropValue::List(l) => l.clone(),
                    PropValue::Other(t) => match serde_json::from_str(t) {
                        Ok(serde_json::Value::Array(a)) => a.into_iter().map(|v| v.as_str().map(str::to_string).unwrap_or_else(|| v.to_string())).collect(),
                        _ => vec![t.clone()],
                    },
                };
                found |= items.iter().any(|i| {
                    let raw = match serde_json::from_str::<serde_json::Value>(i) {
                        Ok(j) if j.is_object() || j.is_array() => Raw::Json,
                        _ => Raw::Text(i.clone()),
                    };
                    let text = match &raw {
                        Raw::Json => "[object Object]".into(),
                        Raw::Text(t) if t.is_empty() && matches!(v, PropValue::Text(_)) => "null".into(),
                        Raw::Text(t) => t.clone(),
                    };
                    matches!(eval(value, &Cx { keys: &[Key::Content], content: Some(&text), value: Some(raw), ..cx.clone() }), Yes(h) if !h.is_empty())
                });
            }
            if found { Yes(vec![]) } else { No }
        }
    }
}

/// The cards with text in a canvas.
fn canvas_texts(json: &str) -> Vec<String> {
    let v: serde_json::Value = serde_json::from_str(json).unwrap_or_default();
    let cards = v["nodes"].as_array().into_iter().flatten().filter(|n| n["type"] == "text");
    cards.filter_map(|n| n["text"].as_str().map(str::to_string)).collect()
}

/// Match a file: the text it was matched in, and where (for a canvas, the
/// cards).
fn match_file(n: &Node, d: &Doc) -> Option<Vec<(String, Hits)>> {
    let md = paths::is_markdown(d.path);
    let canvas = d.path.ends_with(".canvas");
    let named: &[Key] = &[Key::Content, Key::Name];
    let keys = if md || canvas || d.path.ends_with(".base") { named } else { &[] };
    let cx = Cx { path: d.path, content: Some(if canvas { "" } else { d.content }), tags: d.tags, tag: None, property: None, value: None, keys, case: false };
    if !canvas {
        return match eval(n, &cx) {
            No => None,
            Moot => Some(vec![]),
            Yes(h) => Some(vec![(d.content.to_string(), h)]),
        };
    }
    let mut out = vec![];
    let mut found = !matches!(eval(n, &cx), No);
    for text in canvas_texts(d.content) {
        let m = eval(n, &Cx { content: Some(&text), keys: &[Key::Content], ..cx.clone() });
        found |= !matches!(m, No);
        if let Yes(h) = m {
            out.push((text, h));
        }
    }
    found.then_some(out)
}

/// Whether a file matches a query.
pub fn matches(n: &Node, d: &Doc) -> bool {
    match_file(n, d).is_some()
}

/// Whether a tag alone matches a query (parts of it about files don't
/// count).
pub fn matches_tag(n: &Node, tag: &str) -> bool {
    let cx = Cx { path: "", content: None, tags: &[], tag: Some(tag), property: None, value: None, keys: &[Key::Tag], case: false };
    !matches!(eval(n, &cx), No)
}

fn line_starts(s: &str) -> Vec<usize> {
    std::iter::once(0).chain(s.match_indices('\n').map(|(i, _)| i + 1)).collect()
}

/// A piece of a note a scope is matched against: its lines and text.
#[derive(Debug, Clone, PartialEq)]
pub struct Unit {
    pub lines: Range<usize>,
    pub text: String,
}

fn heading_line(l: &str) -> bool {
    let t = l.trim_start();
    t.starts_with('#') && t.trim_start_matches('#').starts_with(' ') && t.len() - t.trim_start_matches('#').len() <= 6
}

fn list_item(l: &str) -> bool {
    let t = l.trim_start();
    t.starts_with("- ") || t.starts_with("* ") || t.starts_with("+ ") || t.find(|c: char| !c.is_ascii_digit()).is_some_and(|d| d > 0 && (t[d..].starts_with(". ") || t[d..].starts_with(") ")))
}

fn task_state(line: &str) -> Option<bool> {
    let t = line.trim_start();
    let rest = t.strip_prefix("- ").or_else(|| t.strip_prefix("* ")).or_else(|| t.strip_prefix("+ ")).or_else(|| {
        let d = t.find(|c: char| !c.is_ascii_digit())?;
        (d > 0).then(|| t[d..].strip_prefix(". ").or_else(|| t[d..].strip_prefix(") ")))?
    })?;
    let b = rest.as_bytes();
    (b.len() >= 3 && b[0] == b'[' && b[2] == b']').then(|| b[1] != b' ')
}

/// The units of `content` for a scope. Lines in code fences belong to
/// their block; headings start sections.
pub fn units(content: &str, scope: Scope) -> Vec<Unit> {
    let lines: Vec<&str> = content.split('\n').collect();
    let mut out = vec![];
    match scope {
        Scope::Line => {
            for (i, l) in lines.iter().enumerate() {
                out.push(Unit { lines: i..i + 1, text: l.to_string() });
            }
        }
        Scope::Task | Scope::TaskTodo | Scope::TaskDone => {
            for (i, l) in lines.iter().enumerate() {
                let Some(done) = task_state(l) else { continue };
                let want = match scope {
                    Scope::TaskTodo => !done,
                    Scope::TaskDone => done,
                    _ => true,
                };
                if want {
                    out.push(Unit { lines: i..i + 1, text: l.to_string() });
                }
            }
        }
        Scope::Section => {
            let mut start = 0;
            let mut fence = None;
            let push = |out: &mut Vec<Unit>, a: usize, b: usize| {
                if a < b {
                    out.push(Unit { lines: a..b, text: lines[a..b].join("\n") });
                }
            };
            for (i, l) in lines.iter().enumerate() {
                if !in_fence(l, &mut fence) && heading_line(l) {
                    push(&mut out, start, i);
                    start = i;
                }
            }
            push(&mut out, start, lines.len());
        }
        Scope::Block => {
            let mut start = 0;
            let mut fence = None;
            let push = |out: &mut Vec<Unit>, a: usize, b: usize| {
                if a < b && lines[a..b].iter().any(|l| !l.trim().is_empty()) {
                    out.push(Unit { lines: a..b, text: lines[a..b].join("\n") });
                }
            };
            // What each line is: a change starts another block.
            let mut prev = ' ';
            let mut yaml = lines[0].trim_end() == "---" && lines[1..].iter().any(|l| l.trim_end() == "---");
            for (i, l) in lines.iter().enumerate() {
                if yaml {
                    yaml = i == 0 || l.trim_end() != "---";
                    prev = 'y';
                    continue;
                }
                let was = fence.is_some();
                let now = in_fence(l, &mut fence);
                let kind = match l.trim_start() {
                    _ if now => 'f',
                    "" => ' ',
                    _ if heading_line(l) => 'h',
                    _ if list_item(l) => 'l',
                    t if t.starts_with('>') => '>',
                    _ if matches!(prev, 'l' | '>') => prev,
                    _ => 'p',
                };
                let new = match kind {
                    'f' => !was,
                    'l' => list_item(l),
                    'h' => true,
                    k => k != prev,
                };
                if new {
                    push(&mut out, start, i);
                    start = i;
                }
                prev = kind;
            }
            push(&mut out, start, lines.len());
        }
    }
    out
}

/// Whether a line is in a code block (its fences too). `fence` is the one
/// that is open.
fn in_fence(l: &str, fence: &mut Option<String>) -> bool {
    let t = l.trim_start();
    let c = t.chars().next().filter(|c| matches!(c, '`' | '~'));
    let mark: String = t.chars().take_while(|x| Some(*x) == c).collect();
    match fence {
        Some(f) => {
            if mark.starts_with(f.as_str()) && t[mark.len()..].trim().is_empty() {
                *fence = None;
            }
            true
        }
        None if mark.len() >= 3 => {
            *fence = Some(mark);
            true
        }
        None => false,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct LineMatch {
    pub line: usize,
    pub text: String,
    /// Byte ranges within `text`.
    pub ranges: Vec<Range<usize>>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FileResult {
    pub path: String,
    pub lines: Vec<LineMatch>,
}

/// The lines with hits, of at most `max` lines.
fn hit_lines(text: &str, mut hits: Hits, max: usize) -> Vec<LineMatch> {
    hits.sort_by_key(|r| (r.start, r.end));
    let starts = line_starts(text);
    let mut out: Vec<LineMatch> = vec![];
    for h in hits {
        let full = out.len() == max;
        let i = starts.partition_point(|s| *s <= h.start) - 1;
        let line = text[starts[i]..].split('\n').next().unwrap_or("");
        let line = line.strip_suffix('\r').unwrap_or(line);
        let r = (h.start - starts[i]).min(line.len())..(h.end - starts[i]).min(line.len());
        match out.last_mut() {
            Some(l) if l.line == i => match l.ranges.last_mut() {
                Some(x) if r.start <= x.end => x.end = x.end.max(r.end),
                _ if r.is_empty() => {}
                _ => l.ranges.push(r),
            },
            _ if full => break,
            _ => out.push(LineMatch { line: i, text: line.to_string(), ranges: if r.is_empty() { vec![] } else { vec![r] } }),
        }
    }
    out
}

pub fn search<'a>(query: &Node, docs: impl Iterator<Item = Doc<'a>>, max_lines: usize) -> Vec<FileResult> {
    let mut out: Vec<FileResult> = docs
        .filter_map(|d| {
            let found = match_file(query, &d)?;
            let mut lines: Vec<LineMatch> = found.into_iter().flat_map(|(text, h)| hit_lines(&text, h, max_lines)).collect();
            lines.truncate(max_lines);
            if d.path.ends_with(".canvas") {
                lines.iter_mut().for_each(|l| l.line = 0);
            }
            Some(FileResult { path: d.path.to_string(), lines })
        })
        .collect();
    out.sort_by(|a, b| crate::vault::collate(paths::basename(&a.path), paths::basename(&b.path)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(q: &str) -> Vec<String> {
        let tags_a = vec!["#work".to_string(), "#proj/alpha".to_string()];
        let tags_b: Vec<String> = vec![];
        let docs = vec![
            Doc { path: "Notes/Meeting.md", content: "Discussed the budget\nAction items: hire", tags: &tags_a },
            Doc { path: "Journal/Day.md", content: "Went hiking. Budget is fine.", tags: &tags_b },
        ];
        let n = parse_query(q).unwrap();
        search(&n, docs.into_iter(), 10).into_iter().map(|r| r.path).collect()
    }

    #[test]
    fn operators() {
        assert_eq!(run("budget"), vec!["Journal/Day.md", "Notes/Meeting.md"]);
        assert_eq!(run("budget hire"), vec!["Notes/Meeting.md"]);
        assert_eq!(run("hiking OR items"), vec!["Journal/Day.md", "Notes/Meeting.md"]);
        assert_eq!(run("budget -hiking"), vec!["Notes/Meeting.md"]);
        assert_eq!(run("\"budget is\""), vec!["Journal/Day.md"]);
        assert_eq!(run("file:meeting"), vec!["Notes/Meeting.md"]);
        assert_eq!(run("path:journal"), vec!["Journal/Day.md"]);
        assert_eq!(run("tag:#proj"), vec!["Notes/Meeting.md"]);
        assert_eq!(run("tag:work"), vec!["Notes/Meeting.md"]);
        assert!(run("tag:pro").is_empty());
        assert_eq!(run("line:(budget hire)"), Vec::<String>::new());
        assert_eq!(run("line:(action hire)"), vec!["Notes/Meeting.md"]);
        assert_eq!(run("match-case:Budget"), vec!["Journal/Day.md"]);
        assert_eq!(run("match-case:(Budget)"), vec!["Journal/Day.md"]);
        assert_eq!(run("match-case:(budget -hiking)"), vec!["Notes/Meeting.md"]);
        assert_eq!(run("(hiking OR hire) budget"), vec!["Journal/Day.md", "Notes/Meeting.md"]);
        assert_eq!(run("day"), vec!["Journal/Day.md"]);
        assert_eq!(run("content:day"), Vec::<String>::new());
    }

    #[test]
    fn highlights() {
        let tags: Vec<String> = vec![];
        let docs = vec![Doc { path: "a.md", content: "x foo y foo\nnone", tags: &tags }];
        let r = search(&parse_query("foo").unwrap(), docs.into_iter(), 10);
        assert_eq!(r[0].lines, vec![LineMatch { line: 0, text: "x foo y foo".into(), ranges: vec![2..5, 8..11] }]);
    }

    #[test]
    fn regex_and_scopes() {
        let t: Vec<String> = vec![];
        let docs = || {
            vec![
                Doc { path: "a.md", content: "# Plan\nBuy milk\n- [ ] call Bob\n- [x] pay rent\n\n## Later\nBob and rent\n\nmilk again", tags: &t },
                Doc { path: "b.md", content: "Order 1234 shipped\nmilk", tags: &t },
            ]
        };
        let run = |q: &str| search(&parse_query(q).unwrap(), docs().into_iter(), 10).into_iter().map(|r| r.path).collect::<Vec<_>>();
        assert_eq!(run("/\\d{4}/"), vec!["b.md"]);
        assert_eq!(run("/ORDER \\d+/"), vec!["b.md"]);
        assert!(run("match-case:/ORDER \\d+/").is_empty());
        assert_eq!(run("task:bob"), vec!["a.md"]);
        assert!(run("task-done:bob").is_empty());
        assert_eq!(run("task-todo:bob"), vec!["a.md"]);
        assert_eq!(run("task-done:rent"), vec!["a.md"]);
        // Bob and rent share a block only under "Later".
        assert_eq!(run("block:(bob rent)"), vec!["a.md"]);
        assert!(run("block:(milk bob)").is_empty());
        assert_eq!(run("section:(milk bob)"), vec!["a.md"]);
        assert!(run("section:(plan later)").is_empty());
        let props = || vec![Doc { path: "p.md", content: "---\nstatus: draft\ntags: [a]\n---\nbody", tags: &t }, Doc { path: "q.md", content: "body", tags: &t }];
        let prun = |q: &str| search(&parse_query(q).unwrap(), props().into_iter(), 10).into_iter().map(|r| r.path).collect::<Vec<_>>();
        assert_eq!(prun("[status]"), vec!["p.md"]);
        assert_eq!(prun("[status:draft]"), vec!["p.md"]);
        assert!(prun("[status:done]").is_empty());
        assert_eq!(prun("-[status] body"), vec!["q.md"]);
        // Results list only lines inside the matched units.
        let r = search(&parse_query("task-todo:\"\"").unwrap(), docs().into_iter(), 10);
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].lines.iter().map(|l| l.line).collect::<Vec<_>>(), vec![2]);
        let r = search(&parse_query("/\\d+/").unwrap(), docs().into_iter(), 10);
        assert_eq!(r[0].lines[0].ranges, vec![6..10]);
    }

    #[test]
    fn query_language() {
        let md = "---\nstatus: open\npriority: 10\nlist: [a, Bob]\ndone: true\nempty:\n---\nnaïve café привіт foobar a/b\n";
        let t: Vec<String> = vec!["#work/deep".into()];
        let card = r##"{"nodes":[{"type":"text","text":"Hello there"},{"type":"file","file":"a.md"}]}"##;
        let hit = |q: &str| {
            let docs = [Doc { path: "N/a.md", content: md, tags: &t }, Doc { path: "b.canvas", content: card, tags: &[] }, Doc { path: "c.png", content: "", tags: &[] }];
            let Some(n) = parse_query(q) else { return String::new() };
            docs.iter().filter(|d| matches(&n, d)).map(|d| d.path.chars().rev().nth(d.path.rsplit('.').next().unwrap().len() + 1).unwrap()).collect::<String>()
        };
        for (q, want) in [
            ("cafe", "a"),
            ("NAIVE ПРИВІТ", "a"),
            ("\"foo\"", ""),
            ("foo", "a"),
            ("\"foobar a\"", "a"),
            ("a/b", "a"),
            ("hello", "b"),
            ("hello canvas", ""),
            ("file:canvas", "b"),
            ("file:png", "c"),
            ("png", ""),
            ("path:N/", "a"),
            ("-hello", "abc"),
            ("[status]", "a"),
            ("[status:open OR closed]", "a"),
            ("[\"stat\"]", ""),
            ("[stat]", "a"),
            ("[priority:>9]", "a"),
            ("[priority:<9]", ""),
            ("[list:bob]", "a"),
            ("[status:/^o/]", "a"),
            ("[done:TRUE]", "a"),
            ("[done:FALSE]", ""),
            ("[empty:EMPTY]", "a"),
            ("[empty:null]", "a"),
            ("tag:work", "a"),
            ("tag:wor", ""),
            ("nope:x", ""),
            ("file:(path:x)", ""),
            ("-", ""),
            ("OR", ""),
            ("hello OR", "b"),
        ] {
            assert_eq!(hit(q), want, "{q}");
        }
        assert!(matches_tag(&parse_query("path:x wor").unwrap(), "#work"));
        assert!(!matches_tag(&parse_query("tag:wor").unwrap(), "#work"));
        // Found by its plain letters, lit up as written.
        let r = search(&parse_query("cafe").unwrap(), std::iter::once(Doc { path: "a.md", content: "xx café", tags: &[] }), 5);
        assert_eq!(r[0].lines[0].ranges, vec![3..8]);
        let r = search(&parse_query_case("X", true).unwrap(), std::iter::once(Doc { path: "a.md", content: "xx", tags: &[] }), 5);
        assert!(r.is_empty());
    }

    #[test]
    fn empty_query() {
        assert!(parse_query("   ").is_none());
    }
}
