# Changelog

## 0.1.0 (in progress)

### 10 December 2026

- Emoji show in color, and each is one character when moving the cursor and deleting.
- Ready-made downloads for Linux and Windows.
- Europium is free software under the GNU GPL, version 3.
- The interface is in English only for now. Dates follow your language.
- Offline mode: a button in the bottom right corner stops Europium from loading anything from the web.
- Deleting a vault, from the vault list or outside the app, deletes everything Europium kept about it.
- Moving a vault between apps is safe: settings, notes, canvases and bookmarks changed by another app show up at once, edits made on both sides are merged, and files keep their encoding, unknown settings and formatting.
- Split panes, pop-out windows, sidebar views and saved layouts come along when a vault moves from another app.
- Audio files play, on their own and in notes.
- Reading view: single line breaks show, web addresses are links, footnotes are numbered and gathered at the end, pictures sit in their line, and HTML shows as it reads. Block ids are hidden.
- Live Preview marks links to missing notes, outside links, footnotes and a code block's language. Any character in a task's box checks it.
- Links in properties open with a click. Canvases show among backlinks.
- Dates in properties read the way your language writes them, with a calendar to pick from and a link to the day's note.
- Canvas cards show web pages as designed (select one to scroll and click in it), and notes with their title and properties.
- Markdown code blocks are colored in Reading view.
- File names show without their extension, and the open tab stays visible however many there are.
- Fixed: line numbers were cut off in narrow panes, and small pictures were stretched.
- Bases: many more formula functions, with regular expressions, durations, links and lists, and summaries of your own.
- Search covers canvases and every file name, compares properties (`[rating:>3]`), and ignores accents.
- Themes: print styles no longer leak onto the screen, more ways of writing colors work, and a custom accent has the right shades.
- Dates are written in your language, in any format.
- Links to headings with formatting, and to blocks, go to the right place, in Reading view too.
- Live Preview draws tables, callouts, embedded notes, diagrams and formulas as they read; click one to edit its source.
- Tables are edited in their cells: click a cell and type, Tab and Enter move on (and add a row at the end), the arrow keys go in and out, + at the edges adds rows and columns, and a cell's menu sorts, moves, aligns, duplicates and deletes them.
- Formulas inside a sentence are typeset in Live Preview.
- Web viewer: with reader mode off, pages show as they were designed, with their layout, pictures, links and search boxes. Scripts don't run.
- Vim: `.` repeats changes made in visual mode, registers (`"a`, `"0`, `"+`…), replace mode, `gu`/`gU`/`g~`, `W`/`B`/`E`, `n`/`N`/`*`/`#`, `H`/`M`/`L`, Ctrl+A/Ctrl+X, paging with Ctrl+D/U/F/B, and `:g`, `:v`, `:norm`, `:sort`, `:j`, `:set` and `:s///c`.
- A password-protected PDF asks for its password once, until you quit. It is never saved.
- Reading view: tables with borders and column alignment, callouts with icons, accent-coloured checkboxes, and a copy button that shows over code.
- Graph view: smoother motion and zooming, nodes sized by their links, flick to pan, arrow keys and +/- to move around, hover previews with Ctrl, a menu on each node, open in a new tab, split or window, groups you can drag into order, and copy a screenshot.
- Local graphs open beside their note, follow it as you move between notes, and keep their settings.
- Page preview settings: choose where hovering shows a preview and whether it needs Ctrl. Previews now also work in search, backlinks, outgoing links and bookmarks.
- PDF viewer: select text across pages, double-click a word, and come back to the same page, zoom and layout next time.
- Editor keys: Ctrl+Alt+Up/Down adds a cursor, Ctrl+Shift+K deletes the line, Ctrl+[ and Ctrl+] change the indent. Indenting keeps the cursor where it was.
- Focus on last note, and hotkeys for opening a link to the right or in a new window.
- Fixed: a formula at the start of a line was drawn too far left, and numbered lists on slides broke onto two lines.
- Fixed: some web pages never finished loading, such as ones in Arabic or Japanese.
- Fixed: a hotkey with an extra Shift no longer runs the command without it.

### 9 December 2026

