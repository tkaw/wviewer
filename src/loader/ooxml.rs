//! Word (.docx) and PowerPoint (.pptx) loader.
//!
//! Both are XML inside a ZIP, so the XML is turned into a simple event list before reading.

use std::collections::HashMap;
use std::fs::File;
use std::io::{BufReader, Read, Seek};
use std::path::Path;

use quick_xml::events::{BytesStart, Event};

use crate::document::{Block, Document, Page, image_placeholder};

use super::LoadError;
use crate::lang::pick;

// ---------------------------------------------------------------------------
// Shared parts

/// XML events made easier to read. Element names have the namespace removed.
pub(super) enum Node<'a> {
    Start(&'a str, &'a Attrs),
    End(&'a str),
    Text(&'a str),
}

/// Attributes. Keys keep their namespace (e.g. `w:val`, `r:id`).
pub(super) type Attrs = HashMap<String, String>;

pub(super) fn local(name: &str) -> &str {
    name.rsplit(':').next().unwrap_or(name)
}

fn attrs_of(e: &BytesStart) -> Attrs {
    e.attributes()
        .with_checks(false)
        .flatten()
        .map(|a| {
            let value = a
                .normalized_value(quick_xml::XmlVersion::Implicit1_0)
                .map(|v| v.into_owned());
            (
                a.key.as_ref().to_owned(),
                value.unwrap_or_else(|_| a.value.into_owned()),
            )
        })
        .collect()
}

/// Read XML from the start and call `f` for each node. Empty elements get both start and end calls.
pub(super) fn walk(xml: &str, mut f: impl FnMut(Node)) -> Result<(), LoadError> {
    let mut reader = quick_xml::Reader::from_str(xml);
    loop {
        let event = reader
            .read_event()
            .map_err(|e| LoadError::Broken(e.to_string()))?;
        match event {
            Event::Start(e) => {
                let name = e.name();
                let name = local(name.as_ref());
                f(Node::Start(name, &attrs_of(&e)));
            }
            Event::Empty(e) => {
                let name = e.name();
                let name = local(name.as_ref());
                f(Node::Start(name, &attrs_of(&e)));
                f(Node::End(name));
            }
            Event::End(e) => {
                let name = e.name();
                f(Node::End(local(name.as_ref())));
            }
            Event::Text(t) => f(Node::Text(&t.xml10_content())),
            Event::CData(t) => f(Node::Text(&t.xml10_content())),
            Event::GeneralRef(r) => {
                let text = match r.resolve_char_ref() {
                    Ok(Some(c)) => c.to_string(),
                    _ => match r.xml10_content().as_ref() {
                        "amp" => "&".into(),
                        "lt" => "<".into(),
                        "gt" => ">".into(),
                        "quot" => "\"".into(),
                        "apos" => "'".into(),
                        // Ones often used in XHTML (EPUB)
                        "nbsp" => "\u{a0}".into(),
                        "ensp" | "emsp" | "thinsp" => " ".into(),
                        "mdash" => "—".into(),
                        "ndash" => "–".into(),
                        "hellip" => "…".into(),
                        "lsquo" => "‘".into(),
                        "rsquo" => "’".into(),
                        "ldquo" => "“".into(),
                        "rdquo" => "”".into(),
                        "laquo" => "«".into(),
                        "raquo" => "»".into(),
                        "copy" => "©".into(),
                        "reg" => "®".into(),
                        "middot" => "·".into(),
                        "times" => "×".into(),
                        _ => String::new(),
                    },
                };
                f(Node::Text(&text));
            }
            Event::Eof => return Ok(()),
            _ => {}
        }
    }
}

pub(super) struct Package<R> {
    zip: zip::ZipArchive<R>,
}

impl<R: Read + Seek> Package<R> {
    pub(super) fn new(reader: R) -> Result<Self, LoadError> {
        let zip = zip::ZipArchive::new(reader).map_err(|e| LoadError::Broken(e.to_string()))?;
        Ok(Package { zip })
    }

    /// Read a file in the ZIP as a string. None if missing.
    pub(super) fn read(&mut self, name: &str) -> Result<Option<String>, LoadError> {
        let mut file = match self.zip.by_name(name) {
            Ok(f) => f,
            Err(zip::result::ZipError::FileNotFound) => return Ok(None),
            Err(e) => return Err(LoadError::Broken(e.to_string())),
        };
        let bytes =
            super::limits::read_to_end_limited(&mut file, super::limits::MAX_ZIP_PART, name)?;
        String::from_utf8(bytes)
            .map(Some)
            .map_err(|e| LoadError::Broken(format!("{name}: {e}")))
    }

    /// Read a file in the ZIP as bytes. None if missing.
    pub(super) fn read_bytes(&mut self, name: &str) -> Result<Option<Vec<u8>>, LoadError> {
        let mut file = match self.zip.by_name(name) {
            Ok(f) => f,
            Err(zip::result::ZipError::FileNotFound) => return Ok(None),
            Err(e) => return Err(LoadError::Broken(e.to_string())),
        };
        super::limits::read_to_end_limited(&mut file, super::limits::MAX_ZIP_PART, name).map(Some)
    }

    /// Build Id -> target path (absolute path within the package) from a `.rels` file.
    fn relationships(
        &mut self,
        part: &str,
    ) -> Result<HashMap<String, (String, String)>, LoadError> {
        let (dir, file) = part.rsplit_once('/').unwrap_or(("", part));
        let rels_path = if dir.is_empty() {
            format!("_rels/{file}.rels")
        } else {
            format!("{dir}/_rels/{file}.rels")
        };
        let mut map = HashMap::new();
        let Some(xml) = self.read(&rels_path)? else {
            return Ok(map);
        };
        walk(&xml, |node| {
            if let Node::Start("Relationship", a) = node
                && let (Some(id), Some(target)) = (a.get("Id"), a.get("Target"))
            {
                let kind = a.get("Type").cloned().unwrap_or_default();
                map.insert(id.clone(), (resolve(dir, target), kind));
            }
        })?;
        Ok(map)
    }
}

/// Read image data for a list of relationship IDs. Unreadable ones are left empty and shown as "[image]".
fn read_images<R: Read + Seek>(
    pkg: &mut Package<R>,
    rels: &HashMap<String, (String, String)>,
    ids: &[String],
) -> Result<Vec<Vec<u8>>, LoadError> {
    let mut images = Vec::with_capacity(ids.len());
    for id in ids {
        let data = match rels.get(id) {
            Some((part, _)) => pkg.read_bytes(part)?.unwrap_or_default(),
            None => Vec::new(),
        };
        images.push(data);
    }
    Ok(images)
}

/// Turn a relative path into a path in the package (resolving `../` too).
pub(super) fn resolve(base_dir: &str, target: &str) -> String {
    if let Some(abs) = target.strip_prefix('/') {
        return abs.to_owned();
    }
    let mut parts: Vec<&str> = base_dir.split('/').filter(|s| !s.is_empty()).collect();
    for seg in target.split('/') {
        match seg {
            ".." => {
                parts.pop();
            }
            "." | "" => {}
            s => parts.push(s),
        }
    }
    parts.join("/")
}

/// State for building a table. Nested tables go into the outer cell as text.
#[derive(Default)]
struct TableBuilder {
    depth: usize,
    rows: Vec<Vec<String>>,
    row: Vec<String>,
    cell: Vec<String>,
}

impl TableBuilder {
    fn active(&self) -> bool {
        self.depth > 0
    }

    /// Handle table start, end and so on. Returns the rows when the table closes.
    fn node(&mut self, name: &str, start: bool) -> Option<Vec<Vec<String>>> {
        match (name, start) {
            ("tbl", true) => self.depth += 1,
            ("tbl", false) => {
                self.depth -= 1;
                if self.depth == 0 {
                    return Some(std::mem::take(&mut self.rows));
                }
            }
            ("tr", false) if self.depth == 1 => {
                let row = std::mem::take(&mut self.row);
                self.rows.push(row);
            }
            ("tc", false) if self.depth == 1 => {
                let cell = std::mem::take(&mut self.cell);
                self.row.push(cell.join(" "));
            }
            _ => {}
        }
        None
    }

    fn push_paragraph(&mut self, text: String) {
        if !text.trim().is_empty() {
            self.cell.push(text.trim().to_owned());
        }
    }
}

// ---------------------------------------------------------------------------
// Word

pub fn load_docx(path: &Path) -> Result<Document, LoadError> {
    docx_from_reader(BufReader::new(File::open(path)?))
}

pub fn docx_from_reader<R: Read + Seek>(reader: R) -> Result<Document, LoadError> {
    let mut pkg = Package::new(reader)?;
    let styles = match pkg.read("word/styles.xml")? {
        Some(xml) => style_names(&xml)?,
        None => HashMap::new(),
    };
    let xml = pkg.read("word/document.xml")?.ok_or_else(|| {
        LoadError::Broken(tr!(
            "word/document.xml is missing",
            "word/document.xml がありません"
        ))
    })?;

    let mut out = DocxOut::default();
    let mut table = TableBuilder::default();
    // Image relationship IDs (in the same order as Document::images)
    let mut image_ids: Vec<String> = Vec::new();
    // Nesting depth of paragraphs (text boxes and so on)
    let mut p_depth = 0;
    let mut para = Para::default();
    let mut in_text = false;

    walk(&xml, |node| match node {
        Node::Start(name, a) => match name {
            "p" => {
                p_depth += 1;
                if p_depth == 1 {
                    para = Para::default();
                } else {
                    para.text.push('\n');
                }
            }
            "pStyle" if p_depth == 1 => para.style = a.get("w:val").cloned(),
            "numPr" => para.list_level = Some(para.list_level.unwrap_or(0)),
            "ilvl" => para.list_level = a.get("w:val").and_then(|v| v.parse().ok()),
            "t" => in_text = true,
            "tab" if p_depth > 0 => para.text.push('\t'),
            "br" | "cr" if p_depth > 0 => para.text.push('\n'),
            // DrawingML images (blip) and legacy VML images (imagedata)
            "blip" | "imagedata" => {
                if let Some(id) = a.get("r:embed").or_else(|| a.get("r:id")) {
                    para.images.push(id.clone());
                }
            }
            "tbl" | "tr" | "tc" => {
                if name == "tbl" && !table.active() {
                    out.flush();
                }
                table.node(name, true);
            }
            _ => {}
        },
        Node::End(name) => match name {
            "t" => in_text = false,
            "p" => {
                p_depth -= 1;
                if p_depth == 0 {
                    let mut p = std::mem::take(&mut para);
                    let images = std::mem::take(&mut p.images);
                    if table.active() {
                        // Images inside tables are shown as text
                        let marks = image_placeholder().repeat(images.len());
                        table.push_paragraph(format!("{}{marks}", p.text));
                    } else {
                        out.paragraph(p, &styles);
                        if !images.is_empty() {
                            out.flush();
                        }
                        for id in images {
                            out.blocks.push(Block::Image(image_ids.len()));
                            image_ids.push(id);
                        }
                    }
                }
            }
            "tbl" | "tr" | "tc" => {
                if let Some(rows) = table.node(name, false) {
                    out.blocks.push(Block::Table(rows.into()));
                }
            }
            _ => {}
        },
        Node::Text(t) if in_text => para.text.push_str(t),
        Node::Text(_) => {}
    })?;
    out.flush();

    let rels = pkg.relationships("word/document.xml")?;
    let images = read_images(&mut pkg, &rels, &image_ids)?;
    Ok(Document {
        pages: vec![Page {
            title: None,
            blocks: out.blocks,
        }],
        encoding: None,
        images,
        math: Vec::new(),
    })
}

#[derive(Default)]
struct Para {
    style: Option<String>,
    list_level: Option<usize>,
    text: String,
    /// Relationship IDs of images in the paragraph
    images: Vec<String>,
}

/// Group paragraphs into blocks. Consecutive plain paragraphs make one block, without blank lines between them.
#[derive(Default)]
struct DocxOut {
    blocks: Vec<Block>,
    lines: Vec<String>,
}

impl DocxOut {
    fn flush(&mut self) {
        // Drop trailing blank lines
        while self.lines.last().is_some_and(|l| l.trim().is_empty()) {
            self.lines.pop();
        }
        if !self.lines.is_empty() {
            let lines = std::mem::take(&mut self.lines);
            self.blocks.push(Block::Paragraph(lines.join("\n")));
        }
    }

    fn paragraph(&mut self, p: Para, styles: &HashMap<String, String>) {
        let style_name = p
            .style
            .as_ref()
            .map(|id| styles.get(id).cloned().unwrap_or_else(|| id.to_lowercase()))
            .unwrap_or_default();
        let text = p.text.trim_end().to_owned();

        if let Some(level) = heading_level(&style_name)
            && !text.trim().is_empty()
        {
            self.flush();
            self.blocks
                .push(Block::Heading(level, text.replace('\n', " ")));
            return;
        }
        // Leading empty paragraphs are not emitted
        if text.trim().is_empty() && self.lines.is_empty() {
            return;
        }
        let list_level = p.list_level.or_else(|| list_level_from_style(&style_name));
        match list_level {
            Some(level) => self.lines.push(format!(
                "{}{} {text}",
                "  ".repeat(level),
                crate::lang::bullet()
            )),
            None => self.lines.push(text),
        }
    }
}

/// Decide heading depth from the style name.
fn heading_level(style_name: &str) -> Option<u8> {
    let name = style_name.to_lowercase();
    if name == "title" {
        return Some(1);
    }
    let n = name.strip_prefix("heading ")?.trim().parse::<u8>().ok()?;
    Some(n.clamp(1, 6))
}

/// Decide depth from a list style such as "List Bullet 2" (from 0).
fn list_level_from_style(style_name: &str) -> Option<usize> {
    let name = style_name.to_lowercase();
    if !(name.starts_with("list bullet") || name.starts_with("list number")) {
        return None;
    }
    let n = name
        .rsplit(' ')
        .next()
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(1);
    Some(n.saturating_sub(1))
}

/// Build a table of style ID -> style name (lower case) from styles.xml.
fn style_names(xml: &str) -> Result<HashMap<String, String>, LoadError> {
    let mut map = HashMap::new();
    let mut current: Option<String> = None;
    walk(xml, |node| match node {
        Node::Start("style", a) => current = a.get("w:styleId").cloned(),
        Node::Start("name", a) => {
            if let (Some(id), Some(name)) = (current.take(), a.get("w:val")) {
                map.insert(id, name.to_lowercase());
            }
        }
        _ => {}
    })?;
    Ok(map)
}

// ---------------------------------------------------------------------------
// PowerPoint

pub fn load_pptx(path: &Path) -> Result<Document, LoadError> {
    pptx_from_reader(BufReader::new(File::open(path)?))
}

pub fn pptx_from_reader<R: Read + Seek>(reader: R) -> Result<Document, LoadError> {
    let mut pkg = Package::new(reader)?;
    let presentation = pkg.read("ppt/presentation.xml")?.ok_or_else(|| {
        LoadError::Broken(tr!(
            "ppt/presentation.xml is missing",
            "ppt/presentation.xml がありません"
        ))
    })?;
    let rels = pkg.relationships("ppt/presentation.xml")?;

    // Slide order is the order of sldIdLst
    let mut slide_ids = Vec::new();
    walk(&presentation, |node| {
        if let Node::Start("sldId", a) = node
            && let Some(id) = a.get("r:id")
        {
            slide_ids.push(id.clone());
        }
    })?;

    let mut pages = Vec::new();
    let mut images = Vec::new();
    for (i, id) in slide_ids.iter().enumerate() {
        let Some((part, _)) = rels.get(id) else {
            continue;
        };
        let Some(xml) = pkg.read(part)? else {
            continue;
        };
        let mut slide = parse_slide(&xml, false)?;
        let slide_rels = pkg.relationships(part)?;

        // Move the slide's images into the document-wide list
        let offset = images.len();
        images.extend(read_images(&mut pkg, &slide_rels, &slide.image_ids)?);
        for block in &mut slide.blocks {
            if let Block::Image(i) = block {
                *i += offset;
            }
        }

        // Speaker notes
        let notes_part = slide_rels
            .values()
            .find(|(_, kind)| kind.ends_with("/notesSlide"))
            .map(|(p, _)| p.clone());
        if let Some(notes_part) = notes_part
            && let Some(notes_xml) = pkg.read(&notes_part)?
        {
            let notes = parse_slide(&notes_xml, true)?;
            let text: Vec<String> = notes
                .blocks
                .into_iter()
                .filter_map(|b| match b {
                    Block::Paragraph(t) => Some(t),
                    _ => None,
                })
                .collect();
            if !text.is_empty() {
                slide.blocks.push(Block::Paragraph(tr!(
                    "Notes: {}",
                    "ノート: {}",
                    text.join("\n")
                )));
            }
        }

        let title = match &slide.title {
            Some(t) => tr!("Slide {} {t}", "スライド {} {t}", i + 1),
            None => tr!("Slide {}", "スライド {}", i + 1),
        };
        if slide.blocks.is_empty() {
            slide.blocks.push(Block::Paragraph(
                pick("(slide without text)", "（文字のないスライド）").into(),
            ));
        }
        pages.push(Page {
            title: Some(title),
            blocks: slide.blocks,
        });
    }
    Ok(Document {
        pages,
        encoding: None,
        images,
        math: Vec::new(),
    })
}

#[derive(Default)]
struct Slide {
    title: Option<String>,
    blocks: Vec<Block>,
    /// Image relationship IDs. The i of `Block::Image(i)` indexes this list
    image_ids: Vec<String>,
}

/// Extract text and tables from slide (or notes) XML.
///
/// If `notes` is true, extract only the notes body, not as bullets
/// (notes also have fields such as the slide number).
fn parse_slide(xml: &str, notes: bool) -> Result<Slide, LoadError> {
    let mut slide = Slide::default();
    let mut table = TableBuilder::default();
    // State per shape
    let mut placeholder: Option<String> = None;
    let mut is_placeholder = false;
    let mut shape_lines: Vec<String> = Vec::new();
    let mut para = String::new();
    let mut level = 0usize;
    let mut in_text = false;
    let mut in_pic = false;

    walk(xml, |node| match node {
        Node::Start(name, a) => match name {
            "sp" => {
                placeholder = None;
                is_placeholder = false;
                shape_lines.clear();
            }
            "ph" => {
                is_placeholder = true;
                placeholder = a.get("type").cloned();
            }
            "p" => {
                para.clear();
                level = 0;
            }
            "pPr" => level = a.get("lvl").and_then(|v| v.parse().ok()).unwrap_or(0),
            "t" => in_text = true,
            "br" => para.push('\n'),
            "pic" => in_pic = true,
            "blip" if in_pic => {
                if let Some(id) = a.get("r:embed") {
                    slide.blocks.push(Block::Image(slide.image_ids.len()));
                    slide.image_ids.push(id.clone());
                }
            }
            "tbl" | "tr" | "tc" => {
                table.node(name, true);
            }
            _ => {}
        },
        Node::End(name) => match name {
            "t" => in_text = false,
            "pic" => in_pic = false,
            "p" => {
                let text = std::mem::take(&mut para);
                if table.active() {
                    table.push_paragraph(text);
                } else if !text.trim().is_empty() {
                    // Body placeholders are emitted as bullets
                    let body = !notes
                        && is_placeholder
                        && !matches!(placeholder.as_deref(), Some("title" | "ctrTitle"));
                    let line = if body {
                        format!(
                            "{}{} {}",
                            "  ".repeat(level),
                            crate::lang::bullet(),
                            text.trim()
                        )
                    } else {
                        format!("{}{}", "  ".repeat(level), text.trim())
                    };
                    shape_lines.push(line);
                }
            }
            "sp" => {
                let lines = std::mem::take(&mut shape_lines);
                if lines.is_empty() || notes && placeholder.as_deref() != Some("body") {
                    return;
                }
                let is_title = matches!(placeholder.as_deref(), Some("title" | "ctrTitle"));
                if is_title && slide.title.is_none() {
                    slide.title = Some(lines.join(" "));
                } else {
                    slide.blocks.push(Block::Paragraph(lines.join("\n")));
                }
            }
            "tbl" | "tr" | "tc" => {
                if let Some(rows) = table.node(name, false) {
                    slide.blocks.push(Block::Table(rows.into()));
                }
            }
            _ => {}
        },
        Node::Text(t) if in_text => para.push_str(t),
        Node::Text(_) => {}
    })?;
    Ok(slide)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> std::path::PathBuf {
        // Files made with tests/fixtures/make_office.py
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(name)
    }

    #[test]
    fn docx_headings_lists_and_tables() {
        let doc = load_docx(&fixture("sample.docx")).unwrap();
        assert_eq!(
            doc.pages[0].blocks,
            vec![
                Block::Heading(1, "報告書".into()),
                Block::Heading(1, "概要".into()),
                Block::Paragraph(
                    "これは一段落目です。\n太字と普通\n\n・ 箇条書き一\n  ・ 箇条書き二".into()
                ),
                Block::Heading(2, "数字".into()),
                Block::Table(
                    vec![
                        vec!["項目".into(), "値".into()],
                        vec!["売上".into(), "100".into()],
                    ]
                    .into()
                ),
                Block::Image(0),
                Block::Paragraph("最後の段落".into()),
            ]
        );
        assert!(doc.images[0].starts_with(b"\x89PNG"));
    }

    #[test]
    fn pptx_slides_titles_tables_and_notes() {
        let doc = load_pptx(&fixture("sample.pptx")).unwrap();
        assert_eq!(doc.pages.len(), 2);
        assert_eq!(doc.pages[0].title.as_deref(), Some("スライド 1 はじめに"));
        assert_eq!(
            doc.pages[0].blocks,
            vec![
                Block::Paragraph("・ 一つ目の要点\n  ・ 詳細".into()),
                Block::Image(0),
                Block::Paragraph("ノート: 話すこと".into()),
            ]
        );
        assert_eq!(doc.images.len(), 1);
        assert!(doc.images[0].starts_with(b"\x89PNG"));
        assert_eq!(
            doc.pages[1].title.as_deref(),
            Some("スライド 2 表のスライド")
        );
        assert_eq!(
            doc.pages[1].blocks,
            vec![Block::Table(
                vec![vec!["A".into(), "B".into()], vec!["1".into(), "2".into()],].into()
            )]
        );
    }

    #[test]
    fn resolves_relative_targets() {
        assert_eq!(resolve("ppt", "slides/slide1.xml"), "ppt/slides/slide1.xml");
        assert_eq!(
            resolve("ppt/slides", "../notesSlides/notesSlide1.xml"),
            "ppt/notesSlides/notesSlide1.xml"
        );
        assert_eq!(resolve("ppt", "/ppt/media/a.png"), "ppt/media/a.png");
    }
}
