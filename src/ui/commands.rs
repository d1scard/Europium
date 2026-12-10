//! Command registry. Ids, names and default hotkeys follow the original's
//! command table (`Mod` = Ctrl on Linux/Windows, Cmd on macOS).

use egui::{Key, KeyboardShortcut, Modifiers};

pub struct Cmd {
    pub id: &'static str,
    pub name: &'static str,
    pub keys: Vec<KeyboardShortcut>,
    /// Requires an active markdown editor.
    pub editor: bool,
}

const MOD: Modifiers = Modifiers::COMMAND;

fn k(m: Modifiers, key: Key) -> KeyboardShortcut {
    KeyboardShortcut::new(m, key)
}

/// The core plugin that provides a command, if any.
pub fn plugin_of(id: &str) -> Option<&'static str> {
    let pre = |p: &str| id.starts_with(p);
    Some(if pre("switcher:") {
        "switcher"
    } else if pre("command-palette:") {
        "command-palette"
    } else if pre("global-search:") {
        "global-search"
    } else if pre("bases:") {
        "bases"
    } else if pre("canvas:") {
        "canvas"
    } else if pre("graph:") {
        "graph"
    } else if pre("backlink:") {
        "backlink"
    } else if pre("outgoing-links:") {
        "outgoing-link"
    } else if pre("tag-pane:") {
        "tag-pane"
    } else if pre("outline:") {
        "outline"
    } else if pre("properties:") {
        "properties"
    } else if pre("bookmarks:") {
        "bookmarks"
    } else if pre("daily-notes") {
        "daily-notes"
    } else if matches!(id, "insert-template" | "insert-current-date" | "insert-current-time") {
        "templates"
    } else if pre("audio-recorder:") {
        "audio-recorder"
    } else if pre("slides:") {
        "slides"
    } else if pre("footnotes:") {
        "footnotes"
    } else if pre("file-recovery:") {
        "file-recovery"
    } else if pre("note-composer:") {
        "note-composer"
    } else if pre("webviewer:") {
        "webviewer"
    } else if id == "random-note" {
        "random-note"
    } else if id == "zk-prefixer" || id == "insert-unique-link" {
        "zk-prefixer"
    } else if pre("workspaces:") {
        "workspaces"
    } else if pre("file-explorer:open") || pre("file-explorer:reveal") || matches!(id, "file-explorer:duplicate-file" | "file-explorer:move-file" | "file-explorer:new-folder") {
        "file-explorer"
    } else {
        return None;
    })
}

