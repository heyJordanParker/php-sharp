//! The images of `Sharp.Media.Image`, through the functions its compiled code calls.

#![expect(clippy::big_endian_bytes, clippy::little_endian_bytes, reason = "each format says which byte comes first")]
#![expect(clippy::host_endian_bytes, reason = "a raster holds a sample of 16 bits as the machine does")]
#![expect(clippy::unwrap_used, clippy::expect_used, reason = "a test stops where an image is refused or read wrongly")]
#![expect(clippy::panic_in_result_fn, reason = "a list of another length is a fault of the function, and no refusal")]

use std::mem::ManuallyDrop;

use sharp_runtime::image::sharp_image_blurhash;
use sharp_runtime::image::sharp_image_crop;
use sharp_runtime::image::sharp_image_decode;
use sharp_runtime::image::sharp_image_encode;
use sharp_runtime::image::sharp_image_from_blurhash;
use sharp_runtime::image::sharp_image_height;
use sharp_runtime::image::sharp_image_resize;
use sharp_runtime::image::sharp_image_rotate;
use sharp_runtime::image::sharp_image_width;
use sharp_runtime::memory::memory_get_peak_usage;
use sharp_runtime::memory::memory_get_usage;
use sharp_runtime::memory::memory_reset_peak_usage;
use sharp_runtime::value::Text;

/// Where a raster's pixels start.
const HEADER: usize = 16;

/// The color types of a raster, by the place their name has: how many samples a pixel has, and how many bytes each.
const LAYOUTS: [(usize, usize); 8] = [(1, 1), (2, 1), (3, 1), (4, 1), (1, 2), (2, 2), (3, 2), (4, 2)];

const L8: u8 = 0;
const RGB8: u8 = 2;
const RGBA8: u8 = 3;
const RGBA16: u8 = 7;

/// An EXIF block that holds only the orientation `turned`, in the byte order of Intel's processors.
fn exif(turned: u8) -> Vec<u8> {
    let mut exif = b"II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0".to_vec();
    exif.extend([turned, 0, 0, 0, 0, 0, 0, 0]);

    exif
}

fn text(bytes: &[u8]) -> ManuallyDrop<Text> {
    ManuallyDrop::new(Text::of(bytes))
}

/// A raster of the color type `layout` with the samples' bytes `pixels`.
fn raster(layout: u8, width: u32, height: u32, pixels: &[u8]) -> Vec<u8> {
    let mut raster = vec![layout, 0, 0, 0];
    raster.extend(width.to_le_bytes());
    raster.extend(height.to_le_bytes());
    raster.extend([0; 4]);
    raster.extend(pixels);

    raster
}

/// A picture of soft slopes, which a format that loses detail keeps close to, with its transparency from 255 down.
fn slopes(layout: u8, width: u32, height: u32) -> Vec<u8> {
    let (channels, bytes) = LAYOUTS[usize::from(layout)];
    let mut pixels = Vec::new();
    for y in 0..height {
        for x in 0..width {
            let (across, down) = (x * 200 / width, y * 200 / height);
            let color = [across + 20, down + 20, across.midpoint(down) + 20];
            let alpha = 255 - across;
            let samples: &[u32] = match channels {
                1 => &color[..1],
                2 => &[color[0], alpha],
                3 => &color,
                _ => &[color[0], color[1], color[2], alpha],
            };
            for sample in samples {
                let wide = (*sample as u16) * 257;
                pixels.extend(if bytes == 2 { wide.to_ne_bytes().to_vec() } else { vec![*sample as u8] });
            }
        }
    }

    raster(layout, width, height, &pixels)
}

fn encode_with(raster: &[u8], exif: &[u8], profile: &[u8], format: &str, quality: i64) -> Result<Vec<u8>, String> {
    let parts = sharp_image_encode(text(raster), text(exif), text(profile), text(format.as_bytes()), quality);
    match &*parts {
        [file] => Ok(file.to_vec()),
        [_, why] => Err(String::from_utf8_lossy(why).into_owned()),
        _ => panic!("{} parts", parts.len()),
    }
}

