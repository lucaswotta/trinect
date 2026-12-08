use flate2::Decompress;
use tokio::io::{AsyncRead, AsyncReadExt};
use zune_jpeg::JpegDecoder;
use zune_jpeg::zune_core::bytestream::ZCursor;
use zune_jpeg::zune_core::colorspace::ColorSpace;
use zune_jpeg::zune_core::options::DecoderOptions;

use super::inflate;
use crate::client::Error;

const FILL: u8 = 0x8;
const JPEG: u8 = 0x9;
const EXPLICIT_FILTER: u8 = 0x4;
const FILTER_COPY: u8 = 0;
const FILTER_PALETTE: u8 = 1;
const FILTER_GRADIENT: u8 = 2;
/// Data shorter than this is sent without zlib.
const MIN_TO_COMPRESS: usize = 12;

/// Tight rectangle decoder (rfbproto "Tight Encoding") with its four zlib
/// streams, which live as long as the connection.
pub(crate) struct Tight {
    streams: [Decompress; 4],
    inflated: Vec<u8>,
}

/// Decoded Tight rectangle: most subencodings produce pixels, fill produces
/// one colour so the framebuffer can paint it without a buffer.
pub(crate) enum TightRect {
    Pixels(Vec<u8>),
    Fill([u8; 4]),
}

impl Tight {
    pub(crate) fn new() -> Self {
        Self { streams: std::array::from_fn(|_| Decompress::new(true)), inflated: Vec::new() }
    }

    pub(crate) async fn read<R: AsyncRead + Unpin>(
        &mut self,
        reader: &mut R,
        width: usize,
        height: usize,
    ) -> Result<TightRect, Error> {
        let control = reader.read_u8().await?;
        for (index, stream) in self.streams.iter_mut().enumerate() {
            if control & (1 << index) != 0 {
                stream.reset(true);
            }
        }
        match control >> 4 {
            FILL => {
                let mut rgb = [0u8; 3];
                reader.read_exact(&mut rgb).await?;
                Ok(TightRect::Fill([rgb[0], rgb[1], rgb[2], 0xff]))
            }
            JPEG => {
                let length = compact_length(reader).await?;
                let mut jpeg = vec![0u8; length];
                reader.read_exact(&mut jpeg).await?;
                decode_jpeg(&jpeg, width, height).map(TightRect::Pixels)
            }
            basic if basic & 0x8 == 0 => {
                let stream = usize::from(basic & 0x3);
                let filter = if basic & EXPLICIT_FILTER != 0 { reader.read_u8().await? } else { FILTER_COPY };
                self.read_basic(reader, stream, filter, width, height).await.map(TightRect::Pixels)
            }
            other => Err(Error::Protocol(format!("Tight compression type {other:#x}"))),
        }
    }

    async fn read_basic<R: AsyncRead + Unpin>(
        &mut self,
        reader: &mut R,
        stream: usize,
        filter: u8,
        width: usize,
        height: usize,
    ) -> Result<Vec<u8>, Error> {
        match filter {
            FILTER_COPY => {
                let data = self.read_data(reader, stream, width * height * 3).await?;
                Ok(rgb_to_rgba(data))
            }
            FILTER_PALETTE => {
                let colors = usize::from(reader.read_u8().await?) + 1;
                let mut palette = vec![0u8; colors * 3];
                reader.read_exact(&mut palette).await?;
                let palette: Vec<[u8; 4]> =
                    palette.as_chunks::<3>().0.iter().map(|&[r, g, b]| [r, g, b, 0xff]).collect();
                let row_bytes = if colors == 2 { width.div_ceil(8) } else { width };
                let data = self.read_data(reader, stream, row_bytes * height).await?;
                // An empty rectangle carries no rows, and `chunks_exact(0)`
                // panics.
                if row_bytes == 0 {
                    return Ok(Vec::new());
                }
                let mut rgba = Vec::with_capacity(width * height * 4);
                for row in data.chunks_exact(row_bytes) {
                    for x in 0..width {
                        let index = if colors == 2 { (row[x / 8] >> (7 - x % 8)) & 1 } else { row[x] };
                        let color = palette
                            .get(usize::from(index))
                            .ok_or_else(|| Error::Protocol("Tight palette index out of range".into()))?;
                        rgba.extend_from_slice(color);
                    }
                }
                Ok(rgba)
            }
            FILTER_GRADIENT => {
                let data = self.read_data(reader, stream, width * height * 3).await?;
                Ok(rgb_to_rgba(&undo_gradient(data, width)))
            }
            other => Err(Error::Protocol(format!("Tight filter {other}"))),
        }
    }

    async fn read_data<R: AsyncRead + Unpin>(
        &mut self,
        reader: &mut R,
        stream: usize,
        expected: usize,
    ) -> Result<&[u8], Error> {
        if expected < MIN_TO_COMPRESS {
            self.inflated.resize(expected, 0);
            reader.read_exact(&mut self.inflated).await?;
            return Ok(&self.inflated);
        }
        let length = compact_length(reader).await?;
        let mut compressed = vec![0u8; length];
        reader.read_exact(&mut compressed).await?;
        inflate(&mut self.streams[stream], &compressed, &mut self.inflated, expected)?;
        if self.inflated.len() != expected {
            return Err(Error::Protocol(format!(
                "Tight data inflated to {} bytes, expected {expected}",
                self.inflated.len()
            )));
        }
        Ok(&self.inflated)
    }
}

