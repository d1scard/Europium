//! Colors and sizes, taken from the original's default theme variables
//! (`.theme-dark` / `.theme-light` base colors, accent `hsl(258, 88%, 66%)`).

use egui::{Color32, CornerRadius, FontFamily, FontId, Stroke, Visuals};

#[derive(Clone, Copy)]
pub struct Palette {
    pub dark: bool,
    pub bg_primary: Color32,
    pub bg_primary_alt: Color32,
    pub bg_secondary: Color32,
    pub bg_secondary_alt: Color32,
    pub border: Color32,
    pub border_hover: Color32,
    pub hover: Color32,
    /// `--background-modifier-active-hover` (accent at 10%).
    pub active_hover: Color32,
    /// `--icon-color`.
    pub icon: Color32,
    /// `--nav-indentation-guide-color`.
    pub guide: Color32,
    pub text_normal: Color32,
    pub text_muted: Color32,
    pub text_faint: Color32,
    pub accent: Color32,
    pub text_accent: Color32,
    pub form_field: Color32,
    pub code_bg: Color32,
    pub highlight: Color32,
    pub tag_bg: Color32,
    pub unresolved: Color32,
    pub red: Color32,
}

const fn hex(c: u32) -> Color32 {
    Color32::from_rgb((c >> 16) as u8, (c >> 8) as u8, c as u8)
}

/// Hue (degrees), saturation and lightness (0..1) of a color.
pub fn hsl_of(c: Color32) -> (f32, f32, f32) {
    to_hsl(c)
}

