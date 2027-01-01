//! An exchange as PHP# code runs it, a step at a time.

use std::io::Write;
use std::net::TcpListener;
use std::net::TcpStream;
use std::sync::Arc;
use std::sync::mpsc;
use std::time::Duration;

use bytes::Bytes;
use sharp_http::HttpClient;
use tokio_rustls::TlsAcceptor;

use crate::Must;
use crate::refusal;
use crate::run;
use crate::server::answer;
use crate::server::answering;
use crate::server::left;
use crate::server::read_chunk;
use crate::server::read_head;
use crate::server::read_request;
use crate::server::serve;
use crate::tls;

/// The request of a call with these fields, for the step `step`.
fn call(step: &str, fields: &[(&str, &[u8])], body: &[u8]) -> Vec<u8> {
    let mut request = format!("{step}\n").into_bytes();
    let mut write = |value: &[u8]| {
        request.extend(format!("{}:", value.len()).into_bytes());
        request.extend(value);
    };
    for (name, value) in fields {
        write(name.as_bytes());
        write(value);
    }
    write(b"");
    request.extend(body);

    request
}

/// What a step gives, or why it failed.
async fn step(client: &Arc<HttpClient>, request: impl Into<Bytes>) -> Result<Vec<u8>, String> {
    let answer = client.run(request.into()).await;
    match answer.split_first() {
        Some((b'+', given)) => Ok(given.to_vec()),
        Some((b'-', why)) => Err(String::from_utf8(why.to_vec()).must("a message")),
        _ => panic!("no answer"),
    }
}

async fn begin(client: &Arc<HttpClient>, fields: &[(&str, &[u8])]) -> String {
    let number = step(client, call("begin", fields, b"")).await.must("an exchange");

    String::from_utf8(number).must("a number")
}

async fn read(client: &Arc<HttpClient>, number: &str) -> Result<Vec<u8>, String> {
    step(client, format!("read\n{number}")).await
}

async fn write(client: &Arc<HttpClient>, number: &str, bytes: &str) -> Vec<u8> {
    step(client, format!("write\n{number}\n{bytes}")).await.must("a write never fails")
}

async fn is_closed(client: &Arc<HttpClient>, number: &str) -> bool {
    refusal(read(client, number).await) == "the request was cancelled"
}

#[test]
fn one_step_sends_a_call_and_gives_its_answer() {
    let (address, requests) = answering(|_| answer("201 Created", "x-id: 7\r\n", "made"));
    let url = format!("http://{address}/");
    let fields: &[(&str, &[u8])] = &[("method", b"POST"), ("url", url.as_bytes()), ("header", b"X-A: b: c")];
    let given = run(async |client| step(&client, call("send", fields, b"a\n\nb")).await);

    assert_eq!(given.as_deref(), Ok(b"201\nx-id: 7\ncontent-length: 4\n\nmade".as_slice()));
    let request = requests.recv().must("the request");
    assert_eq!((request.header("x-a"), request.body.as_slice()), (Some("b: c"), b"a\n\nb".as_slice()));
}

#[test]
fn a_written_body_reaches_the_server_a_part_at_a_time() {
    let (got, parts) = mpsc::channel();
    let address = serve(move |_, mut stream: TcpStream| {
        let Some(head) = read_head(&mut stream) else { return };
        assert_eq!(head.header("transfer-encoding"), Some("chunked"));
        while let Some(Some(chunk)) = read_chunk(&mut stream) {
            let _ = got.send(chunk);
        }
        stream.write_all(answer("200 OK", "", "whole").as_bytes()).must("the client waits for it");
    });
    run(async |client| {
        let url = format!("http://{address}/");
        let number = begin(&client, &[("method", b"POST"), ("url", url.as_bytes()), ("uploads", b"")]).await;
        for part in ["first", "second"] {
            assert_eq!(write(&client, &number, part).await, b"");
            // The server has each part before the next is written.
            let arrived = loop {
                match parts.try_recv() {
                    Ok(arrived) => break arrived,
                    Err(_) => tokio::time::sleep(Duration::from_millis(1)).await,
                }
            };
            assert_eq!(arrived, part.as_bytes());
        }
        let given = step(&client, format!("answer\n{number}")).await;
        assert_eq!(given.as_deref(), Ok(b"200\ncontent-length: 5\n\nwhole".as_slice()));
        assert!(is_closed(&client, &number).await);
    });
}

