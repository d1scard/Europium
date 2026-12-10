//! Bases (`.base` files): views of the vault's files as tables or cards,
//! filtered, sorted and grouped by their properties. The file is YAML with
//! `filters`, `formulas`, `properties` (display names) and `views`;
//! filters and formulas use a small expression language
//! (`file.hasTag("book") && rating > 3`).

pub use crate::formula::*;
use crate::links::PropValue;
use serde_yaml_ng::{Mapping, Value as Yaml};
use std::cmp::Ordering;
use std::collections::HashMap;

// ---- the base file --------------------------------------------------------------

/// How a filter group combines its conditions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Conj {
    #[default]
    And,
    Or,
    Not,
}

impl Conj {
    pub fn key(self) -> &'static str {
        match self {
            Conj::And => "and",
            Conj::Or => "or",
            Conj::Not => "not",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Conj::And => "All the following are true",
            Conj::Or => "Any of the following are true",
            Conj::Not => "None of the following are true",
        }
    }

    pub const ALL: [Conj; 3] = [Conj::And, Conj::Or, Conj::Not];
}

/// A filter as one group of expressions, when it is that simple (nested
/// groups are left to the file).
pub fn filter_group(y: &Yaml) -> Option<(Conj, Vec<String>)> {
    match y {
        Yaml::Null => Some((Conj::And, vec![])),
        Yaml::String(e) => Some((Conj::And, vec![e.clone()])),
        Yaml::Mapping(m) if m.len() == 1 => {
            let (k, v) = m.iter().next()?;
            let conj = match k.as_str()? {
                "and" => Conj::And,
                "or" => Conj::Or,
                "not" => Conj::Not,
                _ => return None,
            };
            let items = match v {
                Yaml::Sequence(v) => v.iter().map(|x| x.as_str().map(str::to_string)).collect::<Option<Vec<_>>>()?,
                Yaml::String(e) => vec![e.clone()],
                _ => return None,
            };
            Some((conj, items))
        }
        _ => None,
    }
}

/// A filter as a tree: an expression, or a group combining others.
#[derive(Debug, Clone, PartialEq)]
pub enum Filter {
    Expr(String),
    Group(Conj, Vec<Filter>),
}

impl Filter {
    /// Read a `filters` value (`None` when it has a shape this does not
    /// know).
    pub fn parse(y: &Yaml) -> Option<Filter> {
        match y {
            Yaml::Null => Some(Filter::Group(Conj::And, vec![])),
            Yaml::String(e) => Some(Filter::Group(Conj::And, vec![Filter::Expr(e.clone())])),
            other => Filter::node(other).map(|f| match f {
                Filter::Expr(_) => Filter::Group(Conj::And, vec![f]),
                g => g,
            }),
        }
    }

    fn node(y: &Yaml) -> Option<Filter> {
        match y {
            Yaml::String(e) => Some(Filter::Expr(e.clone())),
            Yaml::Bool(b) => Some(Filter::Expr(b.to_string())),
            Yaml::Mapping(m) if m.len() == 1 => {
                let (k, v) = m.iter().next()?;
                let conj = match k.as_str()? {
                    "and" => Conj::And,
                    "or" => Conj::Or,
                    "not" => Conj::Not,
                    _ => return None,
                };
                let items = match v {
                    Yaml::Sequence(v) => v.iter().map(Filter::node).collect::<Option<Vec<_>>>()?,
                    Yaml::Null => vec![],
                    other => vec![Filter::node(other)?],
                };
                Some(Filter::Group(conj, items))
            }
            _ => None,
        }
    }

    /// As YAML; an empty top group is no filter at all.
    pub fn to_yaml(&self) -> Yaml {
        match self {
            Filter::Group(_, items) if items.is_empty() => Yaml::Null,
            f => f.node_yaml(),
        }
    }

    fn node_yaml(&self) -> Yaml {
        match self {
            Filter::Expr(e) => Yaml::String(e.clone()),
            Filter::Group(c, items) => {
                let mut m = Mapping::new();
                m.insert(Yaml::String(c.key().into()), Yaml::Sequence(items.iter().filter(|f| !f.is_blank()).map(Filter::node_yaml).collect()));
                Yaml::Mapping(m)
            }
        }
    }

