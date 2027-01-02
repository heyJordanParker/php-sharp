//! Runs a page's scripts in V8. What every page has, from `document` to `fetch`, is made once and kept as a snapshot, so a
//! page starts with all of it there. A compiled script is kept too, for each page that comes to the same process.

use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ffi::c_void;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{Arc, OnceLock};

use url::Url;

use crate::natives;
use crate::page::{Page, Turn, bind, current};

/// The page's side of the browser, in the order its parts need each other.
const SOURCES: [&str; 17] = [
    include_str!("js/events.js"),
    include_str!("js/standards.js"),
    include_str!("js/dom.js"),
    include_str!("js/animations.js"),
    include_str!("js/sheets.js"),
    include_str!("js/web.js"),
    include_str!("js/html.js"),
    include_str!("js/svg.js"),
    include_str!("js/formed.js"),
    include_str!("js/canvas.js"),
    include_str!("js/indexed.js"),
    include_str!("js/xpath.js"),
    include_str!("js/documents.js"),
    include_str!("js/editing.js"),
    include_str!("js/window.js"),
    include_str!("js/frames.js"),
    include_str!("js/input.js"),
];

/// The page's side of the browser as V8 keeps it, which the first process makes and each page's process reads.
static SNAPSHOT: OnceLock<Vec<u8>> = OnceLock::new();

thread_local! {
    /// The scripts that pages ran, ready to run in the next one.
    static READY: RefCell<HashMap<u64, v8::Global<v8::UnboundScript>>> = RefCell::default();
    /// The modules that pages ran as V8 compiled them, as a module itself belongs to one page.
    static MODULES: RefCell<HashMap<u64, Arc<[u8]>>> = RefCell::default();
    static REJECTED: RefCell<Vec<(v8::Global<v8::Promise>, v8::Global<v8::Value>)>> = const { RefCell::new(Vec::new()) };
}

/// Below this size a script compiles faster than its kept form is found.
const WORTH_KEEPING: usize = 1024;

/// Starts V8 and gives the page's side of the browser, made now when `made` holds none.
pub fn start_engine(made: Option<Vec<u8>>) -> &'static [u8] {
    // Most of a page's functions run a few times, which compiling them a second time costs more than it gives.
    v8::V8::set_flags_from_string("--invocation-count-for-maglev=4000 --single-threaded-gc --no-incremental-marking --initial-heap-size=64 --no-flush-bytecode --max-lazy --wasm-lazy-compilation --no-wasm-tier-up --stack-size=3900");
    let platform = v8::new_unprotected_default_platform(1, false).make_shared();
    v8::V8::initialize_platform(platform);
    v8::V8::initialize();
    SNAPSHOT.get_or_init(|| made.unwrap_or_else(snapshot))
}

fn references() -> Cow<'static, [v8::ExternalReference]> {
    natives::all().into_iter().map(|(_, function)| v8::ExternalReference { function }).collect::<Vec<_>>().into()
}

fn snapshot() -> Vec<u8> {
    let mut isolate = v8::Isolate::snapshot_creator(Some(references()), None);
    {
        v8::scope!(let handles, &mut isolate);
        let context = v8::Context::new(handles, v8::ContextOptions::default());
        {
            let scope = &mut v8::ContextScope::new(handles, context);
            let native = v8::Object::new(scope);
            for (name, function) in natives::all() {
                let made = v8::FunctionTemplate::new_raw(scope, function);
                let made = made.get_function(scope).expect("V8 makes a function of each native");
                let name = text(scope, name);
                native.set(scope, name.into(), made.into());
            }
            let whole = format!("(function (native) {{\n\"use strict\";\n{}\n}})", SOURCES.join("\n"));
            v8::tc_scope!(let caught, scope);
            let source = text(caught, &whole);
            let origin = origin(caught, OWN, 1, false);
            let made = v8::Script::compile(caught, source, Some(&origin)).and_then(|script| script.run(caught));
            let ran = made
                .and_then(|made| v8::Local::<v8::Function>::try_from(made).ok())
                .and_then(|made| {
                    let nothing = v8::undefined(caught).into();
                    made.call(caught, nothing, &[native.into()])
                });
            if ran.is_none() {
                let why = caught.exception().map(|error| told(caught, error)).unwrap_or_default();
                // A snapshot that isn't finished can't be dropped, so this ends the program at once.
                eprintln!("browser-engine: the page's own scripts fail: {why}");
                std::process::exit(1);
            }
        }
        handles.set_default_context(context);
    }
    isolate.create_blob(v8::FunctionCodeHandling::Keep).expect("V8 writes the snapshot").to_vec()
}

