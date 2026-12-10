//! Window chrome laid out like the original's workspace: ribbon, the two
//! sidedocks (with animated collapse), the root tab header, view headers,
//! the vault profile and the floating status bar.
//!
//! Geometry follows the original's measured layout at 100% zoom: 40 px
//! headers, a 44 px ribbon, 300 px sidedocks, 28x24 clickable icons,
//! 200 px tabs with 10 px curves, and 1 px `--divider-color` borders.

use super::anim;
use super::icons::{self, Btn, Icon};
use super::theme::{self, Palette};
use super::{Action, Buffer, LeftView, Mode, RightView, View, Workspace};
use europium::{links, paths};
use egui::{Color32, CornerRadius, CursorIcon, Id, Pos2, Rect, Sense, Stroke, Ui, UiBuilder, pos2, vec2};

pub const DOCK_MIN: f32 = 200.0;
const HEADER: f32 = theme::HEADER_HEIGHT;
const VIEW_HEADER: f32 = 38.0;
/// Sidedock collapse/expand (`{duration: 140, fn: var(--anim-motion-swing)}`).
const DOCK_SECS: f32 = 0.14;

fn hline(ui: &Ui, x0: f32, x1: f32, y: f32, color: Color32) {
    ui.painter().rect_filled(Rect::from_min_max(pos2(x0, y), pos2(x1, y + 1.0)), 0.0, color);
}

fn vline(ui: &Ui, x: f32, y0: f32, y1: f32, color: Color32) {
    ui.painter().rect_filled(Rect::from_min_max(pos2(x, y0), pos2(x + 1.0, y1)), 0.0, color);
}

/// Lay out and draw the whole vault window.
pub fn show(ui: &mut Ui, ws: &mut Workspace, p: &Palette) {
    let ctx = ui.ctx().clone();
    let full = ui.max_rect();
    let ribbon_on = ws.config.appearance.bool("showRibbon") && ws.config.app.get("showRibbon").as_bool().unwrap_or(true);
    let ribbon_w = if ribbon_on { theme::RIBBON_WIDTH } else { 0.0 };

    // Fit the docks to the window, leaving the editor room.
    let avail = full.width() - ribbon_w;
    let (lshow, rshow) = fit_docks(ws, avail);

    let lid = Id::unique("dock-left-width");
    let rid = Id::unique("dock-right-width");
    let lw = anim::value(&ctx, lid, if ws.left_open { lshow } else { 0.0 }, DOCK_SECS, anim::SWING);
    let rw = anim::value(&ctx, rid, if ws.right_open { rshow } else { 0.0 }, DOCK_SECS, anim::SWING);
    let left_frac = (lw / lshow).clamp(0.0, 1.0);
    let right_frac = (rw / rshow).clamp(0.0, 1.0);

    let x_left = full.left() + ribbon_w;
    let x_root0 = (x_left + lw).round();
    let x_root1 = (full.right() - rw).round();
    let root = Rect::from_min_max(pos2(x_root0, full.top()), pos2(x_root1.max(x_root0), full.bottom()));

    // The root first, so docks paint over anything that spills.
    root_split(ui, root, ws, p, left_frac, right_frac, ribbon_on);

    if lw >= 0.5 {
        let rect = Rect::from_min_max(pos2(x_left, full.top()), pos2(x_root0, full.bottom()));
        dock(ui, rect, lshow, Side::Left, ws, p);
    }
    if rw >= 0.5 {
        let rect = Rect::from_min_max(pos2(x_root1, full.top()), pos2(full.right(), full.bottom()));
        dock(ui, rect, rshow, Side::Right, ws, p);
    }
    if ribbon_on {
        ribbon(ui, Rect::from_min_size(full.min, vec2(ribbon_w, full.height())), ws, p, left_frac);
    }

    // Resize handles on the inner edges of open docks; a dock can grow as
    // far as the editor's minimum width allows.
    let other = |open: bool, w: f32| if open { w } else { 0.0 };
    if ws.left_open && lw >= lshow - 0.5
        && let Some(w) = resize_handle(ui, Id::unique("dock-left-resize"), x_root0, full, lshow, 1.0) {
            let max = (avail - CENTER_MIN - other(ws.right_open, rshow)).max(DOCK_MIN);
            ws.left_size = w.clamp(DOCK_MIN, max);
            anim::set(&ctx, lid, ws.left_size);
        }
    if ws.right_open && rw >= rshow - 0.5
        && let Some(w) = resize_handle(ui, Id::unique("dock-right-resize"), x_root1, full, rshow, -1.0) {
            let max = (avail - CENTER_MIN - other(ws.left_open, lshow)).max(DOCK_MIN);
            ws.right_size = w.clamp(DOCK_MIN, max);
            anim::set(&ctx, rid, ws.right_size);
        }

    status_bar(&ctx, ws, p, full);
}

/// The editor keeps at least this much width while docks fit.
pub const CENTER_MIN: f32 = 320.0;
/// Below this, even a single dock gives way.
const CENTER_FLOOR: f32 = 220.0;

/// Which docks were closed to make room, so they come back when the window
/// grows again (unless toggled by hand meanwhile).
pub struct DockFit {
    prev: Option<(bool, bool)>,
    /// The left dock was opened more recently than the right one.
    left_last: bool,
    auto_left: bool,
    auto_right: bool,
}

impl Default for DockFit {
    /// With no history, the left dock (files) is the one kept.
    fn default() -> Self {
        DockFit { prev: None, left_last: true, auto_left: false, auto_right: false }
    }
}

/// Shown dock widths for the window width `avail` (beside the ribbon),
/// collapsing and restoring docks as the window shrinks and grows. The
/// saved widths are left alone, so the docks return to them.
fn fit_docks(ws: &mut Workspace, avail: f32) -> (f32, f32) {
    let f = &mut ws.dock_fit;
    // Notice docks toggled by hand since last frame.
    if let Some((pl, pr)) = f.prev {
        if ws.left_open != pl {
            f.auto_left = false;
            if ws.left_open {
                f.left_last = true;
            }
        }
        if ws.right_open != pr {
            f.auto_right = false;
            if ws.right_open {
                f.left_last = false;
            }
        }
    }
    let both_fit = 2.0 * DOCK_MIN + CENTER_MIN <= avail;
    let one_fits = DOCK_MIN + CENTER_FLOOR <= avail;
    // Give back docks closed for room, when there is room again.
    if f.auto_left && !ws.left_open && one_fits && (!ws.right_open || both_fit) {
        ws.left_open = true;
        f.auto_left = false;
    }
    if f.auto_right && !ws.right_open && one_fits && (!ws.left_open || both_fit) {
        ws.right_open = true;
        f.auto_right = false;
    }
    // Close docks that cannot fit: the less recently opened one first.
    if ws.left_open && ws.right_open && !both_fit {
        if f.left_last {
            ws.right_open = false;
            f.auto_right = true;
        } else {
            ws.left_open = false;
            f.auto_left = true;
        }
    }
    if ws.left_open && !one_fits {
        ws.left_open = false;
        f.auto_left = true;
    }
    if ws.right_open && !one_fits {
        ws.right_open = false;
        f.auto_right = true;
    }
    f.prev = Some((ws.left_open, ws.right_open));

    // Shrink the open docks (not below the minimum) to leave the editor room.
    let (mut l, mut r) = (ws.left_size.max(DOCK_MIN), ws.right_size.max(DOCK_MIN));
    let center_min = if ws.left_open && ws.right_open { CENTER_MIN } else { CENTER_MIN.min(avail - DOCK_MIN).max(CENTER_FLOOR) };
    let used = if ws.left_open { l } else { 0.0 } + if ws.right_open { r } else { 0.0 };
    let excess = used + center_min - avail;
    if excess > 0.0 {
        let slack_l = if ws.left_open { l - DOCK_MIN } else { 0.0 };
        let slack_r = if ws.right_open { r - DOCK_MIN } else { 0.0 };
        let slack = slack_l + slack_r;
        if slack > 0.0 {
            let k = (excess / slack).min(1.0);
            l -= slack_l * k;
            r -= slack_r * k;
        }
    }
    (l.round(), r.round())
}