#[test]
fn a_body_that_is_cut_short_never_ends() {
    let (got, mut chunks) = tokio::sync::mpsc::unbounded_channel();
    let address = serve(move |_, mut stream: TcpStream| {
        let _ = read_head(&mut stream);
        for _ in 0..2 {
            let _ = got.send(read_chunk(&mut stream));
        }
    });
    run(async |client| {
        let url = format!("http://{address}/");
        let number = begin(&client, &[("method", b"POST"), ("url", url.as_bytes()), ("uploads", b"")]).await;
        write(&client, &number, "half").await;
        assert_eq!(chunks.recv().await, Some(Some(Some(b"half".to_vec()))));
        step(&client, format!("close\n{number}")).await.must("a close never fails");
        assert_eq!(write(&client, &number, "more").await, b"end");
        let closed = step(&client, format!("answer\n{number}")).await;
        assert_eq!(refusal(closed), "the request was cancelled");
        // The server reads no end of the body.
        assert_eq!(chunks.recv().await, Some(None));
    });
}

#[test]
fn a_streamed_answer_is_read_while_the_server_sends_it() {
    let (go, may_send) = mpsc::channel::<()>();
    let may_send = Arc::new(std::sync::Mutex::new(may_send));
    let address = serve(move |_, mut stream: TcpStream| {
        let _ = read_request(&mut stream);
        stream
            .write_all(b"HTTP/1.1 200 OK\r\ntransfer-encoding: chunked\r\n\r\n5\r\nfirst\r\n")
            .must("the client waits for it");
        may_send.lock().must("one server").recv().must("the test reads on");
        stream.write_all(b"6\r\nsecond\r\n0\r\n\r\n").must("the client waits for it");
        left(&mut stream);
    });
    run(async |client| {
        let url = format!("http://{address}/");
        let number = begin(&client, &[("method", b"GET"), ("url", url.as_bytes()), ("streams", b"")]).await;
        let head = step(&client, format!("answer\n{number}")).await;
        assert_eq!(head.as_deref(), Ok(b"200\ntransfer-encoding: chunked\n\n".as_slice()));
        assert_eq!(read(&client, &number).await.as_deref(), Ok(b"first".as_slice()));
        go.send(()).must("the server waits for it");
        assert_eq!(read(&client, &number).await.as_deref(), Ok(b"second".as_slice()));
        assert_eq!(read(&client, &number).await.as_deref(), Ok(b"".as_slice()));
        assert!(is_closed(&client, &number).await);
    });
}

#[test]
fn a_streamed_answer_that_stalls_or_breaks_fails_its_read() {
    let address = serve(|_, mut stream: TcpStream| {
        let Some(request) = read_request(&mut stream) else { return };
        stream.write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 9\r\n\r\nhalf").must("the client waits for it");
        if request.line.starts_with("GET /stalls") {
            left(&mut stream);
        }
    });
    run(async |client| {
        for (path, why) in [
            ("stalls", "the server sent nothing within 50 milliseconds"),
            ("breaks", "error reading a body from connection: end of file before message length reached"),
        ] {
            let url = format!("http://{address}/{path}");
            let fields: &[(&str, &[u8])] =
                &[("method", b"GET"), ("url", url.as_bytes()), ("read", b"50"), ("streams", b"")];
            let number = begin(&client, fields).await;
            step(&client, format!("answer\n{number}")).await.must("its head");
            assert_eq!(read(&client, &number).await.as_deref(), Ok(b"half".as_slice()));
            let failed = read(&client, &number).await;
            assert_eq!(failed, Err(format!("Http.send: {url} failed: {why}")));
            assert!(is_closed(&client, &number).await);
        }
    });
}