fn to_hsl(c: Color32) -> (f32, f32, f32) {
    let (r, g, b) = (c.r() as f32 / 255.0, c.g() as f32 / 255.0, c.b() as f32 / 255.0);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let l = (max + min) / 2.0;
    if max == min {
        return (0.0, 0.0, l);
    }
    let d = max - min;
    let s = if l > 0.5 { d / (2.0 - max - min) } else { d / (max + min) };
    let h = if max == r {
        (g - b) / d + if g < b { 6.0 } else { 0.0 }
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    (h * 60.0, s, l)
}

fn from_hsl(h: f32, s: f32, l: f32) -> Color32 {
    let (s, l) = (s.clamp(0.0, 1.0), l.clamp(0.0, 1.0));
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let hp = h.rem_euclid(360.0) / 60.0;
    let x = c * (1.0 - (hp % 2.0 - 1.0).abs());
    let (r, g, b) = match hp as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = l - c / 2.0;
    let f = |v: f32| ((v + m) * 255.0).round().clamp(0.0, 255.0) as u8;
    Color32::from_rgb(f(r), f(g), f(b))
}

impl Palette {
    /// Apply a custom accent the way the original derives its accent
    /// variables (`--text-accent` is the accent shifted -3deg, x1.02
    /// saturation, x1.15 lightness in the dark theme).
    pub fn with_accent(mut self, accent: Color32) -> Self {
        let (h, s, l) = to_hsl(accent);
        self.accent = accent;
        self.text_accent = if self.dark { from_hsl(h - 3.0, s * 1.02, l * 1.15) } else { accent };
        self.active_hover = Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 26);
        self
    }

    /// Apply a community theme: every color the theme changes (compared
    /// with the app defaults under the same accent) replaces ours.
    pub fn with_theme(mut self, theme: &europium::themecss::Vars, base: &europium::themecss::Vars) -> Self {
        use europium::themecss::Scheme;
        let scheme = if self.dark { Scheme::Dark } else { Scheme::Light };
        let pick = |k: &str| -> Option<Color32> {
            let t = theme.color(k, scheme)?;
            (base.color(k, scheme) != Some(t)).then(|| Color32::from_rgba_unmultiplied(t[0], t[1], t[2], t[3]))
        };
        let fields: [(&str, &mut Color32); 21] = [
            ("--background-primary", &mut self.bg_primary),
            ("--background-primary-alt", &mut self.bg_primary_alt),
            ("--background-secondary", &mut self.bg_secondary),
            ("--background-secondary-alt", &mut self.bg_secondary_alt),
            ("--background-modifier-border", &mut self.border),
            ("--background-modifier-border-hover", &mut self.border_hover),
            ("--background-modifier-hover", &mut self.hover),
            ("--background-modifier-active-hover", &mut self.active_hover),
            ("--icon-color", &mut self.icon),
            ("--nav-indentation-guide-color", &mut self.guide),
            ("--text-normal", &mut self.text_normal),
            ("--text-muted", &mut self.text_muted),
            ("--text-faint", &mut self.text_faint),
            ("--interactive-accent", &mut self.accent),
            ("--text-accent", &mut self.text_accent),
            ("--background-modifier-form-field", &mut self.form_field),
            ("--code-background", &mut self.code_bg),
            ("--text-highlight-bg", &mut self.highlight),
            ("--tag-background", &mut self.tag_bg),
            ("--link-unresolved-color", &mut self.unresolved),
            ("--text-error", &mut self.red),
        ];
        for (k, f) in fields {
            if let Some(c) = pick(k) {
                *f = c;
            }
        }
        if pick("--link-unresolved-color").is_none() && pick("--text-accent").is_some() {
            let a = self.text_accent;
            self.unresolved = Color32::from_rgba_unmultiplied(a.r(), a.g(), a.b(), 170);
        }
        self
    }

    pub fn dark() -> Self {
        Palette {
            dark: true,
            bg_primary: hex(0x1C1C1C),
            bg_primary_alt: hex(0x232323),
            bg_secondary: hex(0x282828),
            bg_secondary_alt: hex(0x333333),
            border: hex(0x333333),
            border_hover: hex(0x3f3f3f),
            hover: Color32::from_rgba_unmultiplied(255, 255, 255, 17),
            active_hover: Color32::from_rgba_unmultiplied(138, 92, 245, 26),
            icon: hex(0xb3b3b3),
            guide: Color32::from_rgba_unmultiplied(255, 255, 255, 31),
            text_normal: hex(0xdadada),
            text_muted: hex(0xb3b3b3),
            text_faint: hex(0x666666),
            accent: hex(0x8a5cf5),
            text_accent: hex(0xa68af9),
            form_field: hex(0x2e2e2e),
            code_bg: hex(0x232323),
            highlight: Color32::from_rgba_unmultiplied(225, 225, 115, 77),
            tag_bg: Color32::from_rgba_unmultiplied(138, 92, 245, 38),
            unresolved: Color32::from_rgba_unmultiplied(166, 138, 249, 170),
            red: hex(0xfb464c),
        }
    }

    pub fn light() -> Self {
        Palette {
            dark: false,
            bg_primary: hex(0xffffff),
            bg_primary_alt: hex(0xfafafa),
            bg_secondary: hex(0xf6f6f6),
            bg_secondary_alt: hex(0xfcfcfc),
            border: hex(0xe4e4e4),
            border_hover: hex(0xdadada),
            hover: Color32::from_rgba_unmultiplied(0, 0, 0, 17),
            active_hover: Color32::from_rgba_unmultiplied(138, 92, 245, 26),
            icon: hex(0x5c5c5c),
            guide: Color32::from_rgba_unmultiplied(0, 0, 0, 31),
            text_normal: hex(0x222222),
            text_muted: hex(0x5c5c5c),
            text_faint: hex(0xababab),
            accent: hex(0x8a5cf5),
            text_accent: hex(0x8a5cf5),
            form_field: hex(0xffffff),
            code_bg: hex(0xfafafa),
            highlight: Color32::from_rgba_unmultiplied(225, 225, 115, 77),
            tag_bg: Color32::from_rgba_unmultiplied(138, 92, 245, 26),
            unresolved: Color32::from_rgba_unmultiplied(152, 115, 247, 170),
            red: hex(0xe93147),
        }
    }

    pub fn visuals(&self) -> Visuals {
        let mut v = if self.dark { Visuals::dark() } else { Visuals::light() };
        v.panel_fill = self.bg_secondary;
        v.window_fill = self.bg_primary;
        v.extreme_bg_color = self.form_field;
        v.faint_bg_color = self.bg_primary_alt;
        v.override_text_color = Some(self.text_normal);
        v.hyperlink_color = self.text_accent;
        v.selection.bg_fill = Color32::from_rgba_unmultiplied(self.accent.r(), self.accent.g(), self.accent.b(), if self.dark { 90 } else { 60 });
        v.selection.stroke = Stroke::new(1.0, self.text_accent);
        v.window_stroke = Stroke::new(1.0, self.border_hover);
        v.window_corner_radius = CornerRadius::same(10);
        v.menu_corner_radius = CornerRadius::same(8);
        v.text_cursor.stroke = Stroke::new(2.0, self.text_accent);
        let r = CornerRadius::same(4);
        for w in [&mut v.widgets.noninteractive, &mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
            w.corner_radius = r;
        }
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, self.border);
        v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, self.text_normal);
        // Buttons (`--interactive-normal`): base-30 on dark; white with a
        // border on light, where a plain fill would vanish into the page.
        v.widgets.inactive.weak_bg_fill = if self.dark { hex(0x333333) } else { hex(0xffffff) };
        v.widgets.inactive.bg_fill = if self.dark { self.bg_secondary_alt } else { hex(0xffffff) };
        v.widgets.inactive.bg_stroke = if self.dark { Stroke::NONE } else { Stroke::new(1.0, self.border_hover) };
        v.widgets.inactive.fg_stroke = Stroke::new(1.0, self.text_muted);
        v.widgets.hovered.weak_bg_fill = self.hover;
        v.widgets.hovered.bg_fill = self.border_hover;
        v.widgets.hovered.bg_stroke = Stroke::NONE;
        v.widgets.hovered.fg_stroke = Stroke::new(1.0, self.text_normal);
        v.widgets.active.weak_bg_fill = self.hover;
        v.widgets.active.bg_fill = self.accent;
        v.widgets.active.fg_stroke = Stroke::new(1.0, self.text_normal);
        v
    }
}