pub fn all() -> Vec<Cmd> {
    let ms = Modifiers { shift: true, ..MOD };
    let ma = Modifiers { alt: true, ..MOD };
    let cs = Modifiers { shift: true, ..Modifiers::CTRL };
    let c = |id, name, keys: Vec<KeyboardShortcut>| Cmd { id, name, keys, editor: false };
    let e = |id, name, keys: Vec<KeyboardShortcut>| Cmd { id, name, keys, editor: true };
    let mut v = vec![
        c("switcher:open", "Quick switcher: Open quick switcher", vec![k(MOD, Key::O)]),
        c("command-palette:open", "Command palette: Open command palette", vec![k(MOD, Key::P)]),
        c("global-search:open", "Search: Search in all files", vec![k(ms, Key::F)]),
        c("file-explorer:new-file", "Create new note", vec![k(MOD, Key::N)]),
        c("file-explorer:new-file-in-new-pane", "Create note in new tab", vec![k(ms, Key::N)]),
        c("canvas:new-file", "Canvas: Create new canvas", vec![]),
        c("canvas:export-as-image", "Canvas: Export as image", vec![]),
        c("canvas:convert-to-file", "Canvas: Convert to file...", vec![]),
        c("canvas:jump-to-group", "Canvas: Jump to group", vec![]),
        c("bases:change-view", "Bases: Switch view...", vec![]),
        c("bases:new-file", "Bases: Create new base", vec![]),
        c("bases:copy-table", "Bases: Copy table to clipboard", vec![]),
        c("bases:add-view", "Bases: Add view", vec![]),
        c("bases:add-item", "Bases: Add item", vec![]),
        c("file-explorer:open", "Files: Show file explorer", vec![]),
        c("file-explorer:reveal-active-file", "Files: Reveal current file in navigation", vec![]),
        c("markdown:toggle-preview", "Toggle reading view", vec![k(MOD, Key::E)]),
        e("editor:save-file", "Save current file", vec![k(MOD, Key::S)]),
        c("workspace:close", "Close current tab", vec![k(MOD, Key::W)]),
        c("workspace:close-others", "Close all other tabs", vec![]),
        c("workspace:toggle-pin", "Toggle pin", vec![]),
        c("app:show-tab-switcher", "Show tab switcher", vec![]),
        c("workspace:close-window", "Close window", vec![k(MOD | Modifiers::SHIFT, Key::W)]),
        c("window:toggle-always-on-top", "Toggle window always on top", vec![]),
        c("window:zoom-in", "Zoom in", vec![k(MOD, Key::Equals), k(MOD, Key::Plus)]),
        c("window:zoom-out", "Zoom out", vec![k(MOD, Key::Minus)]),
        c("window:reset-zoom", "Reset zoom", vec![k(MOD, Key::Num0)]),
        c("workspace:close-all", "Close all tabs", vec![]),
        c("workspace:toggle-stacked-tabs", "Toggle stacked tabs", vec![]),
        c("workspace:split-vertical", "Split right", vec![]),
        c("workspace:split-horizontal", "Split down", vec![]),
        c("workspace:close-tab-group", "Close this tab group", vec![]),
        c("workspace:close-others-tab-group", "Close others in tab group", vec![]),
        c("editor:focus-left", "Focus on tab group to the left", vec![]),
        c("editor:focus-right", "Focus on tab group to the right", vec![]),
        c("editor:focus-top", "Focus on tab group above", vec![]),
        c("editor:focus-bottom", "Focus on tab group below", vec![]),
        c("editor:focus", "Focus on last note", vec![]),
        c("workspace:new-tab", "New tab", vec![k(MOD, Key::T)]),
        c("workspace:next-tab", "Go to next tab", vec![k(Modifiers::CTRL, Key::Tab), k(Modifiers::CTRL, Key::PageDown)]),
        c("workspace:previous-tab", "Go to previous tab", vec![k(cs, Key::Tab), k(Modifiers::CTRL, Key::PageUp)]),
        c("workspace:goto-last-tab", "Go to last tab", vec![k(MOD, Key::Num9)]),
        c("workspace:edit-file-title", "Rename file", vec![k(Modifiers::NONE, Key::F2)]),
        c("app:go-back", "Navigate back", vec![k(ma, Key::ArrowLeft)]),
        c("app:go-forward", "Navigate forward", vec![k(ma, Key::ArrowRight)]),
        c("app:open-settings", "Open settings", vec![k(MOD, Key::Comma)]),
        c("theme:toggle-light-dark", "Toggle light/dark mode", vec![]),
        c("theme:switch", "Change theme...", vec![]),
        c("app:toggle-left-sidebar", "Toggle left sidebar", vec![]),
        c("app:toggle-right-sidebar", "Toggle right sidebar", vec![]),
        c("app:open-help", "Open help", vec![k(Modifiers::NONE, Key::F1)]),
        c("app:open-vault", "Manage vaults...", vec![]),
        c("app:open-another-vault", "Open vault...", vec![]),
        c("app:open-file", "Open file from outside the vault...", vec![]),
        c("app:toggle-offline", "Toggle offline mode", vec![]),
        c("app:show-debug-info", "Show debug info", vec![]),
        c("app:migrate-frontmatter", "Format converter: Frontmatter migration", vec![]),
        c("workspace:show-trash", "Show trash", vec![]),
        c("workspace:export-pdf", "Export to PDF...", vec![]),
        c("app:delete-file", "Delete current file", vec![]),
        c("app:reload", "Reload app without saving", vec![]),
        c("graph:open", "Graph view: Open graph view", vec![k(MOD, Key::G)]),
        c("graph:open-local", "Graph view: Open local graph", vec![]),
        c("graph:animate", "Graph view: Start graph timelapse animation", vec![]),
        c("file-recovery:open", "File recovery: Open local history", vec![]),
        c("note-composer:merge-file", "Note composer: Merge current file with another file...", vec![]),
        e("note-composer:split-file", "Note composer: Extract current selection...", vec![]),
        e("note-composer:extract-heading", "Note composer: Extract this heading...", vec![]),
        c("backlink:open", "Backlinks: Show backlinks", vec![]),
        c("outgoing-links:open", "Outgoing links: Show outgoing links", vec![]),
        c("tag-pane:open", "Tags: Show tags", vec![]),
        c("outline:open", "Outline: Show outline", vec![]),
        c("footnotes:open", "Footnotes view: Show footnotes", vec![]),
        c("properties:open", "Properties view: Show all properties", vec![]),
        c("properties:open-local", "Properties view: Show file properties", vec![]),
        c("bookmarks:open", "Bookmarks: Show bookmarks", vec![]),
        c("bookmarks:bookmark-current-view", "Bookmarks: Bookmark...", vec![]),
        c("daily-notes", "Daily notes: Open today's daily note", vec![]),
        e("insert-template", "Templates: Insert template", vec![]),
        e("insert-current-date", "Templates: Insert current date", vec![]),
        e("insert-current-time", "Templates: Insert current time", vec![]),
        e("editor:toggle-bold", "Toggle bold", vec![k(MOD, Key::B)]),
        e("editor:toggle-italics", "Toggle italics", vec![k(MOD, Key::I)]),
        e("editor:toggle-strikethrough", "Toggle strikethrough", vec![]),
        e("editor:toggle-highlight", "Toggle highlight", vec![]),
        e("editor:toggle-code", "Toggle code", vec![]),
        e("editor:toggle-comments", "Toggle comment", vec![k(MOD, Key::Slash)]),
        e("editor:toggle-checklist-status", "Toggle checkbox status", vec![k(MOD, Key::L)]),
        e("editor:insert-link", "Insert Markdown link", vec![k(MOD, Key::K)]),
        e("editor:insert-wikilink", "Add internal link", vec![]),
        e("editor:insert-embed", "Add embed", vec![]),
        e("editor:delete-paragraph", "Delete paragraph", vec![k(MOD, Key::D)]),
        e("editor:follow-link", "Follow link under cursor", vec![k(Modifiers::ALT, Key::Enter)]),
        e("editor:open-link-in-new-leaf", "Open link under cursor in new tab", vec![k(MOD, Key::Enter)]),
        e("editor:open-link-in-new-window", "Open link under cursor in new window", vec![k(Modifiers { alt: true, shift: true, ..MOD }, Key::Enter)]),
        e("editor:open-link-in-new-split", "Open link under cursor to the right", vec![k(ma, Key::Enter)]),
        e("editor:rename-heading", "Rename this heading", vec![]),
        c("editor:download-attachments", "Download attachments for current file", vec![]),
        e("editor:context-menu", "Show context menu under cursor", vec![]),
        c("workspace:new-window", "New window", vec![]),
        c("workspace:open-in-new-window", "Open current tab in new window", vec![]),
        c("workspace:move-to-new-window", "Move current tab to new window", vec![]),
        e("editor:open-search", "Search current file", vec![k(MOD, Key::F)]),
        e("editor:open-search-replace", "Search & replace in current file", vec![if cfg!(target_os = "macos") { k(ma, Key::F) } else { k(MOD, Key::H) }]),
        e("markdown:add-metadata-property", "Add file property", vec![k(MOD, Key::Semicolon)]),
        e("editor:set-heading-1", "Set as heading 1", vec![]),
        e("editor:set-heading-2", "Set as heading 2", vec![]),
        e("editor:set-heading-3", "Set as heading 3", vec![]),
        e("editor:set-heading-4", "Set as heading 4", vec![]),
        e("editor:set-heading-5", "Set as heading 5", vec![]),
        e("editor:set-heading-6", "Set as heading 6", vec![]),
        e("editor:set-heading-0", "Remove heading", vec![]),
        e("editor:set-heading", "Toggle heading", vec![]),
        e("editor:toggle-bullet-list", "Toggle bullet list", vec![]),
        e("editor:toggle-numbered-list", "Toggle numbered list", vec![]),
        e("editor:toggle-blockquote", "Toggle blockquote", vec![]),
        e("editor:cycle-list-checklist", "Cycle bullet/checkbox", vec![]),
        e("editor:indent-list", "Indent list item", vec![]),
        e("editor:unindent-list", "Unindent list item", vec![]),
        e("editor:swap-line-up", "Move line up", vec![]),
        e("editor:swap-line-down", "Move line down", vec![]),
        e("editor:toggle-inline-math", "Toggle inline math", vec![]),
        e("editor:clear-formatting", "Clear formatting", vec![]),
        e("editor:insert-codeblock", "Insert code block", vec![]),
        e("editor:insert-mathblock", "Insert math block", vec![]),
        e("editor:insert-callout", "Insert callout", vec![]),
        e("bases:insert", "Bases: Insert new base", vec![]),
        e("editor:insert-horizontal-rule", "Insert horizontal rule", vec![]),
        e("editor:insert-table", "Insert table", vec![]),
        e("editor:insert-footnote", "Insert footnote", vec![]),
        e("editor:insert-tag", "Add tag", vec![]),
        e("editor:attach-file", "Insert attachment", vec![]),
        e("markdown:add-alias", "Add alias", vec![]),
        e("editor:add-cursor-above", "Add cursor above", vec![]),
        e("editor:add-cursor-below", "Add cursor below", vec![]),
        e("editor:toggle-fold", "Toggle fold on the current line", vec![]),
        e("editor:fold-all", "Fold all headings and lists", vec![]),
        e("editor:unfold-all", "Unfold all headings and lists", vec![]),
        e("editor:fold-more", "Fold more", vec![]),
        e("editor:fold-less", "Fold less", vec![]),
        e("editor:toggle-fold-properties", "Toggle fold properties in current file", vec![]),
        e("editor:table-row-after", "Table: Add row below", vec![]),
        e("editor:table-row-before", "Table: Add row above", vec![]),
        e("editor:table-row-copy", "Table: Duplicate row", vec![]),
        e("editor:table-row-delete", "Table: Delete row", vec![]),
        e("editor:table-row-up", "Table: Move row up", vec![]),
        e("editor:table-row-down", "Table: Move row down", vec![]),
        e("editor:table-col-after", "Table: Add column to the right", vec![]),
        e("editor:table-col-before", "Table: Add column to the left", vec![]),
        e("editor:table-col-copy", "Table: Duplicate column", vec![]),
        e("editor:table-col-delete", "Table: Delete column", vec![]),
        e("editor:table-col-left", "Table: Move column left", vec![]),
        e("editor:table-col-right", "Table: Move column right", vec![]),
        e("editor:table-col-align-left", "Table: Align left", vec![]),
        e("editor:table-col-align-center", "Table: Align center", vec![]),
        e("editor:table-col-align-right", "Table: Align right", vec![]),
        e("markdown:clear-metadata-properties", "Clear file properties", vec![]),
        e("bookmarks:bookmark-current-heading", "Bookmarks: Bookmark heading under cursor...", vec![]),
        e("bookmarks:bookmark-current-section", "Bookmarks: Bookmark block under cursor...", vec![]),
        c("bookmarks:bookmark-current-search", "Bookmarks: Bookmark current search...", vec![]),
        c("bookmarks:bookmark-all-tabs", "Bookmarks: Bookmark all tabs...", vec![]),
        c("bookmarks:unbookmark-current-view", "Bookmarks: Remove bookmark for the current file", vec![]),
        c("file-explorer:new-file-in-current-tab", "Create new note in current tab", vec![]),
        c("file-explorer:new-folder", "Files: Create new folder", vec![]),
        c("file-explorer:duplicate-file", "Make a copy of the current file", vec![]),
        c("file-explorer:move-file", "Move current file to another folder", vec![]),
        c("workspace:copy-path", "Copy current file path from vault folder", vec![]),
        c("workspace:copy-full-path", "Copy current file path from system root", vec![]),
        c("workspace:copy-url", "Copy Obsidian URL for current file", vec![]),
        c("open-with-default-app:open", "Open in default app", vec![]),
        c("open-with-default-app:show", "Show in system explorer", vec![]),
        c("workspace:undo-close-pane", "Undo close tab", vec![k(ms, Key::T)]),
        c("backlink:toggle-backlinks-in-document", "Backlinks: Toggle backlinks in document", vec![]),
        c("backlink:open-backlinks", "Backlinks: Open backlinks for the current note", vec![]),
        c("outgoing-links:open-for-current", "Outgoing links: Open outgoing links for the current file", vec![]),
        c("outline:open-for-current", "Outline: Open outline of the current file", vec![]),
        c("daily-notes:goto-prev", "Daily notes: Open previous daily note", vec![]),
        c("daily-notes:goto-next", "Daily notes: Open next daily note", vec![]),
        c("app:switch-vault", "Change vault...", vec![]),
        c("webviewer:open", "Web viewer: Open web viewer", vec![]),
        c("webviewer:search", "Web viewer: Search the web", vec![]),
        c("webviewer:focus-address-bar", "Web viewer: Focus address bar", vec![]),
        c("webviewer:reload", "Web viewer: Reload", vec![]),
        c("webviewer:open-in-default-browser", "Web viewer: Open in default browser", vec![]),
        c("webviewer:save-to-vault", "Web viewer: Save to vault", vec![]),
        c("webviewer:toggle-reader-mode", "Web viewer: Toggle reader mode", vec![]),
        c("webviewer:open-history", "Web viewer: Show history", vec![]),
        c("webviewer:zoom-in", "Web viewer: Zoom in", vec![]),
        c("webviewer:zoom-out", "Web viewer: Zoom out", vec![]),
        c("webviewer:zoom-reset", "Web viewer: Reset zoom", vec![]),
        c("audio-recorder:start", "Audio recorder: Start recording audio", vec![]),
        c("audio-recorder:stop", "Audio recorder: Stop recording audio", vec![]),
        c("audio-recorder:toggle", "Audio recorder: Start/stop recording", vec![]),
        e("slides:start", "Slides: Start presentation", vec![]),
        c("random-note", "Random note: Open random note", vec![]),
        c("zk-prefixer", "Unique note creator: Create new unique note", vec![]),
        e("insert-unique-link", "Unique note creator: Add unique internal link", vec![]),
        c("workspaces:load", "Workspaces: Load workspace layout", vec![]),
        c("workspaces:save", "Workspaces: Save layout", vec![]),
        c("workspaces:save-and-load", "Workspaces: Save and load another layout", vec![]),
        c("workspaces:open-modal", "Workspaces: Manage workspace layouts", vec![]),
        c("app:toggle-ribbon", "Toggle ribbon", vec![]),
        c("app:increase-font-size", "Increase font size", vec![]),
        c("app:decrease-font-size", "Decrease font size", vec![]),
        c("app:toggle-default-new-pane-mode", "Toggle default mode for new tabs", vec![]),
        c("editor:toggle-source", "Toggle Live Preview/Source mode", vec![]),
        c("editor:toggle-readable-line-length", "Toggle readable line length", vec![]),
        c("editor:toggle-line-numbers", "Toggle line numbers", vec![]),
        c("editor:toggle-spellcheck", "Toggle spellcheck", vec![]),
    ];
    let nums = [Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5, Key::Num6, Key::Num7, Key::Num8];
    const GOTO: [(&str, &str); 8] = [
        ("workspace:goto-tab-1", "Go to tab #1"),
        ("workspace:goto-tab-2", "Go to tab #2"),
        ("workspace:goto-tab-3", "Go to tab #3"),
        ("workspace:goto-tab-4", "Go to tab #4"),
        ("workspace:goto-tab-5", "Go to tab #5"),
        ("workspace:goto-tab-6", "Go to tab #6"),
        ("workspace:goto-tab-7", "Go to tab #7"),
        ("workspace:goto-tab-8", "Go to tab #8"),
    ];
    for (i, (id, name)) in GOTO.iter().enumerate() {
        v.push(c(id, name, vec![k(MOD, nums[i])]));
    }
    v
}

