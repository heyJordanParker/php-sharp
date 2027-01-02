//! What a page draws on its canvases. Scripts record their calls as numbers, and nothing is drawn until somebody looks.

use std::collections::HashMap;
use std::io::Cursor;
use std::sync::Arc;

use anyrender::{AntiAliasing, Glyph, GlyphPixelSnap, ImageRenderer, PaintScene};
use anyrender_vello_cpu::{VelloCpuImageRenderer, VelloCpuScenePainter};
use blitz_dom::node::ImageData as Picture;
use blitz_dom::{BaseDocument, NodeId};
use kurbo::{Affine, BezPath, Cap, Join, PathEl, Point, Rect, Shape, Stroke};
use parley::layout::PositionedLayoutItem;
use peniko::{BlendMode, Blob, Brush, BrushRef, Color, ColorStop, Compose, Extend, Fill, Gradient, ImageAlphaType, ImageBrush, ImageFormat, ImageQuality, ImageSampler, Mix};

/// The most pixels a canvas can have.
const MOST: u64 = 16_384 * 16_384;
const SIDE: u32 = 32_767;

#[derive(Clone)]
pub struct Canvas {
    pub width: u32,
    pub height: u32,
    /// Its pixels, each color multiplied by its alpha.
    pixels: Arc<Vec<u8>>,
}

#[derive(Default)]
pub struct Canvases {
    all: HashMap<u32, Canvas>,
}

/// What the calls that follow are drawn with.
struct State {
    place: Affine,
    alpha: f32,
    blend: BlendMode,
    quality: ImageQuality,
    shadow: Option<Shadow>,
}

struct Shadow {
    color: Color,
    blur: f64,
    offset: kurbo::Vec2,
}

impl Shadow {
    /// Makes the shadow of what is drawn in these pixels.
    fn cast(&self, pixels: &mut [u8], width: usize) {
        let mut alpha: Vec<f32> = pixels.chunks_exact(4).map(|pixel| f32::from(pixel[3])).collect();
        let height = alpha.len() / width.max(1);
        // Three boxes, one after the other, are as good as the curve.
        let reach = (self.blur / 2.0 * 0.94).round() as usize;
        for _ in 0..if reach > 0 { 3 } else { 0 } {
            smear(&mut alpha, width, 1, height, width, reach);
            smear(&mut alpha, height, width, width, 1, reach);
        }
        let [red, green, blue, most] = self.color.components;
        for (pixel, alpha) in pixels.chunks_exact_mut(4).zip(alpha) {
            let alpha = alpha * most;
            pixel.copy_from_slice(&[(red * alpha).round() as u8, (green * alpha).round() as u8, (blue * alpha).round() as u8, alpha.round() as u8]);
        }
    }
}

/// Gives each value in lines of `count`, which lie `step` apart, the mean of those around it.
fn smear(values: &mut [f32], count: usize, step: usize, lines: usize, apart: usize, reach: usize) {
    let mut line = vec![0.0; count];
    for start in (0..lines).map(|one| one * apart) {
        for (at, one) in line.iter_mut().enumerate() {
            *one = values[start + at * step];
        }
        let mut sum: f32 = line.iter().take(reach).sum();
        for at in 0..count {
            sum += line.get(at + reach).copied().unwrap_or_default();
            values[start + at * step] = sum / (reach * 2 + 1) as f32;
            sum -= if at >= reach { line[at - reach] } else { 0.0 };
        }
    }
}

struct Reader<'a> {
    numbers: &'a [f64],
    at: usize,
}