/// A 6 px grab area centred on a dock edge; returns the new width while dragged.
fn resize_handle(ui: &mut Ui, id: Id, x: f32, full: Rect, size: f32, dir: f32) -> Option<f32> {
    let rect = Rect::from_min_max(pos2(x - 3.0, full.top() + HEADER), pos2(x + 3.0, full.bottom()));
    let r = ui.interact(rect, id, Sense::drag());
    if r.hovered() || r.dragged() {
        ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
    }
    if r.dragged() {
        let d = r.drag_delta().x * dir;
        if d != 0.0 {
            return Some(size + d);
        }
    }
    None
}

// ---- ribbon -----------------------------------------------------------------

fn ribbon(ui: &mut Ui, rect: Rect, ws: &mut Workspace, p: &Palette, left_frac: f32) {
    let ctx = ui.ctx().clone();
    let head = Rect::from_min_size(rect.min, vec2(rect.width(), HEADER));
    ui.painter().rect_filled(head, 0.0, p.bg_secondary);
    hline(ui, head.left(), head.right(), head.bottom() - 1.0, p.border);

    // With the left dock collapsed the ribbon takes the page colour; the
    // original fades to it after 95 ms over 250 ms, and snaps back.
    let id = Id::unique("ribbon-collapsed");
    let k = if ws.left_open {
        anim::set(&ctx, id, 0.0);
        0.0
    } else {
        anim::value_delayed(&ctx, id, 1.0, 0.25, anim::EASE_IN_OUT, 0.095)
    };
    let body_bg = icons::mix(p.bg_secondary, p.bg_primary, k);
    let body = Rect::from_min_max(pos2(rect.left(), head.bottom()), rect.max);
    ui.painter().rect_filled(body, 0.0, body_bg);
    vline(ui, body.right() - 1.0, body.top(), body.bottom(), p.border);

    // Sidebar toggle, top-left.
    let tr = Rect::from_min_size(rect.min + vec2(8.0, 8.0), vec2(28.0, 24.0));
    let resp = ui.interact(tr, Id::unique("toggle-left"), Sense::click());
    paint_toggle(ui, &resp, tr, Icon::SidebarLeft, p, p.bg_secondary, left_frac);
    let resp = resp.on_hover_text(if ws.left_open { "Collapse" } else { "Expand" });
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Toggle left sidebar"));
    if resp.clicked() {
        ws.left_open = !ws.left_open;
    }

    let actions: [(Icon, &str, &'static str); 9] = [
        (Icon::FileSearch, "Open quick switcher", "switcher:open"),
        (Icon::GitFork, "Open graph view", "graph:open"),
        (Icon::Calendar, "Open today's daily note", "daily-notes"),
        (Icon::Files, "Insert template", "insert-template"),
        (Icon::Terminal, "Open command palette", "command-palette:open"),
        (Icon::Named("layout"), "Manage workspace layouts", "workspaces:open-modal"),
        (Icon::Named("dices"), "Open random note", "random-note"),
        (Icon::Named("file-clock"), "Create new unique note", "zk-prefixer"),
        (Icon::Named("mic"), "Start/stop recording", "audio-recorder:toggle"),
    ];
    let hidden = ws.ribbon_hidden();
    let mut y = body.top() + 8.0;
    for (icon, tip, cmd) in actions {
        if hidden.iter().any(|h| h == tip) || !ws.command_enabled(cmd) {
            continue;
        }
        let r = Rect::from_min_size(pos2(rect.left() + 7.5, y), vec2(28.0, 24.0));
        let resp = ui.interact(r, Id::unique(("ribbon", cmd)), Sense::click());
        let mut b = Btn::new(p).on(body_bg);
        if cmd == "audio-recorder:toggle" && ws.recorder.is_some() {
            b = b.active(true);
            b.color = Some(p.red);
        }
        icons::paint_button(ui, &resp, r, icon, p, b);
        let resp = resp.on_hover_text(europium::i18n::tr(tip));
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tip));
        if resp.clicked() {
            ws.actions.push(Action::Command(cmd));
        }
        y += 30.0;
    }
}

/// The sidebar toggle glyph: its inner bar widens when the dock is open
/// (8.33% -> 24% of the box, following the dock animation).
fn paint_toggle(ui: &Ui, resp: &egui::Response, rect: Rect, icon: Icon, p: &Palette, surface: Color32, frac: f32) {
    let hovered = resp.hovered();
    let bg = if hovered { icons::over(surface, p.hover) } else { surface };
    if hovered {
        ui.painter().rect_filled(rect, 4.0, bg);
    }
    let lit = anim::ease(ui.ctx(), resp.id.with("icon-op"), hovered, 0.14, anim::EASE_IN_OUT);
    let color = icons::mix(bg, p.icon, 0.85 + 0.15 * lit);
    let inner = 2.0 + (5.76 - 2.0) * frac;
    icons::paint_full(ui.painter(), Rect::from_center_size(rect.center(), vec2(16.0, 16.0)), icon, color, 2.0, 0.0, Some(inner));
}

// ---- sidedocks ---------------------------------------------------------------

#[derive(Clone, Copy, PartialEq)]
enum Side {
    Left,
    Right,
}

/// A dock: `visible` is the on-screen (possibly animating) rect; content is
/// laid out at the full `size` width and clipped, as the original pins
/// `min-width` while the container width animates.
fn dock(ui: &mut Ui, visible: Rect, size: f32, side: Side, ws: &mut Workspace, p: &Palette) {
    let content = Rect::from_min_size(visible.min, vec2(size, visible.height()));
    let clip = visible.intersect(ui.clip_rect());
    let mut child = ui.new_child(UiBuilder::new().max_rect(content).id_salt(if side == Side::Left { "dock-left" } else { "dock-right" }));
    child.set_clip_rect(clip);
    let ui = &mut child;
    ui.painter().rect_filled(visible, 0.0, p.bg_secondary);

    // Header with view tabs.
    let head = Rect::from_min_size(content.min, vec2(size, HEADER));
    hline(ui, head.left(), head.right(), head.bottom() - 1.0, p.border);
    let mut x = head.left() + 8.0;
    match side {
        Side::Left => {
            let items = [(LeftView::Files, Icon::FolderClosed, "Files"), (LeftView::Search, Icon::Search, "Search"), (LeftView::Bookmarks, Icon::Bookmark, "Bookmarks")];
            let plugin = |v: LeftView| match v {
                LeftView::Files => "file-explorer",
                LeftView::Search => "global-search",
                LeftView::Bookmarks => "bookmarks",
            };
            let items: Vec<_> = items.into_iter().filter(|i| ws.core_plugin(plugin(i.0))).collect();
            if !items.iter().any(|i| i.0 == ws.left_view)
                && let Some(i) = items.first()
            {
                ws.left_view = i.0;
            }
            for (v, icon, tip) in items {
                if dock_tab(ui, pos2(x, head.top() + 7.0), icon, tip, ws.left_view == v, p) {
                    ws.left_view = v;
                }
                x += 31.0;
            }
        }
        Side::Right => {
            let items = [
                (RightView::Backlinks, Icon::LinksIn, "Backlinks"),
                (RightView::Outgoing, Icon::LinksOut, "Outgoing links"),
                (RightView::Tags, Icon::Tags, "Tags"),
                (RightView::Properties, Icon::Archive, "All properties"),
                (RightView::FileProperties, Icon::Named("info"), "File properties"),
                (RightView::Outline, Icon::List, "Outline"),
                (RightView::Footnotes, Icon::Named("file-signature"), "Footnotes"),
            ];
            let plugin = |v: RightView| match v {
                RightView::Backlinks => "backlink",
                RightView::Outgoing => "outgoing-link",
                RightView::Tags => "tag-pane",
                RightView::Properties | RightView::FileProperties => "properties",
                RightView::Outline => "outline",
                RightView::Footnotes => "footnotes",
            };
            let items: Vec<_> = items.into_iter().filter(|i| ws.core_plugin(plugin(i.0))).collect();
            if !items.iter().any(|i| i.0 == ws.right_view)
                && let Some(i) = items.first()
            {
                ws.right_view = i.0;
            }
            for (v, icon, tip) in items {
                if dock_tab(ui, pos2(x, head.top() + 7.0), icon, tip, ws.right_view == v, p) {
                    ws.right_view = v;
                }
                x += 31.0;
            }
        }
    }

    // Body.
    let profile_h = if side == Side::Left { 42.0 } else { 0.0 };
    let body = Rect::from_min_max(pos2(content.left(), head.bottom()), pos2(content.right(), content.bottom() - profile_h));
    let mut body_ui = ui.new_child(UiBuilder::new().max_rect(body).id_salt("dock-body"));
    body_ui.set_clip_rect(body.intersect(clip));
    match side {
        Side::Left => super::panels::left_body(&mut body_ui, ws, p),
        Side::Right => super::panels::right_body(&mut body_ui, ws, p),
    }

    if side == Side::Left {
        vault_profile(ui, Rect::from_min_max(pos2(content.left(), body.bottom()), content.max), ws, p);
    }

    // Divider between dock and root (drawn by the resize handle originally).
    match side {
        Side::Left => vline(ui, visible.right() - 1.0, visible.top(), visible.bottom(), p.border),
        Side::Right => vline(ui, visible.left(), visible.top(), visible.bottom(), p.border),
    }
}

