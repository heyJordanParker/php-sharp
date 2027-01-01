//! The images of the standard library's `Sharp.Media.Image`.
//!
//! The crate `image` reads and writes them, with heifer's reader for AVIF and its writer for WebP, fast_image_resize
//! scales them, and blurhash writes and reads their placeholders.
//!
//! Compiled code holds an image as one text, a raster: a header of [`HEADER`] bytes, then its pixels, each row after the
//! one before it. No raster changes once it is made, so every holder of one shares it.

#![expect(
    clippy::big_endian_bytes,
    clippy::little_endian_bytes,
    clippy::host_endian_bytes,
    reason = "each format says which byte of a size comes first, and a sample of 16 bits is the machine's own"
)]

use std::borrow::Cow;
use std::error::Error;
use std::io::Cursor;
use std::mem::ManuallyDrop;

use fast_image_resize::FilterType;
use fast_image_resize::PixelType;
use fast_image_resize::ResizeAlg;
use fast_image_resize::ResizeOptions;
use fast_image_resize::Resizer;
use fast_image_resize::images;
use heifer::image_crate::HeifDecoder;
use heifer_webp_enc::Config as WebPConfig;
use heifer_webp_enc::SpeedPreset;
use image::ColorType;
use image::ImageDecoder;
use image::ImageEncoder;
use image::ImageError;
use image::Limits;
use image::codecs::avif::AvifEncoder;
use image::codecs::jpeg::JpegDecoder;
use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::CompressionType;
use image::codecs::png::PngDecoder;
use image::codecs::png::PngEncoder;
use image::codecs::webp::WebPDecoder;
use image::metadata::Orientation;
use moxcms::ColorProfile;
use moxcms::DataColorSpace;
use moxcms::Layout;
use moxcms::TransformOptions;

use crate::value::List;
use crate::value::Text;

type Taken = ManuallyDrop<Text>;

/// The bytes of a raster before its pixels: the place of its color type in [`COLORS`], and its width and height from
/// bytes 4 and 8 on. As many as keep the samples of 16 bits at a multiple of their size.
const HEADER: usize = 16;

/// The color types a raster has, each with the one fast_image_resize reads it as.
const COLORS: [(ColorType, PixelType); 8] = [
    (ColorType::L8, PixelType::U8),
    (ColorType::La8, PixelType::U8x2),
    (ColorType::Rgb8, PixelType::U8x3),
    (ColorType::Rgba8, PixelType::U8x4),
    (ColorType::L16, PixelType::U16),
    (ColorType::La16, PixelType::U16x2),
    (ColorType::Rgb16, PixelType::U16x3),
    (ColorType::Rgba16, PixelType::U16x4),
];

/// The most EXIF a JPEG holds, in one segment after its name.
const JPEG_EXIF: usize = 0xFFFF - 2 - 6;

/// The most bytes of an ICC profile a JPEG holds, in 255 segments of them, and so the most a PNG's is unpacked to.
const PROFILE: u64 = 255 * 65_519;

/// Why bytes give no image, a case of `ImageError`.
enum Problem {
    ExceedsMaxPixels,
    UnsupportedFormat,
    Malformed(String),
}

impl From<ImageError> for Problem {
    fn from(error: ImageError) -> Self {
        let limit = |error: &(dyn Error + 'static)| {
            matches!(error.downcast_ref::<heifer::Error>(), Some(heifer::Error::LimitExceeded(_)))
        };
        match error {
            ImageError::Unsupported(_) => Self::UnsupportedFormat,
            ImageError::Decoding(error) if error.source().is_some_and(limit) => Self::ExceedsMaxPixels,
            error => Self::Malformed(error.to_string()),
        }
    }
}

/// What a file holds: its image, upright, its EXIF and its ICC profile, each empty when it has none.
struct Decoded {
    raster: Raster,
    exif: Vec<u8>,
    profile: Vec<u8>,
}

