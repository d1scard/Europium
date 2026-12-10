//! Settings, laid out like the original's settings window: a 250 px
//! navigation column (search box, "Options" and "Core plugins" groups with
//! icons) and a scrolling page of setting groups (rounded #232323 cards,
//! 20 px item padding, 1 px dividers, right-aligned controls).
//!
//! Opens in its own OS window when "Open settings in new window" is on (the
//! original's default) and the platform supports it, otherwise as a modal.
//! Every value is read from and written to the same vault config files the
//! original uses (`app.json`, `appearance.json`, `core-plugins.json`,
//! `hotkeys.json` and the plugin data files), so vaults stay compatible.

use europium::i18n::tr;
use super::anim;
use super::commands;
use super::icons::{self, Btn, Icon};
use super::theme::{self, Palette};
use super::{Action, Workspace};
use egui::{Color32, CornerRadius, Id, Rect, Sense, Stroke, Ui, Vec2, pos2, vec2};
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::sync::Arc;

// ---- navigation -----------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum Tab {
    #[default]
    General,
    Appearance,
    Interface,
    Editor,
    Files,
    Hotkeys,
    CorePlugins,
    Backlinks,
    CommandPalette,
    DailyNotes,
    QuickSwitcher,
    FileRecovery,
    NoteComposer,
    PagePreview,
    Templates,
    UniqueNote,
    WebViewer,
    Canvas,
}

const OPTIONS: [Tab; 7] = [Tab::General, Tab::Appearance, Tab::Interface, Tab::Editor, Tab::Files, Tab::Hotkeys, Tab::CorePlugins];
const PLUGIN_TABS: [Tab; 11] = [Tab::Backlinks, Tab::Canvas, Tab::CommandPalette, Tab::DailyNotes, Tab::FileRecovery, Tab::NoteComposer, Tab::PagePreview, Tab::QuickSwitcher, Tab::Templates, Tab::UniqueNote, Tab::WebViewer];

