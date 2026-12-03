//! Profile pictures, emotes and stickers. They are only downloaded when on screen;
//! pictures are stored already cropped to a circle, at a small size.

use crate::images::Loader;
use crate::ui::chatview::decode;
use crate::ui::picture::Picture;
use fltk::app;
use fltk::enums::ColorDepth;
use fltk::image::RgbImage;
use fltk::prelude::*;
use std::cell::RefCell;
use std::collections::HashMap;

/// Side of the stored image: headroom for screens scaled above 100%.
const SIDE: usize = 44;

#[derive(Default)]
struct Photos {
    loader: Option<Loader>,
    media: String,
    enabled: bool,
    /// Address of each user's picture.
    urls: HashMap<String, String>,
    /// `None`: requested and not yet received, or unavailable.
    images: HashMap<String, Option<RgbImage>>,
    /// Emotes and stickers, the same way.
    assets: HashMap<String, Option<Picture>>,
}

thread_local! {
    static PHOTOS: RefCell<Photos> = RefCell::default();
}

pub fn connect(loader: Loader, media: &str) {
    PHOTOS.with_borrow_mut(|p| {
        p.loader = Some(loader);
        p.media = media.trim_end_matches('/').to_string();
        p.urls.clear();
        // Gives what failed on the previous connection another chance.
        p.images.retain(|_, i| i.is_some());
        p.assets.retain(|_, i| i.is_some());
    });
}

pub fn enable(enabled: bool) {
    PHOTOS.with_borrow_mut(|p| p.enabled = enabled);
    app::redraw();
}

pub fn enabled() -> bool {
    PHOTOS.with_borrow(|p| p.enabled)
}

/// Registers a user's picture. Partial events do not carry the field, so its
/// absence does not erase the known picture.
pub fn set(user: &str, hash: Option<&str>) {
    let Some(hash) = hash else { return };
    PHOTOS.with_borrow_mut(|p| {
        if !p.media.is_empty() {
            let hash = hash.trim_start_matches("a_");
            let url = format!("{}/avatars/{user}/{hash}.png?size=128", p.media);
            p.urls.insert(user.to_string(), url);
        }
    });
}

/// Address of a server's logo.
pub fn logo_url(guild: &str, hash: &str) -> Option<String> {
    let hash = hash.trim_start_matches("a_");
    PHOTOS.with_borrow(|p| (!p.media.is_empty()).then(|| format!("{}/icons/{guild}/{hash}.png?size=128", p.media)))
}

pub fn emote_url(id: &str, animated: bool) -> String {
    PHOTOS.with_borrow(|p| format!("{}/emojis/{id}.webp?size=48&animated={animated}", p.media))
}

pub fn sticker_url(id: &str, animated: bool) -> String {
    PHOTOS.with_borrow(|p| format!("{}/stickers/{id}.webp?size=160&animated={animated}", p.media))
}

/// Draws an emote or sticker centered in a square, or requests the download.
/// Returns whether it is animated.
pub fn draw_asset(url: &str, x: i32, y: i32, size: i32) -> bool {
    PHOTOS.with_borrow_mut(|p| match p.assets.get_mut(url) {
        Some(Some(picture)) => {
            let image = picture.frame();
            image.scale(size, size, true, true);
            let (w, h) = (image.w(), image.h());
            image.draw(x + (size - w) / 2, y + (size - h) / 2, w, h);
            picture.moving()
        }
        Some(None) => false,
        None => {
            if let Some(l) = &p.loader {
                l.request(url.to_string());
            }
            p.assets.insert(url.to_string(), None);
            false
        }
    })
}