/// Heading font scale from the original (`--h1-size` ... `--h6-size`).
pub const HEADING_SCALE: [f32; 6] = [1.618, 1.462, 1.318, 1.188, 1.076, 1.0];

/// Readable line length (`--file-line-width: 700px`).
pub const FILE_LINE_WIDTH: f32 = 700.0;

pub const RIBBON_WIDTH: f32 = 44.0;
pub const HEADER_HEIGHT: f32 = 40.0;

pub fn body(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}

/// A named weight family ("medium", "bold") if the system provides it.
pub fn weight(ui: &egui::Ui, name: &str, size: f32) -> FontId {
    let f = FontFamily::Name(name.into());
    if ui.fonts(|fonts| fonts.families().contains(&f)) { FontId::new(size, f) } else { body(size) }
}

/// Note text (editor and reading view): the "Text font" setting, falling
/// back to the interface font.
pub fn text(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("text".into()))
}

/// A font's file, and which of the fonts in it.
type FontBytes = (Vec<u8>, u32);

/// The font for a pattern such as `Inter:style=Bold`, from fontconfig, which
/// Linux has.
fn font_file(pattern: &str) -> Option<FontBytes> {
    if !cfg!(target_os = "linux") {
        return system_font(pattern);
    }
    let Ok(out) = std::process::Command::new("fc-match").args(["-f", "%{file}", pattern]).output() else {
        return system_font(pattern);
    };
    let path = String::from_utf8(out.stdout).ok()?;
    let path = path.trim();
    if path.is_empty() || !(path.ends_with(".ttf") || path.ends_with(".otf")) {
        return None;
    }
    Some((std::fs::read(path).ok()?, 0))
}

/// The fonts of the system, however it keeps them.
fn with_system_fonts<T>(f: impl FnOnce(&mut fontique::Collection) -> T) -> T {
    static FONTS: std::sync::OnceLock<egui::mutex::Mutex<fontique::Collection>> = std::sync::OnceLock::new();
    f(&mut FONTS.get_or_init(|| egui::mutex::Mutex::new(fontique::Collection::new(Default::default()))).lock())
}

