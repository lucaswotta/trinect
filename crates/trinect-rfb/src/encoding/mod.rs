//! Rectangle encodings and pseudo-encodings (RFC 6143 section 7.7 and the
//! community extensions documented in the rfbproto repository).

pub(crate) mod cursor;
pub(crate) mod hextile;
pub(crate) mod tight;
pub(crate) mod zrle;

use flate2::{Decompress, FlushDecompress, Status};

use crate::client::Error;

pub(crate) const RAW: i32 = 0;
pub(crate) const COPY_RECT: i32 = 1;
pub(crate) const HEXTILE: i32 = 5;
pub(crate) const TIGHT: i32 = 7;
pub(crate) const ZRLE: i32 = 16;
pub(crate) const DESKTOP_SIZE: i32 = -223;
pub(crate) const LAST_RECT: i32 = -224;
pub(crate) const CURSOR: i32 = -239;
pub(crate) const EXTENDED_DESKTOP_SIZE: i32 = -308;
/// Tight JPEG quality levels 0..=9 are -32..=-23.
pub(crate) const JPEG_QUALITY_0: i32 = -32;
/// Tight compression levels 0..=9 are -256..=-247.
pub(crate) const COMPRESS_LEVEL_0: i32 = -256;

/// Rectangle encodings the client can ask for, in the order of preference
/// given by `Config::encodings`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Encoding {
    Raw,
    CopyRect,
    Hextile,
    Zrle,
    Tight,
}

impl Encoding {
    /// Preference used when the configuration names none: the compressed
    /// encodings first, Raw last as the universal fallback.
    pub const DEFAULT_ORDER: [Encoding; 5] =
        [Encoding::Tight, Encoding::Zrle, Encoding::Hextile, Encoding::CopyRect, Encoding::Raw];

    pub fn code(self) -> i32 {
        match self {
            Encoding::Raw => RAW,
            Encoding::CopyRect => COPY_RECT,
            Encoding::Hextile => HEXTILE,
            Encoding::Zrle => ZRLE,
            Encoding::Tight => TIGHT,
        }
    }

    pub fn from_name(name: &str) -> Option<Encoding> {
        Some(match name.to_ascii_lowercase().as_str() {
            "raw" => Encoding::Raw,
            "copyrect" => Encoding::CopyRect,
            "hextile" => Encoding::Hextile,
            "zrle" => Encoding::Zrle,
            "tight" => Encoding::Tight,
            _ => return None,
        })
    }
}

/// Human-readable name of an encoding or pseudo-encoding number.
pub fn encoding_name(code: i32) -> String {
    match code {
        RAW => "Raw".into(),
        COPY_RECT => "CopyRect".into(),
        HEXTILE => "Hextile".into(),
        TIGHT => "Tight".into(),
        ZRLE => "ZRLE".into(),
        DESKTOP_SIZE => "DesktopSize".into(),
        LAST_RECT => "LastRect".into(),
        CURSOR => "Cursor".into(),
        EXTENDED_DESKTOP_SIZE => "ExtendedDesktopSize".into(),
        other => format!("encoding {other}"),
    }
}

/// Wire pixel in the negotiated format (32 bpp little endian, red shift 16)
/// arrives as B, G, R, padding.
pub(crate) fn bgrx_to_rgba(pixel: &[u8]) -> [u8; 4] {
    [pixel[2], pixel[1], pixel[0], 0xff]
}

/// Fills a `width`-pixel-wide RGBA buffer region with one colour.
pub(crate) fn fill_region(
    buffer: &mut [u8],
    width: usize,
    area: (usize, usize, usize, usize),
    color: [u8; 4],
) {
    let (x, y, w, h) = area;
    for row in y..y + h {
        let start = (row * width + x) * 4;
        for pixel in buffer[start..start + w * 4].as_chunks_mut::<4>().0 {
            *pixel = color;
        }
    }
}

/// Cursor over decompressed data; every read past the end is a protocol error.
pub(crate) struct Bytes<'a> {
    data: &'a [u8],
    position: usize,
    context: &'static str,
}

