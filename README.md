<h1 align="center">
  <img src="assets/logo.png" alt="Europium logo" width="140"><br>
  Europium
</h1>

<p align="center"><strong>A fast, native knowledge base for your Markdown notes.</strong></p>

<p align="center">
  <img src="https://img.shields.io/badge/built_with-Rust-dea584?logo=rust&logoColor=white" alt="Built with Rust">
  <img src="https://img.shields.io/badge/UI-egui-8a5cf5" alt="UI: egui">
  <img src="https://img.shields.io/badge/platform-Linux-informational?logo=linux&logoColor=white" alt="Platform: Linux">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-GPL--3.0-blue" alt="License: GPL-3.0"></a>
  <img src="https://img.shields.io/badge/status-early_development-orange" alt="Status: early development">
</p>

<p align="center">
  <a href="#tour">Tour</a> •
  <a href="#everything-it-does">Features</a> •
  <a href="#-install">Installation</a> •
  <a href="#shortcuts">Shortcuts</a> •
  <a href="#development">Development</a> •
  <a href="CHANGELOG.md">Changelog</a>
</p>

<div align="center">

<picture>
  <source media="(prefers-color-scheme: light)" srcset="docs/screenshots/editor-light.png">
  <img src="docs/screenshots/editor.png" alt="A note in Europium with properties, a callout, a formula, a table and its backlinks" width="100%">
</picture>

</div>

<br>

