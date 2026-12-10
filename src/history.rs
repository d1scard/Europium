//! File recovery: snapshots of notes, kept outside the vault.
//!
//! Layout: `<dir>/<fnv64 of path>/path` holds the vault path, and every
//! snapshot is `<dir>/<hash>/<ms since epoch>` with the text it had then.

use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Defaults of `file-recovery.json`.
pub const DEFAULT_INTERVAL_MINUTES: f64 = 5.0;
pub const DEFAULT_KEEP_DAYS: f64 = 7.0;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version {
    pub ts: i64,
    pub len: u64,
}

pub struct History {
    dir: PathBuf,
    /// Last snapshot time per path, once looked up.
    last: HashMap<String, i64>,
    /// Changed within the interval; retried later.
    pending: BTreeSet<String>,
}

/// Which files get snapshots.
pub fn tracked(path: &str) -> bool {
    let ext = path.rsplit_once('.').map_or("", |x| x.1).to_ascii_lowercase();
    matches!(ext.as_str(), "md" | "canvas" | "base")
}

fn fnv(s: &str) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in s.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{h:016x}")
}

impl History {
    pub fn open(dir: impl Into<PathBuf>) -> Self {
        History { dir: dir.into(), last: HashMap::new(), pending: BTreeSet::new() }
    }

    /// The store for one vault, under the app's config directory.
    pub fn for_vault(config_dir: &Path, vault_root: &Path) -> Self {
        let h = Self::open(store(config_dir, vault_root));
        // Whose it is, to go when the vault does.
        let _ = fs::create_dir_all(config_dir.join("history"));
        let _ = fs::write(h.dir.with_extension("vault"), vault_root.to_string_lossy().as_bytes());
        h
    }

    fn file_dir(&self, path: &str) -> PathBuf {
        self.dir.join(fnv(path))
    }

    /// Every snapshot of `path`, newest first.
    pub fn versions(&self, path: &str) -> Vec<Version> {
        let mut v: Vec<Version> = fs::read_dir(self.file_dir(path))
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                let ts = e.file_name().to_str()?.parse::<i64>().ok()?;
                Some(Version { ts, len: e.metadata().ok()?.len() })
            })
            .collect();
        v.sort_by_key(|x| std::cmp::Reverse(x.ts));
        v
    }

    pub fn read(&self, path: &str, ts: i64) -> Option<String> {
        fs::read_to_string(self.file_dir(path).join(ts.to_string())).ok()
    }

    /// Paths that have snapshots, sorted.
    pub fn paths(&self) -> Vec<String> {
        let mut v: Vec<String> = fs::read_dir(&self.dir).into_iter().flatten().flatten().filter_map(|e| fs::read_to_string(e.path().join("path")).ok()).collect();
        v.sort_by_key(|p| p.to_lowercase());
        v
    }

    fn last_ts(&mut self, path: &str) -> i64 {
        if let Some(t) = self.last.get(path) {
            return *t;
        }
        let t = self.versions(path).first().map_or(0, |v| v.ts);
        self.last.insert(path.to_string(), t);
        t
    }

    /// Store a snapshot now, whatever the interval.
    pub fn force_add(&mut self, path: &str, text: &str, now: i64) -> io::Result<()> {
        let d = self.file_dir(path);
        fs::create_dir_all(&d)?;
        fs::write(d.join("path"), path)?;
        // Two snapshots in the same millisecond: keep the later.
        let ts = now.max(self.last_ts(path));
        fs::write(d.join(ts.to_string()), text)?;
        self.last.insert(path.to_string(), ts);
        Ok(())
    }

    /// A file changed or was opened: snapshot it unless the last snapshot
    /// is newer than the interval (then try again later) or identical.
    /// Returns whether a snapshot was stored.
    pub fn on_changed(&mut self, path: &str, text: &str, now: i64, interval_minutes: f64) -> bool {
        if !tracked(path) {
            return false;
        }
        let interval = if interval_minutes.is_nan() || interval_minutes < 0.0 { DEFAULT_INTERVAL_MINUTES } else { interval_minutes };
        let last = self.last_ts(path);
        if ((now - last) as f64) < interval * 60_000.0 {
            self.pending.insert(path.to_string());
            return false;
        }
        if last > 0 && self.read(path, last).as_deref() == Some(text) {
            return false;
        }
        self.force_add(path, text, now).is_ok()
    }

    /// Files that changed too soon after their last snapshot.
    pub fn take_pending(&mut self) -> Vec<String> {
        std::mem::take(&mut self.pending).into_iter().collect()
    }

    /// Drop snapshots older than `keep_days`.
    pub fn cleanup(&mut self, now: i64, keep_days: f64) {
        let keep = if keep_days.is_nan() || keep_days < 1.0 { DEFAULT_KEEP_DAYS } else { keep_days };
        let cutoff = now - (keep * 86_400_000.0) as i64;
        for e in fs::read_dir(&self.dir).into_iter().flatten().flatten() {
            let mut left = 0;
            for f in fs::read_dir(e.path()).into_iter().flatten().flatten() {
                match f.file_name().to_str().and_then(|n| n.parse::<i64>().ok()) {
                    Some(ts) if ts <= cutoff => {
                        let _ = fs::remove_file(f.path());
                    }
                    Some(_) => left += 1,
                    None => {}
                }
            }
            if left == 0 {
                let _ = fs::remove_dir_all(e.path());
            }
        }
        self.last.clear();
    }

    /// "Clear history": delete every snapshot of this vault.
    pub fn clear(&mut self) -> io::Result<()> {
        self.last.clear();
        self.pending.clear();
        match fs::remove_dir_all(&self.dir) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }
}

fn store(config_dir: &Path, vault_root: &Path) -> PathBuf {
    config_dir.join("history").join(fnv(&vault_root.to_string_lossy()))
}

