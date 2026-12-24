//! Document model shared by all formats.
//!
//! Each format's loader turns a file into this model, and the viewer shows only this model.

use std::borrow::Cow;

use crate::config;
use crate::width;

/// Parts of a document.
#[derive(Debug, Clone, PartialEq)]
pub enum Block {
    /// Heading (level 1-6)
    Heading(u8, String),
    /// Paragraph
    Paragraph(String),
    /// Table
    Table(Table),
    /// Image (index into `Document::images`)
    Image(usize),
}

/// A table. The text of all cells is kept in one string.
///
/// A `String` per cell makes a large CSV use several times the file's size in memory
/// (about 200 MB for a 40 MB CSV of 900,000 rows). Keeping it together stays close to the original size.
/// Positions are 4 bytes, so a table holds at most 4 GiB of text in all (rows beyond that are not added).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Table {
    text: String,
    /// End of each cell (in `text`). A cell starts where the previous one ends
    ends: Vec<u32>,
    /// First cell of each row (index into `ends`)
    starts: Vec<u32>,
}

/// Limits on the text and number of cells a table can hold (positions are `u32`).
const MAX_TABLE: usize = u32::MAX as usize;

/// Text saying the table hit its limit and rows could not be added.
pub fn table_truncated() -> &'static str {
    crate::lang::pick(
        "(the table is too large; it stops here)",
        "（表が大きすぎるため、ここまでで打ち切りました）",
    )
}

impl Table {
    /// Add one row. A row that would exceed the table limit (4 GiB) is not added, and false is returned.
    pub fn push_row<S: AsRef<str>>(&mut self, cells: impl IntoIterator<Item = S>) -> bool {
        let (text_len, cells_len) = (self.text.len(), self.ends.len());
        for cell in cells {
            self.text.push_str(cell.as_ref());
            if self.text.len() > MAX_TABLE || self.ends.len() >= MAX_TABLE {
                self.text.truncate(text_len);
                self.ends.truncate(cells_len);
                return false;
            }
            self.ends.push(self.text.len() as u32);
        }
        self.starts.push(cells_len as u32);
        true
    }

    /// Number of rows.
    pub fn len(&self) -> usize {
        self.starts.len()
    }

    pub fn is_empty(&self) -> bool {
        self.starts.is_empty()
    }

    /// Number of cells in the longest row.
    pub fn columns(&self) -> usize {
        self.rows().map(|r| r.len()).max().unwrap_or(0)
    }

    /// Row `i`.
    pub fn row(&self, i: usize) -> Row<'_> {
        let first = self.starts[i] as usize;
        let end = self
            .starts
            .get(i + 1)
            .map_or(self.ends.len(), |&s| s as usize);
        Row {
            table: self,
            first,
            end,
        }
    }

    pub fn rows(&self) -> impl ExactSizeIterator<Item = Row<'_>> {
        (0..self.len()).map(|i| self.row(i))
    }

    /// Give back spare allocation after reading.
    pub fn shrink_to_fit(&mut self) {
        self.text.shrink_to_fit();
        self.ends.shrink_to_fit();
        self.starts.shrink_to_fit();
    }
}

impl From<Vec<Vec<String>>> for Table {
    fn from(rows: Vec<Vec<String>>) -> Self {
        let mut table = Table::default();
        for row in rows {
            table.push_row(row);
        }
        table
    }
}

/// One row of a table.
#[derive(Clone, Copy)]
pub struct Row<'a> {
    table: &'a Table,
    first: usize,
    end: usize,
}

impl<'a> Row<'a> {
    /// Number of cells.
    pub fn len(&self) -> usize {
        self.end - self.first
    }

    /// Cell in column `c`.
    pub fn get(&self, c: usize) -> Option<&'a str> {
        let k = self.first + c;
        if k >= self.end {
            return None;
        }
        let start = if k == 0 {
            0
        } else {
            self.table.ends[k - 1] as usize
        };
        Some(&self.table.text[start..self.table.ends[k] as usize])
    }

    /// The cells joined with `sep`.
    #[cfg(feature = "gui")]
    pub fn join(&self, sep: &str) -> String {
        self.iter().collect::<Vec<_>>().join(sep)
    }

    pub fn iter(&self) -> impl Iterator<Item = &'a str> + use<'a> {
        let row = *self;
        (0..row.len()).filter_map(move |c| row.get(c))
    }
}

/// Break between pages, sheets, slides and so on.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Page {
    pub title: Option<String>,
    pub blocks: Vec<Block>,
}