/// Hotkey label as the original shows it on Linux and Windows: modifiers in
/// the order Ctrl, Alt, Shift, joined with " + " (e.g. "Ctrl + Shift + F").
pub fn shortcut_text(k: &KeyboardShortcut) -> String {
    let mut parts: Vec<String> = Vec::new();
    if k.modifiers.command || k.modifiers.ctrl || k.modifiers.mac_cmd {
        parts.push("Ctrl".into());
    }
    if k.modifiers.alt {
        parts.push("Alt".into());
    }
    if k.modifiers.shift {
        parts.push("Shift".into());
    }
    let key = match k.logical_key {
        Key::Semicolon => ";".to_string(),
        Key::Comma => ",".to_string(),
        Key::Slash => "/".to_string(),
        Key::Period => ".".to_string(),
        Key::Backtick => "`".to_string(),
        Key::Minus => "-".to_string(),
        Key::Equals => "=".to_string(),
        Key::PageUp => "Page Up".to_string(),
        Key::PageDown => "Page Down".to_string(),
        // The original uses arrow glyphs; common UI fonts lack them.
        Key::ArrowLeft => "Left".to_string(),
        Key::ArrowRight => "Right".to_string(),
        Key::ArrowUp => "Up".to_string(),
        Key::ArrowDown => "Down".to_string(),
        other => other.name().to_string(),
    };
    parts.push(key);
    parts.join(" + ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcut_labels() {
        assert_eq!(shortcut_text(&k(MOD, Key::O)), "Ctrl + O");
        assert_eq!(shortcut_text(&k(Modifiers { shift: true, ..MOD }, Key::F)), "Ctrl + Shift + F");
        assert_eq!(shortcut_text(&k(MOD, Key::Semicolon)), "Ctrl + ;");
        assert_eq!(shortcut_text(&k(Modifiers { alt: true, ..MOD }, Key::ArrowLeft)), "Ctrl + Alt + Left");
        assert_eq!(shortcut_text(&k(Modifiers::NONE, Key::F2)), "F2");
    }

    #[test]
    fn command_ids_unique() {
        let all = all();
        let mut ids: Vec<&str> = all.iter().map(|c| c.id).collect();
        ids.sort();
        let n = ids.len();
        ids.dedup();
        assert_eq!(ids.len(), n);
    }
}

