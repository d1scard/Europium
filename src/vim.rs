//! Vim key bindings over a text and a selection (byte offsets): normal,
//! insert and visual (char, line, block) modes, counts, motions, text
//! objects, operators, a register, `.` repeat, marks, macros and `:`
//! commands. The editor feeds keys in and applies what comes out.

use crate::editing::{next_char, prev_char};
use std::collections::HashMap;
use std::ops::Range;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    #[default]
    Normal,
    Insert,
    Visual,
    VisualLine,
    VisualBlock,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Char(char),
    Escape,
    Enter,
    Backspace,
    Left,
    Right,
    Up,
    Down,
    /// Ctrl+R.
    Redo,
    /// Ctrl+V (or Ctrl+Q): block visual mode.
    Block,
    Home,
    End,
    Delete,
    PageUp,
    PageDown,
    /// Ctrl+U.
    HalfUp,
    HalfDown,
    /// Ctrl+A and Ctrl+X: the number under the cursor, up or down.
    Inc,
    Dec,
}

/// What a visual mode change covered, for `.`.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Shape {
    /// Whole lines.
    Lines(usize),
    /// Characters on one line.
    Chars(usize),
    /// Lines, and the column of the end on the last.
    Span(usize, usize),
    /// A block: lines and columns.
    Block(usize, usize),
}

/// A register: text, and whether it is whole lines or a block.
type Reg = (String, bool, bool);

/// A line and a column.
type Place = (usize, usize);

/// `:s///c`: matches asked about one by one.
#[derive(Debug, Clone, Default)]
struct Confirm {
    /// What is left, last first: where (in the text as it was) and what
    /// to put there.
    left: Vec<(Range<usize>, String)>,
    /// How far replacing has moved the text.
    shift: isize,
    with: String,
}

/// What the editor should do after a key.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Out {
    /// New text, if it changed.
    pub text: Option<String>,
    /// New selection (anchor, head).
    pub sel: (usize, usize),
    pub undo: bool,
    pub redo: bool,
    /// Text yanked or deleted, for the clipboard.
    pub yanked: Option<String>,
    /// `/`: open the find bar.
    pub search: bool,
    /// `:`: open the command line with this text.
    pub ex: Option<String>,
    /// `:w`, `ZZ`: save the note.
    pub save: bool,
    /// `:q`, `ZZ`: close the note.
    pub close: bool,
    /// Something to tell (an unknown command, a pattern not found).
    pub message: Option<String>,
    /// Text for the system clipboard (`"+y`).
    pub clip: Option<String>,
    /// Scroll the cursor's line to here (0 is the top, 1 the bottom).
    pub scroll: Option<f32>,
}

#[derive(Debug, Clone, Default)]
pub struct Vim {
    pub mode: Mode,
    /// Typed so far: count, operator, `g`, `r`.
    pending: String,
    register: String,
    linewise: bool,
    /// Visual mode's fixed end.
    anchor: usize,
    /// Visual line mode's moving end (the selection covers whole lines).
    vl_head: Option<usize>,
    /// Block visual mode's cursor (the editor's selection stays collapsed
    /// on it; the block is painted from `block_ranges`).
    block_cur: usize,
    /// The register holds a block (pasted column-wise).
    blockwise: bool,
    /// What `>>` adds: a tab unless the editor says otherwise.
    pub indent: String,
    /// The last `f`/`t`/`F`/`T` and its character, for `;` and `,`.
    last_find: Option<(char, char)>,
    /// Marks: (line, column).
    marks: HashMap<char, (usize, usize)>,
    /// Keys of the change being made, and of the last one (for `.`).
    seq: Vec<Key>,
    last_change: Vec<Key>,
    /// The change being made goes on in insert mode.
    in_change: bool,
    /// Text typed since insert mode began.
    typed: String,
    /// Insert mode from a block: (first line, last line, column, pad
    /// short lines); what is typed goes on every line at Escape.
    block_insert: Option<(usize, usize, usize, bool)>,
    /// Recording a macro: its register and keys.
    recording: Option<(char, Vec<Key>)>,
    macros: HashMap<char, Vec<Key>>,
    last_macro: Option<char>,
    /// Replaying keys (`.`, `@`): how deep.
    replaying: u8,
    /// The last `:s` pattern and replacement.
    last_sub: Option<(String, String)>,
    /// What the change being made in visual mode (and the last one)
    /// covered, and the keys of visual mode's command.
    seq_shape: Option<Shape>,
    last_shape: Option<Shape>,
    vcmd: Vec<Key>,
    /// Named registers, and the one the next command uses (`"a`).
    regs: HashMap<char, Reg>,
    reg_sel: Option<char>,
    /// The system clipboard's text, for `"+p`.
    pub clipboard: String,
    /// The last search: a pattern, and whether it goes forward.
    search: Option<(String, bool)>,
    /// The last selection: mode, anchor and cursor as (line, column).
    last_visual: Option<(Mode, Place, Place)>,
    /// Where insert mode last ended.
    last_insert: Option<usize>,
    /// Insert mode types over the text (`R`).
    pub replace: bool,
    /// The first and last line in view.
    pub view: Option<(usize, usize)>,
    /// Where the rows on screen start, for `gj` and `gk`.
    pub rows: Vec<usize>,
    /// `:set nopcre`: patterns in Vim's own syntax.
    nopcre: bool,
    confirm: Option<Confirm>,
}

fn line_start(t: &str, p: usize) -> usize {
    t[..p].rfind('\n').map_or(0, |i| i + 1)
}

fn line_end(t: &str, p: usize) -> usize {
    t[p..].find('\n').map_or(t.len(), |i| p + i)
}

/// Normal mode rests on a character, never on a line's newline (unless
/// the line is empty).
fn clamp(t: &str, p: usize) -> usize {
    let p = p.min(t.len());
    let (s, e) = (line_start(t, p), line_end(t, p));
    if p >= e && e > s { prev_char(t, e) } else { p }
}

fn col(t: &str, p: usize) -> usize {
    t[line_start(t, p)..p].chars().count()
}

fn at_col(t: &str, start: usize, c: usize) -> usize {
    let e = line_end(t, start);
    t[start..e].char_indices().nth(c).map_or(e, |(i, _)| start + i)
}

#[derive(PartialEq, Clone, Copy)]
enum Class {
    Space,
    Word,
    Punct,
}

fn class(c: char) -> Class {
    if c.is_whitespace() {
        Class::Space
    } else if c.is_alphanumeric() || c == '_' {
        Class::Word
    } else {
        Class::Punct
    }
}

fn char_at(t: &str, p: usize) -> Option<char> {
    t[p..].chars().next()
}

/// A character's class for `w`, or for `W`, which only knows spaces.
fn class_of(big: bool, c: char) -> Class {
    match class(c) {
        Class::Punct if big => Class::Word,
        k => k,
    }
}

fn word_forward(t: &str, mut p: usize, big: bool) -> usize {
    if let Some(c) = char_at(t, p) {
        let k = class_of(big, c);
        while char_at(t, p).is_some_and(|c| class_of(big, c) == k && k != Class::Space) {
            p = next_char(t, p);
        }
    }
    while char_at(t, p).is_some_and(|c| class_of(big, c) == Class::Space) {
        p = next_char(t, p);
    }
    p
}

fn word_end(t: &str, mut p: usize, big: bool) -> usize {
    p = next_char(t, p);
    while char_at(t, p).is_some_and(|c| class_of(big, c) == Class::Space) {
        p = next_char(t, p);
    }
    if let Some(c) = char_at(t, p) {
        let k = class_of(big, c);
        while char_at(t, next_char(t, p)).is_some_and(|c| class_of(big, c) == k) {
            p = next_char(t, p);
        }
    }
    p.min(t.len())
}

fn word_back(t: &str, mut p: usize, big: bool) -> usize {
    while p > 0 && class_of(big, t[..p].chars().next_back().unwrap_or(' ')) == Class::Space {
        p = prev_char(t, p);
    }
    if let Some(c) = t[..p].chars().next_back() {
        let k = class_of(big, c);
        while p > 0 && t[..p].chars().next_back().is_some_and(|c| class_of(big, c) == k) {
            p = prev_char(t, p);
        }
    }
    p
}

/// `ge`: the end of the word before.
fn word_end_back(t: &str, p: usize, big: bool) -> usize {
    let mut q = p;
    let start = char_at(t, p).map(|c| class_of(big, c));
    // Out of this word, then over the space before it.
    while q > 0 {
        let r = prev_char(t, q);
        let k = class_of(big, char_at(t, r).unwrap_or(' '));
        q = r;
        if k != Class::Space && Some(k) != start {
            return q;
        }
        if k == Class::Space {
            while q > 0 && class_of(big, char_at(t, q).unwrap_or(' ')) == Class::Space {
                q = prev_char(t, q);
            }
            return q;
        }
    }
    0
}

/// Where the sentences start: after `.`, `!` or `?` and a space, at each
/// paragraph, and on blank lines between.
fn sentence_starts(t: &str) -> Vec<usize> {
    let mut v = vec![];
    let mut fresh = true;
    let mut ended = false;
    let mut newline = true;
    for (i, c) in t.char_indices() {
        if c == '\n' {
            if newline {
                // A blank line.
                if v.last() != Some(&i) && !fresh {
                    v.push(i);
                }
                fresh = true;
            }
            newline = true;
            if ended {
                fresh = true;
            }
            ended = false;
            continue;
        }
        if c.is_whitespace() {
            fresh |= ended;
            ended = false;
            continue;
        }
        newline = false;
        if fresh {
            v.push(i);
            fresh = false;
        }
        ended = matches!(c, '.' | '!' | '?') || ended && matches!(c, ')' | ']' | '"' | '\'');
    }
    v
}

/// The word under the cursor (or the next on its line).
fn word_under(t: &str, p: usize) -> Option<Range<usize>> {
    let e = line_end(t, p);
    let mut a = p;
    while a < e && class(char_at(t, a)?) != Class::Word {
        a = next_char(t, a);
    }
    if a >= e {
        return None;
    }
    while a > 0 && class(char_at(t, prev_char(t, a))?) == Class::Word {
        a = prev_char(t, a);
    }
    let mut b = a;
    while char_at(t, b).is_some_and(|c| class(c) == Class::Word) {
        b = next_char(t, b);
    }
    Some(a..b)
}

