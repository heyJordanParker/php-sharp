# A static lives as long as its app

## Request

none from the language owner. The data lane builder's profile of the 1-row DbContext page found that a native web app rebuilds each table's model on every request.

## Related requests

> I WANT RAW SPEED

A native web app then pays for a static cache once per worker.

## Problem

A native web app keeps a cache in a static, as `Sharp.Data` keeps each table's model in `EntityModel.built`. The native server drops every static as each request ends, so this page answers the same line three times:

```text
private static int hits = 0;
public async void main(HttpContext context) { Web.hits++; context.response.write(`hits ${Web.hits}\n`); }

$ curl :8080; curl :8080; curl :8080
hits 1
hits 1
hits 1
```

`EntityModel.mappingOf` then costs about 137,000 of the 1-row DbContext page's 240,000 instructions, on every request.

## Why

`docs/spec.md` line 925: "A static lives as long as the app runs ... each request sees what the last one left ... A host that runs several workers runs one app in each."

## Goal

The language owner's goal of a PHP# that runs up to 100 times faster.

## Current state

A request that waits on a time or a query pauses, and its thread answers other requests meanwhile (`pause` in `sharp/runtime/web/src/lib.rs`). Each request copies each class's statics on first use (`sharp_statics` in `sharp/runtime/src/statics.rs`, the list `COPIED`), carries the copy through each pause in `Kept`, and drops it with `statics::forget`. Commit `ef79b9a07b8` built this, on the native build's branch.

## Root cause

Commit `ef79b9a07b8` gave each request its own statics, "as on PHP's engine", because a paused request shares its thread with the requests that run while it waits. Nobody decided which app a request runs in after that, so the statics fell back to php-fpm's lifetime of one request.

## Solution

A worker is one app, one set of compiled statics, and one request holds it from its start to its end, as in FrankenPHP's worker mode. The server keeps a fixed number of workers, `workers` in `[server]`, 2 per CPU unless the project sets it: FrankenPHP's `num` and its default. Each worker lives on one thread, because an app's values never cross threads, and the threads hold exactly `workers` between them. Every request that has not started waits in one line for the whole server, as FrankenPHP's requests wait on one channel, and the first idle worker on any thread takes it. The request runs on its worker's thread, carries the worker through every pause, and gives it back as it ends. It writes its response from that thread, as a FrankenPHP worker writes to Go's response writer. A worker builds its statics on first use and keeps them until a new compile.

So requests that follow each other in a worker see what the last one left, two requests in flight never share a worker, and a server's statics take `workers` times one app's, never more.

A waiting request holds its worker but not its CPU. A page that waits long on its database therefore serves `workers` requests at once, and its developer raises `workers`, as on FrankenPHP. With a query of 1 ms, the 24 workers of a 12-CPU host answer 24,000 requests a second.

## Ways

| Wanted | CURRENT | A: one app per thread | B: one app per process | C: fixed workers, each held by one request |
| --- | --- | --- | --- | --- |
| A static cache lasts across requests | no | yes | yes | yes |
| No two requests in flight share statics | yes | no | no | yes |
| No code reaches a static from two threads | yes | yes | no | yes |
| The number of apps is fixed | no | yes | yes | yes |
| No request waits while a worker is idle | yes | no | no | yes |

A fails the second row: request A writes a static, waits on its query, and request B on the same thread overwrites it before A reads it back. B fails it on every thread, and the third row, because refcounts are plain `Cell<i64>` (`sharp/runtime/src/value.rs:49`). `shaping.md` holds the full fit check.

## User's perspective

A native web app answers `hits 1`, `hits 2`, `hits 3` with one worker, as under one php-http worker. With several workers, the counts interleave between them, as under php-http's several workers. The 1-row DbContext page drops by the 137,000 instructions of `EntityModel.mappingOf`.

## UX

A developer reads what a static keeps in `docs/spec.md` line 925, which changes so:

```diff
-... A host that runs several workers runs one app in each. A get-only static ...
+... A host that runs several workers runs one app in each. The native server runs
+`workers` of them, 2 per CPU unless `[server]` sets it, and a request holds one from
+its start to its end, so a request that waits keeps its own statics. A request that
+finds every worker busy waits for one. A get-only static ...
```

A developer whose pages wait long sets the number in `sharp.toml`:

```toml
[server]
workers = 64
```

`docs/spec.md` line 12602 names `workers` among `[server]`'s keys, and a value under 1 is the compile error any wrong `[server]` value gives.

## Architecture

- A1. `statics.rs` gets `AppStatics`, one app's compiled statics, which is `COPIED`'s list today, and a thread-local `WORKERS`: its thread's idle `AppStatics` and the count not yet built. `sharp_statics` reads the running request's `AppStatics` as it reads `COPIED` today.
- A2. The server gets one line, a channel every thread's connections send a request that has not started into. A thread takes from it only while `WORKERS` holds an idle or unbuilt worker, so the first free worker on any thread takes the oldest request, and a request in line holds no CPU permit. The request runs on that thread, and carries its connection's `Writing` there, as A7 says.
- A3. `statics::end(keep: bool)` gives the request's `AppStatics` back to `WORKERS` when `keep` holds, and otherwise drops it, so the thread builds one again. `App::handle` calls it in place of the `statics::forget()` after `sharp_shutdown`, with `keep` false after `request-timeout` or `heap-hard-limit`, so a half-run initial value never reaches the next request. A request that ends by `exit` or an exception keeps its worker, as a php-http worker does.
- A4. `Kept` carries the request's `AppStatics` through each pause, as it carries `COPIED` now. `statics::forget()` and `COPIED` go.
- A5. `Settings` in `sharp/runtime/server/src/lib.rs` gains `workers`, beside `request-timeout`, defaulting to 2 per CPU. `Generation::start` deals `workers` out over its threads one at a time, so they hold exactly `workers`, and `workers = 1` puts the one worker on one thread. A new compile starts a new generation, whose workers start unbuilt.
- A6. `docs/spec.md` lines 925 and 12602 change as the UX section shows.
- A7. The thread that runs a request writes its response, as on uWebSockets today. The request carries its `Writing` to its worker's thread, `Output::Http1` holds the `Transport` by `Arc`, and `Output::Http2` holds the stream's `SendResponse` and `SendStream`, which h2 lets any thread write. So `flush` and `finish` write without waiting from that thread, and `flush` gives `gone` as its own write found it. At the end the `Writing` goes back, and the connection's thread writes what the socket didn't take, as today. The head of `server/src/lib.rs` says so.

No object in an app's statics runs `__destruct` at a request's end: only the PHP-text interpreter arms one (`sharp/mago/crates/native/src/interpret.rs:1915`).

It copies FrankenPHP's worker mode, which `docs/architecture/slices/32-hosts.md` names for PHP#'s hosts, so one rule holds under php-http and the native server: a static lives as long as its worker's app, and a worker serves one request at a time. A developer still writes `Web.hits++`.

## The native runtime, `sharp/runtime`

### Capabilities

- None yet. A PHP# developer reaches the library through a native build, which no released sharp makes yet.

Unchanged.

### Precedent

FrankenPHP's worker mode, named for PHP#'s hosts in `docs/architecture/slices/32-hosts.md`.

### API

