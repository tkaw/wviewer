//! Showing images in the terminal.
//!
//! Images are decoded only when they come into view, and terminal data is made per display size and reused.
//! Kitty, Sixel and iTerm2 capable terminals get the image as is; others get character blocks.

use std::collections::HashMap;

use crate::lang::pick;
use image::{DynamicImage, ImageDecoder, metadata::Orientation};
use ratatui::layout::Size;
use ratatui_image::{
    FilterType, Resize,
    picker::{Picker, ProtocolType},
    sliced::SlicedProtocol,
};

/// Decode an image. Limits on size and memory, so that a crafted image (one claiming a huge width
/// and height and so on) cannot use up memory.
/// The image is turned to match the orientation written in a photo (EXIF Orientation).
pub fn decode(raw: &[u8]) -> Option<DynamicImage> {
    let limits = || {
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(MAX_DIMENSION);
        limits.max_image_height = Some(MAX_DIMENSION);
        limits.max_alloc = Some(MAX_ALLOC);
        limits
    };
    let mut reader = image::ImageReader::new(std::io::Cursor::new(raw))
        .with_guessed_format()
        .ok()?;
    reader.limits(limits());
    let mut decoder = reader.into_decoder().ok()?;
    // Show the image even if the orientation cannot be read
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    // Count the memory for the pixels against the limit too (the same check as ImageReader::decode)
    let mut budget = limits();
    budget.reserve(decoder.total_bytes()).ok()?;
    decoder.set_limits(budget).ok()?;
    let mut img = DynamicImage::from_decoder(decoder).ok()?;
    img.apply_orientation(orientation);
    Some(img)
}

/// The image turned 90° x `quarters` clockwise.
pub fn rotate(img: &DynamicImage, quarters: u8) -> DynamicImage {
    match quarters % 4 {
        1 => img.rotate90(),
        2 => img.rotate180(),
        3 => img.rotate270(),
        _ => img.clone(),
    }
}

/// Direction of rotation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Turn {
    /// Clockwise
    Right,
    /// Counterclockwise
    Left,
}

/// Advance the current rotation (a number of 90° clockwise turns) by 90° in the `turn` direction.
pub fn turned(quarters: u8, turn: Turn) -> u8 {
    match turn {
        Turn::Right => (quarters + 1) % 4,
        Turn::Left => (quarters + 3) % 4,
    }
}

/// Limits on image width and height and on memory used to decode.
const MAX_DIMENSION: u32 = 20_000;
const MAX_ALLOC: u64 = 512 << 20;

enum Decoded {
    NotYet,
    Failed,
    Ok(DynamicImage),
}

pub struct Images {
    /// None: images are not drawn and the "[image]" text stays
    picker: Option<Picker>,
    raw: Vec<Vec<u8>>,
    decoded: Vec<Decoded>,
    cache: HashMap<usize, (Size, SlicedProtocol)>,
    /// How many 90° clockwise turns to show the current document's images with
    rotation: u8,
}

impl Images {
    pub fn new(picker: Option<Picker>) -> Self {
        Images {
            picker,
            raw: Vec::new(),
            decoded: Vec::new(),
            cache: HashMap::new(),
            rotation: 0,
        }
    }

    /// Set the terminal image protocol.
    pub fn set_picker(&mut self, picker: Picker) {
        self.picker = Some(picker);
        self.cache.clear();
    }

    /// Replace the images of the document shown.
    pub fn set(&mut self, raw: Vec<Vec<u8>>) {
        self.decoded = raw.iter().map(|_| Decoded::NotYet).collect();
        self.raw = raw;
        self.cache.clear();
        self.rotation = 0;
    }

    /// Turn the current document's images by 90°. Opening another file resets the orientation.
    pub fn rotate(&mut self, turn: Turn) {
        self.rotation = turned(self.rotation, turn);
        self.cache.clear();
    }

    /// Current rotation angle (0, 90, 180, 270).
    pub fn rotation_degrees(&self) -> u16 {
        u16::from(self.rotation) * 90
    }