/// `Internal.imageDecode`: the raster, the EXIF and the ICC profile of the file `bytes` holds, or the name of a case of
/// `ImageError` and its reason.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_image_decode(bytes: Taken, most: i64) -> List<Text> {
    let parts = match decode(&bytes, u64::try_from(most).unwrap_or(0)) {
        Ok(decoded) => vec![decoded.raster.bytes, decoded.exif, decoded.profile],
        Err(problem) => refusal(problem),
    };

    List::new(parts.into_iter().map(Text::new).collect())
}

/// `Internal.imageFromBlurhash`: the raster the BlurHash `hash` paints in `width` by `height` pixels, or what
/// [`sharp_image_decode`] gives of a file it can't read.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_image_from_blurhash(hash: Taken, width: i64, height: i64) -> List<Text> {
    let parts = match from_blurhash(&hash, width, height) {
        Ok(raster) => vec![raster.bytes, Vec::new(), Vec::new()],
        Err(problem) => refusal(problem),
    };

    List::new(parts.into_iter().map(Text::new).collect())
}

/// `Internal.imageWidth`.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_image_width(raster: Taken) -> i64 {
    View::of(&raster).width.into()
}

/// `Internal.imageHeight`.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_image_height(raster: Taken) -> i64 {
    View::of(&raster).height.into()
}

/// `Internal.imageResize`: the raster scaled to `width` by `height` pixels with the filter of that name, or null when no
/// image is as large.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_image_resize(raster: Taken, width: i64, height: i64, filter: Taken) -> Option<Text> {
    let view = View::of(&raster);
    let (width, height) = (u32::try_from(width).ok()?, u32::try_from(height).ok()?);
    if (width, height) == (view.width, view.height) {
        return Some(Text::clone(&raster));
    }

    view.resized(width, height, &filter).map(|raster| Text::new(raster.bytes))
}

/// `Internal.imageCrop`: the `width` by `height` pixels from `x` and `y` on, which the raster holds.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_image_crop(raster: Taken, x: i64, y: i64, width: i64, height: i64) -> Text {
    Text::new(View::of(&raster).cropped(x as u32, y as u32, width as u32, height as u32).bytes)
}

/// `Internal.imageRotate`: the raster turned clockwise by 90, 180 or 270 degrees.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_image_rotate(raster: Taken, degrees: i64) -> Text {
    let orientation = match degrees {
        90 => Orientation::Rotate90,
        180 => Orientation::Rotate180,
        _ => Orientation::Rotate270,
    };

    Text::new(View::of(&raster).oriented(orientation).bytes)
}

/// `Internal.imageEncode`: the file of the format `format` names, or an empty text and why it can't hold the image.
///
/// `quality` is from 1 to 100, or 0 for the format's own, and the file holds the EXIF and the ICC profile.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_image_encode(
    raster: Taken,
    exif: Taken,
    profile: Taken,
    format: Taken,
    quality: i64,
) -> List<Text> {
    let encoded = View::of(&raster).encoded(&format, quality as u8, &exif, &profile);

    List::new(match encoded {
        Ok(file) => vec![Text::new(file)],
        Err(why) => vec![Text::of(b""), Text::new(why.into_bytes())],
    })
}

/// `Internal.imageBlurhash`: the BlurHash of the raster, of 1 to 9 components each way, or null when the image is too
/// large for one.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_image_blurhash(raster: Taken, across: i64, down: i64) -> Option<Text> {
    let view = View::of(&raster);
    // blurhash counts the bytes of four to a pixel in 32 bits.
    u32::try_from(u64::from(view.width) * u64::from(view.height) * 4).ok()?;

    blurhash::encode(across as u32, down as u32, view.width, view.height, &view.colored(true))
        .ok()
        .map(|hash| Text::new(hash.into_bytes()))
}

