// engine-js <dir> <n>: opens the page recorded in <dir>, runs its scripts in V8 on Blitz's tree, writes
// its elements and text to <dir>/engine.txt, then opens it <n> more times and prints the processor time.
use blitz_dom::{BaseDocument, DocumentConfig, LocalName, Namespace, QualName};
use blitz_html::{HtmlDocument, HtmlProvider};
use blitz_traits::net::{Bytes, NetHandler, NetProvider, Request};
use blitz_traits::{NodeId, shell::{ColorScheme, Viewport}, time::Timestamp};
use deno_core::{JsRuntime, JsRuntimeForSnapshot, RuntimeOptions, op2, v8};
use std::{cell::RefCell, collections::HashMap, rc::Rc, sync::Arc, time::Duration};

#[global_allocator]
static ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

struct Mirror { dir: String, url: String, files: serde_json::Map<String, serde_json::Value> }

impl Mirror {
    fn read(&self, url: &str) -> Option<Vec<u8>> {
        let file = self.files.get(url)?.get("file")?.as_str()?;
        std::fs::read(format!("{}/{file}", self.dir)).ok()
    }
}

struct Net(Arc<Mirror>);

impl NetProvider for Net {
    fn fetch(&self, _doc: usize, request: Request, handler: Box<dyn NetHandler>) {
        let url = request.url.to_string();
        match self.0.read(&url) {
            Some(bytes) => handler.bytes(url, Bytes::from(bytes)),
            None => handler.error(url, "not recorded".into()),
        }
    }
}

struct Page { doc: *mut BaseDocument, mirror: Arc<Mirror>, ids: Vec<NodeId>, back: HashMap<NodeId, u32> }

impl Page {
    fn num(&mut self, id: NodeId) -> u32 {
        if let Some(number) = self.back.get(&id) { return *number }
        let number = self.ids.len() as u32;
        self.ids.push(id);
        self.back.insert(id, number);
        number
    }
}

thread_local! { static CACHE: RefCell<HashMap<String, Vec<u8>>> = RefCell::default(); }
/// The scripts whose code is not kept yet. It is taken once the page loaded, when the functions it ran are compiled.
thread_local! { static FRESH: RefCell<Vec<(String, v8::Global<v8::UnboundScript>)>> = RefCell::default(); }

/// Runs a classic script with the code V8 kept from its last run, and returns what it threw.
#[op2(reentrant)]
#[string]
fn op_eval(scope: &mut v8::PinScope, #[string] code: String, #[string] address: String) -> Option<String> {
    v8::tc_scope!(let tc, scope);
    let text = v8::String::new(tc, &code)?;
    let name = v8::String::new(tc, &address)?;
    let origin = v8::ScriptOrigin::new(tc, name.into(), 0, 0, false, 0, None, false, false, false, None);
    let key = format!("{address} {}", code.len());
    let kept = CACHE.with_borrow(|cache| cache.get(&key).cloned());
    let (mut source, options) = match &kept {
        Some(bytes) => (
            v8::script_compiler::Source::new_with_cached_data(text, Some(&origin), v8::script_compiler::CachedData::new(bytes)),
            v8::script_compiler::CompileOptions::ConsumeCodeCache,
        ),
        None => (
            v8::script_compiler::Source::new(text, Some(&origin)),
            v8::script_compiler::CompileOptions::NoCompileOptions,
        ),
    };
    let reason = v8::script_compiler::NoCacheReason::NoReason;
    let compiled = v8::script_compiler::compile_unbound_script(tc, &mut source, options, reason);
    let failed = match compiled.map(|unbound| (unbound, unbound.bind_to_current_context(tc).run(tc))) {
        Some((unbound, Some(_))) => {
            if kept.is_none() {
                FRESH.with_borrow_mut(|fresh| fresh.push((key, v8::Global::new(tc, unbound))));
            }
            None
        }
        _ => tc.stack_trace().or_else(|| tc.exception()).map(|thrown| thrown.to_rust_string_lossy(tc)),
    };
    failed
}

thread_local! { static PAGE: RefCell<Option<Page>> = const { RefCell::new(None) }; }