fn encode(raster: &[u8], format: &str, quality: i64) -> Vec<u8> {
    encode_with(raster, b"", b"", format, quality).expect("the format holds the image")
}

/// The raster, the EXIF and the profile of a file, or the name of the error and its reason.
fn decode(file: &[u8], most: i64) -> Result<[Vec<u8>; 3], [String; 2]> {
    let parts = sharp_image_decode(text(file), most);
    match &*parts {
        [raster, exif, profile] => Ok([raster.to_vec(), exif.to_vec(), profile.to_vec()]),
        [case, why] => Err([case, why].map(|part| String::from_utf8_lossy(part).into_owned())),
        _ => panic!("{} parts", parts.len()),
    }
}

fn read(file: &[u8]) -> Vec<u8> {
    let [raster, _, _] = decode(file, 1 << 20).expect("the file holds an image");

    raster
}

fn refused(file: &[u8], most: i64) -> String {
    let [case, _] = decode(file, most).expect_err("the file is refused");

    case
}

fn size(raster: &[u8]) -> (i64, i64) {
    (sharp_image_width(text(raster)), sharp_image_height(text(raster)))
}

/// The pixels as red, green, blue and transparency of 8 bits.
fn colors(raster: &[u8]) -> Vec<[i32; 4]> {
    let (channels, bytes) = LAYOUTS[usize::from(raster[0])];
    let samples: Vec<i32> = if bytes == 2 {
        raster[HEADER..].as_chunks::<2>().0.iter().map(|pair| i32::from(u16::from_ne_bytes(*pair)) / 257).collect()
    } else {
        raster[HEADER..].iter().map(|sample| i32::from(*sample)).collect()
    };
    let color = |pixel: &[i32]| match *pixel {
        [light] => [light, light, light, 255],
        [light, alpha] => [light, light, light, alpha],
        [red, green, blue] => [red, green, blue, 255],
        [red, green, blue, alpha] => [red, green, blue, alpha],
        _ => panic!("{} samples", pixel.len()),
    };

    samples.chunks(channels).map(color).collect()
}

/// How far apart two rasters are at most in any sample, where both show something.
fn apart(one: &[u8], other: &[u8]) -> i32 {
    assert_eq!(size(one), size(other), "only images of one size compare");
    let pixels = colors(one).into_iter().zip(colors(other));

    pixels.flat_map(|(one, other)| (0..4).map(move |at| (one[at] - other[at]).abs())).max().unwrap_or(0)
}

#[test]
fn a_format_without_loss_gives_back_each_pixel() {
    for layout in 0..8 {
        let image = slopes(layout, 61, 47);
        assert_eq!(read(&encode(&image, "png", 0)), image, "a PNG of color type {layout}");
        assert!(apart(&read(&encode(&image, "webp", 0)), &image) <= 1, "a WebP of color type {layout}");
    }
}

#[test]
fn a_format_with_loss_gives_back_the_picture_at_its_size() {
    for layout in 0..8 {
        let image = slopes(layout, 61, 47);
        for format in ["webp", "avif"] {
            let read = read(&encode(&image, format, 90));
            assert!(apart(&read, &image) <= 20, "{format} of color type {layout}: {}", apart(&read, &image));
        }
    }
    for layout in [L8, RGB8, 4, 6] {
        let image = slopes(layout, 61, 47);
        let read = read(&encode(&image, "jpeg", 90));
        assert!(apart(&read, &image) <= 8, "JPEG of color type {layout}: {}", apart(&read, &image));
    }
}

#[test]
fn a_lower_quality_takes_fewer_bytes() {
    let image = slopes(RGB8, 200, 150);
    for format in ["jpeg", "webp", "avif"] {
        assert!(encode(&image, format, 20).len() < encode(&image, format, 95).len(), "{format}");
    }
}

