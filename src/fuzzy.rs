//! Fuzzy matching for the quick switcher, command palette and link suggest.

#[derive(Debug, Clone, PartialEq)]
pub struct FuzzyMatch {
    pub score: f64,
    /// Char indices in the candidate that matched, for highlighting.
    pub indices: Vec<usize>,
}

/// Match `query` against `candidate` as an in-order subsequence (spaces in
/// the query are ignored, matching is case-insensitive). Returns `None` when
/// the query does not match. Higher scores are better.
pub fn fuzzy_match(query: &str, candidate: &str) -> Option<FuzzyMatch> {
    let q: Vec<char> = query.chars().filter(|c| !c.is_whitespace()).flat_map(char::to_lowercase).collect();
    if q.is_empty() {
        return Some(FuzzyMatch { score: 0.0, indices: vec![] });
    }
    let c: Vec<char> = candidate.chars().collect();
    let lc: Vec<char> = c.iter().map(|ch| ch.to_lowercase().next().unwrap_or(*ch)).collect();

    // Greedy forward match, then a backward pass to tighten the window.
    let mut idx = Vec::with_capacity(q.len());
    let mut qi = 0;
    for (i, ch) in lc.iter().enumerate() {
        if qi < q.len() && *ch == q[qi] {
            idx.push(i);
            qi += 1;
        }
    }
    if qi < q.len() {
        return None;
    }
    let end = *idx.last().unwrap();
    let mut qi = q.len();
    let mut i = end as isize;
    let mut tight = vec![0; q.len()];
    while qi > 0 && i >= 0 {
        if lc[i as usize] == q[qi - 1] {
            qi -= 1;
            tight[qi] = i as usize;
        }
        i -= 1;
    }
    // Forward pass again from the tight start to prefer contiguous runs.
    let start = tight[0];
    let mut fwd = Vec::with_capacity(q.len());
    let mut qi = 0;
    for (i, ch) in lc.iter().enumerate().skip(start) {
        if qi < q.len() && *ch == q[qi] {
            fwd.push(i);
            qi += 1;
        }
    }
    let indices = if fwd.len() == q.len() { fwd } else { tight };

    let mut score = 0.0;
    for (k, &i) in indices.iter().enumerate() {
        let boundary = i == 0 || matches!(c[i - 1], ' ' | '/' | '-' | '_' | '.' | '(' | '[') || (c[i].is_uppercase() && c[i - 1].is_lowercase());
        if boundary {
            score += 2.0;
        }
        if k > 0 && indices[k - 1] + 1 == i {
            score += 3.0;
        } else if k > 0 {
            score -= (i - indices[k - 1] - 1) as f64 * 0.1;
        }
    }
    score -= indices[0] as f64 * 0.05;
    score -= c.len() as f64 * 0.01;
    Some(FuzzyMatch { score, indices })
}

/// Sort candidates by fuzzy score (stable for ties).
pub fn rank<T>(query: &str, items: Vec<T>, key: impl Fn(&T) -> String) -> Vec<(T, FuzzyMatch)> {
    let mut out: Vec<(T, FuzzyMatch)> = items.into_iter().filter_map(|t| fuzzy_match(query, &key(&t)).map(|m| (t, m))).collect();
    out.sort_by(|a, b| b.1.score.partial_cmp(&a.1.score).unwrap_or(std::cmp::Ordering::Equal));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_subsequence() {
        assert!(fuzzy_match("mtg", "Meeting notes").is_some());
        assert!(fuzzy_match("xyz", "Meeting notes").is_none());
        assert_eq!(fuzzy_match("", "x").unwrap().indices, Vec::<usize>::new());
        assert_eq!(fuzzy_match("not", "Meeting notes").unwrap().indices, vec![8, 9, 10]);
    }

    #[test]
    fn prefers_contiguous_and_boundaries() {
        let a = fuzzy_match("daily", "Daily note").unwrap().score;
        let b = fuzzy_match("daily", "Dad is lazy").unwrap().score;
        assert!(a > b);
        let ranked = rank("note", vec!["Somewhere else notes", "Note", "xnxoxtxe"], |s| s.to_string());
        assert_eq!(ranked[0].0, "Note");
        assert_eq!(ranked.len(), 3);
    }
}