impl Reader<'_> {
    fn next(&mut self) -> f64 {
        let one = self.numbers.get(self.at).copied().unwrap_or_default();
        self.at += 1;
        one
    }

    fn count(&mut self) -> usize {
        self.next() as usize
    }

    fn point(&mut self) -> Point {
        Point::new(self.next(), self.next())
    }

    fn rect(&mut self) -> Rect {
        let (x, y, width, height) = (self.next(), self.next(), self.next(), self.next());
        Rect::new(x, y, x + width, y + height)
    }

    fn place(&mut self) -> Affine {
        Affine::new([self.next(), self.next(), self.next(), self.next(), self.next(), self.next()])
    }

    fn color(&mut self) -> Color {
        Color::new([self.next() as f32, self.next() as f32, self.next() as f32, self.next() as f32])
    }

    fn path(&mut self) -> BezPath {
        let end = self.count() + self.at;
        let mut path = BezPath::new();
        while self.at < end.min(self.numbers.len()) {
            let part = match self.count() {
                0 => PathEl::MoveTo(self.point()),
                // A line that starts nowhere starts where it ends.
                _ if path.elements().is_empty() => PathEl::MoveTo(self.point()),
                1 => PathEl::LineTo(self.point()),
                2 => PathEl::QuadTo(self.point(), self.point()),
                3 => PathEl::CurveTo(self.point(), self.point(), self.point()),
                _ => PathEl::ClosePath,
            };
            path.push(part);
        }
        path
    }

    fn rule(&mut self) -> Fill {
        if self.next() == 1.0 { Fill::EvenOdd } else { Fill::NonZero }
    }

    fn stroke(&mut self) -> Stroke {
        let cap = |kind| match kind {
            1 => Cap::Round,
            2 => Cap::Square,
            _ => Cap::Butt,
        };
        let mut stroke = Stroke::new(self.next()).with_caps(cap(self.count()));
        stroke.join = match self.count() {
            1 => Join::Round,
            2 => Join::Bevel,
            _ => Join::Miter,
        };
        stroke.miter_limit = self.next();
        let offset = self.next();
        let dashes: Vec<f64> = (0..self.count()).map(|_| self.next()).collect();
        if dashes.is_empty() { stroke } else { stroke.with_dashes(offset, dashes) }
    }
}

fn blend(kind: usize) -> BlendMode {
    const COMPOSE: [Compose; 11] = [
        Compose::SrcOver, Compose::SrcIn, Compose::SrcOut, Compose::SrcAtop, Compose::DestOver, Compose::DestIn, Compose::DestOut, Compose::DestAtop, Compose::Plus,
        Compose::Copy, Compose::Xor,
    ];
    const MIX: [Mix; 15] = [
        Mix::Multiply, Mix::Screen, Mix::Overlay, Mix::Darken, Mix::Lighten, Mix::ColorDodge, Mix::ColorBurn, Mix::HardLight, Mix::SoftLight, Mix::Difference,
        Mix::Exclusion, Mix::Hue, Mix::Saturation, Mix::Color, Mix::Luminosity,
    ];
    match COMPOSE.get(kind) {
        Some(compose) => BlendMode::new(Mix::Normal, *compose),
        None => BlendMode::new(MIX.get(kind - COMPOSE.len()).copied().unwrap_or(Mix::Normal), Compose::SrcOver),
    }
}

impl Canvas {
    pub fn empty(width: u32, height: u32) -> Option<Self> {
        let fits = (1..=SIDE).contains(&width) && (1..=SIDE).contains(&height) && u64::from(width) * u64::from(height) <= MOST;
        fits.then(|| Self { width, height, pixels: Arc::new(vec![0; width as usize * height as usize * 4]) })
    }

    fn plain(width: u32, height: u32, mut pixels: Vec<u8>) -> Self {
        multiply(&mut pixels);
        Self { width, height, pixels: Arc::new(pixels) }
    }

    fn brush(&self, quality: ImageQuality, extend: (Extend, Extend), alpha: f32) -> ImageBrush {
        let image = peniko::ImageData {
            data: Blob::new(self.pixels.clone() as _),
            format: ImageFormat::Rgba8,
            width: self.width,
            height: self.height,
            alpha_type: ImageAlphaType::AlphaPremultiplied,
        };
        ImageBrush { image, sampler: ImageSampler { x_extend: extend.0, y_extend: extend.1, quality, alpha } }
    }

