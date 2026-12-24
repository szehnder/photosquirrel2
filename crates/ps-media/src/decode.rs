//! Downscaled decodes (ADR-0010, ADR-0017, ADR-0054, ADR-0055, ADR-0056): JPEG DCT scaling via mozjpeg
//! (libjpeg-turbo; jpeg-decoder for CMYK, corrupt or truncated files and as the fallback), full JPEG decodes via
//! zune-jpeg, PNG/TIFF/WebP/GIF/BMP via `image`, RAW only through embedded previews (never demosaiced),
//! HEIC through the decoder registry ([`crate::decoders`], the operating system's decoder, ADR-0089), AVIF through
//! the bundled AV1 decoder ([`crate::av1`], ADR-0090). Orientation is applied once, on the decoded buffer.

use std::io::Cursor;

use ps_model::{Dimensions, Format, Orientation, PreviewSource, ProbeRecord};
use thiserror::Error;

use crate::decoders::Decoders;
use crate::util::contain;

/// Long edge the analysis decode must reach (ADR-0010: smallest scale whose long edge is >= 512 px).
pub const ANALYSIS_MIN_LONG_EDGE: u32 = 512;

/// Memory cap for one decode (hostile headers can claim gigapixel images).
pub(crate) const MAX_DECODE_BYTES: usize = 768 * 1024 * 1024;

/// An 8-bit RGB image.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RgbImage {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

impl RgbImage {
    pub fn dims(&self) -> Dimensions {
        Dimensions::new(self.width, self.height)
    }

    /// Pixel at (x, y).
    pub fn pixel(&self, x: u32, y: u32) -> [u8; 3] {
        let i = (y as usize * self.width as usize + x as usize) * 3;
        match self.data.get(i..i + 3) {
            Some(p) => [p[0], p[1], p[2]],
            None => [0, 0, 0],
        }
    }

    /// Apply an EXIF orientation (1-8), returning the upright image.
    pub fn oriented(self, o: Orientation) -> RgbImage {
        let o = o.0;
        if !(2..=8).contains(&o) {
            return self;
        }
        let (w, h) = (self.width as usize, self.height as usize);
        let (dw, dh) = if (5..=8).contains(&o) { (h, w) } else { (w, h) };
        let mut out = vec![0u8; dw * dh * 3];
        for y in 0..h {
            let row = &self.data[y * w * 3..(y + 1) * w * 3];
            for x in 0..w {
                let (dx, dy) = match o {
                    2 => (w - 1 - x, y),
                    3 => (w - 1 - x, h - 1 - y),
                    4 => (x, h - 1 - y),
                    5 => (y, x),
                    6 => (h - 1 - y, x),
                    7 => (h - 1 - y, w - 1 - x),
                    _ => (y, w - 1 - x),
                };
                let d = (dy * dw + dx) * 3;
                out[d..d + 3].copy_from_slice(&row[x * 3..x * 3 + 3]);
            }
        }
        RgbImage {
            width: dw as u32,
            height: dh as u32,
            data: out,
        }
    }
}

/// What was decoded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DecodeSource {
    /// The main image.
    Main,
    /// An embedded preview (no sensor data or full image decoded).
    Preview(PreviewSource),
}

/// A decoded, oriented image plus how it was obtained.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Decoded {
    pub image: RgbImage,
    pub source: DecodeSource,
    /// DCT scale denominator used (1, 2, 4 or 8); 1 for non-JPEG decodes.
    pub scale_denom: u32,
}

#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum DecodeError {
    #[error("format not decodable: {0}")]
    Unsupported(String),
    /// The format's decoder is not available on this machine (ADR-0089).
    #[error("no {} decoder on this system", .0.label())]
    DecoderMissing(ps_model::DecoderKey),
    /// An AVIF image sequence without a still image to show.
    #[error("AVIF image sequence without a still image")]
    Sequence,
    #[error("no embedded preview in this RAW file")]
    NoRawPreview,
    /// Decoding would need more memory than allowed (a TIFF strip or tile above 32 MB when the file is not in
    /// memory, ADR-0086).
    #[error("too large to decode in bounded memory: {0}")]
    TooLarge(String),
    #[error("decode failed: {0}")]
    Failed(String),
    /// The decode did not complete for a reason other than the file's data (a watchdog timeout, AV1 decoding
    /// paused while abandoned decodes run, a thread that could not start): retried on a later scan (ADR-0097).
    #[error("decode did not complete: {0}")]
    Interrupted(String),
    /// The decode was not started, for a reason that says nothing about the file (AV1 decoding paused while
    /// abandoned decodes run, too many decode threads, a thread that could not start): retried on a later scan
    /// without counting as an attempt (ADR-0100).
    #[error("decode not started: {0}")]
    Refused(String),
    /// The caller's stop check asked the decode to end (a scan paused into a cancel, ADR-0008).
    #[error("decode cancelled")]
    Cancelled,
}

/// Choose the DCT denominator (8, 4, 2, 1) giving the smallest decode whose long edge is >= `min_long`.
pub fn choose_denominator(w: u32, h: u32, min_long: u32) -> u32 {
    let long = w.max(h);
    for d in [8u32, 4, 2] {
        if long.div_ceil(d) >= min_long {
            return d;
        }
    }
    1
}

/// Decode a JPEG to the smallest DCT scale whose long edge is >= `min_long` (unoriented).
pub fn decode_jpeg(bytes: &[u8], min_long: u32) -> Result<(RgbImage, u32), DecodeError> {
    decode_jpeg_with(bytes, min_long, &|| false)
}

