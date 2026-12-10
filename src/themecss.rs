//! Community theme support: read the CSS custom properties a theme sets and
//! resolve them to colors for the dark or light scheme.
//!
//! Only custom properties on the app's root elements are read (selectors
//! like `body`, `:root`, `.theme-dark`, `body.theme-light`). They are
//! layered as a browser would for the `body` element: declarations on
//! `body` beat inherited ones from `html`/`:root`, then specificity, then
//! source order. The app's own variable defaults sit underneath, so themes
//! that only change base colors (`--color-base-00`…) or the accent
//! (`--accent-h/s/l`) still flow into the derived variables.

use std::collections::HashMap;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Scheme {
    Dark,
    Light,
}

#[derive(Clone, Debug)]
struct Decl {
    value: String,
    /// (on body rather than inherited from html, specificity, order)
    rank: (bool, u32, u32),
    scheme: Option<Scheme>,
}

#[derive(Clone, Debug, Default)]
pub struct Vars {
    decls: HashMap<String, Vec<Decl>>,
    order: u32,
}

/// Default derivations of the variables Europium draws with.
const DEFAULTS: &str = r#"
body {
  --accent-h: 258; --accent-s: 88%; --accent-l: 66%;
  --background-primary: var(--color-base-00);
  --background-primary-alt: var(--color-base-10);
  --background-secondary: var(--color-base-20);
  --background-modifier-hover: color-mix(in srgb, var(--mono-100) 6.7%, transparent);
  --background-modifier-active-hover: color-mix(in srgb, var(--interactive-accent) 10%, transparent);
  --background-modifier-border: var(--color-base-30);
  --background-modifier-border-hover: var(--color-base-35);
  --background-modifier-form-field: var(--color-base-00);
  --code-background: var(--background-primary-alt);
  --icon-color: var(--text-muted);
  --indentation-guide-color: color-mix(in srgb, var(--mono-100) 12%, transparent);
  --nav-indentation-guide-color: var(--indentation-guide-color);
  --tag-background: color-mix(in srgb, var(--interactive-accent) 10%, transparent);
  --text-normal: var(--color-base-100);
  --text-muted: var(--color-base-70);
  --text-faint: var(--color-base-50);
  --text-error: var(--color-red);
  --text-accent: var(--color-accent);
  --interactive-accent: var(--color-accent-1);
}
.theme-light {
  --mono-0: white; --mono-100: black;
  --color-base-00: #ffffff; --color-base-05: #fcfcfc; --color-base-10: #fafafa; --color-base-20: #f6f6f6;
  --color-base-25: #efefef; --color-base-30: #e4e4e4; --color-base-35: #dadada; --color-base-40: #bdbdbd;
  --color-base-50: #ababab; --color-base-60: #707070; --color-base-70: #5c5c5c; --color-base-100: #222222;
  --color-red: #e93147;
  --color-accent: hsl(var(--accent-h), var(--accent-s), var(--accent-l));
  --color-accent-1: hsl(calc(var(--accent-h) - 1), calc(var(--accent-s) * 1.01), calc(var(--accent-l) * 1.075));
  --background-secondary-alt: var(--color-base-05);
}
.theme-dark {
  --mono-0: black; --mono-100: white;
  --color-base-00: #1c1c1c; --color-base-05: #212121; --color-base-10: #232323; --color-base-20: #282828;
  --color-base-25: #2e2e2e; --color-base-30: #333333; --color-base-35: #3f3f3f; --color-base-40: #555555;
  --color-base-50: #666666; --color-base-60: #999999; --color-base-70: #b3b3b3; --color-base-100: #dadada;
  --color-red: #fb464c;
  --color-accent: hsl(var(--accent-h), var(--accent-s), var(--accent-l));
  --color-accent-1: hsl(calc(var(--accent-h) - 3), calc(var(--accent-s) * 1.02), calc(var(--accent-l) * 1.15));
  --background-modifier-form-field: var(--color-base-25);
  --background-secondary-alt: var(--color-base-30);
  --text-accent: var(--color-accent-1);
  --interactive-accent: var(--color-accent);
}
"#;