/// `font_file` without fontconfig: on Windows and macOS.
fn system_font(pattern: &str) -> Option<FontBytes> {
    use fontique::{FontStyle, FontWeight, FontWidth, GenericFamily};
    let (family, style) = pattern.split_once(':').unwrap_or((pattern, ""));
    let (known, generic): (&[&str], _) = match family {
        "sans-serif" => (if cfg!(windows) { &["Segoe UI"] } else { &["Helvetica Neue"] }, Some(GenericFamily::SansSerif)),
        "serif" => (if cfg!(windows) { &["Cambria"] } else { &["Times New Roman"] }, Some(GenericFamily::Serif)),
        "monospace" => (if cfg!(windows) { &["Consolas"] } else { &["Menlo"] }, Some(GenericFamily::Monospace)),
        _ => (&[], None),
    };
    let weight = if style.contains("Bold") {
        700.0
    } else if style.contains("medium") {
        500.0
    } else {
        400.0
    };
    let slant = if style.contains("Italic") { FontStyle::Italic } else { FontStyle::Normal };
    with_system_fonts(|fonts| {
        let family = match generic {
            None => fonts.family_by_name(family),
            Some(g) => known.iter().find_map(|n| fonts.family_by_name(n)).or_else(|| {
                let id = fonts.generic_families(g).next()?;
                fonts.family(id)
            }),
        }?;
        let font = family.match_font(FontWidth::NORMAL, slant, FontWeight::new(weight), true)?;
        Some((font.load(None)?.as_ref().to_vec(), font.index()))
    })
}

/// Whether the system has the family itself (not a substitute).
fn font_matches(family: &str) -> bool {
    let has = || with_system_fonts(|fonts| fonts.family_id(family).is_some());
    if !cfg!(target_os = "linux") {
        return has();
    }
    let Ok(out) = std::process::Command::new("fc-match").args(["-f", "%{family}", family]).output() else { return has() };
    String::from_utf8(out.stdout).is_ok_and(|f| f.split(',').any(|x| x.trim().eq_ignore_ascii_case(family)))
}

/// The names of the system's fonts.
pub fn font_families() -> Vec<String> {
    let listed = cfg!(target_os = "linux").then(|| std::process::Command::new("fc-list").args([":", "family"]).output().ok()).flatten();
    let mut v: Vec<String> = match listed {
        Some(o) => String::from_utf8_lossy(&o.stdout).lines().filter_map(|l| l.split(',').next()).map(|s| s.trim().to_string()).collect(),
        None => with_system_fonts(|fonts| fonts.family_names().map(String::from).collect()),
    };
    v.retain(|s| !s.is_empty() && !s.starts_with('.'));
    v.sort_by_key(|s| s.to_lowercase());
    v.dedup();
    v
}

/// First family of a CSS-style font list (`"Inter", sans-serif`).
fn first_family(list: &str) -> Option<String> {
    let f = list.split(',').next()?.trim().trim_matches(|c| c == '"' || c == '\'').trim();
    (!f.is_empty()).then(|| f.to_string())
}

