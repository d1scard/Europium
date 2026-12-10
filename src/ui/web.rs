//! Web viewer core plugin. Pages open in tabs and show in reader mode:
//! fetched off the UI thread, reduced to markdown, rendered like a note.

use europium::i18n::tr;
use super::icons::{self, Btn, Icon};
use super::theme::{self, Palette};
use super::{reader, Action, View, Workspace};
use europium::html::{self, Page};
use europium::paths;
use egui::{vec2, Id, Key, Ui};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

type Slot = Arc<Mutex<Option<Result<Page, String>>>>;

/// Pages fetched (or being fetched), by URL.
#[derive(Default)]
pub struct WebCache {
    pages: HashMap<String, Slot>,
    /// The address bar text of each tab, while edited.
    address: HashMap<u64, String>,
    /// Text zoom of each tab (1 is normal).
    pub zoom: HashMap<u64, f32>,
    /// Tabs showing the whole page instead of reader mode.
    pub full: std::collections::HashSet<u64>,
    /// Those pages, drawn.
    views: HashMap<u64, super::page::PageView>,
    /// Those on canvases (by canvas and card), and when they were last seen.
    cards: HashMap<(String, String), (super::page::PageView, std::time::Instant)>,
    /// Pages visited, most recent first (loaded on first use).
    history: Option<Vec<Visit>>,
}

/// One visited page.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Visit {
    pub url: String,
    pub title: String,
    /// Milliseconds since the epoch.
    pub ts: u64,
}

/// The most pages the history keeps.
const HISTORY_MAX: usize = 1000;

/// Zoom steps, as the original's.
const ZOOMS: [f32; 13] = [0.25, 0.33, 0.5, 0.67, 0.75, 0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0];

/// The next zoom step from `z`: up, down, or back to 1.
pub fn step_zoom(z: f32, dir: i32) -> f32 {
    match dir.signum() {
        1 => ZOOMS.iter().copied().find(|s| *s > z + 0.001).unwrap_or(z),
        -1 => ZOOMS.iter().rev().copied().find(|s| *s < z - 0.001).unwrap_or(z),
        _ => 1.0,
    }
}

/// Search engines the address bar can use, as the original offers them.
pub const ENGINES: [(&str, &str, &str); 5] = [
    ("duckduckgo", "DuckDuckGo", "https://duckduckgo.com/?q=%s"),
    ("brave", "Brave", "https://search.brave.com/search?q=%s"),
    ("bing", "Bing", "https://www.bing.com/search?q=%s"),
    ("google", "Google", "https://www.google.com/search?q=%s"),
    ("custom", "Custom", ""),
];

fn titles() -> &'static Mutex<HashMap<String, String>> {
    static T: OnceLock<Mutex<HashMap<String, String>>> = OnceLock::new();
    T.get_or_init(Default::default)
}

/// The tab title for a page: its `<title>` once loaded, else the address.
pub fn title_of(url: &str) -> String {
    if url == "about:blank" || url.is_empty() {
        return "New web viewer".into();
    }
    if let Some(t) = titles().lock().ok().and_then(|m| m.get(url).cloned()).filter(|t| !t.is_empty()) {
        return t;
    }
    url.split_once("://").map_or(url, |(_, r)| r).trim_end_matches('/').to_string()
}

/// What the address bar text leads to: a URL, or a web search.
pub fn address_target(input: &str, engine_url: &str) -> String {
    let s = input.trim();
    if s.is_empty() || s == "about:blank" {
        return "about:blank".into();
    }
    if s.starts_with("http://") || s.starts_with("https://") {
        return s.to_string();
    }
    let host = s.split('/').next().unwrap_or("");
    if !s.contains(' ') && (host.contains('.') || host.starts_with("localhost")) {
        return format!("https://{s}");
    }
    let q: String = s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else if b == b' ' { "+".into() } else { format!("%{b:02X}") }).collect();
    engine_url.replace("%s", &q)
}

