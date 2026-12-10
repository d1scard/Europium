//! Headless end-to-end tests: the real app, driven with simulated input
//! through egui_kittest. `screenshots` also renders PNGs (via wgpu) into
//! `target/ui-shots/` for visual inspection.

use super::*;
use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use std::fs;

const WELCOME: &str = "---
tags: [intro, guide]
aliases: [Start here]
status: draft
---
# Welcome

This is a **sample** vault with *formatting*, ==highlights== and ~~strikes~~. See [[Projects/Alpha/Plan|the plan]] and [[Ideas#Later]].
A link to [[Missing note]] that doesn't exist, and a #tag/nested tag.

## Tasks
- [ ] Write the docs
- [x] Ship v1
1. First
2. Second

> [!note] Callout title
> Callout body with a [[Ideas]] link.

> A plain quote.

```rust
fn main() { println!(\"hi\"); }
```

| Col A | Col B |
|-------|-------|
| 1     | two   |

![[Ideas#Later]]

---
Footer text. %% hidden comment %%
";

struct Fixture {
    _dir: tempfile::TempDir,
    vault: PathBuf,
    global: PathBuf,
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let v = dir.path().join("sample-vault");
    let w = |rel: &str, body: &[u8]| {
        let p = v.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, body).unwrap();
    };
    w(".obsidian/app.json", br#"{"pluginOnlySetting": 42}"#);
    w(".obsidian/appearance.json", br#"{"theme":"obsidian"}"#);
    w(".obsidian/daily-notes.json", br#"{"folder":"Daily","format":"YYYY-MM-DD","template":"Templates/Daily"}"#);
    w(".obsidian/templates.json", br#"{"folder":"Templates"}"#);
    w(".obsidian/bookmarks.json", br#"{"items":[{"type":"file","path":"Welcome.md"},{"type":"search","query":"x"}]}"#);
    w("Welcome.md", WELCOME.as_bytes());
    w(
        "Ideas.md",
        b"# Ideas\nBack to [[Welcome]]. Mentions Welcome without linking.\n## Later\nThings for later: #someday\n- Learn more\n\n![[swatch.png|100]]\n",
    );
    w("Projects/Alpha/Plan.md", b"# Plan\nLinked from [[Welcome]]. Uses #project.\n");
    w("Templates/Daily.md", b"# {{title}}\nCreated {{date}}\n");
    w("Orphan.md", b"orphan note\n");
    let mut img = image::RgbImage::new(120, 40);
    for p in img.pixels_mut() {
        *p = image::Rgb([138, 92, 245]);
    }
    img.save(v.join("swatch.png")).unwrap();
    let vault = fs::canonicalize(&v).unwrap();
    let global = dir.path().join("config/europium.json");
    Fixture { _dir: dir, vault, global }
}

fn harness(f: &Fixture, start: Startup) -> Harness<'static, EuropiumApp> {
    let global = f.global.clone();
    Harness::builder().with_size(egui::vec2(1280.0, 800.0)).build_eframe(move |cc| {
        cc.egui_ctx.set_fonts(crate::ui::theme::fonts("", "", ""));
        EuropiumApp::with_global(cc, start, GlobalConfig::load_from(&global))
    })
}

fn open_file(f: &Fixture, rel: &str) -> Harness<'static, EuropiumApp> {
    let mut h = harness(f, Startup::File(f.vault.clone(), f.vault.join(rel)));
    h.run_steps(4);
    h
}

fn ws<'a>(h: &'a mut Harness<'static, EuropiumApp>) -> &'a mut Workspace {
    h.state_mut().ws.as_mut().expect("vault open")
}

fn command(h: &mut Harness<'static, EuropiumApp>, id: &'static str) {
    let ctx = h.ctx.clone();
    ws(h).run_command(id, &ctx);
    h.run_steps(3);
}

fn type_text(h: &mut Harness<'static, EuropiumApp>, s: &str) {
    for c in s.chars() {
        h.event(egui::Event::Text(c.to_string()));
        h.run_steps(1);
    }
}

fn read(f: &Fixture, rel: &str) -> String {
    fs::read_to_string(f.vault.join(rel)).unwrap()
}

/// Put the editor's cursor at the end of the note and focus it.
fn focus_editor_end(h: &mut Harness<'static, EuropiumApp>, path: &str) {
    let len = ws(h).buffer(path).unwrap().text.chars().count();
    let id = editor::editor_id(path);
    let ctx = h.ctx.clone();
    let mut st = egui::TextEdit::load_state(&ctx, id).unwrap_or_default();
    st.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(len))));
    st.store(&ctx, id);
    ctx.memory_mut(|m| m.request_focus(id));
    h.run_steps(2);
}

#[test]
fn opens_file_from_command_line() {
    let f = fixture();
    let mut h = open_file(&f, "Welcome.md");
    assert_eq!(ws(&mut h).active_file().as_deref(), Some("Welcome.md"));
    // The vault is remembered in the (temporary) vault list.
    let g = GlobalConfig::load_from(&f.global);
    assert_eq!(g.vaults.first().map(|v| v.path.clone()), Some(f.vault.clone()));
}

#[test]
fn quick_switcher_opens_and_creates() {
    let f = fixture();
    let mut h = open_file(&f, "Welcome.md");
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::O);
    h.run_steps(2);
    assert!(matches!(ws(&mut h).modal, Some(modals::Modal::Switcher { .. })));
    type_text(&mut h, "idea");
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
    assert!(ws(&mut h).modal.is_none());
    assert_eq!(ws(&mut h).active_file().as_deref(), Some("Ideas.md"));

    // Shift+Enter creates a note named after the query.
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::O);
    h.run_steps(2);
    type_text(&mut h, "Brand new");
    h.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::Enter);
    h.run_steps(3);
    assert!(f.vault.join("Brand new.md").is_file());
    assert_eq!(ws(&mut h).active_file().as_deref(), Some("Brand new.md"));
}

#[test]
fn new_note_names_untitled() {
    let f = fixture();
    let mut h = open_file(&f, "Welcome.md");
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::N);
    h.run_steps(3);
    h.key_press(egui::Key::Escape);
    h.run_steps(2);
    command(&mut h, "file-explorer:new-file");
    assert!(f.vault.join("Untitled.md").is_file());
    assert!(f.vault.join("Untitled 1.md").is_file());
    assert_eq!(ws(&mut h).active_file().as_deref(), Some("Untitled 1.md"));
}

#[test]
fn reading_view_tasks_and_links() {
    let f = fixture();
    let mut h = open_file(&f, "Welcome.md");
    command(&mut h, "markdown:toggle-preview");
    h.get_all_by_role(Role::CheckBox).next().expect("task checkbox").click();
    h.run_steps(3);
    assert!(read(&f, "Welcome.md").contains("- [x] Write the docs"));
    assert!(read(&f, "Welcome.md").contains("- [x] Ship v1"));

    // A link wrapped over two rows has a hit target per row.
    h.get_all_by_label("the plan").next().unwrap().click();
    h.run_steps(3);
    assert_eq!(ws(&mut h).active_file().as_deref(), Some("Projects/Alpha/Plan.md"));
    // Back navigation returns to the note in reading view.
    command(&mut h, "app:go-back");
    assert_eq!(ws(&mut h).active_file().as_deref(), Some("Welcome.md"));
}

#[test]
fn tag_click_searches_tag() {
    let f = fixture();
    let mut h = open_file(&f, "Welcome.md");
    command(&mut h, "markdown:toggle-preview");
    h.get_by_label("#tag/nested").click();
    h.run_steps(3);
    assert!(ws(&mut h).left_view == LeftView::Search);
    assert_eq!(ws(&mut h).search.query, "tag:#tag/nested");
    let found: Vec<String> = ws(&mut h).search.results.iter().map(|r| r.path.clone()).collect();
    assert_eq!(found, vec!["Welcome.md".to_string()]);
}

#[test]
fn unresolved_link_click_creates_note() {
    let f = fixture();
    let mut h = open_file(&f, "Welcome.md");
    command(&mut h, "markdown:toggle-preview");
    h.get_all_by_label("Missing note").next().unwrap().click();
    h.run_steps(3);
    assert!(f.vault.join("Missing note.md").is_file());
    assert_eq!(ws(&mut h).active_file().as_deref(), Some("Missing note.md"));
}

#[test]
fn typing_autopairs_saves_and_indexes() {
    let f = fixture();
    let mut h = open_file(&f, "Orphan.md");
    focus_editor_end(&mut h, "Orphan.md");
    type_text(&mut h, "See [[Ideas");
    // `[[` auto-pairs: the closing brackets are already there.
    assert!(ws(&mut h).buffer("Orphan.md").unwrap().text.ends_with("See [[Ideas]]"));
    // Typing the closing brackets steps over the auto-inserted ones.
    h.key_press(egui::Key::Escape);
    h.run_steps(1);
    type_text(&mut h, "]]");
    assert_eq!(ws(&mut h).buffer("Orphan.md").unwrap().text, "orphan note\nSee [[Ideas]]");
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::S);
    h.run_steps(3);
    assert_eq!(read(&f, "Orphan.md"), "orphan note\nSee [[Ideas]]");
    let back = { let w = ws(&mut h); w.index.backlinks(&w.vault, "Ideas.md") };
    assert!(back.iter().any(|(src, _)| src == "Orphan.md"), "{:?}", back.iter().map(|b| b.0.clone()).collect::<Vec<_>>());
}

#[test]
fn smart_list_continuation() {
    let f = fixture();
    let mut h = open_file(&f, "Orphan.md");
    focus_editor_end(&mut h, "Orphan.md");
    type_text(&mut h, "- [ ] one");
    h.key_press(egui::Key::Enter);
    h.run_steps(1);
    type_text(&mut h, "two");
    assert_eq!(ws(&mut h).buffer("Orphan.md").unwrap().text, "orphan note\n- [ ] one\n- [ ] two");
    // Enter on an empty item ends the list.
    h.key_press(egui::Key::Enter);
    h.run_steps(1);
    h.key_press(egui::Key::Enter);
    h.run_steps(1);
    assert_eq!(ws(&mut h).buffer("Orphan.md").unwrap().text, "orphan note\n- [ ] one\n- [ ] two\n");
}

#[test]
fn rename_asks_then_updates_links() {
    let f = fixture();
    let mut h = open_file(&f, "Ideas.md");
    ws(&mut h).rename("Ideas.md", "Thoughts.md", None);
    h.run_steps(2);
    assert!(matches!(ws(&mut h).modal, Some(modals::Modal::UpdateLinks { count: 3, .. })));
    h.get_by_label("Update").click();
    h.run_steps(3);
    assert!(f.vault.join("Thoughts.md").is_file());
    assert!(!f.vault.join("Ideas.md").exists());
    let w = read(&f, "Welcome.md");
    assert!(w.contains("[[Thoughts#Later]]") && w.contains("[[Thoughts]] link") && w.contains("![[Thoughts#Later]]"), "{w}");
    assert!(w.contains("[[Projects/Alpha/Plan|the plan]]"));
    assert_eq!(ws(&mut h).active_file().as_deref(), Some("Thoughts.md"));
}

#[test]
fn rename_without_updating() {
    let f = fixture();
    let mut h = open_file(&f, "Ideas.md");
    ws(&mut h).rename("Ideas.md", "Thoughts.md", None);
    h.run_steps(2);
    h.get_by_label("Don't update").click();
    h.run_steps(3);
    assert!(f.vault.join("Thoughts.md").is_file());
    assert_eq!(read(&f, "Welcome.md"), WELCOME);
}

#[test]
fn delete_with_confirmation_to_local_trash() {
    let f = fixture();
    let mut h = open_file(&f, "Orphan.md");
    ws(&mut h).config.app.set("trashOption", serde_json::json!("local")).unwrap();
    ws(&mut h).actions.push(Action::AskDelete("Orphan.md".into()));
    // The modal's first frame is an invisible sizing pass.
    h.run_steps(3);
    assert!(matches!(ws(&mut h).modal, Some(modals::Modal::ConfirmDelete { .. })));
    h.get_by_label("Delete").click();
    h.run_steps(3);
    assert!(!f.vault.join("Orphan.md").exists());
    assert!(f.vault.join(".trash/Orphan.md").is_file());
    assert_eq!(ws(&mut h).active_file(), None);
}

#[test]
fn settings_preserve_unknown_keys_and_session_is_separate() {
    let f = fixture();
    {
        let mut h = open_file(&f, "Welcome.md");
        ws(&mut h).config.app.set("readableLineLength", serde_json::json!(false)).unwrap();
        eframe::App::on_exit(h.state_mut());
    }
    let app: serde_json::Value = serde_json::from_str(&read(&f, ".obsidian/app.json")).unwrap();
    assert_eq!(app["pluginOnlySetting"], 42);
    assert_eq!(app["readableLineLength"], false);
    assert!(f.vault.join(".obsidian/europium-workspace.json").is_file());
    assert!(!f.vault.join(".obsidian/workspace.json").exists());
    // Bookmarks keep items Europium does not manage.
    let bm = read(&f, ".obsidian/bookmarks.json");
    assert!(bm.contains("\"search\""), "{bm}");

    // The session (open tabs) is restored when the vault is reopened.
    let mut h = harness(&f, Startup::Vault(f.vault.clone()));
    h.run_steps(4);
    assert_eq!(ws(&mut h).active_file().as_deref(), Some("Welcome.md"));
}

#[test]
fn uri_opens_file_in_known_vault() {
    let f = fixture();
    {
        let mut g = GlobalConfig::load_from(&f.global);
        g.touch(&f.vault);
        g.save().unwrap();
    }
    let req = europium::uri::parse("obsidian://open?vault=sample-vault&file=Projects%2FAlpha%2FPlan").unwrap();
    let mut h = harness(&f, Startup::Uri(req));
    h.run_steps(4);
    assert_eq!(ws(&mut h).active_file().as_deref(), Some("Projects/Alpha/Plan.md"));
}

#[test]
fn daily_note_uses_template() {
    let f = fixture();
    let mut h = open_file(&f, "Welcome.md");
    // Without its folder there's only a notice.
    command(&mut h, "daily-notes");
    assert_eq!(ws(&mut h).active_file().as_deref(), Some("Welcome.md"));
    ws(&mut h).vault.create_folder("Daily").unwrap();
    command(&mut h, "daily-notes");
    let today = format_moment(&jiff::ZonedDateTime::now(), "YYYY-MM-DD");
    let rel = format!("Daily/{today}.md");
    assert_eq!(ws(&mut h).active_file().as_deref(), Some(rel.as_str()));
    assert_eq!(read(&f, &rel), format!("# {today}\nCreated {today}\n"));
}

#[test]
fn global_search_finds_lines() {
    let f = fixture();
    let mut h = open_file(&f, "Welcome.md");
    h.key_press_modifiers(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, egui::Key::F);
    h.run_steps(2);
    type_text(&mut h, "tag:#someday");
    h.run_steps(2);
    let paths: Vec<String> = ws(&mut h).search.results.iter().map(|r| r.path.clone()).collect();
    assert_eq!(paths, vec!["Ideas.md".to_string()]);
}

/// Renders the main screens to `target/ui-shots/*.png`. Skips (with a
/// message) when no wgpu adapter is available.
#[test]
fn screenshots() {
    let out = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/ui-shots");
    fs::create_dir_all(&out).unwrap();
    let f = fixture();
    let mut h = open_file(&f, "Welcome.md");
    let shot = |h: &mut Harness<'static, EuropiumApp>, name: &str| {
        h.run_steps(6);
        match h.render() {
            Ok(img) => img.save(out.join(format!("{name}.png"))).unwrap(),
            Err(e) => eprintln!("screenshot {name} skipped: {e}"),
        }
    };
    shot(&mut h, "01-editor");
    command(&mut h, "markdown:toggle-preview");
    shot(&mut h, "02-reading");
    command(&mut h, "switcher:open");
    type_text(&mut h, "i");
    shot(&mut h, "03-switcher");
    h.key_press(egui::Key::Escape);
    h.run_steps(3);
    command(&mut h, "command-palette:open");
    shot(&mut h, "04-palette");
    h.key_press(egui::Key::Escape);
    h.run_steps(3);
    command(&mut h, "app:open-settings");
    shot(&mut h, "05-settings");
    h.key_press(egui::Key::Escape);
    h.run_steps(2);
    ws(&mut h).modal = None;
    ws(&mut h).settings_open = false;
    command(&mut h, "graph:open");
    h.run_steps(200);
    shot(&mut h, "06-graph");
    command(&mut h, "theme:toggle-light-dark");
    command(&mut h, "workspace:close");
    shot(&mut h, "07-light-reading");

    let g = f.global.with_file_name("empty.json");
    let mut h = Harness::builder().with_size(egui::vec2(1280.0, 800.0)).build_eframe(move |cc| {
        cc.egui_ctx.set_fonts(crate::ui::theme::fonts("", "", ""));
        EuropiumApp::with_global(cc, Startup::None, GlobalConfig::load_from(&g))
    });
    shot(&mut h, "08-starter");
}

/// Screenshots for side-by-side comparison with the original. Run with
/// `EUROPIUM_REF_VAULT=<vault> cargo test compare_shots -- --ignored`.
#[test]
#[ignore]
fn compare_shots() {
    let Ok(src) = std::env::var("EUROPIUM_REF_VAULT") else { return };
    let out = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/ui-shots");
    fs::create_dir_all(&out).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path().join("vault");
    copy_dir(Path::new(&src), &vault);
    let _ = fs::remove_file(vault.join(".obsidian/europium-workspace.json"));
    let global = dir.path().join("europium.json");
    let v2 = vault.clone();
    let mut h = Harness::builder().with_size(egui::vec2(1280.0, 800.0)).build_eframe(move |cc| {
        cc.egui_ctx.set_fonts(crate::ui::theme::fonts("", "", ""));
        EuropiumApp::with_global(cc, Startup::File(v2.clone(), v2.join("Welcome.md")), GlobalConfig::load_from(&global))
    });
    let shot = |h: &mut Harness<'static, EuropiumApp>, name: &str| {
        h.run_steps(30);
        match h.render() {
            Ok(img) => img.save(out.join(format!("cmp-{name}.png"))).unwrap(),
            Err(e) => eprintln!("screenshot {name} skipped: {e}"),
        }
    };
    h.run_steps(4);
    shot(&mut h, "editor");
    ws(&mut h).right_open = true;
    shot(&mut h, "right");
    for (v, n) in [(super::RightView::Outgoing, "outgoing"), (super::RightView::Tags, "tag"), (super::RightView::Properties, "all-properties"), (super::RightView::Outline, "outline")] {
        ws(&mut h).right_view = v;
        shot(&mut h, n);
    }
    {
        let w = ws(&mut h);
        w.left_view = super::LeftView::Search;
        w.search.query = "plan".into();
        w.search.dirty = true;
    }
    shot(&mut h, "search");
    ws(&mut h).left_view = super::LeftView::Bookmarks;
    shot(&mut h, "bookmarks");
    ws(&mut h).right_view = super::RightView::Backlinks;
    {
        let w = ws(&mut h);
        for f in ["Projects", "Projects/Alpha", "Templates"] {
            w.explorer.expanded.insert(f.into());
        }
        w.open_path("Projects/Alpha/Plan.md", true, None);
    }
    shot(&mut h, "twotabs");
    command(&mut h, "app:open-settings");
    shot(&mut h, "settings");
    // Vault chooser at the original's 800x600 starter size.
    let g = dir.path().join("starter.json");
    let mut gc = GlobalConfig::load_from(&g);
    gc.touch(&dir.path().join("gone/vault")); // missing, so the chooser stays up
    gc.save_to(&g).unwrap();
    let mut h = Harness::builder().with_size(egui::vec2(800.0, 600.0)).build_eframe(move |cc| {
        cc.egui_ctx.set_fonts(crate::ui::theme::fonts("", "", ""));
        EuropiumApp::with_global(cc, Startup::None, GlobalConfig::load_from(&g))
    });
    shot(&mut h, "starter");
    h.get_by_label("Create").click();
    shot(&mut h, "create");
}

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for e in fs::read_dir(from).unwrap().flatten() {
        let p = e.path();
        let t = to.join(e.file_name());
        if p.is_dir() {
            copy_dir(&p, &t);
        } else {
            fs::copy(&p, &t).unwrap();
        }
    }
}

#[test]
fn settings_toggles_write_config_and_take_effect() {
    let f = fixture();
    let mut h = open_file(&f, "Welcome.md");
    command(&mut h, "app:open-settings");
    assert!(ws(&mut h).settings_open);
    // Interface > Show ribbon off.
    h.get_by_label("Interface").click();
    h.run_steps(3);
    h.get_by_label("Show ribbon").click();
    h.run_steps(3);
    let appearance = read(&f, ".obsidian/appearance.json");
    assert!(appearance.contains("\"showRibbon\": false"), "{appearance}");
    // Core plugins > Graph view off hides its command.
    h.get_by_label("Core plugins").click();
    h.run_steps(3);
    h.get_by_label("Graph view").click();
    h.run_steps(3);
    assert!(read(&f, ".obsidian/core-plugins.json").contains("\"graph\": false"));
    assert!(!ws(&mut h).command_enabled("graph:open"));
    // Unknown keys in app.json survive.
    h.get_by_label("Editor").click();
    h.run_steps(3);
    h.get_by_label("Inline title").click();
    h.run_steps(3);
    let app = read(&f, ".obsidian/app.json");
    assert!(app.contains("\"showInlineTitle\": false") && app.contains("pluginOnlySetting"), "{app}");
    // Escape closes the settings modal.
    h.key_press(egui::Key::Escape);
    h.run_steps(3);
    assert!(!ws(&mut h).settings_open);
}

#[test]
fn bookmarks_tree_groups_and_searches() {
    let f = fixture();
    let mut h = open_file(&f, "Welcome.md");
    {
        let w = ws(&mut h);
        w.left_open = true;
        w.left_view = super::LeftView::Bookmarks;
    }
    h.run_steps(3);
    // A search bookmark opens the search pane with its query.
    h.get_by_label("x").click();
    h.run_steps(3);
    assert!(ws(&mut h).left_view == super::LeftView::Search);
    assert_eq!(ws(&mut h).search.query, "x");
    // New group through the dialog.
    ws(&mut h).left_view = super::LeftView::Bookmarks;
    h.run_steps(3);
    h.get_by_label("New bookmark group").click();
    h.run_steps(3);
    type_text(&mut h, "Reading");
    h.get_by_label("Save").click();
    h.run_steps(3);
    let json = read(&f, ".obsidian/bookmarks.json");
    assert!(json.contains("\"type\": \"group\"") && json.contains("\"title\": \"Reading\""), "{json}");
    // Bookmarking a heading from the dialog keeps the file bookmark separate.
    ws(&mut h).bookmark_dialog(europium::bookmarks::file_item("Ideas.md", Some("#Later")));
    h.run_steps(3);
    h.get_by_label("Save").click();
    h.run_steps(3);
    assert!(h.query_by_label("Ideas#Later").is_some());
    assert_eq!(ws(&mut h).bookmarks, vec!["Welcome.md".to_string()]);
    // Removing the file bookmark leaves the others.
    command(&mut h, "bookmarks:bookmark-current-view");
    h.run_steps(3);
    assert!(h.query_by_label("Edit bookmark").is_some());
    h.key_press(egui::Key::Escape);
    h.run_steps(3);
    ws(&mut h).toggle_bookmark("Welcome.md");
    let json = read(&f, ".obsidian/bookmarks.json");
    assert!(!json.contains("Welcome.md") && json.contains("#Later") && json.contains("\"query\": \"x\""), "{json}");
}

#[derive(Debug)]
struct TestDrop(PathBuf);

impl egui::DroppedFile for TestDrop {
    fn path(&self) -> &Path {
        &self.0
    }
    fn bytes(&self) -> Result<Vec<u8>, String> {
        fs::read(&self.0).map_err(|e| e.to_string())
    }
}

#[test]
fn pasted_and_dropped_files_become_attachments() {
    let f = fixture();
    fs::write(f.vault.join(".obsidian/app.json"), br#"{"attachmentFolderPath": "./assets"}"#).unwrap();
    let mut h = open_file(&f, "Projects/Alpha/Plan.md");
    focus_editor_end(&mut h, "Projects/Alpha/Plan.md");
    // Paste an image: saved next to the note and embedded at the cursor.
    let img = egui::ColorImage::filled([4, 3], egui::Color32::from_rgb(10, 200, 30));
    h.event(egui::Event::PasteImage(std::sync::Arc::new(img)));
    h.run_steps(4);
    let assets: Vec<String> = fs::read_dir(f.vault.join("Projects/Alpha/assets")).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    assert_eq!(assets.len(), 1);
    let name = &assets[0];
    assert!(name.starts_with("Pasted image ") && name.ends_with(".png"), "{name}");
    let png = image::open(f.vault.join("Projects/Alpha/assets").join(name)).unwrap().to_rgba8();
    assert_eq!((png.width(), png.height(), png.get_pixel(0, 0).0), (4, 3, [10, 200, 30, 255]));
    let body = ws(&mut h).buffer("Projects/Alpha/Plan.md").unwrap().text.clone();
    assert!(body.ends_with(&format!("![[{name}]]")), "{body}");
    // Drop a file from outside the vault and one from inside.
    let outside = f._dir.path().join("report.pdf");
    fs::write(&outside, b"%PDF").unwrap();
    h.input_mut().dropped_files = vec![std::sync::Arc::new(TestDrop(outside)), std::sync::Arc::new(TestDrop(f.vault.join("Ideas.md")))];
    h.run_steps(4);
    assert_eq!(fs::read(f.vault.join("Projects/Alpha/assets/report.pdf")).unwrap(), b"%PDF");
    let body = ws(&mut h).buffer("Projects/Alpha/Plan.md").unwrap().text.clone();
    assert!(body.ends_with("![[report.pdf]]\n[[Ideas]]"), "{body}");
}

/// A two-page PDF: a purple box with text, then a green box.
fn sample_pdf() -> Vec<u8> {
    let c1 = "0.54 0.36 0.96 rg 30 250 240 120 re f BT /F1 28 Tf 0 0 0 rg 40 180 Td (Europium PDF) Tj ET";
    let c2 = "0.1 0.7 0.3 rg 50 50 200 300 re f";
    let objs = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R 5 0 R] /Count 2 >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 400] /Contents 4 0 R /Resources << /Font << /F1 7 0 R >> >> >>".to_string(),
        format!("<< /Length {} >>\nstream\n{c1}\nendstream", c1.len()),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 400] /Contents 6 0 R >>".to_string(),
        format!("<< /Length {} >>\nstream\n{c2}\nendstream", c2.len()),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
    ];
    let mut out = String::from("%PDF-1.4\n");
    let mut offs = vec![];
    for (i, o) in objs.iter().enumerate() {
        offs.push(out.len());
        out += &format!("{} 0 obj\n{o}\nendobj\n", i + 1);
    }
    let x = out.len();
    out += &format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1);
    for o in offs {
        out += &format!("{o:010} 00000 n \n");
    }
    out += &format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{x}\n%%EOF\n", objs.len() + 1);
    out.into_bytes()
}

