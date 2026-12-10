//! Markdown editor (styled source mode), inline title and find bar.

use europium::i18n::tr;
use super::live;
use super::theme::{self, Palette};
use super::{Action, Workspace};
use europium::editing::{self, byte_to_char, char_to_byte};
use europium::{fuzzy, index, links, paths};
use egui::text::{CCursor, CCursorRange, LayoutJob, TextFormat};
use egui::text_edit::TextEditState;
use egui::{Color32, FontFamily, FontId, Id, Key, Modifiers, RichText, Stroke, Ui};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

pub struct Suggest {
    open: usize,
    query: String,
    selected: usize,
    items: Vec<SuggestItem>,
}

#[derive(Clone)]
struct SuggestItem {
    label: String,
    detail: String,
    linktext: String,
    /// Slash commands: the command to run instead of completing a link.
    command: Option<&'static str>,
}

/// One edit made at several cursors, with every cursor before and after.
pub struct MultiStep {
    path: String,
    before: String,
    before_sels: Vec<(usize, usize)>,
    after: String,
    after_sels: Vec<(usize, usize)>,
}

#[derive(Default)]
pub struct FindBar {
    query: String,
    replace: Option<String>,
    focus: bool,
}

/// (text hash, size, palette hash, job, Live Preview marks)
type JobCache = (u64, u32, u64, Arc<LayoutJob>, Arc<Vec<live::Mark>>);

#[derive(Default)]
pub struct EditorState {
    pub pending_command: Option<&'static str>,
    /// Text to put at the cursor (replacing the selection), e.g. links to
    /// dropped or pasted attachments.
    pub insert: Option<String>,
    pub external_reload: bool,
    suggest: Option<Suggest>,
    find: Option<FindBar>,
    job_cache: Option<JobCache>,
    /// A link pressed in Live Preview, opened if the press ends in a click.
    lp_link: Option<String>,
    /// "Add file property": the properties form starts a new row.
    pub(super) add_property: bool,
    /// Where Live Preview drew its markers last frame.
    pub lp_drawn: Vec<(live::Kind, egui::Rect)>,
    /// Where the context menu is open, if it is; `menu_at_caret` asks for it
    /// at the cursor on the next frame.
    menu: Option<egui::Pos2>,
    menu_at_caret: bool,
    /// Extra cursors besides the editor's own, as (anchor, head) byte offsets.
    pub extra: Vec<(usize, usize)>,
    /// When the extra carets' blink cycle started (last cursor activity).
    blink_epoch: f64,
    /// Undo and redo of edits made at several cursors.
    multi_undo: Vec<MultiStep>,
    multi_redo: Vec<MultiStep>,
    /// Folded header lines per note.
    pub folds: std::collections::HashMap<String, std::collections::BTreeSet<usize>>,
    title_text: String,
    title_editing: bool,
    /// Misspelled words per note.
    pub spell: super::spell::Cache,
    /// The misspelled word under the open context menu and its
    /// suggestions, fixed while the menu is open.
    menu_spell: Option<Option<(std::ops::Range<usize>, Vec<String>)>>,
    /// Vim key bindings (`vimMode`).
    pub vim: europium::vim::Vim,
    /// Vim's `:` command line: the note it is for, its text, and whether
    /// it still needs focus.
    pub vim_ex: Option<(String, String, bool)>,
    /// A `:` command entered, waiting for the note's editor.
    vim_ex_run: Option<(String, String)>,
    /// `zz` and the like: bring the cursor's line here (0 is the top).
    vim_scroll: Option<f32>,
    /// The text as last drawn, for keys that move by what is on screen:
    /// the note, the layout, and the first and last line in view.
    vim_screen: Option<(String, Arc<egui::Galley>, (usize, usize))>,
    /// A paste came since Ctrl+V went down.
    vim_pasted: bool,
    /// The table cell being edited in Live Preview.
    pub cell: Option<super::table::Cell>,
}

/// A spelling fix picked in the context menu.
pub enum SpellPick {
    Replace(String),
    Add,
}

impl EditorState {
    pub fn reset_for_new_view(&mut self) {
        self.suggest = None;
        self.find = None;
        self.title_editing = false;
        self.extra.clear();
        self.menu = None;
        self.menu_spell = None;
        self.cell = None;
    }
}

pub fn editor_id(path: &str) -> Id {
    super::groups::pane_id(("europium-editor", path))
}

fn fold_regions(ws: &Workspace, t: &str) -> Vec<editing::FoldRegion> {
    editing::fold_regions(t, ws.config.app.bool("foldHeading"), ws.config.app.bool("foldIndent"))
}

pub(super) fn base_size(ws: &Workspace) -> f32 {
    let s = ws.config.appearance.num("baseFontSize") as f32;
    if (8.0..=40.0).contains(&s) { s } else { 16.0 }
}

pub fn column_width(ui: &Ui, ws: &Workspace) -> f32 {
    let avail = (ui.available_width() - 48.0).max(40.0);
    if ws.config.app.bool("readableLineLength") { avail.min(theme::FILE_LINE_WIDTH) } else { avail }
}

/// Inline title above the note; editing it renames the file.
pub fn inline_title(ui: &mut Ui, ws: &mut Workspace, p: &Palette, path: &str) {
    if !ws.config.app.bool("showInlineTitle") {
        if ws.focus_title {
            ws.focus_title = false;
            ws.modal = Some(super::modals::Modal::rename(path));
        }
        return;
    }
    let id = super::groups::pane_id(("inline-title", path));
    let st = &mut ws.editor;
    if ws.focus_title {
        ws.focus_title = false;
        st.title_editing = true;
        st.title_text = paths::stem(path).to_string();
        ui.memory_mut(|m| m.request_focus(id));
        let mut s = TextEditState::load(ui.ctx(), id).unwrap_or_default();
        let n = st.title_text.chars().count();
        s.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(0), CCursor::new(n))));
        s.store(ui.ctx(), id);
    }
    if !st.title_editing {
        st.title_text = paths::stem(path).to_string();
    }
    let size = base_size(ws) * theme::HEADING_SCALE[0];
    let r = ui
        .add(
            egui::TextEdit::singleline(&mut ws.editor.title_text)
                .id(id)
                .font(FontId::new(size, bold_family(ui)))
                .text_color(p.text_normal)
                .frame(egui::Frame::NONE)
                .desired_width(f32::INFINITY),
        )
        .accessible_name("Note title");
    if r.gained_focus() {
        ws.editor.title_editing = true;
    }
    let commit = r.lost_focus();
    if commit {
        ws.editor.title_editing = false;
        let new = ws.editor.title_text.trim().to_string();
        if ui.input(|i| i.key_pressed(Key::Escape)) || new == paths::stem(path) {
            ws.editor.title_text = paths::stem(path).to_string();
        } else if let Err(m) = paths::validate_name(&new) {
            ws.notice(m);
            ws.editor.title_text = paths::stem(path).to_string();
        } else {
            if let Some(w) = paths::link_safety_warning(&new) {
                ws.notice(w);
            }
            let to = europium::refactor::renamed_path(path, &new, false);
            ws.actions.push(Action::Rename { from: path.to_string(), to });
        }
    }
    ui.add_space(8.0);
}

pub fn bold_family(ui: &Ui) -> FontFamily {
    let f = FontFamily::Name("bold".into());
    if ui.fonts(|fonts| fonts.families().contains(&f)) { f } else { FontFamily::Proportional }
}

