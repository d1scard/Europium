//! A web page drawn as it is, for the web viewer with reader mode off:
//! its HTML and CSS laid out by Blitz. Scripts don't run.
//!
//! Each page lives on a thread of its own, which sends back pictures of it:
//! neither a slow page nor one that trips up the engine gets in the way.

use super::theme::Palette;
use anyrender::ImageRenderer;
use anyrender_vello_cpu::VelloCpuImageRenderer;
use europium::i18n::tr;
use blitz_dom::{Document, DocumentConfig};
use blitz_html::HtmlDocument;
use blitz_traits::events::{
    BlitzKeyEvent, BlitzPointerEvent, BlitzPointerId, BlitzWheelDelta, BlitzWheelEvent, BlitzWheelPhase, BlitzWheelSource, KeyState, MouseEventButton, MouseEventButtons, PointerCoords, PointerDetails, UiEvent,
    UiEventData,
};
use blitz_traits::navigation::{NavigationOptions, NavigationProvider};
use blitz_traits::net::{Method, NetHandler, NetProvider, Request};
use blitz_traits::shell::{ClipboardError, ColorScheme, ShellProvider, Viewport};
use blitz_traits::time::Timestamp;
use egui::{pos2, vec2, Event, EventFilter, Id, Pos2, Rect, Sense, Ui};
use keyboard_types::{Code, Key, Location, Modifiers, NamedKey};
use std::collections::VecDeque;
use std::panic::AssertUnwindSafe;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How large a stylesheet or picture may be.
const MAX_BYTES: u64 = 20 << 20;
/// How many are fetched at a time.
const FETCHERS: usize = 8;

/// Where a page leads to.
pub enum Go {
    To { url: String, new_tab: bool },
    /// A form that sends data, which a browser has to.
    Form,
}

/// What a page's thread is told.
enum Cmd {
    /// Size in pixels, pixels a point, zoom, dark.
    View((u32, u32), f32, f32, bool),
    Move(Pos2, bool),
    Down(Pos2),
    Up(Pos2),
    Leave,
    Wheel(Pos2, egui::Vec2),
    Key(Key, Modifiers),
    Paste(String),
    /// Something came in, or changed.
    Wake,
    Close,
}

/// What a page's thread tells.
#[derive(Default)]
struct Shared {
    frame: Option<egui::ColorImage>,
    go: Vec<Go>,
    copy: Option<String>,
    cursor: Option<cursor_icon::CursorIcon>,
    /// The link under the pointer.
    link: Option<String>,
    /// The engine tripped up.
    failed: bool,
    /// When it was last on screen.
    seen: Option<Instant>,
}

type Share = Arc<Mutex<Shared>>;

fn lock(s: &Share) -> std::sync::MutexGuard<'_, Shared> {
    s.lock().unwrap_or_else(|e| e.into_inner())
}

/// A page, on its thread.
pub struct PageView {
    pub url: String,
    html: Arc<str>,
    tx: Sender<Cmd>,
    shared: Share,
    closed: Arc<AtomicBool>,
    tex: Option<egui::TextureHandle>,
    view: Option<((u32, u32), f32, f32, bool)>,
    down: bool,
    /// Where the pointer is, over the page.
    over: Option<Pos2>,
    /// The link its menu is for.
    menu: Option<String>,
    /// Stretched to its room, on a canvas.
    pub fits: bool,
}

impl Drop for PageView {
    fn drop(&mut self) {
        self.closed.store(true, Ordering::Relaxed);
        let _ = self.tx.send(Cmd::Close);
    }
}

/// What to fetch, and who wants it.
type Job = (String, Box<dyn NetHandler>);

/// Fetches what a page is made of.
struct Net {
    /// What is left to fetch, and how many threads are at it.
    queue: Arc<Mutex<(VecDeque<Job>, usize)>>,
    closed: Arc<AtomicBool>,
}

