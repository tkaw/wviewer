//! EPUB (e-book) loader. Reads only books without DRM.
//!
//! An EPUB is a set of XHTML files in a ZIP. The package document (OPF) that `META-INF/container.xml` points to
//! holds the chapter order (spine), and the navigation document (EPUB 3 nav, EPUB 2 NCX) holds the contents.
//! In text display each chapter is one page; the GUI shows chapter XHTML as it is in a WebView.

use std::collections::HashMap;
use std::fs::File;
use std::io::{BufReader, Read, Seek};
use std::path::{Path, PathBuf};

use crate::document::{Block, Document, Page, image_placeholder};

use super::LoadError;
use super::ooxml::{Node, Package, local, resolve, walk};
use crate::lang::pick;

/// Limits on the number and size of images included in text display (so large books stay light).
const MAX_IMAGES: usize = 200;
const MAX_IMAGE_BYTES: usize = 64 << 20;

/// Font obfuscation alone is readable (the text is not encrypted).
const FONT_OBFUSCATION: [&str; 2] = [
    "http://www.idpf.org/2008/embedding",
    "http://ns.adobe.com/pdf/enc#RC",
];

/// Structure of a book.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Book {
    pub title: Option<String>,
    /// Chapters (paths in the ZIP), in reading order
    pub chapters: Vec<String>,
    pub toc: Vec<TocEntry>,
}

/// One entry of the contents.
#[derive(Debug, Clone, PartialEq)]
pub struct TocEntry {
    pub title: String,
    /// Chapter number (index into `Book::chapters`)
    pub chapter: usize,
    /// Place within the chapter (after `#`)
    pub fragment: Option<String>,
    /// Nesting depth (from 0)
    pub depth: usize,
}

impl Book {
    /// Title of chapter `i` (from the contents if there, otherwise the file name).
    pub fn chapter_title(&self, i: usize) -> String {
        self.toc
            .iter()
            .find(|t| t.chapter == i && t.fragment.is_none())
            .or_else(|| self.toc.iter().find(|t| t.chapter == i))
            .map(|t| t.title.clone())
            .unwrap_or_else(|| {
                let name = self.chapters.get(i).map(String::as_str).unwrap_or("");
                name.rsplit('/').next().unwrap_or(name).to_owned()
            })
    }
}

/// Read an EPUB for text display. Each chapter is one page.
pub fn load(path: &Path) -> Result<Document, LoadError> {
    let mut pkg = Package::new(BufReader::new(File::open(path)?))?;
    let book = read_book(&mut pkg)?;
    let mut doc = Document::default();
    let mut image_bytes = 0;
    for (i, chapter) in book.chapters.iter().enumerate() {
        let xml = pkg.read(chapter)?.unwrap_or_default();
        let dir = parent(chapter);
        let mut blocks = Vec::new();
        for item in xhtml_blocks(&xml) {
            match item {
                Item::Block(b) => blocks.push(b),
                Item::Image(src) => {
                    let name = decode(&resolve(dir, &src));
                    let bytes = if doc.images.len() < MAX_IMAGES && image_bytes < MAX_IMAGE_BYTES {
                        pkg.read_bytes(&name).ok().flatten()
                    } else {
                        None
                    };
                    match bytes {
                        Some(b) if image::guess_format(&b).is_ok() => {
                            image_bytes += b.len();
                            blocks.push(Block::Image(doc.images.len()));
                            doc.images.push(b);
                        }
                        _ => blocks.push(Block::Paragraph(image_placeholder().into())),
                    }
                }
            }
        }
        doc.pages.push(Page {
            title: Some(book.chapter_title(i)),
            blocks,
        });
    }
    if doc.pages.is_empty() {
        return Err(LoadError::Broken(tr!(
            "The EPUB has no chapters",
            "EPUB に章がありません"
        )));
    }
    Ok(doc)
}

