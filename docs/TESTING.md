# wviewer test design

**English** | [日本語](TESTING.ja.md)

How wviewer is tested: what the automated tests cover, which test guards
which safety measure, and what has to be checked by hand before a release.
The design behind the measures is in [DESIGN.md](DESIGN.md); the expected
behaviour is in the specification, [SPEC.md](SPEC.md), whose section IDs
(such as `NAV-2`) are cited below.

## Contents

- [Policy](#policy)
- [Running the tests](#running-the-tests)
- [What the automated tests cover](#what-the-automated-tests-cover)
- [Safety measures and their tests](#safety-measures-and-their-tests)
- [Manual checks before a release](#manual-checks-before-a-release)
- [Test records](#test-records)
- [Adding a test](#adding-a-test)

## Policy

1. **Test the model, not the screen.** Loading, the document model and the
   TUI's `App` need no terminal, so they are tested directly: load a file
   from `tests/fixtures` or a temporary folder, send keys to `App`, and check
   the lines, the position and the status line. Drawing is tested with
   ratatui's `TestBackend`. The GUI's window is not opened in tests; its
   key handling, help and layout helpers are tested as functions.
2. **Every safety measure has a test that fails if the measure is
   removed**, where a test can see it. The table below lists them, and also
   the measures that only a manual check covers. A change that weakens a
   check must change its test too, which makes the change visible in
   review.
3. **Real files, no mocks.** Tests read real Office, PDF and EPUB files
   (`tests/fixtures`, and the scripts there that made them) and write to
   temporary folders with real permissions.
4. **Both answers of every check.** A check is tested on what it must
   refuse *and* on ordinary files it must leave alone (false alarms are a
   bug too: see the first goal in DESIGN.md).
5. **Both languages.** Tests run in Japanese by default (`cfg(test)`);
   English is checked with `lang::with(Lang::En, ..)`.
6. **Same tests on every OS.** CI runs the whole suite on Ubuntu, Windows
   and macOS. Tests that need one system are marked with `#[cfg(...)]`.
7. **The specification is the expected behaviour.** A test of something
   the user sees checks what [SPEC.md](SPEC.md) says, and a change of that
   behaviour changes the specification in the same pull request.

## Running the tests

```sh
cargo test                                  # all tests (about 130)
cargo test loader::                         # one module
cargo test --no-default-features            # the TUI-only build (as the musl release)
cargo fmt --check
cargo clippy --all-targets --locked -- -D warnings
cargo deny check                            # dependencies (needs cargo-deny)
```

| Where | When | What |
|---|---|---|
| CI `lint` job ([ci.yml](../.github/workflows/ci.yml)) | every push to `main` and every pull request | `cargo fmt --check`; clippy on the default build, without the GUI (`--no-default-features`) and with the GUI but without HTML (`--no-default-features --features gui`) |
| CI `test` job | every push to `main` and every pull request | `cargo test --locked` on `ubuntu-latest`, `windows-latest`, `macos-latest` |
| CI `deny` job | every push, pull request and weekly | known vulnerabilities, unmaintained crates, licenses, sources |
| Release workflow ([release.yml](../.github/workflows/release.yml)) | a `v*` tag | the release notes exist in both changelogs; builds all seven targets with `--locked` (no tests) |
| By hand | before a release | [Manual checks](#manual-checks-before-a-release) |

Speed is not tested in CI (machines vary too much). Measure it with
`scripts/bench.py` when changing code that runs per line, per row or per
page, also with the musl build (see
[Measuring speed](../README.md#measuring-speed) in the README).

## What the automated tests cover

Tests sit next to the code in `#[cfg(test)] mod tests` of each module.

| Area | Modules (tests) | Main points |
|---|---|---|
| TUI flows | `app.rs` (10) | moving and preview, layout toggle and scroll limits, search with wrap-around, page jumps, search across files then jump into the preview, bookmarks add / go / rename / reorder, recent files listed and opened again, resuming a file, the preview cache, Shift_JIS |
| Drawing (TUI) | `ui.rs` (11) | two and one pane, wide characters when scrolled sideways, grep results by file and far down, the bookmark list, the recent files, source colors under search marks, Excel with horizontal scroll, images as half blocks, the help overlay |
| Loading | `loader/detect.rs` (2), `text.rs` (5), `markdown.rs` (5), `table.rs` (6), `ooxml.rs` (3), `pdf.rs` (5), `epub.rs` (3), `limits.rs` (2), `mod.rs` (1) | detection by content; UTF-8 / BOM / Shift_JIS / EUC-JP / CRLF; Markdown elements, formulas, and prices that are not formulas; CSV in Shift_JIS, TSV, Excel dates and streamed sheets; Word and PowerPoint structure; PDF with Japanese CID fonts, the quick first page, cancelling, a broken PDF; EPUB chapters, extraction, DRM; zip bombs; large text head first |
| Document model | `document.rs` (9), `width.rs` (5) | lines and pages, table columns by display width, wrapping in cells, tabs, truncation and alignment of wide and combining characters |
| Source colors | `syntax.rs` (7) | languages by name, extension and first line; states carried across blocks; large files and long lines left plain |
| Images | `images.rs` (6) | EXIF orientation, rotation, fitting without enlarging, huge and broken images |
| Search across files | `grep.rs` (3) | case, snippets, extracted text in order |
| Settings, help, language | `config.rs` (10), `help.rs` (8), `lang.rs` (2) | the default config file matches the defaults; key specs, user keys replacing defaults; errors fall back; help lists every action once with the keys in effect, English help has no Japanese; locale tags |
| Saved files | `bookmarks.rs` (6), `positions.rs` (2), `recent.rs` (5), `private.rs` (3), `tempdir.rs` (1), `preview_cache.rs` (2) | hand-editable bookmarks, bad entries refused, files others can change not used; positions merge and skip broken lines; recent files only after a while, merged, capped, cleared by deleting the file; private writes, read caps; new private temporary folders; cache invalidation |
| Safe text | `sanitize.rs` (2) | disguises made visible, ordinary text left alone |
| GUI | `gui/mod.rs` (13), `gui/html.rs` (7), `gui/view.rs` (3), `gui/math.rs` (6), `gui/pdf_layout.rs` (6), `gui/recent_view.rs` (1) | keys and help follow the config, rotation, pictures never grow, config warnings in the status bar, the focus frame below dialogs; navigation stays on local files, links, URL escaping, X11 / Wayland choice; line numbers match the TUI, find; formulas laid out, bad ones left as source, copied as source; which PDF pages pair up, sides swapped, positions kept; recent files listed and opened |
| Desktop entry | `desktop.rs` (2) | `Exec=` quoting, icon and class |

The numbers are the test counts when this document was written;
`cargo test -- --list` gives the current list.

## Safety measures and their tests

If one of these tests fails, a protection is broken. Do not change the
expected result without a decision recorded in DESIGN.md. A measure
without an automated test is covered by the manual check named in the
table; adding a test for it is welcome.

| Measure (DESIGN.md) | Tests | Manual check |
|---|---|---|
| Page scripts do not run (HTML, EPUB) | none (needs a WebView) | M-5 |
| No network requests from a page | none (needs a WebView) | M-5 |
| Only local files and the blank page are navigated to | `gui::html::tests::navigation_stays_on_local_files`, `links_are_parsed`, `file_urls_are_percent_encoded` | M-5 |
| A web link is opened only after a confirmation that defaults to No | none | M-6 |
| EPUB unpacked into a new private folder; `..` and absolute names skipped | `tempdir::tests::dirs_are_new_and_private`; `loader::epub::tests::extracts_for_the_gui` | M-10 |
| Zip bombs | `loader::limits::tests::zip_bombs_are_refused`, `reads_stop_at_the_limit` | |
| Images that claim huge dimensions | `images::tests::huge_images_are_not_decoded`, `undecodable_images_are_skipped` | |
| Broken files are an error, not a crash | `loader::pdf::tests::broken_pdf_is_an_error_not_a_crash`; `loader::epub::tests::drm_protected_books_are_refused`; `loader::text::tests::garbage_falls_back_to_lossy_utf8` | |
| Pipes and devices are never opened | none | M-14 |
| Search across files stays on its disk and skips folder links | none | M-15 |
| Names and text shown safely | `sanitize::tests::disguises_are_made_visible`, `ordinary_text_is_left_alone`; `document::tests::single_paragraph_is_kept_as_is_unless_it_needs_sanitizing` | M-4 |
| A config file others can change is not used | `private::tests::others_must_not_be_able_to_change_settings` (Unix); `config::tests::syntax_errors_fall_back_to_defaults`; `gui::tests::config_warnings_are_shown_in_the_status_bar` | M-7 |
| Bookmarks: same check, bad entries refused | `bookmarks::tests::untrusted_file_is_not_used`, `rejects_bad_entries`, `reads_hand_edits_and_keeps_tilde` | M-11 |
| Recent files: same check, bad lines skipped | `recent::tests::history_others_can_change_is_neither_used_nor_overwritten`, `bad_lines_are_skipped` | M-28 |
| Huge config and state files are not read | `private::tests::reads_are_capped` | |
| The colorizer never stalls the screen | `syntax::tests::large_files_and_long_lines_are_left_plain` | |
| A crafted formula does not hang, crash or hide characters | `gui::math::tests::formulas_that_cannot_be_shown_stay_as_source` | |
| Bookmarks, positions and recent files are private | `private::tests::writes_are_private` (Unix); `positions::tests::positions_round_trip_and_merge` | |
| Supply chain | CI `deny` job; Actions pinned to SHAs (reviewed by hand) | M-23 |

## Manual checks before a release

Some things cannot be tested in CI: the WebView, real terminals and their
image protocols, the desktop, and the release archives themselves. Go
through this list with the release builds of the draft release. Each check
has an ID (`M-1`, ...) that the [test records](#test-records) refer to; IDs
are never renumbered or reused. The checks marked ★ are done for every
release; the others when the code they touch changed since the last
release.

### All systems

- [ ] **M-1** ★ [START-1](SPEC.md#start-1-command-line) `wviewer --version` shows the new version.
- [ ] **M-2** ★ [FMT-5](SPEC.md#fmt-5-large-files) A 100 MB text file and a 40 MB CSV show their first screen at once,
      and scrolling works while the rest loads.
- [ ] **M-3** ★ [FMT-1](SPEC.md#fmt-1-formats-and-how-they-are-detected) Every file in `tests/fixtures` (Word, Excel, PowerPoint, PDF) and
      an EPUB, a Markdown file and a CSV open in the TUI and the GUI.
- [ ] **M-4** ★ [SAFE-1](SPEC.md#safe-1-safe-display-of-names-and-text) A file named with an escape sequence (create it with
      `touch "$(printf 'a\033[2Jb')"` on Linux / macOS) shows `␛` and a
      red `!`, and the screen is not cleared.
- [ ] **M-5** ★ [GUI-3](SPEC.md#gui-3-html-view) In the GUI, an HTML file with a `<script>` that
      changes the page text and an `<img>` from `http://127.0.0.1:8000/`
      (served by `python3 -m http.server`): the text does not change and
      the server logs no request; a `<meta http-equiv="refresh">` to a web
      page does not move it.
- [ ] **M-6** ★ [SAFE-2](SPEC.md#safe-2-links-to-the-web) Clicking a web link in that page shows the URL and asks;
      `Enter` and `Esc` do not open the browser, `Y` does.
- [ ] **M-7** ★ [CFG-1](SPEC.md#cfg-1-how-the-config-file-is-read) A config file writable by another user is ignored with a message,
      in the TUI and in the GUI (Linux: `chmod o+w config.toml`).
- [ ] **M-8** ★ [SCR-2](SPEC.md#scr-2-language) `language = "ja"` / `"en"`: the status line, help and GUI labels
      are fully in that language.
- [ ] **M-9** [GUI-2](SPEC.md#gui-2-pdf-page-view) In the GUI, a PDF is drawn as pages; zoom, `P` and search highlights work.
- [ ] **M-10** [GUI-4](SPEC.md#gui-4-epub-view) In the GUI, an EPUB shows its chapters, the table of contents and
      links work, and the temporary folder is gone after quitting.
- [ ] **M-11** [NAV-2](SPEC.md#nav-2-folder-bookmarks) Bookmarks added in the TUI appear in the GUI; an edit by hand
      to `bookmarks.toml` is kept after adding another.
- [ ] **M-12** [NAV-3](SPEC.md#nav-3-resuming-where-you-left-off) A file and a PDF in the GUI page view reopen where they were left.
- [ ] **M-13** [FMT-3](SPEC.md#fmt-3-images) Images show in a Kitty, a Sixel and an iTerm2 terminal and as
      character blocks elsewhere; `i` switches, `r` / `R` rotate.
- [ ] **M-14** [FMT-1](SPEC.md#fmt-1-formats-and-how-they-are-detected) Selecting a FIFO (`mkfifo p`) in the list does not hang
      (Linux, macOS).
- [ ] **M-15** [FIND-2](SPEC.md#find-2-searching-across-files) `F` from `/` does not enter `/proc`, `/sys` or a mounted USB stick
      or network share (Linux).
- [ ] **M-25** [GUI-1](SPEC.md#gui-1-the-window) In the GUI, `{` / `}` darken and brighten the list, a text file,
      an image, a PDF page and an HTML and an EPUB page alike, also after
      clicking the page and after moving to another chapter; a page opened
      while dimmed is dimmed once it has loaded (Windows, macOS, Linux).
- [ ] **M-26** [FMT-6](SPEC.md#fmt-6-math-in-markdown) In the GUI, a Markdown file with formulas in a line, on lines of
      their own and in a table: they are readable in the dark and the light
      theme and at every zoom, sit on the line of the text, and copying the
      line gives the LaTeX source.
- [ ] **M-27** [GUI-2](SPEC.md#gui-2-pdf-page-view) In the GUI, `D` shows a PDF two pages side by side, `X` swaps them and
      `C` moves the pairs by one; the page being read stays in view each time,
      also after zooming. `Space` moves by one pair, and search marks and
      reopening the file land on the right page.
- [ ] **M-28** [NAV-4](SPEC.md#nav-4-recently-viewed-files) A file shown for 10 seconds in the TUI is in the GUI's "Recent" tab
      and the other way round, one passed quickly is not, and `o` then
      `Enter` goes back to the file before; `recent.txt` is readable by you
      only (Linux, macOS).

### Windows

- [ ] **M-16** ★ Windows Terminal and the classic console (conhost): frames are
      drawn and Japanese lines up.
- [ ] **M-17** ★ The GUI from the zip shows PDF pages (bundled `pdfium.dll`) and HTML
      (WebView2).

### Linux

- [ ] **M-18** ★ The static musl build runs on a distribution other than the one CI
      uses.
- [ ] **M-19** ★ The glibc GUI build on Ubuntu 24.04 shows PDF pages and HTML
      (WebKitGTK), also on a Wayland desktop (through XWayland), and with
      `WVIEWER_WAYLAND=1` shows HTML as text.
- [ ] **M-20** [GUI-5](SPEC.md#gui-5-icon-on-linux) `wviewer --install-desktop`: the icon shows in the GNOME dock.

### macOS

- [ ] **M-21** ★ The release archive behaves as described in the README (removing
      the quarantine mark), and the GUI shows PDF pages and HTML.
- [ ] **M-22** Terminal.app and iTerm2: colors, Japanese, images in iTerm2.

### Release files

- [ ] **M-23** ★ `SHA256SUMS.txt` matches the downloaded archives, and
      `gh attestation verify` passes for one of them
      ([Making a release](../README.md#making-a-release)).
- [ ] **M-24** ★ The draft's text is this version's section of the changelog, in
      English and Japanese, and its links work.

## Test records

What was actually tested for each release is kept in
[docs/test-records/](test-records/): one file per version, in English and
Japanese (`v0.2.0.md` and `v0.2.0.ja.md`), made from
[TEMPLATE.md](test-records/TEMPLATE.md). A record says only what was seen:
a check that was not done is written as not done, never left looking
passed.

1. When the release workflow has made the draft release, copy the template
   to `v<version>.md` / `v<version>.ja.md`.
2. Fill in the automated part from the runs: the commit, links to the CI
   run of that commit and to the release run, the result of each job and
   the test counts from the `cargo test` logs.
3. Do the ★ manual checks, and any other `M-` checks whose area changed.
   Write in the result column `OK`, `NG` (with what happened), `not done` or
   `n/a` (no such system at hand), with the system and terminal used.
4. Put the record in a pull request to `main` before publishing the draft.
   A `NG` blocks the release until it is fixed or written down as a known
   problem in the changelog.

When a manual check is added, removed or marked ★, change the template in
the same pull request. Old records are not changed afterwards.

## Adding a test

- Put it in the `tests` module of the file you changed. A user-visible
  TUI flow goes in `app.rs` tests; a drawing detail in `ui.rs`.
- Name it as a sentence about the behaviour
  (`huge_images_are_not_decoded`), so a failure explains itself.
- For a safety measure, add a test that finds the bad case *and* one that
  leaves ordinary files alone, and add the row to the table above (both
  languages).
- Make the test files in the test, or add a small fixture to
  `tests/fixtures` with the script that makes it.
- If a test needs an OS feature, use `#[cfg(...)]`; never let it fail on
  machines without the feature, and never `#[ignore]` a safety test to get
  CI green.
- If something can only be checked by hand, add it to the manual
  checklist, with the ID of its section in [SPEC.md](SPEC.md).
