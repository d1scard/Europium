//! Application shell: window layout, workspace state and actions.

pub mod commands;
mod editor;
pub(crate) mod explorer;
mod graph;
mod composer;
mod history;
mod player;
mod preview;
mod canvas;
mod downloads;
mod emoji;
mod bases;
mod windows;
mod properties;
pub(crate) mod groups;
pub(crate) mod live;
pub(crate) mod spell;
mod math;
mod mermaid;
mod anim;
mod icons;
mod modals;
mod export;
mod panels;
mod page;
mod pdf;
mod reader;
mod shell;
mod slides;
mod table;
mod web;
mod results;
mod settings;
mod starter;
pub mod theme;
#[cfg(test)]
mod ui_tests;

use europium::i18n::{tr, trf};
use europium::config::{GlobalConfig, VaultConfig};
use europium::index::{self, Index, LinkFormat};
use europium::links;
use europium::paths;
use europium::refactor;
use europium::uri::UriRequest;
use europium::vault::{TrashOption, Vault};
use egui::{Color32, RichText, Sense, Ui};

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant, SystemTime};
use theme::Palette;

/// How long typing must pause before the note is written to disk
/// (the original saves on a ~2 s debounce).
const AUTOSAVE_DELAY: Duration = Duration::from_secs(2);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Edit,
    Read,
}

#[derive(Clone, PartialEq, Debug)]
pub enum View {
    Empty,
    Note { path: String, mode: Mode },
    Image(String),
    Pdf(String),
    Other(String),
    Graph,
    /// The local graph of a note.
    LocalGraph(String),
    /// Web viewer page (`about:blank` for a new one).
    Web(String),
}

impl View {
    pub fn path(&self) -> Option<&str> {
        match self {
            View::Note { path, .. } | View::Image(path) | View::Pdf(path) | View::Other(path) => Some(path),
            _ => None,
        }
    }
    fn title(&self) -> String {
        match self {
            View::Empty => europium::i18n::tr("New tab"),
            View::Graph => europium::i18n::tr("Graph view"),
            View::LocalGraph(f) => europium::i18n::trf("Graph of {{displayText}}", &[("displayText", paths::display_name(f))]),
            View::Web(u) => web::title_of(u),
            v => paths::stem(v.path().unwrap_or("")).to_string(),
        }
    }
}

#[derive(Clone)]
pub struct Tab {
    history: Vec<View>,
    pos: usize,
    /// Stable identity for animations (tab headers grow in when opened).
    pub uid: u64,
    /// Pinned tabs stay open: links open next to them, closing skips them.
    pub pinned: bool,
    /// A local graph's settings from the session file, until it is shown.
    pub saved: Option<serde_json::Value>,
}

fn next_tab_uid() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(1);
    N.fetch_add(1, Ordering::Relaxed)
}

impl Tab {
    fn new(v: View) -> Self {
        Tab { history: vec![v], pos: 0, uid: next_tab_uid(), pinned: false, saved: None }
    }
    pub fn view(&self) -> &View {
        &self.history[self.pos]
    }
    fn view_mut(&mut self) -> &mut View {
        &mut self.history[self.pos]
    }
    fn navigate(&mut self, v: View) {
        if *self.view() == v {
            return;
        }
        if matches!(self.view(), View::Empty) {
            self.history[self.pos] = v;
            return;
        }
        self.history.truncate(self.pos + 1);
        self.history.push(v);
        self.pos += 1;
    }
}

/// What a file-system event touched.
#[derive(Clone, Copy, PartialEq)]
enum Changed {
    Files,
    Config,
}

impl Changed {
    /// `p`: the path inside the vault.
    fn of(p: &Path) -> Option<Changed> {
        let p = p.to_string_lossy().replace('\\', "/");
        if !paths::is_hidden(&p) {
            return Some(Changed::Files);
        }
        let f = p.strip_prefix(".obsidian/")?;
        let ours = f.starts_with("workspace") || f.starts_with("europium-");
        (!ours && (!f.contains('/') && f.ends_with(".json") || f.starts_with("snippets/") && f.ends_with(".css"))).then_some(Changed::Config)
    }
}

pub struct Buffer {
    pub text: String,
    saved: String,
    dirty_since: Option<Instant>,
    disk_mtime: SystemTime,
    pub version: u64,
}

impl Buffer {
    pub fn is_dirty(&self) -> bool {
        self.text != self.saved
    }
    pub fn set_text(&mut self, t: String) {
        if t != self.text {
            self.text = t;
            self.version += 1;
            self.dirty_since = Some(Instant::now());
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum LeftView {
    Files,
    Search,
    Bookmarks,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum RightView {
    Backlinks,
    Outgoing,
    Tags,
    Properties,
    /// "File properties": the active note's properties.
    FileProperties,
    Outline,
    Footnotes,
}

/// Where to jump after opening a note.
#[derive(Clone, Debug, PartialEq)]
pub enum Jump {
    /// `Heading`, `Heading#Below it` or `^block`.
    Heading(String),
    Line(usize),
}

/// Where in `text` a jump goes.
fn jump_offset(text: &str, j: &Jump) -> Option<usize> {
    match j {
        Jump::Line(l) => Some(text.split_inclusive('\n').take(*l).map(str::len).sum()),
        Jump::Heading(h) => match h.strip_prefix('^') {
            Some(id) => links::find_block(text, id),
            None => {
                let list = links::parse(text).headings;
                links::find_heading(&list, h).map(|i| list[i].offset)
            }
        },
    }
}

/// Deferred UI actions, applied after the frame's widgets are drawn so
/// that widgets never need mutable access to the whole workspace.
#[derive(Clone, Debug)]
pub enum Action {
    Open { path: String, new_tab: bool, jump: Option<Jump> },
    OpenLink { linktext: String, source: String, new_tab: bool },
    /// Open a link in a new tab group to the right.
    OpenLinkRight { linktext: String, source: String },
    /// Rename the heading at `offset` of `path` and the links to it.
    RenameHeading { path: String, offset: usize, old: String, new: String },
    OpenExternal(String),
    NewNote { parent: Option<String>, new_tab: bool },
    NewFolder { parent: String },
    /// "New folder with selection": a new folder holding these items.
    NewFolderWith { parent: String, items: Vec<String> },
    Rename { from: String, to: String },
    /// Move several files or folders into a folder.
    MoveMany { from: Vec<String>, to_folder: String },
    /// Ask to delete each of these in turn.
    AskDeleteMany(Vec<String>),
    /// Show a folder in the system file manager.
    OpenFolder(PathBuf),
    /// Note composer: merge `from` into another note, then delete it.
    Merge { from: String, into: composer::Target, prepend: bool },
    /// Note composer: move part of `source` into another note.
    Extract { source: String, range: std::ops::Range<usize>, into: composer::Target, prepend: bool },
    AskDelete(String),
    Delete(String),
    Move { from: String, to_folder: String },
    Command(&'static str),
    Search(String),
    SetMode(Mode),
    ToggleTask { path: String, offset: usize },
    RevealInExplorer(String),
    ToggleBookmark(String),
    /// Open the "Add bookmark" dialog for an item (or edit it if present).
    BookmarkDialog(serde_json::Value),
    CopyText(String),
    OpenInDefaultApp(String),
    SwitchVault(PathBuf),
    /// Open a vault file (or the vault, for "") in another Europium window.
    OpenInNewWindow(String),
    StartSlides(String),
    /// Web viewer: show a page, in this tab or a new one.
    OpenWeb { url: String, new_tab: bool },
    CloseTab(usize),
    /// Move a tab from (group, index) to (group, index).
    MoveTab { from: (usize, usize), to: (usize, usize) },
    /// File menu: open a file in a split to the right.
    OpenRight(String),
    /// Open a link in the tab `uid` (or a new one when it is gone).
    OpenInTab { uid: u64, linktext: String },
    /// File menu: open a file in a popout window.
    OpenPopout(String),
    /// "Make a copy" of a file.
    Duplicate(String),
    /// "Move file to..." / "Move folder to...".
    MoveDialog(String),
    /// "Show in system explorer".
    ShowInFolder(String),
    /// Folder menu: a new canvas or base in that folder.
    NewCanvasIn(String),
    NewBaseIn(String),
}

pub struct Notice {
    text: String,
    until: Instant,
}

pub struct Workspace {
    pub vault: Vault,
    pub index: Index,
    pub config: VaultConfig,
    pub buffers: HashMap<String, Buffer>,
    pub tabs: Vec<Tab>,
    pub active: usize,
    pub left_open: bool,
    pub right_open: bool,
    /// Docks closed to fit the window (see `shell::fit_docks`).
    pub dock_fit: shell::DockFit,
    /// Sidedock widths (the original's default is 300 px).
    pub left_size: f32,
    pub right_size: f32,
    /// File explorer "Auto-reveal current file".
    pub auto_reveal: bool,
    /// Ribbon actions hidden via "Ribbon menu configuration" (by tooltip).
    pub ribbon_hidden: Vec<String>,
    /// Interface zoom level (Electron-style: factor 1.2^level).
    pub zoom_level: f32,
    /// The main window stays above other windows.
    pub always_on_top: bool,
    /// Tab uids, most recently shown first (for the tab switcher).
    tab_mru: Vec<u64>,
    /// Attachments being downloaded.
    downloads: Vec<downloads::Job>,
    /// A command's request to the canvas showing a file.
    canvas_req: Option<(String, canvas::Request)>,
    /// The settings window (or modal) is showing.
    pub settings_open: bool,
    /// Known vaults (from the global list), for the vault switcher menu.
    pub known_vaults: Vec<PathBuf>,
    /// Tabs closed since the last frame (index, title), for the close animation.
    pub closed_tabs: Vec<(usize, String)>,
    /// Closed tabs for "Undo close tab", most recent last.
    reopen: Vec<(usize, Tab)>,
    pub left_view: LeftView,
    pub right_view: RightView,
    pub explorer: explorer::ExplorerState,
    pub search: panels::SearchState,
    pub modal: Option<modals::Modal>,
    pub notices: Vec<Notice>,
    pub recent: Vec<String>,
    pub actions: Vec<Action>,
    pub graph: graph::GraphState,
    /// Whole-file bookmark paths, derived from `bookmark_tree`.
    pub bookmarks: Vec<String>,
    pub bookmark_tree: europium::bookmarks::Bookmarks,
    /// Open PDF documents (render workers and page textures).
    pub pdfs: HashMap<String, pdf::Doc>,
    /// Passwords of PDFs opened, while Europium runs. Never written anywhere.
    pub pdf_passwords: HashMap<String, String>,
    /// "Search current file" was asked for in a PDF view.
    pub pdf_find: bool,
    /// PDF pages follow a dark theme.
    pub pdf_adapt: bool,
    /// How PDFs were shown last time, until they are opened.
    pub pdf_saved: serde_json::Map<String, serde_json::Value>,
    pub editor: editor::EditorState,
    pub jump: Option<Jump>,
    pub commands: Vec<commands::Cmd>,
    pub recent_commands: Vec<&'static str>,
    fs_rx: Option<Receiver<Changed>>,
    _watcher: Option<notify::RecommendedWatcher>,
    fs_pending: Option<Instant>,
    /// Settings files changed on disk.
    config_pending: Option<Instant>,
    index_pending: Option<Instant>,
    pub focus_title: bool,
    /// Web viewer: focus the address bar on the next frame.
    pub focus_address: bool,
    /// Settings chose a language: save it and relaunch.
    pub relaunch_language: Option<String>,
    pub web: web::WebCache,
    /// Stacked tabs: notes side by side with their tab headers as spines.
    pub stacked: bool,
    /// Tab groups besides the focused one, and how they are split.
    pub groups: groups::Groups,
    /// The page preview popover, if a link is hovered.
    hover: Option<preview::Hover>,
    /// The view showing in each base file.
    base_views: HashMap<String, usize>,
    /// The app's own config folder (outside the vault).
    pub config_home: PathBuf,
    /// Enabled CSS snippets, joined (`.obsidian/snippets`).
    pub snippet_css: String,
    /// File recovery snapshots (set once the vault is open).
    pub history: Option<europium::history::History>,
    history_timers: history::Timers,
    /// Files waiting for their delete confirmation.
    pub pending_deletes: std::collections::VecDeque<String>,
    /// Local graph state per tab.
    pub local_graphs: HashMap<u64, graph::GraphState>,
    /// "Copy screenshot" was picked in a graph's menu.
    pub graph_shot: bool,
    /// The file looked at last, which graphs show as open.
    pub graph_file: Option<String>,
    pub pending_template: Option<String>,
    /// Session-only light/dark flip used when the theme follows the system.
    pub dark_override: Option<bool>,
    /// A theme shown while choosing one ("" is the default theme).
    pub theme_preview: Option<String>,
    /// Backlinks plugin: "Show backlinks at the bottom of notes".
    pub backlinks_in_doc: bool,
    /// Slides: the presentation being shown.
    pub slides: Option<slides::SlideShow>,
    /// Audio recorder: the recording in progress.
    pub recorder: Option<europium::recorder::Recorder>,
    /// The audio file being played.
    pub playing: Option<player::Playing>,
}

impl Workspace {
    pub fn open(root: &Path, ctx: &egui::Context) -> std::io::Result<Self> {
        let vault = Vault::open(root)?;
        let commands = commands::with_overrides(&commands::load_hotkeys(&vault.config_dir()));
        let index = Index::build(&vault);
        let config = VaultConfig::load(&vault.config_dir());
        let (tx, rx) = channel();
        let repaint = ctx.clone();
        let root = vault.root.clone();
        let watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
            if let Ok(ev) = res
                && !matches!(ev.kind, notify::EventKind::Access(_))
            {
                let mut seen: Vec<Changed> = ev.paths.iter().filter_map(|p| Changed::of(p.strip_prefix(&root).unwrap_or(p))).collect();
                seen.dedup();
                for c in seen {
                    let _ = tx.send(c);
                    repaint.request_repaint();
                }
            }
        })
        .ok()
        .and_then(|mut w| {
            use notify::Watcher;
            w.watch(&vault.root, notify::RecursiveMode::Recursive).ok().map(|_| w)
        });
        let mut ws = Workspace {
            vault,
            index,
            config,
            buffers: HashMap::new(),
            tabs: vec![Tab::new(View::Empty)],
            active: 0,
            left_open: true,
            // A new vault starts with the right sidebar collapsed, as the original does.
            right_open: false,
            left_size: 300.0,
            right_size: 300.0,
            auto_reveal: false,
            ribbon_hidden: vec![],
            zoom_level: 0.0,
            always_on_top: false,
            tab_mru: vec![],
            downloads: vec![],
            canvas_req: None,
            settings_open: false,
            known_vaults: vec![],
            closed_tabs: vec![],
            reopen: vec![],
            left_view: LeftView::Files,
            right_view: RightView::Backlinks,
            explorer: Default::default(),
            search: Default::default(),
            modal: None,
            notices: vec![],
            recent: vec![],
            actions: vec![],
            graph: Default::default(),
            bookmarks: vec![],
            bookmark_tree: Default::default(),
            pdfs: HashMap::new(),
            pdf_passwords: HashMap::new(),
            pdf_find: false,
            pdf_adapt: false,
            pdf_saved: Default::default(),
            editor: Default::default(),
            jump: None,
            commands,
            recent_commands: vec![],
            fs_rx: watcher.as_ref().map(|_| rx),
            _watcher: watcher,
            fs_pending: None,
            config_pending: None,
            index_pending: None,
            focus_title: false,
            pending_template: None,
            dark_override: None,
            theme_preview: None,
            backlinks_in_doc: false,
            slides: None,
            focus_address: false,
            relaunch_language: None,
            web: Default::default(),
            local_graphs: HashMap::new(),
            graph_shot: false,
            graph_file: None,
            pending_deletes: Default::default(),
            history: None,
            history_timers: Default::default(),
            snippet_css: String::new(),
            stacked: false,
            groups: groups::Groups::default(),
            hover: None,
            base_views: HashMap::new(),
            config_home: GlobalConfig::path().parent().map(Path::to_path_buf).unwrap_or_default(),
            recorder: None,
            playing: None,
            dock_fit: Default::default(),
        };
        ws.load_bookmarks();
        ws.backlinks_in_doc = ws.plugin_settings("backlink.json")["backlinkInDocument"].as_bool().unwrap_or(false);
        ws.load_session();
        // "Default file to open" and the daily note's "Open on startup".
        let daily_autorun = std::fs::read_to_string(ws.vault.config_dir().join("daily-notes.json"))
            .ok()
            .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
            .and_then(|v| v["autorun"].as_bool())
            .unwrap_or(false);
        match ws.config.app.str("openBehavior").as_str() {
            "daily" => ws.actions.push(Action::Command("daily-notes")),
            "new" => ws.actions.push(Action::Command("file-explorer:new-file")),
            _ if daily_autorun => ws.actions.push(Action::Command("daily-notes")),
            _ => {}
        }
        Ok(ws)
    }

    pub fn notice(&mut self, text: impl Into<String>) {
        self.notices.push(Notice { text: europium::i18n::tr(&text.into()), until: Instant::now() + Duration::from_secs(4) });
    }

    pub fn tab(&self) -> &Tab {
        &self.tabs[self.active]
    }

    pub fn active_view(&self) -> &View {
        self.tabs[self.active].view()
    }

    pub fn active_note(&self) -> Option<String> {
        match self.active_view() {
            View::Note { path, .. } => Some(path.clone()),
            _ => None,
        }
    }

    pub fn active_file(&self) -> Option<String> {
        self.active_view().path().map(str::to_string)
    }

    pub fn ribbon_hidden(&self) -> Vec<String> {
        self.ribbon_hidden.clone()
    }

    /// Whether a core plugin is enabled (`core-plugins.json`).
    pub fn core_plugin(&self, id: &str) -> bool {
        self.config.core_plugins.get(id).as_bool().unwrap_or(false)
    }

    fn link_format(&self) -> LinkFormat {
        LinkFormat::from_config(&self.config.app.str("newLinkFormat"))
    }

    pub fn trash_option(&self) -> TrashOption {
        TrashOption::from_config(&self.config.app.str("trashOption"))
    }

    pub fn default_mode(&self) -> Mode {
        if self.config.app.str("defaultViewMode") == "preview" { Mode::Read } else { Mode::Edit }
    }

    // ---- buffers ---------------------------------------------------------

    pub fn buffer(&mut self, path: &str) -> Option<&mut Buffer> {
        if !self.buffers.contains_key(path) {
            let text = self.vault.read(path).ok()?;
            let mtime = self.vault.get(path).map(|e| e.mtime).unwrap_or(SystemTime::UNIX_EPOCH);
            self.buffers.insert(path.to_string(), Buffer { saved: text.clone(), text, dirty_since: None, disk_mtime: mtime, version: 0 });
        }
        self.buffers.get_mut(path)
    }

    pub fn save(&mut self, path: &str) {
        let Some(b) = self.buffers.get_mut(path) else { return };
        b.dirty_since = None;
        if !b.is_dirty() {
            return;
        }
        // Changed on disk since it was read: never write over that.
        if let Ok(mut t) = self.vault.read(path) {
            if t.is_empty() && !b.saved.is_empty() {
                // Perhaps caught between being emptied and written.
                std::thread::sleep(Duration::from_millis(30));
                t = self.vault.read(path).unwrap_or(t);
            }
            self.absorb(path, t);
        }
        let Some(b) = self.buffers.get(path) else { return };
        let text = b.text.clone();
        match self.vault.write(path, &text) {
            Ok(()) => {
                if let Some(b) = self.buffers.get_mut(path) {
                    b.saved = text.clone();
                    b.disk_mtime = self.vault.get(path).map(|e| e.mtime).unwrap_or(b.disk_mtime);
                }
                self.index.update_note(&self.vault, path, &text);
                self.snapshot(path, &text);
            }
            Err(e) => self.notice(format!("Failed to save \"{path}\": {e}")),
        }
    }

    pub fn save_all(&mut self) {
        // (A deleted vault doesn't come back.)
        if !self.vault.root.is_dir() {
            return;
        }
        let paths: Vec<String> = self.buffers.keys().cloned().collect();
        for p in paths {
            self.save(&p);
        }
    }

    /// Drop buffers no tab shows any more (after saving them).
    fn gc_buffers(&mut self) {
        let shown: Vec<String> = self.all_tabs().flat_map(|t| t.history.iter().filter_map(|v| v.path().map(str::to_string))).collect();
        let stale: Vec<String> = self.buffers.keys().filter(|k| !shown.contains(k)).cloned().collect();
        for p in stale {
            self.save(&p);
            self.buffers.remove(&p);
        }
    }

    fn on_edited(&mut self) {
        self.index_pending = Some(Instant::now());
    }

    // ---- opening ---------------------------------------------------------

    fn view_for(&self, path: &str, mode: Option<Mode>) -> View {
        if paths::is_markdown(path) {
            View::Note { path: path.to_string(), mode: mode.unwrap_or_else(|| self.default_mode()) }
        } else if paths::is_image(path) {
            View::Image(path.to_string())
        } else if paths::extension(path).eq_ignore_ascii_case("pdf") {
            View::Pdf(path.to_string())
        } else {
            View::Other(path.to_string())
        }
    }

    pub fn open_path(&mut self, path: &str, new_tab: bool, jump: Option<Jump>) {
        if !self.vault.is_file(path) {
            self.notice(format!("File not found: {path}"));
            return;
        }
        // Keep the current tab's mode when navigating within it.
        let mode = match self.active_view() {
            View::Note { mode, .. } if !new_tab => Some(*mode),
            _ => None,
        };
        let v = self.view_for(path, mode);
        // A pinned tab keeps its note: others open next to it.
        let new_tab = new_tab || self.tabs[self.active].pinned && *self.active_view() != v && *self.active_view() != View::Empty;
        if new_tab {
            self.tabs.insert(self.active + 1, Tab::new(v));
            if self.config.app.bool("focusNewTab") {
                self.active += 1;
            }
        } else {
            self.tabs[self.active].navigate(v);
        }
        self.recent.retain(|p| p != path);
        self.recent.insert(0, path.to_string());
        self.recent.truncate(10);
        self.jump = jump;
        self.editor.reset_for_new_view();
        self.gc_buffers();
        self.snapshot_file(path);
    }

    /// `openLinkText`: resolve, or create the note when it does not exist.
    pub fn open_linktext(&mut self, linktext: &str, source: &str, new_tab: bool) {
        let (path, sub) = links::split_subpath(linktext);
        let jump = sub.strip_prefix('#').filter(|s| !s.is_empty()).map(|h| Jump::Heading(h.to_string()));
        if let Some(target) = index::first_linkpath_dest(&self.vault, path, source) {
            self.open_path(&target, new_tab, jump);
            return;
        }
        if path.is_empty() {
            return;
        }
        if let Err(m) = paths::validate_name(paths::basename(path)) {
            self.notice(m);
            return;
        }
        let parent = if path.contains('/') {
            paths::normalize(paths::dirname(path))
        } else {
            self.vault.new_file_parent(&self.config.app.str("newFileLocation"), &self.config.app.str("newFileFolderPath"), Some(source))
        };
        let name = paths::basename(path);
        let name = name.strip_suffix(".md").unwrap_or(name);
        match self.vault.create_note(&parent, name, "") {
            Ok(p) => {
                self.index.sync(&self.vault);
                self.open_path(&p, new_tab, None);
                self.set_mode(Mode::Edit);
            }
            Err(e) => self.notice(format!("Could not create note: {e}")),
        }
    }

    pub fn new_note(&mut self, parent: Option<String>, new_tab: bool) {
        let parent = parent.unwrap_or_else(|| {
            let src = self.active_file();
            self.vault.new_file_parent(&self.config.app.str("newFileLocation"), &self.config.app.str("newFileFolderPath"), src.as_deref())
        });
        match self.vault.create_note(&parent, "Untitled", "") {
            Ok(p) => {
                self.index.sync(&self.vault);
                self.open_path(&p, new_tab, None);
                self.set_mode(Mode::Edit);
                // New notes start with the title selected for renaming.
                self.focus_title = true;
                self.explorer.reveal(&p);
            }
            Err(e) => self.notice(format!("Could not create note: {e}")),
        }
    }

    // ---- attachments -----------------------------------------------------

    /// Save an attachment for `note` (the setting decides the folder) and
    /// return its vault path.
    pub fn save_attachment(&mut self, name: &str, bytes: &[u8], note: Option<&str>) -> std::io::Result<String> {
        let folder = europium::vault::Vault::attachment_folder(&self.config.app.str("attachmentFolderPath"), note);
        let path = self.vault.attachment_path(&folder, name);
        self.vault.write_bytes(&path, bytes)?;
        self.index.sync(&self.vault);
        Ok(path)
    }

    /// A link to `target` (and a heading, block or page in it) from
    /// `source`, as the vault writes links.
    pub fn link_with(&self, target: &str, source: &str, subpath: &str, alias: Option<&str>) -> String {
        index::make_link(&self.vault, target, source, subpath, alias, self.link_format(), self.config.app.bool("useMarkdownLinks"))
    }

    /// The text that links `target` from `source`: an embed for attachments,
    /// a plain link for notes.
    pub fn attachment_link(&self, target: &str, source: &str) -> String {
        let md = self.config.app.bool("useMarkdownLinks");
        if paths::is_markdown(target) {
            index::make_link(&self.vault, target, source, "", None, self.link_format(), md)
        } else {
            index::make_embed(&self.vault, target, source, self.link_format(), md)
        }
    }

    /// Files dropped on the window: vault files are linked, outside files
    /// are copied in as attachments first. Links go to the cursor of the
    /// open note.
    fn handle_dropped_files(&mut self, ctx: &egui::Context, p: &theme::Palette) {
        let (hovered, dropped) = ctx.input(|i| (!i.raw.hovered_files.is_empty(), i.raw.dropped_files.clone()));
        if hovered {
            let screen = ctx.content_rect();
            let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("drop-overlay")));
            painter.rect_filled(screen.shrink(4.0), 8.0, p.accent.gamma_multiply(0.12));
            painter.rect_stroke(screen.shrink(4.0), 8.0, egui::Stroke::new(2.0, p.accent), egui::StrokeKind::Inside);
        }
        if dropped.is_empty() {
            return;
        }
        let note = self.active_note();
        let mut links = vec![];
        let mut failed = vec![];
        for f in dropped {
            let abs = f.path().to_path_buf();
            let target = match self.vault.rel(&abs) {
                Some(rel) if self.vault.is_file(&rel) => Ok(rel),
                _ if abs.is_dir() => Err(format!("{}: folders cannot be attached", abs.display())),
                _ => {
                    let name = abs.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "Attachment".into());
                    f.bytes().and_then(|b| self.save_attachment(&name, &b, note.as_deref()).map_err(|e| e.to_string()))
                }
            };
            match target {
                Ok(t) => links.push(t),
                Err(e) => failed.push(e),
            }
        }
        if !failed.is_empty() {
            self.notice(format!("Could not add: {}", failed.join("; ")));
        }
        if links.is_empty() {
            return;
        }
        match note {
            Some(n) => {
                let text = links.iter().map(|t| self.attachment_link(t, &n)).collect::<Vec<_>>().join("\n");
                self.set_mode(Mode::Edit);
                self.editor.insert = Some(text);
            }
            None => self.notice(format!("Added {} file{} to the vault.", links.len(), if links.len() == 1 { "" } else { "s" })),
        }
        ctx.request_repaint();
    }