fn refusal(problem: Problem) -> Vec<Vec<u8>> {
    let (case, why) = match problem {
        Problem::ExceedsMaxPixels => ("ExceedsMaxPixels", String::new()),
        Problem::UnsupportedFormat => ("UnsupportedFormat", String::new()),
        Problem::Malformed(why) => ("Malformed", why),
    };

    vec![case.into(), why.into_bytes()]
}

/// Whether the size a file states is one the caller takes, which each reader asks before it takes memory for a pixel.
fn within(width: u32, height: u32, most: u64) -> Result<(), Problem> {
    if width == 0 || height == 0 {
        return Err(Problem::Malformed("the image has no pixels".to_owned()));
    }

    if u64::from(width) * u64::from(height) > most { Err(Problem::ExceedsMaxPixels) } else { Ok(()) }
}

fn decode(bytes: &[u8], most: u64) -> Result<Decoded, Problem> {
    if let Some(rest) = bytes.strip_prefix(b"\x89PNG\r\n\x1a\n") {
        // The size stands in the first chunk, before any the reader unpacks.
        if let Some(&[_, _, _, _, b'I', b'H', b'D', b'R', a, b, c, d, e, f, g, h]) = rest.first_chunk::<16>() {
            within(u32::from_be_bytes([a, b, c, d]), u32::from_be_bytes([e, f, g, h]), most)?;
        }
        // The reader unpacks the profile, which a few bytes can make as large as they like.
        let mut limits = Limits::no_limits();
        limits.max_alloc = Some(PROFILE.max(bytes.len() as u64));

        return read(PngDecoder::with_limits(Cursor::new(bytes), limits)?, most);
    }
    if bytes.starts_with(b"\xff\xd8\xff") {
        let mut decoder = JpegDecoder::new(Cursor::new(bytes))?;
        let (width, height) = decoder.dimensions();
        within(width, height, most)?;
        // A second frame header that states another size is refused.
        let mut limits = Limits::no_limits();
        (limits.max_image_width, limits.max_image_height) = (Some(width), Some(height));
        decoder.set_limits(limits)?;

        return read(decoder, most);
    }
    if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        frames_within(&bytes[12..], most)?;

        return read(WebPDecoder::new(Cursor::new(bytes))?, most);
    }
    if is_avif(bytes) {
        // The pictures an image is made of are held to as many pixels too, whatever size the file states.
        let options = heifer::Options::new().with_max_pixels(most.max(1));

        return read(HeifDecoder::from_bytes(bytes, &options)?, most);
    }

    Err(Problem::UnsupportedFormat)
}

/// Whether the file's brands name an AVIF image, alone or as the first picture of a sequence.
fn is_avif(bytes: &[u8]) -> bool {
    let Some((&[a, b, c, d, b'f', b't', b'y', b'p'], _)) = bytes.split_first_chunk::<8>() else {
        return false;
    };
    let brands = bytes.get(8..u32::from_be_bytes([a, b, c, d]) as usize).unwrap_or_default();

    brands.as_chunks::<4>().0.iter().any(|brand| brand == b"avif")
}

/// Asks the size of each lossy picture in a WebP's chunks. image-webp takes the memory of one before it compares its
/// size with the image's.
fn frames_within(mut chunks: &[u8], most: u64) -> Result<(), Problem> {
    while let Some((&[a, b, c, d, e, f, g, h], rest)) = chunks.split_first_chunk::<8>() {
        let size = u32::from_le_bytes([e, f, g, h]) as usize;
        let chunk = &rest[..size.min(rest.len())];
        match &[a, b, c, d] {
            b"VP8 " => {
                if let Some(&[w, x, y, z]) = chunk.get(6..10) {
                    let pixels = |low, high| u32::from(u16::from_le_bytes([low, high]) & 0x3fff);
                    within(pixels(w, x), pixels(y, z), most)?;
                }
            }
            // An animation's frame: its place, its size and its time, then chunks of its own.
            b"ANMF" => frames_within(chunk.get(16..).unwrap_or_default(), most)?,
            _ => {}
        }
        chunks = rest.get(size.next_multiple_of(2)..).unwrap_or_default();
    }

    Ok(())
}

