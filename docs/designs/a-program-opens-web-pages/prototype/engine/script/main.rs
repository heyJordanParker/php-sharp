// v8t <page.html without script> <app.js> <tests> <threads>: a React page in the engine, its script in V8, on a clock the program moves
use blitz_dom::{BaseDocument, DocumentConfig, LocalName, Namespace, QualName};
use blitz_html::HtmlDocument;
use blitz_traits::{NodeId, shell::{ColorScheme, Viewport}, time::Timestamp};
use std::{cell::RefCell, collections::{BTreeMap, HashMap}, time::Instant, borrow::Cow, sync::{Mutex, atomic::{AtomicUsize, Ordering::Relaxed}}};
use v8::MapFnTo;
struct Page { doc: *mut BaseDocument, ids: Vec<NodeId>, back: HashMap<NodeId, i32> }
thread_local! { static PAGE: RefCell<Option<Page>> = const { RefCell::new(None) }; static OPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }
impl Page { fn num(&mut self, id: Option<NodeId>) -> i32 { let Some(id) = id else { return -1 }; if let Some(n) = self.back.get(&id) { return *n } let n = self.ids.len() as i32; self.ids.push(id); self.back.insert(id, n); n } }
fn html(n: &str) -> QualName { QualName::new(None, Namespace::from("http://www.w3.org/1999/xhtml"), LocalName::from(n)) }
fn attr(n: &str) -> QualName { QualName::new(None, Namespace::from(""), LocalName::from(n)) }
fn op(scope: &mut v8::PinScope, args: v8::FunctionCallbackArguments, mut rv: v8::ReturnValue) {
    OPS.set(OPS.get() + 1);
    PAGE.with_borrow_mut(|p| {
        let Some(p) = p.as_mut() else { rv.set_int32(-1); return }; let d = unsafe { &mut *p.doc };
        let int = |i: i32| args.get(i).int32_value(scope).unwrap_or(-1); let s = |i: i32| args.get(i).to_rust_string_lossy(scope);
        let id = |p: &Page, i: i32| p.ids[int(i) as usize]; let code = int(0);
        let out = match code {
            0 => { let n = d.mutate().create_element(html(&s(1)), vec![]); p.num(Some(n)) }
            1 => { let n = d.mutate().create_text_node(&s(1)); p.num(Some(n)) }
            2 => { let n = id(p, 1); let t = s(2); if d.get_node(n).unwrap().text_data().is_some() { d.mutate().set_node_text(n, &t) } else { let mut m = d.mutate(); m.remove_and_drop_all_children(n); if !t.is_empty() { let c = m.create_text_node(&t); m.append_children(n, &[c]); } } 0 }
            3 => { d.mutate().set_attribute(id(p, 1), attr(&s(2)), &s(3)); 0 }
            4 => { d.mutate().clear_attribute(id(p, 1), attr(&s(2))); 0 }
            5 => { d.mutate().append_children(id(p, 1), &[id(p, 2)]); 0 }
            6 => { d.mutate().insert_nodes_before(id(p, 1), &[id(p, 2)]); 0 }
            7 => { d.mutate().remove_node(id(p, 1)); 0 }
            8 => { let n = d.get_element_by_id(&s(1)); p.num(n) }
            9 => { let n = d.get_node(id(p, 1)).and_then(|n| n.parent); p.num(n) }
            10 | 11 => { let n = d.get_node(id(p, 1)).and_then(|n| if code == 10 { n.children.first() } else { n.children.last() }.copied()); p.num(n) }
            12 | 13 => { let me = id(p, 1); let n = d.get_node(me).and_then(|n| n.parent).and_then(|q| { let c = &d.get_node(q).unwrap().children; let i = c.iter().position(|c| *c == me)?; if code == 12 { c.get(i + 1) } else { i.checked_sub(1).and_then(|i| c.get(i)) }.copied() }); p.num(n) }
            14 => { let i = int(1); if i == 0 { 9 } else { let n = d.get_node(id(p, 1)).unwrap(); if n.element_data().is_some() { 1 } else if n.text_data().is_some() { 3 } else { 9 } } }
            15 => { let n = d.get_node(id(p, 1)).unwrap().element_data().map_or(String::new(), |e| e.name.local.to_string()); rv.set(v8::String::new(scope, &n).unwrap().into()); return }
            16 => { let n = d.get_node(id(p, 1)).unwrap().text_content(); rv.set(v8::String::new(scope, &n).unwrap().into()); return }
            17 => { let k = s(2); let v = d.get_node(id(p, 1)).unwrap().element_data().and_then(|e| e.attrs().iter().find(|a| *a.name.local == *k).map(|a| a.value.to_string())); match v { Some(v) => rv.set(v8::String::new(scope, &v).unwrap().into()), None => rv.set_null() } return }
            18 => { let n = d.query_selector("body").ok().flatten(); p.num(n) }
            19 => { d.set_focus_to(id(p, 1)); 0 }
            _ => { let n = d.root_element().id; p.num(Some(n)) }
        };
        rv.set_int32(out);
    })
}
fn micro(scope: &mut v8::PinScope, _: v8::FunctionCallbackArguments, _: v8::ReturnValue) { scope.perform_microtask_checkpoint(); }
fn refs() -> Cow<'static, [v8::ExternalReference]> { vec![v8::ExternalReference { function: op.map_fn_to() }, v8::ExternalReference { function: micro.map_fn_to() }].into() }
fn run(scope: &mut v8::PinScope, code: &str) -> Result<String, String> {
    v8::tc_scope!(let tc, scope); let src = v8::String::new(tc, code).unwrap();
    let r = v8::Script::compile(tc, src, None).and_then(|s| s.run(tc));
    match r { Some(v) => Ok(v.to_rust_string_lossy(tc)), None => { let e = tc.stack_trace().or(tc.exception()).map_or("?".into(), |e| e.to_rust_string_lossy(tc)); Err(e.chars().take(400).collect()) } }
}
fn blob(first: &str) -> Vec<u8> {
    let mut iso = v8::Isolate::snapshot_creator(Some(refs()), None);
    { v8::scope!(let hs, &mut iso); let cx = v8::Context::new(hs, Default::default());
      { let scope = &mut v8::ContextScope::new(hs, cx); let g = cx.global(scope);
        for (n, t) in [("__op", v8::FunctionTemplate::new(scope, op)), ("__micro", v8::FunctionTemplate::new(scope, micro))] { let f = t.get_function(scope).unwrap(); let k = v8::String::new(scope, n).unwrap(); g.set(scope, k.into(), f.into()); }
        run(scope, &format!("(()=>{{{first}}})()")).unwrap(); }
      hs.set_default_context(cx); }
    iso.create_blob(v8::FunctionCodeHandling::Keep).unwrap().to_vec()
}
fn at(d: &BaseDocument, id: &str) -> Result<NodeId, String> {
    let n = d.get_element_by_id(id).ok_or(format!("no {id}"))?; let r = d.get_client_bounding_rect(n).ok_or("no box")?;
    let hit = d.hit((r.x + r.width / 2.0) as f32, (r.y + r.height / 2.0) as f32).ok_or("nothing there")?.node_id;
    let mut k = Some(hit); while let Some(m) = k { if m == n { return Ok(n) } k = d.get_node(m).and_then(|m| m.parent) } Err(format!("{id} is covered"))
}
fn once(iso: &mut v8::Isolate, page: &str, app: &str, cache: &[u8], fonts: &parley::FontContext, l: &mut [f64; 6]) -> Result<(), String> {
    let mut t = Instant::now(); let mut lap = |i: usize, l: &mut [f64; 6]| { l[i] += t.elapsed().as_secs_f64() * 1e3; t = Instant::now(); };
    let mut doc = HtmlDocument::from_html(page, DocumentConfig { viewport: Some(Viewport::new(1280, 720, 1.0, ColorScheme::Light)), font_ctx: Some(fonts.clone()), ..Default::default() });
    let d: *mut BaseDocument = &mut *doc; let dd = || unsafe { &mut *d }; let top = dd().root_element().parent.unwrap();
    PAGE.set(Some(Page { doc: d, ids: vec![top], back: HashMap::from([(top, 0)]) })); lap(0, l);
    v8::scope!(let hs, iso); let cx = v8::Context::new(hs, Default::default()); let scope = &mut v8::ContextScope::new(hs, cx); lap(1, l);
    { let src = v8::String::new(scope, app).unwrap(); let mut s = v8::script_compiler::Source::new_with_cached_data(src, None, v8::script_compiler::CachedData::new(cache));
      let sc = v8::script_compiler::compile(scope, &mut s, v8::script_compiler::CompileOptions::ConsumeCodeCache, v8::script_compiler::NoCacheReason::NoReason).ok_or("compile")?; v8::tc_scope!(let tc, scope);
      if sc.run(tc).is_none() { let e = tc.stack_trace().or(tc.exception()).unwrap().to_rust_string_lossy(tc); return Err(e.chars().take(500).collect()) } }
    run(scope, "__step(50)")?; lap(2, l); dd().resolve_frame(Timestamp::ZERO); lap(3, l);
    let mut press = |scope: &mut v8::PinScope, id: &str| -> Result<i32, String> { let n = at(dd(), id)?; let i = PAGE.with_borrow_mut(|p| p.as_mut().unwrap().num(Some(n)));
        run(scope, &format!("for(const t of ['pointerdown','mousedown'])__fire({i},t);__fire({i},'focusin');for(const t of ['pointerup','mouseup','click'])__fire({i},t)"))?; Ok(i) };
    let q = press(scope, "q")?; run(scope, &format!("__typed({q},'lamp');__step(350)"))?; dd().resolve_frame(Timestamp::ZERO);
    let text = |id: &str| dd().get_element_by_id(id).map_or("none".into(), |n| dd().get_node(n).unwrap().text_content());
    if text("l") != "lamp" { return Err(format!("the search: {}", text("l"))) } lap(4, l);
    press(scope, "pay")?; run(scope, "__step(60)")?; dd().resolve_frame(Timestamp::ZERO);
    if text("toast") != "Thank you, order 1" { return Err(format!("the message: {}", text("toast"))) } lap(5, l); Ok(())
}
#[global_allocator] static A: mimalloc::MiMalloc = mimalloc::MiMalloc;
fn fonts() -> parley::FontContext {
    if std::env::var("SYSTEM").is_ok() { return parley::FontContext::new(); }
    use parley::fontique::{Collection, CollectionOptions, GenericFamily, SourceCache};
    let mut c = Collection::new(CollectionOptions { shared: false, system_fonts: false });
    let mut all = vec![];
    for f in ["Regular", "Bold", "Italic", "BoldItalic"] { let b = std::fs::read(format!("/usr/share/fonts/liberation/LiberationSans-{f}.ttf")).unwrap(); for (id, _) in c.register_fonts(b.into(), None) { if !all.contains(&id) { all.push(id) } } }
    for g in [GenericFamily::SansSerif, GenericFamily::Serif, GenericFamily::SystemUi, GenericFamily::Monospace] { c.set_generic_families(g, all.iter().copied()); }
    parley::FontContext { collection: c, source_cache: SourceCache::default() }
}
fn main() {
    v8::V8::set_flags_from_string(&std::env::var("FL").unwrap_or("--single-threaded-gc --no-opt".into())); let plat = v8::new_default_platform(1, false).make_shared(); v8::V8::initialize_platform(plat); v8::V8::initialize();
    let a: Vec<String> = std::env::args().collect(); let page = std::fs::read_to_string(&a[1]).unwrap(); let app = std::fs::read_to_string(&a[2]).unwrap(); let dom = std::fs::read_to_string(&a[3]).unwrap();
    let (n, th): (usize, usize) = (a[4].parse().unwrap(), a[5].parse().unwrap());
    let t = Instant::now(); let snap: &'static [u8] = Box::leak(blob(&dom).into_boxed_slice()); let params = || v8::CreateParams::default().snapshot_blob(snap.into()).external_references(refs());
    let fonts = fonts();
    let cache = { let mut iso = v8::Isolate::new(params()); v8::scope!(let hs, &mut iso); let cx = v8::Context::new(hs, Default::default()); let scope = &mut v8::ContextScope::new(hs, cx); let src = v8::String::new(scope, &app).unwrap();
        let mut s = v8::script_compiler::Source::new(src, None); let u = v8::script_compiler::compile_unbound_script(scope, &mut s, v8::script_compiler::CompileOptions::EagerCompile, v8::script_compiler::NoCacheReason::NoReason).unwrap(); u.create_code_cache().unwrap().to_vec() };
    println!("made once: {:.0} ms, page state {} KB, compiled script {} KB", t.elapsed().as_secs_f64() * 1e3, snap.len() / 1024, cache.len() / 1024);
    let all = Mutex::new((0, BTreeMap::<String, usize>::new(), [0f64; 6], 0usize)); let next = AtomicUsize::new(0); let t = Instant::now();
    std::thread::scope(|s| for _ in 0..th { std::thread::Builder::new().stack_size(64 << 20).spawn_scoped(s, || { let f = self::fonts(); let mut iso = v8::Isolate::new(params()); iso.set_microtasks_policy(v8::MicrotasksPolicy::Explicit); let mut l = [0f64; 6];
        while next.fetch_add(1, Relaxed) < n { let r = once(&mut iso, &page, &app, &cache, &f, &mut l); PAGE.set(None); let mut g = all.lock().unwrap(); match r { Ok(()) => g.0 += 1, Err(e) => *g.1.entry(e).or_default() += 1 } }
        let mut g = all.lock().unwrap(); for i in 0..6 { g.2[i] += l[i] } g.3 += OPS.get(); }).unwrap(); });
    let real = t.elapsed().as_secs_f64() * 1e3; let g = all.lock().unwrap(); println!("{} of {n} pass, {real:.0} ms, {:?}", g.0, g.1);
    let m = g.2.map(|x| x / n as f64); println!("  a test, ms: parse {:.2}, new script world {:.2}, React runs {:.2}, style and layout {:.2}, type and search {:.2}, pay {:.2}; {} calls into the page", m[0], m[1], m[2], m[3], m[4], m[5], g.3 / n);
}
