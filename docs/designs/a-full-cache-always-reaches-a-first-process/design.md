# A save that fills opcache is served within two seconds, every time

## Request

The language owner, 12-27, under the failed land:

> you own the f*cking machine & your artifacts; own this for ufkcs sake

"this" is the flaky test `saves_that_fill_opcache_move_the_server_to_a_new_process` in `sapi/http/tests/http.rs`. Owning it means removing its cause, so it never fails a land by chance. The whole design does that.

> And clean it up properly; not just 2-3 llanes the test mac had 200GB free or something

This is the test host's disk, cleaned in the same thread. No part of this design does it.

## Related requests

> make the CORRECT way the ONLY way

The server has two ways to move to a new process, and this design leaves one.

## Problem

A developer saves while `php-http` serves a PHP# web project, and the build is served within 2 s. When opcache fills, the server moves to a new process, and a save after such a move is sometimes served only at the next save.

CI run 52135235115 failed so, on a land of Sharp.Data files: `save 10: 9 60302 1`. The bugs lane reproduced it two runs of two, with a request held open. Each such run costs a builder a whole CI run.

## Why

A developer's save is always served, and a land fails only for the change it holds.

## Goal

none

## Current state

A `php-http` server has no first process, and a move asked while the process before it drains is lost.

## Root cause

A `php-http` server with builds has no first process. On a full cache it starts a successor, drains, and only then becomes its first process. During the drain it throws the successor's SIGUSR2 away, in `stop_on_signal`, and `follow_builds` counts the build as taken.

The decision behind it: the server has two ways to move, and the second becomes the first only after a drain a request decides the length of.

Two more faults stand beside it: `supervise` drops an ask within 10 ms of `tell_ready`, and on the Mac a worker outlives its first process.

## Solution

The weighed ways are in `shaping.md`. Every server runs under a first process from its start, as HAProxy's master-worker mode does. A full cache is then always a SIGUSR2 to a first process that exists, and the server's own successor start goes.

## User's perspective

A developer's every save is served within 2 s. They give up nothing. Each server holds one more process, which serves nothing and starts no engine.

## UX

none. `Now listening on:` prints once, as today, from the first worker.

## Architecture

Each worker's states, from starting to gone, with where each is held and which process changes it, are in `workers.md`.

- A1. `php-http` with builds starts under `first_process`, as `run_replaceable` does: `supervise` binds, starts one worker, and serves nothing. The worker follows builds.
- A2. A full cache is always a SIGUSR2 to `getppid()`. The successor path goes whole: `start_successor`, `become_supervisor`, `supervise_successor`, `SUCCESSOR`, `SUCCESSOR_ID`, `SUPERVISED` and the drain-then-exec branch.
- A3. On a SIGUSR2, `supervise` first reads the newest worker's ready byte. A worker writes it in `tell_ready` before it accepts a connection, and asks only once a request filled its cache, so the byte is in the pipe when the ask arrives, and the 10 ms window ends. An ask that still finds `newest` starting comes from a retiring worker, which the starting one already replaces.
- A4. Each worker holds the read end of a pipe whose write end only the first process holds, as HAProxy's master pipe. At end of file the worker stops as at SIGTERM. This replaces `PR_SET_PDEATHSIG`, which only Linux has.
- A5. Every first process watches its own file. For `php-http` that is its binary, which a save never touches, so a save reaches workers only through `follow_builds`.

The breadboard is `breadboard.md`.

## sharp-runtime, `sharp/runtime`

### Capabilities

- None yet. A PHP# developer reaches the library through a native build, which no released sharp makes yet.

unchanged.

### Precedent

HAProxy's master-worker mode, for the server, as `sharp/runtime/server/src/replace.rs` names it. `sharp/runtime/Precedent.md` names Swift's runtime for the library, which this leaves as it is. No deviation once this ships.

### API

