//! Markdown loader. Turns headings, paragraphs, lists, tables, code and quotes into the common model.

use std::borrow::Cow;
use std::path::Path;

use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};

use crate::document::{Block, Document, MathSpan, Page};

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

/// Marks around a formula while the text is put together (list bullets, quote bars and trimming move it).
/// They are Unicode noncharacters, taken out again by `take_math`. A file that contains one is read without math.
const INLINE: char = '\u{FDD0}';
const DISPLAY: char = '\u{FDD1}';
const CLOSE: char = '\u{FDD2}';

/// How many times to read the file again after finding `$` that are not math.
const MATH_PASSES: usize = 3;

pub fn parse(src: &str) -> Document {
    let mut options =
        Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    let mut src = Cow::Borrowed(src);
    if src.contains('$') && !src.contains([INLINE, DISPLAY, CLOSE]) {
        options |= Options::ENABLE_MATH;
        // Text between two `$` that are not math (prices) must be read as Markdown,
        // so those `$` are escaped and the file is read again
        for _ in 0..MATH_PASSES {
            let dollars = not_math(&src, options);
            if dollars.is_empty() {
                break;
            }
            src = Cow::Owned(escape_at(&src, &dollars));
        }
    }
    let mut b = Builder::default();
    for event in Parser::new_ext(&src, options) {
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
        math: b.math,
    }
}

/// Positions of the `$` that the parser took for inline math but that are prices or shell variables.
fn not_math(src: &str, options: Options) -> Vec<usize> {
    let mut found = Vec::new();
    for (event, range) in Parser::new_ext(src, options).into_offset_iter() {
        if let Event::InlineMath(formula) = event
            && !looks_like_math(
                &formula,
                src[..range.start].chars().next_back(),
                src[range.end..].chars().next(),
            )
        {
            found.push(range.start);
            found.push(range.end - 1);
        }
    }
    found
}

/// Whether `$formula$` between the characters `before` and `after` is math.
fn looks_like_math(formula: &str, before: Option<char>, after: Option<char>) -> bool {
    let after = after.unwrap_or(' ');
    if formula.starts_with(|c: char| c.is_ascii_digit()) {
        // `$5-$10`, `US$5, US$`, `$5です。送料は$`
        let price = after.is_ascii_digit()
            || before.is_some_and(|c| c.is_ascii_alphabetic())
            || (!formula.is_ascii() && !formula.contains('\\'));
        return !price;
    }
    // `$HOME/bin:$PATH`, `${a}:${b}`
    let name = |c: char| c.is_ascii_uppercase() || c == '_' || c == '{';
    let shell = name(after) && (formula.starts_with('{') || formula.chars().take(2).all(name));
    !shell
}

/// Put a backslash before each of `positions` (in order).
fn escape_at(src: &str, positions: &[usize]) -> String {
    let mut out = String::with_capacity(src.len() + positions.len());
    let mut from = 0;
    for &p in positions {
        out.push_str(&src[from..p]);
        out.push('\\');
        from = p;
    }
    out.push_str(&src[from..]);
    out
}

/// Put a formula written over several lines on one line. Comments (`%` to the end of the line) are dropped,
/// because they would swallow the rest.
fn one_line(formula: &str) -> String {
    let mut out = String::with_capacity(formula.len());
    for line in formula.lines() {
        let mut escaped = false;
        let comment = line.char_indices().find(|&(_, c)| {
            let found = c == '%' && !escaped;
            escaped = c == '\\' && !escaped;
            found
        });
        let line = comment.map_or(line, |(i, _)| &line[..i]).trim();
        if !line.is_empty() {
            if !out.is_empty() {
                out.push(' ');
            }
            out.push_str(line);
        }
    }
    out
}

/// Take the marks out of `text` and return the formulas they enclosed.
fn take_math(text: &mut String) -> Vec<(std::ops::Range<usize>, bool)> {
    let mut found = Vec::new();
    if !text.contains(CLOSE) {
        return found;
    }
    let mut out = String::with_capacity(text.len());
    let mut open = (0, false);
    for c in text.chars() {
        match c {
            INLINE | DISPLAY => open = (out.len(), c == DISPLAY),
            CLOSE => found.push((open.0..out.len(), open.1)),
            _ => out.push(c),
        }
    }
    *text = out;
    found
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
    /// Display math was just written, so what follows goes on the next line
    after_display: bool,
    math: Vec<MathSpan>,
}

