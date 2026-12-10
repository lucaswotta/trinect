//! Last picture of each VNC connection, kept when its session closes.
//!
//! The catalog grid draws these files and never connects: one PNG per
//! connection id in the cache folder, with the time it was taken in a text
//! chunk. A picture is what the screen was then, not what it is now.

use std::collections::HashMap;
use std::fs;
use std::io::{self, BufReader, BufWriter};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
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

/// What the gallery has for a connection this frame.
pub enum Picture<'a> {
    Ready(&'a Shown),
    /// Being read off the interface thread; the tile waits without text.
    Loading,
    /// No picture, or one that could not be read.
    Missing,
}

/// Textures kept at once: past it the least recently drawn are dropped and
/// read again when they scroll back. A 640x480 picture is 1.2 MB of RGBA.
/// Textures drawn in this frame or the one before stay past it, since a
/// large screen shows more cards than this and dropping a card on screen
/// made the grid read its pictures again every frame.
pub const KEPT_TEXTURES: usize = 100;

enum Slot {
    /// Waits for the reader with this ticket; an older answer is stale.
    Loading(u64),
    Missing,
    Ready {
        shown: Shown,
        used: u64,
        /// The egui pass it was last drawn in.
        pass: u64,
    },
}

/// What the reader thread sends back: the picture as an image, ready for
/// a texture, or `None`.
type Loaded = (String, u64, Option<(ColorImage, u64)>);
/// A connection id, its ticket and the largest texture side.
type Request = (String, u64, usize);

/// The pictures of the grid as textures. Files are read and decoded on a
/// thread of their own, since hundreds of them in one frame froze the
/// window, and past [`KEPT_TEXTURES`] only the ones on screen stay in
/// memory.
pub struct Gallery {
    dir: Option<PathBuf>,
    slots: HashMap<String, Slot>,
    capacity: usize,
    /// Counts the pictures drawn, to know which was drawn longest ago.
    uses: u64,
    tickets: u64,
    reader: Option<(Sender<Request>, Receiver<Loaded>)>,
}

impl Gallery {
    pub fn new(dir: Option<PathBuf>) -> Self {
        Self::with_capacity(dir, KEPT_TEXTURES)
    }

    fn with_capacity(dir: Option<PathBuf>, capacity: usize) -> Self {
        Self { dir, slots: HashMap::new(), capacity, uses: 0, tickets: 0, reader: None }
    }

