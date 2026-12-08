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
    pub rows: Vec<Vec<String>>,
    pub widths: Vec<usize>,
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

    fn push_table(&mut self, rows: &[Vec<String>], line: &mut usize) {
        let cols = rows.iter().map(Vec::len).max().unwrap_or(0);
        if cols == 0 {
            return;
        }
        let rows: Vec<Vec<String>> = rows
            .iter()
            .map(|r| r.iter().map(|c| flatten(c)).collect())
            .collect();
        let widths = (0..cols)
            .map(|c| {
                rows.iter()
                    .filter_map(|r| r.get(c))
                    .map(|s| width::width(s))
                    .max()
                    .unwrap_or(0)
                    .clamp(1, MAX_COLUMN_WIDTH)
            })
            .collect();
        let table = self.tables.len();
        for row in 0..rows.len() {
            self.items.push(Item {
                kind: Kind::Row { table, row },
                line: *line,
            });
            *line += 1;
            // TUI では見出し行の下に区切り線が1行入る
            if row == 0 && rows.len() > 1 {
                *line += 1;
            }
        }
        self.tables.push(Table { rows, widths });
    }

    /// 項目の検索用の文字列。
    pub fn text_of<'a>(&'a self, item: &'a Item) -> Option<std::borrow::Cow<'a, str>> {
        use std::borrow::Cow;
        match &item.kind {
            Kind::PageTitle(s) | Kind::Heading(_, s) | Kind::Text(s) => Some(Cow::Borrowed(s)),
            Kind::Row { table, row } => Some(Cow::Owned(self.tables[*table].rows[*row].join(" "))),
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

/// タブを展開し、制御文字を空白にする。
fn clean(s: &str, tab_width: usize) -> String {
    if s.chars().any(char::is_control) {
        width::sanitize(s, tab_width)
    } else {
        s.to_owned()
    }
}

/// セル内の改行やタブを空白にする。
fn flatten(s: &str) -> String {
    let t = s.trim();
    if t.chars().any(char::is_control) {
        t.chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect::<String>()
            .trim()
            .to_owned()
    } else {
        t.to_owned()
    }
}

fn decode(raw: &[u8]) -> Option<Picture> {
    let img = image::load_from_memory(raw).ok()?;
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
                        Block::Table(vec![
                            vec!["名前".into(), "年齢".into()],
                            vec!["Alice".into(), "30".into()],
                        ]),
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
                assert_eq!(rendered.lines[item.line], expected, "{item:?}");
            }
        }
        // 2ページ目の「後」は画像の分の行の後にある
        let last = view.items.last().unwrap();
        assert_eq!(rendered.lines[last.line], "後");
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