fn page<T>(act: impl FnOnce(&mut Page, &mut BaseDocument) -> T) -> T {
    PAGE.with_borrow_mut(|page| {
        let page = page.as_mut().expect("no page");
        let doc = unsafe { &mut *page.doc };
        act(page, doc)
    })
}

fn html(name: &str) -> QualName {
    QualName::new(None, Namespace::from("http://www.w3.org/1999/xhtml"), LocalName::from(name))
}

fn plain(name: &str) -> QualName {
    QualName::new(None, Namespace::from(""), LocalName::from(name))
}

/// 0 parent, 1 first child, 2 last child, 3 next, 4 previous, 5 kind
#[op2(fast)]
fn op_near(code: u32, id: u32) -> i32 {
    page(|p, d| {
        let me = p.ids[id as usize];
        let node = d.get_node(me).expect("dropped");
        if code == 5 {
            return match () {
                _ if node.element_data().is_some() => 1,
                _ if node.text_data().is_some() => 3,
                _ if matches!(node.data, blitz_dom::NodeData::Comment { .. }) => 8,
                _ => 9,
            };
        }
        let found = match code {
            0 => node.parent,
            1 => node.children.first().copied(),
            2 => node.children.last().copied(),
            _ => node.parent.and_then(|parent| {
                let siblings = &d.get_node(parent).unwrap().children;
                let at = siblings.iter().position(|one| *one == me)?;
                if code == 3 { siblings.get(at + 1) } else { at.checked_sub(1).and_then(|at| siblings.get(at)) }.copied()
            }),
        };
        found.map_or(-1, |found| p.num(found) as i32)
    })
}

#[op2]
#[serde]
fn op_kids(id: u32) -> Vec<u32> {
    page(|p, d| {
        let kids = d.get_node(p.ids[id as usize]).expect("dropped").children.clone();
        kids.iter().map(|kid| p.num(*kid)).collect()
    })
}

/// 0 name, 1 namespace, 2 text of a text or comment node, 3 textContent, 4 attribute, 5 innerHTML, 6 outerHTML
#[op2]
#[string]
fn op_str(code: u32, id: u32, #[string] name: String) -> Option<String> {
    page(|p, d| {
        let node = d.get_node(p.ids[id as usize]).expect("dropped");
        match code {
            0 => node.element_data().map(|e| e.name.local.to_string()),
            1 => node.element_data().map(|e| e.name.ns.to_string()),
            2 => match &node.data {
                blitz_dom::NodeData::Comment { contents } => Some(contents.clone()),
                _ => node.text_data().map(|t| t.content.clone()),
            },
            3 => Some(node.text_content()),
            4 => node.element_data().and_then(|e| {
                e.attrs().iter().find(|a| *a.name.local == *name).map(|a| a.value.to_string())
            }),
            5 => Some(node.children.iter().map(|kid| d.get_node(*kid).unwrap().outer_html()).collect()),
            _ => Some(node.outer_html()),
        }
    })
}

#[op2]
#[serde]
fn op_attribute_names(id: u32) -> Vec<String> {
    page(|p, d| {
        let node = d.get_node(p.ids[id as usize]).expect("dropped");
        node.element_data().map_or_else(Vec::new, |e| e.attrs().iter().map(|a| a.name.local.to_string()).collect())
    })
}

/// 0 element, 1 text, 2 comment, 3 element of SVG, 4 element of MathML
#[op2(fast)]
fn op_make(code: u32, #[string] value: &str) -> u32 {
    page(|p, d| {
        let made = match code {
            0 => d.mutate().create_element(html(value), vec![]),
            1 => d.mutate().create_text_node(value),
            2 => d.mutate().create_comment_node(value),
            _ => {
                let namespace = if code == 3 { "http://www.w3.org/2000/svg" } else { "http://www.w3.org/1998/Math/MathML" };
                let name = QualName::new(None, Namespace::from(namespace), LocalName::from(value));
                d.mutate().create_element(name, vec![])
            }
        };
        p.num(made)
    })
}

