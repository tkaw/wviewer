//! Math formulas in Markdown.
//!
//! RaTeX (a Rust port of KaTeX) turns the LaTeX source into boxes when the document is split into items, on the
//! loading thread. Drawing then only places glyphs of the KaTeX fonts, rules and a few outlines, at any zoom.
//! Nothing is downloaded and no script runs.
//!
//! In a line of text a formula is one invisible character that says which formula it is, followed by a no-break space
//! as wide as the formula. So egui wraps, selects and searches the line as usual, and the formula is drawn over the space.
//! On copy, the pair becomes the LaTeX source again (`CopySource`).
//!
//! What cannot be read, or is over the limits below, stays as its source.

use std::collections::HashMap;
use std::ops::Range;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align, Color32, ColorImage, FontData, FontFamily, FontId, Galley, Painter, Pos2, Rect,
    TextFormat, TextureHandle, TextureOptions, Ui, pos2, text::LayoutJob, vec2,
};
use ratex_types::{DisplayItem, PathCommand};

/// Longest source of one formula (bytes).
const MAX_SOURCE: usize = 16 * 1024;
/// Most parts (glyphs, rules, outlines) in one formula, and in all formulas of a document.
const MAX_SHAPES: usize = 10_000;
const MAX_ALL_SHAPES: usize = 1_000_000;
/// Largest formula (em).
const MAX_SIZE: f64 = 1000.0;
/// Time for all formulas of a document. Thousands of ordinary formulas take a fraction of a second.
const MAX_TIME: Duration = Duration::from_secs(3);
/// Largest side of an outline drawn as a picture (pixels). Larger ones are stretched.
const MAX_OUTLINE: f32 = 4096.0;
/// How many outlines to keep as textures.
const MAX_TEXTURES: usize = 512;

/// Size of formulas relative to the text around them (KaTeX fonts look small next to screen fonts).
const SCALE: f32 = 1.15;
/// A formula wider than the window shrinks this far. A still wider one is viewed by scrolling sideways.
const MIN_SHRINK: f32 = 0.7;
/// Thickness of lines through or around a formula, such as `\cancel` (em).
const LINE: f32 = 0.046;

/// The formula number `n` is written in a line as the character `MARK + n` (the last private use plane).
const MARK: u32 = 0x10_0000;
const MAX_FORMULAS: usize = 0xFFFE;
/// Takes up the width of the formula. Lines do not break after it, so punctuation stays with the formula.
const SPACE: char = '\u{A0}';

/// The KaTeX fonts, by the names RaTeX uses.
const FONTS: [&str; 19] = [
    "AMS-Regular",
    "Caligraphic-Regular",
    "Fraktur-Regular",
    "Fraktur-Bold",
    "Main-Bold",
    "Main-BoldItalic",
    "Main-Italic",
    "Main-Regular",
    "Math-BoldItalic",
    "Math-Italic",
    "SansSerif-Bold",
    "SansSerif-Italic",
    "SansSerif-Regular",
    "Script-Regular",
    "Size1-Regular",
    "Size2-Regular",
    "Size3-Regular",
    "Size4-Regular",
    "Typewriter-Regular",
];
const MAIN: usize = 7;

fn family(font: usize) -> FontFamily {
    FontFamily::Name(format!("KaTeX_{}", FONTS[font]).into())
}

/// Add the KaTeX fonts to egui. Called only once a document has a formula, so that others start without them.
/// Returns false while egui has not taken them in yet (they come with the next frame).
pub fn add_fonts(ctx: &egui::Context) -> bool {
    if ctx.fonts(|f| f.definitions().families.contains_key(&family(MAIN))) {
        return true;
    }
    let mut fonts = ctx.fonts(|f| f.definitions().clone());
    let fallback = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    for (i, name) in FONTS.iter().enumerate() {
        let file = format!("KaTeX_{name}");
        let Some(data) = ratex_katex_fonts::ttf_bytes(&format!("{file}.ttf")) else {
            continue;
        };
        let data = match data {
            std::borrow::Cow::Borrowed(b) => FontData::from_static(b),
            std::borrow::Cow::Owned(b) => FontData::from_owned(b),
        };
        fonts.font_data.insert(file.clone(), Arc::new(data));
        let mut list = vec![file];
        list.extend(fallback.iter().cloned());
        fonts.families.insert(family(i), list);
    }
    ctx.set_fonts(fonts);
    ctx.fonts(|f| f.definitions().families.contains_key(&family(MAIN)))
}

