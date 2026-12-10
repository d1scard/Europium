//! Reading view: renders markdown as formatted, interactive content.

use europium::i18n::tr;
use super::theme::{self, Palette};
use super::{Action, Workspace, editor};
use europium::{index, links, paths};
use egui::text::{LayoutJob, TextFormat};
use egui::{Align, Color32, CornerRadius, FontFamily, FontId, Layout, RichText, Sense, Stroke, Ui};
use pulldown_cmark::{Alignment, CodeBlockKind, Event, LinkType, Parser, Tag, TagEnd};
use std::ops::Range;

#[derive(Clone, Copy, Default, PartialEq)]
pub(super) struct Sty {
    pub(super) bold: bool,
    pub(super) italic: bool,
    pub(super) strike: bool,
    pub(super) hl: bool,
    pub(super) under: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Target {
    Internal(String),
    External(String),
}

#[derive(Clone)]
pub(super) enum Inline {
    Text(String, Sty),
    Code(String),
    Link(Target, Vec<Inline>),
    /// `dest` plus the alt text / wikilink display (used for `|width`).
    Image {
        dest: String,
        alt: String,
        wiki: bool,
    },
    Tag(String),
    Break,
    /// A source line break inside a paragraph; a space with strict line
    /// breaks on.
    SoftBreak,
    Math(String),
    FootRef(String),
}

#[derive(Clone)]
pub(super) struct Item {
    /// Checked state and byte offset of `[ ]` in the source.
    pub(super) task: Option<(bool, usize)>,
    /// A checked task's text is struck through (only `x` does that).
    pub(super) struck: bool,
    pub(super) blocks: Vec<Block>,
}

#[derive(Clone)]
pub(super) enum Block {
    Heading(u8, Vec<Inline>),
    Para(Vec<Inline>),
    /// Inline content of a tight list item: no paragraph spacing.
    Plain(Vec<Inline>),
    List(Option<u64>, Vec<Item>),
    Quote(Vec<Block>),
    Callout {
        kind: String,
        title: String,
        fold: Option<char>,
        body: Vec<Block>,
    },
    Code(String, String),
    Table(Vec<Vec<Inline>>, Vec<Vec<Vec<Inline>>>, Vec<Alignment>),
    Rule,
    Math(String),
    Footnote(String, Vec<Block>),
}

struct Builder<'a> {
    text: &'a str,
    ev: Vec<(Event<'a>, Range<usize>)>,
    i: usize,
    /// How deep in other blocks this is.
    depth: usize,
    /// Where each of the outermost blocks starts.
    starts: Vec<usize>,
}

fn is_block_start(e: &Event) -> bool {
    matches!(
        e,
        Event::Start(
            Tag::Paragraph
                | Tag::Heading { .. }
                | Tag::BlockQuote(_)
                | Tag::CodeBlock(_)
                | Tag::List(_)
                | Tag::Table(_)
                | Tag::HtmlBlock
                | Tag::FootnoteDefinition(_)
                | Tag::MetadataBlock(_)
        ) | Event::Rule
            | Event::DisplayMath(_)
    )
}

impl<'a> Builder<'a> {
    fn peek(&self) -> Option<&Event<'a>> {
        self.ev.get(self.i).map(|(e, _)| e)
    }

    /// Parse blocks until `stop` matches (the stop event is consumed).
    fn blocks(&mut self, stop: &dyn Fn(&Event) -> bool) -> Vec<Block> {
        let mut out = Vec::new();
        self.depth += 1;
        let mut at = 0;
        while self.i < self.ev.len() {
            if self.depth == 1 {
                self.starts.resize(out.len(), at);
                at = self.ev[self.i].1.start;
            }
            let e = self.ev[self.i].0.clone();
            if stop(&e) {
                self.i += 1;
                break;
            }
            match e {
                Event::Start(Tag::Paragraph) => {
                    self.i += 1;
                    // `$$…$$` inside a paragraph splits it around a math block.
                    loop {
                        let inl = self.inlines(&|e| matches!(e, Event::End(TagEnd::Paragraph) | Event::DisplayMath(_)), false);
                        if inl.iter().any(|x| !matches!(x, Inline::SoftBreak | Inline::Break)) {
                            let trimmed: Vec<Inline> = {
                                let a = inl.iter().position(|x| !matches!(x, Inline::SoftBreak | Inline::Break)).unwrap_or(0);
                                let b = inl.iter().rposition(|x| !matches!(x, Inline::SoftBreak | Inline::Break)).map_or(inl.len(), |b| b + 1);
                                inl[a..b].to_vec()
                            };
                            out.push(Block::Para(trimmed));
                        }
                        match self.peek() {
                            Some(Event::DisplayMath(m)) => {
                                out.push(Block::Math(m.to_string()));
                                self.i += 1;
                            }
                            Some(Event::End(TagEnd::Paragraph)) => {
                                self.i += 1;
                                break;
                            }
                            _ => break,
                        }
                    }
                }
                Event::Start(Tag::Heading { level, .. }) => {
                    self.i += 1;
                    let inl = self.inlines(&|e| matches!(e, Event::End(TagEnd::Heading(_))), true);
                    out.push(Block::Heading(level as u8, inl));
                }
                Event::Start(Tag::BlockQuote(_)) => {
                    self.i += 1;
                    let inner = self.blocks(&|e| matches!(e, Event::End(TagEnd::BlockQuote(_))));
                    out.push(quote_or_callout(inner));
                }
                Event::Start(Tag::CodeBlock(kind)) => {
                    self.i += 1;
                    let lang = match kind {
                        CodeBlockKind::Fenced(l) => l.to_string(),
                        CodeBlockKind::Indented => String::new(),
                    };
                    let mut s = String::new();
                    while let Some(e) = self.peek() {
                        match e {
                            Event::End(TagEnd::CodeBlock) => {
                                self.i += 1;
                                break;
                            }
                            Event::Text(t) => s.push_str(t),
                            _ => {}
                        }
                        self.i += 1;
                    }
                    out.push(Block::Code(lang, s.trim_end_matches('\n').to_string()));
                }
                Event::Start(Tag::List(start)) => {
                    self.i += 1;
                    let mut items = Vec::new();
                    while let Some(e) = self.peek() {
                        match e {
                            Event::End(TagEnd::List(_)) => {
                                self.i += 1;
                                break;
                            }
                            Event::Start(Tag::Item) => {
                                let from = self.ev[self.i].1.clone();
                                self.i += 1;
                                let mut task = None;
                                if let Some((Event::TaskListMarker(c), tr)) = self.ev.get(self.i).cloned() {
                                    task = Some((c, tr.start));
                                    self.i += 1;
                                }
                                let blocks = self.blocks(&|e| matches!(e, Event::End(TagEnd::Item)));
                                let mut struck = task.is_some_and(|t| t.0);
                                let mut blocks = blocks;
                                // Any other character checks the box too.
                                if task.is_none()
                                    && let Some(Block::Para(inl) | Block::Plain(inl)) = blocks.first_mut()
                                    && let Some(Inline::Text(t, _)) = inl.first_mut()
                                    && let Some(n) = odd_task(t)
                                    && let Some(at) = self.text.get(from.clone()).and_then(|s| s.find('['))
                                {
                                    task = Some((true, from.start + at));
                                    struck = false;
                                    t.replace_range(..n, "");
                                }
                                items.push(Item { task, struck, blocks });
                            }
                            _ => self.i += 1,
                        }
                    }
                    out.push(Block::List(start, items));
                }
                Event::Start(Tag::Table(aligns)) => {
                    self.i += 1;
                    let mut head = Vec::new();
                    let mut rows: Vec<Vec<Vec<Inline>>> = Vec::new();
                    let mut in_head = false;
                    while let Some(e) = self.peek().cloned() {
                        match e {
                            Event::End(TagEnd::Table) => {
                                self.i += 1;
                                break;
                            }
                            Event::Start(Tag::TableHead) => {
                                in_head = true;
                                self.i += 1;
                            }
                            Event::End(TagEnd::TableHead) => {
                                in_head = false;
                                self.i += 1;
                            }
                            Event::Start(Tag::TableRow) => {
                                rows.push(Vec::new());
                                self.i += 1;
                            }
                            Event::Start(Tag::TableCell) => {
                                self.i += 1;
                                let c = self.inlines(&|e| matches!(e, Event::End(TagEnd::TableCell)), true);
                                if in_head {
                                    head.push(c);
                                } else if let Some(r) = rows.last_mut() {
                                    r.push(c);
                                }
                            }
                            _ => self.i += 1,
                        }
                    }
                    out.push(Block::Table(head, rows, aligns));
                }
                Event::Start(Tag::HtmlBlock) => {
                    self.i += 1;
                    let mut s = String::new();
                    while let Some(e) = self.peek() {
                        match e {
                            Event::End(TagEnd::HtmlBlock) => {
                                self.i += 1;
                                break;
                            }
                            Event::Html(t) | Event::Text(t) => s.push_str(t),
                            _ => {}
                        }
                        self.i += 1;
                    }
                    let s = s.trim().to_string();
                    out.extend(html_blocks(&s));
                }
                Event::Start(Tag::FootnoteDefinition(label)) => {
                    self.i += 1;
                    let inner = self.blocks(&|e| matches!(e, Event::End(TagEnd::FootnoteDefinition)));
                    out.push(Block::Footnote(label.to_string(), inner));
                }
                Event::Start(Tag::MetadataBlock(_)) => {
                    self.i += 1;
                    while self.i < self.ev.len() {
                        let end = matches!(self.ev[self.i].0, Event::End(TagEnd::MetadataBlock(_)));
                        self.i += 1;
                        if end {
                            break;
                        }
                    }
                }
                Event::Rule => {
                    self.i += 1;
                    out.push(Block::Rule);
                }
                Event::DisplayMath(m) => {
                    self.i += 1;
                    out.push(Block::Math(m.to_string()));
                }
                Event::End(_) => self.i += 1,
                _ => {
                    // Inline content directly in a block (tight list items).
                    let inl = self.inlines(&|e| is_block_start(e) || matches!(e, Event::End(_)), false);
                    if !inl.is_empty() {
                        out.push(Block::Plain(inl));
                    } else {
                        self.i += 1;
                    }
                }
            }
        }
        if self.depth == 1 {
            self.starts.resize(out.len(), at);
        }
        self.depth -= 1;
        out
    }