#[test]
fn a_jpeg_shows_what_is_transparent_over_white() {
    let pixels = [[255, 0, 0, 0], [255, 0, 0, 255]].map(|pixel| pixel.repeat(128)).concat();
    // Two halves of a 16 by 16 picture, one above the other.
    let read = colors(&read(&encode(&raster(RGBA8, 16, 16, &pixels), "jpeg", 100)));
    assert!(read[0].iter().all(|sample| *sample >= 253), "{:?}", read[0]);
    assert!(read[255][0] >= 250 && read[255][1] <= 5, "{:?}", read[255]);
}

/// The files of other programs: an AVIF of 10 bits with transparency by libavif, one of four tiles by it, a progressive
/// JPEG by libjpeg, a lossy WebP with transparency and an animated one by libwebp, and an interlaced PNG of 16 colors by
/// ffmpeg. Each holds the 24 by 16 picture of `slopes`.
#[test]
fn files_of_other_programs_are_read() {
    let files: [(&str, &[u8], u8, i32); 6] = [
        ("deep.avif", include_bytes!("data/image/deep.avif"), RGBA8, 6),
        ("tiles.avif", include_bytes!("data/image/tiles.avif"), RGB8, 6),
        ("progressive.jpg", include_bytes!("data/image/progressive.jpg"), RGB8, 10),
        ("lossy.webp", include_bytes!("data/image/lossy.webp"), RGBA8, 24),
        ("animated.webp", include_bytes!("data/image/animated.webp"), RGB8, 24),
        ("interlaced.png", include_bytes!("data/image/interlaced.png"), RGB8, 0),
    ];
    for (name, file, layout, most) in files {
        let image = read(file);
        let (width, height) = size(&image);
        let apart = apart(&image, &slopes(layout, width as u32, height as u32));
        assert!(apart <= most, "{name} of {width} by {height}: {apart}");
    }
}

/// The EXIF orientations show a picture of two columns and three rows:
///
/// ```text
/// 1 2
/// 3 4
/// 5 6
/// ```
#[test]
fn a_picture_taken_sideways_is_read_upright() {
    let upright: [(u8, u32, &[u8]); 8] = [
        (1, 2, &[1, 2, 3, 4, 5, 6]),
        (2, 2, &[2, 1, 4, 3, 6, 5]),
        (3, 2, &[6, 5, 4, 3, 2, 1]),
        (4, 2, &[5, 6, 3, 4, 1, 2]),
        (5, 3, &[1, 3, 5, 2, 4, 6]),
        (6, 3, &[5, 3, 1, 6, 4, 2]),
        (7, 3, &[6, 4, 2, 5, 3, 1]),
        (8, 3, &[2, 4, 6, 1, 3, 5]),
    ];
    for (turned, width, pixels) in upright {
        let file = encode_with(&raster(L8, 2, 3, &[1, 2, 3, 4, 5, 6]), &exif(turned), b"", "png", 0).unwrap();
        let [read, kept, _] = decode(&file, 6).unwrap();
        assert_eq!(read, raster(L8, width, 6 / width, pixels), "orientation {turned}");
        assert_eq!(kept, exif(1), "orientation {turned}, which the next reader must not apply again");
    }
}

#[test]
fn a_raster_turns_clockwise() {
    let image = raster(L8, 2, 3, &[1, 2, 3, 4, 5, 6]);
    let turned = |degrees| sharp_image_rotate(text(&image), degrees).to_vec();
    assert_eq!(turned(90), raster(L8, 3, 2, &[5, 3, 1, 6, 4, 2]));
    assert_eq!(turned(180), raster(L8, 2, 3, &[6, 5, 4, 3, 2, 1]));
    assert_eq!(turned(270), raster(L8, 3, 2, &[2, 4, 6, 1, 3, 5]));
    for layout in 0..8 {
        // Larger than the square that is turned at once.
        let image = slopes(layout, 61, 47);
        let quarter = sharp_image_rotate(text(&image), 90);
        assert_eq!(size(&quarter), (47, 61));
        assert_eq!(sharp_image_rotate(text(&quarter), 270).to_vec(), image, "color type {layout}");
    }
}

