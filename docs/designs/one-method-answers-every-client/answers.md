# What each answer and each protocol does

- **What a handler gives:** a view is HTML. A value is JSON. Nothing is 204. An `AsyncIterable<T>` is server-sent events, one JSON value each. `Created<T>` is 201 with its `Location`, as ASP.NET Core's `TypedResults.Created`. `FileContent` is a file, as its `TypedResults.File`. An `HttpResponse` is sent as it is, for a redirect.
- **`Result<T, E>`:** `Ok` is the value. `Err` answers problem details with its message, and its `status` when it is a `StatusError`, else 400. `usage.md` maps it to each protocol.
- **`HttpContext`** comes through the constructor of a `scoped` class, which works today. Filters and `fallback` still take it.
- **`socket`** refuses another site's page with 403, unless `Cors` lets it in.
- **A client that leaves** ends the method at its `yield` or its read, and its `finally` blocks run.
- **`Created<T>` and `FileContent` on each protocol:** OpenAPI describes 201 with `T`, and a binary answer. gRPC gives `T`, and a file as `google.api.HttpBody`. GraphQL gives `T`, and for a file the address of its route. An MCP tool gives `T`, and a file as a blob.
- **`.openapi(path)`** answers with an OpenAPI 3.2 file. It types each event of a stream, and both sides of a socket.
- **`.graphql(path)`:** `get` is a query, the other verbs a mutation, an `AsyncIterable` a subscription over server-sent events. A field is named by class and method, as `orderDeskSearch`. A socket has no form there.
- **`.grpc()`** serves unary, server streaming and bidirectional calls over HTTP/2. The build writes `app/Web.proto`. It is committed, so a field keeps its number, and a removed one is reserved.
- **`.mcp(path)`** serves the routes beside it whose method has `[McpTool]` or `[McpResource]`, and each `.tool(method)`. It speaks the protocol of 2026-07-28, which has no `initialize`, and still answers 2025-06-18. An app of today lists each tool's method once, and the build names each one that no route or `.tool` holds.
- **`[McpResource("...")]`** on a method that gives an `AsyncIterable` lets an agent read its newest value, and listen. Each new value sends `notifications/resources/updated` on the agent's `subscriptions/listen` stream. The method runs only while an agent listens.
- **A webhook** is a `post` behind a filter that checks its signature, as today.

## What the build refuses

**Refusals by the build,** each for a developer:

- A handler that gives a bare `HttpResponse`, beside `.grpc()`, `.graphql()` or `.openapi()`. The message names `Created<T>` and `FileContent`, and a group of its own for redirects.
- A route in a loop or an `if` there, because its address isn't known when the build runs.

## The language

```diff title="docs/spec.md, section 34"
+- An `async` method with the return type `AsyncIterable<T>` gives each value with `yield`. It runs once a loop reads it.
+- `for await (const order of orders)` reads it, in an `async` method. A loop that ends early stops the method at its `yield`.
+- `yield` in an `async` method of another type is a compile error, and so is a `for` without `await` over one.
```