// ---- custom hotkeys (`hotkeys.json`) ---------------------------------------
//
// Same format as the original: `{"command-id": [{"modifiers": ["Mod",
// "Shift"], "key": "F"}]}`. A command listed with an empty array has its
// default hotkeys removed.

use serde_json::{Map, Value};
use std::path::Path;

/// The key name the original stores (`event.key` style).
fn key_store_name(k: Key) -> String {
    match k {
        Key::ArrowLeft => "ArrowLeft".into(),
        Key::ArrowRight => "ArrowRight".into(),
        Key::ArrowUp => "ArrowUp".into(),
        Key::ArrowDown => "ArrowDown".into(),
        Key::Space => " ".into(),
        // egui shows a typographic minus.
        Key::Minus => "-".into(),
        Key::Quote => "'".into(),
        other => other.symbol_or_name().to_string(),
    }
}

pub fn hotkey_to_json(k: &KeyboardShortcut) -> Value {
    let mut mods: Vec<Value> = Vec::new();
    let m = k.modifiers;
    if m.command {
        mods.push("Mod".into());
    }
    if m.ctrl && !m.command {
        mods.push("Ctrl".into());
    }
    if m.ctrl && m.command && cfg!(target_os = "macos") {
        mods.push("Ctrl".into());
    }
    if m.alt {
        mods.push("Alt".into());
    }
    if m.shift {
        mods.push("Shift".into());
    }
    if m.mac_cmd && !m.command {
        mods.push("Meta".into());
    }
    serde_json::json!({ "modifiers": mods, "key": key_store_name(k.logical_key) })
}