fn strip_comments(css: &str) -> String {
    let mut out = String::with_capacity(css.len());
    let mut rest = css;
    while let Some(i) = rest.find("/*") {
        out.push_str(&rest[..i]);
        rest = match rest[i + 2..].find("*/") {
            Some(j) => &rest[i + 2 + j + 2..],
            None => "",
        };
    }
    out.push_str(rest);
    out
}

/// Classify one selector: which element it targets (html or body), its
/// specificity and its scheme. `None` for selectors on other elements.
fn classify(sel: &str) -> Option<(bool, u32, Option<Scheme>)> {
    let s = sel.trim();
    if s.is_empty() || s.contains([' ', '>', '+', '~', '[', '*']) {
        return None;
    }
    let mut scheme = None;
    let mut body = false;
    let mut html = false;
    let mut spec = 0;
    // Split into simple parts: a leading type, then .class / :pseudo parts.
    let mut parts: Vec<&str> = vec![];
    let mut start = 0;
    for (i, c) in s.char_indices() {
        if i > 0 && (c == '.' || c == ':') && !s[..i].ends_with([':', '(']) {
            parts.push(&s[start..i]);
            start = i;
        }
    }
    parts.push(&s[start..]);
    for p in parts {
        match p {
            "body" => {
                body = true;
                spec += 1;
            }
            "html" => {
                html = true;
                spec += 1;
            }
            ":root" => {
                html = true;
                spec += 10;
            }
            // Classes the app always has, and those it never does.
            ".mod-linux" | ":not(.is-mobile)" | ":not(.is-phone)" | ":not(.is-tablet)" | ":not(.mod-macos)" | ":not(.mod-windows)" | ":not(.is-ios)" | ":not(.is-android)" => {
                body = true;
                spec += 10;
            }
            ".theme-dark" => {
                body = true;
                scheme = Some(Scheme::Dark);
                spec += 10;
            }
            ".theme-light" => {
                body = true;
                scheme = Some(Scheme::Light);
                spec += 10;
            }
            _ => return None,
        }
    }
    if body && html {
        return None;
    }
    Some((body, spec, scheme))
}

/// A rule's own declarations, less the rules nested in it.
fn without_nested(body: &str) -> String {
    let (mut out, mut depth) = (String::new(), 0);
    for c in body.chars() {
        match c {
            '{' => {
                if depth == 0 {
                    // The nested rule's selector goes too.
                    out.truncate(out.rfind(';').map_or(0, |i| i + 1));
                }
                depth += 1;
            }
            '}' => depth -= 1,
            c if depth == 0 => out.push(c),
            _ => {}
        }
    }
    out
}

/// Split at `sep` outside parentheses.
fn split_top(s: &str, sep: char) -> Vec<&str> {
    let mut out = vec![];
    let mut depth = 0i32;
    let mut start = 0;
    for (i, c) in s.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            c if c == sep && depth == 0 => {
                out.push(&s[start..i]);
                start = i + c.len_utf8();
            }
            _ => {}
        }
    }
    out.push(&s[start..]);
    out
}

impl Vars {
    /// The app defaults alone.
    pub fn defaults() -> Self {
        let mut v = Vars::default();
        v.add_css(DEFAULTS);
        v
    }

    /// Add a stylesheet on top (later sheets win ties).
    pub fn add_css(&mut self, css: &str) {
        let css = strip_comments(css);
        self.add_rules(&css);
    }