    /// Parse inline events until `stop`. With `consume`, the stop event is
    /// consumed; otherwise it is left for the caller. Inner `End` events of
    /// inline containers are handled here.
    fn inlines(&mut self, stop: &dyn Fn(&Event) -> bool, consume: bool) -> Vec<Inline> {
        let mut out = Vec::new();
        let mut sty = Sty::default();
        let mut stack: Vec<Sty> = Vec::new();
        // Open HTML tags, and the style outside each.
        let mut html: Vec<(String, Sty)> = Vec::new();
        while self.i < self.ev.len() {
            let e = self.ev[self.i].0.clone();
            let inline_end = matches!(e, Event::End(TagEnd::Emphasis | TagEnd::Strong | TagEnd::Strikethrough));
            if !inline_end && stop(&e) {
                if consume {
                    self.i += 1;
                }
                break;
            }
            self.i += 1;
            match e {
                Event::Text(t) => out.push(Inline::Text(one_space(&t), sty)),
                Event::Code(t) => out.push(Inline::Code(t.to_string())),
                Event::InlineMath(t) => out.push(Inline::Math(t.to_string())),
                Event::SoftBreak => out.push(Inline::SoftBreak),
                Event::HardBreak => out.push(Inline::Break),
                Event::FootnoteReference(l) => out.push(Inline::FootRef(l.to_string())),
                Event::InlineHtml(h) | Event::Html(h) => {
                    let h = h.to_string();
                    if h.eq_ignore_ascii_case("<br>") || h.eq_ignore_ascii_case("<br/>") || h.eq_ignore_ascii_case("<br />") {
                        out.push(Inline::Break);
                    } else {
                        html_style(&h, &mut sty, &mut html);
                    }
                }
                Event::Start(Tag::Emphasis) => {
                    stack.push(sty);
                    sty.italic = true;
                }
                Event::Start(Tag::Strong) => {
                    stack.push(sty);
                    sty.bold = true;
                }
                Event::Start(Tag::Strikethrough) => {
                    stack.push(sty);
                    sty.strike = true;
                }
                Event::End(TagEnd::Emphasis | TagEnd::Strong | TagEnd::Strikethrough) => {
                    sty = stack.pop().unwrap_or_default();
                }
                Event::Start(Tag::Link { link_type, dest_url, .. }) => {
                    let children = self.inlines(&|e| matches!(e, Event::End(TagEnd::Link)), true);
                    let children: Vec<Inline> = children
                        .into_iter()
                        .map(|c| match c {
                            Inline::Text(t, s) => Inline::Text(t, Sty { bold: s.bold || sty.bold, italic: s.italic || sty.italic, ..s }),
                            o => o,
                        })
                        .collect();
                    // In a table the `|` is written `\\|`.
                    let wiki = matches!(link_type, LinkType::WikiLink { .. });
                    let d = if wiki { dest_url.trim_end_matches('\\').to_string() } else { dest_url.to_string() };
                    // `[[Note#Heading]]` reads "Note > Heading".
                    let children = match link_type {
                        LinkType::WikiLink { has_pothole: false } if d.contains('#') => {
                            vec![Inline::Text(d.split('#').map(str::trim).filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" > "), sty)]
                        }
                        _ => children,
                    };
                    let target = match link_type {
                        LinkType::WikiLink { .. } => Target::Internal(d),
                        _ if links::is_external_url(&d) => Target::External(d),
                        _ => Target::Internal(links::percent_decode(&d)),
                    };
                    out.push(Inline::Link(target, children));
                }
                Event::Start(Tag::Image { link_type, dest_url, .. }) => {
                    let alt = plain(&self.inlines(&|e| matches!(e, Event::End(TagEnd::Image)), true));
                    let wiki = matches!(link_type, LinkType::WikiLink { .. });
                    let dest = if wiki { dest_url.trim_end_matches('\\').to_string() } else if links::is_external_url(&dest_url) { dest_url.to_string() } else { links::percent_decode(&dest_url) };
                    out.push(Inline::Image { dest, alt, wiki });
                }
                _ => {}
            }
        }
        post_process(out)
    }
}