impl WebCache {
    /// The page at `url`, starting a fetch the first time it is asked for.
    pub fn get(&mut self, url: &str, ctx: &egui::Context) -> Option<Result<Page, String>> {
        if europium::net::offline() && !self.pages.contains_key(url) {
            // (Not kept, to load once back.)
            return Some(Err(europium::net::STOPPED.into()));
        }
        let slot = self.pages.entry(url.to_string()).or_insert_with(|| fetch(url, ctx)).clone();
        let r = slot.lock().ok()?.clone();
        if let Some(Ok(p)) = &r
            && let Ok(mut t) = titles().lock()
        {
            t.insert(url.to_string(), p.title.clone());
        }
        r
    }

    /// The history, loaded from the vault the first time.
    pub fn history(&mut self, vault: &europium::vault::Vault) -> &mut Vec<Visit> {
        self.history.get_or_insert_with(|| std::fs::read(history_file(vault)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default())
    }

    /// Note a visit to `url` (first in the history) and save the history.
    pub fn visited(&mut self, vault: &europium::vault::Vault, url: &str, title: &str) {
        let h = self.history(vault);
        if h.first().is_some_and(|v| v.url == url && v.title == title) {
            return;
        }
        h.retain(|v| v.url != url);
        let ts = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
        h.insert(0, Visit { url: url.to_string(), title: title.to_string(), ts });
        h.truncate(HISTORY_MAX);
        if let Ok(json) = serde_json::to_vec_pretty(h) {
            let _ = std::fs::write(history_file(vault), json);
        }
    }

    /// Forget every visit.
    pub fn clear_history(&mut self, vault: &europium::vault::Vault) {
        self.history = Some(vec![]);
        let _ = std::fs::remove_file(history_file(vault));
    }

    /// The page at `url` if fetched (or being fetched), without fetching.
    pub fn peek(&self, url: &str) -> Option<Result<Page, String>> {
        self.pages.get(url).and_then(|s| s.lock().ok()?.clone())
    }

    /// Fetch `url` again.
    pub fn reload(&mut self, url: &str) {
        self.pages.remove(url);
    }

    /// The page drawn in a tab.
    #[cfg(test)]
    pub fn view(&self, uid: u64) -> Option<&super::page::PageView> {
        self.views.get(&uid)
    }

    /// Whether a canvas card's page was drawn.
    #[cfg(test)]
    pub fn card_drawn(&self) -> bool {
        self.cards.values().any(|c| c.0.state().0)
    }

    /// A page as if fetched.
    #[cfg(test)]
    pub fn insert(&mut self, url: &str, page: Result<Page, String>) {
        self.pages.insert(url.to_string(), Arc::new(Mutex::new(Some(page))));
    }
}

/// Where the history is kept: Europium's own file in the config folder.
fn history_file(vault: &europium::vault::Vault) -> std::path::PathBuf {
    vault.config_dir().join("europium-web-history.json")
}

/// What pages are asked for as.
pub const USER_AGENT: &str = "Mozilla/5.0 (X11; Linux x86_64)";

/// Fetches pages and what they are made of, over connections kept open.
pub fn agent() -> &'static ureq::Agent {
    static A: OnceLock<ureq::Agent> = OnceLock::new();
    A.get_or_init(|| ureq::Agent::config_builder().timeout_global(Some(std::time::Duration::from_secs(30))).build().into())
}

/// The page at `url` on a canvas, in all of `ui`; `live` takes clicks and
/// scrolling. False when there is nothing to draw (yet).
#[allow(clippy::too_many_arguments)]
pub fn card(ui: &mut Ui, ws: &mut Workspace, p: &Palette, (path, node): (&str, &str), url: &str, page: &Page, zoom: f32, live: bool) -> bool {
    if page.html.is_empty() {
        return false;
    }
    let key = (path.to_string(), node.to_string());
    let mut view = match ws.web.cards.remove(&key).map(|c| c.0).filter(|v| v.url == url && !v.stale(&page.html)) {
        Some(v) => v,
        None => super::page::PageView::new(ui.ctx(), url, &page.base, page.html.clone()),
    };
    view.fits = true;
    let ok = !view.failed();
    if ok {
        for go in view.show_in(ui, p, zoom, super::groups::pane_id(("web-card", path, node)), live) {
            match go {
                super::page::Go::To { url, .. } => ws.actions.push(Action::OpenExternal(url)),
                super::page::Go::Form => ws.notice("This form needs a browser: use \u{201c}Open in default browser\u{201d}."),
            }
        }
    }
    ws.web.cards.insert(key, (view, std::time::Instant::now()));
    ok
}