    fn set_mode(&mut self, m: Mode) {
        if let View::Note { mode, .. } = self.tabs[self.active].view_mut() {
            *mode = m;
        }
    }

    // ---- file operations -------------------------------------------------

    /// Rename/move with the original's link-update behavior.
    pub fn rename(&mut self, from: &str, to: &str, update: Option<bool>) {
        let to = paths::normalize(to);
        if from == to {
            return;
        }
        self.save_all();
        let map = refactor::rename_map(&self.vault, from, &to);
        let count = refactor::incoming_link_count(&self.index, &map);
        let update = match update {
            Some(u) => u,
            // Only what the renamed file itself links to may need a change.
            None if count == 0 => true,
            None if self.config.app.bool("alwaysUpdateLinks") => true,
            None => {
                self.modal = Some(modals::Modal::UpdateLinks { from: from.to_string(), to, count });
                return;
            }
        };
        let format = self.link_format();
        match refactor::rename_with_links(&mut self.vault, &self.index, from, &to, update, format) {
            Ok(refactor::Updated { changed, failed }) => {
                // Move open buffers and views to the new paths.
                for (old, new) in &map {
                    if let Some(b) = self.buffers.remove(old) {
                        self.buffers.insert(new.clone(), b);
                    }
                }
                for p in &changed {
                    self.buffers.remove(p);
                }
                self.each_tab_mut(|t| {
                    for v in &mut t.history {
                        match v {
                            View::Note { path, .. } | View::Image(path) | View::Pdf(path) | View::Other(path) => {
                                if let Some(n) = map.get(path.as_str()) {
                                    *path = n.clone();
                                }
                            }
                            _ => {}
                        }
                    }
                });
                for r in &mut self.recent {
                    if let Some(n) = map.get(r.as_str()) {
                        *r = n.clone();
                    }
                }
                let files: std::collections::HashMap<String, String> = map.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
                if self.bookmark_tree.rename(&files, Some((from, to.as_str()))) {
                    self.save_bookmarks();
                }
                self.explorer.on_rename(from, &to);
                // Canvas cards point at files by path.
                let canvases: Vec<String> = self.vault.files().map(|e| e.path.clone()).filter(|p| p.ends_with(".canvas")).collect();
                for cp in canvases {
                    let Some(text) = self.buffer(&cp).map(|b| b.text.clone()) else { continue };
                    if !europium::canvas::Canvas::readable(&text) {
                        continue;
                    }
                    let mut c = europium::canvas::Canvas::parse(&text);
                    if c.rename_files(&files)
                        && let Some(b) = self.buffers.get_mut(&cp)
                    {
                        b.set_text(c.to_text());
                        self.save(&cp);
                    }
                }
                self.index.sync(&self.vault);
                if !changed.is_empty() {
                    let n = changed.len();
                    self.notice(format!("Updated links in {n} file{}.", if n == 1 { "" } else { "s" }));
                }
                if !failed.is_empty() {
                    self.notice(format!("Links could not be updated in: {}", failed.join(", ")));
                }
            }
            Err(e) => self.notice(e.to_string()),
        }
    }

    pub fn ask_delete(&mut self, path: &str) {
        if self.config.app.bool("promptDelete") {
            self.modal = Some(modals::Modal::ConfirmDelete { path: path.to_string(), dont_ask: false });
        } else {
            self.delete(path);
        }
    }

    pub fn delete(&mut self, path: &str) {
        let opt = self.trash_option();
        // Drop unsaved changes of deleted files rather than resurrecting them.
        let prefix = format!("{path}/");
        self.buffers.retain(|k, _| k != path && !k.starts_with(&prefix));
        match self.vault.delete(path, opt) {
            Ok(()) => {
                self.each_tab_mut(|t| {
                    for v in &mut t.history {
                        if v.path().is_some_and(|p| p == path || p.starts_with(&prefix)) {
                            *v = View::Empty;
                        }
                    }
                });
                self.recent.retain(|p| p != path && !p.starts_with(&prefix));
                self.index.sync(&self.vault);
            }
            Err(e) => {
                if opt == TrashOption::System {
                    self.notice(format!("Failed to move \"{}\" to system trash: {e}", paths::basename(path)));
                } else {
                    self.notice(format!("Failed to delete: {e}"));
                }
            }
        }
    }

    // ---- bookmarks (.obsidian/bookmarks.json, preserved round-trip) -------

    fn bookmarks_path(&self) -> PathBuf {
        self.vault.config_dir().join("bookmarks.json")
    }

