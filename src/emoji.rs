//! Color emojis embedded in the executable.

use crate::emoji_data::EMOJIS;
use fltk::image::PngImage;
use fltk::prelude::*;
use std::cell::RefCell;
use std::collections::HashMap;

thread_local! {
    static CACHE: RefCell<HashMap<(usize, i32), PngImage>> = RefCell::new(HashMap::new());
}

pub fn text(index: usize) -> &'static str {
    EMOJIS[index].0
}

pub fn count() -> usize {
    EMOJIS.len()
}

/// Known emoji at the start of `s`: (index, bytes consumed).
pub fn match_at(s: &str) -> Option<(usize, usize)> {
    let first = s.chars().next()?;
    if first.is_ascii() {
        return None;
    }
    let (index, mut len) = EMOJIS
        .iter()
        .enumerate()
        .filter(|(_, (e, _))| s.starts_with(e))
        .map(|(i, (e, _))| (i, e.len()))
        .max_by_key(|&(_, len)| len)?;
    // Consumes the presentation selector that usually follows the emoji.
    if s[len..].starts_with('\u{fe0f}') {
        len += '\u{fe0f}'.len_utf8();
    }
    Some((index, len))
}

/// Emoji image at the requested size, decoded only once.
pub fn image(index: usize, size: i32) -> Option<PngImage> {
    CACHE.with(|c| {
        if let Some(img) = c.borrow().get(&(index, size)) {
            return Some(img.clone());
        }
        let mut img = PngImage::from_data(EMOJIS[index].1).ok()?;
        img.scale(size, size, true, true);
        c.borrow_mut().insert((index, size), img.clone());
        Some(img)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_emoji_and_variation_selector() {
        let (i, len) = match_at("\u{2764}\u{fe0f} oi").unwrap();
        assert_eq!(text(i), "\u{2764}");
        assert_eq!(len, 6);
        assert!(match_at("abc").is_none());
    }
}
