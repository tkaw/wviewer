//! Document layout for the GUI.
//!
//! The document is split into one item per line, and only items visible on screen are drawn.
//! Each item carries its line number in the TUI display (`Document::render`), so cross-file search results can jump to it.

use std::sync::Arc;

use crate::config;
use crate::document::{Block, Document, IMAGE_ROWS};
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
fn row_lines(row: crate::document::Row<'_>, widths: &[usize]) -> usize {
    row.iter()
        .zip(widths)
        .map(|(cell, &w)| {
            if width::width(cell) <= w {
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
}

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
                match block {
                    Block::Heading(level, text) => {
                        v.push(Kind::Heading(*level, clean(text, tab_width)), &mut line);
                    }
                    Block::Paragraph(text) => {
                        for l in text.lines() {
                            let l = clean(l, tab_width);
                            v.max_width = v.max_width.max(width::width(&l));
                            v.push(Kind::Text(l), &mut line);
                        }
                    }
                    Block::Table(rows) => v.push_table(rows, &mut line),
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
        v
    }

    fn push(&mut self, kind: Kind, line: &mut usize) {
        self.items.push(Item { kind, line: *line });
        *line += 1;
    }

    fn push_table(&mut self, table: &crate::document::Table, line: &mut usize) {
        let cols = table.columns();
        if cols == 0 {
            return;
        }
        let mut rows = crate::document::Table::default();
        let mut widths = vec![1; cols];
        for row in table.rows() {
            rows.push_row(row.iter().map(flatten));
        }
        rows.shrink_to_fit();
        let mut long = false;
        for row in rows.rows() {
            for (c, cell) in row.iter().enumerate() {
                let w = width::width(cell);
                long |= w > MAX_COLUMN_WIDTH;
                widths[c] = widths[c].max(w.min(MAX_COLUMN_WIDTH));
            }
        }
        // Cells wider than the column wrap. Line counts are kept only for rows that wrap
        let mut tall = Vec::new();
        if long {
            for (r, row) in rows.rows().enumerate() {
                let h = row_lines(row, &widths);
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
        self.tables.push(Table { rows, widths, tall });
    }

    /// Text of an item, for searching.
    pub fn text_of<'a>(&'a self, item: &'a Item) -> Option<std::borrow::Cow<'a, str>> {
        use std::borrow::Cow;
        match &item.kind {
            Kind::PageTitle(s) | Kind::Heading(_, s) | Kind::Text(s) => Some(Cow::Borrowed(s)),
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
}