/// A loaded document.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Document {
    pub pages: Vec<Page>,
    /// Name of the text encoding detected for text formats
    pub encoding: Option<&'static str>,
    /// Embedded image data (the PNG, JPEG or other file contents as they are)
    pub images: Vec<Vec<u8>>,
    /// Math formulas in the text of the first page (Markdown), in order. The text itself holds their source
    #[cfg_attr(not(feature = "gui"), allow(dead_code))]
    pub math: Vec<MathSpan>,
}

/// Where a math formula is written in the text. Only the GUI typesets it; everything else
/// (the TUI, searching, `--dump`) works on the source in the text.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(not(feature = "gui"), allow(dead_code))]
pub struct MathSpan {
    /// Index into the page's `blocks`
    pub block: usize,
    /// Row and column when the block is a table
    pub cell: Option<(usize, usize)>,
    /// Bytes of the block's (or cell's) text, with the `$` or `$$` around the formula
    pub range: std::ops::Range<usize>,
    /// Display math (`$$...$$`), set larger and on lines of its own
    pub display: bool,
}

/// Where one image in the document is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImageSlot {
    /// Line where the image starts
    pub line: usize,
    /// Number of lines left free for the image
    pub rows: usize,
    /// Index into `Document::images`
    pub image: usize,
}

/// Lines left free for an image in the text.
pub const IMAGE_ROWS: usize = 16;

/// Text shown when an image cannot be shown.
pub fn image_placeholder() -> &'static str {
    crate::lang::pick("[image]", "[画像]")
}

/// Lines for display. The text of all lines is kept in one string.
///
/// A `String` per line costs about 40 extra bytes a line (24 for the `String` plus allocation overhead),
/// tens of MB for files over a million lines. Line contents are laid out in `text` separated by `\n`,
/// and only the end of each line is kept. A line may itself contain `\n` (lines are split by `ends`).
#[derive(Clone, Default, PartialEq)]
pub struct Lines {
    text: String,
    /// End of each line (in `text`). The next line starts one byte (the `\n` separator) later
    ends: Vec<usize>,
}

impl Lines {
    /// Add one line.
    pub fn push(&mut self, line: &str) {
        if !self.ends.is_empty() {
            self.text.push('\n');
        }
        self.text.push_str(line);
        self.ends.push(self.text.len());
    }

    /// Use an LF-separated string as it is (split into the same lines as `str::lines` if it has no CRLF).
    /// The contents are not copied.
    pub fn from_text(mut text: String) -> Self {
        if text.is_empty() {
            return Lines::default();
        }
        if text.ends_with('\n') {
            text.pop();
        }
        let mut ends: Vec<usize> = text.match_indices('\n').map(|(i, _)| i).collect();
        ends.push(text.len());
        Lines { text, ends }
    }

    pub fn len(&self) -> usize {
        self.ends.len()
    }

    #[allow(dead_code)]
    pub fn is_empty(&self) -> bool {
        self.ends.is_empty()
    }

    /// Line `i`.
    pub fn get(&self, i: usize) -> Option<&str> {
        let end = *self.ends.get(i)?;
        let start = if i == 0 { 0 } else { self.ends[i - 1] + 1 };
        Some(&self.text[start..end])
    }

    pub fn iter(&self) -> impl ExactSizeIterator<Item = &str> + DoubleEndedIterator {
        (0..self.len()).map(|i| &self[i])
    }

    pub fn clear(&mut self) {
        self.text.clear();
        self.ends.clear();
    }

    /// Give back spare allocation after reading.
    pub fn shrink_to_fit(&mut self) {
        self.text.shrink_to_fit();
        self.ends.shrink_to_fit();
    }

    /// Rough amount of memory in use (bytes).
    pub fn heap_bytes(&self) -> usize {
        self.text.capacity() + self.ends.capacity() * std::mem::size_of::<usize>()
    }
}

impl std::ops::Index<usize> for Lines {
    type Output = str;

    fn index(&self, i: usize) -> &str {
        self.get(i)
            .unwrap_or_else(|| panic!("no line {i} ({} lines)", self.len()))
    }
}

impl std::fmt::Debug for Lines {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.iter()).finish()
    }
}

impl<S: AsRef<str>> FromIterator<S> for Lines {
    fn from_iter<I: IntoIterator<Item = S>>(iter: I) -> Self {
        let mut lines = Lines::default();
        for l in iter {
            lines.push(l.as_ref());
        }
        lines
    }
}