/// Rows a DCT-scaled JPEG decode reads between two calls of its stop check.
const JPEG_ROWS_PER_STOP_CHECK: usize = 16;

/// [`decode_jpeg`] with a stop check, so a scan's pause or cancel reaches a JPEG decode: it is called before each
/// decoder pass and, in the DCT-scaled decode the analysis uses, every [`JPEG_ROWS_PER_STOP_CHECK`] output rows.
/// Once it returns true the decode ends with [`DecodeError::Cancelled`]. A progressive file's entropy decoding
/// happens before the first row and is not interrupted; full-size and fallback decodes run in one call.
pub fn decode_jpeg_with(
    bytes: &[u8],
    min_long: u32,
    stop: &dyn Fn() -> bool,
) -> Result<(RgbImage, u32), DecodeError> {
    contain(|| decode_jpeg_inner(bytes, min_long, stop))
        .unwrap_or_else(|| Err(DecodeError::Failed("JPEG decoder failure".into())))
}

/// Progressive JPEG coefficient memory (ADR-0056). Every decoder (libjpeg, jpeg-decoder, zune-jpeg) buffers a
/// progressive image's full-resolution DCT coefficients, 2 bytes each, before it can output a row, whatever the
/// output scale: a 250 MP 4:4:4 progressive file needs 1.5 GB. Above [`PROGRESSIVE_SERIAL_BYTES`] a decode
/// waits for any other such decode in the process, so 15 analysis workers cannot each hold one at once; above
/// [`PROGRESSIVE_MAX_BYTES`] it is refused (hostile headers claim gigapixel frames in a few bytes).
pub const PROGRESSIVE_SERIAL_BYTES: u64 = 128 * 1024 * 1024;
/// See [`PROGRESSIVE_SERIAL_BYTES`].
pub const PROGRESSIVE_MAX_BYTES: u64 = 2 * 1024 * 1024 * 1024;

/// How a JPEG decode may use memory, decided from its frame header alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JpegMemoryPlan {
    /// Sequential, or progressive with a small coefficient buffer: decode on the calling worker.
    Parallel,
    /// A large progressive coefficient buffer: decode, but one such decode at a time per process.
    Serialized,
    /// The coefficient buffer would exceed [`PROGRESSIVE_MAX_BYTES`]: refuse (analysis failed).
    TooLarge,
}

/// Upper bound of the coefficient memory a progressive frame needs: every component at full resolution
/// (4:4:4; subsampled chroma needs less), 64 coefficients of 2 bytes per 8x8 block, blocks rounded up.
pub fn progressive_coefficient_bytes(width: u32, height: u32, components: u32) -> u64 {
    let blocks = u64::from(width.div_ceil(8)) * u64::from(height.div_ceil(8));
    blocks * 64 * 2 * u64::from(components)
}

/// The memory plan of a frame (see [`JpegMemoryPlan`]).
pub fn jpeg_memory_plan(
    width: u32,
    height: u32,
    components: u32,
    progressive: bool,
) -> JpegMemoryPlan {
    if !progressive {
        return JpegMemoryPlan::Parallel;
    }
    match progressive_coefficient_bytes(width, height, components) {
        b if b > PROGRESSIVE_MAX_BYTES => JpegMemoryPlan::TooLarge,
        b if b > PROGRESSIVE_SERIAL_BYTES => JpegMemoryPlan::Serialized,
        _ => JpegMemoryPlan::Parallel,
    }
}