    fn add_rules(&mut self, css: &str) {
        let mut rest = css;
        while let Some(open) = rest.find('{') {
            let sel = rest[..open].trim();
            // Find the matching close brace.
            let mut depth = 0;
            let mut close = None;
            let mut quote = None;
            for (i, c) in rest[open..].char_indices() {
                match c {
                    c if quote == Some(c) => quote = None,
                    _ if quote.is_some() => {}
                    '"' | '\'' => quote = Some(c),
                    '{' => depth += 1,
                    '}' => {
                        depth -= 1;
                        if depth == 0 {
                            close = Some(open + i);
                            break;
                        }
                    }
                    _ => {}
                }
            }
            let Some(close) = close else { break };
            let body = &rest[open + 1..close];
            // A statement at-rule (`@import ...;`) before the selector.
            let sel = sel.rsplit(';').next().unwrap_or(sel).trim();
            if sel.starts_with('@') {
                let holds = match sel.strip_prefix("@media") {
                    Some(q) => media_holds(q),
                    None => sel.starts_with("@layer") || sel.strip_prefix("@supports").is_some_and(|q| !q.trim_start().starts_with("not")),
                };
                if holds {
                    self.add_rules(body);
                }
            } else {
                let targets: Vec<_> = split_top(sel, ',').into_iter().filter_map(classify).collect();
                if !targets.is_empty() {
                    let body = without_nested(body);
                    for d in split_top(&body, ';') {
                        let Some((k, v)) = d.split_once(':') else { continue };
                        let k = k.trim();
                        if !k.starts_with("--") {
                            continue;
                        }
                        let v = v.trim().trim_end_matches("!important").trim().to_string();
                        self.order += 1;
                        for &(body, spec, scheme) in &targets {
                            self.set(k, &v, (body, spec, self.order), scheme);
                        }
                    }
                }
            }
            rest = &rest[close + 1..];
        }
    }

    fn set(&mut self, k: &str, v: &str, rank: (bool, u32, u32), scheme: Option<Scheme>) {
        self.decls.entry(k.to_string()).or_default().push(Decl { value: v.to_string(), rank, scheme });
    }

    /// Set a variable inline on body (like a style attribute), above all
    /// stylesheet rules.
    pub fn set_inline(&mut self, k: &str, v: &str) {
        self.order += 1;
        let o = self.order;
        self.set(k, v, (true, u32::MAX, o), None);
    }

    /// The winning raw value of `k` for `scheme`.
    pub fn raw(&self, k: &str, scheme: Scheme) -> Option<&str> {
        self.decls.get(k)?.iter().filter(|d| d.scheme.is_none_or(|s| s == scheme)).max_by_key(|d| d.rank).map(|d| d.value.as_str())
    }

    /// `k` with every `var()` substituted.
    pub fn resolve(&self, k: &str, scheme: Scheme) -> Option<String> {
        self.subst(self.raw(k, scheme)?, scheme, 0)
    }

    fn subst(&self, v: &str, scheme: Scheme, depth: u32) -> Option<String> {
        if depth > 32 {
            return None;
        }
        let Some(i) = v.find("var(") else { return Some(v.to_string()) };
        let inner_start = i + 4;
        let mut d = 1;
        let mut end = None;
        for (j, c) in v[inner_start..].char_indices() {
            match c {
                '(' => d += 1,
                ')' => {
                    d -= 1;
                    if d == 0 {
                        end = Some(inner_start + j);
                        break;
                    }
                }
                _ => {}
            }
        }
        let end = end?;
        let inner = &v[inner_start..end];
        let (name, fallback) = match inner.split_once(',') {
            Some((n, f)) => (n.trim(), Some(f.trim())),
            None => (inner.trim(), None),
        };
        let val = match self.raw(name, scheme) {
            Some(r) => self.subst(r, scheme, depth + 1),
            None => None,
        };
        let val = match (val, fallback) {
            (Some(x), _) => x,
            (None, Some(f)) => self.subst(f, scheme, depth + 1)?,
            (None, None) => return None,
        };
        self.subst(&format!("{}{}{}", &v[..i], val, &v[end + 1..]), scheme, depth + 1)
    }

    /// `k` as a color, if it resolves to one.
    pub fn color(&self, k: &str, scheme: Scheme) -> Option<[u8; 4]> {
        parse_color(&self.resolve(k, scheme)?)
    }
}