/// A dock header tab (28x25, hover/selected background, full-opacity icon).
fn dock_tab(ui: &mut Ui, at: Pos2, icon: Icon, tip: &str, selected: bool, p: &Palette) -> bool {
    let rect = Rect::from_min_size(at, vec2(28.0, 25.0));
    let resp = ui.interact(rect, Id::unique(("dock-tab", tip)), Sense::click());
    if selected || resp.hovered() {
        ui.painter().rect_filled(rect, 4.0, icons::over(p.bg_secondary, p.hover));
    }
    icons::paint(ui.painter(), Rect::from_center_size(rect.center() + vec2(0.0, 0.5), vec2(16.0, 16.0)), icon, p.icon);
    let resp = resp.on_hover_text(europium::i18n::tr(tip));
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Tab, true, tip));
    resp.clicked()
}

fn vault_profile(ui: &mut Ui, rect: Rect, ws: &mut Workspace, p: &Palette) {
    hline(ui, rect.left(), rect.right(), rect.top(), p.border);
    // Vault switcher: chevrons + vault name.
    let sw = Rect::from_min_size(rect.min + vec2(8.0, 9.0), vec2(rect.width() - 76.0, 25.0));
    let resp = ui.interact(sw, Id::unique("vault-switcher"), Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(sw, 4.0, icons::over(p.bg_secondary, p.hover));
    }
    icons::paint(ui.painter(), Rect::from_min_size(sw.min + vec2(8.0, 4.5), vec2(16.0, 16.0)), Icon::ChevronsUpDown, p.text_normal);
    let name = ws.vault.name().to_string();
    let galley = ui.painter().layout_no_wrap(name.clone(), theme::weight(ui, "medium", theme::UI_SMALL), p.text_normal);
    theme::paint_line(&ui.painter().with_clip_rect(sw.shrink(2.0)), galley, sw.left() + 32.0, sw.top() + 4.0, 16.9, p.text_normal);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Switch vault"));
    egui::Popup::menu(&resp).show(|ui| {
        ui.set_min_width(200.0);
        let vaults = ws.known_vaults.clone();
        for v in vaults {
            let n = v.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            let current = v == ws.vault.root;
            if ui.add(egui::Button::selectable(current, n)).clicked() && !current {
                ws.actions.push(Action::SwitchVault(v));
                ui.close();
            }
        }
        ui.separator();
        if ui.button(europium::i18n::tr("Manage vaults...")).clicked() {
            ws.actions.push(Action::Command("app:open-vault"));
            ui.close();
        }
    });
    let y = rect.top() + 9.5;
    let help = Rect::from_min_size(pos2(rect.right() - 64.0, y), vec2(28.0, 24.0));
    let r = ui.interact(help, Id::unique("vault-help"), Sense::click());
    icons::paint_button(ui, &r, help, Icon::Help, p, Btn::new(p));
    if r.on_hover_text(europium::i18n::tr("Help")).clicked() {
        ws.actions.push(Action::OpenExternal("https://github.com/d1scard/Europium#readme".into()));
    }
    let set = Rect::from_min_size(pos2(rect.right() - 36.0, y), vec2(28.0, 24.0));
    let r = ui.interact(set, Id::unique("vault-settings"), Sense::click());
    icons::paint_button(ui, &r, set, Icon::Settings, p, Btn::new(p));
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Settings"));
    if r.on_hover_text(europium::i18n::tr("Settings")).clicked() {
        ws.actions.push(Action::Command("app:open-settings"));
    }
}

// ---- root split --------------------------------------------------------------

fn root_split(ui: &mut Ui, rect: Rect, ws: &mut Workspace, p: &Palette, _left_frac: f32, right_frac: f32, ribbon_on: bool) {
    use super::groups::set_pane;
    if !ws.groups.is_split() {
        // The main window's one group (focus may be in a popout window).
        let g = ws.groups.leaves()[0];
        ws.with_group(g, |ws| group(ui, rect, ws, p, right_frac, ribbon_on, (true, true)));
        set_pane(ws.groups.focused);
        return;
    }
    let mut rects = vec![];
    ws.groups.root.layout(rect, &mut rects);
    // A press anywhere in a group focuses it first.
    if let Some(pt) = ui.input(|i| if i.pointer.any_pressed() { i.pointer.interact_pos() } else { None })
        && let Some((g, _)) = rects.iter().find(|(_, r)| r.contains(pt))
        && ui.ctx().layer_id_at(pt).is_none_or(|l| l.order == egui::Order::Background)
    {
        ws.focus_group(*g);
    }
    for (g, r) in rects {
        // The sidebar toggles sit in the top corner groups.
        let corners = (r.left() <= rect.left() + 0.5 && r.top() <= rect.top() + 0.5, r.right() >= rect.right() - 0.5 && r.top() <= rect.top() + 0.5);
        ws.with_group(g, |ws| group(ui, r, ws, p, right_frac, ribbon_on, corners));
    }
    set_pane(ws.groups.focused);
    // Borders between groups, draggable.
    let mut borders = vec![];
    ws.groups.root.borders(rect, &mut vec![], &mut borders);
    for (path, i, across, at, split) in borders {
        let (line, cursor) = if across {
            vline(ui, at - 0.5, split.top(), split.bottom(), p.border);
            (Rect::from_x_y_ranges(at - 4.0..=at + 4.0, split.y_range()), egui::CursorIcon::ResizeHorizontal)
        } else {
            hline(ui, split.left(), split.right(), at - 0.5, p.border);
            (Rect::from_x_y_ranges(split.x_range(), at - 4.0..=at + 4.0), egui::CursorIcon::ResizeVertical)
        };
        let r = ui.interact(line, Id::unique(("group-border", &path, i)), Sense::drag()).on_hover_cursor(cursor);
        if r.dragged() {
            let d = r.drag_delta();
            let (delta, len) = if across { (d.x, split.width()) } else { (d.y, split.height()) };
            ws.groups.root.drag(&path, i, delta, len);
        }
    }
}

