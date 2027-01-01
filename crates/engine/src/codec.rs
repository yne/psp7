//! Reading and writing PNG, BMP, JPEG, WebP, HEIF and AVIF files.

use std::borrow::Cow;
use std::io::Cursor;

use image::{DynamicImage, ExtendedColorType, ImageDecoder, ImageReader};

use crate::quantize::quantize;
use crate::raster::Image;

/// Bytes that a file may need while it is read.
const MAX_MEMORY: u64 = 2 << 30;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Png,
    Jpeg,
    WebP,
    /// With HEVC compression, also known as HEIC.
    Heif,
    Avif,
    Bmp,
}

impl Format {
    pub const ALL: [Format; 6] =
        [Format::Png, Format::Jpeg, Format::WebP, Format::Heif, Format::Avif, Format::Bmp];

    pub fn name(self) -> &'static str {
        match self {
            Format::Png => "PNG",
            Format::Jpeg => "JPEG",
            Format::WebP => "WebP",
            Format::Heif => "HEIF",
            Format::Avif => "AVIF",
            Format::Bmp => "BMP",
        }
    }

    /// The first extension is the preferred one.
    pub fn extensions(self) -> &'static [&'static str] {
        match self {
            Format::Png => &["png"],
            Format::Jpeg => &["jpg", "jpeg", "jpe", "jfif"],
            Format::WebP => &["webp"],
            Format::Heif => &["heic", "heif", "hif"],
            Format::Avif => &["avif"],
            Format::Bmp => &["bmp", "dib"],
        }
    }

    pub fn from_extension(extension: &str) -> Option<Format> {
        let e = extension.to_ascii_lowercase();
        Format::ALL.into_iter().find(|f| f.extensions().contains(&e.as_str()))
    }

    pub fn mime(self) -> &'static str {
        match self {
            Format::Png => "image/png",
            Format::Jpeg => "image/jpeg",
            Format::WebP => "image/webp",
            Format::Heif => "image/heic",
            Format::Avif => "image/avif",
            Format::Bmp => "image/bmp",
        }
    }
}

/// Reads an image. The format is detected from the content, and photos are
/// turned upright according to their EXIF data.
pub fn decode(bytes: &[u8]) -> Result<(Image, Format), String> {
    if bytes.get(4..8) == Some(b"ftyp") {
        return decode_heif(bytes);
    }
    let mut reader =
        ImageReader::new(Cursor::new(bytes)).with_guessed_format().map_err(|e| e.to_string())?;
    let format = match reader.format() {
        Some(image::ImageFormat::Png) => Format::Png,
        Some(image::ImageFormat::Jpeg) => Format::Jpeg,
        Some(image::ImageFormat::WebP) => Format::WebP,
        Some(image::ImageFormat::Bmp) => Format::Bmp,
        _ => return Err("This is not a PNG, BMP, JPEG, WebP, HEIF or AVIF image.".into()),
    };
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(MAX_MEMORY);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(|e| e.to_string())?;
    let (w, h) = decoder.dimensions();
    Image::check_size(w, h)?;
    let orientation = decoder.orientation().unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut decoded = DynamicImage::from_decoder(decoder).map_err(|e| e.to_string())?;
    decoded.apply_orientation(orientation);
    let rgba = decoded.into_rgba8();
    let (w, h) = rgba.dimensions();
    let (pixels, _) = rgba.as_raw().as_chunks::<4>();
    Ok((Image::from_pixels(w, h, pixels.to_vec()), format))
}

