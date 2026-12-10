//! Properties: a note's frontmatter as typed values, and writing them back
//! as YAML. Types come from `.obsidian/types.json` (`{"types": {key:
//! type}}`) or are guessed from the value.

use crate::links::{self, PropValue, yaml_prop, yaml_scalar};
use serde_yaml_ng::{Mapping, Value as Yaml};
use std::ops::Range;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Text,
    List,
    Number,
    Checkbox,
    Date,
    DateTime,
    Tags,
    Aliases,
}

impl Kind {
    /// The name `types.json` uses.
    pub fn key(self) -> &'static str {
        match self {
            Kind::Text => "text",
            Kind::List => "multitext",
            Kind::Number => "number",
            Kind::Checkbox => "checkbox",
            Kind::Date => "date",
            Kind::DateTime => "datetime",
            Kind::Tags => "tags",
            Kind::Aliases => "aliases",
        }
    }

    pub fn from_key(s: &str) -> Option<Kind> {
        Some(match s {
            "text" => Kind::Text,
            "multitext" => Kind::List,
            "number" => Kind::Number,
            "checkbox" => Kind::Checkbox,
            "date" => Kind::Date,
            "datetime" => Kind::DateTime,
            "tags" => Kind::Tags,
            "aliases" => Kind::Aliases,
            _ => return None,
        })
    }

    /// The types offered in the property menu, with their labels.
    pub const MENU: [(Kind, &'static str); 6] =
        [(Kind::Text, "Text"), (Kind::List, "List"), (Kind::Number, "Number"), (Kind::Checkbox, "Checkbox"), (Kind::Date, "Date"), (Kind::DateTime, "Date & time")];

    pub fn is_list(self) -> bool {
        matches!(self, Kind::List | Kind::Tags | Kind::Aliases)
    }

    /// The icon shown before the key (Lucide names).
    pub fn icon(self) -> &'static str {
        match self {
            Kind::Text => "text",
            Kind::List => "list",
            Kind::Number => "binary",
            Kind::Checkbox => "check-square",
            Kind::Date => "calendar",
            Kind::DateTime => "clock",
            Kind::Tags => "tags",
            Kind::Aliases => "forward",
        }
    }
}

fn is_date(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 10 && b[4] == b'-' && b[7] == b'-' && s.chars().enumerate().all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit())
}

fn is_datetime(s: &str) -> bool {
    s.len() >= 16 && is_date(&s[..10]) && matches!(s.as_bytes()[10], b'T' | b' ') && s[11..].starts_with(|c: char| c.is_ascii_digit()) && s.as_bytes()[13] == b':'
}

/// The type of property `key` with value `v`: the vault's choice, or a
/// guess from the value.
pub fn kind_of(key: &str, v: &PropValue, types: &serde_json::Value) -> Kind {
    match key.to_lowercase().as_str() {
        "tags" => return Kind::Tags,
        "aliases" => return Kind::Aliases,
        "cssclasses" => return Kind::List,
        _ => {}
    }
    if let Some(k) = types["types"][key].as_str().and_then(Kind::from_key) {
        return k;
    }
    match v {
        PropValue::List(_) => Kind::List,
        PropValue::Other(_) => Kind::Text,
        PropValue::Text(s) => {
            let s = s.trim();
            if s == "true" || s == "false" {
                Kind::Checkbox
            } else if !s.is_empty() && s.parse::<f64>().is_ok() {
                Kind::Number
            } else if is_date(s) {
                Kind::Date
            } else if is_datetime(s) {
                Kind::DateTime
            } else {
                Kind::Text
            }
        }
    }
}

/// A YAML scalar for `s`, quoted when plain text would read differently.
pub fn scalar(s: &str, kind: Kind) -> String {
    if s.is_empty() {
        return String::new();
    }
    let plain_other = s == "true" || s == "false" || s == "null" || s == "~" || s.parse::<f64>().is_ok();
    let special = s.starts_with([' ', '#', '&', '*', '!', '|', '>', '\'', '"', '%', '@', '`', '{', '[', ']', '}', ',', '?', '-', ':'])
        || s.ends_with([' ', ':'])
        || s.contains(": ")
        || s.contains(" #")
        || s.contains('\n');
    // Links stay plain inside quotes so they are not read as nested lists.
    let link = s.starts_with("[[");
    let keep_plain = matches!(kind, Kind::Number | Kind::Checkbox | Kind::Date | Kind::DateTime) && plain_other;
    if !keep_plain && (special || link || plain_other) {
        format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n"))
    } else {
        s.to_string()
    }
}