/// One tab group: its tab header and the active tab's view. `corners`
/// says whether it holds the left and right sidebar toggles.
pub(super) fn group(ui: &mut Ui, rect: Rect, ws: &mut Workspace, p: &Palette, right_frac: f32, ribbon_on: bool, corners: (bool, bool)) {
    let mut child = ui.new_child(UiBuilder::new().max_rect(rect).id_salt(("root-split", super::groups::current_pane())));
    child.set_clip_rect(rect.intersect(ui.clip_rect()));
    let ui = &mut child;
    let head = Rect::from_min_size(rect.min, vec2(rect.width(), HEADER));
    ui.painter().rect_filled(head, 0.0, p.bg_secondary);
    hline(ui, head.left(), head.right(), head.bottom() - 1.0, p.border);
    tab_header(ui, head, ws, p, right_frac, ribbon_on, corners);

    let below = Rect::from_min_max(pos2(rect.left(), head.bottom()), rect.max);
    ui.painter().rect_filled(below, 0.0, p.bg_primary);
    let show_header = ws.config.appearance.bool("showViewHeader") && ws.config.app.get("showViewHeader").as_bool().unwrap_or(true);
    if ws.stacked && !ws.tabs.is_empty() {
        stacked(ui, below, ws, p, show_header);
        return;
    }
    pane(ui, below, ws, p, show_header);
}

/// One pane: its view header and content, for the active tab.
fn pane(ui: &mut Ui, rect: Rect, ws: &mut Workspace, p: &Palette, show_header: bool) {
    let view = ws.active_view().clone();
    let top = if show_header {
        view_header(ui, Rect::from_min_size(rect.min, vec2(rect.width(), VIEW_HEADER)), ws, p, &view);
        rect.top() + VIEW_HEADER
    } else {
        rect.top()
    };
    let content = Rect::from_min_max(pos2(rect.left(), top), rect.max);
    let mut cui = ui.new_child(UiBuilder::new().max_rect(content).id_salt(("view", ws.active, ws.tab().uid)));
    cui.set_clip_rect(content.intersect(ui.clip_rect()));
    super::view_content(&mut cui, ws, p, &view);
}

/// Stacked tabs: each tab is a 40 px spine and a 700 px pane, side by side
/// and scrolling sideways; spines stick to the edges and panes slide over
/// the ones before them (`.mod-stacked`).
fn stacked(ui: &mut Ui, area: Rect, ws: &mut Workspace, p: &Palette, show_header: bool) {
    const SPINE: f32 = 40.0;
    let ctx = ui.ctx().clone();
    let n = ws.tabs.len();
    let s = area.width();
    let room = (s - SPINE * n as f32).max(300.0);
    let w = 700.0_f32.min(room).max(room / n as f32);
    let max_scroll = (n as f32 * (SPINE + w) - s).max(0.0);
    let sid = super::groups::pane_id("stack-scroll");
    let (mut target, last): (f32, Option<usize>) = ctx.data(|d| d.get_temp(sid)).unwrap_or((0.0, None));
    // Bring a newly active tab into view (`scrollIntoView`).
    if last != Some(ws.active) {
        let i = ws.active as f32;
        let before = SPINE * (i + 1.0) + i * w;
        let after = SPINE * (n as f32 - i - 1.0);
        let (lo, hi) = (before - SPINE * (i + 1.0), before + w - s + after);
        if target < hi {
            target = hi;
        } else if target > lo {
            target = lo;
        }
    }
    if ui.rect_contains_pointer(area) {
        target -= ui.input(|i| i.smooth_scroll_delta.x);
    }
    let target = target.clamp(0.0, max_scroll);
    ctx.data_mut(|d| d.insert_temp(sid, (target, Some(ws.active))));
    let scroll = ctx.animate_value_with_time(sid.with("anim"), target, 0.25);

    // Where everything sits once sticky positioning is applied.
    let items: Vec<(Rect, Rect)> = (0..n)
        .map(|i| {
            let flow = i as f32 * (SPINE + w) - scroll;
            let hx = flow.clamp(SPINE * i as f32, s - SPINE * (n - i) as f32);
            let px = (flow + SPINE).max(SPINE * (i + 1) as f32);
            let spine = Rect::from_min_size(pos2(area.left() + hx, area.top()), vec2(SPINE, area.height()));
            let pane = Rect::from_min_size(pos2(area.left() + px, area.top()), vec2(w, area.height()));
            (spine, pane)
        })
        .collect();
    // A press activates the topmost spine or pane under the pointer.
    if let Some(pt) = ui.input(|i| if i.pointer.any_pressed() { i.pointer.interact_pos() } else { None })
        && area.contains(pt)
    {
        let mut hit = None;
        for (i, (sp, pa)) in items.iter().enumerate() {
            if sp.contains(pt) || pa.contains(pt) {
                hit = Some(i);
            }
        }
        if let Some(i) = hit
            && i != ws.active
        {
            ws.active = i;
            ws.editor.reset_for_new_view();
        }
    }
    let active = ws.active;
    let mut close = None;
    for (i, (spine, pane_rect)) in items.into_iter().enumerate() {
        // Panes out of sight are not drawn (`is-hidden`).
        let visible = pane_rect.right() > area.left() + SPINE * (i + 1) as f32 && pane_rect.left() < area.right();
        // Spine, with its shadow and outline on the left.
        for k in 0..8 {
            let a = (12.0 * (1.0 - k as f32 / 8.0)) as u8;
            ui.painter().rect_filled(Rect::from_min_size(pos2(spine.left() - 1.0 - k as f32, spine.top()), vec2(1.0, spine.height())).intersect(area), 0.0, Color32::from_black_alpha(a));
        }
        ui.painter().rect_filled(spine, 0.0, p.bg_primary);
        vline(ui, spine.left() - 0.5, spine.top(), spine.bottom(), p.border);
        let uid = ws.tabs[i].uid;
        let resp = ui.interact(spine, super::groups::pane_id(("stack-spine", uid)), Sense::click());
        let title = ws.tabs[i].view().title();
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, i == active, &title));
        let mut y = spine.top() + 8.0;
        let close_rect = Rect::from_min_size(pos2(spine.center().x - 12.0, y), vec2(24.0, 24.0));
        if i == active || resp.hovered() || ui.rect_contains_pointer(close_rect) {
            let cr = ui.interact(close_rect, super::groups::pane_id(("stack-close", uid)), Sense::click());
            icons::paint_button(ui, &cr, close_rect, Icon::X, p, Btn::new(p).on(p.bg_primary).size(24.0, 24.0));
            cr.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Close"));
            if cr.clicked() {
                close = Some(i);
            }
        }
        y += 28.0;
        let color = if i == active { p.text_normal } else { p.text_muted };
        let room = (spine.bottom() - y - 16.0).max(0.0);
        let mut job = egui::text::LayoutJob::simple_singleline(title.clone(), theme::body(theme::UI_SMALL), color);
        job.wrap = egui::text::TextWrapping::truncate_at_width(room);
        let g = ui.painter().layout_job(job);
        // `writing-mode: vertical-lr`: reads top to bottom.
        let at = pos2(spine.center().x + g.size().y / 2.0, y + 4.0);
        ui.painter().add(egui::epaint::TextShape::new(at, g, color).with_angle(std::f32::consts::FRAC_PI_2));
        if resp.middle_clicked() {
            close = Some(i);
        }

        // The pane.
        let clip = pane_rect.intersect(area);
        ui.painter().rect_filled(clip, 0.0, p.bg_primary);
        if !visible || clip.width() <= 0.0 {
            continue;
        }
        let mut pui = ui.new_child(UiBuilder::new().max_rect(pane_rect).id_salt(("stack-pane", uid)));
        pui.set_clip_rect(clip.intersect(ui.clip_rect()));
        if i == active {
            pane(&mut pui, pane_rect, ws, p, show_header);
        } else {
            // Draw it as if it were active, without touching the real
            // editor state, jumps or title focus.
            let real = std::mem::replace(&mut ws.active, i);
            let mut scratch = super::editor::EditorState::default();
            scratch.folds = ws.editor.folds.clone();
            std::mem::swap(&mut ws.editor, &mut scratch);
            let jump = ws.jump.take();
            let focus = std::mem::take(&mut ws.focus_title);
            pane(&mut pui, pane_rect, ws, p, show_header);
            ws.focus_title = focus;
            ws.jump = jump;
            std::mem::swap(&mut ws.editor, &mut scratch);
            ws.active = real;
        }
    }
    if let Some(i) = close {
        ws.actions.push(Action::CloseTab(i));
    }
}