/// System fonts via fontconfig, with the appearance settings' interface,
/// text and monospace families put first when set.
pub fn fonts(interface: &str, text: &str, mono: &str) -> egui::FontDefinitions {
    let mut defs = egui::FontDefinitions::default();
    let add = |defs: &mut egui::FontDefinitions, name: &str, (data, index): FontBytes| {
        defs.font_data.insert(name.to_string(), std::sync::Arc::new(egui::FontData { index, ..egui::FontData::from_owned(data) }));
    };
    let sans = first_family(interface).map(|f| format!("{f}:style=Regular")).unwrap_or_else(|| "sans-serif:style=Regular".into());
    if let Some(d) = font_file(&sans).or_else(|| font_file("sans-serif:style=Regular")) {
        add(&mut defs, "sys-sans", d);
        defs.families.entry(FontFamily::Proportional).or_default().insert(0, "sys-sans".into());
    }
    let monop = first_family(mono).map(|f| format!("{f}:style=Regular")).unwrap_or_else(|| "monospace:style=Regular".into());
    if let Some(d) = font_file(&monop).or_else(|| font_file("monospace:style=Regular")) {
        add(&mut defs, "sys-mono", d);
        defs.families.entry(FontFamily::Monospace).or_default().insert(0, "sys-mono".into());
    }
    let base = defs.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let mut text_fam = base.clone();
    if let Some(f) = first_family(text)
        && let Some(d) = font_file(&format!("{f}:style=Regular"))
    {
        add(&mut defs, "sys-text", d);
        text_fam.insert(0, "sys-text".into());
    }
    defs.families.insert(FontFamily::Name("text".into()), text_fam);
    // Math: a serif face (regular, italic, bold, bold italic) backed by a
    // math font for symbols and the double-struck, script and fraktur
    // alphabets. Families always exist; missing faces fall back to text.
    let mut math_fallback = vec![];
    for (i, pat) in ["Latin Modern Math", "STIX Two Math", "DejaVu Math TeX Gyre", "Noto Sans Math", "Cambria Math"].into_iter().enumerate() {
        if let Some(d) = font_file(&format!("{pat}:style=Regular")).filter(|_| font_matches(pat)) {
            let key = format!("sys-math-{i}");
            add(&mut defs, &key, d);
            math_fallback.push(key);
            if math_fallback.len() == 2 {
                break;
            }
        }
    }
    for (name, style) in [("math", "Regular"), ("math-italic", "Italic"), ("math-bold", "Bold"), ("math-bolditalic", "Bold Italic")] {
        let mut fam = vec![];
        if let Some(d) = font_file(&format!("serif:style={style}")) {
            let key = format!("sys-{name}");
            add(&mut defs, &key, d);
            fam.push(key);
        }
        fam.extend(math_fallback.iter().cloned());
        fam.extend(base.iter().cloned());
        defs.families.insert(FontFamily::Name(name.into()), fam);
    }
    let family = first_family(interface).unwrap_or_else(|| "sans-serif".into());
    for (name, style) in [("medium", "medium"), ("bold", "style=Bold")] {
        if let Some(d) = font_file(&format!("{family}:{style}")).or_else(|| font_file(&format!("sans-serif:{style}"))) {
            let key = format!("sys-sans-{name}");
            add(&mut defs, &key, d);
            let mut fam = vec![key];
            fam.extend(base.iter().cloned());
            defs.families.insert(FontFamily::Name(name.into()), fam);
        }
    }
    defs
}

pub fn mono(size: f32) -> FontId {
    FontId::new(size * 0.875, FontFamily::Monospace)
}

/// UI text sizes (`--font-ui-small` 13px, `--font-ui-smaller` 12px).
pub const UI_SMALL: f32 = 13.0;
pub const UI_SMALLER: f32 = 12.0;

pub fn apply(ctx: &egui::Context, p: &Palette) {
    ctx.set_visuals(p.visuals());
    ctx.global_style_mut(|s| {
        s.spacing.item_spacing = egui::vec2(6.0, 4.0);
        s.spacing.button_padding = egui::vec2(6.0, 3.0);
        s.spacing.interact_size.y = 24.0;
        s.text_styles.insert(egui::TextStyle::Body, FontId::new(UI_SMALL + 1.0, FontFamily::Proportional));
        s.text_styles.insert(egui::TextStyle::Button, FontId::new(UI_SMALL + 1.0, FontFamily::Proportional));
        s.text_styles.insert(egui::TextStyle::Small, FontId::new(UI_SMALLER, FontFamily::Proportional));
        s.text_styles.insert(egui::TextStyle::Monospace, FontId::new(13.0, FontFamily::Monospace));
    });
}

/// Top of a galley so its text sits like CSS text in a line box starting at
/// `box_top` with `line_height` (half-leading above, baseline snapped to a
/// whole pixel as the browser does). egui also snaps the galley position,
/// so the baseline is aligned on the rounded grid.
pub fn text_top(galley: &egui::Galley, box_top: f32, line_height: f32) -> f32 {
    let Some(row) = galley.rows.first() else { return box_top };
    let Some(g) = row.row.glyphs.first() else { return box_top };
    let content = g.font_ascent + (g.font_height - g.font_ascent).max(0.0);
    // The browser snaps the line box to the pixel grid, then the baseline.
    let baseline = (box_top.round() + (line_height - content) / 2.0 + g.font_ascent).round();
    baseline - (row.pos.y + g.pos.y).round()
}