```diff
  - PHP's functions, each answering as it does on PHP's engine: `string`, `number`, `math`, `bcmath`, `pcre`, `filter`, `format`, `pack`, `password`, `base64`, `child`, `stream`, `csv`, `date`, `process`, `hash`, `html`, `json`, `url`, `clock`, `file`, `network`, `random`, `resource`, `sort`, `ctype`, `mbstring`, `mt`, `normalizer`, `var`, `ini`, `ini_file`, `memory`, `version`, `scan`, `signal`, `socket`, `syslog`, `iconv`, `idn`, `grapheme` and `array`.
  - PHP's `mixed` and `array`: `mixed` holds a value of any type, and an ordered array of them.
  - The values compiled code and these functions pass each other: `value` holds a `string`, a `List`, a `Map`, a `Set` and a closure, each one pointer to a counted object, and `shared` the value that variables hold together, as PHP's reference.
  - What compiled code and interpreted code find each other by: `names` declares a function, a class and its methods, and calls one by its name.
  - The functions compiled code calls: `value` joins and compares `string`s and builds and grows a `List`, a `Map` and a `Set`, `console` writes a line to standard output, or to PHP's output buffer when one is open, `record` writes the values a checked spec example claims, and `throw` names an exception's class, and ends the program on an exception no code catches, or when it has no memory left. `cycles` frees objects that only hold each other, and answers PHP's `gc_` functions. `any` makes a collection that goes into a `mixed` the array PHP reads it as. `any` puts a collection into a `mixed`: a `List` as the array PHP reads it as, a `Map` and a `Set` as themselves. `builtin` holds PHP's functions as compiled code calls them.
  - What a native test program says to `sharp test`, in `tests`: the tests of its share, then what each one threw.
- - The HTTP server, in `server`: `run` serves an `App`, such as a Rust function of a `Request` that returns a `Response`, over HTTP/1.1, and HTTP/2 on TLS. An app calls `flush`, `finish` and the rate limits while a request runs. php-http serves PHP's engine with it. `run_replaceable` serves it from a worker process, so the app's file can be replaced while it serves.
+ - The HTTP server, in `server`: `run` serves an `App`, such as a Rust function of a `Request` that returns a `Response`, over HTTP/1.1, and HTTP/2 on TLS. An app calls `flush`, `finish` and the rate limits while a request runs. php-http serves PHP's engine with it. `first_process` runs every server's first process, which starts each worker and serves nothing, and `run_replaceable` serves an app from such a worker, so the app's file can be replaced, and a full cache moves the app to a new worker, while it serves.
  - A native web program links `web`, which holds the library, the server and the interpreter, and calls `sharp_serve` with the function that answers a request. What PHP writes while a request is answered is in its response, and a `Console` line or a warning goes to standard output. In such a program each function and each turn of a loop reads `sharp_ending`, and asks `sharp_request_ended` once it isn't 0, which ends a request past `request-timeout`, or one that allocates past `heap-hard-limit`.
```

Inside `server`, `supervise_successor` goes from the crate's exports, and `first_process` comes.

### Depends on

- `mago-native`'s interpreter, which `web` holds.
- PCRE2, the copy PHP's engine compiles in ext/pcre/pcre2lib.
- tokio, h2 and rustls, which the server runs on.
- bionic's and StringZilla's memory functions on x86-64, and Arm Optimized Routines on arm64, which a program on musl links as `memcpy`, `memmove`, `memset` and `memcmp`.
- unicode-normalization, the crate that answers `normalizer_normalize`.
- libmbfl and php_unicode.c, the copies PHP's engine compiles in ext/mbstring.

unchanged.

## php-http, `sapi/http`

### Capabilities

unchanged: it serves a PHP# web project's builds as they compile. It has no Module files, because the removal of PHP's engine deletes it.

### Precedent

HAProxy's master-worker mode, through `sharp/runtime`'s server.

### API

unchanged: `php-http <script> [--listen <address>]` and `php-http run`.

### Depends on

unchanged: `sharp/runtime`'s server.

## Related work

Decisions: none.
Designs: `docs/designs/server.md`, the server's request pipeline, which this leaves as it is. The removal of PHP's engine deletes `sapi/http` and the full-cache path later; the first process, the alive pipe, and the ready-byte order stay for the native web server.
Other projects: none.

## Overlaps

none.

## Verification

- A new test, `a_save_while_a_request_holds_the_old_process_is_served`, in `sapi/http/tests/http.rs`, runs the opcache test's saves with one request held open on the process before the move. The next save is served within 2 s. Today's code fails it, as the bugs lane's two runs of two did.
- A new test in `sharp/runtime/server` starts a replaceable app whose first request fills its cache, and sends that request as soon as `Now listening on:` prints. A new worker listens within 2 s. The builder shows it fail on today's code before A3.
- A new test in `sharp/runtime/server` kills the first process with SIGKILL, and its worker ends within `shutdown-timeout`.
- `saves_that_fill_opcache_move_the_server_to_a_new_process` and `a_replaced_file_keeps_every_request` pass as before.

## Done when

- The two new save tests pass 50 runs of 50 on the Mac test host and on Linux, and the land's Mac job passes them.
- `git grep -n "become_supervisor\|supervise_successor\|SUCCESSOR_ID\|PR_SET_PDEATHSIG"` prints nothing.
- After `kill -9` of a server's first process, `ps` shows none of its workers past `shutdown-timeout`, on the Mac and on Linux.

## Revisions

- 1: first revision.
- 2: the successor path goes whole.
- 3: each worker's states in `workers.md`, A3 ends the 10 ms window, and Verification holds a request open.
