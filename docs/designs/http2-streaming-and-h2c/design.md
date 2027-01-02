# Native HTTP/2 client and server streaming, trailers, and cleartext `h2c` (TCP + Unix sockets)

## Request

> own this & shape this & propose the shape to me. I want this not only shaped but planned & DONE in the next few hours
> (Architect, 01-02)

Add native HTTP/2 client and server bidirectional streaming, trailers (including trailers-only responses), cleartext `h2c` prior knowledge over TCP and Unix domain sockets, 20 MB+ single-message streaming without a 4 MB ceiling, and end-to-end cancellation on the native coroutine server and unified `sharp-http` client.

## Related requests

- Expose an `Arc<Notify>`-backed `HttpContext.requestAborted` cancellation seam so cross-coroutine wakeups can `select!` against peer disconnects without blocking this build.

## Problem

PHP#'s native HTTP/2 server only speaks HTTP/2 over TLS, eagerly buffers entire request bodies before invoking handlers, parks OS worker threads on write backpressure, and cannot listen on Unix sockets or send trailers. The client lacks cleartext `h2c`, Unix sockets, response/request trailers, and full-duplex bidirectional streaming.

## Why

Streaming HTTP/2 protocols (such as gRPC) require cleartext `h2c` over TCP and Unix sockets, bidirectional chunked bodies with backpressure, 20 MB+ messages without double-buffering, HTTP/2 trailers, and peer-cancellation detection.

## Goal

Ship complete, zero-sniffing, Kestrel-precedented HTTP/2 server and client streaming over TCP and Unix sockets on the native branch with `FakeHttp` testability.

## Current state

`sharp/runtime/server` runs `h2 0.4` over `TlsStream<TcpStream>` only, buffers `RecvStream` into `Vec<u8>`, and uses `std::thread::park_timeout` in `send_waiting`. `origin/build-sharp-net-http` (`sharp/runtime/http`) runs `hyper 1` + `h2 0.4` with `HttpStream`, `CancellationToken`, and `FakeHttp`, but lacks `h2c`, Unix sockets, trailers, and full-duplex `open()`.

## Root cause

HTTP/2 support was built for buffered unary TLS web pages rather than full-duplex streaming transports over TCP and Unix sockets.

## Solution

1. **Server transports & Kestrel `Endpoints` (`sharp/runtime/server`):** Make `http2<S>` generic over `TcpStream`, `UnixStream`, and `TlsStream`. Support Kestrel-style `[server.endpoints.*]` (`url = "http://127.0.0.1:8080"` or `url = "unix:/run/app.sock"`, `protocols = "http1" | "http2" | "http1-and-http2"`). Strictly follow Kestrel: `protocols = "http1"` (default on `http://`), `protocols = "http2"` (cleartext `h2c` prior knowledge on `http://` or `unix:`), and `protocols = "http1-and-http2"` (TLS ALPN only; rejected on cleartext, zero protocol sniffing).
2. **Unified `HttpStream` reader & server trailers:** Reuse `HttpStream : Iterable<Bytes>, Disposable` across both server and client, adding `public HttpHeaders trailers { get; }` (populated at EOF). Add `context.request.stream()` pulling lazily from `h2::RecvStream` with per-chunk `release_capacity` backpressure (unary `request.body` keeps working unchanged). Add `void trailer(string name, string value)` on `HttpResponseWriter` (sending a single trailers-only `HEADERS(END_STREAM)` frame when no `write`/`flush` occurred). Replace `std::thread::park_timeout` in `send_waiting` with coroutine-suspending `sharp_server::wait`.
3. **Full-duplex multiplexed client (`Sharp.Net.Http` + `FakeHttp`):** Keep `Url` pure RFC 3986; add `HttpRequest.withVersion(HttpVersion)` (`Auto | Http1 | Http2`, where `Http2` on `http://` uses `h2c` prior knowledge) and `withUnixSocket(string path)` (pooled per socket path so concurrent calls multiplex on one `h2c` connection). Keep `Http.send(request)` and add `Http.open(HttpRequest) -> Async<HttpDuplex>` (`write(Bytes)`, `closeSend(Map<string, string> trailers = [:])`, `response() -> Async<HttpResponse>`, `cancel()`, `dispose()`). Add optional `trailers` on `HttpResponse` and in-memory `HttpDuplex` on `FakeHttp.open()`.
4. **20 MB+ messages & end-to-end cancellation:** Configure `h2` windows on both server and client to 4 MiB stream / 16 MiB connection / 256 KiB max frame (adaptive client window, `max_concurrent_streams >= 1000`, zero 4 MB ceiling, zero double-buffering). Expose `context.requestAborted` (`CancellationToken`, wired to `h2::poll_reset` and `Arc<Notify>`). Passing `context.requestAborted` to `HttpRequest.withCancellation(...)` propagates cancellation end-to-end via `RST_STREAM(CANCEL)`.