#[test]
fn a_crop_is_the_pixels_of_its_place() {
    let image = raster(L8, 3, 3, &[1, 2, 3, 4, 5, 6, 7, 8, 9]);
    assert_eq!(sharp_image_crop(text(&image), 1, 1, 2, 2).to_vec(), raster(L8, 2, 2, &[5, 6, 8, 9]));
    assert_eq!(sharp_image_crop(text(&image), 2, 0, 1, 3).to_vec(), raster(L8, 1, 3, &[3, 6, 9]));
    assert_eq!(sharp_image_crop(text(&image), 0, 0, 3, 3).to_vec(), image);
}

#[test]
fn each_filter_scales_to_the_size_asked_for() {
    let filters = ["nearest", "box", "bilinear", "hamming", "catmullRom", "mitchell", "gaussian", "lanczos3"];
    for layout in 0..8 {
        let image = slopes(layout, 61, 47);
        for filter in filters {
            for (width, height) in [(20, 15), (1, 1), (122, 94)] {
                let scaled = sharp_image_resize(text(&image), width, height, text(filter.as_bytes())).unwrap();
                assert_eq!(size(&scaled), (width, height), "{filter} of color type {layout}");
                let middle = colors(&scaled)[(height / 2 * width + width / 2) as usize];
                assert!((95..=145).contains(&middle[0]), "{filter} of color type {layout}: {middle:?}");
            }
        }
    }
    let image = raster(L8, 4, 1, &[0, 100, 200, 250]);
    let nearest = sharp_image_resize(text(&image), 2, 1, text(b"nearest")).unwrap();
    assert_eq!(nearest.to_vec(), raster(L8, 2, 1, &[100, 250]));
    let averaged = sharp_image_resize(text(&image), 2, 1, text(b"box")).unwrap();
    assert_eq!(averaged.to_vec(), raster(L8, 2, 1, &[50, 225]));
}

/// The color of a pixel nobody sees stays out of the ones beside it.
#[test]
fn a_transparent_color_does_not_bleed_when_scaled() {
    let image = raster(RGBA8, 2, 1, &[255, 0, 0, 0, 0, 0, 255, 255]);
    let scaled = sharp_image_resize(text(&image), 1, 1, text(b"box")).unwrap();
    assert_eq!(colors(&scaled), [[0, 0, 255, 128]]);
}

#[test]
fn no_raster_is_larger_than_memory() {
    let image = raster(L8, 1, 1, &[7]);
    for (width, height) in [(i64::from(u32::MAX) + 1, 1), (1, i64::MAX), (u32::MAX.into(), u32::MAX.into())] {
        let rgba = raster(RGBA16, 1, 1, &[0; 8]);
        assert!(sharp_image_resize(text(&rgba), width, height, text(b"box")).is_none(), "{width} by {height}");
    }
    assert!(sharp_image_resize(text(&image), 1, 1, text(b"box")).is_some());
}

#[test]
fn a_file_keeps_its_exif_and_its_profile() {
    let profile = moxcms::ColorProfile::new_display_p3().encode().unwrap();
    for format in ["png", "jpeg", "webp", "avif"] {
        let image = slopes(RGB8, 24, 16);
        let file = encode_with(&image, &exif(1), &profile, format, 90).unwrap();
        let [_, kept, colored] = decode(&file, 1 << 20).unwrap();
        assert_eq!(kept, exif(1), "{format}");
        // An AVIF is written in sRGB instead.
        assert_eq!(colored, if format == "avif" { Vec::new() } else { profile.clone() }, "{format}");
        let [_, none, _] = decode(&encode(&image, format, 90), 1 << 20).unwrap();
        assert!(none.is_empty(), "{format} of an image without EXIF");
        assert!(!encode(&image, format, 90).windows(4).any(|part| part == b"II*\0"), "{format}");
    }
}

