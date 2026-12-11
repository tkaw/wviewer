//! 端末への画像表示。
//!
//! 画像は見える位置に来た時に初めてデコードし、表示サイズごとに端末用のデータを作って使い回す。
//! Kitty・Sixel・iTerm2 に対応した端末ではそのまま、それ以外は文字ブロックで描く。

use std::collections::HashMap;

use image::{DynamicImage, ImageDecoder, metadata::Orientation};
use ratatui::layout::Size;
use ratatui_image::{
    FilterType, Resize,
    picker::{Picker, ProtocolType},
    sliced::SlicedProtocol,
};

/// 画像をデコードする。細工した画像（縦横がとても大きいと書かれたものなど）で
/// メモリを使い切らないよう、大きさと使うメモリに上限を付ける。
/// 写真に書かれた向き（EXIF の Orientation）に合わせて回しておく。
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
    // 向きが読めなくても画像は見せる
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    // 画素を置くメモリも上限に数える（ImageReader::decode と同じ確認）
    let mut budget = limits();
    budget.reserve(decoder.total_bytes()).ok()?;
    decoder.set_limits(budget).ok()?;
    let mut img = DynamicImage::from_decoder(decoder).ok()?;
    img.apply_orientation(orientation);
    Some(img)
}

/// 時計回りに 90° × `quarters` 回した画像。
pub fn rotate(img: &DynamicImage, quarters: u8) -> DynamicImage {
    match quarters % 4 {
        1 => img.rotate90(),
        2 => img.rotate180(),
        3 => img.rotate270(),
        _ => img.clone(),
    }
}

/// 回転の向き。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Turn {
    /// 時計回り
    Right,
    /// 反時計回り
    Left,
}

/// 今の回転（時計回りに 90° を何回か）を `turn` の向きに 90° 進める。
pub fn turned(quarters: u8, turn: Turn) -> u8 {
    match turn {
        Turn::Right => (quarters + 1) % 4,
        Turn::Left => (quarters + 3) % 4,
    }
}

/// 画像の縦横と、デコードに使うメモリの上限。
const MAX_DIMENSION: u32 = 20_000;
const MAX_ALLOC: u64 = 512 << 20;

enum Decoded {
    NotYet,
    Failed,
    Ok(DynamicImage),
}

pub struct Images {
    /// None なら画像は描かず「[画像]」の文字のままにする
    picker: Option<Picker>,
    raw: Vec<Vec<u8>>,
    decoded: Vec<Decoded>,
    cache: HashMap<usize, (Size, SlicedProtocol)>,
    /// 表示中の文書の画像を、時計回りに 90° を何回回して見せるか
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

    /// 端末の画像表示方式を設定する。
    pub fn set_picker(&mut self, picker: Picker) {
        self.picker = Some(picker);
        self.cache.clear();
    }

    /// 表示する文書の画像を入れ替える。
    pub fn set(&mut self, raw: Vec<Vec<u8>>) {
        self.decoded = raw.iter().map(|_| Decoded::NotYet).collect();
        self.raw = raw;
        self.cache.clear();
        self.rotation = 0;
    }

    /// 表示中の文書の画像を 90° 回す。別のファイルを開くと元の向きに戻る。
    pub fn rotate(&mut self, turn: Turn) {
        self.rotation = turned(self.rotation, turn);
        self.cache.clear();
    }

    /// 今の回転の角度（0・90・180・270）。
    pub fn rotation_degrees(&self) -> u16 {
        u16::from(self.rotation) * 90
    }

    /// 表示中の文書の画像を取り出す（別のファイルへ移る時に取っておくため）。
    pub fn take(&mut self) -> Vec<Vec<u8>> {
        self.decoded.clear();
        self.cache.clear();
        std::mem::take(&mut self.raw)
    }

    /// いま使っている表示方式の名前。
    pub fn protocol_name(&self) -> Option<&'static str> {
        self.picker
            .as_ref()
            .map(|p| protocol_label(p.protocol_type()))
    }

    /// 表示方式を次のものに切り替える（端末の判定が外れた時のため）。
    pub fn cycle_protocol(&mut self) {
        if let Some(picker) = self.picker.as_mut() {
            let next = picker.protocol_type().next();
            picker.set_protocol_type(next);
            self.cache.clear();
        }
    }

    /// 端末で描けるかどうか。
    pub fn enabled(&self) -> bool {
        self.picker.is_some()
    }

    /// `max` に収まる大きさで描くためのデータを返す。描けない画像なら None。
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
            // 元の大きさより大きくはしない
            let natural = Resize::natural_size(&img, picker.font_size());
            let fit = fit_within(natural, max);
            let protocol =
                // 縮小時のギザギザを抑えるため、最近傍ではなく三角フィルタで縮める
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
        ProtocolType::Halfblocks => "文字ブロック",
    }
}

/// 環境変数 `WVIEWER_IMAGE` で表示方式を指定する（kitty / sixel / iterm2 / blocks）。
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

/// 縦横比を保ったまま `max` に収まる大きさ。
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
        // 1×1 の PNG の IHDR を 100000×100000 に書き換える（CRC は合わせない＝壊れた画像でもよい）
        let mut png = Vec::new();
        image::DynamicImage::new_rgb8(1, 1)
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        assert!(decode(&png).is_some());
        png[16..20].copy_from_slice(&100_000u32.to_be_bytes());
        png[20..24].copy_from_slice(&100_000u32.to_be_bytes());
        assert!(decode(&png).is_none());
    }

    /// `img` を JPEG にし、EXIF の向き（Orientation）を書き込む。
    fn jpeg_with_orientation(img: &DynamicImage, orientation: u16) -> Vec<u8> {
        let mut jpeg = Vec::new();
        img.write_to(
            &mut std::io::Cursor::new(&mut jpeg),
            image::ImageFormat::Jpeg,
        )
        .unwrap();
        // ビッグエンディアンの TIFF に、Orientation（0x0112、SHORT）を1つだけ持つ IFD
        let mut exif = b"Exif\0\0MM\0\x2a\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01".to_vec();
        exif.extend_from_slice(&orientation.to_be_bytes());
        exif.extend_from_slice(&[0, 0, 0, 0, 0, 0]);
        let mut app1 = vec![0xFF, 0xE1];
        app1.extend_from_slice(&((exif.len() + 2) as u16).to_be_bytes());
        app1.extend_from_slice(&exif);
        // SOI（先頭2バイト）の直後に APP1 を入れる
        jpeg.splice(2..2, app1);
        jpeg
    }

    #[test]
    fn exif_orientation_is_applied() {
        let wide = DynamicImage::new_rgb8(40, 20);
        let plain = decode(&jpeg_with_orientation(&wide, 1)).unwrap();
        assert_eq!((plain.width(), plain.height()), (40, 20));
        // 6 = 時計回りに 90° 回して見る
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