/// Paint a single-line galley at `x` in a CSS line box (see [`text_top`]).
pub fn paint_line(painter: &egui::Painter, galley: std::sync::Arc<egui::Galley>, x: f32, box_top: f32, line_height: f32, color: Color32) -> egui::Rect {
    let top = text_top(&galley, box_top, line_height);
    let rect = egui::Rect::from_min_size(egui::pos2(x, top), galley.size());
    painter.galley(rect.min, galley, color);
    rect
}

/// The theme's named colours (`--color-red`, `--color-green`, …).
pub fn named_color(p: &Palette, name: &str) -> Color32 {
    let dark = [("red", 0xfb464c), ("orange", 0xe9973f), ("yellow", 0xe0de71), ("green", 0x44cf6e), ("cyan", 0x53dfdd), ("blue", 0x027aff), ("purple", 0xa882ff), ("pink", 0xfa99cd)];
    let light = [("red", 0xe93147), ("orange", 0xec7500), ("yellow", 0xe0ac00), ("green", 0x08b94e), ("cyan", 0x00bfbc), ("blue", 0x086ddd), ("purple", 0x7852ee), ("pink", 0xd53984)];
    let table = if p.dark { dark } else { light };
    table.iter().find(|(n, _)| *n == name).map_or(p.text_normal, |(_, c)| hex(*c))
}

/// The colour of a highlighted code token (the original's `--code-*`
/// variables, which point at its named colours).
pub fn code_color(p: &Palette, k: europium::highlight::Kind) -> Color32 {
    use europium::highlight::Kind;
    let c = |n: &str| named_color(p, n);
    let (red, orange, yellow, green, cyan, purple, pink) = (c("red"), c("orange"), c("yellow"), c("green"), c("cyan"), c("purple"), c("pink"));
    match k {
        Kind::Comment => p.text_faint,
        Kind::Keyword => pink,
        Kind::String => green,
        Kind::Value => purple,
        Kind::Function => yellow,
        Kind::Operator | Kind::Tag => red,
        Kind::Property => cyan,
        Kind::Punctuation => p.text_muted,
        Kind::Important => orange,
    }
}

/// A code block laid out with syntax colours (plain text for languages
/// the highlighter does not know).
pub fn code_job(code: &str, lang: &str, font: egui::FontId, p: &Palette) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    let fmt = |c: Color32| egui::TextFormat { font_id: font.clone(), color: c, ..Default::default() };
    let mut at = 0;
    for (r, k) in europium::highlight::highlight(lang, code) {
        if r.start > at {
            job.append(&code[at..r.start], 0.0, fmt(p.text_normal));
        }
        job.append(&code[r.clone()], 0.0, fmt(code_color(p, k)));
        at = r.end;
    }
    if at < code.len() {
        job.append(&code[at..], 0.0, fmt(p.text_normal));
    }
    job
}

#[cfg(test)]
mod accent_tests {
    use super::*;

    #[test]
    fn default_accent_derives_original_text_accent() {
        let p = Palette::dark().with_accent(hex(0x8a5cf5));
        let t = p.text_accent;
        // rgb(166, 138, 249) measured in the original.
        assert!((t.r() as i32 - 166).abs() <= 1 && (t.g() as i32 - 138).abs() <= 1 && (t.b() as i32 - 249).abs() <= 1, "{t:?}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fonts_without_fontconfig() {
        for p in ["sans-serif:style=Regular", "sans-serif:style=Bold", "monospace:style=Regular", "serif:style=Bold Italic"] {
            let (data, index) = system_font(p).unwrap_or_else(|| panic!("{p}"));
            assert!(skrifa::FontRef::from_index(&data, index).is_ok(), "{p}");
        }
        assert!(system_font("No such font:style=Regular").is_none());
        assert!(!font_families().is_empty());
    }
}
