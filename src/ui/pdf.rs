//! PDF view: pages laid out top to bottom (or two by two) on the secondary
//! background, rasterized on a worker thread only when they come into
//! view. The toolbar pages, zooms, finds text and sets how pages show; a
//! sidebar holds thumbnails and the table of contents. Text can be
//! selected and copied, as a quote or a link to the selection.

use super::icons::{self, Icon};
use super::theme::{self, Palette};
use super::{Action, Jump, Workspace};
use europium::i18n::{tr, trf};
use europium::pdf::{OpenError, OutlineItem, TextRun};
use egui::{Color32, Rect, Sense, TextureHandle, Ui, pos2, vec2};
use hayro::hayro_interpret::InterpreterSettings;
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::{PixmapSettings, RenderCache, RenderSettings};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

const GAP: f32 = 12.0;
const MARGIN: f32 = 24.0;
const ZOOMS: [f32; 11] = [0.25, 0.33, 0.5, 0.67, 0.75, 0.9, 1.0, 1.25, 1.5, 2.0, 3.0];
/// PDF points to screen points at 100% (CSS pixels, as PDF viewers use).
const PT: f32 = 96.0 / 72.0;
/// "Auto" zoom fits the page width but never exceeds this.
const MAX_AUTO: f32 = 1.25;
const SIDEBAR_W: f32 = 200.0;
const THUMB_W: f32 = 120.0;

struct Req {
    page: usize,
    scale: f32,
    thumb: bool,
    /// Draw for a dark theme: lightness turned around, onto this colour.
    adapt: Option<[u8; 3]>,
}

enum Done {
    Page { page: usize, scale: f32, thumb: bool, image: Option<egui::ColorImage> },
    Text(usize, Vec<TextRun>),
    Outline(Vec<OutlineItem>),
}

/// How the zoom is chosen.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Fit {
    /// The page width, at most 125%.
    Auto,
    Width,
    Height,
    Zoom(f32),
}

/// Pages one by one, or side by side starting with an odd or even page.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Spread {
    Single,
    Odd,
    Even,
}

#[derive(Clone, Copy, PartialEq)]
enum Side {
    Thumbnails,
    Outline,
}

/// Find in the document.
struct Search {
    query: String,
    highlight_all: bool,
    diacritics: bool,
    whole_words: bool,
    focus: bool,
    /// (page, first character, last character + 1), in page order.
    matches: Vec<(usize, usize, usize)>,
    current: usize,
    /// What the matches were found for: query, options and pages read.
    of: (String, bool, bool, usize),
}

/// Selected text: from one (page, character) to another, inclusive, in
/// the order they were picked.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Sel {
    a: (usize, usize),
    b: (usize, usize),
}

impl Sel {
    fn ends(&self) -> ((usize, usize), (usize, usize)) {
        (self.a.min(self.b), self.a.max(self.b))
    }

    /// The characters selected on page `i`, which has `n`.
    fn on(&self, i: usize, n: usize) -> std::ops::Range<usize> {
        let (a, b) = self.ends();
        if i < a.0 || i > b.0 {
            return 0..0;
        }
        let from = if i == a.0 { a.1 } else { 0 };
        let to = if i == b.0 { b.1 + 1 } else { n };
        from.min(n)..to.min(n).max(from.min(n))
    }
}

/// One open PDF: page sizes, rendered textures, text and the workers.
pub struct Doc {
    mtime: Option<std::time::SystemTime>,
    bytes: Arc<Vec<u8>>,
    pages: Vec<(f32, f32)>,
    error: Option<String>,
    /// Waiting for a password: what is typed, and whether one was wrong.
    locked: Option<(String, bool)>,
    tx: Option<Sender<Req>>,
    rx: Option<Receiver<Done>>,
    textures: HashMap<usize, (f32, TextureHandle)>,
    thumbs: HashMap<usize, TextureHandle>,
    pending: HashSet<(usize, u32, bool)>,
    /// How textures were drawn (the theme colour when adapted).
    drawn_for: Option<[u8; 3]>,
    fit: Fit,
    pub spread: Spread,
    page_input: String,
    current: usize,
    /// A page to show, and a point on it (page points from its top).
    goto: Option<(usize, f32)>,
    text: Vec<Option<Vec<TextRun>>>,
    outline: Option<Vec<OutlineItem>>,
    side: Option<Side>,
    search: Option<Search>,
    sel: Option<Sel>,
    /// Where a selection drag began (page, character).
    sel_from: Option<(usize, usize)>,
    /// A selection from a link, waiting for its page's text to be read.
    sel_wanted: Option<(usize, String)>,
    #[cfg(test)]
    pub copied: Option<String>,
}

impl Doc {
    fn new(mtime: Option<std::time::SystemTime>, bytes: Arc<Vec<u8>>) -> Doc {
        Doc {
            mtime,
            bytes,
            pages: vec![],
            error: None,
            locked: None,
            tx: None,
            rx: None,
            textures: HashMap::new(),
            thumbs: HashMap::new(),
            pending: HashSet::new(),
            drawn_for: None,
            fit: Fit::Auto,
            spread: Spread::Single,
            page_input: "1".into(),
            current: 0,
            goto: None,
            text: vec![],
            outline: None,
            side: None,
            search: None,
            sel: None,
            sel_from: None,
            sel_wanted: None,
            #[cfg(test)]
            copied: None,
        }
    }