impl Tab {
    fn label(self) -> &'static str {
        match self {
            Tab::General => "General",
            Tab::Appearance => "Appearance",
            Tab::Interface => "Interface",
            Tab::Editor => "Editor",
            Tab::Files => "Files and links",
            Tab::Hotkeys => "Hotkeys",
            Tab::CorePlugins => "Core plugins",
            Tab::Backlinks => "Backlinks",
            Tab::CommandPalette => "Command palette",
            Tab::DailyNotes => "Daily notes",
            Tab::QuickSwitcher => "Quick switcher",
            Tab::FileRecovery => "File recovery",
            Tab::NoteComposer => "Note composer",
            Tab::Templates => "Templates",
            Tab::UniqueNote => "Unique note creator",
            Tab::WebViewer => "Web viewer",
            Tab::Canvas => "Canvas",
            Tab::PagePreview => "Page preview",
        }
    }

    fn icon(self) -> Icon {
        Icon::Named(match self {
            Tab::General => "circle-user",
            Tab::Appearance => "palette",
            Tab::Interface => "monitor",
            Tab::Editor => "pen-line",
            Tab::Files => "folder-cog",
            Tab::Hotkeys => "command",
            Tab::CorePlugins => "toy-brick",
            Tab::Backlinks => "link-in",
            Tab::CommandPalette => "terminal",
            Tab::DailyNotes => "calendar",
            Tab::QuickSwitcher => "file-search",
            Tab::FileRecovery => "history",
            Tab::NoteComposer => "merge",
            Tab::Templates => "files",
            Tab::UniqueNote => "file-clock",
            Tab::WebViewer => "globe",
            Tab::Canvas => "layout-dashboard",
            Tab::PagePreview => "scan-eye",
        })
    }

    /// The core plugin a plugin tab belongs to (shown only while enabled).
    fn plugin(self) -> Option<&'static str> {
        match self {
            Tab::Backlinks => Some("backlink"),
            Tab::CommandPalette => Some("command-palette"),
            Tab::DailyNotes => Some("daily-notes"),
            Tab::QuickSwitcher => Some("switcher"),
            Tab::FileRecovery => Some("file-recovery"),
            Tab::NoteComposer => Some("note-composer"),
            Tab::Templates => Some("templates"),
            Tab::UniqueNote => Some("zk-prefixer"),
            Tab::WebViewer => Some("webviewer"),
            Tab::Canvas => Some("canvas"),
            Tab::PagePreview => Some("page-preview"),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Sub {
    Font(&'static str, &'static str),
    Ribbon,
    Excluded,
    Snippets,
}

#[derive(Clone, Default)]
struct State {
    tab: Tab,
    /// Language picked but not yet applied (needs a relaunch).
    language: Option<String>,
    search: String,
    /// Command waiting for a key press to bind.
    capture: Option<&'static str>,
    hotkey_filter: String,
    sub: Option<Sub>,
    sub_query: String,
    fonts: Option<Arc<Vec<String>>>,
    /// Text being edited, so a half-typed value is not lost between frames.
    texts: HashMap<String, String>,
    /// Plugin data files, loaded once per opening.
    plugin: HashMap<&'static str, Map<String, Value>>,
    /// Scroll to (and flash) this setting after a search result is picked.
    reveal: Option<(Tab, String, f64)>,
}

fn state_id() -> Id {
    Id::unique("settings-state")
}

// ---- stores ---------------------------------------------------------------

fn plugin_defaults(file: &str) -> Value {
    match file {
        "daily-notes.json" => json!({"format": "", "folder": "", "template": "", "autorun": false}),
        "templates.json" => json!({"folder": "", "dateFormat": "", "timeFormat": ""}),
        "switcher.json" => json!({"showExistingOnly": false, "showAttachments": true, "showAllFileTypes": false}),
        "command-palette.json" => json!({"pinned": []}),
        "file-recovery.json" => json!({"intervalMinutes": 5, "keepDays": 7}),
        "note-composer.json" => json!({"template": "", "replacementText": "link", "askBeforeMerging": true}),
        _ => json!({}),
    }
}

fn plugin_get(ws: &Workspace, st: &mut State, file: &'static str, key: &str) -> Value {
    let m = st.plugin.entry(file).or_insert_with(|| {
        europium::config::read_object(&ws.vault.config_dir().join(file)).unwrap_or_default()
    });
    m.get(key).cloned().unwrap_or_else(|| plugin_defaults(file).get(key).cloned().unwrap_or(Value::Null))
}

fn plugin_set(ws: &mut Workspace, st: &mut State, file: &'static str, key: &str, v: Value) {
    let r = europium::config::edit_object(&ws.vault.config_dir().join(file), |m| {
        m.insert(key.to_string(), v);
    });
    match r {
        Ok(m) => {
            st.plugin.insert(file, m);
        }
        Err(e) => ws.notice(format!("Could not save settings: {e}")),
    }
}

#[derive(Clone, Copy)]
enum Store {
    App,
    Appearance,
    Core,
}

fn file(ws: &mut Workspace, s: Store) -> &mut europium::config::SettingsFile {
    match s {
        Store::App => &mut ws.config.app,
        Store::Appearance => &mut ws.config.appearance,
        Store::Core => &mut ws.config.core_plugins,
    }
}

fn get(ws: &mut Workspace, s: Store, key: &str) -> Value {
    file(ws, s).get(key)
}

fn set(ws: &mut Workspace, s: Store, key: &str, v: Value) {
    if let Err(e) = file(ws, s).set(key, v) {
        ws.notice(format!("Could not save settings: {e}"));
    }
}

// ---- colors that only controls use ---------------------------------------

/// `--interactive-normal` / `--interactive-hover`.
pub(super) fn interactive(p: &Palette, hover: bool) -> Color32 {
    match (p.dark, hover) {
        (true, false) => Color32::from_rgb(0x33, 0x33, 0x33),
        (true, true) => Color32::from_rgb(0x3f, 0x3f, 0x3f),
        (false, false) => Color32::WHITE,
        (false, true) => Color32::from_rgb(0xfa, 0xfa, 0xfa),
    }
}

/// `--background-modifier-border-hover`: the off toggle and slider track.
pub(super) fn track(p: &Palette) -> Color32 {
    if p.dark { Color32::from_rgb(0x3f, 0x3f, 0x3f) } else { Color32::from_rgb(0xda, 0xda, 0xda) }
}

// ---- page builder ---------------------------------------------------------

/// One control of a setting row.
enum Ctl {
    Toggle(bool),
    Button(String, bool),
    Dropdown(String, Vec<(String, String)>),
    Text(String, &'static str),
    /// A slider; `label` shows the value another way than as a number.
    Slider { value: f32, min: f32, max: f32, step: f32, label: Option<String> },
    Icon(Icon, &'static str),
    Chevron(Option<String>),
    Hotkeys(Vec<String>, bool),
    Color(Color32),
}

#[derive(Default)]
struct Out {
    clicked: Option<usize>,
    toggled: Option<bool>,
    picked: Option<String>,
    text: Option<String>,
    slid: Option<f32>,
    chip_removed: Option<usize>,
    color: Option<Color32>,
    row: bool,
}

/// A search hit: tab, setting name.
type Hit = (Tab, String);

struct Page<'a> {
    ui: &'a mut Ui,
    p: &'a Palette,
    tab: Tab,
    /// Only record names (search), paint nothing.
    collect: Option<&'a mut Vec<Hit>>,
    query: String,
    x: f32,
    w: f32,
    y: f32,
    card: Option<(egui::layers::ShapeIdx, f32)>,
    items_in_card: usize,
    heading: Option<String>,
    groups: usize,
    reveal: Option<(String, f64)>,
    /// Name of the row being drawn (accessible label for its controls).
    cur: String,
}

impl<'a> Page<'a> {
    fn heading(&mut self, name: &str) {
        self.close_card();
        self.heading = Some(tr(name));
    }

    fn close_card(&mut self) {
        if let Some((idx, top)) = self.card.take() {
            let r = Rect::from_min_max(pos2(self.x, top), pos2(self.x + self.w, self.y));
            self.ui.painter().set(idx, egui::Shape::rect_filled(r, 12.0, self.p.bg_primary_alt));
            self.groups += 1;
        }
        self.items_in_card = 0;
    }

    fn open_card(&mut self) {
        if self.card.is_some() {
            return;
        }
        if self.groups > 0 {
            self.y += 24.0;
        }
        if let Some(h) = self.heading.take() {
            let g = self.ui.painter().layout_no_wrap(h, theme::weight(self.ui, "bold", 15.0), self.p.text_normal);
            theme::paint_line(self.ui.painter(), g, self.x + 16.0, self.y, 19.5, self.p.text_normal);
            self.y += 19.5 + 16.0;
        }
        let idx = self.ui.painter().add(egui::Shape::Noop);
        self.card = Some((idx, self.y));
    }

    fn matches(&self, name: &str, desc: &str) -> bool {
        self.query.is_empty() || name.to_lowercase().contains(&self.query) || desc.to_lowercase().contains(&self.query)
    }

    fn size(&self, c: &Ctl) -> Vec2 {
        let text_w = |s: &str, size: f32| self.ui.painter().layout_no_wrap(s.to_string(), theme::body(size), Color32::WHITE).size().x;
        match c {
            Ctl::Toggle(_) => vec2(40.0, 22.0),
            Ctl::Button(l, _) => vec2(text_w(l, 13.0) + 24.0, 30.0),
            Ctl::Dropdown(l, _) => vec2((text_w(l, 13.0) + 10.4 + 31.2).ceil(), 30.0),
            Ctl::Text(..) => vec2(214.0, 30.0),
            Ctl::Slider { value, step, label, .. } => vec2(text_w(&label.clone().unwrap_or_else(|| fmt_num(*value, *step)), 13.0) + 8.0 + 100.0, 18.0),
            Ctl::Icon(..) => vec2(24.0, 24.0),
            Ctl::Chevron(v) => vec2(v.as_ref().map(|v| text_w(v, 13.0) + 8.0).unwrap_or(0.0) + 16.0, 16.0),
            Ctl::Hotkeys(chips, capturing) => {
                let mut w: f32 = chips.iter().map(|c| text_w(c, 12.0) + 12.0 + 16.0).sum::<f32>() + 4.0 * chips.len().saturating_sub(1) as f32;
                if *capturing {
                    w += text_w("Press hotkey...", 12.0) + 12.0 + if chips.is_empty() { 0.0 } else { 4.0 };
                }
                vec2(w, 20.0)
            }
            Ctl::Color(_) => vec2(26.0, 22.0),
        }
    }

    /// A setting row. `desc` may hold several lines; `accent` is appended
    /// as a bold accent line (the original's "looks like this" preview).
    fn item(&mut self, name: &str, desc: &str, ctls: Vec<Ctl>) -> Out {
        self.item_ex(name, desc, None, ctls)
    }

    fn item_ex(&mut self, name: &str, desc: &str, accent: Option<(&str, String)>, ctls: Vec<Ctl>) -> Out {
        let (name_t, desc_t) = (tr(name), tr(desc));
        let (name, desc) = (name_t.as_str(), desc_t.as_str());
        let accent_t = accent.as_ref().map(|a| tr(a.0));
        let accent = accent.map(|(_, v)| (accent_t.as_deref().unwrap_or(""), v));
        let ctls: Vec<Ctl> = ctls
            .into_iter()
            .map(|c| match c {
                Ctl::Button(l, cta) => Ctl::Button(tr(&l), cta),
                Ctl::Dropdown(l, o) => Ctl::Dropdown(tr(&l), o.into_iter().map(|(v, l)| (v, tr(&l))).collect()),
                c => c,
            })
            .collect();
        let mut out = Out::default();
        if !self.matches(name, desc) {
            return out;
        }
        if let Some(c) = self.collect.as_deref_mut() {
            c.push((self.tab, name.to_string()));
            return out;
        }
        self.open_card();
        let p = *self.p;
        let navigable = ctls.iter().any(|c| matches!(c, Ctl::Chevron(_)));
        let sizes: Vec<Vec2> = ctls.iter().map(|c| self.size(c)).collect();
        let ctl_w = sizes.iter().map(|s| s.x).sum::<f32>() + 8.0 * sizes.len().saturating_sub(1) as f32;
        let ctl_h = sizes.iter().map(|s| s.y).fold(0.0, f32::max);
        let inner = self.w - 40.0;
        // On narrow pages the controls go on their own line below the text.
        let beside = inner - ctl_w - if ctls.is_empty() { 0.0 } else { 16.0 };
        let stacked = !ctls.is_empty() && beside < 180.0;
        let info_w = if stacked { inner } else { beside };

        let mut job = egui::text::LayoutJob::default();
        job.wrap.max_width = info_w;
        job.append(name, 0.0, egui::TextFormat { font_id: theme::body(13.0), color: p.text_normal, line_height: Some(16.9), ..Default::default() });
        let name_g = self.ui.painter().layout_job(job);
        let desc_g = (!desc.is_empty() || accent.is_some()).then(|| {
            let mut job = egui::text::LayoutJob::default();
            job.wrap.max_width = info_w;
            let f = egui::TextFormat { font_id: theme::body(12.0), color: p.text_muted, line_height: Some(15.6), ..Default::default() };
            job.append(desc, 0.0, f.clone());
            if let Some((lead, v)) = &accent {
                job.append(&format!("{}{lead}", if desc.is_empty() { "" } else { "\n" }), 0.0, f.clone());
                job.append(v, 0.0, egui::TextFormat { font_id: theme::weight(self.ui, "bold", 12.0), color: p.text_accent, ..f });
            }
            self.ui.painter().layout_job(job)
        });
        let name_h = name_g.rows.len() as f32 * 16.9;
        let desc_h = desc_g.as_ref().map(|g| 4.0 + g.rows.len() as f32 * 15.6).unwrap_or(0.0);
        let info_h = name_h + desc_h;
        let h = if stacked { 40.0 + info_h + 10.0 + ctl_h } else { 40.0 + info_h.max(ctl_h) };
        let rect = Rect::from_min_size(pos2(self.x, self.y), vec2(self.w, h));

        let first = self.items_in_card == 0;
        let id = Id::unique(("setting", self.tab.label(), name));
        let row = self.ui.interact(rect, id, if navigable { Sense::click() } else { Sense::hover() });
        if navigable {
            let label = tr(name);
            row.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));
        }
        // Navigable rows and a revealed search hit get the hover wash.
        let flash = self.reveal.as_ref().is_some_and(|(n, t)| n == name && self.ui.input(|i| i.time) - t < 1.2);
        if self.reveal.as_ref().is_some_and(|(n, _)| n == name) && flash {
            self.ui.scroll_to_rect(rect, Some(egui::Align::Center));
            self.ui.ctx().request_repaint();
        }
        let k = anim::ease(self.ui.ctx(), id.with("hover"), (navigable && row.hovered()) || flash, 0.15, anim::EASE_IN_OUT);
        if k > 0.0 {
            let cr = if first { CornerRadius { nw: 12, ne: 12, sw: 0, se: 0 } } else { CornerRadius::ZERO };
            self.ui.painter().rect_filled(rect, cr, icons::mix(p.bg_primary_alt, icons::over(p.bg_primary_alt, p.hover), k));
        }
        if navigable && row.clicked() {
            out.row = true;
        }
        if !first {
            self.ui.painter().rect_filled(Rect::from_min_size(pos2(rect.left() + 20.0, rect.top() - 1.0), vec2(self.w - 40.0, 1.0)), 0.0, p.border);
        }
        let ix = rect.left() + 20.0;
        let iy = rect.top() + 20.0;
        let info_top = iy;
        theme::paint_line(self.ui.painter(), name_g, ix, info_top, 16.9, p.text_normal);
        if let Some(g) = desc_g {
            theme::paint_line(self.ui.painter(), g, ix, info_top + name_h + 4.0, 15.6, p.text_muted);
        }

        // Controls, right-aligned; top-aligned except on navigable rows.
        let cy = if stacked {
            iy + info_h + 10.0
        } else if navigable {
            iy + (info_h - ctl_h).max(0.0) / 2.0
        } else {
            iy
        };
        self.cur = name.to_string();
        let mut x = if stacked { ix.max(rect.right() - 20.0 - ctl_w) } else { rect.right() - 20.0 - ctl_w };
        for (i, (c, s)) in ctls.into_iter().zip(sizes).enumerate() {
            let r = Rect::from_min_size(pos2(x, cy + (ctl_h - s.y) / 2.0), s);
            self.control(i, c, r, id.with(i), &mut out);
            x += s.x + 8.0;
        }
        self.y += h;
        self.items_in_card += 1;
        out
    }

    fn control(&mut self, i: usize, c: Ctl, r: Rect, id: Id, out: &mut Out) {
        let p = *self.p;
        let name = self.cur.clone();
        let ui = &mut *self.ui;
        match c {
            Ctl::Toggle(on) => {
                let resp = ui.interact(r, id, Sense::click());
                resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Switch, true, on, &name));
                let k = anim::ease(ui.ctx(), id, on, 0.15, anim::EASE_IN_OUT);
                ui.painter().rect_filled(r, 18.0, icons::mix(track(&p), p.accent, k));
                let pressed = resp.is_pointer_button_down_on();
                let grow = anim::ease(ui.ctx(), id.with("press"), pressed, 0.1, anim::EASE_IN_OUT);
                let tw = 18.0 + 4.0 * grow;
                let th = 18.0 + 4.0 * grow;
                let tx = r.left() + 2.0 + (40.0 - 18.0 - 4.0) * k - 4.0 * grow * k;
                let ty = r.top() + 2.0 - 2.0 * grow;
                let thumb = Rect::from_min_size(pos2(tx, ty), vec2(tw, th));
                ui.painter().rect_filled(thumb.translate(vec2(0.0, 1.0)), 18.0, Color32::from_black_alpha(38));
                ui.painter().rect_filled(thumb, 18.0, Color32::WHITE);
                if resp.clicked() {
                    out.toggled = Some(!on);
                }
            }
            Ctl::Button(label, cta) => {
                let resp = ui.interact(r, id, Sense::click());
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));
                let hover = anim::ease(ui.ctx(), id, resp.hovered(), 0.15, anim::EASE_IN_OUT);
                let (bg, fg) = if cta {
                    (icons::mix(p.accent, p.text_accent, hover), Color32::WHITE)
                } else {
                    (icons::mix(interactive(&p, false), interactive(&p, true), hover), p.text_normal)
                };
                input_box(ui, r, bg);
                let g = ui.painter().layout_no_wrap(label, theme::body(13.0), fg);
                let gx = r.center().x - g.size().x / 2.0;
                theme::paint_line(ui.painter(), g, gx, r.top() + 6.5, 16.9, fg);
                if resp.clicked() {
                    out.clicked = Some(i);
                }
            }
            Ctl::Dropdown(label, options) => {
                let resp = ui.interact(r, id, Sense::click());
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ComboBox, true, &label));
                let hover = anim::ease(ui.ctx(), id, resp.hovered(), 0.15, anim::EASE_IN_OUT);
                input_box(ui, r, icons::mix(interactive(&p, false), interactive(&p, true), hover));
                let g = ui.painter().layout_no_wrap(label.clone(), theme::body(13.0), p.text_normal);
                theme::paint_line(ui.painter(), g, r.left() + 10.4, r.top() + 6.5, 16.9, p.text_normal);
                let ir = Rect::from_min_size(pos2(r.right() - 8.0 - 16.0, r.center().y - 8.0), vec2(16.0, 16.0));
                icons::paint(ui.painter(), ir, Icon::ChevronsUpDown, p.text_normal.gamma_multiply(0.6));
                egui::Popup::menu(&resp).show(|ui| {
                    ui.set_min_width(r.width());
                    for (v, l) in &options {
                        if ui.add(egui::Button::new(l.as_str()).selected(*l == label)).clicked() {
                            out.picked = Some(v.clone());
                            ui.close();
                        }
                    }
                });
            }
            Ctl::Text(value, placeholder) => {
                let key = format!("{id:?}");
                let st_id = state_id();
                let mut st: State = ui.data(|d| d.get_temp(st_id)).unwrap_or_default();
                let mut buf = st.texts.get(&key).cloned().unwrap_or(value);
                let fill = p.form_field;
                ui.painter().rect_filled(r, 5.0, fill);
                let te = egui::TextEdit::singleline(&mut buf)
                    .id(id)
                    .frame(egui::Frame::NONE)
                    .font(theme::body(13.0))
                    .hint_text(egui::RichText::new(placeholder).color(p.text_faint))
                    .text_color(p.text_normal)
                    .align(egui::Align2::LEFT_CENTER);
                let resp = ui.put(r.shrink2(vec2(8.0, 4.0)), te).on_hover_cursor(egui::CursorIcon::Text);
                let focused = resp.has_focus();
                let hover = resp.hovered() || ui.rect_contains_pointer(r);
                let border = if focused {
                    if p.dark { Color32::from_rgb(0x55, 0x55, 0x55) } else { Color32::from_rgb(0xbd, 0xbd, 0xbd) }
                } else if hover {
                    p.border_hover
                } else {
                    p.border
                };
                ui.painter().rect_stroke(r, 5.0, Stroke::new(1.0, border), egui::StrokeKind::Inside);
                if focused {
                    ui.painter().rect_stroke(r.expand(1.0), 6.0, Stroke::new(2.0, p.accent.gamma_multiply(0.35)), egui::StrokeKind::Outside);
                }
                if resp.changed() {
                    out.text = Some(buf.clone());
                }
                if focused {
                    st.texts.insert(key, buf);
                } else {
                    st.texts.remove(&key);
                }
                ui.data_mut(|d| d.insert_temp(st_id, st));
            }
            Ctl::Slider { value, min, max, step, label } => {
                let label = label.unwrap_or_else(|| fmt_num(value, step));
                let g = ui.painter().layout_no_wrap(label, theme::body(13.0), p.text_normal);
                let gw = g.size().x;
                theme::paint_line(ui.painter(), g, r.left(), r.top() + 0.5, 16.9, p.text_normal);
                let tr = Rect::from_min_size(pos2(r.left() + gw + 8.0, r.center().y - 2.0), vec2(100.0, 4.0));
                let hit = tr.expand2(vec2(9.0, 9.0));
                let resp = ui.interact(hit, id, Sense::click_and_drag());
                resp.widget_info(|| egui::WidgetInfo::slider(true, value as f64, &name));
                let mut v = value;
                if (resp.dragged() || resp.clicked())
                    && let Some(pt) = resp.interact_pointer_pos()
                {
                    let t = ((pt.x - tr.left() - 9.0) / (tr.width() - 18.0)).clamp(0.0, 1.0);
                    v = ((min + t * (max - min)) / step).round() * step;
                    v = v.clamp(min, max);
                    if (v - value).abs() > f32::EPSILON {
                        out.slid = Some(v);
                    }
                }
                let t = ((v - min) / (max - min)).clamp(0.0, 1.0);
                let cx = tr.left() + 9.0 + (tr.width() - 18.0) * t;
                ui.painter().rect_filled(tr, 4.0, track(&p));
                ui.painter().rect_filled(Rect::from_min_max(tr.min, pos2(cx, tr.bottom())), 4.0, p.accent);
                let c = pos2(cx, tr.center().y);
                ui.painter().circle_filled(c + vec2(0.0, 1.0), 9.0, Color32::from_black_alpha(40));
                ui.painter().circle(c, 9.0, Color32::WHITE, Stroke::new(0.5, track(&p)));
            }
            Ctl::Icon(icon, tip) => {
                let resp = ui.interact(r, id, Sense::click());
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tip));
                let resp = resp.on_hover_text(tr(tip));
                icons::paint_button(ui, &resp, r, icon, &p, Btn::new(&p));
                if resp.clicked() {
                    out.clicked = Some(i);
                }
            }
            Ctl::Chevron(v) => {
                if let Some(v) = v {
                    let g = ui.painter().layout_no_wrap(v, theme::body(13.0), p.text_muted);
                    theme::paint_line(ui.painter(), g, r.left(), r.top() - 0.45, 16.9, p.text_muted);
                }
                let ir = Rect::from_min_size(pos2(r.right() - 16.0, r.top()), vec2(16.0, 16.0));
                icons::paint_stroke(ui.painter(), ir, Icon::ChevronRight, p.text_faint, 1.75);
            }
            Ctl::Hotkeys(chips, capturing) => {
                let mut x = r.left();
                for (ci, c) in chips.into_iter().enumerate() {
                    let g = ui.painter().layout_no_wrap(c, theme::body(12.0), p.text_normal);
                    let cw = g.size().x + 12.0 + 16.0;
                    let cr = Rect::from_min_size(pos2(x, r.top()), vec2(cw, 20.0));
                    ui.painter().rect_filled(cr, 10.0, icons::over(p.bg_primary_alt, p.hover));
                    theme::paint_line(ui.painter(), g, cr.left() + 8.0, cr.top() + 2.0, 15.6, p.text_normal);
                    let xr = Rect::from_min_size(pos2(cr.right() - 18.0, cr.top() + 3.0), vec2(14.0, 14.0));
                    let xresp = ui.interact(xr, id.with(("chip", ci)), Sense::click()).on_hover_text(tr("Delete hotkey"));
                    icons::paint_stroke(ui.painter(), xr.shrink(2.0), Icon::X, if xresp.hovered() { p.text_normal } else { p.text_faint }, 2.0);
                    if xresp.clicked() {
                        out.chip_removed = Some(ci);
                    }
                    x += cw + 4.0;
                }
                if capturing {
                    let g = ui.painter().layout_no_wrap("Press hotkey...".into(), theme::body(12.0), Color32::WHITE);
                    let cr = Rect::from_min_size(pos2(x, r.top()), vec2(g.size().x + 12.0, 20.0));
                    ui.painter().rect_filled(cr, 10.0, p.accent);
                    theme::paint_line(ui.painter(), g, cr.left() + 6.0, cr.top() + 2.0, 15.6, Color32::WHITE);
                }
            }
            Ctl::Color(c) => {
                let resp = ui.interact(r, id, Sense::click());
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Accent color"));
                ui.painter().rect_filled(r, 4.0, c);
                ui.painter().rect_stroke(r, 4.0, Stroke::new(1.0, p.border_hover), egui::StrokeKind::Inside);
                let mut col = c;
                egui::Popup::from_toggle_button_response(&resp).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
                    if egui::color_picker::color_picker_color32(ui, &mut col, egui::color_picker::Alpha::Opaque) {
                        out.color = Some(col);
                    }
                });
            }
        }
    }

    fn finish(mut self) {
        self.close_card();
        if self.collect.is_none() {
            let top = self.ui.min_rect().top();
            let h = (self.y - top + 64.0).max(0.0);
            self.ui.allocate_rect(Rect::from_min_size(pos2(self.x, top), vec2(self.w, h)), Sense::hover());
        }
    }
}

