//! Live Preview: the editor hides Markdown syntax away from the cursor and
//! draws bullets, checkboxes, rules and quote bars in place of their
//! markers. Syntax comes back as soon as the cursor (or selection) touches
//! the element it belongs to.

use super::theme::Palette;
use egui::text::{ByteIndex, CCursor, LayoutJob, LayoutSection};
use egui::{Color32, FontId, Rect, Stroke, TextFormat, Ui, pos2, vec2};
use std::ops::Range;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    /// Syntax that takes no space when rendered (`**`, `[[`, `# `...).
    Hide,
    /// A code block's fence: its line stays, empty.
    Fence,
    /// Where an outside link's icon goes.
    Out,
    /// A `-`, `*` or `+` list marker, drawn as a dot.
    Bullet,
    /// A task's `[ ]` (or `[x]`), drawn as a checkbox.
    Task(bool),
    /// A thematic break, drawn as a line.
    Rule,
    /// A `> ` quote marker, drawn as a bar.
    Quote,
    /// A done task's text: struck through, always.
    Done,
    /// A fenced code block's body: a background behind its rows.
    Code,
    /// An image embed (`![[pic.png]]`, `![](pic.png)`), drawn as the image.
    Embed,
    /// A formula in a line (`$…$`), drawn typeset.
    Math,
    /// A block drawn as it reads: a base, table, callout, diagram or
    /// formula.
    Block,
}

/// An image embed (or a block view, `uri` "base" or "md") that can be drawn: its
/// text, what to load, the size to draw it at, and the height of the row
/// that holds it.
#[derive(Clone, Debug, PartialEq)]
pub struct Embed {
    pub range: Range<usize>,
    pub uri: String,
    pub size: egui::Vec2,
    pub row_h: f32,
    /// Beside text: in its line.
    pub inline: bool,
}