pub fn show(ui: &mut Ui, ws: &mut Workspace, p: &Palette, path: &str) {
    if ws.buffer(path).is_none() {
        ui.label(tr("Could not read file."));
        return;
    }
    let ctx = ui.ctx().clone();
    let id = editor_id(path);
    let base = base_size(ws);

    if ws.editor.external_reload {
        ws.editor.external_reload = false;
        ws.editor.suggest = None;
    }

    // ---- commands needing the cursor ------------------------------------
    let mut state = TextEditState::load(&ctx, id).unwrap_or_default();
    let mut text = ws.buffers[path].text.clone();
    let sel_chars = state.cursor.char_range().map(|r| {
        let (a, b) = (r.primary.index.0, r.secondary.index.0);
        (a.min(b), a.max(b))
    });
    let sel = sel_chars.map(|(a, b)| (char_to_byte(&text, a), char_to_byte(&text, b))).unwrap_or((text.len(), text.len()));
    let mut new_sel: Option<(usize, usize)> = None;
    let mut changed = false;

    // Keys the editor has of its own (they are not commands' hotkeys).
    let vim_keys_on = ws.config.app.bool("vimMode") && ws.editor.vim.mode != europium::vim::Mode::Insert;
    if ws.editor.pending_command.is_none() && !vim_keys_on && ui.memory(|m| m.has_focus(id)) {
        let alt = Modifiers { alt: true, ..Modifiers::COMMAND };
        let shift = Modifiers { shift: true, ..Modifiers::COMMAND };
        for (m, k, cmd) in [
            (alt, Key::ArrowUp, "editor:add-cursor-above"),
            (alt, Key::ArrowDown, "editor:add-cursor-below"),
            (shift, Key::K, "editor:delete-paragraph"),
            (Modifiers::COMMAND, Key::OpenBracket, "editor:unindent-list"),
            (Modifiers::COMMAND, Key::CloseBracket, "editor:indent-list"),
        ] {
            // Ctrl+[ is Vim's Escape.
            if k == Key::OpenBracket && ws.config.app.bool("vimMode") {
                continue;
            }
            if ctx.input_mut(|i| i.consume_key(m, k)) {
                ws.editor.pending_command = Some(cmd);
                break;
            }
        }
    }
    // In a table's cell, formatting works on the cell.
    let in_cell = ws.editor.cell.as_ref().is_some_and(|c| c.owner == id);
    if in_cell
        && let Some(cmd) = ws.editor.pending_command.filter(|c| super::table::in_cell(c))
        && let Some(mut c) = ws.editor.cell.take()
    {
        ws.editor.pending_command = None;
        if let Some((t, s)) = run_editor_command(ws, cmd, path, &c.text, c.sel) {
            c.dirty = t != c.text;
            c.text = t;
            c.sel = s;
            c.focus = true;
        }
        ws.editor.cell = Some(c);
    }
    if let Some(cmd) = ws.editor.pending_command.take() {
        // A table command, there or at the cursor, goes on to a cell.
        let was = ws.editor.cell.take().filter(|_| in_cell);
        let table = cmd.starts_with("editor:table-") || cmd == "editor:insert-table";
        let at = was.as_ref().filter(|c| table && c.start <= text.len()).map(|c| c.start + editing::cell_start(&text[c.start..], c.row, c.col));
        let r = run_editor_command(ws, cmd, path, &text, at.map_or(sel, |a| (a, a)));
        let mut cell = None;
        match r {
            Some((t, s)) => {
                if t != text {
                    text = t;
                    changed = true;
                }
                if table && ws.config.app.bool("livePreview") && !ws.config.app.bool("vimMode") {
                    cell = edit_cell_at(id, &text, s.0);
                }
                if cell.is_none() {
                    new_sel = Some(s);
                }
            }
            // Nothing to do: back to the cell.
            None if table => cell = was,
            None => {}
        }
        match cell {
            Some(mut c) => {
                c.focus = true;
                ws.editor.cell = Some(c);
            }
            None => ui.memory_mut(|m| m.request_focus(id)),
        }
    }

    // ---- pasted HTML becomes markdown ------------------------------------
    let focused = ui.memory(|m| m.has_focus(id));
    if focused && ws.config.app.bool("autoConvertHtml") && !(ws.config.app.bool("vimMode") && ws.editor.vim.mode != europium::vim::Mode::Insert) {
        let pasting = ctx.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Paste(_))));
        if pasting && let Some(md) = clipboard_markdown() {
            ctx.input_mut(|i| {
                for e in &mut i.events {
                    if let egui::Event::Paste(s) = e {
                        *s = md.clone();
                    }
                }
            });
        }
    }

    // ---- pasted images become attachments --------------------------------
    if focused {
        let images: Vec<Arc<egui::ColorImage>> = ctx.input_mut(|i| {
            let mut v = vec![];
            i.events.retain(|e| match e {
                egui::Event::PasteImage(img) => {
                    v.push(img.clone());
                    false
                }
                _ => true,
            });
            v
        });
        let mut parts = vec![];
        for img in images {
            match encode_png(&img) {
                Some(bytes) => {
                    let name = format!("Pasted image {}.png", super::format_moment(&jiff::ZonedDateTime::now(), "YYYYMMDDHHmmss"));
                    match ws.save_attachment(&name, &bytes, Some(path)) {
                        Ok(t) => parts.push(ws.attachment_link(&t, path)),
                        Err(e) => ws.notice(format!("Could not save pasted image: {e}")),
                    }
                }
                None => ws.notice("Could not read the pasted image."),
            }
        }
        if !parts.is_empty() {
            ws.editor.insert = Some(parts.join("\n"));
        }
    }
    if let Some(ins) = ws.editor.insert.take() {
        let (a, b) = new_sel.unwrap_or(sel);
        text.replace_range(a..b, &ins);
        let c = a + ins.len();
        new_sel = Some((c, c));
        changed = true;
        ui.memory_mut(|m| m.request_focus(id));
    }

    // ---- multiple cursors: typing and moving at every cursor --------------
    ws.editor.extra.retain(|&(a, h)| a <= text.len() && h <= text.len() && text.is_char_boundary(a) && text.is_char_boundary(h));
    // The editor's own selection as (anchor, head).
    let prim = state.cursor.char_range().map(|r| (char_to_byte(&text, r.secondary.index.0), char_to_byte(&text, r.primary.index.0))).unwrap_or(sel);
    // egui drops focus on Escape before we see it; Escape here means
    // "back to one cursor", and the editor keeps focus.
    if !ws.editor.extra.is_empty() && ws.modal.is_none() && ctx.input(|i| i.key_pressed(Key::Escape)) {
        ws.editor.extra.clear();
        ui.memory_mut(|m| m.request_focus(id));
    }
    // Undo and redo of multi-cursor edits bring every cursor back.
    if focused {
        let is = |e: &egui::Event, redo: bool| match e {
            egui::Event::Key { key, pressed: true, modifiers, .. } if modifiers.command && !modifiers.alt => {
                if redo { (*key == Key::Z && modifiers.shift) || (*key == Key::Y && !modifiers.shift) } else { *key == Key::Z && !modifiers.shift }
            }
            _ => false,
        };
        let (undo, redo) = ctx.input(|i| (i.events.iter().any(|e| is(e, false)), i.events.iter().any(|e| is(e, true))));
        let step = if undo && ws.editor.multi_undo.last().is_some_and(|s| s.path == path && s.after == text) {
            let s = ws.editor.multi_undo.pop().expect("checked");
            let back = (s.before.clone(), s.before_sels.clone());
            ws.editor.multi_redo.push(s);
            Some((back, false))
        } else if redo && ws.editor.multi_redo.last().is_some_and(|s| s.path == path && s.before == text) {
            let s = ws.editor.multi_redo.pop().expect("checked");
            let fwd = (s.after.clone(), s.after_sels.clone());
            ws.editor.multi_undo.push(s);
            Some((fwd, true))
        } else {
            None
        };
        if let Some(((t, sels), was_redo)) = step {
            ctx.input_mut(|i| i.events.retain(|e| !is(e, was_redo)));
            text = t;
            changed = true;
            new_sel = Some(sels[0]);
            ws.editor.extra = sels[1..].to_vec();
            ws.editor.blink_epoch = ctx.input(|i| i.time);
        }
    }
    if focused && !ws.editor.extra.is_empty() {
        use editing::MultiOp;
        enum Op {
            Edit(MultiOp),
            Move(MultiOp, bool),
            Copy(bool),
        }
        let n = ws.editor.extra.len() + 1;
        let (ops, escape) = ctx.input_mut(|i| {
            let mut ops = vec![];
            let mut escape = false;
            i.events.retain(|e| match e {
                egui::Event::Text(s) => {
                    ops.push(Op::Edit(MultiOp::Insert(vec![s.clone()])));
                    false
                }
                egui::Event::Paste(s) => {
                    let lines: Vec<String> = s.split('\n').map(|l| l.trim_end_matches('\r').to_string()).collect();
                    ops.push(Op::Edit(MultiOp::Insert(if lines.len() == n { lines } else { vec![s.clone()] })));
                    false
                }
                egui::Event::Copy => {
                    ops.push(Op::Copy(false));
                    false
                }
                egui::Event::Cut => {
                    ops.push(Op::Copy(true));
                    false
                }
                egui::Event::Key { key, pressed, modifiers, .. } if modifiers.is_none() || *modifiers == Modifiers::SHIFT => {
                    let shift = modifiers.shift;
                    let mv = |m: MultiOp| Some(Op::Move(m, shift));
                    let op = match key {
                        Key::Backspace if !shift => Some(Op::Edit(MultiOp::Backspace)),
                        Key::Delete if !shift => Some(Op::Edit(MultiOp::Delete)),
                        Key::Enter if !shift => Some(Op::Edit(MultiOp::Insert(vec!["\n".into()]))),
                        Key::Tab if !shift => Some(Op::Edit(MultiOp::Insert(vec!["\t".into()]))),
                        Key::ArrowLeft => mv(MultiOp::Left),
                        Key::ArrowRight => mv(MultiOp::Right),
                        Key::ArrowUp => mv(MultiOp::Up),
                        Key::ArrowDown => mv(MultiOp::Down),
                        Key::Home => mv(MultiOp::Home),
                        Key::End => mv(MultiOp::End),
                        Key::Escape => {
                            escape |= *pressed;
                            return false;
                        }
                        _ => return true,
                    };
                    if *pressed && let Some(op) = op {
                        ops.push(op);
                    }
                    false
                }
                _ => true,
            });
            (ops, escape)
        });
        if escape {
            ws.editor.extra.clear();
            ws.editor.suggest = None;
        }
        if !ops.is_empty() {
            let mut sels: Vec<(usize, usize)> = vec![new_sel.unwrap_or(prim)];
            sels.extend(ws.editor.extra.iter().copied());
            let before_sels = sels.clone();
            let mut t = text.clone();
            for op in &ops {
                match op {
                    Op::Edit(op) => (t, sels) = editing::multi_edit(&t, &sels, op),
                    Op::Move(op, extend) => sels = editing::multi_move(&t, &sels, op, *extend),
                    Op::Copy(cut) => {
                        let s = editing::multi_copy(&t, &sels);
                        if !s.is_empty() {
                            ws.actions.push(Action::CopyText(s));
                            if *cut {
                                (t, sels) = editing::multi_edit(&t, &sels, &MultiOp::Insert(vec![String::new()]));
                            }
                        }
                    }
                }
            }
            if t != text {
                ws.editor.multi_undo.push(MultiStep { path: path.to_string(), before: text.clone(), before_sels, after: t.clone(), after_sels: sels.clone() });
                ws.editor.multi_undo.truncate(200);
                ws.editor.multi_redo.clear();
                text = t;
                changed = true;
            }
            new_sel = Some(sels[0]);
            ws.editor.extra = sels[1..].to_vec();
            ws.editor.suggest = None;
            ws.editor.blink_epoch = ctx.input(|i| i.time);
        }
    }

    // ---- keys that must be intercepted before the TextEdit sees them -----
    let mut accept_suggest = false;
    if focused && ws.editor.suggest.as_ref().is_some_and(|s| !s.items.is_empty()) {
        let s = ws.editor.suggest.as_mut().unwrap();
        ctx.input_mut(|i| {
            if i.consume_key(Modifiers::NONE, Key::ArrowDown) {
                s.selected = (s.selected + 1) % s.items.len();
            }
            if i.consume_key(Modifiers::NONE, Key::ArrowUp) {
                s.selected = (s.selected + s.items.len() - 1) % s.items.len();
            }
            if i.consume_key(Modifiers::NONE, Key::Enter) || i.consume_key(Modifiers::NONE, Key::Tab) {
                accept_suggest = true;
            }
        });
    }
    if focused && ws.editor.suggest.is_some() && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
        ws.editor.suggest = None;
    }
    if accept_suggest {
        if let Some(s) = ws.editor.suggest.take()
            && let Some(item) = s.items.get(s.selected)
        {
            if let Some(cmd) = item.command {
                let end = sel.0.max(s.open);
                text.replace_range(s.open..end, "");
                new_sel = Some((s.open, s.open));
                ws.actions.push(Action::Command(cmd));
            } else {
                let (t, c) = editing::complete_link(&text, s.open, sel.0.max(s.open), &item.linktext);
                text = t;
                new_sel = Some((c, c));
            }
            changed = true;
        }
    } else if focused
        && ws.config.app.bool("smartIndentList")
        && sel.0 == sel.1
        && ctx.input(|i| i.key_pressed(Key::Enter) && i.modifiers.is_none())
        && let Some((at, ins)) = editing::list_continuation(&text, sel.0)
    {
        ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter));
        if ins.is_empty() {
            // Empty list item: drop the marker.
            text.replace_range(at..sel.0, "");
            new_sel = Some((at, at));
        } else {
            text.insert_str(at, &ins);
            let c = at + ins.len();
            new_sel = Some((c, c));
        }
        changed = true;
    }

    if let Some((a, b)) = new_sel {
        let (ca, cb) = (byte_to_char(&text, a), byte_to_char(&text, b));
        state.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(ca), CCursor::new(cb))));
        state.store(&ctx, id);
    }

    // ---- jump to heading/line after opening ------------------------------
    if let Some(j) = ws.jump.take() {
        let target = super::jump_offset(&text, &j).unwrap_or(0);
        let c = byte_to_char(&text, target.min(text.len()));
        let mut s = TextEditState::load(&ctx, id).unwrap_or_default();
        s.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(c))));
        s.store(&ctx, id);
        ui.memory_mut(|m| m.request_focus(id));
    }

    // ---- layout ---------------------------------------------------------
    // Line numbers need room beside the text.
    let gutter = if ws.config.app.bool("showLineNumber") { 48.0 } else { 16.0 };
    let col = column_width(ui, ws).min((ui.available_width() - gutter - 24.0).max(40.0));
    let mut find_action: Option<FindAction> = None;
    let pane = ui.available_rect_before_wrap();
    egui::ScrollArea::vertical().id_salt(("editor-scroll", path)).auto_shrink([false; 2]).show(ui, |ui| {
        let pad = ((ui.available_width() - col) / 2.0).max(gutter);
        ui.horizontal(|ui| {
            ui.add_space(pad);
            ui.vertical(|ui| {
                ui.set_width(col);
                ui.add_space(24.0);
                if ws.editor.find.is_some() {
                    find_action = find_bar(ui, ws, p);
                }
                inline_title(ui, ws, p, path);
                // Live Preview shows properties as a form in place of the YAML.
                let props_form = ws.config.app.bool("livePreview") && ws.config.app.str("propertiesInDocument") == "visible";
                if props_form
                    && let Some(new) = super::properties::block(ui, ws, p, path, &text)
                {
                    text = new;
                    changed = true;
                }
                let fm_hidden = props_form.then(|| links::frontmatter_range(&text)).flatten().filter(|_| europium::props::read(&text).is_some());
                // Vim: normal and visual mode keys never reach the text box.
                let vim_on = ws.config.app.bool("vimMode") && ui.memory(|m| m.has_focus(id)) && ws.editor.suggest.is_none();
                if vim_on {
                    ws.editor.vim.indent = if ws.config.app.bool("useTab") { "\t".to_string() } else { " ".repeat(ws.config.app.num("tabSize").clamp(1.0, 8.0) as usize) };
                    vim_keys(ui, ws, id, path, &mut text, &mut changed);
                }
                // Any palette change (theme, accent, scheme) restyles the text.
                let dark = {
                    let mut h = std::collections::hash_map::DefaultHasher::new();
                    [p.bg_primary, p.text_normal, p.text_muted, p.text_faint, p.text_accent, p.accent, p.code_bg, p.highlight, p.tag_bg, p.unresolved, p.red].hash(&mut h);
                    p.dark.hash(&mut h);
                    // Files come and go, and links with them.
                    ws.vault.entries().count().hash(&mut h);
                    h.finish()
                };
                let pal = *p;
                let regions = fold_regions(ws, &text);
                let folded = {
                    let f = ws.editor.folds.entry(path.to_string()).or_default();
                    f.retain(|l| regions.iter().any(|r| r.line == *l));
                    f.clone()
                };
                let hidden = editing::hidden_ranges(&regions, &folded);
                let cache = &mut ws.editor.job_cache;
                // What takes no space: folds and the frontmatter the form shows.
                let mut hidden_l = hidden.clone();
                hidden_l.extend(fm_hidden.clone());
                let text_len = text.len();
                // Live Preview shows syntax where the selection is (shifted
                // by an edit made this frame); unfocused, it hides it all.
                let live_on = ws.config.app.bool("livePreview");
                let reveal = focused.then_some(new_sel.unwrap_or(sel));
                let used_reveal = std::cell::Cell::new(reveal);
                let used_embeds: std::cell::RefCell<Vec<live::Embed>> = Default::default();
                let vault = &ws.vault;
                let missing = |l: &str| !l.is_empty() && europium::index::first_linkpath_dest(vault, l, path).is_none();
                let mut layouter = |ui: &Ui, buf: &dyn egui::TextBuffer, wrap: f32| {
                    let s = buf.as_str();
                    let mut h = std::collections::hash_map::DefaultHasher::new();
                    s.hash(&mut h);
                    let key = h.finish();
                    let size_key = (base * 10.0) as u32;
                    let (job, marks) = match cache {
                        Some((k, sz, d, j, m)) if *k == key && *sz == size_key && *d == dark => (j.clone(), m.clone()),
                        _ => {
                            let (j, m) = highlight_marked(s, &pal, base, bold_family(ui), &missing);
                            let (j, m) = (Arc::new(j), Arc::new(m));
                            *cache = Some((key, size_key, dark, j.clone(), m.clone()));
                            (j, m)
                        }
                    };
                    let mut job = (*job).clone();
                    if live_on {
                        let r = reveal.map(|(a, b)| {
                            let d = s.len() as isize - text_len as isize;
                            let moved = |x: usize| (x as isize + d).clamp(0, s.len() as isize) as usize;
                            (a.min(moved(a)).min(s.len()), b.max(moved(b)).min(s.len()))
                        });
                        used_reveal.set(r);
                        let mut embeds = embed_sizes(ui.ctx(), vault, path, s, &marks, wrap, base);
                        embeds.extend(math_sizes(ui, s, &marks, base));
                        embeds.extend(block_sizes(ui.ctx(), vault, path, s, &marks, wrap, base));
                        live::apply(&mut job, &marks, r, &pal, &embeds);
                        *used_embeds.borrow_mut() = embeds;
                    }
                    // Folds only apply to the text they were computed for.
                    if s.len() == text_len {
                        live::hide(&mut job, &hidden_l);
                    }
                    job.wrap.max_width = wrap;
                    ui.fonts_mut(|f| f.layout_job(job))
                };
                let fat = ws.config.app.bool("vimMode") && ws.editor.vim.mode != europium::vim::Mode::Insert;
                let saved_cursor = ui.visuals().text_cursor.stroke;
                if fat {
                    ui.visuals_mut().text_cursor.stroke.color = Color32::TRANSPARENT;
                }
                let text_before = text.clone();
                // Arrow keys go into a table's cells.
                let arrow = focused && live_on && !ws.config.app.bool("vimMode") && ui.input(|i| i.modifiers.is_none() && [Key::ArrowUp, Key::ArrowDown, Key::ArrowLeft, Key::ArrowRight].iter().any(|k| i.key_pressed(*k)));
                // Live Preview paints code block backgrounds here, under the text.
                let behind = ui.painter().add(egui::Shape::Noop);
                // Deleting takes the whole of an emoji, as TextEdit wouldn't.
                if focused {
                    whole_chars(&ctx, &text, new_sel.unwrap_or(sel));
                }
                let out = egui::TextEdit::multiline(&mut text)
                    .id(id)
                    .frame(egui::Frame::NONE)
                    .desired_width(col)
                    .desired_rows(20)
                    .lock_focus(true)
                    // Vim keeps focus on Escape (it leaves insert mode).
                    .event_filter(egui::EventFilter { tab: true, horizontal_arrows: true, vertical_arrows: true, escape: ws.config.app.bool("vimMode") })
                    .font(theme::text(base))
                    .layouter(&mut layouter)
                    .show(ui);
                let _ = egui::Response::clone(&out.response).accessible_name("Note content");
                if let Some(r) = out.cursor_range {
                    keep_chars_whole(&ctx, id, &text, r);
                }
                if vim_on {
                    // The lines in view, and `zz` and the like.
                    let clip = ui.clip_rect();
                    let line_at = |y: f32| text[..byte_of_pos(&text, &out, egui::pos2(out.galley_pos.x, y))].matches('\n').count();
                    let base_h = base * 1.5;
                    let view = (line_at(clip.top().max(out.galley_pos.y) + base_h * 0.5), line_at(clip.bottom() - base_h * 0.5));
                    ws.editor.vim_screen = Some((path.to_string(), out.galley.clone(), view));
                    if let Some(to) = ws.editor.vim_scroll.take()
                        && let Some(r) = out.cursor_range
                    {
                        let r = out.galley.pos_from_cursor(r.primary).translate(out.galley_pos.to_vec2());
                        let align = if to < 0.25 { egui::Align::Min } else if to > 0.75 { egui::Align::Max } else { egui::Align::Center };
                        ui.scroll_to_rect(r, Some(align));
                    }
                }
                if out.response.changed() {
                    changed = true;
                }
                let cursor_byte = out.cursor_range.map(|r| char_to_byte(&text, r.primary.index.0)).unwrap_or(text.len());

                if arrow
                    && text == text_before
                    && out.cursor_range.is_some_and(|r| r.is_empty())
                    && let Some(e) = used_embeds.borrow().iter().find(|e| e.uri == "md" && e.range.start <= cursor_byte && cursor_byte <= e.range.end && !(e.range.start <= prim.1 && prim.1 <= e.range.end))
                    && let Some((rows, _)) = super::table::rows(&text[e.range.clone()])
                {
                    let (r, k) = if prim.1 < e.range.start { (0, 0) } else { (rows.len() - 1, if ui.input(|i| i.key_pressed(Key::ArrowLeft)) { rows[0].len() - 1 } else { 0 }) };
                    ws.editor.cell = Some(super::table::Cell::new(id, e.range.start, r, k, &rows[r][k]));
                    ui.memory_mut(|m| m.surrender_focus(id));
                    ctx.request_repaint();
                }

                // ---- page preview: Ctrl/Cmd+hover over a link ------------------
                if let Some(pos) = out.response.hover_pos()
                    && (ui.input(|i| i.modifiers.command) || !super::preview::needs_mod(ws, "editor"))
                {
                    let at = byte_of_pos(&text, &out, pos);
                    let parsed = links::parse(&text);
                    if let Some(l) = editing::link_at(&parsed, at).filter(|l| !l.embed) {
                        let off = out.galley_pos.to_vec2();
                        let a = out.galley.pos_from_cursor(CCursor::new(byte_to_char(&text, l.range.start))).translate(off);
                        let b = out.galley.pos_from_cursor(CCursor::new(byte_to_char(&text, l.range.end))).translate(off);
                        let anchor = if (a.top() - b.top()).abs() < 1.0 { egui::Rect::from_min_max(a.min, b.max) } else { a };
                        if anchor.expand2(egui::vec2(1.0, 0.0)).contains(pos) {
                            let lt = format!("{}{}", l.path, l.subpath);
                            super::preview::hovering(ui, ws, "editor", &lt, path, anchor);
                        }
                    }
                }

                // ---- Live Preview: drawn markers, checkboxes and links -----
                let mut covered = hidden.clone();
                let mut blocks = BlockEdits::default();
                if live_on {
                    // Blocks drawn as views hide their source (and what is
                    // drawn on it).
                    let embeds = used_embeds.borrow().clone();
                    covered.extend(embeds.iter().filter(|e| e.is_view() && !live::revealed(&e.range, used_reveal.get())).map(|e| e.range.clone()));
                    live_widgets(ui, ws, p, path, &mut text, &mut changed, &out, used_reveal.get(), &covered, prim, base, id, behind);
                    let images = paint_embeds(ui, &text, &out, &embeds, used_reveal.get(), &hidden);
                    blocks = block_views(ui, ws, p, path, id, &text, &out, &embeds, used_reveal.get(), &hidden, base);
                    paint_maths(ui, p, &text, &out, &embeds, used_reveal.get(), &hidden, base);
                    ws.editor.lp_drawn.extend(images.into_iter().map(|r| (live::Kind::Embed, r)));
                }

                // Context menu: right-click, or the command at the caret.
                if out.response.secondary_clicked() {
                    ws.editor.menu = ui.input(|i| i.pointer.interact_pos());
                }
                if std::mem::take(&mut ws.editor.menu_at_caret)
                    && let Some(range) = out.cursor_range
                {
                    let r = out.galley.pos_from_cursor(range.primary).translate(out.galley_pos.to_vec2());
                    ws.editor.menu = Some(r.left_bottom() + egui::vec2(0.0, 4.0));
                }
                if let Some(pos) = ws.editor.menu {
                    let parsed_link = editing::link_at(&links::parse(&text), cursor_byte).is_some() || editing::url_at(&text, cursor_byte).is_some();
                    let in_table = editing::table_op(&text, (cursor_byte, cursor_byte), editing::TableOp::Align(editing::ColAlign::None)).is_some();
                    let has_sel = out.cursor_range.map_or((false, false), |r| {
                        let (a, b) = (r.primary.index.0.min(r.secondary.index.0), r.primary.index.0.max(r.secondary.index.0));
                        (a != b, text.chars().skip(a).take(b - a).any(|c| c == '\n'))
                    });
                    let composer = ws.core_plugin("note-composer");
                    let sel_text = out.cursor_range.map(|r| {
                        let (x, y) = (char_to_byte(&text, r.primary.index.0), char_to_byte(&text, r.secondary.index.0));
                        text[x.min(y)..x.max(y)].trim().to_string()
                    });
                    let extract = (composer && sel_text.is_some_and(|t| !t.is_empty()), composer && super::composer::on_heading(&text, cursor_byte));
                    let custom = super::spell::custom_file(&ws.config_home);
                    if ws.editor.menu_spell.is_none() {
                        let bad = if ws.config.app.bool("spellcheck") {
                            ws.editor.spell.misspelled(ui.ctx(), &custom, path, &text).iter().find(|r| r.start <= cursor_byte && cursor_byte <= r.end).cloned()
                        } else {
                            None
                        };
                        let found = bad.and_then(|r| {
                            let w = text[r.clone()].to_string();
                            super::spell::with(ui.ctx(), &custom, |s| s.suggest(&w)).map(|v| (r, v))
                        });
                        ws.editor.menu_spell = Some(found);
                    }
                    let spelled = ws.editor.menu_spell.clone().flatten();
                    let bad_word = spelled.as_ref().map(|(r, _)| r.clone());
                    let mut pick = None;
                    let (cmd, close) = context_menu(ui.ctx(), pos, parsed_link, in_table, has_sel, extract, spelled.as_ref().map(|(_, v)| v.as_slice()), &mut pick);
                    if close {
                        ws.editor.menu = None;
                        ws.editor.menu_spell = None;
                    }
                    if let (Some(pick), Some(r)) = (pick, bad_word) {
                        match pick {
                            SpellPick::Replace(w) => {
                                text.replace_range(r.clone(), &w);
                                changed = true;
                                let mut st = TextEditState::load(&ctx, id).unwrap_or_default();
                                let c = CCursor::new(byte_to_char(&text, r.start + w.len()));
                                st.cursor.set_char_range(Some(CCursorRange::one(c)));
                                st.store(&ctx, id);
                            }
                            SpellPick::Add => {
                                let word = text[r].to_string();
                                let _ = super::spell::with(ui.ctx(), &custom, |s| s.add_word(&word));
                                ws.editor.spell.clear();
                            }
                        }
                        ui.memory_mut(|m| m.request_focus(id));
                    }
                    if let Some(c) = cmd {
                        ws.editor.pending_command = Some(c);
                        ui.memory_mut(|m| m.request_focus(id));
                        ctx.request_repaint();
                    }
                }

                // Extra cursors: Alt+click adds one (the old cursor stays),
                // a plain click or an edit we did not track drops them.
                if out.response.clicked() && ui.input(|i| i.modifiers.alt && !i.modifiers.command) {
                    if prim.1 != cursor_byte && !ws.editor.extra.iter().any(|s| s.1 == prim.1) {
                        ws.editor.extra.push(prim);
                    }
                    ws.editor.extra.retain(|s| s.1 != cursor_byte);
                    ws.editor.blink_epoch = ui.input(|i| i.time);
                } else if out.response.clicked() || (text != text_before && !ws.editor.extra.is_empty()) {
                    ws.editor.extra.clear();
                }
                if !ws.editor.extra.is_empty() {
                    let gpos = out.galley_pos.to_vec2();
                    let sel_fill = ui.visuals().selection.bg_fill;
                    for &(a, h) in &ws.editor.extra {
                        if a != h {
                            paint_selection(ui.painter(), &out.galley, gpos, &text, a.min(h), a.max(h), sel_fill);
                        }
                    }
                    // Carets blink with the editor's own.
                    let tc = ui.visuals().text_cursor;
                    let focused_now = ui.memory(|m| m.has_focus(id));
                    let now = ui.input(|i| i.time);
                    let period = (tc.on_duration + tc.off_duration) as f64;
                    let phase = if tc.blink && period > 0.0 { (now - ws.editor.blink_epoch).rem_euclid(period) } else { 0.0 };
                    let on = phase < tc.on_duration as f64;
                    if focused_now && tc.blink && period > 0.0 {
                        let next = if on { tc.on_duration as f64 - phase } else { period - phase };
                        ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(next.max(0.01)));
                    }
                    if focused_now && on {
                        for &(_, x) in &ws.editor.extra {
                            if x > text.len() || hidden.iter().any(|r| r.start < x && x <= r.end) {
                                continue;
                            }
                            let r = out.galley.pos_from_cursor(CCursor::new(byte_to_char(&text, x))).translate(gpos);
                            ui.painter().vline(r.left(), r.y_range(), Stroke::new(2.0, p.text_accent));
                        }
                    }
                }

                // Folds: an edit at a folded region opens it; otherwise
                // keep the cursor out of hidden text.
                if text != text_before {
                    let p = text_before.bytes().zip(text.bytes()).take_while(|(a, b)| a == b).count();
                    let f = ws.editor.folds.entry(path.to_string()).or_default();
                    for r in &regions {
                        if f.contains(&r.line) && r.from <= p && p <= r.to {
                            f.remove(&r.line);
                        }
                    }
                    editing::shift_folds(&text_before, &text, f);
                } else if let Some(r) = hidden.iter().find(|r| r.start < cursor_byte && cursor_byte <= r.end) {
                    let forward = cursor_byte > sel.0;
                    let to = if forward && r.end < text.len() { r.end + 1 } else { r.start };
                    let mut st = TextEditState::load(&ctx, id).unwrap_or_default();
                    let c = CCursor::new(byte_to_char(&text, to));
                    st.cursor.set_char_range(Some(CCursorRange::one(c)));
                    st.store(&ctx, id);
                    ctx.request_repaint();
                }
                if text == text_before {
                    fold_gutter(ui, ws, p, path, &text, &regions, &folded, &out);
                }
                if fat {
                    ui.visuals_mut().text_cursor.stroke = saved_cursor;
                    let focused_now = ui.memory(|m| m.has_focus(id));
                    if focused_now && ws.editor.vim.mode == europium::vim::Mode::VisualBlock {
                        let gpos = out.galley_pos.to_vec2();
                        let sel_fill = ui.visuals().selection.bg_fill;
                        for r in ws.editor.vim.block_ranges(&text) {
                            if !r.is_empty() {
                                paint_selection(ui.painter(), &out.galley, gpos, &text, r.start, r.end, sel_fill);
                            }
                        }
                    }
                    if focused_now && matches!(ws.editor.vim.mode, europium::vim::Mode::Normal | europium::vim::Mode::VisualBlock) {
                        let since = ui.input(|i| i.time) - ws.editor.blink_epoch;
                        fat_cursor(ui, p, &text, &out, base, since);
                    }
                }
                if ws.config.app.bool("showLineNumber") {
                    let from = fm_hidden.as_ref().map_or(0, |r| r.end);
                    line_numbers(ui, p, &text, from, &covered, &out);
                }
                // The cursor stays out of the hidden frontmatter.
                if let Some(r) = &fm_hidden
                    && text == text_before
                    && cursor_byte < r.end
                    && out.response.has_focus()
                {
                    let mut st = TextEditState::load(&ctx, id).unwrap_or_default();
                    st.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(byte_to_char(&text, r.end)))));
                    st.store(&ctx, id);
                    ctx.request_repaint();
                }
                if ws.config.app.bool("spellcheck") {
                    let custom = super::spell::custom_file(&ws.config_home);
                    let bad = ws.editor.spell.misspelled(ui.ctx(), &custom, path, &text);
                    let typing = (focused && text == text_before).then_some(cursor_byte).filter(|_| out.response.changed() || ui.input(|i| i.time - ws.editor.blink_epoch < 1.0));
                    covered.extend(fm_hidden.clone());
                    super::spell::paint(ui, p, &text, &bad, &covered, typing, &out);
                }

                // Auto-pair `[[` -> `[[]]`.
                if out.response.changed()
                    && ws.config.app.bool("autoPairBrackets")
                    && text[..cursor_byte].ends_with("[[")
                    && !text[cursor_byte..].starts_with("]]")
                {
                    text.insert_str(cursor_byte, "]]");
                    let mut s = TextEditState::load(&ctx, id).unwrap_or_default();
                    let c = byte_to_char(&text, cursor_byte);
                    s.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(c))));
                    s.store(&ctx, id);
                }

                // Ctrl/Cmd+click follows links.
                if out.response.clicked() && ui.input(|i| i.modifiers.command) {
                    let parsed = links::parse(&text);
                    if let Some(l) = editing::link_at(&parsed, cursor_byte) {
                        let lt = format!("{}{}", l.path, l.subpath);
                        let new_tab = ui.input(|i| i.modifiers.alt);
                        ws.actions.push(Action::OpenLink { linktext: lt, source: path.to_string(), new_tab });
                    } else if let Some(u) = editing::url_at(&text, cursor_byte) {
                        ws.actions.push(Action::OpenExternal(u));
                    }
                }

                // Link suggestions.
                if out.response.has_focus() {
                    update_suggest(ws, path, &text, cursor_byte);
                } else if !out.response.has_focus() && ws.editor.suggest.is_some() && !ui.memory(|m| m.has_focus(id)) {
                    ws.editor.suggest = None;
                }
                if let Some(s) = &ws.editor.suggest
                    && let Some(range) = out.cursor_range
                {
                    let r = out.galley.pos_from_cursor(range.primary);
                    let pos = out.galley_pos + r.left_bottom().to_vec2() + egui::vec2(0.0, 4.0);
                    if let Some(choice) = suggest_popup(ui, s, pos, p) {
                        ws.editor.suggest.as_mut().unwrap().selected = choice;
                        ws.editor.pending_command = Some("__accept_suggest");
                    }
                }
                if ws.backlinks_in_doc && ws.core_plugin("backlink") {
                    super::panels::backlinks_in_document(ui, ws, p, path);
                }
                // What was done in the blocks drawn: last, as the rest goes by
                // the text laid out.
                if let Some((r, new)) = blocks.replace
                    && text == text_before
                {
                    text.replace_range(r, &new);
                    changed = true;
                }
                if let Some(at) = blocks.caret {
                    if at > text.len() {
                        text.push('\n');
                        changed = true;
                    }
                    let mut st = TextEditState::load(&ctx, id).unwrap_or_default();
                    st.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(byte_to_char(&text, at)))));
                    st.store(&ctx, id);
                    if blocks.focus {
                        ui.memory_mut(|m| m.request_focus(id));
                    }
                    ctx.request_repaint();
                }
                ui.add_space(ui.available_height().max(200.0));
            });
        });
    });

    if ws.config.app.bool("vimMode") {
        vim_command_line(ui, ws, p, path, id, pane);
    }

    if ws.editor.pending_command == Some("__accept_suggest") {
        ws.editor.pending_command = None;
        if let Some(s) = ws.editor.suggest.take()
            && let Some(item) = s.items.get(s.selected)
        {
            let cur = TextEditState::load(&ctx, id).and_then(|st| st.cursor.char_range()).map(|r| char_to_byte(&text, r.primary.index.0)).unwrap_or(text.len());
            let (t, c) = match item.command {
                Some(cmd) => {
                    ws.actions.push(Action::Command(cmd));
                    let mut t = text.clone();
                    t.replace_range(s.open..cur.max(s.open), "");
                    (t, s.open)
                }
                None => editing::complete_link(&text, s.open, cur.max(s.open), &item.linktext),
            };
            text = t;
            changed = true;
            let mut st = TextEditState::load(&ctx, id).unwrap_or_default();
            let cc = byte_to_char(&text, c);
            st.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(cc))));
            st.store(&ctx, id);
            ui.memory_mut(|m| m.request_focus(id));
        }
    }

    if let Some(fa) = find_action {
        apply_find(ws, &ctx, id, &mut text, fa, &mut changed);
    }

    if changed {
        if let Some(b) = ws.buffers.get_mut(path) {
            b.set_text(text);
        }
        ws.on_edited();
    }
}

