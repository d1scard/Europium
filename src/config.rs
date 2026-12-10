//! Vault settings stored in `.obsidian/app.json` and `.obsidian/appearance.json`.
//!
//! Unknown keys are preserved on
//! write so that a vault shared with the original application keeps its
//! settings; a key is written only once the user changes it.

use serde_json::{Map, Value};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// The JSON object in a settings file: empty when there is no file (or
/// nothing in it), an error when it holds something else.
pub fn read_object(path: &Path) -> io::Result<Map<String, Value>> {
    let text = match fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Map::new()),
        Err(e) => return Err(e),
    };
    let text = text.trim_start_matches('\u{feff}').trim();
    if text.is_empty() {
        return Ok(Map::new());
    }
    match serde_json::from_str(text) {
        Ok(Value::Object(m)) => Ok(m),
        // Vaults from before 2024 list the enabled core plugins instead.
        Ok(Value::Array(on)) if path.file_name().is_some_and(|n| n == "core-plugins.json") => {
            let mut m = read_object(&path.with_file_name("core-plugins-migration.json")).unwrap_or_default();
            if let Value::Object(known) = core_plugin_defaults() {
                for id in known.keys() {
                    m.insert(id.clone(), Value::Bool(on.iter().any(|x| x.as_str() == Some(id))));
                }
            }
            Ok(m)
        }
        _ => {
            let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            Err(io::Error::new(io::ErrorKind::InvalidData, format!("{name} is not valid, so it was left as it is.")))
        }
    }
}

/// Change a settings file: what it holds now is read, edited and written
/// back, so another app's changes are kept. A file that can't be read is
/// left alone. Returns the new contents.
pub fn edit_object(path: &Path, edit: impl FnOnce(&mut Map<String, Value>)) -> io::Result<Map<String, Value>> {
    let mut m = read_object(path)?;
    edit(&mut m);
    if let Some(p) = path.parent() {
        fs::create_dir_all(p)?;
    }
    crate::vault::write_in_place(path, serde_json::to_string_pretty(&Value::Object(m.clone()))?.as_bytes())?;
    Ok(m)
}

/// A JSON settings file with typed accessors and original defaults.
pub struct SettingsFile {
    path: PathBuf,
    values: Map<String, Value>,
    defaults: Map<String, Value>,
}

impl SettingsFile {
    fn load(path: PathBuf, defaults: Value) -> Self {
        let values = read_object(&path).unwrap_or_default();
        let Value::Object(defaults) = defaults else { unreachable!() };
        SettingsFile { path, values, defaults }
    }

    pub fn get(&self, key: &str) -> Value {
        self.values.get(key).or_else(|| self.defaults.get(key)).cloned().unwrap_or(Value::Null)
    }

    pub fn bool(&self, key: &str) -> bool {
        self.get(key).as_bool().unwrap_or(false)
    }

    pub fn str(&self, key: &str) -> String {
        self.get(key).as_str().unwrap_or_default().to_string()
    }

    pub fn num(&self, key: &str) -> f64 {
        self.get(key).as_f64().unwrap_or(0.0)
    }

    pub fn set(&mut self, key: &str, v: Value) -> io::Result<()> {
        if self.get(key) == v && !self.values.contains_key(key) {
            return Ok(());
        }
        self.values = edit_object(&self.path, |m| {
            m.insert(key.to_string(), v);
        })?;
        Ok(())
    }

    /// Re-read from disk (for external edits). A file caught half-written
    /// keeps the values it had.
    pub fn reload(&mut self) {
        if let Ok(v) = read_object(&self.path) {
            self.values = v;
        }
    }
}

pub fn app_defaults() -> Value {
    serde_json::json!({
        "alwaysUpdateLinks": false,
        "spellcheck": true,
        "readableLineLength": true,
        "strictLineBreaks": false,
        "propertiesInDocument": "visible",
        "showInlineTitle": true,
        "showViewHeader": true,
        "showRibbon": true,
        "useMarkdownLinks": false,
        "showUnsupportedFiles": false,
        "autoPairBrackets": true,
        "autoPairMarkdown": true,
        "smartIndentList": true,
        "showLineNumber": false,
        "useTab": true,
        "tabSize": 4,
        "livePreview": true,
        "attachmentFolderPath": "/",
        "newFileLocation": "root",
        "newFileFolderPath": "/",
        "newLinkFormat": "shortest",
        "userIgnoreFilters": null,
        "focusNewTab": true,
        "defaultViewMode": "source",
        "promptDelete": true,
        "trashOption": "system",
        "uriCallbacks": false,
        "foldHeading": true,
        "foldIndent": true,
        "showIndentGuide": true,
        "rightToLeft": false,
        "autoConvertHtml": true,
        "vimMode": false,
        "deleteUnlinkedAttachments": "ask",
        "openBehavior": "",
        "settingsPopoutWindow": true
    })
}