#[test]
fn a_close_ends_the_step_that_waits_and_the_connection() {
    let (gone, ended) = mpsc::channel();
    let (asked, arrived) = tokio::sync::oneshot::channel();
    let asked = Arc::new(std::sync::Mutex::new(Some(asked)));
    let address = serve(move |_, mut stream: TcpStream| {
        let _ = read_request(&mut stream);
        let asked = asked.lock().must("one server").take();
        let _ = asked.must("one request").send(());
        let _ = gone.send(left(&mut stream));
    });
    run(async |client| {
        let url = format!("http://{address}/");
        let number = begin(&client, &[("method", b"GET"), ("url", url.as_bytes())]).await;
        let waits = tokio::spawn({
            let (client, number) = (Arc::clone(&client), number.clone());
            async move { step(&client, format!("answer\n{number}")).await }
        });
        arrived.await.must("the server has the request");
        step(&client, format!("close\n{number}")).await.must("a close never fails");
        let waited = waits.await.must("no panic");
        assert_eq!(refusal(waited), "the request was cancelled");
        assert!(is_closed(&client, &number).await);
        // Lets the connection's own task end.
        while ended.try_recv().is_err() {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    });
}

#[test]
fn a_redirect_that_asks_for_a_written_body_again_is_returned() {
    let (address, _requests) = answering(|request| match request.line.as_str() {
        "POST /again HTTP/1.1" => answer("307 Temporary Redirect", "location: /seen\r\n", ""),
        "POST /found HTTP/1.1" => answer("302 Found", "location: /seen\r\n", ""),
        _ => answer("200 OK", "", ""),
    });
    run(async |client| {
        for (path, status) in [("again", b"307"), ("found", b"200")] {
            let url = format!("http://{address}/{path}");
            let fields: &[(&str, &[u8])] =
                &[("method", b"POST"), ("url", url.as_bytes()), ("redirects", b"50"), ("uploads", b"")];
            let number = begin(&client, fields).await;
            write(&client, &number, "paid").await;
            let given = step(&client, format!("answer\n{number}")).await.must("an answer");
            assert_eq!(&given[..3], status);
        }
    });
}

/// Over HTTP/2, which TLS chooses, each part of both bodies crosses while the other is still open.
#[test]
fn an_exchange_streams_both_ways_over_http_2() {
    let listener = TcpListener::bind("127.0.0.1:0").must("a free port");
    listener.set_nonblocking(true).must("a listener of tokio's");
    let address = listener.local_addr().must("its address");
    run(async |client| {
        let listener = tokio::net::TcpListener::from_std(listener).must("a listener of tokio's");
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.must("the client connects");
            let stream = TlsAcceptor::from(tls::config(b"h2")).accept(stream).await.must("TLS");
            let mut connection = h2::server::handshake(stream).await.must("HTTP/2");
            let (request, mut respond) = connection.accept().await.must("a request").must("a request");
            let echo = tokio::spawn(async move {
                let mut body = request.into_body();
                let response = http::Response::builder().status(200).body(()).must("a head");
                let mut sends = respond.send_response(response, false).must("the client waits for it");
                while let Some(part) = body.data().await {
                    sends.send_data(part.must("a part"), false).must("the client reads it");
                }
                sends.send_data(Bytes::new(), true).must("the client reads it");
            });
            while connection.accept().await.is_some() {}
            echo.await.must("no panic");
        });
        let url = format!("https://{address}/");
        let roots = tls::trusting(String::new()).tls.roots;
        let fields: &[(&str, &[u8])] =
            &[("method", b"POST"), ("url", url.as_bytes()), ("roots", &roots), ("uploads", b""), ("streams", b"")];
        let number = begin(&client, fields).await;
        write(&client, &number, "ping").await;
        let head = step(&client, format!("answer\n{number}")).await;
        assert_eq!(head.as_deref(), Ok(b"200\n\n".as_slice()));
        assert_eq!(read(&client, &number).await.as_deref(), Ok(b"ping".as_slice()));
        assert_eq!(read(&client, &number).await.as_deref(), Ok(b"".as_slice()));
        drop(client);
        server.abort();
    });
}

#[test]
fn a_request_that_names_no_step_or_setting_is_refused() {
    run(async |client| {
        let refused = step(&client, "fly\n").await;
        assert_eq!(refusal(refused), "the HTTP client has no step fly");
        let refused = step(&client, call("send", &[("colour", b"red")], b"")).await;
        assert_eq!(refusal(refused), "the HTTP client has no setting colour");
        let refused = step(&client, "send\n9:short").await;
        assert_eq!(refusal(refused), "the request is cut short");
    });
}