/// Reads what `decoder` holds: the image upright, as its EXIF says it was taken, which then says so no more.
fn read(mut decoder: impl ImageDecoder, most: u64) -> Result<Decoded, Problem> {
    let (width, height) = decoder.dimensions();
    within(width, height, most)?;
    let profile = decoder.icc_profile()?.unwrap_or_default();
    let mut exif = decoder.exif_metadata()?.unwrap_or_default();
    let orientation = Orientation::remove_from_exif_chunk(&mut exif).unwrap_or(Orientation::NoTransforms);
    let mut raster = Raster::blank(decoder.color_type(), width, height).ok_or(Problem::ExceedsMaxPixels)?;
    decoder.read_image(raster.pixels_mut())?;

    Ok(Decoded { raster: raster.oriented(orientation), exif, profile })
}

fn from_blurhash(hash: &[u8], width: i64, height: i64) -> Result<Raster, Problem> {
    let malformed = |why: &dyn std::fmt::Display| Problem::Malformed(why.to_string());
    let hash = str::from_utf8(hash).map_err(|error| malformed(&error))?;
    // blurhash counts the bytes of four to a pixel in 32 bits.
    let size = u32::try_from(width).ok().zip(u32::try_from(height).ok());
    let (width, height) = size
        .filter(|(width, height)| (u64::from(*width) * u64::from(*height)) <= u64::from(u32::MAX / 4))
        .ok_or_else(|| malformed(&"a BlurHash paints at most 1,073,741,823 pixels"))?;
    let painted = blurhash::decode(hash, width, height, 1.0).map_err(|error| malformed(&error))?;
    let mut raster = Raster::blank(ColorType::Rgb8, width, height).ok_or(Problem::ExceedsMaxPixels)?;
    for (pixel, painted) in raster.pixels_mut().as_chunks_mut::<3>().0.iter_mut().zip(painted.as_chunks::<4>().0) {
        pixel.copy_from_slice(&painted[..3]);
    }

    Ok(raster)
}

/// A raster being made.
struct Raster {
    bytes: Vec<u8>,
}

impl Raster {
    /// A raster of zeros, or none when no memory has room for it.
    fn blank(color: ColorType, width: u32, height: u32) -> Option<Self> {
        let place = COLORS.iter().position(|(of, _)| *of == color)?;
        let pixels = (width as usize).checked_mul(height as usize)?.checked_mul(color.bytes_per_pixel().into())?;
        let length = pixels.checked_add(HEADER).filter(|length| isize::try_from(*length).is_ok())?;
        let mut bytes = vec![0; length];
        bytes[0] = place as u8;
        bytes[4..8].copy_from_slice(&width.to_le_bytes());
        bytes[8..12].copy_from_slice(&height.to_le_bytes());

        Some(Self { bytes })
    }

    fn pixels_mut(&mut self) -> &mut [u8] {
        &mut self.bytes[HEADER..]
    }

    fn oriented(self, orientation: Orientation) -> Self {
        if orientation == Orientation::NoTransforms { self } else { View::of(&self.bytes).oriented(orientation) }
    }
}

/// A raster read.
struct View<'raster> {
    color: ColorType,
    kind: PixelType,
    width: u32,
    height: u32,
    pixels: &'raster [u8],
}