/// Live Preview after layout: draw bullets, checkboxes, rules and quote
/// bars; a click on a checkbox toggles it and a click on a rendered link
/// follows it.
/// The image embeds in `s` that can be drawn, sized to fit `wrap`. Images
/// still loading are left as text (egui repaints when they arrive).
fn embed_sizes(ctx: &egui::Context, vault: &europium::vault::Vault, path: &str, s: &str, marks: &[live::Mark], wrap: f32, base: f32) -> Vec<live::Embed> {
    let mut out = vec![];
    for m in marks.iter().filter(|m| m.kind == live::Kind::Embed && m.range.end <= s.len()) {
        let raw = &s[m.range.clone()];
        // `![[target|300x200]]` or `![alt|300](target)`.
        let (target, spec) = if let Some(inner) = raw.strip_prefix("![[").and_then(|r| r.strip_suffix("]]")) {
            let (t, spec) = inner.split_once('|').unwrap_or((inner, ""));
            (t.split('#').next().unwrap_or(t).trim().to_string(), spec)
        } else if let Some((alt, url)) = raw.strip_prefix("![").and_then(|r| r.strip_suffix(')')).and_then(|r| r.split_once("](")) {
            let url = url.trim().trim_start_matches('<').trim_end_matches('>');
            let url = url.split_once(" \"").map_or(url, |x| x.0);
            (europium::links::percent_decode(url), alt.rsplit_once('|').map_or("", |x| x.1))
        } else {
            continue;
        };
        let uri = if target.starts_with("http://") || target.starts_with("https://") {
            target.clone()
        } else {
            let Some(f) = europium::index::first_linkpath_dest(vault, &target, path).filter(|f| paths::is_image(f)) else { continue };
            paths::file_uri(&vault.abs(&f))
        };
        if !paths::is_image(&target) && !uri.starts_with("http") {
            continue;
        }
        let natural = match ctx.try_load_texture(&uri, egui::TextureOptions::LINEAR, egui::SizeHint::default()) {
            Ok(egui::load::TexturePoll::Ready { texture }) => texture.size,
            Ok(egui::load::TexturePoll::Pending { size: Some(sz) }) => sz,
            _ => continue,
        };
        if natural.x <= 0.0 || natural.y <= 0.0 {
            continue;
        }
        let (sw, sh) = spec.split_once('x').unwrap_or((spec, ""));
        let (sw, sh) = (sw.trim().parse::<f32>().ok(), sh.trim().parse::<f32>().ok());
        let w = sw.unwrap_or(natural.x).min(wrap.max(16.0));
        let h = match (sw, sh) {
            (Some(_), Some(h)) => h * w / sw.unwrap_or(w),
            _ => w * natural.y / natural.x,
        };
        // Alone on its line, the image is the row; beside text, the text
        // sits under it.
        let line_start = s[..m.range.start].rfind('\n').map_or(0, |i| i + 1);
        let line_end = s[m.range.end..].find('\n').map_or(s.len(), |i| m.range.end + i);
        let alone = s[line_start..m.range.start].trim().is_empty() && s[m.range.end..line_end].trim().is_empty();
        let row_h = if alone { h + 8.0 } else { h + base * 0.5 };
        out.push(live::Embed { range: m.range.clone(), uri, size: egui::vec2(w, h), row_h, inline: !alone });
    }
    out
}

fn block_key(path: &str, code: &str) -> Id {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    code.hash(&mut h);
    Id::unique(("lp-block-h", path, h.finish()))
}

/// Keeps the height of the block at a place in a note.
fn block_place(path: &str, start: usize) -> Id {
    Id::unique(("lp-block-at", path, start))
}

/// Edit the table cell at a place in the text.
fn edit_cell_at(id: Id, text: &str, pos: usize) -> Option<super::table::Cell> {
    let (start, row, col) = editing::cell_at(text, pos)?;
    let (rows, ..) = editing::table_rows(&text[start..])?;
    Some(super::table::Cell::new(id, start, row, col, rows.get(row)?.get(col)?))
}

/// What was done in the blocks drawn in Live Preview.
#[derive(Default)]
struct BlockEdits {
    /// New source for a block.
    replace: Option<(std::ops::Range<usize>, String)>,
    /// Where the cursor goes, and whether the note takes the focus.
    caret: Option<usize>,
    focus: bool,
}

/// The body of a fenced block (between its fence lines).
fn block_body(raw: &str) -> &str {
    let a = raw.find('\n').map_or(raw.len(), |i| i + 1);
    let b = raw.rfind('\n').filter(|b| *b >= a).unwrap_or(a);
    &raw[a..b]
}

/// Room for the code blocks drawn as views, at the height they took last
/// time they were drawn.
fn block_sizes(ctx: &egui::Context, vault: &europium::vault::Vault, path: &str, s: &str, marks: &[live::Mark], wrap: f32, base: f32) -> Vec<live::Embed> {
    marks
        .iter()
        .filter(|m| m.range.end <= s.len())
        .filter(|m| m.kind == live::Kind::Block || m.kind == live::Kind::Embed && embeds_note(vault, path, s, &m.range))
        .map(|m| {
            let raw = &s[m.range.clone()];
            let uri = if is_base(raw) { "base" } else { "md" };
            let code = if uri == "base" { block_body(raw) } else { raw };
            // Until it has been drawn, about what its source takes.
            let guess = if uri == "base" { 160.0 } else { (raw.lines().count() as f32 + 1.0) * base * 1.6 };
            // (Or what it took before it changed.)
            let h = ctx.data(|d| d.get_temp::<f32>(block_key(path, code)).or_else(|| d.get_temp(block_place(path, m.range.start)))).unwrap_or(guess);
            live::Embed { range: m.range.clone(), uri: uri.into(), inline: false, size: egui::vec2(wrap, h), row_h: if uri == "base" { h + 8.0 } else { h } }
        })
        .collect()
}

