# <img src="assets/icon.svg" width="40" align="top" alt=""> wviewer

**English** | [日本語](README.ja.md)

A lightweight, read-only TUI document viewer for PDF, Word, Excel, PowerPoint, EPUB, CSV and Markdown.
The two-pane UI shows a file list on the left and a preview on the right, and can switch to a single pane.
Start it with `wviewer --gui` to use the same features in a window (GUI) (see below).

> In development. It currently shows text, Markdown, CSV and TSV, Excel (.xlsx / .xls), Word (.docx), PowerPoint (.pptx), PDF, EPUB (without DRM) and images (PNG, JPEG, GIF, BMP, WebP).
> Pictures embedded in Word and PowerPoint files are shown too: directly in Kitty, WezTerm, iTerm2 and Sixel-capable terminals, and drawn with character blocks elsewhere.
> The text encoding (UTF-8, Shift_JIS, EUC-JP, UTF-16) is detected automatically.
> The format is detected from the file's content, not its extension.

## Speed and size

wviewer is meant to start at once, show the first screen of a large file right away, and stay one small program.

These numbers were measured on 2026-12-11 with the Linux release builds (TUI: static x86-64 musl; GUI: x86-64 glibc)
on a cloud virtual machine: 4 vCPUs of an Intel Xeon at 2.3 GHz, files already in the OS file cache (second and later runs).
The tool is `scripts/bench.py` ([Measuring speed](#measuring-speed)). It drives the real program in a 160×48 tmux window,
so the times include drawing and reading the screen back (about 15 ms: `less` on a small file measures the same).
Your numbers will differ with the machine and the disk.

| File (TUI) | First screen | Fully loaded | Memory when loaded / peak |
| --- | --- | --- | --- |
| Text, 4 KB | 15 ms | 17 ms | 5 MB / 5 MB |
| Markdown, 0.2 MB (2,000 sections) | 21-26 ms | 24-28 ms | 6 MB / 7 MB |
| Word, 3,000 paragraphs | 22-25 ms | 25-28 ms | 5 MB / 5 MB |
| PowerPoint, 200 slides | 26 ms | 28-30 ms | 5 MB / 5 MB |
| PDF, 500 pages | 55 ms | 0.77-0.79 s | 10 MB / 20 MB |
| Excel, 200,000 rows | 65 ms | 0.97 s | 19 MB / 27 MB |
| CSV, 40 MB (900,000 rows) | 63-64 ms | 2.0 s | 79 MB / 135 MB |
| Text, 128 MB | 63-66 ms | 0.45 s | 145 MB / 145 MB |

- **While a large file loads**, the first part is already on screen and you can scroll; keys work as usual.
  A PageDown takes 4-5 ms to show (the measuring floor) whatever the file size.
- **PDF**: the first page is shown as a quick draft (text in top-to-bottom order, without the header/footer
  and layout analysis), then replaced by the full text once pdf_oxide has read every page.
  This cut the first screen from 0.25 s to about 55 ms (measured on a slower day: 0.35 s → 75 ms).
- **Moving through the file list** (`j`) shows the next file as fast as opening it does (the table above).
  Up to 16 files (128 MB) stay in memory, so going back is instant.
- **Memory**: wviewer tries to hold a file's content only once.
  - The lines on screen are kept as one string with the end of each line, not one string per line.
    UTF-8 text becomes the screen lines as read, so a 128 MB file peaks at 145 MB (it was 320 MB).
    Less copying also made it load about 30% faster (0.61 s → 0.45 s, scaled from before/after runs on the same day).
  - **Tables** (CSV, TSV, Excel) also keep all cell text in one string with 4-byte offsets (so one table holds up to 4 GiB).
    A 40 MB CSV peaks at 135 MB (522 MB with one string per cell).
  - Excel (.xlsx) sheets are built while the cells are read, without first making a grid of the whole sheet:
    200,000 rows peak at 27 MB instead of 64 MB.
- **Program size**: the TUI build for Linux x86-64 (musl) is 10.4 MiB (10,926,048 bytes), as one file.
  The GUI build (glibc) is 20.3 MiB (21,322,280 bytes), plus 7.9 MiB for the bundled `libpdfium.so`.
  Source code colors added 0.5 MiB to each (it was 9.9 MiB and 19.8 MiB just before): the language definitions are 0.15 MiB, syntect and its regular expressions the rest.
  About a third of the TUI's code is the PDF reader (pdf_oxide), then the Rust standard library and the image decoders.
  The libraries that the PDF reader uses (regular expressions, fonts, decryption and so on) are optimized for size,
  everything else for speed; with whole-program link-time optimization (`lto = "fat"`) this cut the TUI build
  from 10.7 MiB to 9.8 MiB with no change in load times for documents or images.
- **Source code colors** (2026-12-16, before and after measured alternately on the same day; that day the machine was slower than in the table):
  a 4 KB Rust file shows its first screen in 17-19 ms (16-20 ms before) with 6 MB of memory (5 MB),
  and a 1.9 MB one in 28-41 ms (26-33 ms) with 10 MB (7 MB). A PageDown still takes 6-8 ms.
  Languages are chosen and their regular expressions are built in a background thread, so the first screen does not wait for them
  (built on the screen's own thread, the 4 KB file took 135 ms). The background thread reads about 0.5 MB a second:
  after jumping to the end of the 1.9 MB file, the colors appear within about 4 seconds. Other formats are unchanged.
- **GUI**: the window appears 90-125 ms after start. It uses 128 MB (170 MB showing a PDF page) under Xvfb,
  of which about 70 MB is the software OpenGL driver (Mesa llvmpipe) of this virtual machine; with a GPU driver it differs.
- The glibc build loads large files faster than the musl build (CSV 40 MB 1.36 s, Excel 0.57 s, PDF 0.43 s),
  because musl's memory allocator is slower. It keeps more memory after loading, though.

### Measuring speed

`scripts/bench.py` makes test files and times the real program on each of them.
It needs Python 3 and tmux; making the files needs `pip install openpyxl python-docx python-pptx reportlab`.

```sh
python3 scripts/bench.py corpus /tmp/wvcorpus
cargo build --release
python3 scripts/bench.py tui target/release/wviewer /tmp/wvcorpus
# GUI: window time and memory (needs an X server and xdotool)
Xvfb :99 & DISPLAY=:99 python3 scripts/bench.py gui target/release/wviewer /tmp/wvcorpus
```

To measure the Linux release build (musl), build it with
`rustup target add x86_64-unknown-linux-musl` and `cargo build --release --no-default-features --target x86_64-unknown-linux-musl`.
When you change code that runs per line, per row or per page, measure the musl build too.

The release profile optimizes for speed (`opt-level = 3`), except for the dependencies listed under
`[profile.release.package]` in `Cargo.toml`, which are optimized for size (`opt-level = "s"`).
Optimizing everything for size makes the TUI build 8.5 MiB, but loading large files takes 5-30% longer
and large images 20-30% longer, so only libraries whose speed did not change are listed there.
(The PDF reader itself would save another 0.6 MiB, but a 500-page PDF then takes 6% longer to load.)
When you add one, compare `bench.py tui` before and after (also with a large image) in the same session.

## Install

Download the file for your OS from [Releases](https://github.com/tkaw/wviewer/releases), unpack it,
and put the `wviewer` inside (`wviewer.exe` on Windows) somewhere on your `PATH`.

| OS | File |
| --- | --- |
| Linux (x86_64 / ARM64) | `wviewer-<version>-x86_64-unknown-linux-musl.tar.gz` / `aarch64-unknown-linux-musl` |
| macOS (Intel / Apple silicon) | `wviewer-<version>-x86_64-apple-darwin.tar.gz` / `aarch64-apple-darwin` |
| Windows (x64 / ARM64) | `wviewer-<version>-x86_64-pc-windows-msvc.zip` / `aarch64-pc-windows-msvc` |

The Linux build (musl) is statically linked, so it runs on any distribution, but it does not include the GUI.
For the GUI, get `wviewer-<version>-x86_64-unknown-linux-gnu.tar.gz` instead (showing HTML as it looks needs `libwebkit2gtk-4.1-0`; without it, HTML is shown as text). It needs glibc 2.39 or later (Ubuntu 24.04, Debian 13, Fedora 40 or newer).
If macOS stops it with "the developer cannot be verified", run `xattr -d com.apple.quarantine wviewer libpdfium.dylib`.

To build from source: `cargo install --git https://github.com/tkaw/wviewer`.
Add `--no-default-features` for a smaller build without the GUI (about 21 MB → about 11 MB).
On Linux it builds without the WebKitGTK or GTK development packages. WebKitGTK, used to show HTML, is looked up and loaded at run time:
if it is installed, HTML is shown as it looks, otherwise as text (on Ubuntu / Debian: `sudo apt install libwebkit2gtk-4.1-0`).
When trying it locally, run a release build such as `cargo run --release -- --gui`; it stays light even on large files.

## Usage

```sh
wviewer [directory or file]

# Open in a window (GUI)
wviewer --gui [directory or file]

# Write what would be shown to standard output without opening the TUI
wviewer --dump file

# Search the contents of all files under a directory (prints matching lines, like grep)
wviewer --grep term [directory]

# Write the default config file
wviewer --print-config > ~/.config/wviewer/config.toml

# Register the icon and app with the Linux desktop (see "Icon (Linux)" below)
wviewer --install-desktop
```

| Key | Action |
| --- | --- |
| `j` / `k` / `↑` / `↓` | Move the selection, or scroll the preview |
| `Space` / `PageUp` | Page down / up |
| `g` / `G` | Top / bottom |
| `Enter` / `l` | Enter a directory, or open a file in the preview |
| `Backspace` / `h` | Go to the parent directory, or back to the file list |
| `Tab` | Switch between the left and right panes |
| `v` | Toggle single / two panes |
| `/` | Search in the preview (`Enter` to confirm, `Esc` to cancel) |
| `n` / `N` | Next / previous match |
| `F` | Search all files under the current directory (below) |
| `]` / `[` | Next / previous page (sheet, slide) |
| `>` / `<` (`L` / `H`) | Scroll horizontally |
| `i` | Switch the image protocol (Kitty → Sixel → iTerm2 → character blocks) |
| `r` / `R` | Rotate the image 90° clockwise / counterclockwise (reset when you open another file) |
| `b` / `B` / `1`…`9` | Folder bookmarks: list / bookmark this folder / go to bookmark 1 to 9 (below) |
| `?` / `F1` | Show the list of keys (`?`, `F1` or `Esc` closes it) |
| `q` / `Esc` | Quit |

Keys can be changed in the config file. The help screen (`?` / `F1`) always lists the keys in effect, including your changes. `b` opens the bookmarks as in [wfiler](https://github.com/tkaw/wfiler); to page up with `b` as in `less`, set `page_up = ["b", "PageUp"]` (this takes `b` away from the bookmarks).

### Searching across files

Press `F`, type a term and press `Enter`: all files under the current directory (including subdirectories) are searched in the background,
and the matching lines are listed by file in the left pane. Select a match with `j` / `k` and the preview on the right jumps to that line of the file.

- Word, Excel, PowerPoint, PDF and EPUB are searched in their displayed text (and so is text in Shift_JIS and other encodings). The search is case-insensitive.
- `Enter` moves into the preview, where `n` / `N` step through the matches in that file. `Backspace` / `h` returns to the results.
- `Backspace` / `h` in the results returns to the file list. Pressing `Enter` with an empty term after `F` reopens the previous results.
- Hidden files (starting with `.`) are searched only when `show_hidden` is on. The search stops after 10,000 matches.

### Folder bookmarks

Bookmark folders you visit often and jump back to them, with the same keys as [wfiler](https://github.com/tkaw/wfiler) (TUI and GUI).
`B` bookmarks the current folder. You may give it a name (for example `Books`), or leave it empty to show the path.
`b` opens the list (in place of the file list); the first nine are numbered, and `1` … `9` go straight to that bookmark without opening the list.

In the list, type to narrow it (by name or path), move with `↑` / `↓` and press `Enter` to go there. Other keys:

| Key | Action |
| --- | --- |
| `Insert` | Bookmark the current folder |
| `F2` | Change the name |
| `Ctrl+↑` / `Ctrl+↓` (or `Alt+↑` / `Alt+↓`) | Move the bookmark up / down (this changes its number) |
| `Delete` | Remove the bookmark (the folder itself is not touched) |
| `Esc` | Close |

A bookmarked folder that cannot be found (deleted, or on a drive that is not connected) stays in the list, dimmed and marked "not found"; `Delete` removes it.
In the GUI the list is the "Bookmarks" tab of the left panel, with buttons for the same actions; double-click a bookmark to go there.

Bookmarks are kept in `bookmarks.toml` next to the config file: `~/.config/wviewer/bookmarks.toml` (under `$XDG_CONFIG_HOME` if set;
`%APPDATA%\wviewer\bookmarks.toml` on Windows; the `WVIEWER_BOOKMARKS` environment variable sets another path). It stays there when `WVIEWER_CONFIG` points elsewhere.
It is plain TOML, easy to edit by hand, back up or copy to another machine (the same format as wfiler's):

```toml
[[bookmark]]
name = "Books"
path = "~/books"        # absolute, or starting with ~ (your home folder)

[[bookmark]]
path = 'D:\Documents'   # single quotes: backslashes are kept as they are
```

The order in the file is the order of the list (and of the keys `1` … `9`).
wviewer reads the file again when it has changed (an edit by hand, or another wviewer), before showing the list and before each change, so your edit is not overwritten.
If the file has a mistake, wviewer shows it in the status line and does not save bookmarks until it is fixed. Comments in the file are not kept when wviewer rewrites it.
Like the config file, it is written so that only you can read it (0600), and it is not used while other users could change it (they could point a bookmark elsewhere) or when it is larger than 1 MiB.

### Resuming where you left off

wviewer remembers the last position in each file and opens it there next time (both TUI and GUI).
It remembers the line in the text view, the page and the position on it in the GUI's PDF page view, and the scroll position in the rendered HTML view.
A file you leave at the top is forgotten. When opened from the cross-file search results, the match takes priority.

Positions are saved to `~/.local/state/wviewer/positions.tsv` (under `$XDG_STATE_HOME` if set; `%LOCALAPPDATA%\wviewer\positions.tsv` on Windows),
keeping up to the 1,000 most recently read files. Since it is a list of where your documents are, only you can read it (0600 on Linux and macOS).
To turn this off, set `remember_position = false` in the config.

### Source code in color

Source code and config files are shown in color in both the TUI and the GUI: comments, strings, numbers and constants,
keywords, types, function names and keys, tags and headings, and added and removed lines of a diff.

- Languages: C, C++, C#, Go, Java, JavaScript, JSON, Lua, Perl, PHP, Python, Ruby, Rust, SQL,
  shell scripts (bash, zsh and others), Windows batch files, CSS, HTML, XML, YAML, TOML, Java properties, Makefile and diff.
  The language is chosen from the file name and extension, then from the first line (such as `#!/bin/sh` or `<?xml`).
  Other text (.txt, logs) stays plain, and Markdown keeps its own formatting.
- Only the lines on the screen are colored. So that a comment or string that started further up is still colored correctly,
  a background thread reads the file from the top. Until it gets there (for example right after jumping to the end of a large file),
  those lines are shown without color; it reads about 0.5 MB a second.
- Files over 2 MiB, and files with a line longer than 10,000 bytes (such as minified JavaScript), are not colored, so the screen never has to wait.
- The status line shows the language name in place of "Text".
- The TUI uses the terminal's own 16 colors, so it follows your terminal's theme.
  Change them under `[colors]` (`syntax_comment`, `syntax_string`, `syntax_constant`, `syntax_keyword`, `syntax_type`,
  `syntax_function`, `syntax_tag`, `syntax_inserted`, `syntax_deleted`), or turn coloring off with `syntax_highlight = false` under `[display]`.
  The GUI has its own colors for its dark and light themes.
- The language definitions are those of Sublime Text, read with [syntect](https://github.com/trishume/syntect).
  Only common languages are built in, to keep the program small (see [Speed and size](#speed-and-size)); TOML uses wviewer's own definition.

## Configuration

Write it in `~/.config/wviewer/config.toml` (`%APPDATA%\wviewer\config.toml` on Windows; the `WVIEWER_CONFIG` environment variable sets another path).
`wviewer --help` shows the path that is actually read. Without the file, the defaults are used.
There are three sections, and you only need to write the items you want to change. `wviewer --print-config` prints every item with an explanation.

```toml
[display]
layout = "single"        # start with a single pane
file_pane_percent = 25   # width of the file list (%)
show_hidden = true       # also list files starting with .
tab_width = 4
ambiguous_wide = true    # see "Display width of CJK text" below
image = "blocks"         # auto / kitty / sixel / iterm2 / blocks / off
language = "ja"          # on-screen text: auto / en / ja

[colors]
border_focused = "#ff8800"
match_bg = "light magenta"

[keys]
quit = ["q", "C-q"]
page_down = ["Space", "C-f"]
page_up = ["b", "C-b"]   # b pages up as in less (bookmarks then need another key)
bookmarks = "m"
```

On-screen text (status line, messages, help, `--help`, GUI labels) is in English, or in Japanese when the locale is Japanese
(`LC_ALL`, `LC_MESSAGES` or `LANG` starting with `ja`, or the OS language on Windows and macOS). `language = "en"` or `"ja"` fixes it.

Mistakes are reported in the status line at startup (on a syntax error, every item uses its default).

A config file that other users can change (on Linux and macOS: the file or a folder above it belongs to another user,
or allows group or other users to write) or that is larger than 1 MiB is not used; wviewer runs with the defaults and shows why in the status line.

## Display width of CJK text

Full-width characters take two columns. Table columns, wrapping of long cells, horizontal scrolling and tab stops are all computed by display width,
including half-width kana and combining characters (such as dakuten).
When horizontal scrolling starts in the middle of a full-width character, that character is shown as a space so the columns after it stay aligned.

In terminals set to show ambiguous-width characters such as "○", "※" and "─" as full width (for example iTerm2's "Ambiguous characters are double-width"),
set `ambiguous_wide = true` to draw rules, borders and ellipses in ASCII so the screen does not break.
Ambiguous-width characters in the document text itself are shown as they are, so the right edge of those lines may shift.

## GUI

Start it with `wviewer --gui` (or `-g`). Loading and searching files work the same as in the TUI; only the display is in a window.

- PDF pages are drawn as they are, like a PDF reader (see "PDF page view" below).
- HTML is shown as it looks, like a browser (see "HTML view" below).
- Tables are drawn with grid lines, headings in larger text, and images at their original size (scaled down if they do not fit the window).
- Long lines wrap (toggle with `W` or the button at the top right). Documents over 20,000 lines do not wrap, for speed. Tables wider than the window are not squeezed even while wrapping: scroll them sideways with the scrollbar, `Shift` + wheel, or `>` / `<`.
- Text can be selected with the mouse and copied. Double-click a table row to copy it tab-separated.
- Files and folders can be opened by dropping them on the window.
- Japanese is shown with the system fonts (Yu Gothic and Meiryo on Windows, Hiragino and others on macOS).

| Key | Action |
| --- | --- |
| `↑` / `↓` (`j` / `k`) | In the list, move the selection and open it; in the document, scroll one line |
| `Tab` | Switch the keys between the list and the document (a click does too; the side that gets keys has a frame) |
| `Enter` / `→` (`l`) | Enter a directory; for a file, open it and move to the document |
| `Backspace` / `←` (`h`) | From the document, back to the list; from search results, back to the file list; from the file list, to the parent directory |
| `v` | Hide / show the list on the left |
| `Space` / `PageDown`, `Shift+Space` / `PageUp` | Scroll the preview one screen down / up |
| `Home` / `End` (`g` / `G`) | Top / bottom |
| `Ctrl+F` / `/` | Search in the document (`Enter` for next, `Shift+Enter` for previous) |
| `n` / `N`, `F3` / `Shift+F3` | Next / previous match |
| `Ctrl+Shift+F` / `F` | Search across files in the folder |
| `b` / `Shift+B` / `1`…`9` | Folder bookmarks: list / bookmark this folder / go to bookmark 1 to 9 |
| `]` / `[` | Next / previous page (sheet, slide) |
| `W` | Toggle wrapping |
| `>` / `<` (`Shift+L` / `Shift+H`) | Scroll right / left (wide tables) |
| `P` | Toggle PDF page view and rendered HTML view / text view |
| `+` / `-` / `0` | Zoom PDF in / out / fit width |
| `r` / `R` | In documents with an image, rotate it 90° clockwise / counterclockwise |
| `R` / `Ctrl+R` / `F5` | Reload (`Ctrl+R` or `F5` in documents with an image) |
| `Ctrl` + `+` / `-` | Larger / smaller text |
| `?` / `F1` | Show the list of keys (also the `?` button at the top right) |
| `q` / `Ctrl+Q` | Quit |
| `Esc` | Stop searching / close search results (the GUI does not quit on `Esc`) |

The named actions in this table (moving, search, pages, horizontal scrolling, image rotation, bookmarks, help, quit and so on) follow `[keys]` in the config file, as in the TUI. `W`, `P`, `+` / `-` / `0`, keys with `Ctrl`, `F3`, `F5` and `Shift+Space` are GUI-only and cannot be changed.

### Icon (Linux)

Linux desktops (GNOME, KDE, ...) look up the taskbar and app-list icon from a `.desktop` file (on Wayland an app cannot hand its icon to the window).
Without one you get a generic icon such as a gear. This command puts the icon and a `.desktop` file in your home directory:

```sh
wviewer --install-desktop
```

It writes `~/.local/share/icons/hicolor/256x256/apps/wviewer.png` and `~/.local/share/applications/wviewer.desktop`.
GNOME ignores a `.desktop` file whose `Exec=` program is not found on `PATH`, so `Exec=` gets the full path of the running wviewer. Run it again if you move the binary.
If the icon does not change, log out once. To remove it, delete those two files.
On Windows and macOS the running window (taskbar, Dock) shows the icon without any setup.

### PDF page view

PDF pages are drawn with [pdfium](https://pdfium.googlesource.com/pdfium/) (the library behind Chrome's PDF viewer).
The GUI builds in Releases bundle pdfium (`libpdfium.so` / `libpdfium.dylib` / `pdfium.dll`); keep it in the same folder as `wviewer`.

- Matches of the document search are highlighted on the page, and `n` / `N` step through them. Opening from the cross-file search results jumps to the match on that page.
- If pdfium is not found, only the text of the PDF is shown, as before (the status bar says so).

If you built from source, download the file for your OS from [pdfium-binaries](https://github.com/bblanchon/pdfium-binaries/releases)
(for example `pdfium-linux-x64.tgz` on Linux, `pdfium-mac-arm64.tgz` on Apple silicon Macs, `pdfium-win-x64.tgz` on Windows), unpack it,
and put the `lib/libpdfium.*` inside (`bin/pdfium.dll` on Windows) in one of these places:

1. The location given by the `WVIEWER_PDFIUM` environment variable (the file, or the folder holding it)
2. The folder of the `wviewer` executable (`target/release/` for `cargo run --release`)
3. The folder of the config file (`wviewer --help` shows where)
4. The system library locations

### HTML view

`.html` / `.htm` / `.xhtml` files are shown with the browser engine that comes with the OS
(WebView2 on Windows, WKWebView on macOS, WebKitGTK on Linux). Relative paths to CSS, images and so on are loaded as they are.

- Clicking a link in the page opens its target in wviewer. For a local file (HTML, PDF, Markdown and so on) the file list moves to its folder too,
  and a link with `#` shows that place. A web link (http / https / mailto) shows the target URL and asks before opening it in the OS browser
  (`Y` or "Open in browser" opens it; `Enter` / `Esc` / `N` do not).
- So that looking at a page never runs anything or talks to the network, scripts in the page do not run and images and CSS on the web are not loaded
  (CSS and images from local files are). The page cannot move to the web by itself, open new windows or download anything.
  On macOS 13 and earlier, images and other resources on the web cannot be blocked (details in [docs/DESIGN.md](docs/DESIGN.md#safety-policy)).
- The document search (`Ctrl+F` → `Enter`, `n` / `N`) finds and selects text in the page. Opening from the cross-file search results jumps to the term.
- Keys such as `Space` / `PageDown` scroll the page. Clicking the page sends key input to the page (arrow-key scrolling and so on); clicking the file list brings it back.
- `P` or "Show rendered" at the top right switches to the text view (the HTML source), as before.
- On Linux the WebView can only be embedded in an X11 window, so on a Wayland desktop wviewer starts under XWayland (this needs XWayland and `libxkbcommon-x11`, which most desktops have).
  To stay on Wayland without XWayland, set the environment variable `WVIEWER_WAYLAND=1` (HTML is then shown as text).
- If it cannot start under XWayland, or WebKitGTK (`libwebkit2gtk-4.1-0`) is not installed, HTML is shown as text (the status bar says why).
- The page runs only while it is shown, and stops when you move to another file.

### EPUB view

EPUB (without DRM) is shown in the TUI as text, chapter by chapter (`[` / `]` for the previous / next chapter; ruby readings are removed).
In the GUI it uses the same mechanism as HTML and shows each chapter as the book looks (CSS, images, ruby).

- The bar above the chapter moves to the previous / next chapter (also `[` / `]`) and picks a chapter or section from the table of contents.
- Links in a chapter (to notes or other chapters) move within the book.
- Opening from the cross-file search results moves to and selects the match in that chapter. The resume position remembers the chapter and the scroll position in it.
- The book is unpacked to a temporary folder for display, which is removed when you are done. Books protected with DRM show "cannot be displayed".

## Plan

1. Choose the technology and scaffold (Rust + ratatui) ✓
2. Shared viewer foundation (content-based format detection, search, page jumps, split panes) ✓
3. Formats: CSV and Excel → Markdown → Word → PowerPoint → PDF, image display ✓
4. Polish (config file, CJK display width, distribution builds) ✓

## Making a release

Bump `version` in `Cargo.toml`, commit, and push a tag of the same version. GitHub Actions builds binaries for each OS and creates the Release as a **draft**.
After checking its contents and checksums, press "Publish release" on the GitHub Releases page to publish it.

```sh
git tag v0.2.0
git push origin v0.2.0
```

Each Release lists the SHA-256 of every file in `SHA256SUMS.txt`. A downloaded file can be checked like this:

```sh
sha256sum -c --ignore-missing SHA256SUMS.txt
# You can also check that it was built by GitHub Actions (provenance)
gh attestation verify wviewer-v0.2.0-x86_64-unknown-linux-musl.tar.gz --repo tkaw/wviewer
```

Dependency crates are checked by `cargo deny` in CI (rules in `deny.toml`) for known vulnerabilities, unmaintained crates, licenses and sources, on every push and weekly.

## Image protocol

At startup wviewer asks the terminal and chooses between Kitty, Sixel, iTerm2 and character blocks.
If the choice is wrong, switch with the `i` key, or set it with `image` in the config file or an environment variable (the environment variable wins).

```sh
WVIEWER_IMAGE=kitty wviewer   # kitty / sixel / iterm2 / blocks
```

`r` / `R` rotate the image by 90° (the keys can be changed with `rotate_right` / `rotate_left` in the config file).
The orientation recorded in a photo (EXIF Orientation) is applied automatically when it is opened.

Inside tmux, images may not display correctly.

## Security

To report a vulnerability, see [SECURITY.md](SECURITY.md). The safety policy and the list of measures are in [docs/DESIGN.md](docs/DESIGN.md#safety-policy).

## License

[MIT License](LICENSE).

The language definitions for source code colors come from [sublimehq/Packages](https://github.com/sublimehq/Packages)
(as bundled with syntect; permissive license: "Permission to copy, use, modify, sell and distribute this software is granted").

The pdfium bundled with the GUI builds ([bblanchon/pdfium-binaries](https://github.com/bblanchon/pdfium-binaries))
is under its own license (see the bundled `LICENSE-pdfium.txt`).