    fn load_bookmarks(&mut self) {
        // A file that can't be read keeps what was there.
        let Ok(m) = europium::config::read_object(&self.bookmarks_path()) else { return };
        self.bookmark_tree = europium::bookmarks::Bookmarks::parse(&serde_json::Value::Object(m).to_string());
        self.bookmarks = self.bookmark_tree.file_paths();
    }

    pub fn save_bookmarks(&mut self) {
        self.bookmarks = self.bookmark_tree.file_paths();
        let items = serde_json::Value::Array(self.bookmark_tree.items.clone());
        let r = europium::config::edit_object(&self.bookmarks_path(), |m| {
            m.insert("items".into(), items);
        });
        if let Err(e) = r {
            self.notice(format!("Could not save bookmarks: {e}"));
        }
    }

    // ---- session (our own file; the original's workspace.json is left alone)

    fn session_path(&self) -> PathBuf {
        self.vault.config_dir().join("europium-workspace.json")
    }

    fn load_session(&mut self) {
        let read = |p: PathBuf| std::fs::read_to_string(p).ok().and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok());
        let v = match read(self.session_path()) {
            Some(v) => v,
            // The first time here: pick up where the vault was left.
            None => match read(self.vault.config_dir().join("workspace.json")) {
                Some(w) => europium::config::layout_from_workspace(&w),
                None => return,
            },
        };
        self.apply_layout(&v);
        self.auto_reveal = v["autoReveal"].as_bool().unwrap_or(false);
        pdf::load_session(self, &v["pdf"]);
        self.zoom_level = v["zoomLevel"].as_f64().unwrap_or(0.0).clamp(-2.5, 3.0) as f32;
        self.ribbon_hidden = v["ribbonHidden"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default();
        self.recent = v["lastOpenFiles"]
            .as_array()
            .map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).filter(|p| self.vault.is_file(p)).collect())
            .unwrap_or_default();
        if let Some(s) = v["sort"].as_str() {
            self.explorer.sort = europium::vault::SortOrder::from_key(s);
        }
        if let Some(m) = v["folds"].as_object() {
            self.editor.folds = m
                .iter()
                .filter(|(k, _)| self.vault.is_file(k))
                .map(|(k, a)| (k.clone(), a.as_array().map(|a| a.iter().filter_map(|x| x.as_u64().map(|n| n as usize)).collect()).unwrap_or_default()))
                .collect();
        }
        if let Some(a) = v["expanded"].as_array() {
            self.explorer.expanded = a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect();
        }
    }

    /// A tab's view from the session file.
    fn view_from_json(&self, t: &serde_json::Value) -> Option<View> {
        let p = t["path"].as_str()?;
        if p.is_empty() {
            return Some(View::Empty);
        }
        if p == "::graph" {
            return Some(View::Graph);
        }
        if p == "::local-graph" {
            let f = t["file"].as_str()?;
            return self.vault.is_file(f).then(|| View::LocalGraph(f.to_string()));
        }
        if p == "::web" {
            return Some(View::Web(t["url"].as_str().unwrap_or("about:blank").to_string()));
        }
        self.vault.is_file(p).then(|| {
            let mode = if t["mode"] == "preview" { Some(Mode::Read) } else { Some(Mode::Edit) };
            self.view_for(p, mode)
        })
    }

    /// A tab's view for the session file.
    fn view_json(&self, v: &View) -> serde_json::Value {
        match v {
            View::Note { path, mode } => serde_json::json!({
                "path": path, "mode": if *mode == Mode::Read { "preview" } else { "source" }
            }),
            View::Image(p) | View::Pdf(p) | View::Other(p) => serde_json::json!({"path": p}),
            View::Graph => serde_json::json!({"path": "::graph"}),
            View::LocalGraph(f) => serde_json::json!({"path": "::local-graph", "file": f}),
            View::Web(u) => serde_json::json!({"path": "::web", "url": u}),
            View::Empty => serde_json::json!({"path": ""}),
        }
    }

    /// A tab as saved in the layout: its view, and whether it is pinned.
    fn tab_json(&self, t: &Tab) -> serde_json::Value {
        let mut v = self.view_json(t.view());
        if t.pinned {
            v["pinned"] = serde_json::Value::Bool(true);
        }
        if matches!(t.view(), View::LocalGraph(_)) {
            if let Some(g) = self.local_graphs.get(&t.uid) {
                v["options"] = g.save_local();
            } else if let Some(o) = &t.saved {
                v["options"] = o.clone();
            }
        }
        v
    }

    fn tab_from_json(&self, v: &serde_json::Value) -> Option<Tab> {
        let mut t = Tab::new(self.view_from_json(v)?);
        t.pinned = v["pinned"].as_bool().unwrap_or(false);
        t.saved = Some(v["options"].clone()).filter(|o| o.is_object());
        Some(t)
    }

    /// Restore tabs, sidebars and their views from a saved layout.
    fn apply_layout(&mut self, v: &serde_json::Value) {
        let tabs: Vec<Tab> = v["tabs"].as_array().map(|a| a.iter().filter_map(|t| self.tab_from_json(t)).collect()).unwrap_or_default();
        if !tabs.is_empty() {
            self.tabs = tabs;
            self.active = v["active"].as_u64().unwrap_or(0).min(self.tabs.len() as u64 - 1) as usize;
        }
        self.stacked = v["stacked"].as_bool().unwrap_or(false);
        self.merge_groups();
        if v["groups"].is_object() {
            self.apply_groups(&v["groups"]);
        }
        self.apply_windows(&v["windows"]);
        self.left_open = v["left"].as_bool().unwrap_or(true);
        self.right_open = v["right"].as_bool().unwrap_or(false);
        self.left_size = v["leftWidth"].as_f64().map(|w| w as f32).unwrap_or(300.0).clamp(shell::DOCK_MIN, 1200.0);
        self.right_size = v["rightWidth"].as_f64().map(|w| w as f32).unwrap_or(300.0).clamp(shell::DOCK_MIN, 1200.0);
        self.right_view = match v["rightView"].as_str() {
            Some("outgoing") => RightView::Outgoing,
            Some("tags") => RightView::Tags,
            Some("properties") => RightView::Properties,
            Some("file-properties") => RightView::FileProperties,
            Some("outline") => RightView::Outline,
            Some("footnotes") => RightView::Footnotes,
            _ => RightView::Backlinks,
        };
        self.left_view = match v["leftView"].as_str() {
            Some("search") => LeftView::Search,
            Some("bookmarks") => LeftView::Bookmarks,
            _ => LeftView::Files,
        };
    }

    /// The current tabs, sidebars and their views.
    fn layout_json(&self) -> serde_json::Value {
        let tabs: Vec<serde_json::Value> = self.tabs.iter().map(|t| self.tab_json(t)).collect();
        serde_json::json!({
            "tabs": tabs,
            "active": self.active,
            "stacked": self.stacked,
            "groups": self.groups_json(),
            "windows": self.windows_json(),
            "left": self.left_open,
            "right": self.right_open,
            "leftWidth": self.left_size,
            "rightWidth": self.right_size,
            "leftView": match self.left_view { LeftView::Files => "files", LeftView::Search => "search", LeftView::Bookmarks => "bookmarks" },
            "rightView": match self.right_view {
                RightView::Backlinks => "backlinks",
                RightView::Outgoing => "outgoing",
                RightView::Tags => "tags",
                RightView::Properties => "properties",
                RightView::FileProperties => "file-properties",
                RightView::Outline => "outline",
                RightView::Footnotes => "footnotes",
            },
        })
    }

    pub fn save_session(&self) {
        let mut v = self.layout_json();
        let extra = serde_json::json!({
            "autoReveal": self.auto_reveal,
            "zoomLevel": self.zoom_level,
            "pdf": pdf::session_json(self),
            "ribbonHidden": self.ribbon_hidden,
            "lastOpenFiles": self.recent,
            "sort": self.explorer.sort.key(),
            "expanded": self.explorer.expanded.iter().collect::<Vec<_>>(),
            "folds": self.editor.folds.iter().filter(|(_, f)| !f.is_empty()).map(|(k, f)| (k.clone(), serde_json::json!(f))).collect::<serde_json::Map<_, _>>(),
        });
        if let (Some(o), serde_json::Value::Object(e)) = (v.as_object_mut(), extra) {
            o.extend(e);
        }
        if !self.vault.root.is_dir() {
            return;
        }
        let _ = std::fs::create_dir_all(self.vault.config_dir());
        let _ = std::fs::write(self.session_path(), serde_json::to_string_pretty(&v).unwrap_or_default());
    }

    // ---- workspace layouts (the Workspaces core plugin) ---------------------
    //
    // Same shape as the original's `workspaces.json` ({"workspaces": {name:
    // layout}, "active": name}), but in our own file: the original's holds its
    // own layout format, which it must keep being able to load.

    fn workspaces_path(&self) -> PathBuf {
        self.vault.config_dir().join("europium-workspaces.json")
    }

    /// Layouts saved by the original: those not saved (or removed) here.
    fn imported_layout(&self, name: &str) -> Option<serde_json::Value> {
        let l = self.plugin_settings("workspaces.json")["workspaces"].get(name)?.clone();
        l.is_object().then_some(l)
    }

    /// Saved layouts (name, last modified) and the active layout's name.
    pub fn workspaces(&self) -> (Vec<(String, Option<i64>)>, String) {
        let v: serde_json::Value = std::fs::read_to_string(self.workspaces_path()).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
        let mut all = v["workspaces"].as_object().cloned().unwrap_or_default();
        let theirs = self.plugin_settings("workspaces.json");
        for (k, l) in theirs["workspaces"].as_object().into_iter().flatten() {
            all.entry(k.clone()).or_insert_with(|| l.clone());
        }
        // (Removed ones are kept as null.)
        all.retain(|_, l| l.is_object());
        let list = Some(&all)
            .map(|m| m.iter().map(|(k, l)| (k.clone(), l["mtime"].as_str().and_then(|t| t.parse::<jiff::Timestamp>().ok()).map(|t| t.as_millisecond()))).collect())
            .unwrap_or_default();
        (list, v["active"].as_str().unwrap_or("").to_string())
    }

    fn edit_workspaces(&mut self, f: impl FnOnce(&mut serde_json::Map<String, serde_json::Value>, &mut String)) {
        let path = self.workspaces_path();
        let mut v: serde_json::Value = std::fs::read_to_string(&path).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_else(|| serde_json::json!({}));
        if !v.is_object() {
            v = serde_json::json!({});
        }
        let mut map = v["workspaces"].as_object().cloned().unwrap_or_default();
        let mut active = v["active"].as_str().unwrap_or("").to_string();
        f(&mut map, &mut active);
        v["workspaces"] = serde_json::Value::Object(map);
        v["active"] = serde_json::Value::String(active);
        let _ = std::fs::create_dir_all(self.vault.config_dir());
        if let Err(e) = std::fs::write(&path, serde_json::to_string_pretty(&v).unwrap_or_default()) {
            self.notice(format!("Could not save layouts: {e}"));
        }
    }

    /// Save the current layout as `name` and make it active.
    pub fn save_workspace(&mut self, name: &str) {
        let mut l = self.layout_json();
        l["mtime"] = serde_json::Value::String(jiff::Timestamp::now().to_string());
        self.edit_workspaces(|m, active| {
            m.insert(name.to_string(), l);
            *active = name.to_string();
        });
    }

    pub fn load_workspace(&mut self, name: &str) {
        let v: serde_json::Value = std::fs::read_to_string(self.workspaces_path()).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
        let l = match v["workspaces"].get(name) {
            Some(l) => l.clone(),
            None => match self.imported_layout(name) {
                Some(l) => europium::config::layout_from_workspace(&l),
                None => return,
            },
        };
        self.save_all();
        self.apply_layout(&l);
        self.editor.reset_for_new_view();
        self.gc_buffers();
        self.edit_workspaces(|_, active| *active = name.to_string());
    }

    pub fn delete_workspace(&mut self, name: &str) {
        let theirs = self.imported_layout(name).is_some();
        self.edit_workspaces(|m, _| {
            m.remove(name);
            if theirs {
                m.insert(name.to_string(), serde_json::Value::Null);
            }
        });
    }

    // ---- background work -------------------------------------------------

    fn tick(&mut self, ctx: &egui::Context) {
        if self.playing.as_ref().is_some_and(player::Playing::gone) {
            self.playing = None;
        }
        // Collapse bursts of file-system events.
        if let Some(rx) = &self.fs_rx {
            for c in rx.try_iter() {
                match c {
                    Changed::Files => self.fs_pending = Some(Instant::now()),
                    Changed::Config => self.config_pending = Some(Instant::now()),
                }
            }
        }
        if let Some(t) = self.config_pending {
            if t.elapsed() >= Duration::from_millis(300) {
                self.config_pending = None;
                self.on_config_change();
            } else {
                ctx.request_repaint_after(Duration::from_millis(320));
            }
        }
        if let Some(t) = self.fs_pending {
            if t.elapsed() >= Duration::from_millis(300) {
                self.fs_pending = None;
                self.on_external_change();
            } else {
                ctx.request_repaint_after(Duration::from_millis(320));
            }
        }
        let due: Vec<String> =
            self.buffers.iter().filter(|(_, b)| b.dirty_since.is_some_and(|t| t.elapsed() >= AUTOSAVE_DELAY)).map(|(k, _)| k.clone()).collect();
        for p in due {
            self.save(&p);
        }
        if self.buffers.values().any(|b| b.dirty_since.is_some()) {
            ctx.request_repaint_after(Duration::from_millis(500));
        }
        if let Some(t) = self.index_pending {
            if t.elapsed() >= Duration::from_millis(400) {
                self.index_pending = None;
                if let Some(p) = self.active_note()
                    && let Some(b) = self.buffers.get(&p)
                {
                    let text = b.text.clone();
                    self.index.update_note(&self.vault, &p, &text);
                }
            } else {
                ctx.request_repaint_after(Duration::from_millis(420));
            }
        }
        self.notices.retain(|n| n.until > Instant::now());
        if !self.notices.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
        self.history_tick();
    }

    /// CSS snippets in the snippets folder, by name, sorted.
    pub fn snippets(&self) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(self.vault.config_dir().join("snippets"))
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                let n = e.file_name().to_str()?.to_string();
                let stem = n.strip_suffix(".css")?;
                (!stem.starts_with('.') && e.path().is_file()).then(|| stem.to_string())
            })
            .collect();
        v.sort_by_key(|s| s.to_lowercase());
        v
    }

    pub fn snippet_enabled(&self, name: &str) -> bool {
        self.config.appearance.get("enabledCssSnippets").as_array().is_some_and(|a| a.iter().any(|x| x.as_str() == Some(name)))
    }

    /// Re-read the enabled snippets' CSS.
    pub fn reload_snippets(&mut self) {
        let dir = self.vault.config_dir().join("snippets");
        self.snippet_css = self.snippets().into_iter().filter(|n| self.snippet_enabled(n)).filter_map(|n| std::fs::read_to_string(dir.join(format!("{n}.css"))).ok()).collect::<Vec<_>>().join("\n");
    }

    /// Settings changed on disk: by another app, or by a sync tool.
    fn on_config_change(&mut self) {
        self.config.reload();
        self.commands = commands::with_overrides(&commands::load_hotkeys(&self.vault.config_dir()));
        self.backlinks_in_doc = self.plugin_settings("backlink.json")["backlinkInDocument"].as_bool().unwrap_or(false);
        self.load_bookmarks();
        self.reload_snippets();
    }

    /// Take in what another app wrote to an open file (`disk`): edits not
    /// saved yet are merged into it. True when the text shown changed.
    fn absorb(&mut self, path: &str, disk: String) -> bool {
        let Some(b) = self.buffers.get_mut(path) else { return false };
        if disk == b.saved {
            return false;
        }
        let base = std::mem::replace(&mut b.saved, disk);
        if b.text == b.saved {
            return false;
        }
        if b.text == base {
            b.text = b.saved.clone();
        } else if paths::is_markdown(path) {
            b.text = europium::merge::merge3(&base, &b.text, &b.saved);
            let msg = europium::i18n::trf("Another app changed “{{file}}”, so its changes and yours were combined.", &[("file", path)]);
            self.notice(msg);
        } else {
            // Not text to merge: the edits here win, and the other version
            // goes to the file's history.
            let other = b.saved.clone();
            self.snapshot(path, &other);
            return false;
        }
        if let Some(b) = self.buffers.get_mut(path) {
            b.version += 1;
        }
        self.editor.external_reload = true;
        true
    }

    fn on_external_change(&mut self) {
        self.reload_snippets();
        self.vault.rescan();
        self.index.sync(&self.vault);
        let mut gone = vec![];
        let mut fresh = vec![];
        for (p, b) in self.buffers.iter_mut() {
            match self.vault.get(p) {
                None => gone.push(p.clone()),
                Some(e) if e.mtime != b.disk_mtime => {
                    b.disk_mtime = e.mtime;
                    if let Ok(t) = self.vault.read(p) {
                        fresh.push((p.clone(), t));
                    }
                }
                _ => {}
            }
        }
        for p in gone {
            if self.buffers.get(&p).is_some_and(|b| !b.is_dirty()) {
                self.buffers.remove(&p);
            }
        }
        // Views whose file disappeared become empty tabs.
        let (vault, buffers) = (&self.vault, &self.buffers);
        let gone = |p: &str| !vault.is_file(p) && !buffers.contains_key(p);
        let mut fix = |t: &mut Tab| {
            for v in &mut t.history {
                if v.path().is_some_and(gone) {
                    *v = View::Empty;
                }
            }
        };
        self.tabs.iter_mut().for_each(&mut fix);
        for g in self.groups.parked.values_mut() {
            g.tabs.iter_mut().for_each(&mut fix);
        }
        for (p, t) in fresh {
            if self.absorb(&p, t) {
                self.snapshot_file(&p);
            }
        }
    }

    // ---- commands --------------------------------------------------------

    /// Whether a command's core plugin is enabled.
    pub fn command_enabled(&self, id: &str) -> bool {
        commands::plugin_of(id).is_none_or(|p| self.core_plugin(p))
    }

    pub fn run_command(&mut self, id: &'static str, ctx: &egui::Context) {
        if !self.command_enabled(id) {
            return;
        }
        self.recent_commands.retain(|c| *c != id);
        self.recent_commands.insert(0, id);
        self.recent_commands.truncate(8);
        let note = self.active_note();
        match id {
            "switcher:open" => self.modal = Some(modals::Modal::switcher()),
            "command-palette:open" => self.modal = Some(modals::Modal::palette()),
            "global-search:open" => {
                self.left_open = true;
                self.left_view = LeftView::Search;
                self.search.focus = true;
            }
            "file-explorer:new-file" => self.new_note(None, false),
            "file-explorer:new-file-in-new-pane" => self.new_note(None, true),
            "file-explorer:open" => {
                self.left_open = true;
                self.left_view = LeftView::Files;
            }
            "file-explorer:reveal-active-file" => {
                if let Some(p) = self.active_file() {
                    self.left_open = true;
                    self.left_view = LeftView::Files;
                    self.explorer.reveal(&p);
                }
            }
            "markdown:toggle-preview" => {
                if let View::Note { mode, path } = self.tabs[self.active].view_mut() {
                    *mode = if *mode == Mode::Edit { Mode::Read } else { Mode::Edit };
                    let p = path.clone();
                    self.save(&p);
                }
            }
            "editor:save-file" => {
                if let Some(p) = note {
                    self.save(&p);
                }
            }
            "workspace:close" => self.close_tab(self.active),
            "workspace:close-others" => self.close_others(),
            "canvas:new-file" => canvas::create(self, false),
            "bases:new-file" => bases::create(self),
            "bases:copy-table" => match self.active_file().filter(|f| f.ends_with(".base")).and_then(|f| bases::table_text(self, &f, '\t')) {
                Some(t) => ctx.copy_text(t),
                None => self.notice("Open a base to copy its table."),
            },
            "bases:add-item" => match self.active_file().filter(|f| f.ends_with(".base")) {
                Some(f) => bases::add_item(self, &f),
                None => self.notice("Open a base to add an item to it."),
            },
            "bases:add-view" => match self.active_file().filter(|f| f.ends_with(".base")) {
                Some(f) => bases::add_view(self, &f),
                None => self.notice("Open a base to add a view to it."),
            },
            "workspace:split-vertical" => self.split(true),
            "workspace:split-horizontal" => self.split(false),
            "workspace:close-tab-group" => self.close_group(),
            "workspace:close-others-tab-group" => self.close_others(),
            "editor:download-attachments" => match self.active_file().filter(|f| paths::is_markdown(f)) {
                Some(f) => downloads::start(self, &f, ctx),
                None => self.notice("Open a note to download its attachments."),
            },
            "canvas:export-as-image" | "canvas:convert-to-file" | "canvas:jump-to-group" => {
                let Some(f) = self.active_file().filter(|f| f.ends_with(".canvas")) else {
                    self.notice("Open a canvas first.");
                    return;
                };
                match id {
                    "canvas:export-as-image" => self.canvas_req = Some((f, canvas::Request::ExportPrompt)),
                    "canvas:convert-to-file" => self.canvas_req = Some((f, canvas::Request::ConvertPrompt)),
                    _ => {
                        let groups = self.buffer(&f).map(|b| canvas::groups_of(&b.text)).unwrap_or_default();
                        if groups.is_empty() {
                            self.notice("This canvas has no groups.");
                        } else {
                            self.modal = Some(modals::Modal::Pick { kind: modals::PickFor::CanvasGroup(f), items: groups, query: String::new(), selected: 0 });
                        }
                    }
                }
            }
            "bases:change-view" => match self.active_file().filter(|f| f.ends_with(".base")) {
                Some(f) => {
                    let views = self.buffer(&f).and_then(|b| europium::bases::Base::parse(&b.text).ok()).map(|b| b.views()).unwrap_or_default();
                    let items = views.iter().enumerate().map(|(i, v)| (i.to_string(), v.name.clone())).collect();
                    self.modal = Some(modals::Modal::Pick { kind: modals::PickFor::BaseView(f), items, query: String::new(), selected: 0 });
                }
                None => self.notice("Open a base to switch its view."),
            },
            "app:migrate-frontmatter" => self.modal = Some(modals::Modal::Migrate { done: None }),
            "app:toggle-offline" => {
                let on = !europium::net::offline();
                europium::net::set_offline(on);
                self.notice(europium::i18n::tr(if on { "Offline mode is on. Europium won\u{2019}t load anything from the web." } else { "Offline mode is off." }));
            }
            "app:show-debug-info" => self.modal = Some(modals::Modal::DebugInfo),
            "app:open-another-vault" => {
                let current = self.vault.root.clone();
                let mut vaults = europium::config::GlobalConfig::load().vaults;
                vaults.sort_by_key(|v| std::cmp::Reverse(v.ts));
                let items: Vec<(String, String)> = vaults
                    .into_iter()
                    .filter(|v| v.path != current && v.path.is_dir())
                    .map(|v| (v.path.display().to_string(), v.path.file_name().map_or_else(|| v.path.display().to_string(), |n| n.to_string_lossy().to_string())))
                    .collect();
                if items.is_empty() {
                    self.actions.push(Action::SwitchVault(PathBuf::new()));
                } else {
                    self.modal = Some(modals::Modal::Pick { kind: modals::PickFor::Vault, items, query: String::new(), selected: 0 });
                }
            }
            "app:open-file" => {
                if let Some(f) = rfd::FileDialog::new().set_title(europium::i18n::tr("Open file from outside the vault...")).pick_file() {
                    self.open_outside_file(&f);
                }
            }
            "workspace:show-trash" => {
                if self.trash_option() == TrashOption::Local {
                    let dir = self.vault.root.join(".trash");
                    let _ = std::fs::create_dir_all(&dir);
                    self.actions.push(Action::OpenExternal(paths::file_uri(&dir)));
                } else {
                    self.notice("Deleted files go to the system trash (see Files and links settings).");
                }
            }
            "app:show-tab-switcher" => self.modal = Some(modals::Modal::TabSwitcher { query: String::new(), selected: 1 }),
            "workspace:toggle-pin" => {
                let t = &mut self.tabs[self.active];
                t.pinned = !t.pinned;
            }
            "editor:focus-left" => self.focus_toward(-1.0, 0.0),
            "editor:focus-right" => self.focus_toward(1.0, 0.0),
            "editor:focus-top" => self.focus_toward(0.0, -1.0),
            "editor:focus-bottom" => self.focus_toward(0.0, 1.0),
            "workspace:close-all" => {
                self.save_all();
                self.merge_groups();
                // Pinned tabs stay.
                self.tabs.retain(|t| t.pinned);
                if self.tabs.is_empty() {
                    self.tabs.push(Tab::new(View::Empty));
                }
                self.active = 0;
                self.gc_buffers();
            }
            "properties:open" => self.show_right(RightView::Properties),
            "properties:open-local" => self.show_right(RightView::FileProperties),
            "app:open-help" => self.actions.push(Action::OpenExternal("https://github.com/d1scard/Europium#readme".into())),
            "workspace:new-tab" => {
                self.tabs.insert(self.active + 1, Tab::new(View::Empty));
                self.active += 1;
            }
            "workspace:next-tab" => self.active = (self.active + 1) % self.tabs.len(),
            "workspace:previous-tab" => self.active = (self.active + self.tabs.len() - 1) % self.tabs.len(),
            "workspace:goto-last-tab" => self.active = self.tabs.len() - 1,
            "workspace:edit-file-title" => {
                if self.active_file().is_some() {
                    self.focus_title = true;
                }
            }
            "app:go-back" => {
                let t = &mut self.tabs[self.active];
                if t.pos > 0 {
                    t.pos -= 1;
                    self.editor.reset_for_new_view();
                }
            }
            "app:go-forward" => {
                let t = &mut self.tabs[self.active];
                if t.pos + 1 < t.history.len() {
                    t.pos += 1;
                    self.editor.reset_for_new_view();
                }
            }
            "app:open-settings" => self.settings_open = true,
            "theme:toggle-light-dark" => {
                let system_dark = ctx.system_theme().map(|t| t == egui::Theme::Dark).unwrap_or(true);
                let dark = self.dark_override.unwrap_or_else(|| self.config.is_dark(system_dark));
                if self.config.appearance.str("theme") == "system" {
                    self.dark_override = Some(!dark);
                } else if let Err(e) = self.config.appearance.set("theme", serde_json::Value::String(if dark { "moonstone" } else { "obsidian" }.into())) {
                    self.notice(format!("Could not save settings: {e}"));
                }
            }
            "app:toggle-left-sidebar" => self.left_open = !self.left_open,
            "app:toggle-right-sidebar" => self.right_open = !self.right_open,
            "app:open-vault" => self.actions.push(Action::SwitchVault(PathBuf::new())),
            "app:delete-file" => {
                if let Some(p) = self.active_file() {
                    self.ask_delete(&p);
                }
            }
            "app:reload" => {
                self.buffers.clear();
                self.on_external_change();
            }
            "graph:open" => {
                if !self.tabs.iter().any(|t| *t.view() == View::Graph) {
                    self.tabs.insert(self.active + 1, Tab::new(View::Graph));
                    self.active += 1;
                } else {
                    self.active = self.tabs.iter().position(|t| *t.view() == View::Graph).unwrap_or(0);
                }
            }
            "workspace:toggle-stacked-tabs" => {
                self.stacked = !self.stacked;
                self.save_session();
            }
            "file-recovery:open" => {
                let path = note.clone().filter(|p| paths::is_markdown(p));
                self.modal = Some(modals::Modal::History(Box::new(history::Browser::new(self, path))));
            }
            "note-composer:merge-file" => {
                if let Some(p) = note.clone().filter(|p| paths::is_markdown(p)) {
                    self.save_all();
                    self.modal = Some(modals::Modal::compose_merge(&p));
                }
            }
            "editor:focus" => {
                let last = self.tabs_by_recency().into_iter().find(|(_, _, t)| matches!(t.view(), View::Note { .. })).map(|(_, _, t)| t.uid);
                if let Some(uid) = last {
                    self.focus_tab(uid);
                    if matches!(self.active_view(), View::Note { mode: Mode::Edit, .. }) {
                        self.editor.pending_command = Some("editor:focus");
                    }
                }
            }
            "graph:open-local" => {
                // Beside the note, which it then follows.
                if let Some(path) = note.clone() {
                    let from = self.tabs[self.active].uid;
                    self.split(true);
                    let tab = Tab::new(View::LocalGraph(path));
                    self.local_graphs.insert(tab.uid, graph::GraphState::following(from));
                    self.tabs[self.active] = tab;
                }
            }
            "graph:animate" => {
                if let Some(View::Graph) = self.tabs.get(self.active).map(|t| t.view()) {
                    self.graph.start_timelapse(ctx.input(|i| i.time));
                }
            }
            "backlink:open" => self.show_right(RightView::Backlinks),
            "outgoing-links:open" => self.show_right(RightView::Outgoing),
            "tag-pane:open" => self.show_right(RightView::Tags),
            "outline:open" => self.show_right(RightView::Outline),
            "footnotes:open" => self.show_right(RightView::Footnotes),
            "workspace:export-pdf" => {
                if let Some(p) = self.active_note() {
                    self.modal = Some(modals::Modal::ExportPdf { path: p, opts: export::Options::load(self) });
                }
            }
            "random-note" => self.open_random_note(),
            "webviewer:open" | "webviewer:search" => {
                self.open_web("about:blank", true);
                self.focus_address = true;
            }
            "webviewer:zoom-in" | "webviewer:zoom-out" | "webviewer:zoom-reset" | "webviewer:toggle-reader-mode" => {
                if self.active_web_url().is_some() {
                    let uid = self.tabs[self.active].uid;
                    match id {
                        "webviewer:toggle-reader-mode" => {
                            if !self.web.full.remove(&uid) {
                                self.web.full.insert(uid);
                            }
                        }
                        _ => {
                            let dir = match id {
                                "webviewer:zoom-in" => 1,
                                "webviewer:zoom-out" => -1,
                                _ => 0,
                            };
                            let z = web::step_zoom(self.web.zoom.get(&uid).copied().unwrap_or(1.0), dir);
                            self.web.zoom.insert(uid, z);
                        }
                    }
                }
            }
            "webviewer:open-history" => {
                let items: Vec<(String, String)> = self.web.history(&self.vault).iter().map(|v| (v.url.clone(), if v.title.is_empty() { v.url.clone() } else { v.title.clone() })).collect();
                if items.is_empty() {
                    self.notice("No pages in the web viewer history yet.");
                } else {
                    self.modal = Some(modals::Modal::Pick { kind: modals::PickFor::WebPage, items, query: String::new(), selected: 0 });
                }
            }
            "webviewer:focus-address-bar" => {
                if self.active_web_url().is_some() {
                    self.focus_address = true;
                }
            }
            "webviewer:reload" => {
                if let Some(u) = self.active_web_url() {
                    self.web.reload(&u);
                }
            }
            "webviewer:open-in-default-browser" => {
                if let Some(u) = self.active_web_url().filter(|u| u != "about:blank") {
                    ctx.open_url(egui::OpenUrl::new_tab(u));
                }
            }
            "webviewer:save-to-vault" => {
                if let Some(u) = self.active_web_url()
                    && let Some(path) = web::save_to_vault(self, &u)
                {
                    self.open_path(&path, true, None);
                }
            }
            "audio-recorder:start" if self.recorder.is_none() => self.start_recording(),
            "audio-recorder:stop" if self.recorder.is_some() => self.stop_recording(),
            "audio-recorder:toggle" => {
                if self.recorder.is_some() {
                    self.stop_recording();
                } else {
                    self.start_recording();
                }
            }
            "slides:start" => {
                if let Some(p) = self.active_note() {
                    self.start_slides(&p, ctx);
                }
            }
            "workspace:new-window" => self.open_window(vec![Tab::new(View::Empty)]),
            "workspace:open-in-new-window" => {
                let t = Tab::new(self.active_view().clone());
                self.open_window(vec![t]);
            }
            "workspace:move-to-new-window" => self.move_to_window(),
            "window:zoom-in" | "window:zoom-out" | "window:reset-zoom" => {
                self.zoom_level = match id {
                    "window:zoom-in" => (self.zoom_level + 0.5).min(3.0),
                    "window:zoom-out" => (self.zoom_level - 0.5).max(-2.5),
                    _ => 0.0,
                };
                self.save_session();
            }
            "workspace:close-window" => {
                let g = self.groups.focused;
                if self.groups.in_window(g) {
                    self.close_window(g);
                } else {
                    self.save_all();
                    ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Close);
                }
            }
            "window:toggle-always-on-top" => {
                self.always_on_top = !self.always_on_top;
                let level = if self.always_on_top { egui::WindowLevel::AlwaysOnTop } else { egui::WindowLevel::Normal };
                ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::WindowLevel(level));
            }
            "backlink:toggle-backlinks-in-document" => {
                self.backlinks_in_doc = !self.backlinks_in_doc;
                let on = self.backlinks_in_doc;
                self.set_plugin_setting("backlink.json", "backlinkInDocument", serde_json::Value::Bool(on));
            }
            "zk-prefixer" => {
                self.create_unique_note(None, "", true);
            }
            "theme:switch" => {
                let initial = self.config.appearance.str("cssTheme");
                self.modal = Some(modals::Modal::Theme { query: String::new(), selected: 0, initial });
            }
            "workspaces:open-modal" => self.modal = Some(modals::Modal::Workspaces { name: String::new(), focus: true }),
            "workspaces:load" | "workspaces:save-and-load" => {
                self.modal = Some(modals::Modal::LoadLayout { query: String::new(), selected: 0, save_first: id == "workspaces:save-and-load" })
            }
            "workspaces:save" => {
                let (list, active) = self.workspaces();
                if !active.is_empty() && list.iter().any(|(n, _)| *n == active) {
                    self.save_workspace(&active);
                    self.notice(format!("Successfully saved layout \u{201c}{active}\u{201d}"));
                } else {
                    self.modal = Some(modals::Modal::Workspaces { name: String::new(), focus: true });
                }
            }
            "workspace:undo-close-pane" => {
                if let Some((i, mut tab)) = self.reopen.pop() {
                    tab.uid = Tab::new(View::Empty).uid;
                    if self.tabs.len() == 1 && *self.tabs[0].view() == View::Empty {
                        self.tabs[0] = tab;
                        self.active = 0;
                    } else {
                        let i = i.min(self.tabs.len());
                        self.tabs.insert(i, tab);
                        self.active = i;
                    }
                    self.editor.reset_for_new_view();
                }
            }
            "file-explorer:new-file-in-current-tab" => self.new_note(None, false),
            "file-explorer:new-folder" => self.actions.push(Action::NewFolder { parent: String::new() }),
            "file-explorer:duplicate-file" => {
                if let Some(p) = self.active_file() {
                    self.duplicate(&p);
                }
            }
            "file-explorer:move-file" => {
                if let Some(p) = self.active_file() {
                    self.modal = Some(modals::Modal::MoveFile { path: p, query: String::new(), selected: 0 });
                }
            }
            "workspace:copy-path" => {
                if let Some(p) = self.active_file() {
                    ctx.copy_text(p);
                }
            }
            "workspace:copy-full-path" => {
                if let Some(p) = self.active_file() {
                    ctx.copy_text(self.vault.abs(&p).display().to_string());
                }
            }
            "workspace:copy-url" => {
                if let Some(p) = self.active_file() {
                    let file = if paths::is_markdown(&p) { p.trim_end_matches(".md").to_string() } else { p };
                    ctx.copy_text(format!("obsidian://open?vault={}&file={}", uri_component(&self.vault.name()), uri_component(&file)));
                }
            }
            "open-with-default-app:open" => {
                if let Some(p) = self.active_file() {
                    self.actions.push(Action::OpenInDefaultApp(p));
                }
            }
            "open-with-default-app:show" => {
                if let Some(p) = self.active_file() {
                    self.show_in_folder(&p);
                }
            }
            "backlink:open-backlinks" => self.show_right(RightView::Backlinks),
            "outgoing-links:open-for-current" => self.show_right(RightView::Outgoing),
            "outline:open-for-current" => self.show_right(RightView::Outline),
            "daily-notes:goto-prev" => self.goto_daily(-1),
            "daily-notes:goto-next" => self.goto_daily(1),
            "app:switch-vault" => self.actions.push(Action::SwitchVault(PathBuf::new())),
            "app:toggle-ribbon" => {
                let on = self.config.appearance.bool("showRibbon");
                let _ = self.config.appearance.set("showRibbon", serde_json::Value::Bool(!on));
            }
            "app:increase-font-size" | "app:decrease-font-size" => {
                let cur = self.config.appearance.num("baseFontSize");
                let cur = if (8.0..=40.0).contains(&cur) { cur } else { 16.0 };
                let d = if id == "app:increase-font-size" { 1.0 } else { -1.0 };
                let _ = self.config.appearance.set("baseFontSize", serde_json::json!((cur + d).clamp(10.0, 30.0)));
            }
            "app:toggle-default-new-pane-mode" => {
                let next = if self.config.app.str("defaultViewMode") == "preview" { "source" } else { "preview" };
                let _ = self.config.app.set("defaultViewMode", serde_json::Value::String(next.into()));
                self.notice(if next == "preview" { "New tabs open in reading view." } else { "New tabs open in editing view." });
            }
            "editor:toggle-source" | "editor:toggle-readable-line-length" | "editor:toggle-line-numbers" | "editor:toggle-spellcheck" => {
                let key = match id {
                    "editor:toggle-source" => "livePreview",
                    "editor:toggle-readable-line-length" => "readableLineLength",
                    "editor:toggle-line-numbers" => "showLineNumber",
                    _ => "spellcheck",
                };
                let on = self.config.app.bool(key);
                let _ = self.config.app.set(key, serde_json::Value::Bool(!on));
            }
            "bookmarks:bookmark-current-search" => {
                let q = self.search.query.trim().to_string();
                if q.is_empty() {
                    self.notice("There is no search to bookmark.");
                } else {
                    self.bookmark_dialog(europium::bookmarks::search_item(&q));
                }
            }
            "bookmarks:bookmark-all-tabs" => {
                let files: Vec<serde_json::Value> = self.tabs.iter().filter_map(|t| t.view().path().map(|p| europium::bookmarks::file_item(p, None))).collect();
                if !files.is_empty() {
                    let mut g = europium::bookmarks::group_item("");
                    g["items"] = serde_json::Value::Array(files);
                    self.modal = Some(modals::Modal::add_bookmark(g));
                }
            }
            "bookmarks:unbookmark-current-view" => {
                if let Some(p) = self.active_file()
                    && self.bookmarks.contains(&p)
                {
                    self.toggle_bookmark(&p);
                }
            }
            "bookmarks:open" => {
                self.left_open = true;
                self.left_view = LeftView::Bookmarks;
            }
            "bookmarks:bookmark-current-view" => {
                if let Some(p) = self.active_file() {
                    self.bookmark_dialog(europium::bookmarks::file_item(&p, None));
                }
            }
            "daily-notes" => self.open_daily_note(),
            "insert-template" => self.open_template_picker(),
            id if id.starts_with("workspace:goto-tab-") => {
                let n: usize = id.rsplit('-').next().and_then(|s| s.parse().ok()).unwrap_or(1);
                if n <= self.tabs.len() {
                    self.active = n - 1;
                }
            }
            "editor:fold-all" | "editor:unfold-all" if matches!(self.tabs[self.active].view(), View::Note { mode: Mode::Read, .. }) => {
                if let Some(p) = note.clone()
                    && let Some(text) = self.buffer(&p).map(|b| b.text.clone())
                {
                    let regions = europium::editing::fold_regions(&text, self.config.app.bool("foldHeading"), false);
                    let set = self.editor.folds.entry(p).or_default();
                    let cmd = if id == "editor:fold-all" { europium::editing::FoldCmd::All } else { europium::editing::FoldCmd::None };
                    europium::editing::fold_command(cmd, &regions, set, &text, 0);
                }
            }
            "editor:open-search" if matches!(self.active_view(), View::Pdf(_)) => self.pdf_find = true,
            _ if self.commands.iter().any(|c| c.id == id && c.editor) && note.is_some() => {
                self.editor.pending_command = Some(id);
                // Editor commands need the editor visible.
                self.set_mode(Mode::Edit);
            }
            _ => {}
        }
        ctx.request_repaint();
    }

    fn show_right(&mut self, v: RightView) {
        self.right_open = true;
        self.right_view = v;
    }

    /// Add `item`, or edit the existing bookmark with the same target.
    pub fn bookmark_dialog(&mut self, item: serde_json::Value) {
        use europium::bookmarks::kind;
        let same = |v: &serde_json::Value| kind(v) == kind(&item) && kind(v) != "group" && v["path"] == item["path"] && v["subpath"] == item["subpath"] && v["query"] == item["query"] && v["url"] == item["url"];
        self.modal = match self.bookmark_tree.find(same) {
            Some(loc) => modals::Modal::edit_bookmark(self, &loc),
            None => Some(modals::Modal::add_bookmark(item)),
        };
    }

    pub fn toggle_bookmark(&mut self, path: &str) {
        self.bookmark_tree.toggle_file(path);
        self.save_bookmarks();
    }

    /// "Make a copy": the file next to itself, opened.
    fn duplicate(&mut self, p: &str) {
        let ext = paths::extension(p).to_string();
        let base = paths::join(paths::dirname(p), paths::stem(p));
        let dest = self.vault.available_path(&base, &ext);
        match std::fs::read(self.vault.abs(p)).and_then(|b| self.vault.write_bytes(&dest, &b)) {
            Ok(()) => {
                self.index.sync(&self.vault);
                self.open_path(&dest, false, None);
                self.explorer.reveal(&dest);
            }
            Err(e) => self.notice(format!("Could not copy the file: {e}")),
        }
    }

    /// "Show in system explorer": the folder holding `p` (or `p` itself,
    /// for a folder).
    fn show_in_folder(&mut self, p: &str) {
        let dir = if self.vault.abs(p).is_dir() { self.vault.abs(p) } else { self.vault.abs(paths::dirname(p)) };
        if cfg!(test) {
            return;
        }
        if let Err(e) = open_with_system(&dir) {
            self.notice(format!("Could not open the folder: {e}"));
        }
    }

    /// A file picked from outside the vault: opened when it is inside it,
    /// copied in (and opened) when not.
    fn open_outside_file(&mut self, f: &Path) {
        if let Some(rel) = self.vault.rel(f) {
            self.index.sync(&self.vault);
            self.open_path(&rel, true, None);
            return;
        }
        let Ok(bytes) = std::fs::read(f) else {
            self.notice(format!("Could not read {}", f.display()));
            return;
        };
        let name = f.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "Imported".into());
        let (stem, ext) = name.rsplit_once('.').unwrap_or((name.as_str(), "md"));
        let dest = self.vault.available_path(stem, ext);
        match self.vault.write_bytes(&dest, &bytes) {
            Ok(()) => {
                self.index.sync(&self.vault);
                self.notice(format!("Copied \"{name}\" into the vault."));
                self.open_path(&dest, true, None);
            }
            Err(e) => self.notice(format!("Could not copy \"{name}\": {e}")),
        }
    }

    /// Rename the heading at `offset` of `path` from `old` to `new`, and
    /// every link to it.
    fn rename_heading(&mut self, path: &str, offset: usize, old: &str, new: &str) {
        let new = new.trim();
        if new.is_empty() || new == old {
            return;
        }
        if new.contains(['#', '|', '[', ']', '^']) {
            self.notice("Headings cannot contain # | [ ] ^");
            return;
        }
        let Some(b) = self.buffer(path) else { return };
        let text = b.text.clone();
        let line_end = text[offset.min(text.len())..].find('\n').map_or(text.len(), |i| offset + i);
        let Some(at) = text.get(offset..line_end).and_then(|l| l.rfind(old)) else { return };
        let mut t = text.clone();
        t.replace_range(offset + at..offset + at + old.len(), new);
        b.set_text(t);
        self.save(path);
        let edits = europium::refactor::heading_link_edits(&self.index, path, old, new);
        let n = edits.len();
        for (p, t) in edits {
            if let Some(b) = self.buffer(&p) {
                b.set_text(t);
            }
            self.save(&p);
        }
        if n > 0 {
            self.notice(format!("Updated links in {n} {}.", if n == 1 { "file" } else { "files" }));
        }
    }

    /// Close every tab of the group but the active one and the pinned ones.
    fn close_others(&mut self) {
        self.save_all();
        let uid = self.tabs[self.active].uid;
        self.tabs.retain(|t| t.uid == uid || t.pinned);
        self.active = self.tabs.iter().position(|t| t.uid == uid).unwrap_or(0);
        self.gc_buffers();
    }

    fn close_tab(&mut self, i: usize) {
        if i >= self.tabs.len() || self.tabs[i].pinned {
            return;
        }
        if let Some(p) = self.tabs[i].view().path().map(str::to_string) {
            self.save(&p);
        }
        // The tab header shrinks away (see `shell::tab_closed`).
        if self.tabs.len() > 1 {
            self.closed_tabs.push((i, self.tabs[i].view().title()));
        }
        if *self.tabs[i].view() != View::Empty {
            self.reopen.push((i, self.tabs[i].clone()));
            if self.reopen.len() > 20 {
                self.reopen.remove(0);
            }
        }
        self.tabs.remove(i);
        if self.tabs.is_empty() {
            // The last tab of a split or a window takes its group with it.
            if self.groups.can_close_focused() {
                self.close_group();
                return;
            }
            self.tabs.push(Tab::new(View::Empty));
        }
        if self.active >= i && self.active > 0 {
            self.active -= 1;
        }
        self.active = self.active.min(self.tabs.len() - 1);
        self.editor.reset_for_new_view();
        self.gc_buffers();
    }

    // ---- daily notes & templates (core plugin settings files) ------------

    pub fn plugin_settings(&self, name: &str) -> serde_json::Value {
        europium::config::read_object(&self.vault.config_dir().join(name)).map_or(serde_json::Value::Null, serde_json::Value::Object)
    }

    /// Set one key in a core plugin's settings file, keeping the others.
    pub fn set_plugin_setting(&mut self, file: &str, key: &str, v: serde_json::Value) {
        let r = europium::config::edit_object(&self.vault.config_dir().join(file), |m| {
            m.insert(key.to_string(), v);
        });
        if let Err(e) = r {
            self.notice(format!("Could not save settings: {e}"));
        }
    }

    /// A window of its own showing `path` (or an empty tab for "").
    pub fn open_in_new_window(&mut self, path: &str) {
        let view = if path.is_empty() { View::Empty } else { self.view_for(path, None) };
        self.open_window(vec![Tab::new(view)]);
    }

    fn start_recording(&mut self) {
        match europium::recorder::Recorder::start() {
            Ok(r) => self.recorder = Some(r),
            Err(e) => self.notice(e),
        }
    }

    /// Save the recording as "Recording <time>.wav" in the attachment
    /// folder; embed it at the cursor of the open note, or else open it.
    fn stop_recording(&mut self) {
        let Some(r) = self.recorder.take() else { return };
        let bytes = r.stop();
        self.save_recording(&bytes);
    }

    pub fn save_recording(&mut self, bytes: &[u8]) {
        let name = format!("Recording {}.wav", format_moment(&jiff::ZonedDateTime::now(), "YYYYMMDDHHmmss"));
        let note = self.active_note();
        match self.save_attachment(&name, bytes, note.as_deref()) {
            Ok(path) => match note.filter(|_| matches!(self.tabs.get(self.active).map(|t| t.view()), Some(View::Note { mode: Mode::Edit, .. }))) {
                Some(n) => self.editor.insert = Some(format!("\n{}\n", self.attachment_link(&path, &n))),
                None => self.open_path(&path, false, None),
            },
            Err(e) => self.notice(format!("Could not save the recording: {e}")),
        }
    }

    /// Web viewer: show `url` in a new tab, or in the current one.
    pub fn open_web(&mut self, url: &str, new_tab: bool) {
        let v = View::Web(url.to_string());
        if new_tab && !matches!(self.tabs[self.active].view(), View::Empty) {
            self.tabs.insert(self.active + 1, Tab::new(v));
            self.active += 1;
        } else {
            self.tabs[self.active].navigate(v);
        }
    }

    /// The address bar's search engine URL, with `%s` for the query.
    pub fn search_engine_url(&self) -> String {
        let s = self.plugin_settings("webviewer.json");
        let key = s["searchEngine"].as_str().unwrap_or("duckduckgo");
        if key == "custom"
            && let Some(c) = s["customSearchEngine"].as_str().filter(|c| c.contains("%s")) {
                return c.to_string();
            }
        web::ENGINES.iter().find(|e| e.0 == key && !e.2.is_empty()).unwrap_or(&web::ENGINES[0]).2.to_string()
    }

    fn active_web_url(&self) -> Option<String> {
        match self.tabs.get(self.active)?.view() {
            View::Web(u) => Some(u.clone()),
            _ => None,
        }
    }

    /// Slides: present a note from its first slide.
    pub fn start_slides(&mut self, path: &str, ctx: &egui::Context) {
        self.save_all();
        ctx.memory_mut(|m| {
            if let Some(f) = m.focused() {
                m.surrender_focus(f);
            }
        });
        self.slides = Some(slides::SlideShow { path: path.to_string(), index: 0 });
    }

    fn open_random_note(&mut self) {
        use std::hash::{BuildHasher, Hasher};
        let files: Vec<String> = self.vault.markdown_files().map(|e| e.path.clone()).collect();
        if files.is_empty() {
            return;
        }
        let mut h = std::collections::hash_map::RandomState::new().build_hasher();
        h.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0));
        let pick = files[h.finish() as usize % files.len()].clone();
        self.open_path(&pick, false, None);
    }

    /// A unique note name from the Unique note creator's prefix format.
    pub fn unique_name(&mut self, name: &str) -> Option<String> {
        let s = self.plugin_settings("zk-prefixer.json");
        let fmt = s["format"].as_str().filter(|f| !f.is_empty()).unwrap_or("YYYYMMDDHHmm").to_string();
        let names: Vec<String> = self.vault.entries().map(|e| paths::basename(&e.path).to_string()).collect();
        let r = unique_name(&fmt, name, &jiff::ZonedDateTime::now(), |c| names.iter().any(|n| n.starts_with(c)));
        if r.is_none() {
            self.notice(format!("No name is left for a unique note in the format “{fmt}”"));
        }
        r
    }

    /// "Create new unique note" (also `obsidian://unique`).
    pub fn create_unique_note(&mut self, name: Option<&str>, content: &str, open: bool) -> Option<String> {
        let s = self.plugin_settings("zk-prefixer.json");
        let base = self.unique_name(name.unwrap_or(""))?;
        let folder = match s["folder"].as_str().map(paths::normalize).filter(|f| !f.is_empty()) {
            Some(f) if self.vault.is_folder(&f) => f,
            Some(f) => {
                self.notice(format!("No unique note was made: the folder “{f}” is missing."));
                return None;
            }
            None => self.vault.new_file_parent(&self.config.app.str("newFileLocation"), &self.config.app.str("newFileFolderPath"), None),
        };
        let mut body = content.to_string();
        if body.is_empty()
            && let Some(t) = s["template"].as_str().map(paths::normalize).filter(|t| !t.is_empty())
        {
            let tp = if paths::extension(&t).is_empty() { format!("{t}.md") } else { t };
            match self.vault.read(&tp) {
                Ok(raw) => body = apply_template_vars(&raw, &base, &jiff::ZonedDateTime::now()),
                Err(_) => {
                    self.notice(format!("No unique note was made: the template “{tp}” is missing."));
                    return None;
                }
            }
        }
        let path = paths::join(&folder, &format!("{base}.md"));
        match self.vault.create(&path, &body) {
            Ok(()) => {
                self.index.sync(&self.vault);
                if open {
                    self.open_path(&path, false, None);
                    self.set_mode(Mode::Edit);
                }
                Some(path)
            }
            Err(e) => {
                self.notice(format!("Could not create note: {e}"));
                None
            }
        }
    }

    /// Open the daily note before (`-1`) or after (`1`) the current one
    /// (or today, when the current note is not a daily note).
    fn goto_daily(&mut self, dir: i32) {
        let s = self.plugin_settings("daily-notes.json");
        let format = s["format"].as_str().filter(|f| !f.is_empty()).unwrap_or("YYYY-MM-DD").to_string();
        let folder = paths::normalize(s["folder"].as_str().unwrap_or(""));
        let inside = if folder.is_empty() { String::new() } else { format!("{folder}/") };
        let mut days: Vec<(i64, String)> = self
            .vault
            .markdown_files()
            .filter_map(|e| {
                let name = e.path.strip_prefix(&inside)?.strip_suffix(".md")?;
                europium::moment::parse(name, &format).map(|d| (d.timestamp().as_second(), e.path.clone()))
            })
            .collect();
        days.sort();
        let cur = self
            .active_note()
            .and_then(|p| days.iter().find(|(_, q)| *q == p).map(|(d, _)| *d))
            .unwrap_or_else(|| jiff::ZonedDateTime::now().start_of_day().map(|d| d.timestamp().as_second()).unwrap_or(0));
        let target = if dir < 0 { days.iter().rev().find(|(d, _)| *d < cur) } else { days.iter().find(|(d, _)| *d > cur) };
        match target {
            Some((_, p)) => {
                let p = p.clone();
                self.open_path(&p, false, None);
            }
            None => self.notice(if dir < 0 { "This is your first daily note." } else { "This is your latest daily note." }),
        }
    }

    fn open_daily_note(&mut self) {
        let s = self.plugin_settings("daily-notes.json");
        let format = s["format"].as_str().filter(|f| !f.is_empty()).unwrap_or("YYYY-MM-DD").to_string();
        let now = jiff::ZonedDateTime::now();
        let name = format_moment(&now, &format).trim().to_string();
        let folder = match s["folder"].as_str().filter(|f| !f.is_empty()) {
            Some(f) if self.vault.is_folder(&paths::normalize(f)) => paths::normalize(f),
            Some(f) => return self.notice(trf("No daily note was made: the folder “{{folderOption}}” is missing.", &[("folderOption", f)])),
            None => self.vault.new_file_parent(&self.config.app.str("newFileLocation"), &self.config.app.str("newFileFolderPath"), None),
        };
        let path = paths::join(&folder, &format!("{name}.md"));
        let there = self.vault.markdown_files().find(|e| e.path.to_lowercase() == path.to_lowercase()).map(|e| e.path.clone());
        if let Some(path) = there {
            self.open_path(&path, false, None);
            return;
        }
        let mut content = String::new();
        if let Some(t) = s["template"].as_str().filter(|t| !t.is_empty()) {
            let mut tp = paths::normalize(t);
            if !tp.ends_with(".md") {
                tp.push_str(".md");
            }
            match self.vault.read(&tp) {
                Ok(raw) => content = apply_template_vars(&raw, &name, &now),
                Err(_) => return self.notice(trf("No daily note was made: the template “{{template}}” is missing.", &[("template", &tp)])),
            }
        }
        match self.vault.create(&path, &content) {
            Ok(()) => {
                self.index.sync(&self.vault);
                self.open_path(&path, false, None);
                self.set_mode(Mode::Edit);
            }
            Err(e) => self.notice(format!("Could not create daily note: {e}")),
        }
    }

    /// The link to the daily note of a day.
    pub fn daily_link(&self, day: &jiff::ZonedDateTime) -> String {
        let s = self.plugin_settings("daily-notes.json");
        let format = s["format"].as_str().filter(|f| !f.is_empty()).unwrap_or("YYYY-MM-DD");
        let name = format_moment(day, format).trim().to_string();
        match s["folder"].as_str().filter(|f| !f.is_empty()) {
            Some(f) => paths::join(&paths::normalize(f), &name),
            None => name,
        }
    }

    pub fn template_folder(&self) -> Option<String> {
        let s = self.plugin_settings("templates.json");
        s["folder"].as_str().map(paths::normalize).filter(|f| !f.is_empty() && self.vault.is_folder(f))
    }

    fn open_template_picker(&mut self) {
        match self.template_folder() {
            Some(_) => self.modal = Some(modals::Modal::templates()),
            None => self.notice("Template folder is not set or does not exist. Set it in .obsidian/templates.json."),
        }
    }

    // ---- frame -----------------------------------------------------------

    fn process_actions(&mut self, ctx: &egui::Context) -> Option<PathBuf> {
        let mut switch = None;
        while !self.actions.is_empty() {
            let actions = std::mem::take(&mut self.actions);
            for a in actions {
                match a {
                    Action::Open { path, new_tab, jump } => self.open_path(&path, new_tab, jump),
                    Action::OpenLink { linktext, source, new_tab } => self.open_linktext(&linktext, &source, new_tab),
                    Action::OpenExternal(url) => {
                        let web = (url.starts_with("http://") || url.starts_with("https://"))
                            && self.core_plugin("webviewer")
                            && self.plugin_settings("webviewer.json")["openExternalURLs"].as_bool().unwrap_or(true);
                        if web {
                            self.open_web(&url, true);
                        } else if let Some(p) = url.strip_prefix("file://").filter(|_| cfg!(windows)) {
                            if let Err(e) = open_with_system(&windows_path(p)) {
                                self.notice(format!("Could not open file: {e}"));
                            }
                        } else {
                            ctx.open_url(egui::OpenUrl::new_tab(url));
                        }
                    }
                    Action::OpenWeb { url, new_tab } => self.open_web(&url, new_tab),
                    Action::NewNote { parent, new_tab } => self.new_note(parent, new_tab),
                    Action::NewFolder { parent } => {
                        let p = self.vault.available_path(&paths::join(&parent, "Untitled"), "");
                        match self.vault.create_folder(&p) {
                            Ok(()) => {
                                self.explorer.reveal(&p);
                                self.explorer.start_rename(&p);
                            }
                            Err(e) => self.notice(e.to_string()),
                        }
                    }
                    Action::NewFolderWith { parent, items } => {
                        let p = self.vault.available_path(&paths::join(&parent, "Untitled"), "");
                        match self.vault.create_folder(&p) {
                            Ok(()) => {
                                for from in items {
                                    // A folder cannot move into itself.
                                    if p.starts_with(&format!("{from}/")) {
                                        continue;
                                    }
                                    let to = paths::join(&p, paths::basename(&from));
                                    self.rename(&from, &to, None);
                                }
                                self.explorer.reveal(&p);
                                self.explorer.start_rename(&p);
                            }
                            Err(e) => self.notice(e.to_string()),
                        }
                    }
                    Action::MoveMany { from, to_folder } => {
                        for f in from {
                            let to = paths::join(&to_folder, paths::basename(&f));
                            if to != f && !to_folder.starts_with(&format!("{f}/")) && to_folder != f {
                                self.rename(&f, &to, None);
                            }
                        }
                    }
                    Action::AskDeleteMany(list) => self.pending_deletes.extend(list),
                    Action::OpenFolder(dir) => {
                        if let Err(e) = open_with_system(&dir) {
                            self.notice(format!("Could not open the folder: {e}"));
                        }
                    }
                    Action::Merge { from, into, prepend } => self.merge_file(&from, into, prepend),
                    Action::Extract { source, range, into, prepend } => self.extract_to(&source, range, into, prepend),
                    Action::Rename { from, to } => self.rename(&from, &to, None),
                    Action::OpenRight(p) => {
                        self.split(true);
                        self.open_path(&p, false, None);
                    }
                    Action::OpenInTab { uid, linktext } => {
                        let found = self.focus_tab(uid);
                        self.open_linktext(&linktext, "", !found);
                    }
                    Action::OpenPopout(p) => {
                        let v = self.view_for(&p, None);
                        self.open_window(vec![Tab::new(v)]);
                    }
                    Action::Duplicate(p) => self.duplicate(&p),
                    Action::MoveDialog(p) => self.modal = Some(modals::Modal::MoveFile { path: p, query: String::new(), selected: 0 }),
                    Action::ShowInFolder(p) => self.show_in_folder(&p),
                    Action::NewCanvasIn(f) => canvas::create_in(self, Some(&f), false),
                    Action::NewBaseIn(f) => bases::create_in(self, Some(&f)),
                    Action::OpenLinkRight { linktext, source } => {
                        self.split(true);
                        self.open_linktext(&linktext, &source, false);
                    }
                    Action::RenameHeading { path, offset, old, new } => self.rename_heading(&path, offset, &old, &new),
                    Action::AskDelete(p) => self.ask_delete(&p),
                    Action::Delete(p) => self.delete(&p),
                    Action::Move { from, to_folder } => {
                        let to = paths::join(&to_folder, paths::basename(&from));
                        if to != from {
                            self.rename(&from, &to, None);
                        }
                    }
                    Action::Command(id) => self.run_command(id, ctx),
                    Action::Search(q) => {
                        self.left_open = true;
                        self.left_view = LeftView::Search;
                        self.search.query = q;
                        self.search.dirty = true;
                    }
                    Action::SetMode(m) => self.set_mode(m),
                    Action::ToggleTask { path, offset } => {
                        if let Some(b) = self.buffer(&path)
                            && let Some(t) = europium::editing::toggle_task_at(&b.text, offset)
                        {
                            b.set_text(t);
                            self.save(&path);
                        }
                    }
                    Action::RevealInExplorer(p) => {
                        self.left_open = true;
                        self.left_view = LeftView::Files;
                        self.explorer.reveal(&p);
                    }
                    Action::ToggleBookmark(p) => self.toggle_bookmark(&p),
                    Action::BookmarkDialog(item) => self.bookmark_dialog(item),
                    Action::CopyText(t) => ctx.copy_text(t),
                    Action::OpenInDefaultApp(p) => {
                        let abs = self.vault.abs(&p);
                        if let Err(e) = open_with_system(&abs) {
                            self.notice(format!("Could not open file: {e}"));
                        }
                    }
                    Action::SwitchVault(p) => switch = Some(p),
                    Action::OpenInNewWindow(p) => self.open_in_new_window(&p),
                    Action::StartSlides(p) => self.start_slides(&p, ctx),
                    Action::CloseTab(i) => self.close_tab(i),
                    Action::MoveTab { from, to } => self.move_tab(from, to),
                }
            }
        }
        // Deletions asked for together are confirmed one at a time.
        while self.modal.is_none()
            && let Some(p) = self.pending_deletes.pop_front()
        {
            if self.vault.is_file(&p) || self.vault.is_folder(&p) {
                self.ask_delete(&p);
            }
        }
        switch
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        // Settings in its own window leaves the main window usable.
        let settings_modal = self.settings_open && !(self.config.app.bool("settingsPopoutWindow") && !ctx.embed_viewports());
        if self.modal.is_some() || settings_modal || self.slides.is_some() {
            return;
        }
        // Quick font size adjustment: Ctrl + scroll / pinch.
        if self.config.appearance.bool("baseFontSizeAction") {
            let zd = ctx.input(|i| i.zoom_delta());
            if (zd - 1.0).abs() > 1e-3 {
                let cur = self.config.appearance.num("baseFontSize");
                let next = (cur + if zd > 1.0 { 1.0 } else { -1.0 }).clamp(10.0, 30.0);
                if next != cur {
                    let _ = self.config.appearance.set("baseFontSize", serde_json::json!(next as i64));
                }
            }
        }
        let mut fired: Option<&'static str> = None;
        let keys: Vec<(&'static str, &egui::KeyboardShortcut)> = self.commands.iter().flat_map(|c| c.keys.iter().map(move |k| (c.id, k))).collect();
        ctx.input_mut(|i| {
            i.events.retain(|e| {
                let egui::Event::Key { key, pressed: true, modifiers, .. } = e else { return true };
                let hit = keys.iter().find(|(id, k)| fired.is_none_or(|f| f == *id) && k.logical_key == *key && exact_modifiers(*key, *modifiers, k.modifiers));
                if let Some((id, _)) = hit {
                    fired = Some(*id);
                }
                hit.is_none()
            });
        });
        if let Some(id) = fired {
            self.run_command(id, ctx);
        }
    }

    /// Apply an `obsidian://` request to this vault.
    pub fn handle_uri(&mut self, req: &UriRequest) {
        match req.action.as_str() {
            "open" => {
                let new_tab = matches!(req.get("paneType"), Some("tab" | "split" | "window")) || req.get("newpane").is_some_and(|v| v == "true");
                if let Some(abs) = req.get("path") {
                    if let Some(rel) = self.vault.rel(Path::new(abs)) {
                        self.open_path(&rel, new_tab, None);
                    }
                } else if let Some(f) = req.get("file") {
                    let (p, sub) = links::split_subpath(f);
                    let lt = format!("{p}{sub}");
                    if index::first_linkpath_dest(&self.vault, p, "").is_some() {
                        self.open_linktext(&lt, "", new_tab);
                    } else {
                        self.notice(format!("File not found: {f}"));
                    }
                }
            }
            "new" => {
                let mut content = req.get("content").unwrap_or("").to_string();
                if req.get("clipboard").is_some()
                    && let Some(c) = arboard::Clipboard::new().ok().and_then(|mut c| c.get_text().ok())
                {
                    content = c;
                }
                let base = req.get("file").map(paths::normalize).or_else(|| {
                    req.get("name").map(|n| {
                        let parent = self.vault.new_file_parent(&self.config.app.str("newFileLocation"), &self.config.app.str("newFileFolderPath"), None);
                        paths::join(&parent, n)
                    })
                });
                let base = base.unwrap_or_else(|| "Untitled".into());
                let base = base.strip_suffix(".md").unwrap_or(&base).to_string();
                let path =
                    if req.get("overwrite").is_some() || req.get("append").is_some() { format!("{base}.md") } else { self.vault.available_path(&base, "md") };
                let res = if req.get("append").is_some() && self.vault.is_file(&path) {
                    self.vault.read(&path).and_then(|old| {
                        let sep = if old.is_empty() || old.ends_with('\n') { "" } else { "\n" };
                        self.vault.write(&path, &format!("{old}{sep}{content}"))
                    })
                } else if self.vault.is_file(&path) {
                    self.vault.write(&path, &content)
                } else {
                    self.vault.create(&path, &content)
                };
                self.buffers.remove(&path);
                match res {
                    Ok(()) => {
                        self.index.sync(&self.vault);
                        if req.get("silent").is_none() {
                            self.open_path(&path, false, None);
                        }
                    }
                    Err(e) => self.notice(format!("Could not create note: {e}")),
                }
            }
            "search" => {
                self.left_open = true;
                self.left_view = LeftView::Search;
                self.search.query = req.get("query").unwrap_or("").to_string();
                self.search.dirty = true;
            }
            "daily" => self.open_daily_note(),
            "unique" => {
                let content = req.get("content").unwrap_or("").replace("\\n", "\n").replace("\\t", "\t");
                let open = req.get("silent").is_none();
                self.create_unique_note(req.get("name"), &content, open);
            }
            "choose-vault" => self.actions.push(Action::SwitchVault(PathBuf::new())),
            other => self.notice(format!("Unsupported URI action: {other}")),
        }
    }
}

