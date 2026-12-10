//! File recovery: snapshots on save and open, the "Local history" browser
//! and restoring (`file-recovery.json`: `intervalMinutes`, `keepDays`).

use super::theme::{self, Palette};
use super::{Workspace, from_now, settings};
use europium::history::{self, Change, History, Version};
use europium::i18n::tr;
use europium::{fuzzy, paths};
use egui::{Color32, Id, RichText, Sense, Stroke, Ui, vec2};
use std::time::{Duration, Instant};

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

/// The browser's state.
#[derive(Default)]
pub struct Browser {
    path: Option<String>,
    query: String,
    picking: bool,
    versions: Vec<Version>,
    selected: Option<usize>,
    diff: bool,
    /// Every path with snapshots, read when the browser opens.
    paths: Vec<String>,
}

impl Browser {
    pub fn new(ws: &Workspace, path: Option<String>) -> Self {
        let mut b = Browser { paths: ws.history.as_ref().map(History::paths).unwrap_or_default(), ..Default::default() };
        match path {
            Some(p) => b.switch_to(ws, &p),
            None => b.picking = true,
        }
        b
    }

    fn switch_to(&mut self, ws: &Workspace, path: &str) {
        self.path = Some(path.to_string());
        self.query = path.to_string();
        self.picking = false;
        self.versions = ws.history.as_ref().map(|h| h.versions(path)).unwrap_or_default();
        self.selected = (!self.versions.is_empty()).then_some(0);
    }
}

/// Timers for the periodic work.
pub struct Timers {
    resave: Instant,
    cleanup: Instant,
}

impl Default for Timers {
    fn default() -> Self {
        // The first cleanup runs a minute after opening, then hourly.
        let now = Instant::now();
        Timers { resave: now, cleanup: now.checked_sub(Duration::from_secs(3540)).unwrap_or(now) }
    }
}

impl Workspace {
    fn recovery_opt(&self, key: &str, default: f64) -> f64 {
        self.plugin_settings("file-recovery.json")[key].as_f64().unwrap_or(default)
    }

    /// A note was saved, opened or changed on disk: maybe snapshot it.
    pub fn snapshot(&mut self, path: &str, text: &str) {
        if !self.core_plugin("file-recovery") || !history::tracked(path) {
            return;
        }
        let interval = self.recovery_opt("intervalMinutes", history::DEFAULT_INTERVAL_MINUTES);
        if let Some(h) = &mut self.history {
            h.on_changed(path, text, now_ms(), interval);
        }
    }

    /// Snapshot the file's current text, from its buffer or the disk.
    pub fn snapshot_file(&mut self, path: &str) {
        if !self.core_plugin("file-recovery") || !history::tracked(path) {
            return;
        }
        let text = match self.buffers.get(path) {
            Some(b) => Some(b.saved.clone()),
            None => self.vault.read(path).ok(),
        };
        if let Some(t) = text {
            self.snapshot(path, &t);
        }
    }

    /// Every minute retry postponed snapshots; every hour drop old ones.
    pub fn history_tick(&mut self) {
        if self.history.is_none() || !self.core_plugin("file-recovery") {
            return;
        }
        if self.history_timers.resave.elapsed() >= Duration::from_secs(60) {
            self.history_timers.resave = Instant::now();
            let pending = self.history.as_mut().map(History::take_pending).unwrap_or_default();
            for p in pending {
                if self.vault.is_file(&p) {
                    self.snapshot_file(&p);
                }
            }
        }
        if self.history_timers.cleanup.elapsed() >= Duration::from_secs(3600) {
            self.history_timers.cleanup = Instant::now();
            let keep = self.recovery_opt("keepDays", history::DEFAULT_KEEP_DAYS);
            if let Some(h) = &mut self.history {
                h.cleanup(now_ms(), keep);
            }
        }
    }

    /// Write a snapshot back to its file.
    fn restore(&mut self, path: &str, ts: i64) {
        let Some(text) = self.history.as_ref().and_then(|h| h.read(path, ts)) else { return };
        let dir = paths::dirname(path);
        if !dir.is_empty() && !self.vault.is_folder(dir) {
            let _ = self.vault.create_folder(dir);
        }
        let r = if self.vault.is_file(path) { self.vault.write(path, &text) } else { self.vault.create(path, &text) };
        if let Err(e) = r {
            self.notice(format!("Could not restore: {e}"));
            return;
        }
        if let Some(h) = &mut self.history {
            let _ = h.force_add(path, &text, now_ms());
        }
        if let Some(b) = self.buffers.get_mut(path) {
            b.text = text.clone();
            b.saved = text.clone();
            b.dirty_since = None;
            b.version += 1;
            b.disk_mtime = self.vault.get(path).map_or(b.disk_mtime, |e| e.mtime);
        }
        self.index.update_note(&self.vault, path, &text);
        self.notice(europium::i18n::trf("Went back to the version of {{time}}", &[("time", &from_now(ts, now_ms()))]));
    }

