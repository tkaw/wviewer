//! 全形式共通のドキュメントモデル。
//!
//! 各形式のローダーはファイルをこのモデルに変換し、ビューアはこのモデルだけを表示する。

use std::borrow::Cow;

use crate::config;
use crate::width;

/// ドキュメントを構成する要素。
#[derive(Debug, Clone, PartialEq)]
pub enum Block {
    /// 見出し（レベル1〜6）
    Heading(u8, String),
    /// 段落
    Paragraph(String),
    /// 表（行の配列、各行はセルの配列）
    Table(Vec<Vec<String>>),
    /// 画像（`Document::images` の添字）
    Image(usize),
}

/// ページ、シート、スライドなどの区切り。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Page {
    pub title: Option<String>,
    pub blocks: Vec<Block>,
}

/// 読み込んだドキュメント。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Document {
    pub pages: Vec<Page>,
    /// テキスト系の形式で判定した文字コード名
    pub encoding: Option<&'static str>,
    /// 埋め込み画像のデータ（PNG や JPEG などのファイルの中身そのまま）
    pub images: Vec<Vec<u8>>,
}

/// 文書内の画像1つ分の表示位置。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImageSlot {
    /// 画像を描き始める行
    pub line: usize,
    /// 画像のために空けた行数
    pub rows: usize,
    /// `Document::images` の添字
    pub image: usize,
}

/// 文中の画像のために空ける行数。
pub const IMAGE_ROWS: usize = 16;

/// 画像を表示できないときに出す文字。
pub const IMAGE_PLACEHOLDER: &str = "[画像]";

/// 表示用に展開した結果。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Rendered {
    pub lines: Vec<String>,
    /// 各ページが始まる行番号
    pub page_starts: Vec<usize>,
    /// 画像の位置
    pub images: Vec<ImageSlot>,
}

impl Document {
    /// 表示用のテキスト行に展開する。
    #[cfg(test)]
    pub fn to_lines(&self) -> Vec<String> {
        self.render().lines
    }

    /// 表示用のテキスト行とページの開始位置に展開する。
    pub fn render(&self) -> Rendered {
        let mut lines = Vec::new();
        let mut page_starts = Vec::new();
        let mut images = Vec::new();
        for (i, page) in self.pages.iter().enumerate() {
            if self.pages.len() > 1 && i > 0 {
                lines.push(String::new());
            }
            page_starts.push(lines.len());
            if self.pages.len() > 1 {
                let title = page
                    .title
                    .clone()
                    .unwrap_or_else(|| format!("Page {}", i + 1));
                let bar = config::get().glyphs().hbar.repeat(2);
                lines.push(format!("{bar} {title} {bar}"));
            }
            for (j, block) in page.blocks.iter().enumerate() {
                // ブロックの間は1行空ける
                if j > 0 {
                    lines.push(String::new());
                }
                match block {
                    Block::Heading(level, text) => {
                        lines.push(format!("{} {text}", "#".repeat(*level as usize)));
                    }
                    Block::Paragraph(text) => lines.extend(text.lines().map(str::to_owned)),
                    Block::Table(rows) => lines.extend(render_table(rows)),
                    Block::Image(i) => {
                        images.push(ImageSlot {
                            line: lines.len(),
                            rows: IMAGE_ROWS,
                            image: *i,
                        });
                        lines.push(IMAGE_PLACEHOLDER.to_owned());
                        lines.extend(std::iter::repeat_n(String::new(), IMAGE_ROWS - 1));
                    }
                }
            }
        }
        // タブを展開し、端末を乱す制御文字を消す
        let tab_width = config::get().tab_width;
        for line in &mut lines {
            if line.chars().any(char::is_control) {
                *line = width::sanitize(line, tab_width);
            }
        }
        Rendered {
            lines,
            page_starts,
            images,
        }
    }
}

/// 表の1列の最大表示幅。これを超えるセルは「…」で切る。
const MAX_COLUMN_WIDTH: usize = 40;

/// 列幅をそろえた表の行を作る。1行目は見出しとして下に区切り線を引く。
fn render_table(rows: &[Vec<String>]) -> Vec<String> {
    let cols = rows.iter().map(Vec::len).max().unwrap_or(0);
    if cols == 0 {
        return Vec::new();
    }
    // セルごとの文字と表示幅。幅は列幅決めと埋め草の両方で使うので一度だけ数える
    let cells: Vec<Vec<(Cow<str>, usize)>> = rows
        .iter()
        .map(|row| {
            (0..cols)
                .map(|c| {
                    let text = row.get(c).map(|s| flatten(s)).unwrap_or_default();
                    let w = width::width(&text);
                    (text, w)
                })
                .collect()
        })
        .collect();
    let widths: Vec<usize> = (0..cols)
        .map(|c| {
            cells
                .iter()
                .map(|row| row[c].1)
                .max()
                .unwrap_or(0)
                .min(MAX_COLUMN_WIDTH)
        })
        .collect();

    let g = config::get().glyphs();
    let sep_col = format!(" {} ", g.vbar);
    let mut lines = Vec::with_capacity(cells.len() + 1);
    for (i, row) in cells.iter().enumerate() {
        let line: Vec<String> = row
            .iter()
            .zip(&widths)
            .map(|((cell, cw), &w)| width::pad_measured(cell, *cw, w, g.ellipsis))
            .collect();
        let mut line = line.join(&sep_col);
        line.truncate(line.trim_end().len());
        lines.push(line);
        if i == 0 && cells.len() > 1 {
            let sep: Vec<String> = widths.iter().map(|&w| g.hbar.repeat(w)).collect();
            lines.push(sep.join(&format!("{}{}{}", g.hbar, g.cross, g.hbar)));
        }
    }
    lines
}

/// セル内の改行やタブを空白にする。
fn flatten(s: &str) -> Cow<'_, str> {
    let trimmed = s.trim();
    if !trimmed.chars().any(char::is_control) {
        return Cow::Borrowed(trimmed);
    }
    Cow::Owned(
        trimmed
            .chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect::<String>()
            .trim()
            .to_owned(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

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
        };
        assert_eq!(doc.to_lines(), vec!["# 題名", "", "一行目", "二行目"]);
    }

    #[test]
    fn multi_page_shows_titles() {
        let doc = Document {
            pages: vec![
                Page {
                    title: Some("Sheet1".into()),
                    blocks: vec![Block::Table(vec![vec!["a".into(), "b".into()]])],
                },
                Page::default(),
            ],
            encoding: None,
            images: Vec::new(),
        };
        assert_eq!(
            doc.to_lines(),
            vec!["── Sheet1 ──", "a │ b", "", "── Page 2 ──"]
        );
        assert_eq!(doc.render().page_starts, vec![0, 3]);
    }

    #[test]
    fn table_columns_are_aligned_by_display_width() {
        let rows = vec![
            vec!["名前".into(), "年齢".into()],
            vec!["Alice".into(), "30".into()],
            vec!["山田\n太郎".into()],
        ];
        assert_eq!(
            render_table(&rows),
            vec![
                "名前      │ 年齢",
                "──────────┼─────",
                "Alice     │ 30",
                "山田 太郎 │",
            ]
        );
    }

    #[test]
    fn long_cells_are_truncated() {
        let long = "あ".repeat(30);
        let line = &render_table(&[vec![long, "x".into()]])[0];
        assert_eq!(width::width(line), MAX_COLUMN_WIDTH + 4);
        assert!(line.contains("…"));
    }
}