/// How much memory the scripts of a page can take.
const MEMORY: usize = 1 << 30;

thread_local! {
    static HANDLE: RefCell<Option<v8::IsolateHandle>> = const { RefCell::new(None) };
    static FULL: Cell<bool> = const { Cell::new(false) };
}

/// Ends the script that takes more than that, with room for V8 to end it in, where V8 would end the process.
unsafe extern "C" fn on_full(_: *mut c_void, now: usize, _: usize) -> usize {
    FULL.set(true);
    HANDLE.with_borrow(|handle| handle.as_ref().is_some_and(v8::IsolateHandle::terminate_execution));
    now + (MEMORY >> 2)
}

const TOOK_ALL: &str = "a script of the page took more than a gigabyte of memory.";
const NEVER_STOPPED: &str = "a script of the page ran for 20 seconds and never stopped.";

/// Why V8 ended a script.
pub fn ended() -> String {
    if FULL.take() { TOOK_ALL } else { NEVER_STOPPED }.to_owned()
}

pub fn was_ended(why: &str) -> bool {
    why.contains(TOOK_ALL) || why.contains(NEVER_STOPPED)
}

pub fn new_isolate() -> v8::OwnedIsolate {
    let blob: &'static [u8] = SNAPSHOT.get().expect("V8 started");
    let params = v8::CreateParams::default()
        .snapshot_blob(blob.into())
        .external_references(references())
        .heap_limits(0, MEMORY);
    let mut isolate = v8::Isolate::new(params);
    // A page that waits would stand still for good, so V8 refuses it, as it does in Chrome.
    isolate.set_allow_atomics_wait(false);
    isolate.add_near_heap_limit_callback(on_full, std::ptr::null_mut());
    HANDLE.set(Some(isolate.thread_safe_handle()));
    isolate.set_microtasks_policy(v8::MicrotasksPolicy::Explicit);
    isolate.set_promise_reject_callback(on_reject);
    isolate.set_host_import_module_dynamically_callback(on_import);
    isolate.set_host_initialize_import_meta_object_callback(on_meta);
    isolate.set_capture_stack_trace_for_uncaught_exceptions(true, 10);
    isolate
}

pub fn text<'s>(scope: &v8::PinScope<'s, '_>, text: &str) -> v8::Local<'s, v8::String> {
    v8::String::new(scope, text).unwrap_or_else(|| v8::String::empty(scope))
}

/// What V8 calls the page's side of the browser, whose lines say nothing to who wrote the page.
const OWN: &str = "browser-engine";

/// A failure without the browser's own lines.
pub fn without_own(told: &str) -> String {
    told.lines().filter(|line| !(line.trim_start().starts_with("at ") && line.contains(OWN))).collect::<Vec<_>>().join("\n")
}

/// What a failed script says, with the lines it came through.
pub fn told(scope: &v8::PinScope, error: v8::Local<v8::Value>) -> String {
    let stack = v8::Local::<v8::Object>::try_from(error).ok().and_then(|object| {
        let name = text(scope, "stack");
        object.get(scope, name.into()).filter(|stack| stack.is_string())
    });
    without_own(&stack.unwrap_or(error).to_rust_string_lossy(scope))
}

fn origin<'s>(scope: &v8::PinScope<'s, '_>, url: &str, line: i32, is_module: bool) -> v8::ScriptOrigin<'s> {
    let name = text(scope, url);
    v8::ScriptOrigin::new(scope, name.into(), line - 1, 0, false, 0, None, false, false, is_module, None)
}

fn key(code: &str, url: &str, line: i32) -> u64 {
    let mut hasher = DefaultHasher::new();
    (code, url, line).hash(&mut hasher);
    hasher.finish()
}

