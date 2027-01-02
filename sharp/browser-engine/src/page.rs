//! One open page: its document, its time, and what its scripts asked of the browser.

use std::cell::Cell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, SystemTime};

use blitz_dom::{BaseDocument, DocGuard, DocGuardMut, Document, DocumentConfig, FontContext, NodeId, UserAgentStylesheet};
use blitz_html::HtmlProvider;
use blitz_traits::net::{Body, Bytes, NetHandler, NetProvider, Request};
use blitz_traits::shell::{ColorScheme, Viewport};
use blitz_traits::time::Timestamp;
use serde::Deserialize;
use url::Url;

use crate::locate::Finder;
use crate::natives;
use crate::parse::Parser;
use crate::visitor::Visitor;
use crate::watch::Watched;
use crate::wire::{Answer, Reply, Wire};

/// Where a page goes when it ends.
#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Leave {
    Go { url: String, replace: bool, #[serde(rename = "type")] content_type: Option<String>, body: Option<String> },
    Reload,
    Travel { by: i32 },
}

/// What a request of the page got.
pub struct Fetched {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub bytes: Arc<[u8]>,
    pub url: String,
}

impl Fetched {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(one, _)| one.eq_ignore_ascii_case(name)).map(|(_, value)| value.as_str())
    }
}

/// A page with its world of scripts.
pub struct Open {
    pub page: Box<Page>,
    pub context: v8::Global<v8::Context>,
    /// What the browser calls of the page's side.
    pub object: v8::Global<v8::Object>,
}

/// What the browser knows of the test, for every page of its visitor.
pub struct App {
    pub wire: Wire,
    pub visitor: Visitor,
    /// The app's own address, such as `http://localhost`.
    pub origin: String,
    /// The folder of files the app serves as they are.
    pub public: Option<PathBuf>,
    /// The test's time, in milliseconds since 1970.
    pub now: f64,
    pub seed: i64,
    pub size: (u32, u32),
    /// Why the test refused a request, which fails the call that made it.
    pub refused: Option<String>,
    pub accepts_dialogs: bool,
    pub dialog_text: Option<String>,
    pub watched: Watched,
    /// What the test said over the socket when it broke.
    pub broken: Option<std::io::Error>,
    pub fonts: FontContext,
    /// What the scripts of its pages drew, which one page may give to another.
    pub canvases: crate::canvas::Canvases,
    /// The pages in the iframes of the open page, and its workers.
    pub frames: Vec<Open>,
    /// Frames that are gone from the page, until none of their scripts runs any more.
    pub closed: Vec<Open>,
}

/// A file of the app's public folder, read once for each time it changes.
type Kept = (SystemTime, Arc<[u8]>);
static FILES: LazyLock<Mutex<HashMap<PathBuf, Kept>>> = LazyLock::new(Mutex::default);

fn public_file(folder: &Path, url: &Url) -> Option<(Arc<[u8]>, &'static str)> {
    let path = percent_encoding::percent_decode_str(url.path()).decode_utf8().ok()?;
    let inside = Path::new(path.trim_start_matches('/'));
    let plain = inside.components().all(|part| matches!(part, std::path::Component::Normal(_)));
    if !plain || inside.as_os_str().is_empty() {
        return None;
    }
    let file = folder.join(inside);
    let about = std::fs::metadata(&file).ok().filter(std::fs::Metadata::is_file)?;
    let changed = about.modified().ok()?;
    let mut files = FILES.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some((_, bytes)) = files.get(&file).filter(|(time, _)| *time == changed) {
        return Some((bytes.clone(), kind_of(&file)));
    }
    let bytes: Arc<[u8]> = std::fs::read(&file).ok()?.into();
    files.insert(file.clone(), (changed, bytes.clone()));
    Some((bytes, kind_of(&file)))
}

fn kind_of(file: &Path) -> &'static str {
    match file.extension().and_then(|ending| ending.to_str()).unwrap_or_default() {
        "css" => "text/css; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "html" | "htm" => "text/html; charset=utf-8",
        "json" | "map" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "ico" => "image/x-icon",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "wasm" => "application/wasm",
        "txt" => "text/plain; charset=utf-8",
        "pdf" => "application/pdf",
        _ => "application/octet-stream",
    }
}