impl NetProvider for Net {
    fn fetch(&self, _doc: usize, req: Request, handler: Box<dyn NetHandler>) {
        let url = req.url.to_string();
        // (Never the computer's own files.)
        if req.method != Method::GET || !matches!(req.url.scheme(), "http" | "https" | "data") {
            handler.error(url, "not fetched".into());
            return;
        }
        let Ok(mut q) = self.queue.lock() else { return };
        q.0.push_back((url, handler));
        if q.1 >= FETCHERS {
            return;
        }
        q.1 += 1;
        let (queue, closed) = (self.queue.clone(), self.closed.clone());
        std::thread::spawn(move || loop {
            let job = {
                let Ok(mut q) = queue.lock() else { return };
                let job = if closed.load(Ordering::Relaxed) { None } else { q.0.pop_front() };
                if job.is_none() {
                    q.1 -= 1;
                }
                job
            };
            let Some((url, handler)) = job else { return };
            match load(&url) {
                Ok((at, b)) => handler.bytes(at, b.into()),
                Err(e) => handler.error(url, e),
            }
        });
    }
}

/// What is at a URL, and where that turned out to be.
fn load(url: &str) -> Result<(String, Vec<u8>), String> {
    use ureq::ResponseExt;
    if url.starts_with("data:") {
        let d = data_url::DataUrl::process(url).map_err(|e| format!("{e:?}"))?;
        return Ok((url.to_string(), d.decode_to_vec().map_err(|e| format!("{e:?}"))?.0));
    }
    europium::net::allowed()?;
    let mut r = super::web::agent().get(url).header("User-Agent", super::web::USER_AGENT).call().map_err(|e| e.to_string())?;
    let at = r.get_uri().to_string();
    Ok((at, r.body_mut().with_config().limit(MAX_BYTES).read_to_vec().map_err(|e| e.to_string())?))
}

struct Nav(Share);

impl NavigationProvider for Nav {
    fn navigate_to(&self, o: NavigationOptions) {
        let url = o.url.to_string();
        let go = if o.method == Method::GET { Go::To { url, new_tab: false } } else { Go::Form };
        lock(&self.0).go.push(go);
    }
}

struct Shell {
    tx: Mutex<Sender<Cmd>>,
    shared: Share,
    dirty: Arc<AtomicBool>,
}

impl ShellProvider for Shell {
    fn request_redraw(&self) {
        if !self.dirty.swap(true, Ordering::Relaxed)
            && let Ok(tx) = self.tx.lock()
        {
            let _ = tx.send(Cmd::Wake);
        }
    }

    fn set_clipboard_text(&self, text: String) -> Result<(), ClipboardError> {
        lock(&self.shared).copy = Some(text);
        Ok(())
    }
}