impl<'a> Bytes<'a> {
    pub(crate) fn new(data: &'a [u8], context: &'static str) -> Self {
        Self { data, position: 0, context }
    }

    pub(crate) fn take(&mut self, count: usize) -> Result<&'a [u8], Error> {
        let end = self.position.checked_add(count).filter(|&end| end <= self.data.len());
        let Some(end) = end else {
            return Err(Error::Protocol(format!("truncated {} data", self.context)));
        };
        let slice = &self.data[self.position..end];
        self.position = end;
        Ok(slice)
    }

    pub(crate) fn u8(&mut self) -> Result<u8, Error> {
        Ok(self.take(1)?[0])
    }

    pub(crate) fn remaining(&self) -> usize {
        self.data.len() - self.position
    }
}

/// Inflates `input` with a zlib stream that persists across rectangles and
/// appends the result to `output`, which is cleared first. More than
/// `limit` bytes of output is a protocol error: a few MB of zlib can
/// inflate to GB, so the check cannot wait until the end.
pub(crate) fn inflate(
    stream: &mut Decompress,
    input: &[u8],
    output: &mut Vec<u8>,
    limit: usize,
) -> Result<(), Error> {
    output.clear();
    let mut consumed = 0usize;
    loop {
        if output.capacity() - output.len() < 16 * 1024 {
            // One byte past the limit is enough to tell it was exceeded.
            let room = (limit + 1).saturating_sub(output.len());
            output.reserve_exact(input.len().saturating_mul(4).max(64 * 1024).min(room));
        }
        let (in_before, out_before) = (stream.total_in(), stream.total_out());
        let status = stream
            .decompress_vec(&input[consumed..], output, FlushDecompress::Sync)
            .map_err(|error| Error::Protocol(format!("zlib: {error}")))?;
        consumed += (stream.total_in() - in_before) as usize;
        let produced = stream.total_out() - out_before;
        if output.len() > limit {
            return Err(Error::Protocol(format!("zlib data inflates past {limit} bytes")));
        }
        let output_full = output.len() == output.capacity();
        if status == Status::StreamEnd || (consumed == input.len() && !output_full) {
            return Ok(());
        }
        if produced == 0 && stream.total_in() == in_before && !output_full {
            return Err(Error::Protocol("zlib stream made no progress".into()));
        }
    }
}

#[cfg(test)]
mod tests {
    use flate2::{Compress, Compression, FlushCompress};

    use super::*;

    fn deflate_chunks(chunks: &[&[u8]]) -> Vec<Vec<u8>> {
        let mut compressor = Compress::new(Compression::default(), true);
        chunks
            .iter()
            .map(|chunk| {
                let mut out = Vec::with_capacity(chunk.len() + 64);
                compressor.compress_vec(chunk, &mut out, FlushCompress::Sync).unwrap();
                out
            })
            .collect()
    }

    #[test]
    fn inflate_keeps_dictionary_across_chunks() {
        let first = vec![7u8; 300_000];
        let second = b"second rectangle".to_vec();
        let compressed = deflate_chunks(&[&first, &second]);
        let mut stream = Decompress::new(true);
        let mut output = Vec::new();
        inflate(&mut stream, &compressed[0], &mut output, first.len()).unwrap();
        assert_eq!(output, first);
        inflate(&mut stream, &compressed[1], &mut output, second.len()).unwrap();
        assert_eq!(output, second);
    }

    #[test]
    fn inflate_stops_at_the_limit() {
        let bomb = deflate_chunks(&[&vec![0u8; 4 << 20]]);
        let mut stream = Decompress::new(true);
        let mut output = Vec::new();
        let error = inflate(&mut stream, &bomb[0], &mut output, 16 * 16 * 4).unwrap_err();
        assert!(matches!(error, Error::Protocol(_)), "{error:?}");
        assert!(output.capacity() < 1 << 20, "allocated {} bytes", output.capacity());
    }

    #[test]
    fn bytes_reports_truncation() {
        let mut bytes = Bytes::new(&[1, 2], "test");
        assert_eq!(bytes.take(2).unwrap(), &[1, 2]);
        assert!(matches!(bytes.u8(), Err(Error::Protocol(_))));
    }
}
