use tokio::io::{AsyncRead, AsyncReadExt};

use super::bgrx_to_rgba;
use crate::client::Error;

const MAX_SIDE: u16 = 1024;

/// Remote cursor shape sent with the Cursor pseudo-encoding, for the viewer
/// to draw locally at the pointer position.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cursor {
    pub width: u16,
    pub height: u16,
    pub hotspot_x: u16,
    pub hotspot_y: u16,
    /// RGBA, alpha 0 where the bitmask hides the pixel.
    pub rgba: Vec<u8>,
}

/// Reads the pixels and bitmask that follow a Cursor rectangle header, whose
/// x and y carry the hotspot.
pub(crate) async fn read<R: AsyncRead + Unpin>(
    reader: &mut R,
    width: u16,
    height: u16,
    hotspot_x: u16,
    hotspot_y: u16,
) -> Result<Cursor, Error> {
    // Cursors are at most a few hundred pixels across; the ceiling keeps a
    // server from making the client allocate gigabytes for one.
    if width > MAX_SIDE || height > MAX_SIDE {
        return Err(Error::Protocol(format!("cursor of {width}x{height} is too large")));
    }
    let (w, h) = (usize::from(width), usize::from(height));
    let mut pixels = vec![0u8; w * h * 4];
    reader.read_exact(&mut pixels).await?;
    let mask_row = w.div_ceil(8);
    let mut mask = vec![0u8; mask_row * h];
    reader.read_exact(&mut mask).await?;

    let mut rgba = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        for x in 0..w {
            let mut pixel = bgrx_to_rgba(&pixels[(y * w + x) * 4..]);
            if mask[y * mask_row + x / 8] & (0x80 >> (x % 8)) == 0 {
                pixel[3] = 0;
            }
            rgba.extend_from_slice(&pixel);
        }
    }
    Ok(Cursor {
        width,
        height,
        hotspot_x: hotspot_x.min(width.saturating_sub(1)),
        hotspot_y: hotspot_y.min(height.saturating_sub(1)),
        rgba,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn bitmask_sets_alpha() {
        let mut data = vec![0xff, 0, 0, 0, 0, 0xff, 0, 0];
        data.push(0b1000_0000);
        let cursor = read(&mut data.as_slice(), 2, 1, 5, 0).await.unwrap();
        assert_eq!(cursor.rgba, vec![0, 0, 0xff, 0xff, 0, 0xff, 0, 0]);
        assert_eq!((cursor.hotspot_x, cursor.hotspot_y), (1, 0));
    }
}