/// Let go of the pages of closed tabs.
pub fn retain_open(ws: &mut Workspace) {
    ws.web.cards.retain(|_, c| c.1.elapsed() < std::time::Duration::from_secs(20));
    if ws.web.views.is_empty() {
        return;
    }
    let open: std::collections::HashSet<u64> = ws.all_tabs().map(|t| t.uid).collect();
    ws.web.views.retain(|uid, _| open.contains(uid));
}

fn fetch(url: &str, ctx: &egui::Context) -> Slot {
    let slot: Slot = Arc::new(Mutex::new(None));
    let (out, url, ctx) = (slot.clone(), url.to_string(), ctx.clone());
    std::thread::spawn(move || {
        // (Whatever is wrong with a page, it doesn't go on loading for ever.)
        let get = || {
            europium::net::allowed()?;
            agent()
                .get(&url)
                .header("User-Agent", USER_AGENT)
                .header("Accept", "text/html,application/xhtml+xml,text/plain;q=0.9,*/*;q=0.5")
                .call()
                .map_err(|e| e.to_string())
                .and_then(|mut resp| {
                    let at = ureq::ResponseExt::get_uri(&resp).to_string();
                    // (A place in the page stays, wherever the page moved.)
                    let at = match url.split_once('#') {
                        Some((_, f)) if !at.contains('#') => format!("{at}#{f}"),
                        _ => at,
                    };
                    let ctype = resp.headers().get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
                    let body = resp.body_mut().with_config().limit(20 << 20).read_to_string().map_err(|e| e.to_string())?;
                    Ok(if ctype.contains("html") || ctype.is_empty() {
                        html::to_markdown(&body, &at)
                    } else {
                        let md = format!("```\n{body}\n```");
                        Page { title: url.rsplit('/').next().unwrap_or("").to_string(), markdown: md.clone(), full: md, ..Page::default() }
                    })
                })
        };
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(get)).unwrap_or_else(|_| Err("The page could not be read.".into()));
        if let Ok(mut s) = out.lock() {
            *s = Some(r);
        }
        ctx.request_repaint();
    });
    slot
}

/// Stands before the loader of web pictures while offline mode is on.
pub struct OfflineLoader;

impl egui::load::BytesLoader for OfflineLoader {
    fn id(&self) -> &str {
        egui::generate_loader_id!(OfflineLoader)
    }

    fn load(&self, _: &egui::Context, uri: &str) -> egui::load::BytesLoadResult {
        let web = ["http://", "https://"].iter().any(|s| uri.starts_with(s));
        Err(if web && europium::net::offline() { egui::load::LoadError::Loading(europium::net::STOPPED.into()) } else { egui::load::LoadError::NotSupported })
    }

    fn forget(&self, _: &str) {}

    fn forget_all(&self) {}

    fn byte_size(&self) -> usize {
        0
    }
}