/// Button/dropdown face: fill plus the original's soft `--input-shadow`.
pub(super) fn input_box(ui: &Ui, r: Rect, fill: Color32) {
    ui.painter().rect_filled(r.translate(vec2(0.0, 1.0)).expand(0.5), 5.0, Color32::from_black_alpha(46));
    ui.painter().rect_filled(r, 5.0, fill);
    ui.painter().line_segment([pos2(r.left() + 4.0, r.top() + 0.5), pos2(r.right() - 4.0, r.top() + 0.5)], Stroke::new(1.0, Color32::from_white_alpha(14)));
}

fn fmt_num(v: f32, step: f32) -> String {
    if step >= 1.0 { format!("{}", v.round() as i64) } else { format!("{}", (v * 10.0).round() / 10.0) }
}

fn opts(list: &[(&str, &str)]) -> Vec<(String, String)> {
    list.iter().map(|(v, l)| (v.to_string(), l.to_string())).collect()
}

fn dropdown(ws: &mut Workspace, store: Store, key: &str, list: &[(&str, &str)]) -> Ctl {
    let cur = get(ws, store, key);
    let cur = cur.as_str().map(str::to_string).unwrap_or_else(|| cur.to_string());
    let label = list.iter().find(|(v, _)| *v == cur).map(|(_, l)| l.to_string()).unwrap_or_else(|| list.first().map(|o| o.1.to_string()).unwrap_or_default());
    Ctl::Dropdown(label, opts(list))
}

fn toggle_row(pg: &mut Page, ws: &mut Workspace, store: Store, key: &str, name: &str, desc: &str) {
    let on = get(ws, store, key).as_bool().unwrap_or(false);
    if let Some(v) = pg.item(name, desc, vec![Ctl::Toggle(on)]).toggled {
        set(ws, store, key, Value::Bool(v));
    }
}

fn dropdown_row(pg: &mut Page, ws: &mut Workspace, store: Store, key: &str, name: &str, desc: &str, list: &[(&str, &str)]) {
    let c = dropdown(ws, store, key, list);
    if let Some(v) = pg.item(name, desc, vec![c]).picked {
        set(ws, store, key, Value::String(v));
    }
}

// ---- pages -----------------------------------------------------------------

fn page(pg: &mut Page, ws: &mut Workspace, st: &mut State, tab: Tab) {
    pg.tab = tab;
    match tab {
        Tab::General => general(pg, ws, st),
        Tab::Appearance => appearance(pg, ws, st),
        Tab::Interface => interface(pg, ws, st),
        Tab::Editor => editor(pg, ws),
        Tab::Files => files(pg, ws, st),
        Tab::Hotkeys => hotkeys(pg, ws, st),
        Tab::CorePlugins => core_plugins(pg, ws),
        Tab::CommandPalette => command_palette(pg, ws, st),
        Tab::DailyNotes => daily_notes(pg, ws, st),
        Tab::QuickSwitcher => quick_switcher(pg, ws, st),
        Tab::FileRecovery => file_recovery(pg, ws, st),
        Tab::NoteComposer => note_composer(pg, ws, st),
        Tab::Templates => templates(pg, ws, st),
        Tab::UniqueNote => unique_note(pg, ws, st),
        Tab::WebViewer => web_viewer(pg, ws, st),
        Tab::Canvas => canvas(pg, ws, st),
        Tab::PagePreview => page_preview(pg, ws, st),
        Tab::Backlinks => {
            let on = plugin_get(ws, st, "backlink.json", "backlinkInDocument").as_bool().unwrap_or(false);
            if let Some(v) = pg.item("Show backlinks at the bottom of notes", "Put backlinks below the note in new tabs.", vec![Ctl::Toggle(on)]).toggled {
                plugin_set(ws, st, "backlink.json", "backlinkInDocument", Value::Bool(v));
                ws.backlinks_in_doc = v;
            }
        }
    }
}

