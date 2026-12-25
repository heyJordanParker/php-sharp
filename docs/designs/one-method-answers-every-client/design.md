# One method answers a page, a program and an agent, over every protocol

## Request

12-25:

> we should be able to cleanly have REST, RPCs [...], MCP, and a every other form of modern connectivity supported in the cleanest possible way, following first principles

- One method, mapped once. REST, a page's call, gRPC, GraphQL, MCP, server-sent events and WebSockets are ways to reach it.

> Split the server work in a different task.

- This design is the server alone. `a-page-runs-php-sharp-in-the-browser` builds on it.

> Review it vs its SYSTEM precedent (& if it's good) and make sure it's clean.

- `## Architecture` holds the review of ASP.NET Core: its center is good, and its protocols beside REST are not clean.

> Keep this proposal focused on the frontend (it can depend on the other one)

- That design loses its `Sharp.Net` part and `AsyncIterable`, which stand here.

## Related requests

- **12-25:** "I don't care if we rewrite half of the current web backend."
- **12-25:** "I don't want a backend match. I want a CONGRUENT backend."
- **11-19:** "we don't want implicit stuff".

## Problem

A shop's order search serves its page, its mobile app and an agent. Today a developer writes a handler for the first two and an MCP tool for the third. A handler gives an `HttpResponse`, so nothing knows what is in it: the app's client is typed by hand, and a renamed field breaks it unseen. A new order can't reach an open screen, because no route sends a second value.

## Why

An API's types are checked on both sides, and a new kind of client costs one line.

## Goal

"php# compiles to WebAssembly & supports react packages". Its pages call this server.

## Current state

- A handler takes `(HttpContext, TRoute)` and gives an `HttpResponse`.
- `.mcp` serves a class's `[McpTool]` methods, in the protocol of 2025-06-18.
- gRPC, GraphQL, OpenAPI, server-sent events and WebSockets have no call.

## Solution

A handler is a method that takes the route's struct and gives a value. Its return type says how the answer travels. One line in `Routes` turns on each further protocol for the routes beside it.

## User's perspective

- **They can** serve every client from one method, and generate typed clients.
- **They no longer** build a response by hand, or write a tool beside a handler.
- **An agent** can listen to a live list, as a page does.
- **Stays:** paths, links, groups, filters, sign-in, tenants, rate limits.
- **They change** each handler once: `HttpContext` moves from its parameters to its class's constructor. The build names each one.

## UX

`usage.md` is the case written whole: public routes, a signed-in group and a staff group. A developer maps `this.desk.search`, adds `.openapi(...)`, and generates the mobile app's client from that file. They rename `Order.amount`. The app's build stops at each use.

UX.md: none, because the User meets code only.

## Architecture

```text
BEFORE  request -> Routes -> filters -> handler -> HttpResponse
                                     -> .mcp    -> tool -> value

AFTER   REST, a page's call   -> its route ---+
        server-sent events    -> its route ---|
        WebSocket             -> its route ---+-> the group's filters -> method -> value
        gRPC                  -> .grpc -------|                                     |
        GraphQL               -> .graphql ----|          the protocol's writer <----+
        MCP                   -> .mcp --------+
        OpenAPI               -> .openapi, a file the build writes from the same types
```

**The review of ASP.NET Core: its center is good, and PHP# keeps it.** Every way to reach an app is an endpoint in one table, behind the same filters. A Minimal API maps a plain method that gives a value, and its OpenAPI file is worked out from that method's types. PHP#'s routes and groups copy the table already. Its handlers don't: they give an `HttpResponse`, which hides the type.

**What isn't clean there is every protocol after OpenAPI.** gRPC wants a service class, SignalR a hub, Hot Chocolate a query class and the MCP SDK a tool class, each around a method that is mapped already. PHP# treats them as ASP.NET Core treats OpenAPI: one more reader of the same table.

- **ServiceStack** answers REST and gRPC from one method too. Its addresses stand on the request classes as text, so no link is checked against its route, and it has no GraphQL and no WebSocket.
- **Encore** has typed streams, all of them over WebSocket, and no gRPC, GraphQL or MCP.

**A protocol's line covers the routes beside it and those of every group below it.** Each route keeps the filters of its own group, over every protocol. So a shop writes `.openapi(...)` once beside its public routes, and the mobile app gets one client for those and the signed-in ones, with one GraphQL address. A group with `excludeFromDescription: true` stays out of all three, as ASP.NET Core's `ExcludeFromDescription` keeps a route out of OpenAPI. A shop's staff routes have it.

**Each part has one job.** `Routes` finds the method. A filter lets a request in. The method does the work and knows no protocol. A writer turns its value into bytes. The build writes the readers, the writers and each description, so nothing is looked up by reflection.

The five questions:

1. ASP.NET Core, whole, with the deviations under `### Precedent`.
2. It holds for the whole Module.
3. The facts are a path, a method and its types. Every description is worked out from them.
4. Today's handler hides its type in an `HttpResponse`, so it changes.
5. Each verb and each protocol is one call.

**Refusals by the build,** each for a developer:

- A handler that gives a bare `HttpResponse`, among routes with `.grpc()`, `.graphql()` or `.openapi()`. The message names `Created<T>` and `FileContent`, and `excludeFromDescription` for a group of redirects.
- A route in a loop or an `if` there, because its address isn't known when the build runs.

```diff title="docs/decisions/107-a-route-maps-a-method-for-every-client.md"
+A handler is a method that takes the route's struct and gives a value, so one method serves REST, a page's call, gRPC, GraphQL and MCP behind the same filters. Its return type says how the answer travels: once, as an `AsyncIterable` over time, or both ways through a `WebSocket`. The build writes each protocol's description from the same types.
+Rejected: a class for each protocol after OpenAPI, as ASP.NET Core has, since the same work is written several times. A contract file written by hand, since it states each type again.
```

## Sharp.Net, `sharp/composer/library/Sharp/Net`

### Capabilities

```diff
 ## Routes and answers
 - A PHP# developer can answer an address with a page, JSON, text, a file, a redirect or a status.
 - A PHP# developer can read an address, its query, a form or a JSON body into one type.
 - A PHP# developer can trust that a value the type refuses answers 400 and names each wrong field.
 - A PHP# developer can build a link from the same declaration that answers it.
 - A PHP# developer can put a group of addresses behind a filter, such as a sign-in.
 - A PHP# developer can answer every address that no route holds.
 - A PHP# developer can let the pages of another site call an address.
+- A PHP# developer can answer an address with what a method gives, a page or a value, for every client. (not built)
+- A PHP# developer can refuse a request with an error that every client understands. (not built)
+- A PHP# developer can send a client each new value as it comes. (not built)
+- A PHP# developer can keep a connection open and send both ways. (not built)
+- A PHP# developer can give programs in other languages a typed client, from one OpenAPI file. (not built)
+- A PHP# developer can let gRPC clients call the app's handlers. (not built)
+- A PHP# developer can let GraphQL clients call the app's handlers. (not built)
 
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

```diff
+- Routes and every way to connect: ASP.NET Core's endpoint routing, https://learn.microsoft.com/aspnet/core/fundamentals/routing
 - MCP tools: the official C# MCP SDK, `McpServerTool`.
+- MCP resources: the same SDK, `McpServerResource`.
 - Requests to other servers: .NET's `HttpClient` on `SocketsHttpHandler`.
```

- Deviation: gRPC, GraphQL and MCP read the route's method, as OpenAPI does there <- a page, a program and an agent share it.
- Deviation: an `AsyncIterable` is server-sent events with no wrapper. ASP.NET Core sends one JSON list unless `TypedResults.ServerSentEvents` wraps it <- the type decides.
- Deviation: a socket's messages have types. SignalR has them in a protocol that only its own clients speak <- any program connects.

### API

```diff
 Routes: get, post, put, patch, delete, map, group, fallback, mcp
+Routes: socket, openapi, graphql, grpc. Each of the last three covers the groups below it
-handler: (HttpContext, TRoute) => HttpResponse
+handler: (TRoute) => T, or (TRoute, WebSocket<TIn, TOut>) => void for socket. Each may be async
+WebSocket<TIn, TOut>: an AsyncIterable<TIn>, send, close
+Routes.group: excludeFromDescription, beside disableAntiforgery
+StatusError: Error, with `int status`
+Created<T>: value, and the path of what was made
+FileContent: bytes, contentType, an optional download name
+McpResource: an attribute for a method that gives an AsyncIterable
```

- **What a handler gives:** a view is HTML. A value is JSON. Nothing is 204. An `AsyncIterable<T>` is server-sent events, one JSON value each. `Created<T>` is 201 with its `Location`, as ASP.NET Core's `TypedResults.Created`. `FileContent` is a file, as its `TypedResults.File`. An `HttpResponse` is sent as it is, for a redirect.
- **`Result<T, E>`:** `Ok` is the value. `Err` answers problem details with its message, and its `status` when it is a `StatusError`, else 400. `usage.md` maps it to each protocol.
- **`HttpContext`** comes through the constructor of a `scoped` class, which works today. Filters and `fallback` still take it.
- **`socket`** refuses another site's page with 403, unless `Cors` lets it in.
- **A client that leaves** ends the method at its `yield` or its read, and its `finally` blocks run.
- **`Created<T>` and `FileContent` on each protocol:** OpenAPI describes 201 with `T`, and a binary answer. gRPC gives `T`, and a file as `google.api.HttpBody`. GraphQL gives `T`, and for a file the address of its route. An MCP tool gives `T`, and a file as a blob.
- **`.openapi(path)`** answers with an OpenAPI 3.2 file. It types each event of a stream, and both sides of a socket.
- **`.graphql(path)`:** `get` is a query, the other verbs a mutation, an `AsyncIterable` a subscription over server-sent events. A field is named by class and method, as `orderDeskSearch`. A socket has no form there.
- **`.grpc()`** serves unary, server streaming and bidirectional calls over HTTP/2. The build writes `app/Web.proto`. It is committed, so a field keeps its number, and a removed one is reserved.
- **`.mcp(path, tools)`** keeps its two arguments, because a tool needs no address. It speaks the protocol of 2026-07-28, which has no `initialize`, and still answers 2025-06-18.
- **`[McpResource("...")]`** on a method that gives an `AsyncIterable` lets an agent read its newest value, and listen. Each new value sends `notifications/resources/updated` on the agent's `subscriptions/listen` stream. The method runs only while an agent listens.
- **A webhook** is a `post` behind a filter that checks its signature, as today.

### Depends on

- What it uses today, and the server of `sharp/runtime`.

## sharp, `sharp/mago`

### Capabilities

```diff
 # Capabilities
 
 ## Projects and packages
 - A developer can install PHP# with one command.
 - A PHP# developer can create a web project in the one shape: app/, tests/ and sharp.toml.
 - A PHP# developer can create a console project in the one shape: app/, tests/ and sharp.toml.
 - A PHP# developer can set a project's name, version, namespace and excluded paths in sharp.toml.
 - A PHP# developer can set the web server in sharp.toml.
 - A PHP# developer can set the extension hosts in sharp.toml.
 - A PHP# developer can write checks of their own, which run in every build.
 - A PHP# developer can name any class, method, property or enum case of the app in a check, and a rename that forgets the check stops the build.
 - A PHP# developer can move a composer.json project to a sharp.toml, once.
 - A PHP# developer can list a project's packages in a composer.json beside sharp.toml.
 - A PHP# developer can pin each package's version in composer.lock.
 - A PHP# developer can install a project's packages.
 - A PHP# developer can require a package and install it.
 - A PHP# developer can use any Composer repository.
 - A PHP# developer can run Composer plugins and scripts.
 - A PHP# developer can set which package versions are stable enough.
 - A PHP# developer can declare which packages a project conflicts with, replaces or provides.
 - A PHP# developer can list a project's packages in sharp.toml, and the packages of one feature alone.
 - A PHP# developer can take a package from a registry, a git repository, a folder or an archive.
 - A PHP# developer can choose the registries and their order, and pin a package to one of them.
 - A PHP# developer can limit the version of a package the project doesn't list.
 - A PHP# developer can force the version of a package, whatever another package asks for.
 - A PHP# developer can hold back new releases, allow prereleases, or test the oldest allowed versions.
 - A PHP# developer can trust that no version with a known vulnerability is picked, unless the project lists it.
 - A PHP# developer can restore the exact files sharp.lock pins, offline once they are cached.
 - A PHP# developer can remove and update a package.
 - A PHP# developer can list the packages, the outdated ones and the vulnerable ones.
 - A PHP# developer can see why a package is installed.
 - A PHP# developer can keep a registry's login outside the project.
 - A PHP# developer can keep several projects in one repository under one sharp.lock.
 - A PHP# developer can build, test, format and restore all of them at once.
 - A PHP# developer can use one project of a workspace from another.
 - A PHP# developer can write a library, whose public classes need no user in its own project.
 - A PHP# developer can install a library that has only a sharp.toml from a folder, git or an archive.
 - A PHP# developer can run every command from any folder inside a project.
 - A PHP# developer can split sharp.toml across several files.
 
 ## Build
 - A PHP# developer can check a project.
 - A PHP# developer can see the line of code each error is about.
 - A PHP# developer can state what a method or a constructor takes.
 - A PHP# developer can have the build refuse each call that doesn't show it meets that condition.
 - A PHP# developer can have a project's laws proven.
 - A PHP# developer can see the smallest value tried that breaks a law. (not built)
 - A PHP# developer can have the build refuse a method that reads a table and then writes it outside a transaction. (not built)
 - A PHP# developer can compile a project.
 - A PHP# developer can have a project checked and compiled again after each save.
 - A PHP# developer can format a project.
 - A PHP# developer can apply a project's fixes.
 - A PHP# developer can publish a project with only what the runtime reads.
 - A PHP# developer can publish an app as a container image, with no Dockerfile and no Docker.
 - A PHP# developer can push that image to a registry with the login Docker already keeps.
 - A PHP# developer can write that image to a file, or load it into a running Docker or Podman.
 - A PHP# developer can publish one image for several processor types.
 - A PHP# developer can set an image's name, tags, base image, ports, variables, labels and user in sharp.toml.
 - A PHP# developer can convert PHP files into PHP# files.
 - A PHP# developer can move a class into another namespace.
 - A PHP# developer can move every class of a namespace into another namespace.
+- A PHP# developer can write an async method that gives several values over time. (not built)
 
 ## Run and test
 - A PHP# developer can build a project and run it.
 - A PHP# developer can choose the URL a web project listens on.
 - A PHP# developer can run the last build without building again.
 - A PHP# developer can run a lone file with no project around it.
 - A PHP# developer can keep a project running and restart it when a file changes.
 - A PHP# developer can run the tests an edit can reach, and see how many it skipped.
 - A PHP# developer can run all of a project's tests.
 - A PHP# developer can see each failed test with its place, both values and what it printed.
 - A PHP# developer can have a test that never ends stopped, failed and named.
 - A PHP# developer can test an app against a real database or server.
 - A PHP# developer can be sure a test reaches nothing real that its test module doesn't bind.
 - A PHP# developer can have a test of two calls at once run in every order the calls can take. (not built)
 - A PHP# developer can make an outside service fail in a test. (not built)
 - A PHP# developer can have a test with a parameter run on many values that meet its `when` condition, and see the smallest value that fails. (not built)
 - A PHP# developer can run a list's map or filter on every core.
 - A PHP# developer can run a task from sharp.toml, after the tasks it depends on.
 - A PHP# developer can give a task arguments, with defaults and a list of allowed values.
 - A PHP# developer can set a task's folder and its environment variables.
 - A PHP# developer can run any installed package's program in a task, test-only packages included.
 - A PHP# developer can skip a task when nothing it reads or writes changed.
 - A PHP# developer can list the project's tasks with their descriptions.
 
 ## Data
 - A PHP# developer can add an empty migration.
 - A PHP# developer can apply a project's pending migrations.
 - A PHP# developer can print a key for the key ring SHARP_KEYS.
 
 ## Inspect
 - A PHP# developer can see a file's syntax tree.
 - A developer can write a highlighter from what each word of a file is.
 - A PHP# developer can see a file's outline.
 - A PHP# developer can see what a declaration is, by its name, and every use of it.
 - A PHP# developer can draw a machine's graph.
 - A PHP# developer can check the effects a project declares against what its tests ran.
 - A PHP# developer can inspect the configured extensions.
 - A PHP# developer can list the files sharp processes.
 - A PHP# developer can get shell completions.
```

### Precedent

- TypeScript's `for await` and `AsyncIterable`. Its return type is what the call gives, as for `yield` today.

### API

```diff
 - The commands `sharp --help` lists.
 - sharp.toml, the project's settings.
 - .sharp/, the compiled project the runtime reads.
```

```diff title="docs/spec.md, section 34"
+- An `async` method with the return type `AsyncIterable<T>` gives each value with `yield`. It runs once a loop reads it.
+- `for await (const order of orders)` reads it, in an `async` method. A loop that ends early stops the method at its `yield`.
+- `yield` in an `async` method of another type is a compile error, and so is a `for` without `await` over one.
```

### Depends on

- What it uses today.

## Related work

Decisions: none on routes. Designs: `php-leaves-the-compiler` moves the server this builds on. `a-page-runs-php-sharp-in-the-browser` calls these methods. `mcp-tools` holds today's tools.

## Overlaps

- Decision 107 and `AsyncIterable` stand here, and leave the page design.
- How many connections stay open at once is a design of its own.

## Verification

- One app holds `usage.md`. `curl`, a browser's `EventSource` and `WebSocket`, `grpcurl`, Apollo Client and the official MCP client each call it, and get the answers there.
- The client that `@hey-api/openapi-ts` writes from `/openapi.json` passes `tsc`. After `Order.amount` is renamed, it fails.
- A signed-out client is refused on each of the seven ways, for a route of the signed-in group, and served for one of the public group.
- The client from the one file creates an order, reads the 201's `Order`, and downloads its invoice. `grpcurl` does the same.
- The official MCP client listens to the live list, and is told within 2 seconds of a new order.

## Done when

- The checks above pass on the `sharp` its CI run built.
- `sharp build` names each handler of an old app, and what to write.

## Revisions

- 2: `Created<T>` and `FileContent`, so a typed client can create and download. One client over several groups. An agent listens to a live list. The review names what ASP.NET Core and ServiceStack have. Refused in 1: two reasons their docs contradict.
- 1: the server alone, taken out of the page design. New against it: `Result` and `StatusError`, since a refusal reached REST only. Typed `WebSocket`. MCP's protocol of 2026-07-28. Refused routes that no description can hold.