#[test]
fn pdf_opens_renders_and_pages() {
    let f = fixture();
    fs::write(f.vault.join("Paper.pdf"), sample_pdf()).unwrap();
    let mut h = harness(&f, Startup::File(f.vault.clone(), f.vault.join("Paper.pdf")));
    h.run_steps(4);
    assert!(matches!(ws(&mut h).active_view(), super::View::Pdf(p) if p == "Paper.pdf"));
    // Let the worker render the visible pages.
    for _ in 0..50 {
        h.run_steps(2);
        std::thread::sleep(std::time::Duration::from_millis(20));
        if ws(&mut h).pdfs.get("Paper.pdf").is_some_and(|d| d.rendered() >= 2) {
            break;
        }
    }
    assert_eq!(ws(&mut h).pdfs["Paper.pdf"].page_count(), 2);
    assert!(ws(&mut h).pdfs["Paper.pdf"].rendered() >= 2, "pages were not rendered");
    h.get_by_label("Next page").click();
    h.run_steps(6);
    assert_eq!(ws(&mut h).pdfs["Paper.pdf"].current_page(), 1);
    let out = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/ui-shots");
    fs::create_dir_all(&out).unwrap();
    if let Ok(img) = h.render() {
        img.save(out.join("pdf.png")).unwrap();
    }
}

#[test]
fn export_note_to_pdf() {
    let f = fixture();
    let mut h = open_file(&f, "Welcome.md");
    let text = ws(&mut h).buffer("Welcome.md").unwrap().text.clone();
    let ctx = h.ctx.clone();
    let opts = super::export::Options::default();
    let bytes = super::export::export(&ctx, ws(&mut h), "Welcome.md", &text, &opts).expect("export");
    assert!(bytes.starts_with(b"%PDF"));
    // Read it back: one Letter page with dark text on white.
    let pdf = hayro::hayro_syntax::Pdf::new(bytes.clone()).expect("valid PDF");
    let pages = pdf.pages();
    assert_eq!(pages.len(), 1);
    let (w, hgt) = pages[0].render_dimensions();
    assert_eq!((w.round(), hgt.round()), (612.0, 792.0));
    let px = hayro::PixmapSettings { x_scale: 1.5, y_scale: 1.5, bg_color: hayro::vello_cpu::color::palette::css::WHITE };
    let pm = hayro::render(&pages[0], &hayro::RenderCache::new(), &hayro::hayro_interpret::InterpreterSettings::default(), &hayro::RenderSettings::default(), &px);
    let dark = pm.data_as_u8_slice().chunks(4).filter(|c| c[0] < 100 && c[1] < 100 && c[2] < 100).count();
    assert!(dark > 2000, "page looks empty ({dark} dark pixels)");
    let out = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/ui-shots");
    fs::create_dir_all(&out).unwrap();
    fs::write(out.join("export.pdf"), &bytes).unwrap();
    image::RgbaImage::from_raw(pm.width() as u32, pm.height() as u32, pm.data_as_u8_slice().to_vec()).unwrap().save(out.join("export.png")).unwrap();
    // The A4 landscape option changes the page.
    let opts = super::export::Options { page_size: "A4".into(), landscape: true, include_name: false, ..Default::default() };
    let bytes = super::export::export(&ctx, ws(&mut h), "Welcome.md", &text, &opts).unwrap();
    let pdf = hayro::hayro_syntax::Pdf::new(bytes).unwrap();
    let (w, hgt) = pdf.pages()[0].render_dimensions();
    assert_eq!((w.round(), hgt.round()), (842.0, 595.0));
    // Emoji are there, in color.
    let bytes = super::export::export(&ctx, ws(&mut h), "Emoji.md", "Text 😀 and 👩\u{200d}🚀🇺🇦 more", &super::export::Options::default()).unwrap();
    let pdf = hayro::hayro_syntax::Pdf::new(bytes).unwrap();
    let pm = hayro::render(&pdf.pages()[0], &hayro::RenderCache::new(), &hayro::hayro_interpret::InterpreterSettings::default(), &hayro::RenderSettings::default(), &px);
    image::RgbaImage::from_raw(pm.width() as u32, pm.height() as u32, pm.data_as_u8_slice().to_vec()).unwrap().save(out.join("export-emoji.png")).unwrap();
    let yellow = pm.data_as_u8_slice().chunks(4).filter(|c| c[0] > 200 && c[1] > 150 && c[2] < 100).count();
    assert!(yellow > 100, "{yellow} yellow pixels");
    // Long notes flow onto more pages.
    let long: String = (1..=120).map(|i| format!("Paragraph {i} with enough words to wrap across the line at least once on a Letter page.\n\n")).collect();
    let bytes = super::export::export(&ctx, ws(&mut h), "Long.md", &long, &super::export::Options::default()).unwrap();
    let pdf = hayro::hayro_syntax::Pdf::new(bytes).unwrap();
    assert!(pdf.pages().len() >= 5, "{} pages", pdf.pages().len());
}

#[test]
fn file_and_editor_commands() {
    let f = fixture();
    let mut h = open_file(&f, "Orphan.md");
    // Editor commands rewrite the active note.
    focus_editor_end(&mut h, "Orphan.md");
    command(&mut h, "editor:toggle-bullet-list");
    command(&mut h, "editor:set-heading");
    h.run_steps(3);
    // The cursor sits on the empty last line.
    assert_eq!(ws(&mut h).buffer("Orphan.md").unwrap().text, "orphan note\n# - ");
    command(&mut h, "markdown:add-alias");
    assert!(ws(&mut h).buffer("Orphan.md").unwrap().text.starts_with("---\naliases:\n  - \n---\n"));
    // Duplicate opens the copy.
    command(&mut h, "file-explorer:duplicate-file");
    assert_eq!(ws(&mut h).active_file().as_deref(), Some("Orphan 1.md"));
    assert!(f.vault.join("Orphan 1.md").exists());
    // Move through the folder picker.
    command(&mut h, "file-explorer:move-file");
    type_text(&mut h, "Alpha");
    h.key_press(egui::Key::Enter);
    h.run_steps(4);
    assert!(f.vault.join("Projects/Alpha/Orphan 1.md").exists() && !f.vault.join("Orphan 1.md").exists());
    // Close and reopen the tab.
    command(&mut h, "workspace:close");
    assert_ne!(ws(&mut h).active_file().as_deref(), Some("Projects/Alpha/Orphan 1.md"));
    command(&mut h, "workspace:undo-close-pane");
    assert_eq!(ws(&mut h).active_file().as_deref(), Some("Projects/Alpha/Orphan 1.md"));
}

#[test]
fn workspace_layouts_save_and_load() {
    let f = fixture();
    let mut h = open_file(&f, "Welcome.md");
    // The plugin is off by default, like the original's.
    assert!(!ws(&mut h).command_enabled("workspaces:open-modal"));
    let _ = ws(&mut h).config.core_plugins.set("workspaces", serde_json::Value::Bool(true));
    ws(&mut h).open_path("Ideas.md", true, None);
    h.run_steps(3);
    ws(&mut h).right_open = true;
    command(&mut h, "workspaces:open-modal");
    type_text(&mut h, "Writing");
    h.get_by_label("Save").click();
    h.run_steps(4);
    assert!(h.query_by_label("Currently active").is_some());
    assert!(h.query_by_label("Modified a few seconds ago").is_some());
    if let Ok(img) = h.render() {
        let out = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/ui-shots");
        fs::create_dir_all(&out).unwrap();
        img.save(out.join("workspaces.png")).unwrap();
    }
    h.key_press(egui::Key::Escape);
    h.run_steps(3);
    // Our own file; the original's layouts are left alone.
    let json = read(&f, ".obsidian/europium-workspaces.json");
    assert!(json.contains("\"Writing\"") && json.contains("\"active\": \"Writing\"") && json.contains("Ideas.md"), "{json}");
    assert!(!f.vault.join(".obsidian/workspaces.json").exists());
    // Change the layout, then load the saved one back.
    command(&mut h, "workspace:close-all");
    ws(&mut h).right_open = false;
    command(&mut h, "workspaces:load");
    type_text(&mut h, "writ");
    h.key_press(egui::Key::Enter);
    h.run_steps(4);
    let w = ws(&mut h);
    let paths: Vec<_> = w.tabs.iter().filter_map(|t| t.view().path().map(str::to_string)).collect();
    assert_eq!(paths, ["Welcome.md", "Ideas.md"]);
    assert!(w.right_open && w.active_file().as_deref() == Some("Ideas.md"));
    // "Save layout" overwrites the active one; deleting removes it.
    command(&mut h, "workspace:close");
    command(&mut h, "workspaces:save");
    assert!(!read(&f, ".obsidian/europium-workspaces.json").contains("Ideas.md"));
    command(&mut h, "workspaces:open-modal");
    h.get_by_label("Delete layout").click();
    h.run_steps(3);
    let v: serde_json::Value = serde_json::from_str(&read(&f, ".obsidian/europium-workspaces.json")).unwrap();
    assert_eq!(v["workspaces"], serde_json::json!({}));
}

/// Put the editor's cursor at byte `at` and focus it.
fn set_cursor(h: &mut Harness<'static, EuropiumApp>, path: &str, at: usize) {
    let text = ws(h).buffer(path).unwrap().text.clone();
    let c = europium::editing::byte_to_char(&text, at);
    let id = editor::editor_id(path);
    let ctx = h.ctx.clone();
    let mut st = egui::TextEdit::load_state(&ctx, id).unwrap_or_default();
    st.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(c))));
    st.store(&ctx, id);
    ctx.memory_mut(|m| m.request_focus(id));
    h.run_steps(2);
}

#[test]
fn folding_and_table_commands() {
    let f = fixture();
    let mut h = open_file(&f, "Welcome.md");
    let editor_height = |h: &mut Harness<'static, EuropiumApp>| h.get_by_label("Note content").rect().height();
    let full = editor_height(&mut h);
    let tasks = WELCOME.find("## Tasks").unwrap();
    set_cursor(&mut h, "Welcome.md", tasks + 3);
    command(&mut h, "editor:toggle-fold");
    command(&mut h, "editor:toggle-fold-properties");
    h.run_steps(3);
    assert_eq!(ws(&mut h).editor.folds["Welcome.md"], [0, 10].into());
    let folded = editor_height(&mut h);
    assert!(folded < full - 150.0, "{full} -> {folded}");
    if let Ok(img) = h.render() {
        let out = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/ui-shots");
        fs::create_dir_all(&out).unwrap();
        img.save(out.join("folded.png")).unwrap();
    }
    // Folds are kept with the session.
    ws(&mut h).save_session();
    assert!(read(&f, ".obsidian/europium-workspace.json").contains("\"Welcome.md\": [\n      0,\n      10\n    ]"));
    // Typing at the end of a folded heading opens it.
    let tasks_end = tasks + "## Tasks".len();
    set_cursor(&mut h, "Welcome.md", tasks_end);
    type_text(&mut h, "!");
    h.run_steps(3);
    assert_eq!(ws(&mut h).editor.folds["Welcome.md"], [0].into());
    command(&mut h, "editor:unfold-all");
    assert!((editor_height(&mut h) - full).abs() < 30.0);
    // Table commands edit the table under the cursor.
    let text = ws(&mut h).buffer("Welcome.md").unwrap().text.clone();
    set_cursor(&mut h, "Welcome.md", text.find("two").unwrap());
    command(&mut h, "editor:table-col-after");
    let text = ws(&mut h).buffer("Welcome.md").unwrap().text.clone();
    assert!(text.contains("| Col A | Col B |     |\n| ----- | ----- | --- |\n| 1     | two   |     |"), "{text}");
}

#[test]
fn multiple_cursors() {
    let f = fixture();
    fs::write(f.vault.join("Multi.md"), "alpha\nbeta\ngamma\n").unwrap();
    let mut h = open_file(&f, "Multi.md");
    set_cursor(&mut h, "Multi.md", 0);
    command(&mut h, "editor:add-cursor-below");
    command(&mut h, "editor:add-cursor-below");
    assert_eq!(ws(&mut h).editor.extra, vec![(6, 6), (11, 11)]);
    type_text(&mut h, "- ");
    h.run_steps(2);
    assert_eq!(ws(&mut h).buffer("Multi.md").unwrap().text, "- alpha\n- beta\n- gamma\n");
    h.key_press(egui::Key::End);
    h.run_steps(2);
    h.event(egui::Event::Paste("1\n2\n3".into()));
    h.run_steps(2);
    assert_eq!(ws(&mut h).buffer("Multi.md").unwrap().text, "- alpha1\n- beta2\n- gamma3\n");
    if let Ok(img) = h.render() {
        let out = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/ui-shots");
        fs::create_dir_all(&out).unwrap();
        img.save(out.join("multicursor.png")).unwrap();
    }
    h.key_press(egui::Key::Backspace);
    h.run_steps(2);
    assert_eq!(ws(&mut h).buffer("Multi.md").unwrap().text, "- alpha\n- beta\n- gamma\n");
    h.key_press(egui::Key::Escape);
    h.run_steps(2);
    assert!(ws(&mut h).editor.extra.is_empty());
    // Back to one cursor: typing goes only to the first line.
    type_text(&mut h, "!");
    h.run_steps(2);
    assert_eq!(ws(&mut h).buffer("Multi.md").unwrap().text, "- alpha!\n- beta\n- gamma\n");
}

#[test]
fn theme_switcher_previews_and_applies() {
    let f = fixture();
    let theme = f.vault.join(".obsidian/themes/Forest/theme.css");
    fs::create_dir_all(theme.parent().unwrap()).unwrap();
    fs::write(
        &theme,
        "/* Forest */\n.theme-dark {\n  --color-base-00: #13201a;\n  --color-base-20: #1a2b23;\n  --color-base-100: #e2efe6;\n  --accent-h: 150;\n  --accent-s: 55%;\n  --accent-l: 50%;\n}\n.workspace-leaf { --background-primary: red; }\n",
    )
    .unwrap();
    let mut h = open_file(&f, "Welcome.md");
    let default_bg = h.state().palette.bg_primary;
    command(&mut h, "theme:switch");
    assert!(h.query_by_label("Currently active").is_some());
    // Browsing previews.
    h.key_press(egui::Key::ArrowDown);
    h.run_steps(3);
    assert_eq!(h.state().palette.bg_primary, egui::Color32::from_rgb(0x13, 0x20, 0x1a));
    // Escape goes back.
    h.key_press(egui::Key::Escape);
    h.run_steps(3);
    assert_eq!(h.state().palette.bg_primary, default_bg);
    // Choosing saves the theme.
    command(&mut h, "theme:switch");
    type_text(&mut h, "fore");
    h.key_press(egui::Key::Enter);
    h.run_steps(4);
    assert!(read(&f, ".obsidian/appearance.json").contains("\"cssTheme\": \"Forest\""));
    let pal = h.state().palette;
    assert_eq!((pal.bg_primary, pal.bg_secondary, pal.text_normal), (egui::Color32::from_rgb(0x13, 0x20, 0x1a), egui::Color32::from_rgb(0x1a, 0x2b, 0x23), egui::Color32::from_rgb(0xe2, 0xef, 0xe6)));
    assert!(pal.accent.g() > pal.accent.r() && pal.accent.g() > pal.accent.b());
    // Untouched colors keep the built-in values.
    assert_eq!(pal.text_faint, super::theme::Palette::dark().text_faint);
    if let Ok(img) = h.render() {
        let out = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/ui-shots");
        fs::create_dir_all(&out).unwrap();
        img.save(out.join("theme.png")).unwrap();
    }
}

/// Screens at several window sizes, for checking the layout adapts. Run
/// with `cargo test sized_shots -- --ignored`.
#[test]
#[ignore]
fn sized_shots() {
    let out = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/ui-shots/sizes");
    fs::create_dir_all(&out).unwrap();
    for (w, hgt) in [(500.0, 400.0), (800.0, 600.0), (1366.0, 768.0), (1920.0, 1080.0)] {
        let f = fixture();
        let global = f.global.clone();
        let start = Startup::File(f.vault.clone(), f.vault.join("Welcome.md"));
        let mut h = Harness::builder().with_size(egui::vec2(w, hgt)).build_eframe(move |cc| {
            cc.egui_ctx.set_fonts(crate::ui::theme::fonts("", "", ""));
            EuropiumApp::with_global(cc, start, GlobalConfig::load_from(&global))
        });
        h.run_steps(4);
        ws(&mut h).right_open = true;
        let shot = |h: &mut Harness<'static, EuropiumApp>, name: &str| {
            h.run_steps(8);
            if let Ok(img) = h.render() {
                img.save(out.join(format!("{name}-{w}x{hgt}.png"))).unwrap();
            }
        };
        shot(&mut h, "editor");
        command(&mut h, "app:open-settings");
        shot(&mut h, "settings");
        h.key_press(egui::Key::Escape);
        h.run_steps(2);
        ws(&mut h).modal = None;
        ws(&mut h).settings_open = false;
        command(&mut h, "command-palette:open");
        shot(&mut h, "palette");
        ws(&mut h).modal = None;
        let g = f.global.with_file_name("empty.json");
        let mut h2 = Harness::builder().with_size(egui::vec2(w, hgt)).build_eframe(move |cc| {
            cc.egui_ctx.set_fonts(crate::ui::theme::fonts("", "", ""));
            EuropiumApp::with_global(cc, Startup::None, GlobalConfig::load_from(&g))
        });
        shot(&mut h2, "starter");
    }
}

#[test]
fn docks_fit_the_window() {
    let f = fixture();
    let mut h = open_file(&f, "Welcome.md");
    {
        let w = ws(&mut h);
        w.left_open = true;
        w.right_open = true;
        w.left_size = 300.0;
        w.right_size = 300.0;
    }
    h.run_steps(10);
    let editor_w = |h: &mut Harness<'static, EuropiumApp>| h.get_by_label("Note content").rect().width();
    // Narrower: both docks shrink, the editor keeps its room.
    h.set_size(egui::vec2(900.0, 700.0));
    h.run_steps(20);
    assert!(ws(&mut h).left_open && ws(&mut h).right_open);
    assert!(editor_w(&mut h) >= 250.0, "{}", editor_w(&mut h));
    // Too narrow for both: the dock opened earlier (the left; the right was
    // opened by this test) gives way.
    h.set_size(egui::vec2(600.0, 500.0));
    h.run_steps(20);
    assert!(!ws(&mut h).left_open && ws(&mut h).right_open);
    assert!(editor_w(&mut h) >= 180.0, "{}", editor_w(&mut h));
    // Saved widths are untouched, and the right dock returns with room.
    assert_eq!((ws(&mut h).left_size, ws(&mut h).right_size), (300.0, 300.0));
    h.set_size(egui::vec2(1280.0, 800.0));
    h.run_steps(20);
    assert!(ws(&mut h).left_open && ws(&mut h).right_open);
    // A dock opened by hand on a small window wins; one closed by hand
    // stays closed when the window grows.
    h.set_size(egui::vec2(600.0, 500.0));
    h.run_steps(5);
    ws(&mut h).left_open = true;
    h.run_steps(5);
    assert!(ws(&mut h).left_open && !ws(&mut h).right_open);
    ws(&mut h).left_open = false;
    h.run_steps(2);
    h.set_size(egui::vec2(1280.0, 800.0));
    h.run_steps(20);
    assert!(!ws(&mut h).left_open && ws(&mut h).right_open);
    // Settings rows stack their controls on a small window instead of overlapping.
    h.set_size(egui::vec2(500.0, 400.0));
    command(&mut h, "app:open-settings");
    h.run_steps(5);
    let name = h.get_by_label("Read the changelog").rect();
    assert!(name.left() >= 0.0 && name.right() <= 500.0);
}

