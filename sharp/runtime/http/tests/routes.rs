//! Where a call goes: the redirects it follows, and the proxy it goes through.

use std::io::Write;
use std::net::TcpStream;
use std::sync::mpsc;

use sharp_http::Proxy;

use crate::Must;
use crate::get;
use crate::post;
use crate::refusal;
use crate::run;
use crate::server::answer;
use crate::server::answering;
use crate::server::read_head;
use crate::server::serve;
use crate::tls;

#[test]
fn a_redirect_is_followed_up_to_the_limit_as_the_status_asks() {
    let (address, requests) = answering(|request| match request.line.split(' ').nth(1) {
        Some("/found") => answer("302 Found", "location: seen\r\n", ""),
        Some("/kept") => answer("307 Temporary Redirect", "location: /seen\r\n", ""),
        Some("/round") => answer("302 Found", "location: /round\r\n", "round"),
        _ => answer("200 OK", "", "seen"),
    });
    run(async |client| {
        for (path, redirects) in [("found", 50), ("kept", 50), ("found", 0), ("round", 2)] {
            let mut call = post(format!("http://{address}/{path}"), b"paid");
            call.headers =
                ["Authorization", "Content-Type", "X-Kept"].map(|name| (name.to_owned(), "set".to_owned())).into();
            call.redirects = redirects;
            let status = client.send(call).await.must("an answer").status;
            assert_eq!(status, if path == "round" || redirects == 0 { 302 } else { 200 });
        }
    });

    let asked: Vec<_> = requests.try_iter().collect();
    let lines: Vec<_> = asked.iter().map(|request| request.line.trim_end_matches(" HTTP/1.1")).collect();
    assert_eq!(
        lines,
        [
            "POST /found",
            "GET /seen",
            "POST /kept",
            "POST /seen",
            "POST /found",
            "POST /round",
            "GET /round",
            "GET /round",
        ]
    );
    let (got, posted) = (&asked[1], &asked[3]);
    assert_eq!(
        [got.header("content-type"), got.header("x-kept"), got.header("authorization")],
        [None, Some("set"), None]
    );
    assert_eq!((posted.header("content-type"), posted.body.as_slice()), (Some("set"), b"paid".as_slice()));
    assert_eq!(posted.header("authorization"), None);
}

fn proxy(address: &str) -> Option<Proxy> {
    Some(Proxy { url: format!("http://{address}"), authorization: Some("Basic YWRhOnNlY3JldA==".to_owned()) })
}

#[test]
fn a_proxy_gets_the_whole_url_and_its_authorization() {
    let (address, requests) = answering(|_| answer("200 OK", "", "by proxy"));
    let answer = run(async |client| {
        let mut call = get("http://shop.example/tea".to_owned());
        call.proxy = proxy(&address);

        client.send(call).await.must("an answer")
    });

    assert_eq!(answer.body, b"by proxy".as_slice());
    let request = requests.recv().must("the request");
    assert_eq!(request.line, "GET http://shop.example/tea HTTP/1.1");
    assert_eq!(request.header("host"), Some("shop.example"));
    assert_eq!(request.header("proxy-authorization"), Some("Basic YWRhOnNlY3JldA=="));
}

/// A proxy that tunnels to the host each `CONNECT` names, whose heads it hands on.
fn tunnelling() -> (String, mpsc::Receiver<crate::server::Request>) {
    let (asked, requests) = mpsc::channel();
    let address = serve(move |_, mut client| {
        let Some(request) = read_head(&mut client) else { return };
        let to = request.line.split(' ').nth(1).unwrap_or_default().to_owned();
        let _ = asked.send(request);
        let Ok(mut server) = TcpStream::connect(to) else { return };
        client.write_all(b"HTTP/1.1 200 Connection established\r\n\r\n").must("the client waits for it");
        let (mut from_client, mut to_server) =
            (client.try_clone().must("a second handle"), server.try_clone().must("a second handle"));
        std::thread::spawn(move || std::io::copy(&mut from_client, &mut to_server));
        let _ = std::io::copy(&mut server, &mut client);
    });

    (address, requests)
}

#[test]
fn a_proxy_tunnels_tls_and_the_server_never_sees_its_authorization() {
    let (proxy_address, tunnels) = tunnelling();
    let secure =
        tls::serve(|request, _| format!("authorization {}", request.header("proxy-authorization").unwrap_or("none")));
    let answer = run(async |client| {
        let mut call = tls::trusting(format!("https://{secure}/"));
        call.proxy = proxy(&proxy_address);

        client.send(call).await.must("an answer")
    });

    assert_eq!(answer.body, b"authorization none".as_slice());
    let tunnel = tunnels.recv().must("the tunnel's request");
    assert_eq!(tunnel.line, format!("CONNECT {secure} HTTP/1.1"));
    assert_eq!(tunnel.header("proxy-authorization"), Some("Basic YWRhOnNlY3JldA=="));
}

#[test]
fn a_proxy_that_refuses_a_tunnel_fails_the_call_with_its_status() {
    let (address, _requests) = answering(|_| answer("407 Proxy Authentication Required", "", ""));
    let refused = run(async |client| {
        let mut call = get("https://shop.example/".to_owned());
        call.proxy = proxy(&address);

        refusal(client.send(call).await)
    });

    assert!(refused.starts_with("Http.send: https://shop.example/ failed: "), "{refused}");
    assert!(refused.ends_with("the proxy refused to connect to shop.example:443 with status 407"), "{refused}");
}
