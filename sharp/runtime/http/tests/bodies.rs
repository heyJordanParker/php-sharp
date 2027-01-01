//! What a call sends and what its answer holds.

use crate::Must;
use crate::get;
use crate::post;
use crate::run;
use crate::server::answer;
use crate::server::answering;

#[test]
fn a_call_sends_its_method_headers_and_body_and_gives_the_whole_answer() {
    let (address, requests) = answering(|_| answer("404 Not Found", "x-seen: one\r\nx-seen: two\r\n", "gone"));
    let answer = run(async |client| {
        let mut call = post(format!("http://{address}/orders?id=7"), b"\xFF\x00tea");
        call.headers.push(("X-Token".to_owned(), "abc".to_owned()));

        client.send(call).await.must("an answer")
    });

    assert_eq!((answer.status, answer.body.as_ref()), (404, b"gone".as_slice()));
    let seen: Vec<_> = answer.headers.get_all("x-seen").iter().map(|value| value.as_bytes()).collect();
    assert_eq!(seen, [b"one", b"two"]);
    let request = requests.recv().must("the request");
    assert_eq!(request.line, "POST /orders?id=7 HTTP/1.1");
    assert_eq!(request.header("x-token"), Some("abc"));
    assert_eq!(request.header("content-length"), Some("5"));
    assert_eq!(request.body, b"\xFF\x00tea");
}

#[test]
fn a_connection_is_kept_for_the_next_call_and_none_for_a_call_that_names_its_address() {
    let (address, requests) = answering(|_| answer("200 OK", "", "ok"));
    run(async |client| {
        for _ in 0..2 {
            client.send(get(format!("http://{address}/"))).await.must("an answer");
        }
        for _ in 0..2 {
            let mut call = get(format!("http://{address}/").replace("127.0.0.1", "shop.example"));
            call.address = Some([127, 0, 0, 1].into());
            client.send(call).await.must("an answer");
        }
    });

    let connections: Vec<_> = requests.iter().take(4).map(|request| request.connection).collect();
    assert_eq!(connections, [0, 0, 1, 2]);
}

#[test]
fn a_long_answer_comes_whole() {
    let (address, _requests) = answering(|_| answer("200 OK", "", &"0123456789".repeat(100_000)));
    let answer = run(async |client| client.send(get(format!("http://{address}/"))).await.must("an answer"));

    assert_eq!(answer.body, "0123456789".repeat(100_000).as_bytes());
}
