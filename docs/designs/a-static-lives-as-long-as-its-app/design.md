# A static lives as long as its app

## Request

none from the language owner. The data lane builder's profile of the 1-row DbContext page found that a native web app rebuilds each table's model on every request.

## Related requests

> I WANT RAW SPEED

> make PHP#'s RUNNING side up to 100x faster

After this design, a native web app pays for a static cache once per app it keeps, not once per request.

## Problem

A developer's native web app keeps a cache in a static, as `Sharp.Data` keeps each table's model in `EntityModel.built`. The native server drops every static as each request ends, so this page answers the same line three times:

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

The native server runs a thread per CPU. A request that waits on a time or a PostgreSQL query pauses, and its thread answers other requests meanwhile (`pause` in `sharp/runtime/web/src/lib.rs`). Each request gets its own copy of each class's statics on first use (`sharp_statics` in `sharp/runtime/src/statics.rs`, the list `COPIED`), carries it through each pause in `Kept`, and drops it with `statics::forget` as it starts and as it ends. The commit that built this, `ef79b9a07b8`, is on the native build's branch and not on master.

## Root cause

Commit `ef79b9a07b8` gave each request its own statics, "as on PHP's engine", because a paused request shares its thread with the requests that run while it waits. So a thread no longer serves one request at a time, and nobody decided which app a request runs in after that. The spec's "one app in each worker" lost the worker that held one app, and the statics fell back to php-fpm's lifetime of one request.

## Solution

An app is one set of compiled statics, and one request holds it from its start to its end. Each thread keeps a stack of idle apps. A request takes the top one as it starts, or a new one when none is idle, carries it through every pause, and gives it back as it ends. Requests that follow each other on a thread therefore run in one app and see what the last one left, and two requests in flight never share one.

## Ways

| Wanted | CURRENT | A: one app per thread | B: one app per process | C: one app per request in flight, kept |
| --- | --- | --- | --- | --- |
| A static cache lasts across requests | no | yes | yes | yes |
| Each request sees what its app's last request left | no | yes | yes | yes |
| A new compile starts fresh statics | yes | yes | yes | yes |
| No two requests in flight share statics | yes | no | no | yes |
| A waiting request frees its thread | yes | yes | yes | yes |
| Each request has its own superglobals | yes | yes | yes | yes |
| No code reaches a static from two threads | yes | yes | no | yes |

CURRENT fails the first two rows: the hits page answers `hits 1` three times. A fails the fourth: request A writes a static, waits on its query, and request B on the same thread overwrites it before A reads it back. B fails the fourth on every thread, and the last, because refcounts are plain `Cell<i64>` (`sharp/runtime/src/value.rs:49`) and `hits++` writes in place. `shaping.md` beside this file holds the full fit check.

## User's perspective

A developer's native web app answers `hits 1`, `hits 2`, `hits 3` on a server with one thread, as it does under one php-http worker. Its static caches are built once per app, so the 1-row DbContext page drops by the 137,000 instructions of `EntityModel.mappingOf`. A request that keeps a value in a static and then waits still reads its own value back. The developer writes nothing new.

## UX

none.

## Architecture

- A1. `statics.rs` gets `AppStatics`, the compiled statics of one app, which is `COPIED`'s list today, and a thread-local stack `IDLE: RefCell<Vec<AppStatics>>`. `sharp_statics` reads and fills the running request's `AppStatics` as it reads `COPIED` today.
- A2. `statics::begin()` pops the top of `IDLE` into the running request, or makes an empty `AppStatics` when `IDLE` is empty. `App::handle` calls it where it calls `statics::forget()` before the request runs.
- A3. `statics::end(keep: bool)` pushes the running request's `AppStatics` onto `IDLE` when `keep` holds, and drops it otherwise. `App::handle` calls it in place of the `statics::forget()` after `sharp_shutdown`, with `keep` false when the request ended by `request-timeout` or `heap-hard-limit`, so a half-run initial value never reaches the next request. A request that ends by `exit` or by an exception keeps its app, as a php-http worker does. The globals and the PHP texts' statics are dropped there as today.
- A4. `Kept` carries the running request's `AppStatics` through each pause, as it carries `COPIED` now. `statics::forget()` and `COPIED` go.
- A5. Nothing changes for a new compile: it starts a new generation with new threads (`sharp/runtime/server/src/lib.rs`), whose stacks start empty.
- A6. `sharp/bin/native-program`'s section that asserts each of 64 waiting requests counts its own static stays, and gains the hits page answering `hits 1`, `hits 2`, `hits 3` on a server with one thread.
- A7. `docs/spec.md` line 925 gains, after "runs one app in each": "The native server keeps one app for each request in flight on a thread, and gives the next request of that thread an app as the last request in it left it."

No object in an app's statics ever runs `__destruct` at a request's end: only the PHP-text interpreter arms one (`sharp/mago/crates/native/src/interpret.rs:1915`), and `docs/spec.md` gives a PHP# class none.

1. It copies FrankenPHP's worker mode, which `docs/architecture/slices/32-hosts.md` names for PHP#'s hosts: an app serves one request at a time, start to end.
2. The rule holds for every host: under php-http and the native server alike, a static lives as long as its app, and an app serves one request at a time.
3. A static belongs to an app, and an app to one request at a time. Nothing else follows.
4. Today's code holds it: `Kept` already moves a request's statics through a pause, and A2 and A3 change only where a request's statics come from and where they go.
5. A developer still writes `Web.hits++`, and the server's own calls keep their signatures.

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
- unchanged: The HTTP server, in `server`: `run` serves an `App`, such as a Rust function of a `Request` that returns a `Response`, over HTTP/1.1, and HTTP/2 on TLS. An app calls `flush`, `finish` and the rate limits while a request runs. php-http serves PHP's engine with it. `run_replaceable` serves it from a worker process, so the app's file can be replaced while it serves.
- changed: A native web program links `web`, which holds the library, the server and the interpreter, and calls `sharp_serve` with the function that answers a request. What PHP writes while a request is answered is in its response, and a `Console` line or a warning goes to standard output. In such a program each function and each turn of a loop reads `sharp_ending`, and asks `sharp_request_ended` once it isn't 0, which ends a request past `request-timeout`, or one that allocates past `heap-hard-limit`. <ins>Each request holds one app's statics from its start to its end, and a later request of its thread gets them as it left them.</ins>

### Depends on

unchanged.

## Related work

Decisions: none.
Designs: `docs/architecture/slices/32-hosts.md`.
Other projects: none.

## Overlaps

The data lane counts its DbContext pages beside Rust with `EntityModel.mappingOf` left in, so this design's share shows on its own.

## Verification

- The hits page answers `hits 1`, `hits 2`, `hits 3` on a native server with one thread.
- 64 requests that each write a static, wait 100 ms and read it back each read their own value.
- A request cut by `request-timeout` inside a static's initial value leaves the next request on that thread to run the initial value again.
- A server that takes a new compile answers `hits 1` again on its first request.

## Done when

- The four checks of Verification pass in `sharp/bin/native-program` on the Mac test host and on Linux.
- The 1-row DbContext page drops by the cost of `EntityModel.mappingOf`, counted in instructions with callgrind, before and after.
- The resident memory of the 1-row page under 96 clients is stated beside today's, with the number of apps each thread made.

## Revisions

- 1: first revision.