impl App {
    /// Sends a request of the page to the test's app, and follows where it is sent on.
    pub fn request(
        &mut self,
        method: &str,
        url: &str,
        headers: &[(String, String)],
        body: &[u8],
        kind: &str,
        from: &str,
    ) -> Option<Fetched> {
        let mut method = method.to_owned();
        let mut body = body.to_vec();
        let mut url = Url::parse(url).ok()?;
        let mut headers = headers.to_vec();
        for _ in 0..20 {
            url.set_fragment(None);
            if url.scheme() == "data" {
                return data(url.as_str());
            }
            let own = url.origin().ascii_serialization() == self.origin;
            if own
                && method == "GET"
                && let Some(folder) = &self.public
                && let Some((bytes, kind)) = public_file(folder, &url)
            {
                let headers = vec![("content-type".to_owned(), kind.to_owned())];
                return Some(Fetched { status: 200, headers, bytes, url: url.into() });
            }
            let mut sent = headers.clone();
            let cookies = self.visitor.cookies(&url, self.now, false);
            if !cookies.is_empty() {
                sent.push(("cookie".to_owned(), cookies));
            }
            let mut add = |name: &str, value: &str| {
                if !sent.iter().any(|(one, _)| one.eq_ignore_ascii_case(name)) {
                    sent.push((name.to_owned(), value.to_owned()));
                }
            };
            let accept = match kind {
                "document" | "iframe" => "text/html,application/xhtml+xml,application/xml;q=0.9,image/avif,image/webp,*/*;q=0.8",
                "style" => "text/css,*/*;q=0.1",
                "image" => "image/avif,image/webp,image/svg+xml,image/*,*/*;q=0.8",
                _ => "*/*",
            };
            add("accept", accept);
            add("accept-language", "en-US,en;q=0.9");
            add("user-agent", AGENT);
            if from.starts_with("http") {
                // Another server learns only where the page stands, and nothing of its path.
                let whole = from.split('#').next().unwrap_or_default();
                let origin = Url::parse(from).ok().map(|from| from.origin()).filter(|origin| *origin != url.origin());
                add("referer", &origin.map_or_else(|| whole.to_owned(), |origin| format!("{}/", origin.ascii_serialization())));
                if method != "GET" && method != "HEAD" {
                    add("origin", &Url::parse(from).map_or_else(|_| self.origin.clone(), |from| from.origin().ascii_serialization()));
                }
            }
            let site = match Url::parse(from) {
                Err(_) => "none",
                Ok(from) if from.scheme().starts_with("http") && from.origin() != url.origin() => "cross-site",
                Ok(_) => "same-origin",
            };
            add("sec-fetch-site", site);
            add("sec-fetch-mode", if matches!(kind, "document" | "iframe") { "navigate" } else { "cors" });
            add("sec-fetch-dest", if matches!(kind, "fetch" | "xhr" | "eventsource") { "empty" } else { kind });
            let answer = match self.ask(&method, url.as_str(), &sent, &body, kind) {
                Ok((answer, bytes)) => {
                    self.now = self.now.max(answer.now);
                    if let Some(why) = answer.refused {
                        self.refused.get_or_insert(why);
                        return None;
                    }
                    Fetched { status: answer.status, headers: answer.headers, bytes: bytes.into(), url: url.to_string() }
                }
                Err(error) => {
                    self.broken = Some(error);
                    return None;
                }
            };
            for (name, value) in &answer.headers {
                if name.eq_ignore_ascii_case("set-cookie") {
                    self.visitor.take_cookie(value, &url, self.now, false);
                }
            }
            let onward = matches!(answer.status, 301 | 302 | 303 | 307 | 308).then(|| answer.header("location")).flatten();
            let Some(onward) = onward.and_then(|onward| url.join(onward).ok()) else { return Some(answer) };
            if answer.status == 303 && method != "HEAD" || matches!(answer.status, 301 | 302) && method == "POST" {
                "GET".clone_into(&mut method);
                body.clear();
                headers.retain(|(name, _)| !name.eq_ignore_ascii_case("content-type"));
            }
            url = onward;
        }
        self.refused.get_or_insert_with(|| format!("{url} sends the page on and on."));
        None
    }

    fn ask(
        &mut self,
        method: &str,
        url: &str,
        headers: &[(String, String)],
        body: &[u8],
        kind: &str,
    ) -> std::io::Result<(Answer, Vec<u8>)> {
        self.watched.stop();
        self.wire.send(&Reply::Request { method, url, headers, kind, now: self.now }, body)?;
        let message = self.wire.read()?.ok_or(std::io::ErrorKind::UnexpectedEof)?;
        self.watched.start();
        Ok((serde_json::from_slice(&message.json)?, message.bytes))
    }
}