    /// Read the document (with `password` when it has one) and start the
    /// render and text workers.
    /// Whether it could be read.
    fn start(&mut self, ctx: &egui::Context, password: &str) -> bool {
        let pdf = match europium::pdf::open(self.bytes.to_vec(), password) {
            Ok(p) => p,
            Err(OpenError::Password) => {
                let wrong = !password.is_empty();
                self.locked = Some((String::new(), wrong));
                return false;
            }
            Err(OpenError::Invalid(e)) => {
                self.error = Some(format!("This PDF could not be read ({e})."));
                return false;
            }
        };
        self.locked = None;
        self.pages = pdf.pages().iter().map(|p| p.render_dimensions()).collect();
        self.text = vec![None; self.pages.len()];
        let (req_tx, req_rx) = channel::<Req>();
        let (done_tx, done_rx) = channel::<Done>();
        let text_tx = done_tx.clone();
        let (c1, c2) = (ctx.clone(), ctx.clone());
        let spawned = std::thread::Builder::new().name("pdf-render".into()).spawn(move || {
            let cache = RenderCache::new();
            let settings = InterpreterSettings::default();
            let render = RenderSettings::default();
            while let Ok(mut r) = req_rx.recv() {
                // Skip ahead to the newest request for the same page.
                while let Ok(next) = req_rx.try_recv() {
                    if next.page != r.page || next.thumb != r.thumb {
                        let _ = done_tx.send(Done::Page { page: r.page, scale: r.scale, thumb: r.thumb, image: None });
                    }
                    r = next;
                }
                let pages = pdf.pages();
                let image = pages.get(r.page).map(|page| {
                    let px = PixmapSettings { x_scale: r.scale, y_scale: r.scale, bg_color: WHITE };
                    let pm = hayro::render(page, &cache, &settings, &render, &px);
                    let mut img = egui::ColorImage::from_rgba_premultiplied([pm.width() as usize, pm.height() as usize], pm.data_as_u8_slice());
                    if let Some(bg) = r.adapt {
                        adapt(&mut img, bg);
                    }
                    img
                });
                if done_tx.send(Done::Page { page: r.page, scale: r.scale, thumb: r.thumb, image }).is_err() {
                    break;
                }
                c1.request_repaint();
            }
        });
        // Text and the table of contents, read once, page by page.
        let bytes = self.bytes.clone();
        let password = password.to_string();
        let _ = std::thread::Builder::new().name("pdf-text".into()).spawn(move || {
            let Ok(pdf) = europium::pdf::open(bytes.to_vec(), &password) else { return };
            if text_tx.send(Done::Outline(europium::pdf::outline(&pdf))).is_err() {
                return;
            }
            for i in 0..pdf.pages().len() {
                if text_tx.send(Done::Text(i, europium::pdf::page_text(&pdf, i))).is_err() {
                    return;
                }
                if i % 8 == 7 {
                    c2.request_repaint();
                }
            }
            c2.request_repaint();
        });
        if spawned.is_ok() {
            self.tx = Some(req_tx);
            self.rx = Some(done_rx);
        } else {
            self.error = Some("Could not start the PDF renderer.".into());
        }
        true
    }

    /// How it is shown, for the session file.
    fn save(&self) -> serde_json::Value {
        let fit = match self.fit {
            Fit::Auto => serde_json::json!("auto"),
            Fit::Width => serde_json::json!("width"),
            Fit::Height => serde_json::json!("height"),
            Fit::Zoom(z) => serde_json::json!((z as f64 * 100.0).round() / 100.0),
        };
        let spread = match self.spread {
            Spread::Single => "single",
            Spread::Odd => "odd",
            Spread::Even => "even",
        };
        serde_json::json!({"page": self.current + 1, "fit": fit, "spread": spread})
    }

    fn restore(&mut self, v: &serde_json::Value) {
        self.fit = match (v["fit"].as_str(), v["fit"].as_f64()) {
            (Some("width"), _) => Fit::Width,
            (Some("height"), _) => Fit::Height,
            (_, Some(z)) => Fit::Zoom((z as f32).clamp(ZOOMS[0], ZOOMS[ZOOMS.len() - 1])),
            _ => Fit::Auto,
        };
        self.spread = match v["spread"].as_str() {
            Some("odd") => Spread::Odd,
            Some("even") => Spread::Even,
            _ => Spread::Single,
        };
        if let Some(n) = v["page"].as_u64().filter(|n| *n > 1) {
            self.goto = Some((n as usize - 1, 0.0));
        }
    }

    #[cfg(test)]
    pub fn page_count(&self) -> usize {
        self.pages.len()
    }

    #[cfg(test)]
    pub fn current_page(&self) -> usize {
        self.current
    }

    #[cfg(test)]
    /// Pages with a rendered texture.
    pub fn rendered(&self) -> usize {
        self.textures.len()
    }

    #[cfg(test)]
    /// Every page's text has been read.
    pub fn text_ready(&self) -> bool {
        !self.text.is_empty() && self.text.iter().all(Option::is_some)
    }

    #[cfg(test)]
    pub fn selected_text(&self) -> Option<String> {
        self.sel.map(|s| self.sel_text(s))
    }

    #[cfg(test)]
    pub fn is_locked(&self) -> bool {
        self.locked.is_some()
    }

    fn receive(&mut self, ctx: &egui::Context) {
        let Some(rx) = &self.rx else { return };
        while let Ok(d) = rx.try_recv() {
            match d {
                Done::Page { page, scale, thumb, image } => {
                    self.pending.remove(&(page, (scale * 100.0) as u32, thumb));
                    if let Some(img) = image {
                        if thumb {
                            self.thumbs.insert(page, ctx.load_texture(format!("pdf-thumb-{page}"), img, egui::TextureOptions::LINEAR));
                        } else {
                            let tex = ctx.load_texture(format!("pdf-page-{page}"), img, egui::TextureOptions::LINEAR);
                            self.textures.insert(page, (scale, tex));
                        }
                    }
                }
                Done::Text(i, runs) => {
                    if let Some(t) = self.text.get_mut(i) {
                        *t = Some(runs);
                    }
                }
                Done::Outline(o) => self.outline = Some(o),
            }
        }
    }

    fn request(&mut self, page: usize, scale: f32, thumb: bool) {
        let key = (page, (scale * 100.0) as u32, thumb);
        let have = if thumb { self.thumbs.contains_key(&page) } else { self.textures.get(&page).is_some_and(|(s, _)| (*s - scale).abs() < 1e-3) };
        if have || self.pending.contains(&key) {
            return;
        }
        if let Some(tx) = &self.tx
            && tx.send(Req { page, scale, thumb, adapt: self.drawn_for }).is_ok()
        {
            self.pending.insert(key);
        }
    }

    /// Pages in rows: one a row, or two from the first odd (or even) page.
    fn rows(&self) -> Vec<Vec<usize>> {
        let n = self.pages.len();
        match self.spread {
            Spread::Single => (0..n).map(|i| vec![i]).collect(),
            Spread::Odd => (0..n).step_by(2).map(|i| (i..(i + 2).min(n)).collect()).collect(),
            Spread::Even => {
                let mut v = vec![vec![0]];
                v.extend((1..n).step_by(2).map(|i| (i..(i + 2).min(n)).collect()));
                v.retain(|r| !r.is_empty() && r[0] < n);
                v
            }
        }
    }

    /// Where each page goes (relative to the top-left of the scrolled
    /// area, which is `width` wide), and the area's height.
    fn layout(&self, scale: f32, width: f32) -> (Vec<Rect>, f32) {
        let mut out = vec![Rect::NOTHING; self.pages.len()];
        let mut y = GAP;
        for row in self.rows() {
            let rw: f32 = row.iter().map(|&i| self.pages[i].0 * scale).sum::<f32>() + GAP * (row.len() as f32 - 1.0);
            let rh = row.iter().map(|&i| self.pages[i].1 * scale).fold(0.0, f32::max);
            let mut x = width / 2.0 - rw / 2.0;
            for &i in &row {
                let (w, h) = self.pages[i];
                out[i] = Rect::from_min_size(pos2(x, y + (rh - h * scale) / 2.0), vec2(w * scale, h * scale));
                x += w * scale + GAP;
            }
            y += rh + GAP;
        }
        (out, y)
    }

