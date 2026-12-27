# wviewer specification

**English** | [日本語](SPEC.ja.md)

This document says **what wviewer does**: which formats it shows and how,
what each key does in the TUI and the GUI, what every setting means and its
default, which files it reads and writes, and what happens at the limits.
It is the reference for users and for tests: when wviewer behaves
differently from what is written here, either wviewer or this document is
wrong, and the fix updates both.

How to install wviewer is in the [README](../README.md). How wviewer is
built and why is in [DESIGN.md](DESIGN.md); how it is tested is in
[TESTING.md](TESTING.md).

## Contents

- [Conventions](#conventions)
- [Starting](#starting)
  - [START-1 Command line](#start-1-command-line)
- [Screen](#screen)
  - [SCR-1 Layout](#scr-1-layout)
  - [SCR-2 Language](#scr-2-language)
  - [SCR-3 Help screen](#scr-3-help-screen)
  - [SCR-4 Display width of CJK text](#scr-4-display-width-of-cjk-text)
- [Keys](#keys)
  - [KEY-1 Key notation and changing keys](#key-1-key-notation-and-changing-keys)
  - [KEY-2 TUI keys](#key-2-tui-keys)
  - [KEY-3 GUI keys](#key-3-gui-keys)
- [Formats](#formats)
  - [FMT-1 Formats and how they are detected](#fmt-1-formats-and-how-they-are-detected)
  - [FMT-2 Pages, sheets, slides and chapters](#fmt-2-pages-sheets-slides-and-chapters)
  - [FMT-3 Images](#fmt-3-images)
  - [FMT-4 Source code in color](#fmt-4-source-code-in-color)
  - [FMT-5 Large files](#fmt-5-large-files)
- [Moving around](#moving-around)
  - [NAV-1 File list and preview](#nav-1-file-list-and-preview)
  - [NAV-2 Folder bookmarks](#nav-2-folder-bookmarks)
  - [NAV-3 Resuming where you left off](#nav-3-resuming-where-you-left-off)
  - [NAV-4 Recently viewed files](#nav-4-recently-viewed-files)
- [Searching](#searching)
  - [FIND-1 Searching in a document](#find-1-searching-in-a-document)
  - [FIND-2 Searching across files](#find-2-searching-across-files)
- [GUI](#gui)
  - [GUI-1 The window](#gui-1-the-window)
  - [GUI-2 PDF page view](#gui-2-pdf-page-view)
  - [GUI-3 HTML view](#gui-3-html-view)
  - [GUI-4 EPUB view](#gui-4-epub-view)
  - [GUI-5 Icon on Linux](#gui-5-icon-on-linux)
- [Safety](#safety)
  - [SAFE-1 Safe display of names and text](#safe-1-safe-display-of-names-and-text)
  - [SAFE-2 Links to the web](#safe-2-links-to-the-web)
- [Configuration](#configuration)
  - [CFG-1 How the config file is read](#cfg-1-how-the-config-file-is-read)
  - [CFG-2 Settings](#cfg-2-settings)
  - [CFG-3 Files wviewer reads and writes](#cfg-3-files-wviewer-reads-and-writes)
  - [CFG-4 Environment variables](#cfg-4-environment-variables)
- [Limits](#limits)
  - [LIM-1 Limits and fixed values](#lim-1-limits-and-fixed-values)
- [Keeping this document current](#keeping-this-document-current)

## Conventions

- Each section has an ID such as `NAV-2` or `GUI-3`. The IDs are the same
  in the English and Japanese versions. They are never renumbered or
  reused: a new section gets a new number, and a removed one leaves a gap.
  Tests, the manual checks in [TESTING.md](TESTING.md) and pull requests
  cite them.
- Keys are written as in the config file where that helps (`C-f` is
  Ctrl+F, `S-Tab` is Shift+Tab); see [KEY-1](#key-1-key-notation-and-changing-keys).
  The keys named are the defaults.
- "TUI" is wviewer in the terminal; "GUI" is `wviewer --gui`. A rule that
  does not name one applies to both.

## Starting

### START-1 Command line

```sh
wviewer [directory or file]              # TUI
wviewer --gui [directory or file]        # GUI (also -g)
wviewer --dump file                      # write what would be shown to standard output
wviewer --grep term [directory]          # search file contents, print matching lines like grep
wviewer --print-config                   # print the default config file with comments
wviewer --install-desktop                # register the icon with the Linux desktop (GUI-5)
wviewer --version                        # also -V
wviewer --help                           # also -h; shows the config file path actually read
```

- With a directory, the file list starts there. With a file, wviewer opens
  it in a single pane with the keys in the preview (`v` shows the list of
  its folder). Without an argument, the current directory.
- `--dump` without a file and `--grep` without a term print an error and
  exit with a non-zero status, as does `--gui` with a path that does not
  exist.
- `--install-desktop` exists only in Linux builds with the GUI.
- `q` or `Esc` quits the TUI; `Ctrl+C` always quits. The GUI quits with
  `q` or `Ctrl+Q` (not `Esc`).

## Screen

### SCR-1 Layout

- **Two panes** (the default): the file list on the left, the preview of the
  selected file on the right. `Tab` moves the keys between them; the side
  that gets keys has a highlighted frame.
- **Single pane**: `v` switches between two panes and the preview alone.
  `layout = "single"` starts in it. `file_pane_percent` sets the width of
  the list.
- The status line at the bottom shows the file, its format (or, for source
  code, the language), the position, and messages such as errors in the
  config file.
- The list starts with `..` (the parent folder), then folders, then files,
  each by name. Names starting with `.` are listed only with
  `show_hidden = true`.

### SCR-2 Language

On-screen text (status line, messages, help, `--help`, GUI labels) is in
English, or in Japanese when the locale is Japanese: `LC_ALL`,
`LC_MESSAGES` or `LANG` starting with `ja`, or the OS language on Windows
and macOS. `language = "en"` or `"ja"` under `[display]` fixes it.

### SCR-3 Help screen

`?` or `F1` shows the list of keys. It always lists the keys in effect,
including changes made in the config file, and says when an action has no
key. In the TUI `?`, `F1` or `Esc` closes it; in the GUI it is also the `?`
button at the top right.

### SCR-4 Display width of CJK text

- Full-width characters take two columns. Table columns, wrapping of long
  cells, horizontal scrolling and tab stops are computed by display width,
  including half-width kana and combining characters (such as dakuten).
- When horizontal scrolling starts in the middle of a full-width character,
  that character is shown as a space so the columns after it stay aligned.
- In terminals set to show ambiguous-width characters such as "○", "※"
  and "─" as full width (for example iTerm2's "Ambiguous characters are
  double-width"), `ambiguous_wide = true` draws rules, borders and
  ellipses in ASCII so the screen does not break. Ambiguous-width
  characters in the document text itself are shown as they are, so the
  right edge of those lines may shift.

## Keys

### KEY-1 Key notation and changing keys

Keys are changed under `[keys]` in the config file. An action can have
several keys, and an action listed there replaces its default keys; a key
given to another action is taken away from the action that had it.

- Key names: `"q"`, `"G"`, `"Space"`, `"Enter"`, `"Esc"`, `"Tab"`,
  `"S-Tab"`, `"Backspace"`, `"Up"`, `"Down"`, `"Left"`, `"Right"`,
  `"PageUp"`, `"PageDown"`, `"Home"`, `"End"`, `"F1"`, `"C-f"` (Ctrl+F),
  `"A-x"` (Alt+X).
- `Ctrl+C` always quits the TUI and cannot be changed.
- The named actions (the first column of [KEY-2](#key-2-tui-keys)) apply to
  the GUI too. The GUI-only keys in [KEY-3](#key-3-gui-keys) cannot be
  changed.
- `b` opens the bookmarks, as in [wfiler](https://github.com/tkaw/wfiler).
  To page up with `b` as in `less`, set `page_up = ["b", "PageUp"]` (this
  takes `b` away from the bookmarks).

### KEY-2 TUI keys

| Action (config name) | Keys | What it does |
| --- | --- | --- |
| `up` / `down` | `k` `Up` / `j` `Down` | Move the selection, or scroll the preview |
| `page_up` / `page_down` | `PageUp` / `Space` `PageDown` | Page up / down |
| `top` / `bottom` | `g` `Home` / `G` `End` | Top / bottom |
| `enter` | `Enter` `l` `Right` | Enter a directory, or open a file in the preview |
| `back` | `Backspace` `h` `Left` | Go to the parent directory, or back to the file list |
| `switch_focus` | `Tab` | Switch between the left and right panes |
| `toggle_layout` | `v` | Toggle single / two panes |
| `search` | `/` | Search in the preview (`Enter` confirms, `Esc` cancels) ([FIND-1](#find-1-searching-in-a-document)) |
| `search_next` / `search_prev` | `n` / `N` | Next / previous match |
| `grep` | `F` | Search all files under the current directory ([FIND-2](#find-2-searching-across-files)) |
| `next_page` / `prev_page` | `]` / `[` | Next / previous page, sheet, slide or chapter ([FMT-2](#fmt-2-pages-sheets-slides-and-chapters)) |
| `scroll_right` / `scroll_left` | `>` `L` / `<` `H` | Scroll horizontally |
| `image_protocol` | `i` | Switch the image protocol (Kitty → Sixel → iTerm2 → character blocks) ([FMT-3](#fmt-3-images)) |
| `rotate_right` / `rotate_left` | `r` / `R` | Rotate the image 90° clockwise / counterclockwise |
| `recent` | `o` | List of recently viewed files ([NAV-4](#nav-4-recently-viewed-files)) |
| `bookmarks` | `b` | List of folder bookmarks ([NAV-2](#nav-2-folder-bookmarks)) |
| `add_bookmark` | `B` | Bookmark the current folder |
| `bookmark_1` … `bookmark_9` | `1` … `9` | Go to bookmark 1 to 9 |
| `help` | `?` `F1` | Show the list of keys ([SCR-3](#scr-3-help-screen)) |
| `quit` | `q` `Esc` | Quit |

The TUI has no zoom: the size of text is the terminal's font size, which
most terminals change with `Ctrl` + `+` / `-`.

### KEY-3 GUI keys

The GUI uses the actions of [KEY-2](#key-2-tui-keys) with the keys set in
the config file, plus these. Keys in parentheses are the TUI-style
defaults.

| Key | What it does |
| --- | --- |
| `↑` / `↓` (`j` / `k`) | In the list, move the selection and open it; in the document, scroll one line |
| `Tab` | Switch the keys between the list and the document (a click does too; the side that gets keys has a frame) |
| `Enter` / `→` (`l`) | Enter a directory; for a file, open it and move to the document |
| `Backspace` / `←` (`h`) | From the document, back to the list; from search results, back to the file list; from the file list, to the parent directory |
| `v` | Hide / show the list on the left |
| `Space` / `PageDown`, `Shift+Space` / `PageUp` | Scroll the document one screen down / up |
| `Home` / `End` (`g` / `G`) | Top / bottom |
| `Ctrl+F` / `/` | Search in the document (`Enter` for next, `Shift+Enter` for previous) |
| `n` / `N`, `F3` / `Shift+F3` | Next / previous match |
| `Ctrl+Shift+F` / `F` | Search across files in the folder |
| `o` | List of recently viewed files (the "Recent" tab) |
| `b` / `Shift+B` / `1`…`9` | Folder bookmarks: list / bookmark this folder / go to bookmark 1 to 9 |
| `]` / `[` | Next / previous page (sheet, slide, chapter) |
| `W` | Toggle wrapping |
| `>` / `<` (`Shift+L` / `Shift+H`) | Scroll right / left (wide tables, zoomed PDF pages) |
| `P` | Toggle PDF page view and rendered HTML view / text view |
| `+` / `-` / `0` | Zoom in / out / back to the normal size: text, rendered HTML and EPUB; PDF pages fit the window on `0` ([GUI-1](#gui-1-the-window)) |
| `D` | PDF pages: two side by side / one ([GUI-2](#gui-2-pdf-page-view)) |
| `X` | In the two-page view, swap the left and right pages |
| `C` | In the two-page view, show the first page alone as a cover / pair it with the second |
| `{` / `}` | Darken / brighten the whole window ([GUI-1](#gui-1-the-window)) |
| `r` / `R` | In documents with an image, rotate it 90° clockwise / counterclockwise |
| `R` / `Ctrl+R` / `F5` | Reload (`Ctrl+R` or `F5` in documents with an image) |
| `Ctrl` + `+` / `-` | Make the whole window (lists and buttons too) larger / smaller |
| `?` / `F1` | Show the list of keys |
| `q` / `Ctrl+Q` | Quit |
| `Esc` | Stop searching / close search results (the GUI does not quit on `Esc`) |

`W`, `P`, `D`, `X`, `C`, `+` / `-` / `0`, `{` / `}`, keys with `Ctrl`, `F3`, `F5` and
`Shift+Space` are GUI-only and cannot be changed.

## Formats

### FMT-1 Formats and how they are detected

| Format | Shown as |
| --- | --- |
| Text (UTF-8, UTF-16, Shift_JIS, EUC-JP; detected automatically) | Text; CRLF is shown as LF |
| Source code and config files | Text in color ([FMT-4](#fmt-4-source-code-in-color)) |
| Markdown | Formatted: headings, lists, tables, code, quotes; in the GUI also math formulas ([FMT-6](#fmt-6-math-in-markdown)) |
| CSV, TSV | A table with columns aligned by display width; long cells wrap inside the column |
| Excel (.xlsx, .xls) | One table per sheet; dates and whole numbers as written in the cell |
| Word (.docx) | Headings, lists, tables and embedded pictures |
| PowerPoint (.pptx) | One page per slide with its title, text, tables, pictures and speaker notes |
| PDF | Text, page by page; in the GUI also the pages as they look ([GUI-2](#gui-2-pdf-page-view)) |
| EPUB (without DRM) | Text chapter by chapter, ruby readings removed; in the GUI as the book looks ([GUI-4](#gui-4-epub-view)) |
| HTML | Text (the source); in the GUI as it looks ([GUI-3](#gui-3-html-view)) |
| Images (PNG, JPEG, GIF, BMP, WebP) | The picture ([FMT-3](#fmt-3-images)) |

- The format is detected from the file's content, not its extension (a
  `.txt` that is really a PDF is shown as a PDF). HTML is recognized by its
  extension (`.html`, `.htm`, `.xhtml`).
- Other binary files show "Binary cannot be displayed".
- Only regular files are opened. Pipes (FIFOs) and devices are listed but
  never opened.
- A file that cannot be read (broken, protected with DRM or a password)
  shows the reason in the preview; it never closes wviewer.

### FMT-2 Pages, sheets, slides and chapters

`]` / `[` move to the next / previous page of a PDF, sheet of an Excel
workbook, slide of a PowerPoint file and chapter of an EPUB. In the text
view each page starts with its title (sheet name, slide number). A
document with one page shows no title.

### FMT-3 Images

- In the TUI, images (and pictures in Word and PowerPoint files) are drawn
  with the Kitty, Sixel or iTerm2 protocol, or with character blocks in
  other terminals. At startup wviewer asks the terminal which one it
  supports.
- `i` switches the protocol. `image` in the config or the `WVIEWER_IMAGE`
  environment variable (`kitty`, `sixel`, `iterm2`, `blocks`) fixes it; the
  environment variable wins. `image = "off"` shows no images.
- `r` / `R` rotate the image by 90°. The rotation is reset when another file
  is opened. The orientation recorded in a photo (EXIF Orientation) is
  applied when it is opened.
- Images are fitted to the space and never enlarged beyond their own size.
- Inside tmux, images may not display correctly.

### FMT-4 Source code in color

- Source code and config files are shown in color: comments, strings,
  numbers and constants, keywords, types, function names and keys, tags and
  headings, and added and removed lines of a diff.
- Languages: C, C++, C#, Go, Java, JavaScript, JSON, Lua, Perl, PHP,
  Python, Ruby, Rust, SQL, shell scripts (bash, zsh and others), Windows
  batch files, CSS, HTML, XML, YAML, TOML, Java properties, Makefile and
  diff. The language is chosen from the file name and extension, then from
  the first line (such as `#!/bin/sh` or `<?xml`). Other text (.txt, logs)
  stays plain, and Markdown keeps its own formatting.
- Only the lines on the screen are colored. A background thread reads the
  file from the top so that a comment or string that started further up is
  colored correctly; until it gets there (for example right after jumping to
  the end of a large file), those lines are shown without color. It reads
  about 0.5 MB a second.
- Files over 2 MiB, and files with a line longer than 10,000 bytes (such as
  minified JavaScript), are not colored.
- The status line shows the language name in place of "Text".
- The TUI uses the terminal's 16 colors, so it follows the terminal's
  theme; they can be changed under `[colors]` ([CFG-2](#cfg-2-settings)).
  `syntax_highlight = false` turns coloring off. The GUI has its own colors
  for its dark and light themes.
- Search matches are drawn over the colors.

### FMT-5 Large files

- The first screen of a large file is shown while the rest loads; scrolling
  and keys work meanwhile, and the status line says "Loading".
- PDF: the first page is first shown as a quick draft (text in
  top-to-bottom order), then replaced by the full text when all pages have
  been read.
- Up to 16 previews (128 MB) stay in memory, so going back to a file is
  instant. A file that changed on disk is read again.

### FMT-6 Math in Markdown

- LaTeX formulas in Markdown files are typeset in the GUI: `$...$` inside a
  line, also in headings, lists, quotes and table cells, and `$$...$$` as
  display math on lines of its own, centered (after the indent in a list or
  quote).
- The TUI, `--dump` and the search across files show and search the LaTeX
  source, with its `$`. So does the search in the GUI: a formula whose source
  matches is marked as a whole. Copying a selection copies the source.
- Most of what KaTeX knows works: fractions, roots, sums and integrals,
  matrices, `aligned` and `cases`, accents, colors, `\newcommand` within one
  formula. `\ce` (chemistry), `\(...\)`, `\[...\]` and ` ```math ` blocks do not.
- A formula that cannot be read stays as its source. So does one that is too
  large (source over 16 KB, or more than 10,000 parts), one that holds
  invisible or direction-changing characters, and any left over when the
  formulas of a file take more than 3 seconds.
- `$` is not math next to a space inside (`$5 and $10`), in prices
  (`$5-$10`, `US$5, US$10`) and in shell variables (`$HOME/bin:$PATH`). `\$`
  is always a plain `$`.
- A formula wider than the window shrinks, down to 70%; beyond that, scroll
  sideways as with wide tables. `+` / `-` zoom formulas with the text.
- Everything needed, fonts included, is built in. Nothing is downloaded and
  no script runs. HTML and EPUB pages are not affected.

## Moving around

### NAV-1 File list and preview

- `j` / `k` move through the list, and the preview follows the selection.
- `Enter` / `l` on a folder enters it; on a file it moves the keys into
  the preview. `Backspace` / `h` in the preview goes back to the list, and
  in the list to the parent folder (with the folder it came from
  selected).
- Scrolling stops at the top and the bottom of the document.

### NAV-2 Folder bookmarks

Bookmark folders and jump back to them, with the same keys and file format
as [wfiler](https://github.com/tkaw/wfiler) (TUI and GUI).

- `B` bookmarks the current folder. A name may be given (for example
  `Books`); left empty, the path is shown.
- `b` opens the list in place of the file list. The first nine are
  numbered, and `1` … `9` go straight to that bookmark without opening the
  list.
- In the list, typing narrows it (by name or path); `↑` / `↓` and `Enter`
  go there. Other keys:

  | Key | Action |
  | --- | --- |
  | `Insert` | Bookmark the current folder |
  | `F2` | Change the name |
  | `Ctrl+↑` / `Ctrl+↓` (or `Alt+↑` / `Alt+↓`) | Move the bookmark up / down (this changes its number) |
  | `Delete` | Remove the bookmark (the folder itself is not touched) |
  | `Esc` | Close |

- A bookmarked folder that cannot be found (deleted, or on a drive that is
  not connected) stays in the list, dimmed and marked "not found".
- In the GUI the list is the "Bookmarks" tab of the left panel, with
  buttons for the same actions; a double-click goes there.
- The bookmarks are kept in `bookmarks.toml` ([CFG-3](#cfg-3-files-wviewer-reads-and-writes)),
  plain TOML that is easy to edit by hand, back up or copy to another
  machine (the same format as wfiler's):

  ```toml
  [[bookmark]]
  name = "Books"
  path = "~/books"        # absolute, or starting with ~ (your home folder)

  [[bookmark]]
  path = 'D:\Documents'   # single quotes: backslashes are kept as they are
  ```

  The order in the file is the order of the list (and of `1` … `9`).
- wviewer reads the file again when it has changed (an edit by hand, or
  another wviewer) before showing the list and before each change, so a
  hand edit is not overwritten. If the file has a mistake, the status line
  says so and bookmarks are not saved until it is fixed. Comments in the
  file are not kept when wviewer rewrites it.
- Names lose control characters and are cut to 100 characters. Entries
  with a relative path or control characters in the path are refused, and
  at most 1,000 entries are read.

### NAV-3 Resuming where you left off

- wviewer remembers the last position in each file and opens it there next
  time: the line in the text view, the page and the position on it in the
  GUI's PDF page view, the chapter and scroll position of an EPUB, and the
  scroll position in the rendered HTML view.
- A file left at the top is forgotten. When opened from the results of
  [FIND-2](#find-2-searching-across-files), the match takes priority.
- Up to the 1,000 most recently read files are kept in `positions.tsv`
  ([CFG-3](#cfg-3-files-wviewer-reads-and-writes)).
  `remember_position = false` turns this off.

### NAV-4 Recently viewed files

Go back to a file you read, wherever it is (TUI and GUI).

- A file is listed once it has been shown for 10 seconds without a break.
  Files only passed on the way through a folder, and files that cannot be
  shown, are not. The time starts again when another file is shown.
  `recent_seconds` changes the time ([CFG-2](#cfg-2-settings)).
- `o` opens the list in place of the file list, most recently viewed first,
  with the folder of each file. The selection starts on the file viewed
  before the one shown now, so `o` and `Enter` go back to it.
- In the list, typing narrows it (by name or path); `↑` / `↓` and `Enter`
  open a file, with its folder in the file list and the keys in the
  document. It opens where it was left ([NAV-3](#nav-3-resuming-where-you-left-off)).
  Other keys:

  | Key | Action |
  | --- | --- |
  | `Delete` | Remove the file from the list (the file itself is not touched) |
  | `Esc` | Close |

- A file that cannot be found (deleted, moved, or on a drive that is not
  connected) stays in the list, dimmed and marked "not found".
- In the GUI the list is the "Recent" tab of the left panel, with buttons
  for the same actions; a double-click opens a file. Files inside an EPUB
  are not listed on their own.
- Up to 100 files are kept in `recent.txt`
  ([CFG-3](#cfg-3-files-wviewer-reads-and-writes)). Delete that file to
  clear the list, also while wviewer runs. `recent_seconds = 0` turns the
  list off: nothing is recorded, and a list kept earlier is left as it is.

## Searching

### FIND-1 Searching in a document

- `/`, a term and `Enter` search the document from the current position;
  `Esc` cancels. The search ignores case.
- `n` / `N` go to the next / previous match and wrap around at the end.
  Matches are highlighted.
- In the GUI, `Ctrl+F` or `/` opens the search bar; `Enter` / `Shift+Enter`
  step through the matches. In the PDF page view the matches are
  highlighted on the page; in the HTML view the text in the page is found
  and selected.

### FIND-2 Searching across files

- `F`, a term and `Enter` search all files under the current directory
  (including subdirectories) in the background, and list the matching
  lines by file in the left pane. Selecting a match with `j` / `k` moves the
  preview to that line of the file.
- Word, Excel, PowerPoint, PDF and EPUB are searched in their displayed
  text, and text in Shift_JIS and other encodings too. The search ignores
  case.
- `Enter` moves into the preview, where `n` / `N` step through the matches
  in that file; `Backspace` / `h` returns to the results, and again to the
  file list. `Enter` with an empty term after `F` reopens the previous
  results.
- Hidden files (starting with `.`) are searched only with
  `show_hidden = true`. Symbolic links to folders are not followed, and on
  Unix the search does not leave the disk it started on. It stops after
  10,000 matches.
- `wviewer --grep term [directory]` does the same search and prints
  `path:line: text` without opening the TUI.

## GUI

### GUI-1 The window

- `wviewer --gui` (or `-g`) opens a window. Loading and searching work as
  in the TUI; only the display differs.
- Tables are drawn with grid lines, headings in larger text, and images at
  their own size (scaled down to fit the window).
- Long lines wrap (`W` or the button at the top right). Documents over
  20,000 lines do not wrap, for speed. Tables wider than the window are not
  squeezed: scroll them sideways with the scrollbar, `Shift` + wheel, or
  `>` / `<`.
- `+` / `-` zoom the document in and out, `0` goes back to the normal size
  (also the buttons at the top right; the status bar shows the size when it
  is not 100%). This works for text, tables and rendered HTML and EPUB
  pages, from 50% to 300%. The size stays when another file is opened, and
  goes back to 100% when wviewer restarts. PDF pages have their own zoom
  ([GUI-2](#gui-2-pdf-page-view)).
- `{` darkens and `}` brightens the whole window, in steps of 10% from 100%
  down to 20%, for reading for a long time (also the `-` / `☀ 100%` / `+`
  buttons at the top; clicking the percentage goes back to 100%). Text,
  images, PDF pages, rendered HTML and EPUB pages, the lists and the buttons
  all get darker alike: black is laid over the window, and over an HTML or
  EPUB page by the page itself. The level stays when another file is
  opened; `[display] brightness` sets the level at startup
  ([CFG-2](#cfg-2-settings)). The TUI has no such setting: the terminal's
  own colors and the screen's brightness decide it.
- A message too long for the status bar is cut with `…`; pointing at it shows
  all of it. The key hints at the right are left out when there is no room.
- Text can be selected with the mouse and copied. A double-click on a table
  row copies it tab-separated.
- Files and folders dropped on the window are opened.
- Japanese is shown with the system fonts (Yu Gothic and Meiryo on Windows,
  Hiragino and others on macOS).
- The Linux build without the GUI (musl) prints an error for `--gui`.

### GUI-2 PDF page view

- PDF pages are drawn as they look with
  [pdfium](https://pdfium.googlesource.com/pdfium/). `P` switches between
  the page view and the text view; `+` / `-` / `0` zoom in, out and to the
  width of the window. `>` / `<` scroll sideways when zoomed in. Zooming and
  resizing the window keep the place in the page.
- `D` (or the "Two pages" button) shows two pages side by side. `0` then
  fits both pages in the window, height included. While a pair fits in the
  window, `Space` / `PageDown` and `PageUp` move by one pair; `]` / `[`
  always do. The status bar shows both page numbers (`2-3/10`).
- `X` (or `⇄`) swaps the sides: the earlier page goes on the right, for
  books in vertical Japanese and manga. The keys still follow the reading
  order: `]` is always forward.
- `C` (or "Cover") decides the pairs. On (the default), the first page
  stands alone as a cover, then 2-3, 4-5 and so on; off, 1-2, 3-4 and so
  on. A page more than 1.5 times as wide as the document's usual page is a
  spread scanned as one page: it gets a row of its own and the pairs start
  again after it.
- These three settings stay when another file is opened, and go back to the
  config file's `two_pages`, `right_to_left` and `cover_alone` when wviewer
  restarts ([CFG-2](#cfg-2-settings)). They apply to PDF only: the other
  formats and the terminal show flowing text or slides' contents, which
  have no page picture to put side by side.
- Document search matches are highlighted on the page and `n` / `N` step
  through them. Opening from [FIND-2](#find-2-searching-across-files)
  results jumps to the match on that page.
- pdfium is looked up in this order: the `WVIEWER_PDFIUM` environment
  variable (the file, or the folder holding it); the folder of the
  executable; the folder of the config file; the system library locations.
  The release GUI builds bundle it next to the executable.
- Without pdfium only the text is shown, and the status bar says so.

### GUI-3 HTML view

- `.html` / `.htm` / `.xhtml` files are shown with the OS's browser engine
  (WebView2 on Windows, WKWebView on macOS, WebKitGTK on Linux). CSS,
  images and other files given by relative paths are loaded.
- Scripts in the page do not run, and nothing is loaded from the web
  (images, CSS, fonts). The page cannot move to the web by itself, open new
  windows or download anything. On macOS 13 and earlier, resources on the
  web cannot be blocked (see [DESIGN.md](DESIGN.md#deliberate-limits)).
- Clicking a link to a local file (HTML, PDF, Markdown and so on) opens it
  in wviewer and moves the file list to its folder; a link with `#` shows
  that place. A link to the web is handled by [SAFE-2](#safe-2-links-to-the-web).
- The document search finds and selects text in the page.
- `Space` / `PageDown` and similar keys scroll the page. Clicking the page
  sends key input to the page; clicking the file list brings it back. The
  help key (`?` / `F1`), `+` / `-` / `0` and `{` / `}` work even then.
- `P` or "Show rendered" switches to the text view (the HTML source).
- On Linux the WebView can only be embedded in an X11 window, so on a
  Wayland desktop wviewer starts under XWayland (needs XWayland and
  `libxkbcommon-x11`). `WVIEWER_WAYLAND=1` stays on Wayland and shows HTML
  as text.
- If it cannot start under XWayland, or WebKitGTK (`libwebkit2gtk-4.1-0`)
  is not installed, HTML is shown as text and the status bar says why.
- The page runs only while it is shown and stops when another file is
  opened.

### GUI-4 EPUB view

- EPUB chapters are shown as the book looks (CSS, images, ruby), with the
  same mechanism and the same restrictions as [GUI-3](#gui-3-html-view).
- The bar above the chapter moves to the previous / next chapter (also
  `[` / `]`) and picks a chapter or section from the table of contents.
- Links in a chapter (to notes or other chapters) move within the book.
- Opening from [FIND-2](#find-2-searching-across-files) results moves to
  and selects the match in that chapter.
- The book is unpacked to a new private temporary folder, which is removed
  when you are done with it. Books protected with DRM show "cannot be
  displayed".

### GUI-5 Icon on Linux

- Linux desktops take the taskbar and app-list icon from a `.desktop` file;
  without one the window gets a generic icon.
- `wviewer --install-desktop` writes
  `~/.local/share/icons/hicolor/256x256/apps/wviewer.png` and
  `~/.local/share/applications/wviewer.desktop` (under `$XDG_DATA_HOME`
  if set). `Exec=` gets the full path of the running wviewer, because GNOME
  ignores a `.desktop` file whose program is not on `PATH`; run it again
  after moving the binary. Remove the two files to undo it.
- On Windows and macOS the window shows the icon without any setup.

## Safety

### SAFE-1 Safe display of names and text

- Control characters and escape sequences, right-to-left overrides,
  invisible characters and tag characters in file names and content are
  shown as visible stand-ins (`␛`, `<U+202E>` and so on). They are never
  sent to the terminal as they are.
- Ordinary uses are kept: emoji sequences, ZWJ / ZWNJ in Arabic script and
  variation selectors for kanji. The rules are the same as wfiler's.
- A name with such characters gets a red `!` in the list.
- This applies to the TUI and GUI file lists, document text, table cells,
  search results, the EPUB table of contents, the status bar and the URL in
  [SAFE-2](#safe-2-links-to-the-web). Text in a page rendered by the
  WebView ([GUI-3](#gui-3-html-view)) is shown as the page has it; the text
  view (`P`) shows the stand-ins.

### SAFE-2 Links to the web

- A web link (http, https, mailto) clicked in an HTML page or EPUB shows
  the real target URL (with control characters made visible) and asks
  before opening it in the OS browser.
- `Y` or "Open in browser" opens it. `Enter`, `Esc` and `N` do not: the
  default is No.
- The URL is passed to the OS (`xdg-open`, `open`, `rundll32`) as one
  argument, never through a shell.

## Configuration

### CFG-1 How the config file is read

- The config file is `~/.config/wviewer/config.toml` (under
  `$XDG_CONFIG_HOME` if set; `%APPDATA%\wviewer\config.toml` on Windows;
  `WVIEWER_CONFIG` names another path). `wviewer --help` shows the path
  actually read.
- wviewer never creates it. Without it, every setting has its default.
  `wviewer --print-config` prints every setting with an explanation, in
  English and Japanese.
- Only the settings to change need to be written. Mistakes are reported in
  the status line at startup (with `--gui` also on standard error, with
  `--dump` only there). A bad value, key or color keeps that setting's default; a TOML
  syntax error or an unknown setting name makes every setting use its
  default.
- A config file that other users can change is not used: on Linux and
  macOS, when the file or a folder above it belongs to another user (other
  than root), or allows the group or others to write (sticky folders such
  as `/tmp` are fine). A file larger than 1 MiB is not used either. wviewer
  then runs with the defaults and shows why in the status line. On Windows
  the ownership check is not done yet.

### CFG-2 Settings

| Setting | Default | Meaning |
| --- | --- | --- |
| `[display] layout` | `"dual"` | Screen at startup: `"dual"` (two panes) or `"single"` (preview only) |
| `[display] file_pane_percent` | `30` | Width of the file list in the two-pane layout (%) |
| `[display] show_hidden` | `false` | List (and search) files whose names start with `.` |
| `[display] tab_width` | `8` | Tab stop width in columns |
| `[display] ambiguous_wide` | `false` | Draw lines and frames in ASCII for terminals that show ambiguous-width characters as double width ([SCR-4](#scr-4-display-width-of-cjk-text)) |
| `[display] image` | `"auto"` | Image protocol: `"auto"`, `"kitty"`, `"sixel"`, `"iterm2"`, `"blocks"`, `"off"` ([FMT-3](#fmt-3-images)) |
| `[display] remember_position` | `true` | Remember and restore the position in each file ([NAV-3](#nav-3-resuming-where-you-left-off)) |
| `[display] recent_seconds` | `10` | List a file among the recent files once it has been shown for this many seconds, up to 3600; `0` keeps no history ([NAV-4](#nav-4-recently-viewed-files)) |
| `[display] syntax_highlight` | `true` | Color source code ([FMT-4](#fmt-4-source-code-in-color)) |
| `[display] language` | `"auto"` | On-screen language: `"auto"`, `"en"`, `"ja"` ([SCR-2](#scr-2-language)) |
| `[display] brightness` | `100` | GUI only: brightness of the window at startup, in % from 20 to 100; values outside are taken as 20 or 100 ([GUI-1](#gui-1-the-window)) |
| `[display] two_pages` | `false` | GUI only: show PDF pages two side by side at startup ([GUI-2](#gui-2-pdf-page-view)) |
| `[display] right_to_left` | `false` | GUI only: in the two-page view, the earlier page on the right |
| `[display] cover_alone` | `true` | GUI only: in the two-page view, the first page alone as a cover |
| `[colors] border` / `border_focused` | `"dark gray"` / `"cyan"` | Frames; the one of the pane that gets keys |
| `[colors] directory` | `"blue"` | Folder names in the list |
| `[colors] selection_fg` / `selection_bg` | `"reverse"` | The selected line (`"reverse"` is reverse video) |
| `[colors] status_fg` / `status_bg` | `"black"` / `"gray"` | Status line |
| `[colors] match_fg` / `match_bg` | `"black"` / `"yellow"` | Search matches |
| `[colors] syntax_comment`, `syntax_string`, `syntax_constant`, `syntax_keyword`, `syntax_type`, `syntax_function`, `syntax_tag`, `syntax_inserted`, `syntax_deleted` | `"dark gray"`, `"green"`, `"magenta"`, `"yellow"`, `"cyan"`, `"blue"`, `"blue"`, `"green"`, `"red"` | Source code colors (TUI) |
| `[keys] <action>` | see [KEY-2](#key-2-tui-keys) | A key or a list of keys ([KEY-1](#key-1-key-notation-and-changing-keys)) |

Colors are names such as `"red"`, `"light blue"` and `"dark gray"`,
`"#rrggbb"`, or a number from 0 to 255.

### CFG-3 Files wviewer reads and writes

| File | Where (Linux and macOS / Windows) | What |
| --- | --- | --- |
| Config | `~/.config/wviewer/config.toml` / `%APPDATA%\wviewer\config.toml` | Read only ([CFG-1](#cfg-1-how-the-config-file-is-read)) |
| Bookmarks | `bookmarks.toml` next to the default config file (`WVIEWER_BOOKMARKS` sets another path; `WVIEWER_CONFIG` does not move it) | [NAV-2](#nav-2-folder-bookmarks) |
| Positions | `~/.local/state/wviewer/positions.tsv` (under `$XDG_STATE_HOME` if set) / `%LOCALAPPDATA%\wviewer\positions.tsv` (`WVIEWER_POSITIONS` sets another path) | [NAV-3](#nav-3-resuming-where-you-left-off) |
| Recent files | `recent.txt` next to `positions.tsv` (`WVIEWER_RECENT` sets another path) | [NAV-4](#nav-4-recently-viewed-files) |
| EPUB for the GUI | a new folder with a random name in the system temporary folder | Removed when you are done with the book ([GUI-4](#gui-4-epub-view)) |
| Desktop entry | see [GUI-5](#gui-5-icon-on-linux) | Only with `--install-desktop` |

- The bookmarks, positions and recent files are lists of where your
  documents are, so they are written for you alone (file 0600 and newly made folders 0700 on
  Unix), under another name and then renamed, so no half-written file is
  left.
- The bookmarks and recent files get the same ownership check and 1 MiB cap as the config
  file; while the check fails they are neither read nor saved, and the
  status line says why.

### CFG-4 Environment variables

| Variable | Effect |
| --- | --- |
| `WVIEWER_CONFIG` | Path of the config file |
| `WVIEWER_BOOKMARKS` | Path of the bookmarks file |
| `WVIEWER_POSITIONS` | Path of the positions file |
| `WVIEWER_RECENT` | Path of the recent files list |
| `WVIEWER_IMAGE` | Image protocol: `kitty`, `sixel`, `iterm2`, `blocks` (wins over `image`) |
| `WVIEWER_PDFIUM` | Where pdfium is (the file or its folder) ([GUI-2](#gui-2-pdf-page-view)) |
| `WVIEWER_WAYLAND` | `1`: keep the GUI on Wayland instead of XWayland; HTML is shown as text ([GUI-3](#gui-3-html-view)) |
| `LC_ALL`, `LC_MESSAGES`, `LANG` | On-screen language with `language = "auto"` ([SCR-2](#scr-2-language)) |
| `XDG_CONFIG_HOME`, `XDG_STATE_HOME`, `XDG_DATA_HOME` | Base folders on Linux and macOS |

## Limits

### LIM-1 Limits and fixed values

| What | Limit | Why |
| --- | --- | --- |
| ZIP-based files (Office, EPUB) | 1 GiB unpacked in total, 50,000 entries, 256 MiB per entry (also when the recorded size lies) | Zip bombs |
| Images | 20,000 pixels per side, 512 MiB of memory when decoded; image files up to 256 MiB | Images that claim huge dimensions |
| Tables | 4 GiB of cell text in one table | Cells are kept in one string with 4-byte offsets |
| Previews kept in memory | 16 files, 128 MB | Going back is instant without holding too much |
| Source code colors | Files up to 2 MiB, lines up to 10,000 bytes; a 64-line block that took over 0.1 s stays plain | The screen never waits for the colorizer |
| GUI wrapping | Documents up to 20,000 lines | Speed |
| Search across files | 10,000 matches | Speed and memory |
| Config, bookmark and recent files | 1 MiB | A huge file must not stall startup |
| Bookmarks | 1,000 entries, names up to 100 characters | |
| Positions remembered | 1,000 files | |
| Recent files | 100 files | A list to choose from stays short |

## Keeping this document current

Update this document in the same pull request when you add or change a
feature, key, setting, default or limit, in both languages.
[CONTRIBUTING.md](../CONTRIBUTING.md) lists what else to update.
