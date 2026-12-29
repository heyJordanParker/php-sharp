# A double-click, a retry and a webhook replay each run a write once

## Request

> how to make double-clicking and similar misuse categorically impossible or trivial to identify
> <cite>the language owner, 12-29</cite>

He linked a post that fires every write endpoint, webhook and job "twice at the exact same millisecond (double-click, retry, webhook replay)". PHP# has `[UniqueFor]` for one job payload, and nothing for routes or webhooks. This design makes such code fail to build, and makes a repeat run once.

> okay, approved then
> get it built then ping php# Neon to spot check
> <cite>the language owner, 12-29, under Neon's Option 1</cite>

Option 1, as Neon drew it: `sharp check` requires an idempotency key, a business key or a request or delivery key, on every mutating route, webhook and job, and refuses a read-then-write on a table outside `Database.transaction`. Forms stamp a hidden token so a double-click sends one key, APIs send the IETF `Idempotency-Key` header, and webhooks give their delivery id. A `sharp_idempotency` table keyed by `(scope, key)` claims the key inside the same transaction as the writes, refuses a reused key with another body, and replays the stored response. Outgoing mail and HTTP go through a transactional outbox with a stable id per effect, and `Jobs` stops deleting finished rows that `[UniqueFor]` still needs.

## Related requests

none

## Problem

A buyer double-clicks "Pay" on a PHP# shop. Both requests reach `routes.post("/checkout", ...)` in the same millisecond, both handlers insert an order, and both send a charge. A provider that replays a webhook, and a job that crashes after its writes commit, do the same. Nothing in PHP# tells two such calls apart, and nothing stops an agent from shipping the handler.

## Why

Each write a buyer or a provider asks for once happens once, however often the request arrives, and code that could run it twice does not build.

## Goal

none

## Current state

- `Routes.post`, `put`, `patch` and `delete` take a path and a handler. The handler runs once per request, outside any transaction PHP# opens.
- `Jobs.run` runs the handler, and only then `finish` deletes the row in a transaction of its own. A crash between the two runs the handler again.
- `Jobs.finish` deletes a finished row at once, so `[UniqueFor(seconds)]` forgets a finished job before its window ends, and a second dispatch of the same payload runs again.
- `SystemMail.send` and `SystemHttp.send` send at once, with no key a provider can deduplicate on.

## Root cause

The decision that a request, a delivery and a job carry no identity of their own. PHP# can't tell a retry from a new call, so it runs both.

## Solution

Every write entry point declares the identity of its operation, and one gate claims that identity in the same transaction as the operation's writes. A second call with the same identity waits for the first and gets its stored answer.

## Ways

| What is wanted | CURRENT | A: a key on every write, one gate | B: `sharp test` fires each write twice |
|---|---|---|---|
| A double-click runs once | no | yes | no |
| Misuse does not build | no | yes | no |
| A webhook replay runs once | no | yes | no |
| A job crash runs its writes once | no | yes | no |
| A write route answers as today | yes | yes | yes |

B only reports a double run in a test the developer wrote. The language owner picked A.

## User's perspective

A developer gives each write route its key, and PHP#'s forms send one key for both clicks. The buyer's second click shows the first click's page. A route without a key does not build. Every route keeps its handler, its path and its answers.

## UX

A developer writes a checkout today:

```sharp
routes.post(new RoutePath<Checkout>("/checkout"), this.checkout);
```

After the change it does not build:

```text
src/Shop/Routes.sharp:14:8 error: Routes.post needs a `key:`, the identity of the operation
  write key: IdempotencyKey.request() for a form or an API call,
  or key: IdempotencyKey.of((context, route) => route.cartId) for a business key
```

The developer writes:

```sharp
routes.post(new RoutePath<Checkout>("/checkout"), this.checkout, key: IdempotencyKey.request());
```

A webhook names the provider's delivery id:

```sharp
routes.post(
    new RoutePath<Delivery>("/stripe"),
    this.stripe,
    key: IdempotencyKey.of((context, route) => context.request.headers.get("Stripe-Event-Id") ?? ""),
);
```

`Sharp.Text` stamps each `<form method="post">` with hidden `__RequestVerificationToken` and `__idempotency` fields, as ASP.NET Core's form tag helper does, so both clicks send one key. An API client sends the `Idempotency-Key` header.

What the second request gets:

- Same key, same body, the first still running: it waits for the first to commit, then gets the stored response.
- Same key, same body, the first finished: the stored status, headers and body.
- Same key, another body: `422`, "The Idempotency-Key was used with a different request."
- `IdempotencyKey.request()` and no key sent: `400`, "The Idempotency-Key header is missing."
- The first handler threw: its claim rolled back with its writes, so the retry runs anew.

A read-then-write outside a transaction does not build:

```text
src/Shop/Stock.sharp:22:9 error: `stock` is read on line 20 and written here outside a transaction
  wrap both in await this.database.transaction(async () => { ... })
```

A `get` handler that writes does not build:

```text
src/Shop/Routes.sharp:9:8 error: a `get` route writes to the database
  a GET request runs again on every reload: write routes.post(..., key: ...)
```

