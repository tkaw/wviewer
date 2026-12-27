# Changelog

**English** | [日本語](CHANGELOG.ja.md)

What changed in each release of wviewer. The newest release comes first.
The section for a version is also the text of its GitHub release.

The `v0.1.0` draft made on 2026-12-12 was never published, so 0.2.0 is the
first release.

## Unreleased

### Features

- Recently viewed files: `o` lists them (the "Recent" tab in the GUI), and
  `Enter` opens one where you left it. A file is listed once it has been
  shown for 10 seconds; `recent_seconds` changes the time, and `0` keeps no
  history. The list is private to you.

### Fixes

- In the GUI, the frame that marks where keys go is no longer drawn across
  the key help and other dialogs.
- In the GUI, problems with the config file, such as one that is not used
  because other users can change it, are shown in the status bar, not only
  on standard error. Long messages no longer overlap the key hints there.

## 0.2.0

The first release.

### Features

- Read-only document viewer for the terminal (TUI) and, with `--gui`, in a
  window, for Windows, Linux and macOS. Two panes, a file list and a
  preview, or the preview alone.
- Text (UTF-8, UTF-16, Shift_JIS and EUC-JP detected automatically),
  Markdown, CSV and TSV, Excel (.xlsx, .xls), Word (.docx), PowerPoint
  (.pptx, with speaker notes), PDF, EPUB without DRM, HTML and images (PNG,
  JPEG, GIF, BMP, WebP). The format is detected from the content.
- Images and the pictures in Word and PowerPoint files in Kitty, Sixel and
  iTerm2 terminals, or as character blocks; rotation by 90° and the
  EXIF orientation.
- Source code and config files in color (about 30 languages).
- In the GUI, LaTeX math in Markdown (`$...$` and `$$...$$`) is typeset, also
  in tables; copying gives the source. The terminal shows the source.
- Search in a document, and across all files under a folder, including the
  text of Office files, PDF and EPUB (`F`, and `--grep` on the command
  line). `--dump` prints what would be shown.
- Folder bookmarks with the same keys and file as wfiler (`b`, `B`,
  `1`–`9`), and reopening each file where reading stopped.
- In the GUI: PDF pages as they look (pdfium), HTML and EPUB as they look
  (the system WebView), tables with grid lines, zoom (`+` / `-` / `0` for
  text, HTML, EPUB and PDF pages), text selection and drag and drop.
- In the GUI, PDF pages two side by side (`D`), with the left and right
  pages swapped for vertical Japanese and manga (`X`) and the first page
  alone as a cover or not (`C`). `[display] two_pages`, `right_to_left` and
  `cover_alone` set how it starts.
- In the GUI, `{` / `}` darken and brighten the whole window for long
  reading, pages and images included; `[display] brightness` sets the
  level at startup.
- Large files show their first screen at once and load in the background.
- A help screen (`?` / `F1`) with the keys in effect; every key can be
  changed in a TOML config file. Messages, help and the GUI in English or
  Japanese.

### Safety

- HTML and EPUB pages run no scripts, load nothing from the web, and cannot
  move to the web, open windows or download. A web link shows its real
  address and asks before the browser opens; the default is No.
- Control, invisible and direction-changing characters in names and text
  are shown as visible stand-ins.
- Crafted files are treated as untrusted: size limits against zip bombs
  and huge images, pipes and devices never opened, EPUB books unpacked into
  a new private folder.
- A config or bookmark file that other users can change is not used;
  bookmarks and reading positions are private to you.

### Downloads

- Archives for Windows (x86-64, ARM64), Linux (x86-64, ARM64, static,
  without the GUI; x86-64 with the GUI for glibc 2.39 or later) and macOS
  (Apple silicon, Intel), with `SHA256SUMS.txt` and signed build
  provenance. The GUI archives bundle pdfium. The programs are not
  code-signed.

### Documentation

- README, design document and security policy in English and Japanese.
- The specification (`docs/SPEC.md`), the test design (`docs/TESTING.md`)
  with numbered manual checks and a template for a test record per
  release, this changelog, and `CONTRIBUTING.md` with the working rules
  and a pull request template.