/// Spaces and tabs in a row read as one space.
fn one_space(t: &str) -> String {
    let mut out = String::with_capacity(t.len());
    for c in t.chars() {
        match c {
            ' ' | '\t' if out.ends_with(' ') => {}
            '\t' => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

/// How long the `[?] ` at the start of a list item is.
fn odd_task(t: &str) -> Option<usize> {
    let mut c = t.strip_prefix('[')?.chars();
    let mark = c.next()?;
    c.as_str().starts_with("] ").then(|| mark.len_utf8() + 3)
}

pub(super) fn plain(v: &[Inline]) -> String {
    let mut s = String::new();
    for i in v {
        match i {
            Inline::Text(t, _) | Inline::Code(t) | Inline::Math(t) => s.push_str(t),
            Inline::Link(_, c) => s.push_str(&plain(c)),
            Inline::Tag(t) => s.push_str(t),
            Inline::Break | Inline::SoftBreak => s.push(' '),
            Inline::Image { alt, .. } => s.push_str(alt),
            Inline::FootRef(l) => s.push_str(l),
        }
    }
    s
}

/// Split `==highlight==` runs and `#tags` out of text nodes.
fn post_process(v: Vec<Inline>) -> Vec<Inline> {
    // (The parser cuts text at brackets.)
    let mut joined: Vec<Inline> = Vec::with_capacity(v.len());
    for i in v {
        match (joined.last_mut(), &i) {
            (Some(Inline::Text(a, sa)), Inline::Text(b, sb)) if sa == sb => a.push_str(b),
            _ => joined.push(i),
        }
    }
    let v = joined;
    let mut out = Vec::new();
    let mut hl = false;
    let mut prev_ws = true;
    for i in v {
        match i {
            Inline::Text(t, mut s) => {
                let html_hl = s.hl;
                let parts: Vec<&str> = t.split("==").collect();
                for (k, part) in parts.iter().enumerate() {
                    if k > 0 {
                        hl = !hl;
                    }
                    s.hl |= hl;
                    split_urls(part, s, &mut out, &mut prev_ws);
                    s.hl = html_hl;
                }
            }
            other => {
                prev_ws = matches!(other, Inline::Break | Inline::SoftBreak);
                out.push(other);
            }
        }
    }
    out
}

/// Web addresses in text are links.
fn split_urls(t: &str, s: Sty, out: &mut Vec<Inline>, prev_ws: &mut bool) {
    let mut rest = t;
    let mut from = 0;
    while let Some(i) = rest[from..].find("http").map(|i| from + i) {
        let word = &rest[i..];
        let bound = match rest[..i].chars().next_back() {
            Some(c) => !c.is_alphanumeric(),
            None => true,
        };
        let len = europium::editing::url_len(word);
        if !bound || len == 0 {
            from = i + 4;
            continue;
        }
        split_tags(&rest[..i], s, out, prev_ws);
        let url = &word[..len];
        out.push(Inline::Link(Target::External(url.to_string()), vec![Inline::Text(url.to_string(), s)]));
        *prev_ws = false;
        rest = &word[len..];
        from = 0;
    }
    split_tags(rest, s, out, prev_ws);
}

/// The name of an HTML tag, and whether it closes.
fn tag_name(h: &str) -> Option<(String, bool)> {
    let t = h.strip_prefix('<')?;
    let (t, closing) = t.strip_prefix('/').map_or((t, false), |t| (t, true));
    let n: String = t.chars().take_while(char::is_ascii_alphanumeric).collect();
    (!n.is_empty()).then(|| (n.to_ascii_lowercase(), closing))
}

/// What an HTML tag in a line does to the text's style.
fn html_style(h: &str, sty: &mut Sty, open: &mut Vec<(String, Sty)>) {
    let Some((name, closing)) = tag_name(h) else { return };
    if closing {
        if let Some(k) = open.iter().rposition(|o| o.0 == name) {
            *sty = open[k].1;
            open.truncate(k);
        }
        return;
    }
    let before = *sty;
    match name.as_str() {
        "b" | "strong" => sty.bold = true,
        "i" | "em" | "cite" | "var" => sty.italic = true,
        "s" | "del" | "strike" => sty.strike = true,
        "u" | "ins" => sty.under = true,
        "mark" => sty.hl = true,
        _ => return,
    }
    open.push((name, before));
}

/// Whether a block of HTML has anything to show.
pub(super) fn shows_html(h: &str) -> bool {
    !html_blocks(h).is_empty()
}

/// A block of HTML, as blocks of its own.
fn html_blocks(h: &str) -> Vec<Block> {
    let mut out = vec![];
    let mut rest = h;
    // Code as it is written.
    while let Some(a) = rest.to_ascii_lowercase().find("<pre") {
        let Some(open) = rest[a..].find('>').map(|i| a + i + 1) else { break };
        let end = rest[open..].to_ascii_lowercase().find("</pre").map_or(rest.len(), |i| open + i);
        out.extend(html_text(&rest[..a]));
        let inner = rest[open..end].strip_prefix('\n').unwrap_or(&rest[open..end]);
        let mut code = String::new();
        let mut lang = String::new();
        let mut t = inner;
        while let Some(i) = t.find('<') {
            code.push_str(&t[..i]);
            let n = t[i..].find('>').filter(|_| tag_name(&t[i..]).is_some()).map_or(1, |k| k + 1);
            if n == 1 {
                code.push('<');
            } else if let Some(l) = t[i..i + n].split("language-").nth(1) {
                lang = l.chars().take_while(|c| c.is_alphanumeric() || "+-#".contains(*c)).collect();
            }
            t = &t[i + n..];
        }
        code.push_str(t);
        out.push(Block::Code(lang, europium::html::decode(&code).trim_end().to_string()));
        rest = rest[end..].find('>').map_or("", |i| &rest[end + i + 1..]);
    }
    out.extend(html_text(rest));
    out
}

fn html_text(h: &str) -> Vec<Block> {
    if h.trim().is_empty() {
        return vec![];
    }
    // What is still HTML after this is text that only looks like it.
    build(&europium::html::fragment_to_markdown(h).replace('<', "\\<"))
}

fn split_tags(t: &str, s: Sty, out: &mut Vec<Inline>, prev_ws: &mut bool) {
    let mut start = 0;
    let mut iter = t.char_indices().peekable();
    while let Some((i, c)) = iter.next() {
        let boundary = if i == 0 { *prev_ws } else { t[..i].ends_with(char::is_whitespace) };
        if c == '#' && boundary {
            let len: usize = t[i + 1..].chars().take_while(|c| links::is_tag_char(*c)).map(char::len_utf8).sum();
            if len > 0 && t[i + 1..i + 1 + len].chars().any(|c| !c.is_ascii_digit()) {
                if start < i {
                    out.push(Inline::Text(t[start..i].to_string(), s));
                }
                out.push(Inline::Tag(t[i..i + 1 + len].to_string()));
                start = i + 1 + len;
                while iter.peek().is_some_and(|(j, _)| *j < start) {
                    iter.next();
                }
            }
        }
    }
    if start < t.len() {
        out.push(Inline::Text(t[start..].to_string(), s));
    }
    if !t.is_empty() {
        *prev_ws = t.ends_with(char::is_whitespace);
    }
}

fn quote_or_callout(inner: Vec<Block>) -> Block {
    let Some(Block::Para(first)) = inner.first() else {
        return Block::Quote(inner);
    };
    // The callout header is the first line of the first paragraph.
    let k = first.iter().position(|i| matches!(i, Inline::Break | Inline::SoftBreak)).unwrap_or(first.len());
    let line = plain(&first[..k]);
    let Some((kind, after)) = line.strip_prefix("[!").and_then(|r| r.find(']').map(|c| (r[..c].to_lowercase(), r[c + 1..].to_string()))) else {
        return Block::Quote(inner);
    };
    let fold = after.chars().next().filter(|c| *c == '-' || *c == '+');
    let title_src = after.trim_start_matches(['-', '+']).trim();
    let title = if title_src.is_empty() {
        let mut c = kind.chars();
        c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
    } else {
        title_src.to_string()
    };
    let mut body = Vec::new();
    if k + 1 < first.len() {
        body.push(Block::Para(first[k + 1..].to_vec()));
    }
    body.extend(inner.into_iter().skip(1));
    Block::Callout { kind, title, fold, body }
}

pub(super) fn build(text: &str) -> Vec<Block> {
    build_at(text).0
}

/// The blocks of a text, and where each starts.
fn build_at(text: &str) -> (Vec<Block>, Vec<usize>) {
    let ev: Vec<(Event, Range<usize>)> = Parser::new_ext(text, links::parser_options()).into_offset_iter().collect();
    let mut b = Builder { text, ev, i: 0, depth: 0, starts: vec![] };
    let mut blocks = b.blocks(&|_| false);
    let mut starts = b.starts;
    tidy(&mut blocks, &mut starts);
    footnotes(&mut blocks, &mut starts);
    (blocks, starts)
}

/// Leave out block ids (`^id` at the end of a block).
fn tidy(blocks: &mut Vec<Block>, starts: &mut Vec<usize>) {
    let mut k = 0;
    while k < blocks.len() {
        match &mut blocks[k] {
            Block::Para(inl) | Block::Plain(inl) => {
                drop_block_id(inl);
                if inl.is_empty() {
                    blocks.remove(k);
                    if k < starts.len() {
                        starts.remove(k);
                    }
                    continue;
                }
            }
            Block::List(_, items) => items.iter_mut().for_each(|i| tidy(&mut i.blocks, &mut vec![])),
            Block::Quote(b) | Block::Callout { body: b, .. } | Block::Footnote(_, b) => tidy(b, &mut vec![]),
            _ => {}
        }
        k += 1;
    }
}

fn drop_block_id(inl: &mut Vec<Inline>) {
    let alone = inl.len() == 1 || inl.len() > 1 && matches!(inl[inl.len() - 2], Inline::SoftBreak | Inline::Break);
    let Some(Inline::Text(t, _)) = inl.last_mut() else { return };
    let s = t.trim_end();
    let Some(at) = s.rfind('^') else { return };
    let id = &s[at + 1..];
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') || !(s[..at].ends_with([' ', '\t']) || at == 0 && alone) {
        return;
    }
    let keep = s[..at].trim_end().len();
    t.truncate(keep);
    if keep == 0 {
        inl.pop();
    }
    while matches!(inl.last(), Some(Inline::SoftBreak | Inline::Break)) {
        inl.pop();
    }
}

/// Number the footnotes in the order they are referred to, and put their
/// text at the end.
fn footnotes(blocks: &mut Vec<Block>, starts: &mut Vec<usize>) {
    struct Notes {
        names: Vec<String>,
        /// Those written in place (`^[…]`).
        inline: Vec<(String, Vec<Inline>)>,
    }
    fn line(v: &mut Vec<Inline>, n: &mut Notes) {
        let mut out = Vec::with_capacity(v.len());
        let mut it = std::mem::take(v).into_iter().peekable();
        while let Some(i) = it.next() {
            match i {
                Inline::FootRef(l) => {
                    let k = n.names.iter().position(|x| *x == l).unwrap_or_else(|| {
                        n.names.push(l);
                        n.names.len() - 1
                    });
                    out.push(Inline::FootRef((k + 1).to_string()));
                }
                Inline::Text(t, s) if t.contains("^[") => {
                    let a = t.find("^[").unwrap_or(0);
                    // Up to the bracket that closes it, maybe past other
                    // inlines.
                    let mut depth = 0usize;
                    let mut close = |t: &str| {
                        for (k, c) in t.char_indices() {
                            match c {
                                '[' => depth += 1,
                                ']' if depth == 0 => return Some(k),
                                ']' => depth -= 1,
                                _ => {}
                            }
                        }
                        None
                    };
                    let mut body = vec![];
                    let mut part = t[a + 2..].to_string();
                    let mut sty = s;
                    let rest = loop {
                        if let Some(k) = close(&part) {
                            body.push(Inline::Text(part[..k].to_string(), sty));
                            break Some(part[k + 1..].to_string());
                        }
                        body.push(Inline::Text(std::mem::take(&mut part), sty));
                        match it.next() {
                            Some(Inline::Text(t, s)) => (part, sty) = (t, s),
                            Some(o) => body.push(o),
                            None => break None,
                        }
                    };
                    if a > 0 {
                        out.push(Inline::Text(t[..a].to_string(), s));
                    }
                    match rest {
                        Some(rest) => {
                            let name = format!("^{}", n.names.len());
                            n.names.push(name.clone());
                            n.inline.push((name, body));
                            out.push(Inline::FootRef(n.names.len().to_string()));
                            if !rest.is_empty() {
                                let mut more = vec![Inline::Text(rest, sty)];
                                more.extend(it);
                                line(&mut more, n);
                                out.extend(more);
                                break;
                            }
                        }
                        None => {
                            out.push(Inline::Text("^[".into(), s));
                            out.extend(body);
                        }
                    }
                }
                o => out.push(o),
            }
        }
        *v = out;
    }
    fn walk(b: &mut Block, n: &mut Notes) {
        match b {
            Block::Para(v) | Block::Plain(v) | Block::Heading(_, v) => line(v, n),
            Block::List(_, items) => items.iter_mut().flat_map(|i| &mut i.blocks).for_each(|b| walk(b, n)),
            Block::Quote(v) | Block::Callout { body: v, .. } => v.iter_mut().for_each(|b| walk(b, n)),
            Block::Table(h, r, _) => h.iter_mut().chain(r.iter_mut().flatten()).for_each(|c| line(c, n)),
            _ => {}
        }
    }
    let mut n = Notes { names: vec![], inline: vec![] };
    for b in blocks.iter_mut() {
        walk(b, &mut n);
    }
    let mut defs: Vec<(String, usize, Vec<Block>)> = vec![];
    let mut k = 0;
    while k < blocks.len() {
        if matches!(blocks[k], Block::Footnote(..)) {
            let at = if k < starts.len() { starts.remove(k) } else { 0 };
            if let Block::Footnote(l, v) = blocks.remove(k) {
                defs.push((l, at, v));
            }
        } else {
            k += 1;
        }
    }
    let mut first = true;
    for (k, name) in n.names.iter().enumerate() {
        let (at, body) = match n.inline.iter().find(|x| x.0 == *name) {
            Some(x) => (starts.last().copied().unwrap_or(0), vec![Block::Para(x.1.clone())]),
            None => match defs.iter().find(|d| d.0 == *name) {
                Some(d) => (d.1, d.2.clone()),
                None => continue,
            },
        };
        if std::mem::take(&mut first) {
            blocks.push(Block::Rule);
            starts.push(at);
        }
        blocks.push(Block::Footnote((k + 1).to_string(), body));
        starts.push(at);
    }
}

pub(super) fn callout_color(kind: &str) -> Color32 {
    match kind {
        "abstract" | "summary" | "tldr" | "tip" | "hint" | "important" => Color32::from_rgb(0x00, 0xbf, 0xbc),
        "success" | "check" | "done" => Color32::from_rgb(0x08, 0xb9, 0x4e),
        "question" | "help" | "faq" | "warning" | "caution" | "attention" => Color32::from_rgb(0xec, 0x75, 0x00),
        "failure" | "fail" | "missing" | "danger" | "error" | "bug" => Color32::from_rgb(0xe9, 0x31, 0x47),
        "example" => Color32::from_rgb(0x78, 0x52, 0xee),
        "quote" | "cite" => Color32::from_rgb(0x9e, 0x9e, 0x9e),
        _ => Color32::from_rgb(0x08, 0x6d, 0xdd),
    }
}

/// The icon of a callout's title.
fn callout_icon(kind: &str) -> &'static str {
    match kind {
        "abstract" | "summary" | "tldr" => "clipboard-list",
        "info" => "info",
        "todo" => "check-circle-2",
        "important" | "tip" | "hint" => "flame",
        "success" | "check" | "done" => "check",
        "question" | "help" | "faq" => "help-circle",
        "warning" | "caution" | "attention" => "alert-triangle",
        "failure" | "fail" | "missing" => "x",
        "danger" | "error" => "zap",
        "bug" => "bug",
        "example" => "list",
        "quote" | "cite" => "quote",
        _ => "pencil",
    }
}

pub(super) struct Ctx<'a> {
    p: &'a Palette,
    base: f32,
    source: String,
    /// Added to task offsets to map them to the source file.
    offset_base: usize,
    depth: usize,
    bold: FontFamily,
}