pub const AGENT: &str = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/159.0.0.0 Safari/537.36";

fn data(url: &str) -> Option<Fetched> {
    let (about, rest) = url.strip_prefix("data:")?.split_once(',')?;
    let bytes: Vec<u8> = percent_encoding::percent_decode_str(rest).collect();
    let (kind, bytes) = match about.strip_suffix(";base64") {
        Some(kind) => (kind, from_base64(&bytes)?),
        None => (about, bytes),
    };
    let kind = if kind.is_empty() { "text/plain;charset=US-ASCII" } else { kind };
    Some(Fetched {
        status: 200,
        headers: vec![("content-type".to_owned(), kind.to_owned())],
        bytes: bytes.into(),
        url: url.to_owned(),
    })
}

pub fn to_base64(bytes: &[u8]) -> String {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for three in bytes.chunks(3) {
        let whole = three.iter().fold(0, |all, one| all << 8 | u32::from(*one)) << (8 * (3 - three.len()));
        for at in 0..4 {
            out.push(if at <= three.len() { char::from(LETTERS[(whole >> (18 - 6 * at) & 63) as usize]) } else { '=' });
        }
    }
    out
}

pub fn from_base64(text: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let (mut bits, mut size) = (0_u32, 0);
    for letter in text {
        let value = match letter {
            b'A'..=b'Z' => letter - b'A',
            b'a'..=b'z' => letter - b'a' + 26,
            b'0'..=b'9' => letter - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' | b' ' | b'\n' | b'\r' | b'\t' => continue,
            _ => return None,
        };
        bits = bits << 6 | u32::from(value);
        size += 6;
        if size >= 8 {
            size -= 8;
            out.push((bits >> size) as u8);
        }
    }
    Some(out)
}

thread_local! {
    /// The page whose script or document runs on this thread.
    static PAGE: Cell<*mut Page> = const { Cell::new(std::ptr::null_mut()) };
    /// Whether a page of this thread ever had a frame, so that a script's page has to be looked up.
    static FRAMED: Cell<bool> = const { Cell::new(false) };
}

/// Where a context of scripts keeps its page.
const SLOT: i32 = 2;

/// Gives the scripts of `context` their page.
pub fn bind(context: v8::Local<v8::Context>, page: &mut Page) {
    // SAFETY: the page is boxed, and the browser keeps it until no script of the context runs any more.
    unsafe { context.set_aligned_pointer_in_embedder_data(SLOT, std::ptr::from_mut(page).cast()) };
}

/// The page that runs until this is dropped, when the one before it goes on.
pub struct Turn(*mut Page);

impl Turn {
    pub fn of(page: *mut Page) -> Self {
        Self(PAGE.replace(page))
    }

    /// The page whose script called the browser.
    pub fn called_by(scope: &v8::PinScope) -> Self {
        if !FRAMED.get() {
            return Self(PAGE.get());
        }
        let page = scope.get_current_context().get_aligned_pointer_from_embedder_data(SLOT).cast::<Page>();
        Self::of(if page.is_null() { PAGE.get() } else { page })
    }
}

/// Makes a page the one that runs while no other has its turn.
pub fn enter(page: &mut Page) {
    PAGE.set(page);
}

impl Drop for Turn {
    fn drop(&mut self) {
        PAGE.set(self.0);
    }
}

/// The page that runs on this thread.
///
/// A script, a style sheet and an image reach the browser through callbacks that carry no state of their own. Each
/// visitor has a thread, and the page that something runs for stands here, which is the open one or a frame in it.
pub fn current<'a>() -> Option<&'a mut Page> {
    // SAFETY: `Page::new` and `Turn` set the pointer to a boxed page that lives until `Page::drop` clears it, on the same
    // thread. No caller holds the reference across a call into a script.
    unsafe { PAGE.get().as_mut() }
}

/// Fetches what a page's markup and styles name.
struct Net;

