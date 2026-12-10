//! "Export to PDF": the note's reading-view blocks typeset onto pages with
//! the app's own fonts and text layout, written as a PDF with real
//! (selectable, searchable) text. Options follow the original's export
//! dialog and are stored under `pdfExportSettings` in `app.json`.

use super::reader::{Block, Inline, Sty, Target};
use super::theme::{self, Palette};
use super::{Workspace, reader};
use europium::{index, links, paths};
use egui::text::{LayoutJob, TextFormat};
use egui::{Color32, FontFamily, FontId, Rect, pos2, vec2};
use krilla::color::rgb;
use krilla::geom::{PathBuilder, Point, Size, Transform};
use krilla::num::NormalizedF32;
use krilla::page::PageSettings;
use krilla::paint::Fill;
use krilla::text::{Font, TextDirection};
use std::collections::HashMap;
use std::sync::Arc;
use unicode_segmentation::UnicodeSegmentation;

/// In place of a font, for what is drawn as a picture.
const EMOJI: &str = "emoji";

/// Page sizes in PDF points (width, height), as offered by the original.
pub const PAGES: [(&str, f32, f32); 6] = [("Letter", 612.0, 792.0), ("A3", 841.9, 1190.6), ("A4", 595.3, 841.9), ("A5", 419.5, 595.3), ("Legal", 612.0, 1008.0), ("Tabloid", 792.0, 1224.0)];
/// Margin presets: key stored in settings, label, size in points.
pub const MARGINS: [(&str, &str, f32); 3] = [("0", "Default", 28.35), ("1", "None", 0.0), ("2", "Small", 14.2)];

#[derive(Clone, Debug, PartialEq)]
pub struct Options {
    pub include_name: bool,
    pub page_size: String,
    pub landscape: bool,
    pub margin: String,
    pub downscale: u32,
}

impl Default for Options {
    fn default() -> Self {
        Options { include_name: true, page_size: "Letter".into(), landscape: false, margin: "0".into(), downscale: 100 }
    }
}

impl Options {
    pub fn load(ws: &Workspace) -> Self {
        let v = ws.config.app.get("pdfExportSettings");
        let d = Options::default();
        Options {
            include_name: v["includeName"].as_bool().unwrap_or(d.include_name),
            page_size: v["pageSize"].as_str().filter(|s| PAGES.iter().any(|p| p.0 == *s)).unwrap_or(&d.page_size).to_string(),
            landscape: v["landscape"].as_bool().unwrap_or(d.landscape),
            margin: v["margin"].as_str().filter(|s| MARGINS.iter().any(|m| m.0 == *s)).unwrap_or(&d.margin).to_string(),
            downscale: v["downscalePercent"].as_u64().map(|n| n.clamp(10, 100) as u32).unwrap_or(d.downscale),
        }
    }

    pub fn save(&self, ws: &mut Workspace) {
        let v = serde_json::json!({
            "includeName": self.include_name,
            "pageSize": self.page_size,
            "landscape": self.landscape,
            "margin": self.margin,
            "downscalePercent": self.downscale,
        });
        let _ = ws.config.app.set("pdfExportSettings", v);
    }

    fn page_pt(&self) -> (f32, f32) {
        let (_, w, h) = PAGES.iter().find(|p| p.0 == self.page_size).copied().unwrap_or(PAGES[0]);
        if self.landscape { (h, w) } else { (w, h) }
    }

    fn margin_pt(&self) -> f32 {
        MARGINS.iter().find(|m| m.0 == self.margin).map_or(MARGINS[0].2, |m| m.2)
    }
}

// ---- fonts ----------------------------------------------------------------

/// The app's font families with their raw font files, for embedding.
struct Fonts {
    data: HashMap<String, (Font, Arc<Vec<u8>>, u32)>,
    families: std::collections::BTreeMap<FontFamily, Vec<String>>,
    covers: HashMap<(String, char), bool>,
}

impl Fonts {
    fn new(defs: &egui::FontDefinitions) -> Self {
        let mut data = HashMap::new();
        for (name, fd) in &defs.font_data {
            let bytes = Arc::new((*fd.font).as_ref().to_vec());
            if let Some(f) = Font::new(bytes.clone().into(), fd.index) {
                data.insert(name.clone(), (f, bytes, fd.index));
            }
        }
        Fonts { data, families: defs.families.clone(), covers: HashMap::new() }
    }