/// Held for the whole of a [`JpegMemoryPlan::Serialized`] decode.
static LARGE_PROGRESSIVE: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn decode_jpeg_inner(
    bytes: &[u8],
    min_long: u32,
    stop: &dyn Fn() -> bool,
) -> Result<(RgbImage, u32), DecodeError> {
    let mut dec = jpeg_decoder::Decoder::new(Cursor::new(bytes));
    dec.set_max_decoding_buffer_size(MAX_DECODE_BYTES);
    dec.read_info()
        .map_err(|e| DecodeError::Failed(e.to_string()))?;
    let info = dec
        .info()
        .ok_or_else(|| DecodeError::Failed("no JPEG frame header".into()))?;
    let (w, h) = (u32::from(info.width), u32::from(info.height));
    if w == 0 || h == 0 {
        return Err(DecodeError::Failed("zero JPEG dimensions".into()));
    }
    let components = match info.pixel_format {
        jpeg_decoder::PixelFormat::L8 | jpeg_decoder::PixelFormat::L16 => 1,
        jpeg_decoder::PixelFormat::RGB24 => 3,
        jpeg_decoder::PixelFormat::CMYK32 => 4,
    };
    let progressive = info.coding_process == jpeg_decoder::CodingProcess::DctProgressive;
    let _serial = match jpeg_memory_plan(w, h, components, progressive) {
        JpegMemoryPlan::Parallel => None,
        JpegMemoryPlan::Serialized => Some(
            LARGE_PROGRESSIVE
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        ),
        JpegMemoryPlan::TooLarge => {
            return Err(DecodeError::Failed(format!(
                "progressive JPEG too large to decode ({w}x{h}, {} MB of coefficients)",
                progressive_coefficient_bytes(w, h, components) / (1024 * 1024)
            )));
        }
    };
    let denom = choose_denominator(w, h, min_long);
    if stop() {
        return Err(DecodeError::Cancelled);
    }
    if denom == 1
        && matches!(
            info.pixel_format,
            jpeg_decoder::PixelFormat::RGB24 | jpeg_decoder::PixelFormat::L8
        )
    {
        // Full-size decode: zune-jpeg is the faster decoder (ADR-0017).
        if let Ok(img) = decode_zune(bytes) {
            return Ok((img, 1));
        }
    }
    if denom > 1
        && matches!(
            info.pixel_format,
            jpeg_decoder::PixelFormat::RGB24 | jpeg_decoder::PixelFormat::L8
        )
        && (w as usize) * (h as usize) * 3 <= MAX_DECODE_BYTES
    {
        // DCT-scaled decode: libjpeg-turbo's entropy decoder and reduced IDCTs (ADR-0054). Corrupt or
        // truncated data makes it fail (ADR-0055), and jpeg-decoder below decides, as before mozjpeg.
        match decode_mozjpeg_scaled_with(bytes, denom, stop) {
            Ok(img) if (img.width, img.height) == (w.div_ceil(denom), h.div_ceil(denom)) => {
                return Ok((img, denom));
            }
            Err(DecodeError::Cancelled) => return Err(DecodeError::Cancelled),
            _ => {}
        }
    }
    if stop() {
        return Err(DecodeError::Cancelled);
    }
    let (sw, sh) = if denom > 1 {
        dec.scale(w.div_ceil(denom) as u16, h.div_ceil(denom) as u16)
            .map_err(|e| DecodeError::Failed(e.to_string()))?
    } else {
        (info.width, info.height)
    };
    let px = dec
        .decode()
        .map_err(|e| DecodeError::Failed(e.to_string()))?;
    let fmt = dec
        .info()
        .map(|i| i.pixel_format)
        .unwrap_or(info.pixel_format);
    let (sw, sh) = (u32::from(sw), u32::from(sh));
    let n = sw as usize * sh as usize;
    let data = match fmt {
        jpeg_decoder::PixelFormat::RGB24 => px,
        jpeg_decoder::PixelFormat::L8 => px.iter().flat_map(|v| [*v, *v, *v]).collect(),
        jpeg_decoder::PixelFormat::L16 => px
            .as_chunks::<2>()
            .0
            .iter()
            .flat_map(|v| [v[0], v[0], v[0]])
            .collect(),
        jpeg_decoder::PixelFormat::CMYK32 => px
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|c| {
                let k = u16::from(c[3]);
                [c[0], c[1], c[2]].map(|v| ((u16::from(v) * k) / 255) as u8)
            })
            .collect(),
    };
    if data.len() < n * 3 {
        return Err(DecodeError::Failed("short JPEG decode".into()));
    }
    Ok((
        RgbImage {
            width: sw,
            height: sh,
            data,
        },
        denom,
    ))
}

/// Why a strict libjpeg decode stopped.
enum LibjpegStop {
    /// `error_exit`: libjpeg cannot continue.
    Fatal,
    /// `emit_message` with a negative level: libjpeg would carry on with made-up data (grey padding after a
    /// premature end, skipped garbage before a marker, a resync after a corrupt restart interval).
    Warning,
}

/// A libjpeg error manager that unwinds on fatal errors and on every warning (ADR-0055). The mozjpeg crate's
/// default one silences warnings, so a truncated or corrupt file "decodes" with grey padding: a damaged
/// full-size copy could then group with its intact derivatives and win keeper on pixel count.
#[allow(unsafe_code)]
fn strict_error_mgr() -> mozjpeg_sys::jpeg_error_mgr {
    // SAFETY: `jpeg_error_mgr` is a plain C struct of integers, pointers and optional function pointers, for
    // which all-zero is valid; `jpeg_std_error` then fills in libjpeg's defaults (message tables are statics,
    // so the struct can move). Both callbacks below only unwind, which the `unwinding` build of mozjpeg-sys
    // supports for `error_exit` already, and `emit_message` is called from the same libjpeg frames.
    unsafe {
        let mut err: mozjpeg_sys::jpeg_error_mgr = std::mem::zeroed();
        mozjpeg_sys::jpeg_std_error(&mut err);
        err.error_exit = Some(strict_error_exit);
        err.emit_message = Some(strict_emit_message);
        err
    }
}

extern "C-unwind" fn strict_error_exit(_cinfo: &mut mozjpeg_sys::jpeg_common_struct) {
    std::panic::resume_unwind(Box::new(LibjpegStop::Fatal));
}

extern "C-unwind" fn strict_emit_message(
    _cinfo: &mut mozjpeg_sys::jpeg_common_struct,
    msg_level: std::os::raw::c_int,
) {
    if msg_level < 0 {
        std::panic::resume_unwind(Box::new(LibjpegStop::Warning));
    }
}

/// A DCT-scaled (1/`denom`) RGB decode through mozjpeg's libjpeg-turbo core, on the calling thread
/// (ADR-0054). Grayscale sources are expanded to RGB by libjpeg. Any libjpeg error or warning (truncated or
/// corrupt data) is a failure (ADR-0055); the caller then falls back to jpeg-decoder. Public for tests that
/// check intact files take this path.
#[doc(hidden)]
pub fn decode_mozjpeg_scaled(bytes: &[u8], denom: u32) -> Result<RgbImage, DecodeError> {
    decode_mozjpeg_scaled_with(bytes, denom, &|| false)
}