    /// The pixels as a script sees them. What lies outside is transparent.
    pub fn read(&self, x: i64, y: i64, width: usize, height: usize) -> Vec<u8> {
        let mut out = vec![0; width * height * 4];
        for (row, line) in out.chunks_exact_mut((width * 4).max(1)).enumerate() {
            for (column, pixel) in line.chunks_exact_mut(4).enumerate() {
                if let Some(at) = self.at(x + column as i64, y + row as i64) {
                    pixel.copy_from_slice(&self.pixels[at..at + 4]);
                }
            }
        }
        divide(&mut out);
        out
    }

    fn at(&self, x: i64, y: i64) -> Option<usize> {
        let is_inside = (0..i64::from(self.width)).contains(&x) && (0..i64::from(self.height)).contains(&y);
        is_inside.then(|| (y as usize * self.width as usize + x as usize) * 4)
    }

    /// Puts pixels there as they are, of which `part` is taken.
    pub fn write(&mut self, x: i64, y: i64, width: usize, mut bytes: Vec<u8>, part: Rect) {
        multiply(&mut bytes);
        let pixels = Arc::make_mut(&mut self.pixels);
        for (index, pixel) in bytes.chunks_exact(4).enumerate() {
            let (column, row) = (index % width.max(1), index / width.max(1));
            let (across, down) = (x + column as i64, y + row as i64);
            let is_inside = (0..i64::from(self.width)).contains(&across) && (0..i64::from(self.height)).contains(&down);
            if is_inside && part.contains(Point::new(column as f64, row as f64)) {
                let at = (down as usize * self.width as usize + across as usize) * 4;
                pixels[at..at + 4].copy_from_slice(pixel);
            }
        }
    }