impl NetProvider for Net {
    fn fetch(&self, _: usize, request: Request, handler: Box<dyn NetHandler>) {
        let url = request.url.to_string();
        let Some(page) = current() else { return handler.error(url, "no page is open".to_owned()) };
        let accept = request.headers.get("accept").and_then(|value| value.to_str().ok()).unwrap_or_default();
        let is_font = request.headers.get("sec-fetch-dest").is_some();
        let kind = if is_font { "font" } else if accept.starts_with("text/css") { "style" } else { "image" };
        let body = match &request.body {
            Body::Bytes(bytes) => bytes.to_vec(),
            Body::Form(_) | Body::Empty => Vec::new(),
        };
        let from = page.url.to_string();
        page.loads = true;
        match page.app().request(request.method.as_str(), &url, &[], &body, kind, &from) {
            Some(found) if found.status < 400 => handler.bytes(found.url, Bytes::from_owner(found.bytes)),
            Some(found) => handler.error(url, format!("the app answered {}", found.status)),
            None => handler.error(url, "no answer".to_owned()),
        }
    }
}

/// What an iframe shows: a page that stands on its own.
struct Shown(*mut Page);

impl Document for Shown {
    fn inner(&self) -> DocGuard<'_> {
        // SAFETY: the page lives until `Page::close` took this out of the iframe.
        DocGuard::Ref(unsafe { &(*self.0).document })
    }

    fn inner_mut(&mut self) -> DocGuardMut<'_> {
        // SAFETY: as above.
        DocGuardMut::Ref(unsafe { &mut (*self.0).document })
    }
}

/// The page that another one is in, and its iframe. A worker has none.
#[derive(Clone, Copy)]
pub struct Holder {
    page: *mut Page,
    pub node: Option<NodeId>,
}

pub struct Page {
    app: *mut App,
    /// Names the page among those of its visitor.
    pub number: i32,
    pub holder: Option<Holder>,
    /// Whose cookies and storage it uses. A page with no address of its own has those of the page it is in.
    pub home: Url,
    pub document: Box<BaseDocument>,
    /// Each node a script may name, by its number.
    ids: Vec<NodeId>,
    pub url: Url,
    pub referrer: String,
    pub origin_time: f64,
    /// Grows with each change of the document that a person or a style could tell.
    pub version: u64,
    /// The version the styles and boxes were worked out for, and the time.
    resolved: Option<(u64, f64)>,
    pub parser: Option<Parser>,
    pub leave: Option<Leave>,
    /// Whether something came that the page doesn't show yet.
    pub loads: bool,
    pub scrolled: Vec<NodeId>,
    pub values: HashMap<NodeId, String>,
    /// What is worth saying when the next call fails.
    pub notes: Vec<String>,
    pub errors: Vec<String>,
    pub printed: Vec<(String, String)>,
    pub lacks: Vec<String>,
    pub popups: Vec<String>,
    pub downloads: Vec<String>,
    /// What the page asked for that the browser doesn't show, such as a shadow tree.
    pub gaps: Vec<String>,
    pub document_number: u64,
    /// Where the visitor had scrolled to, when they come back to this page.
    pub came_back_to: Option<(f64, f64)>,
    /// The import map's names, and those of its scopes, the longest first.
    pub imports: Vec<(String, String)>,
    pub import_scopes: Vec<(String, Vec<(String, String)>)>,
    pub modules: HashMap<String, v8::Global<v8::Module>>,
    /// Each module's address by its hash.
    pub module_urls: HashMap<i32, String>,
    /// The modules this page is the first to run.
    pub fresh_modules: Vec<(u64, v8::Global<v8::Module>)>,
    /// What may load, until its element was told.
    pub awaited: Vec<NodeId>,
    pub quirky: bool,
    /// What the address's fragment names.
    pub target: Option<NodeId>,
    /// What the page's dialogs said.
    pub dialogs: Vec<String>,
}

static OWN_SHEET: LazyLock<UserAgentStylesheet> =
    LazyLock::new(|| UserAgentStylesheet::parse(include_str!("browser.css")));

