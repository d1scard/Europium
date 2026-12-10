//! What the PDF view needs besides pictures of pages: opening protected
//! files, the text on a page (with where each character is), the table of
//! contents, and finding text.

use hayro::hayro_interpret::hayro_syntax::object::{Dict, MaybeRef, Object};
use hayro::hayro_interpret::hayro_syntax::{LoadPdfError, Pdf};
use hayro::hayro_interpret::font::{Glyph, GlyphRun};
use hayro::hayro_interpret::kurbo::{Affine, BezPath, Point, Shape};
use hayro::hayro_interpret::{
    BlendMode, ClipPath, Context, Device, DrawMode, DrawProps, Image, ImageDrawProps, InterpreterCache, InterpreterSettings, SoftMask, TransformExt,
    interpret_page,
};

/// Why a PDF did not open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpenError {
    /// It needs a password (or the one given is wrong).
    Password,
    Invalid(String),
}

/// Open a PDF, with a password when it has one ("" when not).
pub fn open(bytes: Vec<u8>, password: &str) -> Result<Pdf, OpenError> {
    match Pdf::new_with_password(bytes, password) {
        Ok(p) => Ok(p),
        Err(LoadPdfError::Decryption(hayro::hayro_interpret::hayro_syntax::DecryptionError::PasswordProtected)) => Err(OpenError::Password),
        Err(e) => Err(OpenError::Invalid(format!("{e:?}"))),
    }
}

/// A run of text as it was drawn, with a box per character, in page
/// points from the top-left corner (as the page is shown).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TextRun {
    pub text: Vec<char>,
    /// (left, top, right, bottom) for each character.
    pub boxes: Vec<[f32; 4]>,
}

impl TextRun {
    fn bounds(&self) -> [f32; 4] {
        self.boxes.iter().fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |a, b| [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])])
    }
}

struct TextDevice {
    runs: Vec<TextRun>,
}