## Ways

| Requirement / Capability | CURRENT | Native `h2` + `sharp-http` + strict Kestrel `protocols` (picked) | Cleartext 24-byte `h2c` sniff | PHP engine extension |
|---|---|---|---|---|
| Cleartext `h2c` on TCP + Unix sockets | no | yes | yes | no (PHP being removed) |
| Zero protocol-sniffing edge cases | yes | yes | no | n/a |
| 1,000 open streams w/o thread blocking | no | yes (84 MB RSS, 0 latency hit) | yes | no |
| 20 MB+ single message w/o 4 MB cap or double-buffering | no | yes (4/16 MiB, 256 KiB frames) | yes | no |
| Unified `HttpStream` across server + client + `FakeHttp` | no | yes | yes | no |

## User's perspective

Apps serve `h2c` and TLS `h2` over TCP or Unix sockets, stream 20 MB+ request and response bodies with trailers and peer cancellation, and call multiplexed `h2c` services through `Http.send` or `Http.open` with full `FakeHttp` unit tests.

## UX

```toml
[server.endpoints.h2c]
url = "unix:/run/app.sock"
protocols = "http2"
```

- Server: `context.request.stream()`, `context.response.trailer(name, value)`, `context.requestAborted`.
- Client: `HttpRequest.post(url).withVersion(HttpVersion.Http2).withUnixSocket(path).withCancellation(token)`, `http.open(req)` -> `HttpDuplex`, `stream.trailers`.
- No `UX.md` changes.

## Architecture

- **Build sequence (4 slices on native branch, basing on `origin/build-sharp-net-http`):**
  1. `sharp/runtime/http`: add `HttpVersion` (`h2c` `http2_only(true)`), `UnixStream` connector + per-path pooling, 4 MiB / 16 MiB / 256 KiB windows, trailers (`Part::Trailers` + `Download::trailers`), and split `end-upload` from `answer` for full-duplex `HttpDuplex`.
  2. `sharp/runtime/server` transport & writes: generic `http2<S>`, `[server.endpoints.*]` (`url`, `protocols`, `certificate`, strict Kestrel validation), `UnixListener` (unlink stale socket on bind), 4 MiB / 16 MiB / 256 KiB windows, `send_trailers` + trailers-only fast path, zero-copy coroutine-yielding `send_waiting`.
  3. `sharp/runtime/server` streaming reads & cancellation: lazy `RecvStream` -> `HttpStream` with per-chunk `release_capacity` and request trailers; `poll_reset` -> `Arc<Notify>` -> `HttpContext.requestAborted`.
  4. `Sharp.Net` + `FakeHttp` + native E2E: `HttpVersion`, `HttpDuplex`, `Http.open`, `HttpRequest.withVersion`/`withUnixSocket`/`stream()`, `HttpStream.trailers`, `HttpResponseWriter.trailer`, `HttpContext.requestAborted`, `FakeHttp.open` + response `trailers`.

### Architect's five questions

1. **One Precedent:** Yes. ASP.NET Core Kestrel (`Endpoints`, `Protocols`, `RequestAborted`, trailers) + `.NET HttpClient` (`HttpVersion`, `CancellationToken`, trailing headers).
2. **Module Precedent holds:** Yes. Matches `Sharp/Net/Precedent.md` directly.
3. **First principles:** Native stackful coroutines already suspend per stream at 83 KB RSS; making `h2` generic over `TcpStream`/`UnixStream`/`TlsStream` and unifying `HttpStream` avoids any duplicate framing or thread-per-stream overhead.
4. **Architecture support:** Yes. Builds directly on `sharp/runtime/server` (`h2 0.4` + `corosensei`) and `sharp/runtime/http` (`hyper 1` + `h2 0.4`).
5. **Simple, consistent API:** One `HttpStream` reader across server and client, one `trailer()` method on `HttpResponseWriter`, one `Http.open()` for bidi, and existing `CancellationToken`.

### Breadboard

none

## Sharp.Net, `sharp/composer/library/Sharp/Net`

### Capabilities