/// Is this block a ```` ```base ```` one?
fn is_base(raw: &str) -> bool {
    let l = raw.lines().next().unwrap_or("").trim_start();
    l.starts_with(['`', '~']) && l.trim_start_matches(['`', '~']).split_whitespace().next().is_some_and(|l| l.eq_ignore_ascii_case("base"))
}

/// Is `range` a `![[note]]` alone on its line, of a note that exists?
fn embeds_note(vault: &europium::vault::Vault, path: &str, s: &str, range: &std::ops::Range<usize>) -> bool {
    let Some(inner) = s[range.clone()].strip_prefix("![[").and_then(|r| r.strip_suffix("]]")) else { return false };
    let (ls, _) = editing::line_bounds(s, range.start);
    let (_, le) = editing::line_bounds(s, range.end);
    if !s[ls..range.start].trim().is_empty() || !s[range.end..le].trim().is_empty() {
        return false;
    }
    let target = inner.split(['|', '#']).next().unwrap_or("").trim();
    !target.is_empty() && europium::index::first_linkpath_dest(vault, target, path).is_some_and(|f| f.ends_with(".md"))
}

/// Draw the blocks shown as views, and remember their heights. A click on
/// one goes to its source, or a table's cell.
#[allow(clippy::too_many_arguments)]
fn block_views(ui: &mut Ui, ws: &mut Workspace, p: &Palette, path: &str, id: Id, text: &str, out: &egui::text_edit::TextEditOutput, embeds: &[live::Embed], shown: Option<(usize, usize)>, folded: &[std::ops::Range<usize>], base: f32) -> BlockEdits {
    let mut edit = BlockEdits::default();
    let mut cell_shown = false;
    let off = out.galley_pos.to_vec2();
    let column = out.response.rect.x_range();
    let clip = ui.clip_rect();
    for e in embeds.iter().filter(|e| e.is_view()) {
        if live::revealed(&e.range, shown) || e.range.end > text.len() || folded.iter().any(|f| f.start < e.range.start && e.range.start <= f.end) {
            continue;
        }
        let raw = &text[e.range.clone()];
        let code = if e.uri == "base" { block_body(raw) } else { raw };
        let at = out.galley.pos_from_cursor(CCursor::new(byte_to_char(text, e.range.start))).translate(off);
        let rect = egui::Rect::from_min_size(egui::pos2(column.min, at.top() + 4.0), egui::vec2(column.span(), e.size.y.max(1.0)));
        let key = block_key(path, code);
        // Out of view, once its height is known.
        let editing = ws.editor.cell.as_ref().is_some_and(|c| c.owner == id && c.start == e.range.start);
        if !editing && (rect.bottom() < clip.top() || rect.top() > clip.bottom()) && ui.data(|d| d.get_temp::<f32>(key)).is_some() {
            continue;
        }
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(egui::Rect::from_min_size(rect.min, egui::vec2(rect.width(), f32::INFINITY))).id_salt(("lp-block", e.range.start)));
        child.set_clip_rect(clip);
        if e.uri == "base" {
            super::bases::embedded(&mut child, ws, p, path, code);
        } else {
            let r = ui.interact(rect.intersect(clip), child.scope_id().with("edit"), egui::Sense::click_and_drag()).on_hover_cursor(egui::CursorIcon::Text);
            child.style_mut().interaction.selectable_labels = false;
            if super::table::rows(raw).is_some() {
                cell_shown |= ws.editor.cell.as_ref().is_some_and(|c| c.owner == id && c.start == e.range.start);
                let done = super::table::show(&mut child, ws, p, path, id, e.range.start, raw, base, &r);
                if let Some(t) = done.text {
                    edit.replace = Some((e.range.clone(), t));
                }
                if let Some(c) = done.caret {
                    edit.caret = e.range.start.checked_add_signed(c);
                    edit.focus = done.focus;
                }
                child.add_space(10.0);
            } else {
                if r.clicked()
                    && let Some(pos) = r.interact_pointer_pos()
                {
                    // The line about where the click was.
                    let lines: Vec<&str> = raw.split('\n').collect();
                    let k = (((pos.y - rect.top()) / rect.height() * lines.len() as f32) as usize).min(lines.len() - 1);
                    edit.caret = Some(e.range.start + lines[..=k].iter().map(|l| l.len() + 1).sum::<usize>() - 1);
                    edit.focus = true;
                }
                super::reader::render_block(&mut child, ws, p, path, code, e.range.start, base);
            }
        }
        let h = child.min_rect().height();
        if (h - e.size.y).abs() > 0.5 {
            ui.data_mut(|d| d.insert_temp(key, h));
            ui.ctx().request_repaint();
        }
        ui.data_mut(|d| d.insert_temp(block_place(path, e.range.start), h));
    }
    // The table it was in is gone, or shown as source.
    if !cell_shown && ws.editor.cell.as_ref().is_some_and(|c| c.owner == id && !c.focus) {
        ws.editor.cell = None;
    }
    edit
}

/// Room for the formulas in lines: `size.x` is the space to leave after
/// the (unseen) `$` for it to end where the formula does.
fn math_sizes(ui: &Ui, s: &str, marks: &[live::Mark], base: f32) -> Vec<live::Embed> {
    let dollar = ui.painter().layout_no_wrap("$".into(), theme::text(base), Color32::WHITE).size().x;
    marks
        .iter()
        .filter(|m| m.kind == live::Kind::Math && m.range.end <= s.len())
        .map(|m| {
            let b = super::math::layout(ui.painter(), s[m.range.clone()].trim_matches('$'), false, base);
            let tall = b.asc + b.desc;
            let row_h = if tall > base * 1.3 { (tall + base * 0.4).round() } else { 0.0 };
            live::Embed { range: m.range.clone(), uri: "math".into(), size: egui::vec2(b.w - dollar, tall), row_h, inline: true }
        })
        .collect()
}

/// Draw the formulas in lines.
#[allow(clippy::too_many_arguments)]
fn paint_maths(ui: &Ui, p: &Palette, text: &str, out: &egui::text_edit::TextEditOutput, embeds: &[live::Embed], shown: Option<(usize, usize)>, folded: &[std::ops::Range<usize>], base: f32) {
    let clip = ui.clip_rect();
    for e in embeds.iter().filter(|e| e.uri == "math") {
        if live::revealed(&e.range, shown) || e.range.end > text.len() || folded.iter().any(|f| f.start < e.range.start && e.range.start <= f.end) {
            continue;
        }
        let at = byte_to_char(text, e.range.start);
        let spot = |i| super::reader::char_baseline(&out.galley, i);
        let (Some(line), Some(end)) = (spot(at), spot(at + 1)) else { continue };
        let end = out.galley_pos + egui::vec2(end.x, line.y);
        if end.y < clip.top() - 100.0 || end.y > clip.bottom() + 100.0 {
            continue;
        }
        let tex = text[e.range.clone()].trim_matches('$');
        let b = super::math::layout(ui.painter(), tex, false, base);
        let o = end - egui::vec2(b.w, 0.0);
        super::math::paint(ui.painter(), o, &b, p.text_normal);
        let r = egui::Rect::from_min_max(egui::pos2(o.x, o.y - b.asc), egui::pos2(o.x + b.w, o.y + b.desc));
        ui.interact(r, out.response.id.with(("lp-math", e.range.start)), egui::Sense::hover()).widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, tex));
    }
}

/// Draw the images of the embeds laid out as images; where they went.
fn paint_embeds(ui: &Ui, text: &str, out: &egui::text_edit::TextEditOutput, embeds: &[live::Embed], shown: Option<(usize, usize)>, folded: &[std::ops::Range<usize>]) -> Vec<egui::Rect> {
    let mut drawn = vec![];
    let off = out.galley_pos.to_vec2();
    let clip = ui.clip_rect();
    for e in embeds.iter().filter(|e| !e.is_view() && e.uri != "math") {
        if live::revealed(&e.range, shown) || e.range.end > text.len() || folded.iter().any(|f| f.start < e.range.start && e.range.start <= f.end) {
            continue;
        }
        let at = out.galley.pos_from_cursor(CCursor::new(byte_to_char(text, e.range.start))).translate(off);
        let mut r = egui::Rect::from_min_size(egui::pos2(at.left(), at.top() + 4.0), e.size);
        if e.inline {
            let k = byte_to_char(text, e.range.start);
            let spot = |i| super::reader::char_baseline(&out.galley, i);
            let (Some(line), Some(end)) = (spot(k), spot(k + 1)) else { continue };
            r = egui::Rect::from_min_size(out.galley_pos + egui::vec2(end.x - e.size.x, line.y - e.size.y), e.size);
        }
        if r.intersects(clip) {
            egui::Image::new(e.uri.as_str()).corner_radius(4.0).paint_at(ui, r);
        }
        drawn.push(r);
    }
    drawn
}

#[allow(clippy::too_many_arguments)]
fn live_widgets(
    ui: &Ui,
    ws: &mut Workspace,
    p: &Palette,
    path: &str,
    text: &mut String,
    changed: &mut bool,
    out: &egui::text_edit::TextEditOutput,
    shown: Option<(usize, usize)>,
    folded: &[std::ops::Range<usize>],
    prim: (usize, usize),
    base: f32,
    id: Id,
    bg: egui::layers::ShapeIdx,
) {
    let ctx = ui.ctx().clone();
    // The selection now; when it differs from the one laid out, lay out again.
    let now = out.cursor_range.filter(|_| ui.memory(|m| m.has_focus(id))).map(|r| {
        let (a, b) = (char_to_byte(text, r.primary.index.0), char_to_byte(text, r.secondary.index.0));
        (a.min(b), a.max(b))
    });
    if now != shown {
        ctx.request_repaint();
    }
    let mut h = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut h);
    let Some(marks) = (match &ws.editor.job_cache {
        Some((k, _, _, _, m)) if *k == h.finish() => Some(m.clone()),
        _ => None,
    }) else {
        return;
    };
    let wd = live::widgets(text, &marks, shown, folded, out);
    ws.editor.lp_drawn = wd.iter().map(|w| (w.kind, if matches!(w.kind, live::Kind::Task(_)) { live::checkbox(w, base) } else { w.rect })).collect();
    let column = out.response.rect.x_range();
    live::paint_behind(ui, p, &wd, column, bg);
    live::paint(ui, p, &wd, base, column);
    live::paint_langs(ui, p, text, &wd, column);

    // The link under a pointer position, if it is rendered there.
    let link_under = |text: &str, pos: egui::Pos2| -> Option<String> {
        let off = out.galley_pos.to_vec2();
        let cursor = byte_of_pos(text, out, pos);
        let at = |b: usize| out.galley.pos_from_cursor(CCursor::new(byte_to_char(text, b))).translate(off);
        // Only the link's own text, not past the end of its line.
        let over = |r: &std::ops::Range<usize>| {
            let (a, b) = (at(r.start), at(r.end));
            (a.top() - b.top()).abs() > 1.0 || (a.left() - 1.0..=b.left() + 1.0).contains(&pos.x)
        };
        let parsed = links::parse(text);
        if let Some(l) = editing::link_at(&parsed, cursor).filter(|l| !l.embed && !live::revealed(&l.range, shown) && over(&l.range)) {
            return Some(format!("{}{}", l.path, l.subpath));
        }
        let u = editing::url_at(text, cursor)?;
        let (ls, _) = editing::line_bounds(text, cursor);
        let s = text[ls..].match_indices(u.as_str()).map(|(i, _)| ls + i).find(|s| *s <= cursor && cursor <= s + u.len())?;
        over(&(s..s + u.len())).then_some(u)
    };
    let on_box = |pos: egui::Pos2| wd.iter().find(|w| matches!(w.kind, live::Kind::Task(_)) && live::checkbox(w, base).expand(3.0).contains(pos));
    if let Some(pos) = out.response.hover_pos()
        && ui.input(|i| i.modifiers.is_none() && !i.pointer.any_down())
        && (on_box(pos).is_some() || link_under(text, pos).is_some())
    {
        ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let press = ui.input(|i| if i.pointer.primary_pressed() && i.modifiers.is_none() { i.pointer.interact_pos() } else { None }).filter(|pos| out.response.rect.contains(*pos));
    if let Some(pos) = press {
        ws.editor.lp_link = None;
        if let Some(w) = on_box(pos) {
            let at = w.range.start + 1;
            let mark = if text.as_bytes()[at] == b' ' { "x" } else { " " };
            let len = text[at..].chars().next().map_or(1, char::len_utf8);
            text.replace_range(at..at + len, mark);
            *changed = true;
            // The click does not move the cursor.
            let mut st = TextEditState::load(&ctx, id).unwrap_or_default();
            let (a, b) = (CCursor::new(byte_to_char(text, prim.0)), CCursor::new(byte_to_char(text, prim.1)));
            st.cursor.set_char_range(Some(CCursorRange::two(a, b)));
            st.store(&ctx, id);
            return;
        }
        ws.editor.lp_link = link_under(text, pos);
    }
    if out.response.clicked()
        && ui.input(|i| i.modifiers.is_none())
        && let Some(lt) = ws.editor.lp_link.take()
    {
        if lt.starts_with("http://") || lt.starts_with("https://") {
            ws.actions.push(Action::OpenExternal(lt));
        } else {
            ws.actions.push(Action::OpenLink { linktext: lt, source: path.to_string(), new_tab: false });
        }
    }
}

/// The byte offset of the text under a screen position.
fn byte_of_pos(text: &str, out: &egui::text_edit::TextEditOutput, pos: egui::Pos2) -> usize {
    char_to_byte(text, out.galley.cursor_from_pos(pos - out.galley_pos).index.0)
}

/// A selection highlight from byte `a` to `b`, row by row.
fn paint_selection(painter: &egui::Painter, galley: &egui::Galley, offset: egui::Vec2, text: &str, a: usize, b: usize, fill: Color32) {
    let ra = galley.pos_from_cursor(CCursor::new(byte_to_char(text, a)));
    let rb = galley.pos_from_cursor(CCursor::new(byte_to_char(text, b)));
    for row in &galley.rows {
        let rr = row.rect();
        if rr.height() < 1.0 || rr.bottom() <= ra.top() + 0.5 || rr.top() >= rb.bottom() - 0.5 {
            continue;
        }
        let left = if rr.top() < ra.top() + 0.5 { ra.left() } else { rr.left() };
        let right = if rr.bottom() > rb.bottom() - 0.5 { rb.left() } else { rr.right() + 4.0 };
        if right > left {
            painter.rect_filled(egui::Rect::from_x_y_ranges(left..=right, rr.y_range()).translate(offset), 0.0, fill);
        }
    }
}

/// The editor's context menu (right-click, or "Show context menu under
/// cursor"). Returns the command chosen.
/// The clipboard's HTML as markdown, when it holds HTML.
fn clipboard_markdown() -> Option<String> {
    if cfg!(test) {
        return None;
    }
    let html = arboard::Clipboard::new().ok()?.get().html().ok()?;
    let md = europium::html::fragment_to_markdown(&html);
    (!md.trim().is_empty()).then_some(md)
}