/// Points of an outline, in em from the left end of the baseline (y goes down).
type Contour = Vec<[f32; 2]>;

#[derive(Debug, Clone, PartialEq)]
enum Shape {
    Glyph {
        pos: [f32; 2],
        scale: f32,
        /// Index into `FONTS`. None for characters the KaTeX fonts lack (drawn in the text font)
        font: Option<u8>,
        chr: char,
        color: Option<Color32>,
    },
    Rule {
        min: [f32; 2],
        size: [f32; 2],
        color: Option<Color32>,
    },
    Outline {
        contours: Vec<Contour>,
        fill: bool,
        color: Option<Color32>,
    },
}

/// A formula ready to draw. Sizes are in em.
#[derive(Debug, Clone, PartialEq)]
pub struct Formula {
    pub source: String,
    pub width: f32,
    /// Above and below the baseline
    height: f32,
    depth: f32,
    shapes: Vec<Shape>,
}

/// A formula in a line of text.
#[derive(Debug, Clone, PartialEq)]
pub struct Placed {
    /// Bytes of the source in the line
    pub range: Range<usize>,
    /// Index into the formulas of the document
    pub formula: usize,
}

/// Lays out the formulas of a document. The same source is laid out once.
pub struct Typesetter {
    pub formulas: Vec<Formula>,
    known: HashMap<(String, bool), Option<usize>>,
    shapes: usize,
    started: Instant,
}

impl Typesetter {
    pub fn new() -> Self {
        Typesetter {
            formulas: Vec::new(),
            known: HashMap::new(),
            shapes: 0,
            started: Instant::now(),
        }
    }

    /// Lay out `source` (with the `$` or `$$` around it). None if it has to stay as it is.
    pub fn add(&mut self, source: &str, display: bool) -> Option<usize> {
        let key = (source.to_owned(), display);
        if let Some(&known) = self.known.get(&key) {
            return known;
        }
        let over = self.formulas.len() >= MAX_FORMULAS
            || self.shapes >= MAX_ALL_SHAPES
            || self.started.elapsed() > MAX_TIME;
        let formula = if over { None } else { typeset(source, display) };
        let index = formula.map(|f| {
            self.shapes += f.shapes.len();
            self.formulas.push(f);
            self.formulas.len() - 1
        });
        self.known.insert(key, index);
        index
    }
}

fn typeset(source: &str, display: bool) -> Option<Formula> {
    let marks = if display { "$$" } else { "$" };
    let latex = source.strip_prefix(marks)?.strip_suffix(marks)?;
    // A formula must not hide characters that the text would show as symbols
    let hidden = |c: char| !matches!(c, '\n' | '\r' | '\t') && is_hidden(c);
    if latex.len() > MAX_SOURCE || latex.chars().any(hidden) {
        return None;
    }
    // Keep the viewer running if the library panics on a strange formula
    let list = catch_unwind(AssertUnwindSafe(|| {
        let nodes = ratex_parser::parse(latex).ok()?;
        let options = ratex_layout::LayoutOptions {
            style: if display {
                ratex_types::MathStyle::Display
            } else {
                ratex_types::MathStyle::Text
            },
            ..Default::default()
        };
        let boxes = ratex_layout::layout(&nodes, &options);
        ratex_layout::validate_layout(&boxes).ok()?;
        Some(ratex_layout::to_display_list(&boxes))
    }))
    .ok()??;

    let sane = |v: f64| v.is_finite() && v.abs() <= MAX_SIZE;
    if list.items.is_empty()
        || list.items.len() > MAX_SHAPES
        || ![list.width, list.height, list.depth].into_iter().all(sane)
        || list.width <= 0.0
    {
        return None;
    }
    let shapes = list
        .items
        .iter()
        .map(|item| shape(item, list.height))
        .collect::<Option<Vec<_>>>()?;
    Some(Formula {
        source: source.to_owned(),
        width: list.width as f32,
        height: list.height as f32,
        depth: list.depth as f32,
        shapes,
    })
}

fn is_hidden(c: char) -> bool {
    crate::sanitize::needs(c.encode_utf8(&mut [0; 4]))
}

