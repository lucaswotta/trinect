use flate2::Decompress;
use tokio::io::{AsyncRead, AsyncReadExt};

use super::{Bytes, inflate};
use crate::client::Error;

const TILE: usize = 64;

/// ZRLE keeps one zlib stream for the whole connection (RFC 6143 7.7.6).
pub(crate) struct Zrle {
    stream: Decompress,
    inflated: Vec<u8>,
}

impl Zrle {
    pub(crate) fn new() -> Self {
        Self { stream: Decompress::new(true), inflated: Vec::new() }
    }

    pub(crate) async fn read<R: AsyncRead + Unpin>(
        &mut self,
        reader: &mut R,
        width: usize,
        height: usize,
    ) -> Result<Vec<u8>, Error> {
        let length = reader.read_u32().await? as usize;
        // zlib never grows data by more than a few bytes per block.
        if length > width * height * 4 + 64 * 1024 {
            return Err(Error::Protocol(format!(
                "ZRLE payload of {length} bytes for a {width}x{height} rectangle"
            )));
        }
        let mut compressed = vec![0u8; length];
        reader.read_exact(&mut compressed).await?;
        inflate(&mut self.stream, &compressed, &mut self.inflated, max_inflated(width, height))?;
        decode(&self.inflated, width, height)
    }
}

/// Most bytes a valid rectangle can inflate to. Per tile: the subencoding
/// byte, a palette of up to 127 CPIXELs, and at most 4 bytes per pixel,
/// which plain RLE reaches with runs of one (CPIXEL plus length byte).
fn max_inflated(width: usize, height: usize) -> usize {
    let tiles = width.div_ceil(TILE) * height.div_ceil(TILE);
    width * height * 4 + tiles * (1 + 127 * 3)
}

/// With 32 bpp and depth 24 a CPIXEL is the three low bytes: B, G, R.
fn cpixel(bytes: &mut Bytes) -> Result<[u8; 4], Error> {
    let p = bytes.take(3)?;
    Ok([p[2], p[1], p[0], 0xff])
}

fn run_length(bytes: &mut Bytes) -> Result<usize, Error> {
    let mut length = 1usize;
    loop {
        let byte = bytes.u8()?;
        length += usize::from(byte);
        if byte != 255 {
            return Ok(length);
        }
    }
}

fn decode(data: &[u8], width: usize, height: usize) -> Result<Vec<u8>, Error> {
    let mut bytes = Bytes::new(data, "ZRLE");
    let mut rgba = vec![0u8; width * height * 4];
    for tile_y in (0..height).step_by(TILE) {
        for tile_x in (0..width).step_by(TILE) {
            let tile_w = TILE.min(width - tile_x);
            let tile_h = TILE.min(height - tile_y);
            let mut tile = vec![[0u8; 4]; tile_w * tile_h];
            decode_tile(&mut bytes, &mut tile, tile_w)?;
            for (row, pixels) in tile.chunks_exact(tile_w).enumerate() {
                let start = ((tile_y + row) * width + tile_x) * 4;
                for (dst, src) in
                    rgba[start..start + tile_w * 4].as_chunks_mut::<4>().0.iter_mut().zip(pixels)
                {
                    *dst = *src;
                }
            }
        }
    }
    if bytes.remaining() != 0 {
        return Err(Error::Protocol(format!("{} trailing ZRLE bytes", bytes.remaining())));
    }
    Ok(rgba)
}

fn decode_tile(bytes: &mut Bytes, tile: &mut [[u8; 4]], tile_w: usize) -> Result<(), Error> {
    let subencoding = bytes.u8()?;
    match subencoding {
        0 => {
            for pixel in tile.iter_mut() {
                *pixel = cpixel(bytes)?;
            }
        }
        1 => {
            let color = cpixel(bytes)?;
            tile.fill(color);
        }
        2..=16 => {
            let palette = read_palette(bytes, usize::from(subencoding))?;
            let bits = match subencoding {
                2 => 1,
                3..=4 => 2,
                _ => 4,
            };
            let row_bytes = (tile_w * bits).div_ceil(8);
            let mask = (1u8 << bits) - 1;
            for row in tile.chunks_exact_mut(tile_w) {
                let packed = bytes.take(row_bytes)?;
                for (x, pixel) in row.iter_mut().enumerate() {
                    let bit = x * bits;
                    let index = (packed[bit / 8] >> (8 - bits - bit % 8)) & mask;
                    *pixel = *palette
                        .get(usize::from(index))
                        .ok_or_else(|| Error::Protocol("ZRLE palette index out of range".into()))?;
                }
            }
        }
        128 => {
            let mut filled = 0;
            while filled < tile.len() {
                let color = cpixel(bytes)?;
                let run = run_length(bytes)?;
                fill_run(tile, &mut filled, run, color)?;
            }
        }
        130..=255 => {
            let palette = read_palette(bytes, usize::from(subencoding - 128))?;
            let mut filled = 0;
            while filled < tile.len() {
                let index = bytes.u8()?;
                let run = if index & 0x80 != 0 { run_length(bytes)? } else { 1 };
                let color = *palette
                    .get(usize::from(index & 0x7f))
                    .ok_or_else(|| Error::Protocol("ZRLE palette index out of range".into()))?;
                fill_run(tile, &mut filled, run, color)?;
            }
        }
        other => return Err(Error::Protocol(format!("ZRLE subencoding {other}"))),
    }
    Ok(())
}

fn read_palette(bytes: &mut Bytes, size: usize) -> Result<Vec<[u8; 4]>, Error> {
    (0..size).map(|_| cpixel(bytes)).collect()
}

fn fill_run(tile: &mut [[u8; 4]], filled: &mut usize, run: usize, color: [u8; 4]) -> Result<(), Error> {
    let end = *filled + run;
    if end > tile.len() {
        return Err(Error::Protocol("ZRLE run longer than its tile".into()));
    }
    tile[*filled..end].fill(color);
    *filled = end;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_packed_palette_and_palette_rle() {
        // 3x2 rectangle, one tile, palette of 2 (1 bit per pixel, rows
        // padded to a byte): row 0 = 1,0,1; row 1 = 0,0,1.
        let data = [2, 0, 0, 0xff, 0, 0xff, 0, 0b1010_0000, 0b0010_0000];
        let rgba = decode(&data, 3, 2).unwrap();
        let red = [0xff, 0, 0, 0xff];
        let green = [0, 0xff, 0, 0xff];
        let pixels = rgba.as_chunks::<4>().0.to_vec();
        assert_eq!(pixels, vec![green, red, green, red, red, green]);

        // Palette RLE: index 0 run of 5 (0x80 flag, 5-1=4), then index 1.
        let data = [130, 0, 0, 0xff, 0, 0xff, 0, 0x80, 4, 1];
        let rgba = decode(&data, 3, 2).unwrap();
        assert_eq!(&rgba[20..24], &green);
        assert_eq!(&rgba[16..20], &red);
    }

    #[test]
    fn rejects_overlong_run() {
        let data = [128, 1, 2, 3, 9];
        assert!(matches!(decode(&data, 2, 2), Err(Error::Protocol(_))));
    }
}