#[allow(clippy::too_many_arguments)]
fn context_menu(
    ctx: &egui::Context,
    pos: egui::Pos2,
    on_link: bool,
    in_table: bool,
    // A selection, and whether it spans lines.
    has_sel: (bool, bool),
    extract: (bool, bool),
    spelling: Option<&[String]>,
    pick: &mut Option<SpellPick>,
) -> (Option<&'static str>, bool) {
    let mut chosen: Option<&'static str> = None;
    let item = |ui: &mut Ui, label: &str, cmd: &'static str, chosen: &mut Option<&'static str>| {
        if ui.button(tr(label)).clicked() {
            *chosen = Some(cmd);
        }
    };
    let area = egui::Area::new(Id::unique("editor-context-menu")).order(egui::Order::Foreground).fixed_pos(pos).constrain(true).show(ctx, |ui| {
        egui::Frame::menu(ui.style()).show(ui, |ui| {
            ui.set_min_width(200.0);
            // A misspelled word: suggestions first, then "Add to dictionary".
            if let Some(sugg) = spelling {
                for s in sugg {
                    if ui.button(RichText::new(s).strong()).clicked() {
                        *pick = Some(SpellPick::Replace(s.clone()));
                    }
                }
                if sugg.is_empty() {
                    ui.add_enabled(false, egui::Button::new(tr("No suggestions")));
                }
                if ui.button(tr("Add to dictionary")).clicked() {
                    *pick = Some(SpellPick::Add);
                }
                ui.separator();
            }
            if on_link {
                item(ui, "Open link", "editor:follow-link", &mut chosen);
                item(ui, "Open in new tab", "editor:open-link-in-new-leaf", &mut chosen);
                item(ui, "Open to the right", "editor:open-link-in-new-split", &mut chosen);
                item(ui, "Open in new window", "editor:open-link-in-new-window", &mut chosen);
                ui.separator();
            }
            if has_sel.0 && !has_sel.1 {
                item(ui, "Add link", "editor:insert-wikilink", &mut chosen);
                item(ui, "Add external link", "editor:insert-link", &mut chosen);
                ui.separator();
            }
            if has_sel.0 {
                item(ui, "Cut", "__cut", &mut chosen);
                item(ui, "Copy", "__copy", &mut chosen);
            }
            item(ui, "Paste", "__paste", &mut chosen);
            item(ui, "Paste as plain text", "__paste-plain", &mut chosen);
            item(ui, "Select all", "__select-all", &mut chosen);
            ui.separator();
            if extract.0 {
                item(ui, "Extract current selection...", "note-composer:split-file", &mut chosen);
            }
            if extract.1 {
                item(ui, "Extract this heading...", "note-composer:extract-heading", &mut chosen);
            }
            if extract.0 || extract.1 {
                ui.separator();
            }
            ui.menu_button(tr("Format"), |ui| {
                for (l, c) in [
                    ("Bold", "editor:toggle-bold"),
                    ("Italic", "editor:toggle-italics"),
                    ("Strikethrough", "editor:toggle-strikethrough"),
                    ("Highlight", "editor:toggle-highlight"),
                    ("Code", "editor:toggle-code"),
                    ("Math", "editor:toggle-inline-math"),
                    ("Comment", "editor:toggle-comments"),
                ] {
                    item(ui, l, c, &mut chosen);
                }
                ui.separator();
                item(ui, "Clear formatting", "editor:clear-formatting", &mut chosen);
            });
            ui.menu_button(tr("Paragraph"), |ui| {
                for (l, c) in [
                    ("Bullet list", "editor:toggle-bullet-list"),
                    ("Numbered list", "editor:toggle-numbered-list"),
                    ("Task list", "editor:toggle-checklist-status"),
                ] {
                    item(ui, l, c, &mut chosen);
                }
                ui.separator();
                for (l, c) in [
                    ("Heading 1", "editor:set-heading-1"),
                    ("Heading 2", "editor:set-heading-2"),
                    ("Heading 3", "editor:set-heading-3"),
                    ("Heading 4", "editor:set-heading-4"),
                    ("Heading 5", "editor:set-heading-5"),
                    ("Heading 6", "editor:set-heading-6"),
                    ("Body", "editor:set-heading-0"),
                ] {
                    item(ui, l, c, &mut chosen);
                }
                ui.separator();
                item(ui, "Quote", "editor:toggle-blockquote", &mut chosen);
            });
            ui.menu_button(tr("Insert"), |ui| {
                for (l, c) in [
                    ("Footnote", "editor:insert-footnote"),
                    ("Table", "editor:insert-table"),
                    ("Callout", "editor:insert-callout"),
                    ("Horizontal rule", "editor:insert-horizontal-rule"),
                    ("Code block", "editor:insert-codeblock"),
                    ("Math block", "editor:insert-mathblock"),
                ] {
                    item(ui, l, c, &mut chosen);
                }
            });
            if in_table {
                ui.menu_button(tr("Table"), |ui| {
                    for (l, c) in [
                        ("Add row above", "editor:table-row-before"),
                        ("Add row below", "editor:table-row-after"),
                        ("Duplicate row", "editor:table-row-copy"),
                        ("Delete row", "editor:table-row-delete"),
                        ("Move row up", "editor:table-row-up"),
                        ("Move row down", "editor:table-row-down"),
                    ] {
                        item(ui, l, c, &mut chosen);
                    }
                    ui.separator();
                    for (l, c) in [
                        ("Add column to the left", "editor:table-col-before"),
                        ("Add column to the right", "editor:table-col-after"),
                        ("Duplicate column", "editor:table-col-copy"),
                        ("Delete column", "editor:table-col-delete"),
                        ("Move column left", "editor:table-col-left"),
                        ("Move column right", "editor:table-col-right"),
                    ] {
                        item(ui, l, c, &mut chosen);
                    }
                    ui.separator();
                    for (l, c) in [("Align left", "editor:table-col-align-left"), ("Align center", "editor:table-col-align-center"), ("Align right", "editor:table-col-align-right")] {
                        item(ui, l, c, &mut chosen);
                    }
                });
            }
        });
    });
    // Close on a choice, Escape, or a click elsewhere (submenus included).
    let clicked_outside = ctx.input(|i| i.pointer.any_pressed())
        && ctx.input(|i| i.pointer.interact_pos()).is_some_and(|pt| !area.response.rect.contains(pt))
        && !egui::Popup::is_any_open(ctx);
    let escape = ctx.input(|i| i.key_pressed(Key::Escape));
    (chosen, chosen.is_some() || pick.is_some() || clicked_outside || escape)
}

/// Fold chevrons left of foldable lines (shown on hover, always when
/// folded) and a "…" marker after folded lines; both toggle the fold.
/// Feed this frame's keys to Vim and apply what it does.
/// Vim's `:` command line along the bottom of the editor, and the
/// "recording @q" note while a macro is recorded.
fn vim_command_line(ui: &mut Ui, ws: &mut Workspace, p: &Palette, path: &str, id: Id, pane: egui::Rect) {
    let mine = matches!(&ws.editor.vim_ex, Some((f, ..)) if f == path);
    let recording = ws.editor.vim.recording().filter(|_| ui.memory(|m| m.has_focus(id)));
    let prompt = ws.editor.vim.prompt().filter(|_| ui.memory(|m| m.has_focus(id)));
    if !mine && recording.is_none() && prompt.is_none() {
        return;
    }
    let h = 30.0;
    let at = egui::pos2(pane.left(), pane.bottom() - h);
    egui::Area::new(Id::unique(("vim-command-line", path))).fixed_pos(at).order(egui::Order::Foreground).show(ui.ctx(), |ui| {
        egui::Frame::new().fill(p.bg_secondary).stroke(egui::Stroke::new(1.0, p.border)).inner_margin(egui::Margin::symmetric(10, 5)).show(ui, |ui| {
            ui.set_width(pane.width() - 22.0);
            if !mine {
                let text = prompt.unwrap_or_else(|| format!("recording @{}", recording.unwrap_or('q')));
                ui.label(RichText::new(text).monospace().color(p.text_muted));
                return;
            }
            ui.horizontal(|ui| {
                ui.label(RichText::new(":").monospace().color(p.text_normal));
                let Some((_, cmd, focus)) = &mut ws.editor.vim_ex else { return };
                let field = egui::TextEdit::singleline(cmd).id(Id::unique(("vim-ex-field", path))).frame(egui::Frame::NONE).font(egui::TextStyle::Monospace).desired_width(f32::INFINITY);
                let r = ui.add(field).accessible_name("Vim command");
                if *focus {
                    *focus = false;
                    r.request_focus();
                    // The cursor goes after any text put there (`'<,'>`).
                    let n = cmd.chars().count();
                    let mut st = TextEditState::load(ui.ctx(), r.id).unwrap_or_default();
                    st.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(n))));
                    st.store(ui.ctx(), r.id);
                }
                let (enter, esc) = ui.input(|i| (i.key_pressed(Key::Enter), i.key_pressed(Key::Escape)));
                let empty_back = cmd.is_empty() && r.has_focus() && ui.input(|i| i.key_pressed(Key::Backspace));
                if (r.lost_focus() && enter) || esc || empty_back || (r.lost_focus() && !enter) {
                    let cmd = cmd.clone();
                    ws.editor.vim_ex = None;
                    if enter {
                        ws.editor.vim_ex_run = Some((path.to_string(), cmd));
                    }
                    ui.memory_mut(|m| m.request_focus(id));
                }
            });
        });
    });
}

fn vim_keys(ui: &mut Ui, ws: &mut Workspace, id: Id, path: &str, text: &mut String, changed: &mut bool) {
    use europium::vim::{Key as V, Mode as VM};
    /// A key, or a `:` command line entered.
    enum In {
        Key(V),
        Ex(String),
    }
    let mode = ws.editor.vim.mode;
    let ex = match &ws.editor.vim_ex_run {
        Some((f, _)) if f == path => ws.editor.vim_ex_run.take().map(|x| x.1),
        _ => None,
    };
    let mut observed: Vec<V> = vec![];
    let mut pasted = ws.editor.vim_pasted;
    let visual = matches!(mode, VM::Visual | VM::VisualLine | VM::VisualBlock);
    let keys: Vec<V> = ui.ctx().input_mut(|i| {
        let mut v = vec![];
        i.events.retain(|e| match e {
            egui::Event::Key { key: Key::Escape, pressed, .. } => {
                if *pressed {
                    v.push(V::Escape);
                }
                false
            }
            // Ctrl+[ is Escape.
            egui::Event::Key { key: Key::OpenBracket, pressed, modifiers, .. } if modifiers.ctrl && !modifiers.shift && !modifiers.alt => {
                if *pressed {
                    v.push(V::Escape);
                }
                false
            }
            // Insert mode types as usual; `.` and macros keep what was typed.
            _ if mode == VM::Insert => {
                match e {
                    egui::Event::Text(t) => observed.extend(t.chars().map(V::Char)),
                    egui::Event::Key { key: Key::Enter, pressed: true, modifiers, .. } if !modifiers.command && !modifiers.alt => observed.push(V::Enter),
                    egui::Event::Key { key: Key::Backspace, pressed: true, modifiers, .. } if !modifiers.command && !modifiers.alt => observed.push(V::Backspace),
                    _ => {}
                }
                true
            }
            egui::Event::Text(t) => {
                v.extend(t.chars().map(V::Char));
                false
            }
            // Ctrl+V arrives as a paste: in normal and visual mode it starts
            // block selection.
            egui::Event::Paste(_) | egui::Event::PasteImage(_) => {
                v.push(V::Block);
                pasted = true;
                false
            }
            // With nothing to paste, all that arrives is V coming up.
            egui::Event::Key { key: Key::V, pressed: false, modifiers, .. } if modifiers.ctrl => {
                if !std::mem::take(&mut pasted) {
                    v.push(V::Block);
                }
                false
            }
            egui::Event::Key { key, pressed, modifiers, .. } => {
                if modifiers.ctrl && *key == Key::R {
                    if *pressed {
                        v.push(V::Redo);
                    }
                    return false;
                }
                if modifiers.ctrl && matches!(key, Key::V | Key::Q) {
                    if *pressed {
                        v.push(V::Block);
                        // It is not to start again as V comes up.
                        pasted = *key == Key::V;
                    }
                    return false;
                }
                let ctrl = match key {
                    Key::U => Some(V::HalfUp),
                    Key::D => Some(V::HalfDown),
                    Key::F => Some(V::PageDown),
                    Key::B => Some(V::PageUp),
                    Key::A => Some(V::Inc),
                    _ => None,
                };
                if let Some(k) = ctrl.filter(|_| modifiers.ctrl && !modifiers.shift && !modifiers.alt) {
                    if *pressed {
                        v.push(k);
                    }
                    return false;
                }
                // Shortcuts with Ctrl/Cmd/Alt still work.
                if modifiers.command || modifiers.ctrl || modifiers.alt {
                    return true;
                }
                if *pressed {
                    match key {
                        Key::ArrowLeft => v.push(V::Left),
                        Key::ArrowRight => v.push(V::Right),
                        Key::ArrowUp => v.push(V::Up),
                        Key::ArrowDown => v.push(V::Down),
                        Key::Enter => v.push(V::Enter),
                        Key::Backspace => v.push(V::Backspace),
                        Key::Home => v.push(V::Home),
                        Key::End => v.push(V::End),
                        Key::Delete => v.push(V::Delete),
                        Key::PageUp => v.push(V::PageUp),
                        Key::PageDown => v.push(V::PageDown),
                        _ => {}
                    }
                }
                false
            }
            // Ctrl+X takes one from a number; Ctrl+C copies a selection.
            egui::Event::Cut => {
                v.push(V::Dec);
                false
            }
            egui::Event::Copy => {
                if visual {
                    v.extend([V::Char('"'), V::Char('+'), V::Char('y')]);
                } else {
                    v.push(V::Escape);
                }
                false
            }
            _ => true,
        });
        v
    });
    ws.editor.vim_pasted = pasted;
    // Replace mode: what is typed takes the place of what is there.
    if mode == VM::Insert && ws.editor.vim.replace {
        let n = observed.iter().filter(|k| matches!(k, V::Char(_))).count();
        let mut st = TextEditState::load(ui.ctx(), id).unwrap_or_default();
        if n > 0
            && let Some(r) = st.cursor.char_range().filter(|r| r.primary.index.0 == r.secondary.index.0)
        {
            let at = r.primary.index.0;
            let left = text.chars().skip(at).take_while(|c| *c != '\n').count();
            st.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(at), CCursor::new(at + n.min(left)))));
            st.store(ui.ctx(), id);
        }
    }
    for k in observed {
        ws.editor.vim.observe(k);
    }
    let mut keys: Vec<In> = keys.into_iter().map(In::Key).collect();
    if let Some(cmd) = ex {
        keys.insert(0, In::Ex(cmd));
    }
    if keys.is_empty() {
        return;
    }
    ws.editor.blink_epoch = ui.input(|i| i.time);
    let ctx = ui.ctx().clone();
    // What is on screen, for `H`, `gj` and paging.
    ws.editor.vim.view = None;
    ws.editor.vim.rows.clear();
    if let Some((f, galley, view)) = &ws.editor.vim_screen
        && f == path
        && galley.job.text == *text
    {
        ws.editor.vim.view = Some(*view);
        if keys.iter().any(|k| matches!(k, In::Key(V::Char('j' | 'k' | '0' | '^' | '$')))) {
            let mut at = 0;
            let chars: Vec<usize> = text.char_indices().map(|(i, _)| i).chain([text.len()]).collect();
            let mut rows = vec![];
            for r in &galley.rows {
                rows.push(chars[at.min(chars.len() - 1)]);
                at += r.char_count_including_newline().0;
            }
            // Rows hidden in a fold or behind a drawn block take no space.
            rows.dedup();
            ws.editor.vim.rows = rows;
        }
    }
    // `n` follows the find bar.
    if let Some(q) = ws.editor.find.as_ref().map(|f| f.query.clone()).filter(|q| !q.is_empty()) {
        ws.editor.vim.search_for(&q);
    }
    let mut st = TextEditState::load(&ctx, id).unwrap_or_default();
    let (mut anchor, mut head) = st.cursor.char_range().map_or((text.chars().count(), text.chars().count()), |r| (r.secondary.index.0, r.primary.index.0));
    for k in keys {
        let sel = (char_to_byte(text, anchor), char_to_byte(text, head));
        if ws.editor.vim.wants_clipboard() && !cfg!(test) {
            ws.editor.vim.clipboard = arboard::Clipboard::new().ok().and_then(|mut c| c.get_text().ok()).unwrap_or_default();
        }
        let o = match k {
            In::Key(k) => ws.editor.vim.key(text, sel, k),
            In::Ex(cmd) => ws.editor.vim.ex(text, sel, &cmd),
        };
        if let Some(e) = &o.ex {
            ws.editor.vim_ex = Some((path.to_string(), e.clone(), true));
        }
        if o.save {
            ws.actions.push(Action::Command("editor:save-file"));
        }
        if o.close {
            ws.actions.push(Action::Command("workspace:close"));
        }
        if let Some(m) = &o.message {
            ws.notice(m.clone());
        }
        if o.undo || o.redo {
            let mut u = st.undoer();
            let cur = (st.cursor.char_range().unwrap_or_default(), text.clone());
            let back = if o.undo { u.undo(&cur).cloned() } else { u.redo(&cur).cloned() };
            if let Some((r, t)) = back {
                *text = t;
                *changed = true;
                let p = r.primary.index.0.min(text.chars().count());
                anchor = p;
                head = p;
            }
            st.set_undoer(u);
            continue;
        }
        if let Some(c) = o.clip {
            ctx.copy_text(c);
        }
        if o.scroll.is_some() {
            ws.editor.vim_scroll = o.scroll;
        }
        if o.search {
            ws.editor.pending_command = Some("editor:open-search");
        }
        if let Some(t) = o.text {
            // Record the change so `u` can take it back.
            let mut u = st.undoer();
            let range = egui::text_selection::CCursorRange::two(CCursor::new(anchor.min(head)), CCursor::new(anchor.max(head)));
            u.add_undo(&(range, text.clone()));
            st.set_undoer(u);
            *text = t;
            *changed = true;
        }
        anchor = byte_to_char(text, o.sel.0.min(text.len()));
        head = byte_to_char(text, o.sel.1.min(text.len()));
    }
    st.cursor.set_char_range(Some(egui::text_selection::CCursorRange { primary: CCursor::new(head), secondary: CCursor::new(anchor), h_pos: None }));
    st.store(&ctx, id);
    ctx.request_repaint();
}

