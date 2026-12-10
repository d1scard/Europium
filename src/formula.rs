//! The formulas of bases (`file.hasTag("book") && rating > 3`): their
//! values, and how they come out for a file.

use crate::links::{self, PropValue};
use crate::{moment, paths, vault};
use serde_yaml_ng::Value as Yaml;
use std::cell::OnceCell;
use std::cmp::Ordering;
use std::collections::HashMap;
use std::rc::Rc;

// ---- values ----------------------------------------------------------------

/// A link, and the file it leads to.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Link {
    pub target: String,
    pub display: Option<String>,
    pub path: Option<String>,
}

/// Years, months, days, hours, minutes, seconds and milliseconds.
pub type Span = [f64; 7];

#[derive(Debug, Clone, PartialEq)]
pub enum Val {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    /// With its `#`.
    Tag(String),
    Url(String),
    Link(Link),
    /// Pictures, icons and HTML, which are text to everything but the
    /// table they are shown in.
    Image(String),
    Icon(String),
    Html(String),
    List(Vec<Val>),
    Map(Vec<(String, Val)>),
    /// Milliseconds since the epoch, and whether it has a time of day.
    Date(i64, bool),
    Duration(Span),
    /// A file of the vault, by its path.
    File(String),
    /// `this`: the file showing the base.
    This,
    /// A regular expression and its flags.
    Regex(String, String),
    /// `formula`, before one is taken.
    Formulas,
    Error(String),
}

/// Why a formula has no value.
#[derive(Debug, Clone, PartialEq)]
pub enum Stop {
    /// One of the values it needs is missing.
    Null,
    Error(String),
}

type R<T = Val> = Result<T, Stop>;

fn err<T>(s: impl Into<String>) -> R<T> {
    Err(Stop::Error(s.into()))
}

/// A number as JavaScript writes it.
fn fmt_num(n: f64) -> String {
    if n.is_infinite() {
        return if n > 0.0 { "Infinity" } else { "-Infinity" }.into();
    }
    if n == 0.0 { "0".into() } else { n.to_string() }
}

fn zoned(ms: i64) -> Option<jiff::ZonedDateTime> {
    Some(jiff::Timestamp::from_millisecond(ms).ok()?.to_zoned_datetime(jiff::tz::TimeZone::system()))
}

/// A date written `2026-12-10` or `2026-12-10T14:30` (with seconds and a
/// time zone, or not), and whether it has a time.
fn date_of(s: &str) -> Option<(i64, bool)> {
    let b = s.as_bytes();
    if b.len() < 10 || b[4] != b'-' || b[7] != b'-' || !b[..4].iter().all(u8::is_ascii_digit) {
        return None;
    }
    let tz = jiff::tz::TimeZone::system();
    if b.len() == 10 {
        let d: jiff::civil::Date = s.parse().ok()?;
        return Some((d.to_zoned_datetime(tz).ok()?.timestamp().as_millisecond(), false));
    }
    if !matches!(b[10], b' ' | b'T') || b.len() < 16 {
        return None;
    }
    let t = format!("{}T{}", &s[..10], &s[11..]);
    if let Ok(ts) = t.parse::<jiff::Timestamp>() {
        return Some((ts.as_millisecond(), true));
    }
    let d: jiff::civil::DateTime = t.parse().ok()?;
    Some((d.to_zoned_datetime(tz).ok()?.timestamp().as_millisecond(), true))
}

/// A date from `YYYY-MM-DD` or `YYYY-MM-DDTHH:mm[:ss]` (local time).
pub fn parse_date(s: &str) -> Option<i64> {
    date_of(s.trim()).map(|d| d.0)
}

pub fn format_date(ms: i64, with_time: bool) -> String {
    zoned(ms).map(|z| z.strftime(if with_time { "%Y-%m-%d %H:%M" } else { "%Y-%m-%d" }).to_string()).unwrap_or_default()
}

/// `1d`, `2 weeks`, `P1DT2H`.
fn span_of(s: &str) -> Option<Span> {
    if let Some(t) = s.strip_prefix('P').filter(|t| t.contains('T')) {
        let mut out = [0.0; 7];
        let mut time = false;
        let mut n = String::new();
        for c in t.chars() {
            match c {
                'T' => time = true,
                '0'..='9' => n.push(c),
                _ => {
                    let v: f64 = std::mem::take(&mut n).parse().unwrap_or(0.0);
                    let (i, k) = match (c, time) {
                        ('Y', _) => (0, 1.0),
                        ('M', false) => (1, 1.0),
                        ('W', _) => (2, 7.0),
                        ('D', _) => (2, 1.0),
                        ('H', _) => (3, 1.0),
                        ('M', true) => (4, 1.0),
                        ('S', _) => (5, 1.0),
                        _ => return None,
                    };
                    out[i] += v * k;
                }
            }
        }
        return Some(out);
    }
    let at = s.char_indices().find(|(i, c)| !(c.is_ascii_digit() || *i == 0 && *c == '-'))?.0;
    let n: f64 = s[..at].parse().ok()?;
    let unit = &s[at..];
    let (i, k) = match unit.strip_prefix(' ').unwrap_or(unit) {
        "y" | "year" | "years" => (0, 1.0),
        "M" | "month" | "months" => (1, 1.0),
        "w" | "week" | "weeks" => (2, 7.0),
        "d" | "day" | "days" => (2, 1.0),
        "h" | "hour" | "hours" => (3, 1.0),
        "m" | "minute" | "minutes" => (4, 1.0),
        "s" | "second" | "seconds" => (5, 1.0),
        _ => return None,
    };
    let mut out = [0.0; 7];
    out[i] = n * k;
    Some(out)
}

fn add_span(ms: i64, s: &Span, sign: f64) -> i64 {
    let Some(z) = zoned(ms) else { return ms };
    let n = |i: usize| (s[i] * sign).trunc() as i64;
    let sp = jiff::Span::new().try_years(n(0)).and_then(|x| x.try_months(n(1))).and_then(|x| x.try_days(n(2)));
    let Some(z) = sp.ok().and_then(|x| z.checked_add(x).ok()) else { return ms };
    let rest = n(3) * 3_600_000 + n(4) * 60_000 + n(5) * 1000 + n(6);
    z.timestamp().as_millisecond() + rest
}

/// The length of a span, counted from now.
fn span_ms(s: &Span) -> i64 {
    let now = jiff::Timestamp::now().as_millisecond();
    add_span(now, s, 1.0) - now
}

fn is_url(s: &str) -> bool {
    let Some((scheme, rest)) = s.split_once(':') else { return false };
    scheme.len() > 1 && !rest.is_empty() && !s.contains(char::is_whitespace) && scheme.starts_with(|c: char| c.is_ascii_alphabetic()) && scheme.bytes().all(|b| b.is_ascii_alphanumeric() || b"+.-".contains(&b))
}

/// `[[target|display]]`, from a note at `source`.
fn link_of(s: &str, source: &str, files: Option<&Files>) -> Option<Link> {
    let inner = s.strip_prefix("[[")?.strip_suffix("]]")?;
    let (target, display) = match inner.rsplit_once('|') {
        Some((t, d)) => (t, Some(d.to_string())),
        None => (inner, None),
    };
    Some(make_link(target, display, source, files))
}

fn make_link(target: &str, display: Option<String>, source: &str, files: Option<&Files>) -> Link {
    Link { target: target.into(), display, path: files.and_then(|f| f.resolve(target, source)) }
}

impl Val {
    pub fn truthy(&self) -> bool {
        match self {
            Val::Null | Val::Error(_) => false,
            Val::Bool(b) => *b,
            Val::Num(n) => *n != 0.0 && !n.is_nan(),
            Val::List(v) => !v.is_empty(),
            Val::Map(m) => !m.is_empty(),
            Val::Duration(s) => s.iter().any(|x| *x != 0.0),
            Val::Link(_) => true,
            v => v.text().is_none_or(|s| !s.is_empty()),
        }
    }

