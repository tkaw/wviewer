# <img src="assets/icon.svg" width="40" align="top" alt=""> wviewer

**English** | [日本語](README.ja.md)

A lightweight, read-only TUI document viewer for PDF, Word, Excel, PowerPoint, EPUB, CSV and Markdown.
The two-pane UI shows a file list on the left and a preview on the right, and can switch to a single pane.
Start it with `wviewer --gui` to use the same features in a window (GUI) (see below).

The code of this app is generated with Claude Code, Anthropic's generative AI coding tool.
The maintainer decides the features and the direction, and checks that the app works.
See [How this project is made](#how-this-project-is-made).

> In development. It currently shows text, Markdown, CSV and TSV, Excel (.xlsx / .xls), Word (.docx), PowerPoint (.pptx), PDF, EPUB (without DRM) and images (PNG, JPEG, GIF, BMP, WebP).
> Pictures embedded in Word and PowerPoint files are shown too: directly in Kitty, WezTerm, iTerm2 and Sixel-capable terminals, and drawn with character blocks elsewhere.
> The text encoding (UTF-8, Shift_JIS, EUC-JP, UTF-16) is detected automatically.
> The format is detected from the file's content, not its extension.

## Contents

- [Speed and size](#speed-and-size)
- [Install](#install): [from source](#from-source), [PDF pages in a build from source](#pdf-pages-in-a-build-from-source),
  [desktop icon on Linux](#desktop-icon-on-linux)
- [Usage](#usage) and [the GUI](#the-gui); every detail is in the [specification](docs/SPEC.md)
- [Configuration](#configuration)
- [Project layout](#project-layout): [measuring speed](#measuring-speed), [dependency checks](#dependency-checks),
  [making a release](#making-a-release)
- [How this project is made](#how-this-project-is-made), [Security](#security), [License](#license),
  [Changelog](CHANGELOG.md)
- For contributors: [design](docs/DESIGN.md) (structure, safety policy, decisions)
  and [test design](docs/TESTING.md) (what the tests guard, manual checks before a release);
  [test records](docs/test-records/) (what was tested for each release);
  [how to contribute](CONTRIBUTING.md) (setup, rules for documents and tests, adding a key action)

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
  The GUI build (glibc) is 21.9 MiB (22,951,800 bytes, 2026-12-24), plus 7.9 MiB for the bundled `libpdfium.so`.
  Math formulas added 1.5 MiB to it (it was 20.4 MiB just before), of which the fonts are 0.5 MiB; the TUI build does not have them.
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

### From source

To build from source: `cargo install --git https://github.com/tkaw/wviewer`.
Add `--no-default-features` for a smaller build without the GUI (about 21 MB → about 11 MB).
On Linux it builds without the WebKitGTK or GTK development packages. WebKitGTK, used to show HTML, is looked up and loaded at run time:
if it is installed, HTML is shown as it looks, otherwise as text (on Ubuntu / Debian: `sudo apt install libwebkit2gtk-4.1-0`).
When trying it locally, run a release build such as `cargo run --release -- --gui`; it stays light even on large files.

### PDF pages in a build from source

The GUI archives in Releases bundle [pdfium](https://pdfium.googlesource.com/pdfium/), which draws PDF pages
(`libpdfium.so` / `libpdfium.dylib` / `pdfium.dll`); keep it in the same folder as `wviewer`.
If you built from source, download the file for your OS from [pdfium-binaries](https://github.com/bblanchon/pdfium-binaries/releases)
(for example `pdfium-linux-x64.tgz` on Linux, `pdfium-mac-arm64.tgz` on Apple silicon Macs, `pdfium-win-x64.tgz` on Windows), unpack it,
and put the `lib/libpdfium.*` inside (`bin/pdfium.dll` on Windows) next to the executable (`target/release/` for `cargo run --release`)
or in another place listed in [GUI-2](docs/SPEC.md#gui-2-pdf-page-view). Without it, PDFs are shown as text.

### Desktop icon on Linux

Linux desktops take the app icon from a `.desktop` file; without one the GUI window gets a generic icon such as a gear.
Run `wviewer --install-desktop` once to put the icon and a `.desktop` file in your home directory
(details in [GUI-5](docs/SPEC.md#gui-5-icon-on-linux)). On Windows and macOS the icon shows without any setup.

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
```

The keys used most:

| Key | Action |
| --- | --- |
| `j` / `k` / `↑` / `↓` | Move the selection, or scroll the preview |
| `Space` / `PageUp` | Page down / up |
| `g` / `G` | Top / bottom |
| `Enter` / `l` | Enter a directory, or open a file in the preview |
| `Backspace` / `h` | Go to the parent directory, or back to the file list |
| `Tab` / `v` | Switch between the panes / toggle single and two panes |
| `/`, `n` / `N` | Search in the preview, next / previous match |
| `F` | Search all files under the current directory |
| `]` / `[` | Next / previous page (sheet, slide, chapter) |
| `>` / `<` | Scroll horizontally |
| `i`, `r` / `R` | Switch the image protocol, rotate the image |
| `o` | List of recently viewed files |
| `b` / `B` / `1`…`9` | Folder bookmarks: list / bookmark this folder / go to bookmark 1 to 9 (as in [wfiler](https://github.com/tkaw/wfiler)) |
| `?` / `F1` | Show every key |
| `q` / `Esc` | Quit |

Every key can be changed in the config file, and the help screen always lists the keys in effect.

The **[specification](docs/SPEC.md)** describes in detail what wviewer does: every format, every key in the TUI and the GUI,
every setting with its default, the files it writes, and the limits. For example:

- [Keys](docs/SPEC.md#keys): [TUI](docs/SPEC.md#key-2-tui-keys), [GUI](docs/SPEC.md#key-3-gui-keys), [changing keys](docs/SPEC.md#key-1-key-notation-and-changing-keys)
- [Formats](docs/SPEC.md#formats): [detection](docs/SPEC.md#fmt-1-formats-and-how-they-are-detected),
  [images](docs/SPEC.md#fmt-3-images), [source code in color](docs/SPEC.md#fmt-4-source-code-in-color), [large files](docs/SPEC.md#fmt-5-large-files)
- [Folder bookmarks](docs/SPEC.md#nav-2-folder-bookmarks), [resuming where you left off](docs/SPEC.md#nav-3-resuming-where-you-left-off), [recently viewed files](docs/SPEC.md#nav-4-recently-viewed-files)
- [Searching in a document](docs/SPEC.md#find-1-searching-in-a-document) and [across files](docs/SPEC.md#find-2-searching-across-files)
- [Display width of CJK text](docs/SPEC.md#scr-4-display-width-of-cjk-text), [language](docs/SPEC.md#scr-2-language)
- [Safe display of names and text](docs/SPEC.md#safe-1-safe-display-of-names-and-text), [links to the web](docs/SPEC.md#safe-2-links-to-the-web)
- [Settings](docs/SPEC.md#cfg-2-settings), [files wviewer writes](docs/SPEC.md#cfg-3-files-wviewer-reads-and-writes) and [limits](docs/SPEC.md#lim-1-limits-and-fixed-values)

### The GUI

`wviewer --gui` (or `-g`) uses the same loading, search and keys in a window:

- PDF pages are drawn as they look, with zoom, one by one or two side by side (left and right can be swapped) ([GUI-2](docs/SPEC.md#gui-2-pdf-page-view)).
- HTML and EPUB are shown as they look, with the browser engine that comes with the OS, but scripts in the page do not run
  and nothing is loaded from the web ([GUI-3](docs/SPEC.md#gui-3-html-view), [GUI-4](docs/SPEC.md#gui-4-epub-view)).
  A web link shows its real address and asks before the browser opens.
- Tables with grid lines, wrapping, zoom with `+` / `-` (HTML and EPUB too), darkening the window with `{` / `}` for long reading, text selection and copying, and drag and drop ([GUI-1](docs/SPEC.md#gui-1-the-window)).
- On Linux, HTML needs WebKitGTK (`libwebkit2gtk-4.1-0`); without it, HTML is shown as text. On a Wayland desktop
  the window runs under XWayland.

## Configuration

wviewer works without a config file. To change something, write it in `~/.config/wviewer/config.toml`
(`%APPDATA%\wviewer\config.toml` on Windows; the `WVIEWER_CONFIG` environment variable sets another path).
`wviewer --help` shows the path that is actually read. Write only the items you want to change;
`wviewer --print-config` prints every item with an explanation. For example:

```toml
[display]
layout = "single"        # start with a single pane
show_hidden = true       # also list files starting with .
ambiguous_wide = true    # for terminals that draw ○ ※ ─ as double width
language = "ja"          # on-screen text: auto / en / ja

[colors]
border_focused = "#ff8800"

[keys]
page_up = ["b", "PageUp"]   # b pages up as in less (bookmarks then need another key)
bookmarks = "m"
```

Mistakes are reported in the status line at startup. A config file that other users can change, or that is larger
than 1 MiB, is not used; wviewer runs with the defaults and says why.
Every setting and its default is in [CFG-2](docs/SPEC.md#cfg-2-settings), the files wviewer writes (bookmarks,
reading positions, recent files) in [CFG-3](docs/SPEC.md#cfg-3-files-wviewer-reads-and-writes).

## Project layout

```
src/
  main.rs          command line (--gui, --dump, --grep, --print-config, --install-desktop)
  loader/          one loader per format: text, CSV / TSV / Excel (table.rs), Word and PowerPoint (ooxml.rs),
                   PDF, EPUB, Markdown; content detection (detect.rs) and caps for crafted files (limits.rs)
  document.rs      the document model all formats share; width.rs: display width
  loading.rs       loading on a background thread; preview_cache.rs keeps recent previews
  app.rs, ui.rs    TUI state and key handling, and drawing (ratatui)
  images.rs        pictures in the terminal; syntax.rs: source code colors (syntect)
  grep.rs          search across files (TUI, GUI and --grep)
  config.rs        config file and key map (default_config.toml is the default and the --print-config text)
  help.rs          help screen; lang.rs: English or Japanese
  bookmarks.rs, positions.rs, recent.rs, private.rs   saved state, written privately, with the trust check
  sanitize.rs      visible stand-ins for control and invisible characters; tempdir.rs: private temporary folders
  desktop.rs       the Linux .desktop entry
  gui/             GUI (egui): view.rs layout, math.rs formulas (RaTeX), pdf*.rs PDF pages (pdfium), html.rs and webkit.rs HTML (WebView),
                   epub_view.rs, bookmarks_view.rs, recent_view.rs, worker.rs
assets/            icon and the TOML syntax definition; syntaxes.packdump is generated by scripts/gen-syntaxes
scripts/           bench.py (speed and memory), gen-syntaxes, render-icon.js
tests/fixtures/    sample files for the tests and the scripts that made them
```

Why the code is split this way, the safety policy behind each measure and the main decisions are in
[docs/DESIGN.md](docs/DESIGN.md). Which test guards which safety measure, and what to check by hand before a release,
is in [docs/TESTING.md](docs/TESTING.md), and what was tested for each release in [docs/test-records/](docs/test-records/).
What wviewer does, format by format, key by key and setting by setting, is in [docs/SPEC.md](docs/SPEC.md).
Update them with the code; [CONTRIBUTING.md](CONTRIBUTING.md) lists what to update when.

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

### Dependency checks

CI runs [cargo-deny](https://github.com/EmbarkStudios/cargo-deny) on every push and once a week (rules in `deny.toml`).
It fails on dependencies with known vulnerabilities or that are no longer maintained (RustSec), on licenses not listed
in `deny.toml`, and on crates from anywhere but crates.io. Run it locally with
`cargo install --locked cargo-deny` and `cargo deny check`. The GitHub Actions in the workflows are pinned to full
commit SHAs, and Dependabot opens pull requests to update them and the crates.

### Making a release

1. Set `version` in `Cargo.toml` (for example `0.2.0`), run `cargo build` so `Cargo.lock` follows, rename the
   "Unreleased" section of [CHANGELOG.md](CHANGELOG.md) and [CHANGELOG.ja.md](CHANGELOG.ja.md) to `## 0.2.0`,
   and merge that to `main`. The section becomes the release text; the Release workflow stops if either file has none.
2. Tag the merged commit and push the tag:
   ```sh
   git tag v0.2.0
   git push origin v0.2.0
   ```
3. GitHub Actions builds the binaries for each OS and creates the Release as a **draft**, with `SHA256SUMS.txt`
   and signed provenance.
4. Do the manual checks and write the test record of the version ([TESTING.md](docs/TESTING.md#test-records)),
   then press "Publish release" on the GitHub Releases page.

A downloaded file can be checked like this:

```sh
sha256sum -c --ignore-missing SHA256SUMS.txt
# You can also check that it was built by GitHub Actions (provenance)
gh attestation verify wviewer-v0.2.0-x86_64-unknown-linux-musl.tar.gz --repo tkaw/wviewer
```

## How this project is made

The code of wviewer is generated with [Claude Code](https://claude.com/claude-code), Anthropic's generative AI coding tool.
The maintainer decides the features and the direction, checks that the app works, and merges the changes.
Commits written with Claude say so in a `Co-Authored-By` line.

## Security

To report a vulnerability, see [SECURITY.md](SECURITY.md). The safety policy and the list of measures are in [docs/DESIGN.md](docs/DESIGN.md#safety-policy).

## License

[MIT License](LICENSE).

The language definitions for source code colors come from [sublimehq/Packages](https://github.com/sublimehq/Packages)
(as bundled with syntect; permissive license: "Permission to copy, use, modify, sell and distribute this software is granted").

The fonts for math formulas in the GUI builds are the [KaTeX](https://github.com/KaTeX/KaTeX) fonts (SIL Open Font License 1.1).

The pdfium bundled with the GUI builds ([bblanchon/pdfium-binaries](https://github.com/bblanchon/pdfium-binaries))
is under its own license (see the bundled `LICENSE-pdfium.txt`).