#[test]
fn unique_random_backlinks_menu_and_uris() {
    let f = fixture();
    fs::write(f.vault.join(".obsidian/zk-prefixer.json"), r#"{"format":"YYYYMMDD","folder":"Projects"}"#).unwrap();
    let mut h = open_file(&f, "Welcome.md");
    let _ = ws(&mut h).config.core_plugins.set("zk-prefixer", serde_json::Value::Bool(true));
    let _ = ws(&mut h).config.core_plugins.set("random-note", serde_json::Value::Bool(true));
    // Unique notes: today's date, then the next free day.
    command(&mut h, "zk-prefixer");
    let today = super::format_moment(&jiff::ZonedDateTime::now(), "YYYYMMDD");
    assert_eq!(ws(&mut h).active_file(), Some(format!("Projects/{today}.md")));
    command(&mut h, "zk-prefixer");
    let second = ws(&mut h).active_file().unwrap();
    assert!(second.starts_with("Projects/") && second != format!("Projects/{today}.md"), "{second}");
    // Unique links name the selection.
    ws(&mut h).open_path("Orphan.md", false, None);
    h.run_steps(3);
    set_cursor(&mut h, "Orphan.md", 0);
    command(&mut h, "insert-unique-link");
    assert!(ws(&mut h).buffer("Orphan.md").unwrap().text.starts_with("[["));
    // Random note opens some note.
    command(&mut h, "random-note");
    assert!(ws(&mut h).active_file().is_some_and(|p| p.ends_with(".md")));
    // Backlinks at the bottom of the note.
    ws(&mut h).open_path("Welcome.md", false, None);
    h.run_steps(3);
    assert!(h.query_by_label("Linked mentions").is_none());
    command(&mut h, "backlink:toggle-backlinks-in-document");
    h.run_steps(3);
    assert!(h.query_by_label("Linked mentions").is_some());
    assert!(read(&f, ".obsidian/backlink.json").contains("\"backlinkInDocument\": true"));
    // Context menu at the cursor runs editor commands.
    set_cursor(&mut h, "Welcome.md", WELCOME.find("Footer").unwrap());
    command(&mut h, "editor:context-menu");
    h.run_steps(2);
    h.get_by_label("Paragraph").click();
    h.run_steps(2);
    h.get_by_label("Heading 2").click();
    h.run_steps(4);
    assert!(ws(&mut h).buffer("Welcome.md").unwrap().text.contains("\n## Footer text."));
    assert!(h.query_by_label("Paragraph").is_none());
    // URI actions.
    let uri = |s: &str| europium::uri::parse(s).unwrap();
    ws(&mut h).vault.create_folder("Daily").unwrap();
    ws(&mut h).handle_uri(&uri("obsidian://daily?vault=sample-vault"));
    h.run_steps(2);
    let day = super::format_moment(&jiff::ZonedDateTime::now(), "YYYY-MM-DD");
    assert_eq!(ws(&mut h).active_file(), Some(format!("Daily/{day}.md")));
    ws(&mut h).handle_uri(&uri("obsidian://unique?vault=sample-vault&name=Thought&content=Hi"));
    h.run_steps(2);
    let p = ws(&mut h).active_file().unwrap();
    assert!(p.starts_with("Projects/") && read(&f, &p) == "Hi", "{p}");
    let tabs = ws(&mut h).tabs.len();
    ws(&mut h).handle_uri(&uri("obsidian://open?vault=sample-vault&file=Ideas&paneType=tab"));
    h.run_steps(2);
    assert_eq!(ws(&mut h).tabs.len(), tabs + 1);
}

#[test]
fn footnotes_view_and_slash_commands() {
    let f = fixture();
    fs::write(f.vault.join("Notes.md"), "Claim[^1] and more^[inline aside].\n\n[^1]: The source\n").unwrap();
    let mut h = open_file(&f, "Notes.md");
    let _ = ws(&mut h).config.core_plugins.set("footnotes", serde_json::Value::Bool(true));
    let _ = ws(&mut h).config.core_plugins.set("slash-command", serde_json::Value::Bool(true));
    command(&mut h, "footnotes:open");
    h.run_steps(2);
    assert!(ws(&mut h).right_view == super::RightView::Footnotes);
    assert!(h.query_by_label("The source").is_some());
    h.get_by_label("inline aside").click();
    h.run_steps(3);
    // Slash commands: "/bold" then Enter runs "Toggle bold" and drops the query.
    let len = ws(&mut h).buffer("Notes.md").unwrap().text.len();
    set_cursor(&mut h, "Notes.md", len);
    type_text(&mut h, "x /togbold");
    h.run_steps(2);
    assert!(h.query_by_label("Toggle bold").is_some());
    h.key_press(egui::Key::Enter);
    h.run_steps(4);
    let t = ws(&mut h).buffer("Notes.md").unwrap().text.clone();
    assert!(t.ends_with("x ****"), "{t:?}");
    // Not after a word.
    type_text(&mut h, " a/b");
    h.run_steps(2);
    assert!(h.query_by_label("Toggle bold").is_none());
}

#[test]
fn slides_present_a_note() {
    let f = fixture();
    fs::write(f.vault.join("Talk.md"), "---\ntags: [x]\n---\n# Opening\n\nWelcome everyone.\n\n---\n\n## Middle\n\n- one\n- two\n\n---\n\nThe end\n").unwrap();
    let mut h = open_file(&f, "Talk.md");
    let _ = ws(&mut h).config.core_plugins.set("slides", serde_json::Value::Bool(true));
    command(&mut h, "slides:start");
    h.run_steps(4);
    assert!(h.query_by_label("Welcome everyone.").is_some());
    assert!(h.query_by_label("Middle").is_none());
    h.key_press(egui::Key::ArrowRight);
    h.run_steps(4);
    assert!(h.query_by_label("Middle").is_some());
    if std::env::var("EUROPIUM_SHOTS").is_ok()
        && let Ok(img) = h.render()
    {
        img.save(std::env::var("EUROPIUM_SHOTS").unwrap()).unwrap();
    }
    h.get_by_label("Next slide").click();
    h.run_steps(4);
    assert!(h.query_by_label("The end").is_some());
    // The editor did not receive the keys.
    assert!(read(&f, "Talk.md").ends_with("The end\n"));
    h.key_press(egui::Key::Escape);
    h.run_steps(3);
    assert!(ws(&mut h).slides.is_none());
}

#[test]
fn recordings_save_as_embedded_attachments() {
    let f = fixture();
    let mut h = open_file(&f, "Orphan.md");
    set_cursor(&mut h, "Orphan.md", 0);
    let wav = europium::recorder::wav(&[0; 480], 48000, 1);
    ws(&mut h).save_recording(&wav);
    h.run_steps(4);
    let t = ws(&mut h).buffer("Orphan.md").unwrap().text.clone();
    assert!(t.starts_with("\n![[Recording ") && t.contains(".wav]]\n"), "{t:?}");
    let name = t[4..t.find("]]").unwrap()].to_string();
    let saved = ws(&mut h).vault.files().find(|e| e.path.ends_with(&name)).map(|e| e.path.clone()).unwrap();
    assert_eq!(fs::read(f.vault.join(saved)).unwrap(), wav);
}

#[test]
fn web_viewer_reader_mode() {
    let f = fixture();
    fs::write(f.vault.join(".obsidian/webviewer.json"), r#"{"markdownPath":"Clips"}"#).unwrap();
    let mut h = open_file(&f, "Welcome.md");
    let _ = ws(&mut h).config.core_plugins.set("webviewer", serde_json::Value::Bool(true));
    let page = |t: &str, md: &str| Ok(europium::html::Page { title: t.into(), markdown: md.into(), full: md.into(), ..Default::default() });
    ws(&mut h).web.insert("https://ex.com/a", page("Page A", "# Alpha\n\nGo to [the next page](https://ex.com/b)."));
    ws(&mut h).web.insert("https://ex.com/b", page("Page B", "Beta body"));
    // External links open in a web viewer tab.
    let tabs = ws(&mut h).tabs.len();
    ws(&mut h).actions.push(super::Action::OpenExternal("https://ex.com/a".into()));
    h.run_steps(4);
    assert_eq!(ws(&mut h).tabs.len(), tabs + 1);
    assert!(h.query_by_label("Alpha").is_some());
    assert!(h.query_by_label("Page A").is_some());
    if let Ok(out) = std::env::var("EUROPIUM_SHOTS")
        && let Ok(img) = h.render()
    {
        img.save(out).unwrap();
    }
    // Links inside the page navigate the same tab.
    h.get_by_label("the next page").click();
    h.run_steps(4);
    assert_eq!(ws(&mut h).tabs.len(), tabs + 1);
    assert!(h.query_by_label("Beta body").is_some());
    command(&mut h, "app:go-back");
    h.run_steps(3);
    assert!(h.query_by_label("Alpha").is_some());
    // Save to vault writes the markdown and opens it.
    command(&mut h, "webviewer:save-to-vault");
    h.run_steps(3);
    assert_eq!(ws(&mut h).active_file().as_deref(), Some("Clips/Page A.md"));
    assert!(read(&f, "Clips/Page A.md").starts_with("# Alpha"));
    // The tab survives a session save and restore.
    ws(&mut h).open_web("https://ex.com/b", true);
    let v = ws(&mut h).layout_json();
    assert!(v["tabs"].as_array().unwrap().iter().any(|t| t["url"] == "https://ex.com/b"));
    // Turned off, links go to the system browser instead.
    fs::write(f.vault.join(".obsidian/webviewer.json"), r#"{"openExternalURLs":false}"#).unwrap();
    let tabs = ws(&mut h).tabs.len();
    ws(&mut h).actions.push(super::Action::OpenExternal("https://ex.com/a".into()));
    h.run_steps(3);
    assert_eq!(ws(&mut h).tabs.len(), tabs);
}

#[test]
fn multi_cursor_selections_copy_and_undo() {
    let f = fixture();
    fs::write(f.vault.join("Multi.md"), "alpha\nbeta\ngamma\n").unwrap();
    let mut h = open_file(&f, "Multi.md");
    set_cursor(&mut h, "Multi.md", 0);
    command(&mut h, "editor:add-cursor-below");
    command(&mut h, "editor:add-cursor-below");
    let shift = egui::Modifiers::SHIFT;
    for _ in 0..2 {
        h.key_press_modifiers(shift, egui::Key::ArrowRight);
        h.run_steps(2);
    }
    assert_eq!(ws(&mut h).editor.extra, vec![(6, 8), (11, 13)]);
    // Copy takes every selection (joined per line, see editing tests) and
    // leaves the text and cursors alone.
    h.event(egui::Event::Copy);
    h.run_steps(2);
    assert_eq!(ws(&mut h).editor.extra, vec![(6, 8), (11, 13)]);
    // Typing replaces each selection.
    type_text(&mut h, "X");
    h.run_steps(2);
    let buf = |h: &mut Harness<'static, EuropiumApp>| ws(h).buffer("Multi.md").unwrap().text.clone();
    assert_eq!(buf(&mut h), "Xpha\nXta\nXmma\n");
    // Undo brings back the text and all three selections; redo re-applies.
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    h.run_steps(2);
    assert_eq!(buf(&mut h), "alpha\nbeta\ngamma\n");
    assert_eq!(ws(&mut h).editor.extra, vec![(6, 8), (11, 13)]);
    h.key_press_modifiers(egui::Modifiers::COMMAND | shift, egui::Key::Z);
    h.run_steps(2);
    assert_eq!(buf(&mut h), "Xpha\nXta\nXmma\n");
    assert_eq!(ws(&mut h).editor.extra.len(), 2);
    // Undo works after going back to one cursor too.
    h.key_press(egui::Key::Escape);
    h.run_steps(2);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    h.run_steps(2);
    assert_eq!(buf(&mut h), "alpha\nbeta\ngamma\n");
    assert_eq!(ws(&mut h).editor.extra.len(), 2);
}

#[test]
fn reading_view_folds_headings() {
    let f = fixture();
    fs::write(f.vault.join("Fold.md"), "# Alpha\n\nAlpha body.\n\n## Beta\n\nBeta body.\n\n# Gamma\n\nGamma body.\n").unwrap();
    let mut h = open_file(&f, "Fold.md");
    command(&mut h, "markdown:toggle-preview");
    h.run_steps(3);
    assert!(h.query_by_label("Beta body.").is_some());
    h.get_by_label("Fold heading line 1").click();
    h.run_steps(3);
    assert!(h.query_by_label("Alpha body.").is_none());
    assert!(h.query_by_label("Beta body.").is_none());
    assert!(h.query_by_label("Gamma body.").is_some());
    assert!(ws(&mut h).editor.folds["Fold.md"].contains(&0));
    // Unfold all stays in reading view.
    command(&mut h, "editor:unfold-all");
    h.run_steps(3);
    assert!(h.query_by_label("Beta body.").is_some());
    let w = ws(&mut h);
    assert!(matches!(w.tabs[w.active].view(), super::View::Note { mode: super::Mode::Read, .. }));
    // Fold all folds every heading with content.
    command(&mut h, "editor:fold-all");
    h.run_steps(3);
    assert!(h.query_by_label("Gamma body.").is_none());
    assert!(h.query_by_label("Gamma").is_some());
}

#[test]
fn display_language() {
    let f = fixture();
    let mut h = open_file(&f, "Welcome.md");
    europium::i18n::set_language("de");
    ws(&mut h).settings_open = true;
    h.run_steps(4);
    // Each by its own name; picking one offers a relaunch, which saves it.
    assert!(h.query_by_label("Deutsch").is_some());
    ws(&mut h).relaunch_language = Some("fr".into());
    h.run_steps(2);
    assert_eq!(h.state().global.language.as_deref(), Some("fr"));
    europium::i18n::set_language("en");
}

/// The README screenshots, from a small demo vault. Run with
/// `cargo test readme_shots -- --ignored`; writes `docs/screenshots`.
#[test]
#[ignore]
fn readme_shots() {
    let out = Path::new(env!("CARGO_MANIFEST_DIR")).join("docs/screenshots");
    fs::create_dir_all(&out).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let v = dir.path().join("Field notes");
    let w = |rel: &str, body: &str| {
        let p = v.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, body).unwrap();
    };
    w(".obsidian/core-plugins.json", r#"{"file-explorer":true,"global-search":true,"switcher":true,"graph":true,"backlink":true,"outgoing-link":true,"tag-pane":true,"properties":true,"daily-notes":true,"templates":true,"command-palette":true,"bookmarks":true,"outline":true,"word-count":true,"slides":true,"footnotes":true,"canvas":true,"bases":true,"webviewer":true}"#);
    w(
        ".obsidian/graph.json",
        r#"{"colorGroups":[{"query":"tag:#place","color":{"a":1,"rgb":5233663}},{"query":"tag:#mineral","color":{"a":1,"rgb":5164484}},{"query":"tag:#process","color":{"a":1,"rgb":16496724}},{"query":"tag:#rock","color":{"a":1,"rgb":10980346}},{"query":"path:Trips","color":{"a":1,"rgb":16020150}}],"textFadeMultiplier":0.6,"nodeSizeMultiplier":1.25,"lineSizeMultiplier":1.4}"#,
    );
    w(
        "Columnar jointing.md",
        "---\ntags: [process]\nstatus: growing\nseen: 4\n---\nAs thick lava cools it shrinks, and **cracks** race down from the surface. They meet at about 120°, the way soap bubbles do, and leave [[Basalt]] standing in *columns*.\n\n> [!tip] Why six sides?\n> A hexagon covers the most rock with the least crack.\n\nA column with sides $s$ has the area $A = \\frac{3\\sqrt{3}}{2}s^2$. The slower the [[Cooling]], the wider it grows.\n\n## Where to see it\n\n| Place | Country | Rock | Seen |\n| --- | --- | --- | :-: |\n| [[Giant's Causeway]] | Northern Ireland | Basalt | yes |\n| [[Svartifoss]] | Iceland | Basalt | yes |\n| [[Fingal's Cave]] | Scotland | Basalt | not yet |\n| [[Devils Tower]] | United States | [[Phonolite]] | not yet |\n\n## Next\n\n- [x] Measure the columns at [[Svartifoss]]\n- [x] Sketch a cross-section #process\n- [ ] Book the ferry for [[Trips/Staffa|Staffa]]\n",
    );
    w("Basalt.md", "---\ntags: [rock]\n---\nA dark rock from fast-cooled [[Lava]], made of [[Feldspar]] and [[Pyroxene]], often with [[Olivine]]. Famous for [[Columnar jointing]]. Most of the [[Ocean floor]] is made of it.\n");
    w("Lava.md", "---\ntags: [process]\n---\n[[Magma]] that reached the surface. [[Cooling]] turns it into [[Basalt]].\n");
    w("Magma.md", "---\ntags: [process]\n---\nMolten rock below ground. See [[Lava]] and [[Gabbro]].\n");
    w("Cooling.md", "---\ntags: [process]\n---\nFast makes small crystals ([[Basalt]]), slow makes large ones ([[Gabbro]]). Leads to [[Columnar jointing]].\n");
    w("Gabbro.md", "---\ntags: [rock]\n---\nThe slow twin of [[Basalt]].\n");
    w("Phonolite.md", "---\ntags: [rock]\n---\nRings when struck. Found at [[Devils Tower]], rich in [[Feldspar]].\n");
    w("Feldspar.md", "---\ntags: [mineral]\n---\nThe most common mineral in the crust.\n");
    w("Pyroxene.md", "---\ntags: [mineral]\n---\nDark, with two cleavages near 90°. Also in [[Gabbro]].\n");
    w("Olivine.md", "---\ntags: [mineral]\n---\nGreen. Sinks in [[Magma]] and weathers fast.\n");
    w("Ocean floor.md", "---\ntags: [place]\n---\nNew [[Basalt]] every day, with [[Pillow lava]] on top.\n");
    w("Pillow lava.md", "---\ntags: [rock]\n---\n[[Lava]] that met the sea.\n");
    w("Giant's Causeway.md", "---\ntags: [place]\n---\nAbout 40,000 columns of [[Basalt]]. See [[Columnar jointing]].\n");
    w("Svartifoss.md", "---\ntags: [place]\n---\nA waterfall over hanging [[Columnar jointing|columns]], near [[Reynisfjara]].\n");
    w("Reynisfjara.md", "---\ntags: [place]\n---\nA black beach of [[Basalt]].\n");
    w("Fingal's Cave.md", "---\ntags: [place]\n---\nA sea cave with [[Columnar jointing]], visited on [[Trips/Staffa]].\n");
    w("Devils Tower.md", "---\ntags: [place]\n---\nColumns of [[Phonolite]]. [[Columnar jointing]] on a grand scale.\n");
    for (n, status, place, days, link) in [
        ("Staffa", "Planned", "Scotland", 3, "Fingal's Cave"),
        ("South coast", "Done", "Iceland", 6, "Svartifoss"),
        ("Antrim coast", "Done", "Northern Ireland", 4, "Giant's Causeway"),
        ("Black beach", "Done", "Iceland", 1, "Reynisfjara"),
        ("Wyoming", "Idea", "United States", 9, "Devils Tower"),
        ("Deccan Traps", "Idea", "India", 12, "Basalt"),
        ("Stuðlagil canyon", "Booked", "Iceland", 2, "Columnar jointing"),
        ("Faroe cliffs", "Planned", "Faroe Islands", 7, "Basalt"),
        ("Azores", "Booked", "Portugal", 8, "Lava"),
        ("Organ Pipes", "Done", "Australia", 1, "Columnar jointing"),
        ("Etna", "Idea", "Italy", 5, "Lava"),
    ] {
        w(&format!("Trips/{n}.md"), &format!("---\nstatus: {status}\ncountry: {place}\ndays: {days}\n---\nTo [[{link}]].\n"));
    }
    w(
        "Trips.base",
        "filters: 'file.inFolder(\"Trips\")'\nformulas:\n  weeks: (days / 7).round(1)\nproperties:\n  note.country:\n    displayName: Country\n  note.days:\n    displayName: Days\n  formula.weeks:\n    displayName: Weeks\nviews:\n  - type: kanban\n    name: Board\n    columnWidth: 285\n    order: [file.name, country, days]\n    groupBy:\n      property: status\n    groupOrder: [Idea, Planned, Booked, Done]\n  - type: table\n    name: All\n    order: [file.name, country, days]\n",
    );
    w(
        "How columns form.canvas",
        r####"{"nodes":[
{"id":"g","type":"group","label":"Underground","x":-460,"y":-260,"width":380,"height":520,"color":"1"},
{"id":"h","type":"group","label":"In the open air","x":0,"y":-260,"width":900,"height":520,"color":"6"},
{"id":"a","type":"text","text":"### Magma\nMolten rock rises through cracks in the crust.","x":-420,"y":-200,"width":300,"height":140,"color":"1"},
{"id":"b","type":"text","text":"### Pressure\nGas bubbles push it **up and out**.","x":-420,"y":60,"width":300,"height":140,"color":"2"},
{"id":"c","type":"text","text":"### Lava flow\nIt pools, thick and still.","x":40,"y":60,"width":260,"height":140,"color":"2"},
{"id":"d","type":"text","text":"### Cooling\n- [x] The top goes solid\n- [x] The rock shrinks\n- [ ] Cracks start","x":40,"y":-200,"width":260,"height":190,"color":"5"},
{"id":"e","type":"text","text":"### Cracks\nThey meet at **120°** and dig down.","x":340,"y":-200,"width":240,"height":140,"color":"4"},
{"id":"f","type":"text","text":"### Columns\n$A = \\frac{3\\sqrt{3}}{2}s^2$","x":340,"y":60,"width":240,"height":140,"color":"6"},
{"id":"n","type":"file","file":"Giant's Causeway.md","x":630,"y":-200,"width":240,"height":190},
{"id":"o","type":"text","text":"> [!question] Next\n> Would it work on *Mars*?","x":630,"y":60,"width":240,"height":140}],
"edges":[{"id":"1","fromNode":"a","fromSide":"bottom","toNode":"b","toSide":"top"},{"id":"2","fromNode":"b","fromSide":"right","toNode":"c","toSide":"left","label":"eruption","color":"2"},{"id":"3","fromNode":"c","fromSide":"top","toNode":"d","toSide":"bottom"},{"id":"4","fromNode":"d","fromSide":"right","toNode":"e","toSide":"left"},{"id":"5","fromNode":"e","fromSide":"bottom","toNode":"f","toSide":"top","color":"6"},{"id":"6","fromNode":"f","fromSide":"right","toNode":"n","toSide":"left"},{"id":"7","fromNode":"n","fromSide":"bottom","toNode":"o","toSide":"top"}]}"####,
    );
    w("Talk.md", "# Written in stone\n\nWhat cooling lava teaches about patience.\n\n---\n\n## Three lessons\n\n1. Cool **slowly**\n2. Meet your neighbours at 120°\n3. Leave the least crack\n\n---\n\nThanks!\n");
    let global = dir.path().join("global.json");
    let mk = |file: &str, theme: &str| {
        w(".obsidian/appearance.json", &format!(r#"{{"theme":"{theme}"}}"#));
        let (vault, g) = (v.clone(), global.clone());
        let start = Startup::File(vault.clone(), vault.join(file));
        let mut h = Harness::builder().with_size(egui::vec2(1280.0, 800.0)).with_pixels_per_point(1.5).build_eframe(move |cc| {
            cc.egui_ctx.set_fonts(crate::ui::theme::fonts("", "", ""));
            EuropiumApp::with_global(cc, start, GlobalConfig::load_from(&g))
        });
        h.run_steps(6);
        h
    };
    // Rounded like a window.
    let save = |mut img: image::RgbaImage, name: &str| {
        let (w, h, r) = (img.width() as f32, img.height() as f32, 18.0f32);
        for (x, y, p) in img.enumerate_pixels_mut() {
            let (x, y) = (x as f32 + 0.5, y as f32 + 0.5);
            let (dx, dy) = ((r - x).max(x - (w - r)).max(0.0), (r - y).max(y - (h - r)).max(0.0));
            p.0[3] = (255.0 * (r + 0.5 - dx.hypot(dy)).clamp(0.0, 1.0)) as u8;
        }
        img.save(out.join(format!("{name}.png"))).unwrap();
    };
    let shot = |h: &mut Harness<'static, EuropiumApp>, name: &str| {
        h.run_steps(12);
        save(h.render().unwrap(), name);
    };
    // The same note, dark and light.
    for (theme, name) in [("obsidian", "editor"), ("moonstone", "editor-light")] {
        let mut h = mk("Columnar jointing.md", theme);
        ws(&mut h).right_open = true;
        ws(&mut h).left_open = true;
        shot(&mut h, name);
    }
    let mut h = mk("Columnar jointing.md", "obsidian");
    ws(&mut h).right_open = false;
    ws(&mut h).left_open = false;
    command(&mut h, "graph:open");
    ws(&mut h).graph.settle();
    h.run_steps(120);
    shot(&mut h, "graph");
    ws(&mut h).open_path("How columns form.canvas", true, None);
    shot(&mut h, "canvas");
    ws(&mut h).open_path("Trips.base", true, None);
    shot(&mut h, "bases");
    ws(&mut h).open_path("Columnar jointing.md", true, None);
    h.run_steps(4);
    command(&mut h, "command-palette:open");
    type_text(&mut h, "table");
    shot(&mut h, "palette");
    ws(&mut h).modal = None;
    // A web page, as designed.
    let html = r#"<!doctype html><html><head><title>The Field Guide to Basalt</title><style>
        body { margin: 0; font: 17px/1.6 sans-serif; background: #f6f4f0; color: #26242b }
        header { background: linear-gradient(120deg, #2a1f4d, #7a4fe0 60%, #ff8a5c); color: white; padding: 56px 72px 64px }
        header small { letter-spacing: 3px; opacity: .8 } h1 { font-size: 52px; line-height: 1.1; margin: 10px 0 14px }
        nav { display: flex; gap: 28px; padding: 18px 72px; background: white; border-bottom: 1px solid #e4e0da }
        nav a { color: #6a45c9; text-decoration: none; font-weight: bold }
        main { display: flex; gap: 24px; padding: 36px 72px } section { flex: 1; background: white; border-radius: 14px; padding: 22px 26px; border-top: 6px solid #7a4fe0 }
        section:nth-child(2) { border-color: #ff8a5c } section:nth-child(3) { border-color: #2fb59a } h2 { margin: 0 0 6px }
        </style></head><body><header><small>THE FIELD GUIDE TO</small><h1>Basalt</h1>The dark rock under every ocean, and how to read it.</header>
        <nav><a href="/a">Formation</a><a href="/b">Minerals</a><a href="/c">Places</a><a href="/d">Maps</a></nav>
        <main><section><h2>Fire</h2>Lava reaches the surface at well over a thousand degrees, and starts to cool at once.</section><section><h2>Crack</h2>Shrinking rock splits into columns, most of them with five or six sides.</section><section><h2>Sea</h2>Under water it swells into pillows, and new sea floor is made.</section></main></body></html>"#;
    let page = europium::html::to_markdown(html, "https://example.org/field-guide");
    ws(&mut h).web.insert("https://example.org/field-guide", Ok(page));
    ws(&mut h).open_web("https://example.org/field-guide", true);
    h.run_steps(2);
    command(&mut h, "webviewer:toggle-reader-mode");
    for _ in 0..80 {
        h.run_steps(1);
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    shot(&mut h, "web");
    let mut h = mk("Talk.md", "obsidian");
    command(&mut h, "slides:start");
    h.key_press(egui::Key::ArrowRight);
    shot(&mut h, "slides");
}

#[test]
fn search_options_and_scopes() {
    let f = fixture();
    fs::write(f.vault.join("Tasks.md"), "- [ ] call the plumber\n- [x] buy paint\n").unwrap();
    let mut h = open_file(&f, "Welcome.md");
    command(&mut h, "global-search:open");
    h.run_steps(3);
    // Focused and empty: the operators are offered.
    assert!(h.query_by_label("section:").is_some());
    h.get_by_label("section:").click();
    h.run_steps(3);
    assert_eq!(ws(&mut h).search.query, "section:()");
    ws(&mut h).search.query = "task-todo:plumber".into();
    ws(&mut h).search.dirty = true;
    h.run_steps(6);
    let paths: Vec<String> = ws(&mut h).search.results.iter().map(|r| r.path.clone()).collect();
    assert_eq!(paths, vec!["Tasks.md"]);
    ws(&mut h).search.query = "task-done:plumber".into();
    ws(&mut h).search.dirty = true;
    h.run_steps(6);
    assert!(ws(&mut h).search.results.is_empty());
}

#[test]
fn math_is_typeset() {
    let f = fixture();
    fs::write(
        f.vault.join("Math.md"),
        "Euler: $e^{i\\pi} + 1 = 0$ and $\\frac{a}{b}$ inline.\n\n$$\n\\int_0^\\infty e^{-x^2}\\,dx = \\frac{\\sqrt{\\pi}}{2} \\tag{1}\n$$\n\n$$\\begin{pmatrix} a & b \\\\ c & d \\end{pmatrix} \\quad \\sum_{k=1}^{n} k = \\frac{n(n+1)}{2}$$\n\n$$f(x) = \\begin{cases} x^2 & x \\ge 0 \\\\ -x & \\text{otherwise} \\end{cases}$$\n",
    )
    .unwrap();
    let mut h = open_file(&f, "Math.md");
    command(&mut h, "markdown:toggle-preview");
    h.run_steps(4);
    if let Ok(dir) = std::env::var("EUROPIUM_SHOT_DIR") {
        h.render().unwrap().save(std::path::Path::new(&dir).join("math.png")).unwrap();
    }
    for tex in ["e^{i\\pi} + 1 = 0", "\\frac{a}{b}"] {
        assert!(h.query_by_label(tex).is_some(), "inline {tex}");
    }
    assert!(h.query_by_label_contains("\\int_0^\\infty").is_some());
    // Source text is no longer shown as TeX.
    assert!(h.query_by_label_contains("$e^").is_none());
}

#[test]
fn mermaid_diagrams_render() {
    let f = fixture();
    fs::write(
        f.vault.join("Diagrams.md"),
        "```mermaid\nflowchart TD\n    A[Start] --> B{Is it working?}\n    B -->|Yes| C([Ship it])\n    B -->|No| D[Debug]\n    D --> B\n    subgraph Release\n      C --> E[(Archive)]\n    end\n```\n\n```mermaid\nsequenceDiagram\n    participant A as Alice\n    actor B as Bob\n    A->>B: Hello Bob\n    B-->>A: Hi Alice\n    Note over A,B: A note\n    loop Daily\n      A->>A: Think\n    end\n```\n\n```mermaid\npie\n  \"a\": 1\n```\n",
    )
    .unwrap();
    let mut h = open_file(&f, "Diagrams.md");
    command(&mut h, "markdown:toggle-preview");
    h.run_steps(4);
    if let Ok(dir) = std::env::var("EUROPIUM_SHOT_DIR") {
        h.render().unwrap().save(std::path::Path::new(&dir).join("mermaid.png")).unwrap();
    }
    assert_eq!(h.query_all_by_label("Diagram").count(), 2);
    // Unsupported types fall back to their source.
    assert!(h.query_by_label_contains("\"a\": 1").is_some());
}

#[test]
fn graph_settings_and_local_graph() {
    let f = fixture();
    fs::write(f.vault.join("Hub.md"), "[[Spoke A]] [[Spoke B]] [[Missing]] #topic\n").unwrap();
    fs::write(f.vault.join("Spoke A.md"), "[[Far]]\n").unwrap();
    fs::write(f.vault.join("Spoke B.md"), "back to [[Hub]]\n").unwrap();
    fs::write(f.vault.join("Far.md"), "end\n").unwrap();
    let mut h = open_file(&f, "Hub.md");
    command(&mut h, "graph:open");
    h.run_steps(4);
    // The settings panel opens from its gear and saves to graph.json.
    h.get_by_label("Open graph settings").click();
    h.run_steps(3);
    h.get_by_label("Filters").click();
    h.run_steps(3);
    h.get_by_label("Tags").click();
    h.run_steps(3);
    h.get_by_label("Groups").click();
    h.run_steps(3);
    h.get_by_label("New group").click();
    h.run_steps(6);
    let v: serde_json::Value = serde_json::from_str(&read(&f, ".obsidian/graph.json")).unwrap();
    assert_eq!(v["showTags"], true);
    assert_eq!(v["close"], false);
    assert_eq!(v["colorGroups"].as_array().unwrap().len(), 1);
    assert!(h.query_by_label_contains("notes ·").is_some());
    if let Ok(dir) = std::env::var("EUROPIUM_SHOT_DIR") {
        h.get_by_label("Display").click();
        h.run_steps(30);
        h.render().unwrap().save(std::path::Path::new(&dir).join("graph.png")).unwrap();
    }
    // Tags are now nodes.
    let summary = |h: &mut Harness<'static, EuropiumApp>| h.query_by_label_contains(" links").map(|n| { use egui_kittest::kittest::NodeT; n.accesskit_node().label().unwrap_or_default().to_string() }).unwrap();
    let with_tags = summary(&mut h);
    // A reopened graph reads the saved settings.
    ws(&mut h).graph = Default::default();
    h.run_steps(3);
    assert!(ws(&mut h).graph.opts.show_tags);
    assert_eq!(summary(&mut h), with_tags);
    // Local graph: depth 1 from Hub has Hub, both spokes and Missing,
    // not Far.
    let ctx = h.ctx.clone();
    ws(&mut h).open_path("Hub.md", false, None);
    h.run_steps(2);
    ws(&mut h).run_command("graph:open-local", &ctx);
    h.run_steps(6);
    assert!(h.query_by_label("Graph of Hub").is_some());
    let local = summary(&mut h);
    assert!(local.starts_with("4 notes"), "{local}");
}

#[test]
fn explorer_multi_select() {
    let f = fixture();
    for n in ["a1", "a2", "a3"] {
        fs::write(f.vault.join(format!("{n}.md")), "x").unwrap();
    }
    let mut h = open_file(&f, "Welcome.md");
    let click = |h: &mut Harness<'static, EuropiumApp>, label: &str, m: egui::Modifiers| {
        // The file list's row: the note open shows an embed of the same name.
        let rows = h.query_all_by_label(label);
        rows.min_by(|a, b| a.rect().left().total_cmp(&b.rect().left())).unwrap().click_modifiers(m);
        h.run_steps(3);
    };
    // Alt+click toggles; Shift+click extends from the anchor.
    click(&mut h, "a1", egui::Modifiers::ALT);
    click(&mut h, "a3", egui::Modifiers::SHIFT);
    let sel: Vec<String> = ws(&mut h).explorer.selected.iter().cloned().collect();
    assert_eq!(sel, vec!["a1.md", "a2.md", "a3.md"]);
    click(&mut h, "a2", egui::Modifiers::ALT);
    assert_eq!(ws(&mut h).explorer.selected.len(), 2);
    // New folder with selection.
    let items = europium_top_level(&mut h);
    ws(&mut h).actions.push(crate::ui::Action::NewFolderWith { parent: String::new(), items });
    ws(&mut h).explorer.clear_selection();
    h.run_steps(4);
    h.key_press(egui::Key::Escape);
    h.run_steps(3);
    assert!(f.vault.join("Untitled/a1.md").exists() && f.vault.join("Untitled/a3.md").exists());
    assert!(f.vault.join("a2.md").exists());
    // A plain click clears the selection; Delete asks for each file in turn.
    click(&mut h, "a2", egui::Modifiers::ALT);
    click(&mut h, "Ideas", egui::Modifiers::ALT);
    ws(&mut h).config.app.set("promptDelete", serde_json::Value::Bool(true)).unwrap();
    h.key_press(egui::Key::Delete);
    h.run_steps(3);
    assert!(h.query_by_label("Delete").is_some());
    assert_eq!(ws(&mut h).pending_deletes.len(), 1);
    h.get_by_label("Cancel").click();
    h.run_steps(4);
    // The second prompt follows the cancelled first.
    assert!(ws(&mut h).modal.is_some());
    assert!(ws(&mut h).pending_deletes.is_empty());
}

fn europium_top_level(h: &mut Harness<'static, EuropiumApp>) -> Vec<String> {
    crate::ui::explorer::top_level(&ws(h).explorer.selected)
}

#[test]
fn note_composer_merges_and_extracts() {
    let f = fixture();
    fs::write(f.vault.join("Src.md"), "---\ntags: [a]\n---\nsource text\n").unwrap();
    fs::write(f.vault.join("Dest.md"), "---\ntags: [b]\n---\ndest text\n").unwrap();
    fs::write(f.vault.join("Ref.md"), "see [[Src]]\n").unwrap();
    fs::write(f.vault.join("Long.md"), "intro\n## Part\npart text\n## Next\nnext\n").unwrap();
    let mut h = open_file(&f, "Src.md");
    // Merge: pick the note, confirm, and links follow the merged text.
    command(&mut h, "note-composer:merge-file");
    assert!(matches!(ws(&mut h).modal, Some(modals::Modal::Compose { .. })));
    type_text(&mut h, "Dest");
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
    assert!(h.query_by_label_contains("itself is then deleted").is_some());
    h.get_by_label("Merge").click();
    h.run_steps(4);
    assert!(!f.vault.join("Src.md").exists());
    assert_eq!(read(&f, "Dest.md"), "---\ntags:\n  - b\n  - a\n---\ndest text\n\nsource text\n");
    assert_eq!(read(&f, "Ref.md"), "see [[Dest]]\n");
    assert_eq!(ws(&mut h).active_file().as_deref(), Some("Dest.md"));

    // Extract a heading into a new note named after it (Ctrl+Enter).
    let text = read(&f, "Long.md");
    let at = text.find("## Part").unwrap();
    let r = ws(&mut h).extract_heading("Long.md", &text, at + 2).unwrap();
    assert_eq!(&text[r], "## Part\npart text");
    h.run_steps(2);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Enter);
    h.run_steps(4);
    assert_eq!(read(&f, "Part.md"), "## Part\npart text");
    assert_eq!(read(&f, "Long.md"), "intro\n[[Part]]\n## Next\nnext\n");
}

#[test]
fn file_recovery_restores_a_snapshot() {
    let f = fixture();
    fs::write(f.vault.join(".obsidian/file-recovery.json"), r#"{"intervalMinutes":0}"#).unwrap();
    let original = read(&f, "Ideas.md");
    let mut h = open_file(&f, "Ideas.md");
    std::thread::sleep(std::time::Duration::from_millis(5));
    ws(&mut h).buffer("Ideas.md").unwrap().set_text("oops, all gone\n".into());
    ws(&mut h).save("Ideas.md");
    assert_eq!(read(&f, "Ideas.md"), "oops, all gone\n");
    // Snapshots live outside the vault, beside the app's config.
    assert!(f.global.parent().unwrap().join("history").is_dir());

    command(&mut h, "file-recovery:open");
    h.run_steps(3);
    let year = jiff::ZonedDateTime::now().strftime("%Y").to_string();
    let row = || egui_kittest::kittest::By::new().role(egui::accesskit::Role::Button).label_contains(&year);
    let rows = h.query_all(row()).count();
    assert_eq!(rows, 2, "two snapshots listed");
    if let Some(dir) = std::env::var_os("EUROPIUM_SHOT_DIR") {
        h.get(egui_kittest::kittest::By::new().role(egui::accesskit::Role::Switch).label("Show changes")).click();
        h.run_steps(3);
        h.render().unwrap().save(std::path::Path::new(&dir).join("file-recovery.png")).unwrap();
        h.get(egui_kittest::kittest::By::new().role(egui::accesskit::Role::Switch).label("Show changes")).click();
        h.run_steps(3);
    }
    // The older snapshot is the file as it was when opened.
    h.query_all(row()).nth(1).unwrap().click();
    h.run_steps(3);
    h.get_by_label("Restore").click();
    h.run_steps(3);
    assert_eq!(read(&f, "Ideas.md"), original);
    assert_eq!(ws(&mut h).buffer("Ideas.md").unwrap().text, original);
    assert!(h.query_by_label_contains("Went back to").is_some());
}

#[test]
fn css_snippets_toggle_from_settings() {
    let f = fixture();
    fs::create_dir_all(f.vault.join(".obsidian/snippets")).unwrap();
    fs::write(f.vault.join(".obsidian/snippets/tint.css"), "body { --background-primary: #102030; }\n").unwrap();
    fs::write(f.vault.join(".obsidian/snippets/other.css"), "body { --text-normal: #ff0000; }\n").unwrap();
    let mut h = open_file(&f, "Welcome.md");
    let before = h.state().palette.bg_primary;
    command(&mut h, "app:open-settings");
    h.get_by_label("Appearance").click();
    h.run_steps(3);
    h.get_by_label("CSS snippets").click();
    h.run_steps(3);
    if let Some(dir) = std::env::var_os("EUROPIUM_SHOT_DIR") {
        h.render().unwrap().save(std::path::Path::new(&dir).join("snippets.png")).unwrap();
    }
    h.get_by_label("tint").click();
    h.run_steps(4);
    let appearance = read(&f, ".obsidian/appearance.json");
    assert!(appearance.contains("\"enabledCssSnippets\": [\n    \"tint\"\n  ]"), "{appearance}");
    assert_eq!(h.state().palette.bg_primary, egui::Color32::from_rgb(0x10, 0x20, 0x30));
    assert_ne!(before, h.state().palette.bg_primary);
    // Off again: back to the theme's colours.
    h.get_by_label("tint").click();
    h.run_steps(4);
    assert_eq!(h.state().palette.bg_primary, before);
}

#[test]
fn spellcheck_underlines_and_suggests() {
    let f = fixture();
    fs::write(f.vault.join(".obsidian/app.json"), r#"{"spellcheck":true,"showLineNumber":true}"#).unwrap();
    fs::write(f.vault.join("Typo.md"), "A wrold here\nsecond line\n").unwrap();
    let mut h = open_file(&f, "Typo.md");
    // The dictionary loads in the background.
    let custom = crate::ui::spell::custom_file(&ws(&mut h).config_home);
    for _ in 0..200 {
        if crate::ui::spell::with(&h.ctx.clone(), &custom, |_| ()).is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    h.run_steps(3);
    let id = editor::editor_id("Typo.md");
    let ctx = h.ctx.clone();
    let mut st = egui::TextEdit::load_state(&ctx, id).unwrap_or_default();
    st.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(4))));
    st.store(&ctx, id);
    ctx.memory_mut(|m| m.request_focus(id));
    h.run_steps(2);
    command(&mut h, "editor:context-menu");
    h.run_steps(3);
    if let Some(dir) = std::env::var_os("EUROPIUM_SHOT_DIR") {
        h.render().unwrap().save(std::path::Path::new(&dir).join("spellcheck.png")).unwrap();
    }
    assert!(h.query_by_label("Add to dictionary").is_some());
    h.get_by_label("world").click();
    h.run_steps(3);
    assert_eq!(ws(&mut h).buffer("Typo.md").unwrap().text, "A world here\nsecond line\n");
}

#[test]
fn vim_mode_edits() {
    let f = fixture();
    fs::write(f.vault.join(".obsidian/app.json"), r#"{"vimMode":true}"#).unwrap();
    fs::write(f.vault.join("Vim.md"), "one two\nthree\n").unwrap();
    let mut h = open_file(&f, "Vim.md");
    let id = editor::editor_id("Vim.md");
    let ctx = h.ctx.clone();
    let mut st = egui::TextEdit::load_state(&ctx, id).unwrap_or_default();
    st.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(0))));
    st.store(&ctx, id);
    ctx.memory_mut(|m| m.request_focus(id));
    h.run_steps(2);
    let text = |h: &mut Harness<'static, EuropiumApp>| ws(h).buffer("Vim.md").unwrap().text.clone();
    type_text(&mut h, "dw");
    assert_eq!(text(&mut h), "two\nthree\n");
    type_text(&mut h, "u");
    assert_eq!(text(&mut h), "one two\nthree\n");
    if let Some(dir) = std::env::var_os("EUROPIUM_SHOT_DIR") {
        h.render().unwrap().save(std::path::Path::new(&dir).join("vim.png")).unwrap();
    }
    // Insert mode types; Escape returns to normal mode.
    type_text(&mut h, "A!");
    h.key_press(egui::Key::Escape);
    h.run_steps(2);
    assert_eq!(text(&mut h), "one two!\nthree\n");
    assert_eq!(ws(&mut h).editor.vim.mode, europium::vim::Mode::Normal);
    type_text(&mut h, "jdd");
    assert_eq!(text(&mut h), "one two!\n");
    // Plain letters in normal mode are commands, never text.
    type_text(&mut h, "zq");
    assert_eq!(text(&mut h), "one two!\n");
    // Replace mode types over the text; `.` does it again.
    type_text(&mut h, "gg0Rab");
    h.key_press(egui::Key::Escape);
    h.run_steps(2);
    assert_eq!(text(&mut h), "abe two!\n");
    // Ctrl+V starts a block though there is nothing to paste: all the app
    // gets then is V coming up.
    let ctrl = egui::Modifiers { ctrl: true, command: true, ..Default::default() };
    h.event(egui::Event::ModifiersChanged(ctrl));
    h.event(egui::Event::Key { key: egui::Key::V, physical_key: None, pressed: false, repeat: false, modifiers: ctrl });
    h.event(egui::Event::ModifiersChanged(Default::default()));
    h.run_steps(2);
    assert_eq!(ws(&mut h).editor.vim.mode, europium::vim::Mode::VisualBlock);
    h.key_press(egui::Key::Escape);
    h.run_steps(2);
    // With something to paste it starts once, not again as V comes up.
    h.event(egui::Event::ModifiersChanged(ctrl));
    h.event(egui::Event::Paste("x".into()));
    h.event(egui::Event::Key { key: egui::Key::V, physical_key: None, pressed: false, repeat: false, modifiers: ctrl });
    h.event(egui::Event::ModifiersChanged(Default::default()));
    h.run_steps(2);
    assert_eq!(ws(&mut h).editor.vim.mode, europium::vim::Mode::VisualBlock);
    h.key_press(egui::Key::Escape);
    h.run_steps(2);
    type_text(&mut h, "0:");
    h.run_steps(2);
    type_text(&mut h, "s/[ae]/X/gc");
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
    assert!(h.query_by_label("replace with X (y/n/a/q/l)").is_some());
    type_text(&mut h, "ny");
    assert_eq!(text(&mut h), "abX two!\n");
    assert!(h.query_by_label("replace with X (y/n/a/q/l)").is_none());
}

#[test]
fn stacked_tabs() {
    let f = fixture();
    let mut h = open_file(&f, "Welcome.md");
    for p in ["Ideas.md", "Orphan.md"] {
        ws(&mut h).open_path(p, true, None);
        h.run_steps(2);
    }
    command(&mut h, "workspace:toggle-stacked-tabs");
    h.run_steps(20);
    assert!(ws(&mut h).stacked);
    if let Some(dir) = std::env::var_os("EUROPIUM_SHOT_DIR") {
        h.render().unwrap().save(std::path::Path::new(&dir).join("stacked.png")).unwrap();
    }
    // Spines stand in for the tab headers; pressing one activates its tab.
    let spine = egui_kittest::kittest::By::new().role(egui::accesskit::Role::Tab).label("Welcome");
    h.get(spine).click();
    h.run_steps(20);
    assert_eq!(ws(&mut h).active_file().as_deref(), Some("Welcome.md"));
    ws(&mut h).save_session();
    let layout = read(&f, ".obsidian/europium-workspace.json");
    assert!(layout.contains("\"stacked\": true"), "{layout}");
    command(&mut h, "workspace:toggle-stacked-tabs");
    assert!(!ws(&mut h).stacked);
}

fn click_at(h: &mut Harness<'static, EuropiumApp>, pos: egui::Pos2) {
    let ev = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
    h.event(egui::Event::PointerMoved(pos));
    h.event(ev(true));
    h.run_steps(1);
    h.event(ev(false));
    h.run_steps(3);
}

#[test]
fn live_preview_renders_and_clicks() {
    use crate::ui::live::Kind;
    let f = fixture();
    fs::write(f.vault.join(".obsidian/app.json"), r#"{"livePreview":true}"#).unwrap();
    fs::write(f.vault.join("Live.md"), "# Title\n\nSome **bold** and [[Ideas|my ideas]] here.\n\n- one\n- [ ] task\n- [x] done\n\n> quoted\n\n---\n\n```rust\nfn main() {}\n```\nend\n").unwrap();
    let mut h = open_file(&f, "Live.md");
    h.run_steps(3);
    if let Some(dir) = std::env::var_os("EUROPIUM_SHOT_DIR") {
        h.render().unwrap().save(std::path::Path::new(&dir).join("live.png")).unwrap();
    }
    let drawn = ws(&mut h).editor.lp_drawn.clone();
    let kinds: Vec<Kind> = drawn.iter().map(|d| d.0).filter(|k| *k != Kind::Code).collect();
    assert_eq!(kinds, vec![Kind::Bullet, Kind::Task(false), Kind::Task(true), Kind::Quote, Kind::Rule]);
    let bullet = drawn[0].1.center();
    let task = drawn.iter().find(|d| d.0 == Kind::Task(false)).unwrap().1.center();
    // A click on the checkbox ticks the task, and leaves the syntax hidden.
    click_at(&mut h, task);
    assert!(ws(&mut h).buffer("Live.md").unwrap().text.contains("- [x] task"));
    assert!(ws(&mut h).editor.lp_drawn.iter().any(|d| d.0 == Kind::Task(true) && d.1.center() == task));
    // A click on a rendered link follows it: "my ideas" sits two rows up.
    click_at(&mut h, bullet + egui::vec2(150.0, -44.0));
    h.run_steps(3);
    assert_eq!(ws(&mut h).active_file().as_deref(), Some("Ideas.md"));
    // Back in the note, the cursor on a task line shows its syntax.
    ws(&mut h).open_path("Live.md", false, None);
    h.run_steps(3);
    let text = ws(&mut h).buffer("Live.md").unwrap().text.clone();
    let id = editor::editor_id("Live.md");
    let ctx = h.ctx.clone();
    let mut st = egui::TextEdit::load_state(&ctx, id).unwrap_or_default();
    let c = text[..text.find("task").unwrap()].chars().count();
    st.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(c - 2))));
    st.store(&ctx, id);
    ctx.memory_mut(|m| m.request_focus(id));
    h.run_steps(3);
    if let Some(dir) = std::env::var_os("EUROPIUM_SHOT_DIR") {
        h.render().unwrap().save(std::path::Path::new(&dir).join("live_reveal.png")).unwrap();
    }
    let tasks = ws(&mut h).editor.lp_drawn.iter().filter(|d| matches!(d.0, Kind::Task(_))).count();
    assert_eq!(tasks, 1);
}

#[test]
fn split_tab_groups() {
    let f = fixture();
    let mut h = open_file(&f, "Welcome.md");
    command(&mut h, "workspace:split-vertical");
    h.run_steps(3);
    assert!(ws(&mut h).groups.is_split());
    // The new group shows the same note; both are drawn without id clashes.
    assert_eq!(ws(&mut h).active_file().as_deref(), Some("Welcome.md"));
    ws(&mut h).open_path("Ideas.md", false, None);
    h.run_steps(3);
    command(&mut h, "workspace:split-horizontal");
    h.run_steps(3);
    if let Some(dir) = std::env::var_os("EUROPIUM_SHOT_DIR") {
        h.render().unwrap().save(std::path::Path::new(&dir).join("splits.png")).unwrap();
    }
    assert_eq!(ws(&mut h).groups.leaves().len(), 3);
    let tabs = |h: &Harness<'static, EuropiumApp>, l: &str| h.query_all(egui_kittest::kittest::By::new().role(Role::Tab).label(l)).count();
    assert_eq!((tabs(&h, "Welcome"), tabs(&h, "Ideas")), (1, 2));
    // Focus moves between groups by direction.
    command(&mut h, "editor:focus-left");
    assert_eq!(ws(&mut h).active_file().as_deref(), Some("Welcome.md"));
    command(&mut h, "editor:focus-right");
    assert_eq!(ws(&mut h).active_file().as_deref(), Some("Ideas.md"));
    command(&mut h, "editor:focus-bottom");
    assert_eq!(ws(&mut h).active_file().as_deref(), Some("Ideas.md"));
    // Clicking a tab in another group focuses that group.
    h.get(egui_kittest::kittest::By::new().role(Role::Tab).label("Welcome")).click();
    h.run_steps(3);
    assert_eq!(ws(&mut h).active_file().as_deref(), Some("Welcome.md"));
    // A tab dragged onto another group's tab bar moves there.
    let leaves = ws(&mut h).groups.leaves();
    ws(&mut h).move_tab((leaves[2], 0), (leaves[0], 1));
    h.run_steps(3);
    assert_eq!(ws(&mut h).groups.leaves().len(), 2);
    assert_eq!(ws(&mut h).tabs.len(), 2);
    assert_eq!(ws(&mut h).active_file().as_deref(), Some("Ideas.md"));
    command(&mut h, "workspace:split-horizontal");
    // The layout survives a restart.
    ws(&mut h).save_session();
    let layout = read(&f, ".obsidian/europium-workspace.json");
    assert!(layout.contains("\"groups\""), "{layout}");
    drop(h);
    let mut h = open_file(&f, "Welcome.md");
    h.run_steps(3);
    assert_eq!(ws(&mut h).groups.leaves().len(), 3);
    // Closing a group's last tab closes the group.
    command(&mut h, "editor:focus-right");
    command(&mut h, "workspace:close");
    assert_eq!(ws(&mut h).groups.leaves().len(), 2);
    command(&mut h, "workspace:close-tab-group");
    assert!(!ws(&mut h).groups.is_split());
}

#[test]
fn drag_tab_between_groups() {
    let f = fixture();
    let mut h = open_file(&f, "Welcome.md");
    ws(&mut h).open_path("Ideas.md", true, None);
    h.run_steps(2);
    command(&mut h, "workspace:split-vertical");
    h.run_steps(3);
    let tab = |h: &Harness<'static, EuropiumApp>, l: &str| h.get_all(egui_kittest::kittest::By::new().role(Role::Tab).label(l)).map(|n| n.rect()).collect::<Vec<_>>();
    // Welcome sits in the left group only; drag it to the right group's bar.
    let from = tab(&h, "Welcome")[0];
    let right_bar = egui::pos2(1000.0, from.center().y);
    let start = from.center();
    let btn = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
    h.event(egui::Event::PointerMoved(start));
    h.event(btn(start, true));
    h.run_steps(1);
    for k in 1..=10 {
        h.event(egui::Event::PointerMoved(start + (right_bar - start) * (k as f32 / 10.0)));
        h.run_steps(1);
    }
    h.event(btn(right_bar, false));
    h.run_steps(4);
    assert_eq!(ws(&mut h).active_file().as_deref(), Some("Welcome.md"));
    assert_eq!(ws(&mut h).tabs.len(), 2);
    assert!(ws(&mut h).groups.is_split());
}

#[test]
fn page_preview_on_hover() {
    let f = fixture();
    let mut h = open_file(&f, "Welcome.md");
    command(&mut h, "markdown:toggle-preview");
    h.run_steps(3);
    let link = h.get_all(egui_kittest::kittest::By::new().role(Role::Link).label("Ideas > Later")).next().unwrap().rect();
    h.event(egui::Event::PointerMoved(link.center()));
    h.run_steps(30);
    if let Some(dir) = std::env::var_os("EUROPIUM_SHOT_DIR") {
        h.render().unwrap().save(std::path::Path::new(&dir).join("page_preview.png")).unwrap();
    }
    let tip = egui_kittest::kittest::By::new().role(Role::Tooltip).label("Ideas");
    assert!(h.query(tip.clone()).is_some());
    // It stays while the pointer moves into it, and goes once it leaves.
    let pop = h.get(tip.clone()).rect().center();
    h.event(egui::Event::PointerMoved(pop));
    h.run_steps(30);
    assert!(h.query(tip.clone()).is_some());
    h.event(egui::Event::PointerMoved(egui::pos2(5.0, 790.0)));
    h.run_steps(40);
    assert!(h.query(tip).is_none());
}

#[test]
fn properties_form_edits_frontmatter() {
    let f = fixture();
    fs::write(f.vault.join(".obsidian/app.json"), r#"{"livePreview":true}"#).unwrap();
    fs::write(f.vault.join("Plain.md"), "Just text\n").unwrap();
    fs::write(f.vault.join("Props.md"), "---\ntitle: Hello\ntags:\n  - one\ndone: false\n---\nBody text\n").unwrap();
    let mut h = open_file(&f, "Props.md");
    h.run_steps(3);
    if let Some(dir) = std::env::var_os("EUROPIUM_SHOT_DIR") {
        h.render().unwrap().save(std::path::Path::new(&dir).join("properties.png")).unwrap();
    }
    let text = |h: &mut Harness<'static, EuropiumApp>| ws(h).buffer("Props.md").unwrap().text.clone();
    // The checkbox toggles the value.
    h.get(egui_kittest::kittest::By::new().role(Role::CheckBox)).click();
    h.run_steps(3);
    assert!(text(&mut h).contains("done: true"), "{}", text(&mut h));
    // A tag pill can be removed, and a new one typed.
    h.get_by_label("Remove one").click();
    h.run_steps(3);
    assert!(text(&mut h).contains("tags:\n"), "{}", text(&mut h));
    assert!(!text(&mut h).contains("- one"));
    // "Add property" asks for a key, then adds it.
    h.get_by_label("Add property").click();
    h.run_steps(3);
    type_text(&mut h, "status");
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
    assert!(text(&mut h).contains("status:"), "{}", text(&mut h));
    // The body stays editable below; the YAML is not shown as text.
    assert!(text(&mut h).ends_with("---\nBody text\n"));
    // "Add file property" on a note without any starts the block.
    ws(&mut h).open_path("Plain.md", false, None);
    h.run_steps(3);
    let id = editor::editor_id("Plain.md");
    h.ctx.memory_mut(|m| m.request_focus(id));
    h.run_steps(2);
    command(&mut h, "markdown:add-metadata-property");
    h.run_steps(3);
    type_text(&mut h, "rating");
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
    assert_eq!(ws(&mut h).buffer("Plain.md").unwrap().text, "---\nrating:\n---\nJust text\n");
}

#[test]
fn popout_windows() {
    let f = fixture();
    let mut h = open_file(&f, "Welcome.md");
    ws(&mut h).open_path("Ideas.md", true, None);
    h.run_steps(2);
    command(&mut h, "workspace:open-in-new-window");
    h.run_steps(4);
    assert_eq!(ws(&mut h).groups.windows.len(), 1);
    assert_eq!(ws(&mut h).active_file().as_deref(), Some("Ideas.md"));
    if let Some(dir) = std::env::var_os("EUROPIUM_SHOT_DIR") {
        h.render().unwrap().save(std::path::Path::new(&dir).join("popout.png")).unwrap();
    }
    let tabs = |h: &Harness<'static, EuropiumApp>, l: &str| h.query_all(egui_kittest::kittest::By::new().role(Role::Tab).label(l)).count();
    assert_eq!(tabs(&h, "Ideas"), 2);
    // Edits in the window reach the same note everywhere.
    let main = ws(&mut h).groups.leaves()[0];
    ws(&mut h).focus_group(main);
    assert_eq!(ws(&mut h).active_file().as_deref(), Some("Ideas.md"));
    // "Move to new window" takes the tab out of the main window.
    command(&mut h, "workspace:move-to-new-window");
    h.run_steps(4);
    assert_eq!(ws(&mut h).groups.windows.len(), 2);
    assert_eq!(tabs(&h, "Ideas"), 2);
    // Windows come back after a restart.
    ws(&mut h).save_session();
    drop(h);
    let mut h = open_file(&f, "Welcome.md");
    h.run_steps(4);
    assert_eq!(ws(&mut h).groups.windows.len(), 2);
    // Closing a window's last tab closes the window.
    let w = ws(&mut h).groups.windows[0];
    ws(&mut h).focus_group(w);
    command(&mut h, "workspace:close");
    assert_eq!(ws(&mut h).groups.windows.len(), 1);
    command(&mut h, "workspace:close-all");
    assert!(ws(&mut h).groups.windows.is_empty());
}

#[test]
fn canvas_view_edits() {
    let f = fixture();
    fs::write(
        f.vault.join("Board.canvas"),
        r#"{"nodes":[{"id":"a","type":"text","text":"**Hello** card","x":0,"y":0,"width":250,"height":80,"color":"4"},{"id":"b","type":"file","file":"Ideas.md","x":400,"y":0,"width":400,"height":300},{"id":"g","type":"group","label":"Group","x":-40,"y":-40,"width":900,"height":400}],"edges":[{"id":"e","fromNode":"a","fromSide":"right","toNode":"b","toSide":"left","label":"see"}]}"#,
    )
    .unwrap();
    let mut h = open_file(&f, "Board.canvas");
    h.run_steps(4);
    if let Some(dir) = std::env::var_os("EUROPIUM_SHOT_DIR") {
        h.render().unwrap().save(std::path::Path::new(&dir).join("canvas.png")).unwrap();
    }
    let text = |h: &mut Harness<'static, EuropiumApp>| ws(h).buffer("Board.canvas").unwrap().text.clone();
    // Cards and the connection are there.
    let card = h.get(egui_kittest::kittest::By::new().role(Role::Group).label("Canvas card **Hello** card")).rect();
    assert!(h.query_by_label("Connection see").is_some());
    // Dragging a card moves it.
    let start = card.center();
    let btn = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
    h.event(egui::Event::PointerMoved(start));
    h.event(btn(start, true));
    h.run_steps(1);
    for k in 1..=5 {
        h.event(egui::Event::PointerMoved(start + egui::vec2(0.0, 20.0 * k as f32)));
        h.run_steps(1);
    }
    h.event(btn(start + egui::vec2(0.0, 100.0), false));
    h.run_steps(3);
    let c = europium::canvas::Canvas::parse(&text(&mut h));
    assert!(c.node("a").unwrap().y > 10.0, "{}", text(&mut h));
    // "Add card" makes a card to type into; it stays once it has text.
    h.get_by_label("Add card").click();
    h.run_steps(3);
    type_text(&mut h, "New idea");
    h.key_press(egui::Key::Escape);
    h.run_steps(3);
    let c = europium::canvas::Canvas::parse(&text(&mut h));
    assert_eq!(c.nodes.len(), 4);
    assert!(c.nodes.iter().any(|n| n.kind == europium::canvas::Kind::Text("New idea".into())));
    // Delete removes the selected card and its connection.
    let card = h.get(egui_kittest::kittest::By::new().role(Role::Group).label("Canvas card **Hello** card")).rect();
    h.event(egui::Event::PointerMoved(card.center()));
    h.event(btn(card.center(), true));
    h.event(btn(card.center(), false));
    h.run_steps(2);
    h.key_press(egui::Key::Delete);
    h.run_steps(3);
    let c = europium::canvas::Canvas::parse(&text(&mut h));
    assert!(c.node("a").is_none() && c.edges.is_empty(), "{}", text(&mut h));
}

#[test]
fn base_view_queries_and_edits() {
    let f = fixture();
    fs::create_dir_all(f.vault.join("Books")).unwrap();
    fs::write(f.vault.join("Books/Dune.md"), "---\ntags: [book]\npages: 600\nstatus: read\n---\nSpice.\n").unwrap();
    fs::write(f.vault.join("Books/Emma.md"), "---\ntags: [book]\npages: 400\nstatus: unread\n---\n").unwrap();
    fs::write(f.vault.join("Books/Hobbit.md"), "---\ntags: [book]\npages: 300\n---\n").unwrap();
    fs::write(
        f.vault.join("Books.base"),
        "filters:\n  and:\n    - file.hasTag(\"book\")\nformulas:\n  half: \"pages / 2\"\nproperties:\n  formula.half:\n    displayName: Half\nviews:\n  - type: table\n    name: Shelf\n    order: [file.name, pages, status, formula.half]\n    sort:\n      - property: pages\n        direction: DESC\n  - type: cards\n    name: Cards\n    order: [file.name, status]\n",
    )
    .unwrap();
    let mut h = open_file(&f, "Books.base");
    h.run_steps(4);
    if let Some(dir) = std::env::var_os("EUROPIUM_SHOT_DIR") {
        h.render().unwrap().save(std::path::Path::new(&dir).join("base.png")).unwrap();
    }
    // Three books, biggest first; the formula is computed.
    let y = |h: &Harness<'static, EuropiumApp>, s: &str| h.get_by_label(s).rect().center().y;
    assert!(y(&h, "Dune") < y(&h, "Emma") && y(&h, "Emma") < y(&h, "Hobbit"));
    assert!(h.query_by_label("Welcome").is_none() || h.query_all_by_label("Welcome").count() == 1);
    assert!(h.query_by_label("150").is_some());
    // Clicking a column header sorts by it and writes the sort back.
    h.get(egui_kittest::kittest::By::new().role(Role::ColumnHeader).label("file name")).click();
    h.run_steps(3);
    assert!(y(&h, "Dune") < y(&h, "Emma") && y(&h, "Emma") < y(&h, "Hobbit"));
    let text = fs::read_to_string(f.vault.join("Books.base")).unwrap();
    assert!(text.contains("property: file.name"), "{text}");
    // Editing a cell writes the note's property.
    h.get(egui_kittest::kittest::By::new().role(Role::Cell).label("Hobbit status")).click();
    h.run_steps(3);
    type_text(&mut h, "reading");
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
    let note = fs::read_to_string(f.vault.join("Books/Hobbit.md")).unwrap();
    assert!(note.contains("status: reading"), "{note}");
    // The cards view.
    h.get_by_label("Shelf").click();
    h.run_steps(2);
    h.get_by_label("Cards").click();
    h.run_steps(3);
    assert!(h.query_by_label("Card Dune").is_some());
    if let Some(dir) = std::env::var_os("EUROPIUM_SHOT_DIR") {
        h.render().unwrap().save(std::path::Path::new(&dir).join("base-cards.png")).unwrap();
    }
}

#[test]
fn live_preview_shows_image_embeds() {
    use crate::ui::live::Kind;
    let f = fixture();
    fs::write(f.vault.join(".obsidian/app.json"), r#"{"livePreview":true}"#).unwrap();
    fs::write(f.vault.join("Pics.md"), "Before\n\n![[swatch.png|120]]\n\nAfter\n").unwrap();
    let mut h = open_file(&f, "Pics.md");
    // The image loads in the background.
    let mut img = None;
    for _ in 0..50 {
        h.run_steps(2);
        img = ws(&mut h).editor.lp_drawn.iter().find(|d| d.0 == Kind::Embed).map(|d| d.1);
        if img.is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let img = img.expect("the embed is drawn as an image");
    assert_eq!(img.width(), 120.0);
    if let Some(dir) = std::env::var_os("EUROPIUM_SHOT_DIR") {
        h.run_steps(2);
        h.render().unwrap().save(std::path::Path::new(&dir).join("live-image.png")).unwrap();
    }
    // With the cursor on it, the embed shows as text again.
    let id = editor::editor_id("Pics.md");
    let ctx = h.ctx.clone();
    let mut st = egui::TextEdit::load_state(&ctx, id).unwrap_or_default();
    st.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(10))));
    st.store(&ctx, id);
    ctx.memory_mut(|m| m.request_focus(id));
    h.run_steps(3);
    assert!(!ws(&mut h).editor.lp_drawn.iter().any(|d| d.0 == Kind::Embed));
}

#[test]
fn base_code_block_in_note() {
    let f = fixture();
    fs::write(f.vault.join("Ideas.md"), "---\nstatus: open\n---\nBack to [[Hub]].\n").unwrap();
    fs::write(f.vault.join("Welcome.md"), "---\nstatus: done\n---\nSee [[Hub]].\n").unwrap();
    fs::write(f.vault.join("Hub.md"), "# Hub\n\n```base\nfilters: 'file.hasLink(this.file)'\nviews:\n  - type: table\n    order: [file.name, status]\n```\n").unwrap();
    let mut h = open_file(&f, "Hub.md");
    command(&mut h, "markdown:toggle-preview");
    h.run_steps(4);
    if let Some(dir) = std::env::var_os("EUROPIUM_SHOT_DIR") {
        h.render().unwrap().save(std::path::Path::new(&dir).join("base-embed.png")).unwrap();
    }
    // The notes linking here, nothing else.
    assert!(h.query_by_label("2 results").is_some());
    // The match in the note, not in the file list.
    let y = |h: &Harness<'static, EuropiumApp>, s: &str| h.query_all_by_label(s).map(|n| n.rect()).max_by(|a, b| a.left().total_cmp(&b.left())).unwrap().center().y;
    assert!(y(&h, "Ideas") < y(&h, "Welcome"));
    // Sorting by a column changes the order without touching the note.
    let head = egui_kittest::kittest::By::new().role(Role::ColumnHeader).label("file name");
    h.get(head.clone()).click();
    h.run_steps(2);
    h.get(head).click();
    h.run_steps(3);
    assert!(y(&h, "Welcome") < y(&h, "Ideas"));
    assert!(fs::read_to_string(f.vault.join("Hub.md")).unwrap().contains("order: [file.name, status]\n```"));
}

#[test]
fn base_code_block_in_live_preview() {
    let f = fixture();
    fs::write(f.vault.join(".obsidian/app.json"), r#"{"livePreview":true}"#).unwrap();
    fs::write(f.vault.join("Ideas.md"), "---\nstatus: open\n---\nBack to [[Hub]].\n").unwrap();
    fs::write(f.vault.join("Hub.md"), "Intro\n\n```base\nfilters: 'file.hasLink(this.file)'\nviews:\n  - type: table\n    order: [file.name, status]\n```\nAfter\n").unwrap();
    let mut h = open_file(&f, "Hub.md");
    h.run_steps(5);
    if let Some(dir) = std::env::var_os("EUROPIUM_SHOT_DIR") {
        h.render().unwrap().save(std::path::Path::new(&dir).join("base-embed-lp.png")).unwrap();
    }
    assert!(h.query_by_label("1 result").is_some());
    // With the cursor inside, the block is code again.
    let id = editor::editor_id("Hub.md");
    let ctx = h.ctx.clone();
    let mut st = egui::TextEdit::load_state(&ctx, id).unwrap_or_default();
    st.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(20))));
    st.store(&ctx, id);
    ctx.memory_mut(|m| m.request_focus(id));
    h.run_steps(3);
    assert!(h.query_by_label("1 result").is_none());
}

#[test]
fn base_commands() {
    let f = fixture();
    fs::write(f.vault.join("Ideas.md"), "---\nstatus: \"open, soon\"\n---\n").unwrap();
    fs::write(f.vault.join("All.base"), "filters: 'file.ext == \"md\"'\nviews:\n  - type: table\n    name: Notes\n    order: [file.name, status]\n").unwrap();
    let mut h = open_file(&f, "All.base");
    h.run_steps(3);
    // Copy the table: a header row and one row per note.
    let w = ws(&mut h);
    let tsv = super::bases::table_text(w, "All.base", '\t').unwrap();
    assert!(tsv.starts_with("file name\tstatus\n"), "{tsv}");
    assert!(tsv.contains("Ideas\topen, soon"), "{tsv}");
    let csv = super::bases::table_text(w, "All.base", ',').unwrap();
    assert!(csv.contains("Ideas,\"open, soon\""), "{csv}");
    // Add a view: it is saved and shown.
    command(&mut h, "bases:add-view");
    h.run_steps(3);
    let text = fs::read_to_string(f.vault.join("All.base")).unwrap();
    assert!(text.contains("name: Notes") && text.contains("name: Table"), "{text}");
    assert!(h.query_by_label("Table").is_some());
    // Insert a base into a note.
    ws(&mut h).open_path("Orphan.md", false, None);
    h.run_steps(2);
    command(&mut h, "bases:insert");
    h.run_steps(2);
    assert!(ws(&mut h).buffer("Orphan.md").unwrap().text.contains("```base\nviews:\n  - type: table\n    name: Table\n"));
}

#[test]
fn base_filter_editor() {
    let f = fixture();
    fs::write(f.vault.join("Ideas.md"), "---\nstatus: open\n---\n").unwrap();
    fs::write(f.vault.join("Welcome.md"), "---\nstatus: done\n---\n").unwrap();
    fs::write(f.vault.join("All.base"), "filters: 'file.ext == \"md\"'\nviews:\n  - type: table\n    name: Notes\n    order: [file.name, status]\n").unwrap();
    let mut h = open_file(&f, "All.base");
    h.run_steps(3);
    assert!(h.query_by_label("1 result").is_none());
    h.get_by_label("Filter").click();
    h.run_steps(2);
    // "All views" shows the file's filter.
    assert!(h.query_by_label("All views 1").is_some());
    // The first "Add filter" is this view's.
    let add = h.query_all_by_label("Add filter").map(|n| n.rect()).min_by(|a, b| a.top().total_cmp(&b.top())).unwrap();
    click_at(&mut h, add.center());
    h.run_steps(2);
    h.get_by_label("This view 1").click();
    h.run_steps(1);
    type_text(&mut h, "status == \"open\"");
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
    if let Some(dir) = std::env::var_os("EUROPIUM_SHOT_DIR") {
        h.render().unwrap().save(std::path::Path::new(&dir).join("base-filter.png")).unwrap();
    }
    let text = fs::read_to_string(f.vault.join("All.base")).unwrap();
    assert!(text.contains("status == \"open\""), "{text}");
    assert!(h.query_by_label("1 result").is_some());
}

#[test]
fn canvas_box_select_and_vault_cards() {
    let f = fixture();
    fs::write(
        f.vault.join("Board.canvas"),
        r#"{"nodes":[{"id":"a","type":"text","text":"One","x":0,"y":0,"width":200,"height":60},{"id":"b","type":"text","text":"Two","x":300,"y":0,"width":200,"height":60}]}"#,
    )
    .unwrap();
    let mut h = open_file(&f, "Board.canvas");
    h.run_steps(4);
    let text = |h: &mut Harness<'static, EuropiumApp>| europium::canvas::Canvas::parse(&ws(h).buffer("Board.canvas").unwrap().text.clone());
    let card = |h: &Harness<'static, EuropiumApp>, l: &str| h.get(egui_kittest::kittest::By::new().role(Role::Group).label(l)).rect();
    // A box around both cards selects them; a group then wraps them.
    let (a, b) = (card(&h, "Canvas card One"), card(&h, "Canvas card Two"));
    let start = a.left_top() - egui::vec2(30.0, 30.0);
    let end = b.right_bottom() + egui::vec2(30.0, 30.0);
    let btn = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
    h.event(egui::Event::PointerMoved(start));
    h.event(btn(start, true));
    h.run_steps(1);
    for k in 1..=5 {
        h.event(egui::Event::PointerMoved(start + (end - start) * (k as f32 / 5.0)));
        h.run_steps(1);
    }
    h.event(btn(end, false));
    h.run_steps(2);
    // Nothing moved: the box did not pan the board.
    assert_eq!(card(&h, "Canvas card One"), a);
    h.get_by_label("Create group").click();
    h.run_steps(3);
    let c = text(&mut h);
    let g = c.nodes.iter().find(|n| n.is_group()).expect("a group");
    assert!(c.nodes.iter().filter(|n| !n.is_group()).all(|n| g.encloses(n)));
    // Fitted to the selection (both cards plus a margin), not a default size.
    assert_eq!((g.x, g.w), (-30.0, 560.0));
    // Add a note from the vault.
    h.get_by_label("Add note from vault").click();
    h.run_steps(2);
    type_text(&mut h, "Ideas");
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
    let c = text(&mut h);
    assert!(c.nodes.iter().any(|n| n.kind == europium::canvas::Kind::File { file: "Ideas.md".into(), subpath: String::new() }));
    assert!(h.query_by_label("Find a file").is_none());
}

#[test]
fn base_summaries() {
    let f = fixture();
    fs::create_dir_all(f.vault.join("Books")).unwrap();
    fs::write(f.vault.join("Books/Dune.md"), "---\npages: 600\n---\n").unwrap();
    fs::write(f.vault.join("Books/Emma.md"), "---\npages: 400\n---\n").unwrap();
    fs::write(f.vault.join("Books.base"), "filters: 'file.inFolder(\"Books\")'\nviews:\n  - type: table\n    name: Shelf\n    order: [file.name, pages]\n").unwrap();
    let mut h = open_file(&f, "Books.base");
    h.run_steps(3);
    // Right-click the column: Summarize... > Sum.
    let head = h.get(egui_kittest::kittest::By::new().role(Role::ColumnHeader).label("pages")).rect().center();
    h.event(egui::Event::PointerMoved(head));
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton { pos: head, button: egui::PointerButton::Secondary, pressed, modifiers: egui::Modifiers::NONE });
    }
    h.run_steps(2);
    h.get_by_label("Summarize...").hover();
    h.run_steps(2);
    h.get_by_label("Sum").click();
    h.run_steps(3);
    let text = fs::read_to_string(f.vault.join("Books.base")).unwrap();
    assert!(text.contains("summaries:\n    pages: Sum"), "{text}");
    assert!(h.query_by_label("pages Sum 1000").is_some());
    // The summary cell changes it.
    h.get_by_label("pages Sum 1000").click();
    h.run_steps(2);
    h.get_by_label("Average").click();
    h.run_steps(3);
    assert!(h.query_by_label("pages Average 500").is_some());
    if let Some(dir) = std::env::var_os("EUROPIUM_SHOT_DIR") {
        h.render().unwrap().save(std::path::Path::new(&dir).join("base-summary.png")).unwrap();
    }
}