#[test]
fn an_avif_shows_a_wide_color_as_srgb_does() {
    let profile = moxcms::ColorProfile::new_display_p3().encode().unwrap();
    // A green of Display P3 that sRGB holds with less red and more green.
    let image = raster(RGB8, 16, 16, &[120, 180, 90].repeat(256));
    let file = encode_with(&image, b"", &profile, "avif", 95).unwrap();
    let [red, green, blue, _] = colors(&read(&file))[100];
    assert!(
        (98..=106).contains(&red) && (178..=186).contains(&green) && (74..=82).contains(&blue),
        "{red} {green} {blue}"
    );
}

#[test]
fn a_gray_image_takes_no_profile_of_colors() {
    let profile = moxcms::ColorProfile::new_srgb().encode().unwrap();
    for format in ["png", "jpeg", "webp"] {
        let file = encode_with(&slopes(L8, 24, 16), b"", &profile, format, 90).unwrap();
        let [_, _, kept] = decode(&file, 1 << 20).unwrap();
        assert!(kept.is_empty(), "{format}");
    }
}

/// The first 33 bytes of a PNG, which say its size.
fn png_header(width: u32, height: u32) -> Vec<u8> {
    let mut header = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
    header.extend(width.to_be_bytes());
    header.extend(height.to_be_bytes());
    header.extend([8, 2, 0, 0, 0]);
    let sum = crc32fast::hash(&header[12..]);
    header.extend(sum.to_be_bytes());

    header
}

/// Writes `value` `skip` bytes after the first `mark` of the file.
fn patch(file: &mut [u8], mark: &[u8], skip: usize, value: &[u8]) {
    let at =
        file.windows(mark.len()).position(|part| part == mark).expect("the file holds the mark") + mark.len() + skip;
    file[at..at + value.len()].copy_from_slice(value);
}

#[test]
fn a_file_that_states_more_pixels_than_asked_for_takes_no_memory() {
    let image = slopes(RGB8, 64, 48);
    // Far more than the tests beside this one take meanwhile.
    let large = 60_000u16;
    let side = large.to_be_bytes();
    let last = (large - 1).to_le_bytes();
    let png = png_header(large.into(), large.into());
    let mut jpeg = encode(&image, "jpeg", 80);
    patch(&mut jpeg, b"\xff\xc0", 3, &[side, side].concat());
    let mut webp = encode_with(&image, &exif(1), b"", "webp", 80).unwrap();
    patch(&mut webp, b"VP8X", 8, &[last[0], last[1], 0, last[0], last[1], 0]);
    let mut avif = encode(&image, "avif", 80);
    patch(&mut avif, b"ispe", 4, &[0, 0, side[0], side[1], 0, 0, side[0], side[1]]);

    memory_reset_peak_usage();
    let before = memory_get_usage();
    for (name, file) in [("PNG", png), ("JPEG", jpeg), ("WebP", webp), ("AVIF", avif)] {
        assert_eq!(refused(&file, 1_000_000), "ExceedsMaxPixels", "{name}");
    }
    let taken = memory_get_peak_usage() - before;
    assert!(taken < i64::from(large) * i64::from(large), "{taken} bytes, where the pixels take three times as many");
}

/// The size of the whole image is small, and that of a picture inside it is not.
#[test]
fn a_picture_inside_a_file_is_held_to_as_many_pixels() {
    let image = slopes(RGB8, 64, 48);
    let mut webp = encode_with(&image, &exif(1), b"", "webp", 80).unwrap();
    patch(&mut webp, b"VP8X", 8, &[0; 6]);
    assert_eq!(refused(&webp, 64), "ExceedsMaxPixels");
    let mut animated = include_bytes!("data/image/animated.webp").to_vec();
    patch(&mut animated, b"VP8 ", 10, &[255, 63, 255, 63]);
    assert_eq!(refused(&animated, 1 << 20), "ExceedsMaxPixels");
    let mut avif = encode(&image, "avif", 80);
    patch(&mut avif, b"ispe", 4, &[0, 0, 0, 8, 0, 0, 0, 8]);
    assert_eq!(refused(&avif, 64), "ExceedsMaxPixels");
}