    /// The widest row and tallest page, in points.
    fn extent(&self) -> (f32, f32) {
        let w = self.rows().iter().map(|r| r.iter().map(|&i| self.pages[i].0).sum::<f32>() + GAP * (r.len() as f32 - 1.0) / PT).fold(1.0, f32::max);
        let h = self.pages.iter().map(|p| p.1).fold(1.0, f32::max);
        (w, h)
    }

    /// Characters of page `i` in order: (run, character, box in points).
    fn chars(&self, i: usize) -> Vec<(usize, usize, [f32; 4])> {
        let Some(Some(runs)) = self.text.get(i) else { return vec![] };
        runs.iter().enumerate().flat_map(|(ri, r)| r.boxes.iter().enumerate().map(move |(ci, b)| (ri, ci, *b))).collect()
    }

    /// The character of page `i` nearest to point `p` (page points), along
    /// the line rather than across, and how far off it is.
    fn char_near(&self, i: usize, p: egui::Pos2) -> Option<(usize, f32)> {
        let cs = self.chars(i);
        let mut best: Option<(usize, f32)> = None;
        for (k, (_, _, b)) in cs.iter().enumerate() {
            let dy = if p.y < b[1] { b[1] - p.y } else if p.y > b[3] { p.y - b[3] } else { 0.0 };
            let dx = if p.x < b[0] { b[0] - p.x } else if p.x > b[2] { p.x - b[2] } else { 0.0 };
            let d = dy * 4.0 + dx;
            if best.is_none_or(|(_, bd)| d < bd) {
                best = Some((k, d));
            }
        }
        best
    }

    /// The word around character `k` of page `i`.
    fn word_at(&self, i: usize, k: usize) -> (usize, usize) {
        let Some(Some(runs)) = self.text.get(i) else { return (k, k) };
        let (chars, map) = europium::pdf::page_string(runs);
        let pos: Vec<usize> = map.iter().enumerate().filter(|(_, m)| m.is_some()).map(|(i, _)| i).collect();
        let Some(&at) = pos.get(k) else { return (k, k) };
        let word = |i: usize| chars[i].is_alphanumeric() || matches!(chars[i], '_' | '\'' | '’');
        if !word(at) {
            return (k, k);
        }
        let (mut a, mut b) = (k, k);
        while a > 0 && pos[a - 1] + 1 == pos[a] && word(pos[a - 1]) {
            a -= 1;
        }
        while b + 1 < pos.len() && pos[b] + 1 == pos[b + 1] && word(pos[b + 1]) {
            b += 1;
        }
        (a, b)
    }

    /// The text of a selection, with line breaks between lines.
    fn sel_text(&self, s: Sel) -> String {
        let (from, to) = s.ends();
        let mut out: Vec<String> = vec![];
        for i in from.0..=to.0 {
            let Some(Some(runs)) = self.text.get(i) else { continue };
            let (chars, map) = europium::pdf::page_string(runs);
            // Where the k-th character sits in the page string.
            let pos: Vec<usize> = map.iter().enumerate().filter(|(_, m)| m.is_some()).map(|(i, _)| i).collect();
            let r = s.on(i, pos.len());
            if !r.is_empty() {
                out.push(chars[pos[r.start]..=pos[r.end - 1]].iter().collect());
            }
        }
        out.join("\n")
    }

    /// `run,char,run,char` for a selection on one page (the end just after
    /// it), as links to selections write it.
    fn sel_range(&self, s: Sel) -> Option<String> {
        let (from, to) = s.ends();
        if from.0 != to.0 {
            return None;
        }
        let cs = self.chars(from.0);
        let (a, b) = (cs.get(from.1)?, cs.get(to.1)?);
        Some(format!("{},{},{},{}", a.0, a.1, b.0, b.1 + 1))
    }

    /// A selection from `run,char,run,char`.
    fn sel_from_range(&self, page: usize, r: &str) -> Option<Sel> {
        let n: Vec<usize> = r.split(',').filter_map(|x| x.trim().parse().ok()).collect();
        let [ra, ca, rb, cb] = n[..] else { return None };
        let cs = self.chars(page);
        let a = cs.iter().position(|c| c.0 == ra && c.1 == ca)?;
        let b = cs.iter().position(|c| c.0 == rb && c.1 + 1 == cb).or_else(|| cs.iter().rposition(|c| c.0 == rb))?;
        Some(Sel { a: (page, a), b: (page, b) })
    }

    /// Find again when the query, options or text read have changed.
    fn refresh_matches(&mut self) {
        let loaded = self.text.iter().filter(|t| t.is_some()).count();
        let Some(s) = &self.search else { return };
        let of = (s.query.clone(), s.diacritics, s.whole_words, loaded);
        if s.of == of {
            return;
        }
        let mut matches = vec![];
        if !s.query.trim().is_empty() {
            for (i, runs) in self.text.iter().enumerate() {
                let Some(runs) = runs else { continue };
                let (chars, map) = europium::pdf::page_string(runs);
                let flat: Vec<Option<usize>> = {
                    let mut k = 0;
                    map.iter()
                        .map(|m| {
                            m.map(|_| {
                                k += 1;
                                k - 1
                            })
                        })
                        .collect()
                };
                for (a, b) in europium::pdf::find(&chars, &s.query, s.diacritics, s.whole_words) {
                    let start = flat[a..b].iter().flatten().next().copied();
                    let end = flat[a..b].iter().flatten().last().copied();
                    if let (Some(x), Some(y)) = (start, end) {
                        matches.push((i, x, y + 1));
                    }
                }
            }
        }
        let s = self.search.as_mut().expect("checked above");
        let changed_query = s.of.0 != of.0 || s.of.1 != of.1 || s.of.2 != of.2;
        s.matches = matches;
        if changed_query {
            // Start from the page in view.
            let cur = self.current;
            s.current = s.matches.iter().position(|m| m.0 >= cur).unwrap_or(0);
        }
        s.current = s.current.min(s.matches.len().saturating_sub(1));
        s.of = of;
    }