/// 0 set text, 1 set attribute, 2 remove attribute, 3 append, 4 insert before, 5 remove, 6 set innerHTML, 7 focus
#[op2(fast)]
fn op_set(code: u32, id: u32, #[string] name: &str, #[string] value: &str, other: u32) {
    page(|p, d| {
        let me = p.ids[id as usize];
        let other = p.ids.get(other as usize).copied();
        match code {
            0 => match &d.get_node(me).expect("dropped").data {
                blitz_dom::NodeData::Comment { .. } => {
                    if let blitz_dom::NodeData::Comment { contents } = &mut d.get_node_mut(me).unwrap().data {
                        *contents = value.to_owned();
                    }
                }
                blitz_dom::NodeData::Text(_) => d.mutate().set_node_text(me, value),
                _ => {
                    let kids = d.get_node(me).unwrap().children.clone();
                    let mut mutator = d.mutate();
                    for kid in kids { mutator.remove_node(kid); }
                    if !value.is_empty() {
                        let text = mutator.create_text_node(value);
                        mutator.append_children(me, &[text]);
                    }
                }
            },
            1 => d.mutate().set_attribute(me, plain(name), value),
            2 => d.mutate().clear_attribute(me, plain(name)),
            3 => d.mutate().append_children(me, &[other.unwrap()]),
            4 => d.mutate().insert_nodes_before(me, &[other.unwrap()]),
            5 => d.mutate().remove_node(me),
            6 => d.mutate().set_inner_html(me, value),
            _ => { d.set_focus_to(me); }
        }
    })
}

#[op2]
#[serde]
fn op_query(id: u32, #[string] selector: String) -> Result<Vec<u32>, deno_core::error::CoreError> {
    Ok(page(|p, d| {
        let scope = p.ids[id as usize];
        let found = d.query_selector_all(&selector).map(|found| found.to_vec()).unwrap_or_default();
        found
            .into_iter()
            .filter(|one| {
                let mut up = d.get_node(*one).and_then(|n| n.parent);
                while let Some(parent) = up {
                    if parent == scope { return true }
                    up = d.get_node(parent).and_then(|n| n.parent);
                }
                false
            })
            .map(|one| p.num(one))
            .collect()
    }))
}

#[op2]
#[serde]
fn op_rect(id: u32) -> Vec<f64> {
    page(|p, d| {
        d.resolve_frame(Timestamp::ZERO);
        d.get_client_bounding_rect(p.ids[id as usize]).map_or_else(|| vec![0.0; 4], |r| vec![r.x, r.y, r.width, r.height])
    })
}

#[op2]
#[string]
fn op_source(#[string] url: String) -> Option<String> {
    page(|p, _| p.mirror.read(&url).map(|bytes| String::from_utf8_lossy(&bytes).into_owned()))
}

#[op2]
#[string]
fn op_url() -> String {
    page(|p, _| p.mirror.url.clone())
}

#[op2(fast)]
fn op_page_log(#[string] line: &str) {
    eprintln!("page: {}", line.chars().take(300).collect::<String>());
}

deno_core::extension!(
    engine,
    ops = [op_near, op_kids, op_str, op_attribute_names, op_make, op_set, op_query, op_rect, op_source, op_url, op_page_log, op_eval],
    esm_entry_point = "ext:engine/dom.js",
    esm = [dir "js", "dom.js", "reflect.js"],
);

fn extensions() -> Vec<deno_core::Extension> {
    vec![
        deno_webidl::deno_webidl::init(),
        deno_web::deno_web::init(Arc::new(deno_web::BlobStore::default()), None, false, Default::default()),
        engine::init(),
    ]
}

fn fonts() -> parley::FontContext {
    use parley::fontique::{Collection, CollectionOptions, GenericFamily, SourceCache};
    let mut collection = Collection::new(CollectionOptions { shared: false, system_fonts: false });
    let mut all = vec![];
    for face in ["Regular", "Bold", "Italic", "BoldItalic"] {
        let bytes = std::fs::read(format!("/usr/share/fonts/liberation/LiberationSans-{face}.ttf")).unwrap();
        for (family, _) in collection.register_fonts(bytes.into(), None) {
            if !all.contains(&family) { all.push(family) }
        }
    }
    for generic in [GenericFamily::SansSerif, GenericFamily::Serif, GenericFamily::SystemUi, GenericFamily::Monospace] {
        collection.set_generic_families(generic, all.iter().copied());
    }
    parley::FontContext { collection, source_cache: SourceCache::default() }
}

