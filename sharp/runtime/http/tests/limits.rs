//! What ends a call whose server doesn't.

use std::io::Write;
use std::net::TcpListener;
use std::net::TcpStream;
use std::time::Duration;

use sharp_http::Call;

use crate::Must;
use crate::get;
use crate::refusal;
use crate::run;
use crate::server::left;
use crate::server::read_request;
use crate::server::serve;

const LIMIT: Duration = Duration::from_millis(50);
/// Far past the time any test takes, so a test that ends by it fails.
const LONG: Duration = Duration::from_mins(2);

/// A server that sends `start` and then nothing more.
fn stalling(start: &'static str) -> String {
    serve(move |_, mut stream: TcpStream| {
        if read_request(&mut stream).is_some() {
            stream.write_all(start.as_bytes()).must("the client waits for it");
            left(&mut stream);
        }
    })
}

fn failure(limited: impl Fn(Call) -> Call, address: &str) -> String {
    let call = limited(get(format!("http://{address}/")));
    let failure = run(async |client| refusal(client.send(call).await));

    failure.strip_prefix(&format!("Http.send: http://{address}/ failed: ")).must("the URL").to_owned()
}

#[test]
fn a_call_ends_at_its_timeout_before_its_head_and_inside_its_body() {
    for start in ["", "HTTP/1.1 200 OK\r\ncontent-length: 9\r\n\r\nhalf"] {
        let limited = |call| Call { timeout: Some(LIMIT), ..call };
        assert_eq!(failure(limited, &stalling(start)), "Operation timed out after 50 milliseconds");
    }
}

#[test]
fn a_silent_server_ends_a_call_at_its_read_timeout() {
    for start in ["", "HTTP/1.1 200 OK\r\ncontent-length: 9\r\n\r\nhalf"] {
        let limited = |call| Call { timeout: Some(LONG), read_timeout: Some(LIMIT), ..call };
        assert_eq!(failure(limited, &stalling(start)), "the server sent nothing within 50 milliseconds");
    }
}

#[test]
fn a_connection_that_never_opens_ends_at_the_connect_timeout() {
    // The system opens the connection, and nobody answers the TLS handshake on it.
    let listener = TcpListener::bind("127.0.0.1:0").must("a free port");
    let port = listener.local_addr().must("its address").port();
    let call = Call { timeout: Some(LONG), connect_timeout: Some(LIMIT), ..get(format!("https://localhost:{port}/")) };
    let failure = run(async |client| refusal(client.send(call).await));

    assert!(failure.ends_with(" failed: no connection within 50 milliseconds"), "{failure}");
}

#[test]
fn an_answer_within_the_limits_comes_whole() {
    let (address, _requests) = crate::server::answering(|_| crate::server::answer("200 OK", "", "ok"));
    let call = Call {
        timeout: Some(LONG),
        read_timeout: Some(LONG),
        connect_timeout: Some(LONG),
        ..get(format!("http://{address}/"))
    };

    assert_eq!(run(async |client| client.send(call).await.must("an answer").body), b"ok".as_slice());
}