pub use europium::moment::format as format_moment;

/// Template variables: `{{title}}`, `{{date}}`, `{{time}}` and the
/// `{{date:FORMAT}}` / `{{time:FORMAT}}` forms.
pub fn apply_template_vars(t: &str, title: &str, now: &jiff::ZonedDateTime) -> String {
    apply_template_formats(t, title, now, "YYYY-MM-DD", "HH:mm")
}

/// [`apply_template_vars`] with the formats dates and times get when the
/// variable names none.
pub fn apply_template_formats(t: &str, title: &str, now: &jiff::ZonedDateTime, date: &str, time: &str) -> String {
    static TITLE: LazyLock<fancy_regex::Regex> = LazyLock::new(|| fancy_regex::Regex::new(r"(?i)\{\{title\}\}").expect("title"));
    static DATE: LazyLock<fancy_regex::Regex> = LazyLock::new(|| fancy_regex::Regex::new(r"(?i)\{\{(date|time)(?::(.*?))?\}\}").expect("date"));
    let t = TITLE.replace_all(t, fancy_regex::NoExpand(title));
    DATE.replace_all(&t, |c: &fancy_regex::Captures<'_, str>| {
        let given = c.get(2).map(|m| m.as_str()).filter(|f| !f.is_empty());
        format_moment(now, given.unwrap_or(if c[1].eq_ignore_ascii_case("date") { date } else { time }))
    })
    .into_owned()
}