    /// The text of any kind of text.
    fn text(&self) -> Option<&str> {
        match self {
            Val::Str(s) | Val::Tag(s) | Val::Url(s) | Val::Image(s) | Val::Icon(s) | Val::Html(s) => Some(s),
            Val::Link(l) => Some(&l.target),
            _ => None,
        }
    }

    /// The value written out, as in `"" + value`.
    pub fn written(&self) -> String {
        match self {
            Val::Null => "null".into(),
            Val::Bool(b) => b.to_string(),
            Val::Num(n) => fmt_num(*n),
            Val::Link(l) => match &l.display {
                Some(d) => format!("[[{}|{d}]]", l.target),
                None => format!("[[{}]]", l.target),
            },
            Val::Image(s) if is_url(s) => format!("![]({s})"),
            Val::Image(s) => format!("![[{s}]]"),
            Val::List(v) => v.iter().map(Val::written).collect::<Vec<_>>().join(", "),
            Val::Map(m) => {
                let m: serde_json::Map<String, serde_json::Value> = m.iter().map(|(k, v)| (k.clone(), v.written().into())).collect();
                serde_json::Value::Object(m).to_string()
            }
            Val::Date(ms, time) => zoned(*ms).map(|z| z.strftime(if *time { "%Y-%m-%dT%H:%M:%S" } else { "%Y-%m-%d" }).to_string()).unwrap_or_default(),
            Val::Duration(s) => moment::humanize(span_ms(s)),
            Val::File(p) => p.clone(),
            Val::Regex(s, f) => format!("/{s}/{f}"),
            Val::Error(e) => format!("Error: {e}"),
            Val::This | Val::Formulas => String::new(),
            v => v.text().unwrap_or("").to_string(),
        }
    }

    /// The value as a cell shows it.
    pub fn display(&self) -> String {
        match self {
            Val::Null => String::new(),
            Val::Num(n) if n.is_infinite() => "\u{221e}".into(),
            Val::List(v) => v.iter().map(Val::display).collect::<Vec<_>>().join(", "),
            Val::Tag(t) => t.trim_start_matches('#').to_string(),
            Val::Link(l) => match (&l.display, &l.path) {
                (Some(d), _) => d.clone(),
                (_, Some(p)) => paths::display_name(p).to_string(),
                _ => l.target.clone(),
            },
            Val::File(p) => paths::display_name(p).to_string(),
            Val::Image(s) => s.clone(),
            Val::Date(ms, time) => zoned(*ms).map(|z| moment::format(&z, if *time { "L LT" } else { "L" })).unwrap_or_default(),
            v => v.written(),
        }
    }

    /// The name of its type, then those of the types it counts as.
    fn types(&self) -> &'static [&'static str] {
        match self {
            Val::Null => &["Null"],
            Val::Bool(_) => &["Boolean"],
            Val::Num(_) => &["Number"],
            Val::Str(_) | Val::Tag(_) | Val::Icon(_) => &["String"],
            Val::Url(_) => &["URL", "String"],
            Val::Link(_) => &["Link", "String"],
            Val::Image(_) => &["Image", "String"],
            Val::Html(_) => &["HTML", "String"],
            Val::List(_) => &["List"],
            Val::Map(_) => &["Object"],
            Val::Date(..) => &["Date"],
            Val::Duration(_) => &["Duration"],
            Val::File(_) => &["File"],
            Val::This => &["ThisFile", "File"],
            Val::Regex(..) => &["RegExp"],
            Val::Formulas => &["Formulas"],
            Val::Error(_) => &["Error"],
        }
    }

    /// From a property value: numbers, booleans, links and lists keep
    /// their type.
    pub fn from_prop(v: &PropValue) -> Val {
        match v {
            PropValue::List(items) => Val::List(items.iter().map(|s| from_scalar(s)).collect()),
            PropValue::Text(s) if s.is_empty() => Val::Null,
            PropValue::Text(s) => from_scalar(s),
            PropValue::Other(s) => serde_yaml_ng::from_str(s).map(|y: Yaml| from_yaml("", &y, "", None)).unwrap_or(Val::Str(s.clone())),
        }
    }
}

fn from_scalar(s: &str) -> Val {
    let number = s.contains(|c: char| c.is_ascii_digit()) && !s.contains(|c: char| c.is_ascii_alphabetic() && !matches!(c, 'e' | 'E'));
    match s {
        "true" => Val::Bool(true),
        "false" => Val::Bool(false),
        _ => s.parse().ok().filter(|_| number).map(Val::Num).unwrap_or_else(|| from_text(s, "", None)),
    }
}

fn from_text(s: &str, source: &str, files: Option<&Files>) -> Val {
    if let Some(l) = link_of(s, source, files) {
        Val::Link(l)
    } else if is_url(s) {
        Val::Url(s.into())
    } else if let Some((ms, time)) = date_of(s) {
        Val::Date(ms, time)
    } else {
        Val::Str(s.into())
    }
}

/// The value of the property `key`, in the note at `source`.
fn from_yaml(key: &str, v: &Yaml, source: &str, files: Option<&Files>) -> Val {
    let tag = |s: &str| Val::Tag(if s.starts_with('#') { s.into() } else { format!("#{s}") });
    let tags = key.eq_ignore_ascii_case("tags");
    match v {
        Yaml::String(s) if tags => Val::List(vec![tag(s)]),
        Yaml::Sequence(l) if tags && l.iter().all(|x| x.is_string() || x.is_null()) => Val::List(l.iter().filter_map(Yaml::as_str).map(tag).collect()),
        Yaml::Null => Val::Null,
        Yaml::Bool(b) => Val::Bool(*b),
        Yaml::Number(n) => Val::Num(n.as_f64().unwrap_or(f64::NAN)),
        Yaml::String(s) => from_text(s, source, files),
        Yaml::Sequence(l) => Val::List(l.iter().map(|x| from_yaml("", x, source, files)).collect()),
        Yaml::Mapping(m) => Val::Map(m.iter().map(|(k, v)| (k.as_str().map(str::to_string).unwrap_or_else(|| links::yaml_scalar(k).unwrap_or_default()), v)).map(|(k, v)| (k.clone(), from_yaml(&k, v, source, files))).collect()),
        Yaml::Tagged(t) => from_yaml(key, &t.value, source, files),
    }
}

fn bool_num(a: bool) -> f64 {
    f64::from(u8::from(a))
}

/// The order of rows by a value: what has none comes last, whichever way
/// round the others are.
pub fn sort_order(a: &Val, b: &Val, asc: bool) -> Ordering {
    let o = match (a, b) {
        (Val::Null, Val::Null) => return Ordering::Equal,
        (Val::Bool(_), _) | (_, Val::Bool(_)) => a.truthy().cmp(&b.truthy()),
        (Val::Null, _) => return Ordering::Greater,
        (_, Val::Null) => return Ordering::Less,
        _ => compare(a, b),
    };
    if asc { o } else { o.reverse() }
}

/// Order for sorting: numbers and dates by value, the rest as text, with
/// nothing last.
pub fn compare(a: &Val, b: &Val) -> Ordering {
    match (a, b) {
        (Val::Null, Val::Null) => Ordering::Equal,
        (Val::Null, _) => Ordering::Greater,
        (_, Val::Null) => Ordering::Less,
        (Val::Num(x), Val::Num(y)) => x.partial_cmp(y).unwrap_or(Ordering::Equal),
        (Val::Date(x, _), Val::Date(y, _)) => x.cmp(y),
        (Val::Duration(x), Val::Duration(y)) => span_ms(x).cmp(&span_ms(y)),
        _ => {
            let shown = |v: &Val| match v {
                Val::Link(Link { display: Some(d), .. }) => d.clone(),
                v => v.written(),
            };
            vault::collate(&shown(a), &shown(b))
        }
    }
}

/// Text as a number, the JavaScript way.
fn js_num(s: &str) -> f64 {
    let s = s.trim();
    if s.is_empty() { 0.0 } else { s.parse().unwrap_or(f64::NAN) }
}