/// HEIF and AVIF only differ in how the pixels are compressed.
fn decode_heif(bytes: &[u8]) -> Result<(Image, Format), String> {
    let info = heifer::read_info(bytes).map_err(|e| e.to_string())?;
    Image::check_size(info.width, info.height)?;
    // The file starts with a list of what it is compatible with.
    let length = bytes[..4].iter().fold(0, |n, b| n << 8 | *b as usize);
    let (brands, _) = bytes[8..length.clamp(8, bytes.len())].as_chunks::<4>();
    let avif = brands.iter().any(|b| b == b"avif" || b == b"avis");
    let options =
        heifer::Options::new().with_max_memory_bytes(MAX_MEMORY).with_fallback_to_coded_color(true);
    let decoded = heifer::decode_srgb_rgba8(bytes, &options).map_err(|e| e.to_string())?;
    let (pixels, _) = decoded.data.as_chunks::<4>();
    let image = Image::from_pixels(decoded.width, decoded.height, pixels.to_vec());
    Ok((image, if avif { Format::Avif } else { Format::Heif }))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PngColors {
    TrueColor,
    Grey,
    Palette,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PngCompression {
    Fast,
    Balanced,
    High,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Subsampling {
    None,
    Horizontal,
    Both,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BmpDepth {
    Bits24,
    /// With an alpha channel.
    Bits32,
    Palette,
    Grey,
}

/// How long HEIF and AVIF look for a compact way to store the image.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effort {
    Fast,
    Balanced,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HeifOptions {
    pub lossless: bool,
    /// 0..=100
    pub quality: u8,
    pub subsampling: Subsampling,
    pub effort: Effort,
}

impl Default for HeifOptions {
    fn default() -> Self {
        Self {
            lossless: false,
            quality: 80,
            subsampling: Subsampling::Both,
            // Browsers only have one thread for this.
            effort: if cfg!(target_arch = "wasm32") { Effort::Fast } else { Effort::Balanced },
        }
    }
}

/// Settings for every format, so that switching between them loses nothing.
#[derive(Clone, Debug, PartialEq)]
pub struct ExportOptions {
    pub format: Format,
    /// Keep transparency where the format can store it.
    pub transparency: bool,
    /// Replaces transparency everywhere else.
    pub matte: [u8; 3],
    pub png_colors: PngColors,
    pub png_compression: PngCompression,
    /// 2..=256, for palette-based PNG and BMP.
    pub palette_size: usize,
    pub dither: bool,
    /// 1..=100
    pub jpeg_quality: u8,
    pub jpeg_subsampling: Subsampling,
    pub jpeg_progressive: bool,
    pub jpeg_grey: bool,
    pub webp_lossless: bool,
    /// 0..=100
    pub webp_quality: u8,
    pub heif: HeifOptions,
    pub avif: HeifOptions,
    pub bmp_depth: BmpDepth,
}

impl Default for ExportOptions {
    fn default() -> Self {
        Self {
            format: Format::Png,
            transparency: true,
            matte: [255; 3],
            png_colors: PngColors::TrueColor,
            png_compression: PngCompression::Balanced,
            palette_size: 256,
            dither: true,
            jpeg_quality: 85,
            jpeg_subsampling: Subsampling::Both,
            jpeg_progressive: false,
            jpeg_grey: false,
            webp_lossless: false,
            webp_quality: 85,
            heif: HeifOptions::default(),
            avif: HeifOptions::default(),
            bmp_depth: BmpDepth::Bits24,
        }
    }
}

impl ExportOptions {
    /// Whether the chosen kind of file can hold transparent pixels.
    pub fn supports_transparency(&self) -> bool {
        match self.format {
            Format::Png | Format::WebP | Format::Heif | Format::Avif => true,
            Format::Jpeg => false,
            Format::Bmp => self.bmp_depth == BmpDepth::Bits32,
        }
    }

    pub fn keeps_transparency(&self) -> bool {
        self.transparency && self.supports_transparency()
    }
}

fn grey(p: [u8; 4]) -> u8 {
    ((p[0] as u32 * 299 + p[1] as u32 * 587 + p[2] as u32 * 114 + 500) / 1000) as u8
}

fn rgb_bytes(image: &Image) -> Vec<u8> {
    image.pixels().iter().flat_map(|p| [p[0], p[1], p[2]]).collect()
}

fn grey_bytes(image: &Image) -> Vec<u8> {
    image.pixels().iter().map(|&p| grey(p)).collect()
}

/// The image as it will be stored: transparency is replaced if necessary.
pub fn prepare<'a>(image: &'a Image, options: &ExportOptions) -> Cow<'a, Image> {
    if options.keeps_transparency() || !image.has_transparency() {
        Cow::Borrowed(image)
    } else {
        Cow::Owned(image.flatten(options.matte))
    }
}

pub fn encode(image: &Image, options: &ExportOptions) -> Result<Vec<u8>, String> {
    let image = &*prepare(image, options);
    let alpha = image.has_transparency();
    match options.format {
        Format::Png => encode_png(image, alpha, options),
        Format::Jpeg => encode_jpeg(image, options),
        Format::WebP => encode_webp(image, alpha, options),
        Format::Heif => encode_heif(image, heifer::EncodeCodec::Hevc, &options.heif),
        Format::Avif => encode_heif(image, heifer::EncodeCodec::Av1, &options.avif),
        Format::Bmp => encode_bmp(image, options),
    }
}

fn encode_png(image: &Image, alpha: bool, options: &ExportOptions) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, image.width(), image.height());
    encoder.set_compression(match options.png_compression {
        PngCompression::Fast => png::Compression::Fast,
        PngCompression::Balanced => png::Compression::Balanced,
        PngCompression::High => png::Compression::High,
    });
    let data = match options.png_colors {
        PngColors::TrueColor if alpha => {
            encoder.set_color(png::ColorType::Rgba);
            image.bytes().to_vec()
        }
        PngColors::TrueColor => {
            encoder.set_color(png::ColorType::Rgb);
            rgb_bytes(image)
        }
        PngColors::Grey if alpha => {
            encoder.set_color(png::ColorType::GrayscaleAlpha);
            image.pixels().iter().flat_map(|&p| [grey(p), p[3]]).collect()
        }
        PngColors::Grey => {
            encoder.set_color(png::ColorType::Grayscale);
            grey_bytes(image)
        }
        PngColors::Palette => {
            let q = quantize(image, options.palette_size, options.dither);
            encoder.set_color(png::ColorType::Indexed);
            encoder
                .set_palette(q.palette.iter().flat_map(|p| [p[0], p[1], p[2]]).collect::<Vec<_>>());
            if alpha {
                encoder.set_trns(q.palette.iter().map(|p| p[3]).collect::<Vec<_>>());
            }
            let (depth, bits) = match q.palette.len() {
                0..=2 => (png::BitDepth::One, 1),
                3..=4 => (png::BitDepth::Two, 2),
                5..=16 => (png::BitDepth::Four, 4),
                _ => (png::BitDepth::Eight, 8),
            };
            encoder.set_depth(depth);
            pack(&q.indices, image.width() as usize, bits)
        }
    };
    let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
    writer.write_image_data(&data).map_err(|e| e.to_string())?;
    writer.finish().map_err(|e| e.to_string())?;
    Ok(out)
}