/// The key a Cyrillic letter is on: hotkeys set in such a layout are stored
/// as the letter typed.
fn cyrillic_key(s: &str) -> Option<Key> {
    const LETTERS: &str = "йцукенгшщзхїъфівыапролджєэґячсмитьбюё";
    const KEYS: &str = "qwertyuiop[]]asdsfghjkl;''\\zxcvbnm,.`";
    let mut c = s.chars();
    let letter = c.next()?.to_lowercase().next()?;
    let key = KEYS.chars().nth(LETTERS.chars().position(|l| l == letter)?)?;
    if c.next().is_some() { None } else { Key::from_name(&key.to_uppercase().to_string()) }
}

pub fn hotkey_from_json(v: &Value) -> Option<KeyboardShortcut> {
    let key = v.get("key")?.as_str()?;
    let key = if key == " " { Key::Space } else { Key::from_name(key).or_else(|| Key::from_name(&key.to_uppercase())).or_else(|| cyrillic_key(key))? };
    let mut m = Modifiers::NONE;
    for x in v.get("modifiers").and_then(Value::as_array).into_iter().flatten() {
        match x.as_str() {
            Some("Mod") => m |= Modifiers::COMMAND,
            Some("Ctrl") => m |= Modifiers::CTRL,
            Some("Shift") => m |= Modifiers::SHIFT,
            Some("Alt") => m |= Modifiers::ALT,
            Some("Meta") => m |= Modifiers::MAC_CMD,
            _ => {}
        }
    }
    Some(KeyboardShortcut::new(m, key))
}