#[test]
fn base_new_item() {
    let f = fixture();
    fs::create_dir_all(f.vault.join("Books")).unwrap();
    fs::write(f.vault.join("Books.base"), "filters:\n  and:\n    - file.inFolder(\"Books\")\n    - 'status == \"unread\"'\nviews:\n  - type: table\n    name: Shelf\n").unwrap();
    let mut h = open_file(&f, "Books.base");
    h.run_steps(3);
    h.get_by_label("New").click();
    h.run_steps(3);
    let note = fs::read_to_string(f.vault.join("Books/Untitled.md")).unwrap();
    assert_eq!(note, "---\nstatus: unread\n---\n");
    assert_eq!(ws(&mut h).active_file().as_deref(), Some("Books/Untitled.md"));
    // Back in the base, the new note is a row.
    ws(&mut h).open_path("Books.base", false, None);
    h.run_steps(3);
    assert!(h.query_by_label("1 result").is_some());
}

#[test]
fn changelog_popup() {
    let f = fixture();
    let mut h = open_file(&f, "Welcome.md");
    command(&mut h, "app:open-settings");
    h.run_steps(3);
    h.get_by_label("Read the changelog").click();
    h.run_steps(3);
    assert!(matches!(ws(&mut h).modal, Some(super::modals::Modal::Changelog)));
    assert!(h.query_by_label_contains("What's new in Europium").is_some());
    assert!(h.query_all_by_label_contains("Live Preview").count() >= 2);
    assert!(ws(&mut h).actions.is_empty());
    if let Some(dir) = std::env::var_os("EUROPIUM_SHOT_DIR") {
        h.render().unwrap().save(std::path::Path::new(&dir).join("changelog.png")).unwrap();
    }
    // Close shuts it and leaves settings open.
    let close = h.query_all_by_label("Close").map(|n| n.rect()).max_by(|a, b| a.top().total_cmp(&b.top())).unwrap();
    click_at(&mut h, close.center());
    h.run_steps(3);
    assert!(ws(&mut h).modal.is_none());
    assert!(h.query_by_label("Read the changelog").is_some());
}