/// Turn one drawing instruction into ours. None if it cannot be shown as it should.
fn shape(item: &DisplayItem, baseline: f64) -> Option<Shape> {
    let at = |x: f64, y: f64| [x as f32, (y - baseline) as f32];
    // Black is the color of the text around it (white in the dark theme)
    let tint = |c: &ratex_types::Color| {
        let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        (*c != ratex_types::Color::BLACK)
            .then(|| Color32::from_rgba_unmultiplied(byte(c.r), byte(c.g), byte(c.b), byte(c.a)))
    };
    Some(match item {
        DisplayItem::GlyphPath {
            x,
            y,
            scale,
            font,
            char_code,
            color,
        } => {
            let chr = char::from_u32(*char_code)?;
            // `\char` can name any character
            if is_hidden(chr) {
                return None;
            }
            Shape::Glyph {
                pos: at(*x, *y),
                scale: *scale as f32,
                font: FONTS.iter().position(|f| f == font).map(|i| i as u8),
                chr,
                color: tint(color),
            }
        }
        // `y` is the middle of the line
        DisplayItem::Line {
            x,
            y,
            width,
            thickness,
            color,
            ..
        } => Shape::Rule {
            min: at(*x, *y - thickness / 2.0),
            size: [*width as f32, *thickness as f32],
            color: tint(color),
        },
        DisplayItem::Rect {
            x,
            y,
            width,
            height,
            color,
        } => Shape::Rule {
            min: at(*x, *y),
            size: [*width as f32, *height as f32],
            color: tint(color),
        },
        DisplayItem::Path {
            x,
            y,
            commands,
            fill,
            color,
        } => Shape::Outline {
            contours: flatten(commands, at(*x, *y)),
            fill: *fill,
            color: tint(color),
        },
    })
}

/// Turn curves into short straight lines.
fn flatten(commands: &[PathCommand], origin: [f32; 2]) -> Vec<Contour> {
    const STEPS: usize = 8;
    let at = |x: f64, y: f64| [origin[0] + x as f32, origin[1] + y as f32];
    let mut contours: Vec<Contour> = Vec::new();
    for command in commands {
        if let PathCommand::MoveTo { x, y } = *command {
            contours.push(vec![at(x, y)]);
            continue;
        }
        let Some(contour) = contours.last_mut() else {
            continue;
        };
        let from = contour[contour.len() - 1];
        // A quadratic curve is a cubic one with its control points at two thirds of the way
        let (c1, c2, to) = match *command {
            PathCommand::MoveTo { .. } => continue,
            PathCommand::LineTo { x, y } => {
                contour.push(at(x, y));
                continue;
            }
            PathCommand::Close => {
                contour.push(contour[0]);
                continue;
            }
            PathCommand::CubicTo {
                x1,
                y1,
                x2,
                y2,
                x,
                y,
            } => (at(x1, y1), at(x2, y2), at(x, y)),
            PathCommand::QuadTo { x1, y1, x, y } => {
                let (c, to) = (at(x1, y1), at(x, y));
                let mid = |p: [f32; 2]| [0, 1].map(|i| p[i] + (c[i] - p[i]) * 2.0 / 3.0);
                (mid(from), mid(to), to)
            }
        };
        for step in 1..=STEPS {
            let t = step as f32 / STEPS as f32;
            let u = 1.0 - t;
            contour.push([0, 1].map(|i| {
                u * u * u * from[i]
                    + 3.0 * u * u * t * c1[i]
                    + 3.0 * u * t * t * c2[i]
                    + t * t * t * to[i]
            }));
        }
    }
    contours
}