- unchanged: PHP's functions, each answering as it does on PHP's engine: `string`, `number`, `math`, `bcmath`, `pcre`, `filter`, `format`, `pack`, `password`, `base64`, `child`, `stream`, `csv`, `date`, `process`, `hash`, `html`, `json`, `url`, `clock`, `file`, `network`, `random`, `resource`, `sort`, `ctype`, `mbstring`, `mt`, `normalizer`, `var`, `ini`, `ini_file`, `memory`, `version`, `scan`, `signal`, `socket`, `syslog`, `iconv`, `idn`, `grapheme` and `array`.
- unchanged: PHP's `mixed` and `array`: `mixed` holds a value of any type, and an ordered array of them.
- unchanged: The values compiled code and these functions pass each other: `value` holds a `string`, a `List`, a `Map`, a `Set` and a closure, each one pointer to a counted object, and `shared` the value that variables hold together, as PHP's reference.
- unchanged: What compiled code and interpreted code find each other by: `names` declares a function, a class and its methods, and calls one by its name.
- unchanged: The functions compiled code calls: `value` joins and compares `string`s and builds and grows a `List`, a `Map` and a `Set`, `console` writes a line to standard output, or to PHP's output buffer when one is open, `record` writes the values a checked spec example claims, and `throw` names an exception's class, and ends the program on an exception no code catches, or when it has no memory left. `cycles` frees objects that only hold each other, and answers PHP's `gc_` functions. `any` makes a collection that goes into a `mixed` the array PHP reads it as. `any` puts a collection into a `mixed`: a `List` as the array PHP reads it as, a `Map` and a `Set` as themselves. `builtin` holds PHP's functions as compiled code calls them.
- unchanged: What a native test program says to `sharp test`, in `tests`: the tests of its share, then what each one threw.
- changed: The HTTP server, in `server`: `run` serves an `App`, such as a Rust function of a `Request` that returns a `Response`, over HTTP/1.1, and HTTP/2 on TLS. An app calls `flush`, `finish` and the rate limits while a request runs. php-http serves PHP's engine with it. `run_replaceable` serves it from a worker process, so the app's file can be replaced while it serves. <ins>Its settings take `workers`, the number of apps it keeps, and a request writes its response from the thread of the worker that runs it.</ins>
- changed: A native web program links `web`, which holds the library, the server and the interpreter, and calls `sharp_serve` with the function that answers a request. What PHP writes while a request is answered is in its response, and a `Console` line or a warning goes to standard output. In such a program each function and each turn of a loop reads `sharp_ending`, and asks `sharp_request_ended` once it isn't 0, which ends a request past `request-timeout`, or one that allocates past `heap-hard-limit`. <ins>Each request holds one worker's statics from its start to its end, and the next request of that worker gets them as it left them.</ins>

### Depends on

unchanged.

## Related work

Decisions: none.
Designs: `docs/architecture/slices/32-hosts.md`.
Other projects: none.

## Overlaps

The data lane counts its DbContext pages beside Rust with `EntityModel.mappingOf` left in, so this design's share shows on its own.

## Verification

In `sharp/bin/native-program`, beside its section where each of 64 waiting requests counts its own static:

- The hits page answers `hits 1`, `hits 2`, `hits 3` with `workers = 1` on a server of every thread count.
- With `workers = 4`, 4 requests that each wait 100 ms on one connection leave a fifth on that connection waiting until one ends, and with `workers = 5` the fifth answers at once, on another thread's worker.
- On two threads with `workers = 1`, a page run off its connection's thread that flushes, waits 100 ms and flushes again reaches the client in two parts over HTTP/1.1 and HTTP/2, and its flush gives `gone` once the client closed.
- A request cut by `request-timeout` inside a static's initial value leaves the next request to run the initial value again.
- A server that takes a new compile answers `hits 1` again.

## Done when

- The checks of Verification pass on the Mac test host and on Linux.
- The 1-row DbContext page drops by the cost of `EntityModel.mappingOf`, counted in instructions with callgrind.
- The bytes one app's statics hold after the 1-row page are stated, and resident memory under 96 clients beside today's.

## Revisions

- 1: first revision.
- 2: the server keeps a fixed number of workers, FrankenPHP's `num`, and a request past them waits; the spec's line 925 and `[server]`'s keys change.
- 3: the threads hold exactly `workers`, and every request waits in one line any free worker takes from, as FrankenPHP's channel.
- 4: a request writes its response from its worker's thread through the `Writing` it carries, so flushes, HTTP/2 streams and `gone` work on any thread.
