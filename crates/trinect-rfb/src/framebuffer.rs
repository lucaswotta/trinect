/// Axis-aligned region of the remote screen, in framebuffer pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: u16,
    pub y: u16,
    pub width: u16,
    pub height: u16,
}

impl Rect {
    pub fn is_empty(self) -> bool {
        self.width == 0 || self.height == 0
    }

    fn union(self, other: Rect) -> Rect {
        let left = self.x.min(other.x);
        let top = self.y.min(other.y);
        let right = (self.x + self.width).max(other.x + other.width);
        let bottom = (self.y + self.height).max(other.y + other.height);
        Rect { x: left, y: top, width: right - left, height: bottom - top }
    }
}

/// One monitor of the remote desktop, from ExtendedDesktopSize.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Screen {
    pub id: u32,
    pub rect: Rect,
}

/// Local copy of the remote screen as RGBA8, plus the region changed since
/// the viewer last took it.
#[derive(Debug, Clone)]
pub struct Framebuffer {
    width: u16,
    height: u16,
    rgba: Vec<u8>,
    dirty: Option<Rect>,
    resized: bool,
    screens: Vec<Screen>,
}

impl Framebuffer {
    pub fn new(width: u16, height: u16) -> Self {
        Self {
            width,
            height,
            rgba: vec![0; usize::from(width) * usize::from(height) * 4],
            dirty: None,
            resized: true,
            screens: Vec::new(),
        }
    }

    pub fn width(&self) -> u16 {
        self.width
    }

    pub fn height(&self) -> u16 {
        self.height
    }

    /// Monitors of the remote desktop; empty unless the server supports
    /// ExtendedDesktopSize.
    pub fn screens(&self) -> &[Screen] {
        &self.screens
    }

    pub fn rgba(&self) -> &[u8] {
        &self.rgba
    }

    /// Returns what changed since the last call: `Full` after a resize,
    /// otherwise the bounding box of every update.
    pub fn take_changes(&mut self) -> Changes {
        if std::mem::take(&mut self.resized) {
            self.dirty = None;
            return Changes::Full;
        }
        match self.dirty.take() {
            Some(rect) => Changes::Region(rect),
            None => Changes::None,
        }
    }

    /// Copies the RGBA pixels of `rect` into a new buffer.
    pub fn region_rgba(&self, rect: Rect) -> Vec<u8> {
        let row_bytes = usize::from(rect.width) * 4;
        let mut out = Vec::with_capacity(row_bytes * usize::from(rect.height));
        for row in rect.y..rect.y + rect.height {
            let start = self.offset(rect.x, row);
            out.extend_from_slice(&self.rgba[start..start + row_bytes]);
        }
        out
    }

    pub(crate) fn resize(&mut self, width: u16, height: u16) {
        *self = Self::new(width, height);
    }

    pub(crate) fn set_screens(&mut self, screens: Vec<Screen>) {
        self.screens = screens;
    }

    pub(crate) fn contains(&self, rect: Rect) -> bool {
        u32::from(rect.x) + u32::from(rect.width) <= u32::from(self.width)
            && u32::from(rect.y) + u32::from(rect.height) <= u32::from(self.height)
    }

    /// Writes pixels in the negotiated wire format (32 bpp, little endian,
    /// red shift 16, green 8, blue 0), which arrive as B, G, R, padding.
    pub(crate) fn put_bgrx(&mut self, rect: Rect, bgrx: &[u8]) {
        // `chunks_exact(0)` panics, and an empty rectangle changes nothing.
        if rect.is_empty() {
            return;
        }
        let width = usize::from(rect.width);
        for (row_index, row) in bgrx.chunks_exact(width * 4).enumerate() {
            let start = self.offset(rect.x, rect.y + row_index as u16);
            let target = &mut self.rgba[start..start + width * 4];
            for (dst, src) in target.as_chunks_mut::<4>().0.iter_mut().zip(row.as_chunks::<4>().0) {
                *dst = [src[2], src[1], src[0], 0xff];
            }
        }
        self.mark_dirty(rect);
    }

    /// Writes RGBA pixels already converted by a decoder.
    pub(crate) fn put_rgba(&mut self, rect: Rect, rgba: &[u8]) {
        if rect.is_empty() {
            return;
        }
        let row_bytes = usize::from(rect.width) * 4;
        for (row_index, row) in rgba.chunks_exact(row_bytes).enumerate() {
            let start = self.offset(rect.x, rect.y + row_index as u16);
            self.rgba[start..start + row_bytes].copy_from_slice(row);
        }
        self.mark_dirty(rect);
    }

    pub(crate) fn fill(&mut self, rect: Rect, color: [u8; 4]) {
        for row in rect.y..rect.y + rect.height {
            let start = self.offset(rect.x, row);
            for pixel in self.rgba[start..start + usize::from(rect.width) * 4].as_chunks_mut::<4>().0 {
                *pixel = color;
            }
        }
        self.mark_dirty(rect);
    }

    pub(crate) fn copy_rect(&mut self, dst: Rect, src_x: u16, src_y: u16) {
        let row_bytes = usize::from(dst.width) * 4;
        let rows: Box<dyn Iterator<Item = u16>> =
            if src_y < dst.y { Box::new((0..dst.height).rev()) } else { Box::new(0..dst.height) };
        for row in rows {
            let from = self.offset(src_x, src_y + row);
            let to = self.offset(dst.x, dst.y + row);
            self.rgba.copy_within(from..from + row_bytes, to);
        }
        self.mark_dirty(dst);
    }

    fn offset(&self, x: u16, y: u16) -> usize {
        (usize::from(y) * usize::from(self.width) + usize::from(x)) * 4
    }

    fn mark_dirty(&mut self, rect: Rect) {
        // The viewer uploads the dirty region as a texture patch, which
        // cannot be empty.
        if rect.is_empty() {
            return;
        }
        self.dirty = Some(match self.dirty {
            Some(existing) => existing.union(rect),
            None => rect,
        });
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Changes {
    None,
    Full,
    Region(Rect),
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: u16, y: u16, width: u16, height: u16) -> Rect {
        Rect { x, y, width, height }
    }

    #[test]
    fn put_converts_bgrx_to_rgba_and_tracks_dirty_region() {
        let mut fb = Framebuffer::new(4, 4);
        assert_eq!(fb.take_changes(), Changes::Full);
        fb.put_bgrx(rect(1, 1, 1, 1), &[0x10, 0x20, 0x30, 0x00]);
        fb.put_bgrx(rect(3, 2, 1, 1), &[0, 0, 0, 0]);
        assert_eq!(fb.region_rgba(rect(1, 1, 1, 1)), vec![0x30, 0x20, 0x10, 0xff]);
        assert_eq!(fb.take_changes(), Changes::Region(rect(1, 1, 3, 2)));
        assert_eq!(fb.take_changes(), Changes::None);
    }

    #[test]
    fn copy_rect_handles_overlapping_downward_move() {
        let mut fb = Framebuffer::new(1, 3);
        fb.put_bgrx(rect(0, 0, 1, 2), &[1, 0, 0, 0, 2, 0, 0, 0]);
        fb.copy_rect(rect(0, 1, 1, 2), 0, 0);
        let blues: Vec<u8> = fb.rgba().chunks(4).map(|px| px[2]).collect();
        assert_eq!(blues, vec![1, 1, 2]);
    }
}
