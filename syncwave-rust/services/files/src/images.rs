use image::{
    codecs::{gif::GifDecoder, webp::WebPDecoder},
    error::ImageError,
    imageops::FilterType,
    AnimationDecoder, DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits,
};
use std::{
    fs::File,
    io::{BufReader, Cursor, Read},
    path::Path,
};

pub const MAX_IMAGE_SIDE: u32 = 8192;
pub const MAX_IMAGE_PIXELS: u64 = 16_777_216;
pub const MAX_ANIMATION_FRAMES: u64 = 120;
pub const MAX_CUMULATIVE_DECODED_PIXELS: u64 = 67_108_864;
pub const THUMBNAIL_MAX_EDGE: u32 = 320;
const MAX_DECODE_ALLOC: u64 = 256 * 1024 * 1024;
const SNIFF_BYTES: usize = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BitmapInfo {
    pub content_type: &'static str,
    pub width: u32,
    pub height: u32,
}

pub struct ImageInspection {
    pub info: BitmapInfo,
    pub thumbnail: Option<Vec<u8>>,
}

pub enum Inspection {
    SafeImage(ImageInspection),
    Opaque,
    ActiveContent,
}

#[derive(Debug, PartialEq, Eq)]
pub enum InspectError {
    Invalid,
    LimitExceeded,
}

fn decode_limits() -> Limits {
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_IMAGE_SIDE);
    limits.max_image_height = Some(MAX_IMAGE_SIDE);
    limits.max_alloc = Some(MAX_DECODE_ALLOC);
    limits
}

fn check_dimensions(width: u32, height: u32) -> Result<(), InspectError> {
    if width == 0 || height == 0 {
        return Err(InspectError::Invalid);
    }
    if width > MAX_IMAGE_SIDE || height > MAX_IMAGE_SIDE {
        return Err(InspectError::LimitExceeded);
    }
    if u64::from(width) * u64::from(height) > MAX_IMAGE_PIXELS {
        return Err(InspectError::LimitExceeded);
    }
    Ok(())
}

fn map_image_error(error: ImageError) -> InspectError {
    match error {
        ImageError::Limits(_) => InspectError::LimitExceeded,
        _ => InspectError::Invalid,
    }
}

fn sniff_bitmap(prefix: &[u8]) -> Option<ImageFormat> {
    if prefix.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        Some(ImageFormat::Png)
    } else if prefix.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some(ImageFormat::Jpeg)
    } else if prefix.starts_with(b"GIF87a") || prefix.starts_with(b"GIF89a") {
        Some(ImageFormat::Gif)
    } else if prefix.len() >= 12 && &prefix[0..4] == b"RIFF" && &prefix[8..12] == b"WEBP" {
        Some(ImageFormat::WebP)
    } else {
        None
    }
}

fn content_type(format: ImageFormat) -> &'static str {
    match format {
        ImageFormat::Png => "image/png",
        ImageFormat::Jpeg => "image/jpeg",
        ImageFormat::Gif => "image/gif",
        ImageFormat::WebP => "image/webp",
        _ => "application/octet-stream",
    }
}

fn active_web_content(prefix: &[u8], display_name: &str) -> bool {
    if prefix.iter().take(512).any(|byte| *byte == 0) {
        return false;
    }
    let lower_name = display_name.to_ascii_lowercase();
    if [
        ".html", ".htm", ".xhtml", ".svg", ".xml", ".js", ".mjs", ".cjs", ".jsx", ".css",
    ]
    .iter()
    .any(|ext| lower_name.ends_with(ext))
    {
        return true;
    }
    let text = String::from_utf8_lossy(prefix);
    let trimmed = text.trim_start_matches('\u{feff}').trim_start();
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with('<') {
        return true;
    }
    const MARKERS: [&str; 7] = [
        "<!doctype html",
        "<html",
        "<svg",
        "<script",
        "<?xml",
        "</",
        "<style",
    ];
    if MARKERS.iter().any(|marker| lower.contains(marker)) {
        return true;
    }
    const ACTIVE_STARTS: [&str; 17] = [
        "function ",
        "async function",
        "var ",
        "let ",
        "const ",
        "import ",
        "export ",
        "class ",
        "window.",
        "document.",
        "#!/usr/bin/env node",
        "@charset",
        "@import",
        "/*",
        "body{",
        "html{",
        "alert(",
    ];
    ACTIVE_STARTS.iter().any(|marker| lower.starts_with(marker))
}