/// Unpack an EPUB into `dest` and return the book structure (so the GUI can show chapters in a WebView).
///
/// `dest` must be an empty folder used only by us (`crate::tempdir`). Files inside are only ever newly created;
/// existing files and link targets are never written. Names with `..` or absolute paths are skipped, and the amount unpacked is limited.
#[cfg_attr(not(feature = "gui"), allow(dead_code))]
pub fn extract(path: &Path, dest: &Path) -> Result<Book, LoadError> {
    use super::limits::{MAX_ZIP_TOTAL, check_zip, too_large};
    check_zip(path)?;
    let file = File::open(path)?;
    let mut pkg = Package::new(BufReader::new(file))?;
    let book = read_book(&mut pkg)?;
    let mut zip = zip::ZipArchive::new(BufReader::new(File::open(path)?))
        .map_err(|e| LoadError::Broken(e.to_string()))?;
    let mut left = MAX_ZIP_TOTAL;
    for i in 0..zip.len() {
        let entry = zip
            .by_index(i)
            .map_err(|e| LoadError::Broken(e.to_string()))?;
        // Skip names that would write outside (`..` or absolute paths)
        let Some(rel) = entry.enclosed_name() else {
            continue;
        };
        let out = dest.join(rel);
        if entry.is_dir() {
            std::fs::create_dir_all(&out)?;
            continue;
        }
        if let Some(dir) = out.parent() {
            std::fs::create_dir_all(dir)?;
        }
        // Do not overwrite if the same name comes twice (or something was put there first)
        let Ok(mut f) = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&out)
        else {
            continue;
        };
        // Stop at the total limit even if the sizes written inside are lies
        let copied = std::io::copy(&mut entry.take(left + 1), &mut f)?;
        if copied > left {
            return Err(too_large(
                pick("Unpacked size", "展開した大きさ"),
                MAX_ZIP_TOTAL,
            ));
        }
        left -= copied;
    }
    Ok(book)
}

/// Path of a chapter file where it was unpacked.
#[cfg_attr(not(feature = "gui"), allow(dead_code))]
pub fn chapter_path(dest: &Path, chapter: &str) -> PathBuf {
    let mut p = dest.to_path_buf();
    for seg in chapter.split('/').filter(|s| !s.is_empty()) {
        p.push(seg);
    }
    p
}

/// Read the package document and the contents.
fn read_book<R: Read + Seek>(pkg: &mut Package<R>) -> Result<Book, LoadError> {
    check_drm(pkg)?;
    let container = pkg.read("META-INF/container.xml")?.ok_or_else(|| {
        LoadError::Broken(tr!(
            "META-INF/container.xml is missing",
            "META-INF/container.xml がありません"
        ))
    })?;
    let mut opf_path = None;
    let _ = walk(&container, |n| {
        if let Node::Start("rootfile", a) = n
            && opf_path.is_none()
        {
            opf_path = a.get("full-path").cloned();
        }
    });
    let opf_path = opf_path.ok_or_else(|| {
        LoadError::Broken(tr!(
            "The package document is missing",
            "パッケージ文書がありません"
        ))
    })?;
    let opf = pkg.read(&decode(&opf_path))?.ok_or_else(|| {
        LoadError::Broken(tr!("{opf_path} is missing", "{opf_path} がありません"))
    })?;
    let base = parent(&opf_path);

    let mut title = None;
    let mut in_title = false;
    // id -> (path, media type, properties)
    let mut manifest: HashMap<String, (String, String, String)> = HashMap::new();
    let mut spine = Vec::new();
    let mut ncx_id = None;
    let _ = walk(&opf, |n| match n {
        Node::Start(name, a) => match name {
            "title" if title.is_none() => in_title = true,
            "item" => {
                if let (Some(id), Some(href)) = (a.get("id"), a.get("href")) {
                    manifest.insert(
                        id.clone(),
                        (
                            decode(&resolve(base, strip_fragment(href))),
                            a.get("media-type").cloned().unwrap_or_default(),
                            a.get("properties").cloned().unwrap_or_default(),
                        ),
                    );
                }
            }
            "spine" => ncx_id = a.get("toc").cloned(),
            "itemref" => {
                if let Some(id) = a.get("idref") {
                    spine.push(id.clone());
                }
            }
            _ => {}
        },
        Node::Text(t) if in_title => {
            let t = t.trim();
            if !t.is_empty() {
                title = Some(t.to_owned());
            }
        }
        Node::End("title") => in_title = false,
        _ => {}
    });
    let chapters: Vec<String> = spine
        .iter()
        .filter_map(|id| manifest.get(id))
        .filter(|(_, media, _)| media.contains("html") || media.is_empty())
        .map(|(p, ..)| p.clone())
        .collect();

    let index: HashMap<&str, usize> = chapters
        .iter()
        .enumerate()
        .map(|(i, c)| (c.as_str(), i))
        .collect();
    let nav = manifest
        .values()
        .find(|(_, _, props)| props.split_whitespace().any(|p| p == "nav"))
        .map(|(p, ..)| p.clone());
    let mut toc = Vec::new();
    if let Some(nav) = nav
        && let Some(xml) = pkg.read(&nav)?
    {
        toc = nav_toc(&xml, parent(&nav), &index);
    }
    if toc.is_empty()
        && let Some((ncx, ..)) = ncx_id.and_then(|id| manifest.get(&id)).cloned()
        && let Some(xml) = pkg.read(&ncx)?
    {
        toc = ncx_toc(&xml, parent(&ncx), &index);
    }
    Ok(Book {
        title,
        chapters,
        toc,
    })
}

