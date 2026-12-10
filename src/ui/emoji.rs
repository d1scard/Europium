//! Emoji in color. egui asks for each character it lays out; the emoji among
//! them are drawn from the pictures of an emoji font, as one picture however
//! many characters they take (👩‍🚀, 🇺🇦).
//!
//! macOS has Apple's. Elsewhere it's the emoji font set up on the system, if
//! its emoji are pictures, and else Noto's, which comes with Europium.

use egui::{Color32, ColorImage, FontPriority, GlyphBitmap, GlyphRasterizer, GlyphRasterizerRequest, RasterizedGlyph, vec2};
use image::RgbaImage;
use skrifa::bitmap::{BitmapData, BitmapGlyph, BitmapStrikes, Origin};
use skrifa::instance::{LocationRef, Size};
use skrifa::{GlyphId, MetadataProvider};
use std::borrow::Cow;
use std::sync::{Arc, OnceLock};

const NOTO: &[u8] = include_bytes!("../../assets/emoji/NotoColorEmoji.ttf");

struct EmojiFont {
    data: Cow<'static, [u8]>,
    index: u32,
    shaper: harfrust::Font,
}

/// A cluster's picture, at its size in the font.
struct Picture {
    image: RgbaImage,
    /// From the start of the baseline to the top left, in ems (down is more).
    offset: egui::Vec2,
    /// In ems.
    size: egui::Vec2,
    advance: f32,
}

impl EmojiFont {
    fn new(data: Cow<'static, [u8]>, index: u32) -> Option<Self> {
        let font = skrifa::FontRef::from_index(&data, index).ok()?;
        if BitmapStrikes::new(&font).is_empty() {
            return None;
        }
        let blob: Arc<dyn AsRef<[u8]> + Send + Sync> = match &data {
            Cow::Borrowed(b) => Arc::new(*b),
            Cow::Owned(v) => Arc::new(v.clone()),
        };
        let shaper = harfrust::Font::new(harfrust::font::Blob::from(blob), index)?;
        Some(EmojiFont { data, index, shaper })
    }

    /// The emoji font of the system, when one is set up.
    fn system() -> Option<Self> {
        if cfg!(test) {
            return None;
        }
        if cfg!(target_os = "macos") {
            return Self::new(std::fs::read("/System/Library/Fonts/Apple Color Emoji.ttc").ok()?.into(), 0);
        }
        if cfg!(windows) {
            return None;
        }
        let out = std::process::Command::new("fc-match").args(["-f", "%{color}\n%{index}\n%{file}", "emoji"]).output().ok()?;
        let out = String::from_utf8(out.stdout).ok()?;
        let mut parts = out.splitn(3, '\n');
        let (color, index, file) = (parts.next()?, parts.next()?, parts.next()?);
        if color != "True" {
            return None;
        }
        Self::new(std::fs::read(file.trim()).ok()?.into(), index.parse().ok()?)
    }

    fn get() -> Option<&'static Self> {
        static FONT: OnceLock<Option<EmojiFont>> = OnceLock::new();
        FONT.get_or_init(|| Self::system().or_else(|| Self::new(NOTO.into(), 0))).as_ref()
    }

    /// Noto's, for what the system's font lacks.
    fn fallback() -> Option<&'static Self> {
        static FONT: OnceLock<Option<EmojiFont>> = OnceLock::new();
        FONT.get_or_init(|| Self::new(NOTO.into(), 0)).as_ref()
    }

    fn glyphs(&self, cluster: &str) -> Option<Vec<GlyphId>> {
        let mut buffer = harfrust::Buffer::new();
        buffer.push_str(cluster);
        buffer.guess_segment_properties();
        harfrust::shape(&harfrust::ShaperFont::new(&self.shaper), &mut buffer, harfrust::ShapeOptions::new()).ok()?;
        let ids: Vec<GlyphId> = buffer.glyph_infos().iter().map(|g| GlyphId::new(g.glyph_id)).collect();
        // (0 is for what the font lacks.)
        (!ids.iter().any(|g| g.to_u32() == 0)).then_some(ids)
    }

    /// The picture of a cluster, from the strike best for `px` to an em.
    fn picture(&self, cluster: &str, px: f32) -> Option<Picture> {
        let font = skrifa::FontRef::from_index(&self.data, self.index).ok()?;
        let strikes = BitmapStrikes::new(&font);
        let metrics = font.glyph_metrics(Size::new(1.0), LocationRef::default());
        let parts: Vec<Picture> = self
            .glyphs(cluster)?
            .into_iter()
            // (What joins emoji has a glyph, but no picture.)
            .filter_map(|id| part(&strikes.glyph_for_size(Size::new(px), id)?, metrics.advance_width(id)))
            .collect();
        side_by_side(parts)
    }
}

fn part(g: &BitmapGlyph, advance: Option<f32>) -> Option<Picture> {
    let image = match g.data {
        BitmapData::Png(png) => image::load_from_memory_with_format(png, image::ImageFormat::Png).ok()?.into_rgba8(),
        _ => return None,
    };
    let (w, h) = (image.width() as f32, image.height() as f32);
    let top = match g.placement_origin {
        Origin::TopLeft => -g.inner_bearing_y,
        Origin::BottomLeft => -g.inner_bearing_y - h,
    };
    Some(Picture {
        image,
        offset: vec2(g.inner_bearing_x / g.ppem_x, top / g.ppem_y),
        size: vec2(w / g.ppem_x, h / g.ppem_y),
        advance: advance.or(g.advance.map(|a| a / g.ppem_x)).unwrap_or(w / g.ppem_x),
    })
}

