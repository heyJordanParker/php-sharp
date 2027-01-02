//! Does what a test asks of its visitor. Each call ends with the page at rest, and a call that can't be done says why in
//! terms of the page.

use std::io::ErrorKind;
use std::os::unix::net::UnixStream;

use blitz_dom::NodeId;
use serde_json::{Value, json};
use url::Url;

use crate::locate::{Step, described};
use crate::page::{self, App, Fetched, Leave, Open, Page, Turn, from_base64};
use crate::visitor::{Entry, Visitor};
use crate::wire::{Call, Command, Reply, Wire};
use crate::{canvas, fonts, natives, picture, scripts, watch};

/// How long a page may keep a call, on the page's own time.
const OPENING: f64 = 30_000.0;
const ACTING: f64 = 5_000.0;
/// How long a call waits for an element on the page's own time.
const WAITING: f64 = 30_000.0;

/// Why an element can't be used: not yet, or whatever happens.
enum Not {
    Yet(String),
    Ever(String),
}

/// An element where a person's pointer meets it: in the page it is in, and in the window.
#[derive(Clone, Copy)]
struct Met {
    id: NodeId,
    x: f64,
    y: f64,
    window_x: f64,
    window_y: f64,
}

/// Brings a point of a frame's page into view in every page around it, and gives where the window shows it. Where
/// something lies over the frame, it says what.
fn meet_frames(page: &mut Page, x: f64, y: f64, place: &str, force: bool) -> Result<(f64, f64), Option<String>> {
    let Some((holder, node)) = page.frame() else { return Ok((x, y)) };
    let _turn = Turn::of(holder);
    natives::bring_into_view(node, place, "nearest");
    let [left, top, ..] = holder.frame_box(node);
    let (x, y) = (left + x, top + y);
    let hit = natives::at_point(x, y);
    if !force && !hit.first().is_some_and(|first| *first == node) {
        return Err(hit.first().map(|first| holder.finder().described(*first)));
    }
    meet_frames(holder, x, y, place, force)
}

pub struct Session {
    // The page goes before the isolate it lives in.
    open: Option<Open>,
    /// The frame the call found its element in, or `None` for the open page itself.
    within: Option<i32>,
    isolate: v8::OwnedIsolate,
    app: Box<App>,
    watched: watch::Watched,
    /// Whether a fault or a script that had to be ended left something behind.
    is_broken: bool,
}