// ---- values ---------------------------------------------------------------

/// Evaluate a number with an optional unit (`12`, `88%`, `30deg`, or a
/// `calc()` of them). Percentages stay in percent.
fn number(s: &str) -> Option<f32> {
    let s = s.trim();
    let s = s.strip_prefix("calc(").and_then(|x| x.strip_suffix(')')).unwrap_or(s);
    Expr { s: s.as_bytes(), i: 0 }.parse()
}

struct Expr<'a> {
    s: &'a [u8],
    i: usize,
}

impl Expr<'_> {
    fn ws(&mut self) {
        while self.i < self.s.len() && self.s[self.i].is_ascii_whitespace() {
            self.i += 1;
        }
    }
    fn parse(mut self) -> Option<f32> {
        let v = self.sum()?;
        self.ws();
        (self.i == self.s.len()).then_some(v)
    }
    fn sum(&mut self) -> Option<f32> {
        let mut v = self.product()?;
        loop {
            self.ws();
            match self.s.get(self.i) {
                Some(b'+') => {
                    self.i += 1;
                    v += self.product()?;
                }
                Some(b'-') => {
                    self.i += 1;
                    v -= self.product()?;
                }
                _ => return Some(v),
            }
        }
    }
    fn product(&mut self) -> Option<f32> {
        let mut v = self.atom()?;
        loop {
            self.ws();
            match self.s.get(self.i) {
                Some(b'*') => {
                    self.i += 1;
                    v *= self.atom()?;
                }
                Some(b'/') => {
                    self.i += 1;
                    v /= self.atom()?;
                }
                _ => return Some(v),
            }
        }
    }
    fn atom(&mut self) -> Option<f32> {
        self.ws();
        if self.s[self.i..].starts_with(b"calc(") {
            self.i += 4;
        }
        if self.s.get(self.i) == Some(&b'(') {
            self.i += 1;
            let v = self.sum()?;
            self.ws();
            if self.s.get(self.i) != Some(&b')') {
                return None;
            }
            self.i += 1;
            return Some(v);
        }
        let start = self.i;
        if matches!(self.s.get(self.i), Some(b'-' | b'+')) {
            self.i += 1;
        }
        while self.i < self.s.len() && (self.s[self.i].is_ascii_digit() || self.s[self.i] == b'.') {
            self.i += 1;
        }
        let v: f32 = std::str::from_utf8(&self.s[start..self.i]).ok()?.parse().ok()?;
        // Units: %, deg, turn.
        while self.i < self.s.len() && (self.s[self.i].is_ascii_alphabetic() || self.s[self.i] == b'%') {
            self.i += 1;
        }
        Some(v)
    }
}

fn hsl_to_rgb(h: f32, s: f32, l: f32) -> [u8; 3] {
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
    [f(r), f(g), f(b)]
}

/// Function arguments: comma or space separated, with an optional
/// `/ alpha`.
fn args(inner: &str) -> Vec<String> {
    let mut parts: Vec<String> = vec![];
    for chunk in split_top(inner, ',') {
        for p in split_top(chunk.trim(), '/') {
            let p = p.trim();
            if split_top(p, ' ').len() > 1 && !p.starts_with("calc(") {
                parts.extend(split_top(p, ' ').into_iter().filter(|x| !x.is_empty()).map(str::to_string));
            } else if !p.is_empty() {
                parts.push(p.to_string());
            }
        }
    }
    parts
}

fn alpha(s: Option<&String>) -> Option<u8> {
    match s {
        None => Some(255),
        Some(a) => {
            let v = number(a)?;
            let v = if a.contains('%') { v / 100.0 } else { v };
            Some((v.clamp(0.0, 1.0) * 255.0).round() as u8)
        }
    }
}

