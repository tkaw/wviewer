# Test record: wviewer vX.Y.Z

**English** | [日本語](TEMPLATE.ja.md)

<!-- Copy this file to vX.Y.Z.md (and TEMPLATE.ja.md to vX.Y.Z.ja.md), then
fill it in as described in docs/TESTING.md, "Test records". Write only what
was seen; a check that was not done is "not done". -->

What was tested before wviewer vX.Y.Z was published. How the tests are
designed, and the full manual checklist, are in
[TESTING.md](../TESTING.md).

- **Commit:** `<full commit hash>` (tag `vX.Y.Z`)
- **Recorded by / on:** <name>, <date>

## Automated tests

| Run | Result | Notes |
|---|---|---|
| [CI](<link to the CI run of the commit>): `lint` | | |
| CI: `test` on `ubuntu-latest` | | tests: <n> |
| CI: `test` on `windows-latest` | | tests: <n> |
| CI: `test` on `macos-latest` | | tests: <n> |
| CI: `cargo deny` | | |
| [Release](<link to the release run>): release notes | | |
| Release: build of the seven targets | | |

## Manual checks

The ★ checks of [Manual checks before a release](../TESTING.md#manual-checks-before-a-release).
Result: `OK`, `NG` (say what happened), `not done`, or `n/a` (no such
system at hand).

| ID | Check | Result | System / terminal | Notes |
|---|---|---|---|---|
| M-1 | `wviewer --version` shows the version | | | |
| M-2 | Large files show the first screen at once | | | |
| M-3 | Every format opens in the TUI and the GUI | | | |
| M-4 | An escape sequence in a name is shown safely | | | |
| M-5 | HTML: no script, no network, no redirect | | | |
| M-6 | A web link asks first, default No | | | |
| M-7 | A config file others can write is ignored | | | |
| M-8 | Switching the language | | | |
| M-16 | Windows: Windows Terminal and conhost look right | | | |
| M-17 | Windows: GUI shows PDF pages and HTML | | | |
| M-18 | Linux: the musl build runs on another distribution | | | |
| M-19 | Linux: GUI on Ubuntu 24.04, X11 and Wayland | | | |
| M-21 | macOS: archive as in the README, GUI works | | | |
| M-23 | `SHA256SUMS.txt` and provenance match | | | |
| M-24 | The draft's text is the changelog section | | | |

Other `M-` checks done for this release (their area changed):

- none

## Problems found

- none
