//! Document layout for the GUI.
//!
//! The document is split into one item per line, and only items visible on screen are drawn.
//! Each item carries its line number in the TUI display (`Document::render`), so cross-file search results can jump to it.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use super::math::{Formula, Placed, Typesetter};
use crate::config;
use crate::document::{Block, Document, IMAGE_ROWS, MathSpan};
use crate::width;

/// Kinds of item shown.
#[derive(Debug, Clone, PartialEq)]
pub enum Kind {
    /// Page, sheet or slide heading
    PageTitle(String),
    /// Heading (level 1-6)
    Heading(u8, String),
    /// One body line
    Text(String),
    /// Space between blocks
    Gap,
    /// One table row (index into `View::tables` and row number)
    Row { table: usize, row: usize },
    /// Image (index into `View::pictures`)
    Image(usize),
    /// Display math on lines of its own (its source, which may take several lines)
    Math(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub kind: Kind,
    /// Line number in the TUI display
    pub line: usize,
}

/// A table. Column widths are display widths (1 for half-width, 2 for full-width).
#[derive(Debug, Clone, PartialEq)]
pub struct Table {
    /// Cells with line breaks and tabs turned into spaces
    pub rows: crate::document::Table,
    pub widths: Vec<usize>,
    /// Rows that wrap past the column width, and their line counts (in row order)
    pub tall: Vec<(u32, u32)>,
    /// Formulas in cells, by row and column
    pub math: HashMap<(usize, usize), Vec<Placed>>,
}

impl Table {
    /// How many lines row `row` takes once wrapped.
    pub fn lines_of(&self, row: usize) -> usize {
        self.tall
            .binary_search_by_key(&(row as u32), |&(r, _)| r)
            .map_or(1, |i| self.tall[i].1 as usize)
    }

    /// Lines of the cell in column `c` of row `row`, wrapped at the column width.
    pub fn cell_lines(&self, row: usize, c: usize) -> Vec<&str> {
        let cell = self.rows.row(row).get(c).unwrap_or("");
        if self.lines_of(row) == 1 {
            vec![cell]
        } else {
            width::wrap(cell, self.widths[c])
        }
    }
}

/// How many lines one table row takes when wrapped at the column widths.
/// Cells with formulas (`is_math`) do not wrap.
fn row_lines(
    row: crate::document::Row<'_>,
    widths: &[usize],
    is_math: impl Fn(usize) -> bool,
) -> usize {
    row.iter()
        .zip(widths)
        .enumerate()
        .map(|(c, (cell, &w))| {
            if width::width(cell) <= w || is_math(c) {
                1
            } else {
                width::wrap(cell, w).len()
            }
        })
        .max()
        .unwrap_or(1)
}

/// A decoded image.
#[derive(Clone)]
pub struct Picture {
    pub size: [usize; 2],
    pub rgba: Arc<Vec<u8>>,
}

/// A document split up for display.
#[derive(Clone, Default)]
pub struct View {
    pub items: Vec<Item>,
    pub tables: Vec<Table>,
    /// None for images that could not be read
    pub pictures: Vec<Option<Picture>>,
    /// Item where each page starts
    pub page_items: Vec<usize>,
    /// Maximum display width of body lines (used as the width when not wrapping)
    pub max_width: usize,
    pub encoding: Option<&'static str>,
    /// Formulas ready to draw
    pub formulas: Vec<Formula>,
    /// Formulas in body lines, headings and `Kind::Math`, by item
    pub math: HashMap<usize, Vec<Placed>>,
}

/// Maximum display width of a table column with a formula in it (such cells do not wrap).
const MAX_MATH_COLUMN_WIDTH: usize = 100;
/// Maximum display width of a table column.
const MAX_COLUMN_WIDTH: usize = 50;
/// Largest image size to decode (pixels).
const MAX_PICTURE: u32 = 2048;

impl View {
    /// Split a document into items. If `decode_images` is false, images are not read (for partial results).
    pub fn build(doc: &Document, decode_images: bool) -> View {
        let mut v = View {
            encoding: doc.encoding,
            ..View::default()
        };
        let tab_width = config::get().tab_width;
        let mut line = 0;
        let multi = doc.pages.len() > 1;
        let mut typesetter = Typesetter::new();
        let mut math = doc.math.as_slice();
        for (i, page) in doc.pages.iter().enumerate() {
            if multi && i > 0 {
                v.push(Kind::Gap, &mut line);
            }
            v.page_items.push(v.items.len());
            if multi {
                let title = page
                    .title
                    .clone()
                    .unwrap_or_else(|| format!("Page {}", i + 1));
                v.push(Kind::PageTitle(title), &mut line);
            }
            for (j, block) in page.blocks.iter().enumerate() {
                if j > 0 {
                    v.push(Kind::Gap, &mut line);
                }
                // Formulas of this block (they come in the order of the text, all on the first page)
                let mine = if i == 0 {
                    math.partition_point(|m| m.block <= j)
                } else {
                    0
                };
                let (spans, rest) = math.split_at(mine);
                math = rest;
                match block {
                    Block::Heading(level, text) => {
                        let clean = |s: &str| clean(s, tab_width);
                        let (text, placed) =
                            place(text, 0..text.len(), spans, &mut typesetter, &clean);
                        v.push_math(placed);
                        v.push(Kind::Heading(*level, text), &mut line);
                    }
                    Block::Paragraph(text) if spans.is_empty() => {
                        for l in text.lines() {
                            let l = clean(l, tab_width);
                            v.max_width = v.max_width.max(width::width(&l));
                            v.push(Kind::Text(l), &mut line);
                        }
                    }
                    Block::Paragraph(text) => {
                        v.push_math_paragraph(text, spans, &mut typesetter, tab_width, &mut line);
                    }
                    Block::Table(rows) => v.push_table(rows, spans, &mut typesetter, &mut line),
                    Block::Image(index) => {
                        v.items.push(Item {
                            kind: Kind::Image(*index),
                            line,
                        });
                        line += IMAGE_ROWS;
                    }
                }
            }
        }
        if decode_images {
            v.pictures = doc.images.iter().map(|raw| decode(raw)).collect();
        }
        v.formulas = typesetter.formulas;
        v
    }

