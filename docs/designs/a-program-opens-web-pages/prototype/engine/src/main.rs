// One whole test in one engine inside the program: page, press, text, timer, answer, press, message.
use blitz_dom::{BaseDocument, Document, DocumentConfig, EventDriver, EventHandler};
use blitz_html::HtmlDocument;
use blitz_traits::events::*;
use blitz_traits::shell::{ColorScheme, Viewport};
use blitz_traits::time::Timestamp;
use std::time::Instant;

type NodeId = blitz_traits::NodeId;

fn page(kind: &str) -> String {
    let cards = "<div class=card><b>Lamp</b> <span>12 EUR</span></div>".repeat(100);
    let cover = if kind == "covered" { "<div id=cover style=\"position:fixed;inset:0;background:#0003\"></div>" } else { "" };
    format!("<!doctype html><style>body{{font:16px sans-serif}}@keyframes s{{from{{opacity:0}}}}.card{{animation:s .4s}}</style><body><h1>Cart</h1><input id=q><ul id=l></ul><button id=pay>Pay</button><p id=toast></p>{cards}{cover}</body>")
}

// what the page's own code did: the events that reached it
#[derive(Default)]
struct Page { q: Option<NodeId>, pay: Option<NodeId>, typed: bool, paid: bool, down: Option<NodeId> }
struct Listen<'a>(&'a mut Page);
impl EventHandler for Listen<'_> {
    fn handle_event(&mut self, chain: &[NodeId], event: &mut DomEvent, _doc: &mut dyn Document, _s: &mut EventState) {
        match event.data.name() {
            "input" if chain.contains(&self.0.q.unwrap()) => self.0.typed = true,
            "click" if chain.contains(&self.0.pay.unwrap()) => self.0.paid = true,
            "pointerdown" => self.0.down = chain.first().copied(),
            _ => {}
        }
    }
}

fn send(doc: &mut HtmlDocument, page: &mut Page, data: UiEventData, at: Timestamp) {
    EventDriver::new(doc, Listen(page)).handle_ui_event(UiEvent::new(data, at));
}

fn pointer(x: f32, y: f32, down: bool) -> BlitzPointerEvent {
    BlitzPointerEvent {
        id: BlitzPointerId::MOUSE, is_primary: true,
        coords: PointerCoords { page_x: x, page_y: y, screen_x: x, screen_y: y, client_x: x, client_y: y },
        button: MouseEventButton::Main, buttons: if down { MouseEventButtons::Primary } else { MouseEventButtons::None },
        mods: Default::default(), details: Default::default(), element: Default::default(), active_pointers: Default::default(),
    }
}

fn press(doc: &mut HtmlDocument, page: &mut Page, id: NodeId, at: Timestamp) -> Result<(), String> {
    let r = doc.get_client_bounding_rect(id).ok_or("no box")?;
    if r.width <= 0.0 || r.height <= 0.0 { return Err("no size".into()); }
    let (x, y) = ((r.x + r.width / 2.0) as f32, (r.y + r.height / 2.0) as f32);
    let hit = doc.hit(x, y).ok_or("nothing there")?.node_id;
    let mut n = Some(hit);
    while let Some(k) = n { if k == id { break; } n = doc.get_node(k).and_then(|k| k.parent); }
    if n.is_none() { return Err(format!("covered by {}", doc.get_node(hit).unwrap().node_debug_str())); }
    send(doc, page, UiEventData::PointerMove(pointer(x, y, false)), at);
    send(doc, page, UiEventData::PointerDown(pointer(x, y, true)), at);
    send(doc, page, UiEventData::PointerUp(pointer(x, y, false)), at);
    Ok(())
}

// the same test on a page that stays: what the test before changed is put back, and only that is laid out again
pub fn kept(doc: &mut HtmlDocument, clock: &mut u64, laps: &mut [f64; 6]) -> Result<(), String> {
    let mut t = Instant::now();
    let mut lap = |i: usize, laps: &mut [f64; 6]| { laps[i] += t.elapsed().as_secs_f64() * 1e3; t = Instant::now(); };
    let at = |ms: u64| Timestamp::from_duration(std::time::Duration::from_millis(ms));
    let id = |d: &BaseDocument, s: &str| d.get_element_by_id(s).ok_or(format!("no {s}"));
    let (q, l, pay, toast) = (id(doc, "q")?, id(doc, "l")?, id(doc, "pay")?, id(doc, "toast")?);
    { let mut m = doc.mutate(); m.set_inner_html(l, ""); m.set_inner_html(toast, ""); }
    doc.with_text_input(q, |mut d| { d.select_all(); d.delete_selection(); });
    lap(0, laps);
    *clock += 1000;
    doc.resolve_frame(at(*clock));
    lap(1, laps);
    let mut p = Page { q: Some(q), pay: Some(pay), ..Default::default() };
    press(doc, &mut p, q, at(*clock))?;
    send(doc, &mut p, UiEventData::Ime(BlitzImeEvent::Commit("lamp".into())), at(*clock));
    if !p.typed { return Err("the text did not arrive".into()); }
    let value = doc.get_node(q).unwrap().element_data().unwrap().text_input_data().unwrap().editor.raw_text().to_string();
    lap(2, laps);
    *clock += 300;
    doc.mutate().set_inner_html(l, &format!("<li>{value}"));
    doc.resolve_frame(at(*clock));
    lap(3, laps);
    let found = doc.get_node(l).unwrap().text_content();
    if found != "lamp" { return Err(format!("the search has no result: {found}")); }
    press(doc, &mut p, pay, at(*clock))?;
    if !p.paid { return Err("the press did not arrive".into()); }
    lap(4, laps);
    doc.mutate().set_inner_html(toast, "Thank you, order 1");
    doc.resolve_frame(at(*clock));
    let got = doc.get_node(toast).unwrap().text_content();
    lap(5, laps);
    if got != "Thank you, order 1" { return Err(format!("the message: {got}")); }
    Ok(())
}