/// What the font has no one picture of is shown as its parts, in a row.
fn side_by_side(mut parts: Vec<Picture>) -> Option<Picture> {
    if parts.len() < 2 {
        return parts.pop();
    }
    let first = &parts[0];
    let (scale, offset, h) = (first.image.width() as f32 / first.size.x, first.offset, first.image.height());
    let advance: f32 = parts.iter().map(|p| p.advance).sum();
    let mut image = RgbaImage::new((advance * scale).ceil().max(1.0) as u32, h);
    let mut x = 0.0;
    for p in &parts {
        image::imageops::overlay(&mut image, &p.image, (x * scale) as i64, 0);
        x += p.advance;
    }
    let size = vec2(image.width() as f32 / scale, h as f32 / scale);
    Some(Picture { image, offset, size, advance })
}

fn find(cluster: &str, px: f32) -> Option<Picture> {
    EmojiFont::get()?.picture(cluster, px).or_else(|| EmojiFont::fallback()?.picture(cluster, px))
}

/// The emoji as a PNG (for PDFs), with where it goes: from the start of the
/// baseline, for text of size 1.
pub fn png(cluster: &str) -> Option<(Vec<u8>, egui::Rect)> {
    let p = find(cluster, 160.0)?;
    let mut out = std::io::Cursor::new(vec![]);
    p.image.write_to(&mut out, image::ImageFormat::Png).ok()?;
    Some((out.into_inner(), egui::Rect::from_min_size(p.offset.to_pos2(), p.size)))
}

/// Scaled with its colors multiplied by their opacity, so that those of
/// clear pixels don't show at the edges.
fn scaled(image: &RgbaImage, w: u32, h: u32) -> ColorImage {
    let mut src = image::Rgba32FImage::new(image.width(), image.height());
    for (to, from) in src.pixels_mut().zip(image.pixels()) {
        let a = from[3] as f32 / 255.0;
        let c = |i: usize| from[i] as f32 / 255.0 * a;
        *to = image::Rgba([c(0), c(1), c(2), a]);
    }
    let out = image::imageops::resize(&src, w, h, image::imageops::FilterType::CatmullRom);
    let pixels = out.pixels().map(|p| {
        let a = (p[3] * 255.0).round().clamp(0.0, 255.0);
        let c = |v: f32| (v * 255.0).round().clamp(0.0, a) as u8;
        Color32::from_rgba_premultiplied(c(p[0]), c(p[1]), c(p[2]), a as u8)
    });
    ColorImage::new([w as usize, h as usize], pixels.collect())
}

fn rasterize(r: &GlyphRasterizerRequest) -> Option<RasterizedGlyph> {
    if !egui::has_emoji_presentation(r.cluster) {
        return None;
    }
    let px = r.font_size_px;
    let p = find(r.cluster, px)?;
    let most = egui::MAX_GLYPH_SIZE as f32;
    let side = |v: f32| (v * px).round().clamp(1.0, most) as u32;
    Some(RasterizedGlyph {
        bitmap: GlyphBitmap { image: scaled(&p.image, side(p.size.x), side(p.size.y)), offset_px: (p.offset * px).round(), is_color: true },
        advance_px: p.advance * px,
    })
}

pub fn install(ctx: &egui::Context) {
    ctx.add_glyph_rasterizer(GlyphRasterizer::new("europium emoji", rasterize).with_priority(FontPriority::Highest));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_kind_of_emoji_is_one_picture() {
        let noto = EmojiFont::new(NOTO.into(), 0).unwrap();
        let one = noto.picture("😀", 16.0).unwrap().advance;
        // Half-deleted.
        assert!(noto.picture("👩\u{200d}", 16.0).is_some());
        for e in ["❤\u{fe0f}", "👍🏽", "👩\u{200d}🚀", "👨\u{200d}👩\u{200d}👧\u{200d}👦", "🇺🇦", "1\u{fe0f}\u{20e3}", "🏴\u{e0067}\u{e0062}\u{e0065}\u{e006e}\u{e0067}\u{e007f}"] {
            let p = noto.picture(e, 16.0).unwrap_or_else(|| panic!("{e}"));
            assert!((p.advance - one).abs() < 0.01, "{e}: {} {one}", p.advance);
            assert!(p.image.pixels().any(|c| c[3] > 0), "{e}");
        }
    }

    #[test]
    fn text_is_left_alone() {
        let ask = |cluster| rasterize(&GlyphRasterizerRequest { cluster, family: &egui::FontFamily::Proportional, font_size_px: 16.0, subpixel_offset_px: 0.0 });
        for t in ["a", "1", "#", "©", "★", "→", "é", "中"] {
            assert!(ask(t).is_none(), "{t}");
        }
        let g = ask("😀").unwrap();
        assert!(g.bitmap.is_color);
        assert!(g.bitmap.image.pixels().iter().any(|c| c.a() == 255 && c.r() > 200 && c.b() < 100), "yellow");
        // As tall as a line of text, and on its baseline.
        assert!((16..=22).contains(&g.bitmap.image.height()), "{}", g.bitmap.image.height());
        assert!(g.bitmap.offset_px.y < -12.0 && g.bitmap.offset_px.y > -18.0, "{}", g.bitmap.offset_px.y);
    }
}