extern "C" fn where_it_is(mut isolate: v8::UnsafeRawIsolatePtr, kept: *mut std::ffi::c_void) {
    let kept = unsafe { &*(kept as *const v8::Global<v8::Context>) };
    let isolate = unsafe { v8::Isolate::ref_from_raw_isolate_ptr_mut_unchecked(&mut isolate) };
    v8::scope!(handles, isolate);
    let context = v8::Local::new(handles, kept);
    let scope = &mut v8::ContextScope::new(handles, context);
    if let Some(trace) = v8::StackTrace::current_stack_trace(scope, 12) {
        for at in 0..trace.get_frame_count() {
            let Some(frame) = trace.get_frame(scope, at) else { continue };
            let name = frame.get_function_name(scope).map(|n| n.to_rust_string_lossy(scope)).unwrap_or_default();
            let script = frame.get_script_name(scope).map(|n| n.to_rust_string_lossy(scope)).unwrap_or_default();
            eprintln!("at {name} {script}:{}:{}", frame.get_line_number(), frame.get_column());
        }
    }
    std::process::exit(3);
}

/// The page's modules, from what was recorded.
struct Modules(Arc<Mirror>);

impl deno_core::ModuleLoader for Modules {
    fn resolve(&self, specifier: &str, referrer: &str, _: deno_core::ResolutionKind) -> deno_core::ModuleResolveResponse {
        deno_core::resolve_import(specifier, referrer).map_err(deno_error::JsErrorBox::from_err)
    }

    fn load(
        &self,
        specifier: &deno_core::ModuleSpecifier,
        _: Option<&deno_core::ModuleLoadReferrer>,
        _: deno_core::ModuleLoadOptions,
    ) -> deno_core::ModuleLoadResponse {
        deno_core::ModuleLoadResponse::Sync(match self.0.read(specifier.as_str()) {
            Some(bytes) => Ok(deno_core::ModuleSource::new(
                deno_core::ModuleType::JavaScript,
                deno_core::ModuleSourceCode::String(String::from_utf8_lossy(&bytes).into_owned().into()),
                specifier,
                None,
            )),
            None => Err(deno_error::JsErrorBox::generic(format!("not recorded: {specifier}"))),
        })
    }
}