impl<'a> Ctx<'a> {
    /// For parts of `source` drawn on their own.
    pub(super) fn new(ui: &Ui, p: &'a Palette, base: f32, source: &str) -> Ctx<'a> {
        Ctx { p, base, source: source.to_string(), offset_base: 0, depth: 1, bold: editor::bold_family(ui) }
    }
}

/// A table cell's text, parsed: always as inline text, never as a list or
/// a heading.
pub(super) fn cell_inlines(text: &str) -> Vec<Inline> {
    if let Some(Block::Para(inl)) = Some(build(text)).filter(|b| b.len() == 1).map(|mut b| b.remove(0)) {
        return inl;
    }
    match build(&format!("\u{200b}{text}")).into_iter().next() {
        Some(Block::Para(mut inl)) => {
            if let Some(Inline::Text(t, _)) = inl.first_mut() {
                *t = t.trim_start_matches('\u{200b}').to_string();
            }
            inl
        }
        _ => vec![Inline::Text(text.to_string(), Sty::default())],
    }
}

pub fn show_note(ui: &mut Ui, ws: &mut Workspace, p: &Palette, path: &str, text: &str) {
    let col = editor::column_width(ui, ws);
    let base = {
        let s = ws.config.appearance.num("baseFontSize") as f32;
        if (8.0..=40.0).contains(&s) { s } else { 16.0 }
    };
    let bold = editor::bold_family(ui);
    egui::ScrollArea::vertical().id_salt(("reader-scroll", path)).auto_shrink([false; 2]).show(ui, |ui| {
        let pad = ((ui.available_width() - col) / 2.0).max(16.0);
        ui.horizontal(|ui| {
            ui.add_space(pad);
            ui.vertical(|ui| {
                ui.set_width(col);
                ui.add_space(24.0);
                editor::inline_title(ui, ws, p, path);
                let cx = Ctx { p, base, source: path.to_string(), offset_base: 0, depth: 0, bold };
                render_text(ui, ws, &cx, text, true);
                if ws.backlinks_in_doc && ws.core_plugin("backlink") {
                    super::panels::backlinks_in_document(ui, ws, p, path);
                }
                ui.add_space(ui.available_height().max(120.0));
            });
        });
    });
}

/// Markdown from `source` rendered at `base` font size, without
/// properties (slides, previews).
pub fn render_fragment(ui: &mut Ui, ws: &mut Workspace, p: &Palette, source: &str, text: &str, base: f32) {
    let bold = editor::bold_family(ui);
    let cx = Ctx { p, base, source: source.to_string(), offset_base: 0, depth: 0, bold };
    render_text(ui, ws, &cx, text, false);
}

/// One block of `source` starting at `offset`, for Live Preview.
pub fn render_block(ui: &mut Ui, ws: &mut Workspace, p: &Palette, source: &str, text: &str, offset: usize, base: f32) {
    let bold = editor::bold_family(ui);
    let cx = Ctx { p, base, source: source.to_string(), offset_base: offset, depth: 1, bold };
    let blocks = build(&links::strip_comments(text));
    for b in &blocks {
        block(ui, ws, &cx, b);
    }
}

fn render_text(ui: &mut Ui, ws: &mut Workspace, cx: &Ctx, text: &str, show_props: bool) {
    let parsed_fm = links::frontmatter_range(text);
    let body = match &parsed_fm {
        Some(r) => links::blank_range(text, r),
        None => text.to_string(),
    };
    if show_props && cx.depth == 0 && ws.config.app.str("propertiesInDocument") == "visible" {
        // The same editable form as in Live Preview.
        if let Some(new) = super::properties::block(ui, ws, cx.p, &cx.source, text)
            && let Some(b) = ws.buffers.get_mut(&cx.source)
        {
            b.set_text(new);
            ws.on_edited();
        }
    } else if show_props
        && ws.config.app.str("propertiesInDocument") != "hidden"
        && let Some(fm) = links::parse(text).frontmatter
        && !fm.props.is_empty()
    {
        properties(ui, ws, cx, &fm);
    }
    let (blocks, starts) = build_at(&links::strip_comments(&body));
    // The block to scroll to.
    let to = match cx.depth == 0 && show_props {
        true => ws.jump.take().and_then(|j| super::jump_offset(text, &j)).and_then(|at| starts.iter().rposition(|s| *s <= at)),
        false => None,
    };
    let block = |ui: &mut Ui, ws: &mut Workspace, cx: &Ctx, i: usize, b: &Block| {
        let top = ui.cursor().min;
        block(ui, ws, cx, b);
        if to == Some(i) {
            ui.scroll_to_rect(egui::Rect::from_min_size(top, egui::vec2(1.0, 1.0)), Some(Align::TOP));
        }
    };
    // Heading folds (top level of a note only), shared with the editor:
    // keyed by the heading's line.
    let foldable = cx.depth == 0 && show_props && ws.config.app.bool("foldHeading");
    if !foldable {
        for (i, b) in blocks.iter().enumerate() {
            block(ui, ws, cx, i, b);
        }
        return;
    }
    let heading_lines: Vec<usize> = links::parse(text).headings.iter().map(|h| text[..h.offset].matches('\n').count()).collect();
    let mut hi = 0;
    let mut skip_below: Option<u8> = None;
    for (bi, b) in blocks.iter().enumerate() {
        let Block::Heading(level, ..) = b else {
            if skip_below.is_none() {
                block(ui, ws, cx, bi, b);
            }
            continue;
        };
        let line = heading_lines.get(hi).copied();
        hi += 1;
        match skip_below {
            Some(l) if *level > l => continue,
            _ => skip_below = None,
        }
        let folded = line.is_some_and(|l| ws.editor.folds.get(&cx.source).is_some_and(|f| f.contains(&l)));
        // Only headings with something under them fold.
        let has_body = blocks[bi + 1..].first().is_some_and(|n| !matches!(n, Block::Heading(l2, ..) if l2 <= level));
        let top = ui.cursor().top();
        block(ui, ws, cx, bi, b);
        let Some(line) = line.filter(|_| has_body || folded) else { continue };
        let gap = if *level <= 2 { 14.0 } else { 10.0 };
        let size = cx.base * theme::HEADING_SCALE[(*level as usize).clamp(1, 6) - 1];
        let left = ui.min_rect().left();
        let row = egui::Rect::from_min_max(egui::pos2(left - 26.0, top + gap), egui::pos2(ui.max_rect().right(), top + gap + size * 1.5));
        let hovered = ui.rect_contains_pointer(row);
        let cr = egui::Rect::from_center_size(egui::pos2(left - 13.0, row.center().y), egui::vec2(18.0, 18.0));
        let resp = ui.interact(cr, super::groups::pane_id(("reader-fold", &cx.source, line)), egui::Sense::click());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Fold heading line {}", line + 1)));
        if hovered || folded || resp.hovered() {
            let icon = if folded { super::icons::Icon::ChevronRight } else { super::icons::Icon::ChevronDown };
            super::icons::paint(ui.painter(), cr.shrink(2.0), icon, if resp.hovered() { cx.p.text_normal } else { cx.p.text_faint });
        }
        if resp.clicked() {
            let set = ws.editor.folds.entry(cx.source.clone()).or_default();
            if !set.remove(&line) {
                set.insert(line);
            }
        }
        if folded {
            skip_below = Some(*level);
        }
    }
}

fn properties(ui: &mut Ui, ws: &mut Workspace, cx: &Ctx, fm: &links::Frontmatter) {
    let p = cx.p;
    ui.label(RichText::new(tr("Properties")).color(p.text_muted).size(theme::UI_SMALL));
    egui::Grid::new(("props", &cx.source, cx.depth)).num_columns(2).spacing([16.0, 4.0]).show(ui, |ui| {
        for (k, v) in &fm.props {
            ui.label(RichText::new(k).color(p.text_muted));
            ui.horizontal_wrapped(|ui| {
                for item in v.items() {
                    let inner = item.trim();
                    if inner.starts_with("[[") && inner.ends_with("]]") {
                        let (path, sub, disp) = links::split_wikilink_inner(&inner[2..inner.len() - 2]);
                        let label = disp.unwrap_or_else(|| path.clone());
                        let r = link_label(ui, &label, p.text_accent, cx);
                        if r.clicked() {
                            ws.actions.push(Action::OpenLink {
                                linktext: format!("{path}{sub}"),
                                source: cx.source.clone(),
                                new_tab: ui.input(|i| i.modifiers.command),
                            });
                        }
                    } else if k.eq_ignore_ascii_case("tags") {
                        let t = format!("#{}", inner.trim_start_matches('#'));
                        tag_chip(ui, ws, cx, &t);
                    } else {
                        ui.label(RichText::new(inner).color(p.text_normal));
                    }
                }
            });
            ui.end_row();
        }
    });
    ui.add_space(12.0);
    ui.separator();
    ui.add_space(8.0);
}

fn block(ui: &mut Ui, ws: &mut Workspace, cx: &Ctx, b: &Block) {
    let p = cx.p;
    match b {
        Block::Heading(level, inl) => {
            ui.add_space(if *level <= 2 { 14.0 } else { 10.0 });
            let size = cx.base * theme::HEADING_SCALE[(*level as usize).clamp(1, 6) - 1];
            paragraph(ui, ws, cx, inl, size, true);
            ui.add_space(4.0);
        }
        Block::Para(inl) => {
            paragraph(ui, ws, cx, inl, cx.base, false);
            ui.add_space(cx.base * 0.6);
        }
        Block::Plain(inl) => {
            paragraph(ui, ws, cx, inl, cx.base, false);
        }
        Block::List(start, items) => {
            // (As wide as the longest number.)
            let font = FontId::proportional(cx.base);
            let longest = start.map_or(0.0, |s| ui.painter().layout_no_wrap(format!("{}.", s + items.len().saturating_sub(1) as u64), font, Color32::WHITE).size().x);
            let marker_w = (longest + 1.0).max(22.0);
            for (n, it) in items.iter().enumerate() {
                ui.horizontal(|ui| {
                    ui.add_space(4.0);
                    ui.allocate_ui_with_layout(egui::vec2(marker_w, cx.base * 1.5), Layout::top_down(Align::RIGHT), |ui| {
                        if let Some((checked, off)) = it.task {
                            let (r, resp) = ui.allocate_exact_size(egui::vec2(marker_w, cx.base * 1.5), Sense::click());
                            resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, checked, "Task"));
                            let b = egui::Rect::from_center_size(egui::pos2(r.right() - cx.base * 0.5 - 2.0, r.center().y), egui::Vec2::splat(cx.base));
                            super::live::paint_checkbox(ui.painter(), b, checked, p);
                            if resp.clicked() {
                                ws.actions.push(Action::ToggleTask { path: cx.source.clone(), offset: cx.offset_base + off });
                            }
                        } else if let Some(s) = start {
                            ui.label(RichText::new(format!("{}.", s + n as u64)).color(p.text_muted).size(cx.base));
                        } else {
                            ui.label(RichText::new("•").color(p.text_muted).size(cx.base));
                        }
                    });
                    ui.vertical(|ui| {
                        let done = it.struck;
                        for b in &it.blocks {
                            if done && let Block::Para(inl) | Block::Plain(inl) = b {
                                let struck: Vec<Inline> = inl
                                    .iter()
                                    .map(|i| match i {
                                        Inline::Text(t, s) => Inline::Text(t.clone(), Sty { strike: true, ..*s }),
                                        o => o.clone(),
                                    })
                                    .collect();
                                paragraph(ui, ws, cx, &struck, cx.base, false);
                                continue;
                            }
                            block(ui, ws, cx, b);
                        }
                    });
                });
            }
            ui.add_space(cx.base * 0.4);
        }
        Block::Quote(inner) => {
            let r = egui::Frame::new().inner_margin(egui::Margin { left: 16, right: 0, top: 2, bottom: 2 }).show(ui, |ui| {
                for b in inner {
                    block(ui, ws, cx, b);
                }
            });
            let rect = r.response.rect;
            ui.painter().line_segment([rect.left_top(), rect.left_bottom()], Stroke::new(2.0, p.accent));
            ui.add_space(6.0);
        }
        Block::Callout { kind, title, fold, body } => {
            let color = callout_color(kind);
            let fill = color.gamma_multiply(0.1);
            // The last block brings its own space below.
            let tail = match body.last() {
                Some(Block::Para(_)) => cx.base * 0.6,
                Some(Block::List(..)) => cx.base * 0.4,
                Some(Block::Plain(_)) | None => 0.0,
                Some(_) => 10.0,
            };
            let id = ui.make_persistent_id(("callout", &cx.source, title, cx.depth));
            let open = fold.is_none_or(|f| ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(f == '+'));
            let bottom = if open { (12.0 - tail).max(0.0) } else { 12.0 };
            egui::Frame::new().fill(fill).corner_radius(4).inner_margin(egui::Margin { left: 24, right: 12, top: 12, bottom: bottom as i8 }).show(ui, |ui| {
                ui.set_width(ui.available_width());
                // Icon, title and the fold arrow.
                let icon_w = cx.base + 2.0;
                let arrow_w = if fold.is_some() { cx.base + 8.0 } else { 0.0 };
                let job = LayoutJob::simple(title.clone(), FontId::new(cx.base, cx.bold.clone()), color, (ui.available_width() - icon_w - 4.0 - arrow_w).max(40.0));
                let galley = ui.fonts_mut(|f| f.layout_job(job));
                let row = galley.rows.first().map_or(cx.base * 1.3, |r| r.height());
                let sense = if fold.is_some() { Sense::click() } else { Sense::hover() };
                let (r, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), galley.size().y), sense);
                let role = if fold.is_some() { egui::Role::Button } else { egui::Role::Label };
                resp.widget_info(|| egui::WidgetInfo::labeled(role, true, title));
                let icon = egui::Rect::from_center_size(egui::pos2(r.left() + icon_w / 2.0, r.top() + row / 2.0), egui::Vec2::splat(icon_w));
                super::icons::paint(ui.painter(), icon, super::icons::Icon::Named(callout_icon(kind)), color);
                let w = galley.size().x;
                ui.painter().galley(egui::pos2(r.left() + icon_w + 4.0, r.top()), galley, color);
                if fold.is_some() {
                    let a = egui::Rect::from_center_size(egui::pos2(r.left() + icon_w + 8.0 + w + cx.base * 0.5, r.top() + row / 2.0), egui::Vec2::splat(cx.base));
                    super::icons::paint(ui.painter(), a, if open { super::icons::Icon::ChevronDown } else { super::icons::Icon::ChevronRight }, color);
                    if resp.clicked() {
                        ui.data_mut(|d| d.insert_temp(id, !open));
                    }
                }
                if open && !body.is_empty() {
                    ui.add_space(cx.base * 0.5);
                    for b in body {
                        block(ui, ws, cx, b);
                    }
                }
            });
            ui.add_space(10.0);
        }
        Block::Code(lang, code) if lang.eq_ignore_ascii_case("base") => {
            super::bases::embedded(ui, ws, p, &cx.source.clone(), code);
            ui.add_space(10.0);
        }
        Block::Code(lang, code) if lang.eq_ignore_ascii_case("mermaid") && super::mermaid::show(ui, code, cx.base, p).is_ok() => {
            ui.add_space(10.0);
        }
        Block::Code(lang, code) => {
            let r = egui::Frame::new().fill(p.code_bg).corner_radius(4).inner_margin(egui::Margin::symmetric(16, 12)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                let mut job = theme::code_job(code, lang, theme::mono(cx.base), p);
                for s in &mut job.sections {
                    s.format.line_height = Some((cx.base * 1.5).round());
                }
                ui.add(egui::Label::new(job).wrap());
            });
            // A copy button, with the pointer over the block.
            let rect = r.response.rect;
            let at = egui::Rect::from_min_size(egui::pos2(rect.right() - 34.0, rect.top() + 6.0), egui::vec2(28.0, 28.0));
            let copy = ui.interact(at, r.response.id.with("copy"), Sense::click());
            copy.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Copy"));
            let now = ui.input(|i| i.time);
            let done = ui.data(|d| d.get_temp::<f64>(copy.id)).is_some_and(|t| now - t < 1.0);
            if done || copy.hovered() || ui.rect_contains_pointer(rect) {
                if copy.hovered() {
                    ui.painter().rect_filled(at, 4.0, p.hover);
                }
                let (icon, c) = if done { ("check", callout_color("success")) } else { ("copy", p.text_muted) };
                super::icons::paint(ui.painter(), at.shrink(6.0), super::icons::Icon::Named(icon), c);
            }
            if copy.clicked() {
                ui.ctx().copy_text(code.clone());
                ui.data_mut(|d| d.insert_temp(copy.id, now));
            }
            if done {
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(200));
            }
            ui.add_space(10.0);
        }
        Block::Table(head, rows, aligns) => {
            table(ui, ws, cx, head, rows, aligns);
            ui.add_space(10.0);
        }
        Block::Rule => {
            ui.add_space(8.0);
            ui.separator();
            ui.add_space(8.0);
        }
        Block::Math(m) => {
            super::math::block(ui, m, cx.base, p);
            ui.add_space(4.0);
        }
        Block::Footnote(label, inner) => {
            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("{label}.")).color(p.text_muted).size(cx.base * 0.85));
                ui.vertical(|ui| {
                    for b in inner {
                        block(ui, ws, cx, b);
                    }
                });
            });
        }
    }
}