fn validate_png_or_jpeg(path: &Path, format: ImageFormat) -> Result<(u32, u32), InspectError> {
    let reader = ImageReader::open(path).map_err(|_| InspectError::Invalid)?;
    let (width, height) = reader
        .with_guessed_format()
        .map_err(|_| InspectError::Invalid)?
        .into_dimensions()
        .map_err(map_image_error)?;
    check_dimensions(width, height)?;
    // Full decode validates the complete stream, not only the header, while
    // the strict width/height limits reject oversized images before allocation.
    let mut reader = ImageReader::with_format(
        BufReader::new(File::open(path).map_err(|_| InspectError::Invalid)?),
        format,
    );
    reader.limits(decode_limits());
    let image = reader.decode().map_err(map_image_error)?;
    let (decoded_width, decoded_height) = (image.width(), image.height());
    check_dimensions(decoded_width, decoded_height)?;
    Ok((decoded_width, decoded_height))
}

fn validate_animated<I>(decoder: I) -> Result<(u32, u32), InspectError>
where
    I: ImageDecoder + AnimationDecoder<'static>,
{
    let (width, height) = decoder.dimensions();
    check_dimensions(width, height)?;
    let mut decoder = decoder;
    decoder
        .set_limits(decode_limits())
        .map_err(map_image_error)?;
    let mut frame_count: u64 = 0;
    let mut cumulative: u64 = 0;
    for frame in decoder.into_frames() {
        let frame = frame.map_err(map_image_error)?;
        frame_count += 1;
        if frame_count > MAX_ANIMATION_FRAMES {
            return Err(InspectError::LimitExceeded);
        }
        let (frame_width, frame_height) = frame.buffer().dimensions();
        cumulative = cumulative
            .saturating_add(u64::from(frame_width).saturating_mul(u64::from(frame_height)));
        if cumulative > MAX_CUMULATIVE_DECODED_PIXELS {
            return Err(InspectError::LimitExceeded);
        }
    }
    if frame_count == 0 {
        return Err(InspectError::Invalid);
    }
    Ok((width, height))
}

fn validate_bitmap(path: &Path, format: ImageFormat) -> Result<(u32, u32), InspectError> {
    match format {
        ImageFormat::Png | ImageFormat::Jpeg => validate_png_or_jpeg(path, format),
        ImageFormat::Gif => {
            let file = File::open(path).map_err(|_| InspectError::Invalid)?;
            let decoder =
                GifDecoder::new(BufReader::new(file)).map_err(|_| InspectError::Invalid)?;
            validate_animated(decoder)
        }
        ImageFormat::WebP => {
            let file = File::open(path).map_err(|_| InspectError::Invalid)?;
            let decoder =
                WebPDecoder::new(BufReader::new(file)).map_err(|_| InspectError::Invalid)?;
            if decoder.has_animation() {
                validate_animated(decoder)
            } else {
                validate_png_or_jpeg(path, ImageFormat::WebP)
            }
        }
        _ => Err(InspectError::Invalid),
    }
}

fn decode_first_frame(path: &Path, format: ImageFormat) -> Option<DynamicImage> {
    match format {
        ImageFormat::Png | ImageFormat::Jpeg => {
            let mut reader =
                ImageReader::with_format(BufReader::new(File::open(path).ok()?), format);
            reader.limits(decode_limits());
            reader.decode().ok()
        }
        ImageFormat::Gif => {
            let file = File::open(path).ok()?;
            let mut decoder = GifDecoder::new(BufReader::new(file)).ok()?;
            decoder.set_limits(decode_limits()).ok()?;
            let frame = decoder.into_frames().next()?.ok()?;
            Some(DynamicImage::ImageRgba8(frame.into_buffer()))
        }
        ImageFormat::WebP => {
            let file = File::open(path).ok()?;
            let probe = WebPDecoder::new(BufReader::new(file)).ok()?;
            if probe.has_animation() {
                let frame = probe.into_frames().next()?.ok()?;
                Some(DynamicImage::ImageRgba8(frame.into_buffer()))
            } else {
                let mut reader = ImageReader::with_format(
                    BufReader::new(File::open(path).ok()?),
                    ImageFormat::WebP,
                );
                reader.limits(decode_limits());
                reader.decode().ok()
            }
        }
        _ => None,
    }
}