pub fn load_hotkeys(config_dir: &Path) -> Map<String, Value> {
    europium::config::read_object(&config_dir.join("hotkeys.json")).unwrap_or_default()
}

pub fn save_hotkeys(config_dir: &Path, m: &Map<String, Value>) -> std::io::Result<()> {
    europium::config::edit_object(&config_dir.join("hotkeys.json"), |old| *old = m.clone()).map(|_| ())
}

/// A command name in the display language. The language only changes on a
/// relaunch, so each translation is made `'static` once and cached.
fn translated(name: &'static str) -> &'static str {
    use std::collections::HashMap;
    use std::sync::Mutex;
    static CACHE: Mutex<Option<HashMap<(String, &'static str), &'static str>>> = Mutex::new(None);
    let lang = europium::i18n::language();
    if lang == "en" {
        return name;
    }
    let mut g = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    let m = g.get_or_insert_with(HashMap::new);
    m.entry((lang, name)).or_insert_with(|| Box::leak(europium::i18n::tr_command(name).into_boxed_str()))
}

/// Commands with the user's custom hotkeys applied.
pub fn with_overrides(overrides: &Map<String, Value>) -> Vec<Cmd> {
    let mut v = all();
    for c in &mut v {
        c.name = translated(c.name);
        if let Some(list) = overrides.get(c.id).and_then(Value::as_array) {
            c.keys = list.iter().filter_map(hotkey_from_json).collect();
        }
    }
    v
}

#[cfg(test)]
mod hotkey_tests {
    use super::*;

    #[test]
    fn hotkey_json_roundtrip() {
        for k in [k(MOD, Key::O), k(Modifiers { shift: true, ..MOD }, Key::F), k(Modifiers::ALT, Key::ArrowLeft), k(Modifiers::NONE, Key::F2), k(MOD, Key::Comma)] {
            let j = hotkey_to_json(&k);
            assert_eq!(hotkey_from_json(&j), Some(k), "{j}");
        }
        for (name, key) in [("-", Key::Minus), ("=", Key::Equals), ("[", Key::OpenBracket), ("\\", Key::Backslash), ("'", Key::Quote), ("`", Key::Backtick), ("/", Key::Slash), (" ", Key::Space), ("Delete", Key::Delete), ("PageUp", Key::PageUp), ("F12", Key::F12), ("1", Key::Num1)] {
            let j = serde_json::json!({"modifiers": ["Mod"], "key": name});
            assert_eq!(hotkey_from_json(&j), Some(k(MOD, key)), "{name}");
            assert_eq!(hotkey_to_json(&k(MOD, key)), j);
        }
        for (name, key) in [("і", Key::S), ("ї", Key::CloseBracket), ("Я", Key::Z), ("ю", Key::Period), ("ґ", Key::Backslash), ("ё", Key::Backtick), ("л", Key::K)] {
            assert_eq!(hotkey_from_json(&serde_json::json!({"modifiers": [], "key": name})).map(|k| k.logical_key), Some(key), "{name}");
        }
        let j = serde_json::json!({"modifiers": ["Mod", "Shift"], "key": "f"});
        assert_eq!(hotkey_from_json(&j), Some(k(Modifiers { shift: true, ..MOD }, Key::F)));
        let mut m = Map::new();
        m.insert("switcher:open".into(), serde_json::json!([]));
        assert!(with_overrides(&m).iter().find(|c| c.id == "switcher:open").unwrap().keys.is_empty());
    }
}