/// The original's unique note naming: the time in `fmt` (plus " name"),
/// or, when a file name already starts with it, the next free time in the
/// smallest unit that changes the formatted text.
pub fn unique_name(fmt: &str, name: &str, now: &jiff::ZonedDateTime, taken: impl Fn(&str) -> bool) -> Option<String> {
    let first = format_moment(now, fmt);
    let s = if name.is_empty() { first.clone() } else { format!("{first} {name}") };
    if !taken(&s) {
        return Some(s);
    }
    let units = [
        jiff::Span::new().minutes(1),
        jiff::Span::new().hours(1),
        jiff::Span::new().days(1),
        jiff::Span::new().weeks(1),
        jiff::Span::new().months(1),
        jiff::Span::new().years(1),
    ];
    let unit = units.into_iter().find(|u| now.checked_add(*u).ok().is_some_and(|t| format_moment(&t, fmt) != first))?;
    let mut t = now.clone();
    for _ in 0..100_000 {
        t = t.checked_add(unit).ok()?;
        let d = format_moment(&t, fmt);
        if !taken(&d) {
            return Some(d);
        }
    }
    None
}

pub use europium::moment::from_now;

/// Percent-encode a URI component (like `encodeURIComponent`).
fn uri_component(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// The program to start for another Europium. In an AppImage it's the AppImage:
/// what's inside goes away with the one that is running.
fn own_program() -> std::io::Result<std::path::PathBuf> {
    let exe = std::env::current_exe()?;
    Ok(match (std::env::var_os("APPDIR"), std::env::var_os("APPIMAGE")) {
        (Some(dir), Some(image)) if exe.starts_with(&dir) => image.into(),
        _ => exe,
    })
}

fn open_with_system(p: &Path) -> std::io::Result<()> {
    #[cfg(target_os = "linux")]
    let cmd = "xdg-open";
    #[cfg(target_os = "macos")]
    let cmd = "open";
    #[cfg(target_os = "windows")]
    let cmd = "explorer";
    // Explorer takes `\\` only.
    #[cfg(target_os = "windows")]
    let p = &std::path::PathBuf::from(p.to_string_lossy().replace('/', "\\"));
    std::process::Command::new(cmd).arg(p).spawn().map(|_| ())
}

/// What a `file://` address is after that, as a path on Windows:
/// `C:\My notes`, or `/C:/My%20notes`. For a program it's the folder it is
/// in, so that a link in a note doesn't start it.
fn windows_path(p: &str) -> std::path::PathBuf {
    let p = p.strip_prefix('/').filter(|r| r.as_bytes().get(1) == Some(&b':')).unwrap_or(p);
    let path = if p.contains('%') && !Path::new(p).exists() { std::path::PathBuf::from(links::percent_decode(p)) } else { p.into() };
    // `server/notes`.
    let on_server = p.as_bytes().get(1) != Some(&b':');
    let path = if on_server { std::path::PathBuf::from(format!("//{}", path.display())) } else { path };
    let ext = path.extension().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
    let runs = ["exe", "com", "bat", "cmd", "ps1", "vbs", "vbe", "js", "jse", "wsf", "wsh", "msi", "msp", "scr", "pif", "hta", "cpl", "lnk", "url", "reg", "jar"];
    match path.parent() {
        Some(dir) if runs.contains(&ext.as_str()) => dir.to_path_buf(),
        _ => path,
    }
}

/// Whether the modifiers held are exactly a hotkey's. (egui's own check
/// takes Ctrl+Shift+K for Ctrl+K.) Keys typed with Shift, such as `+`,
/// match without it too.
fn exact_modifiers(key: egui::Key, held: egui::Modifiers, want: egui::Modifiers) -> bool {
    use egui::Key::*;
    let shifted = matches!(key, Plus | Questionmark | Exclamationmark | Colon | Pipe | OpenCurlyBracket | CloseCurlyBracket);
    // The Windows key isn't reported, so hotkeys with it can't be pressed.
    if !cfg!(target_os = "macos") && want.mac_cmd {
        return false;
    }
    let command = |m: egui::Modifiers| m.command || m.ctrl || m.mac_cmd;
    command(held) == command(want) && held.alt == want.alt && (held.shift == want.shift || (shifted && held.shift))
}

/// What to open at startup.
pub enum Startup {
    None,
    Vault(PathBuf),
    File(PathBuf, PathBuf),
    Uri(UriRequest),
}

pub struct EuropiumApp {
    global: GlobalConfig,
    ws: Option<Workspace>,
    starter: starter::StarterState,
    palette: Palette,
    applied_dark: Option<(bool, String, String, String)>,
    applied_fonts: Option<[String; 3]>,
    pending_uri: Option<UriRequest>,
    pending_file: Option<PathBuf>,
    /// The window was checked against the monitor size.
    fitted_window: bool,
    /// When deleted vaults were last looked for.
    looked: Instant,
}

impl EuropiumApp {
    pub fn new(cc: &eframe::CreationContext<'_>, startup: Startup) -> Self {
        Self::with_global(cc, startup, GlobalConfig::load())
    }

    /// Construct with an explicit vault list (tests use a temporary one).
    pub fn with_global(cc: &eframe::CreationContext<'_>, startup: Startup, global: GlobalConfig) -> Self {
        egui_extras::install_image_loaders(&cc.egui_ctx);
        emoji::install(&cc.egui_ctx);
        // (The last one added is asked first.)
        cc.egui_ctx.add_bytes_loader(std::sync::Arc::new(web::OfflineLoader));
        let mut global = global;
        // (Tests share it.)
        if !cfg!(test) {
            europium::net::set_offline(global.offline);
        }
        if global.forget_deleted() {
            let _ = global.save();
        }
        // Ctrl+= / Ctrl+- / Ctrl+0 are the zoom commands (they step the
        // saved zoom level), not egui's own zoom.
        cc.egui_ctx.options_mut(|o| o.zoom_with_keyboard = false);
        // Tests always run in English; the app follows the saved choice or
        // the system.
        let lang = if cfg!(test) { "en".to_string() } else { global.language.clone().unwrap_or_else(europium::i18n::system_language) };
        europium::i18n::set_language(&lang);
        let mut app =
            EuropiumApp { global, ws: None, starter: Default::default(), palette: Palette::dark(), applied_dark: None, applied_fonts: None, pending_uri: None, pending_file: None, fitted_window: false, looked: Instant::now() };
        match startup {
            Startup::Vault(p) => app.open_vault(&p, &cc.egui_ctx),
            Startup::File(vault, file) => {
                app.open_vault(&vault, &cc.egui_ctx);
                app.pending_file = Some(file);
            }
            Startup::Uri(req) => {
                let vault = match req.get("path") {
                    Some(p) => app.global.vaults.iter().find(|v| Path::new(p).starts_with(&v.path)).map(|v| v.path.clone()),
                    None => req
                        .get("vault")
                        .and_then(|n| app.global.find_by_name(n))
                        .map(|v| v.path.clone())
                        .or_else(|| app.global.vaults.first().map(|v| v.path.clone())),
                };
                match vault {
                    Some(v) => {
                        app.open_vault(&v, &cc.egui_ctx);
                        app.pending_uri = Some(req);
                    }
                    None => app.starter.error = Some("Vault not found for this URI.".into()),
                }
            }
            Startup::None => {
                // Reopen the most recent vault, as the original does.
                if let Some(v) = app.global.vaults.first().map(|v| v.path.clone())
                    && v.is_dir()
                {
                    app.open_vault(&v, &cc.egui_ctx);
                }
            }
        }
        app
    }

    fn open_vault(&mut self, path: &Path, ctx: &egui::Context) {
        if let Some(ws) = &mut self.ws {
            ws.save_all();
            ws.save_session();
        }
        self.ws = None;
        match Workspace::open(path, ctx) {
            Ok(mut ws) => {
                ws.history = Some(history::store_for(&self.global.file, &ws.vault.root));
                if let Some(d) = self.global.file.parent().filter(|d| !d.as_os_str().is_empty()) {
                    ws.config_home = d.to_path_buf();
                }
                ws.reload_snippets();
                self.global.touch(&ws.vault.root);
                if let Err(e) = self.global.save() {
                    eprintln!("could not save vault list: {e}");
                }
                ctx.send_viewport_cmd(egui::ViewportCommand::Title(format!("{} - Europium", ws.vault.name())));
                self.ws = Some(ws);
                self.applied_dark = None;
            }
            Err(e) => self.starter.error = Some(format!("Could not open vault \"{}\": {e}", path.display())),
        }
    }

    /// A window bigger than its monitor (a first start on a small screen,
    /// or a size remembered from a larger one) is shrunk to fit and centred.
    fn fit_window(&mut self, ctx: &egui::Context) {
        if self.fitted_window {
            return;
        }
        let (monitor, inner, maximized) = ctx.input(|i| (i.viewport().monitor_size, i.viewport().inner_rect, i.viewport().maximized));
        let (Some(monitor), Some(inner)) = (monitor, inner) else { return };
        self.fitted_window = true;
        if maximized == Some(true) || monitor.x < 100.0 || monitor.y < 100.0 {
            return;
        }
        let max = monitor * 0.92;
        if inner.width() > max.x || inner.height() > max.y {
            let size = egui::vec2(inner.width().min(max.x).max(640.0_f32.min(monitor.x)), inner.height().min(max.y).max(400.0_f32.min(monitor.y)));
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(size));
            ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(((monitor - size) / 2.0).to_pos2()));
        }
    }

    fn apply_theme(&mut self, ctx: &egui::Context) {
        let system_dark = ctx.system_theme().map(|t| t == egui::Theme::Dark).unwrap_or(true);
        let dark = self.ws.as_ref().map(|w| w.dark_override.unwrap_or_else(|| w.config.is_dark(system_dark))).unwrap_or(true);
        let accent = self.ws.as_ref().map(|w| w.config.appearance.str("accentColor")).unwrap_or_default();
        let css_theme = self.ws.as_ref().map(|w| w.theme_preview.clone().unwrap_or_else(|| w.config.appearance.str("cssTheme"))).unwrap_or_default();
        let snippets = self.ws.as_ref().map(|w| w.snippet_css.clone()).unwrap_or_default();
        let key = (dark, accent, css_theme, snippets);
        if self.applied_dark.as_ref() != Some(&key) {
            let mut pal = if dark { Palette::dark() } else { Palette::light() };
            if let Some(c) = settings::parse_hex(&key.1) {
                pal = pal.with_accent(c);
            }
            // The theme's CSS, then the enabled snippets after it.
            let theme_css = self
                .ws
                .as_ref()
                .filter(|_| !key.2.is_empty())
                .and_then(|w| europium::themecss::installed(&w.vault.config_dir()).into_iter().find(|(n, _, _)| *n == key.2))
                .and_then(|(_, file, _)| std::fs::read_to_string(file).ok())
                .unwrap_or_default();
            let css = format!("{theme_css}\n{}", key.3);
            if !css.trim().is_empty() || !key.1.is_empty() {
                // The accent setting goes on body, like the original's.
                let accent = settings::parse_hex(&key.1).map(theme::hsl_of);
                let inline = |v: &mut europium::themecss::Vars| {
                    if let Some((h, sat, l)) = accent {
                        v.set_inline("--accent-h", &format!("{h}"));
                        v.set_inline("--accent-s", &format!("{}%", sat * 100.0));
                        v.set_inline("--accent-l", &format!("{}%", l * 100.0));
                    }
                };
                let base = europium::themecss::Vars::defaults();
                let mut themed = europium::themecss::Vars::defaults();
                themed.add_css(&css);
                inline(&mut themed);
                pal = pal.with_theme(&themed, &base);
            }
            self.palette = pal;
            theme::apply(ctx, &self.palette);
            self.applied_dark = Some(key);
        }
        if let Some(w) = &self.ws {
            let a = &w.config.appearance;
            let f = [a.str("interfaceFontFamily"), a.str("textFontFamily"), a.str("monospaceFontFamily")];
            // Startup fonts are the defaults; only reload on a real change.
            let cur = self.applied_fonts.clone().unwrap_or_default();
            if cur != f {
                if self.applied_fonts.is_some() || f.iter().any(|x| !x.is_empty()) {
                    ctx.set_fonts(theme::fonts(&f[0], &f[1], &f[2]));
                }
                self.applied_fonts = Some(f);
            }
        }
    }

}