fn loose_to(a: &Val, b: &Val) -> bool {
    match (a, b) {
        (Val::Link(x), Val::Link(y)) => match (&x.path, &y.path) {
            (Some(p), Some(q)) => p == q,
            _ => x.target == y.target,
        },
        (Val::Link(x), Val::File(p)) => x.path.as_ref() == Some(p),
        (Val::Link(_), _) if b.text().is_some() => link_of(b.text().unwrap_or(""), "", None).is_some_and(|l| loose_to(a, &Val::Link(l))),
        (Val::Link(_), _) => false,
        (Val::List(x), Val::List(y)) => x.len() == y.len() && x.iter().zip(y).all(|(a, b)| equal(a, b)),
        (Val::List(x), _) => x.len() == 1 && equal(&x[0], b),
        (Val::Date(d, time), _) => {
            let other = match b {
                Val::Date(e, t) => Some((*e, *t)),
                b => b.text().and_then(date_of),
            };
            other.is_some_and(|(e, t)| if *time && t { *d == e } else { format_date(*d, false) == format_date(e, false) })
        }
        (Val::Duration(x), Val::Duration(y)) => span_ms(x) == span_ms(y),
        (Val::Duration(x), _) => b.text().and_then(span_of).is_some_and(|y| span_ms(x) == span_ms(&y)),
        (Val::File(p), _) => b.text() == Some(p),
        (Val::Num(x), Val::Num(y)) => x == y,
        (Val::Bool(x), Val::Num(y)) | (Val::Num(y), Val::Bool(x)) => bool_num(*x) == *y,
        (Val::Num(x), _) => b.text().is_some_and(|s| js_num(s) == *x),
        (Val::Bool(x), _) => b.text().is_some_and(|s| js_num(s) == bool_num(*x)),
        _ => a.text().is_some() && a.text() == b.text(),
    }
}

pub fn equal(a: &Val, b: &Val) -> bool {
    a == b || loose_to(a, b) || loose_to(b, a)
}

fn tag_matches(tag: &str, want: &str) -> bool {
    let (t, w) = (tag.trim_start_matches('#').to_lowercase(), want.trim_start_matches('#').to_lowercase());
    t.strip_prefix(&w).is_some_and(|r| r.is_empty() || r.starts_with('/'))
}

fn includes(list: &[Val], v: &Val) -> bool {
    list.iter().any(|x| match (x, v.text()) {
        (Val::Tag(t), Some(s)) => tag_matches(t, s),
        _ => equal(v, x),
    })
}

// ---- rows -------------------------------------------------------------------

/// A link in a file.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RowLink {
    /// As written, with any `#heading`.
    pub target: String,
    pub display: String,
    pub path: Option<String>,
    pub embed: bool,
}

/// A file as Bases sees it.
#[derive(Debug, Clone, Default)]
pub struct Row {
    pub path: String,
    pub size: u64,
    pub ctime: i64,
    pub mtime: i64,
    /// Tags without `#`.
    pub tags: Vec<String>,
    pub links: Vec<RowLink>,
    pub props: Vec<(String, PropValue)>,
    /// The properties with their types, as the note has them.
    pub yaml: Vec<(String, Yaml)>,
}

impl Row {
    pub fn prop(&self, key: &str, files: Option<&Files>) -> Val {
        fn find<'a, T>(list: &'a [(String, T)], key: &str) -> Option<&'a (String, T)> {
            list.iter().find(|(k, _)| k == key).or_else(|| list.iter().find(|(k, _)| k.to_lowercase() == key.to_lowercase()))
        }
        if let Some((k, v)) = find(&self.yaml, key) {
            return from_yaml(k, v, &self.path, files);
        }
        find(&self.props, key).map_or(Val::Null, |(_, v)| Val::from_prop(v))
    }

    fn note(&self, files: Option<&Files>) -> Val {
        if self.yaml.is_empty() {
            return Val::Map(self.props.iter().map(|(k, v)| (k.clone(), Val::from_prop(v))).collect());
        }
        Val::Map(self.yaml.iter().map(|(k, v)| (k.clone(), from_yaml(k, v, &self.path, files))).collect())
    }

    /// `file.<f>`.
    pub fn file_field(&self, f: &str, files: Option<&Files>) -> Option<Val> {
        let p = &self.path;
        let links = |embeds: bool| {
            let all = self.links.iter().filter(|l| l.embed || !embeds);
            Val::List(all.map(|l| Val::Link(Link { target: l.target.clone(), display: Some(l.display.clone()).filter(|d| !d.is_empty()), path: l.path.clone() })).collect())
        };
        Some(match f.to_lowercase().as_str() {
            "file" => Val::File(p.clone()),
            "name" => Val::Str(paths::display_name(p).to_string()),
            "basename" => Val::Str(paths::stem(p).to_string()),
            "fullname" => Val::Str(paths::basename(p).to_string()),
            "path" => Val::Str(p.clone()),
            "folder" => Val::Str(p.rsplit_once('/').map_or("/", |x| x.0).to_string()),
            "ext" => Val::Str(paths::extension(p).to_string()),
            "size" => Val::Num(self.size as f64),
            "ctime" => Val::Date(self.ctime, true),
            "mtime" => Val::Date(self.mtime, true),
            "tags" => Val::List(self.tags.iter().map(|t| Val::Tag(format!("#{t}"))).collect()),
            "links" => links(false),
            "embeds" => links(true),
            "backlinks" => {
                let from = files.map(|x| x.backlinks(p)).unwrap_or_default();
                Val::List(from.iter().map(|b| Val::Link(Link { target: b.clone(), display: Some(paths::display_name(b).to_string()), path: Some(b.clone()) })).collect())
            }
            "properties" => self.note(files),
            _ => return None,
        })
    }
}

/// The files of the vault, for looking links up.
#[derive(Debug, Default)]
pub struct Files {
    rows: Rc<Vec<Row>>,
    by_path: HashMap<String, usize>,
    by_name: HashMap<String, Vec<usize>>,
    back: OnceCell<HashMap<String, Vec<String>>>,
}

impl Files {
    pub fn new(rows: Rc<Vec<Row>>) -> Rc<Files> {
        let mut f = Files { rows: rows.clone(), ..Default::default() };
        for (i, r) in rows.iter().enumerate() {
            f.by_path.insert(r.path.to_lowercase(), i);
            f.by_name.entry(paths::basename(&r.path).to_lowercase()).or_default().push(i);
        }
        Rc::new(f)
    }

    pub fn row(&self, path: &str) -> Option<&Row> {
        self.by_path.get(&path.to_lowercase()).map(|i| &self.rows[*i])
    }

    /// The file a link leads to.
    fn resolve(&self, target: &str, source: &str) -> Option<String> {
        let link = target.split(['#', '|']).next().unwrap_or("").trim().to_lowercase();
        if link.is_empty() {
            return (!source.is_empty()).then(|| source.to_string());
        }
        let link = link.trim_start_matches('/');
        let dir = paths::dirname(source);
        for l in [link.to_string(), format!("{link}.md")] {
            if l.starts_with("./") || l.starts_with("../") {
                let mut at: Vec<&str> = dir.split('/').filter(|s| !s.is_empty()).collect();
                for s in l.split('/') {
                    match s {
                        "." => {}
                        ".." => drop(at.pop()),
                        s => at.push(s),
                    }
                }
                if let Some(r) = self.row(&at.join("/")) {
                    return Some(r.path.clone());
                }
                continue;
            }
            let Some(list) = self.by_name.get(paths::basename(&l)) else { continue };
            let ends = |p: &str| p == l || p.strip_suffix(l.as_str()).is_some_and(|h| h.ends_with('/'));
            let mut found: Vec<&Row> = list.iter().map(|i| &self.rows[*i]).filter(|r| ends(&r.path.to_lowercase())).collect();
            found.sort_by_key(|r| (r.path.to_lowercase() != l, paths::dirname(&r.path) != dir, r.path.matches('/').count(), r.path.len()));
            if let Some(r) = found.first() {
                return Some(r.path.clone());
            }
        }
        None
    }