#[test]
fn pinned_tabs_and_window_commands() {
    let f = fixture();
    let mut h = open_file(&f, "Welcome.md");
    h.run_steps(2);
    command(&mut h, "workspace:toggle-pin");
    h.run_steps(2);
    assert!(h.query_by_label("Unpin").is_some());
    // Opening another note from a pinned tab opens it next to it.
    ws(&mut h).open_path("Ideas.md", false, None);
    h.run_steps(2);
    let w = ws(&mut h);
    assert_eq!(w.tabs.len(), 2);
    assert_eq!(w.tabs[0].view().path(), Some("Welcome.md"));
    // Close, close others and close all leave it open.
    w.active = 0;
    command(&mut h, "workspace:close");
    command(&mut h, "workspace:close-all");
    h.run_steps(2);
    let w = ws(&mut h);
    assert_eq!(w.tabs.len(), 1);
    assert!(w.tabs[0].pinned);
    // The pin is saved with the layout.
    let saved = w.layout_json();
    assert_eq!(saved["tabs"][0]["pinned"], true);
    // Unpin from the tab header.
    h.get_by_label("Unpin").click();
    h.run_steps(2);
    assert!(!ws(&mut h).tabs[0].pinned);
    // Zoom: Ctrl+= steps the zoom level, Ctrl+0 resets it.
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Equals);
    h.run_steps(2);
    assert_eq!(ws(&mut h).zoom_level, 0.5);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Num0);
    h.run_steps(2);
    assert_eq!(ws(&mut h).zoom_level, 0.0);
    // Ctrl+Shift+W is Close window, not Close tab.
    ws(&mut h).open_path("Ideas.md", true, None);
    h.run_steps(2);
    let tabs = ws(&mut h).tabs.len();
    command(&mut h, "window:toggle-always-on-top");
    assert!(ws(&mut h).always_on_top);
    h.key_press_modifiers(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, egui::Key::W);
    h.run_steps(1);
    assert_eq!(ws(&mut h).tabs.len(), tabs);
}

#[test]
fn tab_switcher() {
    let f = fixture();
    let mut h = open_file(&f, "Welcome.md");
    h.run_steps(2);
    ws(&mut h).open_path("Ideas.md", true, None);
    h.run_steps(2);
    ws(&mut h).open_path("Orphan.md", true, None);
    h.run_steps(2);
    // The previous tab comes first after the current one: Enter goes back.
    command(&mut h, "app:show-tab-switcher");
    h.run_steps(2);
    h.key_press(egui::Key::Enter);
    h.run_steps(2);
    assert_eq!(ws(&mut h).active_file().as_deref(), Some("Ideas.md"));
    // Typing finds a tab.
    command(&mut h, "app:show-tab-switcher");
    h.run_steps(2);
    type_text(&mut h, "welc");
    h.key_press(egui::Key::Enter);
    h.run_steps(2);
    assert_eq!(ws(&mut h).active_file().as_deref(), Some("Welcome.md"));
    assert!(ws(&mut h).modal.is_none());
}

fn put_cursor(h: &mut Harness<'static, EuropiumApp>, path: &str, byte: usize) {
    let text = ws(h).buffer(path).unwrap().text.clone();
    let id = editor::editor_id(path);
    let ctx = h.ctx.clone();
    let mut st = egui::TextEdit::load_state(&ctx, id).unwrap_or_default();
    st.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(text[..byte].chars().count()))));
    st.store(&ctx, id);
    ctx.memory_mut(|m| m.request_focus(id));
    h.run_steps(2);
}

#[test]
fn rename_heading_and_open_link_right() {
    let f = fixture();
    fs::write(f.vault.join("Plans.md"), "# Plan A\nBody, see [[#Plan A]].\n").unwrap();
    fs::write(f.vault.join("Orphan.md"), "Go to [[Plans#Plan A|the plan]] or [[Plans]].\n").unwrap();
    let mut h = open_file(&f, "Plans.md");
    h.run_steps(2);
    put_cursor(&mut h, "Plans.md", 3);
    command(&mut h, "editor:rename-heading");
    h.run_steps(2);
    let field = h.get_by_label("Heading");
    field.click();
    h.run_steps(1);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    type_text(&mut h, "Plan B");
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
    assert_eq!(fs::read_to_string(f.vault.join("Plans.md")).unwrap(), "# Plan B\nBody, see [[#Plan B]].\n");
    assert_eq!(fs::read_to_string(f.vault.join("Orphan.md")).unwrap(), "Go to [[Plans#Plan B|the plan]] or [[Plans]].\n");
    // Open the link under the cursor to the right: a second tab group.
    ws(&mut h).open_path("Orphan.md", false, None);
    h.run_steps(2);
    put_cursor(&mut h, "Orphan.md", 9);
    command(&mut h, "editor:open-link-in-new-split");
    h.run_steps(3);
    let w = ws(&mut h);
    assert!(w.groups.is_split());
    assert_eq!(w.active_file().as_deref(), Some("Plans.md"));
}