impl eframe::App for EuropiumApp {
    /// Only the window geometry is kept between runs, not egui's memory.
    fn persist_egui_memory(&self) -> bool {
        false
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.fit_window(&ctx);
        self.apply_theme(&ctx);
        let p = self.palette;

        if ctx.input(|i| i.viewport().close_requested())
            && let Some(ws) = &mut self.ws
        {
            ws.save_all();
            ws.save_session();
        }

        if self.global.offline != europium::net::offline() {
            self.global.offline = europium::net::offline();
            let _ = self.global.save();
        }
        if self.looked.elapsed() >= std::time::Duration::from_secs(2) {
            self.looked = Instant::now();
            // The open vault's folder was deleted: nothing of it stays.
            if self.ws.as_ref().is_some_and(|ws| europium::config::deleted(&ws.vault.root)) {
                self.ws = None;
                self.starter.error = Some(europium::i18n::tr("The vault\u{2019}s folder is gone.").to_string());
                ctx.send_viewport_cmd(egui::ViewportCommand::Title("Europium".into()));
            }
            if self.global.forget_deleted() {
                let _ = self.global.save();
            }
        }

        let Some(ws) = self.ws.as_mut() else {
            if let Some(path) = starter::show(ui, &mut self.starter, &mut self.global, &p) {
                self.open_vault(&path, &ctx);
            }
            return;
        };

        if let Some(req) = self.pending_uri.take() {
            ws.handle_uri(&req);
        }
        if let Some(f) = self.pending_file.take()
            && let Some(rel) = ws.vault.rel(&f)
        {
            ws.open_path(&rel, false, None);
        }

        let zf = 1.2f32.powf(ws.zoom_level);
        if (ctx.zoom_factor() - zf).abs() > 1e-3 {
            ctx.set_zoom_factor(zf);
        }
        ws.tick(&ctx);
        downloads::poll(ws);
        if let Some(t) = ws.tabs.get(ws.active)
            && ws.tab_mru.first() != Some(&t.uid)
        {
            let uid = t.uid;
            ws.tab_mru.retain(|u| *u != uid);
            ws.tab_mru.insert(0, uid);
            ws.tab_mru.truncate(200);
        }
        ws.handle_shortcuts(&ctx);
        ws.handle_dropped_files(&ctx, &p);
        pdf::retain_open(ws);
        web::retain_open(ws);
        graph::follow(ws);

        ws.known_vaults = self.global.vaults.iter().map(|v| v.path.clone()).collect();
        if ws.slides.is_some() {
            egui::CentralPanel::default().frame(egui::Frame::new()).show(ui, |ui| slides::show(ui, ws, &p));
        } else {
            egui::CentralPanel::default().frame(egui::Frame::new().fill(p.bg_primary)).show(ui, |ui| shell::show(ui, ws, &p));
        }

        windows::show(&ctx, ws, &p);
        if ws.modal.is_none() && !ws.settings_open {
            preview::show(&ctx, ws, &p);
        } else {
            ws.hover = None;
        }
        if ws.settings_open && !settings::show(&ctx, ws, &p) {
            ws.settings_open = false;
            // Zoom and ribbon choices live in the session file.
            ws.save_session();
        }
        // After settings, so dialogs opened from it stack on top.
        modals::show(&ctx, ws, &p);
        notices(&ctx, ws, &p);

        if let Some(code) = ws.relaunch_language.take() {
            // The original stores no language when it matches the system's.
            self.global.language = (code != europium::i18n::system_language()).then_some(code);
            let _ = self.global.save();
            ws.save_all();
            ws.save_session();
            let root = ws.vault.root.clone();
            if !cfg!(test) && own_program().and_then(|exe| std::process::Command::new(exe).arg(root).spawn()).is_ok() {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            return;
        }
        if let Some(path) = ws.process_actions(&ctx) {
            ws.save_all();
            ws.save_session();
            if path.as_os_str().is_empty() {
                self.ws = None;
                ctx.send_viewport_cmd(egui::ViewportCommand::Title("Europium".into()));
            } else {
                self.open_vault(&path, &ctx);
            }
        }
    }

    fn on_exit(&mut self) {
        if let Some(ws) = &mut self.ws {
            ws.save_all();
            ws.save_session();
        }
    }
}






/// The content of the active view, below its header.
pub fn view_content(ui: &mut Ui, ws: &mut Workspace, p: &Palette, view: &View) {
    match view {
        View::Empty => empty_view(ui, ws, p),
        View::Graph => graph::show(ui, ws, p),
        View::LocalGraph(f) => {
            let uid = ws.tabs[ws.active].uid;
            graph::show_local(ui, ws, p, uid, f)
        }
        View::Web(url) => web::show(ui, ws, p, url),
        View::Note { path, mode } => match mode {
            Mode::Edit => editor::show(ui, ws, p, path),
            Mode::Read => {
                let Some(text) = ws.buffer(path).map(|b| b.text.clone()) else {
                    ui.label(tr("Could not read file."));
                    return;
                };
                reader::show_note(ui, ws, p, path, &text);
            }
        },
        View::Image(path) => {
            let abs = ws.vault.abs(path);
            egui::ScrollArea::both().auto_shrink([false; 2]).show(ui, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(16.0);
                    ui.add(egui::Image::new(paths::file_uri(&abs)).fit_to_original_size(1.0).max_width(ui.available_width() - 32.0));
                });
            });
        }
        View::Pdf(path) => pdf::show(ui, ws, p, path),
        View::Other(path) if paths::extension(path).eq_ignore_ascii_case("canvas") => canvas::show(ui, ws, p, path),
        View::Other(path) if paths::extension(path).eq_ignore_ascii_case("base") => bases::show(ui, ws, p, path),
        View::Other(path) if paths::is_audio(path) => {
            ui.vertical_centered(|ui| {
                ui.add_space(24.0);
                player::show(ui, ws, p, path);
            });
        }
        View::Other(path) => {
            ui.vertical_centered(|ui| {
                ui.add_space(80.0);
                ui.label(RichText::new(format!("\"{}\" cannot be displayed here.", paths::basename(path))).color(p.text_muted));
                ui.add_space(8.0);
                if ui.button(tr("Open in default app")).clicked() {
                    ws.actions.push(Action::OpenInDefaultApp(path.clone()));
                }
            });
        }
    }
}