impl<S: AsRef<str>> From<Vec<S>> for Lines {
    fn from(v: Vec<S>) -> Self {
        v.iter().collect()
    }
}

impl<S: AsRef<str>> PartialEq<Vec<S>> for Lines {
    fn eq(&self, other: &Vec<S>) -> bool {
        self.len() == other.len() && self.iter().zip(other).all(|(a, b)| a == b.as_ref())
    }
}

/// Result laid out for display.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Rendered {
    pub lines: Lines,
    /// Line number where each page starts
    pub page_starts: Vec<usize>,
    /// Image positions
    pub images: Vec<ImageSlot>,
}

impl Document {
    /// Lay out as text lines for display.
    #[cfg(test)]
    pub fn to_lines(&self) -> Vec<String> {
        self.render().lines.iter().map(str::to_owned).collect()
    }

    /// Lay out as text lines for display, with the start of each page.
    pub fn render(&self) -> Rendered {
        let tab_width = config::get().tab_width;
        let mut lines = Lines::default();
        // Expand tabs, and turn control characters and invisible characters that would disturb the terminal into visible symbols
        let push = |lines: &mut Lines, line: &str| {
            if crate::sanitize::needs(line) {
                lines.push(&width::sanitize(line, tab_width));
            } else {
                lines.push(line);
            }
        };
        let mut page_starts = Vec::new();
        let mut images = Vec::new();
        for (i, page) in self.pages.iter().enumerate() {
            if self.pages.len() > 1 && i > 0 {
                lines.push("");
            }
            page_starts.push(lines.len());
            if self.pages.len() > 1 {
                let title = page
                    .title
                    .clone()
                    .unwrap_or_else(|| format!("Page {}", i + 1));
                let bar = config::get().glyphs().hbar.repeat(2);
                push(&mut lines, &format!("{bar} {title} {bar}"));
            }
            for (j, block) in page.blocks.iter().enumerate() {
                // One blank line between blocks
                if j > 0 {
                    lines.push("");
                }
                match block {
                    Block::Heading(level, text) => {
                        push(
                            &mut lines,
                            &format!("{} {text}", "#".repeat(*level as usize)),
                        );
                    }
                    Block::Paragraph(text) => {
                        for l in text.lines() {
                            push(&mut lines, l);
                        }
                    }
                    Block::Table(rows) => render_table(rows, &mut |l| push(&mut lines, l)),
                    Block::Image(i) => {
                        images.push(ImageSlot {
                            line: lines.len(),
                            rows: IMAGE_ROWS,
                            image: *i,
                        });
                        lines.push(image_placeholder());
                        for _ in 1..IMAGE_ROWS {
                            lines.push("");
                        }
                    }
                }
            }
        }
        lines.shrink_to_fit();
        Rendered {
            lines,
            page_starts,
            images,
        }
    }

    /// Like `render`, but consumes the document. A document with a single paragraph, such as a text file,
    /// becomes the display lines as it is, without copying (so a large file does not use twice the memory).
    pub fn into_rendered(mut self) -> Rendered {
        if let [page] = self.pages.as_mut_slice()
            && let [Block::Paragraph(text)] = page.blocks.as_mut_slice()
            && !text.contains("\r\n")
            && !needs_sanitize(text)
        {
            return Rendered {
                lines: Lines::from_text(std::mem::take(text)),
                page_starts: vec![0],
                images: Vec::new(),
            };
        }
        self.render()
    }
}

/// Whether any line needs rewriting for display.
fn needs_sanitize(text: &str) -> bool {
    let tab_width = config::get().tab_width;
    text.lines()
        .any(|l| crate::sanitize::needs(l) && width::sanitize(l, tab_width) != l)
}

/// Maximum display width of a table column. Longer cells wrap within the column.
const MAX_COLUMN_WIDTH: usize = 40;

/// Width of each table column (display width).
fn column_widths(table: &Table) -> Vec<usize> {
    let mut widths = vec![0; table.columns()];
    for row in table.rows() {
        for (c, cell) in row.iter().enumerate() {
            widths[c] = widths[c].max(width::width(&flatten(cell)).min(MAX_COLUMN_WIDTH));
        }
    }
    widths
}

/// How many lines one table row takes once wrapped.
fn row_height(row: Row<'_>, widths: &[usize]) -> usize {
    row.iter()
        .zip(widths)
        .map(|(cell, &w)| {
            let cell = flatten(cell);
            if width::width(&cell) <= w {
                1
            } else {
                width::wrap(&cell, w).len()
            }
        })
        .max()
        .unwrap_or(1)
        .max(1)
}