#[test]
fn download_attachments() {
    use std::io::{Read, Write};
    let _web = WEB.lock().unwrap_or_else(|e| e.into_inner());
    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = server.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for mut s in server.incoming().flatten() {
            let mut buf = [0u8; 2048];
            let _ = s.read(&mut buf);
            let mut img = vec![0x89, b'P', b'N', b'G', 13, 10, 26, 10];
            img.extend_from_slice(&[0; 32]);
            let _ = s.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", img.len()).as_bytes());
            let _ = s.write_all(&img);
        }
    });
    let f = fixture();
    fs::write(f.vault.join("Pics.md"), format!("Look: ![cat](http://127.0.0.1:{port}/img/cat.png) and ![[swatch.png]]\n")).unwrap();
    let mut h = open_file(&f, "Pics.md");
    h.run_steps(2);
    command(&mut h, "editor:download-attachments");
    for _ in 0..100 {
        h.run_steps(1);
        if ws(&mut h).downloads.is_empty() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(f.vault.join("cat.png").exists());
    assert_eq!(fs::read_to_string(f.vault.join("Pics.md")).unwrap(), "Look: ![[cat.png]] and ![[swatch.png]]\n");
}

#[test]
fn canvas_commands() {
    let f = fixture();
    fs::write(
        f.vault.join("Board.canvas"),
        r##"{"nodes":[{"id":"g","type":"group","label":"Ideas","x":2000,"y":2000,"width":300,"height":200},{"id":"t","type":"text","text":"# Big idea\nDetails","x":0,"y":0,"width":250,"height":100}]}"##,
    )
    .unwrap();
    let mut h = open_file(&f, "Board.canvas");
    h.run_steps(3);
    let text = |h: &mut Harness<'static, EuropiumApp>| europium::canvas::Canvas::parse(&ws(h).buffer("Board.canvas").unwrap().text.clone());
    // Jump to group: the group fills the view and is selected.
    command(&mut h, "canvas:jump-to-group");
    h.run_steps(2);
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
    let g = h.get(egui_kittest::kittest::By::new().role(Role::Group).label("Canvas card Ideas")).rect();
    let card = h.query(egui_kittest::kittest::By::new().role(Role::Group).label("Canvas card # Big idea"));
    assert!(g.width() > 300.0 && card.is_none_or(|c| !c.rect().intersects(g)));
    // Convert to file: the text card becomes a note card.
    command(&mut h, "canvas:jump-to-group");
    h.run_steps(2);
    h.key_press(egui::Key::Escape);
    h.run_steps(2);
    let c = text(&mut h);
    assert_eq!(c.nodes.len(), 2);
    // Back to everything, then select the text card.
    h.get_by_label("Zoom to fit").click();
    h.run_steps(3);
    let r = h.get(egui_kittest::kittest::By::new().role(Role::Group).label("Canvas card # Big idea")).rect();
    click_at(&mut h, r.center());
    command(&mut h, "canvas:convert-to-file");
    h.run_steps(3);
    h.get_by_label("File name").click();
    h.key_press(egui::Key::Enter);
    h.run_steps(4);
    assert_eq!(fs::read_to_string(f.vault.join("Big idea.md")).unwrap(), "# Big idea\nDetails");
    let c = text(&mut h);
    assert!(c.nodes.iter().any(|n| n.kind == europium::canvas::Kind::File { file: "Big idea.md".into(), subpath: String::new() }));
    // Export as image: a PNG of the board.
    command(&mut h, "canvas:export-as-image");
    h.run_steps(2);
    assert!(h.query_by_label_contains("Estimated image dimensions: 2380px x 2280px").is_some());
    h.get_by_label("Save").click();
    for _ in 0..120 {
        h.run_steps(1);
        if f.vault.join("Board.png").exists() {
            break;
        }
    }
    let png = fs::read(f.vault.join("Board.png")).expect("exported");
    assert_eq!(&png[..4], b"\x89PNG");
    let img = image::load_from_memory(&png).unwrap();
    assert_eq!((img.width(), img.height()), (2380, 2280));
}

#[test]
fn base_switch_view_command() {
    let f = fixture();
    fs::write(f.vault.join("All.base"), "views:\n  - type: table\n    name: First\n  - type: cards\n    name: Second\n").unwrap();
    let mut h = open_file(&f, "All.base");
    h.run_steps(3);
    command(&mut h, "bases:change-view");
    h.run_steps(2);
    type_text(&mut h, "sec");
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
    assert!(h.query_by_label("Second").is_some());
    assert_eq!(ws(&mut h).base_views.get("All.base"), Some(&1));
}

#[test]
fn rename_updates_canvas_cards() {
    let f = fixture();
    fs::write(f.vault.join("Board.canvas"), r#"{"nodes":[{"id":"a","type":"file","file":"Ideas.md","x":0,"y":0,"width":400,"height":300}]}"#).unwrap();
    let mut h = open_file(&f, "Welcome.md");
    ws(&mut h).rename("Ideas.md", "Thoughts.md", Some(true));
    h.run_steps(2);
    let c = europium::canvas::Canvas::parse(&fs::read_to_string(f.vault.join("Board.canvas")).unwrap());
    assert_eq!(c.nodes[0].kind, europium::canvas::Kind::File { file: "Thoughts.md".into(), subpath: String::new() });
}

#[test]
fn migrate_debug_info_and_trash() {
    let f = fixture();
    fs::write(f.vault.join("Old.md"), "---\ntag: a, b\nalias: Former\n---\nBody\n").unwrap();
    let mut h = open_file(&f, "Welcome.md");
    command(&mut h, "app:migrate-frontmatter");
    h.run_steps(2);
    h.get_by_label("Start conversion").click();
    h.run_steps(2);
    assert!(h.query_by_label("Modified files: 1").is_some());
    assert_eq!(fs::read_to_string(f.vault.join("Old.md")).unwrap(), "---\ntags:\n  - a\n  - b\naliases:\n  - Former\n---\nBody\n");
    h.get_by_label("Done").click();
    h.run_steps(2);
    assert!(ws(&mut h).modal.is_none());
    // Debug info: no paths in it.
    let info = super::modals::debug_info(ws(&mut h));
    assert!(info.contains("Europium version: ") && info.contains("Files: "));
    assert!(!info.contains(&f.vault.display().to_string()));
    command(&mut h, "app:show-debug-info");
    h.run_steps(2);
    assert!(h.query_by_label("Copy debug info").is_some());
    h.key_press(egui::Key::Escape);
    h.run_steps(2);
    // Show trash opens the vault's .trash folder when that is where deletions go.
    let _ = ws(&mut h).config.app.set("trashOption", serde_json::json!("local"));
    let ctx = h.ctx.clone();
    let w = ws(&mut h);
    w.run_command("workspace:show-trash", &ctx);
    assert!(matches!(w.actions.last(), Some(super::Action::OpenExternal(u)) if u.ends_with("/.trash")));
    // A file from outside is copied in and opened.
    let outside = tempfile::tempdir().unwrap();
    fs::write(outside.path().join("Note from elsewhere.md"), "hi").unwrap();
    w.open_outside_file(&outside.path().join("Note from elsewhere.md"));
    assert_eq!(w.active_file().as_deref(), Some("Note from elsewhere.md"));
}

#[test]
fn web_viewer_zoom_reader_toggle_and_history() {
    let f = fixture();
    let mut h = open_file(&f, "Welcome.md");
    let _ = ws(&mut h).config.core_plugins.set("webviewer", serde_json::Value::Bool(true));
    ws(&mut h).web.insert("https://ex.com/a", Ok(europium::html::Page { title: "Page A".into(), markdown: "Article only".into(), full: "Site menu\n\nArticle only".into(), ..Default::default() }));
    ws(&mut h).web.insert("https://ex.com/b", Ok(europium::html::Page { title: "Page B".into(), markdown: "Second".into(), full: "Second".into(), ..Default::default() }));
    ws(&mut h).open_web("https://ex.com/a", true);
    h.run_steps(3);
    assert!(h.query_by_label("Site menu").is_none());
    // Reader mode off shows the whole page.
    command(&mut h, "webviewer:toggle-reader-mode");
    assert!(h.query_by_label("Site menu").is_some());
    h.get_by_label("Toggle reader mode").click();
    h.run_steps(3);
    assert!(h.query_by_label("Site menu").is_none());
    // Zoom makes the text larger, and reset brings it back.
    let size = |h: &mut Harness<'static, EuropiumApp>| h.get_by_label("Article only").rect().height();
    let before = size(&mut h);
    command(&mut h, "webviewer:zoom-in");
    command(&mut h, "webviewer:zoom-in");
    assert!(size(&mut h) > before * 1.1);
    command(&mut h, "webviewer:zoom-reset");
    assert!((size(&mut h) - before).abs() < 0.5);
    command(&mut h, "webviewer:zoom-out");
    assert!(size(&mut h) < before);
    assert_eq!(super::web::step_zoom(1.0, 1), 1.1);
    assert_eq!(super::web::step_zoom(0.25, -1), 0.25);
    // History: visits are kept (most recent first) and saved in Europium's own file.
    ws(&mut h).open_web("https://ex.com/b", false);
    h.run_steps(3);
    let saved = fs::read_to_string(f.vault.join(".obsidian/europium-web-history.json")).unwrap();
    assert!(saved.find("ex.com/b").unwrap() < saved.find("ex.com/a").unwrap());
    command(&mut h, "webviewer:open-history");
    h.run_steps(2);
    type_text(&mut h, "page a");
    h.key_press(egui::Key::Enter);
    h.run_steps(4);
    assert!(h.query_by_label("Article only").is_some());
}

#[test]
fn vim_repeat_block_macros_and_command_line() {
    let f = fixture();
    fs::write(f.vault.join(".obsidian/app.json"), r#"{"vimMode":true}"#).unwrap();
    fs::write(f.vault.join("Vim.md"), "one\ntwo\nthree\n").unwrap();
    let mut h = open_file(&f, "Vim.md");
    h.run_steps(2);
    put_cursor(&mut h, "Vim.md", 0);
    let text = |h: &mut Harness<'static, EuropiumApp>| ws(h).buffer("Vim.md").unwrap().text.clone();
    // `.` repeats a change, typed text included.
    type_text(&mut h, "A;");
    h.key_press(egui::Key::Escape);
    h.run_steps(2);
    type_text(&mut h, "j.");
    assert_eq!(text(&mut h), "one;\ntwo;\nthree\n");
    // Ctrl+V: a block insert puts the text on every line.
    type_text(&mut h, "gg0");
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::V);
    type_text(&mut h, "jjll");
    if let Some(dir) = std::env::var_os("EUROPIUM_SHOT_DIR") {
        h.render().unwrap().save(std::path::Path::new(&dir).join("vim-block.png")).unwrap();
    }
    type_text(&mut h, "hhI- ");
    h.key_press(egui::Key::Escape);
    h.run_steps(2);
    assert_eq!(text(&mut h), "- one;\n- two;\n- three\n");
    // A macro, with the recording note while it is recorded.
    type_text(&mut h, "ggqa");
    h.run_steps(1);
    assert!(h.query_by_label("recording @a").is_some());
    type_text(&mut h, "A!");
    h.key_press(egui::Key::Escape);
    type_text(&mut h, "jq");
    h.run_steps(1);
    assert!(h.query_by_label("recording @a").is_none());
    type_text(&mut h, "2@a");
    assert_eq!(text(&mut h), "- one;!\n- two;!\n- three!\n");
    // The `:` command line: substitute, then write.
    type_text(&mut h, ":");
    h.run_steps(2);
    type_text(&mut h, "%s/!/?/");
    if let Some(dir) = std::env::var_os("EUROPIUM_SHOT_DIR") {
        h.render().unwrap().save(std::path::Path::new(&dir).join("vim-ex.png")).unwrap();
    }
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
    assert_eq!(text(&mut h), "- one;?\n- two;?\n- three?\n");
    assert_ne!(fs::read_to_string(f.vault.join("Vim.md")).unwrap(), text(&mut h));
    type_text(&mut h, ":w");
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
    assert_eq!(fs::read_to_string(f.vault.join("Vim.md")).unwrap(), "- one;?\n- two;?\n- three?\n");
    // Escape leaves the command line without running it.
    type_text(&mut h, ":");
    h.run_steps(2);
    type_text(&mut h, "q");
    h.key_press(egui::Key::Escape);
    h.run_steps(3);
    assert_eq!(ws(&mut h).active_file().as_deref(), Some("Vim.md"));
    assert!(ws(&mut h).editor.vim_ex.is_none());
    // And keys reach the editor again.
    type_text(&mut h, "ggdd");
    assert_eq!(text(&mut h), "- two;?\n- three?\n");
}

fn right_click(h: &mut Harness<'static, EuropiumApp>, at: egui::Pos2) {
    h.event(egui::Event::PointerMoved(at));
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton { pos: at, button: egui::PointerButton::Secondary, pressed, modifiers: egui::Modifiers::NONE });
    }
    h.run_steps(2);
}

/// The explorer row for `label` (the left-most node with that name).
fn explorer_row(h: &mut Harness<'static, EuropiumApp>, label: &str) -> egui::Pos2 {
    h.query_all_by_label(label).map(|n| n.rect()).min_by(|a, b| a.left().total_cmp(&b.left())).unwrap_or_else(|| panic!("no row {label}")).center()
}

#[test]
fn explorer_menus() {
    let f = fixture();
    let mut h = open_file(&f, "Welcome.md");
    h.run_steps(2);
    // Files: Make a copy, Move file to..., Open to the right.
    let row = explorer_row(&mut h, "Ideas");
    right_click(&mut h, row);
    for l in ["Open in new window", "Show in system explorer", "Open in default app"] {
        assert!(h.query_by_label(l).is_some(), "{l}");
    }
    h.get_by_label("Make a copy").click();
    h.run_steps(3);
    assert!(f.vault.join("Ideas 1.md").exists());
    let row = explorer_row(&mut h, "Ideas");
    right_click(&mut h, row);
    h.get_by_label("Open to the right").click();
    h.run_steps(3);
    assert!(ws(&mut h).groups.is_split());
    assert_eq!(ws(&mut h).active_file().as_deref(), Some("Ideas.md"));
    let row = explorer_row(&mut h, "Ideas 1");
    right_click(&mut h, row);
    h.get_by_label("Move file to...").click();
    h.run_steps(2);
    type_text(&mut h, "Projects");
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
    assert!(f.vault.join("Projects/Ideas 1.md").exists());
    // Folders: New canvas, New base, Search in folder, Move folder to...
    let row = explorer_row(&mut h, "Templates");
    right_click(&mut h, row);
    h.get_by_label("New canvas").click();
    h.run_steps(3);
    assert!(f.vault.join("Templates/Untitled.canvas").exists());
    let row = explorer_row(&mut h, "Templates");
    right_click(&mut h, row);
    h.get_by_label("New base").click();
    h.run_steps(3);
    assert!(f.vault.join("Templates/Untitled.base").exists());
    let row = explorer_row(&mut h, "Templates");
    right_click(&mut h, row);
    h.get_by_label("Search in folder").click();
    h.run_steps(3);
    assert_eq!(ws(&mut h).search.query, "path:\"Templates/\" ");
    command(&mut h, "file-explorer:open");
    let row = explorer_row(&mut h, "Templates");
    right_click(&mut h, row);
    h.get_by_label("Move folder to...").click();
    h.run_steps(2);
    type_text(&mut h, "Projects");
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
    assert!(f.vault.join("Projects/Templates/Untitled.base").exists());
}

#[test]
fn editor_menu_file_properties_and_help() {
    let f = fixture();
    fs::write(f.vault.join("Props.md"), "---\nstatus: draft\n---\nSome text here\n").unwrap();
    let mut h = open_file(&f, "Props.md");
    h.run_steps(2);
    // Right-click with a one-line selection: link items and plain paste.
    let id = editor::editor_id("Props.md");
    let ctx = h.ctx.clone();
    let mut st = egui::TextEdit::load_state(&ctx, id).unwrap_or_default();
    st.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(23), egui::text::CCursor::new(27))));
    st.store(&ctx, id);
    ctx.memory_mut(|m| m.request_focus(id));
    h.run_steps(2);
    command(&mut h, "editor:context-menu");
    for l in ["Add link", "Add external link", "Paste as plain text"] {
        assert!(h.query_by_label(l).is_some(), "{l}");
    }
    h.key_press(egui::Key::Escape);
    h.run_steps(2);
    // File properties: the note's properties, editable from the sidebar.
    command(&mut h, "properties:open-local");
    h.run_steps(2);
    assert!(ws(&mut h).right_view == super::RightView::FileProperties);
    assert!(h.query_all_by_label("status").count() >= 1);
    // Help opens the project page.
    let ctx = h.ctx.clone();
    let w = ws(&mut h);
    w.run_command("app:open-help", &ctx);
    assert!(matches!(w.actions.last(), Some(super::Action::OpenExternal(u)) if u.contains("Europium")));
    // Pasted HTML becomes markdown.
    assert_eq!(europium::html::fragment_to_markdown("<p><i>hi</i></p>"), "*hi*");
}

#[test]
fn canvas_layout_undo_and_settings() {
    let f = fixture();
    fs::create_dir_all(f.vault.join(".obsidian")).unwrap();
    fs::write(f.vault.join(".obsidian/canvas.json"), r#"{"defaultModDragBehavior":"card","snapToGrid":false}"#).unwrap();
    fs::write(
        f.vault.join("Board.canvas"),
        r#"{"nodes":[{"id":"a","type":"text","text":"Alpha","x":0,"y":0,"width":200,"height":80},{"id":"b","type":"text","text":"Beta","x":300,"y":150,"width":200,"height":80},{"id":"c","type":"text","text":"Gamma","x":100,"y":300,"width":200,"height":80}],"edges":[{"id":"e","fromNode":"a","toNode":"b"}]}"#,
    )
    .unwrap();
    let mut h = open_file(&f, "Board.canvas");
    h.run_steps(4);
    let text = |h: &mut Harness<'static, EuropiumApp>| europium::canvas::Canvas::parse(&ws(h).buffer("Board.canvas").unwrap().text.clone());
    // The left-most card with that text.
    let card = |h: &mut Harness<'static, EuropiumApp>, name: &str| {
        h.query_all(egui_kittest::kittest::By::new().role(Role::Group).label(&format!("Canvas card {name}"))).map(|n| n.rect()).min_by(|a, b| a.left().total_cmp(&b.left())).expect("card")
    };
    // Select everything, then "Align left" from a card's menu.
    let a = card(&mut h, "Alpha");
    h.event(egui::Event::PointerMoved(a.center()));
    h.run_steps(1);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    h.run_steps(2);
    right_click(&mut h, a.center());
    h.get_by_label("Align").hover();
    h.run_steps(2);
    h.get_by_label("Align left").click();
    h.run_steps(3);
    let c = text(&mut h);
    assert!(c.nodes.iter().all(|n| n.x == 0.0), "{c:?}");
    // Undo puts them back; redo again.
    h.event(egui::Event::PointerMoved(a.center()));
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    h.run_steps(3);
    assert_eq!(text(&mut h).node("b").unwrap().x, 300.0);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Y);
    h.run_steps(3);
    assert_eq!(text(&mut h).node("b").unwrap().x, 0.0);
    // Duplicate copies the cards and the connection between them.
    let a = card(&mut h, "Alpha");
    right_click(&mut h, a.center());
    h.get_by_label("Duplicate").click();
    h.run_steps(3);
    let c = text(&mut h);
    assert_eq!((c.nodes.len(), c.edges.len()), (6, 2));
    // Connection menu: direction.
    let conn = h.query_all_by_label("Connection").next().expect("a connection").rect();
    right_click(&mut h, conn.center());
    h.get_by_label("Line direction").hover();
    h.run_steps(2);
    h.get_by_label("Bidirectional").click();
    h.run_steps(3);
    assert!(text(&mut h).edges.iter().any(|e| e.from_arrow && e.to_arrow));
    // Mod+drag on the board makes a card of that size ("Add card" set).
    h.get_by_label("Zoom to fit").click();
    h.run_steps(3);
    let z = h.query_all_by_label_contains("Canvas card").map(|n| n.rect()).fold(egui::Rect::NOTHING, |a, b| a.union(b));
    let start = z.right_bottom() + egui::vec2(30.0, -60.0);
    let ctrl = egui::Modifiers::COMMAND;
    let btn = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: ctrl };
    let before = text(&mut h).nodes.len();
    h.event(egui::Event::ModifiersChanged(ctrl));
    h.event(egui::Event::PointerMoved(start));
    h.event(btn(start, true));
    h.run_steps(1);
    for k in 1..=4 {
        h.event(egui::Event::PointerMoved(start + egui::vec2(15.0 * k as f32, 10.0 * k as f32)));
        h.run_steps(1);
    }
    h.event(btn(start + egui::vec2(60.0, 40.0), false));
    h.event(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
    h.run_steps(3);
    let c = text(&mut h);
    assert_eq!(c.nodes.len(), before + 1, "{c:?}");
    h.key_press(egui::Key::Escape);
    h.run_steps(2);
    // Read-only: no tools, and Delete does nothing.
    h.get_by_label("Read-only").click();
    h.run_steps(2);
    assert!(h.query_by_label("Add card").is_none());
    let n = text(&mut h).nodes.len();
    let a = card(&mut h, "Alpha");
    click_at(&mut h, a.center());
    h.key_press(egui::Key::Delete);
    h.run_steps(2);
    assert_eq!(text(&mut h).nodes.len(), n);
    h.get_by_label("Disable read-only").click();
    h.run_steps(2);
    // Help lists the gestures.
    h.get_by_label("Canvas help").click();
    h.run_steps(2);
    assert!(h.query_by_label("Clone card").is_some() && h.query_by_label("Ctrl + Drag").is_some());
    h.key_press(egui::Key::Escape);
    h.run_steps(2);
    // Settings open at the canvas page.
    h.get_by_label("Canvas settings").click();
    h.run_steps(3);
    assert!(h.query_by_label("Snap to grid").is_some());
    assert!(h.query_by_label("Zoom threshold for hiding card content").is_some());
}

#[test]
fn base_configure_formulas_search_and_kanban() {
    let f = fixture();
    fs::create_dir_all(f.vault.join("Books")).unwrap();
    fs::write(f.vault.join("Books/Dune.md"), "---\npages: 600\nstatus: read\n---\n").unwrap();
    fs::write(f.vault.join("Books/Emma.md"), "---\npages: 400\nstatus: unread\n---\n").unwrap();
    fs::write(f.vault.join("Books/Hobbit.md"), "---\npages: 300\nstatus: unread\n---\n").unwrap();
    fs::write(f.vault.join("Books.base"), "filters: 'file.inFolder(\"Books\")'\nviews:\n  - type: table\n    name: Shelf\n    order: [file.name, pages, status]\n").unwrap();
    let mut h = open_file(&f, "Books.base");
    h.run_steps(3);
    let read = |f: &Fixture| fs::read_to_string(f.vault.join("Books.base")).unwrap();
    // Search narrows the rows.
    let search = h.query_all_by_label("Search").map(|n| n.rect()).max_by(|a, b| a.left().total_cmp(&b.left())).unwrap();
    click_at(&mut h, search.center());
    h.run_steps(2);
    type_text(&mut h, "dune");
    h.run_steps(2);
    assert!(h.query_by_label("Showing 1 of 3").is_some());
    h.key_press(egui::Key::Escape);
    h.run_steps(2);
    // Limit number of results.
    h.get_by_label("3 results").click();
    h.run_steps(2);
    h.get_by_label("Result limit").click();
    type_text(&mut h, "2");
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
    assert!(read(&f).contains("limit: 2"), "{}", read(&f));
    assert!(h.query_by_label("2 results").is_some());
    h.key_press(egui::Key::Escape);
    h.run_steps(2);
    // A formula, added from Properties.
    h.get_by_label("Properties").click();
    h.run_steps(2);
    h.get_by_label("Add formula").click();
    h.run_steps(2);
    h.get_by_label("Formula name").click();
    type_text(&mut h, "double");
    h.get_by_label("Formula expression").click();
    type_text(&mut h, "pages * 2");
    h.run_steps(1);
    h.get_by_label("Save").click();
    h.run_steps(3);
    assert!(read(&f).contains("formulas:\n  double: pages * 2"), "{}", read(&f));
    // Column menu: edit the display name, then hide the column.
    let head = h.get(egui_kittest::kittest::By::new().role(Role::ColumnHeader).label("status")).rect().center();
    right_click(&mut h, head);
    h.get_by_label("Edit property...").click();
    h.run_steps(2);
    h.get_by_label("Property display name").click();
    type_text(&mut h, "State");
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
    assert!(read(&f).contains("displayName: State"), "{}", read(&f));
    let head = h.get(egui_kittest::kittest::By::new().role(Role::ColumnHeader).label("State")).rect().center();
    right_click(&mut h, head);
    h.get_by_label("Hide column").click();
    h.run_steps(3);
    assert!(read(&f).contains("order:\n  - file.name\n  - pages\n"), "{}", read(&f));
    // Configure view: names are checked, and the layout changes.
    h.get_by_label("Shelf").click();
    h.run_steps(2);
    h.get_by_label("Configure view").click();
    h.run_steps(2);
    h.get_by_label("View name").click();
    type_text(&mut h, "|");
    h.run_steps(2);
    assert!(h.query_by_label_contains("View name cannot contain").is_some());
    h.key_press(egui::Key::Backspace);
    h.run_steps(1);
    h.get(egui_kittest::kittest::By::new().role(Role::ComboBox).label("Layout")).click();
    h.run_steps(2);
    h.get_by_label("Kanban").click();
    h.run_steps(3);
    assert!(read(&f).contains("type: kanban"), "{}", read(&f));
    if let Some(dir) = std::env::var_os("EUROPIUM_SHOT_DIR") {
        h.render().unwrap().save(std::path::Path::new(&dir).join("base-configure.png")).unwrap();
    }
    h.get_by_label("Done").click();
    h.run_steps(2);
    // A kanban needs something to group by.
    assert!(h.query_by_label("Add columns").is_some());
    h.get_by_label("Choose property").click();
    h.run_steps(2);
    h.get_by_label("State").click();
    h.run_steps(3);
    assert!(read(&f).contains("groupBy:\n    property: status"), "{}", read(&f));
    assert!(h.query_by_label("Column read").is_some() && h.query_by_label("Column unread").is_some());
    if let Some(dir) = std::env::var_os("EUROPIUM_SHOT_DIR") {
        h.render().unwrap().save(std::path::Path::new(&dir).join("base-kanban.png")).unwrap();
    }
    // Hide a column: the rest are kept, in order.
    let col = h.get_by_label("Column read").rect();
    right_click(&mut h, col.center());
    h.get_by_label("Hide column").click();
    h.run_steps(3);
    assert!(read(&f).contains("groupOrder:\n  - unread"), "{}", read(&f));
    assert!(h.query_by_label("Column read").is_none());
    // Duplicate the view from its menu.
    h.get_by_label("Shelf").click();
    h.run_steps(2);
    h.get_by_label("View options Shelf").click();
    h.run_steps(2);
    h.get_by_label("Duplicate view").click();
    h.run_steps(3);
    assert!(read(&f).contains("name: Shelf 2"), "{}", read(&f));
}