impl<'a> Device<'a> for TextDevice {
    fn draw_path(&mut self, _: &BezPath, _: DrawProps<'a>, _: &DrawMode) {}
    fn push_clip_path(&mut self, _: &ClipPath) {}
    fn push_transparency_group(&mut self, _: f32, _: Option<SoftMask<'a>>, _: BlendMode) {}
    fn draw_image(&mut self, _: Image<'a, '_>, _: ImageDrawProps<'a>) {}
    fn pop_clip(&mut self) {}
    fn pop_transparency_group(&mut self) {}

    fn draw_glyph_run(&mut self, run: &GlyphRun<'_, 'a>, props: DrawProps<'a>, mode: &DrawMode) {
        // Filled-and-stroked text comes twice: keep the fill.
        if matches!(mode, DrawMode::Stroke(_)) {
            return;
        }
        let gs = run.glyphs();
        // Glyph outlines are in units of 1/1000 em.
        let place = |i: usize| props.transform * gs[i].transform() * Affine::scale(1000.0);
        let mut out = TextRun::default();
        let mut widths = vec![];
        for i in 0..gs.len() {
            let m = place(i);
            let (o, up) = (m * Point::new(0.0, 0.0), m * Point::new(0.0, 0.8));
            let down = m * Point::new(0.0, -0.2);
            // A glyph ends where the next begins, if that is on the same line.
            let next = (i + 1 < gs.len()).then(|| place(i + 1) * Point::new(0.0, 0.0)).filter(|n| (n.y - o.y).abs() < (up.y - down.y).abs() * 0.5 && n.x > o.x);
            // The last one is as wide as its drawing, with the same room on
            // both sides.
            let drawn = || match &*gs[i] {
                Glyph::Outline(g) => {
                    let b = g.outline().bounding_box();
                    (b.width() > 0.0).then(|| (m * Point::new((b.x1 + b.x0.max(0.0)) / 1000.0, 0.0)).x - o.x)
                }
                Glyph::Type3(_) => None,
            };
            let w = next.map(|n| n.x - o.x).or_else(drawn).unwrap_or_else(|| widths.iter().sum::<f64>() / widths.len().max(1) as f64);
            let w = if w > 0.0 { w } else { (m * Point::new(0.5, 0.0)).distance(o) };
            widths.push(w);
            let (top, bottom) = (up.y.min(down.y), up.y.max(down.y));
            let text: Vec<char> = match gs[i].as_unicode() {
                Some(hayro::hayro_interpret::hayro_cmap::BfString::Char(c)) => vec![c],
                Some(hayro::hayro_interpret::hayro_cmap::BfString::String(s)) => s.chars().collect(),
                None => continue,
            };
            // A ligature's characters share its box.
            let k = text.len().max(1) as f64;
            for (j, c) in text.into_iter().enumerate() {
                let x0 = o.x + w * j as f64 / k;
                out.text.push(c);
                out.boxes.push([x0 as f32, top as f32, (x0 + w / k) as f32, bottom as f32]);
            }
        }
        if !out.text.is_empty() {
            self.runs.push(out);
        }
    }
}

/// The text of page `i`, run by run.
pub fn page_text(pdf: &Pdf, i: usize) -> Vec<TextRun> {
    let pages = pdf.pages();
    let Some(page) = pages.get(i) else { return vec![] };
    let cache = InterpreterCache::new();
    let (w, h) = page.render_dimensions();
    let mut ctx = Context::new(
        page.initial_transform(true).to_kurbo(),
        hayro::hayro_interpret::kurbo::Rect::new(0.0, 0.0, w as f64, h as f64),
        &cache,
        page.xref(),
        InterpreterSettings::default(),
    );
    let mut dev = TextDevice { runs: vec![] };
    interpret_page(page, &mut ctx, &mut dev);
    dev.runs
}

/// A page's text as one string, and where each of its characters comes
/// from: (run, character), or `None` for a space or line break put between
/// runs.
pub fn page_string(runs: &[TextRun]) -> (Vec<char>, Vec<Option<(usize, usize)>>) {
    let mut s = vec![];
    let mut map = vec![];
    let mut prev: Option<[f32; 4]> = None;
    for (ri, r) in runs.iter().enumerate() {
        let b = r.bounds();
        if let Some(p) = prev {
            let h = (p[3] - p[1]).max(b[3] - b[1]).max(1.0);
            let same_line = ((p[1] + p[3]) / 2.0 - (b[1] + b[3]) / 2.0).abs() < h * 0.5;
            let sep = if !same_line {
                Some('\n')
            } else if b[0] - p[2] > h * 0.15 && !s.last().is_some_and(|c: &char| c.is_whitespace()) && !r.text.first().is_some_and(|c| c.is_whitespace()) {
                Some(' ')
            } else {
                None
            };
            if let Some(c) = sep {
                s.push(c);
                map.push(None);
            }
        }
        for (ci, c) in r.text.iter().enumerate() {
            s.push(*c);
            map.push(Some((ri, ci)));
        }
        prev = Some(b);
    }
    (s, map)
}

/// A letter without its accent ("é" is "e"), for matching that ignores
/// diacritics.
pub fn fold(c: char) -> char {
    let lower = c.to_lowercase().next().unwrap_or(c);
    match lower {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' => 'a',
        'ç' | 'ć' | 'č' => 'c',
        'ď' | 'đ' => 'd',
        'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ė' | 'ę' | 'ě' => 'e',
        'ğ' => 'g',
        'ì' | 'í' | 'î' | 'ï' | 'ī' | 'į' | 'ı' => 'i',
        'ł' | 'ľ' | 'ĺ' => 'l',
        'ñ' | 'ń' | 'ň' => 'n',
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' | 'ő' => 'o',
        'ř' | 'ŕ' => 'r',
        'ś' | 'š' | 'ş' => 's',
        'ť' | 'ţ' => 't',
        'ù' | 'ú' | 'û' | 'ü' | 'ū' | 'ů' | 'ű' | 'ų' => 'u',
        'ý' | 'ÿ' => 'y',
        'ź' | 'ż' | 'ž' => 'z',
        c => c,
    }
}

/// Where `query` is in `text` (character ranges), ignoring case; with
/// `diacritics` false accents are ignored too, and with `whole_words` only
/// whole words count.
pub fn find(text: &[char], query: &str, diacritics: bool, whole_words: bool) -> Vec<(usize, usize)> {
    let norm = |c: char| if diacritics { c.to_lowercase().next().unwrap_or(c) } else { fold(c) };
    let q: Vec<char> = query.chars().map(norm).collect();
    if q.is_empty() || q.len() > text.len() {
        return vec![];
    }
    let t: Vec<char> = text.iter().map(|c| norm(*c)).collect();
    let word = |i: usize| t.get(i).is_some_and(|c| c.is_alphanumeric());
    let mut out = vec![];
    let mut i = 0;
    while i + q.len() <= t.len() {
        if t[i..i + q.len()] == q[..] && (!whole_words || ((i == 0 || !word(i - 1)) && !word(i + q.len()))) {
            out.push((i, i + q.len()));
            i += q.len();
        } else {
            i += 1;
        }
    }
    out
}

/// An entry of the table of contents, and the page it goes to.
#[derive(Debug, Clone, PartialEq)]
pub struct OutlineItem {
    pub title: String,
    pub page: Option<usize>,
    pub children: Vec<OutlineItem>,
}

/// A PDF text string: UTF-16 with a byte order mark, or one byte a
/// character.
fn text_string(b: &[u8]) -> String {
    if b.len() >= 2 && b[0] == 0xFE && b[1] == 0xFF {
        let units: Vec<u16> = b[2..].chunks(2).map(|c| u16::from_be_bytes([c[0], *c.get(1).unwrap_or(&0)])).collect();
        String::from_utf16_lossy(&units)
    } else if b.starts_with(&[0xEF, 0xBB, 0xBF]) {
        String::from_utf8_lossy(&b[3..]).into_owned()
    } else {
        b.iter().map(|&c| c as char).collect()
    }
}

/// The table of contents.
pub fn outline(pdf: &Pdf) -> Vec<OutlineItem> {
    let xref = pdf.xref();
    let Some(catalog) = xref.get::<Dict<'_>>(xref.root_id()) else { return vec![] };
    let pages: Vec<u32> = pdf.pages().iter().map(|p| p.raw().obj_id().map_or(0, |i| i.obj_number)).collect();
    let Some(root) = catalog.get::<Dict<'_>>(b"Outlines") else { return vec![] };
    let mut seen = 0usize;
    walk(&catalog, &pages, root.get::<Dict<'_>>(b"First"), 0, &mut seen)
}

fn walk(catalog: &Dict<'_>, pages: &[u32], first: Option<Dict<'_>>, depth: usize, seen: &mut usize) -> Vec<OutlineItem> {
    let mut out = vec![];
    let mut cur = first;
    while let Some(d) = cur {
        *seen += 1;
        if *seen > 5000 || depth > 32 {
            break;
        }
        let title = d.get::<hayro::hayro_interpret::hayro_syntax::object::String<'_>>(b"Title").map(|s| text_string(s.as_bytes())).unwrap_or_default();
        let target = d.get::<Object<'_>>(b"Dest").or_else(|| d.get::<Dict<'_>>(b"A").and_then(|a| a.get::<Object<'_>>(b"D")));
        let page = target.and_then(|t| dest_page(catalog, pages, t, 0));
        let children = walk(catalog, pages, d.get::<Dict<'_>>(b"First"), depth + 1, seen);
        out.push(OutlineItem { title: title.trim().to_string(), page, children });
        cur = d.get::<Dict<'_>>(b"Next");
    }
    out
}

/// The page a destination goes to: an array starting with the page, a
/// named destination, or a dictionary holding one (`D`).
fn dest_page(catalog: &Dict<'_>, pages: &[u32], dest: Object<'_>, depth: usize) -> Option<usize> {
    if depth > 4 {
        return None;
    }
    match dest {
        Object::Array(a) => match a.raw_iter().next()? {
            MaybeRef::Ref(r) => pages.iter().position(|p| *p == r.obj_number),
            MaybeRef::NotRef(Object::Number(n)) => Some(n.as_f64() as usize),
            _ => None,
        },
        Object::Dict(d) => dest_page(catalog, pages, d.get::<Object<'_>>(b"D")?, depth + 1),
        Object::Name(n) => named(catalog, &n).and_then(|o| dest_page(catalog, pages, o, depth + 1)),
        Object::String(s) => named(catalog, s.as_bytes()).and_then(|o| dest_page(catalog, pages, o, depth + 1)),
        _ => None,
    }
}

/// A named destination: in the catalog's `Dests`, or its `Names` tree.
fn named<'a>(catalog: &Dict<'a>, name: &[u8]) -> Option<Object<'a>> {
    if let Some(d) = catalog.get::<Dict<'_>>(b"Dests")
        && let Some(o) = d.get::<Object<'_>>(name)
    {
        return Some(o);
    }
    let tree = catalog.get::<Dict<'_>>(b"Names")?.get::<Dict<'_>>(b"Dests")?;
    lookup(&tree, name, 0)
}

fn lookup<'a>(node: &Dict<'a>, name: &[u8], depth: usize) -> Option<Object<'a>> {
    if depth > 16 {
        return None;
    }
    if let Some(Object::Array(a)) = node.get::<Object<'_>>(b"Names") {
        let items: Vec<Object<'_>> = a.iter::<Object<'_>>().collect();
        for pair in items.chunks(2) {
            if let [Object::String(k), v] = pair
                && k.as_bytes() == name
            {
                return Some(v.clone());
            }
        }
    }
    if let Some(Object::Array(kids)) = node.get::<Object<'_>>(b"Kids") {
        for k in kids.iter::<Dict<'_>>() {
            if let Some(o) = lookup(&k, name, depth + 1) {
                return Some(o);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A two-page PDF with text and a table of contents.
    pub fn sample() -> Vec<u8> {
        let c1 = "BT /F1 20 Tf 40 300 Td (Hello Basalt) Tj 0 -30 Td (Second line) Tj ET";
        let c2 = "BT /F1 20 Tf 40 300 Td (Caf\\351 menu) Tj ET";
        let objs = [
            "<< /Type /Catalog /Pages 2 0 R /Outlines 8 0 R >>".to_string(),
            "<< /Type /Pages /Kids [3 0 R 5 0 R] /Count 2 >>".to_string(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 400] /Contents 4 0 R /Resources << /Font << /F1 7 0 R >> >> >>".to_string(),
            format!("<< /Length {} >>\nstream\n{c1}\nendstream", c1.len()),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 400] /Contents 6 0 R /Resources << /Font << /F1 7 0 R >> >> >>".to_string(),
            format!("<< /Length {} >>\nstream\n{c2}\nendstream", c2.len()),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".to_string(),
            "<< /Type /Outlines /First 9 0 R /Last 10 0 R /Count 2 >>".to_string(),
            "<< /Title (Introduction) /Parent 8 0 R /Next 10 0 R /Dest [3 0 R /Fit] >>".to_string(),
            "<< /Title <FEFF004D0065006E0075> /Parent 8 0 R /Prev 9 0 R /A << /S /GoTo /D [5 0 R /XYZ 0 400 0] >> >>".to_string(),
        ];
        let mut out = String::from("%PDF-1.4\n");
        let mut offs = vec![];
        for (i, o) in objs.iter().enumerate() {
            offs.push(out.len());
            out += &format!("{} 0 obj\n{o}\nendobj\n", i + 1);
        }
        let x = out.len();
        out += &format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1);
        for o in offs {
            out += &format!("{o:010} 00000 n \n");
        }
        out += &format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{x}\n%%EOF\n", objs.len() + 1);
        // "\351" is é in the content stream; the rest is ASCII.
        out.into_bytes()
    }

    #[test]
    fn text_and_positions() {
        let pdf = open(sample(), "").unwrap();
        let runs = page_text(&pdf, 0);
        let (s, map) = page_string(&runs);
        let s: String = s.into_iter().collect();
        assert_eq!(s, "Hello Basalt\nSecond line");
        assert_eq!(map.iter().filter(|m| m.is_none()).count(), 1);
        // The first line is above the second, near the top of the page
        // (300 of 400 points up is 100 down).
        let first = runs[0].boxes[0];
        assert!((first[3] - 100.0).abs() < 8.0, "{first:?}");
        assert!(runs[1].boxes[0][1] > first[1]);
        // Characters go left to right.
        assert!(runs[0].boxes[1][0] > runs[0].boxes[0][0]);
        let (s2, _) = page_string(&page_text(&pdf, 1));
        assert_eq!(s2.into_iter().collect::<String>(), "Café menu");
    }

    #[test]
    fn finding_text() {
        let t: Vec<char> = "Café menu, cafe CAFÉ cafeteria".chars().collect();
        assert_eq!(find(&t, "cafe", false, false).len(), 4);
        assert_eq!(find(&t, "café", true, false), vec![(0, 4), (16, 20)]);
        assert_eq!(find(&t, "cafe", false, true).len(), 3);
        assert!(find(&t, "", false, false).is_empty());
    }

    #[test]
    fn table_of_contents() {
        let pdf = open(sample(), "").unwrap();
        let o = outline(&pdf);
        assert_eq!(o.iter().map(|i| (i.title.as_str(), i.page)).collect::<Vec<_>>(), vec![("Introduction", Some(0)), ("Menu", Some(1))]);
    }

    #[test]
    fn passwords() {
        let bytes = include_bytes!("../testdata/locked.pdf").to_vec();
        assert_eq!(open(bytes.clone(), "").err(), Some(OpenError::Password));
        assert_eq!(open(bytes.clone(), "wrong").err(), Some(OpenError::Password));
        let pdf = open(bytes, "secret").unwrap();
        let (s, _) = page_string(&page_text(&pdf, 0));
        assert_eq!(s.into_iter().collect::<String>(), "Locked text");
    }
}
