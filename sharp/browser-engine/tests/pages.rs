//! Opens each page of `tests/pages` and compares what it says with what Chrome 160 said, which `<page>.txt` holds. A page
//! writes lines with `log` and `box`, and names what a visitor does in a script of the type `application/steps`.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::{Read, Write};
use std::os::fd::OwnedFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command};

use serde_json::{Value, json};

struct Browser {
    program: Child,
    socket: PathBuf,
}

impl Browser {
    fn start(name: &str) -> Self {
        let socket = std::env::temp_dir().join(format!("browser-engine-{name}-{}.sock", std::process::id()));
        let _ = std::fs::remove_file(&socket);
        let listener = UnixListener::bind(&socket).expect("the socket is free");
        let program = Command::new(env!("CARGO_BIN_EXE_browser-engine"))
            .stdin(OwnedFd::from(listener))
            .spawn()
            .expect("the browser starts");
        Self { program, socket }
    }

    fn visitor(&self) -> Visitor {
        let stream = UnixStream::connect(&self.socket).expect("the browser listens");
        let mut visitor = Visitor { stream, now: 946_684_800_000.0 };
        let visit = json!({ "origin": "http://localhost", "public": null, "seed": 1, "width": 1280, "height": 720 });
        visitor.ask("visit", visit).expect("a visitor enters");
        visitor
    }
}

impl Drop for Browser {
    fn drop(&mut self) {
        let _ = self.program.kill();
        let _ = self.program.wait();
        let _ = std::fs::remove_file(&self.socket);
    }
}

struct Visitor {
    stream: UnixStream,
    now: f64,
}

impl Visitor {
    fn write(&mut self, json: &Value, bytes: &[u8]) {
        let json = json.to_string();
        let size = |length: usize| u32::try_from(length).expect("a message is small").to_le_bytes();
        let mut message = [size(json.len()), size(bytes.len())].concat();
        message.extend(json.as_bytes());
        message.extend(bytes);
        self.stream.write_all(&message).expect("the browser reads");
    }

    fn read(&mut self) -> (Value, Vec<u8>) {
        let mut sizes = [0; 8];
        self.stream.read_exact(&mut sizes).expect("the browser answers");
        let size = |at: usize| u32::from_le_bytes(sizes[at..at + 4].try_into().expect("four bytes")) as usize;
        let (mut json, mut bytes) = (vec![0; size(0)], vec![0; size(4)]);
        self.stream.read_exact(&mut json).expect("the message is whole");
        self.stream.read_exact(&mut bytes).expect("the message is whole");
        (serde_json::from_slice(&json).expect("the browser writes JSON"), bytes)
    }

    fn ask(&mut self, command: &str, mut fields: Value) -> Result<Value, String> {
        fields["do"] = command.into();
        fields["now"] = self.now.into();
        self.write(&fields, &[]);
        loop {
            let (said, bytes) = self.read();
            self.now = said["now"].as_f64().expect("the browser says the time");
            match said["is"].as_str() {
                Some("request") => {
                    let (status, headers, body) = answer(&said, &bytes);
                    let answer = json!({ "status": status, "headers": headers, "now": self.now, "refused": null });
                    self.write(&answer, &body);
                }
                Some("done") => return Ok(said["value"].clone()),
                _ => return Err(said["error"].as_str().unwrap_or_default().to_owned()),
            }
        }
    }
}

fn folder() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/pages")
}