/// Runs a script of the page. An error it throws stays with the caller's scope.
pub fn run<'s>(scope: &mut v8::PinScope<'s, '_>, code: &str, url: &str, line: i32) -> Option<v8::Local<'s, v8::Value>> {
    if code.len() < WORTH_KEEPING {
        let source = text(scope, code);
        let origin = origin(scope, url, line, false);
        return v8::Script::compile(scope, source, Some(&origin))?.run(scope);
    }
    let key = key(code, url, line);
    if let Some(ready) = READY.with_borrow(|all| all.get(&key).cloned()) {
        let script = v8::Local::new(scope, ready);
        return script.bind_to_current_context(scope).run(scope);
    }
    let source = text(scope, code);
    let origin = origin(scope, url, line, false);
    let mut source = v8::script_compiler::Source::new(source, Some(&origin));
    let how = v8::script_compiler::CompileOptions::NoCompileOptions;
    let script = v8::script_compiler::compile_unbound_script(scope, &mut source, how, v8::script_compiler::NoCacheReason::NoReason)?;
    READY.with_borrow_mut(|all| all.insert(key, v8::Global::new(scope, script)));
    script.bind_to_current_context(scope).run(scope)
}

// ---- Modules

fn throw(scope: &v8::PinScope, message: &str) {
    let message = text(scope, message);
    let error = v8::Exception::type_error(scope, message);
    scope.throw_exception(error);
}

/// Where a module's `import` leads: through the page's import map, or relative to the module.
fn resolved(specifier: &str, from: &str) -> Option<String> {
    let page = current()?;
    for (scope, names) in &page.import_scopes {
        if from.starts_with(scope.as_str())
            && let Some(url) = mapped(names, specifier)
        {
            return Some(url);
        }
    }
    if let Some(url) = mapped(&page.imports, specifier) {
        return Some(url);
    }
    if let Ok(url) = Url::parse(specifier) {
        return Some(url.into());
    }
    let relative = specifier.starts_with('/') || specifier.starts_with("./") || specifier.starts_with("../");
    relative.then(|| Url::parse(from).ok()?.join(specifier).ok()).flatten().map(Into::into)
}

fn mapped(names: &[(String, String)], specifier: &str) -> Option<String> {
    names.iter().find_map(|(name, url)| {
        if name == specifier {
            return Some(url.clone());
        }
        specifier.strip_prefix(name.as_str()).filter(|_| name.ends_with('/')).map(|rest| format!("{url}{rest}"))
    })
}

/// Reads the page's import map, whose addresses are relative to `base`.
pub fn read_import_map(json: &str, base: &str) -> Result<(), String> {
    let page = current().ok_or("no page is open")?;
    let map: serde_json::Value = serde_json::from_str(json).map_err(|error| format!("the import map is no JSON: {error}"))?;
    let base = Url::parse(base).map_err(|error| error.to_string())?;
    let read = |names: Option<&serde_json::Value>| {
        let mut all: Vec<(String, String)> = names
            .and_then(serde_json::Value::as_object)
            .into_iter()
            .flatten()
            .filter_map(|(name, url)| Some((name.clone(), base.join(url.as_str()?).ok()?.into())))
            .collect();
        // The longest name wins.
        all.sort_by_key(|(name, _)| std::cmp::Reverse(name.len()));
        all
    };
    page.imports = read(map.get("imports"));
    let scopes = map.get("scopes").and_then(serde_json::Value::as_object);
    page.import_scopes = scopes
        .into_iter()
        .flatten()
        .filter_map(|(scope, names)| Some((base.join(scope).ok()?.into(), read(Some(names)))))
        .collect();
    page.import_scopes.sort_by_key(|(scope, _)| std::cmp::Reverse(scope.len()));
    Ok(())
}

