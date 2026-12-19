//! Markdown loader. Turns headings, paragraphs, lists, tables, code and quotes into the common model.

use std::path::Path;

use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};

use crate::document::{Block, Document, Page};

use super::LoadError;
use super::text::decode;

pub fn load(path: &Path) -> Result<Document, LoadError> {
    let bytes = std::fs::read(path)?;
    Ok(from_bytes(&bytes))
}

pub fn from_bytes(bytes: &[u8]) -> Document {
    let (text, encoding) = decode(bytes);
    let mut doc = parse(&text);
    doc.encoding = Some(encoding.name());
    doc
}

pub fn parse(src: &str) -> Document {
    let options =
        Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    let mut b = Builder::default();
    for event in Parser::new_ext(src, options) {
        b.event(event);
    }
    b.flush();
    Document {
        pages: vec![Page {
            title: None,
            blocks: b.blocks,
        }],
        encoding: None,
        images: Vec::new(),
    }
}

#[derive(Default)]
struct Builder {
    blocks: Vec<Block>,
    /// Text being built
    text: String,
    heading: Option<u8>,
    in_code: bool,
    quote_depth: usize,
    /// Nested lists. Numbered ones carry the next number
    lists: Vec<Option<u64>>,
    /// Lines held until the outer list closes
    list_lines: Vec<String>,
    /// Bullet for the next item
    item_prefix: Option<String>,
    table: Option<Vec<Vec<String>>>,
    row: Vec<String>,
}

impl Builder {
    fn event(&mut self, event: Event) {
        match event {
            Event::Start(tag) => self.start(tag),
            Event::End(tag) => self.end(tag),
            Event::Text(t) | Event::Code(t) | Event::InlineMath(t) | Event::DisplayMath(t) => {
                self.text.push_str(&t)
            }
            Event::SoftBreak | Event::HardBreak => self.text.push('\n'),
            Event::Rule => {
                self.flush();
                self.push(Block::Paragraph(
                    crate::config::get().glyphs().hbar.repeat(20),
                ));
            }
            Event::TaskListMarker(done) => self.text.push_str(if done { "☑ " } else { "☐ " }),
            Event::FootnoteReference(name) => self.text.push_str(&format!("[^{name}]")),
            Event::Html(_) | Event::InlineHtml(_) => {}
        }
    }

    fn start(&mut self, tag: Tag) {
        match tag {
            Tag::Heading { level, .. } => {
                self.flush();
                self.heading = Some(level as u8);
            }
            Tag::CodeBlock(_) => {
                self.flush();
                self.in_code = true;
            }
            Tag::BlockQuote(_) => {
                self.flush();
                self.quote_depth += 1;
            }
            Tag::List(start) => {
                // When a nested list starts partway through an item, emit the text so far first
                self.flush();
                self.lists.push(start);
            }
            Tag::Item => {
                self.flush();
                let depth = self.lists.len().saturating_sub(1);
                let marker = match self.lists.last_mut() {
                    Some(Some(n)) => {
                        *n += 1;
                        format!("{}.", *n - 1)
                    }
                    _ => crate::lang::bullet().to_owned(),
                };
                self.item_prefix = Some(format!("{}{marker} ", "  ".repeat(depth)));
            }
            Tag::Table(_) => {
                self.flush();
                self.table = Some(Vec::new());
            }
            Tag::Image { .. } => self.text.push_str(crate::lang::pick("[image: ", "[画像: ")),
            _ => {}
        }
    }

