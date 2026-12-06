//! 全形式共通のドキュメントモデル。
//!
//! 各形式のローダーはファイルをこのモデルに変換し、ビューアはこのモデルだけを表示する。

/// ドキュメントを構成する要素。
// Heading・Table はステップ3の各形式ローダーで使う
#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq)]
pub enum Block {
    /// 見出し（レベル1〜6）
    Heading(u8, String),
    /// 段落
    Paragraph(String),
    /// 表（行の配列、各行はセルの配列）
    Table(Vec<Vec<String>>),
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
}

/// 表示用に展開した結果。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Rendered {
    pub lines: Vec<String>,
    /// 各ページが始まる行番号
    pub page_starts: Vec<usize>,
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
                lines.push(format!("── {title} ──"));
            }
            for block in &page.blocks {
                match block {
                    Block::Heading(level, text) => {
                        lines.push(format!("{} {text}", "#".repeat(*level as usize)));
                    }
                    Block::Paragraph(text) => lines.extend(text.lines().map(str::to_owned)),
                    Block::Table(rows) => {
                        lines.extend(rows.iter().map(|row| row.join(" │ ")));
                    }
                }
            }
        }
        Rendered { lines, page_starts }
    }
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
        };
        assert_eq!(doc.to_lines(), vec!["# 題名", "一行目", "二行目"]);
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
        };
        assert_eq!(
            doc.to_lines(),
            vec!["── Sheet1 ──", "a │ b", "", "── Page 2 ──"]
        );
        assert_eq!(doc.render().page_starts, vec![0, 3]);
    }
}