    /// The first font of `family` that has a glyph for `c` (as egui picks).
    fn pick(&mut self, family: &FontFamily, c: char) -> Option<String> {
        let list = self.families.get(family).or_else(|| self.families.get(&FontFamily::Proportional))?.clone();
        for name in &list {
            let Some((_, bytes, idx)) = self.data.get(name) else { continue };
            let key = (name.clone(), c);
            let has = *self.covers.entry(key).or_insert_with(|| {
                use skrifa::MetadataProvider;
                skrifa::FontRef::from_index(bytes, *idx).ok().and_then(|f| f.charmap().map(c)).is_some()
            });
            if has {
                return Some(name.clone());
            }
        }
        list.first().cloned()
    }
}

// ---- page model -------------------------------------------------------------

enum Cmd {
    Text { x: f32, baseline: f32, font: String, size: f32, text: String, color: Color32, italic: bool },
    Fill { rect: Rect, color: Color32 },
    Image { rect: Rect, image: krilla::image::Image },
    Dot { center: egui::Pos2, r: f32, color: Color32 },
    /// A stroked polyline (the task checkmark).
    Stroke { points: Vec<egui::Pos2>, width: f32, color: Color32 },
    Link { rect: Rect, url: String },
}

#[derive(Clone)]
enum Deco {
    /// A 2 px bar at `x` (blockquotes, embeds).
    Bar { x: f32, color: Color32 },
    /// A background from `x0` to the right edge (callouts, code).
    Bg { x0: f32, color: Color32 },
}

struct Typesetter<'a> {
    ws: &'a Workspace,
    ctx: egui::Context,
    p: Palette,
    fonts: Fonts,
    base: f32,
    width: f32,
    page_h: f32,
    pages: Vec<Vec<Cmd>>,
    y: f32,
    deco: Vec<Deco>,
    /// Set by `text` for the first row it places: (page, top, baseline).
    first_row: Option<(usize, f32, f32)>,
    depth: usize,
}