/// About how wide inlines are on one line.
pub(super) fn inline_width(ui: &Ui, cx: &Ctx, inl: &[Inline], heading: bool) -> f32 {
    let mut job = LayoutJob::default();
    let mut extra = 0.0f32;
    fn add(job: &mut LayoutJob, extra: &mut f32, ui: &Ui, cx: &Ctx, inl: &[Inline], heading: bool) {
        for x in inl {
            match x {
                Inline::Code(t) => job.append(t, 0.0, mono_format(cx.base, Color32::WHITE, Color32::TRANSPARENT)),
                Inline::Text(t, s) => job.append(t, 0.0, text_format(cx, *s, cx.base, heading, Color32::WHITE)),
                Inline::Link(t, inner) => {
                    add(job, extra, ui, cx, inner, heading);
                    if matches!(t, Target::External(_)) {
                        *extra += cx.base;
                    }
                }
                Inline::Image { alt, wiki, .. } => *extra += image_width(alt, *wiki).unwrap_or(160.0),
                Inline::Math(t) => *extra += super::math::layout(ui.painter(), t, false, cx.base).w,
                Inline::SoftBreak => job.append(" ", 0.0, text_format(cx, Sty::default(), cx.base, heading, Color32::WHITE)),
                Inline::Break => job.append("\n", 0.0, text_format(cx, Sty::default(), cx.base, heading, Color32::WHITE)),
                o => job.append(&plain(std::slice::from_ref(o)), 0.0, text_format(cx, Sty::default(), cx.base, heading, Color32::WHITE)),
            }
        }
    }
    add(&mut job, &mut extra, ui, cx, inl, heading);
    job.wrap.max_width = f32::INFINITY;
    ui.fonts_mut(|f| f.layout_job(job)).size().x + extra + 1.0
}

/// Column widths for a table: what the cells need, or, short of room,
/// narrow columns whole and the rest sharing what is left.
fn column_widths(natural: &[f32], room: f32, min: f32) -> Vec<f32> {
    let total: f32 = natural.iter().sum();
    if total <= room {
        return natural.to_vec();
    }
    let mut fixed = vec![false; natural.len()];
    loop {
        let open = fixed.iter().filter(|f| !**f).count();
        if open == 0 {
            return natural.to_vec();
        }
        let left = room - natural.iter().zip(&fixed).filter(|(_, f)| **f).map(|(n, _)| n).sum::<f32>();
        let share = (left / open as f32).max(min);
        let mut more = false;
        for (n, f) in natural.iter().zip(&mut fixed) {
            if !*f && *n <= share {
                *f = true;
                more = true;
            }
        }
        if !more {
            return natural.iter().zip(&fixed).map(|(n, f)| if *f { *n } else { share }).collect();
        }
    }
}