/// The app of the pages: their own files, `/echo`, which says what it was asked, and `/redirect`, which leads there.
fn answer(said: &Value, body: &[u8]) -> (u16, Value, Vec<u8>) {
    let url = said["url"].as_str().unwrap_or_default();
    let url = url.trim_start_matches("http://localhost").trim_start_matches("http://pay.localhost");
    let header = |wanted: &str| {
        let all = said["headers"].as_array().into_iter().flatten();
        all.filter(|one| one[0] == wanted).filter_map(|one| one[1].as_str()).next().unwrap_or_default().to_owned()
    };
    let path = url.split(['?', '#']).next().unwrap_or_default();
    match path {
        "/echo" => {
            let quoted = |text: &str| Value::from(text).to_string();
            let body: String = body.iter().map(|byte| char::from(*byte)).collect();
            let method = said["method"].as_str().unwrap_or_default();
            let (kind, test) = (header("content-type"), header("x-test"));
            let told = [("method", method), ("url", url), ("type", &kind), ("test", &test), ("body", &body)];
            let told = told.map(|(name, value)| format!("{}: {}", quoted(name), quoted(value))).join(", ");
            (200, json!([["content-type", "application/json"]]), format!("{{{told}}}").into_bytes())
        }
        "/redirect" => (302, json!([["location", "/echo?to"]]), Vec::new()),
        _ => match std::fs::read(folder().join(path.trim_start_matches('/'))) {
            Ok(file) => {
                let kind = match path.rsplit('.').next() {
                    Some("html") => "text/html; charset=utf-8",
                    Some("js") => "text/javascript",
                    _ => "text/plain",
                };
                (200, json!([["content-type", kind]]), file)
            }
            Err(_) => (404, json!([["content-type", "text/plain"]]), b"nothing".to_vec()),
        },
    }
}

fn steps(page: &str) -> Vec<Vec<String>> {
    let Some((_, rest)) = page.split_once("application/steps\">") else { return Vec::new() };
    let steps = rest.split("</script>").next().unwrap_or_default();
    serde_json::from_str(steps).expect("the steps are lists of texts")
}

/// What a page said once every step was taken, and what its scripts failed with.
fn said(browser: &Browser, name: &str) -> Result<String, String> {
    let page = std::fs::read_to_string(folder().join(format!("{name}.html"))).map_err(|error| error.to_string())?;
    let mut visitor = browser.visitor();
    visitor.ask("open", json!({ "url": format!("/{name}.html") }))?;
    for step in steps(&page) {
        let given = |at: usize| step.get(at).cloned().unwrap_or_default();
        // `#frame >> #button` is the button in the frame's page.
        let mut at = Vec::new();
        for part in given(1).split(" >> ") {
            if !at.is_empty() {
                at.push(json!({ "by": "frame" }));
            }
            at.push(json!({ "by": "css", "selector": part }));
        }
        let click = |count: u32| json!({ "at": at, "button": 0, "count": count, "held": [], "force": false });
        match step[0].as_str() {
            "click" => visitor.ask("click", click(1))?,
            "dblclick" => visitor.ask("click", click(2))?,
            "fill" | "type" => visitor.ask(&step[0], json!({ "at": at, "text": given(2) }))?,
            "press" => visitor.ask("press", json!({ "at": null, "key": given(1) }))?,
            "select" => visitor.ask("select", json!({ "at": at, "values": [given(2)] }))?,
            "hover" => visitor.ask("hover", json!({ "at": at }))?,
            "log" => visitor.ask("evaluate", json!({ "script": format!("log({})", given(1)) }))?,
            other => return Err(format!("no step `{other}`")),
        };
    }
    let out = visitor.ask("evaluate", json!({ "script": "out.join('\\n')" }))?;
    let errors = visitor.ask("page", json!({ "what": "errors" }))?;
    let mut told = format!("{}\n", out.as_str().unwrap_or_default());
    for error in errors.as_array().into_iter().flatten() {
        let _ = writeln!(told, "{}", error.as_str().unwrap_or_default());
    }
    Ok(told)
}

