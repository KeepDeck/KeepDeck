//! Only re-encoded static pixels cross the webview boundary. GIF and WebP
//! expose the first frame, and PNG exposes its default image (including APNG).
use crate::domain::{PreviewFailure as Failure, Raster, IMAGE_LIMIT, PIXELS, SIDE};
use base64::{engine::general_purpose::STANDARD, Engine};
use image::{DynamicImage, ImageDecoder, ImageError, ImageFormat, ImageReader, Limits};
use std::io::{self, Cursor, Write};

const WORKING_BYTES: u64 = 64 * 1024 * 1024;

fn failure(error: ImageError) -> Failure {
    match error {
        ImageError::Limits(_) => Failure::TooLarge,
        ImageError::Unsupported(_) => Failure::Unsupported,
        _ => Failure::Invalid,
    }
}

// Codecs can have additional internal allocations. Budget the known concurrent
// surfaces separately from the input, encoded data and codec-specific limits.
fn pixels(bytes: &[u8], max_pixels: u64) -> Result<image::RgbaImage, Failure> {
    if bytes.len() as u64 > IMAGE_LIMIT {
        return Err(Failure::TooLarge);
    }
    let format = match image::guess_format(bytes) {
        Ok(f @ (ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::Gif | ImageFormat::WebP)) => f,
        _ => return Err(Failure::Unsupported),
    };
    let mut limits = Limits::default();
    limits.max_image_width = Some(SIDE);
    limits.max_image_height = Some(SIDE);
    limits.max_alloc = Some(WORKING_BYTES);
    let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
    // PNG's iCCP chunk expands before icc_profile() copies it. Bound
    // the decoder's metadata separately from the decoded pixel surface.
    let mut initial = limits.clone();
    if format == ImageFormat::Png {
        initial.max_alloc = Some(IMAGE_LIMIT);
    }
    reader.limits(initial);
    let mut decoder = reader.into_decoder().map_err(failure)?;
    let (width, height) = decoder.dimensions();
    let area = u64::from(width) * u64::from(height);
    if area == 0 {
        return Err(Failure::Invalid);
    }
    if area > PIXELS.min(max_pixels) {
        return Err(Failure::TooLarge);
    }
    let raw = decoder.total_bytes();
    // Progressive JPEG may keep component coefficients. Animated WebP may
    // hold both a temporary frame and a canvas in addition to the output.
    let scratch = match format {
        ImageFormat::Jpeg | ImageFormat::WebP => 8 * area,
        _ => 4 * area,
    };
    if raw.saturating_add(scratch).max(raw.saturating_mul(2)) > WORKING_BYTES {
        return Err(Failure::TooLarge);
    }
    limits.reserve(raw).map_err(failure)?;
    decoder.set_limits(limits).map_err(failure)?;
    let orientation = if format == ImageFormat::WebP {
        // WebP stores EXIF either as raw TIFF or with the JPEG header.
        use image::metadata::Orientation;
        decoder.exif_metadata().map_err(failure)?
            .as_deref()
            .and_then(|bytes| Orientation::from_exif_chunk(
                bytes.strip_prefix(b"Exif\0\0").unwrap_or(bytes),
            ))
            .unwrap_or(Orientation::NoTransforms)
    } else {
        decoder.orientation().map_err(failure)?
    };
    let profile = if decoder.color_type().has_color() {
        decoder
            .icc_profile()
            .ok()
            .flatten()
            .and_then(|bytes| rgb_profile(&bytes))
    } else {
        None
    };
    let mut image = DynamicImage::from_decoder(decoder).map_err(failure)?;
    image.apply_orientation(orientation);
    let mut rgba = image.into_rgba8();
    if let Some(profile) = profile {
        to_srgb(&mut rgba, profile)?;
    }
    Ok(rgba)
}

// Only bounded RGB matrix/TRC profiles (including Display P3). Keep the
// previous untagged interpretation for absent or unsupported metadata.
fn rgb_profile(bytes: &[u8]) -> Option<moxcms::ColorProfile> {
    let options = moxcms::ParsingOptions {
        max_profile_size: 64 * 1024,
        max_allowed_clut_size: 0,
        max_allowed_trc_size: 4096,
    };
    let profile = moxcms::ColorProfile::new_from_slice_with_options(bytes, options).ok()?;
    (profile.is_matrix_shaper()
        && profile.lut_a_to_b_perceptual.is_none()
        && profile.lut_a_to_b_colorimetric.is_none()
        && profile.lut_a_to_b_saturation.is_none())
        .then_some(profile)
}

fn to_srgb(rgba: &mut image::RgbaImage, profile: moxcms::ColorProfile) -> Result<(), Failure> {
    use moxcms::{ColorProfile, Layout, TransformOptions};
    let Ok(transform) = profile.create_transform_8bit(
        Layout::Rgba,
        &ColorProfile::new_srgb(),
        Layout::Rgba,
        TransformOptions::default(),
    ) else {
        return Ok(());
    };
    let mut scratch = vec![0; rgba.width() as usize * 4];
    for row in rgba.as_mut().chunks_exact_mut(scratch.len()) {
        transform
            .transform(row, &mut scratch)
            .map_err(|_| Failure::Invalid)?;
        row.copy_from_slice(&scratch);
    }
    Ok(())
}

