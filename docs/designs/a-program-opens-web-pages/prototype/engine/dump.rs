// dump <page>...: the box of each element with its depth, and what is wrong in itself and not only moved, beside Chrome's
use blitz_dom::CopyStyleGetters;
use blitz_dom::{BaseDocument, DocumentConfig};
use blitz_html::HtmlDocument;
use blitz_traits::shell::{ColorScheme, Viewport};
use blitz_traits::time::Timestamp;
struct B { id: blitz_traits::NodeId, depth: usize, name: String, class: String, text: String, r: [f64; 4] }
fn walk(d: &BaseDocument, id: blitz_traits::NodeId, out: &mut Vec<B>, depth: usize, hid: bool) {
    let n = d.get_node(id).unwrap();
    let hid = hid || (n.element_data().is_some() && n.primary_styles().map_or(true, |s| s.clone_display().is_none()));
    if let Some(e) = n.element_data() {
        if depth > 0 {
            let r = if hid { [0.0; 4] } else { d.get_client_bounding_rect(id).map_or([0.0; 4], |r| [r.x, r.y, r.width, r.height]) };
            let class = e.attrs().iter().find(|a| &*a.name.local == "class").map_or(String::new(), |a| a.value.to_string());
            out.push(B { id, depth, name: e.name.local.to_string(), class, text: n.text_content().chars().take(24).collect(), r });
        }
    }
    for c in n.children.clone() { walk(d, c, out, depth + 1, hid || n.element_data().is_some_and(|e| &*e.name.local == "select")); }
}
fn main() {
    let fonts = parley::FontContext::new();
    let ua = std::fs::read_to_string("/tmp/th_rjm4ggls7i62/ejs/ua.css").unwrap();
    let show: usize = std::env::var("SHOW").ok().and_then(|v| v.parse().ok()).unwrap_or(12);
    for p in std::env::args().skip(1) {
        let html = std::fs::read_to_string(&p).unwrap().replace("-webkit-line-clamp:", "line-clamp:");
        for w in [375u32, 768, 1280] {
            let mut doc = HtmlDocument::from_html(&html, DocumentConfig {
                viewport: Some(Viewport::new(w, 900, 1.0, ColorScheme::Light)), font_ctx: Some(fonts.clone()),
                ua_stylesheets: vec![blitz_dom::UserAgentStylesheet::default_sheet(), blitz_dom::UserAgentStylesheet::parse(&ua)],
                html_parser_provider: Some(std::sync::Arc::new(blitz_html::HtmlProvider)), ..Default::default() });
            doc.resolve_frame(Timestamp::ZERO);
            let body = doc.query_selector("body").unwrap().unwrap();
            let mut o = vec![]; walk(&doc, body, &mut o, 0, false);
            let c: Vec<[f64; 4]> = std::fs::read_to_string(format!("{}.{w}.chrome", p.trim_end_matches(".html"))).unwrap().lines()
                .map(|l| { let v: Vec<f64> = l.split(' ').skip(1).map(|x| x.parse().unwrap()).collect(); [v[0], v[1], v[2], v[3]] }).collect();
            if o.len() != c.len() { println!("{p} {w}: {} elements, Chrome has {}", o.len(), c.len()); continue; }
            if std::env::var("REACH").is_ok() {
                let want: Vec<(usize, bool)> = std::fs::read_to_string(format!("{}.{w}.reach", p.trim_end_matches(".html"))).unwrap().lines().filter(|l| !l.is_empty()).map(|l| { let (a, b) = l.split_once(' ').unwrap(); (a.parse().unwrap(), b == "1") }).collect();
                let (mut same, mut can) = (0, 0);
                for &(i, yes) in &want { let r = o[i].r; let ours = r[2] > 0.0 && r[3] > 0.0 && { let mut k = doc.hit((r[0] + r[2] / 2.0) as f32, (r[1] + r[3] / 2.0) as f32).map(|h| h.node_id); loop { match k { Some(m) if m == o[i].id => break true, Some(m) => k = doc.get_node(m).unwrap().parent, None => break false } } };
                    can += yes as usize; if ours == yes { same += 1 } else if std::env::var("REACH").unwrap() == "all" { println!("  {} .{} \"{}\" Chrome {yes} ours {:?} chrome {:?}", o[i].name, o[i].class.chars().take(50).collect::<String>(), o[i].text.trim(), r, c[i]); } }
                println!("{p} {w}: a press finds the same as in Chrome on {same} of {}, {can} of them can be pressed", want.len()); continue;
            }
            // the place in the parent, and the size: what an element adds to the difference itself
            let mut stack: Vec<usize> = vec![]; let mut parent = vec![None; o.len()];
            for i in 0..o.len() { while stack.last().is_some_and(|&k| o[k].depth >= o[i].depth) { stack.pop(); } parent[i] = stack.last().copied(); stack.push(i); }
            let size = |i: usize| (o[i].r[2] - c[i][2]).abs().max((o[i].r[3] - c[i][3]).abs());
            let mut bad_child = vec![false; o.len()];
            for i in (0..o.len()).rev() { if size(i) > 1.0 || bad_child[i] { if let Some(k) = parent[i] { bad_child[k] = true } } }
            let place = |i: usize| (0..4).map(|k| (o[i].r[k] - c[i][k]).abs()).fold(0.0, f64::max);
            let shown = (0..o.len()).filter(|&i| c[i] != [0.0; 4] || o[i].r != [0.0; 4]).count(); let exact = (0..o.len()).filter(|&i| c[i] != [0.0; 4]).filter(|&i| place(i) <= 1.0).count();
            let sized = (0..o.len()).filter(|&i| size(i) <= 1.0).count();
            let own: Vec<usize> = (0..o.len()).filter(|&i| size(i) > 1.0 && !bad_child[i]).collect();
            println!("{p} {w}: {} elements, shown {shown}, box within 1 px {exact}, size within 1 px {sized}, wrong in itself {}", o.len(), own.len());
            if std::env::var("MOVED").is_ok() { let mut n = 0; for i in 0..o.len() { let p = parent[i]; let rel = |b: &dyn Fn(usize) -> [f64; 4], k: usize| b(i)[k] - p.map_or(0.0, |p| b(p)[k]); let ob = |j: usize| o[j].r; let cb = |j: usize| c[j]; let (dx, dy) = (rel(&ob, 0) - rel(&cb, 0), rel(&ob, 1) - rel(&cb, 1)); if dx.abs().max(dy.abs()) > 1.0 && size(i) <= 1.0 && n < 8 { n += 1; println!("  moved {} \"{}\" by {dx:.1}, {dy:.1}  ours {:?} chrome {:?}", o[i].name, o[i].text.trim(), o[i].r, c[i]); } } }
            for &i in own.iter().take(show) { println!("  {} .{} \"{}\" ours {:.1}x{:.1} chrome {:.1}x{:.1}", o[i].name, o[i].class.chars().take(70).collect::<String>(), o[i].text.trim(), o[i].r[2], o[i].r[3], c[i][2], c[i][3]); }
        }
    }
}