/// Packs indices of `bits` each into bytes, starting every row on a new byte.
fn pack(indices: &[u8], width: usize, bits: usize) -> Vec<u8> {
    if bits == 8 {
        return indices.to_vec();
    }
    let per_byte = 8 / bits;
    let mut out = Vec::with_capacity(indices.len() / per_byte + indices.len() / width);
    for row in indices.chunks_exact(width) {
        out.extend(row.chunks(per_byte).map(|group| {
            group.iter().enumerate().fold(0, |b, (i, v)| b | v << (8 - bits * (i + 1)))
        }));
    }
    out
}

fn encode_jpeg(image: &Image, options: &ExportOptions) -> Result<Vec<u8>, String> {
    let size =
        |v: u32| u16::try_from(v).map_err(|_| "JPEG images are limited to 65535 pixels per side.");
    let (w, h) = (size(image.width())?, size(image.height())?);
    let mut out = Vec::new();
    let mut encoder = jpeg_encoder::Encoder::new(&mut out, options.jpeg_quality.clamp(1, 100));
    encoder.set_sampling_factor(match options.jpeg_subsampling {
        Subsampling::None => jpeg_encoder::SamplingFactor::R_4_4_4,
        Subsampling::Horizontal => jpeg_encoder::SamplingFactor::R_4_2_2,
        Subsampling::Both => jpeg_encoder::SamplingFactor::R_4_2_0,
    });
    encoder.set_progressive(options.jpeg_progressive);
    encoder.set_optimized_huffman_tables(true);
    let result = if options.jpeg_grey {
        encoder.encode(&grey_bytes(image), w, h, jpeg_encoder::ColorType::Luma)
    } else {
        encoder.encode(image.bytes(), w, h, jpeg_encoder::ColorType::Rgba)
    };
    result.map_err(|e| e.to_string())?;
    Ok(out)
}

