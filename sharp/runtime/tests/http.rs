//! A native program's `Http`, against a server of the test. What a call sends and what its answer holds is tested with
//! the client, in `sharp/runtime/http`.

use std::io::Read;
use std::io::Write;
use std::mem::ManuallyDrop;
use std::net::TcpListener;
use std::net::TcpStream;
use std::sync::mpsc::{self, TryRecvError};

use sharp_runtime::compiled::Words;
use sharp_runtime::http::sharp_http_answer;
use sharp_runtime::http::sharp_http_closing;
use sharp_runtime::http::sharp_http_over;
use sharp_runtime::http::sharp_http_start;
use sharp_runtime::value::Held;
use sharp_runtime::value::Slot;
use sharp_runtime::value::Text;
use sharp_runtime::waits::sharp_wait;

fn text(bytes: &str) -> ManuallyDrop<Text> {
    ManuallyDrop::new(Text::of(bytes.as_bytes()))
}

fn held(words: Words) -> Held {
    // SAFETY: both are the two words of a value of any type, which the `Held` lets go of.
    unsafe { std::mem::transmute::<Words, Held>(words) }
}

fn slot(held: &Held) -> *const Slot {
    (&raw const *held).cast()
}

/// A `GET` of `address`, for the step `step`.
fn get(step: &str, address: &str) -> ManuallyDrop<Text> {
    let url = format!("http://{address}/");

    text(&format!("{step}\n6:method3:GET3:url{}:{url}0:", url.len()))
}

/// Runs a step to its end, as a program's `await` of it does.
fn run(request: ManuallyDrop<Text>) -> String {
    let step = held(sharp_http_start(request));
    // SAFETY: `step` holds the value `sharp_http_start` gave.
    while !unsafe { sharp_http_over(slot(&step)) } {
        sharp_wait();
    }
    // SAFETY: as above.
    let answer = unsafe { sharp_http_answer(slot(&step)) };

    String::from_utf8_lossy(&answer).into_owned()
}

/// Serves each connection with `serve` on a thread, and gives the address.
fn serving(serve: impl Fn(TcpStream) + Send + Clone + 'static) -> String {
    let Ok(listener) = TcpListener::bind("127.0.0.1:0") else { panic!("no free port") };
    let Ok(address) = listener.local_addr() else { panic!("no address") };
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let serve = serve.clone();
            std::thread::spawn(move || serve(stream));
        }
    });

    address.to_string()
}

fn read_head(stream: &mut TcpStream) {
    let (mut head, mut byte) = (Vec::new(), [0]);
    while !head.ends_with(b"\r\n\r\n") && stream.read_exact(&mut byte).is_ok() {
        head.push(byte[0]);
    }
}

/// A server that reads each request and never answers, and says when it has one and when its client left.
fn silent() -> (String, mpsc::Receiver<&'static str>) {
    let (says, said) = mpsc::channel();
    let address = serving(move |mut stream| {
        read_head(&mut stream);
        let _ = says.send("asked");
        let _ = stream.read(&mut [0]);
        let _ = says.send("left");
    });

    (address, said)
}

#[test]
fn a_step_gives_its_answer_on_each_thread_that_asks() {
    let address = serving(|mut stream| {
        loop {
            read_head(&mut stream);
            if stream.write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\n\r\nok").is_err() {
                return;
            }
        }
    });
    let asks: Vec<_> = std::iter::repeat_n(address, 4)
        .map(|address| std::thread::spawn(move || [(); 2].map(|()| run(get("send", &address)))))
        .collect();
    for ask in asks {
        let Ok(answers) = ask.join() else { panic!("a thread got no answer") };
        assert_eq!(answers, ["+200\ncontent-length: 2\n\nok"; 2]);
    }
}

#[test]
fn a_step_that_is_let_go_of_ends_its_call() {
    let (address, said) = silent();
    let step = held(sharp_http_start(get("send", &address)));
    assert_eq!(said.recv(), Ok("asked"));
    // SAFETY: `step` holds the value `sharp_http_start` gave.
    assert!(!unsafe { sharp_http_over(slot(&step)) });
    drop(step);
    assert_eq!(said.recv(), Ok("left"));
}

#[test]
fn a_call_ends_once_nothing_holds_the_value_that_closes_it() {
    let (address, said) = silent();
    let begun = run(get("begin", &address));
    let Some(number) = begun.strip_prefix('+') else { panic!("no exchange: {begun}") };
    let closing = held(sharp_http_closing(text(&format!("close\n{number}"))));
    let again = closing.clone();
    assert_eq!(said.recv(), Ok("asked"));
    drop(closing);
    assert_eq!(said.try_recv(), Err(TryRecvError::Empty));
    drop(again);
    assert_eq!(said.recv(), Ok("left"));
}