/// [`decode_mozjpeg_scaled`] that calls `stop` every [`JPEG_ROWS_PER_STOP_CHECK`] output rows and ends with
/// [`DecodeError::Cancelled`] once it returns true (dropping the decompressor mid-image is allowed by libjpeg).
#[doc(hidden)]
pub fn decode_mozjpeg_scaled_with(
    bytes: &[u8],
    denom: u32,
    stop: &dyn Fn() -> bool,
) -> Result<RgbImage, DecodeError> {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        mozjpeg_strict(bytes, denom, stop)
    })) {
        Ok(r) => r,
        Err(stop) => Err(DecodeError::Failed(
            match stop.downcast_ref::<LibjpegStop>() {
                Some(LibjpegStop::Warning) => "corrupt or truncated JPEG data",
                Some(LibjpegStop::Fatal) => "libjpeg error",
                None => "JPEG decoder failure",
            }
            .into(),
        )),
    }
}

fn mozjpeg_strict(
    bytes: &[u8],
    denom: u32,
    stop: &dyn Fn() -> bool,
) -> Result<RgbImage, DecodeError> {
    let failed = |e: std::io::Error| DecodeError::Failed(e.to_string());
    let mut d = mozjpeg::Decompress::builder()
        .with_err(strict_error_mgr())
        .from_mem(bytes)
        .map_err(failed)?;
    d.scale((8 / denom.clamp(1, 8)) as u8);
    let mut started = d.rgb().map_err(failed)?;
    let (width, height) = (started.width() as u32, started.height() as u32);
    let row = width as usize * 3;
    let len = row * height as usize;
    let mut data = Vec::new();
    data.try_reserve_exact(len)
        .map_err(|_| DecodeError::TooLarge(format!("{width}x{height} JPEG decode")))?;
    data.resize(len, 0u8);
    for rows in data.chunks_mut(row * JPEG_ROWS_PER_STOP_CHECK) {
        if stop() {
            return Err(DecodeError::Cancelled);
        }
        let read = started.read_scanlines_into::<u8>(rows).map_err(failed)?;
        if read.len() != rows.len() {
            return Err(DecodeError::Failed("short JPEG decode".into()));
        }
    }
    // Reads up to EOI: a missing EOI or trailing scan data warns, and so fails.
    started.finish().map_err(failed)?;
    Ok(RgbImage {
        width,
        height,
        data,
    })
}

fn decode_zune(bytes: &[u8]) -> Result<RgbImage, DecodeError> {
    use zune_jpeg::zune_core::colorspace::ColorSpace;
    use zune_jpeg::zune_core::options::DecoderOptions;
    // Strict: lenient zune-jpeg zero-pads truncated or corrupt scan data and returns Ok, which would hash a damaged
    // photo (ADR-0055). An error here falls back to jpeg-decoder, which decides as before ADR-0054.
    let opts = DecoderOptions::default()
        .set_strict_mode(true)
        .jpeg_set_out_colorspace(ColorSpace::RGB)
        .set_max_width(65_535)
        .set_max_height(65_535);
    let mut d = zune_jpeg::JpegDecoder::new_with_options(Cursor::new(bytes), opts);
    d.decode_headers()
        .map_err(|e| DecodeError::Failed(format!("{e:?}")))?;
    let info = d
        .info()
        .ok_or_else(|| DecodeError::Failed("no header".into()))?;
    let (w, h) = (u32::from(info.width), u32::from(info.height));
    if (w as usize) * (h as usize) * 3 > MAX_DECODE_BYTES {
        return Err(DecodeError::Failed("image too large".into()));
    }
    let data = d
        .decode()
        .map_err(|e| DecodeError::Failed(format!("{e:?}")))?;
    if data.len() != w as usize * h as usize * 3 {
        return Err(DecodeError::Failed("unexpected zune output size".into()));
    }
    Ok(RgbImage {
        width: w,
        height: h,
        data,
    })
}

/// Decode PNG/GIF/WebP/TIFF/BMP with `image`, alpha composited over white (unoriented).
pub fn decode_generic(bytes: &[u8]) -> Result<RgbImage, DecodeError> {
    contain(|| {
        let mut reader = image::ImageReader::new(Cursor::new(bytes))
            .with_guessed_format()
            .map_err(|e| DecodeError::Failed(e.to_string()))?;
        let mut limits = image::Limits::default();
        limits.max_alloc = Some(MAX_DECODE_BYTES as u64);
        reader.limits(limits);
        let img = reader
            .decode()
            .map_err(|e| DecodeError::Failed(e.to_string()))?;
        Ok(over_white(&img))
    })
    .unwrap_or_else(|| Err(DecodeError::Failed("image decoder failure".into())))
}

/// The pixels of a decoded `image` picture as 8-bit RGB, alpha composited over white.
fn over_white(img: &image::DynamicImage) -> RgbImage {
    let rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    let data = rgba
        .pixels()
        .flat_map(|p| {
            let a = u16::from(p[3]);
            [p[0], p[1], p[2]].map(|c| ((u16::from(c) * a + 255 * (255 - a)) / 255) as u8)
        })
        .collect();
    RgbImage {
        width: w,
        height: h,
        data,
    }
}

/// Rows a PNG decode reads between two calls of its stop check.
const PNG_ROWS_PER_STOP_CHECK: usize = 16;