/// A web viewer tab.
pub fn show(ui: &mut Ui, ws: &mut Workspace, p: &Palette, url: &str) {
    let uid = ws.tabs[ws.active].uid;
    let ctx = ui.ctx().clone();
    // Address bar row.
    let mut go: Option<String> = None;
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.add_space(12.0);
        let r = icons::button_ex(ui, Icon::Named("rotate-cw"), "Reload", p, Btn::new(p).on(p.bg_primary));
        if r.clicked() {
            ws.web.reload(url);
        }
        let shown = if url == "about:blank" { String::new() } else { url.to_string() };
        let text = ws.web.address.entry(uid).or_insert_with(|| shown.clone());
        let w = (ui.available_width() - 124.0).max(80.0);
        let te = egui::TextEdit::singleline(text).id(Id::unique(("web-address", uid))).hint_text(tr("Search or enter address")).desired_width(w).margin(vec2(8.0, 4.0));
        let resp = ui.add(te);
        if ws.focus_address {
            ws.focus_address = false;
            resp.request_focus();
        }
        if resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
            go = Some(text.clone());
        } else if !resp.has_focus() && *text != shown {
            *text = shown;
        }
        let reader = !ws.web.full.contains(&uid);
        if icons::button_ex(ui, Icon::Named("book-open"), "Toggle reader mode", p, Btn::new(p).on(p.bg_primary).active(reader)).clicked() {
            ws.actions.push(Action::Command("webviewer:toggle-reader-mode"));
        }
        if icons::button_ex(ui, Icon::Named("file-down"), "Save to vault", p, Btn::new(p).on(p.bg_primary)).clicked() {
            ws.actions.push(Action::Command("webviewer:save-to-vault"));
        }
        if icons::button_ex(ui, Icon::Named("globe"), "Open in default browser", p, Btn::new(p).on(p.bg_primary)).clicked() && url != "about:blank" {
            ctx.open_url(egui::OpenUrl::new_tab(url));
        }
    });
    ui.add_space(4.0);
    let r = ui.available_rect_before_wrap();
    ui.painter().hline(r.x_range(), r.top(), egui::Stroke::new(1.0, p.border));

    if let Some(input) = go {
        let target = address_target(&input, &ws.search_engine_url());
        ws.web.address.remove(&uid);
        ws.tabs[ws.active].navigate(View::Web(target));
        return;
    }
    if url == "about:blank" {
        ui.vertical_centered(|ui| {
            ui.add_space(ui.available_height() * 0.3);
            ui.label(egui::RichText::new(tr("Search the web or enter an address above.")).color(p.text_muted).size(15.0));
        });
        return;
    }
    let col = super::editor::column_width(ui, ws);
    let zoom = ws.web.zoom.get(&uid).copied().unwrap_or(1.0);
    let base = ws.config.appearance.num("baseFontSize").clamp(8.0, 40.0) as f32 * zoom;
    let col = col * zoom.max(1.0);
    let reader = !ws.web.full.contains(&uid);
    if !reader
        && let Some(Ok(page)) = ws.web.get(url, &ctx)
        && !page.html.is_empty()
    {
        ws.web.visited(&ws.vault, url, &page.title);
        let mut view = match ws.web.views.remove(&uid).filter(|v| v.url == url && !v.stale(&page.html)) {
            Some(v) => v,
            None => super::page::PageView::new(&ctx, url, &page.base, page.html.clone()),
        };
        let failed = view.failed();
        if !failed {
            ui.add_space(1.0);
            let zoom = ws.web.zoom.get(&uid).copied().unwrap_or(1.0);
            for go in view.show(ui, p, zoom, Id::unique(("web-page", uid))) {
                match go {
                    super::page::Go::To { url: u, .. } if !u.starts_with("http") => ctx.open_url(egui::OpenUrl::new_tab(u)),
                    super::page::Go::To { url: u, new_tab: true } => ws.actions.push(Action::OpenWeb { url: u, new_tab: true }),
                    super::page::Go::To { url: u, .. } => {
                        ws.web.address.remove(&uid);
                        ws.tabs[ws.active].navigate(View::Web(u));
                    }
                    super::page::Go::Form => {
                        ws.notice("This form needs a browser: use \u{201c}Open in default browser\u{201d}.");
                    }
                }
            }
        }
        ws.web.views.insert(uid, view);
        // (What the engine can't draw is shown as text.)
        if !failed {
            return;
        }
    }
    // Links followed inside the page stay in this tab.
    let before = ws.actions.len();
    egui::ScrollArea::vertical().id_salt(("web-scroll", url)).auto_shrink([false; 2]).show(ui, |ui| {
        let pad = ((ui.available_width() - col) / 2.0).max(16.0);
        ui.horizontal(|ui| {
            ui.add_space(pad);
            ui.vertical(|ui| {
                ui.set_width(col);
                ui.add_space(24.0);
                match ws.web.get(url, &ctx) {
                    None => {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(egui::RichText::new(tr("Loading…")).color(p.text_muted));
                        });
                    }
                    Some(Err(e)) => {
                        ui.label(egui::RichText::new(tr("This page didn’t load.")).size(20.0).color(p.text_normal));
                        ui.add_space(6.0);
                        ui.label(egui::RichText::new(tr("Check the address and your connection.")).color(p.text_muted));
                        ui.add_space(6.0);
                        ui.label(egui::RichText::new(e).color(p.text_faint).size(theme::UI_SMALLER));
                    }
                    Some(Ok(page)) => {
                        ws.web.visited(&ws.vault, url, &page.title);
                        let md = if reader { &page.markdown } else { &page.full };
                        if reader && !page.title.is_empty() && !md.trim_start().starts_with("# ") {
                            ui.label(egui::RichText::new(&page.title).size(base * 1.618).strong().color(p.text_normal));
                            ui.add_space(12.0);
                        }
                        reader::render_fragment(ui, ws, p, "", md, base);
                    }
                }
                ui.add_space(ui.available_height().max(120.0));
            });
        });
    });
    let mut follow = None;
    let mut i = before;
    while i < ws.actions.len() {
        if let Action::OpenExternal(u) = &ws.actions[i]
            && (u.starts_with("http://") || u.starts_with("https://"))
        {
            follow = Some(u.clone());
            ws.actions.remove(i);
            continue;
        }
        i += 1;
    }
    if let Some(u) = follow {
        if ui.input(|i| i.modifiers.command) {
            ws.actions.push(Action::OpenWeb { url: u, new_tab: true });
        } else {
            ws.web.address.remove(&uid);
            ws.tabs[ws.active].navigate(View::Web(u));
        }
    }
}