impl Page {
    pub fn new(app: &mut App, url: Url, home: Url, referrer: String) -> Box<Self> {
        let config = DocumentConfig {
            viewport: Some(Viewport::new(app.size.0, app.size.1, 1.0, ColorScheme::Light)),
            base_url: Some(home.to_string()),
            ua_stylesheets: vec![UserAgentStylesheet::default_sheet(), OWN_SHEET.clone()],
            net_provider: Some(Arc::new(Net)),
            html_parser_provider: Some(Arc::new(HtmlProvider)),
            font_ctx: Some(app.fonts.clone()),
            ..Default::default()
        };
        let document_number = app.visitor.next_document();
        let mut page = Box::new(Self {
            number: i32::try_from(document_number).unwrap_or(i32::MAX),
            holder: None,
            home,
            app,
            document: Box::new(BaseDocument::new(config)),
            ids: Vec::new(),
            url,
            referrer,
            origin_time: app.now,
            version: 1,
            resolved: None,
            parser: None,
            leave: None,
            loads: false,
            scrolled: Vec::new(),
            values: HashMap::new(),
            notes: Vec::new(),
            errors: Vec::new(),
            printed: Vec::new(),
            lacks: Vec::new(),
            popups: Vec::new(),
            downloads: Vec::new(),
            gaps: Vec::new(),
            document_number,
            came_back_to: None,
            imports: Vec::new(),
            import_scopes: Vec::new(),
            modules: HashMap::new(),
            module_urls: HashMap::new(),
            fresh_modules: Vec::new(),
            awaited: Vec::new(),
            quirky: false,
            target: None,
            dialogs: Vec::new(),
        });
        // A script names the document by 0.
        let root = page.document.root_node().id;
        page.ids.push(root);
        page
    }

    /// Shows the page in an iframe of `holder`.
    pub fn show_in(&mut self, holder: &mut Self, node: NodeId) {
        FRAMED.set(true);
        self.holder = Some(Holder { page: holder, node: Some(node) });
        holder.document.hold_document(node, Some(Box::new(Shown(self))));
        holder.version += 1;
        self.fit();
    }

    /// Starts a page that nobody sees, as a worker of `holder` has.
    pub fn work_for(&mut self, holder: &mut Self) {
        FRAMED.set(true);
        self.holder = Some(Holder { page: holder, node: None });
    }

    /// Takes the page out of its iframe.
    pub fn close(&mut self) {
        if let Some((holder, node)) = self.frame() {
            holder.document.hold_document(node, None);
            holder.version += 1;
        }
    }

    pub fn held_by<'a>(&self) -> Option<&'a mut Self> {
        // SAFETY: a page closes its frames before it goes, and they stand on the same thread.
        self.holder.map(|holder| unsafe { &mut *holder.page })
    }