/// Decode a PNG like [`decode_generic`] (the same pixels, the same errors), calling `stop` every
/// [`PNG_ROWS_PER_STOP_CHECK`] rows and once more before the pixels are converted, so a scan's pause or cancel
/// reaches a PNG decode (ADR-0153); once it returns true the decode ends with [`DecodeError::Cancelled`].
///
/// The rows come from the `png` crate, configured as `image` configures it, and the finished buffer goes through
/// `image`'s own conversions. An interlaced or animated PNG, one whose buffer is above the decode cap, and any
/// file this path cannot read are left to [`decode_generic`], which decides as before, in one call.
pub fn decode_png_with(bytes: &[u8], stop: &dyn Fn() -> bool) -> Result<RgbImage, DecodeError> {
    match contain(|| png_rows(bytes, stop)) {
        Some(Ok(Some(img))) => {
            if stop() {
                return Err(DecodeError::Cancelled);
            }
            contain(|| over_white(&img))
                .ok_or_else(|| DecodeError::Failed("image decoder failure".into()))
        }
        Some(Err(DecodeError::Cancelled)) => Err(DecodeError::Cancelled),
        // Not this path's kind of file, an error or a decoder panic: the one-call decode decides.
        Some(Ok(None)) | Some(Err(_)) | None => decode_generic(bytes),
    }
}

/// The picture of a plain (not interlaced, not animated) PNG, read row by row; `Ok(None)` for any other.
fn png_rows(
    bytes: &[u8],
    stop: &dyn Fn() -> bool,
) -> Result<Option<image::DynamicImage>, DecodeError> {
    use image::{DynamicImage, ImageBuffer};
    let failed = |e: png::DecodingError| DecodeError::Failed(e.to_string());
    // As `image::codecs::png::PngDecoder`: the allocation limit, text chunks read, 16-bit samples kept.
    let mut decoder = png::Decoder::new_with_limits(
        Cursor::new(bytes),
        png::Limits {
            bytes: MAX_DECODE_BYTES,
        },
    );
    decoder.set_ignore_text_chunk(false);
    decoder.set_transformations(png::Transformations::EXPAND);
    let mut reader = decoder.read_info().map_err(failed)?;
    let info = reader.info();
    if info.interlaced || info.animation_control.is_some() || info.frame_control.is_some() {
        return Ok(None);
    }
    let (w, h) = info.size();
    let (colour, depth) = reader.output_color_type();
    let (Some(len), Some(line)) = (reader.output_buffer_size(), reader.output_line_size(w)) else {
        return Ok(None);
    };
    if len > MAX_DECODE_BYTES || line == 0 || len != line * h as usize {
        return Ok(None);
    }
    let mut buf = Vec::new();
    if buf.try_reserve_exact(len).is_err() {
        return Ok(None);
    }
    buf.resize(len, 0u8);
    for rows in buf.chunks_mut(line * PNG_ROWS_PER_STOP_CHECK) {
        if stop() {
            return Err(DecodeError::Cancelled);
        }
        for row in rows.chunks_exact_mut(line) {
            if reader.read_row(row).map_err(failed)?.is_none() {
                return Err(DecodeError::Failed("short PNG decode".into()));
            }
        }
    }
    // The end of the image data, as `Reader::next_frame` reads it after the last row.
    let mut past_end = vec![0u8; line];
    if reader.read_row(&mut past_end).map_err(failed)?.is_some() {
        return Ok(None);
    }
    // 16-bit samples are big endian in the file and native in `image`'s buffers.
    fn wide(buf: &[u8]) -> Vec<u16> {
        buf.as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_be_bytes(*c))
            .collect()
    }
    use png::BitDepth::{Eight, Sixteen};
    use png::ColorType::{Grayscale, GrayscaleAlpha, Rgb, Rgba};
    Ok(match (colour, depth) {
        (Grayscale, Eight) => ImageBuffer::from_raw(w, h, buf).map(DynamicImage::ImageLuma8),
        (GrayscaleAlpha, Eight) => ImageBuffer::from_raw(w, h, buf).map(DynamicImage::ImageLumaA8),
        (Rgb, Eight) => ImageBuffer::from_raw(w, h, buf).map(DynamicImage::ImageRgb8),
        (Rgba, Eight) => ImageBuffer::from_raw(w, h, buf).map(DynamicImage::ImageRgba8),
        (Grayscale, Sixteen) => {
            ImageBuffer::from_raw(w, h, wide(&buf)).map(DynamicImage::ImageLuma16)
        }
        (GrayscaleAlpha, Sixteen) => {
            ImageBuffer::from_raw(w, h, wide(&buf)).map(DynamicImage::ImageLumaA16)
        }
        (Rgb, Sixteen) => ImageBuffer::from_raw(w, h, wide(&buf)).map(DynamicImage::ImageRgb16),
        (Rgba, Sixteen) => ImageBuffer::from_raw(w, h, wide(&buf)).map(DynamicImage::ImageRgba16),
        _ => None,
    })
}

/// What rawler made of a RAW file ([`decode_raw_preview`]): every outcome kept apart, none collapsed into another
/// (ADR-0115).
#[derive(Debug)]
pub enum RawlerOutcome {
    /// A preview (or thumbnail) image.
    Image(image::DynamicImage),
    /// rawler does not know the camera (`RawlerError::Unsupported`).
    UnknownCamera { make: String, model: String },
    /// A decoder, and neither a preview nor a thumbnail in the file.
    NoPreview,
    /// Any other rawler error, or a panic inside rawler (caught), with its message.
    Failed(String),
}