/// Compiles a module with everything it imports. Throws where one of them can't be had.
fn load<'s>(scope: &mut v8::PinScope<'s, '_>, url: &str, source: Option<&str>) -> Option<v8::Local<'s, v8::Module>> {
    if source.is_none()
        && let Some(known) = current()?.modules.get(url).cloned()
    {
        return Some(v8::Local::new(scope, known));
    }
    let fetched;
    let code = match source {
        Some(code) => code,
        None => {
            let page = current()?;
            let from = page.url.to_string();
            let answer = page.app().request("GET", url, &[], &[], "script", &from).filter(|answer| answer.status < 400);
            let Some(answer) = answer else {
                throw(scope, &format!("Failed to fetch dynamically imported module: {url}"));
                return None;
            };
            fetched = String::from_utf8_lossy(&answer.bytes).into_owned();
            &fetched
        }
    };
    let key = key(code, url, 0);
    let text = text(scope, code);
    let origin = origin(scope, url, 1, true);
    let old = (code.len() >= WORTH_KEEPING).then(|| MODULES.with_borrow(|all| all.get(&key).cloned())).flatten();
    let module = match &old {
        Some(old) => {
            let data = v8::script_compiler::CachedData::new(old);
            let mut source = v8::script_compiler::Source::new_with_cached_data(text, Some(&origin), data);
            let how = v8::script_compiler::CompileOptions::ConsumeCodeCache;
            v8::script_compiler::compile_module2(scope, &mut source, how, v8::script_compiler::NoCacheReason::NoReason)
        }
        None => {
            let mut source = v8::script_compiler::Source::new(text, Some(&origin));
            v8::script_compiler::compile_module(scope, &mut source)
        }
    }?;
    let page = current()?;
    page.module_urls.insert(module.get_identity_hash().get(), url.to_owned());
    if source.is_none() {
        page.modules.insert(url.to_owned(), v8::Global::new(scope, module));
    }
    if old.is_none() && code.len() >= WORTH_KEEPING {
        page.fresh_modules.push((key, v8::Global::new(scope, module)));
    }
    let requests = module.get_module_requests();
    for at in 0..requests.length() {
        let request = requests.get(scope, at).and_then(|one| v8::Local::<v8::ModuleRequest>::try_from(one).ok())?;
        let specifier = request.get_specifier().to_rust_string_lossy(scope);
        let Some(next) = resolved(&specifier, url) else {
            throw(scope, &format!("Failed to resolve module specifier \"{specifier}\""));
            return None;
        };
        load(scope, &next, None)?;
    }
    Some(module)
}

fn on_resolve<'s>(
    context: v8::Local<'s, v8::Context>,
    specifier: v8::Local<'s, v8::String>,
    _: v8::Local<'s, v8::FixedArray>,
    from: v8::Local<'s, v8::Module>,
) -> Option<v8::Local<'s, v8::Module>> {
    v8::callback_scope!(unsafe scope, context);
    let _turn = Turn::called_by(scope);
    let specifier = specifier.to_rust_string_lossy(scope);
    let page = current()?;
    let from = page.module_urls.get(&from.get_identity_hash().get())?;
    let module = page.modules.get(&resolved(&specifier, from)?)?.clone();
    Some(v8::Local::new(scope, module))
}

/// Runs a module, and gives the promise of its end.
pub fn run_module<'s>(
    scope: &mut v8::PinScope<'s, '_>,
    url: &str,
    source: Option<&str>,
) -> Option<(v8::Local<'s, v8::Module>, v8::Local<'s, v8::Promise>)> {
    let module = load(scope, url, source)?;
    if module.get_status() == v8::ModuleStatus::Uninstantiated {
        module.instantiate_module(scope, on_resolve)?;
    }
    let value = module.evaluate(scope)?;
    for (key, fresh) in std::mem::take(&mut current()?.fresh_modules) {
        let fresh = v8::Local::new(scope, fresh);
        if let Some(made) = fresh.get_unbound_module_script(scope).create_code_cache() {
            MODULES.with_borrow_mut(|all| all.insert(key, made.to_vec().into()));
        }
    }
    Some((module, v8::Local::<v8::Promise>::try_from(value).ok()?))
}

/// Calls `run`, and turns what it throws into a promise that failed.
pub fn promised<'s>(
    scope: &mut v8::PinScope<'s, '_>,
    run: impl FnOnce(&mut v8::PinScope<'s, '_>) -> Option<v8::Local<'s, v8::Promise>>,
) -> Option<v8::Local<'s, v8::Promise>> {
    let error = {
        v8::tc_scope!(let caught, scope);
        if let Some(promise) = run(caught) {
            return Some(promise);
        }
        caught.exception()?
    };
    let resolver = v8::PromiseResolver::new(scope)?;
    resolver.reject(scope, error);
    Some(resolver.get_promise(scope))
}

