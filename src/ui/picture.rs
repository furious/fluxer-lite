//! Still or animated image (GIF and WebP). Frames are decoded one by one, at
//! draw time: only what is in view costs memory and CPU.

use crate::ui::chatview::decode;
use crate::ui::Msg;
use fltk::app::{self, Sender, TimeoutHandle};
use fltk::enums::ColorDepth;
use fltk::image::RgbImage;
use gif::{ColorOutput, DecodeOptions, DisposalMethod};
use image_webp::WebPDecoder;
use std::cell::Cell;
use std::io::Cursor;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// Largest number of pixels accepted in a frame.
const LIMIT: usize = 4096 * 4096;

pub struct Picture {
    image: RgbImage,
    film: Option<Film>,
    due: Instant,
}

impl Picture {
    pub fn new(bytes: &[u8]) -> Option<Self> {
        let due = Instant::now();
        if let Some(image) = decode(bytes) {
            return Some(Picture { image, film: None, due });
        }
        let mut film = if bytes.starts_with(b"GIF8") {
            Film::Gif(Box::new(Gif::new(bytes.into())?))
        } else {
            let decoder = WebPDecoder::new(Cursor::new(bytes.to_vec())).ok()?;
            let (w, h) = decoder.dimensions();
            (w as usize * h as usize <= LIMIT).then_some(Film::Webp(Box::new(decoder)))?
        };
        let (image, delay) = film.next()?;
        let moving = !delay.is_zero();
        Some(Picture { image, film: moving.then_some(film), due: due + delay })
    }

    pub fn moving(&self) -> bool {
        self.film.is_some()
    }

    /// Frame to draw now. The next one gets scheduled.
    pub fn frame(&mut self) -> &mut RgbImage {
        let now = Instant::now();
        if let Some(film) = self.film.as_mut().filter(|_| now >= self.due) {
            match film.next() {
                Some((image, delay)) if !delay.is_zero() => (self.image, self.due) = (image, now + delay),
                _ => self.film = None,
            }
        }
        if self.moving() {
            schedule(self.due);
        }
        &mut self.image
    }
}

/// Requests a redraw for when the earliest frame expires.
fn schedule(due: Instant) {
    thread_local! {
        static NEXT: Cell<Option<(Instant, TimeoutHandle)>> = const { Cell::new(None) };
    }
    if let Some((at, handle)) = NEXT.get() {
        if at <= due {
            return;
        }
        app::remove_timeout3(handle);
    }
    let wait = due.saturating_duration_since(Instant::now()).as_secs_f64();
    let handle = app::add_timeout3(wait, |_| {
        NEXT.set(None);
        Sender::get().send(Msg::Animate);
    });
    NEXT.set(Some((due, handle)));
}

enum Film {
    Webp(Box<WebPDecoder<Cursor<Vec<u8>>>>),
    Gif(Box<Gif>),
}

impl Film {
    /// Next frame and its duration; zero if the image is still.
    fn next(&mut self) -> Option<(RgbImage, Duration)> {
        match self {
            Film::Webp(d) => {
                let (w, h) = d.dimensions();
                let depth = if d.has_alpha() { ColorDepth::Rgba8 } else { ColorDepth::Rgb8 };
                let mut pixels = vec![0; d.output_buffer_size()?];
                let delay = if d.is_animated() {
                    let delay = d.read_frame(&mut pixels).or_else(|_| {
                        d.reset_animation();
                        d.read_frame(&mut pixels)
                    });
                    pace(delay.ok()?)
                } else {
                    d.read_image(&mut pixels).ok()?;
                    Duration::ZERO
                };
                Some((RgbImage::new(&pixels, w as i32, h as i32, depth).ok()?, delay))
            }
            Film::Gif(g) => {
                let delay = match g.advance() {
                    Some(delay) => delay,
                    None => {
                        // End: back to the start. With a single frame, there is nothing to animate.
                        let count = g.count;
                        **g = Gif::new(g.bytes.clone())?;
                        let delay = g.advance()?;
                        if count == 1 { Duration::ZERO } else { delay }
                    }
                };
                let image = RgbImage::new(&g.canvas, g.width as i32, g.canvas.len() as i32 / 4 / g.width as i32, ColorDepth::Rgba8);
                Some((image.ok()?, delay))
            }
        }
    }
}