    /// Show search match `k`.
    fn show_match(&mut self, k: usize) {
        let Some(s) = &mut self.search else { return };
        if s.matches.is_empty() {
            return;
        }
        s.current = k % s.matches.len();
        let (page, a, _) = s.matches[s.current];
        let y = self.chars(page).get(a).map_or(0.0, |c| c.2[1]);
        self.goto = Some((page, (y - 40.0).max(0.0)));
    }
}

/// Turn a page's lightness around for a dark theme, keeping its colours'
/// hues, and lay it on the theme's background.
fn adapt(img: &mut egui::ColorImage, bg: [u8; 3]) {
    for px in img.pixels_mut() {
        let [r, g, b, a] = px.to_array();
        let avg = (r as i32 + g as i32 + b as i32) / 3;
        let flip = |c: u8| (255 - 2 * avg + c as i32).clamp(0, 255);
        let tint = |c: i32, base: u8| (base as i32 + (255 - base as i32) * c / 255) as u8;
        *px = Color32::from_rgba_premultiplied(tint(flip(r), bg[0]), tint(flip(g), bg[1]), tint(flip(b), bg[2]), a);
    }
}

/// Drop documents whose tabs were closed (their workers stop with them).
pub fn retain_open(ws: &mut Workspace) {
    let open: HashSet<String> = ws.all_tabs().filter_map(|t| t.view().path().map(str::to_string)).collect();
    ws.pdfs.retain(|p, _| open.contains(p));
}

/// A link to this PDF (`#page=...`), as the vault writes links.
fn link(ws: &Workspace, path: &str, sub: &str, page: usize) -> String {
    let alias = format!("{}, {}", europium::paths::stem(path), trf("page {{page}}", &[("page", &page.to_string())]));
    ws.link_with(path, path, sub, Some(&alias))
}

fn copy(ui: &Ui, doc: &mut Doc, text: String) {
    #[cfg(test)]
    {
        doc.copied = Some(text.clone());
    }
    let _ = &doc;
    ui.ctx().copy_text(text);
}

/// How the open PDFs are shown, for the session file.
pub fn session_json(ws: &Workspace) -> serde_json::Value {
    let mut docs: serde_json::Map<String, serde_json::Value> = ws.pdf_saved.clone();
    for (path, d) in ws.pdfs.iter().filter(|(_, d)| !d.pages.is_empty()) {
        docs.insert(path.clone(), d.save());
    }
    docs.retain(|p, _| ws.all_tabs().any(|t| t.view().path() == Some(p)));
    serde_json::json!({"adaptToTheme": ws.pdf_adapt, "files": docs})
}

/// Take back what [`session_json`] saved.
pub fn load_session(ws: &mut Workspace, v: &serde_json::Value) {
    ws.pdf_adapt = v["adaptToTheme"].as_bool().unwrap_or(false);
    ws.pdf_saved = v["files"].as_object().cloned().unwrap_or_default();
}