/// What rawler makes of `bytes`.
pub fn rawler_preview(bytes: &[u8]) -> RawlerOutcome {
    contain(|| {
        let src = rawler::rawsource::RawSource::new_from_slice(bytes);
        let dec = match rawler::get_decoder(&src) {
            Ok(d) => d,
            Err(rawler::RawlerError::Unsupported { make, model, .. }) => {
                return RawlerOutcome::UnknownCamera { make, model };
            }
            Err(e) => return RawlerOutcome::Failed(e.to_string()),
        };
        let params = rawler::decoders::RawDecodeParams::default();
        let preview = match dec.preview_image(&src, &params) {
            Ok(Some(i)) => return RawlerOutcome::Image(i),
            Ok(None) => None,
            Err(e) => Some(e.to_string()),
        };
        match dec.thumbnail_image(&src, &params) {
            Ok(Some(i)) => RawlerOutcome::Image(i),
            Ok(None) => preview.map_or(RawlerOutcome::NoPreview, RawlerOutcome::Failed),
            Err(e) => RawlerOutcome::Failed(preview.unwrap_or_else(|| e.to_string())),
        }
    })
    .unwrap_or_else(|| RawlerOutcome::Failed("the RAW decoder stopped on this file".into()))
}

/// The error of a RAW decode without an image (ADR-0115, D2 order): a damaged embedded JPEG (`jpeg_error`, the
/// probe's preview lay inside the file and failed to decode) is `Failed`; then rawler's outcome: an unknown camera
/// and any other rawler failure are `Unsupported` (nothing shows the file is damaged), no preview is
/// `NoRawPreview`.
pub fn raw_error(jpeg_error: Option<DecodeError>, rawler: RawlerOutcome) -> DecodeError {
    if let Some(e) = jpeg_error {
        return match e {
            DecodeError::Failed(m) => {
                DecodeError::Failed(format!("its embedded preview could not be read ({m})"))
            }
            other => other,
        };
    }
    match rawler {
        RawlerOutcome::Image(_) => DecodeError::Failed("unreachable: an image".into()),
        RawlerOutcome::UnknownCamera { make, model } => {
            let model = model.trim();
            let make = make.trim();
            let camera = if model
                .to_ascii_lowercase()
                .starts_with(&make.to_ascii_lowercase())
            {
                model.to_owned()
            } else {
                format!("{make} {model}").trim().to_owned()
            };
            DecodeError::Unsupported(format!("RAW files from this camera ({camera})"))
        }
        RawlerOutcome::NoPreview => DecodeError::NoRawPreview,
        RawlerOutcome::Failed(m) => DecodeError::Unsupported(format!(
            "RAW files whose preview this version cannot extract: {m}"
        )),
    }
}

/// Decode a RAW file's best embedded preview, never the sensor data (ADR-0115), unoriented:
/// 1. the whole file in `bytes` records data past its end ([`crate::raw_check::truncation`]): `Failed` with the
///    cut-short message, even when the preview would decode (the photo is the sensor data);
/// 2. the probe's preview decodes: the image;
/// 3. else rawler's preview or thumbnail;
/// 4. else [`raw_error`]: a damaged in-file preview is `Failed`, an unknown camera and other rawler failures
///    `Unsupported`, no preview `NoRawPreview`.
pub fn decode_raw_preview(
    bytes: &[u8],
    probe: &ProbeRecord,
    min_long: u32,
) -> Result<(RgbImage, u32), DecodeError> {
    decode_raw_preview_with(bytes, probe, min_long, &|| false)
}

/// [`decode_raw_preview`] with a stop check: the decode of the probe's embedded JPEG calls it as
/// [`decode_jpeg_with`] does and ends with [`DecodeError::Cancelled`] once it returns true; it is asked once more
/// before rawler is tried (rawler itself runs in one call).
pub fn decode_raw_preview_with(
    bytes: &[u8],
    probe: &ProbeRecord,
    min_long: u32,
    stop: &dyn Fn() -> bool,
) -> Result<(RgbImage, u32), DecodeError> {
    if let Some(t) = crate::raw_check::truncation(bytes, probe) {
        return Err(DecodeError::Failed(t.message()));
    }
    let mut jpeg_error = None;
    if let Some(p) = probe.preview
        && let Some(j) = p.range.slice(bytes)
        && j.starts_with(&[0xFF, 0xD8])
    {
        match decode_jpeg_with(j, min_long, stop) {
            Ok(r) => return Ok(r),
            Err(DecodeError::Cancelled) => return Err(DecodeError::Cancelled),
            Err(e) => jpeg_error = Some(e),
        }
    }
    if stop() {
        return Err(DecodeError::Cancelled);
    }
    let img = match rawler_preview(bytes) {
        RawlerOutcome::Image(i) => i,
        other => return Err(raw_error(jpeg_error, other)),
    };
    let rgb = img.to_rgb8();
    let (w, h) = rgb.dimensions();
    Ok((
        RgbImage {
            width: w,
            height: h,
            data: rgb.into_raw(),
        },
        1,
    ))
}

/// Decode the main image of `bytes` for analysis: the smallest available scale whose long edge is >= 512 px,
/// orientation applied. RAW files decode their embedded preview.
pub fn decode_for_analysis(
    bytes: &[u8],
    probe: &ProbeRecord,
    decoders: &Decoders,
) -> Result<Decoded, DecodeError> {
    decode_scaled(bytes, probe, ANALYSIS_MIN_LONG_EDGE, decoders)
}

