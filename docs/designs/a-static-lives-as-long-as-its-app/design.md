# A static lives as long as its app

## Request

none from the language owner. The data lane builder's profile of the 1-row DbContext page found that a native web app rebuilds each table's model on every request.

## Related requests

> I WANT RAW SPEED

A native web app then pays for a static cache once per thread.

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

Commit `ef79b9a07b8` gave each request its own statics "as on PHP's engine", because a paused request shares its thread with the requests that run while it waits. The decision behind it: the native server has no system precedent for its threads and its apps, so each change borrowed one from PHP, php-fpm's request there and FrankenPHP's worker in revisions 1 to 4 of this design. Both keep a request alone with its statics, PHP's share-nothing request. No modern server works so: actix-web, Kestrel and Node keep app state shared by the requests in flight, and give what one request owns a scope of its own.

## Solution

The native server copies actix-web's `HttpServer`, a modern Rust server near the top of TechEmpower's tables. actix-web runs one worker per CPU, calls the app factory once on each, and runs every request of a connection on its worker's thread, where requests that wait interleave and share that worker's `App` and state. What one request owns lives in its request's extensions. It is uWebSockets' thread model, which PHP#'s connection and write path already copies, so the server holds one model.

So each server thread holds one app: one set of compiled statics, built on first use and kept until a new compile. Every request the thread runs shares it, also while another request waits, and what one request owns goes in a scoped service, the request's own scope (`docs/spec.md` section 32). A server's statics take its thread count times one app's. No setting, queue or thread move is added.

## Ways

| Wanted | CURRENT | A: one app per thread | B: one app per process | C: a worker each request holds |
| --- | --- | --- | --- | --- |
| A static cache lasts across requests | no | yes | yes | yes |
| A static is app state, request state is scoped | no | yes | yes | no |
| No code reaches a static from two threads | yes | yes | no | yes |
| The number of apps is fixed | no | yes | yes | yes |

B fails the third row: refcounts are plain `Cell<i64>` (`sharp/runtime/src/value.rs:49`), so one app on every thread would make every value's count atomic. C fails the second: it keeps each request alone with its statics and needs a `workers` setting, a request queue and responses written from another thread for it. `shaping.md` holds the fit check.

## User's perspective

The hits page answers `hits 1`, `hits 2`, `hits 3` on one connection, and the counts interleave over the server's threads, as over php-http's workers. A request that writes a static, waits, and reads it back can see what another request wrote meanwhile, as in actix-web and Node; a value one request owns goes in a scoped service. The 1-row DbContext page drops by the 137,000 instructions of `EntityModel.mappingOf`.

## UX

A developer reads what a static keeps in `docs/spec.md` line 925, which changes so:

```diff
-... A host that runs several workers runs one app in each. A get-only static ...
+... A host that runs several workers runs one app in each. The native server's
+worker is its thread: the requests a thread runs share its app, also while one of
+them waits, so a value one request owns belongs in a scoped service (section 32).
+A get-only static ...
```

## Architecture

- A1. `statics.rs` gets `AppStatics`, one app's compiled statics, which is `COPIED`'s list today, and a thread-local `APP: Option<Rc<AppStatics>>`, built on the thread's first use. A request takes the `Rc` as it starts, and `sharp_statics` reads that request's app.
- A2. `Kept` carries the request's `Rc<AppStatics>` through each pause, in place of `COPIED`. `COPIED`, `Copied`, `per_request` and `statics::forget()` go.
- A3. `App::handle` calls `statics::cut()` in place of `statics::forget()` after a request ended by `request-timeout` or `heap-hard-limit`. It empties `APP`, so the next request builds the app again and a half-run initial value never reaches it, while a request in flight keeps the app it took. A request ended by `exit` or an exception leaves `APP` alone.
- A4. A new compile starts a new generation, whose threads start with `APP` empty.
- A5. `docs/spec.md` line 925 changes as UX shows, and `$SHARP_LOOP/precedents.md` names actix-web for the native server's threads, apps and state.

No object in an app's statics runs `__destruct` at a request's end: only the PHP-text interpreter arms one (`sharp/mago/crates/native/src/interpret.rs:1915`).