pub fn file_menu(ui: &mut Ui, ws: &mut Workspace, path: &str, mode: Option<Mode>) {
    if let Some(m) = mode {
        let label = if m == Mode::Edit { "Reading view" } else { "Editing view" };
        if ui.button(label).clicked() {
            ws.actions.push(Action::Command("markdown:toggle-preview"));
            ui.close();
        }
        ui.separator();
    }
    if ui.button(tr("Open in new tab")).clicked() {
        ws.actions.push(Action::Open { path: path.to_string(), new_tab: true, jump: None });
        ui.close();
    }
    if ui.button(tr("Rename...")).clicked() {
        ws.focus_title = true;
        ui.close();
    }
    if paths::is_markdown(path) && ws.core_plugin("note-composer") && ui.button(tr("Merge entire file with...")).clicked() {
        ws.save_all();
        ws.modal = Some(modals::Modal::compose_merge(path));
        ui.close();
    }
    if ws.bookmarks.iter().any(|b| b == path) {
        if ui.button(tr("Remove bookmark")).clicked() {
            ws.actions.push(Action::ToggleBookmark(path.to_string()));
            ui.close();
        }
    } else if ui.button(tr("Bookmark...")).clicked() {
        ws.actions.push(Action::BookmarkDialog(europium::bookmarks::file_item(path, None)));
        ui.close();
    }
    if ui.button(tr("Copy path")).clicked() {
        ws.actions.push(Action::CopyText(path.to_string()));
        ui.close();
    }
    if ui.button(tr("Reveal file in navigation")).clicked() {
        ws.actions.push(Action::RevealInExplorer(path.to_string()));
        ui.close();
    }
    if ui.button(tr("Open in default app")).clicked() {
        ws.actions.push(Action::OpenInDefaultApp(path.to_string()));
        ui.close();
    }
    if ui.button(tr("Open in new window")).clicked() {
        ws.actions.push(Action::OpenInNewWindow(path.to_string()));
        ui.close();
    }
    if paths::is_markdown(path) && ws.core_plugin("graph") && ui.button(tr("Open local graph")).clicked() {
        ws.actions.push(Action::Command("graph:open-local"));
        ui.close();
    }
    if paths::is_markdown(path) && ws.core_plugin("backlink") {
        let mut on = ws.backlinks_in_doc;
        if ui.checkbox(&mut on, tr("Backlinks in document")).clicked() {
            ws.actions.push(Action::Command("backlink:toggle-backlinks-in-document"));
            ui.close();
        }
    }
    if paths::is_markdown(path) && ws.core_plugin("slides") && ui.button(tr("Start presentation")).clicked() {
        ws.actions.push(Action::StartSlides(path.to_string()));
        ui.close();
    }
    if paths::is_markdown(path) && ui.button(tr("Export to PDF...")).clicked() {
        ws.actions.push(Action::Command("workspace:export-pdf"));
        ui.close();
    }
    ui.separator();
    if ui.button(RichText::new(tr("Delete file")).color(Color32::from_rgb(0xfb, 0x46, 0x4c))).clicked() {
        ws.actions.push(Action::AskDelete(path.to_string()));
        ui.close();
    }
}

