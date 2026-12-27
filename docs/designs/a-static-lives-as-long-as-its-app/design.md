# A static lives as long as its app

## Request

none from the language owner. The data lane builder's profile of the 1-row DbContext page found that a native web app rebuilds each table's model on every request.

## Related requests

> I WANT RAW SPEED

A native web app then builds each cache once per thread.

> make the CORRECT way the ONLY way

A static becomes app state, so a request can no longer leave its own value in one.

## Problem

`Sharp.Data` keeps each table's model in the static `EntityModel.built`. The native server drops every static as each request ends, so `EntityModel.mappingOf` costs about 137,000 of the 1-row DbContext page's 240,000 instructions, on every request.

## Why

`docs/spec.md` line 925: "A static lives as long as the app runs ... each request sees what the last one left ... A host that runs several workers runs one app in each."

## Goal

The language owner's goal of a PHP# that runs up to 100 times faster.

## Current state

A request that waits on a time or a query pauses, and its thread answers other requests meanwhile (`pause` in `sharp/runtime/web/src/lib.rs`). Each request copies each class's statics on first use (`sharp_statics` in `sharp/runtime/src/statics.rs`, the list `COPIED`), carries the copy through each pause in `Kept`, and drops it with `statics::forget`, as commit `ef79b9a07b8` built it.

## Root cause

Commit `ef79b9a07b8` gave each request its own statics "as on PHP's engine", because a paused request shares its thread with the requests that run while it waits. The decision behind it: the native server names no one system it copies for its threads, apps and state, only uWebSockets for its connection and write path, so each change borrowed a model from PHP, php-fpm's request there and FrankenPHP's worker in revisions 1 to 4.

## Solution

The whole native server copies uWebSockets, which its connection and write path already copy. A uWebSockets `App` belongs to the thread whose event loop runs it, a server that uses more cores runs one `App` on each thread, and every request that thread runs shares its `App`, also while one waits. So each server thread holds one app: one set of statics, built on first use and kept until a new compile.

uWebSockets is C++ and leaves shared state to the developer. PHP# makes it a choice the developer writes, as Rust does for a `static`, which changes only through a type built for sharing, such as `Mutex`. A static is set by its initial value or by `static lazy`, and no later code changes it or anything it holds: no assignment, no element, field or collection write through it. A value one request owns is a scoped service, and a value requests share is a singleton service. A static that requests mean to share holds a `SharedMap` or a `SharedWeakMap`, the library's two types built for sharing, whose name says at every call that each request on the thread sees what another wrote, as .NET's `ConcurrentDictionary` and `ConditionalWeakTable` do. The analyzer in `sharp/mago` checks the rule, behind its unchanged Capabilities. Plain PHP files keep PHP's rules, so a PHP library that keeps a request's value in a static shares it, as under php-http's workers.

## Ways

| Wanted | CURRENT | A: one app per thread, statics set once | B: one app per thread, statics assignable | C: a worker each request holds |
| --- | --- | --- | --- | --- |
| A static cache lasts across requests | no | yes | yes | yes |
| A request leaves its value in a static only through a type built for sharing | yes | yes | no | yes |
| The number of apps is fixed | no | yes | yes | yes |

B fails the second row: a request that keeps the signed-in user in a static, waits on a query and reads it back gets another visitor's. C needs a `workers` setting, a request queue and responses written from another thread. `shaping.md` holds the fit check.

## User's perspective

A developer who writes `Web.hits += 1`, `Web.users.set("current", user)` on a static `Map`, or keeps the signed-in user in a static, gets a compile error that names where the value belongs. The 1-row DbContext page drops by the 137,000 instructions of `EntityModel.mappingOf`.

## UX

```text
$ sharp check
error: `Web.user` is set by its initial value alone, because every request
       of a server thread shares it, also while one waits
  --> app/Web.sharp:9:9
   |
 9 |         Web.user = user;
   |         ^^^^^^^^^^^^^^^
help: keep a value one request owns in a scoped service, a value requests
      share in a singleton service or a `SharedMap`, and a value computed once
      in `static lazy`
```

A write through a static, as `Web.users.set("current", user);` on a static `Map`, and a static with a `set` accessor give the same error, on the write and on the accessor. `docs/spec.md` line 925 and its example change so:

```diff
-        Visits.hits += 1;
-
         return Visits.hits;
...
-... A host that runs several workers runs one app in each. A get-only static ...
+... A host that runs several workers runs one app in each, and the native server
+runs one on each thread, which every request of that thread shares, also while one
+waits. So a static is set by its initial value alone: a value one request owns is
+a scoped service, a value requests share is a singleton service (section 32), and a
+static that requests share holds a `SharedMap` or a `SharedWeakMap`.
+A get-only static ...
```

Section 6.4 gives `via` to an instance auto-property alone, since a static one has no write left for a behavior's `set`:

```diff
-- `via` goes on an auto-property with `get; set;`, an instance or a static one. ...
+- `via` goes on an instance auto-property with `get; set;`. A static one has no
+  write after its initial value, so `via` on it is a compile error. ...
```

## Architecture

- A1. `statics.rs` gets `AppStatics`, one app's statics, `COPIED`'s list today, and a thread-local `APP: Option<Rc<AppStatics>>`, built on the thread's first use. A request takes the `Rc` as it starts, and `sharp_statics` reads that request's app.
- A2. `Kept` carries the request's `Rc<AppStatics>` through each pause. `COPIED`, `Copied`, `per_request` and `statics::forget()` go.
- A3. After a request ended by `request-timeout` or `heap-hard-limit`, `App::handle` calls `statics::cut()`, which empties `APP`, so a half-run initial value never reaches the next request, while a request in flight keeps its app.
- A4. A new compile starts a new generation, whose threads start with `APP` empty.
- A5. The analyzer refuses, in PHP# code outside a static's initial value and `static lazy` body, each write that `parallel-shared-write` counts as a change to a static or to what it holds, also through `self` and `static`, a static's `set` accessor and `via` on a static, with UX's error. A `SharedMap` or `SharedWeakMap` a static holds takes writes through its methods.
- A8. The library gets `SharedMap<K, V>`, with `get`, `set`, `remove` and `count`, and `SharedWeakMap<K, V>`, with what `WeakMap` has.
- A6. The library's seven writes to statics change: `EntityModel.built`, `DbContext.models` and `MetadataCache`'s cache per generation become `SharedMap`s, `Antiforgery.issued` a `SharedWeakMap`, `Hosts.loads` and `Hosts.sent` `static lazy`, and `Hosts.workers` a `SharedMap` by place.
- A7. `docs/spec.md` changes as UX shows, and `$SHARP_LOOP/precedents.md` names uWebSockets for the whole native server: its connection, its write path, its threads and its apps.

No object in an app's statics runs `__destruct` at a request's end: only the PHP-text interpreter arms one (`sharp/mago/crates/native/src/interpret.rs:1915`).

## The native runtime, `sharp/runtime`

### Capabilities

- None yet. A PHP# developer reaches the library through a native build, which no released sharp makes yet.

Unchanged.

### Precedent

uWebSockets: one `App` per server thread, shared by every request that thread runs.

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

- A page that fills a static `Map` once answers from it on its second request, with no second fill.
- A request cut by `request-timeout` inside a static's initial value leaves the next request to run it again.
- A server that takes a new compile runs each initial value again.
- `sharp check` gives UX's error for `Web.user = user;`, `Web.hits += 1;`, `self::$hits++`, `Web.users.set("current", user);` on a static `Map`, a field write through a static object, a static `set` accessor and `via` on a static, none for the same write on a static `SharedMap`, and none for plain PHP.
- Two requests on one thread, the first waiting between a `SharedMap` write and its read, show the second's write, as the type's name says.

## Done when

- The checks of Verification pass on the Mac test host and on Linux.
- The 1-row DbContext page drops by the cost of `EntityModel.mappingOf`, counted in instructions with callgrind.
- The bytes one app's statics hold after the 1-row page are stated, and resident memory under 96 clients beside today's.

## Revisions

- 1 to 4: a worker each request held, copied from FrankenPHP.
- 5: one app per thread, copied from actix-web.
- 6: the whole server copies uWebSockets, and a static is set by its initial value alone.
- 7: nothing a static holds changes either, except through `SharedMap` and `SharedWeakMap`, and section 6.4 loses `via` on a static.
