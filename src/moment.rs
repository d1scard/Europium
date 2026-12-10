//! Dates written the way Moment.js formats them (`YYYY-MM-DD`,
//! `gggg-[W]ww`, `dddd, MMMM Do`), in any of the display languages: daily
//! notes and templates name files and fill in dates with these.

use fancy_regex::Regex;
use jiff::ZonedDateTime as Zoned;
use serde_json::Value;
use std::sync::LazyLock;

static DATA: LazyLock<Value> = LazyLock::new(|| serde_json::from_str(include_str!("../assets/moment.json")).expect("moment.json"));

static TOKENS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?s)\[[^\[]*\]|\\?(?:[Hh]mm(?:ss)?|Mo|MM?M?M?|Do|DDDo|DD?D?D?|ddd?d?|do?|w[o|w]?|W[o|W]?|Qo?|N{1,5}|YYYYYY|YYYYY|YYYY|YY|y{2,4}|yo?|gg(?:ggg?)?|GG(?:GGG?)?|e|E|a|A|hh?|HH?|kk?|mm?|ss?|S{1,9}|x|X|zz?|ZZ?|.)",
    )
    .expect("tokens")
});
static LONG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[[^\[]*\]|\\?(?:LTS|LT|LL?L?L?|l{1,4})").expect("long"));
/// A day before the month, which some languages inflect for it.
static DAY_MONTH: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"D[oD.]?\.?(\[[^\[\]]*\]|\s)+MMMM?").expect("day and month"));
static DAY_SPACE_MONTH: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"D[oD]?\s+MMMM").expect("day, month"));

fn locale(language: &str) -> &'static Value {
    let code = DATA["languages"][language].as_str().unwrap_or(language);
    let l = &DATA["locales"][code];
    if l.is_object() { l } else { &DATA["locales"]["en"] }
}

fn name(list: &Value, i: usize) -> String {
    list[i].as_str().unwrap_or("").to_string()
}

fn ordinal(l: &Value, n: i64, unit: &str) -> String {
    let o = &l["ord"];
    let form = if o[unit].is_null() { &o["D"] } else { &o[unit] };
    // A list has a form for each number; days of the week count from 0.
    let i = if unit == "d" { n } else { n - 1 };
    let form = form.as_str().or_else(|| form[i.max(0) as usize].as_str()).unwrap_or("%d");
    form.replace("%d", &n.to_string())
}

fn days_in_year(y: i64) -> i64 {
    if y % 4 == 0 && y % 100 != 0 || y % 400 == 0 { 366 } else { 365 }
}

/// The week's number and the year it belongs to, in weeks starting on `dow`
/// where the first holds January `7 + dow - doy`.
fn week(t: &Zoned, dow: i64, doy: i64) -> (i64, i64) {
    let y = t.year() as i64;
    let day = t.day_of_year() as i64;
    let first_offset = |y: i64| {
        let fwd = 7 + dow - doy;
        let jan = jiff::civil::date(y as i16, 1, 1).checked_add(jiff::Span::new().days(fwd - 1)).unwrap_or(jiff::civil::date(y as i16, 1, 1));
        let wd = jan.weekday().to_sunday_zero_offset() as i64;
        -((7 + wd - dow) % 7) + fwd - 1
    };
    let in_year = |y: i64| (days_in_year(y) - first_offset(y) + first_offset(y + 1)) / 7;
    let w = (day - first_offset(y) - 1).div_euclid(7) + 1;
    if w < 1 {
        (w + in_year(y - 1), y - 1)
    } else if w > in_year(y) {
        (w - in_year(y), y + 1)
    } else {
        (w, y)
    }
}

/// `t` in the Moment.js format `f`, in the display language.
pub fn format(t: &Zoned, f: &str) -> String {
    format_in(t, f, &crate::i18n::language())
}

/// The format with `LL` and the like spelled out.
fn expand(f: &str, l: &Value) -> String {
    let mut f = f.to_string();
    for _ in 0..5 {
        let keys = ["LT", "LTS", "L", "LL", "LLL", "LLLL", "l", "ll", "lll", "llll"];
        let next = LONG.replace_all(&f, |c: &fancy_regex::Captures<_>| match keys.iter().position(|k| *k == &c[0]) {
            Some(i) => name(&l["L"], i),
            None => c[0].to_string(),
        });
        if next == f {
            break;
        }
        f = next.into_owned();
    }
    f
}