/// `key: value` lines for one property. `old` is the value it had: list
/// items that stay keep their type, and text stays text.
fn emit(key: &str, v: &PropValue, old: Option<&Yaml>, types: &serde_json::Value) -> String {
    let one = |y: Yaml| serde_yaml_ng::to_string(&Mapping::from_iter([(Yaml::String(key.into()), y)])).unwrap_or_default();
    // Anything that would read back as something else goes in quotes.
    let checked = |s: &str, kind: Kind| {
        let out = scalar(s, kind);
        let typed = matches!(kind, Kind::Number | Kind::Checkbox);
        let same = match serde_yaml_ng::from_str::<Yaml>(&format!("a: {out}")).ok().as_ref().and_then(|m| m.get("a")) {
            Some(Yaml::String(x)) => x == s,
            Some(Yaml::Null) => s.is_empty(),
            Some(y) => typed && yaml_scalar(y).is_some(),
            None => false,
        };
        if same { out } else { serde_json::to_string(s).unwrap_or(out) }
    };
    let mut k = key.to_string();
    if serde_yaml_ng::from_str::<Yaml>(&format!("{k}: 1")).ok().as_ref().and_then(Yaml::as_mapping).is_none_or(|m| m.len() != 1 || !m.contains_key(key)) {
        k = serde_json::to_string(key).unwrap_or(k);
    }
    match v {
        PropValue::Other(s) => one(old.cloned().unwrap_or_else(|| Yaml::String(s.clone()))),
        PropValue::List(items) => {
            let mut out = format!("{k}:");
            let before: &[Yaml] = match old {
                Some(Yaml::Sequence(l)) => l,
                Some(y) => std::slice::from_ref(y),
                None => &[],
            };
            for it in items {
                out.push_str("\n  - ");
                match before.iter().find(|y| yaml_scalar(y).as_ref() == Some(it)) {
                    Some(y @ (Yaml::Number(_) | Yaml::Bool(_))) => out.push_str(&yaml_scalar(y).unwrap_or_default()),
                    Some(Yaml::Null) => {}
                    _ => out.push_str(&checked(it, Kind::Text)),
                }
            }
            out.push('\n');
            out
        }
        PropValue::Text(s) => {
            let mut kind = kind_of(key, v, types);
            if matches!(old, Some(Yaml::String(x)) if !x.is_empty()) && types["types"][key].is_null() && matches!(kind, Kind::Number | Kind::Checkbox) {
                kind = Kind::Text;
            }
            match checked(s, kind).as_str() {
                "" => format!("{k}:\n"),
                v => format!("{k}: {v}\n"),
            }
        }
    }
}

/// YAML for a list of properties (no fences).
pub fn to_yaml(props: &[(String, PropValue)], types: &serde_json::Value) -> String {
    props.iter().map(|(k, v)| emit(k, v, None, types)).collect()
}

/// The note's properties, if it has a frontmatter block (with valid YAML).
pub fn read(text: &str) -> Option<Vec<(String, PropValue)>> {
    let r = links::frontmatter_range(text)?;
    let props = links::parse_yaml(&text[links::frontmatter_inner(text, &r)])?;
    Some(props.iter().map(|(k, v)| (k.clone(), yaml_prop(v))).collect())
}

/// The lines of `yaml` each property takes, or several together when they
/// can't be told apart. `None` when the split would change their meaning.
fn segments(yaml: &str, whole: &[(String, Yaml)]) -> Option<Vec<(Range<usize>, Vec<String>)>> {
    let mut starts = vec![];
    let mut at = 0;
    for l in yaml.split_inclusive('\n') {
        let t = l.trim_end();
        if !(t.is_empty() || t == "-" || t.starts_with([' ', '\t', '#', ']', '}']) || t.starts_with("- ")) {
            starts.push(at);
        }
        at += l.len();
    }
    starts.push(yaml.len());
    let mut out = vec![];
    let mut seen = 0;
    let mut i = 0;
    while i + 1 < starts.len() {
        let (j, found) = (i + 1..starts.len()).find_map(|j| {
            let found = links::parse_yaml(&yaml[starts[i]..starts[j]]).filter(|p| !p.is_empty())?;
            whole[seen..].starts_with(&found).then_some((j, found))
        })?;
        seen += found.len();
        out.push((starts[i]..starts[j], found.into_iter().map(|p| p.0).collect()));
        i = j;
    }
    (seen == whole.len()).then_some(out)
}