#[test]
fn each_page_says_what_it_says_in_chrome() {
    let browser = Browser::start("pages");
    let mut wanted = BTreeMap::new();
    for file in std::fs::read_dir(folder()).expect("the pages are here") {
        let path = file.expect("the folder is read").path();
        if path.extension().is_some_and(|kind| kind == "txt") {
            let name = path.file_stem().and_then(|name| name.to_str()).expect("a name").to_owned();
            wanted.insert(name, std::fs::read_to_string(&path).expect("the record is read"));
        }
    }
    assert!(!wanted.is_empty());
    let mut wrong = String::new();
    std::thread::scope(|scope| {
        let running: Vec<_> = wanted.iter().map(|(name, wanted)| (name, wanted, scope.spawn(|| said(&browser, name)))).collect();
        for (name, wanted, page) in running {
            let said = page.join().expect("the page runs").unwrap_or_else(|why| format!("{why}\n"));
            let lines = wanted.lines().zip(said.lines().chain(std::iter::repeat("nothing")));
            let first = lines.enumerate().find(|(_, (wanted, said))| wanted != said);
            if let Some((at, (wanted, said))) = first {
                let _ = writeln!(wrong, "{name}, line {}:\n  Chrome: {wanted}\n  here:   {said}", at + 1);
            } else if wanted.lines().count() != said.lines().count() {
                let _ = writeln!(wrong, "{name} says more than in Chrome: {}", said.lines().last().unwrap_or_default());
            }
        }
    });
    assert!(wrong.is_empty(), "{wrong}");
}

#[test]
fn forty_visitors_see_their_own_page() {
    let browser = Browser::start("visitors");
    std::thread::scope(|scope| {
        for number in 0..40 {
            let browser = &browser;
            scope.spawn(move || {
                let mut visitor = browser.visitor();
                visitor.ask("open", json!({ "url": "/late.js" })).expect("the page opens");
                let set = format!("localStorage.mine = {number}; document.cookie = 'mine={number}'; globalThis.mine = {number}");
                visitor.ask("evaluate", json!({ "script": set })).expect("the page keeps it");
                let read = "[localStorage.mine, document.cookie, globalThis.mine].join()";
                let kept = visitor.ask("evaluate", json!({ "script": read })).expect("the page reads it");
                assert_eq!(kept, format!("{number},mine={number},{number}"));
            });
        }
    });
}

#[test]
fn a_visitor_finds_nothing_of_the_one_before() {
    let browser = Browser::start("turns");
    let marks = "globalThis.mine = 1; Array.prototype.mine = 1; localStorage.mine = 1; document.cookie = 'mine=1'; \
        Promise.reject(new Error('mine')); setTimeout(() => { throw new Error('mine'); }, 50)";
    let read = "[globalThis.mine, [].mine, localStorage.mine, document.cookie, Math.random(), performance.now(), history.length, \
        document.activeElement.localName, document.querySelectorAll('*').length, document.fonts.size].join()";
    let mut all = Vec::new();
    for _ in 0..6 {
        let mut visitor = browser.visitor();
        visitor.ask("open", json!({ "url": "/tree.html" })).expect("the page opens");
        all.push(visitor.ask("evaluate", json!({ "script": read })).expect("the page tells"));
        visitor.ask("open", json!({ "url": "/shadow.html" })).expect("a page with shadow trees opens");
        let _ = visitor.ask("evaluate", json!({ "script": format!("(() => {{ {marks} }})()") }));
    }
    assert!(all.iter().all(|one| *one == all[0]), "{all:#?}");
}

#[test]
fn a_script_that_breaks_ends_only_its_own_page() {
    let browser = Browser::start("faults");
    let mut one = browser.visitor();
    one.ask("open", json!({ "url": "/tree.html" })).expect("the page opens");
    let error = one.ask("evaluate", json!({ "script": "(function deep() { return deep(); })()" })).expect_err("it throws");
    assert!(error.contains("Maximum call stack size exceeded"), "{error}");
    let fill = "const all = []; for (;;) all.push(new Array(100_000).fill(all.length + 0.5))";
    let error = one.ask("evaluate", json!({ "script": format!("(() => {{ {fill} }})()") })).expect_err("it takes all memory");
    assert!(error.contains("took more than a gigabyte of memory"), "{error}");
    one.ask("open", json!({ "url": "/tree.html" })).expect("the visitor goes on");

    let mut other = browser.visitor();
    other.ask("open", json!({ "url": "/tree.html" })).expect("another page opens");
    let error = other.ask("click", json!({ "at": [{ "by": "role", "role": "button", "name": "Pay", "exact": false }], "button": 0, "count": 1, "held": [], "force": false }));
    assert!(error.expect_err("there is no such button").starts_with("no button \"Pay\"."));
}