    /// Note the formulas of the item pushed next.
    fn push_math(&mut self, placed: Vec<Placed>) {
        if !placed.is_empty() {
            self.math.insert(self.items.len(), placed);
        }
    }

    /// Lines of a paragraph with formulas. Display math becomes one item even if its source takes several lines.
    fn push_math_paragraph(
        &mut self,
        text: &str,
        spans: &[MathSpan],
        typesetter: &mut Typesetter,
        tab_width: usize,
        line: &mut usize,
    ) {
        let clean = |s: &str| clean(s, tab_width);
        let mut start = 0;
        while start < text.len() {
            let line_end = |from: usize| text[from..].find('\n').map_or(text.len(), |n| from + n);
            let alone = spans.iter().find(|m| {
                m.display && m.range.start == start && line_end(m.range.end) == m.range.end
            });
            if let Some(m) = alone
                && let Some(formula) = typesetter.add(&text[m.range.clone()], true)
            {
                let source = &text[m.range.clone()];
                let units = math_width(&typesetter.formulas[formula]);
                self.max_width = self.max_width.max(units);
                self.push_math(vec![Placed {
                    range: 0..source.len(),
                    formula,
                }]);
                self.push(Kind::Math(source.to_owned()), line);
                *line += source.matches('\n').count();
                start = m.range.end + 1;
                continue;
            }
            let end = line_end(start);
            let (l, placed) = place(text, start..end, spans, typesetter, &clean);
            let units = line_width(&l, &placed, &typesetter.formulas);
            self.max_width = self.max_width.max(units);
            self.push_math(placed);
            self.push(Kind::Text(l), line);
            start = end + 1;
        }
    }

    fn push(&mut self, kind: Kind, line: &mut usize) {
        self.items.push(Item { kind, line: *line });
        *line += 1;
    }

    fn push_table(
        &mut self,
        table: &crate::document::Table,
        spans: &[MathSpan],
        typesetter: &mut Typesetter,
        line: &mut usize,
    ) {
        let cols = table.columns();
        if cols == 0 {
            return;
        }
        let mut rows = crate::document::Table::default();
        let mut widths = vec![1; cols];
        let mut math = HashMap::new();
        if spans.is_empty() {
            for row in table.rows() {
                rows.push_row(row.iter().map(flatten));
            }
        } else {
            // Few rows: tables with formulas come only from Markdown
            for (r, row) in table.rows().enumerate() {
                let from = spans.partition_point(|m| m.cell < Some((r, 0)));
                let to = spans.partition_point(|m| m.cell < Some((r + 1, 0)));
                let cells: Vec<String> = row
                    .iter()
                    .enumerate()
                    .map(|(c, cell)| {
                        let here: Vec<MathSpan> = spans[from..to]
                            .iter()
                            .filter(|m| m.cell == Some((r, c)))
                            .cloned()
                            .collect();
                        let (text, placed) =
                            place(cell, 0..cell.len(), &here, typesetter, &|s| clean(s, 1));
                        let units = line_width(&text, &placed, &typesetter.formulas);
                        if placed.is_empty() || units > MAX_MATH_COLUMN_WIDTH {
                            return flatten(cell);
                        }
                        widths[c] = widths[c].max(units);
                        math.insert((r, c), placed);
                        text
                    })
                    .collect();
                rows.push_row(cells);
            }
        }
        rows.shrink_to_fit();
        let mut long = false;
        for (r, row) in rows.rows().enumerate() {
            for (c, cell) in row.iter().enumerate() {
                if !math.is_empty() && math.contains_key(&(r, c)) {
                    continue;
                }
                let w = width::width(cell);
                long |= w > MAX_COLUMN_WIDTH;
                widths[c] = widths[c].max(w.min(MAX_COLUMN_WIDTH));
            }
        }
        // Cells wider than the column wrap. Line counts are kept only for rows that wrap
        let mut tall = Vec::new();
        if long {
            for (r, row) in rows.rows().enumerate() {
                let h = row_lines(row, &widths, |c| math.contains_key(&(r, c)));
                if h > 1 {
                    tall.push((r as u32, h as u32));
                }
            }
        }
        let table_index = self.tables.len();
        // Line numbers follow the TUI display (including wrapped lines and separator lines)
        let base = *line;
        *line += crate::document::table_line_starts(table, |row, offset| {
            self.items.push(Item {
                kind: Kind::Row {
                    table: table_index,
                    row,
                },
                line: base + offset,
            });
        });
        self.tables.push(Table {
            rows,
            widths,
            tall,
            math,
        });
    }

