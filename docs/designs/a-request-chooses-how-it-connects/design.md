# A request goes to an address the app checked, limits its connect, and can follow redirects

## Request

The Architect, 12-24:

> okay, finish the laravel move & php# upgrades but orchestrate them effectively without too many useless slices & substeps; our builder agents can take ambitious work

- **"finish the laravel move":** an app's calls to other servers stay on Laravel's HTTP client, because `Sharp.Net` lacks three things they use. Each one becomes an argument of `HttpRequest`.
- **"without too many useless slices":** the three are one design and one build.

That app's orchestrator named the three: connect to an address the app already checked, limit the connect alone, and choose for each request whether it follows redirects.

## Related requests

- **12-14:** "we STILL want the same EF precedent". He wants .NET's shape for a library type that .NET has.

A search of his posts for the HTTP client, redirects and webhooks found none on this system.

## Problem

An app can't send every request it needs through `Http`:

- **A webhook can be turned against the app's own network.** A customer types the URL. The app resolves its host, refuses a private address, and has curl connect to the address it checked. `SystemHttp` resolves the host a second time, so a host that answers a public address first and `127.0.0.1` second gets the app's server to post to itself.
- **A payment provider that is down holds a buyer.** `HttpRequest.timeout` covers the whole call. An app gives its provider 3 s to connect and more time to answer, and tries three times. With one limit of 10 s, a buyer waits about 30 s where they wait about 9 s today.
- **A redirect can't be followed.** MaxMind answers each database download with one.

## Why

The app stays safe and quick when another server is hostile or down, and the developer needs no second HTTP client.

## Goal

"Are we fucking out of laravel yet?", the exit of a project from Laravel.

## Current state

`SystemHttp` resolves the host itself, has one limit for the whole call, and returns every 3xx.

## Solution

`HttpRequest` takes `connectTo`, `connectTimeout` and `allowAutoRedirect`. Each is optional, and a request without them does what it does today.

## User's perspective

- **They can** do the three things above, one request at a time.
- **Stays:** every call of today, and a 3xx is still returned unless the request says otherwise.
- **They give up** nothing.

## UX

A webhook, sent only to the address that was checked:

```sharp title="app/Webhooks.sharp"
const addresses = await this.dns.addresses(url.host);
const checked = this.publicAddress(addresses);
const answer = await this.http.send(new HttpRequest(
    HttpMethod.Post, url.value, headers, body, connectTo: checked,
));
```

A payment call: `timeout: Duration.ofSeconds(10), connectTimeout: Duration.ofSeconds(3)`. A download: `allowAutoRedirect: true`.

What the developer sees when it fails:

```text
IOException: Http.send: https://api.example.com/charges failed: no connection within 3000 milliseconds
ArgumentException: HttpRequest: `connectTo` with `allowAutoRedirect` would follow a redirect to an address
  nobody checked. Read the answer's `location`, check its address, and send a new request.
```

No `UX.md` changes.

## Architecture

```diff
  Sharp.Net
    HttpRequest     what to send
+     connectTo, connectTimeout, allowAutoRedirect, after today's last parameter
    SystemHttp      writes the request for the engine's client
+     three more lines after the time limit
  ext/sharp
    http.rs         the client, on hyper
+     one connector: the connect limit, around TLS, around the address, around TCP
+     two clients over it: one keeps connections, one keeps none
+     the redirects, inside the time limit of the whole call
    io.rs           the log export writes the three lines too, all empty
```

**`connectTo`.** The TCP connect goes to that address and the URL's port, and no name is resolved. TLS checks the certificate against the URL's host, and `Host` names it. It also holds for a URL whose host is itself an address. A replaced resolver would miss that one, because hyper asks no resolver for it.

**No kept connection crosses addresses.** hyper keeps connections by scheme and host, so a kept one could reach the wrong address. A request with `connectTo` uses the client that keeps none, and opens its own connection each time.

**`connectTimeout`** covers the name lookup, TCP and TLS, as .NET's does. It starts again for each redirect. A request on a kept connection connects to nothing, so it doesn't apply. A limit under 1 ms counts as 1 ms.

**`allowAutoRedirect`** does what .NET's `RedirectHandler` does:

- It follows 300, 301, 302, 303, 307 and 308 with a `location`, which may be relative, up to 50 times. After that it returns the last answer.
- 300, 301 and 302 turn a POST into a GET, and 303 turns every method but HEAD into one. The body and each `Content-` header go with it. 307 and 308 send the same method and body again.
- It drops `Authorization` at the first redirect.
- It doesn't go from https to http. It returns that answer.

**Measured** on a prototype of the connector with the vendored crates, against local servers:

```text
connectTo, http over IPv4 and IPv6            Host: shop.example
connectTo, https, certificate shop.example    answered
connectTo, https, URL names another host      refused: not valid for "other.example"
connectTo, http://192.0.2.1                   reached the given address
TLS never answers, limit 300 ms               failed after 302 ms
TCP never answers, limit 300 ms               failed after 302 ms
the answer takes 1 s, limit 300 ms            answered after 1,016 ms
two requests on the client that keeps none    two connections
```

The redirects are not in the prototype.

**The five questions:**

1. **One Precedent?** .NET's `SocketsHttpHandler`, with the three deviations below.
2. **Does it still hold?** Yes. `timeout` already copies `HttpClient.Timeout`.
3. **From first principles:** the checked address belongs to one request, since the next one has another. The limits and the redirects go beside it.
4. **Does today's Architecture support it?** Yes. The request already holds its time limit.
5. **One call for each action?** Yes, `Http.send`.

**The one new refusal:** `connectTo` with `allowAutoRedirect`, which would reopen the hole that `connectTo` closes.

**Decisions:** none added. No file moves, and none is deleted.

## Sharp.Net, `sharp/composer/library/Sharp/Net`

### Capabilities

```diff
  ## Routes and answers
  - A PHP# developer can answer an address with a page, JSON, text, a file, a redirect or a status.
  - A PHP# developer can read an address, its query, a form or a JSON body into one type.
  - A PHP# developer can trust that a value the type refuses answers 400 and names each wrong field.
  - A PHP# developer can build a link from the same declaration that answers it.
  - A PHP# developer can put a group of addresses behind a filter, such as a sign-in.
  - A PHP# developer can answer every address that no route holds.
  - A PHP# developer can let the pages of another site call an address.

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
+ - A PHP# developer can send a request to the exact address the app checked.
+ - A PHP# developer can limit how long a request takes to connect.
+ - A PHP# developer can choose whether a request follows redirects.
  - A PHP# developer can send an email.
  - A PHP# developer can look up a name in DNS.
  - A PHP# developer can read and build a URL, an IP address and an email address.
```

### Precedent

```diff
  - MCP tools: the official C# MCP SDK, `McpServerTool`.
+ - Requests to other servers: .NET's `HttpClient` on `SocketsHttpHandler`.
```

Three deviations:

- **The three stand on the request, not on a handler.** An effect object is created only in a module, once, so a handler can't hold an address that each webhook changes. `timeout` stands there already.
- **`connectTo` is an address,** where .NET's `ConnectCallback` is a function that opens the connection. The address is all an app decides.
- **`allowAutoRedirect` is false unless set,** where .NET's is true. PHP# apps get the 3xx today.

### API

```diff
  Http.get(string url) -> HttpResponse
  Http.send(HttpRequest request) -> HttpResponse
  new HttpRequest(
      HttpMethod method, string url, Map<string, string> headers = [:], Bytes? body = null,
      Duration? timeout = null, Map<int|string, Any?> form = [:], List<FormFile> files = [],
      string remoteAddress = "", string host = "",
+     IpAddress? connectTo = null, Duration? connectTimeout = null, bool allowAutoRedirect = false,
  )
```

Each new one is also a property to read, so a test finds it in `FakeHttp.sent`. `FakeHttp` doesn't change. Every other type of `Sharp.Net` is unchanged.

### Depends on

`Sharp.Time` and `ext/sharp`, as today.

## The I/O extension, `ext/sharp`

It has no Module files, and this design writes none, because the native build removes the engine it belongs to.

### Capabilities

none of its own.

### Precedent

hyper, as today. The connector is a stack of tower services, the way hyper-rustls wraps hyper's own.

### API

none that an app calls.

### Depends on

hyper, hyper-rustls and tokio, as today, and `url`, which is already vendored, for a relative `location`.

## Related work

Decisions: none. [Section 29 of the spec](../../spec.md) makes `Http` an effect with one real class that a module creates, so the three can't be settings of a second client.
Designs: none.

## Overlaps

none

## Plan

One push: the connector and the redirects in `http.rs`, then the three arguments, their documentation in `docs/spec.md`, and the Module files.

## Verification

- **The library:** PHP# tests against a local server, one for each line of `Done when`.
- **`ext/sharp`:** `Zend/tests/sharp/effect_http.phpt` still passes unchanged.

## Done when

Tests in PHP# show each of these, and fail before the change:

- A request to `https://shop.example` with `connectTo` a local server's address answers. The server saw `shop.example` in `Host` and in TLS. A certificate for another name is refused.
- Two requests to one host with two addresses reach two servers, also after a kept connection to that host.
- A connect with no answer fails at `connectTimeout`, before `timeout`. A slow answer on an open connection doesn't.
- With `allowAutoRedirect`, a 302 and a relative `location` are followed, a POST becomes a GET on 302 and stays one on 307, and `Authorization` doesn't reach the second server. Without it, the 302 is returned.
- `connectTo` with `allowAutoRedirect` throws `ArgumentException`.

## Revisions

- **1:** the first.
