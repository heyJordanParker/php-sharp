// boxes <page>...: the box of each element, by the engine, beside Chrome's
use blitz_dom::{BaseDocument, DocumentConfig};
use blitz_html::HtmlDocument;
use blitz_traits::shell::{ColorScheme, Viewport};
use blitz_traits::time::Timestamp;
// Chrome's own sheet for controls, where the engine's differs
const UA: &str = "input,button,select,textarea{font:13.3333px 'Liberation Sans';line-height:normal;letter-spacing:normal;box-sizing:border-box} input,textarea{box-sizing:content-box} button,select{box-sizing:border-box} input:not([type=checkbox]):not([type=radio]){width:177px;padding:1px 2px;border:2px inset #767676;height:15px} button{padding:1px 6px;border:2px outset #767676} textarea{padding:2px;border:1px solid #767676}";
fn walk(d: &BaseDocument, id: blitz_traits::NodeId, out: &mut Vec<String>, skip: bool) {
    let n = d.get_node(id).unwrap();
    if let Some(e) = n.element_data() {
        if !skip {
            let r = d.get_client_bounding_rect(id);
            let (x, y, w, h) = r.map_or((0.0, 0.0, 0.0, 0.0), |r| (r.x, r.y, r.width, r.height));
            out.push(format!("{} {x:.3} {y:.3} {w:.3} {h:.3}", &*e.name.local));
        }
    }
    for c in n.children.clone() { walk(d, c, out, false); }
}
fn main() {
    let fonts = parley::FontContext::new();
    for p in std::env::args().skip(1) {
        let html = std::fs::read_to_string(&p).unwrap();
        for w in [375u32, 768, 1280] {
            let mut doc = HtmlDocument::from_html(&html, DocumentConfig {
                viewport: Some(Viewport::new(w, 900, 1.0, ColorScheme::Light)), font_ctx: Some(fonts.clone()),
                ua_stylesheets: vec![blitz_dom::UserAgentStylesheet::default_sheet(), blitz_dom::UserAgentStylesheet::parse(UA)],
                html_parser_provider: Some(std::sync::Arc::new(blitz_html::HtmlProvider)), ..Default::default() });
            let t = std::time::Instant::now();
            doc.resolve_frame(Timestamp::ZERO);
            let first = t.elapsed();
            let body = doc.query_selector("body").unwrap().unwrap();
            let mut ours = vec![]; walk(&doc, body, &mut ours, true);
            let chrome = std::fs::read_to_string(format!("{}.{w}.chrome", p.trim_end_matches(".html"))).unwrap();
            let theirs: Vec<&str> = chrome.lines().collect();
            let (mut same, mut near, mut far) = (0, 0, vec![]);
            for (a, b) in ours.iter().zip(&theirs) {
                let (pa, pb): (Vec<&str>, Vec<&str>) = (a.split(' ').collect(), b.split(' ').collect());
                let off = if pa[0] != pb[0] { 1e9 } else { (1..5).map(|i| (pa[i].parse::<f64>().unwrap() - pb[i].parse::<f64>().unwrap()).abs()).fold(0.0, f64::max) };
                if off <= 1.0 { same += 1 } else if off <= 4.0 { near += 1 } else { far.push(format!("{a}   chrome: {b}")) }
            }
            println!("{p} {w}: {} elements (chrome {}), within 1 px {same}, within 4 px {near}, further {}, first layout {:.1} ms", ours.len(), theirs.len(), far.len(), first.as_secs_f64() * 1e3);
            for f in far.iter().take(6) { println!("    {f}"); }
        }
    }
}