fn table(ui: &mut Ui, ws: &mut Workspace, cx: &Ctx, head: &[Vec<Inline>], rows: &[Vec<Vec<Inline>>], aligns: &[Alignment]) {
    let cols = head.len().max(rows.iter().map(Vec::len).max().unwrap_or(0));
    let all: Vec<&[Vec<Inline>]> = std::iter::once(head).chain(rows.iter().map(Vec::as_slice)).collect();
    let content: Vec<Vec<f32>> = all.iter().enumerate().map(|(ri, r)| (0..cols).map(|c| r.get(c).map_or(0.0, |x| inline_width(ui, cx, x, ri == 0))).collect()).collect();
    grid(ui, cx, &content, aligns, None, &mut |ui, r, c| {
        if let Some(cell) = all[r].get(c) {
            paragraph(ui, ws, cx, cell, cx.base, r == 0);
        }
    });
}

/// Draw a table's lines, and its cells with `draw` (row, column). `content`
/// is how wide each cell's content is; the cell `stretch` gets all the
/// room of its column. Where the cells are.
pub(super) fn grid(ui: &mut Ui, cx: &Ctx, content: &[Vec<f32>], aligns: &[Alignment], stretch: Option<(usize, usize)>, draw: &mut dyn FnMut(&mut Ui, usize, usize)) -> Vec<Vec<egui::Rect>> {
    let p = cx.p;
    let (px, py) = (8.0, 4.0);
    let cols = content.first().map_or(0, Vec::len);
    if cols == 0 {
        return vec![];
    }
    let min = cx.base * 3.0 + 2.0 * px;
    let natural: Vec<f32> = (0..cols).map(|c| (content.iter().map(|r| r[c]).fold(0.0, f32::max) + 2.0 * px).max(min)).collect();
    let widths = column_widths(&natural, ui.available_width() - 1.0, min);
    let total: f32 = widths.iter().sum();
    let salt = ui.next_auto_id();
    let mut rects = vec![];
    egui::ScrollArea::horizontal().id_salt(salt).auto_shrink([false, true]).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let border = Stroke::new(1.0, p.border);
        for (ri, row) in content.iter().enumerate() {
            let origin = ui.cursor().min;
            let mut x = origin.x;
            let mut h: f32 = cx.base * 1.3;
            for c in 0..cols {
                let room = widths[c] - 2.0 * px;
                let slack = if stretch == Some((ri, c)) { 0.0 } else { (room - row[c]).max(0.0) };
                let dx = match aligns.get(c) {
                    Some(Alignment::Center) => slack / 2.0,
                    Some(Alignment::Right) => slack,
                    _ => 0.0,
                };
                let at = egui::Rect::from_min_size(egui::pos2(x + px + dx, origin.y + py), egui::vec2(room - dx, f32::INFINITY));
                let mut child = ui.new_child(egui::UiBuilder::new().max_rect(at).id_salt(("cell", ri, c)).layout(Layout::top_down(Align::LEFT)));
                draw(&mut child, ri, c);
                h = h.max(child.min_rect().height());
                x += widths[c];
            }
            let (r, _) = ui.allocate_exact_size(egui::vec2(total + 1.0, h + 2.0 * py), Sense::hover());
            let (top, bottom) = (r.top() + 0.5, r.bottom() + 0.5);
            if ri == 0 {
                ui.painter().hline(r.x_range(), top, border);
            }
            ui.painter().hline(r.x_range(), bottom, border);
            let mut x = r.left() + 0.5;
            ui.painter().vline(x, top..=bottom, border);
            let mut cells = vec![];
            for w in &widths {
                cells.push(egui::Rect::from_min_max(egui::pos2(x, r.top()), egui::pos2(x + w, r.bottom())));
                x += w;
                ui.painter().vline(x, top..=bottom, border);
            }
            rects.push(cells);
        }
        ui.add_space(1.0);
    });
    rects
}

fn link_label(ui: &mut Ui, text: &str, color: Color32, cx: &Ctx) -> egui::Response {
    let r = ui.add(egui::Label::new(RichText::new(text).size(cx.base).color(color).underline()).sense(Sense::click()));
    r.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn tag_chip(ui: &mut Ui, ws: &mut Workspace, cx: &Ctx, tag: &str) {
    let p = cx.p;
    let r = ui.add(
        egui::Button::new(RichText::new(tag).size(cx.base * 0.875).color(p.text_accent))
            .fill(p.tag_bg)
            .corner_radius(CornerRadius::same(12))
            .stroke(Stroke::NONE),
    );
    if r.clicked() {
        ws.actions.push(Action::Search(format!("tag:{tag}")));
    }
}

/// Render a run of inlines. Text flows as one wrapped galley; images and
/// note embeds break out as blocks between text runs.
pub(super) fn paragraph(ui: &mut Ui, ws: &mut Workspace, cx: &Ctx, inl: &[Inline], size: f32, heading: bool) -> egui::Response {
    let mut segments: Vec<&[Inline]> = Vec::new();
    let mut start = 0;
    // An image beside text is in the line, once its size is known.
    let texty = |x: &Inline| !matches!(x, Inline::Image { .. } | Inline::SoftBreak | Inline::Break) && !matches!(x, Inline::Text(t, _) if t.trim().is_empty());
    let in_line = inl.iter().any(texty);
    for (i, x) in inl.iter().enumerate() {
        if matches!(x, Inline::Image { .. }) && !(in_line && inline_image(ui, ws, cx, x).is_some()) {
            segments.push(&inl[start..i]);
            segments.push(&inl[i..=i]);
            start = i + 1;
        }
    }
    segments.push(&inl[start..]);
    let resp = ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        for seg in segments {
            match seg {
                [Inline::Image { dest, alt, wiki: true }] if !paths::is_image(links::split_subpath(dest).0) && !paths::is_audio(links::split_subpath(dest).0) && !links::is_external_url(dest) => {
                    note_embed(ui, ws, cx, dest, alt)
                }
                [Inline::Image { dest, alt, wiki }] => image(ui, ws, cx, dest, alt, *wiki),
                _ if seg.iter().all(|i| matches!(i, Inline::Text(t, _) if t.trim().is_empty()) || matches!(i, Inline::SoftBreak | Inline::Break)) => {}
                _ => {
                    text_run(ui, ws, cx, seg, size, heading);
                }
            }
        }
    });
    resp.response
}

/// An image that can be drawn in a line: where it is, and how big.
fn inline_image(ui: &Ui, ws: &Workspace, cx: &Ctx, x: &Inline) -> Option<(String, egui::Vec2)> {
    let Inline::Image { dest, alt, wiki } = x else { return None };
    let (path, _) = links::split_subpath(dest);
    let uri = if links::is_external_url(dest) {
        dest.clone()
    } else {
        let t = index::first_linkpath_dest(&ws.vault, path, &cx.source).filter(|t| paths::is_image(t))?;
        paths::file_uri(&ws.vault.abs(&t))
    };
    let natural = match ui.ctx().try_load_texture(&uri, egui::TextureOptions::LINEAR, egui::SizeHint::default()) {
        Ok(egui::load::TexturePoll::Ready { texture }) => texture.size,
        Ok(egui::load::TexturePoll::Pending { size: Some(s) }) => s,
        _ => return None,
    };
    if natural.x <= 0.0 || natural.y <= 0.0 {
        return None;
    }
    let w = image_width(alt, *wiki).unwrap_or(natural.x).min(ui.available_width().max(16.0));
    Some((uri, egui::vec2(w, w * natural.y / natural.x)))
}

enum SpanKind {
    Internal { linktext: String, resolved: Option<String>, unresolved: bool },
    External(String),
    Tag(String),
}

/// A clickable range of a text run, in characters.
struct Span {
    chars: Range<usize>,
    label: String,
    kind: SpanKind,
}

fn text_format(cx: &Ctx, s: Sty, size: f32, heading: bool, color: Color32) -> TextFormat {
    let p = cx.p;
    let family = if s.bold || heading { cx.bold.clone() } else { FontFamily::Name("text".into()) };
    let mut f = TextFormat {
        font_id: FontId::new(size, family),
        color,
        italics: s.italic,
        // `--line-height-normal: 1.5`
        line_height: Some((size * 1.5).round()),
        ..Default::default()
    };
    if s.strike {
        f.strikethrough = Stroke::new(1.0, p.text_muted);
        f.color = p.text_muted;
    }
    if s.under {
        f.underline = Stroke::new(1.0, f.color);
    }
    if s.hl {
        f.background = p.highlight;
    }
    f
}

fn mono_format(size: f32, color: Color32, bg: Color32) -> TextFormat {
    TextFormat {
        font_id: FontId::new(size * 0.875, FontFamily::Monospace),
        color,
        background: bg,
        line_height: Some((size * 1.5).round()),
        ..Default::default()
    }
}

/// The baseline position at the right edge of the `idx`th character,
/// relative to the galley.
pub(super) fn char_baseline(galley: &egui::Galley, idx: usize) -> Option<egui::Pos2> {
    let mut i = 0;
    for row in &galley.rows {
        for g in &row.row.glyphs {
            if i == idx {
                return Some(row.pos + g.pos.to_vec2() + egui::vec2(g.advance_width, 0.0));
            }
            i += 1;
        }
        if row.ends_with_newline {
            i += 1;
        }
    }
    None
}

/// Screen rectangles (relative to the galley) covering a character range,
/// one per row it spans.
fn span_rects(galley: &egui::Galley, chars: Range<usize>) -> Vec<egui::Rect> {
    let mut out = Vec::new();
    let mut idx = 0;
    for row in &galley.rows {
        let mut cur: Option<egui::Rect> = None;
        for g in &row.row.glyphs {
            if chars.contains(&idx) {
                let r = egui::Rect::from_min_size(row.pos + egui::vec2(g.pos.x, 0.0), egui::vec2(g.advance_width, row.row.size.y));
                cur = Some(cur.map_or(r, |c| c.union(r)));
            }
            idx += 1;
        }
        if let Some(c) = cur {
            out.push(c);
        }
        if row.ends_with_newline {
            idx += 1;
        }
    }
    out
}

