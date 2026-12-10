//! The vault: a folder of files addressed by vault-relative paths.

use crate::paths::{self, basename, dirname, join, normalize};
use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;
use unicode_normalization::UnicodeNormalization;

#[derive(Debug, Clone)]
pub struct Entry {
    pub path: String,
    pub is_folder: bool,
    pub mtime: SystemTime,
    pub ctime: SystemTime,
    pub size: u64,
}

impl Entry {
    pub fn name(&self) -> &str {
        basename(&self.path)
    }
    pub fn extension(&self) -> &str {
        if self.is_folder { "" } else { paths::extension(&self.path) }
    }
    /// Name without extension (folders: full name). Matches `basename` in
    /// the original's API, which the explorer sorts on.
    pub fn basename(&self) -> &str {
        if self.is_folder { self.name() } else { paths::stem(&self.path) }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TrashOption {
    /// Move to the operating system trash (default).
    #[default]
    System,
    /// Move to `.trash/` inside the vault.
    Local,
    /// Delete permanently.
    None,
}

impl TrashOption {
    pub fn from_config(s: &str) -> Self {
        match s {
            "local" => TrashOption::Local,
            "none" => TrashOption::None,
            _ => TrashOption::System,
        }
    }
    pub fn as_config(self) -> &'static str {
        match self {
            TrashOption::System => "system",
            TrashOption::Local => "local",
            TrashOption::None => "none",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SortOrder {
    #[default]
    Alphabetical,
    AlphabeticalReverse,
    ByModifiedTime,
    ByModifiedTimeReverse,
    ByCreatedTime,
    ByCreatedTimeReverse,
}

impl SortOrder {
    pub const ALL: [SortOrder; 6] = [
        SortOrder::Alphabetical,
        SortOrder::AlphabeticalReverse,
        SortOrder::ByModifiedTime,
        SortOrder::ByModifiedTimeReverse,
        SortOrder::ByCreatedTime,
        SortOrder::ByCreatedTimeReverse,
    ];
    pub fn label(self) -> &'static str {
        match self {
            SortOrder::Alphabetical => "File name (A to Z)",
            SortOrder::AlphabeticalReverse => "File name (Z to A)",
            SortOrder::ByModifiedTime => "Modified time (new to old)",
            SortOrder::ByModifiedTimeReverse => "Modified time (old to new)",
            SortOrder::ByCreatedTime => "Created time (new to old)",
            SortOrder::ByCreatedTimeReverse => "Created time (old to new)",
        }
    }
    pub fn key(self) -> &'static str {
        match self {
            SortOrder::Alphabetical => "alphabetical",
            SortOrder::AlphabeticalReverse => "alphabeticalReverse",
            SortOrder::ByModifiedTime => "byModifiedTime",
            SortOrder::ByModifiedTimeReverse => "byModifiedTimeReverse",
            SortOrder::ByCreatedTime => "byCreatedTime",
            SortOrder::ByCreatedTimeReverse => "byCreatedTimeReverse",
        }
    }
    pub fn from_key(s: &str) -> Self {
        Self::ALL.into_iter().find(|o| o.key() == s).unwrap_or_default()
    }
}

/// Fold for base-sensitivity comparison: lowercase, accents removed.
fn fold_char(c: char) -> String {
    c.to_string().nfd().filter(|c| !('\u{300}'..='\u{36f}').contains(c)).flat_map(char::to_lowercase).collect()
}

fn char_class(c: char) -> u8 {
    if c.is_whitespace() || (c.is_ascii_punctuation()) {
        0
    } else if c.is_ascii_digit() {
        1
    } else {
        2
    }
}

/// Approximation of `Intl.Collator(undefined, {sensitivity: "base",
/// numeric: true}).compare`: case/accent-insensitive with numeric runs
/// compared by value.
pub fn collate(a: &str, b: &str) -> Ordering {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        if a[i].is_ascii_digit() && b[j].is_ascii_digit() {
            let si = i;
            while i < a.len() && a[i].is_ascii_digit() {
                i += 1;
            }
            let sj = j;
            while j < b.len() && b[j].is_ascii_digit() {
                j += 1;
            }
            let na: String = a[si..i].iter().collect::<String>();
            let nb: String = b[sj..j].iter().collect::<String>();
            let na = na.trim_start_matches('0');
            let nb = nb.trim_start_matches('0');
            let ord = na.len().cmp(&nb.len()).then_with(|| na.cmp(nb));
            if ord != Ordering::Equal {
                return ord;
            }
            continue;
        }
        let (ca, cb) = (char_class(a[i]), char_class(b[j]));
        if ca != cb {
            return ca.cmp(&cb);
        }
        let ord = fold_char(a[i]).cmp(&fold_char(b[j]));
        if ord != Ordering::Equal {
            return ord;
        }
        i += 1;
        j += 1;
    }
    (a.len() - i).cmp(&(b.len() - j))
}

pub fn sort_entries(entries: &mut [&Entry], order: SortOrder) {
    entries.sort_by(|x, y| {
        // Folders always come first and are always ordered by name.
        match (x.is_folder, y.is_folder) {
            (true, false) => return Ordering::Less,
            (false, true) => return Ordering::Greater,
            (true, true) => {
                let o = collate(x.basename(), y.basename());
                return if order == SortOrder::AlphabeticalReverse { o.reverse() } else { o };
            }
            _ => {}
        }
        match order {
            SortOrder::Alphabetical => collate(x.basename(), y.basename()),
            SortOrder::AlphabeticalReverse => collate(y.basename(), x.basename()),
            SortOrder::ByModifiedTime => y.mtime.cmp(&x.mtime),
            SortOrder::ByModifiedTimeReverse => x.mtime.cmp(&y.mtime),
            SortOrder::ByCreatedTime => y.ctime.cmp(&x.ctime),
            SortOrder::ByCreatedTimeReverse => x.ctime.cmp(&y.ctime),
        }
    });
}

pub struct Vault {
    pub root: PathBuf,
    entries: BTreeMap<String, Entry>,
    /// lowercase file name -> paths (files only), `uniqueFileLookup`.
    name_lookup: HashMap<String, Vec<String>>,
    /// Vault path -> the path on disk relative to the root, where the two
    /// differ (a name stored in decomposed Unicode, or with a no-break space).
    real: HashMap<String, PathBuf>,
}

/// Text as a note holds it: without a byte-order mark, and with bytes that
/// are not UTF-8 shown as replacement characters.
fn decode(bytes: Vec<u8>) -> String {
    let s = String::from_utf8(bytes).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned());
    s.strip_prefix('\u{feff}').map(str::to_string).unwrap_or(s)
}

