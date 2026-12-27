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

A developer saves while `php-http` serves a PHP# web project, and the new build is served within 2 s. When opcache fills, the server moves to a new process. A save after such a move is sometimes never served: the old build answers until the next save.

CI run 52135235115 failed so, on a land of Sharp.Data files: `save 10: 9 60302 1`. The bugs lane reproduced it two runs of two, logging `SIGUSR2 ignored, this process is not the first process`. Each such run costs a builder a whole CI run.

## Why

A developer's save is always served, and a land fails only for the change it holds.

## Goal

none

## Current state

A `php-http` server starts with no first process. Its first move works; a move asked while the process before it still drains is lost. On the Mac, a killed first process leaves its workers serving.

## Root cause

A `php-http` server with builds starts as a serving process with no first process. When opcache fills, `move_from_full_cache` starts a successor, retires, drains, and only then becomes the successor's first process (`become_supervisor`, after `finish_in_flight`). During the drain the successor's parent throws SIGUSR2 away (`libc::SIGUSR2 => {}` in `stop_on_signal`), so the successor's own ask is lost, and `follow_builds` counts the build as taken.

The decision behind it: the server has two ways to move to a new process, a SIGUSR2 to a first process and a successor it starts itself, and the second turns into the first only after a drain a request decides the length of.

The same decision leaves two more faults: `supervise` handles a SIGUSR2 before it reads the newest worker's ready byte, so an ask within 10 ms of `tell_ready` is dropped, and on the Mac nothing tells a worker that its first process ended.

## Solution

Every server runs under a first process from its start, as HAProxy's master-worker mode does. A full cache is then always a SIGUSR2 to a first process that exists, and the server's own successor start goes.

## Ways

| What is wanted | CURRENT | A: always a first process | B: answer the ask |
|---|---|---|---|
| Every save served within 2 s | no | yes | no |
| Requests in flight finish | yes | yes | yes |
| One process ID per container | yes | yes | yes |
| One way to move | no | yes | no |
| No worker outlives its first process | no | yes | no |
| No retry around a lost ask | yes | yes | no |

CURRENT fails the first row in the bugs lane's runs. B keeps the drain, so a slow request delays the build up to `shutdown-timeout`, and its later read is a retry.

## User's perspective

A developer's every save is served within 2 s. They give up nothing. Each server holds one more process, which serves nothing and starts no engine.

## UX

none. `Now listening on:` prints once, as today, from the first worker.

## Architecture



### Breadboard

`breadboard.md`.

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

- `cargo test --manifest-path sapi/http/Cargo.toml saves_that_fill_opcache_move_the_server_to_a_new_process` passes 50 runs of 50 on the Mac, with no `SIGUSR2 ignored` in its log.
- A new test in `sharp/runtime/server` kills the first process with SIGKILL, and its worker ends within `shutdown-timeout`, on the Mac and on Linux.
- `a_replaced_file_keeps_every_request` passes as before.

## Done when

- The Mac test host passes `saves_that_fill_opcache_move_the_server_to_a_new_process` on 50 consecutive runs, and the land's Mac job passes it.
- `git grep -n "become_supervisor\|supervise_successor\|SUCCESSOR_ID\|PR_SET_PDEATHSIG"` prints nothing.
- After `kill -9` of a server's first process, `ps` shows none of its workers past `shutdown-timeout`.

## Revisions

- 1: first revision.