pub fn appearance_defaults() -> Value {
    serde_json::json!({
        "theme": "obsidian",
        "baseFontSize": 16,
        "accentColor": "",
        "cssTheme": "",
        "showRibbon": true,
        "showViewHeader": true,
        "nativeMenus": null,
        "textFontFamily": "",
        "interfaceFontFamily": "",
        "monospaceFontFamily": "",
        "baseFontSizeAction": false
    })
}

/// Enabled core plugins (`core-plugins.json`), with the original's defaults
/// for a new vault.
pub fn core_plugin_defaults() -> Value {
    serde_json::json!({
        "file-explorer": true, "global-search": true, "switcher": true, "graph": true, "backlink": true,
        "canvas": true, "outgoing-link": true, "tag-pane": true, "footnotes": false, "properties": true,
        "page-preview": true, "daily-notes": true, "templates": true, "note-composer": true,
        "command-palette": true, "slash-command": false, "editor-status": true, "bookmarks": true,
        "zk-prefixer": false, "random-note": false, "outline": true, "word-count": true, "slides": false,
        "audio-recorder": false, "workspaces": false, "file-recovery": true, "publish": false, "sync": true,
        "bases": true, "webviewer": false
    })
}

pub struct VaultConfig {
    pub app: SettingsFile,
    pub appearance: SettingsFile,
    pub core_plugins: SettingsFile,
    /// The compiled `userIgnoreFilters`, and the list they are for.
    ignore: std::sync::Mutex<(Vec<String>, Vec<fancy_regex::Regex>)>,
}

impl VaultConfig {
    pub fn load(config_dir: &Path) -> Self {
        VaultConfig {
            app: SettingsFile::load(config_dir.join("app.json"), app_defaults()),
            appearance: SettingsFile::load(config_dir.join("appearance.json"), appearance_defaults()),
            core_plugins: SettingsFile::load(config_dir.join("core-plugins.json"), core_plugin_defaults()),
            ignore: Default::default(),
        }
    }

    /// `theme`: "obsidian" = dark, "moonstone" = light, "system".
    pub fn is_dark(&self, system_dark: bool) -> bool {
        match self.appearance.str("theme").as_str() {
            "moonstone" => false,
            "system" => system_dark,
            _ => true,
        }
    }

    /// Excluded-files filters (`userIgnoreFilters`): path prefixes, or
    /// regular expressions written as `/.../`. Letter case does not matter.
    pub fn is_excluded(&self, path: &str) -> bool {
        let Some(Value::Array(filters)) = self.app.values.get("userIgnoreFilters") else { return false };
        if filters.is_empty() {
            return false;
        }
        let key: Vec<String> = filters.iter().filter_map(Value::as_str).map(str::to_string).collect();
        let mut g = self.ignore.lock().unwrap_or_else(|e| e.into_inner());
        if g.0 != key {
            let set = key
                .iter()
                .map(|f| f.trim())
                .filter(|f| !f.is_empty())
                .filter_map(|f| {
                    let re = match f.strip_prefix('/').and_then(|r| r.strip_suffix('/')).filter(|r| !r.is_empty()) {
                        Some(r) => format!("(?i){r}"),
                        None => format!("(?i)^{}", fancy_regex::escape(f)),
                    };
                    fancy_regex::Regex::new(&re).ok()
                })
                .collect();
            *g = (key, set);
        }
        g.1.iter().any(|r| r.is_match(path).unwrap_or(false))
    }

    /// Re-read every file.
    pub fn reload(&mut self) {
        self.app.reload();
        self.appearance.reload();
        self.core_plugins.reload();
    }
}