/// Overwrite a file with `bytes`, cutting it to length only once they are
/// written: nobody watching the file ever sees it empty.
pub fn write_in_place(path: &Path, bytes: &[u8]) -> io::Result<()> {
    use std::io::Write;
    let mut f = fs::OpenOptions::new().write(true).create(true).truncate(false).open(path)?;
    f.write_all(bytes)?;
    f.set_len(bytes.len() as u64)
}

fn entry_from_meta(path: String, md: &fs::Metadata) -> Entry {
    let mtime = md.modified().unwrap_or(SystemTime::UNIX_EPOCH);
    let ctime = md.created().unwrap_or(mtime);
    Entry { path, is_folder: md.is_dir(), mtime, ctime, size: if md.is_dir() { 0 } else { md.len() } }
}

impl Vault {
    pub fn open(root: impl Into<PathBuf>) -> io::Result<Self> {
        let root = root.into();
        let root = crate::paths::canonicalize(&root)?;
        if !root.is_dir() {
            return Err(io::Error::new(io::ErrorKind::NotFound, "vault folder not found"));
        }
        let mut v = Vault { root, entries: BTreeMap::new(), name_lookup: HashMap::new(), real: HashMap::new() };
        v.rescan();
        Ok(v)
    }

    pub fn name(&self) -> String {
        self.root.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
    }

    /// Folder holding vault configuration (`.obsidian`, kept for
    /// compatibility with existing vaults).
    pub fn config_dir(&self) -> PathBuf {
        self.root.join(".obsidian")
    }

    pub fn rescan(&mut self) {
        self.entries.clear();
        self.name_lookup.clear();
        self.real.clear();
        self.scan(&self.root.clone());
    }