/// How much of each pixel the outline covers (0 to 255), in rows. Overlapping parts count as inside (nonzero rule).
fn coverage(contours: &[Contour], width: usize, height: usize) -> Vec<u8> {
    /// Lines looked at in each row of pixels
    const SUB: usize = 5;
    let mut crossings: Vec<Vec<(f32, i32)>> = vec![Vec::new(); height * SUB];
    for contour in contours {
        let closing = contour.last().into_iter().chain(contour.first());
        let edges = contour.windows(2).map(|w| (w[0], w[1]));
        let last = closing.copied().collect::<Vec<_>>();
        for (a, b) in edges.chain(last.windows(2).map(|w| (w[0], w[1]))) {
            let (top, bottom, dir) = if a[1] < b[1] { (a, b, 1) } else { (b, a, -1) };
            // Sample lines are at (i + 0.5) / SUB
            let line = |y: f32| (y * SUB as f32 - 0.5).ceil().max(0.0) as usize;
            for i in line(top[1])..line(bottom[1]).min(crossings.len()) {
                let y = (i as f32 + 0.5) / SUB as f32;
                let t = (y - top[1]) / (bottom[1] - top[1]);
                crossings[i].push((top[0] + (bottom[0] - top[0]) * t, dir));
            }
        }
    }
    let mut out = Vec::with_capacity(width * height);
    let mut row = vec![0.0f32; width];
    for lines in crossings.chunks_mut(SUB) {
        row.fill(0.0);
        for line in lines {
            line.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut winding = 0;
            for pair in line.windows(2) {
                winding += pair[0].1;
                let (from, to) = (pair[0].0.max(0.0), pair[1].0.min(width as f32));
                if winding == 0 || from >= to {
                    continue;
                }
                for (x, covered) in row
                    .iter_mut()
                    .enumerate()
                    .take(to.ceil() as usize)
                    .skip(from as usize)
                {
                    *covered += (to.min(x as f32 + 1.0) - from.max(x as f32)).max(0.0);
                }
            }
        }
        out.extend(
            row.iter()
                .map(|c| (c / SUB as f32 * 255.0).round().min(255.0) as u8),
        );
    }
    out
}

/// A line of text with formulas in it.
pub struct Line<'a> {
    pub text: &'a str,
    pub placed: &'a [Placed],
    pub font: &'a FontId,
    pub color: Color32,
    /// Where to wrap. Wider formulas shrink a little (`MIN_SHRINK`)
    pub width: f32,
    /// Matches of the search in `text`, and their background
    pub marks: (&'a [Range<usize>], Color32),
}

/// Middle of a text row to its baseline.
fn baseline_offset(ui: &Ui, font: &FontId) -> (f32, f32) {
    let galley =
        ui.fonts_mut(|f| f.layout_no_wrap("0".to_owned(), font.clone(), Color32::PLACEHOLDER));
    let row = &galley.rows[0];
    (row.glyphs[0].pos.y - row.size.y / 2.0, row.size.y)
}