/// Report that the book cannot be read if its text is encrypted (DRM).
fn check_drm<R: Read + Seek>(pkg: &mut Package<R>) -> Result<(), LoadError> {
    if pkg.read("META-INF/rights.xml")?.is_some() {
        return Err(drm_error());
    }
    let Some(xml) = pkg.read("META-INF/encryption.xml")? else {
        return Ok(());
    };
    let mut encrypted = false;
    let _ = walk(&xml, |n| {
        if let Node::Start("EncryptionMethod", a) = n
            && let Some(alg) = a.get("Algorithm")
            && !FONT_OBFUSCATION.contains(&alg.as_str())
        {
            encrypted = true;
        }
    });
    if encrypted {
        return Err(drm_error());
    }
    Ok(())
}

fn drm_error() -> LoadError {
    LoadError::Broken(tr!(
        "EPUBs protected by DRM cannot be shown",
        "DRM で保護された EPUB は表示できません"
    ))
}

/// EPUB 3 contents (nested `<ol>` inside `<nav epub:type="toc">`).
fn nav_toc(xml: &str, base: &str, index: &HashMap<&str, usize>) -> Vec<TocEntry> {
    let mut toc = Vec::new();
    // Depth while inside the toc nav (counting nested navs)
    let mut nav_depth = 0usize;
    let mut in_toc = false;
    let mut ol = 0usize;
    let mut link: Option<(String, String)> = None;
    let mut skip = 0usize;
    let _ = walk(xml, |n| match n {
        Node::Start("nav", a) => {
            if in_toc {
                nav_depth += 1;
            } else if a
                .iter()
                .any(|(k, v)| local(k) == "type" && v.split_whitespace().any(|t| t == "toc"))
            {
                in_toc = true;
                nav_depth = 1;
            }
        }
        Node::End("nav") if in_toc => {
            nav_depth -= 1;
            if nav_depth == 0 {
                in_toc = false;
            }
        }
        Node::Start("ol", _) if in_toc => ol += 1,
        Node::End("ol") if in_toc => ol = ol.saturating_sub(1),
        Node::Start("a", a) if in_toc => {
            link = Some((a.get("href").cloned().unwrap_or_default(), String::new()));
        }
        Node::Start("rt" | "rp", _) => skip += 1,
        Node::End("rt" | "rp") => skip = skip.saturating_sub(1),
        Node::Text(t) if skip == 0 => {
            if let Some((_, title)) = &mut link {
                title.push_str(t);
            }
        }
        Node::End("a") => {
            if let Some((href, title)) = link.take() {
                push_entry(&mut toc, base, &href, &title, ol.saturating_sub(1), index);
            }
        }
        _ => {}
    });
    toc
}

/// EPUB 2 contents (nested navPoint in the NCX).
fn ncx_toc(xml: &str, base: &str, index: &HashMap<&str, usize>) -> Vec<TocEntry> {
    let mut toc = Vec::new();
    let mut depth = 0usize;
    let mut in_label = false;
    let mut label = String::new();
    let _ = walk(xml, |n| match n {
        Node::Start("navPoint", _) => {
            depth += 1;
            label.clear();
        }
        Node::End("navPoint") => depth = depth.saturating_sub(1),
        Node::Start("navLabel", _) => in_label = true,
        Node::End("navLabel") => in_label = false,
        Node::Text(t) if in_label => label.push_str(t),
        Node::Start("content", a) if depth > 0 => {
            if let Some(src) = a.get("src") {
                push_entry(&mut toc, base, src, &label, depth - 1, index);
            }
        }
        _ => {}
    });
    toc
}

fn push_entry(
    toc: &mut Vec<TocEntry>,
    base: &str,
    href: &str,
    title: &str,
    depth: usize,
    index: &HashMap<&str, usize>,
) {
    let (file, fragment) = match href.split_once('#') {
        Some((f, frag)) => (f, Some(decode(frag)).filter(|f| !f.is_empty())),
        None => (href, None),
    };
    let path = decode(&resolve(base, file));
    let Some(&chapter) = index.get(path.as_str()) else {
        return;
    };
    let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
    toc.push(TocEntry {
        title: if title.is_empty() {
            format!("{}", chapter + 1)
        } else {
            title
        },
        chapter,
        fragment,
        depth,
    });
}