fn encode_webp(image: &Image, alpha: bool, options: &ExportOptions) -> Result<Vec<u8>, String> {
    if image.width() > 16383 || image.height() > 16383 {
        return Err("WebP images are limited to 16383 pixels per side.".into());
    }
    #[cfg(not(target_arch = "wasm32"))]
    if !options.webp_lossless {
        return webp::Encoder::from_rgba(image.bytes(), image.width(), image.height())
            .encode_simple(false, options.webp_quality.min(100) as f32)
            .map(|bytes| bytes.to_vec())
            .map_err(|e| format!("The image could not be encoded: {e:?}"));
    }
    let mut out = Vec::new();
    let mut encoder = image_webp::WebPEncoder::new(&mut out);
    let mut params = image_webp::EncoderParams::default();
    params.use_lossy = !options.webp_lossless;
    params.lossy_quality = options.webp_quality.min(100);
    encoder.set_params(params);
    let rgb;
    let (data, color) = if alpha {
        (image.bytes(), image_webp::ColorType::Rgba8)
    } else {
        rgb = rgb_bytes(image);
        (&rgb[..], image_webp::ColorType::Rgb8)
    };
    encoder.encode(data, image.width(), image.height(), color).map_err(|e| e.to_string())?;
    Ok(out)
}

fn encode_heif(
    image: &Image,
    codec: heifer::EncodeCodec,
    options: &HeifOptions,
) -> Result<Vec<u8>, String> {
    use heifer::{EncodeFormat, EncodeSpeed};
    let format = match options.subsampling {
        _ if options.lossless => EncodeFormat::Lossless,
        Subsampling::None => EncodeFormat::Ycbcr444,
        Subsampling::Horizontal => EncodeFormat::Ycbcr422,
        Subsampling::Both => EncodeFormat::Ycbcr420,
    };
    let speed = match options.effort {
        Effort::Fast => EncodeSpeed::Fastest,
        Effort::Balanced => EncodeSpeed::Medium,
    };
    let settings = heifer::EncodeOptions::new()
        .with_codec(codec)
        .with_format(format)
        .with_speed(speed)
        .with_quality(options.quality.min(100));
    heifer::encode_rgba8(image.width(), image.height(), image.bytes(), &settings)
        .map_err(|e| e.to_string())
}