    /// An expression with nothing written yet (kept while editing, not
    /// saved).
    pub fn is_blank(&self) -> bool {
        matches!(self, Filter::Expr(e) if e.trim().is_empty())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewKind {
    Table,
    Cards,
    List,
    Kanban,
}

impl ViewKind {
    pub const ALL: [ViewKind; 4] = [ViewKind::Table, ViewKind::Cards, ViewKind::List, ViewKind::Kanban];

    pub fn key(self) -> &'static str {
        match self {
            ViewKind::Table => "table",
            ViewKind::Cards => "cards",
            ViewKind::List => "list",
            ViewKind::Kanban => "kanban",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ViewKind::Table => "Table",
            ViewKind::Cards => "Cards",
            ViewKind::List => "List",
            ViewKind::Kanban => "Kanban",
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            ViewKind::Table => "table",
            ViewKind::Cards => "layout-grid",
            ViewKind::List => "list",
            ViewKind::Kanban => "square-kanban",
        }
    }
}

/// Characters a view name cannot contain.
pub const VIEW_NAME_BANNED: [&str; 7] = ["#", ":", "|", "^", "%%", "[[", "]]"];

/// What is wrong with `name` for a view (`others`: the other views'
/// names), if anything.
pub fn view_name_error(name: &str, others: &[String]) -> Option<String> {
    let name = name.trim();
    if name.is_empty() {
        Some("Give the view a name.".into())
    } else if VIEW_NAME_BANNED.iter().any(|b| name.contains(b)) {
        Some(format!("View name cannot contain: {}", VIEW_NAME_BANNED.join("\u{a0}")))
    } else if others.iter().any(|o| o == name) {
        Some("View name already exists.".into())
    } else {
        None
    }
}

/// `name`, or `name 2`, `name 3`... whichever is not taken.
pub fn unused_name(taken: &[String], name: &str) -> String {
    let mut out = name.to_string();
    let mut i = 2;
    while taken.contains(&out) {
        out = format!("{name} {i}");
        i += 1;
    }
    out
}

#[derive(Debug, Clone)]
pub struct View {
    pub kind: ViewKind,
    pub name: String,
    pub filters: Yaml,
    /// Property ids shown, in order (`file.name`, `status`, `formula.x`).
    pub order: Vec<String>,
    /// (property, ascending)
    pub sort: Vec<(String, bool)>,
    pub group_by: Option<(String, bool)>,
    pub limit: Option<usize>,
    /// Cards: the property holding the cover image.
    pub image: Option<String>,
    /// Summaries under the table: (property, summary name).
    pub summaries: Vec<(String, String)>,
    /// The groups shown, in order, when they are ordered by hand.
    pub group_order: Option<Vec<String>>,
    /// Every key of the view as written (layout options and the like).
    pub raw: Yaml,
}

/// The summaries a column can show.
pub const SUMMARIES: [&str; 14] = ["Average", "Min", "Max", "Sum", "Range", "Median", "Stddev", "Earliest", "Latest", "Checked", "Unchecked", "Empty", "Filled", "Unique"];

/// The formula of the summary `name`, for values like these.
fn summary_formula(name: &str, vals: &[Val]) -> Option<&'static str> {
    let first = vals.iter().find(|v| **v != Val::Null).unwrap_or(&Val::Null);
    Some(match (first, name) {
        (_, "Empty") => "values.filter(value.isType(\"null\")).length",
        (_, "Filled") => "values.filter(!value.isType(\"null\")).length",
        (_, "Unique") => "values.unique().length",
        (Val::Num(_), "Average") => "values.mean().round(2)",
        (Val::Num(_), "Min") => "values.min()",
        (Val::Num(_), "Max") => "values.max()",
        (Val::Num(_), "Sum") => "values.sum().round(2)",
        (Val::Num(_), "Range") => "values.max() - values.min()",
        (Val::Num(_), "Median") => "values.median()",
        (Val::Num(_), "Stddev") => "values.stddev().round(2)",
        (Val::Date(..), "Earliest") => "values.earliest()",
        (Val::Date(..), "Latest") => "values.latest()",
        (Val::Date(..), "Range") => "values.latest() - values.earliest()",
        (Val::Bool(_), "Checked") => "values.filter(value == true).length",
        (Val::Bool(_), "Unchecked") => "values.filter(value == false).length",
        _ => return None,
    })
}

/// Summary `name` of a column's values.
pub fn summarize(name: &str, vals: &[Val]) -> Val {
    summary_formula(name, vals).map_or(Val::Null, |f| evaluate_values(f, vals))
}

/// A formula about `values`.
fn evaluate_values(f: &str, vals: &[Val]) -> Val {
    let row = Row::default();
    let none = HashMap::new();
    match parse_expr(f) {
        Ok(e) => eval(&e, &Ctx { row: &row, this: None, formulas: &none, files: None, now: 0, depth: 0, vars: vec![("values", Val::List(vals.to_vec()))] }),
        Err(e) => Val::Error(e),
    }
}

#[derive(Debug, Clone)]
pub struct Base {
    pub filters: Yaml,
    pub formulas: HashMap<String, Expr>,
    /// Formulas that did not parse, with the error.
    pub errors: Vec<(String, String)>,
    pub display: HashMap<String, String>,
    /// Formulas as written: (name, expression), in file order.
    pub formula_text: Vec<(String, String)>,
    /// Where new items go and the template they start from.
    pub new_item_folder: Option<String>,
    pub new_item_template: Option<String>,
    pub views: Vec<View>,
    /// The file showing the base, for `this`.
    pub this: Option<Row>,
    /// The vault's files, for links.
    pub files: Option<std::rc::Rc<Files>>,
    /// The summaries the file makes up: (name, formula).
    pub summaries: Vec<(String, String)>,
    raw: Mapping,
}