impl<'raster> View<'raster> {
    /// # Panics
    ///
    /// On bytes that are no raster, which the standard library never gives.
    fn of(raster: &'raster [u8]) -> Self {
        let (&[place, _, _, _, a, b, c, d, e, f, g, h, ..], pixels) =
            raster.split_first_chunk::<HEADER>().unwrap_or((&[u8::MAX; HEADER], &[]));
        let (color, kind) = COLORS[usize::from(place)];
        let (width, height) = (u32::from_le_bytes([a, b, c, d]), u32::from_le_bytes([e, f, g, h]));
        let length = u64::from(width) * u64::from(height) * u64::from(color.bytes_per_pixel());
        assert_eq!(pixels.len() as u64, length, "a raster holds the pixels its header states");

        Self { color, kind, width, height, pixels }
    }

    fn row(&self) -> usize {
        self.width as usize * usize::from(self.color.bytes_per_pixel())
    }

    fn resized(&self, width: u32, height: u32, filter: &[u8]) -> Option<Raster> {
        let algorithm = match filter {
            b"nearest" => ResizeAlg::Nearest,
            b"box" => ResizeAlg::Convolution(FilterType::Box),
            b"bilinear" => ResizeAlg::Convolution(FilterType::Bilinear),
            b"hamming" => ResizeAlg::Convolution(FilterType::Hamming),
            b"catmullRom" => ResizeAlg::Convolution(FilterType::CatmullRom),
            b"mitchell" => ResizeAlg::Convolution(FilterType::Mitchell),
            b"gaussian" => ResizeAlg::Convolution(FilterType::Gaussian),
            _ => ResizeAlg::Convolution(FilterType::Lanczos3),
        };
        let mut raster = Raster::blank(self.color, width, height)?;
        let from = images::ImageRef::new(self.width, self.height, self.pixels, self.kind).ok()?;
        let mut to = images::Image::from_slice_u8(width, height, raster.pixels_mut(), self.kind).ok()?;
        Resizer::new().resize(&from, &mut to, &ResizeOptions::new().resize_alg(algorithm)).ok()?;

        Some(raster)
    }

    fn cropped(&self, x: u32, y: u32, width: u32, height: u32) -> Raster {
        let bytes = usize::from(self.color.bytes_per_pixel());
        let (start, length) = (x as usize * bytes, width as usize * bytes);
        let mut raster = self.blank(width, height);
        let rows = self.pixels.chunks_exact(self.row()).skip(y as usize);
        for (written, row) in raster.pixels_mut().chunks_exact_mut(length).zip(rows) {
            written.copy_from_slice(&row[start..start + length]);
        }

        raster
    }

    /// A raster of its color and of no more pixels than its own, which memory therefore has room for.
    fn blank(&self, width: u32, height: u32) -> Raster {
        Raster::blank(self.color, width, height).unwrap_or_else(|| unreachable!("a raster fits in memory"))
    }

    fn oriented(&self, orientation: Orientation) -> Raster {
        match self.color.bytes_per_pixel() {
            1 => self.turned::<1>(orientation),
            2 => self.turned::<2>(orientation),
            3 => self.turned::<3>(orientation),
            4 => self.turned::<4>(orientation),
            6 => self.turned::<6>(orientation),
            _ => self.turned::<8>(orientation),
        }
    }

