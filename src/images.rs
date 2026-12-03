//! Thumbnail downloads on a single thread (saves memory and connections) and
//! saving of images pasted from the clipboard.

use crate::i18n as tr;
use crate::api::Api;
use crate::ui::Msg;
use fltk::app::Sender;
use std::path::PathBuf;
use std::sync::mpsc;
use std::sync::Arc;

const LIMIT: u64 = 16 * 1024 * 1024;

enum Job {
    Api(Arc<Api>),
    Fetch(String),
}

#[derive(Clone)]
pub struct Loader(mpsc::Sender<Job>);

impl Loader {
    pub fn new(tx: Sender<Msg>) -> Self {
        let (jobs, queue) = mpsc::channel();
        std::thread::spawn(move || {
            let mut api: Option<Arc<Api>> = None;
            for job in queue {
                match job {
                    Job::Api(a) => api = Some(a),
                    Job::Fetch(url) => {
                        let data = api.as_ref().and_then(|a| a.fetch_bytes(&url, LIMIT).ok());
                        tx.send(Msg::Image(url, data));
                    }
                }
            }
        });
        Loader(jobs)
    }

    pub fn set_api(&self, api: Arc<Api>) {
        let _ = self.0.send(Job::Api(api));
    }

    pub fn request(&self, url: String) {
        let _ = self.0.send(Job::Fetch(url));
    }
}

/// Saves raw pixels as a temporary PNG for upload.
pub fn save_png(data: &[u8], width: u32, height: u32, depth: u8) -> Result<PathBuf, String> {
    let color = match depth {
        1 => png::ColorType::Grayscale,
        2 => png::ColorType::GrayscaleAlpha,
        3 => png::ColorType::Rgb,
        4 => png::ColorType::Rgba,
        _ => return Err(tr::unknown_format().into()),
    };
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let path = std::env::temp_dir().join(format!("image-{stamp}.png"));
    let file = std::fs::File::create(&path).map_err(|e| e.to_string())?;
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), width, height);
    encoder.set_color(color);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .and_then(|mut w| w.write_image_data(data))
        .map_err(|e| e.to_string())?;
    Ok(path)
}