    /// Text of an item, for searching.
    pub fn text_of<'a>(&'a self, item: &'a Item) -> Option<std::borrow::Cow<'a, str>> {
        use std::borrow::Cow;
        match &item.kind {
            Kind::PageTitle(s) | Kind::Heading(_, s) | Kind::Text(s) | Kind::Math(s) => {
                Some(Cow::Borrowed(s))
            }
            Kind::Row { table, row } => {
                Some(Cow::Owned(self.tables[*table].rows.row(*row).join(" ")))
            }
            Kind::Gap | Kind::Image(_) => None,
        }
    }

    /// Collect items containing `query`, ignoring case.
    pub fn find(&self, query: &str) -> Vec<usize> {
        if query.is_empty() {
            return Vec::new();
        }
        let q = query.to_lowercase();
        let ascii = q.is_ascii();
        self.items
            .iter()
            .enumerate()
            .filter(|(_, item)| {
                self.text_of(item).is_some_and(|t| {
                    if ascii {
                        crate::grep::contains_ascii_ignore_case(&t, &q)
                    } else {
                        t.to_lowercase().contains(&q)
                    }
                })
            })
            .map(|(i, _)| i)
            .collect()
    }

    /// Item at line `line` of the TUI display.
    pub fn item_at_line(&self, line: usize) -> usize {
        self.items
            .partition_point(|item| item.line <= line)
            .saturating_sub(1)
    }