/// The colors CSS has names for.
const NAMED: &str = "\
aliceblue=f0f8ff antiquewhite=faebd7 aqua=00ffff aquamarine=7fffd4 azure=f0ffff beige=f5f5dc bisque=ffe4c4 black=000000 \
blanchedalmond=ffebcd blue=0000ff blueviolet=8a2be2 brown=a52a2a burlywood=deb887 cadetblue=5f9ea0 chartreuse=7fff00 \
chocolate=d2691e coral=ff7f50 cornflowerblue=6495ed cornsilk=fff8dc crimson=dc143c cyan=00ffff darkblue=00008b \
darkcyan=008b8b darkgoldenrod=b8860b darkgray=a9a9a9 darkgreen=006400 darkgrey=a9a9a9 darkkhaki=bdb76b \
darkmagenta=8b008b darkolivegreen=556b2f darkorange=ff8c00 darkorchid=9932cc darkred=8b0000 darksalmon=e9967a \
darkseagreen=8fbc8f darkslateblue=483d8b darkslategray=2f4f4f darkslategrey=2f4f4f darkturquoise=00ced1 \
darkviolet=9400d3 deeppink=ff1493 deepskyblue=00bfff dimgray=696969 dimgrey=696969 dodgerblue=1e90ff firebrick=b22222 \
floralwhite=fffaf0 forestgreen=228b22 fuchsia=ff00ff gainsboro=dcdcdc ghostwhite=f8f8ff gold=ffd700 goldenrod=daa520 \
gray=808080 green=008000 greenyellow=adff2f grey=808080 honeydew=f0fff0 hotpink=ff69b4 indianred=cd5c5c indigo=4b0082 \
ivory=fffff0 khaki=f0e68c lavender=e6e6fa lavenderblush=fff0f5 lawngreen=7cfc00 lemonchiffon=fffacd lightblue=add8e6 \
lightcoral=f08080 lightcyan=e0ffff lightgoldenrodyellow=fafad2 lightgray=d3d3d3 lightgreen=90ee90 lightgrey=d3d3d3 \
lightpink=ffb6c1 lightsalmon=ffa07a lightseagreen=20b2aa lightskyblue=87cefa lightslategray=778899 lightslategrey=778899 \
lightsteelblue=b0c4de lightyellow=ffffe0 lime=00ff00 limegreen=32cd32 linen=faf0e6 magenta=ff00ff maroon=800000 \
mediumaquamarine=66cdaa mediumblue=0000cd mediumorchid=ba55d3 mediumpurple=9370db mediumseagreen=3cb371 \
mediumslateblue=7b68ee mediumspringgreen=00fa9a mediumturquoise=48d1cc mediumvioletred=c71585 midnightblue=191970 \
mintcream=f5fffa mistyrose=ffe4e1 moccasin=ffe4b5 navajowhite=ffdead navy=000080 oldlace=fdf5e6 olive=808000 \
olivedrab=6b8e23 orange=ffa500 orangered=ff4500 orchid=da70d6 palegoldenrod=eee8aa palegreen=98fb98 paleturquoise=afeeee \
palevioletred=db7093 papayawhip=ffefd5 peachpuff=ffdab9 peru=cd853f pink=ffc0cb plum=dda0dd powderblue=b0e0e6 \
purple=800080 rebeccapurple=663399 red=ff0000 rosybrown=bc8f8f royalblue=4169e1 saddlebrown=8b4513 salmon=fa8072 \
sandybrown=f4a460 seagreen=2e8b57 seashell=fff5ee sienna=a0522d silver=c0c0c0 skyblue=87ceeb slateblue=6a5acd \
slategray=708090 slategrey=708090 snow=fffafa springgreen=00ff7f steelblue=4682b4 tan=d2b48c teal=008080 thistle=d8bfd8 \
tomato=ff6347 turquoise=40e0d0 violet=ee82ee wheat=f5deb3 white=ffffff whitesmoke=f5f5f5 yellow=ffff00 \
yellowgreen=9acd32 \
";