    pub fn encode(&self, kind: &str, quality: u8) -> Result<Vec<u8>, String> {
        let mut out = Vec::new();
        if kind == "image/jpeg" {
            // A JPEG has no alpha, so what is transparent is black.
            let solid: Vec<u8> = self.pixels.chunks_exact(4).flat_map(|pixel| [pixel[0], pixel[1], pixel[2]]).collect();
            let mut encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(Cursor::new(&mut out), quality);
            encoder.encode(&solid, self.width, self.height, image::ExtendedColorType::Rgb8).map_err(|error| error.to_string())?;
            return Ok(out);
        }
        let mut encoder = png::Encoder::new(&mut out, self.width, self.height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(png::Compression::Fast);
        let pixels = self.read(0, 0, self.width as usize, self.height as usize);
        encoder.write_header().and_then(|mut writer| writer.write_image_data(&pixels)).map_err(|error| error.to_string())?;
        Ok(out)
    }

    /// The pixels for the page's own painter.
    pub fn shown(&self) -> Picture {
        let pixels = self.read(0, 0, self.width as usize, self.height as usize);
        Picture::Raster(blitz_dom::node::RasterImageData::new(self.width, self.height, Arc::new(pixels)))
    }
}

fn multiply(pixels: &mut [u8]) {
    for pixel in pixels.chunks_exact_mut(4).filter(|pixel| pixel[3] < 255) {
        let alpha = u32::from(pixel[3]);
        for channel in &mut pixel[..3] {
            *channel = ((u32::from(*channel) * alpha + 127) / 255) as u8;
        }
    }
}

fn divide(pixels: &mut [u8]) {
    for pixel in pixels.chunks_exact_mut(4).filter(|pixel| (1..255).contains(&pixel[3])) {
        let alpha = u32::from(pixel[3]);
        for channel in &mut pixel[..3] {
            *channel = ((u32::from(*channel) * 255 + alpha / 2) / alpha).min(255) as u8;
        }
    }
}

/// A font as the canvas names it: `italic|weight|size|letter spacing|families`.
fn words(document: &mut BaseDocument, font: &str, text: &str) -> parley::Layout<blitz_dom::node::TextBrush> {
    let mut parts = font.splitn(5, '|');
    let is_italic = parts.next() == Some("italic");
    let mut number = || parts.next().and_then(|one| one.parse::<f32>().ok()).unwrap_or_default();
    let (weight, size, spacing) = (number(), number(), number());
    document.shape_words(parts.next().unwrap_or("sans-serif"), size, weight, is_italic, spacing, text)
}

/// The width of a text, how far its letters reach to each side of where it starts, how far its font does, and the parts of its body.
pub fn measure(document: &mut BaseDocument, font: &str, text: &str) -> [f64; 9] {
    let layout = words(document, font, text);
    let mut ink: Option<Rect> = None;
    let (mut reach, mut body) = ((0.0, 0.0), (0.0, 0.0));
    for line in layout.lines() {
        let baseline = f64::from(line.metrics().baseline);
        for item in line.items() {
            let PositionedLayoutItem::GlyphRun(shown) = item else { continue };
            let run = shown.run();
            reach = (f64::from(run.font_metrics().ascent), f64::from(run.font_metrics().descent));
            let Ok(font) = skrifa::FontRef::from_index(run.font().data.as_ref(), run.font().index) else { continue };
            if let Ok(table) = skrifa::raw::TableProvider::os2(&font) {
                body = (f64::from(table.s_typo_ascender()), -f64::from(table.s_typo_descender()));
            }
            let coords: Vec<skrifa::instance::NormalizedCoord> = bytemuck::cast_slice::<_, i16>(run.normalized_coords()).iter().map(|one| skrifa::instance::NormalizedCoord::from_bits(*one)).collect();
            let metrics = skrifa::metrics::GlyphMetrics::new(&font, skrifa::instance::Size::new(run.font_size()), skrifa::instance::LocationRef::new(&coords));
            for glyph in shown.positioned_glyphs() {
                let Some(bounds) = metrics.bounds(skrifa::GlyphId::new(glyph.id as u32)) else { continue };
                if bounds.x_max <= bounds.x_min {
                    continue;
                }
                let (x, y) = (f64::from(glyph.x), f64::from(glyph.y) - baseline);
                let rect = Rect::new(x + f64::from(bounds.x_min), y - f64::from(bounds.y_max), x + f64::from(bounds.x_max), y - f64::from(bounds.y_min));
                ink = Some(ink.map_or(rect, |ink| ink.union(rect)));
            }
        }
    }
    let ink = ink.unwrap_or(Rect::ZERO);
    [f64::from(layout.full_width()), ink.x0, ink.x1, -ink.y0, ink.y1, reach.0, reach.1, body.0, body.1]
}

/// Whether a point lies in a path, or on its line.
pub fn hits(numbers: &[f64]) -> bool {
    let mut reader = Reader { numbers, at: 0 };
    let point = reader.point();
    if reader.next() == 0.0 {
        let rule = reader.rule();
        let mut path = reader.path();
        path.close_path();
        let turns = path.winding(point);
        return if rule == Fill::EvenOdd { turns % 2 != 0 } else { turns != 0 };
    }
    let (place, stroke) = (reader.place(), reader.stroke());
    let line = place.inverse() * reader.path();
    kurbo::stroke(line, &stroke, &kurbo::StrokeOpts::default(), 0.05).winding(place.inverse() * point) != 0
}

/// A path written as an SVG's, in the numbers that canvases keep.
pub fn path_of(text: &str) -> Vec<f64> {
    let path = BezPath::from_svg(text).unwrap_or_default();
    let mut out = Vec::new();
    for part in path.elements() {
        let points: &[Point] = match part {
            PathEl::MoveTo(a) => &[*a],
            PathEl::LineTo(a) => &[*a],
            PathEl::QuadTo(a, b) => &[*a, *b],
            PathEl::CurveTo(a, b, c) => &[*a, *b, *c],
            PathEl::ClosePath => &[],
        };
        let code = match part {
            PathEl::MoveTo(_) => 0.0,
            PathEl::LineTo(_) => 1.0,
            PathEl::QuadTo(..) => 2.0,
            PathEl::CurveTo(..) => 3.0,
            PathEl::ClosePath => 4.0,
        };
        out.push(code);
        out.extend(points.iter().flat_map(|point| [point.x, point.y]));
    }
    out
}

impl Canvases {
    pub fn get(&self, key: u32) -> Option<&Canvas> {
        self.all.get(&key)
    }