## The native runtime, `sharp/runtime`

### Capabilities

- None yet. A PHP# developer reaches the library through a native build, which no released sharp makes yet.

Unchanged.

### Precedent

actix-web's `HttpServer`: one app per worker thread, shared by that thread's requests.

### API

- unchanged: PHP's functions, each answering as it does on PHP's engine: `string`, `number`, `math`, `bcmath`, `pcre`, `filter`, `format`, `pack`, `password`, `base64`, `child`, `stream`, `csv`, `date`, `process`, `hash`, `html`, `json`, `url`, `clock`, `file`, `network`, `random`, `resource`, `sort`, `ctype`, `mbstring`, `mt`, `normalizer`, `var`, `ini`, `ini_file`, `memory`, `version`, `scan`, `signal`, `socket`, `syslog`, `iconv`, `idn`, `grapheme` and `array`.
- unchanged: PHP's `mixed` and `array`: `mixed` holds a value of any type, and an ordered array of them.
- unchanged: The values compiled code and these functions pass each other: `value` holds a `string`, a `List`, a `Map`, a `Set` and a closure, each one pointer to a counted object, and `shared` the value that variables hold together, as PHP's reference.
- unchanged: What compiled code and interpreted code find each other by: `names` declares a function, a class and its methods, and calls one by its name.
- unchanged: The functions compiled code calls: `value` joins and compares `string`s and builds and grows a `List`, a `Map` and a `Set`, `console` writes a line to standard output, or to PHP's output buffer when one is open, `record` writes the values a checked spec example claims, and `throw` names an exception's class, and ends the program on an exception no code catches, or when it has no memory left. `cycles` frees objects that only hold each other, and answers PHP's `gc_` functions. `any` makes a collection that goes into a `mixed` the array PHP reads it as. `any` puts a collection into a `mixed`: a `List` as the array PHP reads it as, a `Map` and a `Set` as themselves. `builtin` holds PHP's functions as compiled code calls them.
- unchanged: What a native test program says to `sharp test`, in `tests`: the tests of its share, then what each one threw.
- unchanged: The HTTP server, in `server`: `run` serves an `App`, such as a Rust function of a `Request` that returns a `Response`, over HTTP/1.1, and HTTP/2 on TLS. An app calls `flush`, `finish` and the rate limits while a request runs. php-http serves PHP's engine with it. `run_replaceable` serves it from a worker process, so the app's file can be replaced while it serves. 
- changed: A native web program links `web`, which holds the library, the server and the interpreter, and calls `sharp_serve` with the function that answers a request. What PHP writes while a request is answered is in its response, and a `Console` line or a warning goes to standard output. In such a program each function and each turn of a loop reads `sharp_ending`, and asks `sharp_request_ended` once it isn't 0, which ends a request past `request-timeout`, or one that allocates past `heap-hard-limit`. <ins>Each server thread holds one app's statics, which every request it runs shares until a new compile.</ins>

### Depends on

unchanged.

## Related work

Decisions: none.
Designs: `docs/architecture/slices/32-hosts.md`.
Other projects: none.

## Overlaps

The data lane counts its DbContext pages beside Rust with `EntityModel.mappingOf` left in, so this design's share shows on its own.

## Verification

In `sharp/bin/native-program`, in place of its section where each of 64 waiting requests counts its own static:

- The hits page answers `hits 1`, `hits 2`, `hits 3` on one keep-alive connection.
- Two requests on one connection's thread, the first waiting 100 ms between two reads of a static the second writes, show the second's write in the first's second read.
- A request cut by `request-timeout` inside a static's initial value leaves the next request to run the initial value again.
- A server that takes a new compile answers `hits 1` again.

## Done when

- The checks of Verification pass on the Mac test host and on Linux.
- The 1-row DbContext page drops by the cost of `EntityModel.mappingOf`, counted in instructions with callgrind.
- The bytes one app's statics hold after the 1-row page are stated, and resident memory under 96 clients beside today's.

## Revisions

- 1 to 4: a worker each request held, copied from FrankenPHP.
- 5: the language owner refused FrankenPHP; the server copies actix-web, one app per thread shared by its requests.