    /// The iframe the page is in.
    pub fn frame<'a>(&self) -> Option<(&'a mut Self, NodeId)> {
        Some((self.held_by()?, self.holder?.node?))
    }

    /// The page the test opened, which this one is or stands in.
    pub fn outermost<'a>(&mut self) -> &'a mut Self {
        let mut at: *mut Self = self;
        // SAFETY: as in `held_by`.
        while let Some(up) = unsafe { &*at }.held_by() {
            at = up;
        }
        // SAFETY: as in `held_by`.
        unsafe { &mut *at }
    }

    /// Where an iframe shows its page: its left and top in the window, its width and its height.
    pub fn frame_box(&mut self, node: NodeId) -> [f64; 4] {
        let _turn = Turn::of(self);
        self.fresh();
        let Some(rect) = self.document.get_client_bounding_rect(node) else { return [0.0; 4] };
        let Some(layout) = self.document.get_node(node).map(|node| *node.unrounded_layout()) else { return [0.0; 4] };
        let (border, padding) = (layout.border, layout.padding);
        let (left, top) = (f64::from(border.left + padding.left), f64::from(border.top + padding.top));
        let wide = rect.width - left - f64::from(border.right + padding.right);
        let high = rect.height - top - f64::from(border.bottom + padding.bottom);
        [rect.x + left, rect.y + top, wide.max(0.0), high.max(0.0)]
    }

    /// Takes the size of the iframe the page is in.
    pub fn fit(&mut self) {
        let Some((holder, node)) = self.frame() else { return };
        let [_, _, width, height] = holder.frame_box(node);
        let size = (width.round() as u32, height.round() as u32);
        if self.document.viewport().window_size != size {
            self.resize(size.0, size.1);
        }
    }

    pub fn app(&mut self) -> &mut App {
        // SAFETY: the session owns the app in a box for longer than each of its pages.
        unsafe { &mut *self.app }
    }

    pub fn now(&mut self) -> f64 {
        self.app().now
    }

    pub fn node(&self, number: i32) -> Option<NodeId> {
        self.ids.get(usize::try_from(number).ok()?).copied().filter(|id| *id != NodeId::default())
    }

    /// The number a script knows a node by, which is its place in the tree's storage: no node a script saw is dropped.
    pub fn number(&mut self, id: NodeId) -> i32 {
        if id == self.ids[0] {
            return 0;
        }
        let place = (id.as_u64() & u64::from(u32::MAX)) as usize;
        if place >= self.ids.len() {
            self.ids.resize((place + 1).max(self.ids.len() * 2), NodeId::default());
        }
        self.ids[place] = id;
        i32::try_from(place).unwrap_or(-1)
    }

    /// Time moved something in the page that `fresh` has to see.
    pub fn outdate(&mut self) {
        self.resolved = None;
    }

    /// Works out the styles and the boxes of the page as it is now.
    pub fn fresh(&mut self) {
        self.fit();
        let _turn = Turn::of(self);
        let now = self.now();
        if std::mem::take(&mut self.loads) {
            self.resolved = None;
        }
        if self.resolved.is_some_and(|(version, at)| version == self.version && at == now) {
            return;
        }
        if self.resolved.is_some_and(|(version, _)| version == self.version) && !self.document.is_animating() {
            return;
        }
        let since = Duration::from_secs_f64(((now - self.origin_time) / 1000.0).max(0.0));
        let before = self.document.viewport_scroll();
        if self.resolved.is_none_or(|(version, _)| version != self.version) {
            self.document.hold_look_inside();
        }
        let time = Timestamp::from_duration(since);
        self.document.resolve_frame(time);
        // A sheet that came with this frame may name fonts and sheets of its own.
        for _ in 0..8 {
            let has_fonts = blitz_dom::load_fonts();
            if !std::mem::take(&mut self.loads) && !has_fonts {
                break;
            }
            self.document.resolve_frame(time);
        }
        // What a container's size decides can change a size in turn, as in a container of a container.
        for _ in 0..4 {
            if !self.document.hold_containers() {
                break;
            }
            self.document.resolve_frame(time);
        }
        // A style sheet that came with this frame is no change of the page's.
        self.document.clear_changes();
        if self.document.viewport_scroll() != before {
            let root = self.ids[0];
            self.scrolled.push(root);
        }
        self.resolved = Some((self.version, now));
    }

    /// Starts to read an answer of the app as the page's HTML.
    pub fn read(&mut self, kind: &str, bytes: &[u8]) {
        let text = String::from_utf8_lossy(bytes);
        let html = if kind.contains("html") || kind.contains("xml") && !kind.contains("svg") {
            text
        } else {
            let text = text.replace('&', "&amp;").replace('<', "&lt;");
            format!("<html><head></head><body><pre>{text}</pre></body></html>").into()
        };
        let document: *mut _ = &raw mut *self.document;
        // SAFETY: the document stands in a box of the page, which drops its parser before it. The parser writes only in
        // `next_script`, while nothing else of the page runs.
        self.parser = Some(unsafe { Parser::new(document, &html) });
    }

    /// Reads on to the next script, or to the end of the page.
    pub fn next_script(&mut self) -> Option<NodeId> {
        let parser = self.parser.as_ref()?;
        let script = parser.next_script();
        self.quirky = parser.is_quirky();
        self.version += 1;
        for id in parser.take_marked() {
            natives::mark(self, id);
        }
        if script.is_none() {
            self.parser = None;
        }
        script
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        self.document.set_viewport(Viewport::new(width, height, 1.0, ColorScheme::Light));
        self.document.shadows_changed();
        self.version += 1;
    }

    /// The middle of the part of an element that the window shows.
    pub fn middle(&mut self, id: NodeId) -> Option<(f64, f64)> {
        self.fresh();
        let (width, height) = self.document.viewport().window_size;
        let rect = self.document.node_client_rects(id).into_iter().find(|rect| rect.width > 0.0 && rect.height > 0.0)?;
        let (left, top) = (rect.x.max(0.0), rect.y.max(0.0));
        let (right, bottom) = ((rect.x + rect.width).min(width.into()), (rect.y + rect.height).min(height.into()));
        if right <= left || bottom <= top {
            return Some((rect.x + rect.width / 2.0, rect.y + rect.height / 2.0));
        }
        Some(((left + right) / 2.0, (top + bottom) / 2.0))
    }

    /// Whether what a pointer hit is the element, something in it, or a label that stands for it.
    pub fn is_met(&self, id: NodeId, hit: &[NodeId]) -> bool {
        hit.contains(&id) || self.finder().labels(id).iter().any(|label| hit.contains(label))
    }

    pub fn finder(&self) -> Finder<'_> {
        Finder { document: &self.document, values: &self.values }
    }
}

impl Drop for Page {
    fn drop(&mut self) {
        if std::ptr::eq(PAGE.get(), self) {
            PAGE.set(std::ptr::null_mut());
        }
    }
}