/// `text` with the properties `props` (a frontmatter block is added when
/// missing, removed when `props` is empty). Properties that did not change
/// keep their lines just as they are. Text whose YAML can't be read is not
/// changed.
pub fn write(text: &str, props: &[(String, PropValue)], types: &serde_json::Value) -> String {
    let Some(r) = links::frontmatter_range(text) else {
        return if props.is_empty() { text.to_string() } else { format!("---\n{}---\n{text}", to_yaml(props, types)) };
    };
    let inner = links::frontmatter_inner(text, &r);
    let yaml = &text[inner.clone()];
    let Some(old) = links::parse_yaml(yaml) else { return text.to_string() };
    if props.is_empty() {
        return text[r.end..].to_string();
    }
    let segs = segments(yaml, &old);
    let find = |k: &str| old.iter().find(|(o, _)| o == k).map(|(_, v)| v);
    let same = |(k, v): &(String, PropValue)| find(k).is_some_and(|y| yaml_prop(y) == *v);
    // A property at the same place with the same value and a new name.
    let renamed = |i: usize| -> Option<&(String, Yaml)> {
        let (k, v) = &props[i];
        old.get(i).filter(|(o, y)| old.len() == props.len() && find(k).is_none() && !props.iter().any(|(n, _)| n == o) && yaml_prop(y) == *v)
    };
    let mut out = String::new();
    if let Some(first) = segs.as_ref().and_then(|s| s.first()) {
        out.push_str(&yaml[..first.0.start]);
    } else if old.is_empty() {
        out.push_str(yaml);
    }
    // Comments and blank lines after a property stay where they are.
    let tail = |seg: &str| -> usize {
        let mut end = seg.len();
        for l in seg.split_inclusive('\n').rev() {
            if l.trim().is_empty() || l.starts_with('#') { end -= l.len() } else { break }
        }
        end
    };
    let mut kept: Vec<usize> = vec![];
    for (i, p) in props.iter().enumerate() {
        let from = renamed(i);
        let name = from.map_or(p.0.as_str(), |f| f.0.as_str());
        let seg = segs.as_ref().and_then(|s| s.iter().position(|(_, keys)| keys.iter().any(|k| k == name))).map(|n| (n, &segs.as_ref().expect("found")[n]));
        match seg {
            // Unchanged (with everything it shares lines with).
            Some((n, (range, keys))) if keys.iter().all(|k| props.iter().any(|q| q.0 == *k && same(q))) => {
                if !kept.contains(&n) {
                    kept.push(n);
                    out.push_str(&yaml[range.clone()]);
                }
            }
            Some((_, (range, keys))) if keys.len() == 1 => {
                let seg = &yaml[range.clone()];
                let cut = tail(seg);
                match from.and_then(|f| seg.strip_prefix(f.0.as_str())).filter(|rest| rest.starts_with(':')) {
                    Some(rest) => {
                        let k = emit(&p.0, &PropValue::Text(String::new()), None, types);
                        out.push_str(k.trim_end().trim_end_matches(':'));
                        out.push_str(rest);
                    }
                    None => {
                        out.push_str(&emit(&p.0, &p.1, find(name), types));
                        out.push_str(&seg[cut..]);
                    }
                }
            }
            _ if same(p) || from.is_some() => {
                let y = find(name).cloned().unwrap_or(Yaml::Null);
                out.push_str(&serde_yaml_ng::to_string(&Mapping::from_iter([(Yaml::String(p.0.clone()), y)])).unwrap_or_default());
            }
            _ => out.push_str(&emit(&p.0, &p.1, find(name), types)),
        }
        if !out.is_empty() && !out.ends_with('\n') {
            out.push('\n');
        }
    }
    if text[..inner.start].ends_with("\r\n") {
        out = out.replace("\r\n", "\n").replace('\n', "\r\n");
    }
    format!("{}{out}{}", &text[..inner.start], &text[inner.end..])
}