    pub fn get_mut(&mut self, key: u32) -> Option<&mut Canvas> {
        self.all.get_mut(&key)
    }

    /// Makes the canvas anew, or takes it away when it has no size.
    pub fn size(&mut self, key: u32, width: u32, height: u32) {
        match Canvas::empty(width, height) {
            Some(canvas) => self.all.insert(key, canvas),
            None => self.all.remove(&key),
        };
    }

    pub fn copy(&mut self, from: u32, to: u32) {
        if let Some(canvas) = self.all.get(&from).cloned() {
            self.all.insert(to, canvas);
        }
    }

    pub fn forget(&mut self, key: u32) {
        self.all.remove(&key);
    }

    /// Keeps the picture that an `<img>` shows.
    pub fn take_image(&mut self, document: &BaseDocument, node: NodeId, key: u32) -> Option<(u32, u32)> {
        let element = document.get_node(node)?.element_data()?;
        let canvas = match element.image_data()? {
            Picture::Raster(image) => Canvas::plain(image.width, image.height, image.data.data().to_vec()),
            Picture::Svg(image) => {
                let tree = &*image.tree;
                let (width, height) = (tree.size().width().ceil() as u32, tree.size().height().ceil() as u32);
                let empty = Canvas::empty(width, height)?;
                let mut pixels = Vec::new();
                VelloCpuImageRenderer::new(width, height).render_to_vec(|scene| anyrender_svg::render_svg_tree(scene, tree, Affine::IDENTITY), &mut pixels);
                Canvas { pixels: Arc::new(pixels), ..empty }
            }
            _ => return None,
        };
        let size = (canvas.width, canvas.height);
        self.all.insert(key, canvas);
        Some(size)
    }

    /// Keeps a picture from a file's bytes.
    pub fn take_file(&mut self, bytes: &[u8], key: u32) -> Option<(u32, u32)> {
        let image = image::load_from_memory(bytes).ok()?.into_rgba8();
        let (width, height) = image.dimensions();
        self.all.insert(key, Canvas::plain(width, height, image.into_raw()));
        Some((width, height))
    }

    /// Draws the calls a script made.
    pub fn draw(&mut self, document: &mut BaseDocument, key: u32, numbers: &[f64], texts: &[String]) {
        let Some(canvas) = self.all.get(&key).cloned() else { return };
        let mut renderer = VelloCpuImageRenderer::new(canvas.width, canvas.height);
        let mut pixels = Vec::new();
        renderer.render_to_vec(
            |scene| {
                let whole = Rect::new(0.0, 0.0, canvas.width.into(), canvas.height.into());
                if canvas.pixels.iter().any(|one| *one != 0) {
                    scene.draw_image(canvas.brush(ImageQuality::Low, (Extend::Pad, Extend::Pad), 1.0).as_ref(), Affine::IDENTITY);
                }
                let state = State { place: Affine::IDENTITY, alpha: 1.0, blend: blend(0), quality: ImageQuality::Low, shadow: None };
                Painter { scene, canvases: self, document, texts, whole, state, clips: 0 }.draw(Reader { numbers, at: 0 });
            },
            &mut pixels,
        );
        self.all.insert(key, Canvas { pixels: Arc::new(pixels), ..canvas });
    }
}

struct Painter<'a> {
    scene: &'a mut VelloCpuScenePainter,
    canvases: &'a Canvases,
    document: &'a mut BaseDocument,
    texts: &'a [String],
    whole: Rect,
    state: State,
    /// How many clips the calls are drawn in.
    clips: usize,
}