/// The short names of the days, from the one a week starts on, and that
/// day (0 is Sunday).
pub fn week_days() -> (Vec<String>, usize) {
    let l = locale(&crate::i18n::language());
    let first = l["week"][0].as_u64().unwrap_or(0) as usize % 7;
    ((0..7).map(|i| name(&l["n"], (first + i) % 7)).collect(), first)
}

/// The time `s` stands for, when it is written exactly in the format `f`.
/// What the format leaves out is the first there is: "2026-W10" is the
/// Monday (or Sunday) of that week.
pub fn parse(s: &str, f: &str) -> Option<Zoned> {
    parse_in(s, f, &crate::i18n::language())
}

pub fn parse_in(s: &str, f: &str, language: &str) -> Option<Zoned> {
    let l = locale(language);
    let f = expand(f, l);
    let mut re = String::from("(?s)^");
    let mut seen = std::collections::HashSet::new();
    for m in TOKENS.find_iter(&f).flatten() {
        let tok = m.as_str();
        // The group the number goes by, and what it looks like.
        let (group, digits) = match tok {
            "YYYY" | "gggg" | "GGGG" => ("y", r"\d{4}"),
            "YY" | "gg" | "GG" => ("yy", r"\d\d"),
            "Y" => ("y", r"\d+"),
            "MM" => ("mo", r"\d\d"),
            "M" => ("mo", r"\d\d?"),
            "DD" => ("d", r"\d\d"),
            "D" => ("d", r"\d\d?"),
            "HH" => ("h", r"\d\d"),
            "H" => ("h", r"\d\d?"),
            "mm" => ("mi", r"\d\d"),
            "m" => ("mi", r"\d\d?"),
            "ss" => ("s", r"\d\d"),
            "s" => ("s", r"\d\d?"),
            "w" | "ww" | "W" | "WW" | "Q" | "E" | "e" | "d" | "DDD" | "DDDD" => ("", r"\d+"),
            "MMMM" | "MMM" | "dddd" | "ddd" | "dd" | "Do" | "Mo" | "wo" | "Wo" | "Qo" | "DDDo" => ("", ".+?"),
            _ if tok.starts_with('[') && tok.len() > 1 => {
                re.push_str(&fancy_regex::escape(tok[1..].strip_suffix(']').unwrap_or(&tok[1..])));
                continue;
            }
            _ if tok.len() == 1 && !tok.bytes().all(|b| b.is_ascii_alphabetic()) || !tok.is_ascii() || tok.starts_with('\\') => {
                re.push_str(&fancy_regex::escape(&tok.replace('\\', "")));
                continue;
            }
            _ => return None,
        };
        if !group.is_empty() && seen.insert(group) {
            re.push_str(&format!("(?P<{group}>{digits})"));
        } else {
            re.push_str(digits);
        }
    }
    re.push('$');
    // Digits of the language's own, as ordinary ones.
    let pf = l["pf"].as_str().unwrap_or("");
    let plain: String = s.chars().map(|c| pf.chars().position(|p| p == c).and_then(|i| "0123456789,".chars().nth(i)).unwrap_or(c)).collect();
    let c = Regex::new(&re).ok()?.captures(&plain).ok()??;
    let num = |g: &str| c.name(g).and_then(|m| m.as_str().parse::<i64>().ok());
    let year = num("y").or_else(|| num("yy").map(|y| if y > 68 { 1900 + y } else { 2000 + y }))?;
    let (h, mi, sec) = (num("h").unwrap_or(0), num("mi").unwrap_or(0), num("s").unwrap_or(0));
    // Whatever was read has to come out the same when written again.
    let written = |y: i64, mo: i64, d: i64| -> Option<Zoned> {
        let date = jiff::civil::Date::new(y.try_into().ok()?, mo.try_into().ok()?, d.try_into().ok()?).ok()?;
        let time = jiff::civil::Time::new(h.try_into().ok()?, mi.try_into().ok()?, sec.try_into().ok()?, 0).ok()?;
        let t = jiff::civil::DateTime::from_parts(date, time).to_zoned_datetime(jiff::tz::TimeZone::system()).ok()?;
        (format_in(&t, &f, language) == s).then_some(t)
    };
    let months: Vec<i64> = num("mo").map(|m| vec![m]).unwrap_or_else(|| (1..=12).collect());
    let days: Vec<i64> = num("d").map(|d| vec![d]).unwrap_or_else(|| (1..=31).collect());
    let mut tries = vec![(year, months, days.clone())];
    if num("mo").is_none() && num("d").is_none() {
        // A week's year can start in the December before.
        tries.insert(0, (year - 1, vec![12], (25..=31).collect()));
        tries.push((year + 1, vec![1], (1..=7).collect()));
    }
    tries.iter().flat_map(|(y, ms, ds)| ms.iter().flat_map(move |m| ds.iter().map(move |d| (*y, *m, *d)))).find_map(|(y, m, d)| written(y, m, d))
}