/// Open tabs and sidebars in this app's form, from the original's
/// `workspace.json`: used the first time a vault is opened here.
pub fn layout_from_workspace(w: &Value) -> Value {
    fn leaves<'a>(v: &'a Value, out: &mut Vec<&'a Value>) {
        if v["type"] == "leaf" {
            out.push(v);
        }
        for c in v["children"].as_array().into_iter().flatten() {
            leaves(c, out);
        }
    }
    fn tab(l: &Value) -> Option<Value> {
        let st = &l["state"];
        let mut t = match (st["type"].as_str(), st["state"]["file"].as_str()) {
            (Some("localgraph"), Some(f)) => serde_json::json!({"path": "::local-graph", "file": f}),
            (Some("graph"), _) => serde_json::json!({"path": "::graph"}),
            (_, Some(f)) => serde_json::json!({"path": f, "mode": st["state"]["mode"]}),
            _ => return None,
        };
        if l["pinned"] == true {
            t["pinned"] = Value::Bool(true);
        }
        Some(t)
    }
    /// The tabs of a group.
    fn group(v: &Value, focus: &Value) -> Value {
        let mut tabs = vec![];
        let mut active = 0;
        let mut focused = false;
        let current = v["currentTab"].as_u64().unwrap_or(0) as usize;
        for (i, l) in v["children"].as_array().into_iter().flatten().enumerate() {
            let Some(t) = tab(l) else { continue };
            let here = l["id"].is_string() && l["id"] == *focus;
            focused |= here;
            if i == current {
                active = tabs.len();
            }
            tabs.push(t);
        }
        serde_json::json!({"tabs": tabs, "active": active, "focused": focused, "stacked": v["stacked"] == true})
    }
    /// Splits and groups; those without tabs are left out.
    fn node(v: &Value, focus: &Value) -> Option<Value> {
        if v["type"] == "tabs" {
            return Some(group(v, focus)).filter(|g| g["tabs"].as_array().is_some_and(|t| !t.is_empty()));
        }
        let mut kids = vec![];
        let mut sizes = vec![];
        for c in v["children"].as_array().into_iter().flatten() {
            if let Some(n) = node(c, focus) {
                kids.push(n);
                sizes.push(c["dimension"].as_f64());
            }
        }
        if kids.len() < 2 {
            return kids.pop();
        }
        // A part without a size takes an even share.
        let even = 100.0 / sizes.len() as f64;
        let sizes: Vec<f64> = sizes.into_iter().map(|s| s.unwrap_or(even) / 100.0).collect();
        Some(serde_json::json!({"direction": if v["direction"] == "horizontal" { "horizontal" } else { "vertical" }, "children": kids, "sizes": sizes}))
    }
    fn groups<'a>(v: &'a Value, out: &mut Vec<&'a Value>) {
        match v["children"].as_array() {
            Some(kids) => kids.iter().for_each(|k| groups(k, out)),
            None if v["tabs"].is_array() => out.push(v),
            None => {}
        }
    }
    let main = node(&w["main"], &w["active"]).unwrap_or(Value::Null);
    let mut all = vec![];
    groups(&main, &mut all);
    let one = all.iter().find(|g| g["focused"] == true).or(all.first()).map_or(Value::Null, |g| (*g).clone());
    let (tabs, active, stacked) = (one["tabs"].clone(), one["active"].clone(), one["stacked"] == true);
    // Pop-out windows.
    let windows: Vec<Value> = w["floating"]["children"].as_array().into_iter().flatten().filter_map(|c| node(c, &Value::Null)).collect();
    let mut floats = vec![];
    windows.iter().for_each(|n| groups(n, &mut floats));
    let shown = |side: &Value| {
        let mut all = vec![];
        for g in side["children"].as_array().into_iter().flatten() {
            let cur = g["currentTab"].as_u64().unwrap_or(0) as usize;
            all.extend(g["children"].as_array().and_then(|c| c.get(cur)).and_then(|l| l["state"]["type"].as_str()).map(str::to_string));
        }
        all.into_iter().next()
    };
    let left_view = match shown(&w["left"]).as_deref() {
        Some("search") => "search",
        Some("bookmarks") => "bookmarks",
        _ => "files",
    };
    let right_view = match shown(&w["right"]).as_deref() {
        Some("outgoing-link") => "outgoing",
        Some("tag") => "tags",
        Some("all-properties") => "properties",
        Some("file-properties") => "file-properties",
        Some("outline") => "outline",
        Some("footnotes") => "footnotes",
        _ => "backlinks",
    };
    let mut side = vec![];
    leaves(&w["left"], &mut side);
    let sort = side.iter().find(|l| l["state"]["type"] == "file-explorer").map(|l| l["state"]["state"]["sortOrder"].clone());
    let open = |s: &str, unset: bool| if w[s].is_object() { w[s]["collapsed"] != true } else { unset };
    serde_json::json!({
        "tabs": tabs,
        "active": active,
        "stacked": stacked,
        "groups": if all.len() > 1 { main.clone() } else { Value::Null },
        "windows": floats,
        "leftView": left_view,
        "rightView": right_view,
        "left": open("left", true),
        "right": open("right", false),
        "leftWidth": w["left"]["width"],
        "rightWidth": w["right"]["width"],
        "sort": sort,
        "lastOpenFiles": w["lastOpenFiles"],
    })
}