/// A two-page PDF with text and a table of contents.
fn text_pdf() -> Vec<u8> {
    let c1 = "BT /F1 20 Tf 40 300 Td (Hello Europium) Tj 0 -30 Td (Second line) Tj ET";
    let c2 = "BT /F1 20 Tf 40 300 Td (Menu page) Tj ET";
    let objs = [
        "<< /Type /Catalog /Pages 2 0 R /Outlines 8 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R 5 0 R] /Count 2 >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 400] /Contents 4 0 R /Resources << /Font << /F1 7 0 R >> >> >>".to_string(),
        format!("<< /Length {} >>\nstream\n{c1}\nendstream", c1.len()),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 400] /Contents 6 0 R /Resources << /Font << /F1 7 0 R >> >> >>".to_string(),
        format!("<< /Length {} >>\nstream\n{c2}\nendstream", c2.len()),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
        "<< /Type /Outlines /First 9 0 R /Last 10 0 R /Count 2 >>".to_string(),
        "<< /Title (Introduction) /Parent 8 0 R /Next 10 0 R /Dest [3 0 R /Fit] >>".to_string(),
        "<< /Title (Menu) /Parent 8 0 R /Prev 9 0 R /Dest [5 0 R /Fit] >>".to_string(),
    ];
    let mut out = String::from("%PDF-1.4\n");
    let mut offs = vec![];
    for (i, o) in objs.iter().enumerate() {
        offs.push(out.len());
        out += &format!("{} 0 obj\n{o}\nendobj\n", i + 1);
    }
    let x = out.len();
    out += &format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1);
    for o in offs {
        out += &format!("{o:010} 00000 n \n");
    }
    out += &format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{x}\n%%EOF\n", objs.len() + 1);
    out.into_bytes()
}

#[test]
fn pdf_find_select_sidebar_and_links() {
    let f = fixture();
    fs::write(f.vault.join("Doc.pdf"), text_pdf()).unwrap();
    let mut h = open_file(&f, "Doc.pdf");
    for _ in 0..100 {
        h.run_steps(2);
        if ws(&mut h).pdfs.get("Doc.pdf").is_some_and(|d| d.text_ready() && d.rendered() >= 1) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(ws(&mut h).pdfs["Doc.pdf"].text_ready(), "text was not read");
    // Find.
    command(&mut h, "editor:open-search");
    h.run_steps(2);
    type_text(&mut h, "line");
    h.run_steps(3);
    assert!(h.query_by_label("1 of 1 match").is_some());
    h.get_by_label("Close search").click();
    h.run_steps(2);
    // Select the first line by dragging across it.
    let page = h.get_by_label("Page 1").rect();
    let k = page.width() / 300.0;
    let at = |x: f32, y: f32| page.min + egui::vec2(x, y) * k;
    let btn = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
    let (a, b) = (at(41.0, 94.0), at(150.0, 94.0));
    h.event(egui::Event::PointerMoved(a));
    h.event(btn(a, true));
    h.run_steps(1);
    for s in 1..=5 {
        h.event(egui::Event::PointerMoved(a + (b - a) * (s as f32 / 5.0)));
        h.run_steps(1);
    }
    h.event(btn(b, false));
    h.run_steps(2);
    let sel = ws(&mut h).pdfs["Doc.pdf"].selected_text().expect("a selection");
    assert!(sel.starts_with("Hello"), "{sel}");
    // Copy as quote: the text and a link to the selection.
    right_click(&mut h, at(80.0, 94.0));
    h.get_by_label("Copy as quote").click();
    h.run_steps(2);
    let q = ws(&mut h).pdfs["Doc.pdf"].copied.clone().unwrap();
    assert!(q.starts_with(&format!("> {sel}\n\n[[Doc.pdf#page=1&selection=0,0,0,")), "{q}");
    assert!(q.ends_with("|Doc, page 1]]"), "{q}");
    // The thumbnails and the table of contents go to pages.
    h.get_by_label("Toggle sidebar").click();
    h.run_steps(3);
    h.get_by_label("Thumbnail 2").click();
    h.run_steps(4);
    assert_eq!(ws(&mut h).pdfs["Doc.pdf"].current_page(), 1);
    h.get_by_label("Table of contents").click();
    h.run_steps(2);
    h.get_by_label("Introduction").click();
    h.run_steps(4);
    assert_eq!(ws(&mut h).pdfs["Doc.pdf"].current_page(), 0);
    // Two pages side by side.
    h.get_by_label("Display options").click();
    h.run_steps(2);
    h.get_by_label("Two-page (odd)").click();
    h.run_steps(2);
    assert_eq!(ws(&mut h).pdfs["Doc.pdf"].spread, super::pdf::Spread::Odd);
    let (p1, p2) = (h.get_by_label("Page 1").rect(), h.get_by_label("Page 2").rect());
    assert!((p1.top() - p2.top()).abs() < 1.0 && p2.left() > p1.right());
    if let Some(dir) = std::env::var_os("EUROPIUM_SHOT_DIR") {
        command(&mut h, "editor:open-search");
        type_text(&mut h, "e");
        h.run_steps(4);
        h.render().unwrap().save(std::path::Path::new(&dir).join("pdf-spread.png")).unwrap();
        h.get_by_label("Close search").click();
        h.run_steps(2);
    }
    // A link to a page opens there.
    ws(&mut h).pdfs.get_mut("Doc.pdf").unwrap().spread = super::pdf::Spread::Single;
    ws(&mut h).open_linktext("Doc.pdf#page=2", "Welcome.md", false);
    h.run_steps(4);
    assert_eq!(ws(&mut h).pdfs["Doc.pdf"].current_page(), 1);
    // A protected PDF asks for its password.
    fs::write(f.vault.join("Locked.pdf"), include_bytes!("../../testdata/locked.pdf")).unwrap();
    ws(&mut h).vault.rescan();
    ws(&mut h).open_path("Locked.pdf", false, None);
    h.run_steps(3);
    assert!(ws(&mut h).pdfs["Locked.pdf"].is_locked());
    assert!(h.query_by_label("This PDF needs a password").is_some());
    h.get_by_label("Password").click();
    type_text(&mut h, "secret");
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
    assert!(!ws(&mut h).pdfs["Locked.pdf"].is_locked());
    assert_eq!(ws(&mut h).pdfs["Locked.pdf"].page_count(), 1);
    // Closed and opened again, it doesn't ask again.
    command(&mut h, "workspace:close");
    h.run_steps(3);
    assert!(!ws(&mut h).pdfs.contains_key("Locked.pdf"));
    ws(&mut h).open_path("Locked.pdf", true, None);
    h.run_steps(3);
    assert!(!ws(&mut h).pdfs["Locked.pdf"].is_locked());
    // With another password now, it does, and not as if one had been typed.
    let w = ws(&mut h);
    w.pdf_passwords.insert("Locked.pdf".into(), "old".into());
    w.pdfs.remove("Locked.pdf");
    h.run_steps(3);
    assert!(ws(&mut h).pdfs["Locked.pdf"].is_locked());
    assert!(h.query_by_label("Enter the password below").is_some());
    h.get_by_label("Password").click();
    type_text(&mut h, "secret");
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
    // It is nowhere on the disk.
    ws(&mut h).save_session();
    for e in walkdir::WalkDir::new(&f.vault).into_iter().flatten().filter(|e| e.path().extension().is_some_and(|x| x == "json")) {
        assert!(!fs::read_to_string(e.path()).unwrap().contains("secret"), "{:?}", e.path());
    }
}

#[test]
fn graph_mouse_keys_and_menus() {
    let f = fixture();
    fs::write(f.vault.join("Hub.md"), "[[Spoke A]] [[Missing]] #topic\n").unwrap();
    fs::write(f.vault.join("Spoke A.md"), "hello from the spoke\n").unwrap();
    let mut h = open_file(&f, "Hub.md");
    command(&mut h, "graph:open");
    ws(&mut h).graph.settle();
    h.run_steps(3);
    let at = |h: &mut Harness<'static, EuropiumApp>, k: &str| ws(h).graph.place(k).unwrap();
    // Dragging a node carries it, and only it.
    let from = at(&mut h, "Spoke A.md");
    let btn = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
    h.event(egui::Event::PointerMoved(from));
    h.run_steps(1);
    h.event(btn(from, true));
    h.run_steps(1);
    for i in 1..=4 {
        h.event(egui::Event::PointerMoved(from + egui::vec2(0.0, 20.0 * i as f32)));
        h.run_steps(1);
    }
    assert!(at(&mut h, "Spoke A.md").distance(from + egui::vec2(0.0, 80.0)) < 2.0);
    assert_eq!(ws(&mut h).graph.pan(), egui::Vec2::ZERO);
    h.event(btn(from + egui::vec2(0.0, 80.0), false));
    h.run_steps(2);
    // Dragging the background pans, and the arrow keys do too.
    let bg = egui::pos2(700.0, 760.0);
    h.event(egui::Event::PointerMoved(bg));
    h.event(btn(bg, true));
    h.run_steps(1);
    h.event(egui::Event::PointerMoved(bg - egui::vec2(0.0, 60.0)));
    h.run_steps(2);
    h.event(btn(bg - egui::vec2(0.0, 60.0), false));
    h.run_steps(2);
    assert!(ws(&mut h).graph.pan().y <= -50.0, "{:?}", ws(&mut h).graph.pan());
    let x = ws(&mut h).graph.pan().x;
    h.event(egui::Event::Key { key: egui::Key::ArrowRight, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE });
    h.run_steps(4);
    h.event(egui::Event::Key { key: egui::Key::ArrowRight, physical_key: None, pressed: false, repeat: false, modifiers: egui::Modifiers::NONE });
    h.run_steps(1);
    assert!(ws(&mut h).graph.pan().x < x - 5.0);
    // A notch of the wheel zooms by half, and is remembered.
    let z = ws(&mut h).graph.zoom_target();
    h.event(egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Line, delta: egui::vec2(0.0, 1.0), phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Unknown, modifiers: egui::Modifiers::NONE });
    h.run_steps(30);
    assert!((ws(&mut h).graph.zoom_target() / z - 1.5).abs() < 0.01);
    let v: serde_json::Value = serde_json::from_str(&read(&f, ".obsidian/graph.json")).unwrap();
    assert!((v["scale"].as_f64().unwrap() as f32 / z - 1.5).abs() < 0.01);
    // Back to the middle, for room.
    ws(&mut h).graph = Default::default();
    h.run_steps(2);
    ws(&mut h).graph.settle();
    h.run_steps(40);
    // Hovering with Ctrl held previews the note.
    let pt = at(&mut h, "Spoke A.md");
    h.event(egui::Event::PointerMoved(pt));
    h.event(egui::Event::ModifiersChanged(egui::Modifiers::COMMAND | egui::Modifiers::CTRL));
    h.run_steps(30);
    assert!(h.query(egui_kittest::kittest::By::new().role(Role::Tooltip).label("Spoke A")).is_some());
    h.event(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
    h.event(egui::Event::PointerMoved(egui::pos2(700.0, 780.0)));
    h.run_steps(60);
    // A missing note has no menu; a real one does.
    let pt = at(&mut h, "\u{1}missing");
    right_click(&mut h, pt);
    assert!(h.query_by_label("Delete file").is_none());
    let pt = at(&mut h, "Spoke A.md");
    right_click(&mut h, pt);
    assert!(h.query_by_label("Move file to...").is_some());
    if let Some(dir) = std::env::var_os("EUROPIUM_SHOT_DIR") {
        h.render().unwrap().save(std::path::Path::new(&dir).join("graph-menu.png")).unwrap();
    }
    h.get_by_label("Open to the right").click();
    h.run_steps(3);
    assert!(ws(&mut h).groups.is_split());
    assert_eq!(ws(&mut h).active_file().as_deref(), Some("Spoke A.md"));
}

#[test]
fn local_graph_follows_its_note() {
    let f = fixture();
    fs::write(f.vault.join("Hub.md"), "[[Spoke A]]\n").unwrap();
    fs::write(f.vault.join("Spoke A.md"), "[[Far]]\n").unwrap();
    fs::write(f.vault.join("Far.md"), "end\n").unwrap();
    let mut h = open_file(&f, "Hub.md");
    command(&mut h, "graph:open-local");
    h.run_steps(4);
    // It opens beside the note.
    assert!(ws(&mut h).groups.is_split());
    assert_eq!(*ws(&mut h).active_view(), super::View::LocalGraph("Hub.md".into()));
    let w = ws(&mut h);
    let uid = w.tabs[w.active].uid;
    ws(&mut h).local_graphs.get_mut(&uid).unwrap().settle();
    h.run_steps(30);
    let pt = ws(&mut h).local_graphs[&uid].place("Spoke A.md").unwrap();
    // Clicking a node opens it where the note was, and the graph follows.
    h.event(egui::Event::PointerMoved(pt));
    h.run_steps(1);
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton { pos: pt, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE });
        h.run_steps(1);
    }
    h.run_steps(4);
    assert_eq!(ws(&mut h).active_file().as_deref(), Some("Spoke A.md"));
    let local = ws(&mut h).all_tabs().find(|t| t.uid == uid).unwrap().view().clone();
    assert_eq!(local, super::View::LocalGraph("Spoke A.md".into()));
    assert!(ws(&mut h).local_graphs[&uid].place("Far.md").is_some());
    // Its settings are kept with the session.
    ws(&mut h).local_graphs.get_mut(&uid).unwrap().opts.depth = 3;
    ws(&mut h).save_session();
    let s = read(&f, ".obsidian/europium-workspace.json");
    assert!(s.contains("\"localJumps\": 3") || s.contains("\"localJumps\":3"), "{s}");
}

#[test]
fn page_preview_settings() {
    let f = fixture();
    let mut h = open_file(&f, "Welcome.md");
    command(&mut h, "app:open-settings");
    h.get_by_label("Page preview").click();
    h.run_steps(3);
    h.get(egui_kittest::kittest::By::new().role(Role::Switch).label("Graph view")).click();
    h.run_steps(3);
    let v: serde_json::Value = serde_json::from_str(&read(&f, ".obsidian/page-preview.json")).unwrap();
    assert_eq!(v["graph"], false);
    assert!(!super::preview::needs_mod(ws(&mut h), "graph"));
    assert!(super::preview::needs_mod(ws(&mut h), "editor"));
}

#[test]
fn pdf_selects_across_pages_and_remembers() {
    let f = fixture();
    fs::write(f.vault.join("Doc.pdf"), text_pdf()).unwrap();
    // A link to a selection waits for the text of a PDF not open yet.
    let mut h = open_file(&f, "Welcome.md");
    ws(&mut h).open_linktext("Doc.pdf#page=1&selection=0,0,0,5", "Welcome.md", false);
    let ready = |h: &mut Harness<'static, EuropiumApp>| {
        for _ in 0..100 {
            h.run_steps(2);
            if ws(h).pdfs.get("Doc.pdf").is_some_and(|d| d.text_ready() && d.rendered() >= 1) {
                h.run_steps(2);
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("the PDF was not read");
    };
    ready(&mut h);
    assert_eq!(ws(&mut h).pdfs["Doc.pdf"].selected_text().as_deref(), Some("Hello"));
    // Both pages side by side, for a drag from one to the other.
    ws(&mut h).pdfs.get_mut("Doc.pdf").unwrap().spread = super::pdf::Spread::Odd;
    h.run_steps(3);
    let (p1, p2) = (h.get_by_label("Page 1").rect(), h.get_by_label("Page 2").rect());
    let k = p1.width() / 300.0;
    let (a, b) = (p1.min + egui::vec2(41.0, 124.0) * k, p2.min + egui::vec2(60.0, 94.0) * k);
    let btn = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
    h.event(egui::Event::PointerMoved(a));
    h.event(btn(a, true));
    h.run_steps(1);
    for s in 1..=5 {
        h.event(egui::Event::PointerMoved(a + (b - a) * (s as f32 / 5.0)));
        h.run_steps(1);
    }
    h.event(btn(b, false));
    h.run_steps(2);
    let sel = ws(&mut h).pdfs["Doc.pdf"].selected_text().unwrap();
    assert!(sel.starts_with("Second line\nM"), "{sel:?}");
    // Quoting it links to the first page; a link to the selection itself
    // needs it to be on one page.
    right_click(&mut h, a);
    assert!(h.query_by_label("Copy link to selection").is_none());
    h.get_by_label("Copy as quote").click();
    h.run_steps(2);
    let q = ws(&mut h).pdfs["Doc.pdf"].copied.clone().unwrap();
    assert!(q.starts_with("> Second line M") && q.ends_with("[[Doc.pdf#page=1|Doc, page 1]]"), "{q}");
    // Double-click picks a word.
    h.run_steps(40);
    let at = a + egui::vec2(4.0, 0.0);
    h.event(egui::Event::PointerMoved(at));
    h.run_steps(1);
    // In one frame: the test clock is too slow for a double click.
    h.input_mut().events.extend([true, false, true, false].map(|pressed| btn(at, pressed)));
    h.run_steps(2);
    assert_eq!(ws(&mut h).pdfs["Doc.pdf"].selected_text().as_deref(), Some("Second"));
    // Adapting to the theme and the layout outlive the window.
    h.get_by_label("Display options").click();
    h.run_steps(2);
    h.get_by_label("Adapt to theme").click();
    h.run_steps(3);
    assert!(ws(&mut h).pdf_adapt);
    ws(&mut h).save_session();
    drop(h);
    let mut h = harness(&f, Startup::Vault(f.vault.clone()));
    h.run_steps(4);
    ready(&mut h);
    assert!(ws(&mut h).pdf_adapt);
    assert_eq!(ws(&mut h).pdfs["Doc.pdf"].spread, super::pdf::Spread::Odd);
    // Asking for the search only opens it where the focus is.
    command(&mut h, "workspace:split-vertical");
    command(&mut h, "editor:open-search");
    h.run_steps(2);
    assert!(!ws(&mut h).pdf_find);
}

#[test]
fn editor_keys_of_its_own() {
    let f = fixture();
    fs::write(f.vault.join("Keys.md"), "one\ntwo\nthree\n").unwrap();
    let mut h = open_file(&f, "Keys.md");
    command(&mut h, "editor:focus");
    let text = |h: &mut Harness<'static, EuropiumApp>| ws(h).buffer("Keys.md").unwrap().text.clone();
    let key = |h: &mut Harness<'static, EuropiumApp>, key: egui::Key, m: egui::Modifiers| {
        h.key_press_modifiers(m, key);
        h.run_steps(3);
    };
    let ctrl = egui::Modifiers::COMMAND | egui::Modifiers::CTRL;
    key(&mut h, egui::Key::Home, ctrl);
    key(&mut h, egui::Key::CloseBracket, ctrl);
    assert!(text(&mut h).starts_with("    one\n") || text(&mut h).starts_with("\tone\n"), "{:?}", text(&mut h));
    key(&mut h, egui::Key::OpenBracket, ctrl);
    assert!(text(&mut h).starts_with("one\n"), "{:?}", text(&mut h));
    // A second cursor below, typing on both lines.
    key(&mut h, egui::Key::ArrowDown, ctrl | egui::Modifiers::ALT);
    type_text(&mut h, "x");
    h.run_steps(2);
    assert_eq!(text(&mut h), "xone\nxtwo\nthree\n");
    h.key_press(egui::Key::Escape);
    h.run_steps(3);
    key(&mut h, egui::Key::K, ctrl | egui::Modifiers::SHIFT);
    assert_eq!(text(&mut h), "xtwo\nthree\n");
    // From the graph, back to the note last worked on.
    command(&mut h, "graph:open");
    command(&mut h, "editor:focus");
    assert_eq!(ws(&mut h).active_file().as_deref(), Some("Keys.md"));
}

#[test]
fn live_preview_draws_tables_callouts_and_embeds() {
    let f = fixture();
    fs::write(f.vault.join("Part.md"), "Text of the part.\n").unwrap();
    let body = "| Name | Count |\n| :-- | --: |\n| Apples | 3 |\n| Pears | 12 |\n\n> [!warning] Mind the gap\n> - [ ] look down\n\n![[Part]]\n\n> [!note]- Folded\n> inside the fold\n\nEnd.\n";
    fs::write(f.vault.join("Blocks.md"), format!("{body}\n```rust\nfn main() {{}}\n```\n")).unwrap();
    let mut h = open_file(&f, "Blocks.md");
    let caret = |h: &mut Harness<'static, EuropiumApp>, at: usize| {
        let id = super::editor::editor_id("Blocks.md");
        let mut st = egui::text_edit::TextEditState::load(&h.ctx, id).unwrap_or_default();
        st.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(at))));
        st.store(&h.ctx, id);
        h.ctx.memory_mut(|m| m.request_focus(id));
        h.run_steps(4);
    };
    caret(&mut h, body.find("End.").unwrap());
    if let Ok(dir) = std::env::var("EUROPIUM_SHOT_DIR") {
        h.render().unwrap().save(std::path::Path::new(&dir).join("lp.png")).unwrap();
    }
    // Drawn, not as source.
    for l in ["Apples", "12", "Mind the gap", "Text of the part.", "Folded"] {
        assert!(h.query_by_label(l).is_some(), "{l}");
    }
    // The second column is aligned right.
    assert!(h.get_by_label("3").rect().left() > h.get_by_label("12").rect().left());
    // A folded callout opens from its title.
    assert!(h.query_by_label("inside the fold").is_none());
    h.get_by_label("Folded").click();
    h.run_steps(3);
    assert!(h.query_by_label("inside the fold").is_some());
    // Its checkbox ticks the task in the note.
    h.get_by_role(Role::CheckBox).click();
    h.run_steps(3);
    assert!(ws(&mut h).buffer("Blocks.md").unwrap().text.contains("> - [x] look down"));
    // A click on a callout shows its source, the tables stay drawn.
    let gap = h.get_by_label("Mind the gap").rect().center();
    click_at(&mut h, gap);
    h.run_steps(3);
    assert!(h.query_by_label("Mind the gap").is_none());
    assert!(h.query_by_label("Pears").is_some());
    caret(&mut h, body.find("End.").unwrap());
    // In reading view too, with a copy button on code.
    command(&mut h, "markdown:toggle-preview");
    h.run_steps(4);
    if let Ok(dir) = std::env::var("EUROPIUM_SHOT_DIR") {
        h.render().unwrap().save(std::path::Path::new(&dir).join("read.png")).unwrap();
    }
    assert!(h.query_by_label("Mind the gap").is_some());
    assert!(h.query_by_label("Copy").is_some());
}

#[test]
fn live_preview_edits_tables_in_place() {
    let f = fixture();
    let body = "Top\n\n| Name | Count |\n| ---- | ----: |\n| Kiwi | 3 |\n| Fig | 12 |\n\nEnd.\n";
    fs::write(f.vault.join("T.md"), body).unwrap();
    let mut h = open_file(&f, "T.md");
    let text = |h: &mut Harness<'static, EuropiumApp>| ws(h).buffer("T.md").unwrap().text.clone();
    let row = |h: &mut Harness<'static, EuropiumApp>, n: usize| text(h).lines().nth(n).unwrap().to_string();
    let press = |h: &mut Harness<'static, EuropiumApp>, k: egui::Key| {
        h.key_press(k);
        h.run_steps(3);
    };
    let kiwi = h.get_by_label("Kiwi").rect().center();
    click_at(&mut h, kiwi);
    h.run_steps(3);
    assert!(h.query_by_label("Table cell").is_some());
    // Typing goes to the cell, and to the note at once.
    press(&mut h, egui::Key::End);
    type_text(&mut h, "s | x");
    h.run_steps(3);
    assert_eq!(row(&mut h, 4), "| Kiwis \\| x |     3 |");
    // The table stays a table; Tab goes on.
    assert!(h.query_by_label("Fig").is_some());
    press(&mut h, egui::Key::Tab);
    type_text(&mut h, "0");
    h.run_steps(2);
    assert!(row(&mut h, 4).ends_with("|    30 |"), "{}", text(&mut h));
    // Enter goes down, and past the last row makes a new one.
    press(&mut h, egui::Key::Enter);
    press(&mut h, egui::Key::Enter);
    type_text(&mut h, "7");
    h.run_steps(2);
    assert!(row(&mut h, 6).ends_with("|     7 |"), "{}", text(&mut h));
    let shift = egui::Modifiers::SHIFT;
    h.key_press_modifiers(shift, egui::Key::Tab);
    h.run_steps(3);
    type_text(&mut h, "Lime");
    h.run_steps(2);
    if let Ok(dir) = std::env::var("EUROPIUM_SHOT_DIR") {
        let fig = h.get_by_label("Fig").rect().center();
        h.event(egui::Event::PointerMoved(fig));
        h.run_steps(2);
        h.render().unwrap().save(std::path::Path::new(&dir).join("cell.png")).unwrap();
    }
    // Formatting works on the cell.
    h.key_press_modifiers(egui::Modifiers::COMMAND | egui::Modifiers::CTRL, egui::Key::B);
    h.run_steps(3);
    assert!(row(&mut h, 6).starts_with("| **Lime** "), "{}", text(&mut h));
    // Commands for tables too, and the cell goes along.
    command(&mut h, "editor:table-row-up");
    h.run_steps(2);
    assert!(row(&mut h, 5).starts_with("| **Lime** "), "{}", text(&mut h));
    assert!(h.query_by_label("Table cell").is_some());
    // Its menu sorts.
    let fig = h.get_by_label("Fig").rect().center();
    right_click(&mut h, fig);
    h.run_steps(2);
    h.get_by_label_contains("Column").click();
    h.run_steps(3);
    h.get_by_label("Sort by column (A to Z)").click();
    h.run_steps(4);
    let t = text(&mut h);
    assert!(t.find("Fig").unwrap() > t.find("Lime").unwrap() && t.find("Fig").unwrap() < t.find("Kiwis").unwrap(), "{t}");
    // Escape leaves it for the line after.
    press(&mut h, egui::Key::Escape);
    if h.query_by_label("Table cell").is_some() {
        press(&mut h, egui::Key::Escape);
    }
    assert!(h.query_by_label("Table cell").is_none());
    type_text(&mut h, "after");
    h.run_steps(2);
    assert!(text(&mut h).contains("|\nafter\nEnd."), "{}", text(&mut h));
    // The arrow keys go in and out.
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    h.run_steps(3);
    let id = editor::editor_id("T.md");
    let mut st = egui::TextEdit::load_state(&h.ctx, id).unwrap();
    st.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(4))));
    st.store(&h.ctx, id);
    h.ctx.memory_mut(|m| m.request_focus(id));
    h.run_steps(2);
    press(&mut h, egui::Key::ArrowDown);
    assert!(h.query_by_label("Table cell").is_some());
    press(&mut h, egui::Key::ArrowUp);
    assert!(h.query_by_label("Table cell").is_none());
    assert!(h.ctx.memory(|m| m.has_focus(id)));
    // The buttons at the edges add rows and columns.
    let fig = h.get_by_label("Fig").rect().center();
    h.event(egui::Event::PointerMoved(fig));
    h.run_steps(2);
    let n = text(&mut h).lines().count();
    h.get_by_label("Add row after").click();
    h.run_steps(4);
    assert_eq!(text(&mut h).lines().count(), n + 1);
    h.get_by_label("Add column after").click();
    h.run_steps(4);
    assert_eq!(row(&mut h, 2).matches('|').count(), 4);
}

