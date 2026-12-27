# A static lives as long as its app: Frame

## Source

> **A native web app resets every static before each request**
>
> Problem: a native build of a web app starts each request with fresh statics, so a page with `private static int hits = 0;` that writes `Web.hits++` answers `hits 1` three times in a row. `docs/spec.md` line 925 says a static lives as long as the app runs, and under a long-running host each request sees what the last one left. `Sharp.Data` caches each table's model in `EntityModel.built`, so `EntityModel.mappingOf` rebuilds it on every request: about 137,000 of the 1-row page's 240,000 instructions.
>
> Done when: the hits page answers `hits 1`, `hits 2`, `hits 3` on one worker under the native server, a new compile starts fresh statics, and the 1-row DbContext page drops by the cost of `EntityModel.mappingOf`, counted in instructions

<cite>php#, the thread's first post</cite>

> A static lives as long as the app runs, and its initial value runs once, when the app first uses its class's statics, so it may be any expression. Under the CLI the app runs for one command. Under php-http each worker's app serves request after request, so each request sees what the last one left, until php-http takes a new compile, which starts a new app in each worker. A host that runs several workers runs one app in each.

<cite>`docs/spec.md` line 925</cite>

> Done when: on one machine, a page that waits 100 ms, in an `await` or inside PDO, answers 96 clients with a median under 120 ms. A page that keeps a value in a static and then waits reads its own value back under those 96 clients.

<cite>the thread of a request that holds its server thread while it waits, its Done when</cite>

> Once another request runs while one waits, two requests share those statics, and whatever the app holds per worker, in the middle of their work.

<cite>Jarvis, on that thread, naming an app that keeps its current tenant in a static</cite>

> **A native web request now waits without holding its worker.** A time or a PostgreSQL query pauses only its own request. The check of the 100 ms page: 96 clients get a median of 101 ms, against 803 ms before.

<cite>the tasks lane builder, on the DbContext speed thread</cite>

## Problem

A developer whose native web app caches in a static pays for that cache again on every request, because commit `ef79b9a07b8` gives each request a fresh copy of every class's statics and drops it as the request ends. `Sharp.Data` is one such app: rebuilding each table's model costs 137,000 of the 1-row page's 240,000 instructions.

That commit had a reason: the native server runs a second request on a thread while the first one waits, so statics kept on the thread would be shared by two requests in flight. An app that keeps its current tenant in a static would then show one visitor's rows to another.

## Outcome

Each request sees the statics the last request of its worker left, no two requests in flight share them, and a waiting request still frees its thread.