No UX.md changes.

## Architecture

```mermaid
flowchart TB
  request["A request: form, API call or webhook"] --> routes["Routes.post / put / patch / delete, with key:"]
  routes --> gate["The gate: claims (scope, key) in Database.transaction"]
  gate -->|first| handler["The handler's writes"]
  gate -->|repeat| replay["The stored response"]
  handler --> outbox["Mail and HTTP sends, enqueued in the same commit"]
  outbox --> jobs["Jobs: handler and finish in one transaction"]
  check["sharp check"] -.refuses.-> routes
```

Today's fault: a request has no identity, so only the handler could deduplicate, and every handler would do it its own way. The gate stands in `Sharp.Data` because the claim must commit with the writes, and `Routes` only hands it the key.

Checks that refuse an agent:

- The compiler refuses a write route without `key:`. Case: the double-click in Problem.
- The analyzer refuses a table read and then written in one function outside `Database.transaction`. Case: two clicks on two carts both read the last stock unit and both sell it.
- The analyzer refuses a `get` handler that writes. Case: a reload repeats the write, and a GET carries no key.

The five questions:

1. Precedent: Stripe's idempotent requests, and the IETF `Idempotency-Key` header draft for the header, its 400 and 422 answers, and Stripe's 24 hours. Outgoing effects copy the transactional outbox. Nothing is bespoke.
2. `Sharp.Net` copies ASP.NET Core's minimal APIs, which have no idempotency of their own, so `key:` is an addition to it. `Sharp.Data` copies EF Core, and the gate is a table and a transaction in it.
3. The facts: an operation's identity, stored once in `sharp_idempotency` with the hash of its request and its response. A repeat is worked out from the primary key.
4. Today's architecture has no identity for a request, so this adds it at the route, where the request enters.
5. Each write route gets one call with one `key:`, and `IdempotencyKey` has two constructors, for a key the client sends and a key the app computes.

Data: a migration adds `sharp_idempotency(scope, key, request_hash, status, headers, body, created_at)`, primary key `(scope, key)`, on PostgreSQL, MySQL and SQLite. `scope` is the method and the route pattern. `sharp_jobs` gains the state `finished`.

Decisions: none added or replaced.

### Breadboard

none

## Sharp.Net, `sharp/composer/library/Sharp/Net`

### Capabilities

```diff
  - A PHP# developer can answer an address with a page, JSON, text, a file, a redirect or a status.
  - A PHP# developer can read an address, its query, a form or a JSON body into one type.
  - A PHP# developer can trust that a value the type refuses answers 400 and names each wrong field.
  - A PHP# developer can build a link from the same declaration that answers it.
  - A PHP# developer can put a group of addresses behind a filter, such as a sign-in.
  - A PHP# developer can answer every address that no route holds.
  - A PHP# developer can let the pages of another site call an address.
  - A PHP# developer can run work once the client has the whole response.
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
+ - A PHP# developer can trust that a double-click, a retry or a webhook replay runs a write once.
  - A PHP# developer can limit how often a client calls an address.
  - A PHP# developer can serve several tenants from one app.
  - A PHP# developer can let an agent call a method as an MCP tool.
  - A PHP# developer can give an MCP tool its own name.
  - A PHP# developer can answer an MCP tool's call with structured content, or with a refusal.
  - A PHP# developer can await in an MCP tool.
  - A PHP# developer can serve a base class's MCP tools beside a class's own.
  - A PHP# developer can get the JSON Schema of a type that holds itself.
  - A PHP# developer can send a request to another server.
  - A PHP# developer can send a request to the exact address the app checked.
  - A PHP# developer can limit how long a request takes to connect.
  - A PHP# developer can choose whether a request follows redirects.
  - A PHP# developer can send an email.
  - A PHP# developer can look up a name in DNS.
  - A PHP# developer can read and build a URL, an IP address and an email address.
```

### Precedent

ASP.NET Core minimal APIs and .NET's `HttpClient`. Deviation: write routes take `key:`, from Stripe's idempotent requests.

### API

The module has no Module.md. Its route calls, with the change:

```diff
  Routes.get(path, handler, defaults)
- Routes.post(path, handler, defaults, disableAntiforgery)
+ Routes.post(path, handler, key, defaults, disableAntiforgery)
- Routes.put(path, handler, defaults, disableAntiforgery)
+ Routes.put(path, handler, key, defaults, disableAntiforgery)
- Routes.patch(path, handler, defaults, disableAntiforgery)
+ Routes.patch(path, handler, key, defaults, disableAntiforgery)
- Routes.delete(path, handler, defaults, disableAntiforgery)
+ Routes.delete(path, handler, key, defaults, disableAntiforgery)
- Routes.map(methods, path, handler, defaults, disableAntiforgery)
+ Routes.map(methods, path, handler, key, defaults, disableAntiforgery)
+ IdempotencyKey.request()
+ IdempotencyKey.of<TRoute>(Function<string(HttpContext, TRoute)> key)
```