/// Application-wide state: the list of known vaults.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct GlobalConfig {
    #[serde(default)]
    pub vaults: Vec<KnownVault>,
    /// Display language code; unset follows the system.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    /// Offline mode: nothing is loaded from the web.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub offline: bool,
    /// Where this list was loaded from and is saved to; empty means the
    /// default location.
    #[serde(skip)]
    pub file: PathBuf,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq)]
pub struct KnownVault {
    pub path: PathBuf,
    /// Last opened, milliseconds since the epoch.
    pub ts: u64,
}

impl GlobalConfig {
    pub fn path() -> PathBuf {
        let base = std::env::var_os("XDG_CONFIG_HOME")
            .or_else(|| std::env::var_os("APPDATA").filter(|_| cfg!(windows)))
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
            .unwrap_or_else(|| PathBuf::from("."));
        base.join("europium").join("europium.json")
    }

    pub fn load() -> Self {
        Self::load_from(&Self::path())
    }

    pub fn load_from(p: &Path) -> Self {
        let mut g: Self = fs::read_to_string(p).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
        g.file = p.to_path_buf();
        g
    }

    pub fn save(&self) -> io::Result<()> {
        if self.file.as_os_str().is_empty() { self.save_to(&Self::path()) } else { self.save_to(&self.file) }
    }

    pub fn save_to(&self, p: &Path) -> io::Result<()> {
        if let Some(d) = p.parent() {
            fs::create_dir_all(d)?;
        }
        fs::write(p, serde_json::to_string_pretty(self)?)
    }

    pub fn touch(&mut self, path: &Path) {
        let ts = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0);
        self.vaults.retain(|v| v.path != path);
        self.vaults.insert(0, KnownVault { path: path.to_path_buf(), ts });
    }

    pub fn remove(&mut self, path: &Path) {
        self.vaults.retain(|v| v.path != path);
    }

    /// The app's own folder, where this list is.
    pub fn home(&self) -> PathBuf {
        let d = self.file.parent().filter(|d| !d.as_os_str().is_empty());
        d.map_or_else(|| Self::path().parent().map(Path::to_path_buf).unwrap_or_default(), Path::to_path_buf)
    }

    /// Forget vaults whose folders were deleted, with every snapshot of
    /// their notes. Returns whether any was.
    pub fn forget_deleted(&mut self) -> bool {
        let n = self.vaults.len();
        self.vaults.retain(|v| !deleted(&v.path));
        let home = self.home();
        for root in crate::history::vaults(&home).into_iter().filter(|r| deleted(r)) {
            let _ = crate::history::forget(&home, &root);
        }
        self.vaults.len() != n
    }

    /// Delete a vault for good: its folder and all in it, the snapshots of
    /// its notes, and its place in the list.
    pub fn delete_vault(&mut self, path: &Path) -> Result<(), String> {
        let real = crate::paths::canonicalize(path).map_err(|e| e.to_string())?;
        let holds = |p: &Path| p.starts_with(&real) && *p != *path && *p != *real;
        let user = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from).unwrap_or_default();
        let user = crate::paths::canonicalize(&user).unwrap_or(user);
        if fs::symlink_metadata(path).is_ok_and(|m| m.is_symlink()) {
            return Err("This vault is a link to another folder, so it was not deleted.".into());
        }
        if !real.join(".obsidian").is_dir() {
            return Err("This folder is not a vault, so it was not deleted.".into());
        }
        if real.parent().is_none() || user.starts_with(&real) || self.home().starts_with(&real) {
            return Err("This folder holds more than a vault, so it was not deleted.".into());
        }
        if self.vaults.iter().any(|v| holds(&v.path)) {
            return Err("This folder holds another vault, so it was not deleted.".into());
        }
        fs::remove_dir_all(&real).map_err(|e| format!("Could not delete the whole vault: {e}"))?;
        let home = self.home();
        for p in [path, &real] {
            crate::history::forget(&home, p).map_err(|e| e.to_string())?;
            self.remove(p);
        }
        self.save().map_err(|e| e.to_string())
    }

    /// Find a vault by folder name (case-insensitive), as `obsidian://`
    /// URIs address vaults by name.
    pub fn find_by_name(&self, name: &str) -> Option<&KnownVault> {
        self.vaults.iter().find(|v| v.path.file_name().is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(name)))
    }
}