fn general(pg: &mut Page, ws: &mut Workspace, st: &mut State) {
    let r = pg.item(&format!("Version {}", env!("CARGO_PKG_VERSION")), "Europium, a native Markdown knowledge base.", vec![Ctl::Button("Read the changelog".into(), false)]);
    if r.clicked.is_some() {
        ws.modal = Some(super::modals::Modal::Changelog);
    }
    let cur = europium::i18n::language();
    let chosen = st.language.clone().unwrap_or_else(|| cur.clone());
    let name = |c: &str| europium::i18n::LANGUAGES.iter().find(|l| l.0 == c).map_or("English", |l| l.1).to_string();
    let langs: Vec<(String, String)> = europium::i18n::LANGUAGES.iter().map(|l| (l.0.to_string(), l.1.to_string())).collect();
    let mut ctls = vec![];
    if chosen != cur {
        ctls.push(Ctl::Button("Relaunch".into(), true));
    }
    ctls.push(Ctl::Dropdown(name(&chosen), langs));
    let r = pg.item("Language of dates", "How days and months are written. Everything else is in English for now.", ctls);
    if let Some(v) = r.picked {
        st.language = Some(v);
    }
    if r.clicked.is_some() {
        ws.relaunch_language = Some(chosen);
    }
    if pg.item("Help", "Learn how to use Europium.", vec![Ctl::Button("Open".into(), false)]).clicked.is_some() {
        ws.actions.push(Action::OpenExternal("https://github.com/d1scard/Europium#readme".into()));
    }
    pg.heading("Advanced");
    let vault = ws.vault.root.display().to_string();
    if pg.item("Vault location", &vault, vec![Ctl::Button("Open folder".into(), false)]).clicked.is_some() {
        ws.actions.push(Action::OpenExternal(europium::paths::file_uri(&ws.vault.root)));
    }
}

fn accent_color(ws: &mut Workspace, p: &Palette) -> Color32 {
    let _ = p;
    parse_hex(&ws.config.appearance.str("accentColor")).unwrap_or(Color32::from_rgb(0x8a, 0x5c, 0xf5))
}

pub fn parse_hex(s: &str) -> Option<Color32> {
    let s = s.trim().trim_start_matches('#');
    if s.len() != 6 {
        return None;
    }
    let v = u32::from_str_radix(s, 16).ok()?;
    Some(Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8))
}

fn appearance(pg: &mut Page, ws: &mut Workspace, st: &mut State) {
    dropdown_row(pg, ws, Store::Appearance, "theme", "Base color scheme", "Light, dark, or whichever your system uses.", &[("obsidian", "Dark"), ("moonstone", "Light"), ("system", "Adapt to system")]);
    let c = accent_color(ws, pg.p);
    let custom = !ws.config.appearance.str("accentColor").is_empty();
    let mut ctls = vec![];
    if custom {
        ctls.push(Ctl::Icon(Icon::RotateCcw, "Restore default"));
    }
    ctls.push(Ctl::Color(c));
    let r = pg.item("Accent color", "For links, buttons and whatever is selected.", ctls);
    if r.clicked.is_some() {
        set(ws, Store::Appearance, "accentColor", Value::String(String::new()));
    }
    if let Some(c) = r.color {
        set(ws, Store::Appearance, "accentColor", Value::String(format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b())));
    }
    let themes: Vec<(String, String)> = std::iter::once((String::new(), "Default".to_string()))
        .chain(europium::themecss::installed(&ws.vault.config_dir()).into_iter().map(|(n, _, legacy)| (n.clone(), if legacy { format!("{n} (Legacy)") } else { n })))
        .collect();
    let list: Vec<(&str, &str)> = themes.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
    dropdown_row(pg, ws, Store::Appearance, "cssTheme", "Themes", "Choose an installed theme from the themes folder.", &list);
    let enabled = ws.snippets().iter().filter(|n| ws.snippet_enabled(n)).count();
    let shown = europium::i18n::trf("{{count}} enabled", &[("count", &enabled.to_string())]);
    if pg.item("CSS snippets", "Small CSS files that change how Europium looks.", vec![Ctl::Chevron(Some(shown))]).row {
        st.sub = Some(Sub::Snippets);
        st.sub_query.clear();
    }
    pg.heading("Font");
    for (key, name, desc) in [
        ("interfaceFontFamily", "Interface font", "For menus, panels and everything else."),
        ("textFontFamily", "Text font", "For what you write."),
        ("monospaceFontFamily", "Monospace font", "For code, where every letter is as wide."),
    ] {
        let v = ws.config.appearance.str(key);
        let v = v.split(',').next().unwrap_or("").trim().trim_matches(|c| c == '"' || c == '\'').to_string();
        if pg.item(name, desc, vec![Ctl::Chevron((!v.is_empty()).then_some(v))]).row {
            st.sub = Some(Sub::Font(key, name));
            st.sub_query.clear();
        }
    }
    let size = ws.config.appearance.num("baseFontSize") as f32;
    let mut ctls = vec![];
    if (size - 16.0).abs() > 0.01 {
        ctls.push(Ctl::Icon(Icon::RotateCcw, "Restore default"));
    }
    ctls.push(Ctl::Slider { value: size, min: 10.0, max: 30.0, step: 1.0, label: None });
    let r = pg.item("Font size", "How big the text of notes is, in pixels.", ctls);
    if r.clicked.is_some() {
        set(ws, Store::Appearance, "baseFontSize", json!(16));
    }
    if let Some(v) = r.slid {
        set(ws, Store::Appearance, "baseFontSize", json!(v as i64));
    }
    toggle_row(pg, ws, Store::Appearance, "baseFontSizeAction", "Quick font size adjustment", "Ctrl + Scroll, or a pinch, makes text bigger and smaller.");
}

fn interface(pg: &mut Page, ws: &mut Workspace, st: &mut State) {
    toggle_row(pg, ws, Store::Appearance, "showViewHeader", "Show tab title bar", "The bar with the note’s name and the arrows.");
    toggle_row(pg, ws, Store::Appearance, "showRibbon", "Show ribbon", "The column of buttons at the window’s edge.");
    if pg.item("Ribbon menu configuration", "Pick the buttons it has.", vec![Ctl::Chevron(None)]).row {
        st.sub = Some(Sub::Ribbon);
    }
    pg.heading("Advanced");
    let z = ws.zoom_level;
    let mut ctls = vec![];
    if z != 0.0 {
        ctls.push(Ctl::Icon(Icon::RotateCcw, "Restore default"));
    }
    ctls.push(Ctl::Slider { value: z, min: -2.5, max: 3.0, step: 0.5, label: None });
    let r = pg.item("Zoom level", "Makes everything bigger or smaller.", ctls);
    if r.clicked.is_some() {
        ws.zoom_level = 0.0;
    }
    if let Some(v) = r.slid {
        ws.zoom_level = v;
    }
    toggle_row(pg, ws, Store::App, "settingsPopoutWindow", "Open settings in new window", "Give settings a window of their own.");
}

fn editor(pg: &mut Page, ws: &mut Workspace) {
    dropdown_row(pg, ws, Store::App, "defaultViewMode", "Default view for new tabs", "Whether notes open for writing or for reading.", &[("source", "Editing view"), ("preview", "Reading view")]);
    let live = ws.config.app.bool("livePreview");
    let r = pg.item(
        "Default editing mode",
        "How notes look while you write.",
        vec![Ctl::Dropdown(if live { "Live Preview" } else { "Source mode" }.into(), opts(&[("live", "Live Preview"), ("source", "Source mode")]))],
    );
    if let Some(v) = r.picked {
        set(ws, Store::App, "livePreview", Value::Bool(v == "live"));
    }
    toggle_row(pg, ws, Store::Core, "editor-status", "Show editing mode in status bar", "Switch between writing and reading at the bottom of the window.");
    pg.heading("Display");
    toggle_row(pg, ws, Store::App, "showInlineTitle", "Inline title", "Put the note’s name above its text, where you can change it.");
    toggle_row(pg, ws, Store::App, "readableLineLength", "Readable line length", "Keep lines short enough to read easily, however wide the window.");
    toggle_row(pg, ws, Store::App, "strictLineBreaks", "Strict line breaks", "Join lines with a single break between them when reading, as Markdown says to.");
    dropdown_row(pg, ws, Store::App, "propertiesInDocument", "Properties in document", "How properties look above a note. “Source” shows the YAML they are written in.", &[("visible", "Visible"), ("hidden", "Hidden"), ("source", "Source")]);
    toggle_row(pg, ws, Store::App, "foldHeading", "Fold heading", "Arrows beside headings hide what is below them.");
    toggle_row(pg, ws, Store::App, "foldIndent", "Fold indent", "Arrows beside list items hide what is inside them.");
    toggle_row(pg, ws, Store::App, "showLineNumber", "Line numbers", "Number the lines, on the left.");
    toggle_row(pg, ws, Store::App, "showIndentGuide", "Indentation guides", "Lines that join items to the ones inside them.");
    toggle_row(pg, ws, Store::App, "rightToLeft", "Right-to-left (RTL)", "For Arabic, Hebrew and the like.");
    pg.heading("Behavior");
    toggle_row(pg, ws, Store::App, "spellcheck", "Spellcheck", "Turn on the spellchecker.");
    toggle_row(pg, ws, Store::App, "autoPairBrackets", "Auto-pair brackets", "Typing the first one adds the second.");
    toggle_row(pg, ws, Store::App, "autoPairMarkdown", "Auto-pair Markdown syntax", "The same for the marks of bold, italics, code and so on.");
    toggle_row(pg, ws, Store::App, "smartIndentList", "Smart lists", "Keep list items lined up as you add and move them.");
    toggle_row(pg, ws, Store::App, "useTab", "Indent using tabs", "The Tab key adds a tab, or else spaces.");
    let tab = ws.config.app.num("tabSize") as f32;
    let mut ctls = vec![];
    if (tab - 4.0).abs() > 0.01 {
        ctls.push(Ctl::Icon(Icon::RotateCcw, "Restore default"));
    }
    ctls.push(Ctl::Slider { value: tab, min: 2.0, max: 8.0, step: 1.0, label: None });
    let r = pg.item("Indent visual width", "How wide a tab is, in spaces.", ctls);
    if r.clicked.is_some() {
        set(ws, Store::App, "tabSize", json!(4));
    }
    if let Some(v) = r.slid {
        set(ws, Store::App, "tabSize", json!(v as i64));
    }
    pg.heading("Advanced");
    toggle_row(pg, ws, Store::App, "autoConvertHtml", "Convert pasted HTML to Markdown", "What you paste or drop from web pages keeps its formatting.");
    toggle_row(pg, ws, Store::App, "vimMode", "Vim key bindings", "Write with Vim’s keys.");
}

fn text_row(pg: &mut Page, name: &str, desc: &str, value: String, placeholder: &'static str) -> Option<String> {
    pg.item(name, desc, vec![Ctl::Text(value, placeholder)]).text
}