#[derive(Default)]
struct Output {
    data: Vec<u8>,
    full: bool,
}

impl Write for Output {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        if self.full || data.len() > IMAGE_LIMIT as usize - self.data.len() {
            self.full = true;
            return Err(io::Error::other("image_limit"));
        }
        let needed = self.data.len() + data.len();
        if needed > self.data.capacity() {
            let capacity = needed.next_power_of_two().min(IMAGE_LIMIT as usize);
            self.data.reserve_exact(capacity - self.data.len());
        }
        self.data.extend_from_slice(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub(super) fn decode(bytes: &[u8]) -> Result<Raster, Failure> {
    decode_with_limit(bytes, PIXELS)
}

pub(super) fn decode_with_limit(bytes: &[u8], max_pixels: u64) -> Result<Raster, Failure> {
    encode(pixels(bytes, max_pixels)?)
}

// A whole-image encoder can buffer the complete compressed image before
// Output sees a single pixel. Keep only the filter rows, zlib state and
// one bounded IDAT chunk alongside the capped output.
fn write_png(rgba: &image::RgbaImage, out: &mut Output) -> Result<(), png::EncodingError> {
    let mut encoder = png::Encoder::new(out, rgba.width(), rgba.height());
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_deflate_compression(png::DeflateCompression::Level(1));
    let mut writer = encoder.write_header()?;
    let mut stream = writer.stream_writer_with_size(32 * 1024)?;
    stream.write_all(rgba.as_raw())?;
    stream.finish()?;
    writer.finish()
}

pub(super) fn encode(rgba: image::RgbaImage) -> Result<Raster, Failure> {
    let (width, height) = rgba.dimensions();
    let mut output = Output::default();
    let result = write_png(&rgba, &mut output);
    drop(rgba);
    if output.full {
        return Err(Failure::TooLarge);
    }
    result.map_err(|_| Failure::Invalid)?;
    let mut src = String::with_capacity(22 + output.data.len().div_ceil(3) * 4);
    src.push_str("data:image/png;base64,");
    STANDARD.encode_string(output.data, &mut src);
    Ok(Raster { src, width, height })
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::ImageEncoder;

    #[test]
    fn only_a_static_png_leaves_the_decoder() {
        for format in [
            ImageFormat::Png,
            ImageFormat::Jpeg,
            ImageFormat::WebP,
            ImageFormat::Gif,
        ] {
            let mut input = Cursor::new(Vec::new());
            DynamicImage::new_rgb8(5, 3)
                .write_to(&mut input, format)
                .unwrap();
            let raster = decode(input.get_ref()).unwrap();
            assert_eq!((raster.width, raster.height), (5, 3));
            let png = STANDARD
                .decode(raster.src.strip_prefix("data:image/png;base64,").unwrap())
                .unwrap();
            assert_eq!(image::guess_format(&png).unwrap(), ImageFormat::Png);
            let image = image::load_from_memory(&png).unwrap();
            assert_eq!((image.width(), image.height()), (5, 3));
        }
    }

    #[test]
    fn noisy_pixels_round_trip_across_bounded_png_chunks() {
        let mut pixels = image::RgbaImage::new(160, 128);
        let mut seed = 134237u32;
        for byte in pixels.as_mut() {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            *byte = seed as u8;
        }
        let mut output = Output::default();
        write_png(&pixels, &mut output).unwrap();
        let mut chunks = &output.data[8..]; // Skip the PNG signature.
        let mut count = 0;
        while !chunks.is_empty() {
            let len = u32::from_be_bytes(chunks[..4].try_into().unwrap()) as usize;
            if &chunks[4..8] == b"IDAT" {
                assert!(len <= 32 * 1024);
                count += 1;
            }
            chunks = &chunks[12 + len..]; // Length, type, data and CRC.
        }
        assert!(count > 1);
        assert_eq!(image::load_from_memory(&output.data).unwrap().into_rgba8(), pixels);
    }

    #[test]
    fn gif_displays_only_the_first_frame() {
        let mut bytes = vec![];
        {
            let mut gif = image::codecs::gif::GifEncoder::new(&mut bytes);
            for red in [255, 0] {
                let frame = image::RgbaImage::from_pixel(2, 1, image::Rgba([red, 0, 0, 255]));
                gif.encode_frame(image::Frame::new(frame)).unwrap();
            }
        }
        let raster = decode(&bytes).unwrap();
        let data = STANDARD
            .decode(raster.src.strip_prefix("data:image/png;base64,").unwrap())
            .unwrap();
        let image = image::load_from_memory(&data).unwrap().to_rgba8();
        assert_eq!(image[(0, 0)].0, [255, 0, 0, 255]);
    }

    #[test]
    fn jpeg_orientation_is_applied_before_reporting_dimensions() {
        let mut bytes = vec![];
        let mut jpg = image::codecs::jpeg::JpegEncoder::new(&mut bytes);
        // Little-endian TIFF, IFD0, one SHORT Orientation tag (6 = 90° clockwise).
        jpg.set_exif_metadata(vec![
            73, 73, 42, 0, 8, 0, 0, 0, 1, 0, 18, 1, 3, 0, 1, 0, 0, 0, 6, 0, 0, 0, 0, 0, 0, 0,
        ])
        .unwrap();
        jpg.encode_image(&DynamicImage::new_rgb8(5, 3)).unwrap();
        let raster = decode(&bytes).unwrap();
        assert_eq!((raster.width, raster.height), (3, 5));
    }

    #[test]
    fn webp_rotates_the_same_pixels_with_or_without_the_exif_header() {
        let mut pixels = image::RgbaImage::new(2, 1);
        pixels[(0, 0)] = image::Rgba([255, 0, 0, 255]);
        pixels[(1, 0)] = image::Rgba([0, 0, 255, 255]);
        for prefix in [b"".as_slice(), b"Exif\0\0"] {
            let mut bytes = vec![];
            let mut encoder = image::codecs::webp::WebPEncoder::new_lossless(&mut bytes);
            let mut exif = prefix.to_vec();
            exif.extend_from_slice(&[
                73, 73, 42, 0, 8, 0, 0, 0, 1, 0, 18, 1, 3, 0, 1, 0, 0, 0, 6, 0, 0, 0, 0, 0, 0, 0,
            ]);
            encoder.set_exif_metadata(exif).unwrap();
            encoder.write_image(pixels.as_raw(), 2, 1, image::ExtendedColorType::Rgba8).unwrap();
            let rotated = super::pixels(&bytes, PIXELS).unwrap();
            assert_eq!(rotated.dimensions(), (1, 2));
            assert_eq!(rotated.as_raw(), pixels.as_raw());
        }
    }

    #[test]
    fn remaining_pixels_are_checked_before_decoding_image_data() {
        let mut bytes = Cursor::new(Vec::new());
        DynamicImage::new_rgb8(5, 3)
            .write_to(&mut bytes, ImageFormat::Png)
            .unwrap();
        let bytes = bytes.into_inner();
        assert!(decode_with_limit(&bytes, 15).is_ok());
        // Keep the header and first IDAT marker but no pixel data.
        // A decode attempted before checking the budget would fail as Invalid.
        let end = bytes.windows(4).position(|w| w == b"IDAT").unwrap() + 4;
        assert_eq!(decode_with_limit(&bytes[..end], 15).err(), Some(Failure::Invalid));
        assert_eq!(decode_with_limit(&bytes[..end], 14).err(), Some(Failure::TooLarge));
    }

    #[test]
    fn display_p3_is_converted_to_srgb_before_stripping_metadata() {
        use image::codecs::png::PngEncoder;
        let mut bytes = vec![];
        let mut encoder = PngEncoder::new(&mut bytes);
        let profile = moxcms::ColorProfile::new_display_p3().encode().unwrap();
        encoder.set_icc_profile(profile).unwrap();
        let input = [192, 128, 64, 255, 64, 128, 192, 80];
        encoder.write_image(&input, 2, 1, image::ExtendedColorType::Rgba8).unwrap();
        let preview = decode(&bytes).unwrap();
        assert_eq!((preview.width, preview.height), (2, 1));
        let png = STANDARD
            .decode(preview.src.strip_prefix("data:image/png;base64,").unwrap())
            .unwrap();
        let mut decoder = image::codecs::png::PngDecoder::new(Cursor::new(&png)).unwrap();
        assert!(decoder.icc_profile().unwrap().is_none());
        let actual = DynamicImage::from_decoder(decoder).unwrap().into_rgba8();
        // Independent reference: undo the sRGB transfer, convert linear
        // Display P3 through XYZ D65 to linear sRGB and reapply the transfer.
        let expected = [203, 124, 47, 255, 32, 130, 197, 80];
        for (i, (&value, reference)) in actual.as_raw().iter().zip(expected).enumerate() {
            let tolerance = if i % 4 == 3 { 0 } else { 2 };
            assert!(value.abs_diff(reference) <= tolerance, "{i}: {value} vs {reference}");
        }
    }

    #[test]
    fn refuses_oversized_canvas_even_with_a_tiny_frame() {
        let mut gif = Cursor::new(Vec::new());
        DynamicImage::new_rgb8(1, 1)
            .write_to(&mut gif, ImageFormat::Gif)
            .unwrap();
        gif.get_mut()[6..10].copy_from_slice(&[0x00, 0x10, 0x00, 0x10]);
        assert_eq!(decode(gif.get_ref()).err(), Some(Failure::TooLarge));
        assert_eq!(decode(&gif.get_ref()[..10]).err(), Some(Failure::Invalid));
        assert_eq!(decode(b"<svg/>").err(), Some(Failure::Unsupported));
    }
}
