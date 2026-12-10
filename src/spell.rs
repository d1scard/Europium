//! Spellcheck: which words of a note to check, and a Hunspell dictionary
//! (the system's for the current language when installed, otherwise the
//! bundled en-US one) plus the user's own words.

use crate::links;
use std::collections::HashSet;
use std::ops::Range;
use std::path::{Path, PathBuf};

const BUNDLED_AFF: &str = include_str!("../assets/dict/en_US.aff");
const BUNDLED_DIC: &str = include_str!("../assets/dict/en_US.dic");

pub struct Speller {
    dict: spellbook::Dictionary,
    custom: HashSet<String>,
    custom_file: Option<PathBuf>,
}

/// System Hunspell dictionaries for `lang` (`en_GB`, `de`, ...).
fn system_dictionary(lang: &str) -> Option<(String, String)> {
    let dirs = ["/usr/share/hunspell", "/usr/share/myspell", "/usr/share/myspell/dicts", "/usr/local/share/hunspell"];
    let mut names = vec![lang.to_string()];
    if let Some((l, _)) = lang.split_once('_') {
        names.push(l.to_string());
    }
    for d in dirs {
        for n in &names {
            let aff = Path::new(d).join(format!("{n}.aff"));
            let dic = Path::new(d).join(format!("{n}.dic"));
            if let (Ok(a), Ok(b)) = (std::fs::read_to_string(&aff), std::fs::read_to_string(&dic)) {
                return Some((a, b));
            }
        }
    }
    None
}

impl Speller {
    /// `lang` like `en_US`; `custom_file` keeps words added by the user.
    pub fn load(lang: &str, custom_file: Option<PathBuf>) -> Option<Self> {
        let dict = system_dictionary(lang)
            .and_then(|(a, d)| spellbook::Dictionary::new(&a, &d).ok())
            .or_else(|| spellbook::Dictionary::new(BUNDLED_AFF, BUNDLED_DIC).ok())?;
        let custom = custom_file.as_ref().and_then(|f| std::fs::read_to_string(f).ok()).map(|s| s.lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_string).collect()).unwrap_or_default();
        Some(Speller { dict, custom, custom_file })
    }

    pub fn check(&self, word: &str) -> bool {
        let w = word.trim_matches('\'');
        self.custom.contains(w) || self.dict.check(w) || self.dict.check(&w.replace('\u{2019}', "'"))
    }

    pub fn suggest(&self, word: &str) -> Vec<String> {
        let mut out = vec![];
        self.dict.suggest(word.trim_matches('\''), &mut out);
        out.truncate(5);
        out
    }

    /// "Add to dictionary".
    pub fn add_word(&mut self, word: &str) -> std::io::Result<()> {
        self.custom.insert(word.to_string());
        if let Some(f) = &self.custom_file {
            if let Some(d) = f.parent() {
                std::fs::create_dir_all(d)?;
            }
            let mut v: Vec<&String> = self.custom.iter().collect();
            v.sort();
            std::fs::write(f, v.into_iter().map(|s| format!("{s}\n")).collect::<String>())?;
        }
        Ok(())
    }

    /// Misspelled words of a note.
    pub fn misspelled(&self, text: &str) -> Vec<Range<usize>> {
        words(text).into_iter().filter(|r| !self.check(&text[r.clone()])).collect()
    }
}