/// Tabs closed this frame shrink away (`width -> 0, opacity -> 0`, 200 ms).
#[derive(Clone)]
struct Ghost {
    index: usize,
    title: String,
    width: f32,
    start: f64,
}

/// Remember a closed tab so its header can animate out.
fn tab_closed(ctx: &egui::Context, index: usize, title: String) {
    let now = ctx.input(|i| i.time);
    let width = ctx.data(|d| d.get_temp::<f32>(super::groups::pane_id("tab-width"))).unwrap_or(200.0);
    ctx.data_mut(|d| {
        let v: &mut Vec<Ghost> = d.get_temp_mut_or_default(super::groups::pane_id("tab-ghosts"));
        v.push(Ghost { index, title, width, start: now });
    });
    ctx.request_repaint();
}

fn tab_header(ui: &mut Ui, head: Rect, ws: &mut Workspace, p: &Palette, right_frac: f32, ribbon_on: bool, corners: (bool, bool)) {
    let ctx = ui.ctx().clone();
    for (i, title) in ws.closed_tabs.drain(..) {
        tab_closed(&ctx, i, title);
    }
    let now = ctx.input(|i| i.time);
    let mut x0 = head.left() + 8.0;
    // Without a ribbon the left toggle moves into the tab header.
    if !ribbon_on && corners.0 {
        let tr = Rect::from_min_size(pos2(x0, head.top() + 8.0), vec2(28.0, 24.0));
        let r = ui.interact(tr, super::groups::pane_id("toggle-left-root"), Sense::click());
        paint_toggle(ui, &r, tr, Icon::SidebarLeft, p, p.bg_secondary, if ws.left_open { 1.0 } else { 0.0 });
        if r.on_hover_text(europium::i18n::tr("Toggle left sidebar")).clicked() {
            ws.left_open = !ws.left_open;
        }
        x0 += 36.0;
    }
    let toggle_x = head.right() - 44.0;
    let list_x = if corners.1 { toggle_x - 26.0 } else { head.right() - 32.0 };
    let avail = (list_x - 4.0 - x0 - 32.0).max(40.0);
    let n = ws.tabs.len().max(1) as f32;
    let even = (avail / n).min(200.0).floor();
    // With many, the others get narrow before the open one does.
    let open_w = even.max(90.0).min(avail);
    let tab_w = if even < open_w { ((avail - open_w) / (n - 1.0).max(1.0)).floor().max(2.0) } else { even };
    ctx.data_mut(|d| d.insert_temp(super::groups::pane_id("tab-width"), tab_w));

    // Tabs seen for the first time after startup grow in.
    let seen_id = super::groups::pane_id("tabs-seen");
    let first_frame = ctx.data(|d| d.get_temp::<bool>(super::groups::pane_id("tabs-ready"))).is_none();
    let mut seen: std::collections::HashSet<u64> = ctx.data(|d| d.get_temp(seen_id)).unwrap_or_default();

    let mut ghosts: Vec<Ghost> = ctx.data(|d| d.get_temp(super::groups::pane_id("tab-ghosts"))).unwrap_or_default();
    ghosts.retain(|g| now - g.start < 0.2);
    ctx.data_mut(|d| d.insert_temp(super::groups::pane_id("tab-ghosts"), ghosts.clone()));

    let mut x = x0;
    let mut close = None;
    let mut activate = None;
    // Stacked tabs show their headers as spines beside the notes instead.
    let count = if ws.stacked { 0 } else { ws.tabs.len() };
    let mut tab_rects: Vec<(usize, Rect)> = Vec::new();
    for i in 0..=count {
        // Ghosts sit where their tab used to be.
        for g in ghosts.iter().filter(|g| g.index == i) {
            let t = (((now - g.start) / 0.2) as f32).clamp(0.0, 1.0);
            let k = 1.0 - anim::bezier(anim::EASE, t);
            let w = g.width * k;
            let r = Rect::from_min_size(pos2(x, head.top() + 6.0), vec2(w, 34.0));
            let color = icons::mix(p.bg_secondary, p.text_muted, k);
            let galley = ui.painter().layout_no_wrap(g.title.clone(), theme::body(theme::UI_SMALL), color);
            theme::paint_line(&ui.painter().with_clip_rect(r.shrink2(vec2(4.0, 0.0))), galley, r.left() + 10.0, r.top() + 7.0, 16.9, color);
            x += w;
            ctx.request_repaint();
        }
        if i == count {
            break;
        }
        let uid = ws.tabs[i].uid;
        let grow = if first_frame || seen.contains(&uid) {
            seen.insert(uid);
            1.0
        } else {
            anim::appear(&ctx, super::groups::pane_id(("tab-grow", uid)), 0.0, 1.0, 0.2, anim::EASE)
        };
        if grow >= 1.0 {
            seen.insert(uid);
        }
        let w = (if i == ws.active { open_w } else { tab_w } * grow).round();
        let r = Rect::from_min_size(pos2(x, head.top() + 6.0), vec2(w, 34.0));
        tab_rects.push((i, r));
        x += w;
    }
    ctx.data_mut(|d| {
        d.insert_temp(seen_id, seen);
        d.insert_temp(super::groups::pane_id("tabs-ready"), true);
    });

    let hovered_tab = tab_rects.iter().find(|(_, r)| ui.rect_contains_pointer(*r)).map(|(i, _)| *i);
    for &(i, r) in &tab_rects {
        let active = i == ws.active;
        let resp = ui.interact(r, super::groups::pane_id(("tab", ws.tabs[i].uid)), Sense::click_and_drag());
        // Tabs drag to another place in this or another group's tab bar.
        resp.dnd_set_drag_payload(super::groups::DraggedTab { group: super::groups::current_pane(), index: i });
        let title = ws.tabs[i].view().title();
        let path = ws.tabs[i].view().path().map(str::to_string);
        let dirty = path.as_deref().and_then(|pth| ws.buffers.get(pth)).is_some_and(Buffer::is_dirty);
        let opacity = (r.width() / if active { open_w } else { tab_w }).clamp(0.0, 1.0);
        if active {
            paint_active_tab(ui, r, p.bg_primary, p.bg_secondary, p.border);
        } else if resp.hovered() {
            let inner = Rect::from_min_max(r.min + vec2(0.0, 0.0), r.max - vec2(0.0, 4.0));
            ui.painter().rect_filled(inner, CornerRadius { nw: 8, ne: 8, sw: 8, se: 8 }, icons::over(p.bg_secondary, p.hover));
        }
        // Divider to the right of inactive, unhovered neighbours.
        if i + 1 < count && i != ws.active && i + 1 != ws.active && hovered_tab != Some(i) && hovered_tab != Some(i + 1) {
            vline(ui, r.right() - 1.0, r.top() + 8.0, r.top() + 24.0, p.border_hover);
        }
        let surface = if active { p.bg_primary } else { p.bg_secondary };
        let base = if active { p.text_normal } else { p.text_muted };
        let color = icons::mix(surface, base, opacity);
        // No room for it in a narrow tab.
        let close_rect = if r.width() > 40.0 { Rect::from_min_size(pos2(r.right() - 27.0, r.top() + 5.5), vec2(20.0, 20.0)) } else { Rect::from_min_size(r.right_top(), vec2(0.0, 0.0)) };
        let pinned = ws.tabs[i].pinned;
        let show_close = pinned || active || resp.hovered() || ui.rect_contains_pointer(close_rect);
        let title_w = if show_close && r.width() > 40.0 { r.width() - 37.0 } else { r.width() - 14.0 };
        let galley = ui.painter().layout_no_wrap(title.clone(), theme::body(theme::UI_SMALL), color);
        let clip = Rect::from_min_size(pos2(r.left() + 10.0, r.top()), vec2(title_w.max(0.0), r.height()));
        theme::paint_line(&ui.painter().with_clip_rect(clip.intersect(ui.clip_rect())), galley, r.left() + 10.0, r.top() + 7.0, 16.9, color);
        let close_resp = ui.interact(close_rect, super::groups::pane_id(("tab-close", ws.tabs[i].uid)), Sense::click());
        if show_close && r.width() > 40.0 {
            if close_resp.hovered() {
                ui.painter().rect_filled(close_rect, 4.0, icons::over(surface, p.hover));
            }
            // A pinned tab shows its pin, which unpins it.
            let icon = if pinned { Icon::Named("pin") } else { Icon::X };
            icons::paint(ui.painter(), close_rect.shrink(if pinned { 3.0 } else { 2.0 }), icon, icons::mix(surface, p.icon, if close_resp.hovered() { 1.0 } else { 0.85 }));
        } else if dirty && r.width() > 40.0 {
            ui.painter().circle_filled(close_rect.center(), 3.0, p.text_muted);
        }
        close_resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, if pinned { "Unpin" } else { "Close" }));
        if pinned && close_resp.clicked() {
            ws.tabs[i].pinned = false;
        } else if !pinned && (close_resp.clicked() || resp.middle_clicked()) {
            close = Some(i);
        } else if resp.clicked() {
            activate = Some(i);
        }
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, active, &title));
        if resp.hovered()
            && let Some(pth) = &path
        {
            super::preview::hovering(ui, ws, "tab-header", pth, "", r);
        }
        // Right-click: the tab menu.
        if resp.secondary_clicked() {
            activate = Some(i);
        }
        let mut cmd = None;
        resp.context_menu(|ui| {
            ui.set_min_width(180.0);
            for (label, id) in [
                (if pinned { "Unpin" } else { "Pin" }, "workspace:toggle-pin"),
                ("", ""),
                ("Close", "workspace:close"),
                ("Close others", "workspace:close-others-tab-group"),
                ("Close all", "workspace:close-all"),
                ("", ""),
                ("Split right", "workspace:split-vertical"),
                ("Split down", "workspace:split-horizontal"),
                ("Open in new window", "workspace:open-in-new-window"),
                ("Move to new window", "workspace:move-to-new-window"),
            ] {
                if id.is_empty() {
                    ui.separator();
                } else if ui.button(europium::i18n::tr(label)).clicked() {
                    cmd = Some(id);
                    ui.close();
                }
            }
        });
        if let Some(c) = cmd {
            ws.active = i;
            ws.actions.push(Action::Command(c));
        }
        let tip = path.unwrap_or_else(|| title.clone());
        resp.on_hover_text(tip);
    }

    // A dragged tab dropped on this bar goes where the pointer is.
    let bar = ui.interact(head, super::groups::pane_id("tab-bar-drop"), Sense::hover());
    if let Some(pt) = ui.input(|i| i.pointer.hover_pos()).filter(|pt| head.contains(*pt))
        && egui::DragAndDrop::has_payload_of_type::<super::groups::DraggedTab>(&ctx)
    {
        let at = tab_rects.iter().filter(|(_, r)| r.center().x < pt.x).count();
        let x = tab_rects.get(at).map_or(x, |(_, r)| r.left());
        vline(ui, x, head.top() + 8.0, head.bottom() - 8.0, p.accent);
        if let Some(d) = bar.dnd_release_payload::<super::groups::DraggedTab>() {
            ws.actions.push(Action::MoveTab { from: (d.group, d.index), to: (super::groups::current_pane(), at) });
        }
    }

    // New tab.
    let nr = Rect::from_min_size(pos2(x + 8.0, head.top() + 8.5), vec2(24.0, 24.0));
    let resp = ui.interact(nr, super::groups::pane_id("new-tab"), Sense::click());
    icons::paint_button(ui, &resp, nr, Icon::Plus, p, Btn::new(p).size(24.0, 24.0));
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "New tab"));
    if resp.on_hover_text(europium::i18n::tr("New tab")).clicked() {
        ws.actions.push(Action::Command("workspace:new-tab"));
    }

    // Tab list.
    let lr = Rect::from_min_size(pos2(list_x, head.top() + 8.5), vec2(24.0, 24.0));
    let resp = ui.interact(lr, super::groups::pane_id("tab-list"), Sense::click());
    icons::paint_button(ui, &resp, lr, Icon::ChevronDown, p, Btn::new(p).size(24.0, 24.0));
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Tab list"));
    egui::Popup::menu(&resp).show(|ui| {
        ui.set_min_width(220.0);
        for i in 0..ws.tabs.len() {
            let title = ws.tabs[i].view().title();
            if ui.add(egui::Button::selectable(i == ws.active, title)).clicked() {
                activate = Some(i);
                ui.close();
            }
        }
        ui.separator();
        if ui.button(europium::i18n::tr(if ws.stacked { "Unstack tabs" } else { "Stack tabs" })).clicked() {
            ws.actions.push(Action::Command("workspace:toggle-stacked-tabs"));
            ui.close();
        }
        if ui.button(europium::i18n::tr("Close all")).clicked() {
            ws.actions.push(Action::Command("workspace:close-all"));
            ui.close();
        }
    });

    // Right sidebar toggle.
    if corners.1 {
        let tr = Rect::from_min_size(pos2(toggle_x, head.top() + 8.0), vec2(28.0, 24.0));
        let r = ui.interact(tr, super::groups::pane_id("toggle-right"), Sense::click());
        paint_toggle(ui, &r, tr, Icon::SidebarRight, p, p.bg_secondary, right_frac);
        let r = r.on_hover_text(if ws.right_open { "Collapse" } else { "Expand" });
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Toggle right sidebar"));
        if r.clicked() {
            ws.right_open = !ws.right_open;
        }
    }

    if let Some(i) = activate {
        ws.active = i;
        ws.editor.reset_for_new_view();
    }
    if let Some(i) = close {
        ws.actions.push(Action::CloseTab(i));
    }
}

