# Contributing to wviewer

**English** | [日本語](CONTRIBUTING.ja.md)

This page collects the working rules of the project in one place: how to
set up, what to check before a pull request, which documents to update
with which change, and the steps for adding a key action. It is for anyone
who changes the repository: the maintainer later on, a contributor, or an
AI assistant working in it ([CLAUDE.md](CLAUDE.md) points assistants here).

To report a vulnerability, do not open an issue or a pull request; see
[SECURITY.md](SECURITY.md).

## Contents

- [Where things are written](#where-things-are-written)
- [Setting up](#setting-up)
- [Before opening a pull request](#before-opening-a-pull-request)
- [What to update with a change](#what-to-update-with-a-change)
- [Adding a key action](#adding-a-key-action)
- [Writing code](#writing-code)
- [Writing documents](#writing-documents)
- [Pull requests and commits](#pull-requests-and-commits)
- [Releases](#releases)
- [Glossary](#glossary)

## Where things are written

| Question | Document |
|---|---|
| What does wviewer do, format by format, key by key and setting by setting? | [docs/SPEC.md](docs/SPEC.md) |
| Why is it built this way? Structure, safety policy, threats and measures, past decisions | [docs/DESIGN.md](docs/DESIGN.md) |
| Which test guards what, and what is checked by hand before a release? | [docs/TESTING.md](docs/TESTING.md) |
| What was tested for each release? | [docs/test-records/](docs/test-records/) |
| What changed in each release? | [CHANGELOG.md](CHANGELOG.md) |
| How is a release made? How is speed measured? Which module does what? | [README.md](README.md): Making a release, Measuring speed, Project layout |
| Every setting, with comments | [src/default_config.toml](src/default_config.toml) (`wviewer --print-config`) |

Each document has a Japanese version next to it (`*.ja.md`). The default
config file and SECURITY.md hold both languages in one file.

## Setting up

1. Install Rust (stable) with [rustup](https://rustup.rs/), and a C linker
   for your system. No WebKitGTK or GTK development packages are needed on
   Linux.
2. `rustup component add rustfmt clippy` if your toolchain lacks them.
3. Optional: `cargo install --locked cargo-deny` for the dependency check;
   Python 3 and tmux for `scripts/bench.py`; Python 3 with `openpyxl`,
   `python-docx`, `python-pptx` and `reportlab` to remake the test
   fixtures.
4. Build and run: `cargo run --release -- DIR` (TUI) or
   `cargo run --release -- --gui DIR` (GUI). A debug build is slow on large
   files.

To try a config file without changing your own, name it in
`WVIEWER_CONFIG`: `WVIEWER_CONFIG=/tmp/wviewer-test.toml cargo run`. The
bookmarks, the positions and the recent files still go to the usual places
unless `WVIEWER_BOOKMARKS`, `WVIEWER_POSITIONS` and `WVIEWER_RECENT` name others
([CFG-3](docs/SPEC.md#cfg-3-files-wviewer-reads-and-writes)).

## Before opening a pull request

Run what CI runs ([ci.yml](.github/workflows/ci.yml)); the tests must pass
on Windows, Linux and macOS:

```sh
cargo fmt --check
cargo clippy --all-targets --locked -- -D warnings
cargo clippy --all-targets --locked --no-default-features -- -D warnings
cargo clippy --all-targets --locked --no-default-features --features gui -- -D warnings
cargo test --locked
```

When you changed a dependency, also run `cargo deny check`. When you
changed code that runs per line, per row or per page, measure with
`scripts/bench.py`, also the musl build
([Measuring speed](README.md#measuring-speed)).

Never skip, ignore or weaken a test to make CI pass, and never
`#[ignore]` a safety test.

## What to update with a change

Update these in the **same pull request** as the code, in **both
languages**. Some are checked by tests (marked *test*); the rest depend on
you.

| When you… | Update |
|---|---|
| add or change a feature, format, key, setting, default or limit | [SPEC.md](docs/SPEC.md) and SPEC.ja.md; the "Unreleased" section of CHANGELOG.md and CHANGELOG.ja.md |
| add a key action | the steps in [Adding a key action](#adding-a-key-action) |
| add a setting | `src/default_config.toml`, English then Japanese (*test*: `default_config_file_matches_defaults`); the CFG-2 table in SPEC |
| add a module, or move work between the loader, the TUI and the GUI | [DESIGN.md](docs/DESIGN.md) (Main mechanisms); README "Project layout" |
| add, change or remove a safety measure | DESIGN (Threats and measures); the table in [TESTING.md](docs/TESTING.md#safety-measures-and-their-tests); a test that finds the bad case and one that leaves ordinary files alone |
| make a decision a later change could undo by accident | a new row at the end of the DESIGN decision record (never edit an old row; say what the new one replaces) |
| add, remove or mark ★ a manual check | TESTING and the template in `docs/test-records/` |
| add a user-visible message | the English and the Japanese text (`tr!` / `pick` in [lang.rs](src/lang.rs)) |
| change speed, memory or program size noticeably | the numbers in README "Speed and size", with the date and how they were measured |
| change how wviewer is installed or released | README (Install, Making a release) |

Document IDs never change: SPEC section IDs (`NAV-2`, `CFG-2`, ...) and
manual check IDs (`M-1`, ...) are not renumbered or reused. Old test
records are not rewritten.

## Adding a key action

A key action is one `Key` that the user can bind in `[keys]`. Most of the
places that are easy to forget are caught by a test.

1. **Define it.** Add a variant to `Key` in [app.rs](src/app.rs), its
   config name (lower case and `_`, for example `rotate_left`) to
   `ACTIONS` in [config.rs](src/config.rs), and its default keys to
   `KeyMap::default`. Pick keys that no other action uses.
2. **The default config file.** Add the line to `[keys]` in
   [default_config.toml](src/default_config.toml) with an English and a
   Japanese comment. *Test*: `default_config_file_matches_defaults`.
3. **TUI.** Handle it in `App::on_key` in [app.rs](src/app.rs). Work that
   can take long runs in a background thread (as loading and the search
   across files do), so the screen never waits.
4. **GUI.** Handle it in [gui/mod.rs](src/gui/mod.rs), or return `false`
   there if the GUI has no use for it (as `CycleImageProtocol`).
5. **Help screen.** Add it to one group in [help.rs](src/help.rs), for the
   TUI and, if the GUI uses it, the GUI. *Tests*:
   `every_configurable_action_is_listed_once`,
   `gui_help_lists_every_action_the_gui_uses`,
   `english_help_has_no_japanese`.
6. **Specification.** Add a row to the KEY-2 table of SPEC.md and
   SPEC.ja.md (and KEY-3 for the GUI), and describe the feature in its
   section.
7. **Tests.** A flow test in the `tests` of `app.rs`, and a drawing test in
   `ui.rs` if the screen changes.
8. **Changelog and manual checks.** A line under "Unreleased" in both
   changelogs. If part of it can only be checked by hand, add a manual
   check to TESTING.

## Writing code

- **Loaders do not draw.** A loader in [src/loader/](src/loader/) turns a
  file into a `Document` and knows nothing about the TUI or the GUI; both
  front ends draw the same `Document`.
- **Safety first, without getting in the way.** Read the
  [principles](docs/DESIGN.md#principles) before changing what opens,
  unpacks or shows a file, or what the WebView may do. Ordinary documents
  must not get slower or ask more questions.
- **Untrusted text goes through `sanitize`.** Any text from a file or a
  file name that reaches the screen goes through
  [sanitize.rs](src/sanitize.rs) / `width::sanitize`.
- **Errors.** Never `unwrap` values that come from the disk, the user or
  the config; show the error in the status line or the preview.
- **Comments and names in English.** Each module starts with a `//!`
  comment that says what it is for and, where it helps, why.
- **Format** with `cargo fmt` and keep clippy at zero warnings, in all
  three feature combinations.
- **Tests** sit next to the code in `#[cfg(test)] mod tests`, are named as
  a sentence about the behaviour (`huge_images_are_not_decoded`), and do
  not depend on the machine they run on
  ([Adding a test](docs/TESTING.md#adding-a-test)).
- **Dependencies.** Add one only when it saves real work. It must pass
  `cargo deny check` (licenses listed in [deny.toml](deny.toml), crates.io
  only), build for the static musl and ARM targets without a C compiler
  where possible, and not grow the program much (see "Speed and size" in
  the README).

## Writing documents

- English goes in `NAME.md`, Japanese in `NAME.ja.md`; one file holds one
  language, and the first line under the title links to the other
  (SECURITY.md, the default config file and the pull request template are
  short and hold both).
- Keep the two in step: the same headings in the same order, the same
  number of table rows and list items.
- The README holds the overview, speed and size, and how to install.
  Behaviour in detail goes in SPEC, reasons in DESIGN, tests in TESTING.
- Write plainly, for readers who know neither Rust nor English well.
- After changing a heading, check the links to it. Do not rename
  "Deliberate limits" / 「意図した限界」 in DESIGN or "Safety policy" /
  「セキュリティ方針」 (SECURITY.md and the README link to them).

## Pull requests and commits

- One pull request holds one feature or fix. Fill in the
  [pull request template](.github/pull_request_template.md).
- Commit titles are in English, short and in the imperative
  (`Rotate images in 90° steps and honor EXIF orientation`).
- `main` takes changes through pull requests whose CI passed (`lint`,
  `test` on the three systems, `cargo deny`).
- Commits written with an AI assistant say so in a `Co-Authored-By` line.

## Releases

The steps are in [README.md](README.md#making-a-release). Before publishing
the draft, write the test record of that version as described in
[TESTING.md](docs/TESTING.md#test-records).

## Glossary

| Term | Meaning |
|---|---|
| TUI / GUI | wviewer in the terminal / in a window (`--gui`). Both share the loaders and the keys |
| Pane | The file list (left) or the preview (right). "Focus" is the side that gets keys |
| Preview | The document shown on the right, or alone in single-pane layout |
| Loader | Code that reads one format into a `Document` (`src/loader/`) |
| Page | A page of a PDF, a sheet of a workbook, a slide or an EPUB chapter (`]` / `[`) |
| Search across files | `F` / `--grep`: searching the displayed text of every file under a folder (`grep.rs`) |
| Image protocol | How the terminal draws pictures: Kitty, Sixel, iTerm2 or character blocks |
| WebView | The OS's browser engine used by the GUI for HTML and EPUB (WebView2, WKWebView, WebKitGTK) |
| pdfium | The library that draws PDF pages in the GUI, shipped next to the program |
| Stand-in | A visible symbol such as `␛` or `<U+202E>` shown in place of a control or invisible character |
| Trust check | A settings file is used only if other users cannot change it (`private.rs`) |
| musl | The C library of the static Linux build. Its memory allocator is slow, so code that runs per line avoids allocating |
