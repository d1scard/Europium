//! Spellcheck in the editor: the dictionary loads in the background the
//! first time it is needed; misspelled words get a wavy red underline and
//! context-menu suggestions.

use super::theme::{self, Palette};
use europium::spell::Speller;
use egui::text::CCursor;
use egui::{Stroke, Ui};
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::ops::Range;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

enum Load {
    Loading,
    Ready(Box<Speller>),
    Failed,
}

fn slot() -> &'static Mutex<Option<Load>> {
    static S: OnceLock<Mutex<Option<Load>>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(None))
}

/// The system language as a dictionary name (`en_US`).
fn language() -> String {
    std::env::var("LC_MESSAGES")
        .ok()
        .filter(|s| !s.is_empty())
        .or_else(|| std::env::var("LANG").ok())
        .map(|l| l.split(['.', '@']).next().unwrap_or("").to_string())
        .filter(|l| !l.is_empty() && l != "C" && l != "POSIX")
        .unwrap_or_else(|| "en_US".into())
}

/// Run `f` with the speller, starting to load it if needed.
pub fn with<R>(ctx: &egui::Context, custom: &std::path::Path, f: impl FnOnce(&mut Speller) -> R) -> Option<R> {
    let mut g = slot().lock().ok()?;
    match g.as_mut() {
        Some(Load::Ready(s)) => Some(f(s)),
        Some(_) => None,
        None => {
            *g = Some(Load::Loading);
            let ctx = ctx.clone();
            let custom = custom.to_path_buf();
            std::thread::spawn(move || {
                let s = Speller::load(&language(), Some(custom));
                if let Ok(mut g) = slot().lock() {
                    *g = Some(s.map_or(Load::Failed, |s| Load::Ready(Box::new(s))));
                }
                ctx.request_repaint();
            });
            None
        }
    }
}

/// Misspelled words of one note.
type Ranges = Arc<Vec<Range<usize>>>;

/// Misspelled ranges per note, kept until its text changes (by hash).
#[derive(Default)]
pub struct Cache {
    notes: HashMap<String, (u64, Ranges)>,
}

fn hash(t: &str) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    t.hash(&mut h);
    h.finish()
}

impl Cache {
    pub fn misspelled(&mut self, ctx: &egui::Context, custom: &std::path::Path, path: &str, text: &str) -> Ranges {
        let h = hash(text);
        if let Some((k, v)) = self.notes.get(path)
            && *k == h
        {
            return v.clone();
        }
        match with(ctx, custom, |s| s.misspelled(text)) {
            Some(v) => {
                let v = Arc::new(v);
                self.notes.insert(path.to_string(), (h, v.clone()));
                v
            }
            None => Arc::new(vec![]),
        }
    }

    /// After "Add to dictionary".
    pub fn clear(&mut self) {
        self.notes.clear();
    }
}

/// Where user-added words are kept.
pub fn custom_file(config_home: &std::path::Path) -> PathBuf {
    config_home.join("dictionary.txt")
}

/// Wavy underlines under misspelled words (not the one being typed, nor
/// folded text).
pub fn paint(ui: &Ui, p: &Palette, text: &str, bad: &[Range<usize>], hidden: &[Range<usize>], cursor: Option<usize>, out: &egui::text_edit::TextEditOutput) {
    let clip = ui.clip_rect();
    let color = theme::named_color(p, "red");
    let off = out.galley_pos.to_vec2();
    for r in bad {
        if cursor == Some(r.end) || hidden.iter().any(|h| h.start < r.start && r.start <= h.end) {
            continue;
        }
        let a = out.galley.pos_from_cursor(CCursor::new(text[..r.start].chars().count())).translate(off);
        let b = out.galley.pos_from_cursor(CCursor::new(text[..r.end].chars().count())).translate(off);
        if a.bottom() < clip.top() || a.top() > clip.bottom() {
            continue;
        }
        if (a.top() - b.top()).abs() < 1.0 {
            wavy(ui, a.left(), b.left(), a.bottom() - 1.0, color);
        } else {
            // Wrapped: to the end of the first row, then from the start of the next.
            wavy(ui, a.left(), out.galley_pos.x + out.galley.size().x, a.bottom() - 1.0, color);
            wavy(ui, out.galley_pos.x, b.left(), b.bottom() - 1.0, color);
        }
    }
}

fn wavy(ui: &Ui, x0: f32, x1: f32, y: f32, color: egui::Color32) {
    if x1 - x0 < 2.0 {
        return;
    }
    let mut pts = vec![];
    let mut x = x0;
    let mut up = false;
    while x <= x1 {
        pts.push(egui::pos2(x, if up { y - 1.5 } else { y + 0.5 }));
        x += 2.0;
        up = !up;
    }
    ui.painter().add(egui::Shape::line(pts, Stroke::new(1.0, color)));
}