```diff
  # Sharp.Net

  ## Routes and answers
  - A PHP# developer can answer an address with a page, JSON, text, a file, a redirect or a status.
  - A PHP# developer can read an address, its query, a form or a JSON body into one type.
  - A PHP# developer can trust that a value the type refuses answers 400 and names each wrong field.
  - A PHP# developer can build a link from the same declaration that answers it.
  - A PHP# developer can put a group of addresses behind a filter, such as a sign-in.
  - A PHP# developer can answer every address that no route holds.
  - A PHP# developer can let the pages of another site call an address.
  - A PHP# developer can run work once the client has the whole response.
+ - A PHP# developer can serve cleartext HTTP/2 (`h2c`) and TLS HTTP/2 over TCP and Unix sockets with bidirectional body streaming, trailers, and peer cancellation.

  ## Visitors
  - A PHP# developer can sign a visitor in and out, and remember them.
  - A PHP# developer can sign in a second kind of user, such as an admin, beside the first.
  - A PHP# developer can end every sign-in of a user whose password changed.
  - A PHP# developer can decide what a signed-in user may do.
  - A PHP# developer can sign in a program with a bearer token.
  - A PHP# developer can send a link that resets a password or confirms an email address.
  - A PHP# developer can keep values for a visitor between requests.
  - A PHP# developer can read and write a cookie, and encrypt what it holds.
  - A PHP# developer can sign a link, so it can't be changed and ends in time.
  - A PHP# developer can trust that another site can't post a form in a visitor's name.
  - A PHP# developer can limit how often a client calls an address.
  - A PHP# developer can serve several tenants from one app.

  ## Agents
  - A PHP# developer can let an agent call a method as an MCP tool.
  - A PHP# developer can give an MCP tool its own name.
  - A PHP# developer can answer an MCP tool's call with structured content, or with a refusal.
  - A PHP# developer can await in an MCP tool.
  - A PHP# developer can serve a base class's MCP tools beside a class's own.
  - A PHP# developer can get the JSON Schema of a type that holds itself.

  ## Other servers
  - A PHP# developer can send a request to another server.
  - A PHP# developer can send a request to the exact address the app checked.
  - A PHP# developer can limit how long a request takes to connect.
  - A PHP# developer can choose whether a request follows redirects.
+ - A PHP# developer can send multiplexed HTTP/2 (`h2`/`h2c`) requests over TCP and Unix sockets with bidirectional body streaming, trailers, and cancellation.
  - A PHP# developer can send an email.
  - A PHP# developer can look up a name in DNS.
  - A PHP# developer can read and build a URL, an IP address and an email address.
```

### Precedent

- Server endpoints, protocols, cancellation, and trailers: ASP.NET Core Kestrel.
- Requests to other servers: .NET's `HttpClient` on `SocketsHttpHandler`.

### API

```diff
+ - `HttpVersion`: `Auto`, `Http1`, `Http2`
+ - `HttpRequest`: `withVersion(HttpVersion)`, `withUnixSocket(string)`, `stream() -> HttpStream`
+ - `HttpStream`: `trailers -> HttpHeaders`
+ - `HttpResponse`: `trailers -> HttpHeaders`
+ - `HttpResponseWriter`: `trailer(string name, string value)`
+ - `HttpContext`: `requestAborted -> CancellationToken`
+ - `Http`: `open(HttpRequest) -> Async<HttpDuplex>`
+ - `HttpDuplex`: `write(Bytes)`, `closeSend(Map<string, string> trailers = [:])`, `response() -> Async<HttpResponse>`, `cancel()`, `dispose()`
```

### Depends on

`sharp/runtime/server`, `sharp/runtime/http`, `Sharp.Testing.FakeHttp`.

## Related work

- Decisions: none.
- Designs: builds on `origin/build-sharp-net-http` and native coroutine server.
- Other projects: none.

## Overlaps

none.

## Verification

1. `cargo test -p sharp-http` and `sharp-server` tests covering TCP and Unix socket `h2c`, multiplexed streams, trailers, trailers-only responses, 20 MB+ single message transfer, and `RST_STREAM` cancellation.
2. Native E2E test (macOS and arm64 Linux) exercising unary, server-streaming, client-streaming, full-duplex bidi, trailers, 20 MB message, and cancellation over both TCP and Unix sockets.
3. `FakeHttp` unit tests covering `open()`, `HttpDuplex`, and response trailers.

## Done when

All Rust, `FakeHttp`, and native E2E tests pass on macOS and arm64 Linux for TCP and Unix socket `h2c`, streaming, trailers, 20 MB+ messages, and cancellation.

## Revisions

- 1: Initial design after Architect approval, with strict Kestrel `protocols` (zero cleartext sniffing), unified `HttpStream`, `Http.open()` -> `HttpDuplex`, and 4/16 MiB / 256 KiB windows.
