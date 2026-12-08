//! Last picture of each VNC connection, kept when its session closes.
//!
//! The catalog grid draws these files and never connects: one PNG per
//! connection id in the cache folder, with the time it was taken in a text
//! chunk. A picture is what the screen was then, not what it is now.

use std::collections::HashMap;
use std::fs;
use std::io::{self, BufReader, BufWriter};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use eframe::egui::{self, ColorImage, TextureHandle, TextureOptions};

use crate::i18n::t;

/// Widest picture kept, in pixels: a grid tile on a 2x screen.
pub const MAX_WIDTH: usize = 640;
/// Tallest picture kept, in pixels: the smallest texture side wgpu
/// guarantees, past which it panics when the gallery loads the picture.
pub const MAX_HEIGHT: usize = 2048;
const TAKEN_KEY: &str = "trinect-taken";

#[derive(Debug, Clone, PartialEq)]
pub struct Snapshot {
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
    /// Unix seconds.
    pub taken: u64,
}

impl Snapshot {
    /// Shrinks an RGBA framebuffer to at most [`MAX_WIDTH`] by
    /// [`MAX_HEIGHT`], keeping its proportion and averaging the pixels each
    /// output pixel covers.
    pub fn from_framebuffer(rgba: &[u8], width: usize, height: usize, taken: u64) -> Self {
        let mut out_width = width.clamp(1, MAX_WIDTH);
        let mut out_height = (height * out_width / width.max(1)).max(1);
        if out_height > MAX_HEIGHT {
            out_height = MAX_HEIGHT;
            out_width = (width * MAX_HEIGHT / height).max(1);
        }
        let mut out = Vec::with_capacity(out_width * out_height * 4);
        for y in 0..out_height {
            let (top, bottom) =
                (y * height / out_height, ((y + 1) * height / out_height).max(y * height / out_height + 1));
            for x in 0..out_width {
                let (left, right) =
                    (x * width / out_width, ((x + 1) * width / out_width).max(x * width / out_width + 1));
                let mut sum = [0u32; 3];
                for row in top..bottom.min(height) {
                    for column in left..right.min(width) {
                        let at = (row * width + column) * 4;
                        for (channel, total) in sum.iter_mut().enumerate() {
                            *total += u32::from(rgba[at + channel]);
                        }
                    }
                }
                let count = ((bottom.min(height) - top) * (right.min(width) - left)).max(1) as u32;
                out.extend(sum.map(|total| (total / count) as u8));
                out.push(255);
            }
        }
        Self { width: out_width, height: out_height, rgba: out, taken }
    }
}

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|time| time.as_secs()).unwrap_or_default()
}

/// `trinect/screens` in the user's cache folder.
pub fn default_dir() -> Option<PathBuf> {
    directories::BaseDirs::new().map(|dirs| dirs.cache_dir().join("trinect").join("screens"))
}

/// The file of a connection; `None` when the id could leave the folder.
fn path(dir: &Path, id: &str) -> Option<PathBuf> {
    let safe = !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    safe.then(|| dir.join(format!("{id}.png")))
}

fn invalid(error: impl ToString) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error.to_string())
}

/// Writes to a temporary file first, so a reader never sees half a picture.
pub fn save(dir: &Path, id: &str, snapshot: &Snapshot) -> io::Result<()> {
    save_keyed(dir, id, snapshot, TAKEN_KEY)
}

fn save_keyed(dir: &Path, id: &str, snapshot: &Snapshot, taken_key: &str) -> io::Result<()> {
    let path = path(dir, id).ok_or_else(|| invalid(t!("app-snapshot-bad-id")))?;
    fs::create_dir_all(dir)?;
    let partial = path.with_extension("png.part");
    {
        let file = BufWriter::new(fs::File::create(&partial)?);
        let mut encoder = png::Encoder::new(file, snapshot.width as u32, snapshot.height as u32);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.add_text_chunk(taken_key.into(), snapshot.taken.to_string()).map_err(invalid)?;
        let mut writer = encoder.write_header().map_err(invalid)?;
        writer.write_image_data(&snapshot.rgba).map_err(invalid)?;
        writer.finish().map_err(invalid)?;
    }
    fs::rename(partial, path)
}