#[test]
fn the_most_pixels_are_taken_and_one_more_is_not() {
    for format in ["png", "jpeg", "webp", "avif"] {
        let file = encode(&slopes(RGB8, 24, 16), format, 80);
        assert!(decode(&file, 24 * 16).is_ok(), "{format}");
        for most in [24 * 16 - 1, 0, -1, i64::MIN] {
            assert_eq!(refused(&file, most), "ExceedsMaxPixels", "{format} with {most}");
        }
        assert!(decode(&file, i64::MAX).is_ok(), "{format}");
    }
}

#[test]
fn a_small_image_keeps_a_profile_larger_than_its_pixels() {
    let profile = moxcms::ColorProfile::new_display_p3().encode().unwrap();
    let file = encode_with(&raster(RGB8, 1, 1, &[1, 2, 3]), b"", &profile, "png", 0).unwrap();
    assert_eq!(decode(&file, 1).unwrap()[2], profile);
}

#[test]
fn bytes_that_are_no_image_are_refused() {
    for bytes in [b"".as_slice(), b"GIF89a", b"hello", b"RIFF\0\0\0\0WAVE", b"\0\0\0\x14ftypheic\0\0\0\0heic"] {
        assert_eq!(refused(bytes, 1 << 20), "UnsupportedFormat", "{bytes:?}");
    }
}

#[test]
fn a_file_cut_short_is_refused() {
    for (format, quality) in [("png", 0), ("webp", 0), ("webp", 80), ("avif", 80)] {
        let file = encode_with(&slopes(RGBA8, 24, 16), &exif(1), b"", format, quality).unwrap();
        for length in 32..file.len() - 40 {
            let [case, why] = decode(&file[..length], 1 << 20).expect_err("the file is refused");
            assert!(case == "Malformed" && !why.is_empty(), "{format} at {length} of {}: {case} {why}", file.len());
        }
    }
    // A JPEG shows what it holds of its picture, as every reader of one does.
    let file = encode(&slopes(RGB8, 24, 16), "jpeg", 80);
    for length in 3..file.len() {
        if let Ok([image, _, _]) = decode(&file[..length], 1 << 20) {
            assert_eq!(size(&image), (24, 16));
        }
    }
}

#[test]
fn a_format_says_what_it_cannot_hold() {
    let wide = |width: u32| raster(L8, width, 1, &vec![0; width as usize]);
    let refused = |width, format| encode_with(&wide(width), b"", b"", format, 80).unwrap_err();
    assert_eq!(refused(0x4000, "webp"), "WebP holds at most 16383 pixels a side, and the image is 16384 by 1",);
    assert_eq!(size(&read(&encode(&wide(16_383), "webp", 80))), (16_383, 1));
    assert_eq!(refused(0x1_0000, "jpeg"), "JPEG holds at most 65535 pixels a side, and the image is 65536 by 1",);
    assert_eq!(size(&read(&encode(&wide(0x1_0000), "png", 0))), (0x1_0000, 1));
    let long = vec![0; 0xFFF8];
    assert_eq!(
        encode_with(&wide(1), &long, b"", "jpeg", 80).unwrap_err(),
        "JPEG holds at most 65527 bytes of EXIF, and the image has 65528",
    );
    encode_with(&wide(1), &long[1..], b"", "jpeg", 80).unwrap();
}

/// The value of BlurHash's digits.
fn base83(digits: &[u8]) -> i32 {
    const DIGITS: &[u8] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz#$%*+,-.:;=?@[]^_{|}~";
    let value = |digit: &u8| DIGITS.iter().position(|known| known == digit).expect("a digit of BlurHash") as i32;

    digits.iter().fold(0, |sum, digit| sum * 83 + value(digit))
}