    fn end(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::Paragraph | TagEnd::Heading(_) | TagEnd::Item => self.flush(),
            TagEnd::CodeBlock => {
                let code = std::mem::take(&mut self.text);
                self.in_code = false;
                let indented: Vec<String> = code
                    .trim_end()
                    .lines()
                    .map(|l| format!("    {l}"))
                    .collect();
                self.push_text(indented.join("\n"));
            }
            TagEnd::BlockQuote(_) => {
                self.flush();
                self.quote_depth = self.quote_depth.saturating_sub(1);
            }
            TagEnd::List(_) => {
                self.flush();
                self.lists.pop();
                if self.lists.is_empty() && !self.list_lines.is_empty() {
                    let lines = std::mem::take(&mut self.list_lines);
                    self.push(Block::Paragraph(lines.join("\n")));
                }
            }
            TagEnd::TableCell => {
                let cell = std::mem::take(&mut self.text);
                self.row.push(cell.trim().to_owned());
            }
            TagEnd::TableHead | TagEnd::TableRow => {
                let row = std::mem::take(&mut self.row);
                if let Some(table) = self.table.as_mut() {
                    table.push(row);
                }
            }
            TagEnd::Table => {
                if let Some(rows) = self.table.take() {
                    self.push(Block::Table(rows.into()));
                }
            }
            TagEnd::Image => self.text.push(']'),
            _ => {}
        }
    }

    /// Turn the held text into a block.
    fn flush(&mut self) {
        if self.in_code || self.table.is_some() {
            return;
        }
        let text = std::mem::take(&mut self.text);
        let text = text.trim();
        if text.is_empty() {
            return;
        }
        if let Some(level) = self.heading.take() {
            self.push(Block::Heading(level, text.replace('\n', " ")));
        } else {
            self.push_text(text.to_owned());
        }
    }

    /// Emit text. Inside a list, add the bullet and hold it.
    fn push_text(&mut self, text: String) {
        if self.lists.is_empty() {
            self.push(Block::Paragraph(text));
            return;
        }
        let indent = "  ".repeat(self.lists.len());
        for (i, line) in text.lines().enumerate() {
            let line = match (i, self.item_prefix.take()) {
                (0, Some(prefix)) => format!("{prefix}{line}"),
                _ => format!("{indent}{line}"),
            };
            self.list_lines.push(line);
        }
    }

    fn push(&mut self, block: Block) {
        let block = match block {
            Block::Paragraph(text) if self.quote_depth > 0 => {
                let bar =
                    format!("{} ", crate::config::get().glyphs().vbar).repeat(self.quote_depth);
                let lines: Vec<String> = text.lines().map(|l| format!("{bar}{l}")).collect();
                Block::Paragraph(lines.join("\n"))
            }
            other => other,
        };
        self.blocks.push(block);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_common_elements() {
        let src = "\
# 見出し

本文の**一行目**
二行目

- りんご
- みかん
  - 温州
1. 一番
2. 二番

> 引用です

```
let x = 1;
```

| 名前 | 値 |
|---|---|
| a | `1` |

- [x] 済み
";
        let doc = parse(src);
        assert_eq!(
            doc.pages[0].blocks,
            vec![
                Block::Heading(1, "見出し".into()),
                Block::Paragraph("本文の一行目\n二行目".into()),
                Block::Paragraph("・ りんご\n・ みかん\n  ・ 温州".into()),
                Block::Paragraph("1. 一番\n2. 二番".into()),
                Block::Paragraph("│ 引用です".into()),
                Block::Paragraph("    let x = 1;".into()),
                Block::Table(
                    vec![
                        vec!["名前".into(), "値".into()],
                        vec!["a".into(), "1".into()],
                    ]
                    .into()
                ),
                Block::Paragraph("・ ☑ 済み".into()),
            ]
        );
    }

    #[test]
    fn loose_list_items_keep_their_paragraphs() {
        let doc = parse("- 一つ目\n\n  続き\n\n- 二つ目\n");
        assert_eq!(
            doc.pages[0].blocks,
            vec![Block::Paragraph("・ 一つ目\n  続き\n・ 二つ目".into())]
        );
        let doc = crate::lang::with(crate::lang::Lang::En, || {
            parse("- one\n- two\n\n![x](a.png)\n")
        });
        assert_eq!(
            doc.pages[0].blocks,
            vec![
                Block::Paragraph("• one\n• two".into()),
                Block::Paragraph("[image: x]".into())
            ]
        );
    }
}
