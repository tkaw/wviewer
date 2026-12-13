//! GUI で表示するための文書の並び。
//!
//! 文書を「1行ずつの項目」に分けておき、画面に見えている項目だけを描く。
//! 項目には TUI の表示（`Document::render`）での行番号を持たせ、横断検索の結果から飛べるようにする。

use std::sync::Arc;

use crate::config;
use crate::document::{Block, Document, IMAGE_ROWS};
use crate::width;

/// 表示する項目の種類。
#[derive(Debug, Clone, PartialEq)]
pub enum Kind {
    /// ページ・シート・スライドの見出し
    PageTitle(String),
    /// 見出し（レベル1〜6）
    Heading(u8, String),
    /// 本文の1行
    Text(String),
    /// ブロックの間の空き
    Gap,
    /// 表の1行（`View::tables` の添字と行番号）
    Row { table: usize, row: usize },
    /// 画像（`View::pictures` の添字）
    Image(usize),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub kind: Kind,
    /// TUI の表示での行番号
    pub line: usize,
}

/// 表。列幅は表示幅（半角1・全角2）で持つ。
#[derive(Debug, Clone, PartialEq)]
pub struct Table {
    /// 改行やタブを空白にしたセル
    pub rows: crate::document::Table,
    pub widths: Vec<usize>,
    /// 列幅を超えて折り返す行と、その行数（行の順）
    pub tall: Vec<(u32, u32)>,
}

impl Table {
    /// 行 `row` が折り返して何行になるか。
    pub fn lines_of(&self, row: usize) -> usize {
        self.tall
            .binary_search_by_key(&(row as u32), |&(r, _)| r)
            .map_or(1, |i| self.tall[i].1 as usize)
    }

    /// 行 `row` の `c` 列目のセルを列幅で折り返した行。
    pub fn cell_lines(&self, row: usize, c: usize) -> Vec<&str> {
        let cell = self.rows.row(row).get(c).unwrap_or("");
        if self.lines_of(row) == 1 {
            vec![cell]
        } else {
            width::wrap(cell, self.widths[c])
        }
    }
}

/// 表の1行が列幅で折り返して何行になるか。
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

/// デコード済みの画像。
#[derive(Clone)]
pub struct Picture {
    pub size: [usize; 2],
    pub rgba: Arc<Vec<u8>>,
}

/// 表示用に分けた文書。
#[derive(Clone, Default)]
pub struct View {
    pub items: Vec<Item>,
    pub tables: Vec<Table>,
    /// 読めなかった画像は None
    pub pictures: Vec<Option<Picture>>,
    /// 各ページが始まる項目
    pub page_items: Vec<usize>,
    /// 本文の行の最大表示幅（折り返さない時の横幅に使う）
    pub max_width: usize,
    pub encoding: Option<&'static str>,
}

/// 表の1列の最大表示幅。
const MAX_COLUMN_WIDTH: usize = 50;
/// 画像をデコードする最大の大きさ（ピクセル）。
const MAX_PICTURE: u32 = 2048;

impl View {
    /// 文書を項目に分ける。`decode_images` が false なら画像は読まない（途中経過用）。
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
        // 列幅を超えるセルは折り返す。折り返す行だけ行数を持っておく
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
        // 行番号は TUI の表示（折り返しや区切り線の行を含む）に合わせる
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

    /// 項目の検索用の文字列。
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

    /// 大文字小文字を区別せずに `query` を含む項目を集める。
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

    /// TUI の表示での行番号 `line` に当たる項目。
    pub fn item_at_line(&self, line: usize) -> usize {
        self.items
            .partition_point(|item| item.line <= line)
            .saturating_sub(1)
    }

    /// 項目 `item` が何ページ目か（0始まり）。
    pub fn page_of(&self, item: usize) -> usize {
        self.page_items
            .partition_point(|&p| p <= item)
            .saturating_sub(1)
    }
}

/// タブを展開し、制御文字や見えない文字を目に見える記号にする。
fn clean(s: &str, tab_width: usize) -> String {
    if crate::sanitize::needs(s) {
        width::sanitize(s, tab_width)
    } else {
        s.to_owned()
    }
}

/// セル内の改行やタブを空白にする。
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
        // 2ページ目の「後」は画像の分の行の後にある
        let last = view.items.last().unwrap();
        assert_eq!(&rendered.lines[last.line], "後");
        assert_eq!(view.page_items.len(), 2);
        assert_eq!(view.page_of(view.items.len() - 1), 1);
        assert!(view.pictures[0].is_none());
        // 行番号から項目を引ける（区切り線の行は直前の見出し行に当たる）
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