/// Vim's block cursor: accent background, the character in white,
/// blinking every 1.06 s.
fn fat_cursor(ui: &Ui, p: &Palette, text: &str, out: &egui::text_edit::TextEditOutput, base: f32, since_activity: f64) {
    let Some(r) = out.cursor_range else { return };
    let at = r.primary.index.0;
    // The blink restarts with every key, like the editor's own caret.
    let phase = since_activity.max(0.0).rem_euclid(1.06);
    let next = if phase < 0.53 { 0.53 - phase } else { 1.06 - phase };
    ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(next.max(0.01)));
    if phase >= 0.53 {
        return;
    }
    let off = out.galley_pos.to_vec2();
    let a = out.galley.pos_from_cursor(CCursor::new(at)).translate(off);
    let ch = text.chars().nth(at).filter(|c| *c != '\n');
    let w = match ch {
        Some(_) => (out.galley.pos_from_cursor(CCursor::new(at + 1)).translate(off).left() - a.left()).max(2.0),
        None => base * 0.55,
    };
    let w = if w > base * 3.0 { base * 0.55 } else { w };
    let rect = egui::Rect::from_min_size(a.min, egui::vec2(w, a.height()));
    ui.painter().rect_filled(rect, 0.0, p.accent);
    if let Some(c) = ch {
        ui.painter().text(egui::pos2(rect.left(), rect.center().y), egui::Align2::LEFT_CENTER, c.to_string(), theme::text(base), Color32::WHITE);
    }
}

/// The line-number gutter: faint `--font-ui-smaller` figures, right
/// aligned left of the folding offset (`--file-folding-offset`, 24 px).
fn line_numbers(ui: &Ui, p: &Palette, text: &str, from: usize, hidden: &[std::ops::Range<usize>], out: &egui::text_edit::TextEditOutput) {
    let clip = ui.clip_rect();
    let right = out.galley_pos.x - 24.0 - 3.0;
    let font = theme::body(12.0);
    let mut ci = 0usize;
    let mut byte = 0usize;
    for (n, line) in text.split('\n').enumerate() {
        let folded_away = byte < from || hidden.iter().any(|h| h.start < byte && byte <= h.end);
        if !folded_away {
            let row = out.galley.pos_from_cursor(CCursor::new(ci)).translate(out.galley_pos.to_vec2());
            // (A hidden line takes no space.)
            if row.height() > 6.0 && row.bottom() >= clip.top() && row.top() <= clip.bottom() {
                let g = ui.painter().layout_no_wrap((n + 1).to_string(), font.clone(), p.text_faint);
                let pos = egui::pos2(right - g.size().x, row.center().y - g.size().y / 2.0);
                ui.painter().galley(pos, g, p.text_faint);
            } else if row.top() > clip.bottom() {
                break;
            }
        }
        ci += line.chars().count() + 1;
        byte += line.len() + 1;
    }
}

#[allow(clippy::too_many_arguments)]
fn fold_gutter(
    ui: &mut Ui,
    ws: &mut Workspace,
    p: &Palette,
    path: &str,
    text: &str,
    regions: &[editing::FoldRegion],
    folded: &std::collections::BTreeSet<usize>,
    out: &egui::text_edit::TextEditOutput,
) {
    if regions.is_empty() {
        return;
    }
    // Char index of each line start.
    let mut starts = vec![0usize];
    let mut ci = 0;
    for c in text.chars() {
        ci += 1;
        if c == '\n' {
            starts.push(ci);
        }
    }
    let hidden = editing::hidden_ranges(regions, folded);
    let pointer = ui.input(|i| i.pointer.hover_pos());
    let mut toggle = None;
    for r in regions {
        if hidden.iter().any(|h| h.start < r.from && r.from <= h.end) {
            continue;
        }
        let Some(&start) = starts.get(r.line) else { continue };
        let row = out.galley.pos_from_cursor(CCursor::new(start)).translate(out.galley_pos.to_vec2());
        let is_folded = folded.contains(&r.line);
        let icon_rect = egui::Rect::from_center_size(egui::pos2(out.galley_pos.x - 14.0, row.center().y), egui::vec2(16.0, 16.0));
        let band = egui::Rect::from_min_max(egui::pos2(icon_rect.left() - 6.0, row.top()), egui::pos2(out.galley_pos.x + out.galley.size().x, row.bottom()));
        let hovered_line = pointer.is_some_and(|pt| band.contains(pt));
        let resp = ui.interact(icon_rect.expand(2.0), super::groups::pane_id(("fold", path, r.line)), egui::Sense::click());
        if is_folded || hovered_line || resp.hovered() {
            let color = if resp.hovered() { p.text_normal } else { p.text_faint };
            let icon = if is_folded { super::icons::Icon::ChevronRight } else { super::icons::Icon::ChevronDown };
            super::icons::paint(ui.painter(), icon_rect.shrink(2.0), icon, color);
        }
        let resp = resp.on_hover_text(if is_folded { "Unfold" } else { "Fold" });
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Fold line {}", r.line + 1)));
        if resp.clicked() {
            toggle = Some(r.line);
        }
        if is_folded {
            let end = out.galley.pos_from_cursor(CCursor::new(starts.get(r.line + 1).map(|s| s - 1).unwrap_or(ci))).translate(out.galley_pos.to_vec2());
            let g = ui.painter().layout_no_wrap("\u{2026}".into(), theme::text(13.0), p.text_muted);
            let pill = egui::Rect::from_min_size(egui::pos2(end.right() + 8.0, row.center().y - 9.0), egui::vec2(g.size().x + 12.0, 18.0));
            let pr = ui.interact(pill, super::groups::pane_id(("fold-pill", path, r.line)), egui::Sense::click());
            let bg = if pr.hovered() { super::icons::over(p.bg_primary, p.hover) } else { p.bg_primary_alt };
            ui.painter().rect(pill, 4.0, bg, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
            ui.painter().galley(egui::pos2(pill.left() + 6.0, pill.center().y - g.size().y / 2.0), g, p.text_muted);
            if pr.clicked() {
                toggle = Some(r.line);
            }
        }
    }
    if let Some(l) = toggle {
        let f = ws.editor.folds.entry(path.to_string()).or_default();
        if !f.remove(&l) {
            f.insert(l);
        }
    }
}

enum FindAction {
    Next,
    Prev,
    ReplaceOne,
    ReplaceAll,
    Close,
}

fn find_bar(ui: &mut Ui, ws: &mut Workspace, p: &Palette) -> Option<FindAction> {
    let mut action = None;
    let path = ws.active_note().unwrap_or_default();
    let count = ws.buffers.get(&path).map(|b| editing::count_matches(&b.text, &ws.editor.find.as_ref().unwrap().query)).unwrap_or(0);
    let f = ws.editor.find.as_mut().unwrap();
    egui::Frame::new().fill(p.bg_secondary).corner_radius(6).inner_margin(egui::Margin::same(6)).show(ui, |ui| {
        ui.horizontal(|ui| {
            let r = ui.add(egui::TextEdit::singleline(&mut f.query).hint_text(tr("Find...")).desired_width(220.0)).accessible_name("Find");
            if f.focus {
                r.request_focus();
                f.focus = false;
            }
            if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                action = Some(if ui.input(|i| i.modifiers.shift) { FindAction::Prev } else { FindAction::Next });
                r.request_focus();
            }
            ui.label(RichText::new(if f.query.is_empty() { String::new() } else { format!("{count} results") }).color(p.text_muted).size(theme::UI_SMALLER));
            if super::icons::button_sized(ui, super::icons::Icon::ArrowUp, "Previous (Shift+Enter)", p, false, 14.0).clicked() {
                action = Some(FindAction::Prev);
            }
            if super::icons::button_sized(ui, super::icons::Icon::ArrowDown, "Next (Enter)", p, false, 14.0).clicked() {
                action = Some(FindAction::Next);
            }
            if ui.small_button("×").clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
                action = Some(FindAction::Close);
            }
        });
        if let Some(rep) = f.replace.as_mut() {
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(rep).hint_text(tr("Replace...")).desired_width(220.0)).accessible_name("Replace");
                if ui.small_button("Replace").clicked() {
                    action = Some(FindAction::ReplaceOne);
                }
                if ui.small_button("Replace all").clicked() {
                    action = Some(FindAction::ReplaceAll);
                }
            });
        }
    });
    ui.add_space(8.0);
    action
}

fn apply_find(ws: &mut Workspace, ctx: &egui::Context, id: Id, text: &mut String, fa: FindAction, changed: &mut bool) {
    let Some(f) = ws.editor.find.as_ref() else { return };
    let q = f.query.clone();
    let rep = f.replace.clone().unwrap_or_default();
    let mut state = TextEditState::load(ctx, id).unwrap_or_default();
    let (a, b) = state
        .cursor
        .char_range()
        .map(|r| {
            let (x, y) = (r.primary.index.0, r.secondary.index.0);
            (char_to_byte(text, x.min(y)), char_to_byte(text, x.max(y)))
        })
        .unwrap_or((0, 0));
    let select = |text: &str, state: &mut TextEditState, s: usize, e: usize| {
        state.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(byte_to_char(text, s)), CCursor::new(byte_to_char(text, e)))));
    };
    match fa {
        FindAction::Close => {
            ws.editor.find = None;
            ctx.memory_mut(|m| m.request_focus(id));
            return;
        }
        FindAction::Next => {
            if let Some((s, e)) = editing::find_next(text, &q, b, false) {
                select(text, &mut state, s, e);
            }
        }
        FindAction::Prev => {
            if let Some((s, e)) = editing::find_next(text, &q, a, true) {
                select(text, &mut state, s, e);
            }
        }
        FindAction::ReplaceOne => {
            let selected_is_match = a != b && text[a..b].to_lowercase() == q.to_lowercase();
            if selected_is_match {
                text.replace_range(a..b, &rep);
                *changed = true;
                let after = a + rep.len();
                if let Some((s, e)) = editing::find_next(text, &q, after, false) {
                    select(text, &mut state, s, e);
                }
            } else if let Some((s, e)) = editing::find_next(text, &q, b, false) {
                select(text, &mut state, s, e);
            }
        }
        FindAction::ReplaceAll => {
            let (t, n) = editing::replace_all(text, &q, &rep);
            if n > 0 {
                *text = t;
                *changed = true;
                ws.notice(format!("Replaced {n} occurrence{}.", if n == 1 { "" } else { "s" }));
            }
        }
    }
    state.store(ctx, id);
}

fn update_suggest(ws: &mut Workspace, path: &str, text: &str, cursor: usize) {
    let Some((open, query)) = editing::link_query_at(text, cursor) else {
        slash_suggest(ws, text, cursor);
        return;
    };
    if query.contains('|') {
        ws.editor.suggest = None;
        return;
    }
    if ws.editor.suggest.as_ref().is_some_and(|s| s.open == open && s.query == query) {
        return;
    }
    let items = if let Some(hash) = query.find('#') {
        let (file_q, head_q) = (&query[..hash], &query[hash + 1..]);
        let target = if file_q.is_empty() { Some(path.to_string()) } else { index::first_linkpath_dest(&ws.vault, file_q, path) };
        let mut v = vec![];
        if let Some(t) = target {
            let headings: Vec<String> = ws.index.note(&t).map(|m| m.parsed.headings.iter().map(|h| links::heading_linktext(&h.text)).collect()).unwrap_or_default();
            for (h, _) in fuzzy::rank(head_q, headings, |h| h.clone()) {
                v.push(SuggestItem { label: h.clone(), detail: paths::display_name(&t).to_string(), linktext: format!("{file_q}#{h}"), command: None });
            }
        }
        v
    } else {
        let mut cands: Vec<(String, String, String)> = vec![];
        let fmt = index::LinkFormat::from_config(&ws.config.app.str("newLinkFormat"));
        for e in ws.vault.files() {
            if ws.config.is_excluded(&e.path) {
                continue;
            }
            let lt = index::file_to_linktext(&ws.vault, &e.path, path, fmt, true);
            cands.push((paths::display_name(&e.path).to_string(), e.path.clone(), lt.clone()));
            for a in ws.index.aliases(&e.path) {
                cands.push((a.clone(), e.path.clone(), format!("{lt}|{a}")));
            }
        }
        let ranked = fuzzy::rank(&query, cands, |c| if query.contains('/') { c.1.clone() } else { c.0.clone() });
        let mut v: Vec<SuggestItem> = ranked.into_iter().take(50).map(|((label, p, lt), _)| SuggestItem { label, detail: p, linktext: lt, command: None }).collect();
        if !query.trim().is_empty() && !v.iter().any(|i| i.label.eq_ignore_ascii_case(query.trim())) {
            v.push(SuggestItem { label: query.trim().to_string(), detail: "Not created yet".into(), linktext: query.trim().to_string(), command: None });
        }
        v
    };
    ws.editor.suggest = Some(Suggest { open, query, selected: 0, items });
}

/// Slash commands: `/query` at the start of a line or after a space lists
/// the available commands.
fn slash_suggest(ws: &mut Workspace, text: &str, cursor: usize) {
    let Some((open, query)) = ws.core_plugin("slash-command").then(|| editing::slash_query_at(text, cursor)).flatten() else {
        ws.editor.suggest = None;
        return;
    };
    if ws.editor.suggest.as_ref().is_some_and(|s| s.open == open && s.query == query) {
        return;
    }
    let idx: Vec<usize> = (0..ws.commands.len()).filter(|i| ws.command_enabled(ws.commands[*i].id) && !ws.commands[*i].id.starts_with("__")).collect();
    let items = fuzzy::rank(&query, idx, |i| ws.commands[*i].name.to_string())
        .into_iter()
        .take(50)
        .map(|(i, _)| {
            let c = &ws.commands[i];
            let detail = c.keys.first().map(super::commands::shortcut_text).unwrap_or_default();
            SuggestItem { label: c.name.to_string(), detail, linktext: String::new(), command: Some(c.id) }
        })
        .collect();
    ws.editor.suggest = Some(Suggest { open, query, selected: 0, items });
}

fn suggest_popup(ui: &Ui, s: &Suggest, pos: egui::Pos2, p: &Palette) -> Option<usize> {
    let mut chosen = None;
    if s.items.is_empty() {
        return None;
    }
    egui::Area::new(Id::unique("link-suggest")).fixed_pos(pos).order(egui::Order::Foreground).show(ui.ctx(), |ui| {
        egui::Frame::new().fill(p.bg_primary).stroke(Stroke::new(1.0, p.border_hover)).corner_radius(8).inner_margin(egui::Margin::same(4)).show(ui, |ui| {
            ui.set_width(320.0);
            egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
                for (i, it) in s.items.iter().enumerate() {
                    let selected = i == s.selected;
                    let r = egui::Frame::new()
                        .fill(if selected { p.hover } else { Color32::TRANSPARENT })
                        .corner_radius(4)
                        .inner_margin(egui::Margin::symmetric(8, 4))
                        .show(ui, |ui| {
                            ui.set_width(300.0);
                            ui.label(RichText::new(&it.label).color(p.text_normal));
                            ui.label(RichText::new(&it.detail).color(p.text_faint).size(theme::UI_SMALLER));
                        })
                        .response
                        .interact(egui::Sense::click());
                    if selected {
                        r.scroll_to_me(None);
                    }
                    if r.clicked() {
                        chosen = Some(i);
                    }
                }
            });
        });
    });
    chosen
}