/// Parts of a note that are not prose: frontmatter, code, math, links,
/// URLs, tags and comments.
fn skipped(text: &str) -> Vec<Range<usize>> {
    let mut out = vec![];
    if let Some(r) = links::frontmatter_range(text) {
        out.push(r);
    }
    // Fenced code and display math, by line.
    let mut fence: Option<(usize, &str)> = None;
    let mut pos = 0;
    for line in text.split_inclusive('\n') {
        let t = line.trim_start();
        let marker = ["```", "~~~", "$$"].into_iter().find(|m| t.starts_with(m));
        match (fence, marker) {
            (None, Some(m)) if !(m == "$$" && t.trim_end().len() > 2 && t.trim_end().ends_with("$$")) => fence = Some((pos, m)),
            (Some((start, m)), Some(m2)) if m == m2 => {
                out.push(start..pos + line.len());
                fence = None;
            }
            _ => {}
        }
        pos += line.len();
    }
    if let Some((start, _)) = fence {
        out.push(start..text.len());
    }
    // Inline spans.
    let b = text.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let rest = &text[i..];
        let span = if rest.starts_with('`') {
            let n = rest.bytes().take_while(|c| *c == b'`').count();
            rest[n..].find(&"`".repeat(n)).map(|e| e + 2 * n)
        } else if rest.starts_with("[[") || rest.starts_with("![[") {
            rest.find("]]").map(|e| e + 2)
        } else if rest.starts_with("](") {
            rest.find(')').map(|e| e + 1)
        } else if rest.starts_with("<!--") {
            Some(rest.find("-->").map_or(rest.len(), |e| e + 3))
        } else if let Some(r) = rest.strip_prefix("%%") {
            Some(r.find("%%").map_or(rest.len(), |e| e + 4))
        } else if rest.starts_with('$') && !rest.starts_with("$$") && rest[1..].starts_with(|c: char| !c.is_whitespace()) {
            rest[1..].find('$').filter(|e| *e > 0 && !rest[..=*e].ends_with(char::is_whitespace)).map(|e| e + 2)
        } else if rest.starts_with("http://") || rest.starts_with("https://") || rest.starts_with("www.") {
            Some(rest.find(|c: char| c.is_whitespace() || c == ')' || c == '>').unwrap_or(rest.len()))
        } else if rest.starts_with('#') && (i == 0 || b[i - 1].is_ascii_whitespace()) && rest[1..].starts_with(|c: char| c.is_alphanumeric() || c == '_') {
            Some(1 + rest[1..].find(|c: char| !(links::is_tag_char(c))).unwrap_or(rest.len() - 1))
        } else if rest.starts_with('^') && (i == 0 || b[i - 1] == b' ') {
            Some(rest.find(char::is_whitespace).unwrap_or(rest.len()))
        } else {
            None
        };
        match span {
            Some(n) if n > 0 => {
                out.push(i..i + n);
                i += n;
            }
            _ => i += rest.chars().next().map_or(1, char::len_utf8),
        }
    }
    out.sort_by_key(|r| r.start);
    out
}

/// The words to check: runs of letters (with inner apostrophes), outside
/// skipped parts, without digits, longer than one letter.
pub fn words(text: &str) -> Vec<Range<usize>> {
    let skip = skipped(text);
    let mut out = vec![];
    let mut start: Option<usize> = None;
    let is_word = |c: char| c.is_alphabetic() || c == '\'' || c == '\u{2019}';
    let push = |s: usize, e: usize, out: &mut Vec<Range<usize>>| {
        let w = text[s..e].trim_end_matches(['\'', '\u{2019}']);
        let s = s + (w.len() - w.trim_start_matches(['\'', '\u{2019}']).len());
        let e = s + w.trim_start_matches(['\'', '\u{2019}']).len();
        let word = &text[s..e];
        let digits_near = text[..s].ends_with(|c: char| c.is_ascii_digit() || c == '_') || text[e..].starts_with(|c: char| c.is_ascii_digit() || c == '_');
        if word.chars().count() > 1 && !digits_near && !skip.iter().any(|r| r.start <= s && e <= r.end) {
            out.push(s..e);
        }
    };
    for (i, c) in text.char_indices() {
        match (is_word(c), start) {
            (true, None) => start = Some(i),
            (false, Some(s)) => {
                push(s, i, &mut out);
                start = None;
            }
            _ => {}
        }
    }
    if let Some(s) = start {
        push(s, text.len(), &mut out);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ws(t: &str) -> Vec<&str> {
        words(t).into_iter().map(|r| &t[r]).collect()
    }

    #[test]
    fn prose_words_only() {
        let t = "---\ntitle: Nott\n---\nHello wrold, it's `cdoe` and [[Linkk]] or [txt](urll) #tagg $x^2$ a1b x\n```\nfn mian()\n```\n<!-- commnt --> https://exmple.com end";
        assert_eq!(ws(t), vec!["Hello", "wrold", "it's", "and", "or", "txt", "end"]);
    }

    #[test]
    fn checks_and_suggests() {
        let s = Speller::load("xx_XX", None).unwrap();
        assert!(s.check("hello") && s.check("Hello") && s.check("it's") && s.check("it\u{2019}s"));
        assert!(!s.check("wrold"));
        assert!(s.suggest("wrold").iter().any(|w| w == "world"));
        let t = "A wrold of tets.";
        let bad: Vec<&str> = s.misspelled(t).into_iter().map(|r| &t[r]).collect();
        assert_eq!(bad, vec!["wrold", "tets"]);
    }

    #[test]
    fn custom_words() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("dictionary.txt");
        let mut s = Speller::load("xx_XX", Some(f.clone())).unwrap();
        assert!(!s.check("Basalty"));
        s.add_word("Basalty").unwrap();
        assert!(s.check("Basalty"));
        let s2 = Speller::load("xx_XX", Some(f)).unwrap();
        assert!(s2.check("Basalty"));
    }
}