/// Whether the folder at `p` was deleted (or moved), rather than being on a
/// drive that isn't there now.
pub fn deleted(p: &Path) -> bool {
    const DRIVES: [&str; 4] = ["/media", "/run/media", "/mnt", "/Volumes"];
    p.try_exists().is_ok_and(|there| !there) && p.parent().is_some_and(Path::is_dir) && !DRIVES.iter().any(|d| p.starts_with(d))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_and_preservation() {
        let d = tempfile::tempdir().unwrap();
        fs::write(d.path().join("app.json"), r#"{"vimMode": true, "newFileLocation": "current"}"#).unwrap();
        let mut c = VaultConfig::load(d.path());
        assert_eq!(c.app.str("newFileLocation"), "current");
        assert_eq!(c.app.str("trashOption"), "system");
        assert!(c.app.bool("promptDelete"));
        assert_eq!(c.app.num("tabSize"), 4.0);
        c.app.set("alwaysUpdateLinks", Value::Bool(true)).unwrap();
        let written: Value = serde_json::from_str(&fs::read_to_string(d.path().join("app.json")).unwrap()).unwrap();
        assert_eq!(written["vimMode"], Value::Bool(true));
        assert_eq!(written["alwaysUpdateLinks"], Value::Bool(true));
        // Defaults are not written out.
        assert!(written.get("trashOption").is_none());
        assert!(c.is_dark(false));
    }

    #[test]
    fn deleted_vaults_leave_nothing() {
        let d = tempfile::tempdir().unwrap();
        let root = crate::paths::canonicalize(d.path()).unwrap();
        let home = root.join("cfg");
        let mut g = GlobalConfig { file: home.join("europium.json"), ..Default::default() };
        let snaps = |v: &Path| fs::read_dir(home.join("history")).unwrap().flatten().count() + usize::from(v.exists());
        for n in ["One", "Two", "Off/Three"] {
            let v = root.join(n);
            fs::create_dir_all(v.join(".obsidian")).unwrap();
            fs::write(v.join("Note.md"), "secret").unwrap();
            g.touch(&v);
            crate::history::History::for_vault(&home, &v).force_add("Note.md", "secret", 1).unwrap();
        }
        g.save().unwrap();
        // Through the app.
        let one = root.join("One");
        g.delete_vault(&one).unwrap();
        assert!(!one.exists());
        assert_eq!(GlobalConfig::load_from(&g.file).vaults.len(), 2);
        assert_eq!(snaps(&one), 4);
        // Behind its back; and on a drive that was taken out.
        fs::remove_dir_all(root.join("Two")).unwrap();
        fs::remove_dir_all(root.join("Off")).unwrap();
        assert!(g.forget_deleted());
        assert_eq!(g.vaults.len(), 1);
        assert!(g.vaults[0].path.ends_with("Off/Three"));
        assert_eq!(snaps(&one), 2);
        assert!(!g.forget_deleted());
        // What isn't a vault, or is more than one, stays.
        fs::create_dir_all(root.join("Plain")).unwrap();
        assert!(g.delete_vault(&root.join("Plain")).is_err());
        fs::create_dir_all(root.join("Big/.obsidian")).unwrap();
        fs::create_dir_all(root.join("Big/Inner/.obsidian")).unwrap();
        g.touch(&root.join("Big/Inner"));
        assert!(g.delete_vault(&root.join("Big")).is_err());
        fs::create_dir_all(root.join(".obsidian")).unwrap();
        assert!(g.delete_vault(&root).is_err());
        assert!(root.join("Big/Inner").exists());
    }

    #[test]
    fn split_panes_carry_over() {
        let leaf = |f: &str| serde_json::json!({"id": f, "type": "leaf", "state": {"type": "markdown", "state": {"file": f, "mode": "source"}}});
        let tabs = |l: Vec<Value>, cur: u64| serde_json::json!({"type": "tabs", "children": l, "currentTab": cur});
        let w = serde_json::json!({"main": {"type": "split", "direction": "vertical", "children": [
            tabs(vec![leaf("a.md"), leaf("b.md")], 1), tabs(vec![leaf("c.base")], 0)]}, "active": "c.base",
            "right": {"children": [tabs(vec![serde_json::json!({"type": "leaf", "state": {"type": "tag"}})], 0)]}});
        let l = layout_from_workspace(&w);
        assert_eq!(l["tabs"][0]["path"], "c.base");
        assert_eq!(l["groups"]["children"].as_array().map(Vec::len), Some(2));
        assert_eq!(l["groups"]["children"][0]["active"], 1);
        assert_eq!(l["groups"]["children"][1]["focused"], true);
        assert_eq!(l["rightView"], "tags");
        // A single pane is no split.
        let one = serde_json::json!({"main": {"type": "split", "children": [tabs(vec![leaf("a.md")], 0)]}});
        assert!(layout_from_workspace(&one)["groups"].is_null());
    }

    #[test]
    fn global_vault_list() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("g.json");
        let mut g = GlobalConfig::default();
        g.touch(Path::new("/x/One"));
        g.touch(Path::new("/x/Two"));
        g.touch(Path::new("/x/One"));
        g.save_to(&p).unwrap();
        let g = GlobalConfig::load_from(&p);
        assert_eq!(g.vaults.len(), 2);
        assert_eq!(g.vaults[0].path, PathBuf::from("/x/One"));
        assert!(g.find_by_name("two").is_some());
    }

    #[test]
    fn excluded() {
        let d = tempfile::tempdir().unwrap();
        fs::write(d.path().join("app.json"), r#"{"userIgnoreFilters": ["Archive/", "/^b\\d/", "/[/"]}"#).unwrap();
        let c = VaultConfig::load(d.path());
        assert!(c.is_excluded("Archive/x.md"));
        assert!(c.is_excluded("archive/x.md"));
        assert!(c.is_excluded("B2/x.md"));
        assert!(!c.is_excluded("Notes/x.md"));
        assert!(!c.is_excluded("Old/Archive/x.md"));
    }

    #[test]
    fn other_apps_settings_survive() {
        let d = tempfile::tempdir().unwrap();
        let app = d.path().join("app.json");
        fs::write(&app, "{\"zeta\": 1, \"alpha\": {\"b\": 1, \"a\": 2}}").unwrap();
        let mut c = VaultConfig::load(d.path());
        // Changed by another app while open: both changes are kept, and in
        // the order they were in.
        fs::write(&app, "{\"zeta\": 1, \"alpha\": {\"b\": 1, \"a\": 2}, \"tabSize\": 8}").unwrap();
        c.app.set("vimMode", Value::Bool(true)).unwrap();
        let t = fs::read_to_string(&app).unwrap();
        assert_eq!(t.split_whitespace().collect::<String>(), "{\"zeta\":1,\"alpha\":{\"b\":1,\"a\":2},\"tabSize\":8,\"vimMode\":true}");
        assert_eq!(c.app.num("tabSize"), 8.0);
        // A broken file is never replaced.
        fs::write(&app, "{\"tabSize\": 8,").unwrap();
        assert!(c.app.set("vimMode", Value::Bool(false)).is_err());
        assert_eq!(fs::read_to_string(&app).unwrap(), "{\"tabSize\": 8,");
        c.reload();
        assert_eq!(c.app.num("tabSize"), 8.0);
    }

    #[test]
    fn core_plugins_as_a_list() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("core-plugins.json");
        fs::write(&f, r#"["graph", "slides", "some-other"]"#).unwrap();
        let mut c = VaultConfig::load(d.path());
        assert!(c.core_plugins.bool("slides") && c.core_plugins.bool("graph") && !c.core_plugins.bool("canvas"));
        c.core_plugins.set("canvas", Value::Bool(true)).unwrap();
        let v: Value = serde_json::from_str(&fs::read_to_string(&f).unwrap()).unwrap();
        assert!(v["slides"] == true && v["canvas"] == true && v["outline"] == false);
    }
}