/// "Save to vault": the page's markdown as a note in the saved page folder.
pub fn save_to_vault(ws: &mut Workspace, url: &str) -> Option<String> {
    let page = ws.web.pages.get(url).and_then(|s| s.lock().ok().and_then(|p| p.clone())).and_then(Result::ok)?;
    let folder = ws.plugin_settings("webviewer.json")["markdownPath"].as_str().map(paths::normalize).unwrap_or_default();
    let name: String = page.title.chars().map(|c| if "\\/:*?\"<>|#^[]".contains(c) { ' ' } else { c }).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ");
    let name = if name.is_empty() { "Untitled".to_string() } else { name };
    let path = ws.vault.available_path(&paths::join(&folder, &name), "md");
    match ws.vault.create(&path, &page.markdown) {
        Ok(()) => {
            ws.index.sync(&ws.vault);
            Some(path)
        }
        Err(e) => {
            ws.notice(format!("Could not save the page: {e}"));
            None
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn address_bar_targets() {
        let e = "https://duckduckgo.com/?q=%s";
        assert_eq!(super::address_target("example.com/a", e), "https://example.com/a");
        assert_eq!(super::address_target("http://x.org", e), "http://x.org");
        assert_eq!(super::address_target("rust lang & more", e), "https://duckduckgo.com/?q=rust+lang+%26+more");
        assert_eq!(super::address_target("", e), "about:blank");
    }

    /// Fetches a real page; run with `--ignored` when online.
    #[test]
    #[ignore]
    fn live_fetch() {
        let ctx = egui::Context::default();
        let mut c = super::WebCache::default();
        let url = "https://example.com/";
        let mut r = None;
        for _ in 0..100 {
            r = c.get(url, &ctx);
            if r.is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        let p = r.expect("fetched").expect("loaded");
        assert_eq!(p.title, "Example Domain");
        assert!(p.markdown.contains("documentation examples"), "{}", p.markdown);
    }
}