impl Embed {
    /// Drawn as a block of its own, not an image.
    pub fn is_view(&self) -> bool {
        matches!(self.uri.as_str(), "base" | "md")
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    pub kind: Kind,
    /// The text it applies to.
    pub range: Range<usize>,
    /// The element: when the cursor touches it, the syntax shows.
    pub el: Range<usize>,
}

/// Does the selection `(from, to)` touch `el`?
pub fn revealed(el: &Range<usize>, sel: Option<(usize, usize)>) -> bool {
    sel.is_some_and(|(a, b)| a <= el.end && b >= el.start)
}

/// The tables, callouts, diagrams and display formulas of a note, outside
/// other blocks: Live Preview draws them as they read. `fm` is the
/// frontmatter, if any.
pub fn blocks(text: &str, fm: Option<&Range<usize>>) -> Vec<Mark> {
    use pulldown_cmark::{CodeBlockKind, Event, Parser, Tag};
    let body = match fm {
        Some(r) => europium::links::blank_range(text, r),
        None => text.to_string(),
    };
    let mut out = vec![];
    let mut depth = 0usize;
    for (e, r) in Parser::new_ext(&body, europium::links::parser_options()).into_offset_iter() {
        match e {
            Event::Start(tag) => {
                depth += 1;
                let src = body[r.clone()].trim_end();
                let view = match &tag {
                    _ if depth > 1 => false,
                    Tag::Table(_) => true,
                    Tag::BlockQuote(_) => src.strip_prefix('>').is_some_and(|s| s.trim_start_matches(' ').starts_with("[!") && s.lines().next().is_some_and(|l| l.contains(']'))),
                    Tag::CodeBlock(CodeBlockKind::Fenced(lang)) => lang.eq_ignore_ascii_case("mermaid") && src.contains('\n') && src.lines().last().is_some_and(|l| l.trim().starts_with("```") || l.trim().starts_with("~~~")),
                    Tag::HtmlBlock => src.starts_with('<') && src.as_bytes().get(1).is_some_and(u8::is_ascii_alphabetic) && super::reader::shows_html(src),
                    // `$$…$$` on its own.
                    Tag::Paragraph => src.len() > 4 && src.starts_with("$$") && src[2..].find("$$").is_some_and(|i| i + 4 == src.len()),
                    _ => false,
                };
                if view && !src.is_empty() {
                    let range = r.start..r.start + src.len();
                    out.push(Mark { kind: Kind::Block, range: range.clone(), el: range });
                }
            }
            Event::End(_) => depth = depth.saturating_sub(1),
            Event::InlineMath(m) | Event::DisplayMath(m) if !m.trim().is_empty() && !body[r.clone()].contains('\n') => {
                out.push(Mark { kind: Kind::Math, range: r.clone(), el: r });
            }
            _ => {}
        }
    }
    // Not in what is drawn whole.
    let whole: Vec<Range<usize>> = out.iter().filter(|m| m.kind == Kind::Block).map(|m| m.range.clone()).collect();
    out.retain(|m| m.kind == Kind::Block || !whole.iter().any(|b| b.start <= m.range.start && m.range.end <= b.end));
    out
}

#[derive(Clone, Copy)]
enum Look {
    Hidden,
    /// Hidden, but making its row `f32` tall (room for an image).
    Tall(f32),
    /// Unseen, in a row tall enough for a formula (0: as it is).
    Unseen(f32),
    /// Hidden, after room for a formula. (Not for a line's first
    /// character, which gets no spacing.)
    Gap(f32),
    Clear,
    /// Hidden, after room for an image: its width, and how tall its row is.
    Wide(f32, f32),
    Done(Color32),
}

fn look(l: Look, f: &TextFormat) -> TextFormat {
    match l {
        Look::Hidden => TextFormat {
            font_id: FontId::new(0.1, f.font_id.family.clone()),
            color: Color32::TRANSPARENT,
            background: Color32::TRANSPARENT,
            line_height: Some(0.0),
            underline: Stroke::NONE,
            strikethrough: Stroke::NONE,
            ..f.clone()
        },
        Look::Tall(h) => TextFormat { line_height: Some(h), valign: egui::Align::TOP, ..look(Look::Hidden, f) },
        Look::Gap(space) => TextFormat { extra_letter_spacing: space, ..look(Look::Hidden, f) },
        Look::Wide(space, h) => TextFormat { extra_letter_spacing: space, line_height: Some(h), ..look(Look::Hidden, f) },
        Look::Unseen(h) => TextFormat {
            color: Color32::TRANSPARENT,
            background: Color32::TRANSPARENT,
            line_height: if h > 0.0 { Some(h) } else { f.line_height },
            valign: if h > 0.0 { egui::Align::Center } else { f.valign },
            underline: Stroke::NONE,
            strikethrough: Stroke::NONE,
            ..f.clone()
        },
        Look::Clear => TextFormat { color: Color32::TRANSPARENT, background: Color32::TRANSPARENT, underline: Stroke::NONE, ..f.clone() },
        Look::Done(c) => TextFormat { color: c, strikethrough: Stroke::new(1.0, c), ..f.clone() },
    }
}

/// Restyle the parts of `job` in `edits` (sorted here; nested or
/// overlapping ranges take their union).
fn restyle(job: &mut LayoutJob, mut edits: Vec<(Range<usize>, Look)>) {
    if edits.is_empty() {
        return;
    }
    edits.sort_by_key(|e| e.0.start);
    let mut out = Vec::with_capacity(job.sections.len() + edits.len() * 2);
    let mut k = 0;
    for sec in job.sections.drain(..) {
        let (mut a, b) = (sec.byte_range.start.0, sec.byte_range.end.0);
        while a < b {
            while k < edits.len() && edits[k].0.end <= a {
                k += 1;
            }
            let (next, format) = match edits.get(k) {
                Some((r, l)) if r.start <= a => (r.end.min(b), look(*l, &sec.format)),
                Some((r, _)) => (r.start.min(b), sec.format.clone()),
                None => (b, sec.format.clone()),
            };
            let mut piece = LayoutSection::new(ByteIndex(a)..ByteIndex(next), format);
            if a == sec.byte_range.start.0 {
                piece.leading_space = sec.leading_space;
            }
            piece.wrap_indent = sec.wrap_indent;
            out.push(piece);
            a = next;
        }
    }
    job.sections = out;
}

/// Make `ranges` take no space (folded text).
pub fn hide(job: &mut LayoutJob, ranges: &[Range<usize>]) {
    restyle(job, ranges.iter().map(|r| (r.clone(), Look::Hidden)).collect());
}

/// Apply Live Preview to a highlighted note, with syntax shown where the
/// selection `reveal` touches it.
pub fn apply(job: &mut LayoutJob, marks: &[Mark], reveal: Option<(usize, usize)>, p: &Palette, embeds: &[Embed]) {
    restyle(job, marks.iter().filter(|m| m.kind == Kind::Done).map(|m| (m.range.clone(), Look::Done(p.text_muted))).collect());
    let rest = marks
        .iter()
        .filter(|m| !matches!(m.kind, Kind::Done | Kind::Code | Kind::Embed | Kind::Block | Kind::Math) && !revealed(&m.el, reveal))
        .map(|m| (m.range.clone(), match m.kind {
            Kind::Hide => Look::Hidden,
            Kind::Out => Look::Gap(16.0),
            _ => Look::Clear,
        }))
        .collect();
    restyle(job, rest);
    // An image (or view) takes the place of its text: one tall hidden
    // character makes room for it, the rest takes none. Last, so syntax
    // hidden inside it does not undo the room.
    let shown: Vec<&Embed> = embeds.iter().filter(|e| !revealed(&e.range, reveal) && e.range.len() > 1).collect();
    let edits = shown
        .iter()
        .flat_map(|e| {
            let after = |at: usize| (at + job.text[at..].chars().next().map_or(1, char::len_utf8)).min(e.range.end);
            let first = after(e.range.start);
            if e.uri == "math" {
                let second = after(first);
                vec![(e.range.start..first, Look::Unseen(e.row_h)), (first..second, Look::Gap(e.size.x)), (second..e.range.end, Look::Hidden)]
            } else if e.inline {
                let second = after(first);
                vec![(e.range.start..first, Look::Unseen(0.0)), (first..second, Look::Wide(e.size.x, e.row_h)), (second..e.range.end, Look::Hidden)]
            } else {
                vec![(e.range.start..first, Look::Tall(e.row_h)), (first..e.range.end, Look::Hidden)]
            }
        })
        .collect();
    restyle(job, edits);
}

/// Char index of every byte offset of `text` (one past the end included).
fn char_map(text: &str) -> Vec<u32> {
    let mut v = Vec::with_capacity(text.len() + 1);
    for (n, c) in text.chars().enumerate() {
        v.extend(std::iter::repeat_n(n as u32, c.len_utf8()));
    }
    v.push(text.chars().count() as u32);
    v
}

/// Where a drawn element sits on screen.
pub struct Widget {
    pub kind: Kind,
    pub range: Range<usize>,
    pub rect: Rect,
}

/// The drawn elements (not revealed, not folded), in screen coordinates.
pub fn widgets(text: &str, marks: &[Mark], reveal: Option<(usize, usize)>, folded: &[Range<usize>], out: &egui::text_edit::TextEditOutput) -> Vec<Widget> {
    let drawn = |m: &&Mark| (m.kind == Kind::Code || matches!(m.kind, Kind::Bullet | Kind::Task(_) | Kind::Rule | Kind::Quote | Kind::Out) && !revealed(&m.el, reveal)) && m.range.end <= text.len();
    if !marks.iter().any(|m| drawn(&m)) {
        return vec![];
    }
    let map = char_map(text);
    let off = out.galley_pos.to_vec2();
    let at = |b: usize| out.galley.pos_from_cursor(CCursor::new(map[b] as usize)).translate(off);
    marks
        .iter()
        .filter(drawn)
        // Nor on what a block is drawn over.
        .filter(|m| !marks.iter().any(|b| b.kind == Kind::Block && b.range.start <= m.range.start && m.range.end <= b.range.end && !revealed(&b.el, reveal)))
        .filter(|m| !folded.iter().any(|f| f.start < m.range.start && m.range.start <= f.end))
        .map(|m| {
            let (a, b) = (at(m.range.start), at(m.range.end));
            let rect = if m.kind == Kind::Code {
                // Every row of the body.
                let last = if m.range.end > m.range.start { at(m.range.end - 1) } else { b };
                Rect::from_min_max(a.min, pos2(a.left(), last.bottom()))
            } else if (a.top() - b.top()).abs() < 1.0 { Rect::from_min_max(a.min, pos2(b.left().max(a.left()), a.bottom())) } else { a };
            Widget { kind: m.kind, range: m.range.clone(), rect }
        })
        .collect()
}

/// The checkbox of a task widget.
pub fn checkbox(w: &Widget, base: f32) -> Rect {
    let s = (base * 0.875).round();
    Rect::from_min_size(pos2(w.rect.left() + 1.0, w.rect.center().y - s / 2.0), vec2(s, s))
}

/// A task's checkbox.
pub fn paint_checkbox(painter: &egui::Painter, r: Rect, done: bool, p: &Palette) {
    if done {
        painter.rect_filled(r, 4.0, p.accent);
        let (x, y, s) = (r.left(), r.top(), r.width());
        let pts = vec![pos2(x + s * 0.25, y + s * 0.52), pos2(x + s * 0.43, y + s * 0.7), pos2(x + s * 0.76, y + s * 0.32)];
        painter.add(egui::Shape::line(pts, Stroke::new(1.6, Color32::WHITE)));
    } else {
        painter.rect_stroke(r, 4.0, Stroke::new(1.0, p.text_faint), egui::StrokeKind::Inside);
    }
}

/// Code block backgrounds, behind the text: into the shape slot `bg`
/// reserved before the editor drew.
pub fn paint_behind(ui: &Ui, p: &Palette, ws: &[Widget], column: egui::Rangef, bg: egui::layers::ShapeIdx) {
    let shapes: Vec<egui::Shape> = ws
        .iter()
        .filter(|w| w.kind == Kind::Code)
        .map(|w| egui::Shape::rect_filled(Rect::from_x_y_ranges(column, w.rect.y_range()), 4.0, p.code_bg))
        .collect();
    ui.painter().set(bg, egui::Shape::Vec(shapes));
}

/// The languages of code blocks, at their top right.
pub fn paint_langs(ui: &Ui, p: &Palette, text: &str, ws: &[Widget], column: egui::Rangef) {
    for w in ws.iter().filter(|w| w.kind == Kind::Code) {
        let open = text[w.range.start..].lines().next().unwrap_or("");
        let lang = open.trim_start_matches(|c: char| c.is_whitespace() || "`~>".contains(c)).split_whitespace().next().unwrap_or("");
        if !lang.is_empty() {
            ui.painter().text(pos2(column.max - 10.0, w.rect.top() + 2.0), egui::Align2::RIGHT_TOP, lang, super::theme::body(13.0), p.text_muted);
        }
    }
}

pub fn paint(ui: &Ui, p: &Palette, ws: &[Widget], base: f32, column: egui::Rangef) {
    let painter = ui.painter();
    let clip = ui.clip_rect();
    for w in ws {
        if w.rect.bottom() < clip.top() || w.rect.top() > clip.bottom() {
            continue;
        }
        let c = w.rect.center();
        match w.kind {
            Kind::Bullet => {
                painter.circle_filled(pos2(c.x, c.y), 2.5, p.text_faint);
            }
            Kind::Task(done) => {
                paint_checkbox(painter, checkbox(w, base), done, p);
            }
            Kind::Out => {
                let r = Rect::from_center_size(pos2(w.rect.right() - 8.0, c.y), vec2(11.0, 11.0));
                super::icons::paint(painter, r, super::icons::Icon::ExternalLink, p.text_accent);
            }
            Kind::Rule => {
                painter.hline(column, c.y, Stroke::new(2.0, p.border));
            }
            Kind::Quote => {
                painter.vline(w.rect.left() + 1.0, w.rect.y_range(), Stroke::new(2.0, p.accent));
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job(text: &str) -> LayoutJob {
        let mut j = LayoutJob::default();
        j.append(text, 0.0, TextFormat::default());
        j
    }

    #[test]
    fn restyles_only_unrevealed_marks() {
        let t = "a **b** c";
        let marks = vec![
            Mark { kind: Kind::Hide, range: 2..4, el: 2..7 },
            Mark { kind: Kind::Hide, range: 5..7, el: 2..7 },
        ];
        let p = Palette::dark();
        let mut j = job(t);
        apply(&mut j, &marks, None, &p, &[]);
        let hidden: Vec<&str> = j.sections.iter().filter(|s| s.format.line_height == Some(0.0)).map(|s| &t[s.byte_range.start.0..s.byte_range.end.0]).collect();
        assert_eq!(hidden, vec!["**", "**"]);
        // The cursor right after the element shows its syntax.
        let mut j = job(t);
        apply(&mut j, &marks, Some((7, 7)), &p, &[]);
        assert!(j.sections.iter().all(|s| s.format.line_height.is_none()));
        let mut j = job(t);
        apply(&mut j, &marks, Some((8, 8)), &p, &[]);
        assert_eq!(j.sections.iter().filter(|s| s.format.line_height == Some(0.0)).count(), 2);
    }

    #[test]
    fn nested_ranges_hide_their_union() {
        let t = "0123456789";
        let mut j = job(t);
        hide(&mut j, &[0..6, 2..4, 5..8]);
        let shown: String = j.sections.iter().filter(|s| s.format.line_height.is_none()).map(|s| &t[s.byte_range.start.0..s.byte_range.end.0]).collect();
        assert_eq!(shown, "89");
    }

    #[test]
    fn finds_blocks_to_draw() {
        let t = "---\na: 1\n---\n| a | b |\n| - | - |\n| 1 | 2 |\n\ntext\n\n> [!tip] Hi\n> there\n\n> just a quote\n\n$$\nx^2\n$$\n\n```mermaid\ngraph TD\n```\n\n```rust\nx\n```\n\n- | c | d |\n  | - | - |\n";
        let fm = europium::links::frontmatter_range(t);
        let got: Vec<&str> = blocks(t, fm.as_ref()).into_iter().map(|m| &t[m.range]).collect();
        assert_eq!(got, vec!["| a | b |\n| - | - |\n| 1 | 2 |", "> [!tip] Hi\n> there", "$$\nx^2\n$$", "```mermaid\ngraph TD\n```"]);
        // Formulas in lines, but not in what is drawn whole.
        let t = "- so $x^2$ and\n\n| $a$ |\n| - |\n";
        let got: Vec<(Kind, &str)> = blocks(t, None).into_iter().map(|m| (m.kind, &t[m.range])).collect();
        assert_eq!(got, vec![(Kind::Math, "$x^2$"), (Kind::Block, "| $a$ |\n| - |")]);
        // Being typed still, it stays text.
        assert!(blocks("```mermaid\ngraph TD\n", None).is_empty());
    }

    #[test]
    fn char_map_handles_multibyte() {
        assert_eq!(char_map("aé b"), vec![0, 1, 1, 2, 3, 4]);
    }
}
