//! 端末への画像表示。
//!
//! 画像は見える位置に来た時に初めてデコードし、表示サイズごとに端末用のデータを作って使い回す。
//! Kitty・Sixel・iTerm2 に対応した端末ではそのまま、それ以外は文字ブロックで描く。

use std::collections::HashMap;

use image::DynamicImage;
use ratatui::layout::Size;
use ratatui_image::{Resize, picker::Picker, sliced::SlicedProtocol};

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
}

impl Images {
    pub fn new(picker: Option<Picker>) -> Self {
        Images {
            picker,
            raw: Vec::new(),
            decoded: Vec::new(),
            cache: HashMap::new(),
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
                *slot = match image::load_from_memory(&self.raw[index]) {
                    Ok(img) => Decoded::Ok(img),
                    Err(_) => Decoded::Failed,
                };
            }
            let Decoded::Ok(img) = slot else {
                return None;
            };
            // 元の大きさより大きくはしない
            let natural = Resize::natural_size(img, picker.font_size());
            let fit = fit_within(natural, max);
            let protocol =
                SlicedProtocol::new_with_resize(picker, img.clone(), fit, Resize::Fit(None))
                    .ok()?;
            self.cache.insert(index, (max, protocol));
        }
        self.cache.get(&index).map(|(_, p)| p)
    }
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