/// One to three bytes, seven bits each, the last byte using all eight.
async fn compact_length<R: AsyncRead + Unpin>(reader: &mut R) -> Result<usize, Error> {
    let mut length = 0usize;
    for (index, shift) in [0, 7, 14].into_iter().enumerate() {
        let byte = reader.read_u8().await?;
        if index == 2 {
            return Ok(length | usize::from(byte) << shift);
        }
        length |= usize::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            break;
        }
    }
    Ok(length)
}

fn rgb_to_rgba(rgb: &[u8]) -> Vec<u8> {
    rgb.as_chunks::<3>().0.iter().flat_map(|&[r, g, b]| [r, g, b, 0xff]).collect()
}

/// Each component was sent as the difference from left + above - above-left.
fn undo_gradient(data: &[u8], width: usize) -> Vec<u8> {
    let row_bytes = width * 3;
    let mut out = vec![0u8; data.len()];
    if row_bytes == 0 {
        return out;
    }
    for (y, row) in data.chunks_exact(row_bytes).enumerate() {
        for x in 0..width {
            for c in 0..3 {
                let at = |x: usize, y: usize| i32::from(out[y * row_bytes + x * 3 + c]);
                let left = if x > 0 { at(x - 1, y) } else { 0 };
                let above = if y > 0 { at(x, y - 1) } else { 0 };
                let corner = if x > 0 && y > 0 { at(x - 1, y - 1) } else { 0 };
                let predicted = (left + above - corner).clamp(0, 255) as u8;
                out[y * row_bytes + x * 3 + c] = predicted.wrapping_add(row[x * 3 + c]);
            }
        }
    }
    out
}

fn decode_jpeg(jpeg: &[u8], width: usize, height: usize) -> Result<Vec<u8>, Error> {
    // The decoder allocates by the JPEG header; capping it at the rectangle
    // stops a 16384x16384 header from costing 1 GiB before the size check.
    let options = DecoderOptions::default()
        .jpeg_set_out_colorspace(ColorSpace::RGBA)
        .set_max_width(width)
        .set_max_height(height);
    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(jpeg), options);
    let rgba = decoder.decode().map_err(|error| Error::Protocol(format!("Tight JPEG: {error:?}")))?;
    let info = decoder.info().ok_or_else(|| Error::Protocol("Tight JPEG without header".into()))?;
    if usize::from(info.width) != width
        || usize::from(info.height) != height
        || rgba.len() != width * height * 4
    {
        return Err(Error::Protocol(format!(
            "Tight JPEG is {}x{}, rectangle is {width}x{height}",
            info.width, info.height
        )));
    }
    Ok(rgba)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn compact_length_uses_up_to_three_bytes() {
        assert_eq!(compact_length(&mut [0x05u8].as_slice()).await.unwrap(), 5);
        assert_eq!(compact_length(&mut [0x90u8, 0x4e].as_slice()).await.unwrap(), 10000);
        assert_eq!(compact_length(&mut [0xffu8, 0xff, 0xff].as_slice()).await.unwrap(), 4_194_303);
    }

    #[tokio::test]
    async fn short_palette_data_skips_zlib() {
        // Basic compression, stream 0, explicit filter: palette of 2,
        // 4x1 pixels packed in one byte (below the zlib threshold).
        let data = [0x40, FILTER_PALETTE, 1, 1, 2, 3, 4, 5, 6, 0b0110_0000];
        let rect = Tight::new().read(&mut data.as_slice(), 4, 1).await.unwrap();
        let TightRect::Pixels(rgba) = rect else { panic!("expected pixels") };
        let a = [1, 2, 3, 0xff];
        let b = [4, 5, 6, 0xff];
        assert_eq!(rgba, [a, b, b, a].concat());
    }

    #[test]
    fn jpeg_larger_than_the_rectangle_is_refused_from_its_header() {
        // SOI, then a baseline SOF0 of 16384x16384 with one component.
        let jpeg = [0xff, 0xd8, 0xff, 0xc0, 0, 11, 8, 0x40, 0, 0x40, 0, 1, 1, 0x11, 0];
        let Err(Error::Protocol(reason)) = decode_jpeg(&jpeg, 16, 16) else {
            panic!("oversized JPEG accepted");
        };
        assert!(reason.contains("limit"), "{reason}");
    }

    #[test]
    fn gradient_round_trip() {
        let pixels: Vec<u8> = (0..2 * 2 * 3).map(|i| (i * 37 % 256) as u8).collect();
        // Encode with the same predictor, then decode.
        let mut encoded = vec![0u8; pixels.len()];
        for y in 0..2 {
            for x in 0..2 {
                for c in 0..3 {
                    let at = |x: usize, y: usize| i32::from(pixels[y * 6 + x * 3 + c]);
                    let left = if x > 0 { at(x - 1, y) } else { 0 };
                    let above = if y > 0 { at(x, y - 1) } else { 0 };
                    let corner = if x > 0 && y > 0 { at(x - 1, y - 1) } else { 0 };
                    let predicted = (left + above - corner).clamp(0, 255) as u8;
                    encoded[y * 6 + x * 3 + c] = pixels[y * 6 + x * 3 + c].wrapping_sub(predicted);
                }
            }
        }
        assert_eq!(undo_gradient(&encoded, 2), pixels);
    }
}