/// Contents of a chapter.
enum Item {
    Block(Block),
    /// Images (paths relative to the chapter)
    Image(String),
}

/// Turn XHTML body into paragraphs, headings and so on. Ruby readings (rt) are dropped.
fn xhtml_blocks(xml: &str) -> Vec<Item> {
    struct State {
        out: Vec<Item>,
        text: String,
        heading: Option<u8>,
        /// Depth inside elements that are not read (head, script, style, rt)
        skip: usize,
        pre: usize,
        list: usize,
    }
    impl State {
        fn flush(&mut self) {
            let text = if self.pre > 0 {
                self.text.trim_matches('\n').to_owned()
            } else {
                self.text.split_whitespace().collect::<Vec<_>>().join(" ")
            };
            self.text.clear();
            if text.is_empty() {
                return;
            }
            let block = match self.heading {
                Some(level) => Block::Heading(level, text),
                None => Block::Paragraph(text),
            };
            self.out.push(Item::Block(block));
        }
    }
    let mut s = State {
        out: Vec::new(),
        text: String::new(),
        heading: None,
        skip: 0,
        pre: 0,
        list: 0,
    };
    // Even broken XHTML shows what could be read
    let _ = walk(xml, |n| match n {
        Node::Start(name, a) => match name {
            "head" | "script" | "style" | "rt" | "rp" | "title" => s.skip += 1,
            _ if s.skip > 0 => {}
            "br" => {
                if s.pre > 0 {
                    s.text.push('\n');
                } else {
                    s.flush();
                }
            }
            "img" | "image" => {
                let src = a
                    .iter()
                    .find(|(k, _)| matches!(local(k), "src" | "href"))
                    .map(|(_, v)| v.clone());
                if let Some(src) = src {
                    s.flush();
                    s.out.push(Item::Image(src));
                }
            }
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                s.flush();
                s.heading = name[1..].parse().ok();
            }
            "pre" => {
                s.flush();
                s.pre += 1;
            }
            "ul" | "ol" => {
                s.flush();
                s.list += 1;
            }
            "li" => {
                s.flush();
                s.text.push_str(&"  ".repeat(s.list.saturating_sub(1)));
                s.text.push_str(crate::lang::bullet());
            }
            n if is_block(n) => s.flush(),
            _ => {}
        },
        Node::End(name) => match name {
            "head" | "script" | "style" | "rt" | "rp" | "title" => {
                s.skip = s.skip.saturating_sub(1)
            }
            _ if s.skip > 0 => {}
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                s.flush();
                s.heading = None;
            }
            "pre" => {
                s.flush();
                s.pre = s.pre.saturating_sub(1);
            }
            "ul" | "ol" => {
                s.flush();
                s.list = s.list.saturating_sub(1);
            }
            n if n == "li" || is_block(n) => s.flush(),
            _ => {}
        },
        Node::Text(t) if s.skip == 0 => s.text.push_str(t),
        Node::Text(_) => {}
    });
    s.flush();
    s.out
}

fn is_block(name: &str) -> bool {
    matches!(
        name,
        "p" | "div"
            | "section"
            | "article"
            | "aside"
            | "header"
            | "footer"
            | "blockquote"
            | "figure"
            | "figcaption"
            | "table"
            | "tr"
            | "dt"
            | "dd"
            | "hr"
            | "body"
    )
}

/// Directory part of a path in the ZIP.
fn parent(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(d, _)| d)
}

fn strip_fragment(href: &str) -> &str {
    href.split_once('#').map_or(href, |(f, _)| f)
}