/// Lay out text, links and tags as one galley so wrapping flows like prose,
/// then add a click target (with an accessible name) for every link and tag.
fn text_run(ui: &mut Ui, ws: &mut Workspace, cx: &Ctx, inl: &[Inline], size: f32, heading: bool) -> egui::Response {
    let p = cx.p;
    let strict = ws.config.app.bool("strictLineBreaks");
    let mut job = LayoutJob::default();
    job.wrap.max_width = ui.available_width().max(40.0);
    let mut spans: Vec<Span> = Vec::new();
    // Its place, what it is, its size, and how far its bottom is below the
    // place's own baseline.
    let mut images: Vec<(usize, String, egui::Vec2, f32, String)> = Vec::new();
    let mut maths: Vec<(usize, europium::math::MathBox, String)> = Vec::new();
    // Appends and returns the run's length in characters.
    let push = |job: &mut LayoutJob, t: &str, f: TextFormat| {
        job.append(t, 0.0, f);
        job.text.chars().count()
    };
    let plain_fmt = text_format(cx, Sty::default(), size, heading, p.text_normal);
    for x in inl {
        match x {
            Inline::Text(t, s) => {
                push(&mut job, t, text_format(cx, *s, size, heading, p.text_normal));
            }
            Inline::SoftBreak => {
                push(&mut job, if strict { " " } else { "\n" }, plain_fmt.clone());
            }
            Inline::Break => {
                push(&mut job, "\n", plain_fmt.clone());
            }
            Inline::Code(t) => {
                push(&mut job, t, mono_format(size, p.text_normal, p.code_bg));
            }
            Inline::Math(t) => {
                // Two no-break spaces, pulled apart to the formula's width,
                // hold its place in the flow; it is painted over them. (It
                // takes two: a line's first character gets no spacing.)
                let b = super::math::layout(ui.painter(), t, false, size);
                let mut f = text_format(cx, Sty::default(), size, heading, Color32::TRANSPARENT);
                let nb = ui.painter().layout_no_wrap("\u{a0}".into(), f.font_id.clone(), Color32::WHITE).size().x;
                let tall = b.asc + b.desc;
                if tall > size * 1.3 {
                    f.line_height = Some((tall + size * 0.4).round());
                    f.valign = Align::Center;
                }
                push(&mut job, "\u{a0}", f.clone());
                let at = job.text.chars().count();
                f.extra_letter_spacing = b.w - 2.0 * nb;
                push(&mut job, "\u{a0}", f);
                maths.push((at, b, t.clone()));
            }
            Inline::FootRef(l) => {
                let f = TextFormat { font_id: FontId::proportional(size * 0.75), color: p.text_accent, valign: Align::TOP, ..Default::default() };
                push(&mut job, &format!("[{l}]"), f);
            }
            Inline::Tag(t) => {
                // Thin spaces give the pill (painted below) its padding.
                push(&mut job, "\u{2009}", plain_fmt.clone());
                let start = job.text.chars().count();
                let mut f = text_format(cx, Sty::default(), size * 0.875, false, p.text_accent);
                f.valign = Align::Center;
                let end = push(&mut job, t, f);
                push(&mut job, "\u{2009}", plain_fmt.clone());
                spans.push(Span { chars: start..end, label: t.clone(), kind: SpanKind::Tag(t.clone()) });
            }
            Inline::Link(target, children) => {
                let (kind, color) = match target {
                    Target::External(url) => (SpanKind::External(url.clone()), p.text_accent),
                    Target::Internal(lt) => {
                        let (path, sub) = links::split_subpath(lt);
                        let resolved = index::first_linkpath_dest(&ws.vault, path, &cx.source);
                        let unresolved = resolved.is_none() && !path.is_empty();
                        let color = if unresolved { p.unresolved } else { p.text_accent };
                        (SpanKind::Internal { linktext: format!("{path}{sub}"), resolved, unresolved }, color)
                    }
                };
                let label = match (plain(children), target) {
                    (l, _) if !l.is_empty() => l,
                    (_, Target::Internal(lt)) | (_, Target::External(lt)) => lt.clone(),
                };
                let start = job.text.chars().count();
                let underline = Stroke::new(1.0, color);
                if children.is_empty() {
                    push(&mut job, &label, TextFormat { underline, ..text_format(cx, Sty::default(), size, heading, color) });
                }
                for c in children {
                    match c {
                        Inline::Text(t, s) => {
                            push(&mut job, t, TextFormat { underline, ..text_format(cx, *s, size, heading, color) });
                        }
                        Inline::Code(t) => {
                            push(&mut job, t, TextFormat { underline, ..mono_format(size, color, p.code_bg) });
                        }
                        other => {
                            push(
                                &mut job,
                                &plain(std::slice::from_ref(other)),
                                TextFormat { underline, ..text_format(cx, Sty::default(), size, heading, color) },
                            );
                        }
                    }
                }
                let end = job.text.chars().count();
                if matches!(kind, SpanKind::External(_)) {
                    // The original marks external links with a small arrow icon.
                    push(&mut job, "\u{a0}\u{a0}\u{a0}", plain_fmt.clone());
                }
                spans.push(Span { chars: start..end, label, kind });
            }
            Inline::Image { alt, .. } => {
                // Held like a formula's place.
                if let Some((uri, sz)) = inline_image(ui, ws, cx, x) {
                    let mut f = text_format(cx, Sty::default(), size, heading, Color32::TRANSPARENT);
                    let nb = ui.painter().layout_no_wrap("\u{a0}".into(), f.font_id.clone(), Color32::WHITE).size().x;
                    let (tall, row) = ((sz.y + size * 0.4).round().max(size * 1.5), (size * 1.5).round());
                    f.line_height = Some(tall);
                    push(&mut job, "\u{a0}", f.clone());
                    let at = job.text.chars().count();
                    f.extra_letter_spacing = sz.x - 2.0 * nb;
                    push(&mut job, "\u{a0}", f);
                    // (Text sits in the middle of its line height.)
                    images.push((at, uri, sz, (tall - row) / 2.0, alt.clone()));
                }
            }
        }
    }
    let plain_text = job.text.clone();
    let galley = ui.fonts_mut(|f| f.layout_job(job));
    let (rect, resp) = ui.allocate_exact_size(galley.size(), Sense::hover());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, plain_text.trim()));
    // Tag pills (`.tag`: rounded, accent-tinted background).
    for sp in spans.iter().filter(|s| matches!(s.kind, SpanKind::Tag(_))) {
        for r in span_rects(&galley, sp.chars.clone()) {
            let r = r.translate(rect.min.to_vec2());
            let pill = egui::Rect::from_center_size(r.center(), egui::vec2(r.width() + size * 0.5, size * 1.25));
            ui.painter().rect_filled(pill, pill.height() / 2.0, p.tag_bg);
        }
    }
    ui.painter().galley(rect.min, galley.clone(), p.text_normal);
    for (at, uri, sz, drop, alt) in &images {
        if let Some(end) = char_baseline(&galley, *at) {
            let o = rect.min + end.to_vec2() - egui::vec2(sz.x, sz.y - drop);
            let r = egui::Rect::from_min_size(o, *sz);
            egui::Image::new(uri.as_str()).paint_at(ui, r);
            ui.interact(r, resp.id.with(("img", at)), Sense::hover()).widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, alt));
        }
    }
    for (at, b, tex) in &maths {
        if let Some(end) = char_baseline(&galley, *at) {
            // Letter spacing goes before the glyph: the formula ends where
            // the placeholder does.
            let o = rect.min + end.to_vec2() - egui::vec2(b.w, 0.0);
            super::math::paint(ui.painter(), o, b, p.text_normal);
            let r = egui::Rect::from_min_max(egui::pos2(o.x, o.y - b.asc), egui::pos2(o.x + b.w, o.y + b.desc));
            ui.interact(r, resp.id.with(("math", at)), Sense::hover()).widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, tex));
        }
    }

    let new_tab = ui.input(|i| i.modifiers.command);
    for (i, sp) in spans.iter().enumerate() {
        let rects = span_rects(&galley, sp.chars.clone());
        for (k, r) in rects.iter().enumerate() {
            let r = r.translate(rect.min.to_vec2());
            let lr = ui.interact(r, resp.id.with(("span", i, k)), Sense::click());
            let role = if matches!(sp.kind, SpanKind::Tag(_)) { egui::Role::Button } else { egui::Role::Link };
            lr.widget_info(|| egui::WidgetInfo::labeled(role, true, &sp.label));
            let mut lr = lr.on_hover_cursor(egui::CursorIcon::PointingHand);
            if matches!(sp.kind, SpanKind::External(_)) && k + 1 == rects.len() {
                let icon = egui::Rect::from_min_size(egui::pos2(r.right() + 1.0, r.center().y - size * 0.3), egui::Vec2::splat(size * 0.6));
                super::icons::paint(ui.painter(), icon, super::icons::Icon::ExternalLink, p.text_accent);
            }
            match &sp.kind {
                SpanKind::External(url) => {
                    lr = lr.on_hover_text(url);
                    if lr.clicked() {
                        ws.actions.push(Action::OpenExternal(url.clone()));
                    }
                }
                SpanKind::Tag(t) => {
                    if lr.clicked() {
                        ws.actions.push(Action::Search(format!("tag:{t}")));
                    }
                }
                SpanKind::Internal { linktext, resolved, unresolved } => {
                    if lr.hovered() && resolved.is_some() {
                        super::preview::hovering(ui, ws, "preview", linktext, &cx.source, r);
                    } else if *unresolved {
                        lr = lr.on_hover_text(tr("Doesn’t exist yet. Click to make it."));
                    }
                    if lr.clicked() {
                        ws.actions.push(Action::OpenLink { linktext: linktext.clone(), source: cx.source.clone(), new_tab });
                    }
                }
            }
        }
    }
    resp
}

/// Image size from `![[img|200]]`, `![[img|200x100]]` or `![alt|200](img)`.
pub(super) fn image_width(alt: &str, wiki: bool) -> Option<f32> {
    let spec = if wiki { alt } else { alt.rsplit_once('|').map(|x| x.1).unwrap_or("") };
    spec.split('x').next().and_then(|w| w.trim().parse().ok())
}