pub fn show(ui: &mut Ui, ws: &mut Workspace, p: &Palette, path: &str) {
    let abs = ws.vault.abs(path);
    let mtime = std::fs::metadata(&abs).and_then(|m| m.modified()).ok();
    if ws.pdfs.get(path).is_none_or(|d| d.mtime != mtime) {
        // As it was shown before the file changed, or the app was closed.
        let was = ws.pdfs.get(path).map(Doc::save).or_else(|| ws.pdf_saved.remove(path));
        let mut doc = match std::fs::read(&abs) {
            Ok(b) => {
                let mut d = Doc::new(mtime, Arc::new(b));
                // With the password it was opened with before, if it was.
                if !d.start(ui.ctx(), "")
                    && d.locked.is_some()
                    && let Some(pw) = ws.pdf_passwords.get(path)
                    && !d.start(ui.ctx(), pw)
                {
                    ws.pdf_passwords.remove(path);
                    d.locked = Some((String::new(), false));
                }
                d
            }
            Err(e) => {
                let mut d = Doc::new(mtime, Arc::new(vec![]));
                d.error = Some(format!("Could not read the file: {e}"));
                d
            }
        };
        if let Some(v) = was {
            doc.restore(&v);
        }
        ws.pdfs.insert(path.to_string(), doc);
    }
    let adapt_pages = ws.pdf_adapt;
    let mut adapt_flip = false;
    // A link to a page (and a selection on it) opened here.
    let active = super::groups::current_pane() == ws.groups.focused && matches!(ws.active_view(), super::View::Pdf(p) if p == path);
    let jump = if active { ws.jump.take() } else { None };
    let find = active && std::mem::take(&mut ws.pdf_find);
    let links: Vec<(String, String)> = ws.pdfs.get(path).map_or(vec![], |d| {
        let s = d.sel.and_then(|s| d.sel_range(s).map(|r| (s, r)));
        let page = d.current + 1;
        let mut v = vec![("page".to_string(), link(ws, path, &format!("#page={page}"), page))];
        if let Some((s, r)) = s {
            let n = s.ends().0.0 + 1;
            v.push(("sel".into(), link(ws, path, &format!("#page={n}&selection={r}"), n)));
        }
        v
    });
    let mut open_external = false;
    let Some(doc) = ws.pdfs.get_mut(path) else { return };
    if let Some(Jump::Heading(h)) = &jump {
        let mut page = None;
        let mut sel = None;
        for part in h.split('&') {
            if let Some(n) = part.strip_prefix("page=") {
                page = n.trim().parse::<usize>().ok();
            } else if let Some(r) = part.strip_prefix("selection=") {
                sel = Some(r.to_string());
            }
        }
        if let Some(n) = page {
            let i = n.clamp(1, doc.pages.len().max(1)) - 1;
            doc.goto = Some((i, 0.0));
            doc.sel = None;
            doc.sel_wanted = sel.map(|r| (i, r));
        }
    }
    doc.receive(ui.ctx());
    if let Some((i, r)) = doc.sel_wanted.clone()
        && doc.text.get(i).is_some_and(Option::is_some)
    {
        doc.sel = doc.sel_from_range(i, &r);
        doc.sel_wanted = None;
    }
    let bg = p.bg_secondary;
    let full = ui.available_rect_before_wrap();
    ui.painter().rect_filled(full, 0.0, bg);
    if let Some((pw, wrong)) = &mut doc.locked {
        let mut submit = None;
        ui.vertical_centered(|ui| {
            ui.add_space(80.0);
            ui.label(egui::RichText::new(tr("This PDF needs a password")).strong().color(p.text_normal));
            ui.label(egui::RichText::new(tr(if *wrong { "Invalid password" } else { "Enter the password below" })).color(if *wrong { p.red } else { p.text_muted }));
            ui.add_space(8.0);
            let r = ui.add(egui::TextEdit::singleline(pw).password(true).desired_width(240.0)).accessible_name("Password");
            if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) || ui.button(tr("Submit")).clicked() {
                submit = Some(pw.clone());
            }
        });
        if let Some(pw) = submit {
            // Kept until Europium quits, and only in memory.
            if doc.start(ui.ctx(), &pw) {
                ws.pdf_passwords.insert(path.to_string(), pw);
            }
        }
        return;
    }
    if let Some(e) = &doc.error {
        ui.vertical_centered(|ui| {
            ui.add_space(80.0);
            ui.label(egui::RichText::new(e).color(p.text_muted));
            ui.add_space(8.0);
            if ui.button(tr("Open in default app")).clicked() {
                open_external = true;
            }
        });
        if open_external {
            ws.actions.push(Action::OpenInDefaultApp(path.to_string()));
        }
        return;
    }
    let n = doc.pages.len();
    // Pages drawn for the theme.
    let want = (p.dark && adapt_pages).then(|| [p.bg_primary.r(), p.bg_primary.g(), p.bg_primary.b()]);
    if want != doc.drawn_for {
        doc.drawn_for = want;
        doc.textures.clear();
        doc.thumbs.clear();
        doc.pending.clear();
    }
    if find {
        match &mut doc.search {
            Some(s) => s.focus = true,
            None => {
                doc.search = Some(Search { query: String::new(), highlight_all: true, diacritics: false, whole_words: false, focus: true, matches: vec![], current: 0, of: Default::default() })
            }
        }
    }

    // ---- toolbar ---------------------------------------------------------
    let (bar, _) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::hover());
    ui.painter().rect_filled(bar, 0.0, p.bg_primary);
    ui.painter().hline(bar.x_range(), bar.bottom() - 0.5, egui::Stroke::new(1.0, p.border));
    let mut bx = bar.left() + 12.0;
    let mut btn = |ui: &mut Ui, icon: Icon, tip: &str, enabled: bool, on: bool| -> egui::Response {
        let r = Rect::from_min_size(pos2(bx, bar.center().y - 12.0), vec2(28.0, 24.0));
        bx += 30.0;
        let resp = ui.interact(r, super::groups::pane_id(("pdf-btn", path, tip)), if enabled { Sense::click() } else { Sense::hover() }).on_hover_text(tr(tip));
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, tip));
        icons::paint_button(ui, &resp, r, icon, p, icons::Btn::new(p).on(p.bg_primary).active(on));
        resp
    };
    if btn(ui, Icon::Named("panel-left"), "Toggle sidebar", true, doc.side.is_some()).clicked() {
        doc.side = if doc.side.is_some() { None } else { Some(Side::Thumbnails) };
    }
    if btn(ui, Icon::Named("chevron-up"), "Previous page", doc.current > 0, false).clicked() && doc.current > 0 {
        doc.goto = Some((doc.current - 1, 0.0));
    }
    if btn(ui, Icon::Named("chevron-down"), "Next page", doc.current + 1 < n, false).clicked() && doc.current + 1 < n {
        doc.goto = Some((doc.current + 1, 0.0));
    }
    // Page number field and total.
    let fr = Rect::from_min_size(pos2(bx + 4.0, bar.center().y - 12.0), vec2(40.0, 24.0));
    ui.painter().rect_filled(fr, 4.0, p.form_field);
    let te = egui::TextEdit::singleline(&mut doc.page_input)
        .id(super::groups::pane_id(("pdf-page", path)))
        .frame(egui::Frame::NONE)
        .font(theme::body(13.0))
        .align(egui::Align2::CENTER_CENTER);
    let inner = fr.shrink2(vec2(4.0, 3.0));
    let resp = ui.new_child(egui::UiBuilder::new().max_rect(inner)).add_sized(inner.size(), te);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Page number"));
    if resp.lost_focus()
        && let Ok(k) = doc.page_input.trim().parse::<usize>()
    {
        doc.goto = Some((k.clamp(1, n.max(1)) - 1, 0.0));
    }
    if !resp.has_focus() {
        doc.page_input = (doc.current + 1).to_string();
    }
    let g = ui.painter().layout_no_wrap(trf("of {{count}}", &[("count", &n.to_string())]), theme::body(13.0), p.text_muted);
    let gw = g.size().x;
    theme::paint_line(ui.painter(), g, fr.right() + 8.0, bar.center().y - 8.45, 16.9, p.text_muted);
    let mut bx = fr.right() + 8.0 + gw + 16.0;
    let mut btn = |ui: &mut Ui, icon: Icon, tip: &str, on: bool| -> egui::Response {
        let r = Rect::from_min_size(pos2(bx, bar.center().y - 12.0), vec2(28.0, 24.0));
        bx += 30.0;
        let resp = ui.interact(r, super::groups::pane_id(("pdf-btn", path, tip)), Sense::click()).on_hover_text(tr(tip));
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tip));
        icons::paint_button(ui, &resp, r, icon, p, icons::Btn::new(p).on(p.bg_primary).active(on));
        resp
    };
    let side_w = if doc.side.is_some() { SIDEBAR_W } else { 0.0 };
    let view_w = ui.available_width() - side_w;
    let view_h = ui.available_height() - if doc.search.is_some() { 36.0 } else { 0.0 };
    let (ew, eh) = doc.extent();
    let fit_w = ((view_w - 2.0 * MARGIN) / (ew * PT)).max(0.1);
    let fit_h = ((view_h - 2.0 * GAP) / (eh * PT)).max(0.1);
    let zoom = match doc.fit {
        Fit::Auto => fit_w.min(MAX_AUTO),
        Fit::Width => fit_w,
        Fit::Height => fit_h,
        Fit::Zoom(z) => z,
    };
    let mut new_zoom = None;
    if btn(ui, Icon::Named("zoom-out"), "Zoom out", false).clicked() {
        new_zoom = Some(ZOOMS.iter().rev().copied().find(|z| *z < zoom - 1e-3).unwrap_or(ZOOMS[0]));
    }
    if btn(ui, Icon::Named("zoom-in"), "Zoom in", false).clicked() {
        new_zoom = Some(ZOOMS.iter().copied().find(|z| *z > zoom + 1e-3).unwrap_or(ZOOMS[ZOOMS.len() - 1]));
    }
    if btn(ui, Icon::Named("move-horizontal"), "Fit width", doc.fit == Fit::Width).clicked() {
        doc.fit = Fit::Width;
    }
    if btn(ui, Icon::Named("move-vertical"), "Fit height", doc.fit == Fit::Height).clicked() {
        doc.fit = Fit::Height;
    }
    let g = ui.painter().layout_no_wrap(format!("{}%", (zoom * 100.0).round()), theme::body(12.0), p.text_faint);
    theme::paint_line(ui.painter(), g, bx + 4.0, bar.center().y - 7.8, 15.6, p.text_faint);
    // Right side: open elsewhere, display options, find.
    let mut rx = bar.right() - 40.0;
    let mut rbtn = |ui: &mut Ui, icon: Icon, tip: &str, on: bool| -> egui::Response {
        let r = Rect::from_min_size(pos2(rx, bar.center().y - 12.0), vec2(28.0, 24.0));
        rx -= 30.0;
        let resp = ui.interact(r, super::groups::pane_id(("pdf-rbtn", path, tip)), Sense::click()).on_hover_text(tr(tip));
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tip));
        icons::paint_button(ui, &resp, r, icon, p, icons::Btn::new(p).on(p.bg_primary).active(on));
        resp
    };
    if rbtn(ui, Icon::Named("external-link"), "Open in default app", false).clicked() {
        open_external = true;
    }
    let opts = rbtn(ui, Icon::Named("more-vertical"), "Display options", false);
    egui::Popup::menu(&opts).show(|ui| {
        ui.set_min_width(200.0);
        for (label, s) in [("Single page", Spread::Single), ("Two-page (odd)", Spread::Odd), ("Two-page (even)", Spread::Even)] {
            if ui.radio(doc.spread == s, tr(label)).clicked() {
                doc.spread = s;
                ui.close();
            }
        }
        ui.separator();
        if ui.radio(doc.fit == Fit::Width, tr("Fit width")).clicked() {
            doc.fit = Fit::Width;
            ui.close();
        }
        if ui.radio(doc.fit == Fit::Height, tr("Fit height")).clicked() {
            doc.fit = Fit::Height;
            ui.close();
        }
        ui.separator();
        let mut on = adapt_pages;
        if ui.checkbox(&mut on, tr("Adapt to theme")).clicked() {
            adapt_flip = true;
            ui.close();
        }
    });
    if rbtn(ui, Icon::Named("search"), "Search", doc.search.is_some()).clicked() {
        if doc.search.is_some() {
            doc.search = None;
        } else {
            doc.search = Some(Search { query: String::new(), highlight_all: true, diacritics: false, whole_words: false, focus: true, matches: vec![], current: 0, of: Default::default() });
        }
    }
    // Ctrl + scroll zooms like the original.
    let zoom_delta = ui.input(|i| if i.modifiers.command { i.zoom_delta() } else { 1.0 });
    if (zoom_delta - 1.0).abs() > 1e-3 && ui.rect_contains_pointer(ui.available_rect_before_wrap()) {
        new_zoom = Some((zoom * zoom_delta).clamp(ZOOMS[0], ZOOMS[ZOOMS.len() - 1]));
    }
    if let Some(z) = new_zoom {
        doc.fit = Fit::Zoom(z);
    }
    let zoom = match doc.fit {
        Fit::Auto => fit_w.min(MAX_AUTO),
        Fit::Width => fit_w,
        Fit::Height => fit_h,
        Fit::Zoom(z) => z,
    };
    let scale = zoom * PT;

    // ---- find bar --------------------------------------------------------
    doc.refresh_matches();
    if doc.search.is_some() {
        let (fb, _) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::hover());
        ui.painter().rect_filled(fb, 0.0, p.bg_primary);
        ui.painter().hline(fb.x_range(), fb.bottom() - 0.5, egui::Stroke::new(1.0, p.border));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(fb.shrink2(vec2(12.0, 4.0))).layout(egui::Layout::left_to_right(egui::Align::Center)));
        let mut close = false;
        let mut step: Option<bool> = None;
        if let Some(s) = &mut doc.search {
            let r = child.add(egui::TextEdit::singleline(&mut s.query).hint_text(tr("Find...")).desired_width(220.0)).accessible_name("Find in PDF");
            if s.focus {
                r.request_focus();
                s.focus = false;
            }
            if r.lost_focus() && child.input(|i| i.key_pressed(egui::Key::Enter)) {
                step = Some(!child.input(|i| i.modifiers.shift));
                r.request_focus();
            }
            if (r.has_focus() || r.lost_focus()) && child.input(|i| i.key_pressed(egui::Key::Escape)) {
                close = true;
            }
            if icons::button_ex(&mut child, Icon::Named("arrow-up"), "Previous", p, icons::Btn::new(p).on(p.bg_primary)).clicked() {
                step = Some(false);
            }
            if icons::button_ex(&mut child, Icon::Named("arrow-down"), "Next", p, icons::Btn::new(p).on(p.bg_primary)).clicked() {
                step = Some(true);
            }
            child.checkbox(&mut s.highlight_all, tr("Highlight all"));
            child.checkbox(&mut s.diacritics, tr("Match diacritics"));
            child.checkbox(&mut s.whole_words, tr("Whole words"));
            if !s.query.trim().is_empty() {
                let total = s.matches.len();
                let cur = if total == 0 { 0 } else { s.current + 1 };
                let label = trf(if total == 1 { "{{current}} of {{total}} match" } else { "{{current}} of {{total}} matches" }, &[("current", &cur.to_string()), ("total", &total.to_string())]);
                child.label(egui::RichText::new(label).color(p.text_muted).size(theme::UI_SMALL));
            }
            child.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if icons::button_ex(ui, Icon::Named("x"), "Close search", p, icons::Btn::new(p).on(p.bg_primary)).clicked() {
                    close = true;
                }
            });
        }
        if close {
            doc.search = None;
        } else if let Some(fwd) = step
            && let Some(s) = &doc.search
            && !s.matches.is_empty()
        {
            let k = if fwd { s.current + 1 } else { s.current + s.matches.len() - 1 };
            doc.show_match(k);
        }
    }

    // ---- sidebar ---------------------------------------------------------
    let body = ui.available_rect_before_wrap();
    let pages_rect = Rect::from_min_max(pos2(body.left() + side_w, body.top()), body.max);
    if let Some(side) = doc.side {
        let sr = Rect::from_min_max(body.min, pos2(body.left() + side_w, body.bottom()));
        ui.painter().rect_filled(sr, 0.0, p.bg_secondary_alt);
        ui.painter().vline(sr.right() - 0.5, sr.y_range(), egui::Stroke::new(1.0, p.border));
        let mut sui = ui.new_child(egui::UiBuilder::new().max_rect(sr.shrink(6.0)).id_salt(("pdf-side", path)));
        sui.set_clip_rect(sr.intersect(ui.clip_rect()));
        sui.horizontal(|ui| {
            for (s, icon, tip) in [(Side::Thumbnails, "layout-grid", "Thumbnails"), (Side::Outline, "list", "Table of contents")] {
                if icons::button_ex(ui, Icon::Named(icon), tip, p, icons::Btn::new(p).active(side == s)).clicked() {
                    doc.side = Some(s);
                }
            }
        });
        sui.separator();
        match side {
            Side::Thumbnails => thumbnails(&mut sui, p, doc, path, &links),
            Side::Outline => {
                egui::ScrollArea::vertical().id_salt(("pdf-outline", path)).auto_shrink([false; 2]).show(&mut sui, |ui| match doc.outline.clone() {
                    None => {
                        ui.spinner();
                    }
                    Some(items) if items.is_empty() => {
                        ui.label(egui::RichText::new(tr("No table of contents")).color(p.text_muted));
                    }
                    Some(items) => outline_ui(ui, p, doc, &items, 0),
                });
            }
        }
    }

    // ---- pages -----------------------------------------------------------
    let ppp = ui.ctx().pixels_per_point();
    // Render at a quantized scale so small zoom steps reuse textures.
    let px_scale = ((scale * ppp) * 100.0).round() / 100.0;
    let goto = doc.goto.take();
    let width = (doc.extent().0 * scale + 2.0 * MARGIN).max(pages_rect.width());
    let (rects, total_h) = doc.layout(scale, width);
    let mut sa = egui::ScrollArea::both().id_salt(("pdf-scroll", path)).auto_shrink([false; 2]);
    if let Some((g, y)) = goto
        && let Some(r) = rects.get(g)
    {
        sa = sa.vertical_scroll_offset(r.top() - GAP + y * scale);
    }
    let mut pui = ui.new_child(egui::UiBuilder::new().max_rect(pages_rect).id_salt(("pdf-pages", path)));
    let mut copy_out: Option<String> = None;
    let mut menu_page: Option<usize> = None;
    sa.show(&mut pui, |ui| {
        let (area, resp) = ui.allocate_exact_size(vec2(width, total_h), Sense::click_and_drag());
        let clip = ui.clip_rect();
        let mut current = None;
        let sel_c = p.accent.gamma_multiply(0.35);
        let hit_c = Color32::from_rgba_unmultiplied(255, 200, 0, 90);
        let cur_c = Color32::from_rgba_unmultiplied(255, 120, 0, 140);
        for (i, r) in rects.iter().enumerate() {
            let r = r.translate(area.min.to_vec2());
            if current.is_none() && r.bottom() > clip.top() + clip.height() * 0.3 {
                current = Some(i);
            }
            // Render pages near the viewport.
            if r.bottom() < clip.top() - clip.height() || r.top() > clip.bottom() + clip.height() {
                continue;
            }
            let paper = if doc.drawn_for.is_some() { p.bg_primary } else { Color32::WHITE };
            ui.painter().rect_filled(r.translate(vec2(0.0, 2.0)).expand(1.0), 2.0, Color32::from_black_alpha(40));
            ui.painter().rect_filled(r, 0.0, paper);
            doc.request(i, px_scale, false);
            if let Some((_, tex)) = doc.textures.get(&i) {
                ui.painter().image(tex.id(), r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
            }
            let to_screen = |b: &[f32; 4]| Rect::from_min_max(r.min + vec2(b[0], b[1]) * scale, r.min + vec2(b[2], b[3]) * scale);
            // Search matches.
            if let Some(s) = &doc.search {
                let chars = doc.chars(i);
                for (k, m) in s.matches.iter().enumerate().filter(|(_, m)| m.0 == i) {
                    let current = k == s.current;
                    if !s.highlight_all && !current {
                        continue;
                    }
                    for c in chars.get(m.1..m.2).unwrap_or(&[]) {
                        ui.painter().rect_filled(to_screen(&c.2), 1.0, if current { cur_c } else { hit_c });
                    }
                }
            }
            // The selection.
            if let Some(s) = doc.sel {
                let chars = doc.chars(i);
                for c in &chars[s.on(i, chars.len())] {
                    ui.painter().rect_filled(to_screen(&c.2), 0.0, sel_c);
                }
            }
            let label = format!("Page {}", i + 1);
            let pr = ui.interact(r, ui.scope_id().with(("pdf-page", i)), Sense::hover());
            pr.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, &label));
        }
        if let Some(c) = current {
            doc.current = c;
        }
        // Selecting text: drag across it, over several pages if need be.
        let page_near = |pos: egui::Pos2| {
            let d = |r: &Rect| r.translate(area.min.to_vec2()).distance_sq_to_pos(pos);
            (0..rects.len()).min_by(|&a, &b| d(&rects[a]).total_cmp(&d(&rects[b])))
        };
        let page_at = |pos: egui::Pos2| rects.iter().position(|r| r.translate(area.min.to_vec2()).expand(4.0).contains(pos));
        let to_page = |i: usize, pos: egui::Pos2| ((pos - area.min - rects[i].min.to_vec2()) / scale).to_pos2();
        if let Some(pos) = resp.hover_pos()
            && let Some(i) = page_at(pos)
            && doc.chars(i).iter().any(|c| Rect::from_min_max(pos2(c.2[0], c.2[1]), pos2(c.2[2], c.2[3])).expand(1.0).contains(to_page(i, pos)))
        {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
        }
        if resp.drag_started_by(egui::PointerButton::Primary)
            && let Some(pos) = ui.input(|i| i.pointer.press_origin())
            && let Some(i) = page_at(pos)
        {
            doc.sel_from = doc.char_near(i, to_page(i, pos)).filter(|(_, d)| *d < 60.0).map(|(k, _)| (i, k));
            doc.sel = doc.sel_from.map(|k| Sel { a: k, b: k });
        }
        if resp.dragged_by(egui::PointerButton::Primary)
            && let (Some(a), Some(pos)) = (doc.sel_from, resp.interact_pointer_pos())
        {
            if let Some(i) = page_near(pos)
                && let Some((k, _)) = doc.char_near(i, to_page(i, pos))
            {
                doc.sel = Some(Sel { a, b: (i, k) });
            }
            // Past the top or bottom edge, the pages scroll along.
            let past = (pos.y - clip.bottom() + 16.0).max(0.0) - (clip.top() + 16.0 - pos.y).max(0.0);
            if past != 0.0 {
                ui.scroll_with_delta_animation(vec2(0.0, -past.clamp(-40.0, 40.0)), egui::style::ScrollAnimation::none());
                ui.ctx().request_repaint();
            }
        }
        if resp.drag_stopped() {
            doc.sel_from = None;
        }
        if resp.clicked() {
            doc.sel = None;
        }
        // Double-click picks a word.
        if resp.double_clicked()
            && let Some(pos) = resp.interact_pointer_pos()
            && let Some(i) = page_at(pos)
            && let Some((k, _)) = doc.char_near(i, to_page(i, pos)).filter(|(_, d)| *d < 4.0)
        {
            let (a, b) = doc.word_at(i, k);
            doc.sel = Some(Sel { a: (i, a), b: (i, b) });
        }
        if resp.secondary_clicked() {
            menu_page = resp.interact_pointer_pos().and_then(page_at);
        }
        resp.context_menu(|ui| {
            ui.set_min_width(200.0);
            let page = ui.data(|d| d.get_temp::<usize>(egui::Id::unique(("pdf-menu-page", path)))).unwrap_or(doc.current);
            if let Some(s) = doc.sel {
                if ui.button(tr("Copy")).clicked() {
                    copy_out = Some(doc.sel_text(s));
                    ui.close();
                }
                // A selection over several pages is quoted with a link to
                // the first.
                let link = links.iter().find(|l| l.0 == "sel").map(|l| l.1.clone());
                if ui.button(tr("Copy as quote")).clicked() {
                    let text = doc.sel_text(s).replace(['\r', '\n'], " ");
                    let l = link.clone().unwrap_or_else(|| page_link(&links, s.ends().0.0));
                    copy_out = Some(format!("> {text}\n\n{l}"));
                    ui.close();
                }
                if let Some(l) = link
                    && ui.button(tr("Copy link to selection")).clicked()
                {
                    copy_out = Some(l);
                    ui.close();
                }
                ui.separator();
            }
            if ui.button(trf("Copy link to page {{page}}", &[("page", &(page + 1).to_string())])).clicked() {
                copy_out = Some(page_link(&links, page));
                ui.close();
            }
        });
    });
    if let Some(pg) = menu_page {
        ui.data_mut(|d| d.insert_temp(egui::Id::unique(("pdf-menu-page", path)), pg));
    }
    // Ctrl+C copies the selection.
    if let Some(s) = doc.sel
        && active
        && ui.memory(|m| m.focused().is_none())
        && ui.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Copy)))
    {
        copy_out = Some(doc.sel_text(s));
    }
    if let Some(t) = copy_out.filter(|t| !t.is_empty()) {
        copy(ui, doc, t);
    }
    // Free textures of pages far from the viewport.
    if doc.textures.len() > 24 {
        let cur = doc.current;
        doc.textures.retain(|k, _| k.abs_diff(cur) <= 8);
    }
    if adapt_flip {
        ws.pdf_adapt = !adapt_pages;
    }
    if open_external {
        ws.actions.push(Action::OpenInDefaultApp(path.to_string()));
    }
}

