//! Display languages. UI code passes its English text through [`tr`], which
//! finds it in the language's catalog.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

/// Language codes and their names, as the language picker lists them.
pub const LANGUAGES: [(&str, &str); 51] = [
    ("am", "አማርኛ"),
    ("ar", "العربية"),
    ("be", "беларуская мова"),
    ("bg", "български език"),
    ("bn", "বাংলা"),
    ("ca", "català"),
    ("cs", "čeština"),
    ("da", "Dansk"),
    ("de", "Deutsch"),
    ("el", "Ελληνικά"),
    ("en", "English"),
    ("en-GB", "English (GB)"),
    ("es", "Español"),
    ("fa", "فارسی"),
    ("fi", "suomi"),
    ("fr", "Français"),
    ("ga", "Gaeilge"),
    ("gl", "Galego"),
    ("he", "עברית"),
    ("hu", "Magyar"),
    ("id", "Bahasa Indonesia"),
    ("it", "Italiano"),
    ("ja", "日本語"),
    ("ka", "ქართული"),
    ("kab", "Taqbaylit"),
    ("km", "ខ្មែរ"),
    ("ko", "한국어"),
    ("lv", "Latviešu"),
    ("ms", "Bahasa Melayu"),
    ("ne", "नेपाली"),
    ("nl", "Nederlands"),
    ("no", "Norsk"),
    ("pl", "Polski"),
    ("pt", "Português"),
    ("pt-BR", "Português do Brasil"),
    ("ro", "Română"),
    ("ru", "Pусский"),
    ("sa", "संस्कृतम्"),
    ("si", "සිංහල"),
    ("sk", "Slovenčina"),
    ("sq", "Shqip"),
    ("sr", "српски језик"),
    ("sv", "Svenska"),
    ("ta", "தமிழ்"),
    ("th", "ไทย"),
    ("tr", "Türkçe"),
    ("uk", "Українська"),
    ("uz", "oʻzbekcha"),
    ("vi", "Tiếng Việt"),
    ("zh", "简体中文"),
    ("zh-TW", "繁體中文"),
];

/// Translations: a language's code, and lines of English text, a tab, and
/// the same in that language. None yet: the interface is in English.
const CATALOGS: &[(&str, &str)] = &[];

/// English text to translated text.
type Catalog = Rc<HashMap<String, String>>;

thread_local! {
    // The UI runs on one thread; keeping the choice per thread also keeps
    // tests (one thread each) independent of one another.
    static CURRENT: RefCell<(String, Option<Catalog>)> = RefCell::new(("en".into(), None));
}

/// The translations in a catalog.
fn read(text: &str) -> HashMap<String, String> {
    let line = |l: &str| l.split_once('\t').map(|(en, t)| (en.replace("\\n", "\n"), t.replace("\\n", "\n")));
    text.lines().filter_map(line).collect()
}

/// Switch the language (unknown codes mean English): what there is a
/// translation of, and dates.
pub fn set_language(code: &str) {
    let code = if LANGUAGES.iter().any(|l| l.0 == code) { code } else { "en" };
    let map = CATALOGS.iter().find(|c| c.0 == code).map(|c| Rc::new(read(c.1)));
    CURRENT.with(|c| *c.borrow_mut() = (code.to_string(), map));
}

/// The current display language code.
pub fn language() -> String {
    CURRENT.with(|c| c.borrow().0.clone())
}

/// `s` in the display language, or `s` itself when there is no translation.
pub fn tr(s: &str) -> String {
    CURRENT.with(|c| c.borrow().1.as_ref().and_then(|m| m.get(s).cloned())).unwrap_or_else(|| s.to_string())
}

/// [`tr`] for a template with `{{name}}` placeholders, filled in after
/// translating.
pub fn trf(s: &str, vars: &[(&str, &str)]) -> String {
    let mut out = tr(s);
    for (k, v) in vars {
        out = out.replace(&format!("{{{{{k}}}}}"), v);
    }
    out
}

/// A command name: "Plugin: Action" translates each part.
pub fn tr_command(name: &str) -> String {
    match name.split_once(": ") {
        Some((a, b)) => format!("{}: {}", tr(a), tr(b)),
        None => tr(name),
    }
}

/// The language to use when none is chosen: the system's, if it is one of
/// [`LANGUAGES`] (`pt_BR.UTF-8` → `pt-BR`, else `pt`), or English.
pub fn system_language() -> String {
    let raw = ["LANGUAGE", "LC_ALL", "LC_MESSAGES", "LANG"].iter().filter_map(|k| std::env::var(k).ok()).find(|v| !v.is_empty());
    let raw = raw.or_else(sys_locale::get_locale).unwrap_or_default();
    pick(&raw)
}

fn pick(raw: &str) -> String {
    let first = raw.split(':').next().unwrap_or("").split('.').next().unwrap_or("").replace('_', "-");
    if LANGUAGES.iter().any(|l| l.0 == first) {
        return first;
    }
    let base = first.split('-').next().unwrap_or("");
    if LANGUAGES.iter().any(|l| l.0 == base) { base.to_string() } else { "en".to_string() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn translates_and_falls_back() {
        let m = read("Cancel\tAbbrechen\nOne\\ntwo\tEins\\nzwei\nbad line\n");
        assert_eq!(m["Cancel"], "Abbrechen");
        assert_eq!(m["One\ntwo"], "Eins\nzwei");
        assert_eq!(m.len(), 2);
        CURRENT.with(|c| *c.borrow_mut() = ("de".into(), Some(Rc::new(m))));
        assert_eq!(tr_command("Cancel: Cancel"), "Abbrechen: Abbrechen");
        assert_eq!(tr("Not known"), "Not known");
        set_language("de");
        assert_eq!(language(), "de");
        assert_eq!(tr("Cancel"), "Cancel");
        set_language("xx");
        assert_eq!(language(), "en");
    }

    #[test]
    fn system_language_codes() {
        assert_eq!(pick("uk_UA.UTF-8"), "uk");
        assert_eq!(pick("pt_BR.UTF-8"), "pt-BR");
        assert_eq!(pick("zh_TW"), "zh-TW");
        assert_eq!(pick("en_US.UTF-8"), "en");
        assert_eq!(pick("C"), "en");
        assert_eq!(pick("de_AT:de"), "de");
    }
}