/// A page's thread.
fn run(html: &str, base: &str, rx: &Receiver<Cmd>, tx: Sender<Cmd>, shared: &Share, closed: &Arc<AtomicBool>, ctx: &egui::Context) {
    let born = Instant::now();
    let dirty = Arc::new(AtomicBool::new(true));
    // Nothing to lay out before its size is known.
    let mut view = loop {
        match rx.recv() {
            Ok(Cmd::View(size, scale, zoom, dark)) => break (size, scale, zoom, dark),
            Ok(Cmd::Close) | Err(_) => return,
            Ok(_) => {}
        }
    };
    let viewport = |(size, scale, zoom, dark): ((u32, u32), f32, f32, bool)| {
        let mut v = Viewport::new(size.0, size.1, scale, if dark { ColorScheme::Dark } else { ColorScheme::Light });
        v.set_zoom(zoom);
        v
    };
    let mut doc = HtmlDocument::from_html(
        html,
        DocumentConfig {
            viewport: Some(viewport(view)),
            base_url: Some(base.to_string()),
            net_provider: Some(Arc::new(Net { queue: Arc::default(), closed: closed.clone() })),
            navigation_provider: Some(Arc::new(Nav(shared.clone()))),
            shell_provider: Some(Arc::new(Shell { tx: Mutex::new(tx), shared: shared.clone(), dirty: dirty.clone() })),
            ..Default::default()
        },
    );
    let mut fragment = base.split_once('#').map(|x| x.1.to_string()).filter(|f| !f.is_empty());
    let mut renderer: Option<(VelloCpuImageRenderer, (u32, u32))> = None;
    let mut buttons = MouseEventButtons::None;
    let mut last = None::<Instant>;
    loop {
        // Motion goes on only while it is seen.
        let seen = lock(shared).seen.is_some_and(|t| t.elapsed() < Duration::from_secs(1));
        let moving = seen && doc.is_animating();
        let wait = if dirty.load(Ordering::Relaxed) { Duration::ZERO } else if moving { Duration::from_millis(40) } else { Duration::from_millis(500) };
        let mut first = match rx.recv_timeout(wait) {
            Ok(c) => Some(c),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => return,
        };
        let mut touched = false;
        while let Some(cmd) = first.take().or_else(|| rx.try_recv().ok()) {
            let now = Timestamp::from_duration(born.elapsed());
            let scroll = doc.viewport_scroll();
            let coords = |p: Pos2| {
                let (x, y) = (p.x / view.2, p.y / view.2);
                PointerCoords { page_x: x + scroll.x as f32, page_y: y + scroll.y as f32, screen_x: x, screen_y: y, client_x: x, client_y: y }
            };
            let pointer = |p: Pos2, buttons: MouseEventButtons, mods: Modifiers| BlitzPointerEvent {
                id: BlitzPointerId::MOUSE,
                is_primary: true,
                coords: coords(p),
                button: MouseEventButton::Main,
                buttons,
                mods,
                details: PointerDetails::default(),
                element: Default::default(),
                active_pointers: Arc::default(),
            };
            let none = Modifiers::default();
            let event = match cmd {
                Cmd::Close => return,
                Cmd::Wake => None,
                Cmd::View(size, scale, zoom, dark) => {
                    view = (size, scale, zoom, dark);
                    doc.set_viewport(viewport(view));
                    touched = true;
                    None
                }
                Cmd::Move(p, held) => {
                    buttons = if held { MouseEventButtons::Primary } else { MouseEventButtons::None };
                    Some(UiEventData::PointerMove(pointer(p, buttons, none)))
                }
                Cmd::Down(p) => {
                    buttons = MouseEventButtons::Primary;
                    touched = true;
                    Some(UiEventData::PointerDown(pointer(p, buttons, none)))
                }
                Cmd::Up(p) => {
                    buttons = MouseEventButtons::None;
                    touched = true;
                    Some(UiEventData::PointerUp(pointer(p, buttons, none)))
                }
                Cmd::Leave => Some(UiEventData::PointerLeave(pointer(Pos2::ZERO, buttons, none))),
                Cmd::Wheel(p, d) => {
                    touched = true;
                    Some(UiEventData::Wheel(BlitzWheelEvent {
                        delta: BlitzWheelDelta::Pixels((d.x / view.2) as f64, (d.y / view.2) as f64),
                        phase: BlitzWheelPhase::Moved,
                        source: BlitzWheelSource::Wheel,
                        coords: coords(p),
                        buttons,
                        mods: none,
                        element: Default::default(),
                    }))
                }
                Cmd::Key(key, mods) => {
                    touched = true;
                    let typing = doc.get_focussed_node_id().and_then(|n| doc.get_node(n)).and_then(|n| n.element_data()).is_some_and(|e| e.text_input_data().is_some());
                    let line = 40.0;
                    let page = view.0.1 as f64 / (view.1 * view.2) as f64 - line;
                    // (Scrolls like the wheel: up is more than 0.)
                    let by = match &key {
                        _ if typing => None,
                        Key::Named(NamedKey::ArrowDown) => Some(-line),
                        Key::Named(NamedKey::ArrowUp) => Some(line),
                        Key::Named(NamedKey::PageDown) => Some(-page),
                        Key::Named(NamedKey::PageUp) => Some(page),
                        Key::Named(NamedKey::Home) => Some(1e9),
                        Key::Named(NamedKey::End) => Some(-1e9),
                        Key::Character(c) if c == " " => Some(if mods.contains(Modifiers::SHIFT) { page } else { -page }),
                        _ => None,
                    };
                    if let Some(by) = by {
                        doc.scroll_viewport_by(0.0, by);
                        None
                    } else {
                        let text = match &key {
                            Key::Character(c) => Some(c.as_str().into()),
                            _ => None,
                        };
                        Some(UiEventData::KeyDown(BlitzKeyEvent { key, code: Code::Unidentified, modifiers: mods, location: Location::Standard, is_auto_repeating: false, is_composing: false, state: KeyState::Pressed, text }))
                    }
                }
                Cmd::Paste(t) => {
                    touched = true;
                    Some(UiEventData::Paste(t))
                }
            };
            if let Some(e) = event {
                doc.handle_ui_event(UiEvent::new(e, now));
            }
        }
        // What the pointer is on.
        {
            let mut at = doc.get_hover_node_id();
            let mut link = None;
            while let Some(n) = at.and_then(|id| doc.get_node(id)) {
                if let Some(href) = n.element_data().filter(|e| e.name.local == blitz_dom::local_name!("a")).and_then(|e| e.attr(blitz_dom::local_name!("href"))) {
                    link = doc.base_url().join(href).ok().filter(|u| matches!(u.scheme(), "http" | "https")).map(|u| u.to_string());
                    break;
                }
                at = n.parent;
            }
            let cursor = doc.get_cursor();
            let mut s = lock(shared);
            if s.link != link || s.cursor != cursor || s.copy.is_some() || !s.go.is_empty() {
                s.link = link;
                s.cursor = cursor;
                ctx.request_repaint();
            }
        }
        if !(dirty.swap(false, Ordering::Relaxed) || touched || moving) {
            continue;
        }
        doc.resolve_and_settle(Timestamp::from_duration(born.elapsed()), None);
        // Not without its styles.
        if doc.has_pending_critical_resources() {
            continue;
        }
        if let Some(f) = fragment.take() {
            doc.scroll_to_fragment(&f);
            doc.resolve_and_settle(Timestamp::from_duration(born.elapsed()), None);
        }
        let (w, h) = view.0;
        if renderer.as_ref().is_none_or(|r| r.1 != (w, h)) {
            renderer = Some((VelloCpuImageRenderer::new(w, h), (w, h)));
        }
        if let Some((r, _)) = &mut renderer {
            let mut buf = vec![];
            r.reset();
            r.render_to_vec(|scene| blitz_paint::paint_scene(scene, &mut doc, (view.1 * view.2) as f64, w, h, 0, 0), &mut buf);
            let image = egui::ColorImage::from_rgba_premultiplied([w as usize, h as usize], &buf);
            lock(shared).frame = Some(image);
            ctx.request_repaint();
        }
        // No more often than a screen shows it.
        if let Some(t) = last
            && let Some(rest) = Duration::from_millis(12).checked_sub(t.elapsed())
        {
            std::thread::sleep(rest);
        }
        last = Some(Instant::now());
    }
}