#[test]
fn live_preview_typesets_inline_math() {
    let f = fixture();
    let body = "Top\n\nSo $x^2 + y_1$ holds, and $\\frac{a}{b}$ too.\n\n- in a list: $\\sqrt{2}$\n\n$E = m c^2 + k$ starts a line.\n";
    fs::write(f.vault.join("M.md"), body).unwrap();
    let mut h = open_file(&f, "M.md");
    let caret = |h: &mut Harness<'static, EuropiumApp>, at: usize| {
        let id = editor::editor_id("M.md");
        let mut st = egui::TextEdit::load_state(&h.ctx, id).unwrap_or_default();
        st.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(at))));
        st.store(&h.ctx, id);
        h.ctx.memory_mut(|m| m.request_focus(id));
        h.run_steps(4);
    };
    caret(&mut h, 0);
    if let Ok(dir) = std::env::var("EUROPIUM_SHOT_DIR") {
        h.render().unwrap().save(std::path::Path::new(&dir).join("lpmath.png")).unwrap();
    }
    for t in ["x^2 + y_1", "\\frac{a}{b}", "\\sqrt{2}"] {
        assert!(h.query_by_label(t).is_some(), "{t}");
    }
    // They follow each other along the line.
    assert!(h.get_by_label("x^2 + y_1").rect().right() < h.get_by_label("\\frac{a}{b}").rect().left());
    // One that starts a line starts where the line does, here and in reading view.
    let frac = h.get_by_label("\\frac{a}{b}").rect();
    let left = h.get_by_label("x^2 + y_1").rect().left();
    let starts = |h: &mut Harness<'static, EuropiumApp>| {
        let r = h.get_by_label("E = m c^2 + k").rect();
        assert!(r.left() < left && left - r.left() < 40.0 && r.width() > 40.0, "{r:?}, not before {left}");
    };
    starts(&mut h);
    assert!(frac.left() > left);
    command(&mut h, "markdown:toggle-preview");
    h.run_steps(4);
    starts(&mut h);
    command(&mut h, "markdown:toggle-preview");
    h.run_steps(4);
    // With the cursor in one, it is source; the other stays.
    caret(&mut h, body.find("x^2").unwrap());
    assert!(h.query_by_label("x^2 + y_1").is_none());
    assert!(h.query_by_label("\\frac{a}{b}").is_some());
}

#[test]
fn web_viewer_draws_whole_pages() {
    let f = fixture();
    let mut h = open_file(&f, "Welcome.md");
    let _ = ws(&mut h).config.core_plugins.set("webviewer", serde_json::Value::Bool(true));
    // A page with a layout: a bar of links, colours, a form; tall enough to scroll.
    let html = r#"<!doctype html><html><head><title>Site</title><style>
        body { margin: 0; font: 16px sans-serif; background: #123456 }
        nav { display: flex; height: 60px; background: #ff0000 }
        nav a { display: block; width: 200px; height: 60px }
        .tall { height: 3000px }
        #low { display: block; height: 400px; background: #00ff00 }
        input { width: 300px; height: 40px; display: block }
        </style></head><body><nav><a href="/one">One</a><a href="two">Two</a></nav>
        <form action="/find"><input name="q" type="text"></form>
        <div class="tall"></div><a id="low" href="https://other.org/">Low</a></body></html>"#;
    let page = europium::html::to_markdown(html, "https://ex.com/dir/");
    ws(&mut h).web.insert("https://ex.com/dir/", Ok(page));
    for u in ["https://ex.com/one", "https://ex.com/dir/two", "https://ex.com/find?q=moss", "https://other.org/"] {
        ws(&mut h).web.insert(u, Ok(europium::html::Page { title: u.into(), markdown: "Elsewhere".into(), full: "Elsewhere".into(), ..Default::default() }));
    }
    let start = |h: &mut Harness<'static, EuropiumApp>| {
        ws(h).open_web("https://ex.com/dir/", true);
        h.run_steps(2);
        command(h, "webviewer:toggle-reader-mode");
        wait_page(h, |w, _| w.0);
    };
    // Its thread takes a moment.
    #[track_caller]
    fn wait_page(h: &mut Harness<'static, EuropiumApp>, ok: impl Fn((bool, Option<String>), &mut Harness<'static, EuropiumApp>) -> bool) {
        for _ in 0..200 {
            h.run_steps(1);
            let w = ws(h);
            let uid = w.tabs[w.active].uid;
            let state = w.web.view(uid).map(|v| v.state());
            if let Some(s) = state
                && ok(s, h)
            {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        panic!("the page did not come to that");
    }
    #[track_caller]
    fn wait_url(h: &mut Harness<'static, EuropiumApp>, url: &str) {
        for _ in 0..200 {
            h.run_steps(1);
            let w = ws(h);
            if matches!(w.tabs[w.active].view(), super::View::Web(u) if u == url) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        let w = ws(h);
        panic!("not at {url}, but {:?}", w.tabs[w.active].view());
    }
    start(&mut h);
    let r = h.get_by_label("Web page").rect();
    let colour = |h: &mut Harness<'static, EuropiumApp>, x: f32, y: f32| {
        let img = h.render().unwrap();
        let p = img.get_pixel((r.left() + x) as u32, (r.top() + y) as u32).0;
        [p[0], p[1], p[2]]
    };
    assert_eq!(colour(&mut h, 450.0, 30.0), [255, 0, 0]);
    assert_eq!(colour(&mut h, 450.0, 400.0), [0x12, 0x34, 0x56]);
    // What the pointer is on, and links: laid out side by side.
    let two = r.min + egui::vec2(300.0, 30.0);
    h.event(egui::Event::PointerMoved(two));
    wait_page(&mut h, |s, _| s.1.as_deref() == Some("https://ex.com/dir/two"));
    click_at(&mut h, two);
    wait_url(&mut h, "https://ex.com/dir/two");
    // With Ctrl, in a new tab.
    start(&mut h);
    let tabs = ws(&mut h).tabs.len();
    h.event(egui::Event::PointerMoved(r.min + egui::vec2(100.0, 30.0)));
    wait_page(&mut h, |s, _| s.1.as_deref() == Some("https://ex.com/one"));
    h.event(egui::Event::ModifiersChanged(egui::Modifiers::COMMAND | egui::Modifiers::CTRL));
    click_at(&mut h, r.min + egui::vec2(100.0, 30.0));
    wait_url(&mut h, "https://ex.com/one");
    assert_eq!(ws(&mut h).tabs.len(), tabs + 1);
    h.event(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
    // The form.
    start(&mut h);
    click_at(&mut h, r.min + egui::vec2(100.0, 80.0));
    h.run_steps(2);
    type_text(&mut h, "moss");
    h.key_press(egui::Key::Enter);
    wait_url(&mut h, "https://ex.com/find?q=moss");
    // To the end, with the keyboard, and the wheel back.
    start(&mut h);
    click_at(&mut h, r.min + egui::vec2(500.0, 400.0));
    h.key_press(egui::Key::End);
    let low = r.min + egui::vec2(100.0, r.height() - 100.0);
    wait_page(&mut h, |_, h| colour(h, 100.0, r.height() - 100.0) == [0, 255, 0]);
    h.event(egui::Event::PointerMoved(low));
    h.event(egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: egui::vec2(0.0, 9000.0), phase: egui::TouchPhase::Move, modifiers: egui::Modifiers::NONE, source: egui::MouseWheelSource::Wheel });
    wait_page(&mut h, |_, h| colour(h, 450.0, 30.0) == [255, 0, 0]);
    // Closed, its thread goes.
    let uid = { let w = ws(&mut h); w.tabs[w.active].uid };
    command(&mut h, "workspace:close");
    h.run_steps(3);
    assert!(ws(&mut h).web.view(uid).is_none());
}

// ---- sharing a vault with another app -------------------------------------

/// Opens every file of the vault `$COMPAT_VAULT` in every mode; with
/// `$COMPAT_EDIT` also edits it the way a person would.
#[test]
#[ignore]
fn compat_tour() {
    let v = fs::canonicalize(std::env::var("COMPAT_VAULT").unwrap()).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let f = Fixture { global: dir.path().join("europium.json"), vault: v.clone(), _dir: dir };
    let (root, global) = (v.clone(), f.global.clone());
    let mut h = Harness::builder().with_size(egui::vec2(1280.0, 800.0)).allow_missing_glyphs().with_accessibility_check(false).build_eframe(move |cc| {
        cc.egui_ctx.set_fonts(crate::ui::theme::fonts("", "", ""));
        EuropiumApp::with_global(cc, Startup::Vault(root), GlobalConfig::load_from(&global))
    });
    h.run_steps(5);
    println!("restored: {:?}", ws(&mut h).tabs.iter().map(|t| t.view().path().unwrap_or("").to_string()).collect::<Vec<_>>());
    let files: Vec<String> = ws(&mut h).vault.files().map(|e| e.path.clone()).collect();
    for p in &files {
        ws(&mut h).open_path(p, false, None);
        h.run_steps(3);
        if paths::is_markdown(p) {
            command(&mut h, "markdown:toggle-preview");
            command(&mut h, "markdown:toggle-preview");
        }
    }
    for c in ["graph:open", "graph:open-local", "backlink:open", "outgoing-links:open", "tag-pane:open", "outline:open", "bookmarks:open", "properties:open", "app:open-settings", "switcher:open", "command-palette:open"] {
        command(&mut h, c);
        h.run_steps(5);
    }
    ws(&mut h).save_all();
    ws(&mut h).save_session();
    if std::env::var("COMPAT_EDIT").is_err() {
        return;
    }
    ws(&mut h).modal = None;
    ws(&mut h).settings_open = false;
    for p in files.iter().filter(|p| paths::is_markdown(p)) {
        let Some(b) = ws(&mut h).buffer(p) else { continue };
        let props = europium::props::read(&b.text);
        let mut t = b.text.clone();
        if let Some(mut pr) = props {
            pr.push(("europium_added".into(), links::PropValue::Text("yes: it was".into())));
            t = europium::props::write(&t, &pr, &serde_json::json!({}));
        }
        t.push_str("\nEdited in Europium. [[Home]] #europium\n");
        ws(&mut h).buffers.get_mut(p).unwrap().set_text(t);
        ws(&mut h).save(p);
    }
    for c in ["daily-notes", "zk-prefixer", "canvas:new-file", "bases:new-file", "file-explorer:new-file"] {
        command(&mut h, c);
        h.run_steps(5);
    }
    let w = ws(&mut h);
    w.config.app.set("showLineNumber", serde_json::json!(false)).unwrap();
    w.config.appearance.set("theme", serde_json::json!("obsidian")).unwrap();
    w.config.core_plugins.set("slides", serde_json::json!(false)).unwrap();
    w.set_plugin_setting("daily-notes.json", "autorun", serde_json::json!(false));
    w.save_bookmarks();
    let mut m = commands::load_hotkeys(&w.vault.config_dir());
    m.insert("graph:open".into(), serde_json::json!([{"modifiers": ["Alt"], "key": "G"}]));
    commands::save_hotkeys(&w.vault.config_dir(), &m).unwrap();
    println!("notices: {:?}", w.notices.iter().map(|n| n.text.clone()).collect::<Vec<_>>());
    // A canvas, a base, then renames.
    let t = w.buffer("Board.canvas").unwrap().text.clone();
    let mut c = europium::canvas::Canvas::parse(&t);
    c.nodes[0].x += 10.0;
    w.buffers.get_mut("Board.canvas").unwrap().set_text(c.to_text());
    w.save("Board.canvas");
    let t = w.buffer("Table.base").unwrap().text.clone();
    let mut b = europium::bases::Base::parse(&t).unwrap();
    let t = b.set_sort(0, &[("file.mtime".into(), true)]);
    w.buffers.get_mut("Table.base").unwrap().set_text(t);
    w.save("Table.base");
    for (a, b) in [("Projects/Plan.md", "Projects/New Plan (v2).md"), ("assets/pic.png", "assets/new pic.png"), ("A", "AA")] {
        w.rename(a, b, Some(true));
    }
    h.run_steps(5);
    ws(&mut h).save_all();
    ws(&mut h).save_session();
}

#[test]
fn edits_by_another_app_are_merged() {
    let f = fixture();
    let mut h = open_file(&f, "Ideas.md");
    fs::write(f.vault.join("Ideas.md"), "one\ntwo\nthree\n").unwrap();
    ws(&mut h).on_external_change();
    assert_eq!(ws(&mut h).buffer("Ideas.md").unwrap().text, "one\ntwo\nthree\n");
    // Edited here and there.
    ws(&mut h).buffers.get_mut("Ideas.md").unwrap().set_text("one\ntwo\nTHREE\n".into());
    std::thread::sleep(std::time::Duration::from_millis(20));
    fs::write(f.vault.join("Ideas.md"), "ONE\ntwo\nthree\n").unwrap();
    ws(&mut h).on_external_change();
    assert_eq!(ws(&mut h).buffer("Ideas.md").unwrap().text, "ONE\ntwo\nTHREE\n");
    ws(&mut h).save("Ideas.md");
    assert_eq!(fs::read_to_string(f.vault.join("Ideas.md")).unwrap(), "ONE\ntwo\nTHREE\n");
}

#[test]
fn settings_changed_by_another_app_apply() {
    let f = fixture();
    let mut h = open_file(&f, "Ideas.md");
    let dir = f.vault.join(".obsidian");
    fs::write(dir.join("app.json"), r#"{"showLineNumber": true, "later": [1]}"#).unwrap();
    fs::write(dir.join("bookmarks.json"), r#"{"items":[{"type":"file","path":"Orphan.md"}]}"#).unwrap();
    ws(&mut h).on_config_change();
    assert!(ws(&mut h).config.app.bool("showLineNumber"));
    assert_eq!(ws(&mut h).bookmarks, vec!["Orphan.md"]);
    // Our change keeps theirs.
    ws(&mut h).config.app.set("tabSize", serde_json::json!(2)).unwrap();
    let v: serde_json::Value = serde_json::from_str(&fs::read_to_string(dir.join("app.json")).unwrap()).unwrap();
    assert_eq!(v, serde_json::json!({"showLineNumber": true, "later": [1], "tabSize": 2}));
    // A file that cannot be read is not written over.
    fs::write(dir.join("app.json"), "{\"showLineNumber\": tr").unwrap();
    ws(&mut h).on_config_change();
    assert!(ws(&mut h).config.app.bool("showLineNumber"));
    assert!(ws(&mut h).config.app.set("tabSize", serde_json::json!(3)).is_err());
    assert_eq!(fs::read_to_string(dir.join("app.json")).unwrap(), "{\"showLineNumber\": tr");
}

#[test]
fn opens_where_the_other_app_left_off() {
    let f = fixture();
    let dir = f.vault.join(".obsidian");
    let theirs = r#"{"main":{"id":"m","type":"split","children":[{"id":"t","type":"tabs","children":[
        {"id":"a","type":"leaf","state":{"type":"markdown","state":{"file":"Ideas.md","mode":"preview","source":false}}},
        {"id":"b","type":"leaf","state":{"type":"markdown","state":{"file":"Orphan.md","mode":"source","source":false}}}],"currentTab":1}],"direction":"vertical"},
        "active":"b","lastOpenFiles":[]}"#;
    fs::write(dir.join("workspace.json"), theirs).unwrap();
    let mut h = harness(&f, Startup::Vault(f.vault.clone()));
    h.run_steps(4);
    let w = ws(&mut h);
    assert_eq!(w.tabs.iter().filter_map(|t| t.view().path()).collect::<Vec<_>>(), vec!["Ideas.md", "Orphan.md"]);
    assert_eq!(w.active_file().as_deref(), Some("Orphan.md"));
    w.save_session();
    assert_eq!(fs::read_to_string(dir.join("workspace.json")).unwrap(), theirs);
}

#[test]
fn graph_settings_keep_their_numbers() {
    let mut v = serde_json::json!({"nodeSizeMultiplier": 1.2, "linkDistance": 200, "futureKey": 1});
    let o = super::graph::Opts::load(&v);
    o.store(&mut v);
    assert_eq!((&v["nodeSizeMultiplier"], &v["linkDistance"], &v["futureKey"]), (&serde_json::json!(1.2), &serde_json::json!(200), &serde_json::json!(1)));
}

#[test]
fn links_in_properties_and_saved_layouts() {
    let f = fixture();
    fs::write(f.vault.join("Linked.md"), "---\nup: \"[[Ideas|Up there]]\"\n---\nText").unwrap();
    let dir = f.vault.join(".obsidian");
    let theirs = r#"{"workspaces":{"Desk":{"main":{"type":"split","children":[{"type":"tabs","children":[{"type":"leaf","state":{"type":"markdown","state":{"file":"Orphan.md"}}}]}]}}},"active":"Desk"}"#;
    fs::write(dir.join("workspaces.json"), theirs).unwrap();
    let mut h = open_file(&f, "Linked.md");
    h.run_steps(3);
    h.get_all(egui_kittest::kittest::By::new().role(Role::Link).label("Up there")).next().unwrap().click();
    h.run_steps(4);
    assert_eq!(ws(&mut h).active_file().as_deref(), Some("Ideas.md"));
    // Layouts saved elsewhere open, and stay as they are there.
    let w = ws(&mut h);
    assert_eq!(w.workspaces().0.iter().map(|x| x.0.as_str()).collect::<Vec<_>>(), ["Desk"]);
    w.load_workspace("Desk");
    assert_eq!(w.active_file().as_deref(), Some("Orphan.md"));
    w.delete_workspace("Desk");
    assert!(w.workspaces().0.is_empty());
    assert_eq!(fs::read_to_string(dir.join("workspaces.json")).unwrap(), theirs);
}

#[test]
fn dates_read_as_the_language_writes_them() {
    let f = fixture();
    fs::write(f.vault.join("Dated.md"), "---\nstarted: 2024-03-01\n---\nText").unwrap();
    let mut h = open_file(&f, "Dated.md");
    h.run_steps(3);
    if let Some(dir) = std::env::var_os("EUROPIUM_SHOT_DIR") {
        h.render().unwrap().save(std::path::Path::new(&dir).join("dates.png")).unwrap();
    }
    let text = |h: &mut Harness<'static, EuropiumApp>| ws(h).buffer("Dated.md").unwrap().text.clone();
    // From the calendar.
    h.get_by_label("started: calendar").click();
    h.run_steps(3);
    if let Some(dir) = std::env::var_os("EUROPIUM_SHOT_DIR") {
        h.render().unwrap().save(std::path::Path::new(&dir).join("calendar.png")).unwrap();
    }
    h.get_by_label("2024-03-15").click();
    h.run_steps(4);
    assert!(text(&mut h).contains("started: 2024-03-15"), "{}", text(&mut h));
    // Typed.
    let field = h.get_by_role_and_label(Role::TextInput, "started");
    assert_eq!(field.value().as_deref(), Some("03/15/2024"));
    field.click();
    h.run_steps(2);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    h.run_steps(1);
    h.event(egui::Event::Text("12/24/2025".into()));
    h.run_steps(1);
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
    assert!(text(&mut h).contains("started: 2025-12-24"), "{}", text(&mut h));
    // To its day's note.
    h.get_by_label("started: daily note").click();
    h.run_steps(4);
    assert_eq!(ws(&mut h).active_file().as_deref(), Some("Daily/2025-12-24.md"));
}

#[test]
fn canvas_cards_show_web_pages_and_properties() {
    let f = fixture();
    fs::write(f.vault.join("Dated.md"), "---\nstarted: 2024-03-01\nup: \"[[Ideas]]\"\n---\nText").unwrap();
    fs::write(f.vault.join("Web.canvas"), r#"{"nodes":[{"id":"a","type":"link","url":"https://ex.com/","x":0,"y":0,"width":400,"height":300},{"id":"b","type":"file","file":"Dated.md","x":450,"y":0,"width":300,"height":300}],"edges":[]}"#).unwrap();
    let mut h = open_file(&f, "Welcome.md");
    let page = europium::html::to_markdown("<html><head><title>Example</title></head><body style='background:#fed'><h1>Hello there</h1><p>Some words</p></body></html>", "https://ex.com/");
    ws(&mut h).web.insert("https://ex.com/", Ok(page));
    ws(&mut h).open_path("Web.canvas", true, None);
    for _ in 0..200 {
        h.run_steps(1);
        if ws(&mut h).web.card_drawn() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    h.run_steps(3);
    if let Some(dir) = std::env::var_os("EUROPIUM_SHOT_DIR") {
        h.render().unwrap().save(std::path::Path::new(&dir).join("webcard.png")).unwrap();
    }
    assert!(ws(&mut h).web.card_drawn());
}

#[test]
fn offline_mode_stops_the_web() {
    let _web = WEB.lock().unwrap_or_else(|e| e.into_inner());
    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    server.set_nonblocking(true).unwrap();
    let at = format!("http://{}", server.local_addr().unwrap());
    let f = fixture();
    fs::write(f.vault.join("Pic.md"), format!("hello\n\n![p]({at}/p.png)\n")).unwrap();
    fs::write(f.vault.join("Web.canvas"), format!(r#"{{"nodes":[{{"id":"a","type":"link","url":"{at}/","x":0,"y":0,"width":400,"height":300}}],"edges":[]}}"#)).unwrap();
    let mut h = open_file(&f, "Welcome.md");
    h.run_steps(2);
    h.get_by_label("Offline mode").click();
    h.run_steps(3);
    assert!(europium::net::offline());
    let ctx = h.ctx.clone();
    for p in ["Pic.md", "Web.canvas"] {
        ws(&mut h).open_path(p, true, None);
        h.run_steps(5);
        if p == "Pic.md" {
            command(&mut h, "markdown:toggle-preview");
            h.run_steps(5);
        }
    }
    assert!(matches!(ws(&mut h).web.get(&at, &ctx), Some(Err(_))));
    ws(&mut h).open_web(&at, true);
    h.run_steps(5);
    if let Some(dir) = std::env::var_os("EUROPIUM_SHOT_DIR") {
        h.render().unwrap().save(std::path::Path::new(&dir).join("offline.png")).unwrap();
    }
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert!(server.accept().is_err(), "a connection was made");
    h.get_by_label("Offline mode").click();
    h.run_steps(3);
    assert!(!europium::net::offline());
    // And now it is.
    ws(&mut h).web.get(&at, &ctx);
    std::thread::sleep(std::time::Duration::from_millis(500));
    assert!(server.accept().is_ok());
}

#[test]
fn vaults_can_be_deleted() {
    let dir = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(dir.path()).unwrap();
    let v = root.join("Doomed");
    fs::create_dir_all(v.join(".obsidian")).unwrap();
    fs::write(v.join("Note.md"), "secret").unwrap();
    let g = root.join("cfg/europium.json");
    let mut gc = GlobalConfig::load_from(&g);
    gc.touch(&root.join("gone/vault")); // missing, so the chooser stays up
    gc.save().unwrap();
    gc.vaults.push(europium::config::KnownVault { path: v.clone(), ts: 1 });
    gc.save().unwrap();
    let mut h = Harness::builder().with_size(egui::vec2(800.0, 600.0)).build_eframe(move |cc| {
        cc.egui_ctx.set_fonts(crate::ui::theme::fonts("", "", ""));
        EuropiumApp::with_global(cc, Startup::None, GlobalConfig::load_from(&g))
    });
    h.run_steps(3);
    let row = h.get_by_label("Doomed").rect();
    h.drag_at(egui::pos2(row.right() - 19.0, row.top() + 27.0));
    h.drop_at(egui::pos2(row.right() - 19.0, row.top() + 27.0));
    h.run_steps(3);
    h.get_by_label("Delete vault...").click();
    h.run_steps(3);
    if let Some(dir) = std::env::var_os("EUROPIUM_SHOT_DIR") {
        h.render().unwrap().save(std::path::Path::new(&dir).join("delete.png")).unwrap();
    }
    assert!(v.exists());
    h.get_by_label("Delete forever").click();
    h.run_steps(3);
    assert!(!v.exists());
    assert!(h.query_by_label("Doomed").is_none());
}

/// Held by tests that use connections, which offline mode would stop.
static WEB: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[test]
fn emoji_are_whole_characters() {
    let f = fixture();
    fs::write(f.vault.join("Emoji.md"), "a👩\u{200d}🚀b").unwrap();
    let mut h = open_file(&f, "Emoji.md");
    ws(&mut h).config.app.set("livePreview", serde_json::json!(true)).unwrap();
    h.run_steps(2);
    h.get_by_label("Note content").focus();
    h.run_steps(2);
    let press = |h: &mut Harness<'static, EuropiumApp>, k| {
        h.key_press(k);
        h.run_steps(3);
    };
    // To the start, past the first letter and the emoji, and delete it.
    press(&mut h, egui::Key::Home);
    press(&mut h, egui::Key::ArrowRight);
    press(&mut h, egui::Key::ArrowRight);
    press(&mut h, egui::Key::Backspace);
    ws(&mut h).save_all();
    assert_eq!(fs::read_to_string(f.vault.join("Emoji.md")).unwrap(), "ab");
}