    /// Copies each pixel, of `N` bytes, to its place in the image turned and mirrored.
    fn turned<const N: usize>(&self, orientation: Orientation) -> Raster {
        // Whether a row of the result is a column of this one, and whether the result then runs from the last column
        // and the last row of this one.
        let (swapped, from_right, from_bottom) = match orientation {
            Orientation::NoTransforms => (false, false, false),
            Orientation::FlipHorizontal => (false, true, false),
            Orientation::Rotate180 => (false, true, true),
            Orientation::FlipVertical => (false, false, true),
            Orientation::Rotate90FlipH => (true, false, false),
            Orientation::Rotate90 => (true, false, true),
            Orientation::Rotate270FlipH => (true, true, true),
            Orientation::Rotate270 => (true, true, false),
        };
        let (width, height) = (self.width as usize, self.height as usize);
        let mut raster =
            if swapped { self.blank(self.height, self.width) } else { self.blank(self.width, self.height) };
        let pixels = self.pixels.as_chunks::<N>().0;
        let row = if swapped { height } else { width };
        let written = raster.pixels_mut().as_chunks_mut::<N>().0;
        let x = |at: usize| if from_right { width - 1 - at } else { at };
        let y = |at: usize| if from_bottom { height - 1 - at } else { at };
        if !swapped {
            for (at, written) in written.chunks_exact_mut(row).enumerate() {
                let from = &pixels[y(at) * width..][..width];
                written.copy_from_slice(from);
                if from_right {
                    written.reverse();
                }
            }

            return raster;
        }
        // Square by square, so the rows of this image that a square reads stay in the processor's cache.
        for top in (0..width).step_by(SQUARE) {
            for left in (0..height).step_by(SQUARE) {
                for down in top..width.min(top + SQUARE) {
                    let end = height.min(left + SQUARE);
                    for (across, written) in (left..end).zip(&mut written[down * row + left..down * row + end]) {
                        *written = pixels[y(across) * width + x(down)];
                    }
                }
            }
        }

        raster
    }

    /// The pixels in 8 bits a sample.
    fn narrow(&self) -> Cow<'raster, [u8]> {
        if self.color.bytes_per_pixel() == self.color.channel_count() {
            return Cow::Borrowed(self.pixels);
        }
        let narrow = |sample: &[u8; 2]| ((u32::from(u16::from_ne_bytes(*sample)) + 128) / 257) as u8;

        Cow::Owned(self.pixels.as_chunks::<2>().0.iter().map(narrow).collect())
    }

    /// The pixels as red, green and blue in 8 bits each, with the transparency after them when `alpha` asks for it, and
    /// else over white.
    fn colored(&self, alpha: bool) -> Cow<'raster, [u8]> {
        let pixels = self.narrow();
        let channels = usize::from(self.color.channel_count());
        if channels == if alpha { 4 } else { 3 } {
            return pixels;
        }
        let mut colored = Vec::with_capacity(pixels.len() / channels * if alpha { 4 } else { 3 });
        for pixel in pixels.chunks_exact(channels) {
            let (color, opacity) = match *pixel {
                [light] => ([light; 3], u8::MAX),
                [light, opacity] => ([light; 3], opacity),
                [red, green, blue] => ([red, green, blue], u8::MAX),
                [red, green, blue, opacity, ..] => ([red, green, blue], opacity),
                [] => continue,
            };
            if alpha {
                colored.extend_from_slice(&color);
                colored.push(opacity);
            } else {
                colored.extend(color.map(|value| over_white(value, opacity)));
            }
        }

        Cow::Owned(colored)
    }

    fn encoded(&self, format: &[u8], quality: u8, exif: &[u8], profile: &[u8]) -> Result<Vec<u8>, String> {
        let (width, height) = (self.width, self.height);
        let too_large = |name: &str, most: u32| {
            (width > most || height > most)
                .then(|| format!("{name} holds at most {most} pixels a side, and the image is {width} by {height}"))
                .map_or(Ok(()), Err)
        };
        let failed = |error: ImageError| error.to_string();
        let gray = !self.color.has_color();
        // A JPEG of CMYK keeps its profile, which says nothing of the red, green and blue it was read as.
        let space = if gray { b"GRAY" } else { b"RGB " };
        let profile = if profile.get(16..20) == Some(space) { profile } else { &[] };
        let mut file = Vec::new();
        match format {
            b"png" => {
                let filter = image::codecs::png::FilterType::Adaptive;
                let mut encoder = PngEncoder::new_with_quality(&mut file, CompressionType::Default, filter);
                attach(&mut encoder, exif, profile)?;
                encoder.write_image(self.pixels, width, height, self.color.into()).map_err(failed)?;
            }
            b"jpeg" => {
                too_large("JPEG", u16::MAX.into())?;
                if exif.len() > JPEG_EXIF {
                    return Err(format!(
                        "JPEG holds at most {JPEG_EXIF} bytes of EXIF, and the image has {}",
                        exif.len()
                    ));
                }
                let mut encoder = match quality {
                    0 => JpegEncoder::new(&mut file),
                    quality => JpegEncoder::new_with_quality(&mut file, quality),
                };
                attach(&mut encoder, exif, profile)?;
                if self.color == ColorType::L8 || self.color == ColorType::L16 {
                    encoder.write_image(&self.narrow(), width, height, ColorType::L8.into()).map_err(failed)?;
                } else {
                    encoder.write_image(&self.colored(false), width, height, ColorType::Rgb8.into()).map_err(failed)?;
                }
            }
            b"webp" => {
                too_large("WebP", 16_383)?;
                let config = WebPConfig::default()
                    .with_lossless(quality == 0)
                    .with_quality(quality.into())
                    .with_speed(if quality == 0 { SpeedPreset::Fast } else { SpeedPreset::Medium })
                    .with_threads(1)
                    .with_exif((!exif.is_empty()).then_some(exif))
                    // WebP holds every image in color.
                    .with_icc((!gray && !profile.is_empty()).then_some(profile));
                file = heifer_webp_enc::encode(width, height, &self.colored(true), &config)
                    .map_err(|error| error.to_string())?;
            }
            _ => {
                too_large("AVIF", u16::MAX.into())?;
                let alpha = self.color.has_alpha();
                let mut pixels = self.colored(alpha);
                // ravif writes no profile, so the colours become those a reader takes an AVIF without one for.
                if !gray && let Some(converted) = to_srgb(&pixels, alpha, profile) {
                    pixels = Cow::Owned(converted);
                }
                let quality = if quality == 0 { AVIF_QUALITY } else { quality };
                let mut encoder = AvifEncoder::new_with_speed_quality(&mut file, AVIF_SPEED, quality);
                if !exif.is_empty() {
                    encoder.set_exif_metadata(exif.to_vec()).map_err(|error| error.to_string())?;
                }
                let color = if alpha { ColorType::Rgba8 } else { ColorType::Rgb8 };
                encoder.write_image(&pixels, width, height, color.into()).map_err(failed)?;
            }
        }

        Ok(file)
    }
}