/// The active tab: rounded top, joined to the page with 10 px outward curves.
fn paint_active_tab(ui: &Ui, r: Rect, fill: Color32, header: Color32, outline: Color32) {
    let curve = 10.0f32.min(r.width() / 2.0);
    ui.painter().rect_filled(r, CornerRadius { nw: 10, ne: 10, sw: 0, se: 0 }, fill);
    for (sq, center) in [
        (Rect::from_min_size(pos2(r.left() - curve, r.bottom() - curve), vec2(curve, curve)), pos2(r.left() - curve, r.bottom() - curve)),
        (Rect::from_min_size(pos2(r.right(), r.bottom() - curve), vec2(curve, curve)), pos2(r.right() + curve, r.bottom() - curve)),
    ] {
        ui.painter().rect_filled(sq, 0.0, fill);
        ui.painter().with_clip_rect(sq).circle_filled(center, curve, header);
    }
    // 1px `--tab-outline-color` hugging the shape from outside.
    let mut pts: Vec<Pos2> = Vec::new();
    let arc = |pts: &mut Vec<Pos2>, c: Pos2, r: f32, a0: f32, a1: f32| {
        for i in 0..=8 {
            let a = (a0 + (a1 - a0) * i as f32 / 8.0).to_radians();
            pts.push(pos2(c.x + r * a.cos(), c.y + r * a.sin()));
        }
    };
    let (l, rt, t, b) = (r.left(), r.right(), r.top(), r.bottom());
    arc(&mut pts, pos2(l - curve, b - curve), curve - 0.5, 90.0, 0.0);
    arc(&mut pts, pos2(l + 10.0, t + 10.0), 10.5, 180.0, 270.0);
    arc(&mut pts, pos2(rt - 10.0, t + 10.0), 10.5, 270.0, 360.0);
    arc(&mut pts, pos2(rt + curve, b - curve), curve - 0.5, 180.0, 90.0);
    ui.painter().add(egui::Shape::line(pts, Stroke::new(1.0, outline)));
}