fn run_editor_command(ws: &mut Workspace, cmd: &str, path: &str, t: &str, sel: (usize, usize)) -> Option<(String, (usize, usize))> {
    match cmd {
        "note-composer:split-file" => {
            if sel.0 < sel.1 {
                ws.extract_selection(path, t, sel.0..sel.1);
            }
            None
        }
        "note-composer:extract-heading" => ws.extract_heading(path, t, sel.0).map(|r| (t.to_string(), (r.start, r.end))),
        "editor:toggle-bold" => Some(editing::toggle_wrap(t, sel, "**")),
        "editor:toggle-italics" => Some(editing::toggle_wrap(t, sel, "*")),
        "editor:toggle-strikethrough" => Some(editing::toggle_wrap(t, sel, "~~")),
        "editor:toggle-highlight" => Some(editing::toggle_wrap(t, sel, "==")),
        "editor:toggle-code" => Some(editing::toggle_wrap(t, sel, "`")),
        "editor:toggle-comments" => Some(editing::toggle_comment(t, sel)),
        "editor:toggle-checklist-status" => Some(editing::toggle_checklist(t, sel)),
        "editor:delete-paragraph" => Some(editing::delete_lines(t, sel)),
        "editor:insert-link" => {
            let s = &t[sel.0..sel.1];
            let out = format!("{}[{}](){}", &t[..sel.0], s, &t[sel.1..]);
            let c = sel.0 + s.len() + 3;
            Some((out, (c, c)))
        }
        "editor:insert-wikilink" | "editor:insert-embed" => {
            let pre = if cmd == "editor:insert-embed" { "![[" } else { "[[" };
            let s = &t[sel.0..sel.1];
            let out = format!("{}{pre}{s}]]{}", &t[..sel.0], &t[sel.1..]);
            let c = sel.0 + pre.len() + s.len();
            Some((out, (c, c)))
        }
        "markdown:add-metadata-property" => {
            // With the properties form, a new row there; otherwise a new
            // line in the YAML.
            if ws.config.app.bool("livePreview") && ws.config.app.str("propertiesInDocument") == "visible" {
                ws.editor.add_property = true;
                if links::frontmatter_range(t).is_some() {
                    return None;
                }
                let n = "---\n---\n".len();
                return Some((format!("---\n---\n{t}"), (sel.0 + n, sel.1 + n)));
            }
            let (o, c) = editing::add_property(t);
            Some((o, (c, c)))
        }
        "editor:save-file" => {
            ws.save(path);
            None
        }
        "editor:context-menu" => {
            ws.editor.menu_at_caret = true;
            None
        }
        "__copy" | "__cut" => {
            if sel.0 == sel.1 {
                return None;
            }
            ws.actions.push(Action::CopyText(t[sel.0..sel.1].to_string()));
            (cmd == "__cut").then(|| (format!("{}{}", &t[..sel.0], &t[sel.1..]), (sel.0, sel.0)))
        }
        "__paste" | "__paste-plain" => {
            let html = if cmd == "__paste" && ws.config.app.bool("autoConvertHtml") { clipboard_markdown() } else { None };
            let clip = match html {
                Some(md) => md,
                None => arboard::Clipboard::new().ok().and_then(|mut c| c.get_text().ok())?,
            };
            let out = format!("{}{clip}{}", &t[..sel.0], &t[sel.1..]);
            let c = sel.0 + clip.len();
            Some((out, (c, c)))
        }
        "__select-all" => Some((t.to_string(), (0, t.len()))),
        "editor:open-link-in-new-window" => {
            let parsed = links::parse(t);
            if let Some(l) = editing::link_at(&parsed, sel.0) {
                match index::first_linkpath_dest(&ws.vault, &l.path, path) {
                    Some(dest) => ws.open_in_new_window(&dest),
                    None => ws.notice(format!("File not found: {}", l.path)),
                }
            } else if let Some(u) = editing::url_at(t, sel.0) {
                ws.actions.push(Action::OpenExternal(u));
            }
            None
        }
        "editor:open-link-in-new-split" => {
            let parsed = links::parse(t);
            if let Some(l) = editing::link_at(&parsed, sel.0) {
                ws.actions.push(Action::OpenLinkRight { linktext: format!("{}{}", l.path, l.subpath), source: path.to_string() });
            } else if let Some(u) = editing::url_at(t, sel.0) {
                ws.actions.push(Action::OpenExternal(u));
            }
            None
        }
        "editor:rename-heading" => {
            let parsed = links::parse(t);
            let (ls, le) = editing::line_bounds(t, sel.0);
            match parsed.headings.iter().find(|h| h.offset >= ls && h.offset <= le) {
                Some(h) => ws.modal = Some(super::modals::Modal::RenameHeading { path: path.to_string(), offset: ls, old: h.raw.clone(), name: h.raw.clone(), focus: true }),
                None => ws.notice("Put the cursor on a heading to rename it."),
            }
            None
        }
        "editor:follow-link" | "editor:open-link-in-new-leaf" => {
            let parsed = links::parse(t);
            let new_tab = cmd == "editor:open-link-in-new-leaf";
            if let Some(l) = editing::link_at(&parsed, sel.0) {
                ws.actions.push(Action::OpenLink { linktext: format!("{}{}", l.path, l.subpath), source: path.to_string(), new_tab });
            } else if let Some(u) = editing::url_at(t, sel.0) {
                ws.actions.push(Action::OpenExternal(u));
            }
            None
        }
        "editor:open-search" => {
            let q = if sel.0 != sel.1 { t[sel.0..sel.1].to_string() } else { String::new() };
            let f = ws.editor.find.get_or_insert_with(Default::default);
            if !q.is_empty() {
                f.query = q;
            }
            f.focus = true;
            None
        }
        "editor:open-search-replace" => {
            let f = ws.editor.find.get_or_insert_with(Default::default);
            f.replace.get_or_insert_with(String::new);
            f.focus = true;
            None
        }
        "insert-current-date" | "insert-current-time" => {
            let s = ws.plugin_settings_str("templates.json", if cmd == "insert-current-date" { "dateFormat" } else { "timeFormat" });
            let fmtstr = s.unwrap_or_else(|| if cmd == "insert-current-date" { "YYYY-MM-DD".into() } else { "HH:mm".into() });
            let v = super::format_moment(&jiff::ZonedDateTime::now(), &fmtstr);
            let out = format!("{}{}{}", &t[..sel.0], v, &t[sel.1..]);
            let c = sel.0 + v.len();
            Some((out, (c, c)))
        }
        "insert-unique-link" => {
            let sel_text = t[sel.0..sel.1].to_string();
            let id = ws.unique_name(&sel_text)?;
            let out = format!("{}[[{id}]]{}", &t[..sel.0], &t[sel.1..]);
            let a = sel.0 + 2;
            Some((out, if sel.0 == sel.1 { (a + id.len(), a + id.len()) } else { (a, a + id.len()) }))
        }
        "editor:add-cursor-above" | "editor:add-cursor-below" => {
            let mut all: Vec<usize> = ws.editor.extra.iter().map(|s| s.1).collect();
            all.push(sel.0);
            let above = cmd == "editor:add-cursor-above";
            let from = if above { all.iter().min() } else { all.iter().max() }.copied().unwrap_or(sel.0);
            if let Some(n) = editing::vertical(t, from, if above { -1 } else { 1 })
                && !all.contains(&n)
            {
                ws.editor.extra.push((n, n));
            }
            None
        }
        "editor:toggle-fold" | "editor:fold-all" | "editor:unfold-all" | "editor:fold-more" | "editor:fold-less" | "editor:toggle-fold-properties" => {
            let fc = match cmd {
                "editor:toggle-fold" => editing::FoldCmd::Toggle,
                "editor:fold-all" => editing::FoldCmd::All,
                "editor:unfold-all" => editing::FoldCmd::None,
                "editor:fold-more" => editing::FoldCmd::More,
                "editor:fold-less" => editing::FoldCmd::Less,
                _ => editing::FoldCmd::Properties,
            };
            let regions = fold_regions(ws, t);
            let f = ws.editor.folds.entry(path.to_string()).or_default();
            editing::fold_command(fc, &regions, f, t, sel.0);
            // Keep the cursor on a visible line.
            let hidden = editing::hidden_ranges(&regions, f);
            hidden.iter().find(|r| r.start < sel.0 && sel.0 <= r.end).map(|r| (t.to_string(), (r.start, r.start)))
        }
        c if c.starts_with("editor:table-") => {
            use editing::{ColAlign, TableOp};
            let op = match c {
                "editor:table-row-after" => TableOp::RowAfter,
                "editor:table-row-before" => TableOp::RowBefore,
                "editor:table-row-copy" => TableOp::RowCopy,
                "editor:table-row-delete" => TableOp::RowDelete,
                "editor:table-row-up" => TableOp::RowUp,
                "editor:table-row-down" => TableOp::RowDown,
                "editor:table-col-after" => TableOp::ColAfter,
                "editor:table-col-before" => TableOp::ColBefore,
                "editor:table-col-copy" => TableOp::ColCopy,
                "editor:table-col-delete" => TableOp::ColDelete,
                "editor:table-col-left" => TableOp::ColLeft,
                "editor:table-col-right" => TableOp::ColRight,
                "editor:table-col-align-left" => TableOp::Align(ColAlign::Left),
                "editor:table-col-align-center" => TableOp::Align(ColAlign::Center),
                "editor:table-sort-asc" => TableOp::Sort(false),
                "editor:table-sort-desc" => TableOp::Sort(true),
                _ => TableOp::Align(ColAlign::Right),
            };
            editing::table_op(t, sel, op)
        }
        "editor:set-heading" => Some(editing::set_heading(t, sel, None)),
        "editor:toggle-bullet-list" => Some(editing::toggle_lines(t, sel, editing::LineKind::Bullet)),
        "editor:toggle-numbered-list" => Some(editing::toggle_lines(t, sel, editing::LineKind::Numbered)),
        "editor:toggle-blockquote" => Some(editing::toggle_lines(t, sel, editing::LineKind::Quote)),
        "editor:cycle-list-checklist" => Some(editing::cycle_list_checklist(t, sel)),
        "editor:indent-list" | "editor:unindent-list" => {
            let unit = if ws.config.app.bool("useTab") { "\t".to_string() } else { " ".repeat(ws.config.app.num("tabSize").clamp(1.0, 8.0) as usize) };
            Some(editing::indent_lines(t, sel, &unit, cmd == "editor:unindent-list"))
        }
        "editor:swap-line-up" => Some(editing::swap_lines(t, sel, true)),
        "editor:swap-line-down" => Some(editing::swap_lines(t, sel, false)),
        "editor:toggle-inline-math" => Some(editing::toggle_wrap(t, sel, "$")),
        "editor:clear-formatting" => Some(editing::clear_formatting(t, sel)),
        "editor:insert-codeblock" => Some(editing::insert_block(t, sel, "```", "```", "")),
        "editor:insert-mathblock" => Some(editing::insert_block(t, sel, "$$", "$$", "")),
        "editor:insert-callout" => Some(editing::insert_block(t, sel, "> [!note]", "", "> ")),
        "bases:insert" => Some(editing::insert_block(t, sel, "```base\nviews:\n  - type: table\n    name: Table", "```", "")),
        "editor:insert-horizontal-rule" => Some(editing::insert_rule(t, sel)),
        "editor:insert-table" => Some(editing::insert_table(t, sel)),
        "editor:insert-footnote" => Some(editing::insert_footnote(t, sel)),
        "editor:insert-tag" => {
            let out = format!("{}#{}", &t[..sel.0], &t[sel.1..]);
            Some((out, (sel.0 + 1, sel.0 + 1)))
        }
        "markdown:add-alias" => {
            let (o, c) = editing::add_alias(t);
            Some((o, (c, c)))
        }
        "markdown:clear-metadata-properties" => {
            let o = editing::clear_properties(t);
            let shift = t.len() - o.len();
            let c = sel.0.saturating_sub(shift).min(o.len());
            Some((o, (c, c)))
        }
        "editor:attach-file" => {
            let files = rfd::FileDialog::new().set_title("Insert attachment").pick_files().unwrap_or_default();
            let mut parts = vec![];
            for f in files {
                let name = f.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "Attachment".into());
                let target = match ws.vault.rel(&f) {
                    Some(rel) if ws.vault.is_file(&rel) => Ok(rel),
                    _ => std::fs::read(&f).map_err(|e| e.to_string()).and_then(|b| ws.save_attachment(&name, &b, Some(path)).map_err(|e| e.to_string())),
                };
                match target {
                    Ok(t) => parts.push(ws.attachment_link(&t, path)),
                    Err(e) => ws.notice(format!("Could not attach {name}: {e}")),
                }
            }
            if parts.is_empty() {
                return None;
            }
            let ins = parts.join("\n");
            let out = format!("{}{ins}{}", &t[..sel.0], &t[sel.1..]);
            let c = sel.0 + ins.len();
            Some((out, (c, c)))
        }
        "bookmarks:bookmark-current-heading" => {
            match editing::heading_at(t, sel.0) {
                Some(h) => ws.bookmark_dialog(europium::bookmarks::file_item(path, Some(&format!("#{h}")))),
                None => ws.notice("There is no heading above the cursor."),
            }
            None
        }
        "bookmarks:bookmark-current-section" => {
            let fresh: String = {
                let n = europium::bookmarks::now_ms();
                (0..6).map(|i| char::from_digit(((n >> (i * 5)) % 36) as u32, 36).unwrap_or('a')).collect()
            };
            let (o, id) = editing::ensure_block_id(t, sel.0, &fresh);
            ws.bookmark_dialog(europium::bookmarks::file_item(path, Some(&format!("#^{id}"))));
            if o != t { Some((o, sel)) } else { None }
        }
        c if c.starts_with("editor:set-heading-") => {
            let n: usize = c.rsplit('-').next().and_then(|x| x.parse().ok()).unwrap_or(0);
            let ls = t[..sel.0].rfind('\n').map(|i| i + 1).unwrap_or(0);
            let le = t[sel.0..].find('\n').map(|i| sel.0 + i).unwrap_or(t.len());
            let line = &t[ls..le];
            let stripped = line.trim_start_matches('#').trim_start();
            let prefix = if n == 0 { String::new() } else { format!("{} ", "#".repeat(n)) };
            let out = format!("{}{prefix}{stripped}{}", &t[..ls], &t[le..]);
            let c = ls + prefix.len() + stripped.len();
            Some((out, (c, c)))
        }
        "__insert_template" => {
            let ins = ws.pending_template.take().unwrap_or_default();
            let out = format!("{}{}{}", &t[..sel.0], ins, &t[sel.1..]);
            let c = sel.0 + ins.len();
            Some((out, (c, c)))
        }
        _ => None,
    }
}

impl Workspace {
    pub fn plugin_settings_str(&self, file: &str, key: &str) -> Option<String> {
        std::fs::read_to_string(self.vault.config_dir().join(file))
            .ok()
            .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
            .and_then(|v| v[key].as_str().map(str::to_string))
            .filter(|s| !s.is_empty())
    }
}

// ---- syntax styling ---------------------------------------------------

struct Styler<'a> {
    job: LayoutJob,
    p: &'a Palette,
    base: f32,
    bold: FontFamily,
    /// Live Preview marks.
    marks: Vec<live::Mark>,
    /// Whether a link leads nowhere.
    missing: &'a dyn Fn(&str) -> bool,
}

impl Styler<'_> {
    fn mark(&mut self, kind: live::Kind, range: std::ops::Range<usize>, el: std::ops::Range<usize>) {
        if range.start < range.end {
            self.marks.push(live::Mark { kind, range, el });
        }
    }
    fn fmt(&self, size: f32, color: Color32) -> TextFormat {
        TextFormat { font_id: FontId::new(size, FontFamily::Name("text".into())), color, ..Default::default() }
    }
    /// Code, its lines set in from the edge of their background.
    fn push_code(&mut self, s: &str, f: TextFormat) {
        for part in s.split_inclusive('\n') {
            let start = self.job.text.is_empty() || self.job.text.ends_with('\n');
            self.job.append(part, if start { 16.0 } else { 0.0 }, f.clone());
        }
    }
    fn push(&mut self, s: &str, f: TextFormat) {
        if !s.is_empty() {
            self.job.append(s, 0.0, f);
        }
    }
}

/// Build the styled layout for the source editor.
#[cfg(test)]
pub fn highlight(text: &str, p: &Palette, base: f32, bold: FontFamily) -> LayoutJob {
    highlight_marked(text, p, base, bold, &|_| false).0
}