/// The frontmatter migration ("Format converter"): `tag`, `alias` and
/// `cssclass` become `tags`, `aliases` and `cssclasses`, and those hold
/// lists instead of comma- or space-separated text. The new text when
/// anything changed.
pub fn migrate_frontmatter(text: &str, types: &serde_json::Value) -> Option<String> {
    let props = read(text)?;
    let mut out: Vec<(String, PropValue)> = vec![];
    let mut changed = false;
    for (k, v) in props {
        let lower = k.to_lowercase();
        let key = match lower.as_str() {
            "tag" => "tags",
            "alias" => "aliases",
            "cssclass" => "cssclasses",
            "tags" | "aliases" | "cssclasses" => lower.as_str(),
            _ => {
                out.push((k, v));
                continue;
            }
        }
        .to_string();
        // Tags and classes split on commas and spaces, aliases on commas.
        let split = |s: &str| -> Vec<String> {
            let parts: Vec<&str> = if key == "aliases" { s.split(',').collect() } else { s.split([',', ' ']).collect() };
            parts.into_iter().map(|p| p.trim()).map(|p| if key == "tags" { p.trim_start_matches('#') } else { p }).filter(|p| !p.is_empty()).map(str::to_string).collect()
        };
        let items: Vec<String> = match &v {
            PropValue::List(l) => l.iter().flat_map(|x| if key == "aliases" { vec![x.clone()] } else { split(x) }).collect(),
            PropValue::Text(s) => split(s),
            PropValue::Other(_) => {
                out.push((k, v));
                continue;
            }
        };
        let nv = PropValue::List(items);
        if key != k || nv != v {
            changed = true;
        }
        // A plural key already present takes the items of its singular.
        match out.iter_mut().find(|(ok, _)| *ok == key) {
            Some((_, PropValue::List(l))) => {
                if let PropValue::List(n) = nv {
                    for x in n {
                        if !l.contains(&x) {
                            l.push(x);
                        }
                    }
                }
                changed = true;
            }
            _ => out.push((key, nv)),
        }
    }
    changed.then(|| write(text, &out, types))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn t(s: &str) -> PropValue {
        PropValue::Text(s.into())
    }

    #[test]
    fn guesses_kinds() {
        let none = json!({});
        assert_eq!(kind_of("done", &t("true"), &none), Kind::Checkbox);
        assert_eq!(kind_of("n", &t("3.5"), &none), Kind::Number);
        assert_eq!(kind_of("d", &t("2024-05-01"), &none), Kind::Date);
        assert_eq!(kind_of("d", &t("2024-05-01T10:30"), &none), Kind::DateTime);
        assert_eq!(kind_of("Tags", &t(""), &none), Kind::Tags);
        assert_eq!(kind_of("x", &PropValue::List(vec![]), &none), Kind::List);
        assert_eq!(kind_of("n", &t("3"), &json!({"types": {"n": "text"}})), Kind::Text);
    }

    #[test]
    fn migrates_legacy_frontmatter() {
        let none = json!({});
        let t = "---\ntag: \"a, #b c\"\nalias: One, Two words\ncssclass: wide\ntitle: x\n---\nbody";
        assert_eq!(
            migrate_frontmatter(t, &none).unwrap(),
            "---\ntags:\n  - a\n  - b\n  - c\naliases:\n  - One\n  - Two words\ncssclasses:\n  - wide\ntitle: x\n---\nbody"
        );
        assert_eq!(migrate_frontmatter("---\ntags:\n  - a\naliases:\n  - X\n---\n", &none), None);
        assert_eq!(migrate_frontmatter("no frontmatter", &none), None);
        assert!(migrate_frontmatter("---\ntags: [a, b]\ntag: c\n---\n", &none).unwrap().contains("tags:\n  - a\n  - b\n  - c\n"));
    }

    #[test]
    fn writes_yaml_back() {
        let props = vec![
            ("title".to_string(), t("A: B")),
            ("tags".to_string(), PropValue::List(vec!["a".into(), "b/c".into()])),
            ("done".to_string(), t("true")),
            ("code".to_string(), t("007")),
            ("link".to_string(), t("[[Note]]")),
            ("empty".to_string(), t("")),
        ];
        let types = json!({"types": {"code": "text"}});
        let text = write("---\nold: 1\n---\nbody\n", &props, &types);
        assert_eq!(text, "---\ntitle: \"A: B\"\ntags:\n  - a\n  - b/c\ndone: true\ncode: \"007\"\nlink: \"[[Note]]\"\nempty:\n---\nbody\n");
        // And it reads back the same.
        assert_eq!(read(&text).unwrap(), props);
        assert_eq!(write("body", &[("a".into(), t("x"))], &json!({})), "---\na: x\n---\nbody");
        assert_eq!(write("---\na: x\n---\nbody", &[], &json!({})), "body");
    }

    /// `text` with one property changed.
    fn set(text: &str, key: &str, v: PropValue) -> String {
        let mut p = read(text).unwrap();
        match p.iter_mut().find(|x| x.0 == key) {
            Some(x) => x.1 = v,
            None => p.push((key.into(), v)),
        }
        write(text, &p, &json!({}))
    }

    const RICH: &str = "---\n# about\ntitle: X # trailing\n\nauthor:\n  name: Ann\n  mail: x\ndesc: |\n  one\n\n  - two: yes\nflow: [a,\n  b]\nquoted: \"say \\\"hi\\\" \\\\ \\u00e9\"\nzip: \"0123\"\nnums: [1, \"2\", true, null]\nmaps:\n- a: 1\n  b: 2\n\"odd: key\": 1\nlast: end\n---\n# Body\n---\nx\n";

    #[test]
    fn editing_one_property_leaves_the_rest() {
        // Every other byte is as it was.
        let t = set(RICH, "last", PropValue::Text("new".into()));
        assert_eq!(t, RICH.replace("last: end", "last: new"));
        let t = set(RICH, "title", PropValue::Text("Y: z".into()));
        assert_eq!(t, RICH.replace("title: X # trailing", "title: \"Y: z\""));
        let t = set(RICH, "added", PropValue::List(vec!["p".into()]));
        assert_eq!(t, RICH.replace("last: end\n", "last: end\nadded:\n  - p\n"));
        let t = set(RICH, "zip", PropValue::Text("0124".into()));
        assert_eq!(t, RICH.replace("\"0123\"", "\"0124\""));
        // List items keep their types.
        let t = set(RICH, "nums", PropValue::List(vec!["1".into(), "2".into(), "true".into(), "".into(), "5".into()]));
        assert_eq!(t, RICH.replace("nums: [1, \"2\", true, null]", "nums:\n  - 1\n  - \"2\"\n  - true\n  - \n  - \"5\""));
        // Removing and renaming.
        let mut p = read(RICH).unwrap();
        p.retain(|x| x.0 != "author");
        assert_eq!(write(RICH, &p, &json!({})), RICH.replace("author:\n  name: Ann\n  mail: x\n", ""));
        let mut p = read(RICH).unwrap();
        p.iter_mut().find(|x| x.0 == "desc").unwrap().0 = "about: it".into();
        assert_eq!(write(RICH, &p, &json!({})), RICH.replace("desc: |", "\"about: it\": |"));
        // Nothing changed at all.
        assert_eq!(write(RICH, &read(RICH).unwrap(), &json!({})), RICH);
    }

    #[test]
    fn unusual_frontmatter() {
        // Invalid YAML is nobody's to rewrite.
        for t in ["---\na: b: c\n---\nx", "---\na: 1\na: 2\n---\nx", "---\njust text\n---\nx", "---\n\tx: [\n---\nx"] {
            assert_eq!(read(t), None, "{t}");
            assert_eq!(write(t, &[("n".into(), PropValue::Text("1".into()))], &json!({})), t);
        }
        let crlf = "---\r\na: 1\r\nb: 2\r\n---\r\nbody\r\n";
        assert_eq!(set(crlf, "b", PropValue::Text("3".into())), crlf.replace("b: 2", "b: 3"));
        assert_eq!(set("---\na: x\n---", "a", PropValue::Text("y".into())), "---\na: y\n---");
        assert_eq!(set("---\n---\nbody", "a", PropValue::Text("y".into())), "---\na: y\n---\nbody");
        // Anchors: the values survive even where the lines can't.
        let t = set("---\na: &x foo\nb: *x\nc: 1\n---\n", "c", PropValue::Text("2".into()));
        assert_eq!(read(&t).unwrap(), vec![("a".to_string(), PropValue::Text("foo".into())), ("b".to_string(), PropValue::Text("foo".into())), ("c".to_string(), PropValue::Text("2".into()))]);
        let t = set("---\n{\"t\": \"x\", \"n\": {\"d\": [1]}}\n---\n", "t", PropValue::Text("y".into()));
        assert_eq!(read(&t).unwrap(), vec![("t".to_string(), PropValue::Text("y".into())), ("n".to_string(), PropValue::Other("{\"d\":[1]}".into()))]);
    }

    #[test]
    fn text_reads_back_the_same() {
        for s in ["yes", "0x1F", ".inf", "~", "null", "- x", "a: b", "x #y", "#x", "\"q\"", "it's", "a\\b", "a\nb", " pad ", "[x]", "{x}", "*a", "&a", "!t", "%d", "@x", "`x`", "? x", "x:", "1e3", "é🎉", "\t", "---", "2024-01-01", "\u{1}"] {
            for v in [PropValue::Text(s.into()), PropValue::List(vec![s.into(), "z".into()])] {
                let t = write("x", &[("k".into(), v.clone())], &json!({"types": {"k": "text"}}));
                assert_eq!(read(&t), Some(vec![("k".to_string(), v)]), "{t}");
            }
        }
    }
}