/// Decode %XX in a URL.
fn decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && let Some(v) = s
                .get(i + 1..i + 3)
                .and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(v);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::{Cursor, Write};

    /// Build a small EPUB 3 for tests.
    pub(crate) fn sample_epub(encrypted: bool) -> Vec<u8> {
        let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let opt = zip::write::SimpleFileOptions::default();
        let mut add = |name: &str, body: &str| {
            w.start_file(name, opt).unwrap();
            w.write_all(body.as_bytes()).unwrap();
        };
        add("mimetype", "application/epub+zip");
        add(
            "META-INF/container.xml",
            r#"<?xml version="1.0"?><container xmlns="urn:oasis:names:tc:opendocument:xmlns:container" version="1.0"><rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#,
        );
        if encrypted {
            add(
                "META-INF/encryption.xml",
                r#"<encryption xmlns="urn:oasis:names:tc:opendocument:xmlns:container" xmlns:enc="http://www.w3.org/2001/04/xmlenc#"><enc:EncryptedData><enc:EncryptionMethod Algorithm="http://www.w3.org/2001/04/xmlenc#aes128-cbc"/></enc:EncryptedData></encryption>"#,
            );
        }
        add(
            "OEBPS/content.opf",
            r#"<?xml version="1.0"?><package xmlns="http://www.idpf.org/2007/opf" version="3.0"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>テストの本</dc:title></metadata>
<manifest><item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>
<item id="c1" href="text/ch%201.xhtml" media-type="application/xhtml+xml"/>
<item id="c2" href="text/ch2.xhtml" media-type="application/xhtml+xml"/>
<item id="css" href="style.css" media-type="text/css"/></manifest>
<spine><itemref idref="c1"/><itemref idref="c2"/></spine></package>"#,
        );
        add(
            "OEBPS/nav.xhtml",
            r#"<?xml version="1.0"?><html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops"><body><nav epub:type="toc"><ol><li><a href="text/ch%201.xhtml">第一章</a><ol><li><a href="text/ch%201.xhtml#s2">第一章 その二</a></li></ol></li><li><a href="text/ch2.xhtml"><ruby>吾輩<rt>わがはい</rt></ruby>の章</a></li></ol></nav><nav epub:type="landmarks"><ol><li><a href="text/ch2.xhtml">本文</a></li></ol></nav></body></html>"#,
        );
        add(
            "OEBPS/text/ch 1.xhtml",
            r#"<?xml version="1.0"?><html xmlns="http://www.w3.org/1999/xhtml"><head><title>t</title><style>p{}</style></head><body><h1>第一章</h1><p>最初の&nbsp;段落。<ruby>漢字<rt>かんじ</rt></ruby>を読む。</p><p id="s2">二つ目<br/>の段落</p><ul><li>項目A</li></ul></body></html>"#,
        );
        add(
            "OEBPS/text/ch2.xhtml",
            r#"<?xml version="1.0"?><html xmlns="http://www.w3.org/1999/xhtml"><body><h2>第二章</h2><p>吾輩は猫である。<a href="ch%201.xhtml#s2">戻る</a></p></body></html>"#,
        );
        add("OEBPS/style.css", "p { color: red }");
        w.finish().unwrap().into_inner()
    }

    fn write_temp(name: &str, bytes: &[u8]) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("wviewer-epub-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("book.epub");
        std::fs::write(&p, bytes).unwrap();
        p
    }

    #[test]
    fn reads_chapters_toc_and_text() {
        let p = write_temp("load", &sample_epub(false));
        let doc = load(&p).unwrap();
        assert_eq!(doc.pages.len(), 2);
        assert_eq!(doc.pages[0].title.as_deref(), Some("第一章"));
        assert_eq!(doc.pages[1].title.as_deref(), Some("吾輩の章"));
        assert_eq!(
            doc.pages[0].blocks,
            vec![
                Block::Heading(1, "第一章".into()),
                Block::Paragraph("最初の 段落。漢字を読む。".into()),
                Block::Paragraph("二つ目".into()),
                Block::Paragraph("の段落".into()),
                Block::Paragraph("・項目A".into()),
            ]
        );
        assert_eq!(
            doc.pages[1].blocks[1],
            Block::Paragraph("吾輩は猫である。戻る".into())
        );
        let _ = std::fs::remove_dir_all(p.parent().unwrap());
    }

    #[test]
    fn extracts_for_the_gui() {
        let p = write_temp("extract", &sample_epub(false));
        let dest = p.parent().unwrap().join("x");
        let book = extract(&p, &dest).unwrap();
        assert_eq!(book.title.as_deref(), Some("テストの本"));
        assert_eq!(
            book.chapters,
            vec!["OEBPS/text/ch 1.xhtml", "OEBPS/text/ch2.xhtml"]
        );
        assert_eq!(book.toc.len(), 3);
        assert_eq!(book.toc[1].fragment.as_deref(), Some("s2"));
        assert_eq!(book.toc[1].depth, 1);
        assert!(chapter_path(&dest, &book.chapters[0]).is_file());
        assert!(dest.join("OEBPS/style.css").is_file());
        let _ = std::fs::remove_dir_all(p.parent().unwrap());
    }

    #[test]
    fn drm_protected_books_are_refused() {
        let p = write_temp("drm", &sample_epub(true));
        let e = load(&p).unwrap_err().to_string();
        assert!(e.contains("DRM"), "{e}");
        let _ = std::fs::remove_dir_all(p.parent().unwrap());
    }
}