fn image(ui: &mut Ui, ws: &mut Workspace, cx: &Ctx, dest: &str, alt: &str, wiki: bool) {
    let p = cx.p;
    let (path, _) = links::split_subpath(dest);
    let spec = image_width(alt, wiki).map(|w| w.min(ui.available_width()));
    let width = spec.unwrap_or(ui.available_width());
    // Its own size, unless the link says.
    let sized = |i: egui::Image<'static>| match spec {
        Some(w) => i.fit_to_exact_size(egui::vec2(w, f32::INFINITY)),
        None => i.fit_to_original_size(1.0).max_width(width),
    };
    if links::is_external_url(path) {
        // (What was loaded before is still shown.)
        if europium::net::offline() && ui.ctx().try_load_bytes(path).is_err() && ui.ctx().try_load_texture(path, egui::TextureOptions::LINEAR, egui::SizeHint::default()).is_err() {
            ui.label(RichText::new(tr("Picture not loaded: offline mode is on.")).color(p.text_faint).italics()).on_hover_text(path);
            return;
        }
        ui.add(sized(egui::Image::new(path.to_string()))).on_hover_text(path);
        return;
    }
    match index::first_linkpath_dest(&ws.vault, path, &cx.source) {
        Some(t) if paths::is_image(&t) => {
            let abs = ws.vault.abs(&t);
            let r = ui.add(sized(egui::Image::new(paths::file_uri(&abs))).sense(Sense::click()));
            let r = r.on_hover_text(paths::basename(&t));
            if r.double_clicked() {
                ws.actions.push(Action::Open { path: t, new_tab: true, jump: None });
            }
        }
        Some(t) if paths::is_audio(&t) => {
            super::player::show(ui, ws, p, &t);
        }
        Some(t) => {
            let r = link_label(ui, paths::basename(&t), p.text_accent, cx);
            if r.clicked() {
                ws.actions.push(Action::Open { path: t, new_tab: false, jump: None });
            }
        }
        None => {
            ui.label(RichText::new(format!("\"{path}\" could not be found.")).color(p.text_faint).italics());
        }
    }
}

/// Transclusion of another note (or one of its sections).
fn note_embed(ui: &mut Ui, ws: &mut Workspace, cx: &Ctx, dest: &str, _alt: &str) {
    let p = cx.p;
    let (path, sub) = links::split_subpath(dest);
    let Some(target) = index::first_linkpath_dest(&ws.vault, path, &cx.source) else {
        egui::Frame::new().fill(p.bg_primary_alt).corner_radius(4).inner_margin(egui::Margin::same(10)).show(ui, |ui| {
            ui.label(RichText::new(format!("\"{path}\" doesn’t exist yet. Click to make it.")).color(p.text_faint));
        });
        return;
    };
    if cx.depth >= 4 || (target == cx.source && sub.is_empty()) {
        ui.label(RichText::new(format!("Embed of \"{}\" skipped (recursion).", paths::display_name(&target))).color(p.text_faint));
        return;
    }
    let text = ws.buffers.get(&target).map(|b| b.text.clone()).or_else(|| ws.vault.read(&target).ok()).unwrap_or_default();
    let (section, offset) = extract_section(&text, sub);
    let r = egui::Frame::new().inner_margin(egui::Margin { left: 16, right: 8, top: 6, bottom: 6 }).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label(RichText::new(paths::display_name(&target)).color(p.text_muted).size(theme::UI_SMALL));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if super::icons::button_sized(ui, super::icons::Icon::ExternalLink, "Open link", p, false, 14.0).clicked() {
                    ws.actions.push(Action::OpenLink { linktext: dest.to_string(), source: cx.source.clone(), new_tab: false });
                }
            });
        });
        let inner = Ctx { p, base: cx.base, source: target.clone(), offset_base: offset, depth: cx.depth + 1, bold: cx.bold.clone() };
        render_text(ui, ws, &inner, &section, false);
    });
    let rect = r.response.rect;
    ui.painter().line_segment([rect.left_top(), rect.left_bottom()], Stroke::new(2.0, p.accent));
    ui.add_space(8.0);
}

/// The text under heading `#sub` (until the next heading of the same or a
/// higher level), with its byte offset in the source. Block references
/// (`#^id`) select the line ending with `^id`.
pub(super) fn extract_section(text: &str, sub: &str) -> (String, usize) {
    let Some(h) = sub.strip_prefix('#').filter(|s| !s.is_empty()) else {
        return (text.to_string(), 0);
    };
    if let Some(id) = h.strip_prefix('^') {
        let Some(off) = links::find_block(text, id) else { return (String::new(), 0) };
        let l = text[off..].lines().next().unwrap_or("").trim_end();
        return (l[..l.rfind('^').unwrap_or(l.len())].trim_end().to_string(), off);
    }
    let parsed = links::parse(text);
    let Some(i) = links::find_heading(&parsed.headings, h) else {
        return (String::new(), 0);
    };
    let start = parsed.headings[i].offset;
    let level = parsed.headings[i].level;
    let end = parsed.headings[i + 1..].iter().find(|x| x.level <= level).map(|x| x.offset).unwrap_or(text.len());
    (text[start..end].to_string(), start)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(bs: &[Block]) -> Vec<&'static str> {
        bs.iter()
            .map(|b| match b {
                Block::Heading(..) => "h",
                Block::Para(_) | Block::Plain(_) => "p",
                Block::List(..) => "list",
                Block::Quote(_) => "quote",
                Block::Callout { .. } => "callout",
                Block::Code(..) => "code",
                Block::Table(..) => "table",
                Block::Rule => "hr",
                Block::Math(_) => "math",
                Block::Footnote(..) => "fn",
            })
            .collect()
    }

    #[test]
    fn builds_blocks() {
        let t = "# T\n\npara **b** ==hl== #tag [[Link|L]]\n\n- [ ] a\n- [x] b\n\n> [!warning]- Careful\n> body\n\n> plain quote\n\n```js\nx\n```\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n---\n";
        let b = build(t);
        assert_eq!(kinds(&b), vec!["h", "p", "list", "callout", "quote", "code", "table", "hr"]);
        if let Block::List(_, items) = &b[2] {
            assert_eq!(items[0].task, Some((false, t.find("[ ]").unwrap())));
            assert_eq!(items[1].task.map(|x| x.0), Some(true));
        } else {
            panic!()
        }
        if let Block::Callout { kind, title, fold, body } = &b[3] {
            assert_eq!((kind.as_str(), title.as_str(), *fold), ("warning", "Careful", Some('-')));
            assert_eq!(
                plain(match &body[0] {
                    Block::Para(i) => i,
                    _ => panic!(),
                }),
                "body"
            );
        } else {
            panic!()
        }
        if let Block::Para(inl) = &b[1] {
            assert!(inl.iter().any(|i| matches!(i, Inline::Tag(t) if t == "#tag")));
            assert!(inl.iter().any(|i| matches!(i, Inline::Text(t, s) if t == "hl" && s.hl)));
            assert!(inl.iter().any(|i| matches!(i, Inline::Link(Target::Internal(d), c) if d == "Link" && plain(c) == "L")));
        } else {
            panic!()
        }
    }

    #[test]
    fn sections() {
        let t = "intro\n# A\na1\n## A2\nx\n# B\nb ^blk\n";
        assert_eq!(extract_section(t, "#A").0, "# A\na1\n## A2\nx\n");
        assert_eq!(extract_section(t, "#A2").0, "## A2\nx\n");
        assert_eq!(extract_section(t, "#^blk"), ("b".to_string(), t.find("b ^").unwrap()));
        assert_eq!(extract_section(t, "").0, t);
    }

    #[test]
    fn tags_need_boundary() {
        let out = post_process(vec![Inline::Text("a#b #c d".into(), Sty::default())]);
        let tags: Vec<String> = out.iter().filter_map(|i| if let Inline::Tag(t) = i { Some(t.clone()) } else { None }).collect();
        assert_eq!(tags, vec!["#c"]);
    }

    fn para(t: &str) -> Vec<Inline> {
        match build(t).remove(0) {
            Block::Para(i) => i,
            _ => panic!("not a paragraph"),
        }
    }

    #[test]
    fn notes_read_as_they_did() {
        // Block ids are not shown, alone or at the end.
        assert_eq!(plain(&para("Some text ^abc")), "Some text");
        assert_eq!(kinds(&build("- a ^x\n\n^abc\n\nb")), ["list", "p"]);
        // Web addresses.
        let l = para("see https://a.org/x.");
        assert!(matches!(&l[1], Inline::Link(Target::External(u), _) if u == "https://a.org/x"));
        // Places in notes.
        assert_eq!(plain(&para("[[Note#Head]] [[#Here]]")), "Note > Head Here");
        // Comments leave one space.
        assert_eq!(plain(&para("a     b")), "a b");
        // HTML.
        assert!(matches!(&para("a <u>b</u>")[1], Inline::Text(t, s) if t == "b" && s.under));
        assert!(matches!(&build("<pre><code>x &lt; y\n</code></pre>")[0], Block::Code(_, c) if c == "x < y"));
    }

    #[test]
    fn odd_tasks_are_done() {
        let t = "- [?] what\n- [ ] no";
        let b = build(t);
        let Block::List(_, items) = &b[0] else { panic!() };
        assert_eq!((items[0].task, items[0].struck), (Some((true, 2)), false));
        assert!(matches!(&items[0].blocks[0], Block::Plain(i) if plain(i) == "what"));
        assert_eq!(items[1].task.map(|t| t.0), Some(false));
    }

    #[test]
    fn footnotes_are_numbered_and_last() {
        let b = build("a[^big] b[^1] c^[in *place* here]\n\n[^1]: one\n\n[^big]: big\n\nend");
        assert_eq!(kinds(&b), ["p", "p", "hr", "fn", "fn", "fn"]);
        let names: Vec<_> = b.iter().filter_map(|b| if let Block::Footnote(l, v) = b { Some((l.clone(), v.clone())) } else { None }).collect();
        let text = |v: &Vec<Block>| if let Block::Para(i) = &v[0] { plain(i) } else { String::new() };
        assert_eq!(names.iter().map(|(l, v)| (l.as_str(), text(v))).collect::<Vec<_>>(), [("1", "big".to_string()), ("2", "one".into()), ("3", "in place here".into())]);
    }
}