    /// Take out the current document's images (to keep them when moving to another file).
    pub fn take(&mut self) -> Vec<Vec<u8>> {
        self.decoded.clear();
        self.cache.clear();
        std::mem::take(&mut self.raw)
    }

    /// Name of the protocol in use.
    pub fn protocol_name(&self) -> Option<&'static str> {
        self.picker
            .as_ref()
            .map(|p| protocol_label(p.protocol_type()))
    }

    /// Switch to the next protocol (for when terminal detection gets it wrong).
    pub fn cycle_protocol(&mut self) {
        if let Some(picker) = self.picker.as_mut() {
            let next = picker.protocol_type().next();
            picker.set_protocol_type(next);
            self.cache.clear();
        }
    }

    /// Whether the terminal can draw images.
    pub fn enabled(&self) -> bool {
        self.picker.is_some()
    }

    /// Data to draw the image within `max`. None if the image cannot be drawn.
    pub fn protocol(&mut self, index: usize, max: Size) -> Option<&SlicedProtocol> {
        let picker = self.picker.as_ref()?;
        if max.width == 0 || max.height == 0 {
            return None;
        }
        if !matches!(self.cache.get(&index), Some((size, _)) if *size == max) {
            let slot = self.decoded.get_mut(index)?;
            if let Decoded::NotYet = slot {
                *slot = match decode(&self.raw[index]) {
                    Some(img) => Decoded::Ok(img),
                    None => Decoded::Failed,
                };
            }
            let Decoded::Ok(img) = slot else {
                return None;
            };
            let img = rotate(img, self.rotation);
            // Never larger than the original
            let natural = Resize::natural_size(&img, picker.font_size());
            let fit = fit_within(natural, max);
            let protocol =
                // Shrink with a triangle filter rather than nearest neighbor, to reduce jaggies
                SlicedProtocol::new_with_resize(
                    picker,
                    img,
                    fit,
                    Resize::Fit(Some(FilterType::Triangle)),
                )
                .ok()?;
            self.cache.insert(index, (max, protocol));
        }
        self.cache.get(&index).map(|(_, p)| p)
    }
}

pub fn protocol_label(p: ProtocolType) -> &'static str {
    match p {
        ProtocolType::Kitty => "Kitty",
        ProtocolType::Sixel => "Sixel",
        ProtocolType::Iterm2 => "iTerm2",
        ProtocolType::Halfblocks => pick("character blocks", "文字ブロック"),
    }
}

/// The `WVIEWER_IMAGE` environment variable picks the protocol (kitty / sixel / iterm2 / blocks).
pub fn protocol_from_env() -> Option<ProtocolType> {
    let v = std::env::var("WVIEWER_IMAGE").ok()?;
    Some(match v.to_ascii_lowercase().as_str() {
        "kitty" => ProtocolType::Kitty,
        "sixel" => ProtocolType::Sixel,
        "iterm2" | "iterm" => ProtocolType::Iterm2,
        "blocks" | "halfblocks" => ProtocolType::Halfblocks,
        _ => return None,
    })
}