/// The link to page `i` (`links` has the current page's; others follow
/// its shape).
fn page_link(links: &[(String, String)], i: usize) -> String {
    let base = links.iter().find(|l| l.0 == "page").map(|l| l.1.clone()).unwrap_or_default();
    // Swap the page number in "#page=N" and ", page N".
    let re = regex::Regex::new(r"#page=\d+").expect("valid");
    let re2 = regex::Regex::new(r", page \d+").expect("valid");
    let page = (i + 1).to_string();
    let out = re.replace(&base, format!("#page={page}").as_str()).into_owned();
    re2.replace(&out, trf(", page {{page}}", &[("page", &page)]).as_str()).into_owned()
}

/// Page thumbnails: click to go there.
fn thumbnails(ui: &mut Ui, p: &Palette, doc: &mut Doc, path: &str, links: &[(String, String)]) {
    let ppp = ui.ctx().pixels_per_point();
    let mut go = None;
    let mut copy_out = None;
    egui::ScrollArea::vertical().id_salt(("pdf-thumbs", path)).auto_shrink([false; 2]).show(ui, |ui| {
        let clip = ui.clip_rect();
        for i in 0..doc.pages.len() {
            let (w, h) = doc.pages[i];
            let k = THUMB_W / w;
            ui.vertical_centered(|ui| {
                let (r, resp) = ui.allocate_exact_size(vec2(THUMB_W, h * k), Sense::click());
                let on = i == doc.current;
                ui.painter().rect_filled(r, 0.0, if doc.drawn_for.is_some() { p.bg_primary } else { Color32::WHITE });
                if r.bottom() > clip.top() - 400.0 && r.top() < clip.bottom() + 400.0 {
                    doc.request(i, ((k * ppp) * 100.0).round() / 100.0, true);
                    if let Some(tex) = doc.thumbs.get(&i) {
                        ui.painter().image(tex.id(), r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                    }
                }
                ui.painter().rect_stroke(r.expand(2.0), 2.0, egui::Stroke::new(if on { 2.0 } else { 1.0 }, if on { p.accent } else { p.border }), egui::StrokeKind::Outside);
                let label = trf("Page {{page}}", &[("page", &(i + 1).to_string())]);
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Thumbnail {}", i + 1)));
                if resp.clicked() {
                    go = Some(i);
                }
                resp.context_menu(|ui| {
                    if ui.button(trf("Copy link to page {{page}}", &[("page", &(i + 1).to_string())])).clicked() {
                        copy_out = Some(page_link(links, i));
                        ui.close();
                    }
                });
                ui.label(egui::RichText::new(label).size(theme::UI_SMALLER).color(p.text_muted));
                ui.add_space(6.0);
            });
        }
    });
    if let Some(i) = go {
        doc.goto = Some((i, 0.0));
    }
    if let Some(t) = copy_out {
        copy(ui, doc, t);
    }
}

/// The table of contents, nested.
fn outline_ui(ui: &mut Ui, p: &Palette, doc: &mut Doc, items: &[OutlineItem], depth: usize) {
    for (k, it) in items.iter().enumerate() {
        let label = egui::RichText::new(&it.title).color(p.text_normal).size(theme::UI_SMALL);
        if it.children.is_empty() {
            ui.horizontal(|ui| {
                ui.add_space(depth as f32 * 12.0 + 16.0);
                if ui.add(egui::Label::new(label).sense(Sense::click()).truncate()).clicked()
                    && let Some(pg) = it.page
                {
                    doc.goto = Some((pg, 0.0));
                }
            });
        } else {
            let id = ui.make_persistent_id(("pdf-outline-item", depth, k, &it.title));
            egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), id, depth == 0)
                .show_header(ui, |ui| {
                    if ui.add(egui::Label::new(label).sense(Sense::click()).truncate()).clicked()
                        && let Some(pg) = it.page
                    {
                        doc.goto = Some((pg, 0.0));
                    }
                })
                .body(|ui| outline_ui(ui, p, doc, &it.children, depth + 1));
        }
    }
}