/// The styled layout and the Live Preview marks.
pub fn highlight_marked(text: &str, p: &Palette, base: f32, bold: FontFamily, missing: &dyn Fn(&str) -> bool) -> (LayoutJob, Vec<live::Mark>) {
    use live::Kind;
    let mut st = Styler { job: LayoutJob::default(), p, base, bold, marks: vec![], missing };
    let fm_end = links::frontmatter_range(text).map(|r| r.end).unwrap_or(0);
    let mut fence: Option<(char, usize)> = None;
    // The open fence's language and where its body starts.
    let mut body: Option<(String, usize)> = None;
    // The open fence's own line.
    let mut open_line = 0..0;
    let flush = |st: &mut Styler, lang: &str, code: &str| {
        let mut f = TextFormat { font_id: theme::mono(base), color: p.text_normal, background: p.code_bg, ..Default::default() };
        let mut at = 0;
        // (Markdown stays plain here.)
        let lang = if europium::highlight::is_markdown(lang) { "" } else { lang };
        for (r, k) in europium::highlight::highlight(lang, code) {
            f.color = p.text_normal;
            st.push_code(&code[at..r.start], f.clone());
            f.color = theme::code_color(p, k);
            st.push_code(&code[r.clone()], f.clone());
            at = r.end;
        }
        f.color = p.text_normal;
        st.push_code(&code[at..], f);
    };
    let mut pre = false;
    let mut pos = 0;
    for line in text.split_inclusive('\n') {
        let start = pos;
        pos += line.len();
        let line_end = start + line.trim_end_matches('\n').trim_end_matches('\r').len();
        let mono = TextFormat { font_id: theme::mono(base), color: p.text_muted, ..Default::default() };
        if start < fm_end {
            let mut f = mono.clone();
            f.color = p.text_faint;
            st.push(line, f);
            continue;
        }
        let trimmed = line.trim_start();
        // Preformatted HTML is code, fences in it too.
        if fence.is_none() && (pre || trimmed.to_ascii_lowercase().starts_with("<pre")) {
            pre = !line.to_ascii_lowercase().contains("</pre");
            st.push(line, TextFormat { color: p.text_normal, ..mono.clone() });
            continue;
        }
        let fence_char = trimmed.chars().next().filter(|c| *c == '`' || *c == '~');
        if let Some(c) = fence_char {
            let n = trimmed.chars().take_while(|x| *x == c).count();
            if n >= 3 {
                let closes = matches!(fence, Some((fc, fnn)) if fc == c && n >= fnn && trimmed[n..].trim().is_empty());
                match fence {
                    None => {
                        fence = Some((c, n));
                        open_line = start..pos;
                        body = Some((trimmed[n..].split_whitespace().next().unwrap_or("").to_string(), pos));
                    }
                    Some(_) if closes => {
                        fence = None;
                        let el = open_line.start..line_end;
                        st.mark(Kind::Fence, open_line.clone(), el.clone());
                        st.mark(Kind::Fence, start..line_end, el);
                        st.mark(Kind::Code, open_line.start..line_end, 0..0);
                        if body.as_ref().is_some_and(|(l, _)| l.eq_ignore_ascii_case("base")) {
                            st.mark(Kind::Block, open_line.start..line_end, open_line.start..line_end);
                        }
                        if let Some((lang, b)) = body.take() {
                            flush(&mut st, &lang, &text[b..start]);
                        }
                    }
                    _ => {}
                }
                if fence.is_some() && !closes && body.as_ref().is_some_and(|(_, b)| *b != pos) {
                    // A shorter fence inside a block is body text.
                    continue;
                }
                let mut f = mono.clone();
                f.color = p.text_faint;
                f.background = p.code_bg;
                st.push_code(line, f);
                continue;
            }
        }
        if fence.is_some() {
            continue;
        }
        let hashes = line.chars().take_while(|c| *c == '#').count();
        if (1..=6).contains(&hashes) && line[hashes..].starts_with([' ', '\t', '\n']) || (1..=6).contains(&hashes) && line.len() == hashes {
            let size = base * theme::HEADING_SCALE[hashes - 1];
            if line[hashes..].starts_with([' ', '\t']) {
                st.mark(Kind::Hide, start..start + hashes + 1, start..line_end);
            }
            let mut marker = st.fmt(size, p.text_faint);
            marker.font_id.family = st.bold.clone();
            st.push(&line[..hashes], marker);
            let mut f = st.fmt(size, p.text_normal);
            f.font_id.family = st.bold.clone();
            inline(&mut st, &line[hashes..], f);
            continue;
        }
        // Block prefixes: quotes, list markers, tasks.
        let mut rest = line;
        let indent = rest.len() - rest.trim_start_matches([' ', '\t']).len();
        st.push(&rest[..indent], st.fmt(base, p.text_normal));
        rest = &rest[indent..];
        let mut at = start + indent;
        while let Some(r) = rest.strip_prefix("> ").or_else(|| rest.strip_prefix('>').filter(|r| r.is_empty() || r.starts_with('\n'))) {
            let n = rest.len() - r.len();
            st.mark(Kind::Quote, at..at + n, start..line_end);
            st.push(&rest[..n], st.fmt(base, p.text_accent));
            at += n;
            rest = r;
        }
        let list_marker = ["- ", "* ", "+ "].iter().find(|m| rest.starts_with(**m)).map(|m| m.len()).or_else(|| {
            let d = rest.chars().take_while(char::is_ascii_digit).count();
            (d > 0 && (rest[d..].starts_with(". ") || rest[d..].starts_with(") "))).then_some(d + 2)
        });
        // Any one character in the box makes a task; only a space is undone.
        let task = list_marker.and_then(|n| {
            let mut c = rest[n..].strip_prefix('[')?.chars();
            let mark = c.next().filter(|m| *m != '\n')?;
            c.as_str().starts_with("] ").then_some((n, mark))
        });
        let list_marker = task.map_or(list_marker, |(n, m)| Some(n + m.len_utf8() + 3));
        if let Some(n) = list_marker {
            if let Some((k, m)) = task {
                let end = at + n - 1;
                // A number stays.
                if k == 2 && !rest.starts_with(|c: char| c.is_ascii_digit()) {
                    st.mark(Kind::Hide, at..at + k, at..end);
                }
                st.mark(Kind::Task(m != ' '), at + k..end, at..end);
                if matches!(m, 'x' | 'X') {
                    st.mark(Kind::Done, at + n..line_end.max(at + n), 0..0);
                }
            } else if n == 2 && !rest.starts_with(|c: char| c.is_ascii_digit()) {
                st.mark(Kind::Bullet, at..at + 1, at..at + 1);
            }
            st.push(&rest[..n], st.fmt(base, p.text_faint));
            rest = &rest[n..];
        }
        if rest.trim() == "---" || rest.trim() == "***" || rest.trim() == "___" {
            st.mark(Kind::Rule, at..line_end, start..line_end);
            st.push(rest, st.fmt(base, p.text_faint));
            continue;
        }
        let f = st.fmt(base, p.text_normal);
        inline(&mut st, rest, f);
    }
    // An unclosed fence runs to the end of the note.
    if let Some((lang, b)) = body {
        flush(&mut st, &lang, &text[b..]);
    }
    let fm = links::frontmatter_range(text);
    st.marks.extend(live::blocks(text, fm.as_ref()));
    (st.job, st.marks)
}

fn find_close(s: &str, from: usize, m: &str) -> Option<usize> {
    let line_end = s[from..].find('\n').map(|i| from + i).unwrap_or(s.len());
    s[from..line_end].find(m).map(|i| from + i).filter(|i| *i > from)
}

fn inline(st: &mut Styler, s: &str, base_fmt: TextFormat) {
    use live::Kind::Hide;
    let p = st.p;
    // Where `s` starts in the note.
    let off = st.job.text.len();
    let faint = TextFormat { color: p.text_faint, ..base_fmt.clone() };
    let accent = TextFormat { color: p.text_accent, ..base_fmt.clone() };
    let mut plain_start = 0;
    let mut i = 0;
    let b = s.as_bytes();
    macro_rules! flush {
        () => {
            if plain_start < i {
                st.push(&s[plain_start..i], base_fmt.clone());
            }
        };
    }
    while i < s.len() {
        if !s.is_char_boundary(i) {
            i += 1;
            continue;
        }
        let rest = &s[i..];
        // Inline code
        if rest.starts_with('`')
            && let Some(e) = find_close(s, i + 1, "`")
        {
            flush!();
            let f = TextFormat { font_id: theme::mono(st.base), color: p.text_normal, background: p.code_bg, ..Default::default() };
            st.push(&s[i..e + 1], f);
            st.mark(Hide, off + i..off + i + 1, off + i..off + e + 1);
            st.mark(Hide, off + e..off + e + 1, off + i..off + e + 1);
            i = e + 1;
            plain_start = i;
            continue;
        }
        // Comments
        if rest.starts_with("%%") {
            let e = find_close(s, i + 2, "%%").map(|e| e + 2).unwrap_or(s.len());
            flush!();
            st.push(&s[i..e], faint.clone());
            i = e;
            plain_start = i;
            continue;
        }
        // Footnotes
        if rest.starts_with("[^")
            && let Some(e) = find_close(s, i + 2, "]")
            && !s[i..e].contains(char::is_whitespace)
        {
            flush!();
            let small = |c: Color32| TextFormat { font_id: FontId::new(base_fmt.font_id.size * 0.75, base_fmt.font_id.family.clone()), color: c, valign: egui::Align::TOP, ..base_fmt.clone() };
            st.push("[^", small(p.text_faint));
            st.push(&s[i + 2..e], small(p.text_accent));
            st.push("]", small(p.text_faint));
            i = e + 1;
            plain_start = i;
            continue;
        }
        // Wikilinks and embeds
        let wl = if rest.starts_with("![[") {
            Some(3)
        } else if rest.starts_with("[[") {
            Some(2)
        } else {
            None
        };
        if let Some(open) = wl
            && let Some(e) = find_close(s, i + open, "]]")
        {
            flush!();
            st.push(&s[i..i + open], faint.clone());
            let inner = &s[i + open..e];
            if open == 2 {
                let el = off + i..off + e + 2;
                st.mark(Hide, off + i..off + i + 2, el.clone());
                if let Some(bar) = inner.find('|') {
                    st.mark(Hide, off + i + 2..off + i + 2 + bar + 1, el.clone());
                }
                st.mark(Hide, off + e..off + e + 2, el);
            } else {
                st.mark(live::Kind::Embed, off + i..off + e + 2, off + i..off + e + 2);
            }
            let to = inner.split('|').next().unwrap_or("").trim_end_matches('\\');
            let accent = match (st.missing)(links::split_subpath(to).0.trim()) {
                true => TextFormat { color: p.unresolved, ..accent.clone() },
                false => accent.clone(),
            };
            match inner.find('|') {
                Some(bar) => {
                    st.push(&inner[..=bar], faint.clone());
                    let mut f = accent.clone();
                    f.underline = Stroke::new(1.0, f.color);
                    st.push(&inner[bar + 1..], f);
                }
                None => {
                    let mut f = accent.clone();
                    f.underline = Stroke::new(1.0, f.color);
                    st.push(inner, f);
                }
            }
            st.push("]]", faint.clone());
            i = e + 2;
            plain_start = i;
            continue;
        }
        // Markdown links [text](url)
        if rest.starts_with('[') || rest.starts_with("![") {
            let o = if rest.starts_with('!') { 2 } else { 1 };
            if let Some(close) = find_close(s, i + o, "](")
                && let Some(end) = find_close(s, close + 2, ")")
            {
                flush!();
                st.push(&s[i..i + o], faint.clone());
                let mut f = accent.clone();
                f.underline = Stroke::new(1.0, p.text_accent);
                st.push(&s[i + o..close], f);
                st.push(&s[close..end + 1], faint.clone());
                if o == 1 {
                    let el = off + i..off + end + 1;
                    st.mark(Hide, off + i..off + i + 1, el.clone());
                    // Links out of the vault are marked.
                    let out = links::is_external_url(&s[close + 2..end]) || s[close + 2..end].contains("://");
                    let from = if out { close + 1 } else { close };
                    if out {
                        st.mark(live::Kind::Out, off + close..off + close + 1, el.clone());
                    }
                    st.mark(Hide, off + from..off + end + 1, el);
                } else {
                    st.mark(live::Kind::Embed, off + i..off + end + 1, off + i..off + end + 1);
                }
                i = end + 1;
                plain_start = i;
                continue;
            }
        }
        // Emphasis-like pairs
        let pairs: [(&str, u8); 6] = [("**", 1), ("__", 1), ("==", 2), ("~~", 3), ("*", 4), ("_", 4)];
        let mut matched = false;
        for (m, kind) in pairs {
            if !rest.starts_with(m) {
                continue;
            }
            if m == "_" && i > 0 && (b[i - 1] as char).is_alphanumeric() {
                continue;
            }
            let after = &s[i + m.len()..];
            if after.starts_with(' ') || after.starts_with('\n') || after.is_empty() {
                continue;
            }
            if let Some(e) = find_close(s, i + m.len(), m) {
                if s[..e].ends_with(' ') {
                    continue;
                }
                flush!();
                st.push(m, faint.clone());
                let mut f = base_fmt.clone();
                match kind {
                    1 => f.font_id.family = st.bold.clone(),
                    2 => f.background = p.highlight,
                    3 => f.strikethrough = Stroke::new(1.0, p.text_muted),
                    _ => f.italics = true,
                }
                st.push(&s[i + m.len()..e], f);
                st.push(m, faint.clone());
                let el = off + i..off + e + m.len();
                st.mark(Hide, off + i..off + i + m.len(), el.clone());
                st.mark(Hide, off + e..off + e + m.len(), el);
                i = e + m.len();
                plain_start = i;
                matched = true;
                break;
            }
        }
        if matched {
            continue;
        }
        // Tags
        if rest.starts_with('#') && (i == 0 || s[..i].ends_with(char::is_whitespace)) {
            let len: usize = rest[1..].chars().take_while(|c| links::is_tag_char(*c)).map(char::len_utf8).sum();
            if len > 0 && rest[1..1 + len].chars().any(|c| !c.is_ascii_digit()) {
                flush!();
                let f = TextFormat { background: p.tag_bg, ..accent.clone() };
                st.push(&s[i..i + 1 + len], f);
                i += 1 + len;
                plain_start = i;
                continue;
            }
        }
        // Bare URLs
        if let len @ 1.. = editing::url_len(rest)
            && !s[..i].ends_with(char::is_alphanumeric)
        {
            flush!();
            // `<https://…>`
            if s[..i].ends_with('<') && rest[len..].starts_with('>') {
                let el = off + i - 1..off + i + len + 1;
                st.mark(Hide, off + i - 1..off + i, el.clone());
                st.mark(Hide, off + i + len..off + i + len + 1, el);
            }
            let mut f = accent.clone();
            f.underline = Stroke::new(1.0, p.text_accent);
            st.push(&s[i..i + len], f);
            i += len;
            plain_start = i;
            continue;
        }
        i += rest.chars().next().map(char::len_utf8).unwrap_or(1);
    }
    flush!();
}

/// PNG bytes for a pasted image (egui keeps premultiplied colors).
fn encode_png(img: &egui::ColorImage) -> Option<Vec<u8>> {
    let [w, h] = img.resolution();
    let mut rgba = Vec::with_capacity(w * h * 4);
    for c in img.pixels() {
        rgba.extend_from_slice(&c.to_srgba_unmultiplied());
    }
    let buf = image::RgbaImage::from_raw(w as u32, h as u32, rgba)?;
    let mut out = std::io::Cursor::new(Vec::new());
    buf.write_to(&mut out, image::ImageFormat::Png).ok()?;
    Some(out.into_inner())
}

/// A press of Backspace or Delete next to a character of several parts (👩‍🚀)
/// becomes as many presses.
fn whole_chars(ctx: &egui::Context, text: &str, (a, b): (usize, usize)) {
    if a != b || !text.is_char_boundary(a) {
        return;
    }
    let parts = |r: std::ops::Range<usize>| text[r].chars().count();
    let before = parts(editing::prev_char(text, a)..a);
    let after = parts(a..editing::next_char(text, a));
    if before < 2 && after < 2 {
        return;
    }
    ctx.input_mut(|i| {
        let mut events = vec![];
        for e in i.events.drain(..) {
            let n = match &e {
                egui::Event::Key { key, pressed: true, modifiers, .. } if !modifiers.ctrl && !modifiers.alt && !modifiers.command => match key {
                    Key::Backspace => before,
                    Key::Delete => after,
                    _ => 1,
                },
                _ => 1,
            };
            events.extend(std::iter::repeat_n(e, n.max(1)));
        }
        i.events = events;
    });
}

/// Move the cursor out of the middle of such a character.
fn keep_chars_whole(ctx: &egui::Context, id: Id, text: &str, r: CCursorRange) {
    let back = ctx.input(|i| i.key_pressed(Key::ArrowLeft));
    let out = |c: CCursor| {
        let around = editing::char_around(text, char_to_byte(text, c.index.0))?;
        Some(CCursor::new(byte_to_char(text, if back { around.start } else { around.end })))
    };
    let (p, s) = (out(r.primary), out(r.secondary));
    if (p.is_some() || s.is_some())
        && let Some(mut st) = TextEditState::load(ctx, id)
    {
        st.cursor.set_char_range(Some(CCursorRange::two(s.unwrap_or(r.secondary), p.unwrap_or(r.primary))));
        st.store(ctx, id);
        ctx.request_repaint();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text_of(job: &LayoutJob) -> String {
        job.text.clone()
    }

    #[test]
    fn highlight_preserves_text_exactly() {
        let samples = [
            "",
            "plain",
            "# H1\n## *x*\n",
            "---\na: 1\n---\nbody **b** _i_ ==h== ~~s~~ `c` [[L|a]] ![[E]] [t](u) #tag https://x.y %%c%%\n",
            "```rust\nlet a = 1;\n```\n- [ ] task\n> quote\n1. one\n",
            "unclosed **bold and [[link\n*",
            "日本語 #タグ é",
            "~~~py\n```\nx = 'a'\n~~~\nafter",
            "```js\nlet unclosed = 1;\n",
        ];
        for s in samples {
            let j = highlight(s, &Palette::dark(), 16.0, FontFamily::Proportional);
            assert_eq!(text_of(&j), s, "text changed for {s:?}");
        }
        // Fence bodies take the code colours.
        let p = Palette::dark();
        let j = highlight("```rust\nfn f() {}\n```\n", &p, 16.0, FontFamily::Proportional);
        let fn_sec = j.sections.iter().find(|s| &j.text[s.byte_range.start.0..s.byte_range.end.0] == "fn").expect("fn section");
        assert_eq!(fn_sec.format.color, theme::code_color(&p, europium::highlight::Kind::Keyword));
    }
}