    /// Add everything below the folder at `abs` (inside the vault).
    fn scan(&mut self, abs: &Path) {
        let root = self.root.clone();
        // A link to something that is in the vault anyway (or that holds the
        // vault) is left out, so no file shows up twice.
        let shown = |e: &walkdir::DirEntry| {
            !e.file_name().to_string_lossy().starts_with('.')
                && (!e.path_is_symlink() || crate::paths::canonicalize(e.path()).is_ok_and(|t| !t.starts_with(&root) && !root.starts_with(&t)))
        };
        let walker = walkdir::WalkDir::new(abs).follow_links(true).min_depth(1).into_iter().filter_entry(shown);
        for e in walker.flatten() {
            let Ok(disk) = e.path().strip_prefix(&self.root) else { continue };
            // On Unix a backslash is an ordinary character in a file name,
            // but not one a vault path can hold.
            let raw = disk.to_string_lossy();
            if cfg!(unix) && raw.contains('\\') {
                continue;
            }
            let raw = if cfg!(windows) { raw.replace('\\', "/").into() } else { raw };
            let rel = normalize(&raw);
            if rel.is_empty() || paths::is_hidden(&rel) {
                continue;
            }
            let Ok(md) = e.metadata() else { continue };
            if !md.is_dir() && !md.is_file() {
                continue;
            }
            if rel != raw {
                self.real.insert(rel.clone(), disk.to_path_buf());
            }
            self.insert(entry_from_meta(rel, &md));
        }
    }

    fn insert(&mut self, e: Entry) {
        if !e.is_folder {
            let list = self.name_lookup.entry(e.name().to_lowercase()).or_default();
            if !list.contains(&e.path) {
                list.push(e.path.clone());
            }
        }
        self.entries.insert(e.path.clone(), e);
    }

    fn remove_entry(&mut self, path: &str) {
        if let Some(e) = self.entries.remove(path)
            && !e.is_folder
        {
            let key = e.name().to_lowercase();
            if let Some(list) = self.name_lookup.get_mut(&key) {
                list.retain(|p| p != path);
                if list.is_empty() {
                    self.name_lookup.remove(&key);
                }
            }
        }
    }

    /// Refresh one path after an operation (adds, updates or removes it).
    pub fn refresh_path(&mut self, path: &str) {
        let abs = self.abs(path);
        match fs::metadata(&abs) {
            Ok(md) => {
                let is_dir = md.is_dir();
                self.remove_entry(path);
                self.insert(entry_from_meta(path.to_string(), &md));
                if is_dir {
                    // Re-scan the subtree.
                    let prefix = format!("{path}/");
                    let stale: Vec<String> = self.entries.keys().filter(|k| k.starts_with(&prefix)).cloned().collect();
                    for k in stale {
                        self.remove_entry(&k);
                    }
                    self.scan(&abs);
                }
            }
            Err(_) => {
                let prefix = format!("{path}/");
                let stale: Vec<String> = self.entries.keys().filter(|k| *k == path || k.starts_with(&prefix)).cloned().collect();
                for k in stale {
                    self.remove_entry(&k);
                    self.real.remove(&k);
                }
            }
        }
    }

    pub fn abs(&self, path: &str) -> PathBuf {
        let mut p = self.root.clone();
        let mut rest = path;
        // The longest leading part that is stored under another name.
        if !self.real.is_empty() {
            let mut head = path;
            while !head.is_empty() {
                if let Some(disk) = self.real.get(head) {
                    p.push(disk);
                    rest = &path[head.len()..];
                    break;
                }
                head = dirname(head);
            }
        }
        for seg in rest.split('/').filter(|s| !s.is_empty()) {
            p.push(seg);
        }
        p
    }

    /// Convert an absolute OS path inside the vault to a vault path.
    pub fn rel(&self, abs: &Path) -> Option<String> {
        let abs = crate::paths::canonicalize(abs).unwrap_or_else(|_| abs.to_path_buf());
        abs.strip_prefix(&self.root).ok().map(|r| normalize(&r.to_string_lossy()))
    }

    pub fn get(&self, path: &str) -> Option<&Entry> {
        self.entries.get(path)
    }

    pub fn is_folder(&self, path: &str) -> bool {
        path.is_empty() || self.entries.get(path).is_some_and(|e| e.is_folder)
    }