fn files(pg: &mut Page, ws: &mut Workspace, st: &mut State) {
    dropdown_row(pg, ws, Store::App, "openBehavior", "Default file to open", "What you see first.", &[("", "Last opened"), ("new", "New note"), ("daily", "Daily note")]);
    toggle_row(pg, ws, Store::App, "focusNewTab", "Always focus new tabs", "Go to a new tab as soon as a link opens one.");
    dropdown_row(pg, ws, Store::App, "newFileLocation", "Default location for new notes", "The folder new notes start in.", &[("root", "Vault folder"), ("current", "Same folder as current file"), ("folder", "In the folder specified below")]);
    if ws.config.app.str("newFileLocation") == "folder"
        && let Some(v) = text_row(pg, "Folder to create new notes in", "New notes go here.", ws.config.app.str("newFileFolderPath"), "Example: folder 1/folder 2")
    {
        set(ws, Store::App, "newFileFolderPath", Value::String(v));
    }
    let att = ws.config.app.str("attachmentFolderPath");
    let mode = if att == "/" {
        "root"
    } else if att == "./" {
        "current"
    } else if att.starts_with("./") {
        "subfolder"
    } else {
        "folder"
    };
    let r = pg.item(
        "Default location for new attachments",
        "The folder pictures and other files go to.",
        vec![Ctl::Dropdown(
            match mode {
                "root" => "Vault folder",
                "current" => "Same folder as current file",
                "subfolder" => "In subfolder under current folder",
                _ => "In the folder specified below",
            }
            .into(),
            opts(&[("root", "Vault folder"), ("folder", "In the folder specified below"), ("current", "Same folder as current file"), ("subfolder", "In subfolder under current folder")]),
        )],
    );
    if let Some(v) = r.picked {
        let new = match v.as_str() {
            "root" => "/",
            "current" => "./",
            "subfolder" => "./attachments",
            _ => "attachments",
        };
        set(ws, Store::App, "attachmentFolderPath", Value::String(new.into()));
    }
    if mode == "folder"
        && let Some(v) = text_row(pg, "Attachment folder path", "Pictures you drop, recordings and the like go here.", att.clone(), "Attachments")
    {
        set(ws, Store::App, "attachmentFolderPath", Value::String(v));
    }
    if mode == "subfolder"
        && let Some(v) = text_row(pg, "Subfolder name", "With “files” here, what you add to “Trips/Iceland.md” goes to “Trips/files”.", att.trim_start_matches("./").to_string(), "Attachments")
    {
        set(ws, Store::App, "attachmentFolderPath", Value::String(format!("./{v}")));
    }
    pg.heading("Links");
    dropdown_row(pg, ws, Store::App, "newLinkFormat", "New link format", "How the links Europium writes say where they go.", &[("shortest", "Shortest path when possible"), ("relative", "Relative path to file"), ("absolute", "Absolute path in vault")]);
    toggle_row(pg, ws, Store::App, "alwaysUpdateLinks", "Automatically update internal links", "Renaming a note changes the links to it without asking.");
    let wiki = !ws.config.app.bool("useMarkdownLinks");
    if let Some(v) = pg.item("Use [[Wikilinks]]", "Links are written as [[note]], or else as [note](note.md).", vec![Ctl::Toggle(wiki)]).toggled {
        set(ws, Store::App, "useMarkdownLinks", Value::Bool(!v));
    }
    toggle_row(pg, ws, Store::App, "showUnsupportedFiles", "Show all file types", "List every file in the vault, with those Europium can’t open.");
    pg.heading("Trash");
    toggle_row(pg, ws, Store::App, "promptDelete", "Confirm before deleting files", "Avoid accidentally deleting files.");
    dropdown_row(pg, ws, Store::App, "deleteUnlinkedAttachments", "Delete attachments when deleting files", "Pictures and files that only the deleted note used go with it.", &[("ask", "Ask each time"), ("always", "Always"), ("never", "Never")]);
    dropdown_row(pg, ws, Store::App, "trashOption", "Deleted files", "Where deleted files go.", &[("system", "Move to system trash"), ("local", "To the vault’s .trash folder"), ("none", "Permanently delete")]);
    pg.heading("Advanced");
    let n = ws.config.app.get("userIgnoreFilters").as_array().map(Vec::len).unwrap_or(0);
    if pg.item("Excluded files", "Keep these files out of search, the graph and unlinked mentions, and last among suggestions.", vec![Ctl::Chevron((n > 0).then(|| format!("{n} excluded")))]).row {
        st.sub = Some(Sub::Excluded);
        st.sub_query.clear();
    }
    toggle_row(pg, ws, Store::App, "uriCallbacks", "Allow URI callbacks", "Let links that open Europium call back to the app they came from.");
    if pg.item("Rebuild vault cache", "Reading every note again takes a moment, or minutes in a big vault.", vec![Ctl::Button("Rebuild".into(), false)]).clicked.is_some() {
        ws.actions.push(Action::Command("app:reload"));
        ws.notice("Vault cache rebuilt.");
    }
}

fn hotkeys(pg: &mut Page, ws: &mut Workspace, st: &mut State) {
    let mut overrides = commands::load_hotkeys(&ws.vault.config_dir());
    let defaults: HashMap<&'static str, Vec<egui::KeyboardShortcut>> = commands::all().into_iter().map(|c| (c.id, c.keys)).collect();
    if pg.collect.is_none() {
        // Filter box at the top of the card.
        pg.open_card();
        let r = Rect::from_min_size(pos2(pg.x + 20.0, pg.y + 16.0), vec2(pg.w - 40.0, 30.0));
        let p = *pg.p;
        pg.ui.painter().rect_filled(r, 5.0, p.form_field);
        pg.ui.painter().rect_stroke(r, 5.0, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
        icons::paint(pg.ui.painter(), Rect::from_min_size(pos2(r.left() + 9.0, r.center().y - 7.5), vec2(15.0, 15.0)), Icon::Search, p.text_faint);
        pg.ui.put(
            r.shrink2(vec2(0.0, 4.0)).with_min_x(r.left() + 30.0),
            egui::TextEdit::singleline(&mut st.hotkey_filter).id(Id::unique("hotkey-filter")).frame(egui::Frame::NONE).font(theme::body(13.0)).hint_text(egui::RichText::new(tr("Filter...")).color(p.text_faint)).align(egui::Align2::LEFT_CENTER),
        );
        pg.y += 62.0;
        pg.items_in_card = 1;
    }
    let filter = st.hotkey_filter.to_lowercase();
    let mut cmds: Vec<(&'static str, &'static str, Vec<egui::KeyboardShortcut>)> = ws.commands.iter().map(|c| (c.id, c.name, c.keys.clone())).collect();
    cmds.sort_by_key(|c| c.1.to_lowercase());
    // Key capture for the command being customised.
    if let Some(id) = st.capture {
        let got = pg.ui.input(|i| {
            i.events.iter().find_map(|e| match e {
                egui::Event::Key { key, pressed: true, modifiers, .. } => Some((*key, *modifiers)),
                _ => None,
            })
        });
        if let Some((key, mods)) = got {
            if key == egui::Key::Escape && mods.is_none() {
                st.capture = None;
            } else {
                let mut list = hotkey_list(&overrides, id, cmds.iter().find(|c| c.0 == id).map(|c| &c.2[..]).unwrap_or(&[]));
                list.push(commands::hotkey_to_json(&egui::KeyboardShortcut::new(mods, key)));
                overrides.insert(id.into(), Value::Array(list));
                save_hotkeys(ws, &overrides);
                st.capture = None;
            }
        }
    }
    for (id, name, keys) in cmds {
        if !filter.is_empty() && !name.to_lowercase().contains(&filter) && !keys.iter().any(|k| commands::shortcut_text(k).to_lowercase().contains(&filter)) {
            continue;
        }
        let chips: Vec<String> = keys.iter().map(commands::shortcut_text).collect();
        let custom = overrides.contains_key(id) && defaults.get(id).is_some_and(|d| *d != keys);
        let capturing = st.capture == Some(id);
        let mut ctls = vec![Ctl::Hotkeys(chips, capturing)];
        if custom {
            ctls.push(Ctl::Icon(Icon::RotateCcw, "Restore default"));
        }
        ctls.push(Ctl::Icon(Icon::Named("circle-plus"), "Customize this command"));
        let n = ctls.len();
        let r = pg.item(name, "", ctls);
        if let Some(ci) = r.chip_removed {
            let mut list = hotkey_list(&overrides, id, &keys);
            let shown: Vec<usize> = (0..list.len()).filter(|i| commands::hotkey_from_json(&list[*i]).is_some()).collect();
            if let Some(i) = shown.get(ci) {
                list.remove(*i);
            }
            overrides.insert(id.into(), Value::Array(list));
            save_hotkeys(ws, &overrides);
        }
        match r.clicked {
            Some(i) if i == n - 1 => st.capture = Some(id),
            Some(_) => {
                overrides.remove(id);
                save_hotkeys(ws, &overrides);
            }
            None => {}
        }
    }
}

/// A command's hotkeys as stored, with those for keys Europium doesn't know,
/// or its default ones.
fn hotkey_list(overrides: &Map<String, Value>, id: &str, keys: &[egui::KeyboardShortcut]) -> Vec<Value> {
    match overrides.get(id).and_then(Value::as_array) {
        Some(l) => l.clone(),
        None => keys.iter().map(commands::hotkey_to_json).collect(),
    }
}

fn save_hotkeys(ws: &mut Workspace, m: &Map<String, Value>) {
    if let Err(e) = commands::save_hotkeys(&ws.vault.config_dir(), m) {
        ws.notice(format!("Could not save hotkeys: {e}"));
    }
    ws.commands = commands::with_overrides(m);
}

/// Core plugins: id, name and what each is for.
pub(super) const CORE: [(&str, &str, &str); 28] = [
    ("backlink", "Backlinks", "See which notes link to this one."),
    ("bookmarks", "Bookmarks", "Keep notes, headings and searches at hand."),
    ("command-palette", "Command palette", "Find and run anything Europium can do."),
    ("daily-notes", "Daily notes", "A note for each day."),
    ("file-explorer", "Files", "Everything in your vault, in a tree."),
    ("graph", "Graph view", "A map of your notes and their links."),
    ("outgoing-link", "Outgoing links", "See what this note links to, or could."),
    ("outline", "Outline", "The headings of this note."),
    ("canvas", "Canvas", "A board without edges for notes, pictures and pages."),
    ("bases", "Bases", "Tables, cards and boards made from your notes."),
    ("page-preview", "Page preview", "Point at a link to peek at the note. Hold Ctrl or Cmd while you write."),
    ("note-composer", "Note composer", "Join notes, or break one up."),
    ("file-recovery", "File recovery", "Go back to an earlier version of a note, canvas or base."),
    ("properties", "Properties view", "The properties of a note, or of all of them, in the sidebar."),
    ("switcher", "Quick switcher", "Open a note by typing part of its name."),
    ("global-search", "Search", "Look through every note."),
    ("tag-pane", "Tags view", "Every tag, and how often it is used."),
    ("templates", "Templates", "Start from text you use again and again."),
    ("word-count", "Word count", "How long the note is."),
    ("workspaces", "Workspaces", "Keep arrangements of panes to come back to."),
    ("random-note", "Random note", "Come across something you forgot."),
    ("zk-prefixer", "Unique note creator", "Notes named after the moment you made them."),
    ("slash-command", "Slash commands", "Type / in a note for a list of commands."),
    ("footnotes", "Footnotes view", "The footnotes of this note, in the sidebar."),
    ("slides", "Slides", "Present a note, with “---” between slides."),
    ("audio-recorder", "Audio recorder", "Put your voice in a note."),
    ("webviewer", "Web viewer", "Read web pages without leaving Europium."),
    ("editor-status", "Editing mode", "Switch between writing and reading at the bottom of the window."),
];

fn core_plugins(pg: &mut Page, ws: &mut Workspace) {
    for (id, name, desc) in CORE {
        toggle_row(pg, ws, Store::Core, id, name, desc);
    }
}

fn command_palette(pg: &mut Page, ws: &mut Workspace, st: &mut State) {
    pg.heading("Pinned commands");
    let pinned: Vec<String> = plugin_get(ws, st, "command-palette.json", "pinned").as_array().map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect()).unwrap_or_default();
    if pinned.is_empty() {
        pg.item("No commands found.", "", vec![]);
    }
    for (i, id) in pinned.iter().enumerate() {
        let name = ws.commands.iter().find(|c| c.id == id).map(|c| c.name).unwrap_or(id.as_str()).to_string();
        if pg.item(&name, "", vec![Ctl::Icon(Icon::X, "Delete")]).clicked.is_some() {
            let mut l = pinned.clone();
            l.remove(i);
            plugin_set(ws, st, "command-palette.json", "pinned", json!(l));
        }
    }
    let mut avail: Vec<(&'static str, &'static str)> = ws.commands.iter().filter(|c| !pinned.iter().any(|p| p == c.id)).map(|c| (c.id, c.name)).collect();
    avail.sort_by_key(|c| c.1);
    let list: Vec<(&str, &str)> = std::iter::once(("", "Select a command...")).chain(avail.iter().copied()).collect();
    if let Some(v) = pg.item("New pinned command", "Pinned commands are shown first in the command palette.", vec![Ctl::Dropdown("Select a command...".into(), opts(&list))]).picked
        && !v.is_empty()
    {
        let mut l = pinned;
        l.push(v);
        plugin_set(ws, st, "command-palette.json", "pinned", json!(l));
    }
}

