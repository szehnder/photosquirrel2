//! A PNG decode honours a scan's pause and cancel (ADR-0153): `decode_png_with` reads the rows itself and asks its
//! stop check between them, and gives exactly the pixels of the one-call decode it replaces.

use std::cell::Cell;

use ps_media::decode::{DecodeError, decode_generic, decode_png_with};

/// A PNG of `w` x `h` with a deterministic pattern in every sample.
fn png_bytes(w: u32, h: u32, colour: png::ColorType, depth: png::BitDepth, frames: u32) -> Vec<u8> {
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, w, h);
        enc.set_color(colour);
        enc.set_depth(depth);
        if frames > 1 {
            enc.set_animated(frames, 0).expect("animated");
        }
        if colour == png::ColorType::Indexed {
            let palette: Vec<u8> = (0..256u32)
                .flat_map(|i| [i as u8, (i * 7) as u8, (255 - i) as u8])
                .collect();
            enc.set_palette(palette);
            // Entries 0..128 are partly transparent.
            enc.set_trns((0..128u32).map(|i| (i * 2) as u8).collect::<Vec<u8>>());
        }
        let mut wr = enc.write_header().expect("header");
        let bits = colour.samples() * depth as usize;
        let row = (w as usize * bits).div_ceil(8);
        let mut x = 0x9E37_79B9u32;
        let data: Vec<u8> = (0..row * h as usize)
            .map(|_| {
                x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (x >> 24) as u8
            })
            .collect();
        for _ in 0..frames {
            wr.write_image_data(&data).expect("data");
        }
    }
    out
}

/// A one-pixel PNG marked as interlaced (Adam7): its only pass holds the pixel, so the image data is the same.
fn interlaced_pixel() -> Vec<u8> {
    let mut b = png_bytes(1, 1, png::ColorType::Rgb, png::BitDepth::Eight, 1);
    // Signature (8), length (4), "IHDR" (4), then 13 bytes of header whose last is the interlace method; its CRC.
    assert_eq!(&b[12..16], b"IHDR");
    b[28] = 1;
    let mut crc = 0xFFFF_FFFFu32;
    for byte in &b[12..29] {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xEDB8_8320 & 0u32.wrapping_sub(crc & 1));
        }
    }
    b[29..33].copy_from_slice(&(!crc).to_be_bytes());
    b
}

fn every_kind() -> Vec<(&'static str, Vec<u8>)> {
    use png::BitDepth::{Eight, Four, One, Sixteen};
    use png::ColorType::{Grayscale, GrayscaleAlpha, Indexed, Rgb, Rgba};
    vec![
        ("rgb8", png_bytes(67, 41, Rgb, Eight, 1)),
        ("rgba8", png_bytes(67, 41, Rgba, Eight, 1)),
        ("grey8", png_bytes(67, 41, Grayscale, Eight, 1)),
        ("grey1", png_bytes(67, 41, Grayscale, One, 1)),
        ("grey4", png_bytes(67, 41, Grayscale, Four, 1)),
        ("grey-alpha8", png_bytes(67, 41, GrayscaleAlpha, Eight, 1)),
        ("palette8 with tRNS", png_bytes(67, 41, Indexed, Eight, 1)),
        ("palette4 with tRNS", png_bytes(67, 41, Indexed, Four, 1)),
        ("rgb16", png_bytes(67, 41, Rgb, Sixteen, 1)),
        ("rgba16", png_bytes(67, 41, Rgba, Sixteen, 1)),
        ("grey16", png_bytes(67, 41, Grayscale, Sixteen, 1)),
        (
            "grey-alpha16",
            png_bytes(67, 41, GrayscaleAlpha, Sixteen, 1),
        ),
        ("animated", png_bytes(67, 41, Rgba, Eight, 3)),
        ("interlaced", interlaced_pixel()),
        ("one pixel", png_bytes(1, 1, Rgb, Eight, 1)),
    ]
}

#[test]
fn the_row_decode_gives_the_pixels_of_the_one_call_decode() {
    for (what, bytes) in every_kind() {
        let reference = decode_generic(&bytes).unwrap_or_else(|e| panic!("{what}: {e}"));
        let asked = Cell::new(0u32);
        let rows = decode_png_with(&bytes, &|| {
            asked.set(asked.get() + 1);
            false
        })
        .unwrap_or_else(|e| panic!("{what}: {e}"));
        // Read row by row (a check per 16 rows and one before the conversion), except the two kinds left to the
        // one-call decode.
        let expected = match what {
            "animated" | "interlaced" => 0,
            "one pixel" => 2,
            _ => 4,
        };
        assert_eq!(asked.get(), expected, "{what}: stop checks");
        assert_eq!(
            (rows.width, rows.height),
            (reference.width, reference.height),
            "{what}"
        );
        assert!(rows.data == reference.data, "{what}: the pixels differ");
    }
}

#[test]
fn the_stop_check_is_asked_every_16_rows() {
    let bytes = png_bytes(40, 160, png::ColorType::Rgb, png::BitDepth::Eight, 1);
    let asked = Cell::new(0u32);
    decode_png_with(&bytes, &|| {
        asked.set(asked.get() + 1);
        false
    })
    .expect("decode");
    // Ten groups of 16 rows, and once before the pixels are converted.
    assert_eq!(asked.get(), 11);
}

#[test]
fn a_stop_between_rows_ends_the_decode_as_cancelled() {
    let bytes = png_bytes(40, 160, png::ColorType::Rgba, png::BitDepth::Sixteen, 1);
    for stop_at in [1u32, 2, 5, 10, 11] {
        let asked = Cell::new(0u32);
        let r = decode_png_with(&bytes, &|| {
            asked.set(asked.get() + 1);
            asked.get() >= stop_at
        });
        assert!(
            matches!(r, Err(DecodeError::Cancelled)),
            "stop at {stop_at}"
        );
        assert_eq!(
            asked.get(),
            stop_at,
            "nothing more is decoded after the stop"
        );
    }
}

#[test]
fn a_damaged_png_fails_as_the_one_call_decode_does() {
    let whole = png_bytes(67, 41, png::ColorType::Rgb, png::BitDepth::Eight, 1);
    let mut flipped = whole.clone();
    let mid = flipped.len() / 2;
    flipped[mid] ^= 0x55;
    for (what, bytes) in [
        ("cut in the image data", whole[..whole.len() / 2].to_vec()),
        ("cut after the header", whole[..40].to_vec()),
        ("a flipped byte", flipped),
        ("not a PNG", b"not a png at all".to_vec()),
    ] {
        let reference = decode_generic(&bytes);
        let rows = decode_png_with(&bytes, &|| false);
        match (reference, rows) {
            (Ok(a), Ok(b)) => assert!(a.data == b.data, "{what}"),
            (Err(a), Err(b)) => assert_eq!(a.to_string(), b.to_string(), "{what}"),
            (a, b) => panic!("{what}: {:?} against {:?}", a.map(|_| ()), b.map(|_| ())),
        }
    }
}
