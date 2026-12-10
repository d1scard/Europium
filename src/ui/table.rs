//! Tables in Live Preview: drawn as tables, and edited in their cells.

use super::reader::{self, Ctx, Inline};
use super::theme::{self, Palette};
use super::{icons, Workspace};
use europium::editing::{self, ColAlign};
use europium::i18n::tr;
use egui::text::{CCursor, CCursorRange};
use egui::{pos2, vec2, Event, EventFilter, Id, Key, KeyboardShortcut, Modifiers, Pos2, Rect, Response, Sense, Ui};
use egui::text_edit::TextEditState;
use pulldown_cmark::Alignment;

/// The cell being edited.
pub struct Cell {
    /// The editor (by its id) and where the table starts in its note.
    pub owner: Id,
    pub start: usize,
    pub row: usize,
    pub col: usize,
    /// What is typed, pipes and line breaks as they read.
    pub text: String,
    /// Selected, in bytes.
    pub sel: (usize, usize),
    /// Take the focus (and put the cursor at `sel`).
    pub focus: bool,
    /// Put the cursor where this was clicked.
    at: Option<Pos2>,
    /// A command changed the text.
    pub dirty: bool,
    /// Its menu was open.
    menu: bool,
    /// The cursor is on the text's first row, its last, its start, its end.
    edges: [bool; 4],
}

impl Cell {
    /// Edit cell (`row`, `col`), whose source is `src`.
    pub fn new(owner: Id, start: usize, row: usize, col: usize, src: &str) -> Cell {
        let text = unescape(src);
        let n = text.len();
        Cell { owner, start, row, col, text, sel: (n, n), focus: true, at: None, dirty: false, menu: false, edges: [true; 4] }
    }
}

/// What came of showing a table.
#[derive(Default)]
pub struct Done {
    /// The table's new source.
    pub text: Option<String>,
    /// Where the note's own cursor goes (bytes from the table's start; -1
    /// is the line before).
    pub caret: Option<isize>,
    /// The note takes the focus back.
    pub focus: bool,
}

/// A cell's source, as it is edited.
fn unescape(src: &str) -> String {
    src.replace("\\|", "|").replace("<br>", "\n").replace("<br/>", "\n").replace("<br />", "\n")
}

/// Typed text as a cell's source.
fn escape(text: &str) -> String {
    text.trim().replace("\\|", "|").replace('|', "\\|").replace('\n', "<br>")
}

/// The table in `raw` as it can be edited: all of it, or not at all.
pub fn rows(raw: &str) -> Option<(Vec<Vec<String>>, Vec<ColAlign>)> {
    let (rows, aligns, len) = editing::table_rows(raw)?;
    (len == raw.len()).then_some((rows, aligns))
}

enum Go {
    To(usize, usize, bool),
    /// Out of the table: past it, or before.
    Out(bool),
}