    /// Page of item `item` (from 0).
    pub fn page_of(&self, item: usize) -> usize {
        self.page_items
            .partition_point(|&p| p <= item)
            .saturating_sub(1)
    }
}

/// Take `range` of `text` with the formulas in it. The text around them is made ready to show with `clean`,
/// and formulas that cannot be typeset become ordinary text.
fn place(
    text: &str,
    range: Range<usize>,
    spans: &[MathSpan],
    typesetter: &mut Typesetter,
    clean: &dyn Fn(&str) -> String,
) -> (String, Vec<Placed>) {
    let mut out = String::new();
    let mut placed = Vec::new();
    let mut at = range.start;
    for m in spans {
        if m.range.start < at || m.range.end > range.end {
            continue;
        }
        let Some(formula) = typesetter.add(&text[m.range.clone()], m.display) else {
            continue;
        };
        out.push_str(&clean(&text[at..m.range.start]));
        let start = out.len();
        out.push_str(&clean(&text[m.range.clone()]));
        placed.push(Placed {
            range: start..out.len(),
            formula,
        });
        at = m.range.end;
    }
    out.push_str(&clean(&text[at..range.end]));
    (out, placed)
}

/// Display width a formula takes (1 for a half-width character, which is about half an em wide).
fn math_width(formula: &Formula) -> usize {
    (formula.width * 2.4).ceil() as usize + 1
}

/// Display width of a line with formulas.
fn line_width(line: &str, placed: &[Placed], formulas: &[Formula]) -> usize {
    let source: usize = placed
        .iter()
        .map(|p| width::width(&line[p.range.clone()]))
        .sum();
    let math: usize = placed
        .iter()
        .map(|p| math_width(&formulas[p.formula]))
        .sum();
    width::width(line) - source + math
}

/// Expand tabs and turn control characters and invisible characters into visible symbols.
fn clean(s: &str, tab_width: usize) -> String {
    if crate::sanitize::needs(s) {
        width::sanitize(s, tab_width)
    } else {
        s.to_owned()
    }
}

/// Turn line breaks and tabs inside a cell into spaces.
fn flatten(s: &str) -> String {
    width::flatten(s)
}

fn decode(raw: &[u8]) -> Option<Picture> {
    let img = crate::images::decode(raw)?;
    let img = if img.width() > MAX_PICTURE || img.height() > MAX_PICTURE {
        img.thumbnail(MAX_PICTURE, MAX_PICTURE)
    } else {
        img
    };
    let rgba = img.to_rgba8();
    Some(Picture {
        size: [rgba.width() as usize, rgba.height() as usize],
        rgba: Arc::new(rgba.into_raw()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::Page;

    fn sample() -> Document {
        Document {
            pages: vec![
                Page {
                    title: Some("Sheet1".into()),
                    blocks: vec![
                        Block::Heading(1, "題名".into()),
                        Block::Table(
                            vec![
                                vec!["名前".into(), "年齢".into()],
                                vec!["Alice".into(), "30".into()],
                            ]
                            .into(),
                        ),
                        Block::Paragraph("一行目\n二行目\tタブ".into()),
                    ],
                },
                Page {
                    title: None,
                    blocks: vec![Block::Image(0), Block::Paragraph("後".into())],
                },
            ],
            encoding: None,
            images: vec![b"broken".to_vec()],
            math: Vec::new(),
        }
    }

    #[test]
    fn line_numbers_match_the_tui_rendering() {
        let doc = sample();
        let rendered = doc.render();
        let view = View::build(&doc, true);
        for item in &view.items {
            let expected = match &item.kind {
                Kind::Gap => Some(String::new()),
                Kind::Heading(_, s) => Some(format!("# {s}")),
                Kind::Text(s) => Some(s.clone()),
                Kind::Math(_) => None,
                Kind::PageTitle(_) | Kind::Row { .. } | Kind::Image(_) => None,
            };
            if let Some(expected) = expected {
                assert_eq!(&rendered.lines[item.line], expected, "{item:?}");
            }
        }
        // "後" on page 2 comes after the lines taken by the image
        let last = view.items.last().unwrap();
        assert_eq!(&rendered.lines[last.line], "後");
        assert_eq!(view.page_items.len(), 2);
        assert_eq!(view.page_of(view.items.len() - 1), 1);
        assert!(view.pictures[0].is_none());
        // Items can be looked up by line number (a separator line maps to the header row just before it)
        for (i, item) in view.items.iter().enumerate() {
            if !matches!(item.kind, Kind::Gap) {
                assert_eq!(view.item_at_line(item.line), i);
            }
        }
    }

    #[test]
    fn find_is_case_insensitive_and_covers_tables() {
        let view = View::build(&sample(), false);
        let hits = view.find("alice");
        assert_eq!(hits.len(), 1);
        assert!(matches!(view.items[hits[0]].kind, Kind::Row { row: 1, .. }));
        assert_eq!(view.find("行目").len(), 2);
        assert!(view.find("").is_empty());
    }

    #[test]
    fn formulas_are_placed_and_line_numbers_still_match() {
        let doc = crate::loader::markdown::parse(
            "# 式 $x$\n\n前 $a$ と $\\oops$ と $b$\n$$\nc\n= d\n$$\n後\n\n$$\n\\oops\n$$\n\n\
             | 名 | 式 |\n|---|---|\n| p | $O(n)$ |\n\n> $$e$$\n\n終\n",
        );
        let lines = doc.render().lines;
        let view = View::build(&doc, true);
        // Every item is at the line of the text that holds it
        for item in &view.items {
            let first = match &item.kind {
                Kind::Text(s) => s.clone(),
                Kind::Heading(_, s) => format!("# {s}"),
                Kind::Math(s) => s.lines().next().unwrap().to_owned(),
                _ => continue,
            };
            assert_eq!(&lines[item.line], first);
        }
        assert_eq!(&lines[view.items.last().unwrap().line], "終");
        // The formulas, by what is written in each item
        let mut placed: Vec<(usize, Vec<&str>)> = view
            .math
            .iter()
            .map(|(&i, p)| {
                let text = view.text_of(&view.items[i]).unwrap().into_owned();
                let sources = p.iter().map(|p| {
                    let source = &view.formulas[p.formula].source;
                    assert_eq!(&text[p.range.clone()], source);
                    source.as_str()
                });
                (i, sources.collect())
            })
            .collect();
        placed.sort();
        let sources: Vec<_> = placed.into_iter().map(|(_, s)| s).collect();
        assert_eq!(
            sources,
            [
                vec!["$x$"],
                vec!["$a$", "$b$"],
                vec!["$$\nc\n= d\n$$"],
                vec!["$$e$$"]
            ]
        );
        assert_eq!(view.tables[0].math.len(), 1);
        assert!(view.tables[0].math.contains_key(&(1, 1)));
        // Searching looks at the source
        assert_eq!(view.find("= d").len(), 1);
        assert_eq!(view.find("oops").len(), 2);
        assert_eq!(view.find("o(n)").len(), 1);
    }
}