/// Each hash is the one the C of its authors, woltapp/blurhash, gives of the same picture. The four digits of the
/// average color may be a level of 255 above theirs, as kornrunner/blurhash's are: both round it up once more.
#[test]
fn a_blurhash_is_the_one_its_authors_give() {
    let pixels = (0..24u32).flat_map(|y| (0..32u32).flat_map(move |x| [x * 8, y * 10, x * y % 256]));
    let image = raster(RGB8, 32, 24, &pixels.map(|sample| sample as u8).collect::<Vec<_>>());
    for (across, down, expected) in [
        (4, 3, b"LxH27h2lwtX3mAWUjwfAgFfmfTfi".as_slice()),
        (1, 1, b"00H27h"),
        (3, 5, b"cxH27h2lwtmAWUjwgFfmfTn$Wsjse-fTfN"),
        (9, 1, b"8xH27h2lwtX3a^ofWroeWn"),
        (1, 9, b"=oH27hqKgEs8e-s:est5eo"),
    ] {
        let hash = sharp_image_blurhash(text(&image), across, down).unwrap();
        let parts = |hash: &[u8]| {
            let (counts, rest) = hash.split_at(2);
            let (average, details) = rest.split_at(4);

            ([counts, details].concat(), base83(average))
        };
        let ((rest, average), (their_rest, theirs)) = (parts(&hash), parts(expected));
        assert_eq!(rest, their_rest, "{across} by {down}");
        for level in [16, 8, 0].map(|at| ((average >> at) & 255) - ((theirs >> at) & 255)) {
            assert!((0..=1).contains(&level), "{across} by {down}: {average:x} where theirs is {theirs:x}");
        }
    }
}

#[test]
fn a_blurhash_paints_what_its_authors_do() {
    let painted: [(&str, i64, i64, &[[i32; 3]]); 3] = [
        (
            "LEHV6nWB2yk8pyo0adR*.7kCMdnj",
            4,
            3,
            &[
                [135, 164, 177],
                [161, 173, 177],
                [181, 180, 171],
                [160, 172, 174],
                [124, 154, 169],
                [148, 148, 154],
                [164, 145, 134],
                [146, 152, 155],
                [124, 144, 154],
                [144, 134, 132],
                [163, 130, 104],
                [148, 140, 134],
            ],
        ),
        (
            "LNAdAqj[00aymkj[TKay9}ay-Sj[",
            3,
            2,
            &[[0, 0, 0], [77, 70, 83], [75, 66, 80], [0, 0, 0], [149, 131, 119], [147, 128, 116]],
        ),
        ("00OZZy", 2, 1, &[[213, 30, 120], [213, 30, 120]]),
    ];
    for (hash, width, height, expected) in painted {
        let parts = sharp_image_from_blurhash(text(hash.as_bytes()), width, height);
        assert_eq!(parts.len(), 3, "{hash}");
        assert_eq!(size(&parts[0]), (width, height));
        for (read, [red, green, blue]) in colors(&parts[0]).iter().zip(expected) {
            let near = [(read[0], red), (read[1], green), (read[2], blue)].iter().all(|(a, b)| (*a - **b).abs() <= 1);
            assert!(near, "{hash}: {read:?} where its authors paint {red} {green} {blue}");
        }
    }
}

#[test]
fn a_text_that_is_no_blurhash_is_refused() {
    for hash in [b"".as_slice(), b"LEHV6", b"LEHV6nWB2yk8", "LEHV6nWB2yk8pyo0adR*.7kCMdn\u{e9}".as_bytes(), b"\xff\xfe"]
    {
        let parts = sharp_image_from_blurhash(text(hash), 4, 3);
        assert_eq!(parts.len(), 2, "{hash:?}");
        assert!(&*parts[0] == b"Malformed" && !parts[1].is_empty(), "{hash:?}");
    }
    assert_eq!(sharp_image_from_blurhash(text(b"00OZZy"), 1 << 20, 1 << 20).len(), 2);
}