/// Show the table `raw`, which starts at byte `start` of the note in editor
/// `owner`. `hit` senses clicks over all of it.
#[allow(clippy::too_many_arguments)]
pub fn show(ui: &mut Ui, ws: &mut Workspace, p: &Palette, path: &str, owner: Id, start: usize, raw: &str, base: f32, hit: &Response) -> Done {
    let mut done = Done::default();
    let Some((mut rows, aligns)) = rows(raw) else { return done };
    let cols = aligns.len();
    let cid = Id::unique(("lp-cell", owner));
    let blank = vec![String::new(); cols];
    let mut edited = false;
    let mine = ws.editor.cell.as_ref().is_some_and(|c| c.owner == owner && c.start == start);
    let mut cell = if mine { ws.editor.cell.take() } else { None };
    if cell.as_ref().is_some_and(|c| c.row >= rows.len() || c.col >= cols) {
        cell = None;
    }

    // Keys that leave the cell.
    if let Some(c) = &cell
        && ui.memory(|m| m.has_focus(cid))
    {
        let (r, k, [first, last, at_start, at_end]) = (c.row, c.col, c.edges);
        let mut go = None;
        ui.input_mut(|i| {
            i.events.retain(|e| {
                let Event::Key { key, pressed: true, modifiers: m, .. } = e else { return true };
                if m.command || m.ctrl || m.alt || go.is_some() {
                    return true;
                }
                go = match key {
                    Key::Tab if m.shift => Some(if k > 0 { Go::To(r, k - 1, false) } else if r > 0 { Go::To(r - 1, cols - 1, false) } else { Go::To(0, 0, false) }),
                    Key::Tab => Some(if k + 1 < cols { Go::To(r, k + 1, false) } else { Go::To(r + 1, 0, false) }),
                    Key::Enter if !m.shift => Some(Go::To(r + 1, k, false)),
                    Key::Escape => Some(Go::Out(true)),
                    Key::ArrowUp if first && !m.shift => Some(if r > 0 { Go::To(r - 1, k, false) } else { Go::Out(false) }),
                    Key::ArrowDown if last && !m.shift => Some(if r + 1 < rows.len() { Go::To(r + 1, k, false) } else { Go::Out(true) }),
                    Key::ArrowLeft if at_start && !m.shift => Some(if k > 0 { Go::To(r, k - 1, false) } else if r > 0 { Go::To(r - 1, cols - 1, false) } else { Go::Out(false) }),
                    Key::ArrowRight if at_end && !m.shift => Some(if k + 1 < cols { Go::To(r, k + 1, true) } else if r + 1 < rows.len() { Go::To(r + 1, 0, true) } else { Go::Out(true) }),
                    _ => None,
                };
                go.is_none()
            });
        });
        match go {
            Some(Go::To(r, k, at_start)) => {
                // Past the last row there is a new one.
                if r >= rows.len() {
                    rows.push(blank.clone());
                    edited = true;
                }
                let mut c = Cell::new(owner, start, r, k, &rows[r][k]);
                if at_start {
                    c.sel = (0, 0);
                }
                cell = Some(c);
            }
            Some(Go::Out(after)) if after || start > 0 => {
                done.caret = Some(if after { raw.len() as isize + 1 } else { -1 });
                done.focus = true;
                cell = None;
                ui.ctx().request_repaint();
            }
            _ => {}
        }
    }

    // Draw.
    let cx = Ctx::new(ui, p, base, path);
    let inl: Vec<Vec<Vec<Inline>>> = rows.iter().map(|r| r.iter().map(|c| reader::cell_inlines(&c.replace("\\|", "|"))).collect()).collect();
    let font = theme::text(base);
    let mut content: Vec<Vec<f32>> = inl.iter().enumerate().map(|(ri, r)| r.iter().map(|c| reader::inline_width(ui, &cx, c, ri == 0)).collect()).collect();
    if let Some(c) = &cell {
        let w = c.text.lines().map(|l| ui.painter().layout_no_wrap(l.to_string(), font.clone(), p.text_normal).size().x).fold(0.0, f32::max);
        content[c.row][c.col] = w + 4.0;
    }
    let al: Vec<Alignment> = aligns
        .iter()
        .map(|a| match a {
            ColAlign::Center => Alignment::Center,
            ColAlign::Right => Alignment::Right,
            _ => Alignment::Left,
        })
        .collect();
    let stretch = cell.as_ref().map(|c| (c.row, c.col));
    let mut resp: Option<Response> = None;
    let rects = reader::grid(ui, &cx, &content, &al, stretch, &mut |ui, r, k| {
        let Some(c) = cell.as_mut().filter(|c| (c.row, c.col) == (r, k)) else {
            reader::paragraph(ui, ws, &cx, &inl[r][k], base, r == 0);
            return;
        };
        if c.focus {
            let mut st = TextEditState::default();
            let at = |b: usize| CCursor::new(editing::byte_to_char(&c.text, b));
            st.cursor.set_char_range(Some(CCursorRange::two(at(c.sel.0), at(c.sel.1))));
            st.store(ui.ctx(), cid);
            ui.memory_mut(|m| m.request_focus(cid));
            c.focus = false;
        }
        let out = egui::TextEdit::multiline(&mut c.text)
            .id(cid)
            .frame(egui::Frame::NONE)
            .font(font.clone())
            .text_color(p.text_normal)
            .desired_rows(1)
            .desired_width(ui.available_width())
            .align(match al[k] {
                Alignment::Center => egui::Align2::CENTER_TOP,
                Alignment::Right => egui::Align2::RIGHT_TOP,
                _ => egui::Align2::LEFT_TOP,
            })
            .lock_focus(true)
            .return_key(KeyboardShortcut::new(Modifiers::SHIFT, Key::Enter))
            .event_filter(EventFilter { tab: true, horizontal_arrows: true, vertical_arrows: true, escape: true })
            .show(ui);
        let _ = egui::Response::clone(&out.response).accessible_name("Table cell");
        if let Some(pos) = c.at.take() {
            let mut st = out.state.clone();
            st.cursor.set_char_range(Some(CCursorRange::one(out.galley.cursor_from_pos(pos - out.galley_pos))));
            st.store(ui.ctx(), cid);
        }
        if let Some(r) = out.cursor_range {
            let (x, y) = (r.primary.index.0.min(r.secondary.index.0), r.primary.index.0.max(r.secondary.index.0));
            c.sel = (editing::char_to_byte(&c.text, x), editing::char_to_byte(&c.text, y));
            let row = out.galley.layout_from_cursor(r.primary).row;
            let one = x == y;
            c.edges = [row == 0, row + 1 >= out.galley.rows.len(), one && x == 0, one && c.sel.1 == c.text.len()];
        }
        c.dirty |= out.response.changed();
        resp = Some(egui::Response::clone(&out.response));
    });
    let Some(whole) = rects.first().and_then(|r| r.first()).zip(rects.last().and_then(|r| r.last())).map(|(a, b)| a.union(*b)) else { return done };
    if let Some(c) = cell.as_mut().filter(|c| c.dirty) {
        c.dirty = false;
        rows[c.row][c.col] = escape(&c.text);
        edited = true;
    }

    // Focus gone elsewhere: done, but the note's cursor stays on the cell,
    // for commands run from elsewhere.
    let menu = egui::Popup::is_any_open(ui.ctx());
    if let (Some(c), Some(r)) = (&mut cell, &resp) {
        if c.menu && !menu {
            ui.memory_mut(|m| m.request_focus(cid));
        } else if !menu && !r.has_focus() && !ui.memory(|m| m.has_focus(cid)) {
            if !ui.memory(|m| m.has_focus(owner)) {
                done.caret = Some(editing::cell_start(raw, c.row, c.col) as isize);
            }
            cell = None;
        }
    }
    if let Some(c) = &mut cell {
        c.menu = menu;
    }

    // A click edits a cell; the other button opens its menu too.
    let pressed = hit.clicked() || hit.secondary_clicked();
    if pressed
        && let Some(pos) = hit.interact_pointer_pos().or_else(|| ui.input(|i| i.pointer.interact_pos()))
        && let Some((r, k)) = rects.iter().enumerate().find_map(|(r, row)| row.iter().position(|b| b.contains(pos)).map(|k| (r, k)))
    {
        let mut c = Cell::new(owner, start, r, k, &rows[r][k]);
        c.at = Some(pos);
        c.menu = hit.secondary_clicked();
        cell = Some(c);
        ui.ctx().request_repaint();
    }
    let mut cmd = None;
    for r in [Some(hit), resp.as_ref()].into_iter().flatten() {
        r.context_menu(|ui| menu_items(ui, &mut cmd));
    }

    // Past the right and bottom edges, buttons that add a column or a row.
    let pointer = ui.input(|i| i.pointer.hover_pos());
    let near = pointer.is_some_and(|pos| ui.clip_rect().contains(pos) && whole.expand2(vec2(22.0, 22.0)).contains(pos));
    if near && !menu {
        let right = Rect::from_min_max(pos2(whole.right() + 4.0, whole.top()), pos2(whole.right() + 20.0, whole.bottom()));
        let below = Rect::from_min_max(pos2(whole.left(), whole.bottom() + 2.0), pos2(whole.right(), whole.bottom() + 16.0));
        for (rect, name, row) in [(right, "Add column after", false), (below, "Add row after", true)] {
            let r = ui.interact(rect, owner.with(("lp-table-add", start, row)), Sense::click()).on_hover_text(tr(name));
            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
            ui.painter().rect_filled(rect, 4.0, if r.hovered() { p.hover } else { p.bg_secondary });
            icons::paint(ui.painter(), Rect::from_center_size(rect.center(), vec2(12.0, 12.0)), icons::Icon::Plus, if r.hovered() { p.text_normal } else { p.text_muted });
            if r.clicked() {
                let (tr_, tc) = (rows.len() - 1, cols - 1);
                cell = Some(Cell::new(owner, start, if row { tr_ } else { 0 }, if row { 0 } else { tc }, ""));
                cmd = Some(if row { "editor:table-row-after" } else { "editor:table-col-after" });
            }
        }
    }
    if let Some(c) = cmd {
        ws.editor.pending_command = Some(c);
        ui.ctx().request_repaint();
    }
    if edited {
        done.text = Some(editing::table_source(&rows, &aligns));
    }
    if let Some(c) = cell {
        ws.editor.cell = Some(c);
    }
    done
}