/// Whether to draw a separator below table row `i`: below the header, and above and below wrapped rows.
fn rule_below(i: usize, heights: (usize, usize), rows: usize) -> bool {
    i + 1 < rows && (i == 0 || heights.0 > 1 || heights.1 > 1)
}

/// Call `f(row, start line)` with the line (from the top of the table) where each table row starts in the TUI,
/// and return the table's total line count. Used to match GUI line numbers to the TUI.
#[cfg(feature = "gui")]
pub fn table_line_starts(table: &Table, mut f: impl FnMut(usize, usize)) -> usize {
    if table.columns() == 0 {
        return 0;
    }
    let widths = column_widths(table);
    let mut line = 0;
    let mut next = table.rows().next().map(|r| row_height(r, &widths));
    for i in 0..table.len() {
        let h = next.unwrap_or(1);
        next = (i + 1 < table.len()).then(|| row_height(table.row(i + 1), &widths));
        f(i, line);
        line += h;
        if rule_below(i, (h, next.unwrap_or(1)), table.len()) {
            line += 1;
        }
    }
    line
}

/// Build table rows with aligned columns. The first row is the header, with a separator below it.
/// Cells wider than the column wrap within it, with separators above and below the wrapped row.
///
/// Keeping the width of every cell would use a lot of memory for large tables, so widths are counted again
/// when deciding column widths and when building rows.
fn render_table(table: &Table, out: &mut dyn FnMut(&str)) {
    if table.columns() == 0 {
        return;
    }
    let widths = column_widths(table);
    let g = config::get().glyphs();
    let sep_col = format!(" {} ", g.vbar);
    let rule = {
        let sep: Vec<String> = widths.iter().map(|&w| g.hbar.repeat(w)).collect();
        sep.join(&format!("{}{}{}", g.hbar, g.cross, g.hbar))
    };
    let mut line = String::new();
    let mut next = table.rows().next().map(|r| row_height(r, &widths));
    for (i, row) in table.rows().enumerate() {
        let h = next.unwrap_or(1);
        next = (i + 1 < table.len()).then(|| row_height(table.row(i + 1), &widths));
        let cells: Vec<Cow<'_, str>> = widths
            .iter()
            .enumerate()
            .map(|(c, _)| row.get(c).map(flatten).unwrap_or_default())
            .collect();
        let wrapped: Vec<Vec<&str>> = if h == 1 {
            cells.iter().map(|c| vec![c.as_ref()]).collect()
        } else {
            cells
                .iter()
                .zip(&widths)
                .map(|(c, &w)| width::wrap(c, w))
                .collect()
        };
        for k in 0..h {
            line.clear();
            for (c, &w) in widths.iter().enumerate() {
                if c > 0 {
                    line.push_str(&sep_col);
                }
                let text = wrapped[c].get(k).copied().unwrap_or("");
                let cw = width::width(text);
                line.push_str(&width::pad_measured(text, cw, w, g.ellipsis));
            }
            out(line.trim_end());
        }
        if rule_below(i, (h, next.unwrap_or(1)), table.len()) {
            out(&rule);
        }
    }
}