/// Decode the main image (or a RAW's preview) to the smallest scale with long edge >= `min_long`, oriented.
pub fn decode_scaled(
    bytes: &[u8],
    probe: &ProbeRecord,
    min_long: u32,
    decoders: &Decoders,
) -> Result<Decoded, DecodeError> {
    decode_scaled_with(bytes, probe, min_long, decoders, &|| false)
}

/// [`decode_scaled`] with a stop check: a TIFF decode calls `stop` before each strip or tile and a JPEG decode
/// or a PNG decode every few rows ([`decode_jpeg_with`], [`decode_png_with`]; a RAW's embedded JPEG like a JPEG),
/// and each ends with [`DecodeError::Cancelled`] once it returns true (other formats decode in one bounded call and
/// ignore it).
pub fn decode_scaled_with(
    bytes: &[u8],
    probe: &ProbeRecord,
    min_long: u32,
    decoders: &Decoders,
    stop: &dyn Fn() -> bool,
) -> Result<Decoded, DecodeError> {
    decode_scaled_held(bytes, probe, min_long, decoders, stop, None)
}

/// [`decode_scaled_with`] whose AVIF decode thread keeps `hold` until it ends and polls `stop` while it is waited
/// for (ADR-0097); other formats ignore `hold` (the caller keeps it).
pub fn decode_scaled_held(
    bytes: &[u8],
    probe: &ProbeRecord,
    min_long: u32,
    decoders: &Decoders,
    stop: &dyn Fn() -> bool,
    hold: Option<std::sync::Arc<dyn crate::av1::DecodeHold>>,
) -> Result<Decoded, DecodeError> {
    let format = probe
        .format
        .ok_or_else(|| DecodeError::Unsupported("unknown format".into()))?;
    let (image, denom, source, orient) = match format {
        Format::Jpeg => {
            let (i, d) = decode_jpeg_with(bytes, min_long, stop)?;
            (i, d, DecodeSource::Main, true)
        }
        Format::Tiff => (
            decode_tiff_buffer(bytes, min_long, stop)?,
            1,
            DecodeSource::Main,
            true,
        ),
        Format::Png => (decode_png_with(bytes, stop)?, 1, DecodeSource::Main, true),
        Format::Gif | Format::Webp | Format::Bmp => {
            (decode_generic(bytes)?, 1, DecodeSource::Main, true)
        }
        Format::Raw(_) => {
            let (i, d) = decode_raw_preview_with(bytes, probe, min_long, stop)?;
            (i, d, DecodeSource::Preview(PreviewSource::RawPreview), true)
        }
        Format::Heic => {
            // The size is checked before the system decoder sees the file (ADR-0089).
            check_pixels(probe)?;
            // Orientation from the probe (irot/imir) only when the backend did not apply it.
            (
                decoders.decode_heif(bytes, min_long)?,
                1,
                DecodeSource::Main,
                !decoders.heif_applies_transforms(),
            )
        }
        Format::Avif => (
            crate::av1::decode_waiting(bytes, crate::av1::Wait { stop, hold })?,
            1,
            DecodeSource::Main,
            true,
        ),
        other => {
            return Err(DecodeError::Unsupported(format!(
                "{} stills are not decoded",
                other.label()
            )));
        }
    };
    let image = if orient {
        image.oriented(probe.orientation)
    } else {
        image
    };
    Ok(Decoded {
        image,
        source,
        scale_denom: denom,
    })
}

/// A TIFF in memory: strip by strip with on-the-fly downsampling (ADR-0085); when that decoder fails (a palette
/// image, a strip above 32 MB, anything it rejects), the whole-image decode of the `image` crate, as before, so no
/// TIFF that decoded before stops decoding (its own 768 MB allocation cap still refuses what the work cap of
/// ADR-0088 refused). Its error is reported when both fail; a cancel is returned at once.
fn decode_tiff_buffer(
    bytes: &[u8],
    min_long: u32,
    stop: &dyn Fn() -> bool,
) -> Result<RgbImage, DecodeError> {
    if crate::probe::is_bigtiff(bytes) {
        // Not through the generic decoder either: the variant is reported, not half supported (ADR-0109).
        return Err(DecodeError::Unsupported(crate::tiff_decode::BIGTIFF.into()));
    }
    match crate::tiff_decode::decode_with(Cursor::new(bytes), min_long, stop).0 {
        Ok(img) => Ok(img),
        Err(DecodeError::Cancelled) => Err(DecodeError::Cancelled),
        Err(e) => decode_generic(bytes).map_err(|_| e),
    }
}

/// Decode a TIFF from a seekable reader for analysis or previews, holding at most one strip or tile plus the
/// downsampled image (ADR-0085, ADR-0086): the main image (or a large enough reduced-resolution level of it) at
/// the smallest box scale whose long edge is at least `min_long`, oriented by the probe.
pub fn decode_tiff_reader<R: std::io::Read + std::io::Seek>(
    reader: R,
    probe: &ProbeRecord,
    min_long: u32,
) -> Result<(Decoded, crate::tiff_decode::TiffDecodeStats), DecodeError> {
    let (r, stats) = decode_tiff_reader_with(reader, probe, min_long, &|| false);
    r.map(|d| (d, stats))
}