pub fn format_in(t: &Zoned, f: &str, language: &str) -> String {
    let l = locale(language);
    let f = expand(f, l);
    let inflect = match DATA["languages"][language].as_str().unwrap_or(language) {
        // These two only with nothing but space in between.
        "ca" => DAY_SPACE_MONTH.is_match(&f).unwrap_or(false),
        "pl" => f.contains("D MMM"),
        _ => DAY_MONTH.is_match(&f).unwrap_or(false),
    };
    let mut out = String::new();
    for m in TOKENS.find_iter(&f).flatten() {
        let tok = m.as_str();
        match token(t, tok, l, inflect) {
            Some(s) => out.push_str(&s),
            None if tok.starts_with('[') && tok.len() > 1 => out.push_str(tok[1..].strip_suffix(']').unwrap_or(&tok[1..])),
            None => out.push_str(&tok.replace('\\', "")),
        }
    }
    // Digits of their own.
    if let Some(d) = l["pf"].as_str() {
        out = out.chars().map(|c| "0123456789,".find(c).and_then(|i| d.chars().nth(i)).unwrap_or(c)).collect();
    }
    out
}

fn token(t: &Zoned, tok: &str, l: &Value, inflect: bool) -> Option<String> {
    let pad = |n: i64, w: usize| if n < 0 { format!("-{:0w$}", -n) } else { format!("{n:0w$}") };
    let (y, mo, d) = (t.year() as i64, t.month() as i64, t.day() as i64);
    let (h, mi, s) = (t.hour() as i64, t.minute() as i64, t.second() as i64);
    let h12 = if h % 12 == 0 { 12 } else { h % 12 };
    let k = if h == 0 { 24 } else { h };
    let wd = t.weekday().to_sunday_zero_offset() as usize;
    let month = |long: &str, inflected: &str| {
        let list = if inflect && l[inflected].is_array() { &l[inflected] } else { &l[long] };
        name(list, mo as usize - 1)
    };
    let (dow, doy) = (l["week"][0].as_i64().unwrap_or(0), l["week"][1].as_i64().unwrap_or(6));
    let local = || week(t, dow, doy);
    let iso = || week(t, 1, 4);
    let half = |key: &str| {
        let list = if l[key].is_array() { &l[key] } else { &l["A"] };
        if list.as_array().is_some_and(|a| a.len() == 2) { name(list, (h / 12) as usize) } else { name(list, (h * 2 + mi / 30) as usize) }
    };
    Some(match tok {
        "YYYY" | "gggg" | "GGGG" | "YY" | "gg" | "GG" | "YYYYY" | "ggggg" | "GGGGG" => {
            let y = match tok.as_bytes()[0] {
                b'g' => local().1,
                b'G' => iso().1,
                _ => y,
            };
            if tok.len() == 2 { pad(y.rem_euclid(100), 2) } else { pad(y, tok.len()) }
        }
        "YYYYYY" => format!("{}{:06}", if y < 0 { '-' } else { '+' }, y.abs()),
        "Y" => pad(y, 4),
        "y" | "yy" | "yyy" | "yyyy" => pad(y, tok.len()),
        "yo" => ordinal(l, y, "y"),
        "N" | "NN" | "NNN" | "NNNNN" => if y > 0 { "AD" } else { "BC" }.into(),
        "NNNN" => if y > 0 { "Anno Domini" } else { "Before Christ" }.into(),
        "Q" => ((mo - 1) / 3 + 1).to_string(),
        "Qo" => ordinal(l, (mo - 1) / 3 + 1, "Q"),
        "M" => mo.to_string(),
        "MM" => pad(mo, 2),
        "Mo" => ordinal(l, mo, "M"),
        "MMM" => month("m", "mf"),
        "MMMM" => month("M", "Mf"),
        "D" => d.to_string(),
        "DD" => pad(d, 2),
        "Do" => ordinal(l, d, "D"),
        "DDD" => t.day_of_year().to_string(),
        "DDDD" => pad(t.day_of_year() as i64, 3),
        "DDDo" => ordinal(l, t.day_of_year() as i64, "DDD"),
        "d" => wd.to_string(),
        "do" => ordinal(l, wd as i64, "d"),
        "dd" => name(&l["n"], wd),
        "ddd" => name(&l["w"], wd),
        "dddd" => name(&l["W"], wd),
        "e" => (wd as i64 + 7 - dow).rem_euclid(7).to_string(),
        "E" => if wd == 0 { 7 } else { wd }.to_string(),
        "w" => local().0.to_string(),
        "ww" => pad(local().0, 2),
        "wo" => ordinal(l, local().0, "w"),
        "W" => iso().0.to_string(),
        "WW" => pad(iso().0, 2),
        "Wo" => ordinal(l, iso().0, "w"),
        "H" => h.to_string(),
        "HH" => pad(h, 2),
        "h" => h12.to_string(),
        "hh" => pad(h12, 2),
        "k" => k.to_string(),
        "kk" => pad(k, 2),
        "m" => mi.to_string(),
        "mm" => pad(mi, 2),
        "s" => s.to_string(),
        "ss" => pad(s, 2),
        "hmm" => format!("{h12}{mi:02}"),
        "hmmss" => format!("{h12}{mi:02}{s:02}"),
        "Hmm" => format!("{h}{mi:02}"),
        "Hmmss" => format!("{h}{mi:02}{s:02}"),
        "a" => half("a"),
        "A" => half("A"),
        "X" => t.timestamp().as_second().to_string(),
        "x" => t.timestamp().as_millisecond().to_string(),
        "z" | "zz" => String::new(),
        "Z" | "ZZ" => {
            let o = t.offset().seconds() / 60;
            let sep = if tok == "Z" { ":" } else { "" };
            format!("{}{:02}{sep}{:02}", if o < 0 { '-' } else { '+' }, o.abs() / 60, o.abs() % 60)
        }
        _ if tok.starts_with('S') => {
            let digits = format!("{:03}000000", t.subsec_nanosecond() / 1_000_000);
            digits[..tok.len().min(9)].to_string()
        }
        _ => return None,
    })
}