async fn open(mirror: &Arc<Mirror>, snapshot: &'static [u8], fonts: &parley::FontContext) -> Result<String, String> {
    let source = String::from_utf8_lossy(&mirror.read(&mirror.url).ok_or("no page")?).into_owned();
    let mut doc = HtmlDocument::from_html(&source, DocumentConfig {
        viewport: Some(Viewport::new(1280, 720, 1.0, ColorScheme::Light)),
        font_ctx: Some(fonts.clone()),
        base_url: Some(mirror.url.clone()),
        net_provider: Some(Arc::new(Net(mirror.clone()))),
        html_parser_provider: Some(Arc::new(HtmlProvider)),
        ..Default::default()
    });
    let pointer: *mut BaseDocument = &mut *doc;
    let root = unsafe { &*pointer }.root_element().parent.unwrap();
    PAGE.set(Some(Page { doc: pointer, mirror: mirror.clone(), ids: vec![root], back: HashMap::from([(root, 0)]) }));
    let mut runtime = JsRuntime::new(RuntimeOptions {
        startup_snapshot: Some(snapshot),
        extensions: extensions(),
        module_loader: Some(Rc::new(Modules(mirror.clone()))),
        ..Default::default()
    });
    if let Ok(seconds) = std::env::var("HANG") {
        let kept = Box::into_raw(Box::new(runtime.main_context())) as usize;
        let handle = runtime.v8_isolate().thread_safe_handle();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(seconds.parse().unwrap()));
            handle.request_interrupt(where_it_is, kept as *mut std::ffi::c_void);
        });
    }
    if std::env::var_os("NOJS").is_none() {
        runtime.execute_script("start.js", "__start()").map_err(|e| e.to_string())?;
    } else {
        runtime.execute_script("start.js", "__start(false)").map_err(|e| e.to_string())?;
    }
    // Until the page's load event, then the 100 ms of quiet Chrome is left before its page is read
    let started = std::time::Instant::now();
    let mut loaded = None;
    while loaded.is_none_or(|at: std::time::Instant| at.elapsed() < Duration::from_millis(100)) {
        let run = runtime.run_event_loop(Default::default());
        match tokio::time::timeout(Duration::from_millis(10), run).await {
            Ok(Ok(())) if loaded.is_some() => break,
            Ok(Err(error)) => eprintln!("page: uncaught {}", error.to_string().chars().take(600).collect::<String>()),
            _ => {}
        }
        if loaded.is_none() {
            let ready = runtime.execute_script("ready.js", "document.readyState === 'complete'").map_err(|e| e.to_string())?;
            deno_core::scope!(scope, runtime);
            if v8::Local::new(scope, ready).is_true() || std::env::var_os("NOJS").is_some() {
                loaded = Some(std::time::Instant::now());
            }
        }
        if started.elapsed() > Duration::from_secs(5) { return Err("no load event in 5 s".into()) }
    }
    unsafe { &mut *pointer }.resolve_frame(Timestamp::ZERO);
    let dump = runtime.execute_script("dump.js", "__dump()").map_err(|e| e.to_string())?;
    let text = {
        deno_core::scope!(scope, runtime);
        v8::Local::new(scope, dump).to_rust_string_lossy(scope)
    };
    if let Ok(probe) = std::env::var("PROBE") {
        let answer = runtime.execute_script("probe.js", probe).map_err(|e| e.to_string())?;
        deno_core::scope!(scope, runtime);
        eprintln!("probe: {}", v8::Local::new(scope, answer).to_rust_string_lossy(scope));
    }
    {
        let fresh = FRESH.take();
        deno_core::scope!(scope, runtime);
        for (key, unbound) in fresh {
            if let Some(bytes) = v8::Local::new(scope, unbound).create_code_cache() {
                CACHE.with_borrow_mut(|cache| cache.insert(key, bytes.to_vec()));
            }
        }
    }
    drop(runtime);
    PAGE.set(None);
    Ok(text)
}

fn processor_ms() -> f64 {
    let stat = std::fs::read_to_string("/proc/self/stat").unwrap();
    let fields: Vec<&str> = stat[stat.rfind(')').unwrap() + 2..].split(' ').collect();
    (fields[11].parse::<f64>().unwrap() + fields[12].parse::<f64>().unwrap()) * 10.0
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let (dir, n): (String, usize) = (args[1].clone(), args[2].parse().unwrap());
    let manifest: serde_json::Value =
        serde_json::from_slice(&std::fs::read(format!("{dir}/manifest.json")).unwrap()).unwrap();
    let mirror = Arc::new(Mirror {
        dir: dir.clone(),
        url: manifest["url"].as_str().unwrap().to_owned(),
        files: manifest["files"].as_object().unwrap().clone(),
    });
    // Chrome is left the same 100 ms of quiet before its page is read
    v8::V8::set_flags_from_string(&std::env::var("FL").unwrap_or_default());
    let tokio = tokio::runtime::Builder::new_current_thread().enable_time().build().unwrap();
    let _inside = tokio.enter();
    let maker = JsRuntimeForSnapshot::new(RuntimeOptions { extensions: extensions(), ..Default::default() });
    let snapshot: &'static [u8] = Box::leak(maker.snapshot());
    let fonts = fonts();
    let text = tokio.block_on(open(&mirror, snapshot, &fonts)).unwrap();
    std::fs::write(format!("{dir}/engine.txt"), &text).unwrap();
    let before = processor_ms();
    for _ in 0..n {
        tokio.block_on(open(&mirror, snapshot, &fonts)).unwrap();
    }
    if n > 0 {
        println!("engine {} lines, processor {:.1} ms a page", text.lines().count(), (processor_ms() - before) / n as f64);
    }
}
