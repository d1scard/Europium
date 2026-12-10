//! Note composer: "Merge current file with another file...", "Extract
//! current selection..." and "Extract this heading..." (`note-composer.json`:
//! `template`, `replacementText`, `askBeforeMerging`).

use super::{Workspace, apply_template_vars, modals};
use europium::{composer, index, links, paths, refactor};
use std::collections::HashMap;
use std::ops::Range;

/// Where moved text goes: an existing note, or one to create from a name.
#[derive(Clone, Debug)]
pub enum Target {
    File(String),
    New(String),
}

impl Workspace {
    fn composer_opt(&self, key: &str) -> serde_json::Value {
        self.plugin_settings("note-composer.json")[key].clone()
    }

    pub fn ask_before_merging(&self) -> bool {
        self.composer_opt("askBeforeMerging").as_bool().unwrap_or(true)
    }

    /// Apply the composer template, if one is set.
    fn composer_template(&mut self, content: &str, from: &str, new: &str) -> String {
        let Some(t) = self.composer_opt("template").as_str().map(str::to_string).filter(|t| !t.trim().is_empty()) else {
            return content.to_string();
        };
        let mut path = paths::normalize(&t);
        if !paths::is_markdown(&path) {
            path.push_str(".md");
        }
        let Ok(tpl) = self.vault.read(&path) else {
            self.notice(format!("The template “{path}” is missing."));
            return content.to_string();
        };
        if tpl.is_empty() {
            return content.to_string();
        }
        let now = jiff::ZonedDateTime::now();
        composer::apply_template(&tpl, content, from, new, |s| apply_template_vars(s, new, &now))
    }

    /// Create a note for a typed name or link text, next to `source`.
    fn create_for(&mut self, linktext: &str, source: &str) -> Option<String> {
        let name = linktext.trim().trim_end_matches(".md");
        if let Err(m) = paths::validate_name(paths::basename(name)) {
            self.notice(m);
            return None;
        }
        let parent = if name.contains('/') {
            paths::normalize(paths::dirname(name))
        } else {
            self.vault.new_file_parent(&self.config.app.str("newFileLocation"), &self.config.app.str("newFileFolderPath"), Some(source))
        };
        if !parent.is_empty() && !self.vault.is_folder(&parent) {
            let _ = self.vault.create_folder(&parent);
        }
        match self.vault.create_note(&parent, paths::basename(name), "") {
            Ok(p) => {
                self.index.sync(&self.vault);
                Some(p)
            }
            Err(e) => {
                self.notice(format!("Could not create note: {e}"));
                None
            }
        }
    }

    fn resolve_target(&mut self, t: Target, source: &str) -> Option<String> {
        match t {
            Target::File(p) => Some(p),
            Target::New(name) => match index::first_linkpath_dest(&self.vault, name.trim(), source) {
                Some(p) if paths::is_markdown(&p) => Some(p),
                _ => self.create_for(&name, source),
            },
        }
    }

    /// Put `add` into `dest` (saving it) at the end or the start.
    fn insert_into_file(&mut self, dest: &str, add: &str, prepend: bool) -> bool {
        let Some(b) = self.buffer(dest) else { return false };
        let t = composer::insert_into(&b.text, add, prepend);
        b.set_text(t);
        self.save(dest);
        true
    }

    /// Merge `from` into `into` and delete `from`; links to it now point
    /// at `into`.
    pub fn merge_file(&mut self, from: &str, into: Target, prepend: bool) {
        let Some(into) = self.resolve_target(into, from) else { return };
        if into == from {
            return;
        }
        self.save_all();
        let Ok(text) = self.vault.read(from) else { return };
        let add = self.composer_template(&text, paths::stem(from), paths::stem(&into));
        let snap = refactor::snapshot(&self.vault, &self.index);
        if !self.insert_into_file(&into, &add, prepend) {
            return;
        }
        self.delete(from);
        let map = HashMap::from([(from.to_string(), into.clone())]);
        let format = self.link_format();
        {
            let changed = refactor::update_links_after_rename(&mut self.vault, &snap, &map, format).changed;
            for p in changed {
                self.buffers.remove(&p);
            }
        }
        self.index.sync(&self.vault);
        self.open_path(&into, false, None);
    }

    /// Move `range` of `source` into another note, leaving a link, an embed
    /// or nothing behind (`replacementText`).
    pub fn extract_to(&mut self, source: &str, range: Range<usize>, target: Target, prepend: bool) {
        let Some(dest) = self.resolve_target(target, source) else { return };
        if dest == source {
            return;
        }
        let Some(text) = self.buffer(source).map(|b| b.text.clone()) else { return };
        if range.end > text.len() || !text.is_char_boundary(range.start) || !text.is_char_boundary(range.end) {
            return;
        }
        let md = self.config.app.bool("useMarkdownLinks");
        let link = index::make_link(&self.vault, &dest, source, "", None, self.link_format(), md);
        let replacement = match self.composer_opt("replacementText").as_str().unwrap_or("link") {
            "embed" => format!("!{link}"),
            "none" => String::new(),
            _ => link,
        };
        let e = composer::extract(&text, range, paths::stem(source), paths::stem(&dest), &replacement);
        let add = self.composer_template(&e.moved, paths::stem(source), paths::stem(&dest));
        if !self.insert_into_file(&dest, &add, prepend) {
            return;
        }
        if let Some(b) = self.buffer(source) {
            b.set_text(e.source);
        }
        self.save(source);
        self.index.sync(&self.vault);
    }

    /// "Extract this heading...": select the section and ask where it goes.
    pub fn extract_heading(&mut self, source: &str, text: &str, cursor: usize) -> Option<Range<usize>> {
        match composer::heading_section(text, cursor) {
            Some((heading, r)) => {
                self.modal = Some(modals::Modal::compose_extract(source, r.clone(), heading));
                Some(r)
            }
            None => {
                self.notice("Failed to find heading");
                None
            }
        }
    }

    /// "Extract current selection...": the new note is named after a
    /// heading on the selection's first line.
    pub fn extract_selection(&mut self, source: &str, text: &str, r: Range<usize>) {
        let first = text[r.clone()].lines().next().unwrap_or("");
        let name = composer::heading_of(first).map(|(_, h)| h.to_string()).unwrap_or_default();
        self.modal = Some(modals::Modal::compose_extract(source, r, name));
    }
}

/// Is the line at `pos` a heading? (for showing "Extract this heading...")
pub fn on_heading(text: &str, pos: usize) -> bool {
    let start = text[..pos.min(text.len())].rfind('\n').map_or(0, |i| i + 1);
    let line = text[start..].lines().next().unwrap_or("");
    composer::heading_of(line).is_some() && links::parse(text).headings.iter().any(|h| h.offset == start)
}
