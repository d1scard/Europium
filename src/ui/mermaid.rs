//! Painting Mermaid diagrams (see `europium::mermaid`) in the theme's
//! diagram colours.

use super::theme::{self, Palette};
use europium::mermaid::{self, Diagram, Fill, Prim};
use egui::{Color32, Pos2, Stroke, Ui};

struct Measurer<'a>(&'a egui::Painter);

impl mermaid::Measure for Measurer<'_> {
    fn text(&self, s: &str, size: f32, _bold: bool) -> (f32, f32) {
        let g = self.0.layout_no_wrap(s.to_string(), theme::text(size), Color32::WHITE);
        (g.size().x, g.size().y)
    }
}

/// Diagrams are cached by source and size, so layout runs once.
type Cache = std::collections::HashMap<(String, u32), Result<std::sync::Arc<Diagram>, String>>;

fn diagram(ui: &Ui, src: &str, size: f32) -> Result<std::sync::Arc<Diagram>, String> {
    let id = egui::Id::unique("mermaid-cache");
    let key = (src.to_string(), size.to_bits());
    if let Some(d) = ui.data(|d| d.get_temp::<std::sync::Arc<Cache>>(id)).and_then(|c| c.get(&key).cloned()) {
        return d;
    }
    let d = mermaid::render(src, size, &Measurer(ui.painter())).map(std::sync::Arc::new);
    ui.data_mut(|m| {
        let mut c: Cache = m.get_temp::<std::sync::Arc<Cache>>(id).map(|a| (*a).clone()).unwrap_or_default();
        if c.len() > 64 {
            c.clear();
        }
        c.insert(key, d.clone());
        m.insert_temp(id, std::sync::Arc::new(c));
    });
    d
}

/// Show a diagram, or `Err` with the reason it cannot be drawn.
pub fn show(ui: &mut Ui, src: &str, size: f32, p: &Palette) -> Result<(), String> {
    let d = diagram(ui, src, size)?;
    let avail = ui.available_width();
    let scale = (avail / d.w).min(1.0);
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(avail, d.h * scale), egui::Sense::hover());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, "Diagram"));
    let o = Pos2::new(rect.left() + (avail - d.w * scale) / 2.0, rect.top());
    let pt = |x: f32, y: f32| Pos2::new(o.x + x * scale, o.y + y * scale);
    let painter = ui.painter_at(rect.expand(2.0));
    let fill = |f: Fill| match f {
        Fill::None => Color32::TRANSPARENT,
        Fill::Surface => p.bg_secondary,
        Fill::SurfaceAlt => p.bg_primary_alt.gamma_multiply(0.5),
        Fill::Line => p.text_normal,
        Fill::Background => p.bg_primary,
    };
    let border = Stroke::new(1.0, p.border_hover);
    for prim in &d.prims {
        match prim {
            Prim::Rect { x, y, w, h, r, fill: f, stroke } => {
                let rr = egui::Rect::from_min_max(pt(*x, *y), pt(x + w, y + h));
                painter.rect_filled(rr, r * scale, fill(*f));
                if *stroke {
                    painter.rect_stroke(rr, r * scale, border, egui::StrokeKind::Inside);
                }
            }
            Prim::Poly { pts, fill: f, stroke } => {
                let pts: Vec<Pos2> = pts.iter().map(|(x, y)| pt(*x, *y)).collect();
                painter.add(egui::Shape::convex_polygon(pts, fill(*f), if *stroke { border } else { Stroke::NONE }));
            }
            Prim::Line { pts, width, dashed } => {
                let pts: Vec<Pos2> = pts.iter().map(|(x, y)| pt(*x, *y)).collect();
                let st = Stroke::new(width * scale.max(0.5), p.text_normal);
                if *dashed {
                    painter.extend(egui::Shape::dashed_line(&pts, st, 3.0 * scale.max(0.5), 3.0 * scale.max(0.5)));
                } else {
                    painter.add(egui::Shape::line(pts, st));
                }
            }
            Prim::Text { x, y, text, size: s, bold, muted, left } => {
                let color = if *muted { p.text_muted } else { p.text_normal };
                let font = if *bold { theme::weight(ui, "bold", s * scale) } else { theme::text(s * scale) };
                let mut job = egui::text::LayoutJob::simple(text.clone(), font, color, f32::INFINITY);
                job.halign = if *left { egui::Align::LEFT } else { egui::Align::Center };
                let g = painter.layout_job(job);
                let at = pt(*x, *y) - egui::vec2(0.0, g.size().y / 2.0);
                painter.galley(at, g, color);
            }
        }
    }
    Ok(())
}