impl PageView {
    /// The page `html`, from `base`.
    pub fn new(ctx: &egui::Context, url: &str, base: &str, html: Arc<str>) -> PageView {
        let (tx, rx) = std::sync::mpsc::channel();
        let shared = Share::default();
        let closed = Arc::new(AtomicBool::new(false));
        let source = html.clone();
        let (s, c, cl, t, b) = (shared.clone(), ctx.clone(), closed.clone(), tx.clone(), base.to_string());
        // (Deeply nested pages take a deep stack.)
        let spawned = std::thread::Builder::new().name("web page".into()).stack_size(256 << 20).spawn(move || {
            if std::panic::catch_unwind(AssertUnwindSafe(|| run(&html, &b, &rx, t, &s, &cl, &c))).is_err() {
                lock(&s).failed = true;
                c.request_repaint();
            }
        });
        if spawned.is_err() {
            lock(&shared).failed = true;
        }
        PageView { url: url.to_string(), html: source, tx, shared, closed, tex: None, view: None, down: false, over: None, menu: None, fits: false }
    }

    /// Whether the page was fetched again since.
    pub fn stale(&self, html: &Arc<str>) -> bool {
        !Arc::ptr_eq(&self.html, html)
    }

    /// Whether the engine tripped up on the page.
    pub fn failed(&self) -> bool {
        lock(&self.shared).failed
    }

