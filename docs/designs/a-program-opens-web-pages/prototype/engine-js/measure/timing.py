# Writes a copy of the engine that says where one page's processor time goes. Measuring only.
import pathlib, re, sys
src = pathlib.Path(sys.argv[1]); s = src.read_text()
head = '''
#[repr(C)] struct Spec { sec: i64, nsec: i64 }
unsafe extern "C" { fn clock_gettime(id: i32, spec: *mut Spec) -> i32; }
fn cpu(id: i32) -> f64 { let mut t = Spec { sec: 0, nsec: 0 }; unsafe { clock_gettime(id, &mut t) }; t.sec as f64 * 1e3 + t.nsec as f64 / 1e6 }
thread_local! { static TIMES: RefCell<std::collections::BTreeMap<&'static str, (u64, f64)>> = RefCell::default(); }
struct Timed(&'static str, f64);
impl Drop for Timed { fn drop(&mut self) { let spent = cpu(3) - self.1; TIMES.with_borrow_mut(|t| { let e = t.entry(self.0).or_default(); e.0 += 1; e.1 += spent; }) } }
fn timed(name: &'static str) -> Timed { Timed(name, cpu(3)) }
struct Mirror {'''
s = s.replace('struct Mirror {', head, 1)
def put(old, new, count=1):
    global s
    assert s.count(old) >= count, old
    s = s.replace(old, new, count)
# every DOM op, whole
for name in ['op_near','op_kids','op_str','op_attribute_names','op_make','op_set','op_query','op_rect','op_source']:
    i = s.index(f'fn {name}('); j = s.index('{\n', i) + 2
    s = s[:j] + f'    let _t = timed("{name}");\n' + s[j:]
put('d.resolve_frame(Timestamp::ZERO);\n        d.get_client', '{ let _t = timed("layout asked by script"); d.resolve_frame(Timestamp::ZERO); }\n        d.get_client')
put('let compiled = v8::script_compiler::compile_unbound_script(tc, &mut source, options, reason);', 'let compiled = { let _t = timed("compile classic scripts"); v8::script_compiler::compile_unbound_script(tc, &mut source, options, reason) };')
put('unbound.bind_to_current_context(tc).run(tc)))', '{ let _t = timed("run classic scripts (ops inside)"); unbound.bind_to_current_context(tc).run(tc) }))')
put('let mut doc = HtmlDocument::from_html(', 'let whole = timed("whole page");\n    let parsing = timed("parse HTML and its stylesheets");\n    let mut doc = HtmlDocument::from_html(')
put('let pointer: *mut BaseDocument = &mut *doc;', 'drop(parsing);\n    let pointer: *mut BaseDocument = &mut *doc;')
put('let mut runtime = JsRuntime::new(', 'let booting = timed("new V8 isolate from snapshot");\n    let mut runtime = JsRuntime::new(')
put('if let Ok(seconds) = std::env::var("HANG")', 'drop(booting);\n    if let Ok(seconds) = std::env::var("HANG")')
put('if std::env::var_os("NOJS").is_none() {\n        runtime', 'let starting = timed("start.js and event loop (scripts inside)");\n    if std::env::var_os("NOJS").is_none() {\n        runtime')
put('unsafe { &mut *pointer }.resolve_frame(Timestamp::ZERO);', 'drop(starting);\n    { let _t = timed("last style and layout"); unsafe { &mut *pointer }.resolve_frame(Timestamp::ZERO); }\n    let dumping = timed("read the page out");')
put('if let Ok(probe)', 'drop(dumping);\n    if let Ok(probe)')
put('drop(runtime);\n    PAGE.set(None);', '{ let _t = timed("drop isolate"); drop(runtime); }\n    { let _t = timed("drop document"); PAGE.set(None); drop(doc); }\n    drop(whole);')
put('let before = processor_ms();', 'TIMES.with_borrow_mut(|t| t.clear());\n    let before = processor_ms();\n    let (main_before, all_before) = (cpu(3), cpu(2));')
put('println!("engine {} lines', 'println!("main thread {:.1} ms, all threads {:.1} ms", (cpu(3) - main_before) / n as f64, (cpu(2) - all_before) / n as f64);\n        TIMES.with_borrow(|t| for (name, (count, ms)) in t { println!("{:8.1} ms {:7} x  {name}", ms / n as f64, count / n as u64) });\n        println!("engine {} lines')
pathlib.Path(sys.argv[2]).write_text(s)
# Under valgrind a page takes minutes, so the load limit is raised
s = pathlib.Path(sys.argv[2]).read_text()
assert 'Duration::from_secs(5) {' in s
pathlib.Path(sys.argv[2]).write_text(s.replace('Duration::from_secs(5) {', 'Duration::from_secs(900) {'))

# Two tries behind switches: LATE takes the code cache after the page loaded, CLEAN lays out only after a change
s = pathlib.Path(sys.argv[2]).read_text()
s = s.replace('thread_local! { static TIMES:', 'thread_local! { static LATER: RefCell<Vec<(String, v8::Global<v8::UnboundScript>)>> = RefCell::default(); static DIRTY: std::cell::Cell<bool> = const { std::cell::Cell::new(true) }; }\nfn on(name: &str) -> bool { std::env::var_os(name).is_some() }\nthread_local! { static TIMES:')
put('if kept.is_none() && let Some(bytes) = unbound.create_code_cache() {', 'if kept.is_none() && on("LATE") { LATER.with_borrow_mut(|l| l.push((key, v8::Global::new(tc, unbound)))); }\n            else if kept.is_none() && let Some(bytes) = unbound.create_code_cache() {')
put('{ let _t = timed("drop isolate");', '{\n        let later = LATER.take();\n        deno_core::scope!(scope, runtime);\n        for (key, unbound) in later { if let Some(bytes) = v8::Local::new(scope, unbound).create_code_cache() { CACHE.with_borrow_mut(|c| c.insert(key, bytes.to_vec())); } }\n    }\n    { let _t = timed("drop isolate");')
put('{ let _t = timed("layout asked by script"); d.resolve_frame(Timestamp::ZERO); }', 'if !on("CLEAN") || DIRTY.replace(false) { let _t = timed("layout asked by script"); d.resolve_frame(Timestamp::ZERO); }')
for name in ['op_make', 'op_set']:
    put(f'let _t = timed("{name}");', f'let _t = timed("{name}");\n    DIRTY.set(true);')
put('PAGE.set(Some(Page {', 'DIRTY.set(true);\n    PAGE.set(Some(Page {')
pathlib.Path(sys.argv[2]).write_text(s)
