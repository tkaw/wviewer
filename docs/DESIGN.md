# wviewer design

**English** | [日本語](DESIGN.ja.md)

This document explains how wviewer is put together and, above all, *why*.
It is for anyone who changes the code: the maintainer later on, a contributor, or an AI assistant working in the repository.
What each feature does is in the [specification](SPEC.md); how it is tested is in [TESTING.md](TESTING.md).

The approach follows the design (especially the safety policy) of [wfiler](https://github.com/tkaw/wfiler), a file manager by the same author.

## Contents

- [Goals](#goals)
- [Structure](#structure)
- [Main mechanisms](#main-mechanisms)
- [Safety policy](#safety-policy): [principles](#principles),
  [threats and measures](#threats-and-measures), [deliberate limits](#deliberate-limits)
- [Decision record](#decision-record)
- [Keeping this document current](#keeping-this-document-current)

## Goals

1. **Read-only: looking never makes anything happen.** Opening a document from a stranger must not put the computer at risk.
   This must not slow down ordinary documents or get in the way with confirmations.
2. **Light and fast.** Even for large files, the first screen appears right away.
3. **Keyboard-first.** The TUI and GUI share the same keys, and keys can be changed in the config file.
4. **Works the same on Windows, Linux and macOS.**

## Structure

wviewer is one crate with one binary. The TUI is always built; the GUI is
the `gui` feature, and HTML in the GUI the `html` feature (both on by
default; the static musl release leaves them out).

```
files ──► loader/ ──► Document ──┬──► app.rs + ui.rs   (TUI, ratatui)
          (one format each)      └──► gui/             (GUI, egui; pdfium and the WebView on top)
```

- **Loaders do not draw.** Each loader turns one format into the shared
  `Document` (lines, pages, tables, pictures). Both front ends draw the same
  `Document`, so search, page jumps, line numbers and resume positions mean
  the same in both.
- **Nothing on screen waits.** Loading, the search across files and source
  colors run on background threads; the screen shows what is ready and asks
  again.
- **The keys are shared.** `[keys]` maps keys to the actions of `app::Key`;
  the GUI follows the same map and adds a few keys of its own.

## Main mechanisms

### Loading ([`loader/`](../src/loader/), [`loading.rs`](../src/loading.rs), [`preview_cache.rs`](../src/preview_cache.rs))

`detect.rs` picks the format from the first bytes (the extension is only a
hint), and only for regular files. `text.rs` detects the encoding; `table.rs`
reads CSV, TSV and spreadsheets into one string of cells with 4-byte
offsets; `ooxml.rs` reads Word and PowerPoint, `pdf.rs` PDF (pdf_oxide,
with a quick first page), `epub.rs` EPUB, `markdown.rs` Markdown. Every
ZIP-based read goes through the caps in `limits.rs`. `loading.rs` runs the
loader on a thread and hands over the head of a large file first;
`preview_cache.rs` keeps the last 16 previews.

### Document and width ([`document.rs`](../src/document.rs), [`width.rs`](../src/width.rs), [`sanitize.rs`](../src/sanitize.rs))

`Document` is rendered into lines kept in one string with line ends.
Columns, wrapping, tabs and horizontal scrolling are computed by display
width. All text from a file passes through `sanitize` on its way to the
screen.

### TUI ([`app.rs`](../src/app.rs), [`ui.rs`](../src/ui.rs), [`images.rs`](../src/images.rs), [`syntax.rs`](../src/syntax.rs))

`App` holds the state (folder, selection, preview, search, results) and
handles keys in `on_key`; `ui.rs` draws it. `images.rs` decodes pictures
with size caps and draws them with ratatui-image; `syntax.rs` colors the
visible lines from parser states saved by a background thread.

### Search across files ([`grep.rs`](../src/grep.rs))

Walks the folder on a thread (not across disks, not through folder links),
loads each file with the same loaders, and searches the displayed text.
The TUI, the GUI and `--grep` share it.

### Settings and saved state ([`config.rs`](../src/config.rs), [`private.rs`](../src/private.rs), [`bookmarks.rs`](../src/bookmarks.rs), [`positions.rs`](../src/positions.rs), [`recent.rs`](../src/recent.rs), [`lang.rs`](../src/lang.rs), [`help.rs`](../src/help.rs))

`config.rs` parses the config and the key map (the defaults are the text of
`default_config.toml`, checked by a test). `private.rs` holds the trust
check, the 1 MiB cap and private writes used by the config, bookmarks,
positions and recent files. `recent.rs` times the file shown, for the TUI and
the GUI alike, and holds the list both draw. `lang.rs` picks English or Japanese; `help.rs` builds the help
screen of both front ends from the key map.

### GUI ([`gui/`](../src/gui/))

`mod.rs` is the egui app (lists, document, keys, the confirmation before a
web link); `view.rs` lays out the document; `worker.rs` loads in the
background. `math.rs` lays out the formulas of a Markdown file on that thread
(RaTeX) and draws them over room left in the line; the loader only notes
where they are (`MathSpan`). `pdf.rs` / `pdf_view.rs` draw PDF pages with pdfium, loaded at
run time; `pdf_layout.rs` decides which pages go side by side and where. `html.rs` shows HTML in the OS WebView (wry) with scripts off and
network cut, and decides which navigation is allowed; `webkit.rs` loads
WebKitGTK at run time on Linux; `epub_view.rs` shows EPUB chapters the same
way from a private temporary folder ([`tempdir.rs`](../src/tempdir.rs)).
`bookmarks_view.rs` is the bookmark tab, `recent_view.rs` the recent files
tab. [`desktop.rs`](../src/desktop.rs)
writes the Linux `.desktop` file.

## Safety policy

### Principles

1. **Looking never makes anything happen.** Showing a document never runs a program or a script in the page.
   It does not talk to the network (it does not fetch images, CSS or fonts from the web) and does not download anything.
   Moving through the list never stalls or jumps somewhere else by itself.
2. **Anything that goes outside is shown and confirmed first, and the default is No.**
   Before a web link is opened in the browser, the real target is shown and confirmed, not the text the page displays.
   `Enter` / `Esc` mean "do not open".
3. **What you see is what is there.** Characters in file names or content cannot control the terminal or disguise something as something else.
4. **Crafted files are not treated like ordinary ones.** Content is read on the assumption that it cannot be trusted;
   broken or huge files must not crash, hang, or use up the computer's resources.
5. **Your settings and state are yours alone.** A config that other users can change is not used.
6. **Checks run locally only, and the reason is explained in the user's words.**

### Threats and measures

| Threat | Measure | Where |
|---|---|---|
| Scripts in an HTML / EPUB page run just by opening it | Page scripts are disabled (on Linux `enable-javascript-markup` is turned off; on Windows / macOS wry's `with_javascript_disabled`). Only the scripts wviewer injects (link interception, scroll position) run | `src/gui/webkit.rs`, `src/gui/html.rs` |
| Opening a page fetches images or CSS from the web (telling the sender it was opened, leaking the IP address) | The WebView's http(s) traffic is sent to a proxy that leads nowhere (`127.0.0.1:1`) | `webkit.rs`, `html.rs` |
| The page moves to the web or elsewhere by itself (`<meta http-equiv="refresh">` and so on), opens new windows or downloads | Only local files and the blank page may be navigated to. Everything else is stopped, and only navigation caused by a click is treated as a link. New windows and downloads are refused | `html.rs` (`classify_navigation`), `webkit.rs` (`decide-policy`) |
| A forged "link clicked" message from the page opens the browser by itself | A web link is opened only after showing the real URL (with control characters made visible) and confirming. The default is "do not open" | `src/gui/mod.rs` (`confirm_external`) |
| A URL or file name is interpreted by a shell | No shell is used. The URL is passed as an argument to `xdg-open` / `open` / `rundll32` | `html.rs` (`open_external`) |
| Another user plants a folder or link in the temporary folder where an EPUB is unpacked, to redirect writes or swap the content | The folder is created fresh with a random name each time (0700 on Unix). Nothing existing is reused, files inside are only newly created and never overwritten, and names with `..` or absolute paths are skipped | `src/tempdir.rs`, `src/loader/epub.rs` (`extract`) |
| Zip bombs (a small Office document or EPUB that becomes huge when unpacked) | The sizes recorded inside are checked first (1 GiB total, 50,000 entries). Reading also stops at that size (256 MiB per entry, even if the recorded size is a lie) | `src/loader/limits.rs`, `ooxml.rs`, `epub.rs` |
| An image claiming huge dimensions uses up memory | Only images up to 20,000 pixels per side and 512 MiB of memory are decoded. Image files are limited to 256 MiB | `src/images.rs` (`decode`), `src/loader/mod.rs` |
| Selecting a pipe (FIFO) or device makes loading never finish or hang | Only regular files are opened (checked before content detection) | `src/loader/detect.rs` |
| The cross-file search wanders into network drives, other disks, `/proc` and so on | On Unix it does not leave the disk it started on. It does not follow symbolic links to folders | `src/grep.rs` (`collect_files`) |
| Control characters and escape sequences in file names or content control the terminal. Right-to-left overrides (making `fdp.exe` look like `exe.pdf`), invisible characters or tag characters disguise names and text or hide instructions | They are replaced with visible stand-ins (␛, `<U+202E>` and so on). The rules are the same as wfiler's, so ordinary uses such as emoji sequences, ZWJ / ZWNJ in Arabic script and variation selectors for kanji are kept. Such names get a red `!` in the list. Applied to the TUI and GUI lists, document text, table cells, search results, the EPUB table of contents, the status bar and the URL in the confirmation | `src/sanitize.rs`, `src/width.rs` (`sanitize`, `flatten`), `src/ui.rs`, `src/gui/mod.rs` |
| Another user changes the config file to change wviewer's behavior | On Unix the config file is used only if it and the folders above it belong to you or root and others cannot write to them (as OpenSSH and wfiler do; sticky folders are fine). Otherwise the defaults are used and the reason is shown | `src/private.rs` (`untrusted`), `src/config.rs` |
| Another user edits the bookmark file to point a bookmark somewhere else, or puts control characters in a bookmark name | `bookmarks.toml` gets the same ownership check as the config file; while it fails, bookmarks are neither read nor saved and the reason is shown. Names lose control characters and are cut to 100 characters, and are shown with invisible characters as stand-ins. Paths with control characters, relative paths and more than 1,000 entries are refused | `src/bookmarks.rs`, `src/ui.rs`, `src/gui/bookmarks_view.rs` |
| Another user edits the list of recent files so that an entry opens something else | `recent.txt` gets the same ownership check as the config file; while it fails, it is neither read nor written and the list says why. Relative paths and paths with control characters are skipped, and names are shown with invisible characters as stand-ins | `src/recent.rs`, `src/ui.rs`, `src/gui/recent_view.rs` |
| A huge config or state file makes wviewer hang | Only up to 1 MiB is read | `src/private.rs` (`read`) |
| A source file crafted to make the colorizer's regular expressions backtrack for a long time freezes the screen | Coloring is read in a background thread. Files over 2 MiB and lines over 10,000 bytes are not colored, fancy-regex stops at its backtracking limit, and a 64-line block that took the background thread over 0.1 s is shown without color instead of being read again for the screen | `src/syntax.rs` |
| A formula in a Markdown file is crafted to expand without end, nest deeply or grow huge, or hides characters | Macro expansion, nesting and size are limited by the formula library (RaTeX) and by wviewer (16 KB of source, 10,000 parts, 1,000 em, 3 seconds for a file), on the loading thread; a panic in the library is caught. A formula over a limit, or with invisible or direction-changing characters, is shown as its source with stand-ins | `src/gui/math.rs` |
| Other users read the resume-position file, the bookmarks or the recent files (lists of where your documents are) | They are written so only you can read and write them (file 0600 and newly created folders 0700 on Unix). They are written under another name and then renamed, so no half-written file is left | `src/private.rs` (`write`), `src/positions.rs`, `src/bookmarks.rs`, `src/recent.rs` |
| Tampered releases or dependency crates, hijacked GitHub Actions | Releases carry SHA-256 checksums (`SHA256SUMS.txt`) and, for the public repository, signed provenance. `cargo deny` checks known vulnerabilities, unmaintained crates, licenses and sources (crates.io only) on every push and weekly. Actions are pinned to commit SHAs and updated by Dependabot. Workflow tokens are read-only; only the job that creates the release can write. Builds use `--locked` | `deny.toml`, `.github/workflows/`, `.github/dependabot.yml` |

### Deliberate limits

- The checks are there to inform; they are not antivirus.
- There are no limits on how Excel (calamine) and PDF (pdf_oxide / pdfium) are parsed internally (that is left to the libraries).
  For .xlsx, only the unpacked size of the ZIP is checked first.
- On Windows, the cross-file search does not stop at network drives.
- On Windows, whether other users can change the config file (ACLs) is not checked yet.
- Release binaries are not code-signed (cost). Checksums and provenance are provided instead.
- In `deny.toml`, only the "unmaintained" notices for ttf-parser and chrono, used by pdf_oxide, and for bincode, used by syntect to read the built-in language definitions, are ignored, with the reason written down (they are not vulnerabilities, and there is no replacement version). The tool that rebuilds the language definitions (`scripts/gen-syntaxes`) is a separate crate, so its YAML reader (yaml-rust, unmaintained) is not part of wviewer.
- Text in HTML / EPUB pages shown as they look in the WebView is shown as it is (as in a browser).
  Switching to the text view (`P`) shows invisible characters as stand-ins too.
- WKWebView on macOS 13 and earlier cannot be given a proxy, so images and other resources on the web cannot be blocked there
  (page scripts are still disabled).
- A page can load CSS, images and other HTML from local files (to show books and documents with relative paths).
  Since scripts and network access are both blocked, what it reads cannot be sent anywhere.

## Decision record

New entries go at the bottom. Old rows are not rewritten; add a row saying what it replaces.

| When | Decision | Reason |
|---|---|---|
| 2026-12 | Adopt wfiler's safety policy. HTML / EPUB pages run no scripts and make no network requests, and external links are confirmed before opening | A read-only viewer that runs scripts or talks to the network just by opening a file is not the "just looking" the user expects |
| 2026-12 | Block network access with a dead-end proxy rather than stopping requests one by one | It works the same way on WebKitGTK, WebView2 and WKWebView, and misses nothing (images in CSS, fonts, iframes) |
| 2026-12 | Create the temporary folder with a new random name every time (not reused even when the same book is reopened) | A fixed name can be planted in advance. Unpacking is fast, so reuse gains little |
| 2026-12 | Set limits for crafted files where ordinary documents never hit them (1 GiB total for ZIP, 20,000 pixels for images) | Do not get in the way of ordinary documents (wfiler's principle 1). The files we want to stop are orders of magnitude larger |
| 2026-12 | Use the same invisible-character rules as wfiler, and apply them to document text too (shown as stand-ins, not removed) | Hidden instructions and disguises fool the reader even in the text. Removing them would hide that something was there. The two apps should not judge differently |
| 2026-12 | A config file that others can write is not used, with a way to fix it shown (wviewer runs with the defaults rather than refusing to start) | The config changes behavior such as key bindings. Keep viewing working and drop only the risky config |
| 2026-12 | Adopt cargo-deny, SHA-pinned Actions, read-only tokens and provenance in the same form as wfiler. Releases are created as drafts from tags and published by hand by the maintainer | Supply-chain safety: a hijacked workflow or a wrong tag must not reach users directly |
| 2026-12 | Keep the README, design document and security policy in both English and Japanese (English in `README.md` / `DESIGN.md`, Japanese in `*.ja.md`; SECURITY.md holds both in one file — the same layout as wfiler) | With the repository public, people who do not read Japanese use it too. Each reader can read one language. The two are kept in step |
| 2026-12 | Folder bookmarks use wfiler's keys (`b` list, `B` add, `1`–`9` go) and its `bookmarks.toml` format, in a file of their own next to the config. Page up loses `b` (still on `PageUp`, and `b` can be bound back) | People who use both apps get the same keys and a file that can be copied between them. A separate file because wviewer rewrites it on every change, which would lose comments in `config.toml`. A file it cannot read is never overwritten, so a hand edit is not lost |
| 2026-12 | Color source code with syntect, using only a selection of language definitions (about 30, 160 KB, built in) and the pure-Rust fancy-regex. Only the lines on screen are colored, from parser states that a background thread saves every 64 lines; files over 2 MiB or with lines over 10,000 bytes stay plain | Keep the program small and the first screen immediate. All of syntect's definitions are 370 KB, and oniguruma would need a C compiler for the static musl and ARM builds. fancy-regex reads only about 0.5 MB a second, so nothing on the screen may wait for it |
| 2026-12 | Lay out the documents as in wfiler: the README for the overview and install, `docs/SPEC.md` for what wviewer does (sections with IDs that tests and manual checks cite), `docs/TESTING.md` for the tests and numbered manual checks, `docs/test-records/` for what was tested per release, `CHANGELOG.md` as the release text, `CONTRIBUTING.md` for the working rules. All in English and Japanese | The README had grown into the manual. With one place for each kind of fact, a change knows what to update, and the two projects are maintained the same way |
| 2026-12 | In the GUI, `+` / `-` / `0` zoom every document (text size, and the WebView's page zoom for HTML and EPUB), not only PDF pages; the size is kept for the session but not saved. The TUI has no zoom. The help key and `+` / `-` / `0` reach wviewer even after a click has given the keys to an HTML / EPUB page | A reader expects the same zoom keys for every format. In a terminal the text size is the terminal's font. Without the exception the help key silently did nothing over a page, which looked like a bug |
| 2026-12 | The WebView's size and place are set again every time it is shown, after it is shown (not only when the area changes), and the area given to it is cut to what egui shows | On Linux the WebView is a GTK window of its own: showing it again puts back the size GTK last knew, which undid a size set while it was hidden behind the contents list, the help or a dialog. egui cuts off a chapter bar that is too wide for a narrow window, but a native window is not cut off, so the page reached past the edge |
| 2026-12 | The GUI darkens the whole window (`{` / `}`, `[display] brightness`) by laying black over it: over egui's drawing on the top layer, and over an HTML / EPUB page with a fixed, click-through element that wviewer's own script adds to the page. Not the screen's brightness, not each image's colors, and not in the TUI | One layer darkens text, images, PDF pages and the controls alike at no cost per item. The WebView is a native window above egui, so egui's layer cannot reach it; the page's own scripts stay off, only wviewer's script runs. Changing the screen's brightness needs OS rights and affects other apps. In a terminal the colors and the screen are the terminal's |
| 2026-12 | Typeset math in Markdown in the GUI with RaTeX (a Rust port of KaTeX, with its fonts), drawn by egui. Not with KaTeX / MathJax in the WebView. The loader keeps the LaTeX source in the text and only notes where the formulas are. Chemistry (`\ce`) is left out | No JavaScript, nothing downloaded, and Markdown keeps working without a WebView. Search, line numbers, `--dump` and the TUI go on using the same text. Drawing glyphs and not pictures keeps formulas sharp at every zoom. `\ce` would add another version of the regex engine. The TUI build contains none of it |
| 2026-12 | The two-page view (`D`, `X`, `C`) is for PDF pages in the GUI only. The first page stands alone by default, and `X` changes only which side a page is on: `]`, `[` and `Space` follow the reading order, and `←` / `→` keep their meaning (list / document). The state is kept for the session, with startup values in the config file, not per file | Only PDF has pages as pictures here; EPUB, Word and PowerPoint are shown as flowing content. A cover alone gives the pairs of the printed book. Keys that change meaning with the mode would break the keys shared with the terminal. The position file is not changed for a display setting |
| 2026-12 | Recently viewed files (`o`) are recorded only after being shown for `recent_seconds` (10) without a break, up to 100, in a file of their own (`recent.txt`) that gets the ownership check of the bookmarks. `0` turns it off. The open list does not change while files are recorded | Moving through a folder previews every file on the way, so recording each one would bury the files that were read. The positions file cannot serve: it forgets files left at the top and cannot be turned off separately. The history names what was read, so it is private and easy to clear or turn off; and since choosing an entry opens it, others must not be able to write entries. A list that reordered itself would make Enter open another file |

## Keeping this document current

Update this document in the same pull request when you:

- add, change or remove a safety measure (the "Threats and measures" table);
- make a decision that a later change could easily undo by accident ("Decision record");
- add a module or move work between the loaders, the TUI and the GUI ("Main mechanisms").

[CONTRIBUTING.md](../CONTRIBUTING.md) lists what else to update with each kind of change.

The English and Japanese versions keep the same sections in the same order.
