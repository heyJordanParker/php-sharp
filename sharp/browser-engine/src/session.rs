//! Does what a test asks of its visitor. Each call ends with the page at rest, and a call that can't be done says why in
//! terms of the page.

use std::os::unix::net::UnixStream;

use blitz_dom::{FontContext, NodeId};
use serde_json::{Value, json};
use url::Url;

use crate::locate::{Step, described};
use crate::page::{App, Fetched, Leave, Page, from_base64};
use crate::parse::Parser;
use crate::visitor::{Entry, Visitor};
use crate::wire::{Call, Command, Reply, Wire};
use crate::{fonts, natives, picture, scripts, watch};

/// How long a page may keep a call, on the page's own time.
const OPENING: f64 = 30_000.0;
const ACTING: f64 = 5_000.0;
/// How long a call waits for an element on the page's own time.
const WAITING: f64 = 30_000.0;

/// The page that is open, and its world of scripts.
struct Open {
    page: Box<Page>,
    context: v8::Global<v8::Context>,
    object: v8::Global<v8::Object>,
}

/// Why an element can't be used: not yet, or whatever happens.
enum Not {
    Yet(String),
    Ever(String),
}

pub struct Session {
    // The page goes before the isolate it lives in.
    open: Option<Open>,
    isolate: v8::OwnedIsolate,
    app: Box<App>,
    fonts: FontContext,
    watched: watch::Watched,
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

impl Session {
    pub fn new(stream: UnixStream) -> Self {
        let isolate = scripts::new_isolate();
        let watched = watch::watch(isolate.thread_safe_handle());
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
        };
        Self { open: None, isolate, app: Box::new(app), fonts: fonts::all(), watched }
    }

