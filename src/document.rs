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
    /// 表
    Table(Table),
    /// 画像（`Document::images` の添字）
    Image(usize),
}

/// 表。全セルの文字を1つの文字列にまとめて持つ。
///
/// セルごとに `String` を持つと、大きな CSV では元のファイルの数倍のメモリを使う
/// （40 MB・90 万行の CSV で約 200 MB）。まとめて持つと元の大きさに近くなる。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Table {
    text: String,
    /// 各セルの終わりの位置（`text` の中）。セルの始まりは前のセルの終わり
    ends: Vec<usize>,
    /// 各行の最初のセル（`ends` の添字）
    starts: Vec<usize>,
}

impl Table {
    /// 行を1つ足す。
    pub fn push_row<S: AsRef<str>>(&mut self, cells: impl IntoIterator<Item = S>) {
        self.starts.push(self.ends.len());
        for cell in cells {
            self.text.push_str(cell.as_ref());
            self.ends.push(self.text.len());
        }
    }

    /// 行数。
    pub fn len(&self) -> usize {
        self.starts.len()
    }

    pub fn is_empty(&self) -> bool {
        self.starts.is_empty()
    }

    /// いちばん多い行のセル数。
    pub fn columns(&self) -> usize {
        self.rows().map(|r| r.len()).max().unwrap_or(0)
    }

    /// `i` 行目。
    pub fn row(&self, i: usize) -> Row<'_> {
        let first = self.starts[i];
        let end = self.starts.get(i + 1).copied().unwrap_or(self.ends.len());
        Row {
            table: self,
            first,
            end,
        }
    }

    pub fn rows(&self) -> impl ExactSizeIterator<Item = Row<'_>> {
        (0..self.len()).map(|i| self.row(i))
    }

    /// 読み終えた後の余分な確保を返す。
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

/// 表の1行。
#[derive(Clone, Copy)]
pub struct Row<'a> {
    table: &'a Table,
    first: usize,
    end: usize,
}

impl<'a> Row<'a> {
    /// セル数。
    pub fn len(&self) -> usize {
        self.end - self.first
    }

    /// `c` 列目のセル。
    pub fn get(&self, c: usize) -> Option<&'a str> {
        let k = self.first + c;
        if k >= self.end {
            return None;
        }
        let start = if k == 0 { 0 } else { self.table.ends[k - 1] };
        Some(&self.table.text[start..self.table.ends[k]])
    }

    /// セルを `sep` でつないだ文字列。
    #[cfg(feature = "gui")]
    pub fn join(&self, sep: &str) -> String {
        self.iter().collect::<Vec<_>>().join(sep)
    }

    pub fn iter(&self) -> impl Iterator<Item = &'a str> + use<'a> {
        let row = *self;
        (0..row.len()).filter_map(move |c| row.get(c))
    }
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
        // タブを展開し、端末を乱す制御文字や見えない文字を目に見える記号にする
        let tab_width = config::get().tab_width;
        for line in &mut lines {
            if crate::sanitize::needs(line) {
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

/// 表の1列の最大表示幅。これより長いセルは列の中で折り返す。
const MAX_COLUMN_WIDTH: usize = 40;

/// 表の各列の幅（表示幅）。
fn column_widths(table: &Table) -> Vec<usize> {
    let mut widths = vec![0; table.columns()];
    for row in table.rows() {
        for (c, cell) in row.iter().enumerate() {
            widths[c] = widths[c].max(width::width(&flatten(cell)).min(MAX_COLUMN_WIDTH));
        }
    }
    widths
}

/// 表の1行が折り返して何行になるか。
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

/// 表の行 `i` の下に区切り線を引くか。見出しの下と、折り返した行の上下に引く。
fn rule_below(i: usize, heights: (usize, usize), rows: usize) -> bool {
    i + 1 < rows && (i == 0 || heights.0 > 1 || heights.1 > 1)
}

/// TUI で表の各行が何行目から始まるか（表の先頭からの行数）を `f(行, 開始行)` で返し、
/// 表全体の行数を返す。GUI の行番号を TUI にそろえるのに使う。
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

/// 列幅をそろえた表の行を作る。1行目は見出しとして下に区切り線を引く。
/// 列幅を超えるセルは列の中で折り返し、折り返した行の上下にも区切り線を引く。
///
/// 全セルの幅を取っておくと大きな表でメモリを多く使うので、列幅を決める時と行を作る時に
/// 数え直す。
fn render_table(table: &Table) -> Vec<String> {
    if table.columns() == 0 {
        return Vec::new();
    }
    let widths = column_widths(table);
    let g = config::get().glyphs();
    let sep_col = format!(" {} ", g.vbar);
    let rule = {
        let sep: Vec<String> = widths.iter().map(|&w| g.hbar.repeat(w)).collect();
        sep.join(&format!("{}{}{}", g.hbar, g.cross, g.hbar))
    };
    let mut lines = Vec::with_capacity(table.len() + 1);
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
            lines.push(line.trim_end().to_owned());
        }
        if rule_below(i, (h, next.unwrap_or(1)), table.len()) {
            lines.push(rule.clone());
        }
    }
    lines
}

/// セル内の改行やタブを空白にする。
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
                    blocks: vec![Block::Table(vec![vec!["a".into(), "b".into()]].into())],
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
        let rows = Table::from(vec![
            vec!["名前".into(), "年齢".into()],
            vec!["Alice".into(), "30".into()],
            vec!["山田\n太郎".into()],
        ]);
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
        let lines = render_table(&vec![vec![long.clone(), "x".into()]].into());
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
        let lines = render_table(&t);
        let rule = |l: &str| !l.contains(|c: char| c.is_alphanumeric());
        let rules: Vec<bool> = lines.iter().map(|l| rule(l)).collect();
        // h / 線 / a / 線 / c×2 / 線 / d / f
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
        let lines = render_table(&t);
        let mut starts = Vec::new();
        let total = table_line_starts(&t, |r, l| starts.push((r, l)));
        assert_eq!(total, lines.len());
        for (r, l) in starts {
            assert!(lines[l].starts_with(t.row(r).get(0).unwrap().chars().next().unwrap()));
        }
    }
}