    pub fn is_file(&self, path: &str) -> bool {
        self.entries.get(path).is_some_and(|e| !e.is_folder)
    }

    pub fn entries(&self) -> impl Iterator<Item = &Entry> {
        self.entries.values()
    }

    pub fn files(&self) -> impl Iterator<Item = &Entry> {
        self.entries.values().filter(|e| !e.is_folder)
    }

    pub fn markdown_files(&self) -> impl Iterator<Item = &Entry> {
        self.files().filter(|e| paths::is_markdown(&e.path))
    }

    pub fn folders(&self) -> impl Iterator<Item = &Entry> {
        self.entries.values().filter(|e| e.is_folder)
    }

    pub fn children(&self, folder: &str) -> Vec<&Entry> {
        self.entries.values().filter(|e| dirname(&e.path) == folder).collect()
    }

    /// Files whose lowercase name equals `lower_name`.
    pub fn lookup_name(&self, lower_name: &str) -> &[String] {
        self.name_lookup.get(lower_name).map(Vec::as_slice).unwrap_or(&[])
    }

    /// `getAbstractFileByPathInsensitive`.
    pub fn find_insensitive(&self, path: &str) -> Option<&Entry> {
        if let Some(e) = self.entries.get(path) {
            return Some(e);
        }
        let lower = path.to_lowercase();
        self.entries.values().find(|e| e.path.to_lowercase() == lower)
    }

    /// `getAvailablePath(base, ext)`: `base.ext`, then `base 1.ext`, ...
    pub fn available_path(&self, base: &str, ext: &str) -> String {
        let make = |b: &str| if ext.is_empty() { b.to_string() } else { format!("{b}.{ext}") };
        let mut n = make(base);
        let mut i = 1;
        while self.find_insensitive(&n).is_some() {
            n = make(&format!("{base} {i}"));
            i += 1;
        }
        n
    }

    pub fn read(&self, path: &str) -> io::Result<String> {
        fs::read(self.abs(path)).map(decode)
    }