#[allow(clippy::too_many_arguments)]
fn plugin_text(pg: &mut Page, ws: &mut Workspace, st: &mut State, file: &'static str, key: &str, name: &str, desc: &str, ph: &'static str, accent: Option<(&str, String)>) {
    let v = plugin_get(ws, st, file, key).as_str().unwrap_or("").to_string();
    if let Some(v) = pg.item_ex(name, desc, accent, vec![Ctl::Text(v, ph)]).text {
        plugin_set(ws, st, file, key, Value::String(v));
    }
}

fn plugin_toggle(pg: &mut Page, ws: &mut Workspace, st: &mut State, file: &'static str, key: &str, name: &str, desc: &str) {
    let on = plugin_get(ws, st, file, key).as_bool().unwrap_or(false);
    if let Some(v) = pg.item(name, desc, vec![Ctl::Toggle(on)]).toggled {
        plugin_set(ws, st, file, key, Value::Bool(v));
    }
}

fn date_preview(fmt: &str, default: &str) -> String {
    let f = if fmt.trim().is_empty() { default } else { fmt };
    super::format_moment(&jiff::ZonedDateTime::now(), f)
}

fn daily_notes(pg: &mut Page, ws: &mut Workspace, st: &mut State) {
    let fmt = plugin_get(ws, st, "daily-notes.json", "format").as_str().unwrap_or("").to_string();
    plugin_text(pg, ws, st, "daily-notes.json", "format", "Date format", "YYYY is the year, MM the month and DD the day.", "YYYY-MM-DD", Some(("It looks like this: ", date_preview(&fmt, "YYYY-MM-DD"))));
    plugin_text(pg, ws, st, "daily-notes.json", "folder", "New file location", "The folder daily notes go in.", "Example: folder 1/folder 2", None);
    plugin_text(pg, ws, st, "daily-notes.json", "template", "Template file location", "What a new daily note starts with.", "Example: folder/note", None);
    plugin_toggle(pg, ws, st, "daily-notes.json", "autorun", "Open daily note on startup", "Open your daily note automatically whenever you open this vault.");
}

fn quick_switcher(pg: &mut Page, ws: &mut Workspace, st: &mut State) {
    plugin_toggle(pg, ws, st, "switcher.json", "showExistingOnly", "Show existing only", "Leave out notes that are linked to but don’t exist.");
    plugin_toggle(pg, ws, st, "switcher.json", "showAttachments", "Show attachments", "List pictures, PDFs and other files too.");
    plugin_toggle(pg, ws, st, "switcher.json", "showAllFileTypes", "Show all file types", "List every file. Those Europium can’t show open in another app.");
}

fn file_recovery(pg: &mut Page, ws: &mut Workspace, st: &mut State) {
    for (key, name, desc, min) in [
        ("intervalMinutes", "Snapshot interval", "How often a copy is kept, in minutes.", 0.0),
        ("keepDays", "History length", "How long copies are kept, in days.", 1.0),
    ] {
        let cur = plugin_get(ws, st, "file-recovery.json", key);
        let shown = st.texts.get(key).cloned().unwrap_or_else(|| cur.as_f64().map(|v| v.to_string()).unwrap_or_default());
        if let Some(v) = pg.item(name, desc, vec![Ctl::Text(shown, "")]).text {
            st.texts.insert(key.to_string(), v.clone());
            if let Ok(n) = v.trim().parse::<f64>()
                && n >= min
            {
                plugin_set(ws, st, "file-recovery.json", key, json!(n));
            }
        }
    }
    if pg.item("Snapshots", "See the copies, and go back to one.", vec![Ctl::Button("View".into(), false)]).clicked.is_some() {
        let path = ws.active_note().filter(|p| europium::paths::is_markdown(p));
        ws.modal = Some(super::modals::Modal::History(Box::new(super::history::Browser::new(ws, path))));
    }
    if pg.item("Clear history", "Delete all snapshots.", vec![Ctl::Button("Clear".into(), false)]).clicked.is_some() {
        ws.modal = Some(super::modals::Modal::ConfirmClearHistory);
    }
}

fn note_composer(pg: &mut Page, ws: &mut Workspace, st: &mut State) {
    let list = [("link", "Link to new file"), ("embed", "Embed new file"), ("none", "None")];
    let cur = plugin_get(ws, st, "note-composer.json", "replacementText").as_str().unwrap_or("link").to_string();
    let label = list.iter().find(|o| o.0 == cur).map_or(list[0].1, |o| o.1).to_string();
    if let Some(v) = pg.item("Text after extraction", "What is left where the text was.", vec![Ctl::Dropdown(label, opts(&list))]).picked {
        plugin_set(ws, st, "note-composer.json", "replacementText", Value::String(v));
    }
    plugin_text(pg, ws, st, "note-composer.json", "template", "Template file location", "What moved text is wrapped in. It can use {{content}}, {{fromTitle}}, {{newTitle}} and a date such as {{date:YYYY-MM-DD}}.", "Example: folder/note", None);
    plugin_toggle(pg, ws, st, "note-composer.json", "askBeforeMerging", "Confirm file merge", "Ask before joining notes.");
}

fn templates(pg: &mut Page, ws: &mut Workspace, st: &mut State) {
    plugin_text(pg, ws, st, "templates.json", "folder", "Template folder location", "Each note in it is a template.", "Example: folder 1/folder 2", None);
    let d = plugin_get(ws, st, "templates.json", "dateFormat").as_str().unwrap_or("").to_string();
    plugin_text(pg, ws, st, "templates.json", "dateFormat", "Date format", "{{date}} in the template file will be replaced with this value.\nYou can also use {{date:YYYY-MM-DD}} to override the format once.\nFor more syntax, refer to format reference", "YYYY-MM-DD", Some(("It looks like this: ", date_preview(&d, "YYYY-MM-DD"))));
    let t = plugin_get(ws, st, "templates.json", "timeFormat").as_str().unwrap_or("").to_string();
    plugin_text(pg, ws, st, "templates.json", "timeFormat", "Time format", "{{time}} in the template file will be replaced with this value.\nYou can also use {{time:HH:mm}} to override the format once.\nFor more syntax, refer to format reference", "HH:mm", Some(("It looks like this: ", date_preview(&t, "HH:mm"))));
}

fn web_viewer(pg: &mut Page, ws: &mut Workspace, st: &mut State) {
    let on = plugin_get(ws, st, "webviewer.json", "openExternalURLs").as_bool().unwrap_or(true);
    if let Some(v) = pg.item("Open external links", "Web links open here, not in your browser.", vec![Ctl::Toggle(on)]).toggled {
        plugin_set(ws, st, "webviewer.json", "openExternalURLs", Value::Bool(v));
    }
    plugin_text(pg, ws, st, "webviewer.json", "markdownPath", "Saved page folder", "Where pages you save go.", "Example: folder 1/folder 2", None);
    let cur = plugin_get(ws, st, "webviewer.json", "searchEngine").as_str().unwrap_or("duckduckgo").to_string();
    let opts: Vec<(String, String)> = crate::ui::web::ENGINES.iter().map(|e| (e.0.to_string(), e.1.to_string())).collect();
    let label = opts.iter().find(|o| o.0 == cur).map_or_else(|| opts[0].1.clone(), |o| o.1.clone());
    if let Some(v) = pg.item("Search engine", "Where words typed in the address bar are looked up.", vec![Ctl::Dropdown(label, opts)]).picked {
        plugin_set(ws, st, "webviewer.json", "searchEngine", Value::String(v));
    }
    if cur == "custom" {
        plugin_text(pg, ws, st, "webviewer.json", "customSearchEngine", "Custom search engine", "%s is where your words go.", "https://example.com/?q=%s", None);
    }
    if pg.item("Clear history", "Forget every page visited in the web viewer.", vec![Ctl::Button("Clear".into(), false)]).clicked.is_some() {
        ws.web.clear_history(&ws.vault);
        ws.notice(tr("Web history cleared."));
    }
}

