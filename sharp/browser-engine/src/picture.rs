//! Draws a page as a PNG.

use anyrender::ImageRenderer;
use anyrender_vello_cpu::VelloCpuImageRenderer;
use blitz_dom::NodeId;

use crate::page::Page;

/// The largest side a picture can have.
const LIMIT: f64 = 16_000.0;

/// Draws what the window shows, the whole page, or one element.
pub fn of(page: &mut Page, element: Option<NodeId>, full: bool) -> Result<Vec<u8>, String> {
    let (width, height) = page.document.viewport().window_size;
    let (mut x, mut y, mut wide, mut high) = (0.0, 0.0, f64::from(width), f64::from(height));
    let scroll = page.document.viewport_scroll();
    if let Some(element) = element {
        let rect = page.document.get_client_bounding_rect(element).ok_or("the element takes no room on the page")?;
        (x, y, wide, high) = (rect.x.floor(), rect.y.floor(), rect.width.ceil(), rect.height.ceil());
    } else if full {
        let root = page.document.root_element();
        high = high.max(f64::from(root.scroll_height()));
        y = -scroll.y;
    }
    let (wide, high) = (wide.clamp(1.0, LIMIT) as u32, high.clamp(1.0, LIMIT) as u32);
    let mut renderer = VelloCpuImageRenderer::new(wide, high);
    let mut pixels = Vec::new();
    let document = &mut page.document;
    document.hold_labels();
    // The painter draws from the window's corner, so the window moves to where the picture starts.
    document.set_viewport_scroll(blitz_dom::Point { x: scroll.x + x, y: scroll.y + y });
    renderer.render_to_vec(
        |scene| {
            let white = peniko::Color::WHITE;
            let all = kurbo::Rect::new(0.0, 0.0, wide.into(), high.into());
            anyrender::PaintScene::fill(scene, peniko::Fill::NonZero, kurbo::Affine::IDENTITY, white, None, &all, anyrender::AntiAliasing::Enabled);
            blitz_paint::paint_scene(scene, document, 1.0, wide, high, 0, 0);
        },
        &mut pixels,
    );
    page.document.set_viewport_scroll(scroll);
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, wide, high);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(png::Compression::Fast);
    encoder.write_header().and_then(|mut writer| writer.write_image_data(&pixels)).map_err(|error| error.to_string())?;
    Ok(out)
}