impl Typesetter<'_> {
    fn cmds(&mut self) -> &mut Vec<Cmd> {
        self.pages.last_mut().expect("a page")
    }

    fn new_page(&mut self) {
        self.pages.push(vec![]);
        self.y = 0.0;
    }

    /// Paint the active decorations over `[y0, y1)` of the current page.
    fn paint_deco(&mut self, y0: f32, y1: f32) {
        let width = self.width;
        for d in self.deco.clone() {
            let cmd = match d {
                Deco::Bar { x, color } => Cmd::Fill { rect: Rect::from_min_max(pos2(x, y0), pos2(x + 2.0, y1)), color },
                Deco::Bg { x0, color } => Cmd::Fill { rect: Rect::from_min_max(pos2(x0, y0), pos2(width, y1)), color },
            };
            self.cmds().insert(0, cmd);
        }
    }

    /// Vertical space; dropped at a page break.
    fn space(&mut self, h: f32) {
        if self.y + h > self.page_h {
            self.new_page();
            return;
        }
        if self.y > 0.0 || !self.deco.is_empty() {
            self.paint_deco(self.y, self.y + h);
            self.y += h;
        }
    }

    fn fit(&mut self, h: f32) {
        if self.y + h > self.page_h && self.y > 0.0 {
            self.new_page();
        }
    }

    /// Lay out `job` at `x` and place it row by row, breaking pages.
    fn text(&mut self, x: f32, mut job: LayoutJob, links: &[(std::ops::Range<usize>, String)]) {
        job.wrap.max_width = (self.width - x).max(20.0);
        let sections = job.sections.clone();
        let ranges: Vec<std::ops::Range<usize>> = sections.iter().map(|s| s.byte_range.start.0..s.byte_range.end.0).collect();
        let src = job.text.clone();
        let galley = self.ctx.fonts_mut(|f| f.layout_job(job));
        // Character index of each section start, to map glyphs to sections.
        let char_starts: Vec<(usize, usize)> = ranges.iter().map(|r| (src[..r.start].chars().count(), src[..r.end].chars().count())).collect();
        let section_of = |ci: usize| char_starts.iter().position(|(a, b)| ci >= *a && ci < *b).unwrap_or(0);
        let chars: Vec<char> = src.chars().collect();
        let mut ci = 0usize;
        for row in &galley.rows {
            let h = row.rect().height();
            self.fit(h);
            let top = self.y;
            self.paint_deco(top, top + h);
            if self.first_row.is_none() {
                let baseline = row.glyphs.first().map_or(h * 0.8, |g| g.pos.y);
                self.first_row = Some((self.pages.len() - 1, top, top + baseline));
            }
            // Group glyphs into runs of one section and one font.
            let mut runs: Vec<(usize, String, f32, f32, f32, String)> = vec![]; // (section, font, x0, x1, baseline, text)
            let mut skip = 0;
            for g in &row.glyphs {
                // Resynchronize on the source text (wrapping drops nothing,
                // but be defensive about skipped characters).
                while ci < chars.len() && chars[ci] != g.chr && (chars[ci] == '\n' || chars[ci] == '\r') {
                    ci += 1;
                }
                let sec = section_of(ci);
                ci += 1;
                // The parts of an emoji after the first.
                if skip > 0 {
                    skip -= 1;
                    continue;
                }
                if g.is_color {
                    let ahead: String = chars[ci - 1..chars.len().min(ci + 31)].iter().collect();
                    let cluster = ahead.graphemes(true).next().unwrap_or_default().to_string();
                    skip = cluster.chars().count().saturating_sub(1);
                    let gx = x + row.pos.x + g.pos.x;
                    runs.push((sec, EMOJI.into(), gx, gx + g.advance_width, top + g.pos.y, cluster));
                    continue;
                }
                let fam = sections[sec].format.font_id.family.clone();
                let font = self.fonts.pick(&fam, g.chr).unwrap_or_default();
                let gx = x + row.pos.x + g.pos.x;
                match runs.last_mut() {
                    Some(r) if r.0 == sec && r.1 == font => {
                        r.3 = gx + g.advance_width;
                        r.5.push(g.chr);
                    }
                    _ => runs.push((sec, font, gx, gx + g.advance_width, top + g.pos.y, g.chr.to_string())),
                }
            }
            if row.ends_with_newline {
                ci += 1;
            }
            for (sec, font, x0, x1, baseline, text) in runs {
                let f = &sections[sec].format;
                if f.background != Color32::TRANSPARENT {
                    self.cmds().push(Cmd::Fill { rect: Rect::from_min_max(pos2(x0, top + 1.0), pos2(x1, top + h - 1.0)), color: f.background });
                }
                if text.trim().is_empty() {
                    continue;
                }
                if font == EMOJI {
                    if let Some((png, r)) = super::emoji::png(&text)
                        && let Ok(image) = krilla::image::Image::from_png(Arc::new(png).into(), true)
                    {
                        let size = f.font_id.size;
                        let rect = Rect::from_min_size(pos2(x0, baseline) + r.min.to_vec2() * size, r.size() * size);
                        self.cmds().push(Cmd::Image { rect, image });
                    }
                } else {
                    self.cmds().push(Cmd::Text { x: x0, baseline, font, size: f.font_id.size, text, color: f.color, italic: f.italics });
                }
                if f.strikethrough.width > 0.0 {
                    let y = baseline - f.font_id.size * 0.3;
                    self.cmds().push(Cmd::Fill { rect: Rect::from_min_max(pos2(x0, y - 0.5), pos2(x1, y + 0.5)), color: f.color });
                }
                let sr = &ranges[sec];
                if let Some((_, url)) = links.iter().find(|(r, _)| r.start <= sr.start && sr.end <= r.end && !sr.is_empty()) {
                    self.cmds().push(Cmd::Link { rect: Rect::from_min_max(pos2(x0, top), pos2(x1, top + h)), url: url.clone() });
                }
            }
            self.y += h;
        }
    }

    // ---- inline content -----------------------------------------------------

    fn format(&self, s: Sty, size: f32, bold: bool, color: Color32) -> TextFormat {
        let family = if s.bold || bold { FontFamily::Name("bold".into()) } else { FontFamily::Name("text".into()) };
        let family = if self.fonts.families.contains_key(&family) { family } else { FontFamily::Proportional };
        TextFormat {
            font_id: FontId::new(size, family),
            color,
            italics: s.italic,
            background: if s.hl { self.p.highlight } else { Color32::TRANSPARENT },
            strikethrough: if s.strike { egui::Stroke::new(1.0, color) } else { egui::Stroke::NONE },
            line_height: Some(size * 1.5),
            ..Default::default()
        }
    }

    /// A layout job for inline content plus the byte ranges of external
    /// links. Images are left out (the caller places them as blocks).
    fn job(&self, inl: &[Inline], size: f32, bold: bool, color: Color32) -> (LayoutJob, Vec<(std::ops::Range<usize>, String)>) {
        let mut job = LayoutJob::default();
        let mut links = vec![];
        self.append(&mut job, &mut links, inl, size, bold, color, None);
        (job, links)
    }

    #[allow(clippy::too_many_arguments)]
    fn append(&self, job: &mut LayoutJob, links: &mut Vec<(std::ops::Range<usize>, String)>, inl: &[Inline], size: f32, bold: bool, color: Color32, link: Option<&str>) {
        let p = &self.p;
        for i in inl {
            match i {
                Inline::Text(t, s) => job.append(t, 0.0, self.format(*s, size, bold, color)),
                Inline::Code(t) | Inline::Math(t) => {
                    let mut f = TextFormat::simple(theme::mono(size), color);
                    f.background = p.code_bg;
                    f.line_height = Some(size * 1.5);
                    job.append(t, 0.0, f);
                }
                Inline::Link(target, inner) => {
                    let start = job.text.len();
                    let url = match target {
                        Target::External(u) => Some(u.as_str()),
                        Target::Internal(_) => None,
                    };
                    self.append(job, links, inner, size, bold, p.text_accent, url.or(link));
                    if let Some(u) = url {
                        links.push((start..job.text.len(), u.to_string()));
                    }
                }
                Inline::Tag(t) => {
                    let mut f = self.format(Sty::default(), size * 0.875, bold, p.text_accent);
                    f.background = p.tag_bg;
                    job.append(t, 0.0, f);
                }
                Inline::Break => job.append("\n", 0.0, self.format(Sty::default(), size, bold, color)),
                Inline::SoftBreak => job.append(if self.ws.config.app.bool("strictLineBreaks") { " " } else { "\n" }, 0.0, self.format(Sty::default(), size, bold, color)),
                Inline::FootRef(r) => job.append(&format!("[{r}]"), 0.0, self.format(Sty::default(), size * 0.75, bold, p.text_accent)),
                Inline::Image { .. } => {}
            }
        }
    }

    /// A paragraph: text runs with images and note embeds as blocks between.
    fn para(&mut self, x: f32, inl: &[Inline], size: f32, bold: bool, color: Color32) {
        let mut run: Vec<Inline> = vec![];
        let flush = |this: &mut Self, run: &mut Vec<Inline>| {
            if run.iter().any(|i| !matches!(i, Inline::SoftBreak | Inline::Break) && !matches!(i, Inline::Text(t, _) if t.trim().is_empty())) {
                let (job, links) = this.job(run, size, bold, color);
                this.text(x, job, &links);
            }
            run.clear();
        };
        for i in inl {
            if let Inline::Image { dest, alt, wiki } = i {
                flush(self, &mut run);
                self.embed(x, dest, alt, *wiki);
            } else {
                run.push(i.clone());
            }
        }
        flush(self, &mut run);
    }

    fn embed(&mut self, x: f32, dest: &str, alt: &str, wiki: bool) {
        let (path, sub) = links::split_subpath(dest);
        let source = self.ws.active_note().unwrap_or_default();
        let Some(target) = index::first_linkpath_dest(&self.ws.vault, path, &source) else {
            let (job, _) = self.job(&[Inline::Text(format!("\"{path}\" could not be found."), Sty { italic: true, ..Default::default() })], self.base, false, self.p.text_faint);
            self.text(x, job, &[]);
            return;
        };
        if paths::is_markdown(&target) {
            if self.depth >= 3 {
                return;
            }
            let text = self.ws.vault.read(&target).unwrap_or_default();
            let (section, _) = reader::extract_section(&text, sub);
            let body = match links::frontmatter_range(&section) {
                Some(r) => links::blank_range(&section, &r),
                None => section,
            };
            self.depth += 1;
            self.deco.push(Deco::Bar { x, color: self.p.accent });
            self.space(4.0);
            for b in reader::build(&links::strip_comments(&body)) {
                self.block(x + 16.0, &b);
            }
            self.deco.pop();
            self.depth -= 1;
            self.space(8.0);
            return;
        }
        if !paths::is_image(&target) {
            let (job, _) = self.job(&[Inline::Text(paths::basename(&target).to_string(), Sty::default())], self.base, false, self.p.text_accent);
            self.text(x, job, &[]);
            return;
        }
        let Ok(bytes) = std::fs::read(self.ws.vault.abs(&target)) else { return };
        let data: krilla::Data = Arc::new(bytes.clone()).into();
        let image = match paths::extension(&target).to_ascii_lowercase().as_str() {
            "png" => krilla::image::Image::from_png(data, true),
            "jpg" | "jpeg" => krilla::image::Image::from_jpeg(data, true),
            "gif" => krilla::image::Image::from_gif(data, true),
            "webp" => krilla::image::Image::from_webp(data, true),
            _ => Err("unsupported".into()),
        };
        let Ok(image) = image else { return };
        let (iw, ih) = image.size();
        let (iw, ih) = (iw as f32, ih as f32);
        let avail = self.width - x;
        let w = reader::image_width(alt, wiki).unwrap_or(iw).min(avail).max(1.0);
        let mut h = w * ih / iw.max(1.0);
        let mut w = w;
        if h > self.page_h {
            w *= self.page_h / h;
            h = self.page_h;
        }
        self.fit(h);
        let top = self.y;
        self.paint_deco(top, top + h);
        self.cmds().push(Cmd::Image { rect: Rect::from_min_size(pos2(x, top), vec2(w, h)), image });
        self.y += h;
        self.space(8.0);
    }

    // ---- blocks -------------------------------------------------------------

    fn block(&mut self, x: f32, b: &Block) {
        let p = self.p;
        let base = self.base;
        match b {
            Block::Heading(level, inl) => {
                let size = base * theme::HEADING_SCALE[(*level as usize).clamp(1, 6) - 1];
                self.space(size * 0.8);
                let (mut job, links) = self.job(inl, size, true, p.text_normal);
                for s in &mut job.sections {
                    s.format.line_height = Some(size * 1.2);
                }
                self.text(x, job, &links);
                self.space(size * 0.3);
            }
            Block::Para(inl) => {
                self.para(x, inl, base, false, p.text_normal);
                self.space(base);
            }
            Block::Plain(inl) => self.para(x, inl, base, false, p.text_normal),
            Block::List(start, items) => {
                for (n, item) in items.iter().enumerate() {
                    self.first_row = None;
                    let ix = x + base * 1.5;
                    for ib in &item.blocks {
                        self.block(ix, ib);
                    }
                    let Some((page, top, baseline)) = self.first_row.take() else { continue };
                    let marker = |this: &mut Self, cmd: Cmd| this.pages[page].push(cmd);
                    match (item.task, start) {
                        (Some((done, _)), _) => {
                            let s = base * 0.8;
                            let r = Rect::from_min_size(pos2(x + base * 0.4, baseline - s * 0.85), vec2(s, s));
                            if done {
                                marker(self, Cmd::Fill { rect: r, color: p.accent });
                                let pt = |fx: f32, fy: f32| pos2(r.left() + s * fx, r.top() + s * fy);
                                marker(self, Cmd::Stroke { points: vec![pt(0.22, 0.52), pt(0.42, 0.72), pt(0.78, 0.3)], width: s * 0.14, color: Color32::WHITE });
                            } else {
                                for e in [Rect::from_min_max(r.min, pos2(r.right(), r.top() + 1.0)), Rect::from_min_max(pos2(r.left(), r.bottom() - 1.0), r.max), Rect::from_min_max(r.min, pos2(r.left() + 1.0, r.bottom())), Rect::from_min_max(pos2(r.right() - 1.0, r.top()), r.max)] {
                                    marker(self, Cmd::Fill { rect: e, color: p.text_muted });
                                }
                            }
                        }
                        (None, Some(s)) => {
                            let label = format!("{}.", s + n as u64);
                            let font = self.fonts.pick(&FontFamily::Name("text".into()), '1').unwrap_or_default();
                            marker(self, Cmd::Text { x: x + base * 0.2, baseline, font, size: base, text: label, color: p.text_muted, italic: false });
                        }
                        (None, None) => {
                            let d = base * 0.3;
                            let _ = top;
                            marker(self, Cmd::Dot { center: pos2(x + base * 0.75, baseline - base * 0.33), r: d / 2.0 + 0.5, color: p.text_muted });
                        }
                    }
                }
                if self.deco.is_empty() {
                    self.space(base * 0.5);
                }
            }
            Block::Quote(bs) => {
                self.deco.push(Deco::Bar { x, color: p.accent });
                for b in bs {
                    self.block(x + base * 1.5, b);
                }
                self.deco.pop();
                self.space(base * 0.5);
            }
            Block::Callout { kind, title, body, .. } => {
                let c = reader::callout_color(kind);
                self.deco.push(Deco::Bg { x0: x, color: Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), 26) });
                self.space(12.0);
                let t = if title.is_empty() {
                    let mut k = kind.clone();
                    if let Some(f) = k.get_mut(0..1) {
                        f.make_ascii_uppercase();
                    }
                    k
                } else {
                    title.clone()
                };
                let (job, _) = self.job(&[Inline::Text(t, Sty { bold: true, ..Default::default() })], base, true, c);
                self.text(x + 12.0, job, &[]);
                if !body.is_empty() {
                    self.space(6.0);
                }
                for b in body {
                    self.block(x + 12.0, b);
                }
                self.space(6.0);
                self.deco.pop();
                self.space(base);
            }
            Block::Code(_, code) | Block::Math(code) => {
                self.deco.push(Deco::Bg { x0: x, color: p.code_bg });
                self.space(12.0);
                let mut f = TextFormat::simple(theme::mono(base), p.text_normal);
                f.line_height = Some(base * 1.5);
                let mut job = LayoutJob::single_section(code.trim_end_matches('\n').to_string(), f);
                job.break_on_newline = true;
                self.text(x + 16.0, job, &[]);
                self.space(12.0);
                self.deco.pop();
                self.space(base);
            }
            Block::Table(head, rows, _) => self.table(x, head, rows),
            Block::Rule => {
                self.space(base);
                let y = self.y;
                let w = self.width;
                self.cmds().push(Cmd::Fill { rect: Rect::from_min_max(pos2(x, y), pos2(w, y + 1.0)), color: p.border });
                self.space(base);
            }
            Block::Footnote(label, bs) => {
                let (job, _) = self.job(&[Inline::Text(format!("{label}."), Sty::default())], base * 0.875, false, p.text_muted);
                self.first_row = None;
                self.text(x, job, &[]);
                self.y -= base * 0.875 * 1.5;
                let saved = self.base;
                self.base = base * 0.875;
                for b in bs {
                    self.block(x + base * 1.5, b);
                }
                self.base = saved;
            }
        }
    }

    fn table(&mut self, x: f32, head: &[Vec<Inline>], rows: &[Vec<Vec<Inline>>]) {
        let p = self.p;
        let base = self.base;
        let cols = head.len().max(rows.iter().map(Vec::len).max().unwrap_or(0)).max(1);
        let col_w = (self.width - x) / cols as f32;
        let pad = vec2(8.0, 4.0);
        let all: Vec<(bool, &[Vec<Inline>])> = std::iter::once((true, head)).chain(rows.iter().map(|r| (false, r.as_slice()))).collect();
        for (is_head, row) in all {
            let galleys: Vec<std::sync::Arc<egui::Galley>> = (0..cols)
                .map(|c| {
                    let inl = row.get(c).cloned().unwrap_or_default();
                    let (mut job, _) = self.job(&inl, base * 0.875, is_head, p.text_normal);
                    job.wrap.max_width = col_w - 2.0 * pad.x;
                    self.ctx.fonts_mut(|f| f.layout_job(job))
                })
                .collect();
            let h = galleys.iter().map(|g| g.size().y).fold(0.0, f32::max) + 2.0 * pad.y;
            self.fit(h);
            let top = self.y;
            self.paint_deco(top, top + h);
            for c in 0..=cols {
                let cx = x + c as f32 * col_w;
                self.cmds().push(Cmd::Fill { rect: Rect::from_min_max(pos2(cx, top), pos2(cx + 1.0, top + h)), color: p.border });
            }
            for yy in [top, top + h - 1.0] {
                let r = Rect::from_min_max(pos2(x, yy), pos2(x + cols as f32 * col_w + 1.0, yy + 1.0));
                self.cmds().push(Cmd::Fill { rect: r, color: p.border });
            }
            // Place each cell's rows directly (cells never split pages).
            for c in 0..cols {
                let inl = row.get(c).cloned().unwrap_or_default();
                let (mut job, links) = self.job(&inl, base * 0.875, is_head, p.text_normal);
                job.wrap.max_width = col_w - 2.0 * pad.x;
                let saved = (self.y, self.width);
                self.y = top + pad.y;
                self.width = x + (c + 1) as f32 * col_w - pad.x;
                let deco = std::mem::take(&mut self.deco);
                self.text(x + c as f32 * col_w + pad.x, job, &links);
                self.deco = deco;
                (self.y, self.width) = saved;
            }
            self.y = top + h;
        }
        self.space(base);
    }
}