`Routes.map` requires `key` when its methods hold a write method.

`Mail.send` and `Http.send` keep their signatures. Inside a gated request or a job, a send with a write method enqueues a job in the same transaction, and that job sends after the commit with `Idempotency-Key: <scope>:<key>:<n>` on HTTP and the same value in the mail's `Message-ID`.

`Sharp.Text` stamps `__RequestVerificationToken` and `__idempotency` into each `<form method="post">` a view renders for a request.

```diff
- AntiforgeryTokens.field()
```

The stamp writes a quoted `value` attribute, which today serves its source text (the fault the data lane filed beside this thread); that fault is fixed first.

### Depends on

`Sharp.Data`, `Sharp.Jobs`, `Sharp.Text`.

## Sharp.Data, `sharp/composer/library/Sharp/Data`

### Capabilities

```diff
  - A PHP# developer can store an app's objects in a database.
  - A PHP# developer can find stored objects by a condition the build checks.
  - A PHP# developer can load an object's related objects with it.
  - A PHP# developer can read a list one page at a time.
  - A PHP# developer can change several things together or not at all.
+ - A PHP# developer can trust that a write route's key is claimed in the same commit as its writes.
  - A PHP# developer can run SQL of their own.
  - A PHP# developer can change a database's tables with migrations.
  - A PHP# developer can keep a value in a cache that several servers share.
  - A PHP# developer can let one process at a time do a job.
  - A PHP# developer can wait for a notification from PostgreSQL.
  - A PHP# developer can let an app's user pick the columns a list searches and sorts by.
  - A PHP# developer can find objects by their related objects.
  - A PHP# developer can change or delete every row that meets a condition.
  - A PHP# developer can add rows, and change the ones that are there, in one statement.
  - A PHP# developer can put a condition on every read of a class.
  - A PHP# developer can store a list or an object inside a row.
  - A PHP# developer can store which case an object is in, with that case's own values.
  - A PHP# developer can store several classes in one table, and read each row as its own class.
  - A PHP# developer can store a value type in one column.
  - A PHP# developer can keep a property of a row out of its table.
  - A PHP# developer can set a value on the connection of each request.
  - A PHP# developer can pick how much a transaction sees of the others.
  - A PHP# developer can have many reads see the database at one moment.
  - A PHP# developer can have the database compute a column of a row.
  - A PHP# developer can run a rule on every save, and refuse the save.
  - A PHP# developer can run a rule on the stored rows after a save.
  - A PHP# developer can check the final state of a transaction, and refuse the commit.
  - A PHP# developer can start a checked query from SQL of their own.
  - A PHP# developer can see what a save changes.
```

### Precedent

EF Core. The gate is an internal table and a transaction, with no EF Core counterpart to deviate from.

### API

No public call changes. The gate is internal to the library: it opens `Database.transaction` at its default isolation, inserts the claim first, runs the handler, stores the response, and commits. A second insert of the same key waits on the first's uncommitted row on PostgreSQL and MySQL, and on the write lock on SQLite, then reads the stored row. The scheduler deletes rows older than 24 hours.

### Depends on

none new.

## Sharp.Jobs, `sharp/composer/library/Sharp/Jobs`

### Capabilities

none, the folder has no Capabilities.md. Its lines in `Sharp.Data` stand.

### Precedent

Hangfire, as today.

### API

No public call changes. `Jobs.run` runs the handler and `finish` in one transaction. `finish` keeps a `[UniqueFor]` job's row as `finished` until its window ends, and the scheduler deletes it then. Other jobs are deleted at once, as today.

### Depends on

`Sharp.Data`.

## The analyzer, `sharp/mago/crates/analyzer`

### Capabilities

none, the analyzer's errors are no Capability list.

### Precedent

Mago's analyzer, as today.

### API

Two new errors and one message, with the texts in UX: `read-then-write-outside-transaction`, `get-route-writes`, and the missing-argument error of `Routes.post` naming both `IdempotencyKey` constructors.

### Depends on

none new.

## Related work

Decisions: none in `docs/decisions/` about routes, jobs or transactions.
Designs: [Enqueue returns the job it kept](../enqueue-returns-the-job-it-kept/design.md) made `[UniqueFor]` store one row per payload in every transaction; this design keeps that row until the window ends.
Other projects: none.

## Overlaps

none

## Verification

- `sharp test` on a new library test that fires one form route, one API route, one webhook route and one job twice in the same millisecond on PostgreSQL, MySQL and SQLite: one row and one enqueued send each.
- `sharp check` on three fixtures, a write route without `key:`, a read-then-write outside a transaction, and a writing `get` route: each fails with the text in UX.

## Done when

- A double-click on a `sharp new web` form writes one row and sends one mail, shown by the library test above on all three databases.
- A webhook delivered twice and a job killed after its writes each write once, shown by the same test.
- The three misuses fail `sharp check`, shown by the fixtures above.

## Revisions

- Revision 1: the first.
- Revision 2: no form stamped an antiforgery field, so `Sharp.Text` now stamps both fields itself, and `AntiforgeryTokens.field()` goes.