impl Line<'_> {
    /// Lay out the line, leaving room for the formulas. The fonts must be there (`add_fonts`).
    pub fn layout(&self, ui: &Ui, formulas: &[Formula]) -> Arc<Galley> {
        let (to_baseline, row) = baseline_offset(ui, self.font);
        let mut job = LayoutJob::default();
        // A formula wider than the window must not be cut from its mark, so such a line wraps at the formula's width
        let widest = self.placed.iter().map(|p| &formulas[p.formula]);
        let widest = widest
            .map(|f| f.width * self.size_of(f))
            .fold(0.0, f32::max);
        job.wrap.max_width = self.width.max(widest + 2.0);
        // Everything is centered in its row, so the baseline is at the same distance from the middle
        let format = TextFormat {
            valign: Align::Center,
            ..TextFormat::simple(self.font.clone(), self.color)
        };
        // Width of the no-break space per point of font size
        let space =
            ui.fonts_mut(|f| f.glyph_width(&FontId::new(100.0, family(MAIN)), SPACE)) / 100.0;
        let mut at = 0;
        let mut pieces = Vec::new();
        for p in self.placed {
            pieces.push((at..p.range.start, None));
            pieces.push((p.range.clone(), Some(p.formula)));
            at = p.range.end;
        }
        pieces.push((at..self.text.len(), None));
        for (range, formula) in pieces {
            let Some(n) = formula else {
                self.append_text(&mut job, range, &format);
                continue;
            };
            let f = &formulas[n];
            let size = self.size_of(f);
            let above = f.height * size - to_baseline;
            let below = f.depth * size + to_baseline;
            let blank = TextFormat {
                line_height: Some((2.0 * above.max(below) + 2.0).max(row)),
                valign: Align::Center,
                ..TextFormat::simple(
                    FontId::new(1.0, self.font.family.clone()),
                    Color32::TRANSPARENT,
                )
            };
            let mark = char::from_u32(MARK + n as u32).unwrap_or(SPACE);
            job.append(mark.encode_utf8(&mut [0; 4]), 0.0, blank.clone());
            let wide = TextFormat {
                font_id: FontId::new(f.width * size / space, family(MAIN)),
                ..blank
            };
            job.append(SPACE.encode_utf8(&mut [0; 4]), 0.0, wide);
        }
        ui.fonts_mut(|f| f.layout_job(job))
    }

    /// Points per em to show the formula with.
    fn size_of(&self, f: &Formula) -> f32 {
        let full = self.font.size * SCALE;
        // 2 points less than the window, for the mark in front
        full.min(((self.width - 2.0) / f.width).max(full * MIN_SHRINK))
    }

    /// Add the text between formulas, with the search matches marked.
    fn append_text(&self, job: &mut LayoutJob, range: Range<usize>, format: &TextFormat) {
        let mut at = range.start;
        for m in self.marks.0 {
            let (start, end) = (m.start.clamp(at, range.end), m.end.clamp(at, range.end));
            if start < end {
                job.append(&self.text[at..start], 0.0, format.clone());
                let marked = TextFormat {
                    color: Color32::BLACK,
                    background: self.marks.1,
                    ..format.clone()
                };
                job.append(&self.text[start..end], 0.0, marked);
                at = end;
            }
        }
        job.append(&self.text[at..range.end], 0.0, format.clone());
    }

    /// Draw the formulas over the room left for them in `galley` (from `layout`), whose top left is at `pos`.
    pub fn paint(
        &self,
        painter: &Painter,
        ui: &Ui,
        galley: &Galley,
        pos: Pos2,
        formulas: &[Formula],
        outlines: &mut Outlines,
    ) {
        let (to_baseline, _) = baseline_offset(ui, self.font);
        let mut placed = self.placed.iter();
        for row in &galley.rows {
            for pair in row.glyphs.windows(2) {
                if formula_number(pair[0].chr).is_none() || pair[1].chr != SPACE {
                    continue;
                }
                let Some(p) = placed.next() else {
                    return;
                };
                let f = &formulas[p.formula];
                let size = pair[1].advance_width / f.width;
                let left = pos + row.pos.to_vec2() + vec2(pair[1].pos.x, 0.0);
                let baseline = left.y + row.size.y / 2.0 + to_baseline;
                let hit = |m: &Range<usize>| m.start < p.range.end && p.range.start < m.end;
                let color = if self.marks.0.iter().any(hit) {
                    let area = Rect::from_min_max(
                        pos2(left.x, baseline - f.height * size),
                        pos2(left.x + f.width * size, baseline + f.depth * size),
                    );
                    painter.rect_filled(area.expand(1.0), 0.0, self.marks.1);
                    Color32::BLACK
                } else {
                    self.color
                };
                let origin = pos2(left.x, baseline);
                f.paint(painter, origin, size, color, p.formula, outlines);
            }
        }
    }
}

/// Which formula a character in a laid out line stands for.
fn formula_number(c: char) -> Option<usize> {
    (c as u32).checked_sub(MARK).map(|n| n as usize)
}

/// Outlines drawn as pictures, kept while the document is shown at the same size.
#[derive(Default)]
pub struct Outlines(HashMap<(usize, usize, [usize; 2]), TextureHandle>);

impl Outlines {
    pub fn clear(&mut self) {
        self.0.clear();
    }
}