/// `Ok(None)` when the connection has no picture; an error when the file
/// is there but is not one of ours.
pub fn load(dir: &Path, id: &str) -> io::Result<Option<Snapshot>> {
    let Some(path) = path(dir, id) else { return Ok(None) };
    let file = match fs::File::open(&path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let mut decoder = png::Decoder::new(BufReader::new(file));
    decoder.set_transformations(png::Transformations::EXPAND);
    let mut reader = decoder.read_info().map_err(invalid)?;
    let taken = reader
        .info()
        .uncompressed_latin1_text
        .iter()
        .find(|chunk| chunk.keyword == TAKEN_KEY || chunk.keyword == crate::migrate::LEGACY_TAKEN_KEY)
        .and_then(|chunk| chunk.text.parse().ok())
        .ok_or_else(|| invalid(t!("app-snapshot-bad-file")))?;
    let mut rgba = vec![0; reader.output_buffer_size().ok_or_else(|| invalid(t!("app-snapshot-bad-file")))?];
    let frame = reader.next_frame(&mut rgba).map_err(invalid)?;
    if frame.color_type != png::ColorType::Rgba || frame.bit_depth != png::BitDepth::Eight {
        return Err(invalid(t!("app-snapshot-bad-file")));
    }
    rgba.truncate(frame.buffer_size());
    Ok(Some(Snapshot { width: frame.width as usize, height: frame.height as usize, rgba, taken }))
}

pub fn remove(dir: &Path, id: &str) -> io::Result<()> {
    let Some(path) = path(dir, id) else { return Ok(()) };
    match fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

pub struct Shown {
    pub texture: TextureHandle,
    pub taken: u64,
}

/// The pictures read so far, as textures, read once per connection.
pub struct Gallery {
    dir: Option<PathBuf>,
    shown: HashMap<String, Option<Shown>>,
}

impl Gallery {
    pub fn new(dir: Option<PathBuf>) -> Self {
        Self { dir, shown: HashMap::new() }
    }

    pub fn get(&mut self, ctx: &egui::Context, id: &str) -> Option<&Shown> {
        let dir = self.dir.as_deref();
        self.shown
            .entry(id.to_string())
            .or_insert_with(|| {
                let dir = dir?;
                let max_side = ctx.input(|input| input.max_texture_side);
                let snapshot = match load(dir, id) {
                    Ok(Some(snapshot)) if snapshot.width.max(snapshot.height) <= max_side => snapshot,
                    Ok(None) => return None,
                    // A broken file is dropped; the next session close writes it again.
                    // So is one past the GPU limit, which an older version
                    // could write and wgpu panics on.
                    _ => {
                        remove(dir, id).ok();
                        return None;
                    }
                };
                let image =
                    ColorImage::from_rgba_unmultiplied([snapshot.width, snapshot.height], &snapshot.rgba);
                let texture = ctx.load_texture(format!("snapshot-{id}"), image, TextureOptions::LINEAR);
                Some(Shown { texture, taken: snapshot.taken })
            })
            .as_ref()
    }

    /// Keeps a new picture and drops the texture of the old one.
    pub fn save(&mut self, id: &str, snapshot: &Snapshot) -> io::Result<()> {
        self.shown.remove(id);
        match &self.dir {
            Some(dir) => save(dir, id, snapshot),
            None => Ok(()),
        }
    }

    pub fn remove(&mut self, id: &str) -> io::Result<()> {
        self.shown.remove(id);
        match &self.dir {
            Some(dir) => remove(dir, id),
            None => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("trinect-snapshot-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    fn picture() -> Snapshot {
        let rgba = (0..4 * 3).flat_map(|i| [i as u8 * 10, 20, 30, 255]).collect();
        Snapshot { width: 4, height: 3, rgba, taken: 1_764_500_000 }
    }

    #[test]
    fn saved_picture_reads_back_per_connection() {
        let dir = temp_dir("roundtrip");
        save(&dir, "abc-1", &picture()).unwrap();
        assert_eq!(load(&dir, "abc-1").unwrap(), Some(picture()));
        assert_eq!(load(&dir, "abc-2").unwrap(), None);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn picture_saved_before_the_rename_reads_back() {
        let dir = temp_dir("legacy");
        save_keyed(&dir, "abc-1", &picture(), crate::migrate::LEGACY_TAKEN_KEY).unwrap();
        assert_eq!(load(&dir, "abc-1").unwrap(), Some(picture()));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn deleted_connection_has_no_picture() {
        let dir = temp_dir("deleted");
        save(&dir, "gone", &picture()).unwrap();
        remove(&dir, "gone").unwrap();
        assert_eq!(load(&dir, "gone").unwrap(), None);
        remove(&dir, "gone").unwrap();
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn corrupt_picture_is_an_error_and_the_gallery_drops_it() {
        let dir = temp_dir("corrupt");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("bad.png"), b"not a png").unwrap();
        assert!(load(&dir, "bad").is_err());
        let mut gallery = Gallery::new(Some(dir.clone()));
        assert!(gallery.get(&egui::Context::default(), "bad").is_none());
        assert!(!dir.join("bad.png").exists());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn gallery_drops_a_picture_past_the_texture_limit() {
        let dir = temp_dir("tall");
        let tall = Snapshot { width: 1, height: 4096, rgba: vec![200; 4096 * 4], taken: 1 };
        save(&dir, "tall", &tall).unwrap();
        let ctx = egui::Context::default();
        let max_side = ctx.input(|input| input.max_texture_side);
        assert!(max_side < 4096);
        let mut gallery = Gallery::new(Some(dir.clone()));
        assert!(gallery.get(&ctx, "tall").is_none());
        assert!(!dir.join("tall.png").exists());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn id_cannot_leave_the_folder() {
        let dir = temp_dir("escape");
        assert!(save(&dir, "../x", &picture()).is_err());
        assert_eq!(load(&dir, "../x").unwrap(), None);
    }

    #[test]
    fn framebuffer_shrinks_to_the_widest_kept() {
        let (width, height) = (1920, 1080);
        let rgba = vec![200; width * height * 4];
        let snapshot = Snapshot::from_framebuffer(&rgba, width, height, 0);
        assert_eq!((snapshot.width, snapshot.height), (MAX_WIDTH, 360));
        assert_eq!(snapshot.rgba.len(), MAX_WIDTH * 360 * 4);
        assert_eq!(&snapshot.rgba[..4], &[200, 200, 200, 255]);
        let small = Snapshot::from_framebuffer(&picture().rgba, 4, 3, 0);
        assert_eq!(small.rgba, picture().rgba);
    }

    /// A narrow, tall desktop kept its height and gave the gallery a
    /// texture past the GPU limit, where wgpu panics.
    #[test]
    fn tall_framebuffer_shrinks_to_the_tallest_kept() {
        let (width, height) = (640, 16384);
        let rgba = vec![200; width * height * 4];
        let snapshot = Snapshot::from_framebuffer(&rgba, width, height, 0);
        assert_eq!((snapshot.width, snapshot.height), (80, MAX_HEIGHT));
        assert_eq!(snapshot.rgba.len(), 80 * MAX_HEIGHT * 4);
        assert_eq!(&snapshot.rgba[..4], &[200, 200, 200, 255]);
    }
}