/// [`decode_tiff_reader`] with a stop check before each strip or tile ([`crate::tiff_decode::decode_with`]); the
/// stats come back whatever the outcome.
pub fn decode_tiff_reader_with<R: std::io::Read + std::io::Seek>(
    reader: R,
    probe: &ProbeRecord,
    min_long: u32,
    stop: &dyn Fn() -> bool,
) -> (
    Result<Decoded, DecodeError>,
    crate::tiff_decode::TiffDecodeStats,
) {
    let (r, stats) = crate::tiff_decode::decode_with(reader, min_long, stop);
    (
        r.map(|image| Decoded {
            image: image.oriented(probe.orientation),
            source: DecodeSource::Main,
            scale_denom: 1,
        }),
        stats,
    )
}

/// The estimated peak working memory of decoding this HEIC or AVIF for analysis, from its declared size
/// (ADR-0095); `None` for other formats or without a declared size. HEIC: the system decoder's RGB image plus
/// our copy of it (6 bytes per pixel). AVIF: rav1d's picture at worst 16-bit 4:4:4 plus the RGB output (9 bytes
/// per pixel; the planes are read in place, ADR-0094).
pub fn decode_working_bytes(probe: &ProbeRecord) -> Option<u64> {
    let d = probe.stored?;
    let px = u64::from(d.width) * u64::from(d.height);
    match probe.format? {
        ps_model::Format::Heic => Some(px * 6),
        // rav1d's picture and the RGB output, plus the copy of the file the decode thread works on (ADR-0097).
        ps_model::Format::Avif => Some(px * 9 + probe.file_size),
        _ => None,
    }
}

/// Refuse a HEIC whose declared size exceeds the decode cap, before any system decoder is called.
fn check_pixels(probe: &ProbeRecord) -> Result<(), DecodeError> {
    match probe.stored {
        Some(d) if u64::from(d.width) * u64::from(d.height) > (MAX_DECODE_BYTES / 3) as u64 => Err(
            DecodeError::TooLarge(format!("{}x{} HEIF image", d.width, d.height)),
        ),
        _ => Ok(()),
    }
}

/// Decode the probe's embedded preview (JPEG previews, or HEIC thumbnails through the decoder registry),
/// oriented. `None` when there is no decodable preview, and for a RAW file cut short (its preview may be whole,
/// but the photo is the sensor data: [`decode_raw_preview`] says why, ADR-0115).
pub fn decode_preview(
    bytes: &[u8],
    probe: &ProbeRecord,
    min_long: u32,
    decoders: &Decoders,
) -> Option<Decoded> {
    let p = probe.preview?;
    if !p.decodable {
        return None;
    }
    if probe.format.is_some_and(Format::is_raw)
        && crate::raw_check::truncation(bytes, probe).is_some()
    {
        return None;
    }
    let (image, denom, orient) = match p.source {
        PreviewSource::HeicThumbnail => {
            check_pixels(probe).ok()?;
            (
                decoders.decode_heif(bytes, min_long).ok()?,
                1,
                !decoders.heif_applies_transforms(),
            )
        }
        _ => return decode_preview_jpeg(p.range.slice(bytes)?, probe, min_long),
    };
    let image = if orient {
        image.oriented(probe.orientation)
    } else {
        image
    };
    Some(Decoded {
        image,
        source: DecodeSource::Preview(p.source),
        scale_denom: denom,
    })
}

/// Decode the probe's embedded JPEG preview from its bytes alone (`jpeg`: the probe's preview range, read on its
/// own), oriented, as [`decode_preview`] decodes it from the whole file. No truncation check: the caller knows the
/// file is whole. `None` when the probe has no preview or it does not decode.
pub fn decode_preview_jpeg(jpeg: &[u8], probe: &ProbeRecord, min_long: u32) -> Option<Decoded> {
    let p = probe.preview?;
    let (image, denom) = decode_jpeg(jpeg, min_long).ok()?;
    Some(Decoded {
        image: image.oriented(probe.orientation),
        source: DecodeSource::Preview(p.source),
        scale_denom: denom,
    })
}

/// Resize to fit `max_long` on the long edge (never upscales) with Lanczos3.
pub fn resize_to_long_edge(img: &RgbImage, max_long: u32) -> RgbImage {
    let target = img.dims().fit_long_edge(max_long);
    resize_exact(
        img,
        target.width,
        target.height,
        fast_image_resize::FilterType::Lanczos3,
    )
}

/// Resize to exactly `w` x `h`.
pub fn resize_exact(
    img: &RgbImage,
    w: u32,
    h: u32,
    filter: fast_image_resize::FilterType,
) -> RgbImage {
    use fast_image_resize as fr;
    if (w, h) == (img.width, img.height) || img.width == 0 || img.height == 0 || w == 0 || h == 0 {
        return img.clone();
    }
    let resized = (|| -> Option<RgbImage> {
        let src = fr::images::ImageRef::new(img.width, img.height, &img.data, fr::PixelType::U8x3)
            .ok()?;
        let mut dst = fr::images::Image::new(w, h, fr::PixelType::U8x3);
        let opts = fr::ResizeOptions::new().resize_alg(fr::ResizeAlg::Convolution(filter));
        fr::Resizer::new().resize(&src, &mut dst, &opts).ok()?;
        Some(RgbImage {
            width: w,
            height: h,
            data: dst.into_vec(),
        })
    })();
    resized.unwrap_or_else(|| img.clone())
}