fn canvas(pg: &mut Page, ws: &mut Workspace, st: &mut State) {
    const F: &str = "canvas.json";
    let get = |ws: &Workspace, st: &mut State, k: &str, d: &str| plugin_get(ws, st, F, k).as_str().unwrap_or(d).to_string();
    let pick = |pg: &mut Page, cur: &str, name: &str, desc: &str, list: &[(&str, &str)]| {
        let label = list.iter().find(|o| o.0 == cur).map_or(list[0].1, |o| o.1).to_string();
        pg.item(name, desc, vec![Ctl::Dropdown(label, opts(list))]).picked
    };
    let loc = get(ws, st, "newFileLocation", "root");
    if let Some(v) = pick(pg, &loc, "Default location for new canvas files", "", &[("root", "Vault folder"), ("current", "Same folder as current file"), ("folder", "In the folder specified below")]) {
        plugin_set(ws, st, F, "newFileLocation", Value::String(v));
    }
    if loc == "folder" {
        plugin_text(pg, ws, st, F, "newFileFolderPath", "Folder to create new canvas files in", "New canvases go here.", "Example: folder 1/folder 2", None);
    }
    let wheel = get(ws, st, "defaultWheelBehavior", "pan");
    if let Some(v) = pick(pg, &wheel, "Default mouse wheel behavior", "Hold Ctrl to toggle the behavior.", &[("pan", "Scroll"), ("zoom", "Zoom")]) {
        plugin_set(ws, st, F, "defaultWheelBehavior", Value::String(v));
    }
    let md = get(ws, st, "defaultModDragBehavior", "menu");
    if let Some(v) = pick(
        pg,
        &md,
        "Ctrl + drag behavior",
        "What happens when you hold Ctrl and drag on an empty space.",
        &[("menu", "Show menu"), ("card", "Add card"), ("note", "Add note from vault"), ("media", "Add media from vault"), ("webpage", "Add web page"), ("group", "Create group")],
    ) {
        plugin_set(ws, st, F, "defaultModDragBehavior", Value::String(v));
    }
    let lv = get(ws, st, "cardLabelVisibility", "always");
    if let Some(v) = pick(pg, &lv, "Show card labels", "Show the name of file and web page cards above them.", &[("always", "Always show"), ("hover", "Show on hover"), ("never", "Never show")]) {
        plugin_set(ws, st, F, "cardLabelVisibility", Value::String(v));
    }
    for (k, name, desc) in [("snapToGrid", "Snap to grid", "Cards line up with the dots."), ("snapToObjects", "Snap to objects", "Snap cards to the edges of nearby cards while moving.")] {
        let on = plugin_get(ws, st, F, k).as_bool().unwrap_or(true);
        if let Some(v) = pg.item(name, desc, vec![Ctl::Toggle(on)]).toggled {
            plugin_set(ws, st, F, k, Value::Bool(v));
        }
    }
    let r = plugin_get(ws, st, F, "zoomBreakpoint").as_f64().unwrap_or(0.0) as f32;
    let label = format!("{}%", (1.2f32.powf(r) * 100.0).round() as i64);
    if let Some(v) = pg
        .item("Zoom threshold for hiding card content", "Cards turn into outlines when you zoom out past this. Lower is faster.", vec![Ctl::Slider { value: r, min: -0.7, max: 2.4, step: 0.01, label: Some(label) }])
        .slid
    {
        plugin_set(ws, st, F, "zoomBreakpoint", Value::from((v as f64 * 100.0).round() / 100.0));
    }
}

fn page_preview(pg: &mut Page, ws: &mut Workspace, st: &mut State) {
    const F: &str = "page-preview.json";
    pg.heading(&europium::i18n::trf("Require {{key}} to trigger page preview on hover", &[("key", if cfg!(target_os = "macos") { "⌘" } else { "Ctrl" })]));
    for (key, name) in super::preview::SOURCES {
        let on = plugin_get(ws, st, F, key).as_bool().unwrap_or(key != "preview");
        if let Some(v) = pg.item(name, "", vec![Ctl::Toggle(on)]).toggled {
            plugin_set(ws, st, F, key, Value::Bool(v));
        }
    }
}

/// A switch like the settings' toggles, for dialogs.
pub fn switch(ui: &mut Ui, on: &mut bool, p: &Palette, name: &str) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(vec2(40.0, 22.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Switch, true, *on, name));
    if resp.clicked() {
        *on = !*on;
    }
    let k = anim::ease(ui.ctx(), resp.id, *on, 0.15, anim::EASE_IN_OUT);
    ui.painter().rect_filled(r, 18.0, icons::mix(track(p), p.accent, k));
    let thumb = Rect::from_min_size(pos2(r.left() + 2.0 + 18.0 * k, r.top() + 2.0), vec2(18.0, 18.0));
    ui.painter().rect_filled(thumb.translate(vec2(0.0, 1.0)), 18.0, Color32::from_black_alpha(38));
    ui.painter().rect_filled(thumb, 18.0, Color32::WHITE);
    resp
}

/// Show settings at the tab of core plugin `plugin` next time they open.
pub fn open_at(ctx: &egui::Context, plugin: &str) {
    let mut st: State = ctx.data(|d| d.get_temp(state_id())).unwrap_or_default();
    if let Some(t) = PLUGIN_TABS.iter().find(|t| t.plugin() == Some(plugin)) {
        st.tab = *t;
        st.sub = None;
    }
    ctx.data_mut(|d| d.insert_temp(state_id(), st));
}

fn unique_note(pg: &mut Page, ws: &mut Workspace, st: &mut State) {
    plugin_text(pg, ws, st, "zk-prefixer.json", "folder", "New file location", "The folder unique notes go in.", "Example: folder 1/folder 2", None);
    let f = plugin_get(ws, st, "zk-prefixer.json", "format").as_str().unwrap_or("").to_string();
    plugin_text(pg, ws, st, "zk-prefixer.json", "format", "Unique prefix format", "YYYY is the year, MM the month and DD the day.", "YYYYMMDDHHmm", Some(("It looks like this: ", date_preview(&f, "YYYYMMDDHHmm"))));
    plugin_text(pg, ws, st, "zk-prefixer.json", "template", "Template file location", "What a unique note starts with.", "Example: folder1/note", None);
}

// ---- sub pages (navigable rows) ----------------------------------------------

fn sub_page(ui: &mut Ui, ws: &mut Workspace, p: &Palette, st: &mut State, sub: Sub, x: f32, w: f32) {
    let top = ui.min_rect().top() + 48.0;
    // Back link and title.
    let back = Rect::from_min_size(pos2(x, top), vec2(24.0, 24.0));
    let br = ui.interact(back, Id::unique("settings-sub-back"), Sense::click()).on_hover_text(tr("Back"));
    icons::paint_button(ui, &br, back, Icon::ArrowLeft, p, Btn::new(p));
    if br.clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        st.sub = None;
    }
    let title = match sub {
        Sub::Font(_, t) => t,
        Sub::Ribbon => "Ribbon menu configuration",
        Sub::Excluded => "Excluded files",
        Sub::Snippets => "CSS snippets",
    };
    let g = ui.painter().layout_no_wrap(title.into(), theme::weight(ui, "bold", 15.0), p.text_normal);
    theme::paint_line(ui.painter(), g, x + 32.0, top + 2.0, 19.5, p.text_normal);
    let mut pg = Page { ui, p, tab: st.tab, collect: None, query: String::new(), x, w, y: top + 40.0, card: None, items_in_card: 0, heading: None, groups: 0, reveal: None, cur: String::new() };
    match sub {
        Sub::Font(key, _) => {
            let cur = ws.config.appearance.str(key);
            let fonts = st.fonts.get_or_insert_with(|| Arc::new(theme::font_families())).clone();
            if pg.item("Default", "Use the built-in font.", vec![Ctl::Toggle(cur.is_empty())]).toggled == Some(true) {
                set(ws, Store::Appearance, key, Value::String(String::new()));
            }
            let mut q = st.sub_query.clone();
            let r = pg.item("Find a font", "Type to filter the fonts installed on this system.", vec![Ctl::Text(q.clone(), "Search fonts...")]);
            if let Some(v) = r.text {
                q = v;
                st.sub_query = q.clone();
            }
            let ql = q.to_lowercase();
            for f in fonts.iter().filter(|f| ql.is_empty() || f.to_lowercase().contains(&ql)).take(200) {
                let on = cur.trim_matches('"') == f.as_str();
                if pg.item(f, "", vec![Ctl::Toggle(on)]).toggled == Some(true) {
                    set(ws, Store::Appearance, key, Value::String(format!("\"{f}\"")));
                }
            }
        }
        Sub::Snippets => {
            let r = pg.item(
                "",
                "",
                vec![
                    Ctl::Text(st.sub_query.clone(), "Search snippets..."),
                    Ctl::Icon(Icon::Named("refresh-cw"), "Reload snippets"),
                    Ctl::Icon(Icon::Named("folder-open"), "Open snippets folder"),
                ],
            );
            if let Some(v) = r.text {
                st.sub_query = v;
            }
            match r.clicked {
                Some(1) => {
                    ws.reload_snippets();
                    ws.notice(tr("Reloaded CSS snippets."));
                }
                Some(2) => {
                    let dir = ws.vault.config_dir().join("snippets");
                    let _ = std::fs::create_dir_all(&dir);
                    ws.actions.push(Action::OpenFolder(dir));
                }
                _ => {}
            }
            let all = ws.snippets();
            if all.is_empty() {
                let path = format!("vault/{}/snippets", ws.vault.config_dir().file_name().and_then(|n| n.to_str()).unwrap_or(".obsidian"));
                pg.item(
                    "No CSS snippets found.",
                    &europium::i18n::trf("Put CSS files in “{{path}}” and switch them on here.", &[("path", &path)]),
                    vec![],
                );
            }
            let q = st.sub_query.trim().to_lowercase();
            for name in all.into_iter().filter(|n| q.is_empty() || n.to_lowercase().contains(&q)) {
                let on = ws.snippet_enabled(&name);
                if let Some(v) = pg.item(&name, "", vec![Ctl::Toggle(on)]).toggled {
                    let mut list: Vec<Value> = ws.config.appearance.get("enabledCssSnippets").as_array().cloned().unwrap_or_default();
                    list.retain(|x| x.as_str() != Some(&name));
                    if v {
                        list.push(Value::String(name.clone()));
                    }
                    set(ws, Store::Appearance, "enabledCssSnippets", Value::Array(list));
                    ws.reload_snippets();
                }
            }
        }
        Sub::Ribbon => {
            for (id, name) in ["Open quick switcher", "Open graph view", "Open today's daily note", "Insert template", "Open command palette"].map(|t| (t, t)) {
                let on = !ws.ribbon_hidden.iter().any(|h| h == id);
                if let Some(v) = pg.item(name, "", vec![Ctl::Toggle(on)]).toggled {
                    if v {
                        ws.ribbon_hidden.retain(|h| h != id);
                    } else {
                        ws.ribbon_hidden.push(id.to_string());
                    }
                }
            }
        }
        Sub::Excluded => {
            let mut list: Vec<String> = ws.config.app.get("userIgnoreFilters").as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default();
            let mut changed = false;
            let mut remove = None;
            for (i, f) in list.iter().enumerate() {
                if pg.item(f, "", vec![Ctl::Icon(Icon::X, "Remove")]).clicked.is_some() {
                    remove = Some(i);
                }
            }
            if let Some(i) = remove {
                list.remove(i);
                changed = true;
            }
            let q = st.sub_query.clone();
            let r = pg.item("Add filter", "A path prefix (folder/ or folder/note) or a /regex/.", vec![Ctl::Text(q, "Folder or path"), Ctl::Button("Add".into(), true)]);
            if let Some(v) = r.text {
                st.sub_query = v;
            }
            if r.clicked.is_some() && !st.sub_query.trim().is_empty() {
                list.push(st.sub_query.trim().to_string());
                st.sub_query.clear();
                changed = true;
            }
            if changed {
                set(ws, Store::App, "userIgnoreFilters", json!(list));
            }
        }
    }
    pg.finish();
}

// ---- window ------------------------------------------------------------------