/// An argument of a page's own function.
enum Given<'a> {
    Number(f64),
    Node(NodeId),
    Text(&'a str),
    Maybe(Option<&'a str>),
    Texts(&'a [String]),
    Files(Vec<Vec<u8>>),
}

/// What one visitor after another uses: V8, with the scripts it compiled.
pub struct Browser {
    session: Option<Session>,
}

impl Browser {
    pub fn new() -> Self {
        Self { session: None }
    }

    /// Serves a visitor until the test is gone, and says whether the next one can come.
    pub fn serve(&mut self, stream: UnixStream) -> std::io::Result<bool> {
        let (isolate, watched) = match self.session.take() {
            Some(session) => session.leave(),
            None => {
                let isolate = scripts::new_isolate();
                let watched = watch::watch(isolate.thread_safe_handle());
                (isolate, watched)
            }
        };
        blitz_dom::start_anew();
        let session = self.session.insert(Session::new(stream, isolate, watched));
        match session.serve() {
            Ok(()) => {}
            // A test that ends while its page still asks for something closes the socket.
            Err(error) if matches!(error.kind(), ErrorKind::BrokenPipe | ErrorKind::ConnectionReset | ErrorKind::UnexpectedEof) => {}
            Err(error) => return Err(error),
        }
        session.shut();
        Ok(!session.is_broken)
    }
}

impl Session {
    fn new(stream: UnixStream, isolate: v8::OwnedIsolate, watched: watch::Watched) -> Self {
        let app = App {
            wire: Wire::new(stream),
            visitor: Visitor::default(),
            origin: String::new(),
            public: None,
            now: 0.0,
            seed: 0,
            size: (1280, 720),
            refused: None,
            accepts_dialogs: false,
            dialog_text: None,
            broken: None,
            watched: watched.clone(),
            fonts: fonts::all(),
            canvases: canvas::Canvases::default(),
            frames: Vec::new(),
            closed: Vec::new(),
        };
        Self { open: None, within: None, isolate, app: Box::new(app), watched, is_broken: false }
    }

    /// Gives back what the next visitor can use.
    fn leave(self) -> (v8::OwnedIsolate, watch::Watched) {
        (self.isolate, self.watched)
    }

    /// Answers the test until it is gone.
    pub fn serve(&mut self) -> std::io::Result<()> {
        while let Some(message) = self.app.wire.read()? {
            let call: Call = serde_json::from_slice(&message.json)?;
            self.watched.start();
            let result = crate::broken::caught(|| self.answer(call, message.bytes));
            self.is_broken |= result.as_ref().is_err_and(|why| why.starts_with("PHP#'s browser broke") || scripts::was_ended(why));
            if result.as_ref().is_err_and(|why| why.starts_with("PHP#'s browser broke")) {
                // What broke may be half done, so the page goes.
                let _ = crate::broken::caught(|| Ok(self.shut()));
            }
            self.watched.stop();
            if let Some(broken) = self.app.broken.take() {
                return Err(broken);
            }
            let url = self.open.as_ref().map_or_else(String::new, |open| open.page.url.to_string());
            let now = self.app.now;
            match result {
                Ok((value, bytes)) => self.app.wire.send(&Reply::Done { now, url: &url, value }, &bytes)?,
                Err(error) => self.app.wire.send(&Reply::Failed { now, url: &url, error }, &[])?,
            }
        }
        Ok(())
    }

    /// Takes the page off the screen, with the frames in it.
    fn shut(&mut self) {
        self.within = None;
        self.app.frames.clear();
        self.app.closed.clear();
        self.app.canvases = canvas::Canvases::default();
        self.open = None;
    }

    fn answer(&mut self, call: Call, bytes: Vec<u8>) -> Result<(Value, Vec<u8>), String> {
        self.within = None;
        self.app.closed.clear();
        let reads = matches!(
            call.command,
            Command::Read { .. } | Command::All { .. } | Command::Page { .. } | Command::Wait { .. } | Command::WaitUrl { .. }
        );
        let before = match &mut self.open {
            Some(open) if !reads => std::mem::take(&mut open.page.notes),
            _ => Vec::new(),
        };
        if matches!(call.command, Command::Visit { .. }) {
            self.shut();
        }
        let done = self.caught_up(call.now).and_then(|()| self.run(call.command, bytes, call.now));
        let refused = self.app.refused.take();
        let lacks = self.open.as_mut().map(|open| std::mem::take(&mut open.page.lacks)).unwrap_or_default();
        if let Some(why) = refused {
            return Err(why);
        }
        if let Some(lack) = lacks.first() {
            return Err(format!("the page uses {lack}, which PHP#'s browser doesn't have."));
        }
        done.map_err(|why| {
            let mut told = why;
            let page = self.open.as_ref().map(|open| &open.page);
            let notes = page.map(|page| page.notes.as_slice()).unwrap_or_default();
            for note in before.iter().chain(notes) {
                told.push_str(&format!("\n{note}"));
            }
            for gap in page.iter().flat_map(|page| &page.gaps) {
                told.push_str(&format!("\n{gap}"));
            }
            for error in page.iter().flat_map(|page| page.errors.iter().take(3)) {
                told.push_str(&format!("\na script of the page failed: {error}"));
            }
            told
        })
    }

    /// Moves the page to the test's time.
    fn caught_up(&mut self, now: f64) -> Result<(), String> {
        if self.open.is_none() {
            self.app.now = self.app.now.max(now);
        } else if now > self.app.now {
            self.call("advance", &[Given::Number(now)])?;
            self.rest(ACTING)?;
        }
        Ok(())
    }

    fn run(&mut self, command: Command, bytes: Vec<u8>, now: f64) -> Result<(Value, Vec<u8>), String> {
        let mut out = Vec::new();
        let value = match command {
            Command::Visit { origin, public, seed, width, height } => {
                let app = &mut *self.app;
                app.visitor = Visitor::default();
                app.origin = origin;
                app.public = public.map(Into::into);
                (app.now, app.seed, app.size) = (now, seed, (width, height));
                (app.accepts_dialogs, app.dialog_text, app.refused) = (false, None, None);
                Value::Null
            }
            Command::Open { url } => {
                let from = self.open.as_ref().map_or_else(|| self.app.origin.clone(), |open| open.page.url.to_string());
                let url = Url::parse(&from).and_then(|base| base.join(&url)).map_err(|_| format!("`{url}` is no address"))?;
                self.go(url, None, false)?;
                self.rest(OPENING)?;
                Value::Null
            }
            Command::Reload => self.and_rest(|this| this.follow(Leave::Reload))?,
            Command::Back => self.and_rest(|this| this.call("go", &[Given::Number(-1.0)]).map(drop))?,
            Command::Forward => self.and_rest(|this| this.call("go", &[Given::Number(1.0)]).map(drop))?,
            Command::Rest => self.and_rest(|_| Ok(()))?,
            Command::Resize { width, height } => {
                self.app.size = (width, height);
                self.and_rest(|this| {
                    let Some(open) = &mut this.open else { return Ok(()) };
                    open.page.resize(width, height);
                    this.call("input.resized", &[]).map(drop)
                })?
            }
            Command::Click { at, button, count, held, force } => {
                let Met { window_x: x, window_y: y, .. } = self.reach(&at, force)?;
                self.and_rest(|this| {
                    for key in &held {
                        this.call("input.keyDown", &[Given::Text(key)])?;
                    }
                    this.call("input.move", &[Given::Number(x), Given::Number(y)])?;
                    for number in 1..=count {
                        let what = [Given::Number(button.into()), Given::Number(number.into())];
                        this.call("input.down", &what)?;
                        this.call("input.up", &what)?;
                    }
                    for key in held.iter().rev() {
                        this.call("input.keyUp", &[Given::Text(key)])?;
                    }
                    Ok(())
                })?
            }
            Command::Hover { at } => {
                let Met { window_x: x, window_y: y, .. } = self.reach(&at, false)?;
                self.and_rest(|this| this.call("input.move", &[Given::Number(x), Given::Number(y)]).map(drop))?
            }
            Command::Fill { at, text } => {
                let id = self.field(&at)?;
                self.and_rest(|this| this.call_here("input.fill", &[Given::Node(id), Given::Text(&text)]).map(drop))?
            }
            Command::Type { at, text } => {
                let id = self.usable(&at, "focused")?;
                self.and_rest(|this| {
                    this.call_here("input.focus", &[Given::Node(id)])?;
                    this.call_here("input.type", &[Given::Text(&text)]).map(drop)
                })?
            }
            Command::Press { at, key } => {
                if let Some(at) = at {
                    let id = self.usable(&at, "focused")?;
                    self.call_here("input.focus", &[Given::Node(id)])?;
                }
                self.and_rest(|this| this.call("input.key", &[Given::Text(&key)]).map(drop))?
            }
            Command::Check { at, on } => self.check(&at, on)?,
            Command::Select { at, values } => {
                let id = self.usable(&at, "chosen from")?;
                let told = self.wait_for(WAITING, |this| {
                    let told = this.call_here("input.select", &[Given::Node(id), Given::Texts(&values)]).map_err(Not::Ever)?;
                    told.as_str().map_or(Ok(()), |why| Err(Not::Yet(format!("{} has {why}.", described(&at)))))
                });
                told?;
                self.rest(ACTING)?;
                Value::Null
            }
            Command::Files { at, names, types, sizes } => {
                let id = self.one(&at)?;
                let mut rest = bytes.as_slice();
                let mut files = Vec::new();
                for size in sizes {
                    let (file, more) = rest.split_at_checked(size).ok_or("a file came cut off")?;
                    files.push(file.to_vec());
                    rest = more;
                }
                self.and_rest(|this| {
                    let what = [Given::Node(id), Given::Texts(&names), Given::Texts(&types), Given::Files(files)];
                    this.call_here("input.files", &what).map(drop)
                })?
            }
            Command::Drag { at, to } => {
                let from = self.reach(&at, false)?;
                let frame = self.within;
                let target = self.reach(&to, false)?;
                if self.within != frame {
                    return Err("nothing can be dragged from one frame to another.".to_owned());
                }
                let what = [
                    Given::Node(from.id),
                    Given::Node(target.id),
                    Given::Number(from.x),
                    Given::Number(from.y),
                    Given::Number(target.x),
                    Given::Number(target.y),
                ];
                self.and_rest(|this| this.call_here("input.drag", &what).map(drop))?
            }
            Command::Scroll { at, x, y } => {
                if let Some(at) = at {
                    let over = self.reach(&at, true)?;
                    self.call("input.move", &[Given::Number(over.window_x), Given::Number(over.window_y)])?;
                }
                self.and_rest(|this| this.call("input.wheel", &[Given::Number(x), Given::Number(y)]).map(drop))?
            }
            Command::Focus { at } => {
                let id = self.one(&at)?;
                self.and_rest(|this| this.call_here("input.focus", &[Given::Node(id)]).map(drop))?
            }
            Command::Read { at, what, name } => match what.as_str() {
                "visible" | "hidden" => {
                    let found = self.maybe_one(&at)?;
                    let seen = found.is_some_and(|id| self.page().is_ok_and(|page| page.finder().is_visible(id)));
                    json!(seen == (what == "visible"))
                }
                _ => {
                    let id = self.one(&at)?;
                    self.read(id, &what, name.as_deref())?
                }
            },
            Command::All { at, what, name } => {
                let all = self.find(&at)?;
                if what == "count" {
                    json!(all.len())
                } else {
                    let read = all.into_iter().map(|id| self.read(id, &what, name.as_deref()));
                    Value::Array(read.collect::<Result<_, _>>()?)
                }
            }
            Command::Wait { at, state, limit } => {
                self.wait_for(limit, |this| this.has_state(&at, &state))?;
                Value::Null
            }
            Command::WaitUrl { url, limit } => {
                self.wait_for(limit, |this| {
                    let now = this.page().map_err(Not::Ever)?.url.to_string();
                    let wanted = Url::parse(&now).and_then(|base| base.join(&url)).map_or_else(|_| url.clone(), Into::into);
                    if fits_address(&wanted, &now) || fits_address(&url, &now) {
                        return Ok(());
                    }
                    Err(Not::Yet(format!("the page stays at {now}, and never comes to {url}.")))
                })?;
                Value::Null
            }
            Command::Evaluate { script } => {
                let value = self.call("evaluate", &[Given::Text(&script)])?;
                self.rest(ACTING)?;
                value
            }
            Command::Page { what } => self.about(&what)?,
            Command::Dialogs { accept, text } => {
                (self.app.accepts_dialogs, self.app.dialog_text) = (accept, text);
                Value::Null
            }
            Command::Screenshot { at, full } => {
                let id = at.map(|at| self.one(&at)).transpose()?;
                self.call_here("shown", &[])?;
                let page: *mut Page = self.page()?;
                // SAFETY: the page is boxed, and drawing opens and closes none.
                let page = unsafe { &mut *page };
                page.fresh();
                for frame in &mut self.app.frames {
                    frame.page.fresh();
                    frame.page.document.hold_labels();
                }
                out = picture::of(page, id, full)?;
                Value::Null
            }
        };
        Ok((value, out))
    }

    fn page(&mut self) -> Result<&mut Page, String> {
        let open = match self.within {
            Some(number) => self.app.frames.iter_mut().find(|frame| frame.page.number == number),
            None => self.open.as_mut(),
        };
        open.map(|open| &mut *open.page).ok_or_else(|| match self.within {
            Some(_) => "the frame is gone from the page.".to_owned(),
            None => "no page is open yet. Open one first.".to_owned(),
        })
    }

    /// The page the test opened, whatever frame the call works in.
    fn outer(&mut self) -> Result<&mut Page, String> {
        self.open.as_mut().map(|open| &mut *open.page).ok_or_else(|| "no page is open yet. Open one first.".to_owned())
    }

    /// Goes into each frame the steps name, and gives the steps that are left within the last one.
    fn enter<'a>(&mut self, steps: &'a [Step]) -> Result<Option<&'a [Step]>, String> {
        self.within = None;
        let mut rest = steps;
        while let Some(at) = rest.iter().position(|step| matches!(step, Step::Frame)) {
            let page = self.page()?;
            page.fresh();
            let found = page.finder().find(&rest[..at])?;
            let holder: *const Page = page;
            let Some(&first) = found.first() else { return Ok(None) };
            if found.len() > 1 {
                return Err(format!("{} elements fit {}. Name the one whose page it is.", found.len(), described(&rest[..at])));
            }
            let inside = |open: &&Open| open.page.frame().is_some_and(|(page, node)| std::ptr::eq(page, holder) && node == first);
            let Some(frame) = self.app.frames.iter().find(inside) else { return Ok(None) };
            self.within = Some(frame.page.number);
            rest = &rest[at + 1..];
        }
        Ok(Some(rest))
    }

    fn and_rest(&mut self, run: impl FnOnce(&mut Self) -> Result<(), String>) -> Result<Value, String> {
        self.page()?;
        run(self)?;
        self.rest(ACTING)?;
        Ok(Value::Null)
    }

    // ---- The page's own functions

    /// Calls a function of the open page's side of the browser, which all its frames take their turns in.
    fn call(&mut self, name: &str, given: &[Given]) -> Result<Value, String> {
        let Self { open, isolate, .. } = self;
        Self::call_in(open.as_mut().ok_or("no page is open yet. Open one first.")?, isolate, name, given)
    }

    /// Calls a function of the page the element is in.
    fn call_here(&mut self, name: &str, given: &[Given]) -> Result<Value, String> {
        let Some(number) = self.within else { return self.call(name, given) };
        let frame = self.app.frames.iter_mut().find(|frame| frame.page.number == number);
        Self::call_in(frame.ok_or("the frame is gone from the page.")?, &mut self.isolate, name, given)
    }

    /// The frame may leave the list of them while this runs, as its scripts can close it.
    fn call_in(open: &mut Open, isolate: &mut v8::OwnedIsolate, name: &str, given: &[Given]) -> Result<Value, String> {
        let (context, object) = (open.context.clone(), open.object.clone());
        Self::call_page(&raw mut *open.page, &context, &object, isolate, name, given)
    }

    fn call_page(
        page: *mut Page,
        context: &v8::Global<v8::Context>,
        object: &v8::Global<v8::Object>,
        isolate: &mut v8::OwnedIsolate,
        name: &str,
        given: &[Given],
    ) -> Result<Value, String> {
        let _turn = Turn::of(page);
        v8::scope!(let handles, &mut **isolate);
        let context = v8::Local::new(handles, context);
        let scope = &mut v8::ContextScope::new(handles, context);
        v8::tc_scope!(let scope, scope);
        let mut holder = v8::Local::new(scope, object);
        let mut last = name;
        if let Some((first, rest)) = name.split_once('.') {
            let key = scripts::text(scope, first);
            holder = holder.get(scope, key.into()).and_then(|one| one.to_object(scope)).ok_or("the page lost its input")?;
            last = rest;
        }
        let key = scripts::text(scope, last);
        let function = holder
            .get(scope, key.into())
            .and_then(|one| v8::Local::<v8::Function>::try_from(one).ok())
            .ok_or_else(|| format!("the page has no function {name}"))?;
        let arguments: Vec<v8::Local<v8::Value>> = given
            .iter()
            .map(|one| match one {
                Given::Number(number) => v8::Number::new(scope, *number).into(),
                // SAFETY: the page is boxed, and is dropped only between two calls.
                Given::Node(id) => v8::Integer::new(scope, unsafe { &mut *page }.number(*id)).into(),
                Given::Text(text) | Given::Maybe(Some(text)) => scripts::text(scope, text).into(),
                Given::Maybe(None) => v8::null(scope).into(),
                Given::Texts(texts) => {
                    let all: Vec<_> = texts.iter().map(|text| scripts::text(scope, text).into()).collect();
                    v8::Array::new_with_elements(scope, &all).into()
                }
                Given::Files(files) => {
                    let all: Vec<_> = files
                        .iter()
                        .map(|file| {
                            let store = v8::ArrayBuffer::new_backing_store_from_vec(file.clone()).make_shared();
                            v8::ArrayBuffer::with_backing_store(scope, &store).into()
                        })
                        .collect();
                    v8::Array::new_with_elements(scope, &all).into()
                }
            })
            .collect();
        let value = function.call(scope, holder.into(), &arguments);
        let Some(mut value) = value else {
            if scope.has_terminated() {
                scope.cancel_terminate_execution();
                return Err(scripts::ended());
            }
            let error = scope.exception().map(|error| scripts::told(scope, error));
            return Err(error.unwrap_or_else(|| "a script of the page failed".to_owned()));
        };
        if let Ok(promise) = v8::Local::<v8::Promise>::try_from(value) {
            // What a test evaluates may take the page's time.
            let settle = scripts::text(scope, "settle");
            let page = v8::Local::new(scope, object);
            if let Some(settle) = page.get(scope, settle.into()).and_then(|one| v8::Local::<v8::Function>::try_from(one).ok()) {
                let limit = v8::Number::new(scope, WAITING).into();
                settle.call(scope, page.into(), &[limit]);
            }
            match promise.state() {
                v8::PromiseState::Fulfilled => value = promise.result(scope),
                v8::PromiseState::Rejected => {
                    promise.mark_as_handled();
                    let error = promise.result(scope);
                    return Err(scripts::told(scope, error));
                }
                v8::PromiseState::Pending => return Err("the promise never came to an end.".to_owned()),
            }
        }
        if value.is_null_or_undefined() {
            return Ok(Value::Null);
        }
        let json = v8::json::stringify(scope, value).map(|json| json.to_rust_string_lossy(scope));
        Ok(json.and_then(|json| serde_json::from_str(&json).ok()).unwrap_or(Value::Null))
    }

    // ---- Going places

    fn ask(&mut self, url: &Url, form: Option<(String, Vec<u8>)>) -> Result<Fetched, String> {
        let from = self.open.as_ref().map_or_else(String::new, |open| open.page.url.to_string());
        let (method, headers, body) = match form {
            Some((kind, body)) => ("POST", vec![("content-type".to_owned(), kind)], body),
            None => ("GET", Vec::new(), Vec::new()),
        };
        self.app
            .request(method, url.as_str(), &headers, &body, "document", &from)
            .ok_or_else(|| format!("nothing answers {method} {url}"))
    }

    fn go(&mut self, url: Url, form: Option<(String, Vec<u8>)>, replace: bool) -> Result<(), String> {
        let answer = self.ask(&url, form)?;
        let referrer = self.open.as_ref().map_or_else(String::new, |open| open.page.url.to_string());
        let mut at = Url::parse(&answer.url).map_err(|error| error.to_string())?;
        if at.fragment().is_none() {
            at.set_fragment(url.fragment());
        }
        let is_file = answer.header("content-disposition").is_some_and(|how| how.trim_start().starts_with("attachment"));
        if (answer.status == 204 || is_file) && self.open.is_some() {
            if is_file {
                self.outer()?.downloads.push(at.into());
            }
            return self.call("stay", &[]).map(drop);
        }
        self.show(at, &answer, referrer, None, Some(replace))
    }

    fn follow(&mut self, leave: Leave) -> Result<(), String> {
        let scroll = self.outer()?.document.viewport_scroll();
        self.app.visitor.keep_scroll((scroll.x, scroll.y));
        match leave {
            Leave::Go { url, replace, content_type, body } => {
                let url = Url::parse(&url).map_err(|error| error.to_string())?;
                let form = body.map(|body| (content_type.unwrap_or_default(), from_base64(body.as_bytes()).unwrap_or_default()));
                self.go(url, form, replace)
            }
            Leave::Reload => {
                let state = self.app.visitor.entry().and_then(|entry| entry.state.clone());
                let old = self.outer()?.document_number;
                self.again(state, old)
            }
            Leave::Travel { by } => {
                let Some(to) = self.app.visitor.step(by) else { return Ok(()) };
                self.app.visitor.at = to;
                let entry = self.app.visitor.entries[to].clone();
                let old = entry.document;
                self.outer()?.url = Url::parse(&entry.url).map_err(|error| error.to_string())?;
                self.again(entry.state, old)
            }
        }
    }

    /// Loads the page's address anew. The entries of the document that was there, `old`, are the new one's.
    fn again(&mut self, state: Option<String>, old: u64) -> Result<(), String> {
        let url = self.outer()?.url.clone();
        let referrer = self.outer()?.referrer.clone();
        let answer = self.ask(&url, None)?;
        self.show(url, &answer, referrer, state, None)?;
        let document = self.outer()?.document_number;
        for entry in &mut self.app.visitor.entries {
            if entry.document == old {
                entry.document = document;
            }
        }
        Ok(())
    }

    /// Puts an answer of the app on the screen, and runs its scripts. A page that is new to the visitor's history gets
    /// its entry first, or that of the page it `replaces`, because its scripts change that entry.
    fn show(&mut self, url: Url, answer: &Fetched, referrer: String, state: Option<String>, replaces: Option<bool>) -> Result<(), String> {
        if self.open.is_some() {
            self.call("hide", &[])?;
        }
        self.shut();
        let kind = answer.header("content-type").unwrap_or("text/html").to_ascii_lowercase();
        let mut page = Page::new(&mut self.app, url.clone(), url.clone(), referrer);
        page::enter(&mut page);
        if let Some(replaces) = replaces {
            let entry = Entry { url: url.to_string(), state: None, document: page.document_number, scroll: (0.0, 0.0) };
            self.app.visitor.push(entry, replaces);
        } else {
            page.came_back_to = self.app.visitor.entry().map(|entry| entry.scroll);
        }
        if answer.status >= 400 {
            page.notes.push(format!("the app answered {} to {}", answer.status, url.path()));
        }
        page.read(&kind, &answer.bytes);
        let (context, object) = {
            v8::scope!(let handles, &mut *self.isolate);
            scripts::new_world(handles, &mut page)
        };
        self.open = Some(Open { page, context, object });
        let (now, seed) = (self.app.now, self.app.seed);
        let start = [
            Given::Text(url.as_str()),
            Given::Number(now),
            Given::Number(now),
            Given::Number(seed as f64),
            Given::Maybe(state.as_deref()),
        ];
        self.call("start", &start)?;
        self.call("read", &[])?;
        self.outer()?.parser = None;
        if self.outer()?.leave.is_none() {
            self.call("parsed", &[])?;
        }
        Ok(())
    }

    /// Lets the page finish what it started, also when that leads to another page.
    fn rest(&mut self, limit: f64) -> Result<(), String> {
        for _ in 0..20 {
            if self.open.is_none() {
                return Ok(());
            }
            self.call("settle", &[Given::Number(limit)])?;
            match self.outer()?.leave.take() {
                Some(leave) => self.follow(leave)?,
                None => {
                    if self.outer()?.document.asks_for_validity() {
                        self.call("validity", &[])?;
                    }
                    return Ok(());
                }
            }
        }
        Err("the page goes from one address to the next and never stops.".to_owned())
    }

    // ---- Finding elements

    /// Tries until `check` holds, on the page's own time, which passes at once.
    fn wait_for<T>(&mut self, limit: f64, mut check: impl FnMut(&mut Self) -> Result<T, Not>) -> Result<T, String> {
        let until = self.app.now + limit;
        loop {
            let why = match check(self) {
                Ok(value) => return Ok(value),
                Err(Not::Ever(why)) => return Err(why),
                Err(Not::Yet(why)) => why,
            };
            if self.app.refused.is_some() || self.call("step", &[Given::Number(until)])? != json!(true) {
                return Err(why);
            }
            if self.outer()?.leave.is_some() {
                self.rest(ACTING)?;
            }
        }
    }

    fn find(&mut self, steps: &[Step]) -> Result<Vec<NodeId>, String> {
        let Some(steps) = self.enter(steps)? else { return Ok(Vec::new()) };
        let page = self.page()?;
        page.fresh();
        page.finder().find(steps)
    }

    fn maybe_one(&mut self, steps: &[Step]) -> Result<Option<NodeId>, String> {
        let found = self.find(steps)?;
        if found.len() < 2 {
            return Ok(found.first().copied());
        }
        let finder = self.page()?.finder();
        let some: Vec<String> = found.iter().take(5).map(|id| format!("  {}", finder.described(*id))).collect();
        let more = if found.len() > 5 { "\n  …" } else { "" };
        Err(format!("{} elements fit {}:\n{}{more}", found.len(), described(steps), some.join("\n")))
    }

    fn found(&mut self, steps: &[Step]) -> Result<NodeId, Not> {
        if let Some(id) = self.maybe_one(steps).map_err(Not::Ever)? {
            return Ok(id);
        }
        let Some(steps) = self.enter(steps).map_err(Not::Ever)? else {
            let frames = steps.iter().rposition(|step| matches!(step, Step::Frame)).unwrap_or_default();
            return Err(Not::Yet(format!("no frame {}.", described(&steps[..frames]))));
        };
        let more = self.page().map_err(Not::Ever)?.finder().instead_of(steps);
        Err(Not::Yet(format!("no {}.{more}", described(steps))))
    }

    /// The one element that fits, also one nobody sees.
    fn one(&mut self, steps: &[Step]) -> Result<NodeId, String> {
        self.wait_for(WAITING, |this| this.found(steps))
    }

    fn ready(&mut self, steps: &[Step]) -> Result<NodeId, Not> {
        let id = self.found(steps)?;
        if !self.page().map_err(Not::Ever)?.finder().is_visible(id) {
            return Err(Not::Yet(format!("the {} is there, but nobody can see it.", described(steps))));
        }
        if self.call_here("input.disabled", &[Given::Node(id)]).map_err(Not::Ever)? == json!(true) {
            return Err(Not::Yet(format!("the {} is disabled.", described(steps))));
        }
        Ok(id)
    }

    /// An element a person can use with the keyboard.
    fn usable(&mut self, steps: &[Step], how: &str) -> Result<NodeId, String> {
        let usable = |this: &mut Self| {
            let found = this.ready(steps);
            // A person can also get to an element that takes no room, such as an editor with nothing in it, by the keyboard.
            match (this.found(steps), found) {
                (Ok(id), Err(Not::Yet(_))) if natives::may_focus(id, true) => Ok(id),
                (_, found) => found,
            }
        };
        self.wait_for(WAITING, usable).map_err(|why| format!("{why} So it can't be {how}."))
    }

    fn field(&mut self, steps: &[Step]) -> Result<NodeId, String> {
        self.wait_for(WAITING, |this| {
            let id = this.ready(steps)?;
            if this.call_here("input.editable", &[Given::Node(id)]).map_err(Not::Ever)? != json!(true) {
                let told = this.page().map_err(Not::Ever)?.finder().described(id);
                return Err(Not::Yet(format!("the {} takes no text: {told}", described(steps))));
            }
            Ok(id)
        })
    }

    /// Where a person's pointer meets the element, once nothing else lies there.
    fn reach(&mut self, steps: &[Step], force: bool) -> Result<Met, String> {
        let reached = self.wait_for(WAITING, |this| {
            let id = if force { this.found(steps)? } else { this.ready(steps)? };
            let page = this.page().map_err(Not::Ever)?;
            let mut over = None;
            for place in ["nearest", "center", "end", "start"] {
                let _turn = Turn::of(page);
                natives::bring_into_view(id, place, "nearest");
                let Some((x, y)) = page.middle(id) else {
                    return Err(Not::Yet(format!("the {} takes no room on the page.", described(steps))));
                };
                let hit = natives::at_point(x, y);
                if !force && !page.is_met(id, &hit) {
                    over = over.or_else(|| hit.first().map(|first| page.finder().described(*first)));
                    continue;
                }
                match meet_frames(page, x, y, place, force) {
                    Ok((window_x, window_y)) => return Ok(Met { id, x, y, window_x, window_y }),
                    Err(what) => over = over.or(what),
                }
            }
            let what = over.unwrap_or_else(|| "nothing of the page".to_owned());
            Err(Not::Yet(format!("the {} is covered: a person would hit {what}", described(steps))))
        })?;
        self.call("scrolled", &[])?;
        if self.within.is_some() {
            self.call_here("scrolled", &[])?;
        }
        Ok(reached)
    }

    fn check(&mut self, steps: &[Step], on: bool) -> Result<Value, String> {
        let id = self.one(steps)?;
        let is = |this: &mut Self| this.call_here("input.checked", &[Given::Node(id)]).map(|is| is == json!(true));
        if is(self)? == on {
            return Ok(Value::Null);
        }
        let Met { window_x: x, window_y: y, .. } = self.reach(steps, false)?;
        self.and_rest(|this| {
            this.call("input.move", &[Given::Number(x), Given::Number(y)])?;
            let what = [Given::Number(0.0), Given::Number(1.0)];
            this.call("input.down", &what)?;
            this.call("input.up", &what).map(drop)
        })?;
        let now = self.maybe_one(steps)?;
        if now == Some(id) && is(self)? != on {
            return Err(format!("the {} stays {} after a click.", described(steps), if on { "unchecked" } else { "checked" }));
        }
        Ok(Value::Null)
    }

    // ---- Reading

    fn has_state(&mut self, steps: &[Step], state: &str) -> Result<(), Not> {
        let found = self.maybe_one(steps).map_err(Not::Ever)?;
        let what = described(steps);
        if matches!(state, "hidden" | "detached") {
            let there = found.filter(|id| state == "detached" || self.page().is_ok_and(|page| page.finder().is_visible(*id)));
            return there.map_or(Ok(()), |_| Err(Not::Yet(format!("the {what} stays on the page."))));
        }
        let id = self.found(steps)?;
        let holds = match state {
            "visible" => self.page().map_err(Not::Ever)?.finder().is_visible(id),
            "attached" => true,
            "enabled" => self.call_here("input.disabled", &[Given::Node(id)]).map_err(Not::Ever)? == json!(false),
            "disabled" | "checked" | "editable" => {
                self.call_here(&format!("input.{state}"), &[Given::Node(id)]).map_err(Not::Ever)? == json!(true)
            }
            _ => return Err(Not::Ever(format!("an element is never `{state}`"))),
        };
        if holds { Ok(()) } else { Err(Not::Yet(format!("the {what} never gets {state}."))) }
    }

    fn read(&mut self, id: NodeId, what: &str, name: Option<&str>) -> Result<Value, String> {
        let page = self.page()?;
        let node = page.document.get_node(id).ok_or("the element is gone")?;
        Ok(match what {
            "text" => json!(node.text_content()),
            "innerText" => json!(crate::inner_text::inner_text(node)),
            "html" | "outerHtml" => {
                let mut html = String::new();
                natives::write_html(&page.document, id, what == "outerHtml", &mut html);
                json!(html)
            }
            "attribute" => {
                let name = name.unwrap_or_default();
                let all = node.element_data().map(|element| element.attrs()).unwrap_or_default();
                json!(all.iter().find(|one| *one.name.local == *name).map(|one| &*one.value))
            }
            "style" => json!(page.document.resolved_style_value(id, name.unwrap_or_default())),
            "visible" => json!(page.finder().is_visible(id)),
            "role" => json!(page.finder().role(id)),
            "name" => json!(page.finder().name(id)),
            "focused" => json!(page.document.held_focus() == Some(id)),
            "box" => {
                let (mut left, mut top, mut at) = (0.0, 0.0, page.frame());
                while let Some((holder, node)) = at {
                    let [x, y, ..] = holder.frame_box(node);
                    (left, top, at) = (left + x, top + y, holder.frame());
                }
                let rect = page.document.get_client_bounding_rect(id);
                json!(rect.map(|rect| [left + rect.x, top + rect.y, rect.width, rect.height]))
            }
            "value" | "values" | "checked" | "disabled" | "editable" => {
                self.call_here(&format!("input.{what}"), &[Given::Node(id)])?
            }
            "evaluate" => {
                let value = self.call_here("input.run", &[Given::Node(id), Given::Text(name.unwrap_or_default())])?;
                self.rest(ACTING)?;
                value
            }
            _ => return Err(format!("an element has no `{what}`")),
        })
    }

    fn about(&mut self, what: &str) -> Result<Value, String> {
        let page = self.outer()?;
        Ok(match what {
            "title" => {
                let title = page.document.find_title_node().map(|title| title.text_content()).unwrap_or_default();
                json!(crate::locate::squeezed(&title))
            }
            "url" => json!(page.url.as_str()),
            "html" => {
                let mut html = String::new();
                natives::write_html(&page.document, page.document.root_node().id, false, &mut html);
                json!(html)
            }
            "errors" => json!(page.errors),
            "printed" => json!(page.printed.iter().map(|(level, text)| format!("{level}: {text}")).collect::<Vec<_>>()),
            "dialogs" => json!(page.dialogs),
            "popups" => json!(page.popups),
            "downloads" => json!(page.downloads),
            "clipboard" => json!(self.app.visitor.clipboard),
            _ => return Err(format!("a page has no `{what}`")),
        })
    }
}

/// Whether an address fits a pattern, in which `*` stands for anything.
fn fits_address(pattern: &str, url: &str) -> bool {
    let mut parts = pattern.split('*').filter(|part| !part.is_empty()).peekable();
    if !pattern.contains('*') {
        return pattern == url;
    }
    let mut rest = url;
    let mut first = !pattern.starts_with('*');
    while let Some(part) = parts.next() {
        let last = parts.peek().is_none() && !pattern.ends_with('*');
        let Some(at) = (if last { rest.len().checked_sub(part.len()).filter(|_| rest.ends_with(part)) } else { rest.find(part) }) else {
            return false;
        };
        if first && at != 0 {
            return false;
        }
        first = false;
        rest = &rest[at + part.len()..];
    }
    true
}

#[cfg(test)]
mod tests {
    use super::fits_address;

    #[test]
    fn a_star_stands_for_anything() {
        assert!(fits_address("*/orders/*", "http://localhost/orders/12"));
        assert!(fits_address("http://localhost/*/edit", "http://localhost/posts/3/edit"));
        assert!(!fits_address("http://localhost/*/edit", "http://localhost/posts/3"));
        assert!(!fits_address("/orders", "http://localhost/orders"));
    }
}