/// Turn line breaks and tabs inside a cell into spaces.
fn flatten(s: &str) -> Cow<'_, str> {
    let trimmed = s.trim();
    if !crate::sanitize::needs(trimmed) {
        return Cow::Borrowed(trimmed);
    }
    Cow::Owned(width::flatten(trimmed))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table_lines(table: &Table) -> Vec<String> {
        let mut out = Vec::new();
        render_table(table, &mut |l| out.push(l.to_owned()));
        out
    }

    #[test]
    fn lines_split_like_str_lines() {
        for text in ["", "a", "a\n", "a\n\nb", "\n", "a\n\n", "あ\nい"] {
            let lines = Lines::from_text(text.to_owned());
            let expected: Vec<&str> = text.lines().collect();
            assert_eq!(lines, expected, "{text:?}");
            let pushed: Lines = expected.iter().collect();
            assert_eq!(pushed, expected, "{text:?}");
            assert_eq!(lines.iter().rev().count(), expected.len());
        }
    }

    #[test]
    fn single_paragraph_is_kept_as_is_unless_it_needs_sanitizing() {
        let doc = |text: &str| Document {
            pages: vec![Page {
                title: None,
                blocks: vec![Block::Paragraph(text.into())],
            }],
            encoding: None,
            images: Vec::new(),
            math: Vec::new(),
        };
        for text in [
            "一行目\n二行目\n",
            "tab\there\nok",
            "esc\u{1b}[31m\n",
            "👍🏽 ❤\u{fe0f}",
            "あ\r\nい\r\n",
        ] {
            let d = doc(text);
            assert_eq!(d.clone().into_rendered(), d.render(), "{text:?}");
        }
    }

    #[test]
    fn single_page_has_no_separator() {
        let doc = Document {
            pages: vec![Page {
                title: None,
                blocks: vec![
                    Block::Heading(1, "題名".into()),
                    Block::Paragraph("一行目\n二行目".into()),
                ],
            }],
            encoding: None,
            images: Vec::new(),
            math: Vec::new(),
        };
        assert_eq!(doc.to_lines(), vec!["# 題名", "", "一行目", "二行目"]);
    }

    #[test]
    fn multi_page_shows_titles() {
        let doc = Document {
            pages: vec![
                Page {
                    title: Some("Sheet1".into()),
                    blocks: vec![Block::Table(vec![vec!["a".into(), "b".into()]].into())],
                },
                Page::default(),
            ],
            encoding: None,
            images: Vec::new(),
            math: Vec::new(),
        };
        assert_eq!(
            doc.to_lines(),
            vec!["── Sheet1 ──", "a │ b", "", "── Page 2 ──"]
        );
        assert_eq!(doc.render().page_starts, vec![0, 3]);
    }

    #[test]
    fn table_columns_are_aligned_by_display_width() {
        let rows = Table::from(vec![
            vec!["名前".into(), "年齢".into()],
            vec!["Alice".into(), "30".into()],
            vec!["山田\n太郎".into()],
        ]);
        assert_eq!(
            table_lines(&rows),
            vec![
                "名前      │ 年齢",
                "──────────┼─────",
                "Alice     │ 30",
                "山田 太郎 │",
            ]
        );
    }

    #[test]
    fn table_keeps_rows_of_different_lengths() {
        let mut t = Table::default();
        t.push_row(["a", "", "c"]);
        t.push_row(Vec::<String>::new());
        t.push_row(["ｄ"]);
        assert_eq!(t.len(), 3);
        assert_eq!(t.columns(), 3);
        assert_eq!(t.row(0).iter().collect::<Vec<_>>(), vec!["a", "", "c"]);
        assert_eq!(t.row(1).len(), 0);
        assert_eq!(t.row(1).get(0), None);
        assert_eq!(t.row(2).get(0), Some("ｄ"));
        assert_eq!(t.row(2).get(1), None);
    }

    #[test]
    fn long_cells_wrap_inside_the_column() {
        let long = "あ".repeat(30);
        let lines = table_lines(&vec![vec![long.clone(), "x".into()]].into());
        assert_eq!(lines.len(), 2);
        assert_eq!(width::width(&lines[0]), MAX_COLUMN_WIDTH + 4);
        assert!(!lines.concat().contains("…"));
        assert_eq!(lines.concat().matches('あ').count(), 30);
        assert!(lines[1].starts_with(&"あ".repeat(10)));
    }

    #[test]
    fn wrapped_rows_are_ruled_off() {
        let long = "word ".repeat(12);
        let t: Table = vec![
            vec!["h1".into(), "h2".into()],
            vec!["a".into(), "b".into()],
            vec!["c".into(), long],
            vec!["d".into(), "e".into()],
            vec!["f".into(), "g".into()],
        ]
        .into();
        let lines = table_lines(&t);
        let rule = |l: &str| !l.contains(|c: char| c.is_alphanumeric());
        let rules: Vec<bool> = lines.iter().map(|l| rule(l)).collect();
        // h / line / a / line / c x2 / line / d / f
        assert_eq!(
            rules,
            [false, true, false, true, false, false, true, false, false]
        );
        assert!(lines.iter().all(|l| !l.contains('…')));
    }

    #[cfg(feature = "gui")]
    #[test]
    fn line_starts_match_rendered_rows() {
        let long = "長いセルの中身です。".repeat(6);
        let t: Table = vec![
            vec!["h".into(), "h2".into()],
            vec![long.clone(), "x".into()],
            vec!["y".into(), "z".into()],
        ]
        .into();
        let lines = table_lines(&t);
        let mut starts = Vec::new();
        let total = table_line_starts(&t, |r, l| starts.push((r, l)));
        assert_eq!(total, lines.len());
        for (r, l) in starts {
            assert!(lines[l].starts_with(t.row(r).get(0).unwrap().chars().next().unwrap()));
        }
    }
}