<table>
<tr>
<td width="25%" valign="top"><h3>Plain files</h3>A vault is a folder of <code>.md</code> files. Any editor can open them, with or without Europium.</td>
<td width="25%" valign="top"><h3>Linked</h3>Type <code>[[</code> to connect two notes. Rename one and every link to it follows.</td>
<td width="25%" valign="top"><h3>Native</h3>One Rust binary that draws its own window on the GPU. No web app in a wrapper.</td>
<td width="25%" valign="top"><h3>Yours</h3>No account, no cloud, no tracking. Your notes never leave your disk.</td>
</tr>
</table>

## Tour

### See how your ideas connect

Every link is a thread. Colour notes by tag or folder, drag them around, filter
them, or play back how your vault grew.

<img src="docs/screenshots/graph.png" alt="The graph view, with notes coloured by tag" width="100%">

### Think on an endless board

Canvas holds cards, notes, pictures and web pages, joined by arrows. Snap,
align and group them, then export the board as an image.

<img src="docs/screenshots/canvas.png" alt="A canvas explaining how basalt columns form" width="100%">

### Turn notes into a database

Bases read the properties in your notes and show them as a table, cards, a list
or a kanban board. Drag a card to another column and its note is updated.

<img src="docs/screenshots/bases.png" alt="A kanban board of trips, made from notes" width="100%">

### And the rest

<table>
<tr>
<td width="50%" valign="top"><img src="docs/screenshots/palette.png" alt="The command palette"><p align="center"><b>Command palette</b><br>Everything, two keystrokes away</p></td>
<td width="50%" valign="top"><img src="docs/screenshots/web.png" alt="A web page in the web viewer"><p align="center"><b>Web viewer</b><br>Read a page and keep it as a note</p></td>
</tr>
<tr>
<td width="50%" valign="top"><img src="docs/screenshots/slides.png" alt="A note presented as slides"><p align="center"><b>Slides</b><br>Any note becomes a talk</p></td>
<td width="50%" valign="top"><img src="docs/screenshots/editor-light.png" alt="Europium in light mode"><p align="center"><b>Light and dark</b><br>With accent colours, themes and CSS snippets</p></td>
</tr>
</table>

## Everything it does

<details open>
<summary><b>Writing</b></summary>
<br>

- **Live Preview** that hides Markdown syntax away from the cursor and draws tables, callouts, formulas and diagrams in place, or plain source mode
- **Tables** you type into: add, move, sort, align and delete rows and columns
- **Properties** as real fields (text, list, number, checkbox, date) instead of raw YAML
- **Reading view** with callouts, tasks, footnotes and embedded notes
- LaTeX math, Mermaid flowcharts and sequence diagrams, and highlighted code
- **Vim keys**, if you like them: text objects, registers, macros, marks, block selection, search and replace, and `:` commands
- Multiple cursors, folding, spellcheck, slash commands and smart lists
- Templates, daily notes and unique (timestamped) notes
- **Note composer** to merge notes or split one up
- **File recovery** with local snapshots you can compare and restore

</details>

<details>
<summary><b>Connecting</b></summary>
<br>

- **Backlinks** and unlinked mentions, in the sidebar or under each note
- Panels for outgoing links, outline, tags, properties and footnotes
- **Page preview**: hover a link to peek at the note behind it
- **Graph view** with filters, colour groups, local graphs and a timelapse
- **Canvas** boards with undo, alignment, groups and image export (`.canvas` files)
- **Bases** with filters, formulas, summaries, in-place editing and CSV export (`.base` files, or a `base` block inside a note)

</details>

<details>
<summary><b>Finding</b></summary>
<br>

- **Full-text search** with `tag:`, `path:`, `file:`, `line:`, `section:`, `[property]` and regex
- Quick switcher, command palette and bookmarks
- A random note, to rediscover old ideas

</details>

<details>
<summary><b>And more</b></summary>
<br>

- **PDF viewer** with search, text selection, thumbnails and links to pages, and export of notes to PDF
- **Web viewer** with a clean reader mode, or pages as they were designed (without scripts)
- **Audio recorder** for voice notes
- Split views, tab groups, stacked tabs, popout windows and saved workspaces
- Themes, accent colours and CSS snippets, in light and dark

</details>

## 📦 Install

Get the latest version from the [releases page](https://github.com/d1scard/Europium/releases/latest).

**Linux:** download the `.AppImage`, then make it executable and open it:

```sh
chmod +x Europium-*.AppImage
./Europium-*.AppImage
```

**Windows:** download the Windows `.zip`, extract it, and open `Europium.exe`. If
Windows says it protected your PC, choose **More info**, then **Run anyway**: the
app isn't signed.

### Build it yourself

You need [Rust](https://rustup.rs) 1.96 or newer, and on Linux the ALSA headers
for the audio recorder:

| Distribution | Package |
| --- | --- |
| Arch | `alsa-lib` |
| Debian, Ubuntu | `libasound2-dev` |
| Fedora | `alsa-lib-devel` |

```sh
git clone https://github.com/d1scard/Europium.git
cd Europium
cargo build --release
./target/release/europium ~/Notes
```

`~/Notes` can be any folder. Leave it out to reopen your last vault, or to pick
or create one.

> [!WARNING]
> Europium is young, so expect rough edges. Back up your notes before you trust it
> with an important vault.

## Shortcuts

| | | | |
| --- | --- | --- | --- |
| <kbd>Ctrl</kbd> <kbd>P</kbd> | Command palette | <kbd>Ctrl</kbd> <kbd>O</kbd> | Quick switcher |
| <kbd>Ctrl</kbd> <kbd>N</kbd> | New note | <kbd>Ctrl</kbd> <kbd>E</kbd> | Reading view |
| <kbd>Ctrl</kbd> <kbd>G</kbd> | Graph view | <kbd>Ctrl</kbd> <kbd>Shift</kbd> <kbd>F</kbd> | Search the vault |
| <kbd>Alt</kbd> + click | Add a cursor | <kbd>Ctrl</kbd> <kbd>,</kbd> | Settings |

You can change any of them in **Settings → Hotkeys**.

## Development

```sh
cargo test                              # unit and interface tests
cargo clippy --all-targets              # lints
cargo test readme_shots -- --ignored    # retake the screenshots above
```

| | |
| --- | --- |
| `src/*.rs` | The library, with no interface: vault, links, search, editing, bases, canvas |
| `src/ui/` | The app, built on [egui](https://github.com/emilk/egui) |
| `src/ui/ui_tests.rs` | Tests that drive the real app through `egui_kittest` |

## License

Europium is free and open source under the [GNU General Public License, version 3](LICENSE).
You can use, study, change and share it. If you share a changed version, it has
to stay open under the same license. The work of others that it includes is
listed in [THIRD-PARTY.md](THIRD-PARTY.md).

---

<div align="center">
<sub>Europium is an independent project. It is not affiliated with, endorsed by or connected to any other software or company.<br>All trademarks belong to their respective owners.</sub>
</div>