fn s(y: &Yaml) -> Option<String> {
    match y {
        Yaml::String(s) => Some(s.clone()),
        Yaml::Number(n) => Some(n.to_string()),
        Yaml::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

/// `status` and `note.status` are the same property.
pub fn normalize(id: &str) -> String {
    id.strip_prefix("note.").unwrap_or(id).to_string()
}

impl Base {
    pub fn parse(text: &str) -> Result<Base, String> {
        let raw: Yaml = if text.trim().is_empty() { Yaml::Mapping(Mapping::new()) } else { serde_yaml_ng::from_str(text).map_err(|e| e.to_string())? };
        let raw = match raw {
            Yaml::Mapping(m) => m,
            Yaml::Null => Mapping::new(),
            _ => return Err("A base must be a YAML mapping.".into()),
        };
        let get = |k: &str| raw.get(Yaml::String(k.into())).cloned().unwrap_or(Yaml::Null);
        let mut formulas = HashMap::new();
        let mut formula_text = vec![];
        let mut errors = vec![];
        if let Yaml::Mapping(m) = get("formulas") {
            for (k, v) in m {
                let (Some(k), Some(v)) = (s(&k), s(&v)) else { continue };
                formula_text.push((k.clone(), v.clone()));
                match parse_expr(&v) {
                    Ok(e) => {
                        formulas.insert(k, e);
                    }
                    Err(e) => errors.push((k, e)),
                }
            }
        }
        let mut display = HashMap::new();
        if let Yaml::Mapping(m) = get("properties") {
            for (k, v) in m {
                if let (Some(k), Some(d)) = (s(&k), v.get("displayName").and_then(s)) {
                    display.insert(normalize(&k), d);
                }
            }
        }
        let views = match get("views") {
            Yaml::Sequence(v) => v.iter().map(View::parse).collect(),
            _ => vec![],
        };
        let mut summaries = vec![];
        if let Yaml::Mapping(m) = get("summaries") {
            summaries.extend(m.iter().filter_map(|(k, v)| Some((s(k)?, s(v)?))));
        }
        let new_item_folder = get("newItemFolder").as_str().map(str::to_string);
        let new_item_template = get("newItemTemplate").as_str().map(str::to_string);
        Ok(Base { filters: get("filters"), formulas, formula_text, errors, display, new_item_folder, new_item_template, views, this: None, files: None, summaries, raw })
    }

    /// The views, or one table when the file has none.
    pub fn views(&self) -> Vec<View> {
        if self.views.is_empty() { vec![View::parse(&Yaml::Null)] } else { self.views.clone() }
    }

    /// A property's column title.
    pub fn title(&self, id: &str) -> String {
        let id = normalize(id);
        if let Some(d) = self.display.get(&id) {
            return d.clone();
        }
        if let Some(f) = id.strip_prefix("file.") {
            return match f {
                "name" => "file name",
                "basename" => "file base name",
                "path" => "file path",
                "folder" => "folder",
                "ext" => "file extension",
                "ctime" => "created time",
                "mtime" => "modified time",
                "size" => "file size",
                "links" => "file links",
                "tags" => "file tags",
                "file" => "file",
                _ => return format!("file {f}"),
            }
            .to_string();
        }
        id.strip_prefix("formula.").unwrap_or(&id).to_string()
    }

    fn cx<'a>(&'a self, row: &'a Row, now: i64) -> Ctx<'a> {
        Ctx { row, this: self.this.as_ref(), formulas: &self.formulas, files: self.files.as_deref(), now, depth: 0, vars: vec![] }
    }

    /// Summary `name` of a column's values: one the file makes up, or one
    /// there always is.
    pub fn summary(&self, name: &str, vals: &[Val]) -> Val {
        match self.summaries.iter().find(|(n, _)| n == name) {
            Some((_, f)) => evaluate_values(f, vals),
            None => summarize(name, vals),
        }
    }

    /// The value of property `id` for a row.
    pub fn value(&self, id: &str, row: &Row, now: i64) -> Val {
        let id = normalize(id);
        if let Some(f) = id.strip_prefix("file.") {
            return row.file_field(f, self.files.as_deref()).unwrap_or(Val::Null);
        }
        if let Some(f) = id.strip_prefix("formula.") {
            if let Some((_, e)) = self.errors.iter().find(|(n, _)| n == f) {
                return Val::Error(e.clone());
            }
            return formula(f, &self.cx(row, now));
        }
        row.prop(&id, self.files.as_deref())
    }

    fn passes(f: &Yaml, cx: &Ctx) -> bool {
        match f {
            Yaml::Null => true,
            Yaml::String(e) => parse_expr(e).map(|e| eval(&e, cx).truthy()).unwrap_or(false),
            Yaml::Bool(b) => *b,
            Yaml::Sequence(v) => v.iter().all(|x| Base::passes(x, cx)),
            Yaml::Mapping(m) => m.iter().all(|(k, v)| {
                let list: Vec<Yaml> = match v {
                    Yaml::Sequence(v) => v.clone(),
                    other => vec![other.clone()],
                };
                match s(k).as_deref() {
                    Some("and") => list.iter().all(|x| Base::passes(x, cx)),
                    Some("or") => list.iter().any(|x| Base::passes(x, cx)),
                    Some("not") => !list.iter().any(|x| Base::passes(x, cx)),
                    _ => true,
                }
            }),
            _ => true,
        }
    }

    /// The rows of view `v`, filtered, sorted and grouped: (group value,
    /// rows) in order; one group with a Null key when not grouped.
    pub fn query<'a>(&self, v: &View, rows: &'a [Row], now: i64) -> Vec<(Val, Vec<&'a Row>)> {
        let mut out: Vec<&Row> = rows
            .iter()
            .filter(|r| {
                let cx = self.cx(r, now);
                Base::passes(&self.filters, &cx) && Base::passes(&v.filters, &cx)
            })
            .collect();
        let keys: Vec<(String, bool)> = if v.sort.is_empty() { vec![("file.name".into(), true)] } else { v.sort.clone() };
        out.sort_by(|a, b| {
            for (k, asc) in &keys {
                let o = sort_order(&self.value(k, a, now), &self.value(k, b, now), *asc);
                if o != Ordering::Equal {
                    return o;
                }
            }
            Ordering::Equal
        });
        if let Some(n) = v.limit {
            out.truncate(n);
        }
        let Some((g, asc)) = &v.group_by else { return vec![(Val::Null, out)] };
        let mut groups: Vec<(Val, Vec<&Row>)> = vec![];
        for r in out {
            let k = self.value(g, r, now);
            match groups.iter_mut().find(|(x, _)| equal(x, &k)) {
                Some((_, v)) => v.push(r),
                None => groups.push((k, vec![r])),
            }
        }
        groups.sort_by(|a, b| {
            let o = compare(&a.0, &b.0);
            if *asc || a.0 == Val::Null || b.0 == Val::Null { o } else { o.reverse() }
        });
        // Ordered by hand: those groups only, in that order.
        if let Some(order) = &v.group_order {
            let key = |g: &Val| group_key(g);
            groups.retain(|g| order.contains(&key(&g.0)));
            groups.sort_by_key(|g| order.iter().position(|o| *o == key(&g.0)));
        }
        groups
    }

    /// Every group of view `v` (ignoring a hand-picked order): their keys.
    pub fn all_groups(&self, v: &View, rows: &[Row], now: i64) -> Vec<Val> {
        let mut w = v.clone();
        w.group_order = None;
        w.limit = None;
        self.query(&w, rows, now).into_iter().map(|g| g.0).collect()
    }

    /// What a new item in view `v` starts with, so that it shows in it:
    /// the folder (`file.inFolder`), and properties from `key == value`
    /// and `file.hasTag` conditions that must all hold.
    pub fn new_item(&self, v: &View) -> (Option<String>, Vec<(String, PropValue)>) {
        let mut folder = None;
        let mut props: Vec<(String, PropValue)> = vec![];
        let mut tags: Vec<String> = vec![];
        for f in [&self.filters, &v.filters] {
            let Some((Conj::And, list)) = filter_group(f) else { continue };
            for e in list.iter().filter_map(|e| parse_expr(e).ok()) {
                match &e {
                    Expr::Binary("==", a, b) => {
                        let key = match &**a {
                            Expr::Ident(k) if !matches!(k.as_str(), "file" | "note" | "formula" | "this") => k.clone(),
                            Expr::Member(o, k) if **o == Expr::Ident("note".into()) => k.clone(),
                            _ => continue,
                        };
                        if let Expr::Lit(val @ (Val::Str(_) | Val::Num(_) | Val::Bool(_))) = &**b {
                            props.push((key, PropValue::Text(val.display())));
                        }
                    }
                    Expr::Call(callee, args) => {
                        let Expr::Member(o, m) = &**callee else { continue };
                        if **o != Expr::Ident("file".into()) {
                            continue;
                        }
                        let arg = |i: usize| match args.get(i) {
                            Some(Expr::Lit(Val::Str(s))) => Some(s.clone()),
                            _ => None,
                        };
                        match m.as_str() {
                            "hasTag" => tags.extend((0..args.len()).filter_map(arg).map(|t| t.trim_start_matches('#').to_string())),
                            "inFolder" => folder = arg(0).map(|f| f.trim_matches('/').to_string()),
                            _ => {}
                        }
                    }
                    _ => {}
                }
            }
        }
        if !tags.is_empty() {
            props.insert(0, ("tags".into(), PropValue::List(tags)));
        }
        if let Some(f) = self.new_item_folder.as_ref().filter(|f| !f.trim().is_empty()) {
            folder = Some(f.trim_matches('/').to_string());
        }
        (folder, props)
    }

    /// Set (or remove, `None`) a key at the top of the file.
    pub fn set_key(&mut self, key: &str, val: Option<Yaml>) -> String {
        match val {
            Some(v) if !v.is_null() => {
                self.raw.insert(Yaml::String(key.into()), v);
            }
            _ => {
                self.raw.remove(key);
            }
        }
        self.reparse()
    }

    /// Set the filters of view `i`, or of every view (`None`), from a tree.
    pub fn set_filter_tree(&mut self, view: Option<usize>, f: &Filter) -> String {
        let y = f.to_yaml();
        match view {
            Some(i) => self.set_view_key(i, "filters", y),
            None => self.set_key("filters", Some(y)),
        }
    }

    /// Add, change or (with `expr` None) delete a formula. `old` is its
    /// name before, when renamed; columns and sorts follow the new name.
    pub fn set_formula(&mut self, old: Option<&str>, name: &str, expr: Option<&str>) -> String {
        let mut m = match self.raw.get("formulas") {
            Some(Yaml::Mapping(m)) => m.clone(),
            _ => Mapping::new(),
        };
        let mut out = Mapping::new();
        let mut placed = false;
        for (k, v) in m.iter() {
            let ks = s(k).unwrap_or_default();
            if Some(ks.as_str()) == old || (old.is_none() && ks == name) {
                if let Some(e) = expr {
                    out.insert(Yaml::String(name.into()), Yaml::String(e.into()));
                    placed = true;
                }
            } else {
                out.insert(k.clone(), v.clone());
            }
        }
        if !placed && let Some(e) = expr {
            out.insert(Yaml::String(name.into()), Yaml::String(e.into()));
        }
        m = out;
        if m.is_empty() {
            self.raw.remove("formulas");
        } else {
            self.raw.insert("formulas".into(), Yaml::Mapping(m));
        }
        if let Some(o) = old.filter(|o| *o != name) {
            let (from, to) = (format!("formula.{o}"), format!("formula.{name}"));
            self.rename_property(&from, if expr.is_some() { Some(&to) } else { None });
        } else if expr.is_none() {
            self.rename_property(&format!("formula.{name}"), None);
        }
        self.reparse()
    }

    /// Point views at property `to` instead of `from` (or drop `from`).
    fn rename_property(&mut self, from: &str, to: Option<&str>) {
        let swap = |y: &mut Yaml| {
            if let Yaml::String(x) = y
                && normalize(x) == from
            {
                if let Some(t) = to {
                    *x = t.to_string();
                }
                return to.is_some();
            }
            true
        };
        if let Some(Yaml::Sequence(views)) = self.raw.get_mut("views") {
            for v in views.iter_mut() {
                let Yaml::Mapping(m) = v else { continue };
                if let Some(Yaml::Sequence(o)) = m.get_mut("order") {
                    o.retain_mut(swap);
                }
                if let Some(Yaml::Sequence(o)) = m.get_mut("sort") {
                    o.retain_mut(|x| x.get_mut("property").is_none_or(swap));
                }
                if let Some(Yaml::Mapping(o)) = m.get_mut("summaries") {
                    let keys: Vec<Yaml> = o.keys().cloned().collect();
                    for k in keys {
                        if k.as_str().is_some_and(|x| normalize(x) == from) {
                            let v = o.remove(&k);
                            if let (Some(t), Some(v)) = (to, v) {
                                o.insert(Yaml::String(t.into()), v);
                            }
                        }
                    }
                }
            }
        }
        if let Some(Yaml::Mapping(ps)) = self.raw.get_mut("properties") {
            let keys: Vec<Yaml> = ps.keys().cloned().collect();
            for k in keys {
                if k.as_str().is_some_and(|x| normalize(x) == from) {
                    let v = ps.remove(&k);
                    if let (Some(t), Some(v)) = (to, v) {
                        ps.insert(Yaml::String(t.into()), v);
                    }
                }
            }
        }
    }

    /// Set (or clear) a property's display name.
    pub fn set_display_name(&mut self, prop: &str, name: Option<&str>) -> String {
        let ps = self.raw.entry("properties".into()).or_insert_with(|| Yaml::Mapping(Mapping::new()));
        if !ps.is_mapping() {
            *ps = Yaml::Mapping(Mapping::new());
        }
        let Yaml::Mapping(ps) = ps else { unreachable!() };
        // Use the key as written, if there is one.
        let key = ps.keys().find(|k| k.as_str().is_some_and(|x| normalize(x) == normalize(prop))).cloned().unwrap_or_else(|| Yaml::String(prop.into()));
        let entry = ps.entry(key.clone()).or_insert_with(|| Yaml::Mapping(Mapping::new()));
        if !entry.is_mapping() {
            *entry = Yaml::Mapping(Mapping::new());
        }
        if let Yaml::Mapping(e) = entry {
            match name.map(str::trim).filter(|n| !n.is_empty()) {
                Some(n) => {
                    e.insert("displayName".into(), Yaml::String(n.into()));
                }
                None => {
                    e.remove("displayName");
                }
            }
            if e.is_empty() {
                ps.remove(&key);
            }
        }
        if ps.is_empty() {
            self.raw.remove("properties");
        }
        self.reparse()
    }

    fn views_mut(&mut self) -> &mut Vec<Yaml> {
        let views = self.raw.entry("views".into()).or_insert_with(|| Yaml::Sequence(vec![]));
        if !views.is_sequence() {
            *views = Yaml::Sequence(vec![]);
        }
        let Yaml::Sequence(seq) = views else { unreachable!() };
        if seq.is_empty() {
            let mut m = Mapping::new();
            m.insert("type".into(), Yaml::String("table".into()));
            m.insert("name".into(), Yaml::String("Table".into()));
            seq.push(Yaml::Mapping(m));
        }
        seq
    }

    /// A copy of view `i` after it, named "<name> 2" (or the next free
    /// number). Returns the file and the copy's index.
    pub fn duplicate_view(&mut self, i: usize) -> (String, usize) {
        let names: Vec<String> = self.views().iter().map(|v| v.name.clone()).collect();
        let seq = self.views_mut();
        let i = i.min(seq.len() - 1);
        let mut copy = seq[i].clone();
        let name = unused_name(&names, &names.get(i).cloned().unwrap_or_default());
        if let Yaml::Mapping(m) = &mut copy {
            m.insert("name".into(), Yaml::String(name));
        }
        seq.insert(i + 1, copy);
        (self.reparse(), i + 1)
    }

    /// Delete view `i` (a base keeps at least one).
    pub fn delete_view(&mut self, i: usize) -> String {
        let seq = self.views_mut();
        if seq.len() > 1 && i < seq.len() {
            seq.remove(i);
        }
        self.reparse()
    }

    /// Move view `i` first, where it is the one a base opens with.
    pub fn make_default_view(&mut self, i: usize) -> String {
        let seq = self.views_mut();
        if i < seq.len() {
            let v = seq.remove(i);
            seq.insert(0, v);
        }
        self.reparse()
    }

    /// Group view `i` by a property (or not), keeping a hand-picked group
    /// order only while the property stays the same.
    pub fn set_group_by(&mut self, i: usize, g: Option<(&str, bool)>) -> String {
        let same = self.views().get(i).and_then(|v| v.group_by.clone()).map(|g| g.0) == g.map(|g| g.0.to_string());
        if !same {
            self.set_view_key(i, "groupOrder", Yaml::Null);
        }
        let y = match g {
            None => Yaml::Null,
            Some((p, asc)) => {
                let mut m = Mapping::new();
                m.insert("property".into(), Yaml::String(p.into()));
                m.insert("direction".into(), Yaml::String(if asc { "ASC" } else { "DESC" }.into()));
                Yaml::Mapping(m)
            }
        };
        self.set_view_key(i, "groupBy", y)
    }

    /// Order view `i`'s groups by hand (`None`: by value again).
    pub fn set_group_order(&mut self, i: usize, order: Option<&[String]>) -> String {
        self.set_view_key(i, "groupOrder", order.map_or(Yaml::Null, |o| Yaml::Sequence(o.iter().map(|s| Yaml::String(s.clone())).collect())))
    }

    /// Set a column's width in view `i` (`None`: its natural width).
    pub fn set_column_size(&mut self, i: usize, prop: &str, w: Option<f32>) -> String {
        let mut m = match self.views().get(i).map(|v| v.raw.get("columnSize").cloned()) {
            Some(Some(Yaml::Mapping(m))) => m,
            _ => Mapping::new(),
        };
        match w {
            Some(w) => {
                m.insert(Yaml::String(prop.into()), Yaml::Number((w.round() as i64).into()));
            }
            None => {
                m.remove(prop);
            }
        }
        self.set_view_key(i, "columnSize", if m.is_empty() { Yaml::Null } else { Yaml::Mapping(m) })
    }

    /// Set the filters of view `i`, or of every view (`None`); an empty
    /// group removes them.
    pub fn set_filters(&mut self, view: Option<usize>, conj: Conj, list: &[String]) -> String {
        let y = if list.is_empty() {
            Yaml::Null
        } else {
            let mut m = Mapping::new();
            m.insert(Yaml::String(conj.key().into()), Yaml::Sequence(list.iter().map(|s| Yaml::String(s.clone())).collect()));
            Yaml::Mapping(m)
        };
        match view {
            Some(i) => self.set_view_key(i, "filters", y),
            None => {
                if y.is_null() {
                    self.raw.remove("filters");
                } else {
                    self.raw.insert("filters".into(), y);
                }
                self.reparse()
            }
        }
    }

    fn reparse(&mut self) -> String {
        let text = serde_yaml_ng::to_string(&Yaml::Mapping(self.raw.clone())).unwrap_or_default();
        if let Ok(b) = Base::parse(&text) {
            let this = self.this.take();
            *self = b;
            self.this = this;
        }
        text
    }

    /// Change view `i`'s sort, keeping the rest of the file.
    pub fn set_sort(&mut self, i: usize, sort: &[(String, bool)]) -> String {
        let list: Vec<Yaml> = sort
            .iter()
            .map(|(p, asc)| {
                let mut m = Mapping::new();
                m.insert("property".into(), Yaml::String(p.clone()));
                m.insert("direction".into(), Yaml::String(if *asc { "ASC" } else { "DESC" }.into()));
                Yaml::Mapping(m)
            })
            .collect();
        self.set_view_key(i, "sort", Yaml::Sequence(list))
    }

    /// Change view `i`'s summaries.
    pub fn set_summaries(&mut self, i: usize, sums: &[(String, String)]) -> String {
        let y = if sums.is_empty() {
            Yaml::Null
        } else {
            Yaml::Mapping(sums.iter().map(|(k, v)| (Yaml::String(k.clone()), Yaml::String(v.clone()))).collect())
        };
        self.set_view_key(i, "summaries", y)
    }

    /// Change view `i`'s columns.
    pub fn set_order(&mut self, i: usize, order: &[String]) -> String {
        self.set_view_key(i, "order", Yaml::Sequence(order.iter().map(|s| Yaml::String(s.clone())).collect()))
    }

    /// Set `key` of view `i` (views up to it are created as tables).
    pub fn set_view_key(&mut self, i: usize, key: &str, val: Yaml) -> String {
        let views = self.raw.entry("views".into()).or_insert_with(|| Yaml::Sequence(vec![]));
        if !views.is_sequence() {
            *views = Yaml::Sequence(vec![]);
        }
        let Yaml::Sequence(seq) = views else { unreachable!() };
        while seq.len() <= i {
            let mut m = Mapping::new();
            m.insert("type".into(), Yaml::String("table".into()));
            m.insert("name".into(), Yaml::String("Table".into()));
            seq.push(Yaml::Mapping(m));
        }
        if let Yaml::Mapping(m) = &mut seq[i] {
            if val.is_null() {
                m.remove(key);
            } else {
                m.insert(Yaml::String(key.into()), val);
            }
        }
        self.reparse()
    }
}

impl View {
    fn parse(y: &Yaml) -> View {
        let get = |k: &str| y.get(k).cloned().unwrap_or(Yaml::Null);
        let kind = match get("type").as_str() {
            Some("cards") => ViewKind::Cards,
            Some("list") => ViewKind::List,
            Some("kanban") => ViewKind::Kanban,
            _ => ViewKind::Table,
        };
        let order = match get("order") {
            Yaml::Sequence(v) => v.iter().filter_map(s).collect(),
            _ => vec!["file.name".into()],
        };
        let sort = match get("sort") {
            Yaml::Sequence(v) => v
                .iter()
                .filter_map(|x| {
                    let p = x.get("property").and_then(s)?;
                    let asc = !x.get("direction").and_then(s).is_some_and(|d| d.eq_ignore_ascii_case("desc"));
                    Some((p, asc))
                })
                .collect(),
            _ => vec![],
        };
        let group_by = get("groupBy").get("property").and_then(s).map(|p| (p, !get("groupBy").get("direction").and_then(s).is_some_and(|d| d.eq_ignore_ascii_case("desc"))));
        View {
            kind,
            name: get("name").as_str().map(str::to_string).unwrap_or_else(|| kind.label().into()),
            filters: get("filters"),
            order,
            sort,
            group_by,
            limit: get("limit").as_u64().map(|n| n as usize),
            summaries: match get("summaries") {
                Yaml::Mapping(m) => m.iter().filter_map(|(k, v)| Some((s(k)?, s(v)?))).collect(),
                _ => vec![],
            },
            image: get("image").as_str().map(str::to_string),
            group_order: match get("groupOrder") {
                Yaml::Sequence(v) => Some(v.iter().filter_map(s).collect()),
                _ => None,
            },
            raw: y.clone(),
        }
    }

    /// A layout option as text (`""` when unset).
    pub fn opt_str(&self, k: &str) -> String {
        self.raw.get(k).and_then(s).unwrap_or_default()
    }

    pub fn opt_num(&self, k: &str) -> Option<f64> {
        self.raw.get(k).and_then(|v| v.as_f64())
    }

    pub fn opt_bool(&self, k: &str) -> bool {
        self.raw.get(k).and_then(|v| v.as_bool()).unwrap_or(false)
    }

    /// A column's width, when set by hand.
    pub fn column_size(&self, prop: &str) -> Option<f32> {
        self.raw.get("columnSize")?.get(prop)?.as_f64().map(|w| w as f32)
    }
}

/// How a group's value is written in `groupOrder`.
pub fn group_key(v: &Val) -> String {
    match v {
        Val::Null => String::new(),
        v => v.written(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filter_trees() {
        let y: Yaml = serde_yaml_ng::from_str("and:\n  - a\n  - or:\n      - b\n      - c\n").unwrap();
        let f = Filter::parse(&y).unwrap();
        assert_eq!(
            f,
            Filter::Group(Conj::And, vec![Filter::Expr("a".into()), Filter::Group(Conj::Or, vec![Filter::Expr("b".into()), Filter::Expr("c".into())])])
        );
        assert_eq!(f.to_yaml(), y);
        assert_eq!(Filter::Group(Conj::Or, vec![Filter::Expr(" ".into())]).to_yaml(), Yaml::Mapping([("or".into(), Yaml::Sequence(vec![]))].into_iter().collect()));
        assert_eq!(Filter::Group(Conj::And, vec![]).to_yaml(), Yaml::Null);
    }

    #[test]
    fn view_management() {
        let mut b = Base::parse("formulas:\n  half: pages / 2\nviews:\n  - type: table\n    name: One\n    order: [file.name, formula.half]\n  - type: kanban\n    name: Two\n    columnWidth: 300\n").unwrap();
        assert_eq!(b.views[1].kind, ViewKind::Kanban);
        assert_eq!(b.views[1].opt_num("columnWidth"), Some(300.0));
        let (_, i) = b.duplicate_view(0);
        assert_eq!((i, b.views[1].name.as_str()), (1, "One 2"));
        b.make_default_view(2);
        assert_eq!(b.views[0].name, "Two");
        b.delete_view(0);
        assert_eq!(b.views.len(), 2);
        // Renaming a formula follows it in the columns; deleting drops it.
        b.set_formula(Some("half"), "third", Some("pages / 3"));
        assert_eq!(b.views[0].order, vec!["file.name", "formula.third"]);
        assert_eq!(b.formula_text, vec![("third".to_string(), "pages / 3".to_string())]);
        b.set_formula(Some("third"), "third", None);
        assert_eq!(b.views[0].order, vec!["file.name"]);
        assert!(b.formula_text.is_empty());
        b.set_display_name("status", Some("State"));
        assert_eq!(b.title("status"), "State");
        b.set_display_name("status", None);
        assert_eq!(b.title("status"), "status");
        b.set_column_size(0, "file.name", Some(321.4));
        assert_eq!(b.views[0].column_size("file.name"), Some(321.0));
        b.set_column_size(0, "file.name", None);
        assert_eq!(b.views[0].column_size("file.name"), None);
        assert_eq!(view_name_error("A|B", &[]).unwrap(), "View name cannot contain: #\u{a0}:\u{a0}|\u{a0}^\u{a0}%%\u{a0}[[\u{a0}]]");
        assert_eq!(view_name_error("One", &["One".into()]).as_deref(), Some("View name already exists."));
        assert_eq!(view_name_error(" ", &[]).as_deref(), Some("Give the view a name."));
    }

    #[test]
    fn hand_ordered_groups() {
        let mut b = Base::parse("views:\n  - type: kanban\n    name: K\n    groupBy:\n      property: status\n").unwrap();
        let rs = vec![row("a.md", &[], &[("status", "todo")]), row("b.md", &[], &[("status", "done")]), row("c.md", &[], &[])];
        let keys = |b: &Base| b.query(&b.views[0], &rs, 0).iter().map(|g| group_key(&g.0)).collect::<Vec<_>>();
        assert_eq!(keys(&b), vec!["done", "todo", ""]);
        b.set_group_order(0, Some(&["todo".to_string(), "done".to_string()]));
        assert_eq!(keys(&b), vec!["todo", "done"]);
        assert_eq!(b.all_groups(&b.views[0], &rs, 0).len(), 3);
        // A new property forgets the order.
        b.set_group_by(0, Some(("file.folder", true)));
        assert!(b.views[0].group_order.is_none());
    }

    fn row(path: &str, tags: &[&str], props: &[(&str, &str)]) -> Row {
        Row {
            path: path.into(),
            size: 10,
            tags: tags.iter().map(|t| t.to_string()).collect(),
            props: props.iter().map(|(k, v)| (k.to_string(), PropValue::Text(v.to_string()))).collect(),
            ..Default::default()
        }
    }

    const BASE: &str = r#"
filters:
  and:
    - file.hasTag("book")
    - 'file.ext == "md"'
formulas:
  double: "pages * 2"
  label: 'if(read, "done", "todo")'
properties:
  formula.double:
    displayName: Twice
views:
  - type: table
    name: All books
    order: [file.name, pages, formula.double]
    sort:
      - property: pages
        direction: DESC
  - type: cards
    name: Unread
    filters:
      not:
        - read
    groupBy:
      property: formula.label
"#;

    fn rows() -> Vec<Row> {
        vec![
            row("Books/Dune.md", &["book"], &[("pages", "600"), ("read", "true")]),
            row("Books/Emma.md", &["book/classic"], &[("pages", "400"), ("read", "false")]),
            row("Books/Hobbit.md", &["book"], &[("pages", "300")]),
            row("Notes/Other.md", &["idea"], &[("pages", "999")]),
            row("Books/cover.png", &[], &[]),
        ]
    }

    #[test]
    fn expressions() {
        let r = row("A/B.md", &["x/y"], &[("n", "3"), ("s", "Hello"), ("d", "2024-05-01")]);
        let f = HashMap::new();
        let me = row("Index.md", &[], &[]);
        let cx = Ctx { row: &r, this: Some(&me), formulas: &f, files: None, now: 0, depth: 0, vars: vec![] };
        let ev = |s: &str| eval(&parse_expr(s).unwrap(), &cx);
        assert_eq!(ev("n * 2 + 1"), Val::Num(7.0));
        assert_eq!(ev("s.lower().startsWith(\"he\") && !(n > 5)"), Val::Bool(true));
        assert_eq!(ev("file.hasTag(\"x\") && file.inFolder(\"A\")"), Val::Bool(true));
        assert_eq!(ev("file.name"), Val::Str("B".into()));
        assert_eq!(ev("file.basename + \"!\""), Val::Str("B!".into()));
        assert_eq!(ev("d > \"2024-01-01\" && date(d).year == 2024"), Val::Bool(true));
        assert_eq!(ev("missing.isEmpty()"), Val::Bool(true));
        assert_eq!(ev("[1, 2, 3].contains(2)"), Val::Bool(true));
        assert_eq!(ev("(10 / 4).toFixed(1)"), Val::Str("2.5".into()));
        assert!(parse_expr("a ==").is_err());
        assert_eq!(ev("this.file.name"), Val::Str("Index".into()));
        assert_eq!(ev("file.hasLink(this.file)"), Val::Bool(false));
    }

    #[test]
    fn queries_views() {
        let b = Base::parse(BASE).unwrap();
        assert!(b.errors.is_empty());
        let views = b.views();
        assert_eq!(views.len(), 2);
        assert_eq!(b.title("formula.double"), "Twice");
        assert_eq!(b.title("file.name"), "file name");
        let rows = rows();
        let res = b.query(&views[0], &rows, 0);
        let names: Vec<&str> = res[0].1.iter().map(|r| r.path.as_str()).collect();
        assert_eq!(names, vec!["Books/Dune.md", "Books/Emma.md", "Books/Hobbit.md"]);
        assert_eq!(b.value("formula.double", res[0].1[1], 0), Val::Num(800.0));
        // Unread, grouped by a formula.
        let res = b.query(&views[1], &rows, 0);
        assert_eq!(res.len(), 1);
        assert_eq!(res[0].0, Val::Str("todo".into()));
        assert_eq!(res[0].1.len(), 2);
    }

    #[test]
    fn edits_filters() {
        let mut b = Base::parse(BASE).unwrap();
        assert_eq!(filter_group(&b.filters), Some((Conj::And, vec!["file.hasTag(\"book\")".to_string(), "file.ext == \"md\"".to_string()])));
        assert_eq!(filter_group(&b.views()[1].filters), Some((Conj::Not, vec!["read".to_string()])));
        let text = b.set_filters(Some(1), Conj::Or, &["pages > 350".into(), "read".into()]);
        let b2 = Base::parse(&text).unwrap();
        assert_eq!(filter_group(&b2.views()[1].filters), Some((Conj::Or, vec!["pages > 350".to_string(), "read".to_string()])));
        let rs = rows();
        let res = b2.query(&b2.views()[1], &rs, 0);
        assert_eq!(res.iter().map(|g| g.1.len()).sum::<usize>(), 2);
        let text = b.set_filters(None, Conj::And, &[]);
        assert!(!text.contains("hasTag"), "{text}");
        assert!(Base::parse(&text).unwrap().filters.is_null());
    }

    #[test]
    fn new_item_defaults() {
        let b = Base::parse("filters:\n  and:\n    - file.hasTag(\"book\")\n    - file.inFolder(\"Books\")\nviews:\n  - type: table\n    filters: 'status == \"unread\"'\n").unwrap();
        let (folder, props) = b.new_item(&b.views()[0]);
        assert_eq!(folder.as_deref(), Some("Books"));
        assert_eq!(props, vec![("tags".to_string(), PropValue::List(vec!["book".into()])), ("status".to_string(), PropValue::Text("unread".into()))]);
    }

    #[test]
    fn summaries() {
        let n = |x: f64| Val::Num(x);
        let v = [n(600.0), n(400.0), n(300.0), Val::Null];
        assert_eq!(summarize("Sum", &v), n(1300.0));
        // An empty cell counts towards the average.
        assert_eq!(summarize("Average", &v), n(325.0));
        assert_eq!(summarize("Median", &v), n(400.0));
        assert_eq!(summarize("Range", &v), n(300.0));
        assert_eq!(summarize("Empty", &v), n(1.0));
        assert_eq!(summarize("Filled", &v), n(3.0));
        assert_eq!(summarize("Unique", &[Val::Str("a".into()), Val::Str("a".into()), Val::Str("b".into())]), n(2.0));
        assert_eq!(summarize("Checked", &[Val::Bool(true), Val::Bool(false), Val::Bool(true)]), n(2.0));
        let d = ["2024-01-01", "2024-01-11"].map(|d| Val::Date(parse_date(d).unwrap(), false));
        assert_eq!(summarize("Range", &d).written(), "10 days");
        assert_eq!(summarize("Earliest", &d), Val::Date(parse_date("2024-01-01").unwrap(), true));
        let mut b = Base::parse(BASE).unwrap();
        let text = b.set_summaries(0, &[("pages".into(), "Sum".into())]);
        assert_eq!(Base::parse(&text).unwrap().views()[0].summaries, vec![("pages".to_string(), "Sum".to_string())]);
    }

    #[test]
    fn writes_sort_back() {
        let mut b = Base::parse(BASE).unwrap();
        let text = b.set_sort(0, &[("file.name".into(), true)]);
        let b2 = Base::parse(&text).unwrap();
        assert_eq!(b2.views()[0].sort, vec![("file.name".to_string(), true)]);
        assert_eq!(b2.views()[1].name, "Unread");
        let mut e = Base::parse("").unwrap();
        let text = e.set_order(0, &["file.name".into(), "status".into()]);
        assert_eq!(Base::parse(&text).unwrap().views()[0].order, vec!["file.name", "status"]);
    }
}