/// Size that fits within `max`, keeping the aspect ratio.
fn fit_within(natural: Size, max: Size) -> Size {
    if natural.width <= max.width && natural.height <= max.height {
        return natural;
    }
    let scale = f64::min(
        f64::from(max.width) / f64::from(natural.width.max(1)),
        f64::from(max.height) / f64::from(natural.height.max(1)),
    );
    Size::new(
        ((f64::from(natural.width) * scale).floor() as u16).max(1),
        ((f64::from(natural.height) * scale).floor() as u16).max(1),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn huge_images_are_not_decoded() {
        // Rewrite the IHDR of a 1x1 PNG to 100000x100000 (CRC not fixed: a broken image is fine)
        let mut png = Vec::new();
        image::DynamicImage::new_rgb8(1, 1)
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        assert!(decode(&png).is_some());
        png[16..20].copy_from_slice(&100_000u32.to_be_bytes());
        png[20..24].copy_from_slice(&100_000u32.to_be_bytes());
        assert!(decode(&png).is_none());
    }

    /// Encode `img` as JPEG with an EXIF Orientation.
    fn jpeg_with_orientation(img: &DynamicImage, orientation: u16) -> Vec<u8> {
        let mut jpeg = Vec::new();
        img.write_to(
            &mut std::io::Cursor::new(&mut jpeg),
            image::ImageFormat::Jpeg,
        )
        .unwrap();
        // A big-endian TIFF with an IFD holding only Orientation (0x0112, SHORT)
        let mut exif = b"Exif\0\0MM\0\x2a\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01".to_vec();
        exif.extend_from_slice(&orientation.to_be_bytes());
        exif.extend_from_slice(&[0, 0, 0, 0, 0, 0]);
        let mut app1 = vec![0xFF, 0xE1];
        app1.extend_from_slice(&((exif.len() + 2) as u16).to_be_bytes());
        app1.extend_from_slice(&exif);
        // Insert APP1 right after SOI (the first two bytes)
        jpeg.splice(2..2, app1);
        jpeg
    }

    #[test]
    fn exif_orientation_is_applied() {
        let wide = DynamicImage::new_rgb8(40, 20);
        let plain = decode(&jpeg_with_orientation(&wide, 1)).unwrap();
        assert_eq!((plain.width(), plain.height()), (40, 20));
        // 6 = view turned 90° clockwise
        let turned = decode(&jpeg_with_orientation(&wide, 6)).unwrap();
        assert_eq!((turned.width(), turned.height()), (20, 40));
    }

    #[test]
    fn rotation_steps_wrap_around() {
        assert_eq!(turned(0, Turn::Right), 1);
        assert_eq!(turned(3, Turn::Right), 0);
        assert_eq!(turned(0, Turn::Left), 3);
        let img = DynamicImage::new_rgb8(40, 20);
        assert_eq!(rotate(&img, 1).width(), 20);
        assert_eq!(rotate(&img, 2).width(), 40);
        assert_eq!(rotate(&img, 7).width(), 20);
    }

    #[test]
    fn rotation_changes_the_drawn_shape_and_resets_on_new_document() {
        let mut png = Vec::new();
        DynamicImage::new_rgb8(80, 20)
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let mut images = Images::new(Some(Picker::halfblocks()));
        images.set(vec![png.clone()]);
        let max = Size::new(200, 200);
        let before = images.protocol(0, max).unwrap().size();
        images.rotate(Turn::Right);
        assert_eq!(images.rotation_degrees(), 90);
        let after = images.protocol(0, max).unwrap().size();
        assert!(
            before.width > before.height && after.width < after.height,
            "{before:?} {after:?}"
        );
        images.set(vec![png]);
        assert_eq!(images.rotation_degrees(), 0);
    }

    #[test]
    fn fit_keeps_aspect_ratio_and_never_upscales() {
        assert_eq!(
            fit_within(Size::new(10, 5), Size::new(80, 16)),
            Size::new(10, 5)
        );
        assert_eq!(
            fit_within(Size::new(160, 40), Size::new(80, 16)),
            Size::new(64, 16)
        );
        assert_eq!(
            fit_within(Size::new(200, 10), Size::new(80, 16)),
            Size::new(80, 4)
        );
    }

    #[test]
    fn undecodable_images_are_skipped() {
        let mut images = Images::new(Some(Picker::halfblocks()));
        images.set(vec![b"not an image".to_vec()]);
        assert!(images.protocol(0, Size::new(10, 10)).is_none());
        assert!(images.protocol(5, Size::new(10, 10)).is_none());

        let png = std::fs::read(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/sample.png"),
        )
        .unwrap();
        images.set(vec![png]);
        assert!(images.protocol(0, Size::new(10, 10)).is_some());
    }
}