impl Formula {
    /// Draw with the left end of the baseline at `origin`. `size` is points per em.
    fn paint(
        &self,
        painter: &Painter,
        origin: Pos2,
        size: f32,
        text_color: Color32,
        number: usize,
        outlines: &mut Outlines,
    ) {
        let at = |p: [f32; 2]| origin + vec2(p[0], p[1]) * size;
        let pixels = painter.pixels_per_point();
        for (i, shape) in self.shapes.iter().enumerate() {
            match shape {
                Shape::Glyph {
                    pos,
                    scale,
                    font,
                    chr,
                    color,
                } => {
                    let family = font.map_or(FontFamily::Proportional, |f| family(f as usize));
                    let galley = painter.layout_no_wrap(
                        chr.to_string(),
                        FontId::new(size * scale, family),
                        color.unwrap_or(text_color),
                    );
                    let Some(row) = galley.rows.first() else {
                        continue;
                    };
                    let up = row.pos.y + row.glyphs.first().map_or(0.0, |g| g.pos.y);
                    painter.galley(at(*pos) - vec2(0.0, up), galley, text_color);
                }
                Shape::Rule {
                    min,
                    size: extent,
                    color,
                } => {
                    // An invisible strut, as in `\vdots`
                    if extent[0] <= 0.0 || extent[1] <= 0.0 {
                        continue;
                    }
                    // Thin lines stay visible: at least one pixel, on whole pixels
                    let snap = |v: f32| (v * pixels).round() / pixels;
                    let min = at(*min);
                    let min = pos2(snap(min.x), snap(min.y));
                    let extent = vec2(extent[0], extent[1]) * size;
                    let extent = vec2(
                        snap(extent.x).max(1.0 / pixels),
                        snap(extent.y).max(1.0 / pixels),
                    );
                    painter.rect_filled(
                        Rect::from_min_size(min, extent),
                        0.0,
                        color.unwrap_or(text_color),
                    );
                }
                Shape::Outline {
                    contours,
                    fill: false,
                    color,
                } => {
                    let stroke = egui::Stroke::new(
                        (LINE * size).max(1.0 / pixels),
                        color.unwrap_or(text_color),
                    );
                    for contour in contours {
                        painter.line(contour.iter().map(|&p| at(p)).collect(), stroke);
                    }
                }
                Shape::Outline {
                    contours,
                    fill: true,
                    color,
                } => {
                    let Some(area) = self.outline_area(contours) else {
                        continue;
                    };
                    let area = Rect::from_min_max(at(area[0]), at(area[1]));
                    // Whole pixels, with one to spare for soft edges
                    let min = (area.min.to_vec2() * pixels).floor() - vec2(1.0, 1.0);
                    let extent = (area.max.to_vec2() * pixels).ceil() + vec2(1.0, 1.0) - min;
                    let picture = extent.min(vec2(MAX_OUTLINE, MAX_OUTLINE));
                    let dims = [picture.x as usize, picture.y as usize];
                    if outlines.0.len() >= MAX_TEXTURES {
                        outlines.clear();
                    }
                    let texture = outlines.0.entry((number, i, dims)).or_insert_with(|| {
                        let stretch = picture / extent;
                        let contours: Vec<Contour> = contours
                            .iter()
                            .map(|c| {
                                c.iter()
                                    .map(|&p| {
                                        let p = (at(p).to_vec2() * pixels - min) * stretch;
                                        [p.x, p.y]
                                    })
                                    .collect()
                            })
                            .collect();
                        let alpha = coverage(&contours, dims[0], dims[1]);
                        let image = ColorImage::new(
                            dims,
                            alpha.into_iter().map(Color32::from_white_alpha).collect(),
                        );
                        painter
                            .ctx()
                            .load_texture("wviewer-math", image, TextureOptions::LINEAR)
                    });
                    painter.image(
                        texture.id(),
                        Rect::from_min_size((min / pixels).to_pos2(), extent / pixels),
                        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                        color.unwrap_or(text_color),
                    );
                }
            }
        }
    }

    /// Bounds of an outline, cut to the surroundings of the formula (stretched arrows can be drawn from longer ones).
    fn outline_area(&self, contours: &[Contour]) -> Option<[[f32; 2]; 2]> {
        let mut min = [f32::INFINITY; 2];
        let mut max = [f32::NEG_INFINITY; 2];
        for p in contours.iter().flatten() {
            for i in [0, 1] {
                min[i] = min[i].min(p[i]);
                max[i] = max[i].max(p[i]);
            }
        }
        let from = [min[0].max(-1.0), min[1].max(-self.height - 1.0)];
        let to = [max[0].min(self.width + 1.0), max[1].min(self.depth + 1.0)];
        (from[0] < to[0] && from[1] < to[1]).then_some([from, to])
    }
}

/// Puts the LaTeX source in place of the characters that stand for formulas when text is copied.
pub struct CopySource(Arc<Mutex<Arc<super::view::View>>>);

impl CopySource {
    /// Register with egui. The document shown goes into the returned place.
    pub fn register(ctx: &egui::Context) -> Arc<Mutex<Arc<super::view::View>>> {
        let shown = Arc::new(Mutex::new(Arc::default()));
        ctx.add_plugin(CopySource(Arc::clone(&shown)));
        shown
    }
}

impl egui::Plugin for CopySource {
    fn debug_name(&self) -> &'static str {
        "wviewer-math-copy"
    }

    fn output_hook(&mut self, _ctx: &egui::Context, output: &mut egui::FullOutput) {
        for command in &mut output.platform_output.commands {
            if let egui::OutputCommand::CopyText(text) = command
                && let Ok(view) = self.0.lock()
                && !view.formulas.is_empty()
            {
                *text = with_source(text, &view.formulas);
            }
        }
    }
}