/// Add `by` to the number at or after `p` on its line: where it is, and
/// what it becomes.
fn bump_number(t: &str, p: usize, by: i64) -> Option<(Range<usize>, String)> {
    let (ls, le) = (line_start(t, p), line_end(t, p));
    let line = &t.as_bytes()[ls..le];
    let mut i = 0;
    while i < line.len() {
        if !line[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        let a = i;
        while i < line.len() && line[i].is_ascii_digit() {
            i += 1;
        }
        if ls + i > p {
            let a = if a > 0 && line[a - 1] == b'-' { a - 1 } else { a };
            let n: i64 = t[ls + a..ls + i].parse().ok()?;
            return Some((ls + a..ls + i, n.checked_add(by)?.to_string()));
        }
    }
    None
}

/// Join line `l` with the `n` after it; where the last join is.
fn join_lines(t: &str, l: usize, n: usize, keep_spaces: bool) -> (String, usize) {
    let mut s = t.to_string();
    let mut p = nth_line(t, l);
    for _ in 0..n {
        let e = line_end(&s, p);
        if e >= s.len() {
            break;
        }
        let next = if keep_spaces { e + 1 } else { e + 1 + (s[e + 1..].len() - s[e + 1..].trim_start_matches([' ', '\t']).len()) };
        let sep = if keep_spaces || s[..e].ends_with(' ') || s[next..].starts_with(')') || line_end(&s, next) == next { "" } else { " " };
        s.replace_range(e..next, sep);
        p = e;
    }
    (s, p)
}

/// A pattern in the original's default syntax (JavaScript's) as the regex
/// engine's.
fn js_regex(pat: &str) -> String {
    let mut out = String::from("(?m)");
    let mut it = pat.chars().peekable();
    let mut class = false;
    while let Some(c) = it.next() {
        match c {
            '\\' => match it.next() {
                Some(x @ ('/' | '<' | '>' | '-' | '\'' | '"' | ' ')) => {
                    if x == '-' {
                        out.push('\\');
                    }
                    out.push(x);
                }
                Some('0') => out.push_str("\\x00"),
                Some(x) if x.is_ascii_alphabetic() && !"dDwWsSbBnrtfvxupPk".contains(x) => out.push(x),
                Some(x) => {
                    out.push('\\');
                    out.push(x);
                }
                None => out.push_str("\\\\"),
            },
            '[' if class => out.push_str("\\["),
            '[' => {
                class = true;
                out.push('[');
                if it.peek() == Some(&'^') {
                    out.push(it.next().unwrap());
                }
            }
            ']' if class => {
                class = false;
                out.push(']');
            }
            '&' | '~' if class => {
                out.push('\\');
                out.push(c);
            }
            // A brace that counts nothing is just a brace.
            '{' if !class => {
                let rest: String = it.clone().take_while(|c| *c != '}').collect();
                let closed = it.clone().any(|c| c == '}');
                if !(closed && rest.starts_with(|c: char| c.is_ascii_digit()) && rest.chars().all(|c| c.is_ascii_digit() || c == ',')) {
                    out.push('\\');
                }
                out.push('{');
            }
            c => out.push(c),
        }
    }
    out
}

/// A pattern in Vim's syntax (`\+`, `\(..\)`, `\<`, `\v`) as the
/// original's default one.
fn vim_regex(pat: &str) -> String {
    let mut special = "|(){+?";
    let mut out = String::new();
    let mut it = pat.chars();
    let word = |c: char| if c == '<' { "\\b(?=\\w)" } else { "\\b(?<=\\w)" };
    while let Some(c) = it.next() {
        if c != '\\' {
            if special == "<>" && matches!(c, '<' | '>') {
                out.push_str(word(c));
            } else {
                if special != "<>" && special.contains(c) {
                    out.push('\\');
                }
                out.push(c);
            }
            continue;
        }
        match it.next() {
            Some(n) if n == '}' || special.contains(n) => out.push(n),
            Some('V') => special = "|(){+?*.[$^",
            Some('M') => special = "|(){+?*.[",
            Some('m') => special = "|(){+?",
            Some('v') => special = "<>",
            Some(n @ ('<' | '>')) => out.push_str(word(n)),
            Some(n) => {
                out.push('\\');
                out.push(n);
            }
            None => out.push_str("\\\\"),
        }
    }
    if let Some(i) = out.find("\\zs") {
        out = format!("(?<={}){}", &out[..i], &out[i + 3..]);
    }
    if let Some(i) = out.find("\\ze") {
        out = format!("{}(?={})", &out[..i], &out[i + 3..]);
    }
    out
}

fn first_nonblank(t: &str, p: usize) -> usize {
    let s = line_start(t, p);
    let e = line_end(t, p);
    s + t[s..e].len() - t[s..e].trim_start_matches([' ', '\t']).len()
}

/// Start of line `n` (0-based), or of the last line.
fn nth_line(t: &str, n: usize) -> usize {
    let mut p = 0;
    for _ in 0..n {
        match t[p..].find('\n') {
            Some(i) => p += i + 1,
            None => break,
        }
    }
    p
}

fn line_count(t: &str) -> usize {
    t.matches('\n').count() + 1
}

fn line_index(t: &str, p: usize) -> usize {
    t[..p].matches('\n').count()
}

/// The full lines from `a`'s to `b`'s, with one newline.
fn line_range(t: &str, a: usize, b: usize) -> std::ops::Range<usize> {
    let (a, b) = (a.min(b), a.max(b));
    let s = line_start(t, a);
    let e = line_end(t, b);
    if e < t.len() {
        s..e + 1
    } else if s > 0 {
        s - 1..e
    } else {
        s..e
    }
}

fn toggle_case(s: &str) -> String {
    s.chars().flat_map(|c| if c.is_uppercase() { c.to_lowercase().collect::<Vec<_>>() } else { c.to_uppercase().collect() }).collect()
}

/// Case change `k` (`~`, `u`, `U`) over a text.
fn change_case(s: &str, k: char) -> String {
    match k {
        'u' => s.to_lowercase(),
        'U' => s.to_uppercase(),
        // rot13.
        '?' => s
            .chars()
            .map(|c| match c {
                'a'..='m' | 'A'..='M' => (c as u8 + 13) as char,
                'n'..='z' | 'N'..='Z' => (c as u8 - 13) as char,
                c => c,
            })
            .collect(),
        _ => toggle_case(s),
    }
}

/// `f`/`t` (forward) and `F`/`T` (backward) to the `n`th `ch` on the line.
/// A repeat (`;`) of `t`/`T` skips a match right next to the cursor.
fn find_char(t: &str, p: usize, kind: char, ch: char, n: usize, repeat: bool) -> Option<usize> {
    let (ls, le) = (line_start(t, p), line_end(t, p));
    let mut q = p;
    for i in 0..n {
        if kind == 'f' || kind == 't' {
            let mut from = next_char(t, q);
            if kind == 't' && (i > 0 || repeat) && char_at(t, from) == Some(ch) {
                from = next_char(t, from);
            }
            let at = from + t[from.min(le)..le].find(ch)?;
            q = if kind == 't' { prev_char(t, at) } else { at };
            if kind == 't' {
                q = q.max(p);
            }
        } else {
            let mut to = q;
            if kind == 'T' && (i > 0 || repeat) && t[..to].ends_with(ch) {
                to = prev_char(t, to);
            }
            let at = ls + t[ls..to.max(ls)].rfind(ch)?;
            q = if kind == 'T' { next_char(t, at) } else { at };
        }
    }
    Some(q)
}

const PAIRS: [(char, char); 3] = [('(', ')'), ('[', ']'), ('{', '}')];

/// `%`: the bracket matching the one at (or after, on the line) `p`.
fn match_bracket(t: &str, p: usize) -> Option<usize> {
    let le = line_end(t, p);
    let (at, c) = t[p..le].char_indices().map(|(i, c)| (p + i, c)).find(|(_, c)| PAIRS.iter().any(|(o, cl)| c == o || c == cl))?;
    let &(o, cl) = PAIRS.iter().find(|(o, cl)| c == *o || c == *cl)?;
    let mut depth = 0i32;
    if c == o {
        for (i, x) in t[at..].char_indices() {
            depth += (x == o) as i32 - (x == cl) as i32;
            if depth == 0 {
                return Some(at + i);
            }
        }
    } else {
        for (i, x) in t[..=at].char_indices().rev() {
            depth += (x == cl) as i32 - (x == o) as i32;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

fn blank_line(t: &str, l: usize) -> bool {
    let s = nth_line(t, l);
    t[s..line_end(t, s)].trim().is_empty()
}

/// `}` and `{`: the next (or previous) blank line after a paragraph.
fn paragraph_motion(t: &str, p: usize, forward: bool, n: usize) -> usize {
    let last = line_count(t) - 1;
    let mut l = line_index(t, p);
    for _ in 0..n {
        if forward {
            while l < last && blank_line(t, l) {
                l += 1;
            }
            while l < last && !blank_line(t, l) {
                l += 1;
            }
            if l == last && !blank_line(t, l) {
                return t.len();
            }
        } else {
            while l > 0 && blank_line(t, l) {
                l -= 1;
            }
            while l > 0 && !blank_line(t, l) {
                l -= 1;
            }
        }
    }
    nth_line(t, l)
}

/// A text object (`iw`, `a"`, `i(`, `ap`, ...) around `p`: its range and
/// whether it is whole lines.
fn text_object(t: &str, p: usize, inner: bool, obj: char, n: usize) -> Option<(Range<usize>, bool)> {
    match obj {
        'w' | 'W' => {
            let big = obj == 'W';
            let cls = |c: char| if big { if c.is_whitespace() { Class::Space } else { Class::Word } } else { class(c) };
            let (ls, le) = (line_start(t, p), line_end(t, p));
            if p >= le {
                return None;
            }
            let run = |from: usize| -> Range<usize> {
                let k = cls(char_at(t, from).unwrap_or(' '));
                let mut a = from;
                while a > ls && t[..a].chars().next_back().is_some_and(|c| cls(c) == k) {
                    a = prev_char(t, a);
                }
                let mut b = from;
                while b < le && char_at(t, b).is_some_and(|c| cls(c) == k) {
                    b = next_char(t, b);
                }
                a..b
            };
            let first = run(p);
            let on_space = cls(char_at(t, p).unwrap_or(' ')) == Class::Space;
            let (a, mut b) = (first.start, first.end);
            for _ in 1..n {
                if b < le {
                    b = run(b).end;
                }
            }
            if inner {
                return Some((a..b, false));
            }
            if on_space {
                // Spaces and the word after them.
                if b < le {
                    b = run(b).end;
                }
                return Some((a..b, false));
            }
            // The word and the spaces after it (or before, if none after).
            if b < le && char_at(t, b).is_some_and(|c| cls(c) == Class::Space) {
                Some((a..run(b).end, false))
            } else {
                let mut a2 = a;
                while a2 > ls && t[..a2].chars().next_back().is_some_and(|c| c == ' ' || c == '\t') {
                    a2 = prev_char(t, a2);
                }
                Some((a2..b, false))
            }
        }
        '"' | '\'' | '`' => {
            let (ls, le) = (line_start(t, p), line_end(t, p));
            let qs: Vec<usize> = t[ls..le].char_indices().filter(|(i, c)| *c == obj && (*i == 0 || !t[ls..ls + i].ends_with('\\'))).map(|(i, _)| ls + i).collect();
            let pair = qs.chunks(2).filter(|c| c.len() == 2).find(|c| c[0] <= p && p <= c[1]).or_else(|| qs.chunks(2).filter(|c| c.len() == 2).find(|c| c[0] > p)).map(|c| (c[0], c[1]))?;
            if inner {
                return Some((pair.0 + 1..pair.1, false));
            }
            let mut b = pair.1 + 1;
            while b < le && matches!(char_at(t, b), Some(' ' | '\t')) {
                b += 1;
            }
            let mut a = pair.0;
            if b == pair.1 + 1 {
                while a > ls && t[..a].ends_with([' ', '\t']) {
                    a -= 1;
                }
            }
            Some((a..b, false))
        }
        '(' | ')' | 'b' | '[' | ']' | '{' | '}' | 'B' | '<' | '>' => {
            let (o, cl) = match obj {
                '(' | ')' | 'b' => ('(', ')'),
                '[' | ']' => ('[', ']'),
                '<' | '>' => ('<', '>'),
                _ => ('{', '}'),
            };
            // The `n`th enclosing open bracket.
            let mut open = None;
            let mut from = if char_at(t, p) == Some(cl) { p } else { next_char(t, p) };
            if char_at(t, p) == Some(o) {
                open = Some(p);
                from = p;
            }
            for i in 0..n {
                if i > 0 || open.is_none() {
                    let mut depth = 0;
                    let mut found = None;
                    let end = if i > 0 { open? } else { from };
                    for (j, c) in t[..end].char_indices().rev() {
                        if c == cl && !(i == 0 && j == p && char_at(t, p) == Some(cl)) {
                            depth += 1;
                        } else if c == o {
                            if depth == 0 {
                                found = Some(j);
                                break;
                            }
                            depth -= 1;
                        }
                    }
                    open = Some(found?);
                }
            }
            let open = open?;
            let mut depth = 0;
            let close = t[open..].char_indices().find_map(|(j, c)| {
                if c == o {
                    depth += 1;
                } else if c == cl {
                    depth -= 1;
                    if depth == 0 {
                        return Some(open + j);
                    }
                }
                None
            })?;
            if !inner {
                return Some((open..close + 1, false));
            }
            let mut a = open + 1;
            let mut b = close;
            // A block on lines of its own keeps the bracket lines.
            if t[a..].starts_with('\n') && t[line_start(t, b)..b].trim().is_empty() && line_start(t, b) > a {
                a += 1;
                b = line_start(t, b);
            }
            Some((a..b, false))
        }
        'p' => {
            let last = line_count(t) - 1;
            let l = line_index(t, p);
            let kind = blank_line(t, l);
            let (mut a, mut b) = (l, l);
            while a > 0 && blank_line(t, a - 1) == kind {
                a -= 1;
            }
            for i in 0..n {
                if i > 0 && b < last {
                    let k = blank_line(t, b + 1);
                    b += 1;
                    while b < last && blank_line(t, b + 1) == k {
                        b += 1;
                    }
                }
                while b < last && blank_line(t, b + 1) == blank_line(t, b) && (i > 0 || blank_line(t, b) == kind) {
                    b += 1;
                }
            }
            if !inner {
                if b < last {
                    let k = blank_line(t, b + 1);
                    b += 1;
                    while b < last && blank_line(t, b + 1) == k {
                        b += 1;
                    }
                } else {
                    while a > 0 && blank_line(t, a - 1) != kind {
                        a -= 1;
                    }
                }
            }
            Some((line_range(t, nth_line(t, a), nth_line(t, b)), true))
        }
        _ => None,
    }
}

/// Indent (`>`) or outdent (`<`) whole lines `a..=b` by `unit`.
fn shift_lines(t: &str, a: usize, b: usize, out: bool, unit: &str) -> String {
    let mut res = String::with_capacity(t.len() + unit.len() * (b - a + 1));
    let width = unit.chars().map(|c| if c == '\t' { 4 } else { 1 }).sum::<usize>().max(1);
    for (i, line) in t.split_inclusive('\n').enumerate() {
        if i < a || i > b {
            res.push_str(line);
            continue;
        }
        let blank = line.trim().is_empty();
        if out {
            if !blank {
                res.push_str(unit);
            }
            res.push_str(line);
        } else {
            let mut cut = 0;
            let mut w = 0;
            for c in line.chars() {
                match c {
                    '\t' if w < width => {
                        cut += 1;
                        w = width;
                    }
                    ' ' if w < width => {
                        cut += 1;
                        w += 1;
                    }
                    _ => break,
                }
            }
            res.push_str(&line[cut..]);
        }
    }
    res
}

/// What a `:s` replacement makes of a match: `$1` or `\1` is a group, `$&`
/// or `&` the match.
fn expand_replacement(r: &str, caps: &fancy_regex::Captures<str>) -> String {
    let group = |n: usize| caps.get(n).map_or("", |m| m.as_str());
    let mut out = String::new();
    let mut it = r.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '\\' => match it.next() {
                Some(d @ '0'..='9') => out.push_str(group(d as usize - '0' as usize)),
                Some('n') => out.push('\n'),
                Some('r') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some(x) => out.push(x),
                None => out.push('\\'),
            },
            '&' => out.push_str(group(0)),
            '$' => match it.peek().copied() {
                Some('$') => {
                    it.next();
                    out.push('$');
                }
                Some('&') => {
                    it.next();
                    out.push_str(group(0));
                }
                Some(d) if d.is_ascii_digit() && ((d as usize) - ('0' as usize)) < caps.len() => {
                    it.next();
                    let mut n = d as usize - '0' as usize;
                    while let Some(d) = it.peek().filter(|d| d.is_ascii_digit()) {
                        let m = n * 10 + *d as usize - '0' as usize;
                        if m >= caps.len() {
                            break;
                        }
                        n = m;
                        it.next();
                    }
                    out.push_str(group(n));
                }
                _ => out.push('$'),
            },
            c => out.push(c),
        }
    }
    out
}

/// Split `s/a/b/g` style text on unescaped `sep`.
fn split_unescaped(s: &str, sep: char) -> Vec<String> {
    let mut parts = vec![String::new()];
    let mut esc = false;
    for c in s.chars() {
        if esc {
            if c != sep {
                parts.last_mut().unwrap().push('\\');
            }
            parts.last_mut().unwrap().push(c);
            esc = false;
        } else if c == '\\' {
            esc = true;
        } else if c == sep {
            parts.push(String::new());
        } else {
            parts.last_mut().unwrap().push(c);
        }
    }
    if esc {
        parts.last_mut().unwrap().push('\\');
    }
    parts
}

/// Where `z<c>` puts the cursor's line.
fn scroll_for(c: char) -> Option<f32> {
    match c {
        'z' | '.' => Some(0.5),
        't' => Some(0.0),
        'b' | '-' => Some(1.0),
        _ => None,
    }
}

impl Vim {
    /// The register a macro is being recorded into.
    pub fn recording(&self) -> Option<char> {
        self.recording.as_ref().map(|r| r.0)
    }

    fn unit(&self) -> String {
        if self.indent.is_empty() { "\t".to_string() } else { self.indent.clone() }
    }

    /// The block visual selection: one range per line.
    pub fn block_ranges(&self, t: &str) -> Vec<Range<usize>> {
        if self.mode != Mode::VisualBlock {
            return vec![];
        }
        let (a, b) = (self.anchor.min(t.len()), self.block_cur.min(t.len()));
        let (l0, l1) = (line_index(t, a).min(line_index(t, b)), line_index(t, a).max(line_index(t, b)));
        let (c0, c1) = (col(t, a).min(col(t, b)), col(t, a).max(col(t, b)));
        (l0..=l1)
            .map(|l| {
                let s = nth_line(t, l);
                at_col(t, s, c0)..at_col(t, s, c1 + 1)
            })
            .collect()
    }

    /// Insert mode keys the editor applied itself: kept for `.` and macros.
    pub fn observe(&mut self, key: Key) {
        if self.mode != Mode::Insert {
            return;
        }
        if self.in_change {
            self.seq.push(key);
        }
        if self.replaying == 0
            && let Some((_, keys)) = &mut self.recording
        {
            keys.push(key);
        }
        match key {
            Key::Char(c) => self.typed.push(c),
            Key::Enter => self.typed.push('\n'),
            Key::Backspace => {
                self.typed.pop();
            }
            _ => {}
        }
    }

    /// Feed `keys` as if typed (`.` and `@`), applying insert mode text.
    fn replay(&mut self, t: &str, sel: (usize, usize), keys: &[Key]) -> Out {
        let mut out = Out { sel, ..Default::default() };
        if self.replaying > 20 {
            return out;
        }
        self.replaying += 1;
        let mut text = t.to_string();
        let mut sel = sel;
        let mut changed = false;
        for &k in keys {
            if self.mode == Mode::Insert && k != Key::Escape {
                self.observe(k);
                let p = sel.1.min(text.len());
                match k {
                    Key::Char(c) => {
                        if self.replace && p < line_end(&text, p) {
                            text.remove(p);
                        }
                        text.insert(p, c);
                        sel = (p + c.len_utf8(), p + c.len_utf8());
                    }
                    Key::Enter => {
                        text.insert(p, '\n');
                        sel = (p + 1, p + 1);
                    }
                    Key::Backspace if p > 0 => {
                        let q = prev_char(&text, p);
                        text.replace_range(q..p, "");
                        sel = (q, q);
                    }
                    Key::Left => sel = (prev_char(&text, p), prev_char(&text, p)),
                    Key::Right => sel = (next_char(&text, p), next_char(&text, p)),
                    _ => continue,
                }
                changed = true;
                continue;
            }
            let o = self.key(&text, sel, k);
            if let Some(t2) = o.text {
                text = t2;
                changed = true;
            }
            sel = o.sel;
            out.yanked = o.yanked.or(out.yanked);
            out.save |= o.save;
            out.close |= o.close;
            out.message = o.message.or(out.message);
        }
        self.replaying -= 1;
        out.sel = sel;
        if changed {
            out.text = Some(text);
        }
        out
    }

    /// A pattern, in the syntax set. Without capitals it matches any case.
    fn regex(&self, pat: &str, any_case: bool) -> Option<fancy_regex::Regex> {
        let pat = if self.nopcre { vim_regex(pat) } else { pat.to_string() };
        let any_case = any_case || !pat.chars().any(|c| c.is_ascii_uppercase());
        fancy_regex::RegexBuilder::new(&js_regex(&pat)).case_insensitive(any_case).build().ok()
    }

    /// Leave insert and visual mode, as at the end of a script.
    fn finish(&mut self, out: Out) -> Out {
        if self.mode == Mode::Normal {
            self.pending.clear();
            return out;
        }
        let o = self.key(out.text.as_deref().unwrap_or(""), out.sel, Key::Escape);
        Out { sel: o.sel, text: o.text.or(out.text.clone()), ..out }
    }

    /// Run `f` at the start of each of `lines`, as one change.
    fn on_lines(&mut self, t: &str, head: usize, lines: Vec<usize>, mut f: impl FnMut(&mut Vim, &str, usize) -> Out) -> Out {
        let mut out = Out { sel: (head, head), ..Default::default() };
        let mut text = t.to_string();
        let mut moved = 0isize;
        self.replaying += 1;
        for l in lines {
            let at = nth_line(&text, (l as isize + moved).max(0) as usize);
            let before = line_count(&text);
            let o = f(self, &text, at);
            if let Some(t) = o.text {
                text = t;
                moved += line_count(&text) as isize - before as isize;
            }
            out.sel = o.sel;
            out.message = o.message.or(out.message);
            out.yanked = o.yanked.or(out.yanked);
            out.ex = o.ex.or(out.ex);
        }
        self.replaying -= 1;
        if text != t {
            out.text = Some(text);
        }
        out
    }

    /// What `:s///c` asks, while it does.
    pub fn prompt(&self) -> Option<String> {
        self.confirm.as_ref().map(|c| format!("replace with {} (y/n/a/q/l)", c.with))
    }

    /// An answer to `:s///c`.
    fn confirm_key(&mut self, t: &str, sel: (usize, usize), key: Key) -> Out {
        let mut out = Out { sel, ..Default::default() };
        let Some(mut c) = self.confirm.take() else { return out };
        let yes = matches!(key, Key::Char('y' | 'l' | 'a'));
        if !yes && key != Key::Char('n') && key != Key::Char('q') && key != Key::Escape {
            self.confirm = Some(c);
            return out;
        }
        let mut s = t.to_string();
        let mut at = sel.0.min(sel.1);
        let mut changed = false;
        loop {
            if yes && let Some((r, w)) = c.left.pop() {
                let a = (r.start as isize + c.shift) as usize;
                s.replace_range(a..a + r.len(), &w);
                c.shift += w.len() as isize - r.len() as isize;
                at = a;
                changed = true;
            } else if key == Key::Char('n') {
                c.left.pop();
            }
            if key != Key::Char('a') || c.left.is_empty() {
                break;
            }
        }
        if changed {
            out.text = Some(s.clone());
        }
        let more = matches!(key, Key::Char('y' | 'n'));
        match c.left.last().filter(|_| more) {
            Some((r, _)) => {
                let a = (r.start as isize + c.shift) as usize;
                out.sel = (a, a + r.len());
                self.confirm = Some(c);
            }
            None => {
                let p = clamp(&s, at);
                out.sel = (p, p);
            }
        }
        out
    }

    /// Set what `n` and `N` look for, from the find bar.
    pub fn search_for(&mut self, text: &str) {
        let pat: String = text.chars().flat_map(|c| if c.is_alphanumeric() || c.is_whitespace() || c == '_' { vec![c] } else { vec!['\\', c] }).collect();
        if self.search.as_ref().is_none_or(|(p, _)| *p != pat) {
            self.search = Some((pat, true));
        }
    }

    /// Where the `n`th match of the last search is, from `p`.
    fn find_match(&self, t: &str, p: usize, reverse: bool, n: usize) -> Option<usize> {
        let (pat, dir) = self.search.as_ref()?;
        let re = self.regex(pat, false)?;
        let hits: Vec<usize> = re.find_iter(t).filter_map(|m| m.ok()).filter(|m| !m.range().is_empty()).map(|m| m.start()).collect();
        if hits.is_empty() {
            return None;
        }
        let len = hits.len() as isize;
        let k = if *dir != reverse {
            hits.iter().position(|h| *h > p).map_or(0, |i| i as isize) + n as isize - 1
        } else {
            hits.iter().rposition(|h| *h < p).map_or(len - 1, |i| i as isize) - (n as isize - 1)
        };
        Some(hits[k.rem_euclid(len) as usize])
    }

    /// `*` and `#` look for the word under the cursor.
    fn prepare(&mut self, t: &str, p: usize, motion: &str) {
        if matches!(motion, "*" | "#" | "g*" | "g#")
            && let Some(r) = word_under(t, p)
        {
            let w = &t[r];
            let pat = if motion.starts_with('g') { w.to_string() } else { format!("\\b{w}\\b") };
            self.search = Some((pat, motion.ends_with('*')));
        }
    }

    /// Does the next command read the system clipboard?
    pub fn wants_clipboard(&self) -> bool {
        matches!(self.reg_sel, Some('+' | '*'))
    }

    fn read_reg(&self, r: char) -> Reg {
        match r {
            '+' | '*' => (self.clipboard.clone(), self.clipboard.ends_with('\n'), false),
            '"' => (self.register.clone(), self.linewise, self.blockwise),
            r => self.regs.get(&r.to_ascii_lowercase()).cloned().unwrap_or_default(),
        }
    }

    /// The moving end of the selection, for a head the editor gives.
    fn visual_cur(&self, t: &str, head: usize) -> usize {
        match self.mode {
            Mode::VisualBlock => self.block_cur.min(t.len()),
            Mode::VisualLine => self.vl_head.unwrap_or(head).min(t.len()),
            _ if head > self.anchor => prev_char(t, head),
            _ => head,
        }
    }

    /// What the selection covers, for `.`.
    fn shape(&self, t: &str, head: usize) -> Shape {
        let (a, b) = (self.anchor.min(t.len()), self.visual_cur(t, head));
        let (a, b) = (a.min(b), a.max(b));
        let lines = line_index(t, b) - line_index(t, a) + 1;
        match self.mode {
            Mode::VisualLine => Shape::Lines(lines),
            Mode::VisualBlock => {
                let (l0, l1, c0, c1) = self.block_geom(t);
                Shape::Block(l1 - l0 + 1, c1 - c0 + 1)
            }
            _ if lines == 1 => Shape::Chars(col(t, b) - col(t, a) + 1),
            _ => Shape::Span(lines, col(t, b)),
        }
    }

    /// Select as much from `head` as a shape covered.
    fn select_shape(&mut self, t: &str, head: usize, shape: Shape) -> (usize, usize) {
        let down = |n: usize| nth_line(t, (line_index(t, head) + n - 1).min(line_count(t) - 1));
        let last = |p: usize| clamp(t, p);
        self.anchor = head;
        let (mode, cur) = match shape {
            Shape::Lines(n) => (Mode::VisualLine, down(n)),
            Shape::Chars(n) => (Mode::Visual, last(at_col(t, line_start(t, head), col(t, head) + n - 1))),
            Shape::Span(n, c) => (Mode::Visual, last(at_col(t, down(n), c))),
            Shape::Block(n, c) => (Mode::VisualBlock, at_col(t, down(n), col(t, head) + c - 1)),
        };
        self.select(t, mode, head, cur)
    }

    /// Start a visual mode; the selection for the editor.
    fn select(&mut self, t: &str, mode: Mode, anchor: usize, cur: usize) -> (usize, usize) {
        self.mode = mode;
        self.anchor = anchor;
        self.vl_head = None;
        match mode {
            Mode::VisualLine => {
                self.vl_head = Some(cur);
                let r = line_range(t, anchor, cur);
                if cur >= anchor { (r.start, r.end) } else { (r.end, r.start) }
            }
            Mode::VisualBlock => {
                self.block_cur = cur;
                (cur, cur)
            }
            _ if cur >= anchor => (anchor, next_char(t, cur)),
            _ => (anchor, cur),
        }
    }

    /// Run a `:` command line.
    pub fn ex(&mut self, t: &str, sel: (usize, usize), cmd: &str) -> Out {
        let head = sel.1.min(t.len());
        let mut out = Out { sel: (head, head), ..Default::default() };
        let cmd = cmd.trim_start().trim_start_matches(':').trim_start();
        let last = line_count(t) - 1;
        let cur = line_index(t, head);
        // An address: a number, `.`, `$` or a mark, then +n/-n.
        let addr = |s: &str| -> Option<(usize, usize)> {
            let (base, mut used) = match s.chars().next()? {
                '.' => (cur, 1),
                '$' => (last, 1),
                '\'' => {
                    let m = s[1..].chars().next()?;
                    let l = match m {
                        '<' | '>' => self.marks.get(&m).map(|x| x.0)?,
                        _ => self.marks.get(&m)?.0,
                    };
                    (l, 1 + m.len_utf8())
                }
                c if c.is_ascii_digit() => {
                    let d: String = s.chars().take_while(char::is_ascii_digit).collect();
                    (d.parse::<usize>().ok()?.saturating_sub(1), d.len())
                }
                '+' | '-' => (cur, 0),
                _ => return None,
            };
            let mut l = base as i64;
            while let Some(sign @ ('+' | '-')) = s[used..].chars().next() {
                used += 1;
                let d: String = s[used..].chars().take_while(char::is_ascii_digit).collect();
                used += d.len();
                let k: i64 = d.parse().unwrap_or(1);
                l += if sign == '+' { k } else { -k };
            }
            Some((l.clamp(0, last as i64) as usize, used))
        };
        let (range, rest) = if let Some(r) = cmd.strip_prefix('%') {
            (Some((0, last)), r)
        } else if let Some((a, n)) = addr(cmd) {
            let r = &cmd[n..];
            if let Some(r2) = r.strip_prefix(',') {
                match addr(r2) {
                    Some((b, m)) => (Some((a.min(b), a.max(b))), &r2[m..]),
                    None => (Some((a, a)), r2),
                }
            } else {
                (Some((a, a)), r)
            }
        } else {
            (None, cmd)
        };
        let rest = rest.trim_start();
        let (l0, l1) = range.unwrap_or((cur, cur));
        let word: String = rest.chars().take_while(|c| c.is_ascii_alphabetic()).collect();
        // Spaces at the end only count in text.
        let text = matches!(word.as_str(), "s" | "substitute" | "g" | "global" | "v" | "vglobal" | "norm" | "normal");
        let rest = if text { rest } else { rest.trim_end() };
        match (word.as_str(), &rest[word.len()..]) {
            ("", "") => {
                if let Some((_, l)) = range {
                    let p = first_nonblank(t, nth_line(t, l));
                    out.sel = (p, p);
                }
            }
            ("w" | "write", "" | "!") => out.save = true,
            ("q" | "quit", "" | "!") => out.close = true,
            ("wq" | "x" | "xit" | "exit", "" | "!") => {
                out.save = true;
                out.close = true;
            }
            ("noh" | "nohlsearch", "") => {}
            ("d" | "delete", "") | ("y" | "yank", "") => {
                let r = line_range(t, nth_line(t, l0), nth_line(t, l1));
                self.register = format!("{}\n", t[r.clone()].trim_start_matches('\n').trim_end_matches('\n'));
                self.linewise = true;
                self.blockwise = false;
                out.yanked = Some(self.register.clone());
                if word.starts_with('d') {
                    let mut s = t.to_string();
                    s.replace_range(r.clone(), "");
                    let p = first_nonblank(&s, line_start(&s, r.start.min(s.len())));
                    out.text = Some(s);
                    out.sel = (p, p);
                }
            }
            ("s" | "substitute", spec) if spec.is_empty() || !spec.starts_with(|c: char| c.is_alphanumeric() || c.is_whitespace()) => {
                let (pat, rep, flags) = if spec.is_empty() {
                    match &self.last_sub {
                        Some((p, r)) => (p.clone(), r.clone(), String::new()),
                        None => {
                            out.message = Some("No previous substitute pattern".into());
                            return out;
                        }
                    }
                } else {
                    let sep = spec.chars().next().unwrap();
                    let parts = split_unescaped(&spec[sep.len_utf8()..], sep);
                    let pat = parts.first().cloned().unwrap_or_default();
                    let pat = if pat.is_empty() { self.last_sub.as_ref().map(|x| x.0.clone()).unwrap_or_default() } else { pat };
                    (pat, parts.get(1).cloned().unwrap_or_default(), parts.get(2).cloned().unwrap_or_default())
                };
                self.last_sub = Some((pat.clone(), rep.clone()));
                let (flags, count) = flags.split_once(' ').map_or((flags.as_str(), None), |(f, n)| (f, n.trim().parse::<usize>().ok()));
                let (l0, l1) = match count {
                    Some(n) => (l1, (l1 + n.max(1) - 1).min(last)),
                    None => (l0, l1),
                };
                let Some(re) = self.regex(&pat, flags.contains('i')) else {
                    out.message = Some(format!("Invalid pattern: {pat}"));
                    return out;
                };
                self.search = Some((pat.clone(), true));
                let (from, to) = (nth_line(t, l0), line_end(t, nth_line(t, l1)));
                // Every match that starts in the lines, or each line's first.
                let mut edits: Vec<(Range<usize>, String)> = vec![];
                let mut at = from;
                while at <= to {
                    let Ok(Some(caps)) = re.captures_from_pos(t, at) else { break };
                    let Some(m) = caps.get(0) else { break };
                    if m.start() > to {
                        break;
                    }
                    let newline = m.start() == t.len() && !t.is_empty() && t.ends_with('\n') && l1 < last;
                    let again = !flags.contains('g') && edits.last().is_some_and(|(r, _)| line_start(t, r.start) == line_start(t, m.start()));
                    if !again && !newline {
                        edits.push((m.range(), expand_replacement(&rep, &caps)));
                    }
                    at = if m.end() > m.start() {
                        m.end()
                    } else if m.end() < t.len() {
                        next_char(t, m.end())
                    } else {
                        break;
                    };
                }
                if edits.is_empty() {
                    out.message = Some(format!("No matches for {pat}"));
                    return out;
                }
                if flags.contains('c') {
                    edits.reverse();
                    let first = edits.last().expect("not empty").0.clone();
                    self.confirm = Some(Confirm { left: edits, shift: 0, with: rep });
                    out.sel = (first.start, first.end);
                    return out;
                }
                let mut res = t.to_string();
                let mut shift = 0isize;
                for (i, (r, w)) in edits.iter().enumerate() {
                    let a = (r.start as isize + shift) as usize;
                    res.replace_range(a..a + r.len(), w);
                    if i + 1 < edits.len() {
                        shift += w.len() as isize - r.len() as isize;
                    }
                }
                let p = first_nonblank(&res, ((edits.last().expect("not empty").0.start as isize + shift) as usize).min(res.len()));
                out.text = Some(res);
                out.sel = (p, p);
                out.message = Some(format!("Found {} match{} for {pat}", edits.len(), if edits.len() == 1 { "" } else { "es" }));
            }
            ("se" | "set", opt) => match opt.trim() {
                "pcre" => self.nopcre = false,
                "nopcre" => self.nopcre = true,
                "pcre!" | "invpcre" => self.nopcre = !self.nopcre,
                "pcre?" => out.message = Some(if self.nopcre { "nopcre" } else { "pcre" }.into()),
                o => out.message = Some(format!("Unknown option: {o}")),
            },
            ("u" | "undo", "") => out.undo = true,
            ("red" | "redo", "") => out.redo = true,
            ("start" | "startinsert", b @ ("" | "!")) => {
                self.mode = Mode::Insert;
                if b == "!" {
                    let e = line_end(t, head);
                    out.sel = (e, e);
                }
            }
            ("j" | "join", "") => {
                let (s, p) = join_lines(t, l0, (l1 - l0).max(1), false);
                out.text = Some(s);
                out.sel = (p, p);
            }
            ("pu" | "put", r) => {
                let r = r.trim().chars().next();
                let text = r.map_or(self.register.clone(), |r| self.read_reg(r).0);
                let at = line_end(t, nth_line(t, l1));
                let mut s = t.to_string();
                s.insert_str(at, &format!("\n{}", text.trim_end_matches('\n')));
                let p = first_nonblank(&s, at + 1);
                out.text = Some(s);
                out.sel = (p, p);
            }
            ("delm" | "delmarks", m) => {
                if m == "!" {
                    self.marks.clear();
                } else {
                    for c in m.chars() {
                        self.marks.remove(&c);
                    }
                }
            }
            ("sor" | "sort", opts) => {
                let (a, b) = range.unwrap_or((0, last));
                let r = nth_line(t, a)..line_end(t, nth_line(t, b));
                let mut lines: Vec<&str> = t[r.clone()].split('\n').collect();
                let number = |l: &str| {
                    let i = l.find(|c: char| c.is_ascii_digit())?;
                    let n: String = l[i..].chars().take_while(char::is_ascii_digit).collect();
                    n.parse::<i64>().ok().map(|n| if l[..i].ends_with('-') { -n } else { n })
                };
                let flags = opts.trim_start_matches('!');
                if flags.contains('n') {
                    lines.sort_by_key(|l| number(l).map_or((0, 0), |n| (1, n)));
                } else if flags.contains('i') {
                    lines.sort_by_key(|l| l.to_lowercase());
                } else {
                    lines.sort();
                }
                if opts.starts_with('!') {
                    lines.reverse();
                }
                if flags.contains('u') {
                    lines.dedup();
                }
                let mut s = t.to_string();
                s.replace_range(r.clone(), &lines.join("\n"));
                out.text = Some(s);
                out.sel = (r.start, r.start);
            }
            ("norm" | "normal", keys) => {
                let keys: Vec<Key> = keys.trim_start_matches('!').trim_start().chars().map(Key::Char).collect();
                return self.on_lines(t, head, (l0..=l1).collect(), |v, t, p| {
                    let o = v.replay(t, (p, p), &keys);
                    v.finish(o)
                });
            }
            (g @ ("g" | "global" | "v" | "vglobal"), spec) if spec.starts_with(|c: char| !c.is_alphanumeric() && !c.is_whitespace()) => {
                let (spec, invert) = match spec.strip_prefix('!') {
                    Some(s) => (s, true),
                    None => (spec, g.starts_with('v')),
                };
                let sep = spec.chars().next().unwrap_or('/');
                let (pat, then) = {
                    let parts = split_unescaped(spec.get(sep.len_utf8()..).unwrap_or(""), sep);
                    (parts[0].clone(), parts[1..].join(&sep.to_string()))
                };
                let Some(re) = self.regex(&pat, false) else {
                    out.message = Some(format!("Invalid pattern: {pat}"));
                    return out;
                };
                let (a, b) = range.unwrap_or((0, last));
                let hits: Vec<usize> = t.split('\n').enumerate().skip(a).take(b - a + 1).filter(|(_, l)| re.is_match(l).unwrap_or(false) != invert).map(|(i, _)| i).collect();
                if hits.is_empty() {
                    out.message = Some(format!("No matches for {pat}"));
                    return out;
                }
                if then.is_empty() || self.replaying > 5 {
                    out.message = Some(format!("{} lines match {pat}", hits.len()));
                    return out;
                }
                return self.on_lines(t, head, hits, |v, t, p| v.ex(t, (p, p), &then));
            }
            _ => out.message = Some(format!("Not an editor command: {}", cmd.trim())),
        }
        out
    }

    /// Change a range by operator `o` (`d`, `c`, `y`, `>`, `<`, or a case
    /// change `~`, `u`, `U`).
    fn operate(&mut self, t: &str, head: usize, o: char, r: Range<usize>, linewise: bool) -> Out {
        let mut out = Out { sel: (head, head), ..Default::default() };
        if matches!(o, '>' | '<') {
            let (a, b) = (line_index(t, r.start), line_index(t, r.end.saturating_sub(1).max(r.start)));
            let s = shift_lines(t, a, b, o == '>', &self.unit());
            let p = first_nonblank(&s, nth_line(&s, a));
            out.text = Some(s);
            out.sel = (p, p);
            return out;
        }
        if matches!(o, '~' | 'u' | 'U' | '?') {
            let mut s = t.to_string();
            s.replace_range(r.clone(), &change_case(&t[r.clone()], o));
            let p = clamp(&s, r.start);
            out.text = Some(s);
            out.sel = (p, p);
            return out;
        }
        self.register = t[r.clone()].to_string();
        self.linewise = linewise;
        self.blockwise = false;
        if linewise && !self.register.ends_with('\n') {
            self.register = format!("{}\n", self.register.trim_start_matches('\n'));
        }
        out.yanked = Some(self.register.clone());
        if o == 'y' {
            // Whole lines at the end start at the newline before them.
            let start = if linewise && t[r.clone()].starts_with('\n') { r.start + 1 } else { r.start };
            let p = start.min(head);
            out.sel = (p, p);
            return out;
        }
        let mut s = t.to_string();
        s.replace_range(r.clone(), "");
        let p = if o == 'c' {
            self.mode = Mode::Insert;
            r.start.min(s.len())
        } else if linewise {
            first_nonblank(&s, line_start(&s, r.start.min(s.len())))
        } else {
            clamp(&s, r.start)
        };
        out.text = Some(s);
        out.sel = (p, p);
        out
    }

    pub fn key(&mut self, t: &str, sel: (usize, usize), key: Key) -> Out {
        if self.confirm.is_some() {
            return self.confirm_key(t, sel, key);
        }
        let before = self.mode;
        let idle = self.pending.is_empty();
        // `q` ends a recording.
        if before == Mode::Normal && idle && key == Key::Char('q') && self.replaying == 0 && self.recording.is_some() {
            let (r, keys) = self.recording.take().unwrap();
            self.macros.insert(r, keys);
            return Out { sel, ..Default::default() };
        }
        if self.replaying == 0
            && let Some((_, keys)) = &mut self.recording
        {
            keys.push(key);
        }
        if before == Mode::Normal {
            let digits = !self.pending.is_empty() && self.pending.chars().all(|c| c.is_ascii_digit()) && !self.pending.starts_with('0');
            // `.`: the last change again (a count replaces its own).
            if key == Key::Char('.') && (idle || digits) {
                let count = std::mem::take(&mut self.pending);
                let mut keys = self.last_change.clone();
                if !count.is_empty() {
                    let skip = keys.iter().take_while(|k| matches!(k, Key::Char(c) if c.is_ascii_digit())).count();
                    keys.drain(..skip);
                    keys.splice(0..0, count.chars().map(Key::Char));
                }
                self.seq.clear();
                let (change, shape) = (self.last_change.clone(), self.last_shape);
                // A visual mode change covers as much again.
                let sel = match shape {
                    Some(s) if !keys.is_empty() => self.select_shape(t, sel.1.min(t.len()), s),
                    _ => sel,
                };
                let out = self.replay(t, sel, &keys);
                (self.last_change, self.last_shape) = (change, shape);
                return out;
            }
            // `@r`: a macro (`@@` the last one).
            if let Key::Char(c) = key
                && let Some(n) = self.pending.strip_suffix('@').filter(|n| n.chars().all(|c| c.is_ascii_digit()))
            {
                let n: usize = n.parse().unwrap_or(1).max(1);
                self.pending.clear();
                self.seq.clear();
                let r = if c == '@' { self.last_macro } else { Some(c) };
                let Some(keys) = r.and_then(|r| self.macros.get(&r)).cloned() else {
                    return Out { sel, ..Default::default() };
                };
                self.last_macro = r;
                let all: Vec<Key> = (0..n).flat_map(|_| keys.iter().copied()).collect();
                return self.replay(t, sel, &all);
            }
            self.seq.push(key);
        }
        let visual = matches!(before, Mode::Visual | Mode::VisualLine | Mode::VisualBlock);
        if visual {
            self.vcmd.push(key);
        }
        // `"r`: the register for the next command.
        if before != Mode::Insert
            && let Key::Char(c) = key
        {
            if self.pending == "\"" {
                self.pending.clear();
                self.reg_sel = Some(c);
                return Out { sel, ..Default::default() };
            }
            if c == '"' && self.pending.is_empty() {
                self.pending.push('"');
                return Out { sel, ..Default::default() };
            }
        }
        let head = sel.1.min(t.len());
        let shape = visual.then(|| self.shape(t, head));
        let was = visual.then(|| {
            let at = |p: usize| (line_index(t, p), col(t, p));
            (before, at(self.anchor.min(t.len())), at(self.visual_cur(t, head)))
        });
        let mut out = self.with_register(t, sel, key);
        if visual {
            if !matches!(self.mode, Mode::Normal | Mode::Insert) {
                if self.pending.is_empty() && self.reg_sel.is_none() {
                    self.vcmd.clear();
                }
            } else {
                self.last_visual = was;
                let cmd = std::mem::take(&mut self.vcmd);
                if self.mode == Mode::Insert {
                    self.seq = cmd;
                    self.seq_shape = shape;
                    self.in_change = true;
                    self.typed.clear();
                } else if out.text.is_some() {
                    self.last_change = cmd;
                    self.last_shape = shape;
                }
            }
        }
        if before == Mode::Insert && self.mode == Mode::Normal {
            self.last_insert = Some(head);
            self.replace = false;
        }
        if out.yanked.is_some() && out.text.is_none() && !matches!(self.reg_sel, Some('_')) {
            self.regs.insert('0', (self.register.clone(), self.linewise, self.blockwise));
        }
        if out.clip.is_none() && self.reg_sel == Some('_') {
            out.yanked = None;
        }
        if self.pending.is_empty() {
            self.reg_sel = None;
        }
        if before == Mode::Normal && self.pending.is_empty() {
            if self.mode == Mode::Insert {
                self.in_change = true;
                self.seq_shape = None;
                self.typed.clear();
            } else if out.text.is_some() {
                self.last_change = std::mem::take(&mut self.seq);
                self.last_shape = None;
            } else {
                self.seq.clear();
            }
        } else if before == Mode::Insert && key == Key::Escape && self.in_change {
            self.seq.push(Key::Escape);
            self.last_change = std::mem::take(&mut self.seq);
            self.last_shape = self.seq_shape.take();
            self.in_change = false;
        }
        out
    }

    /// Run a key with the register picked in place of the usual one.
    fn with_register(&mut self, t: &str, sel: (usize, usize), key: Key) -> Out {
        let Some(r) = self.reg_sel else { return self.inner(t, sel, key) };
        let usual = (self.register.clone(), self.linewise, self.blockwise);
        (self.register, self.linewise, self.blockwise) = self.read_reg(r);
        let mut out = self.inner(t, sel, key);
        let done = (self.register.clone(), self.linewise, self.blockwise);
        if out.yanked.is_none() || r == '_' {
            (self.register, self.linewise, self.blockwise) = usual;
            return out;
        }
        match r {
            '+' | '*' => out.clip = Some(done.0),
            '"' => {}
            // A capital adds to what is there.
            r if r.is_ascii_uppercase() => {
                let e = self.regs.entry(r.to_ascii_lowercase()).or_default();
                if done.1 && !e.0.is_empty() && !e.0.ends_with('\n') {
                    e.0.push('\n');
                }
                e.0.push_str(&done.0);
                e.1 |= done.1;
            }
            r => {
                self.regs.insert(r, done);
            }
        }
        out
    }

    fn count(&self) -> Option<usize> {
        if self.pending.starts_with('0') {
            return None;
        }
        let d: String = self.pending.chars().take_while(char::is_ascii_digit).collect();
        d.parse().ok().filter(|n| *n > 0)
    }

    /// Where a motion key takes the cursor, or None if `k` is no motion.
    fn motion(&self, t: &str, p: usize, k: &str, n: usize) -> Option<usize> {
        let mut q = p;
        match k {
            "h" => {
                for _ in 0..n {
                    if q > line_start(t, q) {
                        q = prev_char(t, q);
                    }
                }
            }
            "l" | " " => {
                for _ in 0..n {
                    if q < line_end(t, q) {
                        q = next_char(t, q);
                    }
                }
            }
            "j" | "k" => {
                let c = col(t, p);
                let li = line_index(t, p);
                let target = if k == "j" { (li + n).min(line_count(t) - 1) } else { li.saturating_sub(n) };
                q = at_col(t, nth_line(t, target), c);
            }
            "w" | "W" => {
                for _ in 0..n {
                    q = word_forward(t, q, k == "W");
                }
            }
            "e" | "E" => {
                for _ in 0..n {
                    q = word_end(t, q, k == "E");
                }
            }
            "b" | "B" => {
                for _ in 0..n {
                    q = word_back(t, q, k == "B");
                }
            }
            "ge" | "gE" => {
                for _ in 0..n {
                    q = word_end_back(t, q, k == "gE");
                }
            }
            "+" | "-" | "_" => {
                let l = line_index(t, p);
                let to = match k {
                    "+" => l + n,
                    "-" => l.saturating_sub(n),
                    _ => l + n - 1,
                };
                q = first_nonblank(t, nth_line(t, to.min(line_count(t) - 1)));
            }
            "|" => q = at_col(t, line_start(t, p), n - 1),
            "(" | ")" => {
                let starts = sentence_starts(t);
                for _ in 0..n {
                    q = if k == ")" { starts.iter().copied().find(|s| *s > q).unwrap_or(t.len()) } else { starts.iter().rev().copied().find(|s| *s < q).unwrap_or(0) };
                }
            }
            "H" | "M" | "L" => {
                let (a, b) = self.view?;
                let l = match k {
                    "H" => (a + n - 1).min(b),
                    "L" => b.saturating_sub(n - 1).max(a),
                    _ => (a + b) / 2,
                };
                q = first_nonblank(t, nth_line(t, l));
            }
            "gj" | "gk" if self.rows.len() > 1 => {
                let i = self.rows.iter().rposition(|r| *r <= p).unwrap_or(0);
                let c = t[self.rows[i].min(p)..p].chars().count();
                let j = if k == "gj" { (i + n).min(self.rows.len() - 1) } else { i.saturating_sub(n) };
                let end = self.rows.get(j + 1).map_or(t.len(), |e| prev_char(t, *e));
                let row = &t[self.rows[j]..end.max(self.rows[j])];
                q = row.char_indices().nth(c).map_or(end, |(i, _)| self.rows[j] + i);
            }
            "gj" => return self.motion(t, p, "j", n),
            "gk" => return self.motion(t, p, "k", n),
            "g0" | "g^" | "g$" => {
                let i = self.rows.iter().rposition(|r| *r <= p);
                let (a, b) = match i {
                    Some(i) => (self.rows[i], self.rows.get(i + 1).map_or(t.len(), |e| prev_char(t, *e))),
                    None => (line_start(t, p), line_end(t, p)),
                };
                q = if k == "g$" { b } else { a };
            }
            "n" => q = self.find_match(t, p, false, n)?,
            "N" => q = self.find_match(t, p, true, n)?,
            "*" | "g*" | "#" | "g#" => {
                // From the word's start, so it is not found itself.
                let from = word_under(t, p)?.start;
                q = self.find_match(t, from, false, n)?;
            }
            "0" => q = line_start(t, p),
            "^" => q = first_nonblank(t, p),
            "$" => {
                let mut s = p;
                for _ in 1..n {
                    s = line_end(t, s).min(t.len().saturating_sub(1)) + 1;
                }
                q = line_end(t, s.min(t.len()));
            }
            "gg" => q = first_nonblank(t, nth_line(t, self.count().unwrap_or(1) - 1)),
            "G" => q = first_nonblank(t, nth_line(t, self.count().map_or(line_count(t) - 1, |c| c - 1))),
            "%" => q = match_bracket(t, p)?,
            "}" => q = paragraph_motion(t, p, true, n),
            "{" => q = paragraph_motion(t, p, false, n),
            ";" | "," => {
                let (kind, ch) = self.last_find?;
                let kind = if k == "," {
                    match kind {
                        'f' => 'F',
                        'F' => 'f',
                        't' => 'T',
                        _ => 't',
                    }
                } else {
                    kind
                };
                q = find_char(t, p, kind, ch, n, true)?;
            }
            _ if k.chars().count() == 2 => {
                let mut it = k.chars();
                let (a, b) = (it.next()?, it.next()?);
                match a {
                    'f' | 't' | 'F' | 'T' => q = find_char(t, p, a, b, n, false)?,
                    '\'' | '`' => {
                        let &(l, c) = self.marks.get(&b)?;
                        let s = nth_line(t, l.min(line_count(t) - 1));
                        q = if a == '`' { at_col(t, s, c) } else { first_nonblank(t, s) };
                    }
                    _ => return None,
                }
            }
            _ => return None,
        }
        Some(q)
    }

    fn inner(&mut self, t: &str, sel: (usize, usize), key: Key) -> Out {
        let head = sel.1.min(t.len());
        let mut out = Out { sel, ..Default::default() };
        match self.mode {
            Mode::Insert => {
                if key == Key::Escape {
                    self.mode = Mode::Normal;
                    let mut p = if head > line_start(t, head) { prev_char(t, head) } else { head };
                    // A block insert puts the typed text on every line.
                    if let Some((l0, l1, c, pad)) = self.block_insert.take()
                        && !self.typed.is_empty()
                        && !self.typed.contains('\n')
                    {
                        let mut s = t.to_string();
                        for l in (l0 + 1..=l1.min(line_count(t) - 1)).rev() {
                            let ls = nth_line(&s, l);
                            let len = s[ls..line_end(&s, ls)].chars().count();
                            if len < c && !pad {
                                continue;
                            }
                            let fill = " ".repeat(c.saturating_sub(len));
                            let at = at_col(&s, ls, c);
                            s.insert_str(at, &format!("{fill}{}", self.typed));
                        }
                        p = at_col(&s, nth_line(&s, l0), c);
                        out.text = Some(s);
                    }
                    out.sel = (p, p);
                }
                return out;
            }
            Mode::Visual | Mode::VisualLine | Mode::VisualBlock => return self.visual(t, head, key, out),
            Mode::Normal => {}
        }
        let c = match key {
            Key::Escape => {
                self.pending.clear();
                let p = clamp(t, head);
                out.sel = (p, p);
                return out;
            }
            Key::Redo => {
                out.redo = true;
                return out;
            }
            Key::Block => {
                self.pending.clear();
                self.mode = Mode::VisualBlock;
                self.anchor = head;
                self.block_cur = clamp(t, head);
                out.sel = (self.block_cur, self.block_cur);
                return out;
            }
            Key::Left => 'h',
            Key::Right => 'l',
            Key::Up => 'k',
            Key::Down => 'j',
            Key::Enter => '+',
            Key::Backspace => 'h',
            Key::Home => '0',
            Key::End => '$',
            Key::Delete => 'x',
            Key::PageUp | Key::PageDown | Key::HalfUp | Key::HalfDown => {
                let n = self.count().unwrap_or(1);
                self.pending.clear();
                let p = clamp(t, self.paged(t, head, key, n));
                out.sel = (p, p);
                return out;
            }
            Key::Inc | Key::Dec => {
                let n = self.count().unwrap_or(1) as i64;
                self.pending.clear();
                if let Some((r, w)) = bump_number(t, head, if key == Key::Inc { n } else { -n }) {
                    let mut s = t.to_string();
                    s.replace_range(r.clone(), &w);
                    let p = r.start + w.len() - 1;
                    out.text = Some(s);
                    out.sel = (p, p);
                }
                return out;
            }
            Key::Char(c) => c,
        };
        // `r<c>`: replace characters.
        if self.pending.ends_with('r') && self.pending.trim_start_matches(|c: char| c.is_ascii_digit()) == "r" {
            let n = self.count().unwrap_or(1);
            self.pending.clear();
            let mut end = head;
            for _ in 0..n {
                if end >= line_end(t, head) {
                    return out;
                }
                end = next_char(t, end);
            }
            let mut s = t.to_string();
            s.replace_range(head..end, &c.to_string().repeat(n));
            let p = head + c.len_utf8() * (n - 1);
            out.text = Some(s);
            out.sel = (p, p);
            return out;
        }
        self.pending.push(c);
        let pend = self.pending.clone();
        // Split into count, operator (d/c/y) and the rest.
        // A leading `0` is the motion, not a count.
        let digits: String = if pend.starts_with('0') { String::new() } else { pend.chars().take_while(char::is_ascii_digit).collect() };
        let rest = &pend[digits.len()..];
        if rest.is_empty() {
            return out;
        }
        let n = self.count().unwrap_or(1);
        let (op, motion) = match rest.chars().next() {
            Some(o @ ('d' | 'c' | 'y' | '>' | '<')) => (Some(o), &rest[1..]),
            Some('g') if rest.starts_with("gu") || rest.starts_with("gU") || rest.starts_with("g~") || rest.starts_with("g?") => (rest.chars().nth(1), &rest[2..]),
            _ => (None, rest),
        };
        // Motion text after an operator may carry its own count (`d3w`).
        let m_digits: String = motion.chars().take_while(char::is_ascii_digit).filter(|_| op.is_some()).collect();
        let (motion, n) = if !m_digits.is_empty() && motion.len() > m_digits.len() {
            (&motion[m_digits.len()..], n * m_digits.parse::<usize>().unwrap_or(1))
        } else if !m_digits.is_empty() {
            return out;
        } else {
            (motion, n)
        };
        if motion.is_empty() || motion == "g" {
            return out;
        }
        // Keys that wait for one more character.
        let waits = matches!(motion, "f" | "t" | "F" | "T" | "'" | "`" | "Z")
            || (op.is_none() && matches!(motion, "m" | "q" | "@" | "z"))
            || (op.is_some() && matches!(motion, "i" | "a"));
        if waits {
            return out;
        }
        if op.is_none() && motion.chars().count() == 2 {
            let mut it = motion.chars();
            let (a, b) = (it.next().unwrap(), it.next().unwrap());
            match a {
                'm' => {
                    self.pending.clear();
                    self.marks.insert(b, (line_index(t, head), col(t, head)));
                    return out;
                }
                'q' => {
                    self.pending.clear();
                    if b.is_ascii_alphanumeric() && self.replaying == 0 {
                        self.recording = Some((b, vec![]));
                    }
                    return out;
                }
                'z' => {
                    self.pending.clear();
                    out.scroll = scroll_for(b);
                    if matches!(b, '.' | '-') {
                        let p = first_nonblank(t, head);
                        out.sel = (p, p);
                    }
                    return out;
                }
                'Z' => {
                    self.pending.clear();
                    out.close = matches!(b, 'Z' | 'Q');
                    out.save = b == 'Z';
                    return out;
                }
                _ => {}
            }
        }
        if let Some((kind, ch)) = {
            let mut it = motion.chars();
            match (it.next(), it.next(), it.next()) {
                (Some(k @ ('f' | 't' | 'F' | 'T')), Some(c), None) => Some((k, c)),
                _ => None,
            }
        } {
            self.last_find = Some((kind, ch));
        }
        if let Some(o) = op {
            // Text objects.
            let mut it = motion.chars();
            if let (Some(ia @ ('i' | 'a')), Some(obj), None) = (it.next(), it.next(), it.next()) {
                self.pending.clear();
                let Some((r, lw)) = text_object(t, head, ia == 'i', obj, n) else { return out };
                if r.is_empty() && o != 'c' {
                    return out;
                }
                return self.operate(t, head, o, r, lw);
            }
            // `dd`, `cc`, `yy`, `>>`, `<<`: whole lines.
            let doubled = motion.len() == 1 && motion.starts_with(o);
            if (doubled || motion.len() == 2 && motion.starts_with('g') && motion.ends_with(o)) && matches!(o, '>' | '<' | 'u' | 'U' | '~' | '?') {
                self.pending.clear();
                let last = nth_line(t, (line_index(t, head) + n - 1).min(line_count(t) - 1));
                return self.operate(t, head, o, line_start(t, head)..line_end(t, last), true);
            }
            if motion.len() == 1 && motion.starts_with(o) {
                self.pending.clear();
                let last = nth_line(t, (line_index(t, head) + n - 1).min(line_count(t) - 1));
                let r = line_range(t, head, last);
                let text = &t[r.clone()];
                self.register = text.trim_start_matches('\n').to_string();
                if !self.register.ends_with('\n') {
                    self.register.push('\n');
                }
                self.linewise = true;
                self.blockwise = false;
                out.yanked = Some(self.register.clone());
                match o {
                    'y' => {}
                    'd' => {
                        let mut s = t.to_string();
                        s.replace_range(r.clone(), "");
                        let p = first_nonblank(&s, r.start.min(s.len()).min(if r.start > 0 && r.end == t.len() { line_start(&s, r.start.min(s.len())) } else { r.start }));
                        out.text = Some(s);
                        out.sel = (p, p);
                    }
                    _ => {
                        // Keep the indent, clear the rest.
                        let s0 = line_start(t, head);
                        let e = line_end(t, last);
                        let indent_end = first_nonblank(t, head);
                        let mut s = t.to_string();
                        s.replace_range(indent_end..e, "");
                        self.mode = Mode::Insert;
                        out.text = Some(s);
                        out.sel = (indent_end.max(s0), indent_end.max(s0));
                    }
                }
                return out;
            }
            self.prepare(t, head, motion);
            let Some(to) = self.motion(t, head, motion, n) else {
                if !matches!(motion, "g") {
                    self.pending.clear();
                }
                return out;
            };
            self.pending.clear();
            let linewise = matches!(motion, "j" | "k" | "gg" | "G" | "+" | "-" | "_" | "H" | "M" | "L") || motion.starts_with('\'');
            let forward_find = |k: char| matches!(k, 'f' | 't');
            let inclusive = matches!(motion, "e" | "E" | "ge" | "gE" | "%")
                || motion.chars().next().is_some_and(forward_find) && motion.chars().count() == 2
                || (matches!(motion, ";" | ",") && self.last_find.is_some_and(|(k, _)| forward_find(k) == (motion == ";")));
            let r = if linewise {
                line_range(t, head, to)
            } else {
                let (a, mut b) = (head.min(to), head.max(to));
                // `e`, `f`, `t` and `%` include the character they land on.
                if inclusive && b < t.len() {
                    b = next_char(t, b);
                }
                // `cw` acts like `ce` on a word.
                if o == 'c' && matches!(motion, "w" | "W") && char_at(t, head).is_some_and(|c| !c.is_whitespace()) {
                    let mut e = head;
                    for _ in 0..n {
                        e = word_end(t, e, motion == "W");
                    }
                    b = next_char(t, e).min(line_end(t, head).max(next_char(t, e).min(t.len())));
                }
                // A word motion stops at the end of the line.
                if matches!(motion, "w" | "W") {
                    b = b.min(line_end(t, a).max(a));
                }
                a..b
            };
            return self.operate(t, head, o, r, linewise);
        }
        // `r` waits for its character.
        if motion == "r" {
            return out;
        }
        if motion == ":" {
            self.pending.clear();
            out.ex = Some(if n > 1 { format!(".,.+{}", n - 1) } else { String::new() });
            return out;
        }
        // Motions.
        self.prepare(t, head, motion);
        if let Some(to) = self.motion(t, head, motion, n) {
            self.pending.clear();
            let p = clamp(t, to);
            out.sel = (p, p);
            return out;
        }
        self.pending.clear();
        let mut s = t.to_string();
        let ls = line_start(t, head);
        let le = line_end(t, head);
        match motion {
            "i" => self.mode = Mode::Insert,
            "a" => {
                self.mode = Mode::Insert;
                let p = if head < le { next_char(t, head) } else { head };
                out.sel = (p, p);
            }
            "I" => {
                self.mode = Mode::Insert;
                let p = first_nonblank(t, head);
                out.sel = (p, p);
            }
            "A" => {
                self.mode = Mode::Insert;
                out.sel = (le, le);
            }
            "o" | "O" => {
                self.mode = Mode::Insert;
                let indent = &t[ls..first_nonblank(t, head)];
                let (at, ins) = if motion == "o" { (le, format!("\n{indent}")) } else { (ls, format!("{indent}\n")) };
                s.insert_str(at, &ins);
                let p = if motion == "o" { at + ins.len() } else { at + indent.len() };
                out.text = Some(s);
                out.sel = (p, p);
            }
            "~" => {
                let mut e = head;
                for _ in 0..n {
                    if e < le {
                        e = next_char(t, e);
                    }
                }
                if e == head {
                    return out;
                }
                s.replace_range(head..e, &toggle_case(&t[head..e]));
                let p = clamp(&s, e);
                out.text = Some(s);
                out.sel = (p, p);
            }
            "x" | "X" | "s" | "D" | "C" | "S" => {
                let r = match motion {
                    "x" | "s" => {
                        let mut e = head;
                        for _ in 0..n {
                            if e < le {
                                e = next_char(t, e);
                            }
                        }
                        head..e
                    }
                    "X" => {
                        let mut b = head;
                        for _ in 0..n {
                            if b > ls {
                                b = prev_char(t, b);
                            }
                        }
                        b..head
                    }
                    "S" => first_nonblank(t, head)..le,
                    _ => head..le,
                };
                if r.is_empty() && !matches!(motion, "s" | "S" | "C") {
                    return out;
                }
                self.register = t[r.clone()].to_string();
                self.linewise = false;
                self.blockwise = false;
                out.yanked = Some(self.register.clone());
                s.replace_range(r.clone(), "");
                if matches!(motion, "s" | "S" | "C") {
                    self.mode = Mode::Insert;
                }
                let p = if self.mode == Mode::Insert { r.start } else { clamp(&s, r.start) };
                out.text = Some(s);
                out.sel = (p, p);
            }
            "p" | "P" => {
                if self.register.is_empty() {
                    return out;
                }
                let reg = self.register.repeat(n);
                if self.blockwise {
                    // Column-wise: one row per line from the cursor down.
                    let c = col(t, head) + usize::from(motion == "p" && head < le);
                    let l0 = line_index(t, head);
                    for (i, row) in self.register.split('\n').enumerate() {
                        let l = l0 + i;
                        while line_count(&s) <= l {
                            s.push('\n');
                        }
                        let ls2 = nth_line(&s, l);
                        let len = s[ls2..line_end(&s, ls2)].chars().count();
                        let at = at_col(&s, ls2, c);
                        s.insert_str(at, &format!("{}{row}", " ".repeat(c.saturating_sub(len))));
                    }
                    let p = at_col(&s, nth_line(&s, l0), c);
                    out.text = Some(s);
                    out.sel = (p, p);
                    return out;
                }
                let p = if self.linewise {
                    if motion == "p" {
                        let at = if le < t.len() { le + 1 } else { le };
                        let ins = if le < t.len() { reg.clone() } else { format!("\n{}", reg.trim_end_matches('\n')) };
                        s.insert_str(at, &ins);
                        first_nonblank(&s, if le < t.len() { at } else { at + 1 })
                    } else {
                        s.insert_str(ls, &reg);
                        first_nonblank(&s, ls)
                    }
                } else {
                    let at = if motion == "p" && head < le { next_char(t, head) } else { head };
                    s.insert_str(at, &reg);
                    prev_char(&s, at + reg.len())
                };
                out.text = Some(s);
                out.sel = (p, p);
            }
            "J" | "gJ" => {
                let (s, p) = join_lines(t, line_index(t, head), n.max(2) - 1, motion == "gJ");
                out.text = Some(s);
                out.sel = (p, p);
            }
            "Y" => {
                let r = line_range(t, head, nth_line(t, (line_index(t, head) + n - 1).min(line_count(t) - 1)));
                let at = out.sel;
                out = self.operate(t, head, 'y', r, true);
                out.sel = at;
            }
            "R" => {
                self.mode = Mode::Insert;
                self.replace = true;
            }
            "gi" | "gI" => {
                self.mode = Mode::Insert;
                let p = if motion == "gi" { self.last_insert.unwrap_or(head).min(t.len()) } else { ls };
                let p = if t.is_char_boundary(p) { p } else { head };
                out.sel = (p, p);
            }
            "gv" => {
                if let Some((m, a, c)) = self.last_visual {
                    let at = |(l, c): (usize, usize)| at_col(t, nth_line(t, l.min(line_count(t) - 1)), c);
                    out.sel = self.select(t, m, at(a), clamp(t, at(c)));
                }
            }
            "u" => out.undo = true,
            "v" => {
                self.mode = Mode::Visual;
                self.anchor = head;
                out.sel = (head, next_char(t, head));
            }
            "V" => {
                self.mode = Mode::VisualLine;
                self.anchor = head;
                self.vl_head = Some(head);
                let r = line_range(t, head, head);
                out.sel = (r.start, r.end);
            }
            "/" | "?" => out.search = true,
            _ => {}
        }
        out
    }

    /// The block's lines and columns: (first line, last line, first
    /// column, last column).
    fn block_geom(&self, t: &str) -> (usize, usize, usize, usize) {
        let (a, b) = (self.anchor.min(t.len()), self.block_cur.min(t.len()));
        let (la, lb) = (line_index(t, a), line_index(t, b));
        let (ca, cb) = (col(t, a), col(t, b));
        (la.min(lb), la.max(lb), ca.min(cb), ca.max(cb))
    }

    /// A page (or half of one) up or down from `p`, keeping the column.
    fn paged(&self, t: &str, p: usize, key: Key, n: usize) -> usize {
        let page = self.view.map_or(20, |(a, b)| (b - a).max(1));
        let half = matches!(key, Key::HalfUp | Key::HalfDown);
        let by = if half { page.div_ceil(2) } else { page } * n;
        self.motion(t, p, if matches!(key, Key::PageDown | Key::HalfDown) { "j" } else { "k" }, by).unwrap_or(p)
    }

    fn visual(&mut self, t: &str, head: usize, key: Key, mut out: Out) -> Out {
        let block = self.mode == Mode::VisualBlock;
        let line = self.mode == Mode::VisualLine;
        // The head is the cursor; the selection covers anchor..=head.
        let cur = self.visual_cur(t, head);
        let range = |anchor: usize, cur: usize, line: bool| {
            if line {
                line_range(t, anchor, cur)
            } else {
                let (a, b) = (anchor.min(cur), anchor.max(cur));
                a..next_char(t, b)
            }
        };
        let c = match key {
            Key::Escape => {
                self.mode = Mode::Normal;
                self.pending.clear();
                self.vl_head = None;
                let p = clamp(t, cur);
                out.sel = (p, p);
                return out;
            }
            Key::Block => {
                self.pending.clear();
                self.vl_head = None;
                if block {
                    self.mode = Mode::Normal;
                } else {
                    self.mode = Mode::VisualBlock;
                    self.block_cur = cur;
                }
                out.sel = (cur, cur);
                return out;
            }
            Key::Left | Key::Backspace => 'h',
            Key::Right => 'l',
            Key::Up => 'k',
            Key::Down => 'j',
            Key::Home => '0',
            Key::End => '$',
            Key::Enter => '+',
            Key::Delete => 'x',
            Key::Char(c) => c,
            Key::PageUp | Key::PageDown | Key::HalfUp | Key::HalfDown => {
                self.pending.clear();
                let to = clamp(t, self.paged(t, cur, key, 1));
                out.sel = self.select(t, self.mode, self.anchor, to);
                return out;
            }
            _ => return out,
        };
        let ranges: Vec<Range<usize>> = if block { self.block_ranges(t) } else { vec![range(self.anchor, cur, line)] };
        // `r<c>`: every selected character becomes `c`.
        if self.pending == "r" {
            self.pending.clear();
            let mut s = t.to_string();
            for r in ranges.iter().rev() {
                let rep: String = t[r.clone()].chars().map(|x| if x == '\n' { x } else { c }).collect();
                s.replace_range(r.clone(), &rep);
            }
            self.mode = Mode::Normal;
            self.vl_head = None;
            let p = clamp(&s, ranges[0].start);
            out.text = Some(s);
            out.sel = (p, p);
            return out;
        }
        self.pending.push(c);
        let pend = self.pending.clone();
        let digits: String = pend.chars().take_while(|c| c.is_ascii_digit()).collect();
        let digits = if digits.starts_with('0') { String::new() } else { digits };
        let motion = &pend[digits.len()..];
        if motion.is_empty() || matches!(motion, "g" | "f" | "t" | "F" | "T" | "'" | "`" | "r" | "m" | "z") || (!block && matches!(motion, "i" | "a")) {
            return out;
        }
        let n = digits.parse().unwrap_or(1);
        let two: Vec<char> = motion.chars().collect();
        if two.len() == 2 && matches!(two[0], 'f' | 't' | 'F' | 'T') {
            self.last_find = Some((two[0], two[1]));
        }
        if two.len() == 2 && matches!(two[0], 'm' | 'z') {
            self.pending.clear();
            if two[0] == 'm' {
                self.marks.insert(two[1], (line_index(t, cur), col(t, cur)));
            } else {
                out.scroll = scroll_for(two[1]);
            }
            return out;
        }
        // The capitals work on whole lines.
        if !block && matches!(motion, "D" | "X" | "Y" | "C" | "S" | "R") {
            self.mode = Mode::VisualLine;
            self.vl_head = Some(cur);
            self.pending.clear();
            let k = match motion {
                "D" | "X" => 'd',
                "Y" => 'y',
                _ => 'c',
            };
            return self.visual(t, head, Key::Char(k), out);
        }
        // In a block, to the ends of its lines.
        if block && matches!(motion, "D" | "X" | "Y" | "C" | "S" | "R") {
            let (l0, l1, c0, _) = self.block_geom(t);
            let widest = (l0..=l1).map(|l| t[nth_line(t, l)..line_end(t, nth_line(t, l))].chars().count()).max().unwrap_or(0);
            if matches!(motion, "D" | "C") {
                let ls: Vec<Range<usize>> = (l0..=l1).map(|l| at_col(t, nth_line(t, l), c0)..line_end(t, nth_line(t, l))).collect();
                self.pending.clear();
                self.register = ls.iter().map(|r| &t[r.clone()]).collect::<Vec<_>>().join("\n");
                (self.linewise, self.blockwise) = (false, widest > c0);
                out.yanked = Some(self.register.clone());
                let mut s = t.to_string();
                for r in ls.iter().rev() {
                    s.replace_range(r.clone(), "");
                }
                let top = ls[0].start;
                self.mode = Mode::Normal;
                let mut p = clamp(&s, top);
                if motion == "C" {
                    self.mode = Mode::Insert;
                    self.block_insert = Some((l0, l1, c0, false));
                    p = top;
                }
                out.text = Some(s);
                out.sel = (p, p);
                return out;
            }
            let (a, b) = (nth_line(t, l0), nth_line(t, l1));
            out.sel = self.select(t, Mode::VisualLine, a, b);
            self.pending.clear();
            let k = match motion {
                "X" => 'd',
                "Y" => 'y',
                _ => 'c',
            };
            return self.visual(t, b, Key::Char(k), out);
        }
        // Text objects grow the selection to the object.
        if !block && two.len() == 2 && matches!(two[0], 'i' | 'a') {
            self.pending.clear();
            if let Some((r, lw)) = text_object(t, cur, two[0] == 'i', two[1], n)
                && !r.is_empty()
            {
                let last = prev_char(t, r.end);
                if lw {
                    self.mode = Mode::VisualLine;
                    self.anchor = r.start;
                    self.vl_head = Some(last);
                    let lr = line_range(t, r.start, last);
                    out.sel = (lr.start, lr.end);
                } else {
                    self.anchor = r.start;
                    out.sel = (r.start, r.end);
                }
            }
            return out;
        }
        self.prepare(t, cur, motion);
        if let Some(to) = self.motion(t, cur, motion, n) {
            self.pending.clear();
            let to = clamp(t, to);
            if block {
                self.block_cur = to;
                out.sel = (to, to);
                return out;
            }
            let r = range(self.anchor, to, line);
            if line {
                self.vl_head = Some(to);
            }
            out.sel = if to >= self.anchor { (r.start, r.end) } else { (r.end, r.start) };
            return out;
        }
        self.pending.clear();
        let r = ranges[0].clone();
        let (l0, l1, c0, c1) = self.block_geom(t);
        match motion {
            "d" | "x" | "y" | "c" | "s" if block => {
                self.register = ranges.iter().map(|r| &t[r.clone()]).collect::<Vec<_>>().join("\n");
                self.blockwise = true;
                self.linewise = false;
                out.yanked = Some(self.register.clone());
                let top = ranges[0].start;
                if motion == "y" {
                    self.mode = Mode::Normal;
                    out.sel = (top, top);
                    return out;
                }
                let mut s = t.to_string();
                for r in ranges.iter().rev() {
                    s.replace_range(r.clone(), "");
                }
                if matches!(motion, "c" | "s") {
                    self.mode = Mode::Insert;
                    self.block_insert = Some((l0, l1, c0, false));
                    out.sel = (top, top);
                } else {
                    self.mode = Mode::Normal;
                    let p = clamp(&s, top);
                    out.sel = (p, p);
                }
                out.text = Some(s);
            }
            "I" | "A" if block => {
                let c = if motion == "I" { c0 } else { c1 + 1 };
                self.block_insert = Some((l0, l1, c, motion == "A"));
                self.mode = Mode::Insert;
                let ls = nth_line(t, l0);
                let len = t[ls..line_end(t, ls)].chars().count();
                if len < c {
                    let mut s = t.to_string();
                    s.insert_str(line_end(t, ls), &" ".repeat(c - len));
                    let p = at_col(&s, ls, c);
                    out.text = Some(s);
                    out.sel = (p, p);
                } else {
                    let p = at_col(t, ls, c);
                    out.sel = (p, p);
                }
            }
            "d" | "x" | "y" | "c" | "s" => {
                self.register = t[r.clone()].to_string();
                self.linewise = line;
                self.blockwise = false;
                if line && !self.register.ends_with('\n') {
                    self.register = format!("{}\n", self.register.trim_start_matches('\n'));
                }
                out.yanked = Some(self.register.clone());
                self.vl_head = None;
                if motion == "y" {
                    self.mode = Mode::Normal;
                    out.sel = (r.start, r.start);
                    return out;
                }
                let mut s = t.to_string();
                s.replace_range(r.clone(), "");
                self.mode = if matches!(motion, "c" | "s") { Mode::Insert } else { Mode::Normal };
                let p = if self.mode == Mode::Insert { r.start } else { clamp(&s, r.start) };
                out.text = Some(s);
                out.sel = (p, p);
            }
            "J" | "gJ" => {
                let (a, b) = if block { (l0, l1) } else { (line_index(t, self.anchor.min(cur)), line_index(t, self.anchor.max(cur))) };
                let (s, p) = join_lines(t, a, (b - a).max(1), motion == "gJ");
                self.mode = Mode::Normal;
                self.vl_head = None;
                out.text = Some(s);
                out.sel = (p, p);
            }
            "~" | "u" | "U" | "g~" | "gu" | "gU" | "g?" => {
                let mut s = t.to_string();
                for r in ranges.iter().rev() {
                    s.replace_range(r.clone(), &change_case(&t[r.clone()], c));
                }
                self.mode = Mode::Normal;
                self.vl_head = None;
                let p = clamp(&s, ranges[0].start);
                out.text = Some(s);
                out.sel = (p, p);
            }
            ">" | "<" => {
                let (a, b) = if block { (l0, l1) } else { (line_index(t, self.anchor.min(cur)), line_index(t, self.anchor.max(cur))) };
                let mut s = t.to_string();
                for _ in 0..n {
                    s = shift_lines(&s, a, b, motion == ">", &self.unit());
                }
                self.mode = Mode::Normal;
                self.vl_head = None;
                let p = first_nonblank(&s, nth_line(&s, a));
                out.text = Some(s);
                out.sel = (p, p);
            }
            "gv" => {
                if let Some((m, a, c)) = self.last_visual {
                    let at = |(l, c): (usize, usize)| at_col(t, nth_line(t, l.min(line_count(t) - 1)), c);
                    out.sel = self.select(t, m, at(a), at(c));
                }
            }
            ":" => {
                let (a, b) = if block { (l0, l1) } else { (line_index(t, self.anchor.min(cur)), line_index(t, self.anchor.max(cur))) };
                self.marks.insert('<', (a, 0));
                self.marks.insert('>', (b, 0));
                self.mode = Mode::Normal;
                self.vl_head = None;
                out.sel = (cur, cur);
                out.ex = Some("'<,'>".into());
            }
            "o" | "O" => {
                let old = self.anchor;
                self.anchor = cur;
                if block {
                    self.block_cur = old;
                    out.sel = (old, old);
                } else if line {
                    self.vl_head = Some(old);
                    let r = range(self.anchor, old, true);
                    out.sel = if old >= self.anchor { (r.start, r.end) } else { (r.end, r.start) };
                } else {
                    let r = range(self.anchor, old, false);
                    out.sel = if old >= self.anchor { (r.start, r.end) } else { (r.end, r.start) };
                }
            }
            "p" | "P" if !block && !self.register.is_empty() => {
                let reg = if self.linewise && !line { self.register.trim_end_matches('\n').to_string() } else { self.register.clone() };
                let reg = if line && !self.linewise && r.end <= t.len() && t[r.clone()].ends_with('\n') { format!("{reg}\n") } else { reg };
                let old = t[r.clone()].to_string();
                let mut s = t.to_string();
                s.replace_range(r.clone(), &reg);
                self.register = old;
                self.linewise = line;
                self.blockwise = false;
                self.mode = Mode::Normal;
                self.vl_head = None;
                let p = clamp(&s, r.start + reg.len().saturating_sub(1).min(s.len() - r.start.min(s.len())));
                out.text = Some(s);
                out.sel = (p, p);
            }
            "v" | "V" => {
                let want = if motion == "v" { Mode::Visual } else { Mode::VisualLine };
                if self.mode == want {
                    self.mode = Mode::Normal;
                    self.vl_head = None;
                    out.sel = (cur, cur);
                } else {
                    self.mode = want;
                    let r = range(self.anchor, cur, want == Mode::VisualLine);
                    self.vl_head = (want == Mode::VisualLine).then_some(cur);
                    out.sel = (r.start, r.end);
                }
            }
            _ => {}
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Run keys from a cursor at `at`; returns (text, cursor, mode).
    /// Esc is `\u{1b}`, Ctrl+V `\u{16}`.
    fn run(t: &str, at: usize, keys: &str) -> (String, usize, Mode) {
        let mut v = Vim::default();
        run_with(&mut v, t, at, keys)
    }

    fn run_with(v: &mut Vim, t: &str, at: usize, keys: &str) -> (String, usize, Mode) {
        let mut text = t.to_string();
        let mut sel = (at, at);
        for c in keys.chars() {
            let k = match c {
                '\u{1b}' => Key::Escape,
                '\u{16}' => Key::Block,
                _ if v.mode == Mode::Insert => {
                    let p = sel.1;
                    text.insert(p, c);
                    v.observe(Key::Char(c));
                    sel = (p + c.len_utf8(), p + c.len_utf8());
                    continue;
                }
                c => Key::Char(c),
            };
            let o = v.key(&text, sel, k);
            if let Some(t) = o.text {
                text = t;
            }
            sel = o.sel;
        }
        (text, sel.1, v.mode)
    }

    #[test]
    fn motions() {
        let t = "one two  three\nfour\n\nsix";
        assert_eq!(run(t, 0, "w").1, 4);
        assert_eq!(run(t, 0, "2w").1, 9);
        assert_eq!(run(t, 0, "e").1, 2);
        assert_eq!(run(t, 9, "b").1, 4);
        assert_eq!(run(t, 0, "$").1, 13);
        assert_eq!(run(t, 5, "0").1, 0);
        assert_eq!(run(t, 2, "j").1, 17);
        assert_eq!(run(t, 2, "jj").1, 20);
        assert_eq!(run(t, 0, "G").1, 21);
        assert_eq!(run(t, 21, "gg").1, 0);
        assert_eq!(run(t, 0, "l3l").1, 4);
    }

    #[test]
    fn editing() {
        assert_eq!(run("one two", 0, "dw").0, "two");
        assert_eq!(run("one two", 0, "cwyes\u{1b}").0, "yes two");
        assert_eq!(run("a\nb\nc", 2, "dd").0, "a\nc");
        assert_eq!(run("a\nb\nc", 4, "dd").0, "a\nb");
        assert_eq!(run("a\nb\nc", 0, "ddp").0, "b\na\nc");
        assert_eq!(run("a\nb\nc", 0, "yyP").0, "a\na\nb\nc");
        assert_eq!(run("abc", 0, "xp").0, "bac");
        assert_eq!(run("abc", 1, "D").0, "a");
        assert_eq!(run("abc", 1, "rX").0, "aXc");
        assert_eq!(run("ab", 0, "Ax\u{1b}").0, "abx");
        assert_eq!(run("  ab", 3, "ox\u{1b}").0, "  ab\n  x");
        assert_eq!(run("a\n  b", 0, "J").0, "a b");
        assert_eq!(run("one two three", 0, "d2w").0, "three");
        assert_eq!(run("one two three", 0, "2dw").0, "three");
        let (t, p, m) = run("abc", 2, "i\u{1b}");
        assert_eq!((t.as_str(), p, m), ("abc", 1, Mode::Normal));
    }

    #[test]
    fn visual() {
        assert_eq!(run("hello world", 0, "vlld").0, "lo world");
        assert_eq!(run("a\nb\nc", 0, "Vjd").0, "c");
        assert_eq!(run("hello world", 6, "vey0P").0, "worldhello world");
    }

    #[test]
    fn finds_and_brackets() {
        let t = "call(a, (b), c) x";
        assert_eq!(run(t, 0, "fa").1, 1);
        assert_eq!(run(t, 2, "fa").1, 5);
        assert_eq!(run(t, 0, "f,;").1, 11);
        assert_eq!(run(t, 0, "f,;,").1, 6);
        assert_eq!(run(t, 0, "tb").1, 8);
        assert_eq!(run(t, 0, "t,;").1, 10);
        assert_eq!(run(t, 14, "Fa").1, 5);
        assert_eq!(run(t, 14, "Ta").1, 6);
        assert_eq!(run(t, 0, "%").1, 14);
        assert_eq!(run(t, 14, "%").1, 4);
        assert_eq!(run(t, 0, "dt(").0, "(a, (b), c) x");
        assert_eq!(run(t, 0, "df,").0, " (b), c) x");
        assert_eq!(run(t, 4, "d%").0, "call x");
        assert_eq!(run("a\n\nb\nc\n\nd", 0, "}").1, 2);
        assert_eq!(run("a\n\nb\nc\n\nd", 0, "}}").1, 7);
        assert_eq!(run("a\n\nb\nc\n\nd", 8, "{").1, 7);
    }

    #[test]
    fn text_objects() {
        assert_eq!(run("one two three", 5, "diw").0, "one  three");
        assert_eq!(run("one two three", 5, "daw").0, "one three");
        assert_eq!(run("one two", 5, "daw").0, "one");
        assert_eq!(run("one two three", 5, "ciwX\u{1b}").0, "one X three");
        assert_eq!(run(r#"say "hi there" now"#, 6, "di\"").0, r#"say "" now"#);
        assert_eq!(run(r#"say "hi there" now"#, 0, "da\"").0, "say now");
        assert_eq!(run("f(a, (b))", 6, "di(").0, "f(a, ())");
        assert_eq!(run("f(a, (b))", 6, "d2i(").0, "f()");
        assert_eq!(run("f(a, (b))", 3, "da(").0, "f");
        assert_eq!(run("x [1, 2] y", 4, "ci]9\u{1b}").0, "x [9] y");
        assert_eq!(run("fn {\n  a\n  b\n}", 7, "di{").0, "fn {\n}");
        assert_eq!(run("a\nb\n\nc\nd", 0, "dip").0, "\nc\nd");
        assert_eq!(run("a\nb\n\nc\nd", 0, "dap").0, "c\nd");
        assert_eq!(run("a\nb\n\nc\nd", 6, "yipP").0, "a\nb\n\nc\nd\nc\nd");
        assert_eq!(run("one two three", 5, "viwd").0, "one  three");
        assert_eq!(run("a (bc) d", 4, "vi(d").0, "a () d");
    }

    #[test]
    fn repeat_indent_and_case() {
        assert_eq!(run("a b c d", 0, "dw..").0, "d");
        assert_eq!(run("one\ntwo\nthree", 0, "A;\u{1b}j.j.").0, "one;\ntwo;\nthree;");
        assert_eq!(run("one two", 0, "cwX\u{1b}w.").0, "X X");
        assert_eq!(run("aaaa", 0, "x2.").0, "a");
        assert_eq!(run("a\nb\nc", 0, ">>").0, "\ta\nb\nc");
        assert_eq!(run("a\nb\nc", 0, "2>>j.").0, "\ta\n\t\tb\n\tc");
        assert_eq!(run("\t\ta\n      b", 0, "<<j<<").0, "\ta\n  b");
        assert_eq!(run("a\nb\nc", 0, ">j").0, "\ta\n\tb\nc");
        assert_eq!(run("a\nb\nc", 0, "Vj>").0, "\ta\n\tb\nc");
        let mut v = Vim { indent: "  ".into(), ..Default::default() };
        assert_eq!(run_with(&mut v, "a", 0, ">>").0, "  a");
        assert_eq!(run("hello", 0, "~~").0, "HEllo");
        assert_eq!(run("hello", 0, "3~").0, "HELlo");
        assert_eq!(run("hello world", 0, "veU").0, "HELLO world");
        assert_eq!(run("Hello", 0, "Vu").0, "hello");
        assert_eq!(run("hello", 0, "vlr*").0, "**llo");
    }

    #[test]
    fn marks_and_macros() {
        let t = "one\ntwo\nthree\nfour";
        assert_eq!(run(t, 5, "majj'a").1, 4);
        assert_eq!(run(t, 5, "majj`a").1, 5);
        assert_eq!(run(t, 4, "majd'a").0, "one\nfour");
        assert_eq!(run(t, 0, "qaA!\u{1b}jq@a@@").0, "one!\ntwo!\nthree!\nfour");
        assert_eq!(run(t, 0, "qaI- \u{1b}jq3@a").0, "- one\n- two\n- three\n- four");
        // An empty or missing register does nothing.
        assert_eq!(run(t, 0, "@z").0, t);
    }

    #[test]
    fn block_visual() {
        let t = "abcd\nefgh\nijkl";
        assert_eq!(run(t, 1, "\u{16}jld").0, "ad\neh\nijkl");
        assert_eq!(run(t, 1, "\u{16}jjy$p").0, "abcdb\nefghf\nijklj");
        assert_eq!(run(t, 0, "\u{16}jjI# \u{1b}").0, "# abcd\n# efgh\n# ijkl");
        assert_eq!(run("ab\nc\nde", 1, "\u{16}jjA;\u{1b}").0, "ab;\nc ;\nde;");
        assert_eq!(run(t, 1, "\u{16}jlcX\u{1b}").0, "aXd\neXh\nijkl");
        assert_eq!(run(t, 0, "\u{16}jlU").0, "ABcd\nEFgh\nijkl");
        assert_eq!(run(t, 0, "\u{16}jr.").0, ".bcd\n.fgh\nijkl");
        let mut v = Vim::default();
        run_with(&mut v, t, 1, "\u{16}jl");
        assert_eq!(v.block_ranges(t), vec![1..3, 6..8]);
    }

    #[test]
    fn repeats_visual_changes() {
        // As many characters, lines, or as big a block again.
        assert_eq!(run("abcd abcd", 0, "vldw.").0, "cd cd");
        assert_eq!(run("a\nb\nc\nd\ne", 0, "Vjd.").0, "e");
        assert_eq!(run("one two", 0, "vecX\u{1b}w.").0, "X X");
        assert_eq!(run("ab\ncd\nef\ngh", 0, "\u{16}jdjj.").0, "b\nd\nf\nh");
        assert_eq!(run("ab\ncd\nef\ngh", 0, "\u{16}jI- \u{1b}jj.").0, "- ab\n- cd\n- ef\n- gh");
        assert_eq!(run("abc abc", 0, "vlUw.").0, "ABc ABc");
        assert_eq!(run("a\nb\nc\nd", 0, "Vj>jj.").0, "\ta\n\tb\n\tc\n\td");
        // Twice, and after a change that was not visual.
        assert_eq!(run("aabbccdd", 0, "vld..").0, "dd");
        assert_eq!(run("aabbcc x", 0, "vldx.").0, "cc x");
        assert_eq!(run("one two three", 0, "vey\"_dd").0, "");
    }

    #[test]
    fn registers() {
        assert_eq!(run("one two", 0, "\"aywwyw0\"aP").0, "one one two");
        assert_eq!(run("a\nb\nc", 0, "\"ayyj\"Ayyj\"ap").0, "a\nb\nc\na\nb");
        assert_eq!(run("one two", 0, "yww\"_dwP").0, "oneone  ");
        // A yank is kept in "0 through deletes.
        assert_eq!(run("one two", 0, "ywwdw\"0P").0, "oneone  ");
        assert_eq!(run("a b c", 0, "\"qdw.").0, "c");
        let mut v = Vim { clipboard: "clip".into(), ..Default::default() };
        assert_eq!(run_with(&mut v, "x", 0, "\"+p").0, "xclip");
        v.key("word x", (0, 0), Key::Char('"'));
        v.key("word x", (0, 0), Key::Char('*'));
        assert!(v.wants_clipboard());
        v.key("word x", (0, 0), Key::Char('y'));
        assert_eq!(v.key("word x", (0, 0), Key::Char('w')).clip.as_deref(), Some("word "));
        assert!(!v.wants_clipboard());
    }

    #[test]
    fn more_motions_and_operators() {
        let t = "a-b c.d (e f) g";
        assert_eq!(run(t, 0, "W").1, 4);
        assert_eq!(run(t, 0, "E").1, 2);
        assert_eq!(run(t, 4, "B").1, 0);
        assert_eq!(run("one two", 5, "ge").1, 2);
        assert_eq!(run("a-b c", 4, "gE").1, 2);
        assert_eq!(run("  a\n  b\n  c", 2, "+").1, 6);
        assert_eq!(run("  a\n  b\n  c", 10, "2-").1, 2);
        assert_eq!(run("abcdef", 0, "4|").1, 3);
        assert_eq!(run("One. Two! Three", 0, "))").1, 10);
        assert_eq!(run("One. Two! Three", 12, "((").1, 5);
        // Searching for the word under the cursor.
        let t = "cat dog cat\ncatalog cat";
        assert_eq!(run(t, 0, "*").1, 8);
        assert_eq!(run(t, 0, "*n").1, 20);
        assert_eq!(run(t, 0, "*nn").1, 0);
        assert_eq!(run(t, 0, "*nN").1, 8);
        assert_eq!(run(t, 0, "#").1, 20);
        assert_eq!(run(t, 0, "g*n").1, 12);
        assert_eq!(run(t, 0, "d*").0, "cat\ncatalog cat");
        // Case, and whole lines of it.
        assert_eq!(run("one two", 0, "gUw").0, "ONE two");
        assert_eq!(run("One Two", 4, "guu").0, "one two");
        assert_eq!(run("one two", 4, "g~iw").0, "one TWO");
        assert_eq!(run("Hello", 0, "g??").0, "Uryyb");
        assert_eq!(run("one two", 0, "gUw w.").0, "ONE TWO");
        // Numbers.
        let bump = |t: &str, k| Vim::default().key(t, (0, 0), k).text;
        assert_eq!(bump("a -9 b", Key::Inc).as_deref(), Some("a -8 b"));
        assert_eq!(bump("x 10", Key::Dec).as_deref(), Some("x 9"));
        assert_eq!(bump("none", Key::Inc), None);
        assert_eq!(run("a\n b\nc", 0, "gJ").0, "a b\nc");
        assert_eq!(run("a\nb\nc", 0, "VjJ").0, "a b\nc");
        assert_eq!(run("a b\nc", 0, "YP").0, "a b\na b\nc");
        assert_eq!(run("a\nb\nc", 0, "vjD").0, "c");
        assert_eq!(run("abc def", 0, "vey$gvd").0, " def");
        assert_eq!(run("abcd\nefgh", 1, "\u{16}jD").0, "a\ne");
        assert_eq!(run("abc", 0, "Ax\u{1b}0gi!\u{1b}").0, "abcx!");
    }

    #[test]
    fn substitution_syntax() {
        let sub = |t: &str, cmd: &str| Vim::default().ex(t, (0, 0), cmd).text.unwrap_or_default();
        // The default is JavaScript's: groups, lookaround, `$1` and `$&`.
        assert_eq!(sub("ab ab", "s/(a)(b)/$2$1/g"), "ba ba");
        assert_eq!(sub("foobar foo", "s/foo(?!bar)/X/"), "foobar X");
        assert_eq!(sub("aa bb ab", "s/(\\w)\\1/<$&>/g"), "<aa> <bb> ab");
        assert_eq!(sub("a{b}", "s/{b}/-/"), "a-");
        assert_eq!(sub("a/b", "s/\\//-/"), "a-b");
        assert_eq!(sub("cost 5", "s/5/$$5/"), "cost $5");
        assert_eq!(sub("a\nb\nc", "%s/\\n/ /"), "a b c");
        assert_eq!(sub("a,b", "s/,/\\n/"), "a\nb");
        // Lower case matches any; a capital, only itself.
        assert_eq!(sub("Foo foo", "s/foo/x/g"), "x x");
        assert_eq!(sub("Foo foo", "s/Foo/x/g"), "x foo");
        assert_eq!(sub("a\na\na\na", "s/a/b/ 2"), "b\nb\na\na");
        // Vim's own, once asked for.
        let mut v = Vim::default();
        v.ex("", (0, 0), "set nopcre");
        assert_eq!(v.ex("aaa b", (0, 0), "s/a\\+/x/").text.as_deref(), Some("x b"));
        assert_eq!(v.ex("a+ (b)", (0, 0), "s/+ (\\(b\\))/\\1/").text.as_deref(), Some("ab"));
        assert_eq!(v.ex("cat scat", (0, 0), "s/\\<cat\\>/x/g").text.as_deref(), Some("x scat"));
        assert_eq!(v.ex("foobar", (0, 0), "s/foo\\zsbar/X/").text.as_deref(), Some("fooX"));
        assert_eq!(v.ex("ab12", (0, 0), "s/\\v(\\a|[a-z])+/x/").text.as_deref(), Some("x12"));
        // Asking about each.
        let mut v = Vim::default();
        let t = "a a a a";
        let o = v.ex(t, (0, 0), "s/a/bb/gc");
        assert_eq!((o.sel, o.text), ((0, 1), None));
        assert_eq!(v.prompt().as_deref(), Some("replace with bb (y/n/a/q/l)"));
        let o = v.key(t, o.sel, Key::Char('y'));
        assert_eq!((o.sel, o.text.as_deref()), ((3, 4), Some("bb a a a")));
        let o2 = v.key("bb a a a", o.sel, Key::Char('n'));
        assert_eq!((o2.sel, o2.text), ((5, 6), None));
        let o3 = v.key("bb a a a", o2.sel, Key::Char('a'));
        assert_eq!(o3.text.as_deref(), Some("bb a bb bb"));
        assert!(v.prompt().is_none());
    }

    #[test]
    fn more_ex_commands() {
        let ex = |t: &str, cmd: &str| Vim::default().ex(t, (0, 0), cmd).text.unwrap_or_default();
        assert_eq!(ex("x1\ny\nx2", "g/x/d"), "y");
        assert_eq!(ex("x1\ny\nx2", "v/x/d"), "x1\nx2");
        assert_eq!(ex("ab\ncb\nab", "g/a/s/b/!/"), "a!\ncb\na!");
        assert_eq!(ex("a\nb", "%norm A;"), "a;\nb;");
        assert_eq!(ex("a\nb", "g/./norm I- "), "- a\n- b");
        assert_eq!(ex("c\na\nb", "sort"), "a\nb\nc");
        assert_eq!(ex("a10\na9\na9", "sort! nu"), "a10\na9");
        assert_eq!(ex("a\nb\nc", "1,2j"), "a b\nc");
    }

    #[test]
    fn ex_commands() {
        let mut v = Vim::default();
        let t = "foo bar foo\nfoo\nbaz";
        let o = v.ex(t, (0, 0), "s/foo/X/");
        assert_eq!(o.text.as_deref(), Some("X bar foo\nfoo\nbaz"));
        let o = v.ex(t, (0, 0), "%s/foo/X/g");
        assert_eq!(o.text.as_deref(), Some("X bar X\nX\nbaz"));
        assert_eq!(o.message.as_deref(), Some("Found 3 matches for foo"));
        let o = v.ex(t, (0, 0), "2,3s/^(\\w+)$/[\\1&]/");
        assert_eq!(o.text.as_deref(), Some("foo bar foo\n[foofoo]\n[bazbaz]"));
        let o = v.ex(t, (0, 0), "s/FOO/y/gi");
        assert_eq!(o.text.as_deref(), Some("y bar y\nfoo\nbaz"));
        assert_eq!(v.ex(t, (0, 0), "s/nope/x/").message.as_deref(), Some("No matches for nope"));
        assert_eq!(v.ex(t, (0, 0), "3").sel, (16, 16));
        assert_eq!(v.ex(t, (0, 0), "$").sel, (16, 16));
        let o = v.ex(t, (0, 0), "w");
        assert!(o.save && !o.close);
        let o = v.ex(t, (0, 0), "wq");
        assert!(o.save && o.close);
        assert!(v.ex(t, (0, 0), "q!").close);
        assert_eq!(v.ex(t, (0, 0), "2d").text.as_deref(), Some("foo bar foo\nbaz"));
        assert_eq!(v.ex(t, (0, 0), "frob").message.as_deref(), Some("Not an editor command: frob"));
        // From visual mode: the selected lines.
        let mut v = Vim::default();
        let (_, _, m) = run_with(&mut v, t, 12, "Vj:");
        assert_eq!(m, Mode::Normal);
        assert_eq!(v.ex(t, (12, 12), "'<,'>s/^/> /").text.as_deref(), Some("foo bar foo\n> foo\n> baz"));
        // `:` in normal mode asks for the command line; ZZ saves and closes.
        let mut v = Vim::default();
        assert_eq!(v.key("a", (0, 0), Key::Char(':')).ex.as_deref(), Some(""));
        v.key("a", (0, 0), Key::Char('Z'));
        let o = v.key("a", (0, 0), Key::Char('Z'));
        assert!(o.save && o.close);
    }
}