impl Painter<'_> {
    fn draw(mut self, mut from: Reader) {
        while from.at < from.numbers.len() {
            match from.count() {
                0 => {
                    let (place, alpha, blend_with) = (from.place(), from.next() as f32, blend(from.count()));
                    let quality = if from.next() == 1.0 { ImageQuality::Medium } else { ImageQuality::Low };
                    let (color, blur, x, y) = (from.color(), from.next(), from.next(), from.next());
                    let has_shadow = color.components[3] > 0.0 && (blur > 0.0 || x != 0.0 || y != 0.0);
                    let shadow = has_shadow.then(|| Shadow { color, blur, offset: kurbo::Vec2::new(x, y) });
                    self.state = State { place, alpha, blend: blend_with, quality, shadow };
                }
                1 => {
                    self.leave_clips();
                    for _ in 0..from.count() {
                        let (rule, path) = (from.rule(), from.path());
                        self.scene.push_clip_layer(rule, Affine::IDENTITY, &path);
                        self.clips += 1;
                    }
                }
                2 => {
                    let Some((brush, inside)) = self.brush(&mut from) else { continue };
                    let (rule, path) = (from.rule(), from.path());
                    let place = self.state.place;
                    self.composed(|scene| scene.fill(rule, Affine::IDENTITY, BrushRef::from(&brush), Some(place * inside), &path, AntiAliasing::Enabled));
                }
                3 => {
                    let brush = self.brush(&mut from);
                    let (stroke, path) = (from.stroke(), from.path());
                    let place = self.state.place;
                    if let Some((brush, inside)) = brush.filter(|_| place.determinant() != 0.0) {
                        let line = place.inverse() * path;
                        self.composed(|scene| scene.stroke(&stroke, place, BrushRef::from(&brush), Some(inside), &line, AntiAliasing::Enabled));
                    }
                }
                4 => self.write(&mut from),
                5 => {
                    let (key, source, into) = (from.count() as u32, from.rect(), from.rect());
                    let Some(image) = self.canvases.get(key) else { continue };
                    let brush = image.brush(self.state.quality, (Extend::Pad, Extend::Pad), self.state.alpha);
                    let fit = Affine::translate(into.origin().to_vec2())
                        * Affine::scale_non_uniform(into.width() / source.width(), into.height() / source.height())
                        * Affine::translate(-source.origin().to_vec2());
                    let place = self.state.place;
                    self.composed(|scene| scene.fill(Fill::NonZero, place, brush.as_ref(), Some(fit), &into.abs(), AntiAliasing::Enabled));
                }
                _ => {
                    let path = from.path();
                    self.scene.push_layer(Fill::NonZero, BlendMode::new(Mix::Normal, Compose::DestOut), 1.0, Affine::IDENTITY, &self.whole, None, None);
                    self.scene.fill(Fill::NonZero, Affine::IDENTITY, Color::BLACK, None, &path, AntiAliasing::Enabled);
                    self.scene.pop_layer();
                }
            }
        }
        self.leave_clips();
    }

    fn leave_clips(&mut self) {
        for _ in 0..std::mem::take(&mut self.clips) {
            self.scene.pop_layer();
        }
    }

    /// Draws something as the canvas puts it together with what is there.
    fn composed(&mut self, paint: impl Fn(&mut VelloCpuScenePainter)) {
        let is_plain = self.state.blend == blend(0);
        if !is_plain {
            self.scene.push_layer(Fill::NonZero, self.state.blend, 1.0, Affine::IDENTITY, &self.whole, None, None);
        }
        if let Some(shadow) = &self.state.shadow {
            let (width, height) = (self.whole.width() as u32, self.whole.height() as u32);
            let mut pixels = Vec::new();
            VelloCpuImageRenderer::new(width, height).render_to_vec(&paint, &mut pixels);
            shadow.cast(&mut pixels, width as usize);
            let cast = Canvas { width, height, pixels: Arc::new(pixels) };
            self.scene.draw_image(cast.brush(ImageQuality::Medium, (Extend::Pad, Extend::Pad), 1.0).as_ref(), Affine::translate(shadow.offset));
        }
        paint(self.scene);
        if !is_plain {
            self.scene.pop_layer();
        }
    }

    /// A color, a gradient or a pattern, and how that lies in the canvas.
    fn brush(&self, from: &mut Reader) -> Option<(Brush, Affine)> {
        let alpha = self.state.alpha;
        match from.count() {
            0 => Some((from.color().multiply_alpha(alpha).into(), Affine::IDENTITY)),
            1 => {
                let kind = from.count();
                let (a, b, c, d, e, f) = (from.next(), from.next(), from.next(), from.next(), from.next(), from.next());
                let gradient = match kind {
                    0 => Gradient::new_linear((a, b), (c, d)),
                    1 => Gradient::new_two_point_radial((a, b), c as f32, (d, e), f as f32),
                    _ => Gradient::new_sweep((a, b), c as f32, c as f32 + std::f32::consts::TAU),
                };
                let stops: Vec<ColorStop> = (0..from.count()).map(|_| ColorStop::from((from.next() as f32, from.color().multiply_alpha(alpha)))).collect();
                // Nothing is drawn with a gradient that has no length or no color.
                let is_empty = stops.is_empty() || (kind == 0 && (a, b) == (c, d)) || (kind == 1 && (a, b, c) == (d, e, f));
                (!is_empty).then(|| (gradient.with_stops(stops.as_slice()).into(), Affine::IDENTITY))
            }
            _ => {
                let (key, repeat, place) = (from.count() as u32, from.count(), from.place());
                let extend = (if repeat & 1 == 1 { Extend::Repeat } else { Extend::Pad }, if repeat & 2 == 2 { Extend::Repeat } else { Extend::Pad });
                Some((self.canvases.get(key)?.brush(self.state.quality, extend, alpha).into(), place))
            }
        }
    }

    fn write(&mut self, from: &mut Reader) {
        let is_line = from.next() == 1.0;
        let brush = self.brush(from);
        let stroke = is_line.then(|| from.stroke());
        let (text, font) = (from.count(), from.count());
        let (at, most, squeeze) = (from.point(), from.next(), from.next());
        let (Some((brush, _)), Some(text), Some(font)) = (brush, self.texts.get(text), self.texts.get(font)) else { return };
        let layout = words(self.document, font, text);
        // A text that is too wide is narrowed.
        let narrow = if most >= 0.0 && squeeze > most { most / squeeze } else { 1.0 };
        let place = self.state.place * Affine::translate((at.x, 0.0)) * Affine::scale_non_uniform(narrow, 1.0) * Affine::translate((-at.x, 0.0));
        let (x, y) = (at.x as f32, at.y as f32);
        self.composed(|scene| {
            for line in layout.lines() {
                let baseline = line.metrics().baseline;
                for item in line.items() {
                    let PositionedLayoutItem::GlyphRun(shown) = item else { continue };
                    let run = shown.run();
                    let glyphs = shown.positioned_glyphs().map(|glyph| Glyph { id: glyph.id as _, x: glyph.x + x, y: glyph.y - baseline + y });
                    let style = stroke.as_ref().map_or(peniko::StyleRef::Fill(Fill::NonZero), peniko::StyleRef::Stroke);
                    scene.draw_glyphs(
                        run.font(), run.font_size(), GlyphPixelSnap::None, bytemuck::cast_slice(run.normalized_coords()), kurbo::Vec2::ZERO, style, BrushRef::from(&brush), 1.0, place, None, glyphs,
                        AntiAliasing::Enabled,
                    );
                }
            }
        });
    }
}