/// Draw the settings UI into `rect` (window content or modal body).
fn body(ui: &mut Ui, ws: &mut Workspace, p: &Palette, rect: Rect) {
    let mut st: State = ui.data(|d| d.get_temp(state_id())).unwrap_or_default();
    ui.painter().rect_filled(rect, 0.0, p.bg_primary);

    // ---- navigation column
    let nav = Rect::from_min_size(rect.min, vec2((rect.width() * 0.25).clamp(150.0, 250.0), rect.height()));
    ui.painter().rect_filled(Rect::from_min_max(pos2(nav.right() - 1.0, nav.top()), nav.right_bottom()), 0.0, p.border);
    let sr = Rect::from_min_size(nav.min + vec2(12.0, 12.0), vec2(nav.width() - 25.0, 30.0));
    ui.painter().rect_filled(sr, 5.0, p.form_field);
    let search = ui.put(
        Rect::from_min_max(pos2(sr.left() + 30.0, sr.top() + 4.0), pos2(sr.right() - 8.0, sr.bottom() - 4.0)),
        egui::TextEdit::singleline(&mut st.search)
            .id(Id::unique("settings-search"))
            .frame(egui::Frame::NONE)
            .font(theme::body(13.0))
            .hint_text(egui::RichText::new(tr("Search settings...")).color(p.text_faint))
            .align(egui::Align2::LEFT_CENTER),
    );
    let border = if search.has_focus() { if p.dark { Color32::from_rgb(0x55, 0x55, 0x55) } else { Color32::from_rgb(0xbd, 0xbd, 0xbd) } } else { p.border };
    ui.painter().rect_stroke(sr, 5.0, Stroke::new(1.0, border), egui::StrokeKind::Inside);
    icons::paint(ui.painter(), Rect::from_min_size(pos2(sr.left() + 8.0, sr.center().y - 8.0), vec2(16.0, 16.0)), Icon::Search, p.text_muted);

    let plugin_tabs: Vec<Tab> = PLUGIN_TABS.iter().copied().filter(|t| t.plugin().is_none_or(|id| ws.core_plugin(id))).collect();
    if !OPTIONS.contains(&st.tab) && !plugin_tabs.contains(&st.tab) {
        st.tab = Tab::General;
    }
    let query = st.search.trim().to_lowercase();
    let mut nui = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_max(pos2(nav.left(), sr.bottom()), pos2(nav.right() - 1.0, nav.bottom()))).id_salt("settings-nav"));
    nui.set_clip_rect(nui.max_rect().intersect(ui.clip_rect()));
    egui::ScrollArea::vertical().id_salt("settings-nav-scroll").auto_shrink([false; 2]).show(&mut nui, |ui| {
        let left = ui.max_rect().left() + 12.0;
        let w = nav.width() - 25.0;
        let mut y = ui.min_rect().top() + 12.0;
        let row = |ui: &mut Ui, y: &mut f32, icon: Option<Icon>, label: &str, sub: Option<&str>, active: bool, key: Id| -> bool {
            let h = if sub.is_some() { 24.9 + 15.6 } else { 24.9 };
            let r = Rect::from_min_size(pos2(left, *y), vec2(w, h));
            let resp = ui.interact(r, key, Sense::click());
            resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, active, label));
            if active || resp.hovered() {
                ui.painter().rect_filled(r, 8.0, icons::over(p.bg_primary, p.hover));
            }
            let c = if active || resp.hovered() { p.text_normal } else { p.text_muted };
            let mut tx = r.left() + 8.0;
            if let Some(icon) = icon {
                icons::paint(ui.painter(), Rect::from_min_size(pos2(r.left() + 8.0, r.top() + 4.45), vec2(16.0, 16.0)), icon, if active { p.text_normal } else { p.icon });
                tx += 24.0;
            }
            let g = ui.painter().layout_no_wrap(label.to_string(), theme::body(13.0), c);
            theme::paint_line(&ui.painter().with_clip_rect(r), g, tx, r.top() + 4.0, 16.9, c);
            if let Some(s) = sub {
                let g = ui.painter().layout_no_wrap(s.to_string(), theme::body(12.0), p.text_faint);
                theme::paint_line(ui.painter(), g, tx, r.top() + 20.9, 15.6, p.text_faint);
            }
            *y += h + 2.0;
            resp.clicked()
        };
        let title = |ui: &mut Ui, y: &mut f32, t: &str| {
            let g = ui.painter().layout_no_wrap(t.to_string(), theme::weight(ui, "bold", 12.0), p.text_faint);
            theme::paint_line(ui.painter(), g, left + 8.0, *y + 8.0, 15.6, p.text_faint);
            *y += 31.6;
        };
        if query.is_empty() {
            for (gi, (name, tabs)) in [("Options", OPTIONS.to_vec()), ("Core plugins", plugin_tabs.clone())].into_iter().enumerate() {
                if tabs.is_empty() {
                    continue;
                }
                if gi > 0 {
                    y += 22.0;
                }
                title(ui, &mut y, &tr(name));
                for t in tabs {
                    if row(ui, &mut y, Some(t.icon()), &tr(t.label()), None, st.tab == t, Id::unique(("settings-nav", t.label()))) {
                        st.tab = t;
                        st.sub = None;
                    }
                }
            }
        } else {
            // Search results: every matching setting, with the tab it lives in.
            let mut hits: Vec<Hit> = Vec::new();
            for t in OPTIONS.iter().chain(plugin_tabs.iter()) {
                let mut pg = Page { ui: &mut *ui, p, tab: *t, collect: Some(&mut hits), query: query.clone(), x: 0.0, w: 600.0, y: 0.0, card: None, items_in_card: 0, heading: None, groups: 0, reveal: None, cur: String::new() };
                page(&mut pg, ws, &mut st, *t);
                if tr(t.label()).to_lowercase().contains(&query) {
                    hits.push((*t, String::new()));
                }
            }
            if hits.is_empty() {
                let g = ui.painter().layout_no_wrap(tr("No settings found."), theme::body(13.0), p.text_faint);
                theme::paint_line(ui.painter(), g, left + 8.0, y + 4.0, 16.9, p.text_faint);
                y += 24.9;
            }
            for (i, (t, name)) in hits.iter().enumerate() {
                let tab_t = tr(t.label());
                let (label, sub) = if name.is_empty() { (tab_t.as_str(), None) } else { (name.as_str(), Some(tab_t.as_str())) };
                if row(ui, &mut y, Some(t.icon()), label, sub, false, Id::unique(("settings-hit", i))) {
                    st.tab = *t;
                    st.sub = None;
                    st.reveal = (!name.is_empty()).then(|| (*t, name.clone(), ui.input(|i| i.time)));
                    st.search.clear();
                }
            }
        }
        ui.allocate_rect(Rect::from_min_max(ui.min_rect().min, pos2(left + w, y + 12.0)), Sense::hover());
    });

    // ---- page
    let content = Rect::from_min_max(pos2(nav.right(), rect.top()), rect.max);
    let side = ((content.width() - 700.0) / 2.0).max(if content.width() < 500.0 { 12.0 } else { 32.0 });
    let mut cui = ui.new_child(egui::UiBuilder::new().max_rect(content).id_salt(("settings-page", st.tab.label())));
    cui.set_clip_rect(content.intersect(ui.clip_rect()));
    egui::ScrollArea::vertical().id_salt(("settings-scroll", st.tab.label(), st.sub.is_some())).auto_shrink([false; 2]).show(&mut cui, |ui| {
        let x = content.left() + side;
        let w = (ui.max_rect().right() - side - x).max(200.0);
        if let Some(sub) = st.sub {
            sub_page(ui, ws, p, &mut st, sub, x, w);
            return;
        }
        let reveal = st.reveal.as_ref().filter(|r| r.0 == st.tab).map(|r| (r.1.clone(), r.2));
        let tab = st.tab;
        let mut pg = Page { ui, p, tab, collect: None, query: String::new(), x, w, y: content.top() + 48.0, card: None, items_in_card: 0, heading: None, groups: 0, reveal, cur: String::new() };
        page(&mut pg, ws, &mut st, tab);
        pg.finish();
    });
    if st.reveal.as_ref().is_some_and(|r| ui.input(|i| i.time) - r.2 > 1.5) {
        st.reveal = None;
    }
    // Text controls keep their own buffers in the same state; merge them.
    let texts: HashMap<String, String> = ui.data(|d| d.get_temp::<State>(state_id())).map(|s| s.texts).unwrap_or_default();
    st.texts = texts;
    ui.data_mut(|d| d.insert_temp(state_id(), st));
}

/// Show settings; returns false once closed.
pub fn show(ctx: &egui::Context, ws: &mut Workspace, p: &Palette) -> bool {
    let mut open = true;
    let popout = ws.config.app.bool("settingsPopoutWindow") && !ctx.embed_viewports();
    if popout {
        let title = format!("Settings - {} - Europium", ws.vault.root.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default());
        let vid = egui::ViewportId::from_hash_of("europium-settings");
        ctx.show_viewport_immediate(vid, egui::ViewportBuilder::default().with_title(title).with_app_id("europium").with_inner_size([1100.0, 760.0]).with_min_inner_size([640.0, 400.0]), |ui, _class| {
            let ctx = ui.ctx().clone();
            if ctx.input(|i| i.viewport().close_requested()) {
                open = false;
            }
            if ctx.input(|i| i.key_pressed(egui::Key::Escape)) && !escape_used(&ctx) {
                open = false;
            }
            egui::CentralPanel::default().frame(egui::Frame::new().fill(p.bg_primary)).show(ui, |ui| {
                let r = ui.max_rect();
                body(ui, ws, p, r);
            });
        });
    } else {
        // Modal: 90% of the window up to 1100x800, rounded, with a close
        // button; small windows give it nearly all their room.
        let screen = ctx.content_rect();
        let fit = |len: f32, frac: f32, max: f32| if len < 800.0 { (len - 32.0).max(100.0) } else { (len * frac).min(max) };
        let size = vec2(fit(screen.width(), 0.9, 1100.0), fit(screen.height(), 0.85, 800.0));
        let r = egui::Modal::new(Id::unique("settings"))
            .frame(egui::Frame::new().fill(p.bg_primary).corner_radius(12).stroke(Stroke::new(1.0, p.border_hover)))
            .show(ctx, |ui| {
                let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
                let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect).id_salt("settings-modal-body"));
                child.set_clip_rect(rect);
                body(&mut child, ws, p, rect);
                let close = Rect::from_min_size(pos2(rect.right() - 12.0 - 28.0, rect.top() + 12.0), vec2(28.0, 24.0));
                let cr = ui.interact(close, Id::unique("settings-close"), Sense::click()).on_hover_text(tr("Close"));
                cr.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Close"));
                icons::paint_button(ui, &cr, close, Icon::X, p, Btn::new(p));
                if cr.clicked() {
                    open = false;
                }
            });
        if r.should_close() && !escape_used(ctx) {
            open = false;
        }
    }
    if !open {
        ctx.data_mut(|d| d.remove::<State>(state_id()));
    }
    open
}

/// Escape cancels a pending hotkey capture or a sub page before it closes
/// the window.
fn escape_used(ctx: &egui::Context) -> bool {
    let st: Option<State> = ctx.data(|d| d.get_temp(state_id()));
    st.is_some_and(|s| s.capture.is_some() || s.sub.is_some())
}