/// The menu of a cell.
fn menu_items(ui: &mut Ui, cmd: &mut Option<&'static str>) {
    ui.set_min_width(180.0);
    let list = |ui: &mut Ui, items: &[(&str, &'static str)], cmd: &mut Option<&'static str>| {
        for &(l, c) in items {
            if ui.button(tr(l)).clicked() {
                *cmd = Some(c);
                ui.close();
            }
        }
    };
    ui.menu_button(tr("Row"), |ui| {
        list(ui, &[("Add row above", "editor:table-row-before"), ("Add row below", "editor:table-row-after")], cmd);
        ui.separator();
        list(ui, &[("Move row up", "editor:table-row-up"), ("Move row down", "editor:table-row-down")], cmd);
        ui.separator();
        list(ui, &[("Duplicate row", "editor:table-row-copy"), ("Delete row", "editor:table-row-delete")], cmd);
    });
    ui.menu_button(tr("Column"), |ui| {
        list(ui, &[("Add column to the left", "editor:table-col-before"), ("Add column to the right", "editor:table-col-after")], cmd);
        ui.separator();
        list(ui, &[("Move column left", "editor:table-col-left"), ("Move column right", "editor:table-col-right")], cmd);
        ui.separator();
        list(ui, &[("Align left", "editor:table-col-align-left"), ("Align center", "editor:table-col-align-center"), ("Align right", "editor:table-col-align-right")], cmd);
        ui.separator();
        list(ui, &[("Sort by column (A to Z)", "editor:table-sort-asc"), ("Sort by column (Z to A)", "editor:table-sort-desc")], cmd);
        ui.separator();
        list(ui, &[("Duplicate column", "editor:table-col-copy"), ("Delete column", "editor:table-col-delete")], cmd);
    });
}

/// Commands that work on a cell's text.
pub fn in_cell(cmd: &str) -> bool {
    matches!(
        cmd,
        "editor:toggle-bold"
            | "editor:toggle-italics"
            | "editor:toggle-strikethrough"
            | "editor:toggle-highlight"
            | "editor:toggle-code"
            | "editor:toggle-inline-math"
            | "editor:clear-formatting"
            | "editor:insert-link"
            | "editor:insert-wikilink"
            | "editor:insert-embed"
            | "editor:insert-tag"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cells_read_and_write() {
        assert_eq!(unescape("a \\| b<br>c"), "a | b\nc");
        assert_eq!(escape(" a | b\nc "), "a \\| b<br>c");
        // A pipe already escaped is not escaped again.
        assert_eq!(escape("a \\| b"), "a \\| b");
        let (r, a) = rows("| a | b |\n| - | :-: |\n| 1 | x \\| y |").unwrap();
        assert_eq!(r, vec![vec!["a", "b"], vec!["1", "x \\| y"]]);
        assert_eq!(a, vec![ColAlign::None, ColAlign::Center]);
        assert!(rows("| a |\n| - |\nno pipes").is_none());
    }
}