    fn backlinks(&self, path: &str) -> Vec<String> {
        let all = self.back.get_or_init(|| {
            let mut m: HashMap<String, Vec<String>> = HashMap::new();
            for r in self.rows.iter() {
                for to in r.links.iter().filter_map(|l| l.path.as_ref()) {
                    let v = m.entry(to.clone()).or_default();
                    if v.last() != Some(&r.path) {
                        v.push(r.path.clone());
                    }
                }
            }
            m
        });
        all.get(path).cloned().unwrap_or_default()
    }
}

// ---- expressions ------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Num(f64),
    Str(String),
    Regex(String, String),
    Ident(String),
    Op(&'static str),
}

fn lex(s: &str) -> Result<Vec<Tok>, String> {
    let mut out: Vec<Tok> = vec![];
    let c: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < c.len() {
        let ch = c[i];
        // Where a value starts, a slash starts a regular expression.
        let starts = !matches!(out.last(), Some(Tok::Num(_) | Tok::Str(_) | Tok::Regex(..) | Tok::Ident(_) | Tok::Op(")" | "]")));
        if ch.is_whitespace() {
            i += 1;
        } else if ch.is_ascii_digit() || (ch == '.' && starts && c.get(i + 1).is_some_and(char::is_ascii_digit)) {
            let st = i;
            while i < c.len() && (c[i].is_ascii_digit() || c[i] == '.' && c.get(i + 1).is_some_and(char::is_ascii_digit)) {
                i += 1;
            }
            out.push(Tok::Num(c[st..i].iter().collect::<String>().parse().map_err(|_| "bad number")?));
        } else if ch == '/' && starts {
            let mut v = String::new();
            let mut class = false;
            i += 1;
            while i < c.len() && (c[i] != '/' || class) {
                match c[i] {
                    '[' => class = true,
                    ']' => class = false,
                    '\\' if i + 1 < c.len() => {
                        v.push('\\');
                        i += 1;
                    }
                    _ => {}
                }
                v.push(c[i]);
                i += 1;
            }
            if i >= c.len() {
                return Err("unclosed regular expression".into());
            }
            i += 1;
            let st = i;
            while i < c.len() && c[i].is_ascii_alphabetic() {
                i += 1;
            }
            out.push(Tok::Regex(v, c[st..i].iter().collect()));
        } else if ch == '"' || ch == '\'' {
            let mut v = String::new();
            i += 1;
            while i < c.len() && c[i] != ch {
                if c[i] == '\\' && i + 1 < c.len() {
                    i += 1;
                    match c[i] {
                        'n' => v.push('\n'),
                        't' => v.push('\t'),
                        'r' => v.push('\r'),
                        'u' if i + 4 < c.len() => {
                            let hex: String = c[i + 1..i + 5].iter().collect();
                            v.push(u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32).unwrap_or('\u{fffd}'));
                            i += 4;
                        }
                        x => v.push(x),
                    }
                } else {
                    v.push(c[i]);
                }
                i += 1;
            }
            if i >= c.len() {
                return Err("unclosed string".into());
            }
            i += 1;
            out.push(Tok::Str(v));
        } else if ch.is_alphabetic() || ch == '_' || ch == '$' {
            let st = i;
            while i < c.len() && (c[i].is_alphanumeric() || c[i] == '_' || c[i] == '$') {
                i += 1;
            }
            out.push(Tok::Ident(c[st..i].iter().collect()));
        } else {
            let two: String = c[i..(i + 2).min(c.len())].iter().collect();
            let op = ["==", "!=", ">=", "<=", "&&", "||"].into_iter().find(|o| *o == two);
            if let Some(o) = op {
                out.push(Tok::Op(o));
                i += 2;
            } else {
                let o = ["(", ")", "[", "]", ",", ".", "!", "<", ">", "+", "-", "*", "/", "%"].into_iter().find(|o| o.starts_with(ch)).ok_or_else(|| format!("unexpected '{ch}'"))?;
                out.push(Tok::Op(o));
                i += 1;
            }
        }
    }
    Ok(out)
}

#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    Lit(Val),
    Ident(String),
    Member(Box<Expr>, String),
    Call(Box<Expr>, Vec<Expr>),
    List(Vec<Expr>),
    Unary(&'static str, Box<Expr>),
    Binary(&'static str, Box<Expr>, Box<Expr>),
}

struct Parser {
    t: Vec<Tok>,
    i: usize,
}

impl Parser {
    fn peek(&self) -> Option<&Tok> {
        self.t.get(self.i)
    }
    fn eat(&mut self, op: &str) -> bool {
        if matches!(self.peek(), Some(Tok::Op(o)) if *o == op) {
            self.i += 1;
            true
        } else {
            false
        }
    }
    fn binary(&mut self, level: usize) -> Result<Expr, String> {
        const LEVELS: [&[&str]; 6] = [&["||"], &["&&"], &["==", "!="], &[">", "<", ">=", "<="], &["+", "-"], &["*", "/", "%"]];
        if level == LEVELS.len() {
            return self.unary();
        }
        let mut l = self.binary(level + 1)?;
        loop {
            let op = match self.peek() {
                Some(Tok::Op(o)) if LEVELS[level].contains(o) => *o,
                _ => return Ok(l),
            };
            self.i += 1;
            let r = self.binary(level + 1)?;
            l = Expr::Binary(op, Box::new(l), Box::new(r));
        }
    }
    fn unary(&mut self) -> Result<Expr, String> {
        if self.eat("!") {
            return Ok(Expr::Unary("!", Box::new(self.unary()?)));
        }
        if self.eat("-") {
            return Ok(Expr::Unary("-", Box::new(self.unary()?)));
        }
        self.postfix()
    }
    fn args(&mut self, close: &str) -> Result<Vec<Expr>, String> {
        let mut v = vec![];
        if self.eat(close) {
            return Ok(v);
        }
        loop {
            v.push(self.binary(0)?);
            if self.eat(close) {
                return Ok(v);
            }
            if !self.eat(",") {
                return Err(format!("expected ',' or '{close}'"));
            }
        }
    }
    fn postfix(&mut self) -> Result<Expr, String> {
        let mut e = match self.t.get(self.i).cloned() {
            Some(Tok::Num(n)) => {
                self.i += 1;
                Expr::Lit(Val::Num(n))
            }
            Some(Tok::Str(s)) => {
                self.i += 1;
                Expr::Lit(Val::Str(s))
            }
            Some(Tok::Regex(r, f)) => {
                self.i += 1;
                Expr::Lit(Val::Regex(r, f))
            }
            Some(Tok::Ident(id)) => {
                self.i += 1;
                match id.as_str() {
                    "true" => Expr::Lit(Val::Bool(true)),
                    "false" => Expr::Lit(Val::Bool(false)),
                    "null" => Expr::Lit(Val::Null),
                    _ => Expr::Ident(id),
                }
            }
            Some(Tok::Op("(")) => {
                self.i += 1;
                let e = self.binary(0)?;
                if !self.eat(")") {
                    return Err("expected ')'".into());
                }
                e
            }
            Some(Tok::Op("[")) => {
                self.i += 1;
                Expr::List(self.args("]")?)
            }
            t => return Err(format!("unexpected {t:?}")),
        };
        loop {
            if self.eat(".") {
                match self.t.get(self.i).cloned() {
                    Some(Tok::Ident(m)) => {
                        self.i += 1;
                        e = Expr::Member(Box::new(e), m);
                    }
                    _ => return Err("expected a name after '.'".into()),
                }
            } else if self.eat("(") {
                e = Expr::Call(Box::new(e), self.args(")")?);
            } else if self.eat("[") {
                let idx = self.binary(0)?;
                if !self.eat("]") {
                    return Err("expected ']'".into());
                }
                e = Expr::Call(Box::new(Expr::Member(Box::new(e), "__index".into())), vec![idx]);
            } else {
                return Ok(e);
            }
        }
    }
}

pub fn parse_expr(s: &str) -> Result<Expr, String> {
    let mut p = Parser { t: lex(s)?, i: 0 };
    let e = p.binary(0)?;
    if p.i != p.t.len() {
        return Err(format!("unexpected {:?}", p.t[p.i]));
    }
    Ok(e)
}

/// What expressions are evaluated against.
#[derive(Clone)]
pub struct Ctx<'a> {
    pub row: &'a Row,
    /// `this`: the file showing the base (the note embedding it, or the
    /// base file itself).
    pub this: Option<&'a Row>,
    pub formulas: &'a HashMap<String, Expr>,
    pub files: Option<&'a Files>,
    pub now: i64,
    /// Formulas being evaluated (to stop cycles).
    pub depth: usize,
    /// `value`, `index` and the like, within `map()` and `filter()`.
    pub vars: Vec<(&'static str, Val)>,
}

/// The value of an expression; what went wrong is a value too.
pub fn eval(e: &Expr, cx: &Ctx) -> Val {
    match value(e, cx) {
        Ok(v) => v,
        Err(Stop::Null) => Val::Null,
        Err(Stop::Error(e)) => Val::Error(e),
    }
}

/// [`eval`], where having nothing to work with is no mistake.
fn value(e: &Expr, cx: &Ctx) -> R {
    match try_eval(e, cx) {
        Err(Stop::Null) => Ok(Val::Null),
        r => r,
    }
}

fn try_eval(e: &Expr, cx: &Ctx) -> R {
    Ok(match e {
        Expr::Lit(v) => v.clone(),
        Expr::List(v) => Val::List(v.iter().map(|x| value(x, cx)).collect::<R<_>>()?),
        Expr::Ident(id) => {
            if let Some((_, v)) = cx.vars.iter().rev().find(|(n, _)| n == id) {
                return Ok(v.clone());
            }
            match id.to_lowercase().as_str() {
                "file" => Val::File(cx.row.path.clone()),
                "note" => cx.row.note(cx.files),
                "formula" => Val::Formulas,
                "this" if cx.this.is_some() => Val::This,
                "this" => Val::Null,
                _ => cx.row.prop(id, cx.files),
            }
        }
        Expr::Member(recv, name) => member(&value(recv, cx)?, name, cx)?,
        Expr::Unary(op, x) => match (*op, value(x, cx)?) {
            (_, Val::Null) => Val::Null,
            ("!", v) => Val::Bool(!v.truthy()),
            (_, Val::Num(n)) => Val::Num(-n),
            (_, v) => return err(format!("Unable to negate {}", v.written())),
        },
        Expr::Binary("&&", a, b) => Val::Bool(value(a, cx)?.truthy() && value(b, cx)?.truthy()),
        Expr::Binary("||", a, b) => Val::Bool(value(a, cx)?.truthy() || value(b, cx)?.truthy()),
        Expr::Binary(op, a, b) => binary(op, value(a, cx)?, value(b, cx)?)?,
        Expr::Call(callee, args) => call(callee, args, cx)?,
    })
}

/// The value of the formula `name`.
pub fn formula(name: &str, cx: &Ctx) -> Val {
    if cx.depth > 16 {
        return Val::Error("Formulas cannot refer to themselves.".into());
    }
    let e = cx.formulas.get(name).or_else(|| cx.formulas.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, e)| e));
    e.map_or(Val::Null, |e| eval(e, &Ctx { depth: cx.depth + 1, vars: vec![], ..cx.clone() }))
}