    pub fn get(&mut self, ctx: &egui::Context, id: &str) -> Picture<'_> {
        self.receive(ctx);
        let Some(dir) = self.dir.clone() else { return Picture::Missing };
        if !self.slots.contains_key(id) {
            self.tickets += 1;
            let ticket = self.tickets;
            let max_side = ctx.input(|input| input.max_texture_side);
            let (requests, _) = self.reader.get_or_insert_with(|| spawn_reader(dir, ctx.clone()));
            if requests.send((id.to_string(), ticket, max_side)).is_err() {
                return Picture::Missing;
            }
            self.slots.insert(id.to_string(), Slot::Loading(ticket));
        }
        self.uses += 1;
        match self.slots.get_mut(id) {
            Some(Slot::Ready { shown, used, pass }) => {
                *used = self.uses;
                *pass = ctx.cumulative_pass_nr();
                Picture::Ready(shown)
            }
            Some(Slot::Loading(_)) => Picture::Loading,
            _ => Picture::Missing,
        }
    }

    /// Turns what the reader sent into textures and drops the textures
    /// drawn longest ago past the capacity.
    fn receive(&mut self, ctx: &egui::Context) {
        let Some((_, answers)) = &self.reader else { return };
        while let Ok((id, ticket, image)) = answers.try_recv() {
            if !matches!(self.slots.get(&id), Some(Slot::Loading(waiting)) if *waiting == ticket) {
                continue;
            }
            self.uses += 1;
            let slot = match image {
                Some((image, taken)) => {
                    let texture = ctx.load_texture(format!("snapshot-{id}"), image, TextureOptions::LINEAR);
                    Slot::Ready {
                        shown: Shown { texture, taken },
                        used: self.uses,
                        pass: ctx.cumulative_pass_nr(),
                    }
                }
                None => Slot::Missing,
            };
            self.slots.insert(id, slot);
        }
        // At the start of a frame its cards were last drawn in the frame
        // before, so both count as on screen.
        let on_screen = ctx.cumulative_pass_nr().saturating_sub(1);
        let mut kept = 0;
        let mut off_screen: Vec<(u64, String)> = Vec::new();
        for (id, slot) in &self.slots {
            if let Slot::Ready { used, pass, .. } = slot {
                kept += 1;
                if *pass < on_screen {
                    off_screen.push((*used, id.clone()));
                }
            }
        }
        if kept > self.capacity {
            off_screen.sort_unstable();
            for (_, id) in off_screen.iter().take(kept - self.capacity) {
                self.slots.remove(id);
            }
        }
    }

    /// Connections whose picture was asked for and not dropped since.
    #[cfg(test)]
    pub fn asked(&self) -> usize {
        self.slots.len()
    }

    /// Keeps a new picture and drops the texture of the old one.
    pub fn save(&mut self, id: &str, snapshot: &Snapshot) -> io::Result<()> {
        self.slots.remove(id);
        match &self.dir {
            Some(dir) => save(dir, id, snapshot),
            None => Ok(()),
        }
    }

    /// The picture of `from` becomes also that of `to`, which keeps its
    /// own if it has one.
    pub fn copy(&mut self, from: &str, to: &str) -> io::Result<()> {
        let Some(dir) = &self.dir else { return Ok(()) };
        let (Some(source), Some(target)) = (path(dir, from), path(dir, to)) else { return Ok(()) };
        if target.exists() || !source.exists() {
            return Ok(());
        }
        let partial = target.with_extension("png.part");
        fs::copy(&source, &partial)?;
        fs::rename(partial, target)?;
        self.slots.remove(to);
        Ok(())
    }

    pub fn remove(&mut self, id: &str) -> io::Result<()> {
        self.slots.remove(id);
        match &self.dir {
            Some(dir) => remove(dir, id),
            None => Ok(()),
        }
    }
}

