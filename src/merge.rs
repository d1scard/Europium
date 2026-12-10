//! Three-way text merge, for a note edited here while its file changed on
//! disk: both edits are kept.

/// For each of `a`, its match in `b` (a longest common subsequence).
fn matches(a: &[&str], b: &[&str]) -> Vec<Option<usize>> {
    let mut out = vec![None; a.len()];
    let pre = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    let suf = a[pre..].iter().rev().zip(b[pre..].iter().rev()).take_while(|(x, y)| x == y).count();
    for (i, o) in out.iter_mut().enumerate().take(pre) {
        *o = Some(i);
    }
    for i in 0..suf {
        out[a.len() - 1 - i] = Some(b.len() - 1 - i);
    }
    let (am, bm) = (&a[pre..a.len() - suf], &b[pre..b.len() - suf]);
    let (n, m) = (am.len(), bm.len());
    if n == 0 || m == 0 || n.saturating_mul(m) > 4_000_000 {
        return out;
    }
    let mut t = vec![0u32; (n + 1) * (m + 1)];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            t[i * (m + 1) + j] = if am[i] == bm[j] { t[(i + 1) * (m + 1) + j + 1] + 1 } else { t[(i + 1) * (m + 1) + j].max(t[i * (m + 1) + j + 1]) };
        }
    }
    let (mut i, mut j) = (0, 0);
    while i < n && j < m {
        if am[i] == bm[j] {
            out[pre + i] = Some(pre + j);
            i += 1;
            j += 1;
        } else if t[(i + 1) * (m + 1) + j] >= t[i * (m + 1) + j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    out
}

/// Merge token lists; `clash` settles the parts both sides changed.
#[allow(clippy::type_complexity)]
fn merge(base: &[&str], mine: &[&str], theirs: &[&str], clash: &mut dyn FnMut(&[&str], &[&str], &[&str]) -> Option<String>) -> Option<String> {
    let (ma, mb) = (matches(base, mine), matches(base, theirs));
    let mut out = String::new();
    let (mut i, mut a, mut b) = (0, 0, 0);
    loop {
        let k = (i..base.len()).find(|k| ma[*k].is_some() && mb[*k].is_some());
        let (ek, ea, eb) = k.map_or((base.len(), mine.len(), theirs.len()), |k| (k, ma[k].unwrap_or(0), mb[k].unwrap_or(0)));
        let (o, x, y) = (&base[i..ek], &mine[a..ea], &theirs[b..eb]);
        if x == o {
            out.extend(y.iter().copied());
        } else if y == o || x == y {
            out.extend(x.iter().copied());
        } else {
            out.push_str(&clash(o, x, y)?);
        }
        let Some(k) = k else { return Some(out) };
        out.push_str(base[k]);
        (i, a, b) = (k + 1, ea + 1, eb + 1);
    }
}

/// Words, and every other character by itself.
fn words(s: &str) -> Vec<&str> {
    let mut out = vec![];
    let mut start = 0;
    let mut in_word = false;
    for (i, c) in s.char_indices() {
        let w = c.is_alphanumeric();
        if i > start && !(w && in_word) {
            out.push(&s[start..i]);
            start = i;
        }
        in_word = w;
    }
    if start < s.len() {
        out.push(&s[start..]);
    }
    out
}

/// `mine` and `theirs`, two edits of `base`, in one text. Where both changed
/// the same words, both versions of those lines are kept, mine first.
pub fn merge3(base: &str, mine: &str, theirs: &str) -> String {
    let lines = |s| str::split_inclusive(s, '\n').collect::<Vec<&str>>();
    let mut by_line = |o: &[&str], x: &[&str], y: &[&str]| {
        let (o, x, y) = (o.concat(), x.concat(), y.concat());
        if let Some(m) = merge(&words(&o), &words(&x), &words(&y), &mut |_, _, _| None) {
            return Some(m);
        }
        let gap = if x.is_empty() || x.ends_with('\n') { "" } else { "\n" };
        Some(format!("{x}{gap}{y}"))
    };
    merge(&lines(base), &lines(mine), &lines(theirs), &mut by_line).unwrap_or_else(|| mine.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_both_edits() {
        let b = "one\ntwo\nthree\nfour\n";
        assert_eq!(merge3(b, "ONE\ntwo\nthree\nfour\n", "one\ntwo\nthree\nfour\nfive\n"), "ONE\ntwo\nthree\nfour\nfive\n");
        // The same line, different words.
        assert_eq!(merge3("a b c d\n", "A b c d\n", "a b c D\n"), "A b c D\n");
        // The same words: nothing is lost.
        assert_eq!(merge3("x\n", "mine\n", "theirs\n"), "mine\ntheirs\n");
        assert_eq!(merge3("x", "mine", "theirs"), "mine\ntheirs");
        // Deleted on one side, untouched on the other.
        assert_eq!(merge3(b, "one\nfour\n", b), "one\nfour\n");
        assert_eq!(merge3(b, b, "one\n"), "one\n");
        assert_eq!(merge3(b, "same\n", "same\n"), "same\n");
        assert_eq!(merge3("", "a\n", "b\n"), "a\nb\n");
        assert_eq!(merge3("привіт світ\n", "привіт, світ\n", "привіт світ!\n"), "привіт, світ!\n");
    }

    #[test]
    fn one_sided_edits_are_exact() {
        for (x, y) in [("", "a\nb"), ("a\r\nb\r\n", "a\r\nc\r\n\r\n"), ("a\n\n\nb", "\n"), ("x", "")] {
            assert_eq!(merge3(x, x, y), y);
            assert_eq!(merge3(x, y, x), y);
        }
    }
}