// ---- view header ---------------------------------------------------------------

fn view_header(ui: &mut Ui, rect: Rect, ws: &mut Workspace, p: &Palette, view: &View) {
    // Several headers show at once with stacked tabs.
    let uid = ws.tab().uid;
    let surface = p.bg_primary;
    let (can_back, can_fwd) = {
        let t = ws.tab();
        (t.pos > 0, t.pos + 1 < t.history.len())
    };
    let y = rect.top() + 6.5;
    for (dx, icon, tip, can, cmd) in
        [(12.0, Icon::ArrowLeft, "Navigate back", can_back, "app:go-back"), (40.0, Icon::ArrowRight, "Navigate forward", can_fwd, "app:go-forward")]
    {
        let r = Rect::from_min_size(pos2(rect.left() + dx, y), vec2(28.0, 24.0));
        let resp = ui.interact(r, super::groups::pane_id(("view-nav", tip, uid)), if can { Sense::click() } else { Sense::hover() });
        if can {
            icons::paint_button(ui, &resp, r, icon, p, Btn::new(p).on(surface));
        } else {
            // `aria-disabled`: faint icon, no hover.
            icons::paint(ui.painter(), Rect::from_center_size(r.center(), vec2(16.0, 16.0)), icon, icons::mix(surface, p.text_faint, 1.0));
        }
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, can, tip));
        if can && resp.on_hover_text(tip).clicked() {
            ws.actions.push(Action::Command(cmd));
        }
    }

    // Actions, right to left.
    let mut ax = rect.right() - 12.0 - 28.0;
    let path = view.path().map(str::to_string);
    let mode = match view {
        View::Note { mode, .. } => Some(*mode),
        _ => None,
    };
    if let Some(path) = &path {
        let r = Rect::from_min_size(pos2(ax, y), vec2(28.0, 24.0));
        let resp = ui.interact(r, super::groups::pane_id(("view-more", uid)), Sense::click());
        icons::paint_button(ui, &resp, r, Icon::MoreVertical, p, Btn::new(p).on(surface));
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "More options"));
        let resp = resp.on_hover_text(europium::i18n::tr("More options"));
        egui::Popup::menu(&resp).show(|ui| super::file_menu(ui, ws, path, mode));
        ax -= 28.0;
    }
    if matches!(view, View::Graph | View::LocalGraph(_)) {
        let r = Rect::from_min_size(pos2(ax, y), vec2(28.0, 24.0));
        let resp = ui.interact(r, super::groups::pane_id(("view-more", uid)), Sense::click());
        icons::paint_button(ui, &resp, r, Icon::MoreVertical, p, Btn::new(p).on(surface));
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "More options"));
        let resp = resp.on_hover_text(europium::i18n::tr("More options"));
        egui::Popup::menu(&resp).show(|ui| {
            for (label, cmd) in [("Split right", "workspace:split-vertical"), ("Split down", "workspace:split-horizontal")] {
                if ui.button(europium::i18n::tr(label)).clicked() {
                    ws.actions.push(Action::Command(cmd));
                    ui.close();
                }
            }
            ui.separator();
            if ui.button(europium::i18n::tr("Copy screenshot")).clicked() {
                ws.graph_shot = true;
                ui.close();
            }
        });
    }
    if let Some(m) = mode {
        let r = Rect::from_min_size(pos2(ax, y), vec2(28.0, 24.0));
        let resp = ui.interact(r, super::groups::pane_id(("view-mode", uid)), Sense::click());
        let (icon, tip) = if m == Mode::Edit {
            (Icon::BookOpen, "Current view: editing\nClick to read\nCtrl+Click to open to the right")
        } else {
            (Icon::Named("edit-3"), "Current view: reading\nClick to edit\nCtrl+Click to open to the right")
        };
        icons::paint_button(ui, &resp, r, icon, p, Btn::new(p).on(surface));
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tip.lines().next().unwrap_or(tip)));
        if resp.on_hover_text(tip).clicked() {
            ws.actions.push(Action::Command("markdown:toggle-preview"));
        }
        ax -= 28.0;
    }
    // The original shows the bookmark action only once the note is
    // bookmarked (bookmarking itself is in the "More options" menu).
    if let Some(path) = &path
        && ws.bookmarks.iter().any(|b| b == path)
        && ws.core_plugin("bookmarks")
    {
        let marked = true;
        let r = Rect::from_min_size(pos2(ax, y), vec2(28.0, 24.0));
        let resp = ui.interact(r, super::groups::pane_id(("view-bookmark", uid)), Sense::click());
        let tip = if marked { "Bookmarked" } else { "Bookmark" };
        if marked {
            let bg = if resp.hovered() { icons::over(surface, p.hover) } else { surface };
            if resp.hovered() {
                ui.painter().rect_filled(r, 4.0, bg);
            }
            icons::paint_filled(ui.painter(), Rect::from_center_size(r.center(), vec2(16.0, 16.0)), Icon::Bookmark, icons::mix(bg, p.text_accent, 0.85));
        } else {
            icons::paint_button(ui, &resp, r, Icon::Bookmark, p, Btn::new(p).on(surface));
        }
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tip));
        if resp.on_hover_text(tip).clicked() {
            ws.actions.push(Action::ToggleBookmark(path.clone()));
        }
        ax -= 28.0;
    }

    // Title with breadcrumbs: `Folder / Sub / Title`.
    let mut x = rect.left() + 76.0;
    // Title line box: 10.1 px below the header top, 16.9 px tall.
    let box_top = rect.top() + 10.1;
    let max_x = ax - 8.0;
    let painter = ui.painter().with_clip_rect(Rect::from_min_max(pos2(x, rect.top()), pos2(max_x, rect.bottom())).intersect(ui.clip_rect()));
    if let Some(path) = &path {
        let dir = paths::dirname(path);
        if !dir.is_empty() {
            let mut acc = String::new();
            for part in dir.split('/') {
                if !acc.is_empty() {
                    acc.push('/');
                }
                acc.push_str(part);
                let g = ui.painter().layout_no_wrap(part.to_string(), theme::body(theme::UI_SMALL), p.text_muted);
                let br = Rect::from_min_size(pos2(x, box_top - 2.0), vec2(g.size().x + 8.0, 20.9));
                let resp = ui.interact(br, super::groups::pane_id(("crumb", acc.as_str(), uid)), Sense::click());
                if resp.hovered() {
                    painter.rect_filled(br, 4.0, icons::over(surface, p.hover));
                }
                let c = if resp.hovered() { p.text_normal } else { p.text_muted };
                theme::paint_line(&painter, g, x + 4.0, box_top, 16.9, c);
                if resp.clicked() {
                    ws.actions.push(Action::RevealInExplorer(acc.clone()));
                }
                x = br.right();
                let s = ui.painter().layout_no_wrap("/".into(), theme::body(theme::UI_SMALL), p.text_faint);
                let sw = s.size().x;
                theme::paint_line(&painter, s, x + 1.0, box_top, 16.9, p.text_faint);
                x += sw + 2.0;
            }
        }
    }
    let title = view.title();
    let g = ui.painter().layout_no_wrap(title.clone(), theme::body(theme::UI_SMALL), p.text_normal);
    let x = if x > rect.left() + 76.0 { x + 4.0 } else { x };
    let tr = theme::paint_line(&painter, g, x, box_top, 16.9, p.text_normal);
    if path.is_some() {
        let resp = ui.interact(tr, super::groups::pane_id(("view-title", uid)), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &title));
        if resp.on_hover_cursor(CursorIcon::Text).clicked() {
            ws.focus_title = true;
        }
    }
}