/// As in browsers, frames with almost no duration are shown more slowly.
fn pace(ms: u32) -> Duration {
    Duration::from_millis(if ms < 20 { 100 } else { ms.max(40) as u64 })
}

struct Gif {
    bytes: Rc<[u8]>,
    decoder: gif::Decoder<Cursor<Rc<[u8]>>>,
    width: usize,
    canvas: Vec<u8>,
    /// Area to restore before the next frame: position, width and pixels.
    undo: Option<(usize, usize, Vec<u8>)>,
    count: u32,
}

impl Gif {
    fn new(bytes: Rc<[u8]>) -> Option<Self> {
        let mut options = DecodeOptions::new();
        options.set_color_output(ColorOutput::RGBA);
        let decoder = options.read_info(Cursor::new(bytes.clone())).ok()?;
        let (width, height) = (decoder.width() as usize, decoder.height() as usize);
        if width * height == 0 || width * height > LIMIT {
            return None;
        }
        Some(Gif { bytes, decoder, width, canvas: vec![0; width * height * 4], undo: None, count: 0 })
    }

    /// Composes the next frame over the previous ones.
    fn advance(&mut self) -> Option<Duration> {
        let stride = self.width * 4;
        let frame = self.decoder.read_next_frame().ok()??;
        if let Some((at, row, saved)) = self.undo.take() {
            for (i, line) in saved.chunks_exact(row).enumerate() {
                self.canvas[at + i * stride..][..row].copy_from_slice(line);
            }
        }
        // The frame may go past the image edge.
        let (left, top) = (frame.left as usize, frame.top as usize);
        let row = (frame.width as usize).min(self.width.saturating_sub(left)) * 4;
        let lines = (frame.height as usize).min((self.canvas.len() / stride).saturating_sub(top));
        self.count += 1;
        if row > 0 && lines > 0 {
            let at = top * stride + left * 4;
            let mut saved = Vec::new();
            for (i, line) in frame.buffer.chunks_exact(frame.width as usize * 4).take(lines).enumerate() {
                let target = &mut self.canvas[at + i * stride..][..row];
                match frame.dispose {
                    DisposalMethod::Previous => saved.extend_from_slice(target),
                    DisposalMethod::Background => saved.resize(saved.len() + row, 0),
                    _ => {}
                }
                for (to, from) in target.chunks_exact_mut(4).zip(line.chunks_exact(4)) {
                    if from[3] > 0 {
                        to.copy_from_slice(from);
                    }
                }
            }
            self.undo = (!saved.is_empty()).then_some((at, row, saved));
        }
        Some(pace(frame.delay as u32 * 10))
    }
}

#[cfg(test)]
mod tests {
    use super::Gif;
    use gif::{DisposalMethod, Encoder, Frame};

    #[test]
    fn gif_frames_are_composed() {
        let mut bytes = Vec::new();
        let mut e = Encoder::new(&mut bytes, 2, 1, &[255, 0, 0, 0, 0, 255]).unwrap();
        let frame = |left, width, dispose, buffer: &'static [u8]| Frame {
            left,
            width,
            height: 1,
            dispose,
            buffer: buffer.into(),
            ..Frame::default()
        };
        e.write_frame(&frame(0, 2, DisposalMethod::Keep, &[0, 0])).unwrap();
        e.write_frame(&frame(1, 1, DisposalMethod::Previous, &[1])).unwrap();
        e.write_frame(&frame(0, 1, DisposalMethod::Background, &[1])).unwrap();
        e.write_frame(&frame(1, 1, DisposalMethod::Keep, &[1])).unwrap();
        drop(e);
        let mut gif = Gif::new(bytes.into()).unwrap();
        const RED: [u8; 4] = [255, 0, 0, 255];
        const BLUE: [u8; 4] = [0, 0, 255, 255];
        for expected in [[RED, RED], [RED, BLUE], [BLUE, RED], [[0; 4], BLUE]] {
            gif.advance().unwrap();
            assert_eq!(gif.canvas, expected.concat());
        }
        assert!(gif.advance().is_none());
    }
}