impl Builder {
    fn event(&mut self, event: Event) {
        if std::mem::take(&mut self.after_display)
            && !matches!(event, Event::SoftBreak | Event::HardBreak | Event::End(_))
        {
            self.text.push('\n');
        }
        match event {
            Event::Start(tag) => self.start(tag),
            Event::End(tag) => self.end(tag),
            Event::Text(t) => {
                // No space at the start of a line (after display math)
                let at_start = self.text.ends_with('\n') && !self.in_code;
                self.text
                    .push_str(if at_start { t.trim_start() } else { &t });
            }
            Event::Code(t) => self.text.push_str(&t),
            Event::InlineMath(t) => {
                let t = one_line(&t);
                self.text.push_str(&format!("{INLINE}${t}${CLOSE}"));
            }
            Event::DisplayMath(t) => self.display_math(&t),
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

    /// Display math goes on lines of its own, except in headings and table cells. The lines of the source are kept
    /// only in plain paragraphs, because list indents and quote bars would get into the formula.
    fn display_math(&mut self, formula: &str) {
        let alone = self.heading.is_none() && self.table.is_none();
        let formula = if alone && self.lists.is_empty() && self.quote_depth == 0 {
            Cow::Borrowed(formula)
        } else {
            Cow::Owned(one_line(formula))
        };
        if alone {
            self.text.truncate(self.text.trim_end_matches(' ').len());
            if !self.text.is_empty() && !self.text.ends_with('\n') {
                self.text.push('\n');
            }
        }
        self.text
            .push_str(&format!("{DISPLAY}$${formula}$${CLOSE}"));
        self.after_display = alone;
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
                if let Some(mut rows) = self.table.take() {
                    let block = self.blocks.len();
                    for (r, row) in rows.iter_mut().enumerate() {
                        for (c, cell) in row.iter_mut().enumerate() {
                            let found = take_math(cell);
                            self.math
                                .extend(found.into_iter().map(|(range, display)| MathSpan {
                                    block,
                                    cell: Some((r, c)),
                                    range,
                                    display,
                                }));
                        }
                    }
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
        let mut block = match block {
            Block::Paragraph(text) if self.quote_depth > 0 => {
                let bar =
                    format!("{} ", crate::config::get().glyphs().vbar).repeat(self.quote_depth);
                let lines: Vec<String> = text.lines().map(|l| format!("{bar}{l}")).collect();
                Block::Paragraph(lines.join("\n"))
            }
            other => other,
        };
        let index = self.blocks.len();
        if let Block::Heading(_, text) | Block::Paragraph(text) = &mut block {
            let found = take_math(text);
            self.math
                .extend(found.into_iter().map(|(range, display)| MathSpan {
                    block: index,
                    cell: None,
                    range,
                    display,
                }));
        }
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

    /// The text of each block, and the formulas in it.
    fn math(src: &str) -> (Vec<String>, Vec<(String, bool)>) {
        let doc = parse(src);
        let blocks = &doc.pages[0].blocks;
        let formulas = doc
            .math
            .iter()
            .map(|m| {
                let text = match (&blocks[m.block], m.cell) {
                    (Block::Table(t), Some((r, c))) => t.row(r).get(c).unwrap(),
                    (Block::Paragraph(s) | Block::Heading(_, s), None) => s.as_str(),
                    other => panic!("{other:?}"),
                };
                (text[m.range.clone()].to_owned(), m.display)
            })
            .collect();
        (doc.to_lines(), formulas)
    }

    #[test]
    fn formulas_keep_their_source_and_place() {
        let (lines, found) = math("# 式 $x$\n\n関数 $f_a(x) \\\\ *b*$ と **$y$** です\n");
        assert_eq!(
            lines,
            ["# 式 $x$", "", "関数 $f_a(x) \\\\ *b*$ と $y$ です"]
        );
        assert_eq!(
            found,
            [
                ("$x$".into(), false),
                ("$f_a(x) \\\\ *b*$".into(), false),
                ("$y$".into(), false)
            ]
        );
        let (_, found) = math("| a | b |\n|---|---|\n| $O(n)$ | 1 |\n");
        assert_eq!(found, [("$O(n)$".into(), false)]);
        // Not in code
        let (lines, found) = math("`$x$`\n\n```\n$y$\n```\n");
        assert_eq!(lines, ["$x$", "", "    $y$"]);
        assert!(found.is_empty());
    }

    #[test]
    fn display_math_is_on_its_own_lines() {
        let (lines, found) = math("前\n$$\na % c\n= b\n$$\n後 $$c$$ の次\n");
        assert_eq!(
            lines,
            ["前", "$$", "a % c", "= b", "$$", "後", "$$c$$", "の次"]
        );
        assert_eq!(
            found,
            [("$$\na % c\n= b\n$$".into(), true), ("$$c$$".into(), true)]
        );
        // On one line in lists and quotes, so that indents and bars stay out of the formula
        let (lines, found) = math("> $$\n> a % c\n> \\% b\n> $$\n\n1. x\n   $$\n   y\n   $$\n");
        assert_eq!(lines, ["│ $$a \\% b$$", "", "1. x", "  $$y$$"]);
        assert_eq!(
            found,
            [("$$a \\% b$$".into(), true), ("$$y$$".into(), true)]
        );
    }

    #[test]
    fn prices_and_shell_variables_are_not_math() {
        for (src, shown) in [
            ("$5 and $10", "$5 and $10"),
            ("$5-$10 **off**", "$5-$10 off"),
            (
                "US$5, **US$10**, US$20 and US$30",
                "US$5, US$10, US$20 and US$30",
            ),
            (
                "値段は$5です。**送料**は$3です。",
                "値段は$5です。送料は$3です。",
            ),
            ("本体$5（送料$別）", "本体$5（送料$別）"),
            ("$HOME/bin:$PATH", "$HOME/bin:$PATH"),
            ("${a}_b:${c}", "${a}_b:${c}"),
            ("\\$x\\$", "$x$"),
        ] {
            assert_eq!(math(src), (vec![shown.to_owned()], vec![]), "{src}");
        }
        // Math next to digits, letters and prices
        for (src, formula) in [
            ("a 3$\\times$3 kernel", "$\\times$"),
            ("the $n$th", "$n$"),
            ("$2^n$ steps", "$2^n$"),
            ("costs $5 for $x$", "$x$"),
        ] {
            assert_eq!(math(src).1, [(formula.to_owned(), false)], "{src}");
        }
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