- PDF viewer: find in the document (with whole words and accent options), select and copy text, copy a selection as a quote or a link, links to `#page=N` open at that page, a sidebar of thumbnails and the table of contents, fit height, two pages side by side, pages that follow a dark theme, and password-protected files.
- Bases: a kanban layout (columns per group, cards that move between them, hide and reorder columns), a Configure view dialog (name, layout, row height, card size, images, list markers and more), search, a limit on results, group by, adding and editing formulas, nested filter groups and filters for every view, duplicating and deleting views, resizing and hiding columns, display names, and where new items go and their template.
- Canvas: snapping to the grid and to other cards, Ctrl+drag on the board for a card of that size, Ctrl+drag a card to copy it, undo and redo, read-only mode, align, distribute, justify and arrange the selection, duplicate, narrow a note card to a heading or block, swap its file, web page cards, group labels and backgrounds, connection labels, directions and colours, Zoom to selection, a help list of gestures, Canvas settings, and export options (whole canvas or view, zoom, privacy).
- File list menus: open to the right or in a new window, make a copy, move, show in the system file manager, and new canvases and bases in a folder.
- The editor menu adds links, pastes as plain text, and pastes web content as Markdown.
- A file properties panel in the right sidebar, and F1 opens help.
- Images show as images in Live Preview, sized to fit or to `![[image.png|300]]`.
- Bases can live inside a note as a `base` code block, in reading view and Live Preview. Filters can use `this`, the note showing the base.
- Bases get a filter editor, a summary row (sum, average, median, earliest, unique…), a New button that fills in properties from the filters, Add view, Copy table and Export CSV.
- Canvas: drag on the board to select with a box, Ctrl+A to select everything, group the selection, and add notes or media from the vault.
- Read the changelog opens this list.
- Pin tabs, switch between recent tabs, zoom the window in and out, keep it on top, and close it from a command.
- Rename a heading and every link to it, open the link under the cursor to the right, and download a note's remote images into the vault.
- Canvas: export as an image, turn a text card into a note, jump to a group. Renaming a file updates the canvas cards that show it.
- Bases: switch views from the command palette.
- Format converter: move old `tag`, `alias` and `cssclass` frontmatter to lists.
- Open another vault, open a file from outside the vault, show the trash, and copy debug info.
- Web viewer: zoom, turn reader mode off to see the whole page, and a history of visited pages.
- Vim: text objects (`iw`, `a"`, `i(`, `ip`…), `f`/`t`/`;`/`,`, `%`, `{`/`}`, `.` repeat, `>>`/`<<`, `~`, marks, macros, block selection with Ctrl+V, `ZZ`, and a `:` command line (`:w`, `:q`, `:wq`, `:12`, `:s`, `:d`, with ranges).

### 7 December 2026

- Live Preview: Markdown syntax hides away from the cursor, with clickable checkboxes, links, bullets, quotes and rules.
- Split views: tab groups side by side or stacked, with draggable borders and tabs you can drag between them.
- Popout windows for tabs and tab groups.
- Page preview: hover a link with Ctrl/Cmd held to see the note.
- A properties editor above the note: typed values, lists as pills, adding, removing and changing types.
- Canvas: cards, notes, images, links and groups on an endless board, connected by arrows.
- Bases: tables, cards and lists of your notes, filtered, sorted and grouped by their properties, with formulas.

### 6 December 2026

- Spellchecking with suggestions, and basic Vim key bindings.
- Stacked tabs.
- File recovery: local snapshots of your notes, with a diff and restore.
- Note composer: merge notes, extract a selection or a heading into a new note.
- Graph view: colour groups, a local graph and a timelapse.
- Math, flowcharts and sequence diagrams in reading view, and code highlighting in the editor.
- Select several files in the file list to move or delete them together.
- CSS snippets.
- A new logo.
- Folding in reading view, multiple cursors, slides, footnotes, an audio recorder and a web viewer.
- Workspace layouts, table editing, PDF export and a PDF viewer.
- Bookmarks with groups, headings and searches.
- Themes, with a live preview while you choose one.

### 5 December 2026

- First version: a vault of Markdown files with a file list, an editor and a reading view.
- Links, embeds, tags, headings and properties, kept up to date when you rename or move a note.
- Backlinks, outgoing links, tags, outline and search panes.
- Quick switcher, command palette, settings and hotkeys.
- Graph view.
- Dark and light themes.