/// "5 minutes ago", as moment's `fromNow` words it.
pub fn from_now(ms: i64, now_ms: i64) -> String {
    let t = humanize(now_ms - ms);
    if ms > now_ms { format!("in {t}") } else { format!("{t} ago") }
}

/// "5 minutes": a length of time in milliseconds.
pub fn humanize(ms: i64) -> String {
    let s = ms.abs() as f64 / 1000.0;
    let (m, h, d) = (s / 60.0, s / 3600.0, s / 86400.0);
    let r = |x: f64| x.round() as i64;
    if s < 45.0 {
        "a few seconds".to_string()
    } else if s < 90.0 {
        "a minute".to_string()
    } else if m < 45.0 {
        format!("{} minutes", r(m))
    } else if m < 90.0 {
        "an hour".to_string()
    } else if h < 22.0 {
        format!("{} hours", r(h))
    } else if h < 36.0 {
        "a day".to_string()
    } else if d < 26.0 {
        format!("{} days", r(d))
    } else if d < 45.0 {
        "a month".to_string()
    } else if d < 320.0 {
        format!("{} months", r(d / 30.4).max(2))
    } else if d < 548.0 {
        "a year".to_string()
    } else {
        format!("{} years", r(d / 365.25).max(2))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: &str) -> Zoned {
        s.parse::<jiff::civil::DateTime>().unwrap().to_zoned_datetime(jiff::tz::TimeZone::UTC).unwrap()
    }

    #[test]
    fn formats() {
        let t = at("2026-03-04T15:06:07.089");
        for (f, want) in [
            ("YYYY-MM-DD", "2026-03-04"),
            ("YYYY/MM/YYYY-MM-DD ddd", "2026/03/2026-03-04 Wed"),
            ("dddd, MMMM Do YYYY", "Wednesday, March 4th 2026"),
            ("gggg-[W]ww", "2026-W10"),
            ("h:mm A", "3:06 PM"),
            ("HH:mm:ss.SSS", "15:06:07.089"),
            ("[Week] w [of] YY, Q", "Week 10 of 26, 1"),
            ("LLLL", "Wednesday, March 4, 2026 3:06 PM"),
            ("\\Y\\M X", "YM 1772636767"),
            ("DDDD E e Z", "063 3 3 +00:00"),
            ("[unkown", "[un15o10n"),
            ("🎉 D — M", "🎉 4 — 3"),
        ] {
            assert_eq!(format_in(&t, f, "en"), want, "{f}");
        }
        // Weeks around New Year, by country.
        assert_eq!(format_in(&at("2027-01-03T09:00:00"), "gggg-[W]ww GGGG-[W]WW", "en"), "2027-W02 2026-W53");
        assert_eq!(format_in(&at("2027-01-03T09:00:00"), "gggg-[W]ww", "de"), "2026-W53");
    }

    #[test]
    fn languages() {
        let t = at("2026-03-04T15:06:07");
        assert_eq!(format_in(&t, "dddd, D MMMM; MMMM", "uk"), "середа, 4 березня; березня");
        assert_eq!(format_in(&t, "MMMM YYYY", "uk"), "березень 2026");
        assert_eq!(format_in(&t, "D. MMMM", "de"), "4. März");
        assert_eq!(format_in(&t, "LL", "zh"), "2026年3月4日");
        assert_eq!(format_in(&t, "YYYY", "fa"), "۲۰۲۶");
        assert_eq!(format_in(&t, "dddd", "xx"), "Wednesday");
        for (code, _) in crate::i18n::LANGUAGES {
            assert!(!format_in(&t, "LLLL dddd ddd dd MMM Do wo a A", code).is_empty(), "{code}");
        }
    }

    #[test]
    fn parses() {
        let day = |s: &str, f: &str, l: &str| parse_in(s, f, l).map(|t| format_in(&t, "YYYY-MM-DD HH:mm", "en"));
        for (s, f, l, want) in [
            ("2026-12-10", "YYYY-MM-DD", "en", Some("2026-12-10 00:00")),
            ("2026/12/2026-12-10 Thu", "YYYY/MM/YYYY-MM-DD ddd", "en", Some("2026-12-10 00:00")),
            ("2026/12/2026-12-10 Fri", "YYYY/MM/YYYY-MM-DD ddd", "en", None),
            ("2025/12/2026-12-10 Thu", "YYYY/MM/YYYY-MM-DD ddd", "en", None),
            ("December 10th, 2026", "MMMM Do, YYYY", "en", Some("2026-12-10 00:00")),
            ("10 грудня 2026", "D MMMM YYYY", "uk", Some("2026-12-10 00:00")),
            ("2026-W01", "gggg-[W]ww", "de", Some("2025-12-29 00:00")),
            ("2026-02-30", "YYYY-MM-DD", "en", None),
            ("2026-2-3", "YYYY-MM-DD", "en", None),
            ("2026-12-10x", "YYYY-MM-DD", "en", None),
            ("Day 26.1.2", "[Day] YY.M.D", "en", Some("2026-01-02 00:00")),
            ("202612101530", "YYYYMMDDHHmm", "en", Some("2026-12-10 15:30")),
        ] {
            assert_eq!(day(s, f, l).as_deref(), want, "{s} as {f}");
        }
    }

    /// Against a file of reference results: `[language, date, format, text]`.
    #[test]
    fn reference() {
        let Ok(f) = std::env::var("MOMENT_REFERENCE") else { return };
        let v: Value = serde_json::from_str(&std::fs::read_to_string(f).unwrap()).unwrap();
        let (mut bad, mut n) = (0, 0);
        for r in v["tests"].as_array().unwrap() {
            let g = |i: usize| r[i].as_str().unwrap();
            let t = g(1).parse::<jiff::civil::DateTime>().unwrap().to_zoned_datetime(jiff::tz::TimeZone::get("Europe/Kyiv").unwrap()).unwrap();
            n += 1;
            let got = format_in(&t, g(2), g(0));
            if got != g(3) {
                bad += 1;
                if bad < 60 {
                    println!("{} {} {:?}: {:?}, not {:?}", g(0), g(1), g(2), got, g(3));
                }
            }
        }
        println!("{bad} of {n} differ");
    }
}