/// The vaults that have snapshots.
pub fn vaults(config_dir: &Path) -> Vec<PathBuf> {
    let files = fs::read_dir(config_dir.join("history")).into_iter().flatten().flatten().map(|e| e.path());
    files.filter(|p| p.extension().is_some_and(|x| x == "vault")).filter_map(|p| fs::read_to_string(p).ok()).map(PathBuf::from).collect()
}

/// Delete every snapshot of a vault, and that there was one.
pub fn forget(config_dir: &Path, vault_root: &Path) -> io::Result<()> {
    let dir = store(config_dir, vault_root);
    for r in [fs::remove_dir_all(&dir), fs::remove_file(dir.with_extension("vault"))] {
        if let Err(e) = r
            && e.kind() != io::ErrorKind::NotFound
        {
            return Err(e);
        }
    }
    Ok(())
}

/// Human file size: "0 B", "512 B", "1.50 KB".
pub fn format_size(n: u64) -> String {
    const UNITS: [&str; 6] = ["B", "KB", "MB", "GB", "TB", "PB"];
    if n == 0 {
        return "0 B".into();
    }
    let mut e = UNITS.len() - 1;
    for i in 0..UNITS.len() {
        if (n as f64) < 1024f64.powi(i as i32 + 1) {
            e = i;
            break;
        }
    }
    let v = n as f64 / 1024f64.powi(e as i32);
    if e == 0 { format!("{n} B") } else { format!("{v:.2} {}", UNITS[e]) }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    Same,
    Added,
    Removed,
}

/// Line diff from `old` to `new`.
pub fn diff_lines<'a>(old: &'a str, new: &'a str) -> Vec<(Change, &'a str)> {
    let a: Vec<&str> = old.lines().collect();
    let b: Vec<&str> = new.lines().collect();
    // Common ends first; the middle gets an LCS table when small enough.
    let pre = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let suf = a[pre..].iter().rev().zip(b[pre..].iter().rev()).take_while(|(x, y)| x == y).count();
    let (am, bm) = (&a[pre..a.len() - suf], &b[pre..b.len() - suf]);
    let mut out: Vec<(Change, &str)> = a[..pre].iter().map(|l| (Change::Same, *l)).collect();
    if am.len().saturating_mul(bm.len()) > 4_000_000 {
        out.extend(am.iter().map(|l| (Change::Removed, *l)));
        out.extend(bm.iter().map(|l| (Change::Added, *l)));
    } else {
        let (n, m) = (am.len(), bm.len());
        let mut t = vec![0u32; (n + 1) * (m + 1)];
        for i in (0..n).rev() {
            for j in (0..m).rev() {
                t[i * (m + 1) + j] = if am[i] == bm[j] { t[(i + 1) * (m + 1) + j + 1] + 1 } else { t[(i + 1) * (m + 1) + j].max(t[i * (m + 1) + j + 1]) };
            }
        }
        let (mut i, mut j) = (0, 0);
        while i < n || j < m {
            if i < n && j < m && am[i] == bm[j] {
                out.push((Change::Same, am[i]));
                i += 1;
                j += 1;
            } else if i < n && (j == m || t[(i + 1) * (m + 1) + j] >= t[i * (m + 1) + j + 1]) {
                out.push((Change::Removed, am[i]));
                i += 1;
            } else {
                out.push((Change::Added, bm[j]));
                j += 1;
            }
        }
    }
    out.extend(a[a.len() - suf..].iter().map(|l| (Change::Same, *l)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshots_respect_the_interval() {
        let d = tempfile::tempdir().unwrap();
        let mut h = History::open(d.path());
        let min = 60_000;
        assert!(h.on_changed("a.md", "one", 1_000_000, 5.0));
        // Within five minutes: postponed.
        assert!(!h.on_changed("a.md", "two", 1_000_000 + min, 5.0));
        assert_eq!(h.take_pending(), vec!["a.md".to_string()]);
        // Unchanged text is not stored again.
        assert!(!h.on_changed("a.md", "one", 1_000_000 + 6 * min, 5.0));
        assert!(h.on_changed("a.md", "two", 1_000_000 + 7 * min, 5.0));
        assert!(!h.on_changed("img.png", "x", 1_000_000 + 99 * min, 5.0));
        let v = h.versions("a.md");
        assert_eq!(v.iter().map(|v| v.ts).collect::<Vec<_>>(), vec![1_000_000 + 7 * min, 1_000_000]);
        assert_eq!(h.read("a.md", v[0].ts).as_deref(), Some("two"));
        assert_eq!(h.paths(), vec!["a.md".to_string()]);
        // A fresh store finds the earlier snapshots.
        let mut h2 = History::open(d.path());
        assert!(!h2.on_changed("a.md", "three", 1_000_000 + 8 * min, 5.0));
        // Old snapshots go.
        h2.cleanup(1_000_000 + 7 * 86_400_000 + min, 7.0);
        assert_eq!(h2.versions("a.md").len(), 1);
        h2.clear().unwrap();
        assert!(h2.paths().is_empty());
    }

    #[test]
    fn sizes() {
        assert_eq!(format_size(0), "0 B");
        assert_eq!(format_size(512), "512 B");
        assert_eq!(format_size(1536), "1.50 KB");
        assert_eq!(format_size(3 * 1024 * 1024), "3.00 MB");
    }

    #[test]
    fn line_diff() {
        use Change::*;
        assert_eq!(diff_lines("a\nb\nc", "a\nx\nc\nd"), vec![(Same, "a"), (Removed, "b"), (Added, "x"), (Same, "c"), (Added, "d")]);
        assert_eq!(diff_lines("", "a"), vec![(Added, "a")]);
    }
}