    /// Answers the test until it is gone.
    pub fn serve(&mut self) -> std::io::Result<()> {
        while let Some(message) = self.app.wire.read()? {
            let call: Call = serde_json::from_slice(&message.json)?;
            self.watched.start();
            let result = crate::broken::caught(|| self.answer(call, message.bytes));
            if result.as_ref().is_err_and(|why| why.starts_with("PHP#'s browser broke")) {
                // What broke may be half done, so the page goes.
                let _ = crate::broken::caught(|| Ok(self.open = None));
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

    fn answer(&mut self, call: Call, bytes: Vec<u8>) -> Result<(Value, Vec<u8>), String> {
        let reads = matches!(
            call.command,
            Command::Read { .. } | Command::All { .. } | Command::Page { .. } | Command::Wait { .. } | Command::WaitUrl { .. }
        );
        let before = match &mut self.open {
            Some(open) if !reads => std::mem::take(&mut open.page.notes),
            _ => Vec::new(),
        };
        if matches!(call.command, Command::Visit { .. }) {
            self.open = None;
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
                let (_, x, y) = self.reach(&at, force)?;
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
                let (_, x, y) = self.reach(&at, false)?;
                self.and_rest(|this| this.call("input.move", &[Given::Number(x), Given::Number(y)]).map(drop))?
            }
            Command::Fill { at, text } => {
                let id = self.field(&at)?;
                self.and_rest(|this| this.call("input.fill", &[Given::Node(id), Given::Text(&text)]).map(drop))?
            }
            Command::Type { at, text } => {
                let id = self.usable(&at, "focused")?;
                self.and_rest(|this| {
                    this.call("input.focus", &[Given::Node(id)])?;
                    this.call("input.type", &[Given::Text(&text)]).map(drop)
                })?
            }
            Command::Press { at, key } => {
                if let Some(at) = at {
                    let id = self.usable(&at, "focused")?;
                    self.call("input.focus", &[Given::Node(id)])?;
                }
                self.and_rest(|this| this.call("input.key", &[Given::Text(&key)]).map(drop))?
            }
            Command::Check { at, on } => self.check(&at, on)?,
            Command::Select { at, values } => {
                let id = self.usable(&at, "chosen from")?;
                let told = self.wait_for(WAITING, |this| {
                    let told = this.call("input.select", &[Given::Node(id), Given::Texts(&values)]).map_err(Not::Ever)?;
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
                    this.call("input.files", &what).map(drop)
                })?
            }
            Command::Drag { at, to } => {
                let (from, x, y) = self.reach(&at, false)?;
                let (target, to_x, to_y) = self.reach(&to, false)?;
                let what = [
                    Given::Node(from),
                    Given::Node(target),
                    Given::Number(x),
                    Given::Number(y),
                    Given::Number(to_x),
                    Given::Number(to_y),
                ];
                self.and_rest(|this| this.call("input.drag", &what).map(drop))?
            }
            Command::Scroll { at, x, y } => {
                if let Some(at) = at {
                    let (_, over_x, over_y) = self.reach(&at, true)?;
                    self.call("input.move", &[Given::Number(over_x), Given::Number(over_y)])?;
                }
                self.and_rest(|this| this.call("input.wheel", &[Given::Number(x), Given::Number(y)]).map(drop))?
            }
            Command::Focus { at } => {
                let id = self.one(&at)?;
                self.and_rest(|this| this.call("input.focus", &[Given::Node(id)]).map(drop))?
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
                let page = self.page()?;
                page.fresh();
                out = picture::of(page, id, full)?;
                Value::Null
            }
        };
        Ok((value, out))
    }

    fn page(&mut self) -> Result<&mut Page, String> {
        self.open.as_mut().map(|open| &mut *open.page).ok_or_else(|| "no page is open yet. Open one first.".to_owned())
    }

    fn and_rest(&mut self, run: impl FnOnce(&mut Self) -> Result<(), String>) -> Result<Value, String> {
        self.page()?;
        run(self)?;
        self.rest(ACTING)?;
        Ok(Value::Null)
    }

    // ---- The page's own functions

    /// Calls a function of the page's side of the browser.
    fn call(&mut self, name: &str, given: &[Given]) -> Result<Value, String> {
        let Self { open, isolate, .. } = self;
        let open = open.as_mut().ok_or("no page is open yet. Open one first.")?;
        v8::scope!(let handles, &mut **isolate);
        let context = v8::Local::new(handles, &open.context);
        let scope = &mut v8::ContextScope::new(handles, context);
        v8::tc_scope!(let scope, scope);
        let mut holder = v8::Local::new(scope, &open.object);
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
                Given::Node(id) => v8::Integer::new(scope, open.page.number(*id)).into(),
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
                return Err("a script of the page ran for 20 seconds and never stopped.".to_owned());
            }
            let error = scope.exception().map(|error| scripts::told(scope, error));
            return Err(error.unwrap_or_else(|| "a script of the page failed".to_owned()));
        };
        if let Ok(promise) = v8::Local::<v8::Promise>::try_from(value) {
            // What a test evaluates may take the page's time.
            let settle = scripts::text(scope, "settle");
            let page = v8::Local::new(scope, &open.object);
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
                self.page()?.downloads.push(at.into());
            }
            return self.call("stay", &[]).map(drop);
        }
        self.show(at.clone(), &answer, referrer, None)?;
        let document = self.page()?.document_number;
        self.app.visitor.push(Entry { url: at.into(), state: None, document }, replace);
        Ok(())
    }

    fn follow(&mut self, leave: Leave) -> Result<(), String> {
        match leave {
            Leave::Go { url, replace, content_type, body } => {
                let url = Url::parse(&url).map_err(|error| error.to_string())?;
                let form = body.map(|body| (content_type.unwrap_or_default(), from_base64(body.as_bytes()).unwrap_or_default()));
                self.go(url, form, replace)
            }
            Leave::Reload => {
                let state = self.app.visitor.entry().and_then(|entry| entry.state.clone());
                self.again(state)
            }
            Leave::Travel { by } => {
                let Some(to) = self.app.visitor.step(by) else { return Ok(()) };
                self.app.visitor.at = to;
                let entry = self.app.visitor.entries[to].clone();
                let old = entry.document;
                self.page()?.url = Url::parse(&entry.url).map_err(|error| error.to_string())?;
                self.again(entry.state)?;
                // Its other entries are this document's now.
                let document = self.page()?.document_number;
                for entry in &mut self.app.visitor.entries {
                    if entry.document == old {
                        entry.document = document;
                    }
                }
                Ok(())
            }
        }
    }

    /// Loads the page's address anew.
    fn again(&mut self, state: Option<String>) -> Result<(), String> {
        let url = self.page()?.url.clone();
        let referrer = self.page()?.referrer.clone();
        let answer = self.ask(&url, None)?;
        let old = self.page()?.document_number;
        self.show(url, &answer, referrer, state)?;
        let document = self.page()?.document_number;
        for entry in &mut self.app.visitor.entries {
            if entry.document == old {
                entry.document = document;
            }
        }
        Ok(())
    }

    /// Puts an answer of the app on the screen, and runs its scripts.
    fn show(&mut self, url: Url, answer: &Fetched, referrer: String, state: Option<String>) -> Result<(), String> {
        if self.open.is_some() {
            self.call("hide", &[])?;
        }
        self.open = None;
        let kind = answer.header("content-type").unwrap_or("text/html").to_ascii_lowercase();
        let text = String::from_utf8_lossy(&answer.bytes);
        let html = if kind.contains("html") || kind.contains("xml") && !kind.contains("svg") {
            text
        } else {
            let text = text.replace('&', "&amp;").replace('<', "&lt;");
            format!("<html><head></head><body><pre>{text}</pre></body></html>").into()
        };
        let mut page = Page::new(&mut self.app, url.clone(), referrer, self.fonts.clone());
        if answer.status >= 400 {
            page.notes.push(format!("the app answered {} to {}", answer.status, url.path()));
        }
        let document: *mut _ = &raw mut *page.document;
        // SAFETY: the document stands in a box of the page, which drops its parser before it. The parser writes only in
        // `next_script`, while nothing else of the page runs.
        page.parser = Some(unsafe { Parser::new(document, &html) });
        let (context, object) = scripts::new_world(&mut self.isolate);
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
        loop {
            let page = self.page()?;
            let Some(parser) = &page.parser else { break };
            let script = parser.next_script();
            page.quirky = parser.is_quirky();
            page.version += 1;
            for id in parser.take_marked() {
                natives::mark(page, id);
            }
            let Some(script) = script else { break };
            self.call("script", &[Given::Node(script)])?;
            if self.page()?.leave.is_some() {
                break;
            }
        }
        self.page()?.parser = None;
        if self.page()?.leave.is_none() {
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
            match self.page()?.leave.take() {
                Some(leave) => self.follow(leave)?,
                None => {
                    if self.page()?.document.asks_for_validity() {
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
            if self.page()?.leave.is_some() {
                self.rest(ACTING)?;
            }
        }
    }

    fn find(&mut self, steps: &[Step]) -> Result<Vec<NodeId>, String> {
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
        if self.call("input.disabled", &[Given::Node(id)]).map_err(Not::Ever)? == json!(true) {
            return Err(Not::Yet(format!("the {} is disabled.", described(steps))));
        }
        Ok(id)
    }

    /// An element a person can use with the keyboard.
    fn usable(&mut self, steps: &[Step], how: &str) -> Result<NodeId, String> {
        self.wait_for(WAITING, |this| this.ready(steps)).map_err(|why| format!("{why} So it can't be {how}."))
    }

    fn field(&mut self, steps: &[Step]) -> Result<NodeId, String> {
        self.wait_for(WAITING, |this| {
            let id = this.ready(steps)?;
            if this.call("input.editable", &[Given::Node(id)]).map_err(Not::Ever)? != json!(true) {
                let told = this.page().map_err(Not::Ever)?.finder().described(id);
                return Err(Not::Yet(format!("the {} takes no text: {told}", described(steps))));
            }
            Ok(id)
        })
    }

    /// Where a person's pointer meets the element, once nothing else lies there.
    fn reach(&mut self, steps: &[Step], force: bool) -> Result<(NodeId, f64, f64), String> {
        let reached = self.wait_for(WAITING, |this| {
            let id = if force { this.found(steps)? } else { this.ready(steps)? };
            let mut over = None;
            for place in ["nearest", "center", "end", "start"] {
                natives::bring_into_view(id, place, "nearest");
                let Some((x, y)) = this.page().map_err(Not::Ever)?.middle(id) else {
                    return Err(Not::Yet(format!("the {} takes no room on the page.", described(steps))));
                };
                let hit = natives::at_point(x, y);
                if force || this.page().map_err(Not::Ever)?.is_met(id, &hit) {
                    return Ok((id, x, y));
                }
                over = over.or(hit.first().copied());
            }
            let finder = this.page().map_err(Not::Ever)?.finder();
            let what = over.map_or_else(|| "nothing of the page".to_owned(), |over| finder.described(over));
            Err(Not::Yet(format!("the {} is covered: a person would hit {what}", described(steps))))
        })?;
        self.call("scrolled", &[])?;
        Ok(reached)
    }

    fn check(&mut self, steps: &[Step], on: bool) -> Result<Value, String> {
        let id = self.one(steps)?;
        let is = |this: &mut Self| this.call("input.checked", &[Given::Node(id)]).map(|is| is == json!(true));
        if is(self)? == on {
            return Ok(Value::Null);
        }
        let (_, x, y) = self.reach(steps, false)?;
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
            "enabled" => self.call("input.disabled", &[Given::Node(id)]).map_err(Not::Ever)? == json!(false),
            "disabled" | "checked" | "editable" => {
                self.call(&format!("input.{state}"), &[Given::Node(id)]).map_err(Not::Ever)? == json!(true)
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
            "box" => json!(page.document.get_client_bounding_rect(id).map(|rect| [rect.x, rect.y, rect.width, rect.height])),
            "value" | "values" | "checked" | "disabled" | "editable" => {
                self.call(&format!("input.{what}"), &[Given::Node(id)])?
            }
            "evaluate" => {
                let value = self.call("input.run", &[Given::Node(id), Given::Text(name.unwrap_or_default())])?;
                self.rest(ACTING)?;
                value
            }
            _ => return Err(format!("an element has no `{what}`")),
        })
    }

    fn about(&mut self, what: &str) -> Result<Value, String> {
        let page = self.page()?;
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

impl Drop for Session {
    fn drop(&mut self) {
        self.open = None;
        scripts::forget();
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
