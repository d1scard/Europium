//! Painting typeset math (see `europium::math`) with egui.

use super::theme::Palette;
use europium::math::{self, Font, Item, MathBox};
use egui::{Color32, FontFamily, FontId, Painter, Pos2, Stroke, Ui};

fn family(f: Font) -> FontFamily {
    FontFamily::Name(
        match f {
            Font::Italic => "math-italic",
            Font::Roman => "math",
            Font::Bold => "math-bold",
            Font::BoldItalic => "math-bolditalic",
            Font::Error => "math",
        }
        .into(),
    )
}

struct Measurer<'a>(&'a Painter);

impl math::Measure for Measurer<'_> {
    fn width(&self, text: &str, size: f32, font: Font) -> f32 {
        self.0.layout_no_wrap(text.to_string(), FontId::new(size, family(font)), Color32::WHITE).size().x
    }
}

/// Math is set a little larger than the surrounding text, like the
/// original's renderer.
pub const SCALE: f32 = 1.1;

pub fn layout(painter: &Painter, tex: &str, display: bool, size: f32) -> MathBox {
    math::layout(tex, display, size * SCALE, &Measurer(painter))
}

/// Paint `b` with its baseline origin at `at`.
pub fn paint(painter: &Painter, at: Pos2, b: &MathBox, color: Color32) {
    let col = |c: Option<[u8; 3]>| match c {
        // Phantoms are laid out but not drawn.
        Some([1, 2, 3]) => Color32::TRANSPARENT,
        Some([r, g, b]) => Color32::from_rgb(r, g, b),
        None => color,
    };
    for it in &b.items {
        match it {
            Item::Glyph { x, y, text, size, font, color: c } => {
                let galley = painter.layout_no_wrap(text.clone(), FontId::new(*size, family(*font)), col(*c));
                let base = galley.rows.first().and_then(|r| r.row.glyphs.first().map(|g| r.pos.y + g.pos.y)).unwrap_or(size * 0.8);
                painter.galley(Pos2::new(at.x + x, at.y + y - base), galley, col(*c));
            }
            Item::Rule { x, y, w, h, color: c } => {
                painter.rect_filled(egui::Rect::from_min_size(Pos2::new(at.x + x, at.y + y), egui::vec2(*w, *h)), 0.0, col(*c));
            }
            Item::Path { pts, width, color: c } => {
                let pts: Vec<Pos2> = pts.iter().map(|(x, y)| Pos2::new(at.x + x, at.y + y)).collect();
                painter.add(egui::Shape::line(pts, Stroke::new(*width, col(*c))));
            }
        }
    }
}

/// A `$$…$$` block: centred, scrolling sideways when wider than the
/// column, with its `\tag` at the right.
pub fn block(ui: &mut Ui, tex: &str, size: f32, p: &Palette) -> egui::Response {
    let b = layout(ui.painter(), tex.trim(), true, size);
    let pad = size * 0.5;
    let h = b.asc + b.desc + 2.0 * pad;
    let avail = ui.available_width();
    let draw = |ui: &mut Ui, width: f32| {
        let (rect, resp) = ui.allocate_exact_size(egui::vec2(width, h), egui::Sense::hover());
        let x = rect.left() + ((width - b.w) / 2.0).max(0.0);
        paint(ui.painter(), Pos2::new(x, rect.top() + pad + b.asc), &b, p.text_normal);
        if let Some(t) = &b.tag {
            let g = ui.painter().layout_no_wrap(format!("({t})"), FontId::new(size * SCALE, family(Font::Roman)), p.text_normal);
            let gh = g.size().y;
            ui.painter().galley(Pos2::new(rect.right() - g.size().x, rect.top() + pad + b.asc - gh * 0.75), g, p.text_normal);
        }
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, tex.trim()));
        resp
    };
    if b.w + if b.tag.is_some() { 4.0 * size } else { 0.0 } <= avail {
        draw(ui, avail)
    } else {
        egui::ScrollArea::horizontal().id_salt(("math", tex.len(), tex.chars().take(32).collect::<String>())).show(ui, |ui| draw(ui, b.w + 4.0 * size)).inner
    }
}