/// `f` with the file at `path`.
fn with_file<T>(path: &str, cx: &Ctx, f: impl FnOnce(&Row) -> T) -> T {
    if path == cx.row.path {
        return f(cx.row);
    }
    if let Some(t) = cx.this.filter(|t| t.path == path) {
        return f(t);
    }
    match cx.files.and_then(|x| x.row(path)) {
        Some(r) => f(r),
        None => f(&Row { path: path.into(), ..Default::default() }),
    }
}

fn get<'a>(m: &'a [(String, Val)], key: &str) -> Option<&'a Val> {
    let (k, low) = (m.iter().find(|(k, _)| k == key), key.to_lowercase());
    k.or_else(|| m.iter().find(|(k, _)| k.to_lowercase() == low)).map(|(_, v)| v)
}

fn member(v: &Val, name: &str, cx: &Ctx) -> R {
    let low = name.to_lowercase();
    let found = match v {
        Val::Null => Some(Val::Null),
        Val::Formulas => match formula(name, cx) {
            Val::Error(e) => return err(e),
            v => Some(v),
        },
        Val::This => cx.this.map(|t| match low.as_str() {
            "file" => Val::File(t.path.clone()),
            "note" => t.note(cx.files),
            _ => t.prop(name, cx.files),
        }),
        Val::Map(m) => Some(get(m, name).cloned().unwrap_or(Val::Null)),
        Val::File(p) => with_file(p, cx, |r| r.file_field(&low, cx.files)),
        Val::List(l) if low == "length" => Some(Val::Num(l.len() as f64)),
        Val::Date(ms, _) => zoned(*ms).and_then(|z| {
            Some(Val::Num(match low.as_str() {
                "year" => z.year() as f64,
                "month" => z.month() as f64,
                "day" => z.day() as f64,
                "hour" => z.hour() as f64,
                "minute" => z.minute() as f64,
                "second" => z.second() as f64,
                "millisecond" => z.millisecond() as f64,
                "timestamp" => *ms as f64,
                _ => return None,
            }))
        }),
        Val::Duration(s) => {
            let per = match low.as_str() {
                "milliseconds" => Some(1.0),
                "seconds" => Some(1e3),
                "minutes" => Some(6e4),
                "hours" => Some(3.6e6),
                "days" => Some(8.64e7),
                "weeks" => Some(7.0 * 8.64e7),
                "months" => Some(365.25 / 12.0 * 8.64e7),
                "years" => Some(365.25 * 8.64e7),
                _ => None,
            };
            per.map(|p| Val::Num(span_ms(s) as f64 / p))
        }
        v if low == "length" => v.text().map(|s| Val::Num(s.encode_utf16().count() as f64)),
        _ => None,
    };
    found.map_or_else(|| err(format!("There is no \"{name}\" in {}", v.types()[0])), Ok)
}

fn binary(op: &str, a: Val, b: Val) -> R {
    match op {
        "==" => return Ok(Val::Bool(equal(&a, &b))),
        "!=" => return Ok(Val::Bool(!equal(&a, &b))),
        ">" | "<" | ">=" | "<=" => {
            if a == Val::Null || b == Val::Null {
                return Ok(Val::Null);
            }
            // A number, or text.
            let side = |v: &Val, like: &Val| match (v, like) {
                (Val::Num(n), _) => Ok(*n),
                (Val::Date(d, _), _) => Ok(*d as f64),
                (Val::Duration(s), _) => Ok(span_ms(s) as f64),
                (v, Val::Date(..)) if v.text().and_then(date_of).is_some() => Ok(v.text().and_then(date_of).map_or(0.0, |d| d.0 as f64)),
                (v, Val::Duration(_)) if v.text().and_then(span_of).is_some() => Ok(v.text().and_then(span_of).map_or(0.0, |s| span_ms(&s) as f64)),
                (v, _) => Err(v.written()),
            };
            let o = match (side(&a, &Val::Null), side(&b, &a)) {
                (Err(x), Err(y)) => Some(x.encode_utf16().cmp(y.encode_utf16())),
                (x, y) => {
                    let n = |v: Result<f64, String>| v.unwrap_or_else(|s| js_num(&s));
                    n(x).partial_cmp(&n(y))
                }
            };
            return Ok(Val::Bool(o.is_some_and(|o| match op {
                ">" => o == Ordering::Greater,
                "<" => o == Ordering::Less,
                ">=" => o != Ordering::Less,
                _ => o != Ordering::Greater,
            })));
        }
        _ => {}
    }
    let sign = if op == "-" { -1.0 } else { 1.0 };
    Ok(match (op, &a, &b) {
        ("+", Val::Num(x), Val::Num(y)) => Val::Num(x + y),
        ("-", Val::Num(x), Val::Num(y)) => Val::Num(x - y),
        ("*", Val::Num(x), Val::Num(y)) => Val::Num(x * y),
        ("/", Val::Num(x), Val::Num(y)) => Val::Num(x / y),
        ("%", Val::Num(x), Val::Num(y)) => Val::Num(x % y),
        ("+" | "-", Val::Date(d, time), _) if matches!(b, Val::Duration(_)) || b.text().and_then(span_of).is_some() => {
            let s = match &b {
                Val::Duration(s) => *s,
                b => b.text().and_then(span_of).unwrap_or_default(),
            };
            Val::Date(add_span(*d, &s, sign), *time || s[3..].iter().any(|x| *x != 0.0))
        }
        ("*" | "/", Val::Duration(s), Val::Num(n)) => Val::Duration(s.map(|x| if op == "*" { x * n } else { x / n })),
        ("+" | "-", Val::Duration(x), Val::Duration(y)) => Val::Duration(std::array::from_fn(|i| x[i] + sign * y[i])),
        ("+", Val::List(x), Val::List(y)) => Val::List(x.iter().chain(y).cloned().collect()),
        ("+", x, y) if x.text().is_some() || y.text().is_some() => {
            let t = |v: &Val| if *v == Val::Null { String::new() } else { v.written() };
            Val::Str(t(x) + &t(y))
        }
        ("-", Val::Date(x, _), Val::Date(y, _)) => Val::Duration([0.0, 0.0, 0.0, 0.0, 0.0, 0.0, (x - y) as f64]),
        (_, Val::Null, _) | (_, _, Val::Null) => Val::Null,
        (_, x, y) => return err(format!("Invalid operator between {} and {}", x.types()[0], y.types()[0])),
    })
}