    pub fn clear_history(&mut self) {
        if let Some(h) = &mut self.history {
            match h.clear() {
                Ok(()) => self.notice(tr("Local history cleared.")),
                Err(e) => self.notice(format!("Could not clear history: {e}")),
            }
        }
    }
}

/// moment's `llll`: "Sun, Dec 6, 2026 3:04 PM".
fn long_date(ts: i64) -> String {
    let Ok(t) = jiff::Timestamp::from_millisecond(ts) else { return String::new() };
    t.to_zoned_datetime(jiff::tz::TimeZone::system()).strftime("%a, %b %-d, %Y %-I:%M %p").to_string()
}

fn small_toggle(ui: &mut Ui, p: &Palette, label: &str, on: &mut bool) {
    let (r, resp) = ui.allocate_exact_size(vec2(30.0, 17.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Switch, true, *on, label));
    if resp.clicked() {
        *on = !*on;
    }
    let k = super::anim::ease(ui.ctx(), resp.id, *on, 0.15, super::anim::EASE_IN_OUT);
    ui.painter().rect_filled(r, 17.0, super::icons::mix(settings::track(p), p.accent, k));
    let c = egui::pos2(r.left() + 8.5 + (r.width() - 17.0) * k, r.center().y);
    ui.painter().circle_filled(c, 6.5, Color32::WHITE);
}

/// Draw the browser; false once it is closed.
pub fn show(ctx: &egui::Context, ws: &mut Workspace, p: &Palette, b: &mut Browser) -> bool {
    let screen = ctx.content_rect();
    let size = vec2((screen.width() * 0.9).min(1100.0), (screen.height() * 0.85).min(1000.0));
    let mut close = false;
    let mut restore: Option<(String, i64)> = None;
    let title = b.path.as_deref().map_or_else(|| tr("File recovery"), |p| paths::display_name(p).to_string());
    let r = egui::Modal::new(Id::unique("file-recovery"))
        .frame(egui::Frame::new().fill(p.bg_primary).stroke(Stroke::new(1.0, p.border_hover)).corner_radius(10))
        .show(ctx, |ui| {
            ui.set_width(size.x);
            ui.set_height(size.y);
            // Title bar.
            egui::Frame::new().inner_margin(egui::Margin { left: 16, right: 12, top: 12, bottom: 10 }).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&title).size(16.0).strong().color(p.text_normal));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if super::icons::button_ex(ui, super::icons::Icon::X, "Close", p, super::icons::Btn::new(p).on(p.bg_primary)).clicked() {
                            close = true;
                        }
                    });
                });
            });
            let rest = ui.available_rect_before_wrap();
            ui.painter().hline(rest.x_range(), rest.top(), Stroke::new(1.0, p.border));
            let side = egui::Rect::from_min_max(rest.min, egui::pos2(rest.left() + 250.0, rest.bottom()));
            let main = egui::Rect::from_min_max(egui::pos2(side.right() + 1.0, rest.top()), rest.max);
            ui.painter().rect_filled(side, egui::CornerRadius { sw: 10, ..Default::default() }, p.bg_secondary);
            ui.painter().vline(side.right(), side.y_range(), Stroke::new(1.0, p.border));

            // Sidebar: file search and the versions.
            let mut sui = ui.new_child(egui::UiBuilder::new().max_rect(side.shrink(8.0)).id_salt("history-side"));
            let field = sui.add(
                egui::TextEdit::singleline(&mut b.query)
                    .hint_text(tr("Choose a file..."))
                    .desired_width(f32::INFINITY)
                    .margin(egui::Margin::symmetric(8, 5)),
            );
            if field.changed() || field.gained_focus() {
                b.picking = true;
            }
            sui.add_space(8.0);
            egui::ScrollArea::vertical().id_salt("history-list").auto_shrink([false, false]).show(&mut sui, |ui| {
                if b.picking {
                    let ranked = fuzzy::rank(b.query.trim(), b.paths.clone(), |s| s.clone());
                    if b.paths.is_empty() {
                        ui.label(RichText::new(tr("No snapshots found.")).color(p.text_muted).size(theme::UI_SMALL));
                    }
                    for (path, _) in ranked.into_iter().take(200) {
                        if list_item(ui, p, &path, None, false).clicked() {
                            b.switch_to(ws, &path);
                        }
                    }
                } else {
                    for (i, v) in b.versions.clone().iter().enumerate() {
                        if list_item(ui, p, &long_date(v.ts), Some(&history::format_size(v.len)), b.selected == Some(i)).clicked() {
                            b.selected = Some(i);
                        }
                    }
                }
            });

            // Main: the selected version.
            let mut mui = ui.new_child(egui::UiBuilder::new().max_rect(main).id_salt("history-main"));
            let (Some(path), Some(i)) = (b.path.clone(), b.selected) else {
                mui.add_space(24.0);
                mui.vertical_centered(|ui| ui.label(RichText::new(tr("Pick a file on the left to see its earlier versions.")).color(p.text_muted)));
                return;
            };
            let v = b.versions[i].clone();
            let h = ws.history.as_ref();
            let text = h.and_then(|h| h.read(&path, v.ts)).unwrap_or_default();
            egui::Frame::new().inner_margin(egui::Margin { left: 16, right: 16, top: 8, bottom: 8 }).show(&mut mui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(paths::display_name(&path)).strong().color(p.text_normal));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button(tr("Restore")).clicked() {
                            restore = Some((path.clone(), v.ts));
                        }
                        if ui.button(tr("Copy")).clicked() {
                            ui.ctx().copy_text(text.clone());
                            ws.notice(tr("Copied to clipboard"));
                        }
                        ui.add_space(6.0);
                        small_toggle(ui, p, "Show changes", &mut b.diff);
                        ui.label(RichText::new(tr("Show changes")).color(p.text_muted).size(theme::UI_SMALL));
                    });
                });
            });
            let top = mui.min_rect().bottom();
            mui.painter().hline(main.x_range(), top, Stroke::new(1.0, p.border));
            egui::ScrollArea::vertical().id_salt(("history-text", v.ts)).auto_shrink([false, false]).show(&mut mui, |ui| {
                egui::Frame::new().inner_margin(egui::Margin::same(24)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    if b.diff {
                        let prev = b.versions.get(i + 1).and_then(|o| ws.history.as_ref()?.read(&path, o.ts)).unwrap_or_default();
                        diff_view(ui, p, &prev, &text);
                    } else {
                        let font = if paths::is_markdown(&path) { theme::body(super::editor::base_size(ws)) } else { theme::mono(14.0) };
                        ui.add(egui::Label::new(RichText::new(&text).font(font).color(p.text_normal)).selectable(true).wrap());
                    }
                });
            });
        });
    if let Some((path, ts)) = restore {
        ws.restore(&path, ts);
        b.switch_to(ws, &path);
    }
    !(close || r.should_close())
}

