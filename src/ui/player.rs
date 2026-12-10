//! Audio files: a small player.

use super::theme::{self, Palette};
use super::{Action, Workspace, icons};
use europium::i18n::tr;
use europium::paths;
use egui::{Sense, Stroke, Ui, pos2, vec2};
use rodio::{Decoder, Source};
use std::time::{Duration, Instant};

/// The file being played. One plays at a time.
pub struct Playing {
    path: String,
    player: rodio::Player,
    /// Sound stops when this goes.
    _sink: rodio::MixerDeviceSink,
    /// When it was last on screen.
    seen: Instant,
}

impl Playing {
    /// It left the screen.
    pub fn gone(&self) -> bool {
        self.seen.elapsed() > Duration::from_secs(1)
    }
}

type Audio = Decoder<std::io::BufReader<std::fs::File>>;

fn open(abs: &std::path::Path) -> Result<Audio, String> {
    let f = std::fs::File::open(abs).map_err(|e| e.to_string())?;
    Decoder::try_from(f).map_err(|e| e.to_string())
}

fn start(abs: &std::path::Path, path: &str, at: Duration) -> Result<Playing, String> {
    let audio = open(abs)?;
    let mut sink = rodio::DeviceSinkBuilder::open_default_sink().map_err(|e| e.to_string())?;
    sink.log_on_drop(false);
    let player = rodio::Player::connect_new(sink.mixer());
    player.append(audio);
    if !at.is_zero() {
        let _ = player.try_seek(at);
    }
    Ok(Playing { path: path.to_string(), player, _sink: sink, seen: Instant::now() })
}

fn time(d: Duration) -> String {
    let s = d.as_secs();
    format!("{}:{:02}", s / 60, s % 60)
}

/// The player of the audio file at `path`.
pub fn show(ui: &mut Ui, ws: &mut Workspace, p: &Palette, path: &str) {
    let abs = ws.vault.abs(path);
    // How long it is; nothing when it can't be played.
    let mtime = ws.vault.get(path).map(|e| e.mtime);
    let lid = egui::Id::unique(("audio-length", path, mtime));
    let known: Option<Option<Duration>> = ui.data(|d| d.get_temp(lid));
    let total = known.unwrap_or_else(|| {
        let t = open(&abs).ok().map(|a| a.total_duration().unwrap_or_default());
        ui.data_mut(|d| d.insert_temp(lid, t));
        t
    });
    let Some(total) = total else {
        ui.label(egui::RichText::new(format!("\"{}\" cannot be displayed here.", paths::basename(path))).color(p.text_muted));
        if ui.button(tr("Open in default app")).clicked() {
            ws.actions.push(Action::OpenInDefaultApp(path.to_string()));
        }
        return;
    };
    if ws.playing.as_ref().is_some_and(|x| x.path == path && x.player.empty()) {
        ws.playing = None;
    }
    let mine = ws.playing.as_mut().filter(|x| x.path == path);
    let (on, pos) = match mine {
        Some(x) => {
            x.seen = Instant::now();
            (!x.player.is_paused(), x.player.get_pos())
        }
        None => (false, Duration::ZERO),
    };
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width().min(400.0), 48.0), Sense::hover());
    ui.painter().rect_filled(r, 24.0, p.bg_secondary_alt);
    let br = egui::Rect::from_center_size(pos2(r.left() + 26.0, r.center().y), vec2(32.0, 32.0));
    let label = if on { "Pause" } else { "Play" };
    let id = super::groups::pane_id(("audio-player", path));
    let b = ui.interact(br, id.with("play"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    b.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    if b.hovered() {
        ui.painter().circle_filled(br.center(), 16.0, p.hover);
    }
    icons::paint(ui.painter(), br.shrink(8.0), icons::Icon::Named(if on { "pause" } else { "play" }), p.text_normal);
    let text = format!("{} / {}", time(pos), time(total));
    let g = ui.painter().layout_no_wrap(text, theme::body(13.0), p.text_normal);
    let tw = g.size().x;
    ui.painter().galley(pos2(br.right() + 6.0, r.center().y - g.size().y / 2.0), g, p.text_normal);
    let bar = egui::Rect::from_min_max(pos2(br.right() + tw + 20.0, r.center().y - 8.0), pos2(r.right() - 22.0, r.center().y + 8.0));
    let s = ui.interact(bar, id.with("seek"), Sense::click_and_drag());
    s.widget_info(|| egui::WidgetInfo::slider(true, pos.as_secs_f64(), "Seek"));
    let part = if total.is_zero() { 0.0 } else { (pos.as_secs_f32() / total.as_secs_f32()).clamp(0.0, 1.0) };
    let x = bar.left() + bar.width() * part;
    ui.painter().hline(bar.x_range(), bar.center().y, Stroke::new(4.0, p.text_faint));
    ui.painter().hline(bar.left()..=x, bar.center().y, Stroke::new(4.0, p.accent));
    if s.hovered() || s.dragged() {
        ui.painter().circle_filled(pos2(x, bar.center().y), 6.0, p.accent);
    }
    let to = s.interact_pointer_pos().filter(|_| s.clicked() || s.drag_stopped()).map(|m| total.mul_f32(((m.x - bar.left()) / bar.width()).clamp(0.0, 1.0)));
    match (to, ws.playing.as_ref().filter(|x| x.path == path)) {
        (Some(to), Some(x)) => {
            let _ = x.player.try_seek(to);
        }
        (None, Some(x)) if b.clicked() => {
            if on { x.player.pause() } else { x.player.play() }
        }
        (to, None) if b.clicked() || to.is_some() => match start(&abs, path, to.unwrap_or_default()) {
            Ok(x) => ws.playing = Some(x),
            Err(e) => ws.notice(format!("Could not play the file: {e}")),
        },
        _ => {}
    }
    if ws.playing.is_some() {
        ui.ctx().request_repaint_after(Duration::from_millis(200));
    }
}