fn with_source(text: &str, formulas: &[Formula]) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match formula_number(c).and_then(|n| formulas.get(n)) {
            Some(f) if chars.peek().is_none_or(|&next| next == SPACE) => {
                chars.next();
                out.push_str(&f.source);
            }
            _ => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn common_formulas_are_laid_out() {
        for latex in [
            r"E = mc^2",
            r"\frac{-b \pm \sqrt{b^2 - 4ac}}{2a}",
            r"\int_0^\infty e^{-x^2}\,dx = \frac{\sqrt{\pi}}{2}",
            r"\begin{pmatrix} a & b \\ c & d \end{pmatrix}",
            r"\begin{aligned} a &= b \\ c &= d \end{aligned}",
            r"f(x) = \begin{cases} 1 & x > 0 \\ 0 & \text{それ以外} \end{cases}",
            r"\mathbb{R}, \mathcal{L}, \mathfrak{g}, \mathrm{d}x",
        ] {
            let f = typeset(&format!("$${latex}$$"), true).unwrap_or_else(|| panic!("{latex}"));
            assert!(f.width > 1.0 && f.height > 0.0, "{latex}");
        }
        // Display math is larger
        let sum = |display| {
            let marks = if display { "$$" } else { "$" };
            let f = typeset(&format!(r"{marks}\sum_{{i=1}}^n i{marks}"), display).unwrap();
            f.height + f.depth
        };
        assert!(sum(true) > sum(false));
    }

    #[test]
    fn formulas_that_cannot_be_shown_stay_as_source() {
        let deep = format!("${}x{}$", "{".repeat(100_000), "}".repeat(100_000));
        let nested = format!("${}x{}$", r"\sqrt{".repeat(2_000), "}".repeat(2_000));
        for source in [
            r"$\frac{a$",
            r"$\unknowncommand$",
            r"$\def\a{\a\a}\a$",
            r"$\rule{99999em}{99999em}$",
            "$a\u{202E}b$",
            "$a\u{200B}b$",
            r#"$\char"202E$"#,
            deep.as_str(),
            nested.as_str(),
        ] {
            assert_eq!(
                typeset(source, false),
                None,
                "{}",
                &source[..source.len().min(40)]
            );
        }
    }

    #[test]
    fn every_font_is_built_in() {
        for name in FONTS {
            assert!(ratex_katex_fonts::ttf_bytes(&format!("KaTeX_{name}.ttf")).is_some());
        }
        assert_eq!(FONTS[MAIN], "Main-Regular");
    }

    #[test]
    fn the_same_formula_is_laid_out_once() {
        let mut t = Typesetter::new();
        let first = t.add("$x$", false);
        assert_eq!(first, Some(0));
        assert_eq!(t.add("$y$", false), Some(1));
        assert_eq!(t.add("$x$", false), first);
        assert_eq!(t.add(r"$\oops$", false), None);
        assert_eq!(t.formulas.len(), 2);
    }

    #[test]
    fn outlines_cover_their_inside() {
        // A square from 1 to 3 with a hole drawn the other way round, and half pixels at the right
        let square = |a: f32, b: f32| vec![[a, a], [b, a], [b, b], [a, b], [a, a]];
        let mut hole = square(1.0, 2.0);
        hole.reverse();
        let all = coverage(&[square(0.0, 3.0), hole], 4, 3);
        #[rustfmt::skip]
        assert_eq!(all, [
            255, 255, 255, 0,
            255,   0, 255, 0,
            255, 255, 255, 0,
        ]);
        let half = coverage(
            &[vec![[0.0, 0.0], [1.5, 0.0], [1.5, 1.0], [0.0, 1.0]]],
            2,
            1,
        );
        assert_eq!(half, [255, 128]);
    }

    #[test]
    fn copied_text_has_the_source() {
        let mut t = Typesetter::new();
        t.add("$x$", false);
        t.add("$y$", false);
        let mark = char::from_u32(MARK + 1).unwrap();
        assert_eq!(
            with_source(&format!("a {mark}{SPACE}, b"), &t.formulas),
            "a $y$, b"
        );
        // Other private use characters stay
        assert_eq!(with_source("\u{100009}x", &t.formulas), "\u{100009}x");
    }
}
