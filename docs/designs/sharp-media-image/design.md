# First-party image transforms and BlurHash in Sharp.Media.Image

## Request

> 1 is fine. Do that on boxy & then run a review of everything vs spec
> (Architect, 01-01)

Add first-party `Sharp.Media.Image` backed by pure-Rust `image`, `fast_image_resize`, and `blurhash` in the native runtime (zero ImageMagick/GD external binaries), with explicit caller-supplied `maxPixels` on `Image.decode` to prevent decompression bombs without hardcoded magic limits.

## Related requests

- Remove PHP from PHP#'s compiler so no PHP engine runs a PHP# program.
- No hardcoded budgets or magic limits in PHP# stdlib (caller passes `maxPixels` explicitly).

## Problem

PHP# has no native image decoding, resizing, format conversion, EXIF stripping, or BlurHash generation, forcing apps to shell out to ImageMagick/GD via Composer packages (`spatie/image`, `kornrunner/blurhash`).

## Why

Apps resize avatars/thumbnails, strip EXIF metadata, convert uploads to WebP/AVIF/JPEG/PNG, and generate BlurHash placeholders at native Rust speed with zero external binaries and explicit caller-controlled memory bounds.

## Goal

Provide one fast, safe, immutable image-processing and BlurHash module in `Sharp.Media.Image`.

## Current state

No `Sharp.Media.Image` module exists in stdlib.

## Root cause

Image processing was previously delegated to PHP extensions (GD/Imagick) and Composer packages.

## Solution

Add `Sharp.Media.Image` (copying Rust `image` + `fast_image_resize` + `blurhash`) in `sharp/runtime`:
- `Image.decode(Bytes bytes, int maxPixels) -> Result<Image, ImageError>`: checks image header dimensions BEFORE allocating the pixel buffer and rejects images where `width * height > maxPixels` with `ImageError.ExceedsMaxPixels`. Zero hardcoded limits live in stdlib.
- Immutable fluent transforms (all `uses none`): `resize(int width, int height, ResizeFilter?)`, `fit(int maxWidth, int maxHeight)` (preserves aspect ratio), `crop(int x, int y, int width, int height)`, `rotate(Rotation.Deg90 | Deg180 | Deg270)`, `stripMetadata()`.
- `encode(ImageFormat.WebP | Jpeg | Png | Avif, int? quality) -> Bytes`.
- `blurhash(int xComponents, int yComponents) -> string` and `Image.fromBlurhash(string hash, int width, int height) -> Result<Image, ImageError>`.

## Ways

| Requirement / Capability | CURRENT | Native `Sharp.Media.Image` (`image` + `fast_image_resize` + `blurhash`, picked) | ImageMagick / GD shell-out |
|---|---|---|---|
| Native speed, zero external ImageMagick/GD binaries | no | yes | no |
| WebP, JPEG, PNG, AVIF + BlurHash + EXIF strip | no | yes | partial |
| Explicit caller `maxPixels` bomb protection (no hardcoded limit) | no | yes | no |

## User's perspective

Developers decode uploaded images with an explicit `maxPixels` ceiling, chain immutable transforms, encode to WebP/AVIF/JPEG/PNG, and compute BlurHash strings in pure native code.

## UX

```sharp
const img = Image.decode(upload, maxPixels: 25_000_000).unwrap();
const thumb = img.fit(800, 800).stripMetadata();
const webp = thumb.encode(ImageFormat.WebP, quality: 82);
const hash = thumb.blurhash(4, 3);
```

No `UX.md` changes.

## Architecture

```text
Sharp.Media.Image -> native intrinsics in sharp/runtime -> image + fast_image_resize + blurhash (pure Rust)
```

### Architect's five questions

1. **One Precedent:** Yes. Rust `image` + `fast_image_resize` + `blurhash`.
2. **Module Precedent holds:** Yes. Fits `Sharp.Media` beside `Sharp.Media.Svg`.
3. **First principles:** Decoding validates `(width * height <= maxPixels)` from headers before allocating pixels; transforms and encoding are pure functions (`uses none`).
4. **Architecture support:** Yes. `image`, `fast_image_resize`, and `blurhash` are pure-Rust crates linking cleanly into `sharp/runtime` with zero C/system library installs.
5. **Simple, consistent API:** Immutable `Image` value with `decode(bytes, maxPixels)`, `resize`/`fit`/`crop`/`rotate`/`stripMetadata`, `encode`, and `blurhash`/`fromBlurhash`.

### Breadboard

none

## Sharp.Media.Image, `sharp/composer/library/Sharp/Media/Image`

### Capabilities

```diff
+ # Capabilities
+ - A PHP# developer can decode images with an explicit `maxPixels` bound, apply immutable transforms (`resize`, `fit`, `crop`, `rotate`, `stripMetadata`), encode to WebP/JPEG/PNG/AVIF, and generate/decode BlurHash strings natively.
```

### Precedent

- Rust `image` + `fast_image_resize` + `blurhash`.

### API

```diff
+ - `Image.decode(bytes, maxPixels) -> Result<Image, ImageError>` (`uses none`)
+ - `Image`: `width`, `height`, `resize`, `fit`, `crop`, `rotate`, `stripMetadata`, `encode(format, quality?)`, `blurhash(xComponents, yComponents)`
+ - `Image.fromBlurhash(hash, width, height) -> Result<Image, ImageError>`
+ - `ImageFormat` (`WebP`, `Jpeg`, `Png`, `Avif`), `Rotation`, `ResizeFilter`, `ImageError`
```

### Depends on

`sharp/runtime` (`image`, `fast_image_resize`, `blurhash`).

## Related work

- Decisions: none.
- Designs: none.
- Other projects: none.

## Overlaps

none.

## Verification

1. Round-trip decode/transform/encode tests pass for PNG, JPEG, WebP, and AVIF, verifying exact output dimensions and stripped EXIF metadata.
2. Decompression-bomb test (e.g. a 10,000x10,000 PNG header passed with `maxPixels: 1_000_000`) returns `ImageError.ExceedsMaxPixels` in < 1 ms without allocating the pixel buffer.
3. BlurHash encode/decode tests match reference vectors.

## Done when

Format round-trips, EXIF stripping, decompression-bomb header rejection, and BlurHash tests pass natively in `sharp test`.

## Revisions

- 1: Initial design for Workstream 1 native stdlib build (explicit caller `maxPixels` parameter, zero hardcoded limits).