fn list_item(ui: &mut Ui, p: &Palette, text: &str, sub: Option<&str>, active: bool) -> egui::Response {
    let r = egui::Frame::new()
        .fill(if active { p.accent } else { Color32::TRANSPARENT })
        .corner_radius(4)
        .inner_margin(egui::Margin::same(8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let c = if active { Color32::WHITE } else { p.text_normal };
            ui.add(egui::Label::new(RichText::new(text).size(theme::UI_SMALL).color(c)).truncate());
            if let Some(s) = sub {
                let c = if active { Color32::from_white_alpha(204) } else { p.text_muted };
                ui.label(RichText::new(s).size(theme::UI_SMALLER).color(c));
            }
        })
        .response
        .interact(Sense::click());
    let r = r.on_hover_cursor(egui::CursorIcon::PointingHand);
    if r.hovered() && !active {
        ui.painter().rect_filled(r.rect, 4.0, p.hover);
    }
    ui.add_space(4.0);
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, text));
    r
}

/// Removed lines on red, added on green; long unchanged runs collapse.
fn diff_view(ui: &mut Ui, p: &Palette, old: &str, new: &str) {
    let lines = history::diff_lines(old, new);
    let red = theme::named_color(p, "red").gamma_multiply(0.2);
    let green = theme::named_color(p, "green").gamma_multiply(0.2);
    ui.spacing_mut().item_spacing.y = 0.0;
    let mut i = 0;
    while i < lines.len() {
        // Unchanged runs keep three lines of context on each side.
        let run = lines[i..].iter().take_while(|l| l.0 == Change::Same).count();
        let (first, last) = (i == 0, i + run == lines.len());
        let limit = if first || last { 5 } else { 10 };
        if run > limit {
            let keep_head = if first { 0 } else { 3 };
            let keep_tail = if last { 0 } else { 3 };
            for l in &lines[i..i + keep_head] {
                diff_line(ui, p, l.1, None);
            }
            let hidden = run - keep_head - keep_tail;
            ui.add(egui::Label::new(RichText::new(format!("⋯ {hidden} unchanged lines")).color(p.text_faint).size(theme::UI_SMALLER)));
            for l in &lines[i + run - keep_tail..i + run] {
                diff_line(ui, p, l.1, None);
            }
            i += run;
            continue;
        }
        let (c, t) = lines[i];
        diff_line(ui, p, t, match c {
            Change::Same => None,
            Change::Removed => Some(red),
            Change::Added => Some(green),
        });
        i += 1;
    }
}

fn diff_line(ui: &mut Ui, p: &Palette, text: &str, bg: Option<Color32>) {
    egui::Frame::new().fill(bg.unwrap_or(Color32::TRANSPARENT)).inner_margin(egui::Margin::symmetric(8, 0)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.add(egui::Label::new(RichText::new(if text.is_empty() { " " } else { text }).color(p.text_normal)).wrap());
    });
}

/// History for a vault, under the app's config folder.
pub fn store_for(global_file: &std::path::Path, root: &std::path::Path) -> History {
    let dir = global_file.parent().map(std::path::Path::to_path_buf).unwrap_or_else(|| europium::config::GlobalConfig::path().parent().map(std::path::Path::to_path_buf).unwrap_or_default());
    History::for_vault(&dir, root)
}