/// Would a media query hold in the app's window?
fn media_holds(q: &str) -> bool {
    const WIDTH: f32 = 1280.0;
    let px = |part: &str, k: &str| part.split_once(k).and_then(|(_, v)| number(v.trim_start_matches([':', ' ']).trim_end_matches(')').trim().trim_end_matches("px")));
    q.trim().split(',').any(|one| {
        one.split(" and ").all(|part| {
            let part = part.trim().to_ascii_lowercase();
            if let Some(w) = px(&part, "max-width") {
                return WIDTH <= w;
            }
            if let Some(w) = px(&part, "min-width") {
                return WIDTH >= w;
            }
            !(part.starts_with("print") || part.starts_with("not") || part.contains("reduced") || part.contains("coarse") || part.contains("hover: none") || part.contains("contrast"))
        })
    })
}

/// Parse a CSS color to straight (non-premultiplied) RGBA.
pub fn parse_color(s: &str) -> Option<[u8; 4]> {
    let s = s.trim();
    let lower = s.to_ascii_lowercase();
    if let Some(h) = lower.strip_prefix('#') {
        let d = |i: usize, n: usize| u8::from_str_radix(&h[i..i + n], 16).ok();
        return match h.len() {
            3 | 4 => {
                let x = |i: usize| d(i, 1).map(|v| v * 17);
                Some([x(0)?, x(1)?, x(2)?, if h.len() == 4 { x(3)? } else { 255 }])
            }
            6 | 8 => Some([d(0, 2)?, d(2, 2)?, d(4, 2)?, if h.len() == 8 { d(6, 2)? } else { 255 }]),
            _ => None,
        };
    }
    if lower == "transparent" {
        return Some([0, 0, 0, 0]);
    }
    if let Some((_, h)) = NAMED.split_whitespace().filter_map(|x| x.split_once('=')).find(|x| x.0 == lower) {
        return parse_color(&format!("#{h}"));
    }
    let (f, inner) = lower.split_once('(')?;
    let inner = inner.strip_suffix(')')?;
    match f.trim() {
        "rgb" | "rgba" => {
            let a = args(inner);
            let ch = |x: &String| number(x).map(|v| if x.contains('%') { v * 2.55 } else { v }.round().clamp(0.0, 255.0) as u8);
            Some([ch(a.first()?)?, ch(a.get(1)?)?, ch(a.get(2)?)?, alpha(a.get(3))?])
        }
        "hsl" | "hsla" => {
            let a = args(inner);
            let [r, g, b] = hsl_to_rgb(number(a.first()?)?, number(a.get(1)?)? / 100.0, number(a.get(2)?)? / 100.0);
            Some([r, g, b, alpha(a.get(3))?])
        }
        "oklch" | "oklab" => {
            let a = args(inner);
            let part = |i: usize, whole: f32| a.get(i).and_then(|x| number(x).map(|v| if x.contains('%') { v / 100.0 * whole } else { v }));
            let l = part(0, 1.0)?;
            let (x, y) = match f.trim() {
                "oklch" => {
                    let (c, h) = (part(1, 0.4)?, number(a.get(2)?)?.to_radians());
                    (c * h.cos(), c * h.sin())
                }
                _ => (part(1, 0.4)?, part(2, 0.4)?),
            };
            let lms = [l + 0.396_337_78 * x + 0.215_803_76 * y, l - 0.105_561_346 * x - 0.063_854_17 * y, l - 0.089_484_18 * x - 1.291_485_5 * y].map(|v| v * v * v);
            let rgb = [
                4.076_741_7 * lms[0] - 3.307_711_6 * lms[1] + 0.230_969_94 * lms[2],
                -1.268_438 * lms[0] + 2.609_757_4 * lms[1] - 0.341_319_4 * lms[2],
                -0.004_196_086 * lms[0] - 0.703_418_6 * lms[1] + 1.707_614_7 * lms[2],
            ];
            let [r, g, b] = rgb.map(|v| (if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 } * 255.0).round().clamp(0.0, 255.0) as u8);
            Some([r, g, b, alpha(a.get(3))?])
        }
        "color-mix" => {
            // color-mix(in <space>, A [p%], B [q%]): mixed in sRGB.
            let parts = split_top(inner, ',');
            if parts.len() != 3 {
                return None;
            }
            let item = |s: &str| -> Option<([u8; 4], Option<f32>)> {
                let s = s.trim();
                match s.rsplit_once(' ') {
                    Some((c, p)) if p.ends_with('%') => Some((parse_color(c)?, Some(number(p)? / 100.0))),
                    _ => Some((parse_color(s)?, None)),
                }
            };
            let (a, pa) = item(parts[1])?;
            let (b, pb) = item(parts[2])?;
            let (pa, pb) = match (pa, pb) {
                (Some(x), Some(y)) => (x, y),
                (Some(x), None) => (x, 1.0 - x),
                (None, Some(y)) => (1.0 - y, y),
                (None, None) => (0.5, 0.5),
            };
            let total = pa + pb;
            let (pa, pb) = (pa / total, pb / total);
            let aa = a[3] as f32 / 255.0 * pa;
            let ab = b[3] as f32 / 255.0 * pb;
            let alpha = aa + ab;
            if alpha <= 0.0 {
                return Some([0, 0, 0, 0]);
            }
            let ch = |i: usize| ((a[i] as f32 * aa + b[i] as f32 * ab) / alpha).round() as u8;
            Some([ch(0), ch(1), ch(2), (alpha * 255.0).round() as u8])
        }
        _ => None,
    }
}