/// The arguments of a function.
struct Args<'a> {
    f: &'a str,
    v: Vec<Val>,
}

impl Args<'_> {
    /// Between `min` and `max` of them.
    fn count(&self, min: usize, max: usize) -> R<()> {
        if self.v.len() < min {
            return err(format!("Not enough arguments for function \"{}\"", self.f));
        }
        if self.v.len() > max {
            return err(format!("Too many arguments for function \"{}\"", self.f));
        }
        Ok(())
    }

    fn get<T>(&self, i: usize, kind: &str, f: impl Fn(&Val) -> Option<T>) -> R<T> {
        match self.v.get(i) {
            None => err(format!("Not enough arguments for function \"{}\"", self.f)),
            Some(v) => match f(v) {
                Some(t) => Ok(t),
                None if *v == Val::Null => Err(Stop::Null),
                None => err(format!("Type error in \"{}\". Expected {kind}, given {}.", self.f, v.types()[0])),
            },
        }
    }

    fn text(&self, i: usize) -> R<String> {
        self.get(i, "String", |v| v.text().map(str::to_string))
    }

    fn num(&self, i: usize) -> R<f64> {
        self.get(i, "Number", |v| if let Val::Num(n) = v { Some(*n) } else { None })
    }

    fn opt_num(&self, i: usize) -> R<Option<f64>> {
        match self.v.get(i) {
            None | Some(Val::Null) => Ok(None),
            _ => self.num(i).map(Some),
        }
    }

    /// All of them, none missing.
    fn all(&self) -> R<&[Val]> {
        if self.v.contains(&Val::Null) { Err(Stop::Null) } else { Ok(&self.v) }
    }

    fn texts(&self) -> R<Vec<String>> {
        (0..self.v.len()).map(|i| self.text(i)).collect()
    }
}

fn call(callee: &Expr, args: &[Expr], cx: &Ctx) -> R {
    let (subject, name) = match callee {
        Expr::Ident(f) => (None, f.as_str()),
        Expr::Member(recv, f) => (Some(&**recv), f.as_str()),
        _ => return err("Invalid function"),
    };
    let low = name.to_lowercase();
    if name == "if" {
        let mut all: Vec<&Expr> = subject.into_iter().chain(args).collect();
        if !(2..=3).contains(&all.len()) {
            return err(format!("{} arguments for function \"if\"", if all.len() < 2 { "Not enough" } else { "Too many" }));
        }
        let test = value(all.remove(0), cx)?.truthy();
        return match (test, all.get(1)) {
            (true, _) => try_eval(all[0], cx),
            (false, Some(e)) => try_eval(e, cx),
            _ => Ok(Val::Null),
        };
    }
    let Some(subject) = subject else {
        let v = args.iter().map(|x| value(x, cx)).collect::<R<_>>()?;
        return global(&low, Args { f: name, v }, cx);
    };
    let r = value(subject, cx)?;
    if name == "__index" {
        let i = value(args.first().unwrap_or(&Expr::Lit(Val::Null)), cx)?;
        return index(&r, &i, cx);
    }
    // These take an expression rather than its value.
    let with = |vars: Vec<(&'static str, Val)>| {
        let mut c = cx.clone();
        c.vars.extend(vars);
        c
    };
    let one = |n: usize| if args.len() == n { Ok(()) } else { Args { f: name, v: args.iter().map(|_| Val::Null).collect() }.count(n, n) };
    match (&r, low.as_str()) {
        (Val::List(l), "map" | "filter") => {
            one(1)?;
            let mut out = vec![];
            for (i, x) in l.iter().enumerate() {
                let v = value(&args[0], &with(vec![("index", Val::Num(i as f64)), ("value", x.clone())]))?;
                if low == "map" {
                    out.push(v);
                } else if v.truthy() {
                    out.push(x.clone());
                }
            }
            return Ok(Val::List(out));
        }
        (Val::List(l), "reduce") => {
            one(2)?;
            let mut acc = value(&args[1], cx)?;
            for (i, x) in l.iter().enumerate() {
                acc = value(&args[0], &with(vec![("index", Val::Num(i as f64)), ("value", x.clone()), ("acc", acc)]))?;
            }
            return Ok(acc);
        }
        (Val::Map(m), "map" | "filter") => {
            one(1)?;
            let (mut list, mut kept) = (vec![], vec![]);
            for (k, x) in m {
                let v = value(&args[0], &with(vec![("key", Val::Str(k.clone())), ("value", x.clone())]))?;
                if v.truthy() {
                    kept.push((k.clone(), x.clone()));
                }
                list.push(v);
            }
            return Ok(if low == "map" { Val::List(list) } else { Val::Map(kept) });
        }
        _ => {}
    }
    let v = args.iter().map(|x| value(x, cx)).collect::<R<_>>()?;
    method(&r, &low, Args { f: name, v }, cx)
}

fn index(r: &Val, i: &Val, cx: &Ctx) -> R {
    Ok(match (r, i) {
        (Val::Null, _) | (_, Val::Null) => Val::Null,
        (Val::List(l), Val::Num(n)) => {
            let n = if *n < 0.0 { n + l.len() as f64 } else { *n };
            if n >= 0.0 && n.fract() == 0.0 { l.get(n as usize).cloned().unwrap_or(Val::Null) } else { Val::Null }
        }
        (Val::List(_), _) => return err(format!("Array index must be an integer. Got {}", i.types()[0])),
        (Val::Map(m), _) if i.text().is_some() => get(m, i.text().unwrap_or("")).cloned().unwrap_or(Val::Null),
        (_, Val::Num(n)) if r.text().is_some() => Val::Str(r.text().and_then(|s| s.chars().nth(*n as usize)).map(String::from).unwrap_or_default()),
        _ => match i.text() {
            Some(k) => member(r, k, cx)?,
            None => return err(format!("Invalid access: {}", i.written())),
        },
    })
}

