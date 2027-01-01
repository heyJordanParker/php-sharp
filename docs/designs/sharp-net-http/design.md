# Complete production HTTP client in Sharp.Net.Http

## Request

> 1 is fine. Do that on boxy & then run a review of everything vs spec
> (Architect, 01-01)

Close the production gaps in `Sharp.Net.Http` (`Http`, `SystemHttp`, `HttpRequest`, `HttpResponse`, `FakeHttp`) on the native runtime so PHP# apps need zero third-party HTTP client libraries.

## Related requests

- Remove PHP from PHP#'s compiler so no PHP engine runs a PHP# program.

## Problem

`Sharp.Net.Http` (`sharp/composer/library/Sharp/Net/Http.sharp`) only exposes `get(string url)` and `send(HttpRequest request)`, lacking first-class multipart uploads, streaming request/response bodies, explicit read/total timeouts, configurable retry/backoff policies, proxy/TLS configuration, cancellation, and a built-in `FakeHttp` test double.

## Why

Production services call external APIs, upload large files, stream SSE/chunked responses, enforce strict timeouts, and test HTTP integrations deterministically without pulling external PHP HTTP libraries.

## Goal

Provide one complete, native-speed, testable HTTP client in `Sharp.Net`.

## Current state

`Sharp.Net.Http` defines `get(string url)` and `send(HttpRequest request)` with basic connect timeout and redirect control; multipart, streaming bodies, read timeouts, retries, proxy/TLS options, and `FakeHttp` are missing.

## Root cause

`Sharp.Net.Http` was built as a minimal prototype for simple JSON/GET requests rather than covering the full production HTTP client surface.

## Solution

Expand `Sharp.Net.Http` (copying Rust `reqwest` / .NET `HttpClient`) on the native runtime (`hyper` / `reqwest` / `rustls` underneath) with:
- Full `HttpRequest` builder/options: method, URL + query params, headers, JSON/form/bytes/multipart/stream bodies, connect timeout, read/total timeout, redirect policy, proxy, custom TLS roots/client certs, and cancellation token.
- Streaming `HttpResponse` (`status`, `headers`, `text()`, `bytes()`, `json<T>()`, `stream()`).
- Connection pooling in `SystemHttp` and deterministic `FakeHttp` in `Sharp.Net` / `Sharp.Testing`.

## Ways

| Requirement / Capability | CURRENT | Native `Sharp.Net.Http` (`reqwest`/`hyper`, picked) | Third-party PHP `guzzle` |
|---|---|---|---|
| Native speed, zero PHP engine | partial | yes | no |
| Multipart, streaming, timeouts, proxy/TLS, `FakeHttp` | no | yes | partial |
| One typed PHP# `Http` effect | yes | yes | no |

## User's perspective

Developers inject `Http` (with `SystemHttp` in production and `FakeHttp` in tests), send typed JSON/form/multipart/streaming requests with explicit timeouts and cancellation, and stream large responses without buffering whole payloads in memory.

## UX

```sharp
const response = await this.http.send(
    HttpRequest.post("https://api.example.com/upload")
        .withMultipart([MultipartPart.file("doc", "a.pdf", bytes, "application/pdf")])
        .withTimeout(Duration.seconds(10))
);
```

No `UX.md` changes.

## Architecture

```text
Sharp.Net.Http (effect) -> SystemHttp (native runtime reqwest/hyper + rustls connection pool)
                        -> FakeHttp (in-memory deterministic test double)
```

### Architect's five questions

1. **One Precedent:** Yes. Rust `reqwest` / .NET `HttpClient` (pooled client, typed request/response, streaming, multipart, timeouts, TLS/proxy).
2. **Module Precedent holds:** Yes. Extends `Sharp.Net`'s existing `Http` effect cleanly.
3. **First principles:** One pooled `SystemHttp` owns connections/TLS/DNS; immutable `HttpRequest` describes one call; `HttpResponse` owns the response stream (`Disposable`).
4. **Architecture support:** Yes. `sharp/runtime` already links `tokio`/`h2`/`rustls` and exposes native intrinsics to `Sharp.Net`.
5. **Simple, consistent API:** One `Http` effect (`get`, `post`, `send`) with fluent `HttpRequest` builders and `FakeHttp`.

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
+ - A PHP# developer can send JSON, form, multipart, and streaming HTTP requests with read/total timeouts, proxy/TLS options, cancellation, and FakeHttp testing.
  - A PHP# developer can choose whether a request follows redirects.
  - A PHP# developer can send an email.
  - A PHP# developer can look up a name in DNS.
  - A PHP# developer can read and build a URL, an IP address and an email address.
```

### Precedent

- Rust `reqwest` / .NET `HttpClient` (pooled client, typed request/response, streaming, multipart, timeouts, TLS/proxy).

### API

```diff
  - `Http` effect (`SystemHttp`): `get(url)`, `send(request)`
+ - `HttpRequest`: `withQuery`, `withHeader`, `withJson`, `withForm`, `withMultipart`, `withStream`, `withConnectTimeout`, `withTimeout`, `withRedirects`, `withProxy`, `withTls`, `withCancellation`
+ - `HttpResponse` (`Disposable`): `status`, `headers`, `text()`, `bytes()`, `json<T>()`, `stream()`
+ - `MultipartPart`, `TlsOptions`, `ProxyOptions`, `FakeHttp`
```

### Depends on

`sharp/runtime` (`tokio`, `hyper`/`reqwest`, `rustls`).

## Related work

- Decisions: none.
- Designs: `docs/designs/sharp-io-storage/design.md` (S3 SigV4 runs over `Sharp.Net.Http`).
- Other projects: none.

## Overlaps

none.

## Verification

1. Integration tests against a local HTTP server verify JSON, form, multipart file upload, chunked streaming upload/download, redirect policies, connect/read timeouts, cancellation, and custom TLS roots on the native runtime.
2. Unit tests verify `FakeHttp` intercepts and asserts requests deterministically with zero network I/O.

## Done when

All new `Sharp.Net.Http` capabilities and `FakeHttp` pass native tests with zero regressions in existing `Sharp.Net` tests.

## Revisions

- 1: Initial design for Workstream 1 native stdlib build.