fn encode_bmp(image: &Image, options: &ExportOptions) -> Result<Vec<u8>, String> {
    let (w, h) = (image.width(), image.height());
    let mut out = Vec::new();
    let mut encoder = image::codecs::bmp::BmpEncoder::new(&mut out);
    let result = match options.bmp_depth {
        BmpDepth::Bits24 => encoder.encode(&rgb_bytes(image), w, h, ExtendedColorType::Rgb8),
        BmpDepth::Bits32 => encoder.encode(image.bytes(), w, h, ExtendedColorType::Rgba8),
        BmpDepth::Grey => encoder.encode(&grey_bytes(image), w, h, ExtendedColorType::L8),
        BmpDepth::Palette => {
            let q = quantize(image, options.palette_size, options.dither);
            let palette: Vec<[u8; 3]> = q.palette.iter().map(|p| [p[0], p[1], p[2]]).collect();
            encoder.encode_with_palette(&q.indices, w, h, ExtendedColorType::L8, Some(&palette))
        }
    };
    result.map_err(|e| e.to_string())?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Smooth colours with an odd size, a soft hole and a hard edge.
    fn sample(alpha: bool) -> Image {
        let mut img = Image::new(67, 45, [0; 4]);
        for y in 0..45i32 {
            for x in 0..67i32 {
                let d = (((x - 30).pow(2) + (y - 20).pow(2)) as f32).sqrt();
                let a = if alpha { ((d - 5.0) * 25.0).clamp(0.0, 255.0) as u8 } else { 255 };
                img.set(x, y, [(x * 3) as u8, (y * 5) as u8, if x > 50 { 220 } else { 40 }, a]);
            }
        }
        img
    }

    fn round_trip(img: &Image, o: &ExportOptions) -> Image {
        let bytes = encode(img, o).unwrap_or_else(|e| panic!("{o:?}: {e}"));
        let (back, format) = decode(&bytes).unwrap_or_else(|e| panic!("{o:?}: {e}"));
        assert_eq!(format, o.format);
        assert_eq!((back.width(), back.height()), (img.width(), img.height()));
        back
    }

    /// Mean difference per channel, ignoring the colour of invisible pixels.
    fn error(a: &Image, b: &Image) -> f32 {
        let (a, b) = (a.flatten([255; 3]), b.flatten([255; 3]));
        let sum: u32 = a.bytes().iter().zip(b.bytes()).map(|(x, y)| x.abs_diff(*y) as u32).sum();
        sum as f32 / a.bytes().len() as f32
    }

    #[test]
    fn lossless_formats_are_exact() {
        let lossless = HeifOptions { lossless: true, ..Default::default() };
        for (format, alpha) in [
            (Format::Png, true),
            (Format::WebP, true),
            (Format::Heif, true),
            (Format::Heif, false),
            (Format::Avif, true),
            (Format::Avif, false),
            (Format::Bmp, true),
            (Format::Bmp, false),
        ] {
            for png_compression in
                [PngCompression::Fast, PngCompression::Balanced, PngCompression::High]
            {
                let o = ExportOptions {
                    format,
                    png_compression,
                    webp_lossless: true,
                    heif: lossless,
                    avif: lossless,
                    bmp_depth: if alpha { BmpDepth::Bits32 } else { BmpDepth::Bits24 },
                    ..Default::default()
                };
                let img = sample(alpha);
                assert_eq!(round_trip(&img, &o), img, "{o:?}");
            }
        }
    }

    #[test]
    fn jpeg_options_work_and_quality_matters() {
        let img = sample(false);
        for jpeg_subsampling in [Subsampling::None, Subsampling::Horizontal, Subsampling::Both] {
            for jpeg_progressive in [false, true] {
                let o = ExportOptions {
                    format: Format::Jpeg,
                    jpeg_quality: 95,
                    jpeg_subsampling,
                    jpeg_progressive,
                    ..Default::default()
                };
                let e = error(&round_trip(&img, &o), &img);
                assert!(e < 6.0, "{o:?}: {e}");
            }
        }
        let size = |jpeg_quality| {
            encode(
                &img,
                &ExportOptions { format: Format::Jpeg, jpeg_quality, ..Default::default() },
            )
            .unwrap()
            .len()
        };
        assert!(size(20) < size(60) && size(60) < size(95));
        let grey = round_trip(
            &img,
            &ExportOptions { format: Format::Jpeg, jpeg_grey: true, ..Default::default() },
        );
        assert!(grey.pixels().iter().all(|p| p[0] == p[1] && p[1] == p[2]));
    }

    #[test]
    fn lossy_webp_keeps_alpha_and_quality_matters() {
        let img = sample(true);
        let o = |webp_quality| ExportOptions {
            format: Format::WebP,
            webp_quality,
            ..Default::default()
        };
        let back = round_trip(&img, &o(95));
        assert!(back.pixels().iter().zip(img.pixels()).all(|(a, b)| a[3] == b[3]));
        let e = error(&back, &img);
        assert!(e < 3.0, "{e}");
        assert!(encode(&img, &o(20)).unwrap().len() < encode(&img, &o(95)).unwrap().len());
    }

    #[test]
    fn heif_and_avif_options_work() {
        for format in [Format::Heif, Format::Avif] {
            let o =
                |h: HeifOptions| ExportOptions { format, heif: h, avif: h, ..Default::default() };
            for subsampling in [Subsampling::None, Subsampling::Horizontal, Subsampling::Both] {
                for effort in [Effort::Fast, Effort::Balanced] {
                    for alpha in [false, true] {
                        let img = sample(alpha);
                        let h = HeifOptions { quality: 95, subsampling, effort, lossless: false };
                        let back = round_trip(&img, &o(h));
                        assert_eq!(back.has_transparency(), alpha);
                        let e = error(&back, &img);
                        assert!(e < 6.0, "{format:?} {h:?} {alpha}: {e}");
                    }
                }
            }
            let size = |quality| {
                let h = HeifOptions { quality, ..Default::default() };
                encode(&sample(false), &o(h)).unwrap().len()
            };
            assert!(size(10) < size(60) && size(60) < size(100), "{format:?}");
            for (w, h) in [(1, 1), (1, 9), (17, 2), (130, 3)] {
                let img = Image::new(w, h, [200, 100, 50, 255]);
                assert!(error(&round_trip(&img, &o(HeifOptions::default())), &img) < 4.0);
            }
        }
    }

    #[test]
    fn palettes_of_every_depth() {
        for alpha in [false, true] {
            for palette_size in [2, 4, 16, 256] {
                let o = ExportOptions {
                    png_colors: PngColors::Palette,
                    palette_size,
                    ..Default::default()
                };
                let back = round_trip(&sample(alpha), &o);
                let colors: std::collections::HashSet<_> = back.pixels().iter().collect();
                assert!(colors.len() <= palette_size);
                assert_eq!(back.has_transparency(), alpha);
                if palette_size == 256 {
                    let e = error(&back, &sample(alpha));
                    assert!(e < 6.0, "{e}");
                }
            }
        }
        let o = ExportOptions {
            format: Format::Bmp,
            bmp_depth: BmpDepth::Palette,
            ..Default::default()
        };
        assert!(error(&round_trip(&sample(false), &o), &sample(false)) < 6.0);
    }

    #[test]
    fn grey_variants() {
        for (format, alpha) in [(Format::Png, false), (Format::Png, true), (Format::Bmp, false)] {
            let o = ExportOptions {
                format,
                png_colors: PngColors::Grey,
                bmp_depth: BmpDepth::Grey,
                ..Default::default()
            };
            let back = round_trip(&sample(alpha), &o);
            assert!(back.pixels().iter().all(|p| p[0] == p[1] && p[1] == p[2]));
            assert_eq!(back.has_transparency(), alpha);
        }
    }

    #[test]
    fn matte_replaces_transparency() {
        let img = Image::new(16, 16, [0, 0, 0, 0]);
        for format in Format::ALL {
            let o = ExportOptions {
                format,
                transparency: false,
                matte: [250, 10, 10],
                webp_lossless: true,
                ..Default::default()
            };
            let p = round_trip(&img, &o).pixels()[100];
            assert!(p[0] > 240 && p[1] < 20 && p[3] == 255, "{format:?} {p:?}");
        }
    }

    #[test]
    fn bad_files_are_reported() {
        assert!(decode(b"hello").is_err());
        assert!(decode(b"").is_err());
        let png = encode(&sample(true), &ExportOptions::default()).unwrap();
        assert!(decode(&png[..png.len() / 2]).is_err());
        assert!(decode(b"\0\0\0\x18ftyp").is_err());
        assert!(decode(b"\xff\xff\xff\xffftypheicxx").is_err());
        for format in [Format::Heif, Format::Avif] {
            let file = encode(&sample(true), &ExportOptions { format, ..Default::default() });
            let file = file.unwrap();
            for length in (0..file.len()).step_by(37) {
                assert!(decode(&file[..length]).is_err(), "{format:?} {length}");
            }
        }
    }
}
