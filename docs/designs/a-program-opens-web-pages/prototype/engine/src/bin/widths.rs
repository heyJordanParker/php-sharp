// widths <page>: one page laid out at each whole width from 320 to 2560 pixels, with the box of each element read
use blitz_dom::DocumentConfig; use blitz_html::HtmlDocument;
use blitz_traits::{shell::{ColorScheme, Viewport}, time::Timestamp};
const UA: &str = include_str!("../../ua.css");
fn main() {
    for p in std::env::args().skip(1) {
        let html = std::fs::read_to_string(&p).unwrap();
        let mut doc = HtmlDocument::from_html(&html, DocumentConfig { viewport: Some(Viewport::new(320, 900, 1.0, ColorScheme::Light)),
            ua_stylesheets: vec![blitz_dom::UserAgentStylesheet::default_sheet(), blitz_dom::UserAgentStylesheet::parse(UA)],
            html_parser_provider: Some(std::sync::Arc::new(blitz_html::HtmlProvider)), ..Default::default() });
        doc.resolve_frame(Timestamp::ZERO);
        let all: Vec<_> = doc.query_selector_all("body *").unwrap().to_vec();
        let (t, mut bad, mut sum) = (std::time::Instant::now(), std::collections::BTreeSet::new(), 0.0);
        for w in 320..=2560u32 {
            doc.set_viewport(Viewport::new(w, 900, 1.0, ColorScheme::Light));
            doc.resolve_frame(Timestamp::ZERO);
            for &e in &all { if let Some(r) = doc.get_client_bounding_rect(e) { sum += r.width; if r.x + r.width > w as f64 + 0.5 { bad.insert(w); } } }
        }
        println!("{p}: {} elements, 2241 widths in {:.0} ms, out of the screen at {} widths, from {:?} to {:?}, sum {sum:.0}", all.len(), t.elapsed().as_secs_f64() * 1e3, bad.len(), bad.first(), bad.last());
    }
}