/// A theme's display name and its CSS file, from `<config>/themes`:
/// folders with a `theme.css`, and legacy single `.css` files.
pub fn installed(config_dir: &std::path::Path) -> Vec<(String, std::path::PathBuf, bool)> {
    let mut out = vec![];
    let Ok(rd) = std::fs::read_dir(config_dir.join("themes")) else { return out };
    for e in rd.flatten() {
        let p = e.path();
        let name = e.file_name().to_string_lossy().into_owned();
        if p.is_dir() && p.join("theme.css").is_file() {
            out.push((name, p.join("theme.css"), false));
        } else if p.is_file() && name.ends_with(".css") {
            out.push((name.trim_end_matches(".css").to_string(), p, true));
        }
    }
    out.sort_by_key(|(n, _, legacy)| (n.to_lowercase(), *legacy));
    // A folder theme hides a legacy file of the same name.
    out.dedup_by(|b, a| a.0 == b.0);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conditions_and_nesting() {
        let mut v = Vars::defaults();
        v.add_css(
            "body { --a: #111; } @media print { body { --a: #fff; } } @media (max-width: 400px) { body { --a: #eee; } }
             @media (min-width: 400px) { body { --b: antiquewhite; } } @supports not (display: flex) { body { --a: #ddd; } }
             body:not(.is-mobile) { --c: oklch(0.4 0.1 200); } .is-mobile { --a: #ccc; }
             body { & .x { --a: #bbb; } --d: #222; --e: \"}\"; }",
        );
        let c = |k: &str| v.color(k, Scheme::Dark);
        assert_eq!(c("--a"), Some([0x11, 0x11, 0x11, 255]));
        assert_eq!(c("--b"), Some([250, 235, 215, 255]));
        assert_eq!(c("--c"), Some([0, 86, 93, 255]));
        assert_eq!(c("--d"), Some([0x22, 0x22, 0x22, 255]));
    }

    #[test]
    fn defaults_match_the_built_in_colors() {
        let v = Vars::defaults();
        assert_eq!(v.color("--background-primary", Scheme::Dark), Some([0x1c, 0x1c, 0x1c, 255]));
        assert_eq!(v.color("--background-secondary-alt", Scheme::Light), Some([0xfc, 0xfc, 0xfc, 255]));
        assert_eq!(v.color("--interactive-accent", Scheme::Dark), Some([0x8a, 0x5c, 0xf5, 255]));
        // The dark text accent is the accent shifted -3deg, x1.02, x1.15.
        let ta = v.color("--text-accent", Scheme::Dark).unwrap();
        assert!(ta[0].abs_diff(0xa6) <= 2 && ta[1].abs_diff(0x8a) <= 2 && ta[2].abs_diff(0xf9) <= 2, "{ta:?}");
        assert_eq!(v.color("--background-modifier-hover", Scheme::Dark), Some([255, 255, 255, 17]));
    }

    #[test]
    fn themes_override_by_cascade() {
        let mut v = Vars::defaults();
        v.add_css(
            "/* a theme */
            :root { --color-base-00: #000000; }
            body { --accent-h: 120; }
            .theme-dark { --color-base-00: #102030; --text-normal: rgb(200 210 220 / 50%); }
            .theme-light, body.theme-light { --background-primary: hsl(0, 0%, 90%); }
            @media (min-width: 10px) { .theme-dark { --text-muted: #abc; } }
            .workspace { --background-primary: red; }
            .theme-dark .nav { --text-faint: red; }",
        );
        // .theme-dark (on body) beats :root (inherited).
        assert_eq!(v.color("--background-primary", Scheme::Dark), Some([0x10, 0x20, 0x30, 255]));
        assert_eq!(v.color("--text-normal", Scheme::Dark), Some([200, 210, 220, 128]));
        assert_eq!(v.color("--text-muted", Scheme::Dark), Some([0xaa, 0xbb, 0xcc, 255]));
        assert_eq!(v.color("--background-primary", Scheme::Light), Some([230, 230, 230, 255]));
        // Rules for other elements are ignored.
        assert_eq!(v.color("--text-faint", Scheme::Dark), Some([0x66, 0x66, 0x66, 255]));
        // The accent hue flows into the derived accent colors.
        let a = v.color("--interactive-accent", Scheme::Dark).unwrap();
        assert!(a[1] > a[0] && a[1] > a[2], "{a:?}");
        // An inline accent (the user's setting) wins over the theme.
        v.set_inline("--accent-h", "0");
        let a = v.color("--interactive-accent", Scheme::Dark).unwrap();
        assert!(a[0] > a[1] && a[0] > a[2], "{a:?}");
    }

    #[test]
    fn parses_colors() {
        assert_eq!(parse_color("#fff"), Some([255, 255, 255, 255]));
        assert_eq!(parse_color("#11223380"), Some([0x11, 0x22, 0x33, 0x80]));
        assert_eq!(parse_color("rgba(10, 20, 30, 0.5)"), Some([10, 20, 30, 128]));
        assert_eq!(parse_color("hsl(calc(258 - 3), calc(88% * 1), 50%)"), Some(parse_color("hsl(255, 88%, 50%)").unwrap()));
        assert_eq!(parse_color("color-mix(in srgb, #ff0000 50%, transparent)"), Some([255, 0, 0, 128]));
        assert_eq!(parse_color("color-mix(in oklch, #000000, #ffffff)"), Some([128, 128, 128, 255]));
        assert_eq!(parse_color("var(--x)"), None);
        assert_eq!(parse_color("linear-gradient(red, blue)"), None);
    }

    #[test]
    fn lists_installed_themes() {
        let d = tempfile::tempdir().unwrap();
        let t = d.path().join("themes");
        std::fs::create_dir_all(t.join("Minimal")).unwrap();
        std::fs::write(t.join("Minimal/theme.css"), "").unwrap();
        std::fs::write(t.join("Minimal.css"), "").unwrap();
        std::fs::write(t.join("Old.css"), "").unwrap();
        std::fs::create_dir_all(t.join("Empty")).unwrap();
        let names: Vec<(String, bool)> = installed(d.path()).into_iter().map(|(n, _, l)| (n, l)).collect();
        assert_eq!(names, vec![("Minimal".into(), false), ("Old".into(), true)]);
    }
}