/// The side of a square [`View::turned`] copies at once.
const SQUARE: usize = 32;

/// The quality `image` writes an AVIF at when it is asked for none.
const AVIF_QUALITY: u8 = 80;

/// How fast rav1e works, from 1 to 10.
const AVIF_SPEED: u8 = 6;

fn over_white(value: u8, opacity: u8) -> u8 {
    let (value, opacity) = (u32::from(value), u32::from(opacity));

    ((value * opacity + 255 * (255 - opacity) + 127) / 255) as u8
}

fn attach(encoder: &mut impl ImageEncoder, exif: &[u8], profile: &[u8]) -> Result<(), String> {
    if !exif.is_empty() {
        encoder.set_exif_metadata(exif.to_vec()).map_err(|error| error.to_string())?;
    }
    if !profile.is_empty() {
        encoder.set_icc_profile(profile.to_vec()).map_err(|error| error.to_string())?;
    }

    Ok(())
}

/// The pixels in sRGB, or none when the profile is empty or can't be read.
fn to_srgb(pixels: &[u8], alpha: bool, profile: &[u8]) -> Option<Vec<u8>> {
    let profile = ColorProfile::new_from_slice(profile).ok().filter(|read| read.color_space == DataColorSpace::Rgb)?;
    let layout = if alpha { Layout::Rgba } else { Layout::Rgb };
    let transform =
        profile.create_transform_8bit(layout, &ColorProfile::new_srgb(), layout, TransformOptions::default()).ok()?;
    let mut converted = vec![0; pixels.len()];
    transform.transform(pixels, &mut converted).ok()?;

    Some(converted)
}
