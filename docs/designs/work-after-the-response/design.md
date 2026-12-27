# A web app runs work once the visitor has the page

## Request
The Architect, 2026-12-26, on an app's move from Laravel to PHP#:

> make sure php# has all the CAPABILITIES you need for this to be clean

- **CAPABILITIES you need for this**: each thing the app's requests do today that they still have to do without Laravel. Recording a page view after the visitor has the page is one. This design adds the one call that is missing for it, `context.response.onCompleted(callback)`.
- **clean**: the call of the system `Sharp.Net` copies, ASP.NET Core, and no detour in the app.

The app's own request names the call: "ASP.NET Core has `HttpResponse.OnCompleted(Func<Task>)`, which runs its callback after the response has been sent to the client."

## Related requests
none

## Problem
A PHP# developer wants to record a page view without making the visitor wait for it. An app that answers through `Routes` has no place for that work. An app that publishes pages hit it while it moved its requests to `Routes`: it records every view of every page, so the wait would be on each of them.

Measured on PHP# 0.24.227, in an app whose filter records for 400 ms:

| The filter | What the visitor gets |
|---|---|
| records after `next` | the page, after 402 ms |
| calls `context.response.finish()`, then records | an empty 404, after 1 ms |

## Why
A page is as fast as its handler, whatever the app still has to do for that request.

## Goal
An app moves from Laravel to PHP# and keeps every capability.

## Current state
An app whose `main` writes the response itself calls `context.response.finish()` and works on. An app that uses `Routes` makes the visitor wait.

## Root cause
1. The visitor waits for the recording, because the recording runs in a filter.
2. It runs in a filter, because no code of the app runs later: `Routes.dispatch` writes the response as its last act, and the request ends.
3. `finish()` can't move the end forward, because in a filter the response is still a value on its way out, and nothing is written yet.

**Root cause:** `Sharp.Net` was given one way to work after the response, `finish()`, which needs the caller to be the one who writes the response. `Routes` then took the writing away from the app, and nobody gave the app the moment after it.

**Proof:** `Routes.dispatch` in `sharp/composer/library/Sharp/Net/Routes.sharp`, and the two measurements above.
**Measured for the stop:** on 0.24.223, a request that `exit` ended inside plain PHP, called from a running `async` member, left the next four requests answering 200. After the jump, none of four answered. `exit` skips `finally` and `using`, so the stop is the timeout's and not that one.

## Solution
`context.response.onCompleted(callback)` keeps an `async` callback for this request. Once the client has the whole response, the server awaits each callback, inside the request's scope. It is ASP.NET Core's `HttpResponse.OnCompleted`, with its order and its rule on a callback that throws.

## Ways
`onCompleted` won over `finish(response)` in a filter, which loses what an outer filter adds, and over a job on a queue, which needs a second process. [ways.md](ways.md) compares them.

## User's perspective
A developer writes the callback where the work belongs, in a filter, a handler or `main`. The visitor no longer waits. Nothing is given up: `finish()` stays as it is.

## UX
A filter counts a view:

```csharp
private async HttpResponse count(HttpContext context, Function<Async<HttpResponse>(HttpContext)> next)
{
    context.response.onCompleted(() => this.views.record(context.request.url));

    return await next(context);
}
```

The visitor gets the page at once. `views.record` runs after it.

- **Several callbacks** run one after another, the newest first, as in ASP.NET Core.
- **A callback that throws** is written to the app's `Logger`, as an uncaught throw of a request is. The next callback still runs, and the visitor keeps the response they have.
- **A callback that adds another** has it run too, next.
- **A handler that throws**: the visitor gets the 500, or the 400 of a refused request, and then the callbacks run.
- **A test**: `TestServer.send` returns after the callbacks ran, so the test reads what they recorded.
- **A visitor who left early** stops the handler at its next flush, in every request, with a callback or without. That is so today. New is how it stops: its `finally` blocks run and its `using` values are disposed, as when a `timeout` ends a call. Then the callbacks run.
- **`Process.exit`, a fatal error, or the request's time limit** ends the request, and no further callback runs. A callback counts toward the request's time limit, as work after `finish()` does today.

UX.md: none.

## Architecture
Before:

```mermaid
flowchart TB
  main["main maps the routes"] --> dispatch["Routes.dispatch: filters and handler"]
  dispatch --> written["writes the response"]
  written --> scope["the request's scope ends"]
  scope --> sent["the server sends the response"]
```

After:

```mermaid
flowchart TB
  main["main maps the routes"] --> dispatch["Routes.dispatch: filters and handler"]
  dispatch --> written["writes the response, or a throw's problem details"]
  written --> any{"a callback is kept?"}
  any -->|no| scope["the request's scope ends, as today"]
  any -->|"yes, new"| finish["feature.finish: the client has it all"]
  finish --> run["awaits each callback, newest first"]
  run --> scope
```

- **`HttpResponseWriter`** owns the list of callbacks, because the response is what completes. A new `internal static async void complete(HttpContext context)` finishes the response and awaits the callbacks. With an empty list it does nothing.
- **`sharp_run_program`** in `ext/sharp/sharp.c` calls `complete` once, after the route's dispatch, inside the scope. It is the one function both `php-http` and `TestServer` run a front controller through, so an app without `Routes` and a test get the same.
- **The host, `sapi/http/http_sapi.c`**, decides today what a throw answers only after the scope has ended. It has to decide that before `complete`, so `finish` sends the 500 or the 400 and never a half-written 200. The answer to a throw is then made in one place, for a request with callbacks and one without.
- **A client that is gone** stops the handler at its next flush, in every request. Today that flush is a `zend_bailout`, which jumps out of the program: no `finally` runs, nothing is disposed, and no code of the app could follow. The flush will throw the stop that ends a call at its `timeout`, `zend_throw_graceful_exit`. It unwinds to `sharp_run_program`, which calls `complete`. The driver passes it through every call that runs, as it passes the end of `Process.exit`, so a `timeout` around the write doesn't take it for its own end.
- **Plain PHP keeps its rule:** a request that called `ignore_user_abort(true)` runs on.

The rule for the boundary: the library holds the order and the errors, the host holds the sending. The native web server therefore needs one call to `complete` and nothing of its own.

No check refuses anything.

[ways.md](ways.md) answers the five questions.

Data and files: none added. Decisions: none.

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
+- A PHP# developer can run work once the client has the whole response.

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
 - A PHP# developer can send an email.
 - A PHP# developer can look up a name in DNS.
 - A PHP# developer can read and build a URL, an IP address and an email address.
```

### Precedent
The web server and its routes copy ASP.NET Core. Two deviations:

- **A gone client stops the handler at its next flush.** ASP.NET Core lets the handler run on, drops what it writes, and tells it through `RequestAborted`, which each handler has to pass on. PHP# stops it today, and a streamed page that never ends relies on that. `one-method-answers-every-client` has the same rule: a client that leaves ends the method, and its `finally` blocks run.
- **One form of the call.** ASP.NET Core also has an overload that takes a state object, for callers that avoid a closure. PHP# has the closure alone, so there is one way.

### API
`HttpResponseWriter`, whole. No other type of the Module changes.

```diff
 void status(int code)
 void header(string name, string value)
 void cookie(string name, string value, CookieOptions? options = null)
 void deleteCookie(string name, CookieOptions? options = null)
 void write(string|Component|Bytes content)
 void flush()
 void finish()
+void onCompleted(Function<Async<void>()> callback)
```

### Depends on
`Sharp.Data`, `Sharp.Encoding`, `Sharp.JsonSchema`, `Sharp.Security`, `Sharp.Text` and `Sharp.Time`, as today.

## Related work
Decisions: none
Designs:
- [One method answers every client](../one-method-answers-every-client/design.md) changes how `Routes` maps. It leaves `dispatch` as the one end of a request, so the two meet in no line.
- [A fatal error ends with its request](../a-fatal-error-ends-with-its-request/design.md) decides what a fatal error answers, and puts the driver's state back after a jump. This design leaves both. A client that leaves no longer causes such a jump.

Other projects: the app registers its recording with `onCompleted`.

## Overlaps
`finish()` and `onCompleted` both let work run after the response. ASP.NET Core has both, as `CompleteAsync` and `OnCompleted`, for two callers: the one who writes the response ends it, and anyone else waits for its end. `HttpResponseWriter` owns both.

## Verification
[verification.md](verification.md) names each test: the library's, the host's, the gone client's and the cost.

## Done when
- In an app served by `sharp run`, a filter keeps a callback that takes 400 ms. `curl -w '%{time_total}'` gives the page with status 200 in under 20 ms, and the callback's line is in the log after it.
- `sharp test` passes a test that reads what the callback recorded, right after `send`.

## Revisions
- 2: a gone client stops every request the same way, with its `finally` blocks run. In revision 1 a kept callback let the handler run on.
- 1: the first.
