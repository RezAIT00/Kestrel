use std::io::Cursor;

use crate::{Budget, Image, ImportError, Result, spend};
use zune_jpeg::{
    JpegDecoder,
    zune_core::{bytestream::ZCursor, colorspace::ColorSpace, options::DecoderOptions},
};

const MAX_SIDE: usize = 16_384;

/// Decode a still PNG or JPEG to top-down straight-alpha RGBA8.
/// No color profile conversion or EXIF rotation is applied.
pub fn decode_image(bytes: &[u8]) -> Result<Image> {
    decode(bytes, &mut Budget::default())
}

/// Decode a single image subject to a caller's remaining texel budget.
/// Dimensions are charged before allocating the RGBA output buffer.
pub fn decode_image_bounded(bytes: &[u8], pixels: usize) -> Result<Image> {
    let mut budget = Budget::default();
    budget.pixels = budget.pixels.min(pixels);
    decode(bytes, &mut budget)
}

pub(crate) fn decode(bytes: &[u8], budget: &mut Budget) -> Result<Image> {
    spend(&mut budget.images, 1, "image count")?;
    spend(&mut budget.image_bytes, bytes.len(), "image bytes")?;
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        decode_png(bytes, budget)
    } else if bytes.starts_with(&[0xff, 0xd8]) {
        decode_jpeg(bytes, budget)
    } else {
        Err(ImportError::Unsupported(
            "image signature (expected PNG or JPEG)",
        ))
    }
}

fn reserve_pixels(width: usize, height: usize, budget: &mut Budget) -> Result<usize> {
    if width == 0 || height == 0 || width > MAX_SIDE || height > MAX_SIDE {
        return Err(ImportError::Limit("image dimensions"));
    }
    let pixels = width * height;
    spend(&mut budget.pixels, pixels, "decoded pixels")?;
    Ok(pixels)
}

fn image_error(error: impl std::fmt::Display) -> ImportError {
    ImportError::Image(error.to_string())
}

fn decode_png(data: &[u8], budget: &mut Budget) -> Result<Image> {
    let mut decoder = png::Decoder::new(Cursor::new(data));
    decoder.set_ignore_text_chunk(true);
    decoder.set_ignore_iccp_chunk(true);
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let header = decoder.read_header_info().map_err(image_error)?;
    let pixels = reserve_pixels(header.width as usize, header.height as usize, budget)?;
    let mut reader = decoder.read_info().map_err(image_error)?;
    if reader.info().animation_control.is_some() {
        return Err(ImportError::Unsupported("animated PNG"));
    }
    let mut rgba = vec![0; pixels * 4];
    let frame = reader.next_frame(&mut rgba).map_err(image_error)?;
    reader.finish().map_err(image_error)?;
    let channels = match frame.color_type {
        png::ColorType::Grayscale => 1,
        png::ColorType::GrayscaleAlpha => 2,
        png::ColorType::Rgb => 3,
        png::ColorType::Rgba => 4,
        png::ColorType::Indexed => return Err(ImportError::Invalid("PNG palette")),
    };
    // Expand from the back so unread source samples are never overwritten.
    if channels < 4 {
        for i in (0..pixels).rev() {
            let j = i * channels;
            let gray = rgba[j];
            let pixel = match channels {
                1 => [gray, gray, gray, 255],
                2 => [gray, gray, gray, rgba[j + 1]],
                _ => [rgba[j], rgba[j + 1], rgba[j + 2], 255],
            };
            rgba[i * 4..i * 4 + 4].copy_from_slice(&pixel);
        }
    }
    Image::new(frame.width, frame.height, rgba).map_err(|_| ImportError::Invalid("PNG dimensions"))
}

fn decode_jpeg(data: &[u8], budget: &mut Budget) -> Result<Image> {
    let options = DecoderOptions::new_safe()
        .set_strict_mode(true)
        .set_max_width(MAX_SIDE)
        .set_max_height(MAX_SIDE)
        .jpeg_set_out_colorspace(ColorSpace::RGBA);
    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(data), options);
    decoder.decode_headers().map_err(image_error)?;
    let (width, height) = decoder
        .dimensions()
        .ok_or(ImportError::Invalid("JPEG header"))?;
    reserve_pixels(width, height, budget)?;
    let rgba = decoder.decode().map_err(image_error)?;
    Image::new(width as u32, height as u32, rgba)
        .map_err(|_| ImportError::Invalid("JPEG output size"))
}