    /// Write a text file. The file itself is rewritten (not replaced by a new
    /// one), so its creation date, permissions and links stay as they are.
    pub fn write(&mut self, path: &str, content: &str) -> io::Result<()> {
        let abs = self.abs(path);
        if let Some(parent) = abs.parent() {
            fs::create_dir_all(parent)?;
        }
        // Text in another encoding was read with placeholders for what could
        // not be understood: writing those back would destroy the original.
        if fs::read(&abs).is_ok_and(|old| std::str::from_utf8(&old).is_err()) {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "the file is not UTF-8 text"));
        }
        write_in_place(&abs, content.as_bytes())?;
        self.refresh_parents(path);
        self.refresh_path(path);
        Ok(())
    }

    /// Write binary content (attachments), creating parent folders.
    pub fn write_bytes(&mut self, path: &str, bytes: &[u8]) -> io::Result<()> {
        let abs = self.abs(path);
        if let Some(parent) = abs.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&abs, bytes)?;
        self.refresh_parents(path);
        self.refresh_path(path);
        Ok(())
    }

    /// Where a new attachment for `note` goes, from the
    /// `attachmentFolderPath` setting: `/` the vault root, `./` the note's
    /// folder, `./sub` a subfolder next to the note, anything else a fixed
    /// vault folder.
    pub fn attachment_folder(setting: &str, note: Option<&str>) -> String {
        let s = setting.trim();
        let here = note.map(dirname).unwrap_or("");
        if s.is_empty() || s == "/" {
            String::new()
        } else if s == "." || s == "./" {
            here.to_string()
        } else if let Some(sub) = s.strip_prefix("./") {
            normalize(&join(here, sub))
        } else {
            normalize(s)
        }
    }

    /// A free path for a new attachment named `name` in `folder`
    /// (`name 1.ext`, `name 2.ext`, ... on collisions).
    pub fn attachment_path(&self, folder: &str, name: &str) -> String {
        let ext = paths::extension(name);
        let base = if ext.is_empty() { name } else { &name[..name.len() - ext.len() - 1] };
        self.available_path(&join(folder, base), ext)
    }

    fn refresh_parents(&mut self, path: &str) {
        let mut d = dirname(path).to_string();
        let mut chain = Vec::new();
        while !d.is_empty() {
            chain.push(d.clone());
            d = dirname(&d).to_string();
        }
        for p in chain.into_iter().rev() {
            if !self.entries.contains_key(&p)
                && let Ok(md) = fs::metadata(self.abs(&p))
            {
                self.insert(entry_from_meta(p, &md));
            }
        }
    }

    /// Create a new file; fails if a file with that path (any case) exists.
    pub fn create(&mut self, path: &str, content: &str) -> io::Result<()> {
        let path = normalize(path);
        if self.find_insensitive(&path).is_some() {
            return Err(io::Error::new(io::ErrorKind::AlreadyExists, "File already exists."));
        }
        paths::validate_name(basename(&path)).map_err(|m| io::Error::new(io::ErrorKind::InvalidInput, m))?;
        self.write(&path, content)
    }

    pub fn create_folder(&mut self, path: &str) -> io::Result<()> {
        let path = normalize(path);
        if self.find_insensitive(&path).is_some() {
            return Err(io::Error::new(io::ErrorKind::AlreadyExists, "Folder already exists."));
        }
        paths::validate_name(basename(&path)).map_err(|m| io::Error::new(io::ErrorKind::InvalidInput, m))?;
        fs::create_dir_all(self.abs(&path))?;
        self.refresh_parents(&path);
        self.refresh_path(&path);
        Ok(())
    }

    /// Rename or move a file or folder.
    pub fn rename(&mut self, from: &str, to: &str) -> io::Result<()> {
        let to = normalize(to);
        if from == to {
            return Ok(());
        }
        if self.get(from).is_none() {
            return Err(io::Error::new(io::ErrorKind::NotFound, "Source not found."));
        }
        paths::validate_name(basename(&to)).map_err(|m| io::Error::new(io::ErrorKind::InvalidInput, m))?;
        let case_only = from.to_lowercase() == to.to_lowercase();
        if !case_only && self.find_insensitive(&to).is_some() {
            return Err(io::Error::new(io::ErrorKind::AlreadyExists, "Another file here has that name"));
        }
        if paths::is_within(&to, from) {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "Cannot move a folder into itself."));
        }
        let (a, b) = (self.abs(from), self.abs(&to));
        if let Some(parent) = b.parent() {
            fs::create_dir_all(parent)?;
        }
        if case_only {
            // Two-step rename so case-insensitive file systems apply it.
            let tmp = a.with_file_name(format!(".europium-rename-{}", std::process::id()));
            fs::rename(&a, &tmp)?;
            self.refresh_path(from);
            fs::rename(&tmp, &b)?;
        } else {
            fs::rename(&a, &b)?;
            self.refresh_path(from);
        }
        self.refresh_parents(&to);
        self.refresh_path(&to);
        Ok(())
    }

    /// Delete according to the trash option.
    pub fn delete(&mut self, path: &str, opt: TrashOption) -> io::Result<()> {
        let abs = self.abs(path);
        match opt {
            TrashOption::System => {
                trash::delete(&abs).map_err(|e| io::Error::other(e.to_string()))?;
            }
            TrashOption::Local => {
                let trash_dir = self.root.join(".trash");
                fs::create_dir_all(&trash_dir)?;
                let name = basename(path);
                let mut dest = trash_dir.join(name);
                let mut i = 1;
                while dest.exists() {
                    let (s, e) = (paths::stem(name), paths::extension(name));
                    let n = if e.is_empty() { format!("{s} {i}") } else { format!("{s} {i}.{e}") };
                    dest = trash_dir.join(n);
                    i += 1;
                }
                fs::rename(&abs, &dest)?;
            }
            TrashOption::None => {
                if abs.is_dir() {
                    fs::remove_dir_all(&abs)?;
                } else {
                    fs::remove_file(&abs)?;
                }
            }
        }
        self.refresh_path(path);
        Ok(())
    }

    /// Parent folder for a new note (`getNewFileParent`).
    pub fn new_file_parent(&self, location: &str, folder_path: &str, source: Option<&str>) -> String {
        match location {
            "current" => source.map(|s| dirname(s).to_string()).filter(|d| self.is_folder(d)).unwrap_or_default(),
            "folder" => {
                let f = normalize(folder_path);
                if self.is_folder(&f) { f } else { String::new() }
            }
            _ => String::new(),
        }
    }

    /// Create a new untitled (or named) markdown note under `parent`.
    pub fn create_note(&mut self, parent: &str, name: &str, content: &str) -> io::Result<String> {
        let base = join(parent, name);
        let path = self.available_path(&base, "md");
        self.create(&path, content)?;
        Ok(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vault() -> (tempfile::TempDir, Vault) {
        let d = tempfile::tempdir().unwrap();
        let r = d.path();
        fs::create_dir_all(r.join("A/B")).unwrap();
        fs::create_dir_all(r.join(".obsidian")).unwrap();
        fs::write(r.join(".obsidian/app.json"), "{}").unwrap();
        fs::write(r.join("Note.md"), "x").unwrap();
        fs::write(r.join("A/Note.md"), "y").unwrap();
        fs::write(r.join("A/B/deep.md"), "z").unwrap();
        fs::write(r.join(".hidden.md"), "h").unwrap();
        let v = Vault::open(r).unwrap();
        (d, v)
    }

    #[test]
    fn scan_hides_dotfiles() {
        let (_d, v) = vault();
        let mut p: Vec<&str> = v.entries().map(|e| e.path.as_str()).collect();
        p.sort();
        assert_eq!(p, vec!["A", "A/B", "A/B/deep.md", "A/Note.md", "Note.md"]);
        assert_eq!(v.lookup_name("note.md").len(), 2);
    }

    #[test]
    fn attachment_locations() {
        assert_eq!(Vault::attachment_folder("/", Some("A/Note.md")), "");
        assert_eq!(Vault::attachment_folder("./", Some("A/Note.md")), "A");
        assert_eq!(Vault::attachment_folder("./assets", Some("A/Note.md")), "A/assets");
        assert_eq!(Vault::attachment_folder("./assets", Some("Note.md")), "assets");
        assert_eq!(Vault::attachment_folder("Files/img", Some("A/Note.md")), "Files/img");
        assert_eq!(Vault::attachment_folder("./", None), "");
        let (_d, mut v) = vault();
        let p = v.attachment_path("A/assets", "Pasted image 1.png");
        assert_eq!(p, "A/assets/Pasted image 1.png");
        v.write_bytes(&p, b"png").unwrap();
        assert!(v.is_file(&p) && v.is_folder("A/assets"));
        assert_eq!(v.attachment_path("A/assets", "Pasted image 1.png"), "A/assets/Pasted image 1 1.png");
        assert_eq!(v.attachment_path("", "README"), "README");
    }

    #[test]
    fn available_paths() {
        let (_d, mut v) = vault();
        assert_eq!(v.available_path("Untitled", "md"), "Untitled.md");
        v.create("Untitled.md", "").unwrap();
        assert_eq!(v.available_path("Untitled", "md"), "Untitled 1.md");
        v.create("untitled 1.md", "").unwrap();
        assert_eq!(v.available_path("Untitled", "md"), "Untitled 2.md");
        assert_eq!(v.available_path("note", "md"), "note 1.md");
        assert_eq!(v.create_note("A", "Untitled", "").unwrap(), "A/Untitled.md");
    }

    #[test]
    fn rename_and_delete() {
        let (_d, mut v) = vault();
        assert!(v.rename("Note.md", "A/Note.md").is_err());
        v.rename("A", "C").unwrap();
        assert!(v.is_file("C/B/deep.md"));
        assert!(v.get("A/Note.md").is_none());
        v.rename("Note.md", "note.md").unwrap();
        assert!(v.is_file("note.md"));
        assert!(v.rename("C", "C/B/x").is_err());
        v.delete("C", TrashOption::Local).unwrap();
        assert!(v.get("C/B/deep.md").is_none());
        assert!(v.root.join(".trash/C/B/deep.md").exists());
        v.delete("note.md", TrashOption::None).unwrap();
        assert_eq!(v.entries().count(), 0);
    }

    #[test]
    fn collation() {
        assert_eq!(collate("Note 2", "Note 10"), Ordering::Less);
        assert_eq!(collate("apple", "Banana"), Ordering::Less);
        assert_eq!(collate("École", "ecole"), Ordering::Equal);
        assert_eq!(collate("a", "a b"), Ordering::Less);
        assert_eq!(collate("_x", "a"), Ordering::Less);
    }

    #[cfg(unix)]
    #[test]
    fn writing_keeps_the_file() {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        let (d, mut v) = vault();
        let out = tempfile::tempdir().unwrap();
        fs::write(out.path().join("o.md"), "far").unwrap();
        std::os::unix::fs::symlink(out.path().join("o.md"), d.path().join("far.md")).unwrap();
        std::os::unix::fs::symlink("Note.md", d.path().join("same.md")).unwrap();
        std::os::unix::fs::symlink("A", d.path().join("again")).unwrap();
        std::os::unix::fs::symlink(".", d.path().join("loop")).unwrap();
        fs::set_permissions(d.path().join("Note.md"), fs::Permissions::from_mode(0o600)).unwrap();
        let before = fs::metadata(d.path().join("Note.md")).unwrap();
        v.rescan();
        // A link out of the vault is a file of it, one into it is not.
        assert!(v.is_file("far.md") && v.get("same.md").is_none() && v.get("again").is_none() && v.get("loop").is_none());
        v.write("Note.md", "longer text").unwrap();
        v.write("Note.md", "s").unwrap();
        v.write("far.md", "changed").unwrap();
        let after = fs::metadata(d.path().join("Note.md")).unwrap();
        assert_eq!((before.ino(), before.mode(), before.created().ok()), (after.ino(), after.mode(), after.created().ok()));
        assert_eq!(v.read("Note.md").unwrap(), "s");
        assert_eq!(fs::read_to_string(out.path().join("o.md")).unwrap(), "changed");
        assert!(d.path().join("far.md").is_symlink());
    }

    #[cfg(unix)]
    #[test]
    fn names_stored_decomposed() {
        let (d, _) = vault();
        fs::create_dir_all(d.path().join("Cafe\u{301}")).unwrap();
        fs::write(d.path().join("Cafe\u{301}/u\u{308}.md"), "nfd").unwrap();
        fs::write(d.path().join("a\u{a0}b.md"), "space").unwrap();
        let mut v = Vault::open(d.path()).unwrap();
        let p = "Caf\u{e9}/\u{fc}.md";
        assert_eq!(v.read(p).unwrap(), "nfd");
        assert_eq!(v.read("a b.md").unwrap(), "space");
        v.write(p, "new").unwrap();
        assert_eq!(fs::read_dir(d.path().join("Cafe\u{301}")).unwrap().count(), 1);
        v.write("Caf\u{e9}/other.md", "x").unwrap();
        assert!(d.path().join("Cafe\u{301}/other.md").exists());
        v.rename("Caf\u{e9}", "Bar").unwrap();
        assert_eq!(v.read("Bar/\u{fc}.md").unwrap(), "new");
        v.delete("a b.md", TrashOption::None).unwrap();
        assert!(v.get("a b.md").is_none());
    }

    #[test]
    fn encodings() {
        let (d, mut v) = vault();
        fs::write(d.path().join("bom.md"), b"\xef\xbb\xbf---\na: 1\n---\n").unwrap();
        fs::write(d.path().join("latin.md"), b"caf\xe9").unwrap();
        v.rescan();
        assert!(v.read("bom.md").unwrap().starts_with("---\n"));
        assert_eq!(v.read("latin.md").unwrap(), "caf\u{fffd}");
        assert!(v.write("latin.md", "caf\u{fffd}!").is_err());
        assert_eq!(fs::read(d.path().join("latin.md")).unwrap(), b"caf\xe9");
    }

    #[test]
    fn sorting_puts_folders_first() {
        let (_d, v) = vault();
        let mut c = v.children("");
        sort_entries(&mut c, SortOrder::AlphabeticalReverse);
        let names: Vec<&str> = c.iter().map(|e| e.name()).collect();
        assert_eq!(names, vec!["A", "Note.md"]);
    }

    #[test]
    fn new_file_parent_modes() {
        let (_d, v) = vault();
        assert_eq!(v.new_file_parent("root", "", Some("A/B/deep.md")), "");
        assert_eq!(v.new_file_parent("current", "", Some("A/B/deep.md")), "A/B");
        assert_eq!(v.new_file_parent("folder", "/A/", None), "A");
        assert_eq!(v.new_file_parent("folder", "Missing", None), "");
    }
}
