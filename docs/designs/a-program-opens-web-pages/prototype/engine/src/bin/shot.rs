// shot <page> <width> <height> <out.ppm>: the engine's own picture of a page
use anyrender::ImageRenderer;
use blitz_dom::DocumentConfig; use blitz_html::HtmlDocument;
use blitz_traits::{shell::{ColorScheme, Viewport}, time::Timestamp};
const UA: &str = include_str!("../../ua.css");
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (w, h): (u32, u32) = (a[2].parse().unwrap(), a[3].parse().unwrap());
    let html = std::fs::read_to_string(&a[1]).unwrap();
    let mut doc = HtmlDocument::from_html(&html, DocumentConfig { viewport: Some(Viewport::new(w, h, 1.0, ColorScheme::Light)),
        ua_stylesheets: vec![blitz_dom::UserAgentStylesheet::default_sheet(), blitz_dom::UserAgentStylesheet::parse(UA)],
        html_parser_provider: Some(std::sync::Arc::new(blitz_html::HtmlProvider)), ..Default::default() });
    doc.resolve_frame(Timestamp::ZERO);
    let t = std::time::Instant::now();
    let mut r = anyrender_vello_cpu::VelloCpuImageRenderer::new(w, h);
    let mut buf = vec![];
    r.render_to_vec(|s| blitz_paint::paint_scene(s, &mut doc, 1.0, w, h, 0, 0), &mut buf);
    println!("drawn in {:.1} ms", t.elapsed().as_secs_f64() * 1e3);
    let mut out = format!("P6 {w} {h} 255\n").into_bytes();
    for p in buf.chunks(4) { let k = p[3] as u32; for c in 0..3 { out.push((p[c] as u32 + (255 - k)).min(255) as u8) } }
    std::fs::write(&a[4], out).unwrap();
}