fn on_import<'s>(
    scope: &mut v8::PinScope<'s, '_>,
    _: v8::Local<'s, v8::Data>,
    from: v8::Local<'s, v8::Value>,
    specifier: v8::Local<'s, v8::String>,
    _: v8::Local<'s, v8::FixedArray>,
) -> Option<v8::Local<'s, v8::Promise>> {
    let _turn = Turn::called_by(scope);
    let specifier = specifier.to_rust_string_lossy(scope);
    let from = from.to_rust_string_lossy(scope);
    promised(scope, |scope| {
        let Some(url) = resolved(&specifier, &from) else {
            throw(scope, &format!("Failed to resolve module specifier '{specifier}'"));
            return None;
        };
        let (module, done) = run_module(scope, &url, None)?;
        let given = |_: &mut v8::PinScope, args: v8::FunctionCallbackArguments, mut rv: v8::ReturnValue| {
            rv.set(args.data());
        };
        let space = module.get_module_namespace();
        let then = v8::Function::builder(given).data(space).build(scope)?;
        done.then(scope, then)
    })
}

unsafe extern "C" fn on_meta(
    context: v8::Local<v8::Context>,
    module: v8::Local<v8::Module>,
    meta: v8::Local<v8::Object>,
) {
    v8::callback_scope!(unsafe scope, context);
    let _turn = Turn::called_by(scope);
    let url = current().and_then(|page| page.module_urls.get(&module.get_identity_hash().get()).cloned());
    let (name, url) = (text(scope, "url"), text(scope, &url.unwrap_or_default()));
    meta.set(scope, name.into(), url.into());
}

// ---- Promises nobody handles

unsafe extern "C" fn on_reject(message: v8::PromiseRejectMessage) {
    v8::callback_scope!(unsafe scope, &message);
    let promise = v8::Global::new(scope, message.get_promise());
    match message.get_event() {
        v8::PromiseRejectEvent::PromiseRejectWithNoHandler => {
            let value = message.get_value().unwrap_or_else(|| v8::undefined(scope).into());
            let value = v8::Global::new(scope, value);
            REJECTED.with_borrow_mut(|all| all.push((promise, value)));
        }
        v8::PromiseRejectEvent::PromiseHandlerAddedAfterReject => {
            REJECTED.with_borrow_mut(|all| all.retain(|(one, _)| *one != promise));
        }
        _ => {}
    }
}

/// Runs what waits for promises, then tells the page of each one that failed with nobody listening.
pub fn microtasks(scope: &mut v8::PinScope, native: v8::Local<v8::Object>) {
    for _ in 0..8 {
        scope.perform_microtask_checkpoint();
        let rejected = REJECTED.take();
        if rejected.is_empty() {
            return;
        }
        let name = text(scope, "reject");
        let reject = native.get(scope, name.into()).and_then(|one| v8::Local::<v8::Function>::try_from(one).ok());
        let Some(reject) = reject else { return };
        for (promise, value) in rejected {
            let (promise, value) = (v8::Local::new(scope, promise), v8::Local::new(scope, value));
            reject.call(scope, native.into(), &[promise.into(), value]);
        }
    }
}

/// Opens a world of scripts for a new page, and gives it with the object the browser calls.
pub fn new_world(handles: &mut v8::PinScope<'_, '_, ()>, page: &mut Page) -> (v8::Global<v8::Context>, v8::Global<v8::Object>) {
    let context = v8::Context::new(handles, v8::ContextOptions::default());
    // What one page may do with another is decided in src/js/frames.js, by their addresses.
    context.set_security_token(v8::undefined(handles).into());
    bind(context, page);
    let scope = &mut v8::ContextScope::new(handles, context);
    let global = context.global(scope);
    let name = text(scope, "__page");
    let page = global.get(scope, name.into()).and_then(|page| page.to_object(scope)).expect("the snapshot has the page");
    global.delete(scope, name.into());
    (v8::Global::new(scope, context), v8::Global::new(scope, page))
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::SOURCES;

    /// The parts share one scope, where a second function of a name takes the place of the first without a word.
    #[test]
    fn each_function_of_the_pages_side_has_a_name_of_its_own() {
        let functions = SOURCES.iter().flat_map(|source| source.lines()).filter_map(|line| line.strip_prefix("async ").unwrap_or(line).strip_prefix("function "));
        let names = functions.filter_map(|rest| rest.split('(').next());
        let mut seen = HashSet::new();
        let twice: Vec<_> = names.filter(|name| !seen.insert(*name)).collect();
        assert!(twice.is_empty(), "declared twice: {twice:?}");
    }
}