fn open(html: &str, fonts: &parley::FontContext) -> HtmlDocument {
    let mut doc = HtmlDocument::from_html(html, DocumentConfig {
        viewport: Some(Viewport::new(1280, 720, 1.0, ColorScheme::Light)),
        font_ctx: Some(fonts.clone()),
        html_parser_provider: Some(std::sync::Arc::new(blitz_html::HtmlProvider)),
        ..Default::default()
    });
    doc.resolve_frame(Timestamp::ZERO);
    doc
}

pub fn once(html: &str, kind: &str, fonts: &parley::FontContext, laps: &mut [f64; 6]) -> Result<(), String> {
    let mut t = Instant::now();
    let mut lap = |i: usize, laps: &mut [f64; 6]| { laps[i] += t.elapsed().as_secs_f64() * 1e3; t = Instant::now(); };
    let mut doc = HtmlDocument::from_html(html, DocumentConfig {
        viewport: Some(Viewport::new(1280, 720, 1.0, ColorScheme::Light)),
        font_ctx: Some(fonts.clone()),
        style_threading: blitz_dom::StyleThreading::Sequential,
        html_parser_provider: Some(std::sync::Arc::new(blitz_html::HtmlProvider)),
        ..Default::default()
    });
    lap(0, laps);
    let mut now = Timestamp::ZERO;
    doc.resolve_frame(now);
    lap(1, laps);
    let id = |d: &BaseDocument, s: &str| d.get_element_by_id(s).ok_or(format!("no {s}"));
    let (q, l, pay, toast) = (id(&doc, "q")?, id(&doc, "l")?, id(&doc, "pay")?, id(&doc, "toast")?);
    let mut p = Page { q: Some(q), pay: Some(pay), ..Default::default() };
    press(&mut doc, &mut p, q, now)?;
    send(&mut doc, &mut p, UiEventData::Ime(BlitzImeEvent::Commit("lamp".into())), now);
    if !p.typed { return Err("the text did not arrive".into()); }
    let value = doc.get_node(q).unwrap().element_data().unwrap().text_input_data().unwrap().editor.raw_text().to_string();
    lap(2, laps);
    now = Timestamp::from_duration(std::time::Duration::from_millis(300));
    doc.mutate().set_inner_html(l, &format!("<li>{value}"));      // the app's answer
    doc.resolve_frame(now);
    lap(3, laps);
    let found = doc.get_node(l).unwrap().text_content();
    if found != "lamp" { return Err(format!("the search has no result: {found}")); }
    press(&mut doc, &mut p, pay, now)?;
    if !p.paid { return Err("the press did not arrive".into()); }
    lap(4, laps);
    doc.mutate().set_inner_html(toast, if kind == "broken" { "Sorry" } else { "Thank you, order 1" });
    doc.resolve_frame(now);
    let got = doc.get_node(toast).unwrap().text_content();
    let seen = doc.get_client_bounding_rect(toast).map_or(0.0, |r| r.height);
    drop(doc);
    lap(5, laps);
    if got != "Thank you, order 1" || seen <= 0.0 { return Err(format!("the message: {got}, {seen} high")); }
    Ok(())
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (threads, tests, kind) = (a[1].parse::<usize>().unwrap(), a[2].parse::<usize>().unwrap(), a[3].clone());
    let keep = a.get(4).is_some_and(|m| m == "kept");
    let start = Instant::now();
    let html = page(&kind);
    let next = std::sync::atomic::AtomicUsize::new(0);
    let all = std::sync::Mutex::new((0usize, std::collections::BTreeMap::<String, usize>::new(), [0f64; 6]));
    std::thread::scope(|s| for _ in 0..threads { s.spawn(|| {
        let fonts = parley::FontContext::new();
        let (mut page, mut clock) = (keep.then(|| open(&html, &fonts)), 0);
        let (mut ok, mut bad, mut laps) = (0, std::collections::BTreeMap::<String, usize>::new(), [0f64; 6]);
        while next.fetch_add(1, std::sync::atomic::Ordering::Relaxed) < tests {
            match if let Some(d) = &mut page { kept(d, &mut clock, &mut laps) } else { once(&html, &kind, &fonts, &mut laps) } { Ok(()) => ok += 1, Err(e) => *bad.entry(e).or_default() += 1 }
        }
        let mut g = all.lock().unwrap(); g.0 += ok; for (k, v) in bad { *g.1.entry(k).or_default() += v } for i in 0..6 { g.2[i] += laps[i] }
    }); });
    let g = all.lock().unwrap();
    println!("{kind} {threads} threads: {} of {tests} pass, {:.0} ms {:?}", g.0, start.elapsed().as_secs_f64() * 1e3, g.1);
    println!("  a test, ms: {}", ["parse", "style+layout", "type", "answer+layout", "press", "message+layout"].iter().zip(g.2).map(|(k, v)| format!("{k} {:.3}", v / tests as f64)).collect::<Vec<_>>().join(", "));
}