fn empty_view(ui: &mut Ui, ws: &mut Workspace, p: &Palette) {
    ui.vertical_centered(|ui| {
        ui.add_space(ui.available_height() * 0.3);
        let item = |ui: &mut Ui, label: &str, hint: &str| -> bool {
            let r = ui.add(egui::Label::new(RichText::new(format!("{} ({hint})", europium::i18n::tr(label))).color(p.text_accent).size(15.0)).sense(Sense::click()));
            ui.add_space(6.0);
            r.clicked()
        };
        if item(ui, "Create new note", &ctx_hint(ui, "Ctrl+N")) {
            ws.actions.push(Action::Command("file-explorer:new-file"));
        }
        if item(ui, "Go to file", &ctx_hint(ui, "Ctrl+O")) {
            ws.actions.push(Action::Command("switcher:open"));
        }
        if item(ui, "See recent files", &ctx_hint(ui, "Ctrl+O")) {
            ws.actions.push(Action::Command("switcher:open"));
        }
        if item(ui, "Close", &ctx_hint(ui, "Ctrl+W")) {
            ws.actions.push(Action::Command("workspace:close"));
        }
    });
}

fn ctx_hint(_ui: &Ui, s: &str) -> String {
    if cfg!(target_os = "macos") { s.replace("Ctrl+", "⌘") } else { s.to_string() }
}

fn notices(ctx: &egui::Context, ws: &mut Workspace, p: &Palette) {
    if ws.notices.is_empty() {
        return;
    }
    egui::Area::new(egui::Id::unique("notices")).anchor(egui::Align2::RIGHT_TOP, egui::vec2(-16.0, 56.0)).order(egui::Order::Foreground).show(ctx, |ui| {
        let mut dismiss = None;
        for (i, n) in ws.notices.iter().enumerate() {
            let r = egui::Frame::new()
                .fill(p.bg_secondary_alt)
                .stroke(egui::Stroke::new(1.0, p.border_hover))
                .corner_radius(8)
                .inner_margin(egui::Margin::symmetric(14, 10))
                .show(ui, |ui| {
                    ui.set_max_width(320.0);
                    ui.label(RichText::new(&n.text).color(p.text_normal));
                })
                .response
                .interact(Sense::click());
            if r.clicked() {
                dismiss = Some(i);
            }
            ui.add_space(6.0);
        }
        if let Some(i) = dismiss {
            ws.notices.remove(i);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_of_files_on_windows() {
        assert_eq!(windows_path("/C:/My%20notes/a.pdf"), Path::new("C:/My notes/a.pdf"));
        assert_eq!(windows_path("C:/notes"), Path::new("C:/notes"));
        assert_eq!(windows_path("/C:/notes/Run.EXE"), Path::new("C:/notes"));
    }

    #[test]
    fn moment_formats() {
        let t: jiff::ZonedDateTime = "2026-03-01T09:05:07[UTC]".parse().unwrap();
        assert_eq!(format_moment(&t, "YYYY-MM-DD"), "2026-03-01");
        assert_eq!(format_moment(&t, "dddd, MMMM Do YYYY"), "Sunday, March 1st 2026");
        assert_eq!(format_moment(&t, "[Week] YY/M/D HH:mm:ss"), "Week 26/3/1 09:05:07");
        assert_eq!(apply_template_vars("# {{title}} {{date}} {{time}} {{date:YYYY}} {{x}}", "T", &t), "# T 2026-03-01 09:05 2026 {{x}}");
    }

    #[test]
    fn tab_history() {
        let mut t = Tab::new(View::Empty);
        t.navigate(View::Graph);
        assert_eq!(t.history.len(), 1);
        t.navigate(View::Image("a.png".into()));
        t.navigate(View::Image("b.png".into()));
        assert_eq!(t.pos, 2);
        t.pos = 1;
        t.navigate(View::Image("c.png".into()));
        assert_eq!(t.history.len(), 3);
        assert_eq!(*t.view(), View::Image("c.png".into()));
    }


    #[test]
    fn relative_times() {
        let now = 1_000_000_000_000;
        assert_eq!(super::from_now(now - 10_000, now), "a few seconds ago");
        assert_eq!(super::from_now(now - 5 * 60_000, now), "5 minutes ago");
        assert_eq!(super::from_now(now - 3 * 3_600_000, now), "3 hours ago");
        assert_eq!(super::from_now(now - 30 * 3_600_000, now), "a day ago");
        assert_eq!(super::from_now(now - 10 * 86_400_000, now), "10 days ago");
        assert_eq!(super::from_now(now - 1000 * 86_400_000, now), "3 years ago");
    }

    #[test]
    fn unique_names_step_to_a_free_time() {
        let now: jiff::ZonedDateTime = "2026-12-06T10:30[UTC]".parse().unwrap();
        assert_eq!(super::unique_name("YYYYMMDDHHmm", "", &now, |_| false).as_deref(), Some("202612061030"));
        assert_eq!(super::unique_name("YYYYMMDDHHmm", "Idea", &now, |_| false).as_deref(), Some("202612061030 Idea"));
        let taken = ["202612061030", "202612061031"];
        assert_eq!(super::unique_name("YYYYMMDDHHmm", "", &now, |c| taken.iter().any(|t| t.starts_with(c))).as_deref(), Some("202612061032"));
        // A daily format steps by days.
        assert_eq!(super::unique_name("YYYY-MM-DD", "", &now, |c| c == "2026-12-06").as_deref(), Some("2026-12-07"));
        // A format without time fields cannot step.
        assert_eq!(super::unique_name("[x]", "", &now, |_| true), None);
    }
}