/// Receives a download. Returns `false` if the image does not belong here.
pub fn loaded(url: &str, bytes: Option<&[u8]>) -> bool {
    let asset = PHOTOS.with_borrow_mut(|p| {
        let slot = p.assets.get_mut(url)?;
        if let Some(picture) = bytes.and_then(Picture::new) {
            *slot = Some(picture);
        }
        Some(())
    });
    if asset.is_some() {
        app::redraw();
        return true;
    }
    let ours = PHOTOS.with_borrow(|p| !p.media.is_empty() && url.starts_with(&format!("{}/avatars/", p.media)));
    if ours {
        if let Some(image) = bytes.and_then(decode).and_then(|i| circle(&i)) {
            PHOTOS.with_borrow_mut(|p| p.images.insert(url.to_string(), Some(image)));
            app::redraw();
        }
    }
    ours
}

/// Draws the picture if already available; otherwise requests the download.
pub fn draw(user: &str, x: i32, y: i32, size: i32) -> bool {
    PHOTOS.with_borrow_mut(|p| {
        let Some(url) = p.urls.get(user).filter(|_| p.enabled) else { return false };
        match p.images.get(url) {
            Some(Some(image)) => {
                let mut image = image.clone();
                image.scale(size, size, true, true);
                image.draw(x, y, size, size);
                true
            }
            Some(None) => false,
            None => {
                if let Some(l) = &p.loader {
                    l.request(url.clone());
                }
                p.images.insert(url.clone(), None);
                false
            }
        }
    })
}

fn circle(image: &RgbImage) -> Option<RgbImage> {
    let data = cut(image, SIDE, SIDE as f32 / 2.0)?;
    RgbImage::new(&data, SIDE as i32, SIDE as i32, ColorDepth::Rgba8).ok()
}

/// Central square of the image in RGBA, with side `size` and rounded corners.
pub fn cut(image: &RgbImage, size: usize, radius: f32) -> Option<Vec<u8>> {
    let (w, h, depth) = (image.data_w() as usize, image.data_h() as usize, image.depth() as usize);
    let data = image.to_rgb_data();
    if w == 0 || h == 0 || data.len() < w * h * depth {
        return None;
    }
    Some(round(&data, w, h, depth, size, radius))
}

fn round(data: &[u8], w: usize, h: usize, depth: usize, size: usize, radius: f32) -> Vec<u8> {
    let side = w.min(h);
    let (left, top) = ((w - side) / 2, (h - side) / 2);
    let span = |i: usize| {
        let from = i * side / size;
        from..((i + 1) * side / size).max(from + 1)
    };
    let mut out = Vec::with_capacity(size * size * 4);
    for y in 0..size {
        for x in 0..size {
            // Colors weighted by opacity, so outlines do not darken.
            let (mut sum, mut alpha, mut count) = ([0u32; 3], 0u32, 0u32);
            for sy in span(y) {
                for sx in span(x) {
                    let p = &data[((top + sy) * w + left + sx) * depth..][..depth];
                    let a = if depth % 2 == 0 { p[depth - 1] as u32 } else { 255 };
                    for (c, total) in sum.iter_mut().enumerate() {
                        *total += p[if depth < 3 { 0 } else { c }] as u32 * a;
                    }
                    alpha += a;
                    count += 1;
                }
            }
            // Distance to the center of the nearest rounded corner.
            let center = size as f32 / 2.0;
            let past = |i: usize| ((i as f32 + 0.5 - center).abs() - (center - radius)).max(0.0);
            let mask = (radius - past(x).hypot(past(y)) + 0.5).clamp(0.0, 1.0);
            out.extend(sum.map(|s| (s / alpha.max(1)) as u8));
            out.push(((alpha / count) as f32 * mask) as u8);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{round, SIDE};

    #[test]
    fn photo_is_masked_to_a_circle() {
        for depth in 1..=4 {
            let out = round(&vec![255u8; 100 * 60 * depth], 100, 60, depth, SIDE, SIDE as f32 / 2.0);
            assert_eq!(out.len(), SIDE * SIDE * 4);
            assert_eq!(out[3], 0, "transparent corner");
            let middle = (SIDE / 2 * SIDE + SIDE / 2) * 4;
            assert_eq!(out[middle..middle + 4], [255; 4], "opaque center");
        }
    }
}