fn global(f: &str, a: Args, cx: &Ctx) -> R {
    let nums = || -> R<Vec<f64>> { (0..a.v.len()).map(|i| a.num(i)).collect() };
    Ok(match f {
        "now" => Val::Date(cx.now, true),
        "today" => date_of(&format_date(cx.now, false)).map_or(Val::Null, |d| Val::Date(d.0, d.1)),
        "date" => {
            a.count(1, 1)?;
            if let Val::Date(..) = a.v[0] {
                return Ok(a.v[0].clone());
            }
            let s = a.text(0)?;
            let plain = matches!(s.len(), 8 | 12) && s.bytes().all(|b| b.is_ascii_digit());
            let s = match s.len() {
                8 if plain => format!("{}-{}-{}", &s[..4], &s[4..6], &s[6..]),
                12 if plain => format!("{}-{}-{}T{}:{}", &s[..4], &s[4..6], &s[6..8], &s[8..10], &s[10..]),
                _ => s,
            };
            date_of(&s).map_or(Val::Null, |(d, t)| Val::Date(d, t))
        }
        "random" => {
            use std::hash::{BuildHasher, Hasher};
            let n = std::collections::hash_map::RandomState::new().build_hasher().finish();
            Val::Num((n >> 11) as f64 / (1u64 << 53) as f64)
        }
        "min" => nums()?.into_iter().reduce(f64::min).map_or(Val::Null, Val::Num),
        "max" => nums()?.into_iter().reduce(f64::max).map_or(Val::Null, Val::Num),
        "list" => {
            a.count(1, 1)?;
            match &a.all()?[0] {
                v @ Val::List(_) => v.clone(),
                v => Val::List(vec![v.clone()]),
            }
        }
        "link" => {
            a.count(1, 2)?;
            let display = a.v.get(1).filter(|v| **v != Val::Null).map(Val::written);
            match &a.v[0] {
                Val::File(p) => return Ok(Val::Link(Link { target: p.clone(), display, path: Some(p.clone()) })),
                v @ Val::Url(_) if display.is_none() => return Ok(v.clone()),
                _ => {}
            }
            let s = a.text(0)?;
            match link_of(&s, "", cx.files) {
                Some(l) => Val::Link(l),
                None => Val::Link(make_link(&s, display, "", cx.files)),
            }
        }
        "number" => {
            a.count(1, 1)?;
            match &a.all()?[0] {
                Val::Num(n) => Val::Num(*n),
                Val::Bool(b) => Val::Num(bool_num(*b)),
                Val::Date(ms, _) => Val::Num(*ms as f64),
                v => {
                    let Some(s) = v.text() else { return err(format!("Unable to convert \"{}\" to a number.", v.types()[0])) };
                    // The number it starts with.
                    let t = s.trim_start();
                    let end = (1..=t.len()).rev().find(|n| t.is_char_boundary(*n) && t[..*n].ends_with(|c: char| c.is_ascii_digit() || c == '.') && t[..*n].parse::<f64>().is_ok());
                    match end.and_then(|n| t[..n].parse().ok()) {
                        Some(n) => Val::Num(n),
                        None => return err(format!("Unable to parse \"{s}\" as a number.")),
                    }
                }
            }
        }
        "duration" => {
            a.count(1, 1)?;
            span_of(&a.text(0)?).map_or(Val::Null, Val::Duration)
        }
        "image" => {
            a.count(1, 1)?;
            match &a.v[0] {
                Val::File(p) => Val::Image(p.clone()),
                Val::Link(l) => l.path.clone().map_or(Val::Null, Val::Image),
                _ => Val::Image(a.text(0)?),
            }
        }
        "icon" => Val::Icon(a.text(0)?),
        "html" => Val::Html(a.text(0)?),
        "escapehtml" => Val::Str(a.text(0)?.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&#039;")),
        "file" => {
            a.count(1, 1)?;
            match &a.v[0] {
                v @ Val::File(_) => v.clone(),
                Val::Link(l) => l.path.clone().map_or(Val::Null, Val::File),
                _ => cx.files.and_then(|x| x.resolve(&a.text(0).unwrap_or_default(), "")).map_or(Val::Null, Val::File),
            }
        }
        _ => return err(format!("Cannot find function \"{}\"", a.f)),
    })
}

fn regex(src: &str, flags: &str) -> R<fancy_regex::Regex> {
    let on: String = flags.chars().filter(|c| matches!(c, 'i' | 'm' | 's')).collect();
    let re = if on.is_empty() { src.to_string() } else { format!("(?{on}){src}") };
    fancy_regex::Regex::new(&re).or_else(|e| err(e.to_string()))
}

/// Where a slice of `len` things starts and ends.
fn slice(len: usize, start: f64, end: Option<f64>) -> std::ops::Range<usize> {
    let at = |n: f64| if n < 0.0 { (len as f64 + n).max(0.0) as usize } else { (n as usize).min(len) };
    let (s, e) = (at(start), end.map_or(len, at));
    s..e.max(s)
}

fn round(n: f64) -> f64 {
    (n + 0.5).floor()
}

fn method(r: &Val, m: &str, a: Args, cx: &Ctx) -> R {
    // What any value can do.
    match m {
        "tostring" => return Ok(Val::Str(r.written())),
        "istruthy" => return Ok(Val::Bool(r.truthy())),
        "istype" => {
            let t = a.text(0)?.to_lowercase();
            return Ok(Val::Bool(t == "any" || r.types().iter().any(|x| x.to_lowercase() == t)));
        }
        "isempty" => {
            let empty = match r {
                Val::Null => true,
                Val::List(l) => l.is_empty(),
                Val::Map(m) => m.is_empty(),
                Val::Num(_) | Val::Date(..) => false,
                v => match v.text() {
                    Some(s) => s.is_empty(),
                    None => return err(format!("\"isEmpty\" is not a function of {}", r.types()[0])),
                },
            };
            return Ok(Val::Bool(empty));
        }
        _ => {}
    }
    let this;
    let r = match r {
        Val::This => {
            this = Val::File(cx.this.map(|t| t.path.clone()).unwrap_or_default());
            &this
        }
        r => r,
    };
    let found = match r {
        Val::Null => Some(Val::Null),
        Val::Num(n) => number_method(*n, m, &a)?,
        Val::List(l) => list_method(l, m, &a)?,
        Val::Map(x) => match m {
            "keys" => Some(Val::List(x.iter().map(|(k, _)| Val::Str(k.clone())).collect())),
            "values" => Some(Val::List(x.iter().map(|(_, v)| v.clone()).collect())),
            _ => None,
        },
        Val::Regex(s, f) if m == "matches" => Some(Val::Bool(regex(s, f)?.is_match(&a.text(0)?).unwrap_or(false))),
        Val::Date(ms, time) => match m {
            "format" => Some(Val::Str(zoned(*ms).map(|z| moment::format(&z, &a.text(0).unwrap_or_default())).filter(|_| a.text(0).is_ok()).ok_or(Stop::Null)?)),
            "date" if *time => date_of(&format_date(*ms, false)).map(|d| Val::Date(d.0, d.1)),
            "date" => Some(r.clone()),
            "time" => zoned(*ms).map(|z| Val::Str(z.strftime("%H:%M:%S").to_string())),
            "relative" => Some(Val::Str(moment::from_now(*ms, cx.now))),
            _ => None,
        },
        Val::File(p) => file_method(p, m, &a, cx)?,
        Val::Link(l) if m == "linksto" => Some(Val::Bool(a.get(0, "File", |v| if let Val::File(p) = v { Some(p.clone()) } else { None })? == l.path.clone().unwrap_or_default())),
        Val::Link(l) if m == "asfile" => Some(l.path.clone().map_or(Val::Null, Val::File)),
        Val::Tag(t) if m == "matches" => Some(Val::Bool(tag_matches(t, &a.text(0)?))),
        v => match v.text() {
            Some(s) => text_method(s, v, m, &a)?,
            None => None,
        },
    };
    found.map_or_else(|| err(format!("\"{}\" is not a function of {}", a.f, r.types()[0])), Ok)
}

fn number_method(n: f64, m: &str, a: &Args) -> R<Option<Val>> {
    Ok(Some(match m {
        "round" => {
            let f = 10f64.powi(a.opt_num(0)?.unwrap_or(0.0).max(0.0) as i32);
            Val::Num(round(n * f) / f)
        }
        "floor" => Val::Num(n.floor()),
        "ceil" => Val::Num(n.ceil()),
        "abs" => Val::Num(n.abs()),
        "tofixed" => Val::Str(format!("{:.*}", a.num(0)?.clamp(0.0, 100.0) as usize, n)),
        _ => return Ok(None),
    }))
}

fn text_method(s: &str, v: &Val, m: &str, a: &Args) -> R<Option<Val>> {
    let low = s.to_lowercase();
    let chars = || s.chars().collect::<Vec<char>>();
    Ok(Some(match m {
        "startswith" => Val::Bool(s.starts_with(&a.text(0)?)),
        "endswith" => Val::Bool(s.ends_with(&a.text(0)?)),
        "contains" => {
            let q = a.text(0)?.to_lowercase();
            Val::Bool(!q.is_empty() && low.contains(&q))
        }
        "containsany" => Val::Bool(a.texts()?.iter().any(|q| low.contains(&q.to_lowercase()))),
        "containsall" => Val::Bool(a.texts()?.iter().all(|q| low.contains(&q.to_lowercase()))),
        "trim" if s.trim().len() == s.len() => v.clone(),
        "trim" => Val::Str(s.trim().to_string()),
        "lower" => Val::Str(low),
        "reverse" => Val::Str(s.chars().rev().collect()),
        "title" => {
            let cap = |w: &str| {
                let mut c = w.chars();
                c.next().map(|f| f.to_uppercase().collect::<String>() + &c.as_str().to_lowercase()).unwrap_or_default()
            };
            Val::Str(s.split(' ').map(cap).collect::<Vec<_>>().join(" "))
        }
        "repeat" => {
            let n = a.num(0)?;
            if !(0.0..=1e6).contains(&n) {
                return err(format!("Invalid count value: {}", fmt_num(n)));
            }
            Val::Str(s.repeat(n as usize))
        }
        "slice" => {
            let c = chars();
            Val::Str(c[slice(c.len(), a.num(0)?, a.opt_num(1)?)].iter().collect())
        }
        "replace" => {
            a.count(2, 2)?;
            let with = a.text(1)?;
            match &a.v[0] {
                Val::Regex(re, f) => {
                    let re_ = regex(re, f)?;
                    // `$1` and `$&`, as JavaScript has them.
                    let with = with.replace("$&", "${0}");
                    let groups = fancy_regex::Regex::new(r"\$(\d+)").expect("groups");
                    let with = groups.replace_all(&with, "$${$1}").into_owned();
                    Val::Str(re_.replacen(s, usize::from(!f.contains('g')), with.as_str()).into_owned())
                }
                _ => match a.text(0)? {
                    q if q.is_empty() => v.clone(),
                    q => Val::Str(s.replace(&q, &with)),
                },
            }
        }
        "split" => {
            a.count(1, 2)?;
            let parts: Vec<String> = match &a.v[0] {
                Val::Regex(re, f) => regex(re, f)?.split(s).map_while(Result::ok).map(str::to_string).collect(),
                _ => match a.text(0)? {
                    q if q.is_empty() => s.chars().map(String::from).collect(),
                    q => s.split(&q).map(str::to_string).collect(),
                },
            };
            let n = a.opt_num(1)?.map_or(usize::MAX, |n| n.max(0.0) as usize);
            Val::List(parts.into_iter().take(n).map(Val::Str).collect())
        }
        _ => return Ok(None),
    }))
}

fn list_method(l: &[Val], m: &str, a: &Args) -> R<Option<Val>> {
    let nums = || -> Vec<f64> { l.iter().filter_map(|v| if let Val::Num(n) = v { Some(*n) } else { None }).collect() };
    let dates = || {
        l.iter().filter_map(|v| match v {
            Val::Date(d, _) => Some(*d),
            Val::Str(s) => date_of(s).map(|d| d.0),
            _ => None,
        })
    };
    let num = |n: Option<f64>| n.map_or(Val::Null, Val::Num);
    let sum = |v: &[f64]| (!v.is_empty()).then(|| v.iter().sum::<f64>());
    // A list is a list of things to look for.
    let wanted = || match a.all() {
        Ok([Val::List(w)]) => w.clone(),
        _ => a.v.clone(),
    };
    Ok(Some(match m {
        "contains" => Val::Bool(includes(l, &a.get(0, "Any", |v| Some(v.clone()))?)),
        "containsany" => Val::Bool(wanted().iter().any(|v| includes(l, v))),
        "containsall" => Val::Bool(wanted().iter().all(|v| includes(l, v))),
        "join" => {
            let sep = a.text(0)?;
            Val::Str(l.iter().map(Val::written).collect::<Vec<_>>().join(&sep))
        }
        "reverse" => Val::List(l.iter().rev().cloned().collect()),
        "sort" => {
            let mut v = l.to_vec();
            v.sort_by(|a, b| match (a, b) {
                (Val::Num(x), Val::Num(y)) => x.total_cmp(y),
                _ => vault::collate(&a.written(), &b.written()),
            });
            Val::List(v)
        }
        "unique" => {
            let mut out: Vec<(String, &Val)> = vec![];
            for v in l {
                let t = v.written();
                if !out.iter().any(|(s, x)| *s == t && *x == v) {
                    out.push((t, v));
                }
            }
            Val::List(out.into_iter().map(|(_, v)| v.clone()).collect())
        }
        "flat" => {
            fn flat(l: &[Val], out: &mut Vec<Val>) {
                for v in l {
                    if let Val::List(x) = v { flat(x, out) } else { out.push(v.clone()) }
                }
            }
            let mut out = vec![];
            flat(l, &mut out);
            Val::List(out)
        }
        "slice" => Val::List(l[slice(l.len(), a.num(0)?, a.opt_num(1)?)].to_vec()),
        "sum" => num(sum(&nums())),
        "mean" => num(sum(&nums()).map(|s| s / l.len() as f64)),
        "min" => num(nums().into_iter().reduce(f64::min)),
        "max" => num(nums().into_iter().reduce(f64::max)),
        "median" => {
            let mut v = nums();
            v.sort_by(f64::total_cmp);
            let k = v.len() / 2;
            num(match v.len() {
                0 => None,
                n if n % 2 == 0 => Some((v[k] + v[k - 1]) / 2.0),
                _ => Some(v[k]),
            })
        }
        "stddev" => {
            let v = nums();
            let mean = sum(&v).map(|s| s / v.len() as f64);
            num(mean.map(|m| (v.iter().map(|x| (x - m).powi(2)).sum::<f64>() / v.len() as f64).sqrt()))
        }
        "earliest" => dates().min().map_or(Val::Null, |d| Val::Date(d, true)),
        "latest" => dates().max().map_or(Val::Null, |d| Val::Date(d, true)),
        _ => return Ok(None),
    }))
}

fn file_method(path: &str, m: &str, a: &Args, cx: &Ctx) -> R<Option<Val>> {
    Ok(Some(match m {
        "hastag" => {
            let want = a.texts()?;
            with_file(path, cx, |r| Val::Bool(r.tags.iter().any(|t| want.iter().any(|w| tag_matches(t, w)))))
        }
        "infolder" => {
            let f = paths::normalize(&a.text(0)?);
            Val::Bool(f.is_empty() || f == "/" || path.starts_with(&format!("{f}/")))
        }
        "haslink" => {
            a.count(1, 1)?;
            let (to, text) = match &a.v[0] {
                Val::File(p) => (Some(p.clone()), p.clone()),
                Val::This => (cx.this.map(|t| t.path.clone()), String::new()),
                Val::Link(l) => (l.path.clone(), l.target.clone()),
                _ => {
                    let t = a.text(0)?;
                    (cx.files.and_then(|f| f.resolve(&t, "")), t)
                }
            };
            with_file(path, cx, |r| Val::Bool(r.links.iter().any(|l| if to.is_some() { l.path == to } else { l.target == text })))
        }
        "hasproperty" => {
            let k = a.text(0)?;
            with_file(path, cx, |r| Val::Bool(r.props.iter().any(|(x, _)| *x == k)))
        }
        "aslink" => Val::Link(Link { target: path.into(), display: a.v.first().filter(|v| **v != Val::Null).map(Val::written), path: Some(path.into()) }),
        _ => return Ok(None),
    }))
}