fn encode_thumbnail(image: &DynamicImage) -> Option<Vec<u8>> {
    let (width, height) = (image.width(), image.height());
    if width == 0 || height == 0 {
        return None;
    }
    let (target_width, target_height) = if width.max(height) > THUMBNAIL_MAX_EDGE {
        if width >= height {
            let scaled = (u64::from(height) * u64::from(THUMBNAIL_MAX_EDGE) / u64::from(width))
                .max(1) as u32;
            (THUMBNAIL_MAX_EDGE, scaled)
        } else {
            let scaled = (u64::from(width) * u64::from(THUMBNAIL_MAX_EDGE) / u64::from(height))
                .max(1) as u32;
            (scaled, THUMBNAIL_MAX_EDGE)
        }
    } else {
        (width, height)
    };
    let resized = image.resize(target_width, target_height, FilterType::Triangle);
    let mut cursor = Cursor::new(Vec::new());
    resized.write_to(&mut cursor, ImageFormat::Png).ok()?;
    Some(cursor.into_inner())
}

fn build_thumbnail(path: &Path, format: ImageFormat) -> Option<Vec<u8>> {
    let image = decode_first_frame(path, format)?;
    encode_thumbnail(&image)
}

/// Server-side sniffing and validation. Behaviour:
/// - PNG/JPEG/GIF/WebP magic is always validated as a safe bitmap; invalid or
///   over-limit bitmaps are rejected (even for generic `message` uploads).
/// - Non-bitmap active web content (HTML/XML/SVG/JS/CSS) is rejected.
/// - Anything else is an opaque `application/octet-stream` attachment.
pub fn inspect(path: &Path, display_name: &str) -> Result<Inspection, InspectError> {
    let mut file = File::open(path).map_err(|_| InspectError::Invalid)?;
    let mut prefix = vec![0u8; SNIFF_BYTES];
    let read = file.read(&mut prefix).map_err(|_| InspectError::Invalid)?;
    prefix.truncate(read);
    if let Some(format) = sniff_bitmap(&prefix) {
        let (width, height) = validate_bitmap(path, format)?;
        let info = BitmapInfo {
            content_type: content_type(format),
            width,
            height,
        };
        let thumbnail = match build_thumbnail(path, format) {
            Some(bytes) => Some(bytes),
            None => {
                tracing::warn!(
                    code = "files_thumbnail_failed",
                    content_type = info.content_type
                );
                None
            }
        };
        return Ok(Inspection::SafeImage(ImageInspection { info, thumbnail }));
    }
    if active_web_content(&prefix, display_name) {
        return Ok(Inspection::ActiveContent);
    }
    Ok(Inspection::Opaque)
}