/// One thread reads the pictures in the order asked and wakes the window
/// as each one is ready.
fn spawn_reader(dir: PathBuf, ctx: egui::Context) -> (Sender<Request>, Receiver<Loaded>) {
    let (requests, asked) = mpsc::channel::<Request>();
    let (answer, answers) = mpsc::channel();
    std::thread::Builder::new()
        .name("snapshot-reader".into())
        .spawn(move || {
            for (id, ticket, max_side) in asked {
                let image = match load(&dir, &id) {
                    Ok(Some(snapshot)) if snapshot.width.max(snapshot.height) <= max_side => {
                        let size = [snapshot.width, snapshot.height];
                        Some((ColorImage::from_rgba_unmultiplied(size, &snapshot.rgba), snapshot.taken))
                    }
                    Ok(None) => None,
                    // A broken file is dropped; the next session close writes it again.
                    // So is one past the GPU limit, which an older version
                    // could write and wgpu panics on.
                    _ => {
                        remove(&dir, &id).ok();
                        None
                    }
                };
                if answer.send((id, ticket, image)).is_err() {
                    return;
                }
                ctx.request_repaint();
            }
        })
        .expect("spawn the snapshot reader");
    (requests, answers)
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

    /// Asks until the reader answers; the taken time of the picture.
    fn settle(gallery: &mut Gallery, ctx: &egui::Context, id: &str) -> Option<u64> {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            match gallery.get(ctx, id) {
                Picture::Ready(shown) => return Some(shown.taken),
                Picture::Missing => return None,
                Picture::Loading => {
                    assert!(std::time::Instant::now() < deadline, "the reader did not answer");
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
            }
        }
    }

    fn next_frame(ctx: &egui::Context) {
        ctx.run_ui(egui::RawInput::default(), |_| {}).textures_delta.clear();
    }

    fn ready(gallery: &Gallery) -> Vec<&str> {
        let mut ids: Vec<&str> = gallery
            .slots
            .iter()
            .filter(|(_, slot)| matches!(slot, Slot::Ready { .. }))
            .map(|(id, _)| id.as_str())
            .collect();
        ids.sort_unstable();
        ids
    }

    /// The grid froze reading every picture in one frame: the first ask
    /// only queues the file, and the picture comes on a later frame.
    #[test]
    fn gallery_reads_off_the_interface_thread() {
        let dir = temp_dir("async");
        save(&dir, "a", &picture()).unwrap();
        let ctx = egui::Context::default();
        let mut gallery = Gallery::new(Some(dir.clone()));
        assert!(matches!(gallery.get(&ctx, "a"), Picture::Loading));
        assert_eq!(settle(&mut gallery, &ctx, "a"), Some(picture().taken));
        assert_eq!(settle(&mut gallery, &ctx, "none"), None);
        assert!(matches!(Gallery::new(None).get(&ctx, "a"), Picture::Missing));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn gallery_drops_the_textures_drawn_longest_ago() {
        let dir = temp_dir("capacity");
        for id in ["a", "b", "c"] {
            save(&dir, id, &picture()).unwrap();
        }
        let ctx = egui::Context::default();
        let mut gallery = Gallery::with_capacity(Some(dir.clone()), 2);
        for id in ["a", "b", "a", "c"] {
            settle(&mut gallery, &ctx, id);
            next_frame(&ctx);
        }
        gallery.get(&ctx, "a");
        assert_eq!(ready(&gallery), ["a", "c"]);
        assert_eq!(settle(&mut gallery, &ctx, "b"), Some(picture().taken), "read again when drawn again");
        fs::remove_dir_all(dir).unwrap();
    }

    /// A large screen showed more cards than the capacity, and dropping the
    /// ones on screen made the grid read them again every frame.
    #[test]
    fn gallery_keeps_every_texture_on_screen() {
        let dir = temp_dir("on-screen");
        let ids = ["a", "b", "c"];
        for id in ids {
            save(&dir, id, &picture()).unwrap();
        }
        let ctx = egui::Context::default();
        let mut gallery = Gallery::with_capacity(Some(dir.clone()), 2);
        for id in ids {
            settle(&mut gallery, &ctx, id);
        }
        for _ in 0..3 {
            next_frame(&ctx);
            for id in ids {
                assert!(matches!(gallery.get(&ctx, id), Picture::Ready(_)), "{id} was read again");
            }
        }
        assert_eq!(ready(&gallery), ids);
        next_frame(&ctx);
        next_frame(&ctx);
        gallery.get(&ctx, "c");
        assert_eq!(ready(&gallery), ["b", "c"], "off screen, the capacity holds again");
        fs::remove_dir_all(dir).unwrap();
    }

    /// A picture saved while the old one was being read wins.
    #[test]
    fn answer_for_a_replaced_picture_is_dropped() {
        let dir = temp_dir("stale");
        save(&dir, "a", &picture()).unwrap();
        let ctx = egui::Context::default();
        let mut gallery = Gallery::new(Some(dir.clone()));
        assert!(matches!(gallery.get(&ctx, "a"), Picture::Loading));
        let newer = Snapshot { taken: picture().taken + 60, ..picture() };
        gallery.save("a", &newer).unwrap();
        assert_eq!(settle(&mut gallery, &ctx, "a"), Some(newer.taken));
        fs::remove_dir_all(dir).unwrap();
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
        assert!(settle(&mut gallery, &egui::Context::default(), "bad").is_none());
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
        assert!(settle(&mut gallery, &ctx, "tall").is_none());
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