// ---- status bar ------------------------------------------------------------------

struct Item {
    segments: Vec<String>,
    action: Option<&'static str>,
    /// An icon-only item (24x18, 16px glyph) instead of text segments.
    icon: Option<Icon>,
}

fn status_bar(ctx: &egui::Context, ws: &mut Workspace, p: &Palette, full: Rect) {
    let mut items: Vec<Item> = Vec::new();
    if let Some(path) = ws.active_note() {
        let n: usize = ws.index.backlinks(&ws.vault, &path).iter().filter(|(s, _)| **s != path).map(|x| x.1).map(Vec::len).sum();
        if ws.core_plugin("backlink") {
            items.push(Item { segments: vec![format!("{n} backlink{}", if n == 1 { "" } else { "s" })], action: Some("backlink:open"), icon: None });
        }
        let text = ws.buffers.get(&path).map(|b| b.text.clone());
        if let Some(text) = &text {
            if ws.core_plugin("properties") {
                let props = links::frontmatter_range(text)
                    .map(|r| {
                        let inner = text[r.clone()].trim_start_matches("---").trim_end().trim_end_matches("---");
                        links::parse_frontmatter_props(inner).len()
                    })
                    .unwrap_or(0);
                if props > 0 {
                    items.push(Item { segments: vec![format!("{props} propert{}", if props == 1 { "y" } else { "ies" })], action: Some("properties:open"), icon: None });
                }
            }
            // Editor status: reading / source / live preview.
            let reading = matches!(ws.active_view(), View::Note { mode: Mode::Read, .. });
            let icon = if reading {
                Icon::BookOpen
            } else if ws.config.app.bool("livePreview") {
                Icon::Named("edit-3")
            } else {
                Icon::Named("code-2")
            };
            items.push(Item { segments: vec!["editor-status".into()], action: Some("editor-status"), icon: Some(icon) });
            if ws.core_plugin("word-count") {
                let (words, chars) = links::count_words_chars(text);
                items.push(Item {
                    segments: vec![format!("{words} word{}", if words == 1 { "" } else { "s" }), format!("{chars} character{}", if chars == 1 { "" } else { "s" })],
                    action: None,
                    icon: None,
                });
            }
        }
    }
    let offline = europium::net::offline();
    items.push(Item { segments: vec!["offline".into()], action: Some("app:toggle-offline"), icon: Some(Icon::Named(if offline { "wifi-off" } else { "wifi" })) });
    let font = theme::body(theme::UI_SMALLER);
    let galleys: Vec<Vec<std::sync::Arc<egui::Galley>>> =
        items.iter().map(|it| it.segments.iter().map(|s| ctx.fonts_mut(|f| f.layout_no_wrap(s.clone(), font.clone(), p.text_muted))).collect()).collect();
    let widths: Vec<f32> = items
        .iter()
        .zip(&galleys)
        .map(|(it, gs)| if it.icon.is_some() { 24.0 } else { gs.iter().map(|g| g.size().x).sum::<f32>() + 8.0 * (gs.len() as f32 - 1.0) + 8.0 })
        .collect();
    let total = widths.iter().sum::<f32>() + 4.0 * (widths.len() as f32 - 1.0) + 4.0 + 8.0 + 1.0;
    let bar = Rect::from_min_max(pos2(full.right() - total, full.bottom() - 27.0), full.max);
    egui::Area::new(Id::unique("status-bar")).order(egui::Order::Middle).fixed_pos(bar.min).interactable(true).show(ctx, |ui| {
        ui.set_min_size(bar.size());
        let painter = ui.painter();
        painter.rect_filled(bar, CornerRadius { nw: 8, ne: 0, sw: 0, se: 0 }, p.bg_secondary);
        // 1px top and left borders following the rounded corner.
        painter.rect_stroke(
            Rect::from_min_max(bar.min + vec2(0.5, 0.5), bar.max + vec2(2.0, 2.0)),
            CornerRadius { nw: 8, ne: 0, sw: 0, se: 0 },
            Stroke::new(1.0, p.border),
            egui::StrokeKind::Middle,
        );
        let mut x = bar.left() + 5.0;
        let y = bar.top() + 5.0;
        for ((it, gs), w) in items.iter().zip(galleys).zip(widths) {
            let r = Rect::from_min_size(pos2(x, y), vec2(w, 18.0));
            let resp = ui.interact(r, Id::unique(("status", it.segments[0].as_str())), if it.action.is_some() { Sense::click() } else { Sense::hover() });
            let hover = it.action.is_some() && resp.hovered();
            if hover {
                ui.painter().rect_filled(r, 4.0, icons::over(p.bg_secondary, p.hover));
            }
            let mut tx = r.left() + 4.0;
            if let Some(icon) = it.icon {
                let switch = it.action == Some("app:toggle-offline");
                let c = if switch && offline { p.text_accent } else if hover { p.text_normal } else { p.text_muted };
                icons::paint(ui.painter(), Rect::from_min_size(pos2(r.left() + 4.0, r.top() + 1.0), vec2(16.0, 16.0)), icon, c);
                if switch {
                    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, offline, "Offline mode"));
                    let tip = if offline { "Offline mode is on. Click to go online." } else { "Online. Click for offline mode." };
                    if resp.on_hover_text(europium::i18n::tr(tip)).clicked() {
                        ws.actions.push(Action::Command("app:toggle-offline"));
                    }
                    x += w + 4.0;
                    continue;
                }
                let reading = matches!(ws.active_view(), View::Note { mode: Mode::Read, .. });
                let live = ws.config.app.bool("livePreview");
                let resp = resp.on_hover_text(if reading { "Reading" } else if live { "Editing (Live Preview)" } else { "Editing (Source mode)" });
                egui::Popup::menu(&resp).show(|ui| {
                    let pick = |ui: &mut Ui, on: bool, icon: Icon, label: &str| {
                        let r = ui.add(egui::Button::new(label).selected(on));
                        icons::paint(ui.painter(), Rect::from_min_size(r.rect.left_center() - vec2(20.0, 8.0), vec2(16.0, 16.0)), icon, p.icon);
                        r.clicked()
                    };
                    if pick(ui, reading, Icon::BookOpen, "Reading") {
                        ws.actions.push(Action::SetMode(Mode::Read));
                    }
                    if pick(ui, !reading && !live, Icon::Named("code-2"), "Editing (Source mode)") {
                        let _ = ws.config.app.set("livePreview", serde_json::Value::Bool(false));
                        ws.actions.push(Action::SetMode(Mode::Edit));
                    }
                    if pick(ui, !reading && live, Icon::Named("edit-3"), "Editing (Live Preview)") {
                        let _ = ws.config.app.set("livePreview", serde_json::Value::Bool(true));
                        ws.actions.push(Action::SetMode(Mode::Edit));
                    }
                });
                x += w + 4.0;
                continue;
            }
            for g in gs {
                let c = if hover { p.text_normal } else { p.text_muted };
                let gw = g.size().x;
                // Items are `inline-flex` with `line-height: 1`; the text line
                // box starts at the item's top edge.
                theme::paint_line(ui.painter(), g, tx, r.top() + 2.0, 12.0, c);
                tx += gw + 8.0;
            }
            if let Some(a) = it.action
                && resp.clicked()
            {
                ws.actions.push(Action::Command(a));
            }
            x += w + 4.0;
        }
    });
}