/// Typeset `text` (a note at `path`) and return the PDF bytes.
pub fn export(ctx: &egui::Context, ws: &Workspace, path: &str, text: &str, opts: &Options) -> Result<Vec<u8>, String> {
    let ap = &ws.config.appearance;
    let defs = theme::fonts(&ap.str("interfaceFontFamily"), &ap.str("textFontFamily"), &ap.str("monospaceFontFamily"));
    let accent = ap.str("accentColor");
    let mut p = Palette::light();
    if let Some(c) = super::settings::parse_hex(&accent) {
        p = p.with_accent(c);
    }
    let (pw, ph) = opts.page_pt();
    let margin = opts.margin_pt();
    // Lay out in CSS pixels (1 px = 0.75 pt), scaled by the downscale percent.
    let k = 0.75 * opts.downscale as f32 / 100.0;
    let width = (pw - 2.0 * margin) / k;
    let page_h = (ph - 2.0 * margin) / k;
    let base = 16.0;
    let mut t = Typesetter { ws, ctx: ctx.clone(), p, fonts: Fonts::new(&defs), base, width, page_h, pages: vec![vec![]], y: 0.0, deco: vec![], first_row: None, depth: 0 };
    if opts.include_name {
        let size = base * theme::HEADING_SCALE[0];
        let (mut job, _) = t.job(&[Inline::Text(paths::stem(path).to_string(), Sty { bold: true, ..Default::default() })], size, true, p.text_normal);
        for s in &mut job.sections {
            s.format.line_height = Some(size * 1.2);
        }
        t.text(0.0, job, &[]);
        t.space(base);
    }
    let body = match links::frontmatter_range(text) {
        Some(r) => links::blank_range(text, &r),
        None => text.to_string(),
    };
    for b in reader::build(&links::strip_comments(&body)) {
        t.block(0.0, &b);
    }
    if t.pages.len() > 1 && t.pages.last().is_some_and(Vec::is_empty) {
        t.pages.pop();
    }

    // ---- write ----------------------------------------------------------------
    let mut doc = krilla::Document::new();
    doc.set_metadata(krilla::metadata::Metadata::new().title(paths::stem(path).to_string()).creator("Europium".into()));
    let fonts = &t.fonts.data;
    let at = |x: f32, y: f32| (margin + x * k, margin + y * k);
    // egui colors are premultiplied; PDF wants straight color plus opacity.
    let paint = |c: Color32| {
        let [r, g, b, a] = c.to_srgba_unmultiplied();
        (rgb::Color::new(r, g, b), NormalizedF32::new(a as f32 / 255.0).unwrap_or(NormalizedF32::ONE))
    };
    let fill = |c: Color32| {
        let (color, opacity) = paint(c);
        Fill { paint: color.into(), opacity, rule: Default::default() }
    };
    for cmds in t.pages {
        let mut page = doc.start_page_with(PageSettings::from_wh(pw, ph).ok_or("bad page size")?);
        let mut links = vec![];
        {
            let mut s = page.surface();
            for c in cmds {
                match c {
                    Cmd::Fill { rect, color } => {
                        let (x0, y0) = at(rect.left(), rect.top());
                        let (x1, y1) = at(rect.right(), rect.bottom());
                        if let Some(r) = krilla::geom::Rect::from_ltrb(x0, y0, x1, y1) {
                            let mut pb = PathBuilder::new();
                            pb.push_rect(r);
                            if let Some(path) = pb.finish() {
                                s.set_fill(Some(fill(color)));
                                s.draw_path(&path);
                            }
                        }
                    }
                    Cmd::Text { x, baseline, font, size, text, color, italic } => {
                        let Some((f, _, _)) = fonts.get(&font) else { continue };
                        let (px, py) = at(x, baseline);
                        s.set_fill(Some(fill(color)));
                        if italic {
                            // Slant around the baseline, like egui's synthetic italics.
                            s.push_transform(&Transform::from_row(1.0, 0.0, -0.2, 1.0, 0.2 * py, 0.0));
                        }
                        s.draw_text(Point::from_xy(px, py), f.clone(), size * k, &text, false, TextDirection::Auto);
                        if italic {
                            s.pop();
                        }
                    }
                    Cmd::Dot { center, r, color } => {
                        let (cx, cy) = at(center.x, center.y);
                        let r = r * k;
                        // A circle from four cubic arcs.
                        let c = 0.5523 * r;
                        let mut pb = PathBuilder::new();
                        pb.move_to(cx + r, cy);
                        pb.cubic_to(cx + r, cy + c, cx + c, cy + r, cx, cy + r);
                        pb.cubic_to(cx - c, cy + r, cx - r, cy + c, cx - r, cy);
                        pb.cubic_to(cx - r, cy - c, cx - c, cy - r, cx, cy - r);
                        pb.cubic_to(cx + c, cy - r, cx + r, cy - c, cx + r, cy);
                        pb.close();
                        if let Some(path) = pb.finish() {
                            s.set_fill(Some(fill(color)));
                            s.draw_path(&path);
                        }
                    }
                    Cmd::Stroke { points, width, color } => {
                        let mut pb = PathBuilder::new();
                        for (i, pt) in points.iter().enumerate() {
                            let (x, y) = at(pt.x, pt.y);
                            if i == 0 {
                                pb.move_to(x, y);
                            } else {
                                pb.line_to(x, y);
                            }
                        }
                        if let Some(path) = pb.finish() {
                            let (c, opacity) = paint(color);
                            s.set_fill(None);
                            s.set_stroke(Some(krilla::paint::Stroke { paint: c.into(), width: width * k, opacity, line_cap: krilla::paint::LineCap::Round, line_join: krilla::paint::LineJoin::Round, ..Default::default() }));
                            s.draw_path(&path);
                            s.set_stroke(None);
                        }
                    }
                    Cmd::Image { rect, image } => {
                        let (x0, y0) = at(rect.left(), rect.top());
                        if let Some(sz) = Size::from_wh(rect.width() * k, rect.height() * k) {
                            s.push_transform(&Transform::from_translate(x0, y0));
                            s.draw_image(image, sz);
                            s.pop();
                        }
                    }
                    Cmd::Link { rect, url } => {
                        let (x0, y0) = at(rect.left(), rect.top());
                        let (x1, y1) = at(rect.right(), rect.bottom());
                        if let Some(r) = krilla::geom::Rect::from_ltrb(x0, y0, x1, y1) {
                            links.push((r, url));
                        }
                    }
                }
            }
            s.finish();
        }
        for (r, url) in links {
            let target = krilla::action::Action::from(krilla::action::LinkAction::new(url));
            page.add_annotation(krilla::annotation::LinkAnnotation::new(r, krilla::annotation::Target::Action(target)).into());
        }
        page.finish();
    }
    doc.finish().map_err(|e| format!("{e:?}"))
}