/// Re-encodes a validated bitmap as a metadata-free PNG. Moment images always
/// take this path; message/sticker/avatar uploads keep their existing format
/// behavior. Animated inputs flatten to their first frame.
pub fn reencode_to_png(path: &Path) -> Result<Vec<u8>, InspectError> {
    let mut reader = ImageReader::open(path)
        .map_err(|_| InspectError::Invalid)?
        .with_guessed_format()
        .map_err(|_| InspectError::Invalid)?;
    reader.limits(decode_limits());
    let image = reader.decode().map_err(map_image_error)?;
    let mut output = Cursor::new(Vec::new());
    image
        .write_to(&mut output, ImageFormat::Png)
        .map_err(|_| InspectError::Invalid)?;
    Ok(output.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{codecs::gif::GifEncoder, Rgb, RgbImage, Rgba, RgbaImage};
    use std::io::Write;

    fn temp_file(bytes: &[u8], suffix: &str) -> tempfile::NamedTempFile {
        let mut file = tempfile::Builder::new()
            .suffix(suffix)
            .tempfile()
            .expect("temp file");
        file.write_all(bytes).expect("write temp file");
        file.flush().expect("flush temp file");
        file
    }

    fn png_bytes(width: u32, height: u32) -> Vec<u8> {
        let image = RgbImage::from_pixel(width, height, Rgb([10, 20, 30]));
        let mut cursor = Cursor::new(Vec::new());
        DynamicImage::ImageRgb8(image)
            .write_to(&mut cursor, ImageFormat::Png)
            .expect("encode png");
        cursor.into_inner()
    }

    #[test]
    fn safe_png_gets_dimensions_and_thumbnail() {
        let file = temp_file(&png_bytes(400, 200), ".png");
        let Inspection::SafeImage(image) = inspect(file.path(), "photo.png").expect("png accepted")
        else {
            panic!("png must be a safe image");
        };
        assert_eq!(image.info.content_type, "image/png");
        assert_eq!((image.info.width, image.info.height), (400, 200));
        let thumbnail = image.thumbnail.expect("thumbnail");
        let decoded = image::load_from_memory(&thumbnail).expect("thumbnail decodes");
        assert_eq!(
            image::guess_format(&thumbnail).expect("png format"),
            ImageFormat::Png
        );
        assert!(decoded.width().max(decoded.height()) <= THUMBNAIL_MAX_EDGE);
    }

    #[test]
    fn jpeg_webp_and_small_image_round_trip() {
        let rgb = DynamicImage::ImageRgb8(RgbImage::from_pixel(8, 4, Rgb([1, 2, 3])));
        for (format, suffix) in [(ImageFormat::Jpeg, ".jpg"), (ImageFormat::WebP, ".webp")] {
            let mut cursor = Cursor::new(Vec::new());
            rgb.write_to(&mut cursor, format).expect("encode");
            let file = temp_file(&cursor.into_inner(), suffix);
            let Inspection::SafeImage(image) = inspect(file.path(), "x").expect("bitmap accepted")
            else {
                panic!(
                    "bitmap must be safe: {}",
                    image::ImageFormat::from_path(file.path()).is_ok()
                );
            };
            assert_eq!(image.info.width, 8);
            assert!(image.thumbnail.is_some());
        }
    }

    #[test]
    fn active_content_is_rejected_even_when_named_png() {
        let cases: [(&[u8], &str); 6] = [
            (
                b"<svg xmlns=\"http://www.w3.org/2000/svg\"><script/></svg>",
                "x.png",
            ),
            (b"<!doctype html><html><body>hi</body></html>", "x.txt"),
            (b"<?xml version=\"1.0\"?><root/>", "x.bin"),
            (b"alert(1)", "x.js"),
            (b"body { color: red; }", "x.css"),
            (b"function run() { return 1; }", "x.dat"),
        ];
        for (bytes, name) in cases {
            let file = temp_file(bytes, ".tmp");
            let Inspection::ActiveContent = inspect(file.path(), name).expect("inspection") else {
                panic!("active content must be rejected for {name}");
            };
        }
        let file = temp_file(b"plain text attachment", ".txt");
        let Inspection::Opaque = inspect(file.path(), "note.txt").expect("inspection") else {
            panic!("plain text stays opaque");
        };
    }

    #[test]
    fn corrupted_or_truncated_images_are_rejected() {
        let png = png_bytes(64, 64);
        let file = temp_file(&png[..png.len() / 2], ".png");
        assert_eq!(
            inspect(file.path(), "x.png").err(),
            Some(InspectError::Invalid)
        );
        let file = temp_file(&[0xFF, 0xD8, 0xFF, 0x00, 0x01], ".jpg");
        assert_eq!(
            inspect(file.path(), "x.jpg").err(),
            Some(InspectError::Invalid)
        );
        let file = temp_file(b"GIF89a\x01\x00\x01\x00\x00\x00\x00;", ".gif");
        assert!(inspect(file.path(), "x.gif").is_err());
    }

    fn png_header_only(width: u32, height: u32) -> Vec<u8> {
        fn crc32(data: &[u8]) -> u32 {
            let mut crc = 0xffff_ffffu32;
            for byte in data {
                crc ^= u32::from(*byte);
                for _ in 0..8 {
                    if crc & 1 != 0 {
                        crc = (crc >> 1) ^ 0xEDB8_8320;
                    } else {
                        crc >>= 1;
                    }
                }
            }
            !crc
        }
        let mut bytes = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
        let mut chunk = Vec::new();
        chunk.extend_from_slice(&(width.to_be_bytes()));
        chunk.extend_from_slice(&(height.to_be_bytes()));
        chunk.extend_from_slice(&[8, 2, 0, 0, 0]);
        bytes.extend_from_slice(&(chunk.len() as u32).to_be_bytes());
        bytes.extend_from_slice(b"IHDR");
        bytes.extend_from_slice(&chunk);
        bytes.extend_from_slice(&crc32(&[b"IHDR", chunk.as_slice()].concat()).to_be_bytes());
        // An empty IDAT lets the decoder read the image information without
        // carrying any pixel payload; dimensions are still checked before decode.
        bytes.extend_from_slice(&0u32.to_be_bytes());
        bytes.extend_from_slice(b"IDAT");
        bytes.extend_from_slice(&crc32(b"IDAT").to_be_bytes());
        // IEND
        bytes.extend_from_slice(&0u32.to_be_bytes());
        bytes.extend_from_slice(b"IEND");
        bytes.extend_from_slice(&crc32(b"IEND").to_be_bytes());
        bytes
    }

    #[test]
    fn dimension_and_pixel_limits_are_enforced_before_decode() {
        let file = temp_file(&png_header_only(8193, 2), ".png");
        assert_eq!(
            inspect(file.path(), "x.png").err(),
            Some(InspectError::LimitExceeded)
        );
        let file = temp_file(&png_header_only(5000, 4000), ".png");
        assert_eq!(
            inspect(file.path(), "x.png").err(),
            Some(InspectError::LimitExceeded)
        );
    }

    fn animated_gif(frames: usize, width: u32, height: u32) -> Vec<u8> {
        let mut bytes = Vec::new();
        {
            let mut encoder = GifEncoder::new(&mut bytes);
            for _ in 0..frames {
                let image = RgbaImage::from_pixel(width, height, Rgba([7, 8, 9, 255]));
                encoder
                    .encode_frame(image::Frame::new(image))
                    .expect("gif frame");
            }
        }
        bytes
    }

    #[test]
    fn animation_frame_limit_is_enforced() {
        let file = temp_file(&animated_gif(121, 1, 1), ".gif");
        assert_eq!(
            inspect(file.path(), "x.gif").err(),
            Some(InspectError::LimitExceeded)
        );
        let file = temp_file(&animated_gif(2, 4, 4), ".gif");
        let Inspection::SafeImage(image) = inspect(file.path(), "x.gif").expect("gif") else {
            panic!("small gif accepted");
        };
        assert_eq!(image.info.content_type, "image/gif");
        assert_eq!((image.info.width, image.info.height), (4, 4));
        assert!(image.thumbnail.is_some());
    }

    #[test]
    fn cumulative_decoded_pixels_are_bounded() {
        // 70 frames of 1000x1000 = 70,000,000 decoded pixels > 67,108,864.
        let file = temp_file(&animated_gif(70, 1000, 1000), ".gif");
        assert_eq!(
            inspect(file.path(), "x.gif").err(),
            Some(InspectError::LimitExceeded)
        );
    }

    #[test]
    fn moment_reencode_produces_a_fresh_png() {
        let source = temp_file(&png_bytes(18, 11), ".png");
        let bytes = reencode_to_png(source.path()).expect("valid image reencodes");
        assert!(bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]));
        let decoded = image::load_from_memory(&bytes).expect("reencoded PNG decodes");
        assert_eq!((decoded.width(), decoded.height()), (18, 11));
        let reencoded = temp_file(&bytes, ".png");
        assert!(matches!(
            inspect(reencoded.path(), "fresh.png").expect("safe image"),
            Inspection::SafeImage(image) if image.info.content_type == "image/png"
        ));
    }
}