    /// Whether the page has been drawn yet, and the link under the pointer.
    #[cfg(test)]
    pub fn state(&self) -> (bool, Option<String>) {
        (self.tex.is_some(), lock(&self.shared).link.clone())
    }

    /// Show the page in all the room there is.
    pub fn show(&mut self, ui: &mut Ui, p: &Palette, zoom: f32, id: Id) -> Vec<Go> {
        self.show_in(ui, p, zoom, id, true)
    }

    /// Show the page, `live` or only to look at.
    pub fn show_in(&mut self, ui: &mut Ui, p: &Palette, zoom: f32, id: Id, live: bool) -> Vec<Go> {
        let rect = ui.available_rect_before_wrap();
        let resp = ui.interact(rect, id, if live { Sense::click_and_drag() } else { Sense::empty() });
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Document, true, "Web page"));
        let scale = ui.ctx().pixels_per_point();
        let px = |v: f32| ((v * scale).round() as u32).clamp(1, 8192);
        let view = ((px(rect.width()), px(rect.height())), scale, zoom, p.dark);
        if self.view != Some(view) {
            self.view = Some(view);
            let _ = self.tx.send(Cmd::View(view.0, view.1, view.2, view.3));
        }
        let (frame, mut go, copy, cursor, link) = {
            let mut s = lock(&self.shared);
            s.seen = Some(Instant::now());
            (s.frame.take(), std::mem::take(&mut s.go), s.copy.take(), s.cursor, s.link.clone())
        };
        if let Some(t) = copy {
            ui.ctx().copy_text(t);
        }
        if let Some(f) = frame {
            match &mut self.tex {
                Some(t) => t.set(f, egui::TextureOptions::LINEAR),
                None => self.tex = Some(ui.ctx().load_texture("web-page", f, egui::TextureOptions::LINEAR)),
            }
        }
        match &self.tex {
            Some(t) => {
                let painter = ui.painter_at(rect);
                painter.rect_filled(rect, 0.0, egui::Color32::WHITE);
                // (Until it is drawn at a new size, the old one is stretched.)
                let r = if self.fits { rect } else { Rect::from_min_size(rect.min, t.resolution_vec2() / scale) };
                painter.image(t.id(), r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), egui::Color32::WHITE);
            }
            None => {
                ui.put(Rect::from_center_size(rect.center(), vec2(24.0, 24.0)), egui::Spinner::new());
            }
        }

        if !live {
            return go;
        }

        // The pointer.
        let at = |q: Pos2| (q - rect.min).to_pos2();
        let mods = ui.input(|i| i.modifiers);
        if let Some(q) = resp.hover_pos().or(resp.interact_pointer_pos()) {
            if self.over != Some(q) {
                self.over = Some(q);
                let _ = self.tx.send(Cmd::Move(at(q), self.down));
            }
            let d = ui.input(|i| i.smooth_scroll_delta());
            if d != egui::Vec2::ZERO && resp.hovered() && !mods.command {
                let _ = self.tx.send(Cmd::Wheel(at(q), d));
            }
            ui.ctx().set_cursor_icon(match cursor {
                Some(cursor_icon::CursorIcon::Pointer) => egui::CursorIcon::PointingHand,
                Some(cursor_icon::CursorIcon::Text) => egui::CursorIcon::Text,
                _ => egui::CursorIcon::Default,
            });
        } else if self.over.take().is_some() {
            let _ = self.tx.send(Cmd::Leave);
        }
        let elsewhere = mods.command && link.is_some();
        if resp.hovered() && ui.input(|i| i.pointer.primary_pressed()) {
            resp.request_focus();
            if !elsewhere && let Some(q) = resp.interact_pointer_pos().or(resp.hover_pos()) {
                self.down = true;
                let _ = self.tx.send(Cmd::Move(at(q), false));
                let _ = self.tx.send(Cmd::Down(at(q)));
            }
        }
        if self.down && !ui.input(|i| i.pointer.primary_down()) {
            self.down = false;
            if let Some(q) = ui.input(|i| i.pointer.latest_pos()) {
                let _ = self.tx.send(Cmd::Up(at(q)));
            }
        }
        // With Ctrl, or the middle button, a link opens in a new tab.
        if let Some(url) = &link
            && ((elsewhere && resp.clicked()) || resp.middle_clicked())
        {
            go.push(Go::To { url: url.clone(), new_tab: true });
        }
        if resp.secondary_clicked() {
            self.menu = link.clone();
        }
        resp.context_menu(|ui| {
            if let Some(url) = &self.menu {
                if ui.button(tr("Open link in new tab")).clicked() {
                    go.push(Go::To { url: url.clone(), new_tab: true });
                    ui.close();
                }
                if ui.button(tr("Open link in default browser")).clicked() {
                    ui.ctx().open_url(egui::OpenUrl::new_tab(url));
                    ui.close();
                }
                if ui.button(tr("Copy link address")).clicked() {
                    ui.ctx().copy_text(url.clone());
                    ui.close();
                }
                ui.separator();
            }
            if ui.button(tr("Copy")).clicked() {
                let _ = self.tx.send(Cmd::Key(Key::Character("c".into()), Modifiers::CONTROL));
                ui.close();
            }
        });

        // The keyboard.
        if resp.has_focus() {
            ui.memory_mut(|m| m.set_focus_lock_filter(id, EventFilter { tab: true, horizontal_arrows: true, vertical_arrows: true, escape: false }));
            for e in ui.input(|i| i.filtered_events(&EventFilter { tab: true, horizontal_arrows: true, vertical_arrows: true, escape: false })) {
                let cmd = match e {
                    Event::Text(t) => Some(Cmd::Key(Key::Character(t.as_str().into()), Modifiers::default())),
                    Event::Paste(t) => Some(Cmd::Paste(t)),
                    Event::Copy => Some(Cmd::Key(Key::Character("c".into()), Modifiers::CONTROL)),
                    Event::Cut => Some(Cmd::Key(Key::Character("x".into()), Modifiers::CONTROL)),
                    Event::Key { key, pressed: true, modifiers, .. } => named(key, modifiers.command).map(|k| {
                        let mut m = Modifiers::default();
                        m.set(Modifiers::SHIFT, modifiers.shift);
                        m.set(Modifiers::CONTROL, modifiers.command);
                        Cmd::Key(k, m)
                    }),
                    _ => None,
                };
                if let Some(c) = cmd {
                    let _ = self.tx.send(c);
                }
            }
        }
        go
    }
}

/// Keys a page takes, other than what they type.
fn named(key: egui::Key, ctrl: bool) -> Option<Key> {
    Some(match key {
        egui::Key::A if ctrl => Key::Character("a".into()),
        egui::Key::Enter => Key::Named(NamedKey::Enter),
        egui::Key::Tab => Key::Named(NamedKey::Tab),
        egui::Key::Backspace => Key::Named(NamedKey::Backspace),
        egui::Key::Delete => Key::Named(NamedKey::Delete),
        egui::Key::ArrowUp => Key::Named(NamedKey::ArrowUp),
        egui::Key::ArrowDown => Key::Named(NamedKey::ArrowDown),
        egui::Key::ArrowLeft => Key::Named(NamedKey::ArrowLeft),
        egui::Key::ArrowRight => Key::Named(NamedKey::ArrowRight),
        egui::Key::PageUp => Key::Named(NamedKey::PageUp),
        egui::Key::PageDown => Key::Named(NamedKey::PageDown),
        egui::Key::Home => Key::Named(NamedKey::Home),
        egui::Key::End => Key::Named(NamedKey::End),
        _ => return None,
    })
}
