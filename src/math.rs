//! TeX math typesetting for `$…$` and `$$…$$`: a parser for the commonly
//! used subset of LaTeX math and a box layout after TeX's rules (math
//! styles, atom spacing, fractions, radicals, scripts, limits, stretchy
//! delimiters, matrices and aligned environments).
//!
//! Layout is UI-free: glyph widths come from a [`Measure`]; the result is a
//! list of positioned glyphs, rules and paths for the UI to paint.

/// The font a glyph is drawn in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Font {
    /// Math italic (variables).
    Italic,
    /// Upright serif (digits, operators, function names, `\text`).
    Roman,
    Bold,
    BoldItalic,
    /// Undefined commands, shown in red.
    Error,
}

pub trait Measure {
    /// The advance width of `text` at `size` in `font`.
    fn width(&self, text: &str, size: f32, font: Font) -> f32;
}

pub type Rgb = [u8; 3];

/// Painted output. Coordinates are relative to the box origin on its
/// baseline, with y growing downwards.
#[derive(Debug, Clone, PartialEq)]
pub enum Item {
    Glyph { x: f32, y: f32, text: String, size: f32, font: Font, color: Option<Rgb> },
    Rule { x: f32, y: f32, w: f32, h: f32, color: Option<Rgb> },
    Path { pts: Vec<(f32, f32)>, width: f32, color: Option<Rgb> },
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct MathBox {
    pub w: f32,
    /// Height above the baseline.
    pub asc: f32,
    /// Depth below the baseline.
    pub desc: f32,
    pub items: Vec<Item>,
    /// An equation number from `\tag{…}`.
    pub tag: Option<String>,
}

impl MathBox {
    fn add(&mut self, b: MathBox, dx: f32, dy: f32) {
        for it in b.items {
            self.items.push(match it {
                Item::Glyph { x, y, text, size, font, color } => Item::Glyph { x: x + dx, y: y + dy, text, size, font, color },
                Item::Rule { x, y, w, h, color } => Item::Rule { x: x + dx, y: y + dy, w, h, color },
                Item::Path { pts, width, color } => Item::Path { pts: pts.into_iter().map(|(x, y)| (x + dx, y + dy)).collect(), width, color },
            });
        }
        if self.tag.is_none() {
            self.tag = b.tag;
        }
    }
}

// ---- syntax tree ---------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Class {
    Ord,
    Op,
    Bin,
    Rel,
    Open,
    Close,
    Punct,
    Inner,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Style {
    D,
    T,
    S,
    SS,
}

impl Style {
    fn scale(self) -> f32 {
        match self {
            Style::D | Style::T => 1.0,
            Style::S => 0.7,
            Style::SS => 0.5,
        }
    }
    fn script(self) -> Style {
        match self {
            Style::D | Style::T => Style::S,
            _ => Style::SS,
        }
    }
    fn frac(self) -> Style {
        match self {
            Style::D => Style::T,
            Style::T => Style::S,
            _ => Style::SS,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Accent {
    Glyph(char),
    Over,
    Under,
    Arrow,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Align {
    Center,
    Left,
    Right,
}

#[derive(Debug, Clone, PartialEq)]
struct Env {
    rows: Vec<Vec<Vec<Node>>>,
    open: String,
    close: String,
    /// Column alignment pattern, repeated.
    cols: Vec<Align>,
    /// Space between columns, in em (`aligned` puts none between `r&l`).
    sep: f32,
    display: bool,
}

#[derive(Debug, Clone, PartialEq)]
enum Node {
    Sym { text: String, class: Class, font: Option<Font> },
    Group(Vec<Node>),
    Frac { num: Vec<Node>, den: Vec<Node>, bar: bool, style: Option<Style>, delims: Option<(String, String)> },
    Sqrt { index: Option<Vec<Node>>, body: Vec<Node> },
    Scripts { base: Box<Node>, sup: Option<Vec<Node>>, sub: Option<Vec<Node>> },
    /// `\sum`, `\int`, `\lim`…: `limits` None = by style.
    BigOp { text: String, func: bool, limits: Option<bool>, default_limits: bool },
    Delimited { open: String, close: String, body: Vec<Node> },
    /// `\big(` and friends: a delimiter of a fixed size (in em).
    Sized { delim: String, height: f32, class: Class },
    Text { text: String, font: Font },
    Space(f32),
    Env(Env),
    Accent { mark: Accent, body: Vec<Node> },
    Over { top: Vec<Node>, body: Vec<Node>, under: bool },
    Styled(Style),
    Color(Option<Rgb>),
    FontScope(Font, Vec<Node>),
    Tag(String),
    Error(String),
}

fn sym(text: &str, class: Class) -> Node {
    Node::Sym { text: text.into(), class, font: None }
}

/// Named symbols: (command, text, class).
const SYMBOLS: &[(&str, &str, Class)] = {
    use Class::*;
    &[
        // Greek
        ("alpha", "α", Ord), ("beta", "β", Ord), ("gamma", "γ", Ord), ("delta", "δ", Ord), ("epsilon", "ϵ", Ord), ("varepsilon", "ε", Ord),
        ("zeta", "ζ", Ord), ("eta", "η", Ord), ("theta", "θ", Ord), ("vartheta", "ϑ", Ord), ("iota", "ι", Ord), ("kappa", "κ", Ord),
        ("lambda", "λ", Ord), ("mu", "μ", Ord), ("nu", "ν", Ord), ("xi", "ξ", Ord), ("omicron", "ο", Ord), ("pi", "π", Ord), ("varpi", "ϖ", Ord),
        ("rho", "ρ", Ord), ("varrho", "ϱ", Ord), ("sigma", "σ", Ord), ("varsigma", "ς", Ord), ("tau", "τ", Ord), ("upsilon", "υ", Ord),
        ("phi", "ϕ", Ord), ("varphi", "φ", Ord), ("chi", "χ", Ord), ("psi", "ψ", Ord), ("omega", "ω", Ord),
        ("Gamma", "Γ", Ord), ("Delta", "Δ", Ord), ("Theta", "Θ", Ord), ("Lambda", "Λ", Ord), ("Xi", "Ξ", Ord), ("Pi", "Π", Ord),
        ("Sigma", "Σ", Ord), ("Upsilon", "Υ", Ord), ("Phi", "Φ", Ord), ("Psi", "Ψ", Ord), ("Omega", "Ω", Ord),
        // Binary operators
        ("pm", "±", Bin), ("mp", "∓", Bin), ("times", "×", Bin), ("div", "÷", Bin), ("cdot", "⋅", Bin), ("ast", "∗", Bin), ("star", "⋆", Bin),
        ("circ", "∘", Bin), ("bullet", "∙", Bin), ("oplus", "⊕", Bin), ("ominus", "⊖", Bin), ("otimes", "⊗", Bin), ("oslash", "⊘", Bin),
        ("odot", "⊙", Bin), ("cup", "∪", Bin), ("cap", "∩", Bin), ("sqcup", "⊔", Bin), ("sqcap", "⊓", Bin), ("wedge", "∧", Bin), ("land", "∧", Bin),
        ("vee", "∨", Bin), ("lor", "∨", Bin), ("setminus", "∖", Bin), ("wr", "≀", Bin), ("diamond", "⋄", Bin), ("amalg", "⨿", Bin), ("dagger", "†", Bin),
        ("ddagger", "‡", Bin), ("uplus", "⊎", Bin), ("triangleleft", "◃", Bin), ("triangleright", "▹", Bin), ("bigtriangleup", "△", Bin), ("bigtriangledown", "▽", Bin),
        // Relations
        ("leq", "≤", Rel), ("le", "≤", Rel), ("geq", "≥", Rel), ("ge", "≥", Rel), ("neq", "≠", Rel), ("ne", "≠", Rel), ("leqslant", "⩽", Rel), ("geqslant", "⩾", Rel),
        ("approx", "≈", Rel), ("equiv", "≡", Rel), ("sim", "∼", Rel), ("simeq", "≃", Rel), ("cong", "≅", Rel), ("propto", "∝", Rel), ("asymp", "≍", Rel),
        ("doteq", "≐", Rel), ("in", "∈", Rel), ("notin", "∉", Rel), ("ni", "∋", Rel), ("subset", "⊂", Rel), ("supset", "⊃", Rel), ("subseteq", "⊆", Rel),
        ("supseteq", "⊇", Rel), ("subsetneq", "⊊", Rel), ("supsetneq", "⊋", Rel), ("sqsubseteq", "⊑", Rel), ("sqsupseteq", "⊒", Rel),
        ("to", "→", Rel), ("rightarrow", "→", Rel), ("leftarrow", "←", Rel), ("gets", "←", Rel), ("leftrightarrow", "↔", Rel), ("Rightarrow", "⇒", Rel),
        ("Leftarrow", "⇐", Rel), ("Leftrightarrow", "⇔", Rel), ("iff", "⟺", Rel), ("implies", "⟹", Rel), ("impliedby", "⟸", Rel), ("mapsto", "↦", Rel),
        ("longmapsto", "⟼", Rel), ("longrightarrow", "⟶", Rel), ("longleftarrow", "⟵", Rel), ("longleftrightarrow", "⟷", Rel), ("Longrightarrow", "⟹", Rel),
        ("Longleftarrow", "⟸", Rel), ("Longleftrightarrow", "⟺", Rel), ("uparrow", "↑", Rel), ("downarrow", "↓", Rel), ("updownarrow", "↕", Rel),
        ("Uparrow", "⇑", Rel), ("Downarrow", "⇓", Rel), ("nearrow", "↗", Rel), ("searrow", "↘", Rel), ("swarrow", "↙", Rel), ("nwarrow", "↖", Rel),
        ("hookrightarrow", "↪", Rel), ("hookleftarrow", "↩", Rel), ("rightharpoonup", "⇀", Rel), ("leftharpoonup", "↼", Rel), ("rightleftharpoons", "⇌", Rel),
        ("ll", "≪", Rel), ("gg", "≫", Rel), ("perp", "⊥", Rel), ("mid", "∣", Rel), ("nmid", "∤", Rel), ("parallel", "∥", Rel), ("nparallel", "∦", Rel),
        ("models", "⊨", Rel), ("vdash", "⊢", Rel), ("dashv", "⊣", Rel), ("prec", "≺", Rel), ("succ", "≻", Rel), ("preceq", "⪯", Rel), ("succeq", "⪰", Rel),
        ("lt", "<", Rel), ("gt", ">", Rel), ("coloneqq", "≔", Rel), ("triangleq", "≜", Rel), ("nless", "≮", Rel), ("ngtr", "≯", Rel), ("nleq", "≰", Rel),
        ("ngeq", "≱", Rel), ("nsim", "≁", Rel), ("ncong", "≇", Rel), ("lesssim", "≲", Rel), ("gtrsim", "≳", Rel), ("smile", "⌣", Rel), ("frown", "⌢", Rel),
        // Ordinary symbols
        ("infty", "∞", Ord), ("partial", "∂", Ord), ("nabla", "∇", Ord), ("forall", "∀", Ord), ("exists", "∃", Ord), ("nexists", "∄", Ord),
        ("emptyset", "∅", Ord), ("varnothing", "∅", Ord), ("neg", "¬", Ord), ("lnot", "¬", Ord), ("angle", "∠", Ord), ("measuredangle", "∡", Ord),
        ("triangle", "△", Ord), ("hbar", "ℏ", Ord), ("hslash", "ℏ", Ord), ("ell", "ℓ", Ord), ("wp", "℘", Ord), ("Re", "ℜ", Ord), ("Im", "ℑ", Ord),
        ("aleph", "ℵ", Ord), ("beth", "ℶ", Ord), ("prime", "′", Ord), ("dots", "…", Inner), ("ldots", "…", Inner), ("cdots", "⋯", Inner),
        ("vdots", "⋮", Ord), ("ddots", "⋱", Inner), ("top", "⊤", Ord), ("bot", "⊥", Ord), ("degree", "°", Ord), ("checkmark", "✓", Ord),
        ("square", "□", Ord), ("Box", "□", Ord), ("blacksquare", "■", Ord), ("Diamond", "◇", Ord), ("clubsuit", "♣", Ord), ("diamondsuit", "♢", Ord),
        ("heartsuit", "♡", Ord), ("spadesuit", "♠", Ord), ("flat", "♭", Ord), ("natural", "♮", Ord), ("sharp", "♯", Ord), ("imath", "ı", Ord),
        ("jmath", "ȷ", Ord), ("surd", "√", Ord), ("backslash", "\\", Ord), ("complement", "∁", Ord), ("therefore", "∴", Rel), ("because", "∵", Rel),
        ("colon", ":", Punct), ("ldotp", ".", Punct), ("cdotp", "⋅", Punct), ("S", "§", Ord), ("P", "¶", Ord), ("copyright", "©", Ord),
        ("dag", "†", Ord), ("ddag", "‡", Ord), ("pounds", "£", Ord), ("euro", "€", Ord), ("circledR", "®", Ord), ("varkappa", "ϰ", Ord),
        ("digamma", "ϝ", Ord), ("mho", "℧", Ord), ("Finv", "Ⅎ", Ord), ("eth", "ð", Ord), ("bigstar", "★", Ord), ("lozenge", "◊", Ord),
        // Escapes and delimiters
        ("{", "{", Open), ("}", "}", Close), ("lbrace", "{", Open), ("rbrace", "}", Close), ("langle", "⟨", Open), ("rangle", "⟩", Close),
        ("lceil", "⌈", Open), ("rceil", "⌉", Close), ("lfloor", "⌊", Open), ("rfloor", "⌋", Close), ("lvert", "|", Open), ("rvert", "|", Close),
        ("lVert", "‖", Open), ("rVert", "‖", Close), ("vert", "|", Ord), ("Vert", "‖", Ord), ("|", "‖", Ord), ("lbrack", "[", Open), ("rbrack", "]", Close),
        ("ulcorner", "⌜", Open), ("urcorner", "⌝", Close), ("llcorner", "⌞", Open), ("lrcorner", "⌟", Close), ("lgroup", "⟮", Open), ("rgroup", "⟯", Close),
        ("#", "#", Ord), ("$", "$", Ord), ("%", "%", Ord), ("&", "&", Ord), ("_", "_", Ord),
    ]
};

/// Big operators: (command, glyph, limits in display style).
const BIG_OPS: &[(&str, &str, bool)] = &[
    ("sum", "∑", true), ("prod", "∏", true), ("coprod", "∐", true), ("int", "∫", false), ("iint", "∬", false), ("iiint", "∭", false),
    ("oint", "∮", false), ("oiint", "∯", false), ("bigcup", "⋃", true), ("bigcap", "⋂", true), ("bigoplus", "⨁", true), ("bigotimes", "⨂", true),
    ("bigodot", "⨀", true), ("bigvee", "⋁", true), ("bigwedge", "⋀", true), ("biguplus", "⨄", true), ("bigsqcup", "⨆", true), ("intop", "∫", true),
    ("smallint", "∫", false),
];

/// Operator names: (command, limits in display style).
const FUNCS: &[(&str, bool)] = &[
    ("sin", false), ("cos", false), ("tan", false), ("cot", false), ("sec", false), ("csc", false), ("arcsin", false), ("arccos", false),
    ("arctan", false), ("sinh", false), ("cosh", false), ("tanh", false), ("coth", false), ("log", false), ("ln", false), ("lg", false),
    ("exp", false), ("dim", false), ("ker", false), ("deg", false), ("hom", false), ("arg", false), ("det", true), ("gcd", true), ("min", true),
    ("max", true), ("sup", true), ("inf", true), ("lim", true), ("liminf", true), ("limsup", true), ("Pr", true), ("argmax", true), ("argmin", true),
    ("tr", false), ("Tr", false), ("rank", false), ("sgn", false), ("mod", false),
];

fn named_color(s: &str) -> Option<Rgb> {
    let s = s.trim();
    if let Some(h) = s.strip_prefix('#') {
        let v = u32::from_str_radix(h, 16).ok()?;
        return match h.len() {
            6 => Some([(v >> 16) as u8, (v >> 8) as u8, v as u8]),
            3 => Some([((v >> 8) & 15) as u8 * 17, ((v >> 4) & 15) as u8 * 17, (v & 15) as u8 * 17]),
            _ => None,
        };
    }
    Some(match s.to_ascii_lowercase().as_str() {
        "red" => [0xe0, 0x30, 0x30],
        "green" => [0x20, 0xa0, 0x40],
        "blue" => [0x30, 0x60, 0xe0],
        "orange" => [0xf0, 0x80, 0x10],
        "purple" | "violet" => [0x90, 0x40, 0xd0],
        "magenta" => [0xe0, 0x20, 0xc0],
        "cyan" => [0x10, 0xb0, 0xc0],
        "yellow" => [0xe0, 0xc0, 0x10],
        "teal" => [0x10, 0x90, 0x90],
        "brown" => [0x90, 0x50, 0x20],
        "pink" => [0xf0, 0x70, 0xb0],
        "olive" => [0x80, 0x80, 0x10],
        "lime" => [0x60, 0xd0, 0x20],
        "gray" | "grey" => [0x80, 0x80, 0x80],
        "black" => [0, 0, 0],
        "white" => [0xff, 0xff, 0xff],
        _ => return None,
    })
}

/// Map letters to a Unicode math alphabet (`\mathbb`, `\mathcal`, `\mathfrak`).
fn alphabet(kind: &str, c: char) -> char {
    let exceptions: &[(char, char)] = match kind {
        "mathbb" => &[('C', 'ℂ'), ('H', 'ℍ'), ('N', 'ℕ'), ('P', 'ℙ'), ('Q', 'ℚ'), ('R', 'ℝ'), ('Z', 'ℤ')],
        "mathcal" | "mathscr" => &[('B', 'ℬ'), ('E', 'ℰ'), ('F', 'ℱ'), ('H', 'ℋ'), ('I', 'ℐ'), ('L', 'ℒ'), ('M', 'ℳ'), ('R', 'ℛ'), ('e', 'ℯ'), ('g', 'ℊ'), ('o', 'ℴ')],
        "mathfrak" => &[('C', 'ℭ'), ('H', 'ℌ'), ('I', 'ℑ'), ('R', 'ℜ'), ('Z', 'ℨ')],
        _ => &[],
    };
    if let Some((_, r)) = exceptions.iter().find(|(a, _)| *a == c) {
        return *r;
    }
    let (upper, lower, digit) = match kind {
        "mathbb" => (0x1D538, 0x1D552, Some(0x1D7D8)),
        "mathcal" | "mathscr" => (0x1D49C, 0x1D4B6, None),
        "mathfrak" => (0x1D504, 0x1D51E, None),
        "mathsf" => (0x1D5A0, 0x1D5BA, Some(0x1D7E2)),
        "mathtt" => (0x1D670, 0x1D68A, Some(0x1D7F6)),
        _ => return c,
    };
    let code = match c {
        'A'..='Z' => upper + (c as u32 - 'A' as u32),
        'a'..='z' => lower + (c as u32 - 'a' as u32),
        '0'..='9' => match digit {
            Some(d) => d + (c as u32 - '0' as u32),
            None => return c,
        },
        _ => return c,
    };
    char::from_u32(code).unwrap_or(c)
}

// ---- parser ----------------------------------------------------------------

struct Parser {
    c: Vec<char>,
    i: usize,
}

impl Parser {
    fn peek(&self) -> Option<char> {
        self.c.get(self.i).copied()
    }
    fn skip_ws(&mut self) {
        while self.peek().is_some_and(char::is_whitespace) {
            self.i += 1;
        }
    }
    fn at_cmd(&self, name: &str) -> bool {
        if self.peek() != Some('\\') {
            return false;
        }
        let n: Vec<char> = name.chars().collect();
        let end = self.i + 1 + n.len();
        end <= self.c.len() && self.c[self.i + 1..end] == n[..] && !self.c.get(end).is_some_and(|c| c.is_ascii_alphabetic())
    }
    /// A command name after `\`.
    fn cmd(&mut self) -> String {
        self.i += 1;
        let start = self.i;
        while self.peek().is_some_and(|c| c.is_ascii_alphabetic()) {
            self.i += 1;
        }
        if self.i == start {
            self.i += 1;
            return self.c.get(start).map(|c| c.to_string()).unwrap_or_default();
        }
        let s: String = self.c[start..self.i].iter().collect();
        // `\operatorname*` and starred environments.
        if self.peek() == Some('*') && matches!(s.as_str(), "operatorname") {
            self.i += 1;
        }
        s
    }
    /// The raw text of a `{…}` argument (or a single character).
    fn raw_arg(&mut self) -> String {
        self.skip_ws();
        if self.peek() != Some('{') {
            if self.peek() == Some('\\') {
                let s = self.i;
                self.cmd();
                return self.c[s..self.i].iter().collect();
            }
            return self.next_char().map(String::from).unwrap_or_default();
        }
        self.i += 1;
        let start = self.i;
        let mut depth = 1;
        while let Some(c) = self.peek() {
            match c {
                '\\' => self.i += 1,
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                _ => {}
            }
            self.i += 1;
        }
        let s: String = self.c[start..self.i.min(self.c.len())].iter().collect();
        self.i += 1;
        s
    }
    fn next_char(&mut self) -> Option<char> {
        let c = self.peek();
        self.i += 1;
        c
    }
    /// `[…]` optional argument, raw.
    fn opt_arg(&mut self) -> Option<String> {
        self.skip_ws();
        if self.peek() != Some('[') {
            return None;
        }
        self.i += 1;
        let start = self.i;
        let mut depth = 0;
        while let Some(c) = self.peek() {
            match c {
                '{' => depth += 1,
                '}' => depth -= 1,
                ']' if depth == 0 => break,
                _ => {}
            }
            self.i += 1;
        }
        let s = self.c[start..self.i.min(self.c.len())].iter().collect();
        self.i += 1;
        Some(s)
    }
    /// One argument, parsed.
    fn arg(&mut self) -> Vec<Node> {
        self.skip_ws();
        match self.peek() {
            Some('{') => {
                self.i += 1;
                let v = self.list();
                if self.peek() == Some('}') {
                    self.i += 1;
                }
                v
            }
            None => vec![],
            _ => self.atom().into_iter().collect(),
        }
    }
    /// A delimiter after `\left`, `\right`, `\big`…
    fn delim(&mut self) -> String {
        self.skip_ws();
        match self.peek() {
            Some('\\') => {
                let n = self.cmd();
                match SYMBOLS.iter().find(|(k, _, _)| *k == n) {
                    Some((_, t, _)) => t.to_string(),
                    None => match n.as_str() {
                        "|" => "‖".into(),
                        "backslash" => "\\".into(),
                        _ => String::new(),
                    },
                }
            }
            Some('.') => {
                self.i += 1;
                String::new()
            }
            Some(c) => {
                self.i += 1;
                c.to_string()
            }
            None => String::new(),
        }
    }
    /// Parse until `}`, `&`, `\\`, `\right`, `\end` or the end.
    fn list(&mut self) -> Vec<Node> {
        let mut out = vec![];
        loop {
            self.skip_ws();
            match self.peek() {
                None | Some('}') | Some('&') => break,
                Some('\\') if self.c.get(self.i + 1) == Some(&'\\') => break,
                Some('\\') if self.at_cmd("right") || self.at_cmd("end") || self.at_cmd("cr") => break,
                Some('\\') if self.at_cmd("middle") => {
                    self.cmd();
                    let d = self.delim();
                    out.push(Node::Sized { delim: d, height: 0.0, class: Class::Rel });
                    continue;
                }
                _ => {}
            }
            let Some(mut n) = self.atom() else { continue };
            // Scripts and primes.
            {
                let (mut sup, mut sub) = (None::<Vec<Node>>, None::<Vec<Node>>);
                let mut any = false;
                loop {
                    self.skip_ws();
                    match self.peek() {
                        Some('^') => {
                            self.i += 1;
                            let a = self.arg();
                            sup.get_or_insert_with(Vec::new).extend(a);
                            any = true;
                        }
                        Some('_') => {
                            self.i += 1;
                            sub = Some(self.arg());
                            any = true;
                        }
                        Some('\'') => {
                            self.i += 1;
                            sup.get_or_insert_with(Vec::new).push(sym("′", Class::Ord));
                            any = true;
                        }
                        Some('\\') if self.at_cmd("limits") || self.at_cmd("nolimits") => {
                            let l = self.cmd() == "limits";
                            if let Node::BigOp { limits, .. } = &mut n {
                                *limits = Some(l);
                            }
                        }
                        _ => break,
                    }
                }
                if any {
                    n = Node::Scripts { base: Box::new(n), sup, sub };
                }
            }
            out.push(n);
        }
        out
    }
    fn atom(&mut self) -> Option<Node> {
        self.skip_ws();
        let c = self.peek()?;
        match c {
            '{' => {
                self.i += 1;
                let v = self.list();
                if self.peek() == Some('}') {
                    self.i += 1;
                }
                Some(Node::Group(v))
            }
            '\\' => self.command(),
            '^' | '_' => {
                // A script with no base.
                Some(Node::Group(vec![]))
            }
            '~' => {
                self.i += 1;
                Some(Node::Space(0.33))
            }
            _ => {
                self.i += 1;
                Some(char_node(c))
            }
        }
    }
    fn command(&mut self) -> Option<Node> {
        let name = self.cmd();
        let n = name.as_str();
        if let Some((_, t, class)) = SYMBOLS.iter().find(|(k, _, _)| *k == n) {
            return Some(sym(t, *class));
        }
        if let Some((_, t, lim)) = BIG_OPS.iter().find(|(k, _, _)| *k == n) {
            return Some(Node::BigOp { text: t.to_string(), func: false, limits: None, default_limits: *lim });
        }
        if let Some((_, lim)) = FUNCS.iter().find(|(k, _)| *k == n) {
            let text = match n {
                "liminf" => "lim inf",
                "limsup" => "lim sup",
                "argmax" => "arg max",
                "argmin" => "arg min",
                _ => n,
            };
            return Some(Node::BigOp { text: text.into(), func: true, limits: None, default_limits: *lim });
        }
        Some(match n {
            "frac" | "dfrac" | "tfrac" | "cfrac" | "binom" | "dbinom" | "tbinom" => {
                let num = self.arg();
                let den = self.arg();
                let style = match n {
                    "dfrac" | "cfrac" | "dbinom" => Some(Style::D),
                    "tfrac" | "tbinom" => Some(Style::T),
                    _ => None,
                };
                let binom = n.ends_with("binom");
                Node::Frac { num, den, bar: !binom, style, delims: binom.then(|| ("(".into(), ")".into())) }
            }
            "over" | "choose" => Node::Error(format!("\\{n}")),
            "sqrt" => {
                let index = self.opt_arg().map(|s| parse(&s));
                Node::Sqrt { index, body: self.arg() }
            }
            "left" => {
                let open = self.delim();
                let body = self.list();
                let close = if self.at_cmd("right") {
                    self.cmd();
                    self.delim()
                } else {
                    String::new()
                };
                Node::Delimited { open, close, body }
            }
            "right" => {
                self.delim();
                Node::Group(vec![])
            }
            "big" | "Big" | "bigg" | "Bigg" | "bigl" | "Bigl" | "biggl" | "Biggl" | "bigr" | "Bigr" | "biggr" | "Biggr" | "bigm" | "Bigm" | "biggm" | "Biggm" => {
                let height = match n.trim_end_matches(['l', 'r', 'm']) {
                    "big" => 1.2,
                    "Big" => 1.8,
                    "bigg" => 2.4,
                    _ => 3.0,
                };
                let d = self.delim();
                let class = match n.chars().last() {
                    Some('l') => Class::Open,
                    Some('r') => Class::Close,
                    Some('m') => Class::Rel,
                    _ => Class::Ord,
                };
                Node::Sized { delim: d, height, class }
            }
            "text" | "textrm" | "textnormal" | "mbox" | "hbox" | "textup" | "textsf" | "texttt" => Node::Text { text: self.raw_arg(), font: Font::Roman },
            "textbf" => Node::Text { text: self.raw_arg(), font: Font::Bold },
            "textit" | "emph" => Node::Text { text: self.raw_arg(), font: Font::Italic },
            "operatorname" => {
                let t = self.raw_arg();
                Node::BigOp { text: t, func: true, limits: None, default_limits: false }
            }
            "mathrm" | "rm" | "mathup" => Node::FontScope(Font::Roman, self.arg()),
            "mathbf" | "bf" => Node::FontScope(Font::Bold, self.arg()),
            "mathit" | "it" => Node::FontScope(Font::Italic, self.arg()),
            "boldsymbol" | "bm" | "pmb" => Node::FontScope(Font::BoldItalic, self.arg()),
            "mathbb" | "mathcal" | "mathscr" | "mathfrak" | "mathsf" | "mathtt" | "Bbb" => {
                let kind = if n == "Bbb" { "mathbb" } else { n };
                let raw = self.raw_arg();
                let t: String = raw.chars().filter(|c| !c.is_whitespace()).map(|c| alphabet(kind, c)).collect();
                Node::FontScope(Font::Roman, t.chars().map(|c| Node::Sym { text: c.to_string(), class: Class::Ord, font: Some(Font::Roman) }).collect())
            }
            "displaystyle" => Node::Styled(Style::D),
            "textstyle" => Node::Styled(Style::T),
            "scriptstyle" => Node::Styled(Style::S),
            "scriptscriptstyle" => Node::Styled(Style::SS),
            "color" => Node::Color(named_color(&self.raw_arg())),
            "textcolor" | "colorbox" => {
                let c = named_color(&self.raw_arg());
                let mut body = vec![Node::Color(c)];
                body.extend(self.arg());
                Node::Group(body)
            }
            "hat" | "widehat" => Node::Accent { mark: Accent::Glyph('ˆ'), body: self.arg() },
            "tilde" | "widetilde" => Node::Accent { mark: Accent::Glyph('˜'), body: self.arg() },
            "dot" => Node::Accent { mark: Accent::Glyph('˙'), body: self.arg() },
            "ddot" => Node::Accent { mark: Accent::Glyph('¨'), body: self.arg() },
            "acute" => Node::Accent { mark: Accent::Glyph('´'), body: self.arg() },
            "grave" => Node::Accent { mark: Accent::Glyph('`'), body: self.arg() },
            "breve" => Node::Accent { mark: Accent::Glyph('˘'), body: self.arg() },
            "check" => Node::Accent { mark: Accent::Glyph('ˇ'), body: self.arg() },
            "bar" | "overline" => Node::Accent { mark: Accent::Over, body: self.arg() },
            "underline" => Node::Accent { mark: Accent::Under, body: self.arg() },
            "vec" | "overrightarrow" => Node::Accent { mark: Accent::Arrow, body: self.arg() },
            "overset" | "stackrel" => {
                let top = self.arg();
                Node::Over { top, body: self.arg(), under: false }
            }
            "underset" => {
                let top = self.arg();
                Node::Over { top, body: self.arg(), under: true }
            }
            "overbrace" => {
                let body = self.arg();
                Node::Accent { mark: Accent::Over, body }
            }
            "underbrace" => {
                let body = self.arg();
                Node::Accent { mark: Accent::Under, body }
            }
            "not" => {
                // `\not=` → ≠; otherwise overlay a slash.
                self.skip_ws();
                let next = self.atom();
                match next {
                    Some(Node::Sym { text, class, font }) => {
                        let t = match text.as_str() {
                            "=" => "≠".into(),
                            "∈" => "∉".into(),
                            "<" => "≮".into(),
                            ">" => "≯".into(),
                            "≤" => "≰".into(),
                            "≥" => "≱".into(),
                            "≡" => "≢".into(),
                            "⊂" => "⊄".into(),
                            "⊃" => "⊅".into(),
                            "∼" => "≁".into(),
                            _ => format!("{text}\u{338}"),
                        };
                        Node::Sym { text: t, class, font }
                    }
                    Some(other) => other,
                    None => sym("/", Class::Ord),
                }
            }
            "," | "thinspace" => Node::Space(3.0 / 18.0),
            ":" | ">" | "medspace" => Node::Space(4.0 / 18.0),
            ";" | "thickspace" => Node::Space(5.0 / 18.0),
            "!" | "negthinspace" => Node::Space(-3.0 / 18.0),
            " " => Node::Space(0.33),
            "quad" => Node::Space(1.0),
            "qquad" => Node::Space(2.0),
            "enspace" => Node::Space(0.5),
            "hspace" | "kern" | "mkern" | "hskip" | "mskip" => {
                let a = self.raw_arg();
                let v: f32 = a.trim_end_matches(|c: char| c.is_alphabetic()).trim().parse().unwrap_or(0.0);
                let unit = if a.ends_with("mu") { 1.0 / 18.0 } else if a.ends_with("ex") { 0.43 } else if a.ends_with("pt") { 0.1 } else { 1.0 };
                Node::Space(v * unit)
            }
            "phantom" | "hphantom" | "vphantom" => {
                let body = self.arg();
                let mut v = vec![Node::Color(Some([1, 2, 3]))];
                v.extend(body);
                Node::Group(vec![Node::FontScope(Font::Roman, v)])
            }
            "begin" => self.env(),
            "tag" | "tag*" => Node::Tag(self.raw_arg()),
            "label" | "nonumber" | "notag" | "displaylimits" | "limits" | "nolimits" | "relax" | "strut" | "allowbreak" | "nobreak" | "notag*" => {
                if n == "label" {
                    self.raw_arg();
                }
                Node::Group(vec![])
            }
            "pmod" => {
                let a = self.arg();
                let mut v = vec![Node::Space(1.0), sym("(", Class::Open), Node::BigOp { text: "mod".into(), func: true, limits: None, default_limits: false }, Node::Space(6.0 / 18.0)];
                v.extend(a);
                v.push(sym(")", Class::Close));
                Node::Group(v)
            }
            "bmod" => Node::Sym { text: "mod".into(), class: Class::Bin, font: Some(Font::Roman) },
            "boxed" | "fbox" => Node::Group(self.arg()),
            "ce" | "pu" => Node::Text { text: self.raw_arg(), font: Font::Roman },
            _ => Node::Error(format!("\\{n}")),
        })
    }
    fn env(&mut self) -> Node {
        let name = self.raw_arg();
        let name = name.trim_end_matches('*');
        if name == "array" || name == "alignat" || name == "subarray" {
            self.raw_arg();
        }
        let (open, close, cols, sep, display) = match name {
            "matrix" | "smallmatrix" => ("", "", vec![Align::Center], 1.0, false),
            "pmatrix" => ("(", ")", vec![Align::Center], 1.0, false),
            "bmatrix" => ("[", "]", vec![Align::Center], 1.0, false),
            "Bmatrix" => ("{", "}", vec![Align::Center], 1.0, false),
            "vmatrix" => ("|", "|", vec![Align::Center], 1.0, false),
            "Vmatrix" => ("‖", "‖", vec![Align::Center], 1.0, false),
            "cases" => ("{", "", vec![Align::Left], 1.0, false),
            "dcases" => ("{", "", vec![Align::Left], 1.0, true),
            "rcases" => ("", "}", vec![Align::Left], 1.0, false),
            "aligned" | "align" | "split" | "alignat" | "flalign" | "eqnarray" => ("", "", vec![Align::Right, Align::Left], 0.0, true),
            "gathered" | "gather" | "equation" | "multline" => ("", "", vec![Align::Center], 0.0, true),
            "array" | "subarray" => ("", "", vec![Align::Center], 1.0, false),
            _ => ("", "", vec![Align::Center], 1.0, false),
        };
        let pairs = cols.len() == 2;
        let mut rows: Vec<Vec<Vec<Node>>> = vec![vec![]];
        loop {
            let mut cell = self.list();
            let col = rows.last().map_or(0, Vec::len);
            // `&=`: the right-hand column starts after an empty atom, so
            // relations keep their spacing.
            if pairs && col % 2 == 1 {
                cell.insert(0, Node::Group(vec![]));
            }
            rows.last_mut().unwrap().push(cell);
            match self.peek() {
                Some('&') => self.i += 1,
                Some('\\') if self.c.get(self.i + 1) == Some(&'\\') => {
                    self.i += 2;
                    self.opt_arg();
                    rows.push(vec![]);
                }
                Some('\\') if self.at_cmd("cr") => {
                    self.cmd();
                    rows.push(vec![]);
                }
                Some('\\') if self.at_cmd("end") => {
                    self.cmd();
                    self.raw_arg();
                    break;
                }
                Some('}') => self.i += 1,
                _ => break,
            }
        }
        // A trailing `\\` leaves an empty row.
        if rows.len() > 1 && rows.last().is_some_and(|r| r.iter().all(Vec::is_empty)) {
            rows.pop();
        }
        // Column separators in matrices are spacing, aligned pairs have none.
        let pair_sep = if pairs { 2.0 } else { sep };
        Node::Env(Env { rows, open: open.into(), close: close.into(), cols, sep: pair_sep, display })
    }
}

fn char_node(c: char) -> Node {
    let (t, class) = match c {
        '+' => ("+".to_string(), Class::Bin),
        '-' => ("−".to_string(), Class::Bin),
        '*' => ("∗".to_string(), Class::Bin),
        '=' | '<' | '>' | ':' => (c.to_string(), Class::Rel),
        ',' | ';' => (c.to_string(), Class::Punct),
        '(' | '[' => (c.to_string(), Class::Open),
        ')' | ']' => (c.to_string(), Class::Close),
        '|' => ("|".to_string(), Class::Ord),
        _ => (c.to_string(), Class::Ord),
    };
    Node::Sym { text: t, class, font: None }
}

fn parse(tex: &str) -> Vec<Node> {
    let mut p = Parser { c: tex.chars().collect(), i: 0 };
    let mut out = vec![];
    while p.i < p.c.len() {
        out.extend(p.list());
        // Stray `}`, `&`, `\\` or `\right` at the top level.
        if p.i < p.c.len() {
            if p.at_cmd("right") || p.at_cmd("end") {
                p.cmd();
                p.delim();
            } else if p.peek() == Some('\\') {
                p.i += 2;
            } else {
                p.i += 1;
            }
        }
    }
    out
}

// ---- layout ----------------------------------------------------------------

#[derive(Clone, Copy)]
struct St {
    style: Style,
    font: Option<Font>,
    color: Option<Rgb>,
}

struct Cx<'a> {
    m: &'a dyn Measure,
    em: f32,
}

/// Rough ink extents of glyphs, in em: (ascent, descent).
fn extents(text: &str, font: Font) -> (f32, f32) {
    let mut asc: f32 = 0.0;
    let mut desc: f32 = 0.0;
    for c in text.chars() {
        let a = if "acemnorsuvwxzıȷαεϵιικμνοπσςτυωϖ".contains(c) {
            0.45
        } else if "+−=×÷⋅∗∘∙<>≤≥≠≈≡∼≃≅∝±∓~:".contains(c) {
            0.58
        } else if "()[]{}|‖⟨⟩⌈⌉⌊⌋∑∏∫∬∮⋃⋂".contains(c) {
            0.75
        } else if c == ' ' {
            0.0
        } else {
            0.7
        };
        let d = if "()[]{}|‖⟨⟩⌈⌉⌊⌋".contains(c) {
            0.25
        } else if "gjpqyβγζημξρφϕχψς,;∫".contains(c) || (font != Font::Italic && c == 'Q') {
            0.22
        } else if "∑∏∐⋃⋂⨁⨂".contains(c) {
            0.25
        } else {
            0.0
        };
        asc = asc.max(a);
        desc = desc.max(d);
    }
    (asc, desc)
}

fn is_letter(c: char) -> bool {
    c.is_alphabetic()
}

impl Cx<'_> {
    fn size(&self, st: St) -> f32 {
        self.em * st.style.scale()
    }
    fn glyph(&self, text: &str, font: Font, size: f32, color: Option<Rgb>) -> MathBox {
        let w = self.m.width(text, size, font);
        let (a, d) = extents(text, font);
        MathBox { w, asc: a * size, desc: d * size, items: vec![Item::Glyph { x: 0.0, y: 0.0, text: text.into(), size, font, color }], tag: None }
    }
    fn sym_font(&self, text: &str, explicit: Option<Font>, st: St) -> Font {
        if let Some(f) = explicit {
            return f;
        }
        let first = text.chars().next().unwrap_or(' ');
        let letter = text.chars().count() == 1 && is_letter(first);
        // Lowercase Greek and Latin letters are italic; capitals of Greek upright.
        let italic_default = letter && (first.is_ascii_alphabetic() || (first.is_lowercase() && !first.is_ascii()));
        match st.font {
            Some(Font::Bold) => {
                if letter || first.is_ascii_digit() {
                    Font::Bold
                } else {
                    Font::Roman
                }
            }
            Some(Font::BoldItalic) => {
                if italic_default {
                    Font::BoldItalic
                } else {
                    Font::Bold
                }
            }
            Some(Font::Roman) => Font::Roman,
            Some(Font::Italic) => {
                if letter {
                    Font::Italic
                } else {
                    Font::Roman
                }
            }
            _ => {
                if italic_default {
                    Font::Italic
                } else {
                    Font::Roman
                }
            }
        }
    }

    fn list(&self, nodes: &[Node], st: St) -> MathBox {
        let mut st = st;
        let mut parts: Vec<(MathBox, Class)> = vec![];
        let mut tag = None;
        for n in nodes {
            match n {
                Node::Styled(s) => st.style = *s,
                Node::Color(c) => st.color = *c,
                Node::Tag(t) => tag = Some(t.clone()),
                _ => parts.push(self.node(n, st)),
            }
        }
        // Binary operators in a position where they cannot be binary are
        // ordinary (a leading minus, `(-1)`, `= -x`).
        for i in 0..parts.len() {
            if parts[i].1 == Class::Bin {
                let prev = if i == 0 { None } else { Some(parts[i - 1].1) };
                let next = parts.get(i + 1).map(|p| p.1);
                if prev.is_none_or(|c| matches!(c, Class::Bin | Class::Op | Class::Rel | Class::Open | Class::Punct)) || next.is_none_or(|c| matches!(c, Class::Rel | Class::Close | Class::Punct)) {
                    parts[i].1 = Class::Ord;
                }
            }
        }
        let size = self.size(st);
        let script = st.style >= Style::S;
        let mut out = MathBox::default();
        let mut prev: Option<Class> = None;
        for (b, class) in parts {
            if let Some(p) = prev {
                out.w += spacing(p, class, script) * size;
            }
            out.asc = out.asc.max(b.asc);
            out.desc = out.desc.max(b.desc);
            let x = out.w;
            out.w += b.w;
            out.add(b, x, 0.0);
            prev = Some(class);
        }
        if tag.is_some() {
            out.tag = tag;
        }
        out
    }

    fn node(&self, n: &Node, st: St) -> (MathBox, Class) {
        let size = self.size(st);
        let axis = 0.25 * size;
        let rule = (0.05 * size).max(1.0);
        match n {
            Node::Sym { text, class, font } => {
                let f = self.sym_font(text, *font, st);
                let mut b = self.glyph(text, f, size, st.color);
                // Relations and operators get a hair of side bearing.
                if *class == Class::Ord && f == Font::Italic {
                    b.w += 0.02 * size;
                }
                (b, *class)
            }
            Node::Group(v) => (self.list(v, st), Class::Ord),
            Node::FontScope(f, v) => (self.list(v, St { font: Some(*f), ..st }), Class::Ord),
            Node::Text { text, font } => {
                let f = if st.font == Some(Font::Bold) { Font::Bold } else { *font };
                (self.glyph(text, f, size, st.color), Class::Ord)
            }
            Node::Error(t) => (self.glyph(t, Font::Error, size, Some([0xe0, 0x30, 0x30])), Class::Ord),
            Node::Space(em) => (MathBox { w: em * size, ..Default::default() }, Class::Ord),
            Node::Styled(_) | Node::Color(_) | Node::Tag(_) => (MathBox::default(), Class::Ord),
            Node::Frac { num, den, bar, style, delims } => {
                let inner = style.map_or(st.style.frac(), |s| s.frac());
                let outer = style.unwrap_or(st.style);
                let size = self.em * outer.scale();
                let axis = 0.25 * size;
                let n = self.list(num, St { style: inner, ..st });
                let d = self.list(den, St { style: inner, ..st });
                let th = if *bar { (0.06 * size).max(1.0) } else { 0.0 };
                let gap = if outer == Style::D { 0.2 * size } else { 0.12 * size };
                let pad = 0.12 * size;
                let w = n.w.max(d.w) + 2.0 * pad;
                let ny = -(axis + th / 2.0 + gap + n.desc);
                let dy = -axis + th / 2.0 + gap + d.asc;
                let mut b = MathBox { w, asc: -ny + n.asc, desc: dy + d.desc, ..Default::default() };
                let (nw, dw) = (n.w, d.w);
                b.add(n, (w - nw) / 2.0, ny);
                b.add(d, (w - dw) / 2.0, dy);
                if *bar {
                    b.items.push(Item::Rule { x: pad * 0.5, y: -axis - th / 2.0, w: w - pad, h: th, color: st.color });
                }
                match delims {
                    Some((o, c)) => (self.wrap(b, o, c, St { style: outer, ..st }, None), Class::Inner),
                    None => (b, Class::Inner),
                }
            }
            Node::Sqrt { index, body } => {
                let b = self.list(body, st);
                let gap = if st.style == Style::D { 0.18 * size } else { 0.12 * size };
                let th = rule;
                let top = b.asc.max(0.45 * size) + gap + th;
                let bottom = b.desc.max(0.0) + 0.05 * size;
                let h = top + bottom;
                let sw = 0.55 * size + 0.08 * h;
                let ix = index.as_ref().map(|v| self.list(v, St { style: Style::SS, ..st }));
                let shift = ix.as_ref().map_or(0.0, |i| (i.w - 0.45 * sw).max(0.0));
                let mut out = MathBox { w: shift + sw + b.w + 0.1 * size, asc: top + 0.02 * size, desc: bottom, ..Default::default() };
                let s = h.min(size);
                let x0 = shift;
                out.items.push(Item::Path {
                    pts: vec![
                        (x0, bottom - 0.42 * s),
                        (x0 + 0.12 * sw, bottom - 0.5 * s),
                        (x0 + 0.45 * sw, bottom),
                        (x0 + sw, -top + th / 2.0),
                        (x0 + sw + b.w + 0.1 * size, -top + th / 2.0),
                    ],
                    width: th * 1.1,
                    color: st.color,
                });
                if let Some(i) = ix {
                    let iy = bottom - 0.55 * s - i.desc - 0.15 * h.max(size);
                    out.asc = out.asc.max(-iy + i.asc);
                    out.add(i, 0.0, iy.min(-0.35 * size));
                }
                out.add(b, x0 + sw + 0.05 * size, 0.0);
                (out, Class::Ord)
            }
            Node::BigOp { text, func, .. } => (self.big_op(text, *func, st), Class::Op),
            Node::Scripts { base, sup, sub } => {
                let (b, class) = self.node(base, st);
                let limits = match &**base {
                    Node::BigOp { limits, default_limits, .. } => limits.unwrap_or(*default_limits && st.style == Style::D),
                    _ => false,
                };
                let ss = St { style: st.style.script(), ..st };
                let sup = sup.as_ref().map(|v| self.list(v, ss));
                let sub = sub.as_ref().map(|v| self.list(v, ss));
                if limits {
                    return (self.limits(b, sup, sub, size), class);
                }
                // Single-glyph bases measure from their ink, groups from
                // their box.
                let mut u = 0.0f32;
                let mut v = 0.0f32;
                let x = b.w;
                let mut out = MathBox { w: b.w, asc: b.asc, desc: b.desc, ..Default::default() };
                let is_int = matches!(&**base, Node::BigOp { text, .. } if text.contains('∫') || text.contains('∮'));
                out.add(b.clone(), 0.0, 0.0);
                let space = 0.05 * size;
                if let Some(s) = &sup {
                    u = (b.asc - 0.25 * size).max(if st.style == Style::D { 0.41 } else { 0.36 } * size).max(s.desc + 0.11 * size);
                }
                if let Some(s) = &sub {
                    v = (b.desc + 0.05 * size).max(0.15 * size).max(s.asc - 0.36 * size);
                }
                if let (Some(p), Some(q)) = (&sup, &sub) {
                    let gap = (u - p.desc) - (q.asc - v);
                    if gap < 0.16 * size {
                        v += 0.16 * size - gap;
                    }
                }
                let mut w = 0.0f32;
                if let Some(s) = sup {
                    out.asc = out.asc.max(u + s.asc);
                    w = w.max(s.w);
                    out.add(s, x + if is_int { 0.1 * size } else { 0.0 }, -u);
                }
                if let Some(s) = sub {
                    out.desc = out.desc.max(v + s.desc);
                    w = w.max(s.w);
                    out.add(s, x - if is_int { 0.15 * size } else { 0.0 }, v);
                }
                out.w = x + w + space;
                (out, class)
            }
            Node::Delimited { open, close, body } => {
                let b = self.list(body, st);
                // `\middle` delimiters stretch to the body too.
                let b = self.stretch_middles(b, body, st);
                (self.wrap(b, open, close, st, None), Class::Inner)
            }
            Node::Sized { delim, height, class } => {
                if *height == 0.0 {
                    return (MathBox { w: 0.0, ..Default::default() }, *class);
                }
                let h = height * size;
                let half = h / 2.0;
                let b = self.delim_box(delim, half - axis, half + axis, st);
                (b, *class)
            }
            Node::Accent { mark, body } => {
                let b = self.list(body, st);
                let mut out = MathBox { w: b.w, asc: b.asc, desc: b.desc, ..Default::default() };
                match mark {
                    Accent::Over => {
                        let y = -(b.asc.max(0.45 * size) + 0.12 * size);
                        out.items.push(Item::Rule { x: 0.0, y: y - rule, w: b.w, h: rule, color: st.color });
                        out.asc = -y + rule + 0.04 * size;
                    }
                    Accent::Under => {
                        let y = b.desc + 0.12 * size;
                        out.items.push(Item::Rule { x: 0.0, y, w: b.w, h: rule, color: st.color });
                        out.desc = y + rule + 0.04 * size;
                    }
                    Accent::Arrow => {
                        let y = -(b.asc.max(0.45 * size) + 0.18 * size);
                        let w = b.w.max(0.5 * size);
                        let x0 = (b.w - w) / 2.0;
                        let hd = 0.12 * size;
                        out.items.push(Item::Path { pts: vec![(x0, y), (x0 + w, y)], width: rule, color: st.color });
                        out.items.push(Item::Path { pts: vec![(x0 + w - hd, y - hd * 0.8), (x0 + w, y), (x0 + w - hd, y + hd * 0.8)], width: rule, color: st.color });
                        out.asc = -y + hd;
                    }
                    Accent::Glyph(c) => {
                        let a = self.glyph(&c.to_string(), Font::Roman, size, st.color);
                        // Accents sit over the ink; on italic letters a
                        // little to the right.
                        let skew = if matches!(body.as_slice(), [Node::Sym { .. }]) { 0.08 * size } else { 0.0 };
                        let y = -(b.asc.max(0.45 * size) - 0.45 * size) - 0.02 * size;
                        out.asc = out.asc.max(-y + 0.75 * size);
                        let aw = a.w;
                        out.add(a, (b.w - aw) / 2.0 + skew, y);
                    }
                }
                out.add(b, 0.0, 0.0);
                (out, Class::Ord)
            }
            Node::Over { top, body, under } => {
                let b = self.list(body, st);
                let bnode_class = match body.as_slice() {
                    [Node::Sym { class, .. }] => *class,
                    _ => Class::Ord,
                };
                let t = self.list(top, St { style: st.style.script(), ..st });
                let w = b.w.max(t.w);
                let mut out = MathBox { w, asc: b.asc, desc: b.desc, ..Default::default() };
                let tw = t.w;
                if *under {
                    let y = b.desc + 0.1 * size + t.asc;
                    out.desc = y + t.desc;
                    out.add(t, (w - tw) / 2.0, y);
                } else {
                    let y = -(b.asc + 0.1 * size + t.desc);
                    out.asc = -y + t.asc;
                    out.add(t, (w - tw) / 2.0, y);
                }
                let bw = b.w;
                out.add(b, (w - bw) / 2.0, 0.0);
                (out, bnode_class)
            }
            Node::Env(e) => (self.env(e, st), Class::Inner),
        }
    }

    fn stretch_middles(&self, mut b: MathBox, body: &[Node], st: St) -> MathBox {
        if !body.iter().any(|n| matches!(n, Node::Sized { height, .. } if *height == 0.0)) {
            return b;
        }
        // Lay out again with the middles as stretchy delimiters of the
        // body's size.
        let axis = 0.25 * self.size(st);
        let (up, down) = (b.asc - axis, b.desc + axis);
        let half = up.max(down);
        let mut out = MathBox::default();
        let mut x = 0.0;
        let mut seg: Vec<Node> = vec![];
        let flush = |seg: &mut Vec<Node>, out: &mut MathBox, x: &mut f32| {
            let s = self.list(seg, st);
            out.asc = out.asc.max(s.asc);
            out.desc = out.desc.max(s.desc);
            let w = s.w;
            out.add(s, *x, 0.0);
            *x += w;
            seg.clear();
        };
        for n in body {
            if let Node::Sized { delim, height, .. } = n
                && *height == 0.0
            {
                flush(&mut seg, &mut out, &mut x);
                let d = self.delim_box(delim, half, half, st);
                let pad = 0.2 * self.size(st);
                let w = d.w;
                out.add(d, x + pad, 0.0);
                x += w + 2.0 * pad;
                continue;
            }
            seg.push(n.clone());
        }
        flush(&mut seg, &mut out, &mut x);
        out.w = x;
        b = out;
        b
    }

    fn big_op(&self, text: &str, func: bool, st: St) -> MathBox {
        let size = self.size(st);
        if func {
            let mut b = self.glyph(text, Font::Roman, size, st.color);
            b.asc = 0.7 * size;
            return b;
        }
        let integral = text.contains('∫') || text.contains('∬') || text.contains('∭') || text.contains('∮') || text.contains('∯');
        let gs = match (st.style, integral) {
            (Style::D, true) => 2.0 * size,
            (Style::D, false) => 1.45 * size,
            (_, true) => 1.3 * size,
            _ => 1.05 * size,
        };
        let mut b = self.glyph(text, Font::Roman, gs, st.color);
        // Centre on the math axis.
        let (a, d) = if integral { (0.78, 0.3) } else { (0.75, 0.25) };
        let y = ((a - d) / 2.0) * gs - 0.25 * size;
        b.asc = a * gs - y;
        b.desc = d * gs + y;
        if let Some(Item::Glyph { y: gy, .. }) = b.items.first_mut() {
            *gy = y;
        }
        b
    }

    fn limits(&self, b: MathBox, sup: Option<MathBox>, sub: Option<MathBox>, size: f32) -> MathBox {
        let w = b.w.max(sup.as_ref().map_or(0.0, |s| s.w)).max(sub.as_ref().map_or(0.0, |s| s.w));
        let mut out = MathBox { w, asc: b.asc, desc: b.desc, ..Default::default() };
        let gap = 0.12 * size;
        if let Some(s) = sup {
            let y = -(b.asc + gap + s.desc);
            out.asc = -y + s.asc;
            let sw = s.w;
            out.add(s, (w - sw) / 2.0, y);
        }
        if let Some(s) = sub {
            let y = b.desc + gap + s.asc;
            out.desc = y + s.desc;
            let sw = s.w;
            out.add(s, (w - sw) / 2.0, y);
        }
        let bw = b.w;
        out.add(b, (w - bw) / 2.0, 0.0);
        out
    }

    /// A delimiter reaching `up` above and `down` below the axis.
    fn delim_box(&self, d: &str, up: f32, down: f32, st: St) -> MathBox {
        let size = self.size(st);
        let axis = 0.25 * size;
        if d.is_empty() {
            return MathBox { w: 0.12 * size, ..Default::default() };
        }
        let half = up.max(down).max(0.5 * size);
        let total = 2.0 * half;
        // Small enough: the font's glyph.
        if total <= 1.25 * size {
            let mut b = self.glyph(d, Font::Roman, size, st.color);
            b.w += 0.0;
            return b;
        }
        // Taller: draw it.
        let top = -axis - half;
        let bot = -axis + half;
        let mid = -axis;
        let lw = (0.06 * size).max(1.0);
        let w = (0.32 * size + 0.04 * total).min(0.7 * size);
        let (x0, x1) = (0.08 * size, w - 0.08 * size);
        let path = |pts: Vec<(f32, f32)>| Item::Path { pts, width: lw, color: st.color };
        let curve = |a: (f32, f32), c: (f32, f32), b: (f32, f32)| -> Vec<(f32, f32)> {
            (0..=16)
                .map(|i| {
                    let t = i as f32 / 16.0;
                    let u = 1.0 - t;
                    (u * u * a.0 + 2.0 * u * t * c.0 + t * t * b.0, u * u * a.1 + 2.0 * u * t * c.1 + t * t * b.1)
                })
                .collect()
        };
        let items = match d {
            "(" => vec![path(curve((x1, top), (x0 - 0.1 * size, mid), (x1, bot)))],
            ")" => vec![path(curve((x0, top), (x1 + 0.1 * size, mid), (x0, bot)))],
            "[" => vec![path(vec![(x1, top), (x0, top), (x0, bot), (x1, bot)])],
            "]" => vec![path(vec![(x0, top), (x1, top), (x1, bot), (x0, bot)])],
            "⌈" => vec![path(vec![(x1, top), (x0, top), (x0, bot)])],
            "⌉" => vec![path(vec![(x0, top), (x1, top), (x1, bot)])],
            "⌊" => vec![path(vec![(x0, top), (x0, bot), (x1, bot)])],
            "⌋" => vec![path(vec![(x1, top), (x1, bot), (x0, bot)])],
            "|" | "∣" => vec![path(vec![((x0 + x1) / 2.0, top), ((x0 + x1) / 2.0, bot)])],
            "‖" | "∥" => {
                let c = (x0 + x1) / 2.0;
                vec![path(vec![(c - 0.08 * size, top), (c - 0.08 * size, bot)]), path(vec![(c + 0.08 * size, top), (c + 0.08 * size, bot)])]
            }
            "⟨" => vec![path(vec![(x1, top), (x0, mid), (x1, bot)])],
            "⟩" => vec![path(vec![(x0, top), (x1, mid), (x0, bot)])],
            "/" => vec![path(vec![(x1, top), (x0, bot)])],
            "\\" => vec![path(vec![(x0, top), (x1, bot)])],
            "{" | "}" => {
                let (a, b) = if d == "{" { (x1, x0) } else { (x0, x1) };
                let c = (a + b) / 2.0;
                let mut v = curve((a, top), (c, top), (c, top + 0.15 * total));
                v.extend(curve((c, mid - 0.15 * total), (c, mid), (b, mid)));
                let mut v2 = curve((b, mid), (c, mid), (c, mid + 0.15 * total));
                v2.extend(curve((c, bot - 0.15 * total), (c, bot), (a, bot)));
                vec![path(v), path(v2)]
            }
            "↑" | "↓" | "⇑" | "⇓" | "↕" => {
                let c = (x0 + x1) / 2.0;
                vec![path(vec![(c, top), (c, bot)])]
            }
            other => {
                let mut b = self.glyph(other, Font::Roman, total, st.color);
                if let Some(Item::Glyph { y, .. }) = b.items.first_mut() {
                    *y = -axis + 0.25 * total;
                }
                b.asc = axis + half;
                b.desc = half - axis;
                return b;
            }
        };
        MathBox { w, asc: axis + half, desc: half - axis, items, tag: None }
    }

    fn wrap(&self, b: MathBox, open: &str, close: &str, st: St, _h: Option<f32>) -> MathBox {
        let axis = 0.25 * self.size(st);
        let (up, down) = (b.asc - axis, b.desc + axis);
        let l = self.delim_box(open, up, down, st);
        let r = self.delim_box(close, up, down, st);
        let mut out = MathBox { w: 0.0, asc: b.asc.max(l.asc).max(r.asc), desc: b.desc.max(l.desc).max(r.desc), ..Default::default() };
        let lw = if open.is_empty() { 0.0 } else { l.w };
        if !open.is_empty() {
            out.add(l, 0.0, 0.0);
        }
        let bw = b.w;
        out.add(b, lw, 0.0);
        if !close.is_empty() {
            let rw = r.w;
            out.add(r, lw + bw, 0.0);
            out.w = lw + bw + rw;
        } else {
            out.w = lw + bw;
        }
        out
    }

    fn env(&self, e: &Env, st: St) -> MathBox {
        let size = self.size(st);
        let axis = 0.25 * size;
        let cst = St { style: if e.display { Style::D } else if st.style == Style::D { Style::T } else { st.style }, ..st };
        let cells: Vec<Vec<MathBox>> = e.rows.iter().map(|r| r.iter().map(|c| self.list(c, cst)).collect()).collect();
        let ncols = cells.iter().map(Vec::len).max().unwrap_or(0);
        let mut widths = vec![0.0f32; ncols];
        for r in &cells {
            for (j, c) in r.iter().enumerate() {
                widths[j] = widths[j].max(c.w);
            }
        }
        let pairs = e.cols.len() == 2;
        let col_x: Vec<f32> = {
            let mut x = 0.0;
            widths
                .iter()
                .enumerate()
                .map(|(j, w)| {
                    if j > 0 {
                        x += if pairs { if j % 2 == 0 { e.sep * size } else { 0.0 } } else { e.sep * size };
                    }
                    let at = x;
                    x += w;
                    at
                })
                .collect()
        };
        let total_w = col_x.last().copied().unwrap_or(0.0) + widths.last().copied().unwrap_or(0.0);
        // Rows: at least 1.2em apart (with a jot more in display envs).
        let lead = if e.display { 0.25 * size } else { 0.2 * size };
        let mut ys = vec![];
        let mut y = 0.0f32;
        let mut prev_desc = 0.0f32;
        for (i, r) in cells.iter().enumerate() {
            let asc = r.iter().map(|c| c.asc).fold(0.7 * size, f32::max);
            let desc = r.iter().map(|c| c.desc).fold(0.25 * size, f32::max);
            if i == 0 {
                y = asc;
            } else {
                y += (prev_desc + lead + asc).max(1.2 * size);
            }
            ys.push(y);
            prev_desc = desc;
        }
        let height = y + prev_desc;
        let top = -axis - height / 2.0;
        let mut out = MathBox { w: total_w, asc: height / 2.0 + axis, desc: height / 2.0 - axis, ..Default::default() };
        for (i, r) in cells.into_iter().enumerate() {
            for (j, c) in r.into_iter().enumerate() {
                let align = e.cols[j % e.cols.len()];
                let x = match align {
                    Align::Left => col_x[j],
                    Align::Right => col_x[j] + widths[j] - c.w,
                    Align::Center => col_x[j] + (widths[j] - c.w) / 2.0,
                };
                out.add(c, x, top + ys[i]);
            }
        }
        // Matrices get a little room inside their delimiters.
        if !e.open.is_empty() || !e.close.is_empty() {
            let pad = 0.1 * size;
            let mut padded = MathBox { w: out.w + 2.0 * pad, asc: out.asc, desc: out.desc, ..Default::default() };
            padded.add(out, pad, 0.0);
            return self.wrap(padded, &e.open, &e.close, st, None);
        }
        out
    }
}

/// Space between two atoms, in em (TeX's table; script styles only keep
/// the thin spaces).
fn spacing(a: Class, b: Class, script: bool) -> f32 {
    use Class::*;
    const THIN: f32 = 3.0 / 18.0;
    const MED: f32 = 4.0 / 18.0;
    const THICK: f32 = 5.0 / 18.0;
    let (v, always) = match (a, b) {
        (Ord, Op) | (Op, Ord) | (Op, Op) | (Close, Op) | (Inner, Op) => (THIN, true),
        (Ord, Inner) | (Op, Inner) | (Close, Inner) | (Inner, Ord) | (Inner, Open) | (Inner, Punct) | (Inner, Inner) | (Punct, _) => (THIN, false),
        (Ord | Close | Inner, Bin) | (Bin, Ord | Op | Open | Inner) => (MED, false),
        (Ord | Op | Close | Inner, Rel) | (Rel, Ord | Op | Open | Inner) => (THICK, false),
        _ => (0.0, true),
    };
    if script && !always { 0.0 } else { v }
}

/// Typeset `tex` at `em` pixels, in display or inline (text) style.
pub fn layout(tex: &str, display: bool, em: f32, m: &dyn Measure) -> MathBox {
    let nodes = parse(tex);
    let cx = Cx { m, em };
    let st = St { style: if display { Style::D } else { Style::T }, font: None, color: None };
    let mut b = cx.list(&nodes, st);
    // A box never collapses to nothing (so empty math still has a caret target).
    b.asc = b.asc.max(0.7 * em);
    b.desc = b.desc.max(0.2 * em);
    b
}

/// Whether `tex` uses only commands this typesetter knows.
pub fn unknown_commands(tex: &str) -> Vec<String> {
    fn walk(n: &[Node], out: &mut Vec<String>) {
        for x in n {
            match x {
                Node::Error(e) => out.push(e.clone()),
                Node::Group(v) | Node::FontScope(_, v) | Node::Accent { body: v, .. } | Node::Delimited { body: v, .. } => walk(v, out),
                Node::Frac { num, den, .. } => {
                    walk(num, out);
                    walk(den, out);
                }
                Node::Sqrt { index, body } => {
                    walk(body, out);
                    if let Some(i) = index {
                        walk(i, out);
                    }
                }
                Node::Scripts { base, sup, sub } => {
                    walk(std::slice::from_ref(base), out);
                    for v in [sup, sub].into_iter().flatten() {
                        walk(v, out);
                    }
                }
                Node::Over { top, body, .. } => {
                    walk(top, out);
                    walk(body, out);
                }
                Node::Env(e) => e.rows.iter().flatten().for_each(|c| walk(c, out)),
                _ => {}
            }
        }
    }
    let mut out = vec![];
    walk(&parse(tex), &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every character is half an em wide.
    struct Fixed;
    impl Measure for Fixed {
        fn width(&self, text: &str, size: f32, _: Font) -> f32 {
            text.chars().count() as f32 * size * 0.5
        }
    }

    fn glyphs(b: &MathBox) -> Vec<(String, Font)> {
        b.items
            .iter()
            .filter_map(|i| match i {
                Item::Glyph { text, font, .. } => Some((text.clone(), *font)),
                _ => None,
            })
            .collect()
    }

    fn glyph_at(b: &MathBox, t: &str) -> (f32, f32, f32) {
        b.items
            .iter()
            .find_map(|i| match i {
                Item::Glyph { x, y, text, size, .. } if text == t => Some((*x, *y, *size)),
                _ => None,
            })
            .unwrap_or_else(|| panic!("no glyph {t:?} in {:?}", glyphs(b)))
    }

    #[test]
    fn symbols_fonts_and_spacing() {
        let b = layout(r"\alpha + x = 2\Gamma", false, 20.0, &Fixed);
        let g = glyphs(&b);
        assert_eq!(g.iter().map(|(t, _)| t.as_str()).collect::<String>(), "α+x=2Γ");
        assert_eq!(g[0].1, Font::Italic);
        assert_eq!(g[4].1, Font::Roman);
        assert_eq!(g[5].1, Font::Roman);
        // `+` gets medium spaces around it, `=` thick ones.
        let (xa, _, _) = glyph_at(&b, "α");
        let (xp, _, _) = glyph_at(&b, "+");
        assert!((xp - xa - (10.0 + 0.4 + 20.0 * 4.0 / 18.0)).abs() < 0.01, "{xp} {xa}");
        // A leading minus is unary: no space after it.
        let b = layout("-x", false, 20.0, &Fixed);
        assert!((glyph_at(&b, "x").0 - 10.0).abs() < 0.01);
        assert!(unknown_commands(r"\frac{a}{b} \foo").contains(&"\\foo".to_string()));
    }

    #[test]
    fn fractions_scripts_and_roots() {
        let b = layout(r"\frac{a}{b}", true, 20.0, &Fixed);
        let (_, ya, sa) = glyph_at(&b, "a");
        let (_, yb, _) = glyph_at(&b, "b");
        assert!(ya < 0.0 && yb > 0.0, "{ya} {yb}");
        // Display fractions keep text size; inline ones shrink.
        assert_eq!(sa, 20.0);
        let (_, _, s) = glyph_at(&layout(r"\frac{a}{b}", false, 20.0, &Fixed), "a");
        assert_eq!(s, 14.0);
        assert!(b.items.iter().any(|i| matches!(i, Item::Rule { .. })));
        let b = layout("x^2_i", false, 20.0, &Fixed);
        let (x2, y2, s2) = glyph_at(&b, "2");
        let (xi, yi, _) = glyph_at(&b, "i");
        assert_eq!(s2, 14.0);
        assert!(y2 < 0.0 && yi > 0.0 && (x2 - xi).abs() < 0.01);
        let b = layout(r"\sqrt[3]{x}", false, 20.0, &Fixed);
        assert!(b.items.iter().any(|i| matches!(i, Item::Path { .. })));
        assert_eq!(glyph_at(&b, "3").2, 10.0);
        // Primes are superscripts.
        let b = layout("f'(x)", false, 20.0, &Fixed);
        assert!(glyph_at(&b, "′").1 < 0.0);
    }

    #[test]
    fn big_operators_and_limits() {
        let b = layout(r"\sum_{i=1}^n i", true, 20.0, &Fixed);
        let (xs, _, ss) = glyph_at(&b, "∑");
        let (xn, yn, _) = glyph_at(&b, "n");
        assert!(ss > 20.0);
        // Display limits go above, centred over the operator.
        assert!(yn < -20.0);
        assert!(xn > xs);
        let b = layout(r"\sum_{i=1}^n i", false, 20.0, &Fixed);
        let (xs, _, _) = glyph_at(&b, "∑");
        let (xn, _, _) = glyph_at(&b, "n");
        assert!(xn > xs + 10.0, "inline: scripts to the side");
        let b = layout(r"\lim_{x \to 0} \sin x", true, 20.0, &Fixed);
        assert!(glyphs(&b).iter().any(|(t, f)| t == "lim" && *f == Font::Roman));
        assert!(glyphs(&b).iter().any(|(t, _)| t == "sin"));
    }

    #[test]
    fn delimiters_and_environments() {
        let b = layout(r"\left( \frac{a}{b} \right)", true, 20.0, &Fixed);
        // Tall parentheses are drawn.
        assert_eq!(b.items.iter().filter(|i| matches!(i, Item::Path { .. })).count(), 2);
        let b = layout(r"\begin{pmatrix} a & b \\ c & d \end{pmatrix}", false, 20.0, &Fixed);
        let (xa, ya, _) = glyph_at(&b, "a");
        let (xb, yb, _) = glyph_at(&b, "b");
        let (xc, yc, _) = glyph_at(&b, "c");
        assert!((ya - yb).abs() < 0.01 && xb > xa);
        assert!((xa - xc).abs() < 0.01 && yc > ya);
        let b = layout(r"f(x) = \begin{cases} 1 & x > 0 \\ 0 & \text{otherwise} \end{cases}", false, 20.0, &Fixed);
        assert!(glyphs(&b).iter().any(|(t, f)| t == "otherwise" && *f == Font::Roman));
        let b = layout(r"\begin{aligned} a &= b + c \\ d &= e \end{aligned}", true, 20.0, &Fixed);
        // The `=` signs line up.
        let eqs: Vec<f32> = b.items.iter().filter_map(|i| match i {
            Item::Glyph { x, text, .. } if text == "=" => Some(*x),
            _ => None,
        }).collect();
        assert_eq!(eqs.len(), 2);
        assert!((eqs[0] - eqs[1]).abs() < 0.01, "{eqs:?}");
        let b = layout(r"\mathbb{R} \to \mathcal{L} \quad \mathbf{v}", false, 20.0, &Fixed);
        let g = glyphs(&b);
        assert!(g.iter().any(|(t, _)| t == "ℝ"));
        assert!(g.iter().any(|(t, _)| t == "ℒ"));
        assert!(g.iter().any(|(t, f)| t == "v" && *f == Font::Bold));
        let b = layout(r"x \tag{1}", true, 20.0, &Fixed);
        assert_eq!(b.tag.as_deref(), Some("1"));
        let b = layout(r"\color{red} x \hat{y} \vec{v} \overline{AB} \not= \binom{n}{k}", false, 20.0, &Fixed);
        assert!(b.items.iter().any(|i| matches!(i, Item::Glyph { color: Some(_), text, .. } if text == "x")));
        assert!(glyphs(&b).iter().any(|(t, _)| t == "≠"));
    }

    #[test]
    fn malformed_input_does_not_panic() {
        for t in [r"\frac{", "}{", r"\left(", r"\right)", "x^", "_", r"\begin{matrix}", "&&\\\\", r"\sqrt[", r"\\", "a''", r"\text{", "{{{"] {
            let _ = layout(t, true, 16.0, &Fixed);
        }
    }
}
