# One method answers a page, a program and an agent, over every protocol

## Request

12-25:

> we should be able to cleanly have REST, RPCs [...], MCP, and a every other form of modern connectivity supported in the cleanest possible way, following first principles

- One method, mapped once. REST, a page's call, gRPC, GraphQL, MCP, server-sent events and WebSockets are ways to reach it.

> Split the server work in a different task.

- This design is the server alone. `a-page-runs-php-sharp-in-the-browser` builds on it.

> Review it vs its SYSTEM precedent (& if it's good) and make sure it's clean.

- `precedent-review.md` holds the review of ASP.NET Core.

> Keep this proposal focused on the frontend (it can depend on the other one)

- That design loses its `Sharp.Net` part and `AsyncIterable`, which stand here.

12-26, on a live list that asks the database on a timer, one line that opens every group, an agent's tools listed apart from the routes, and a connection that holds a processor:

> How would you fix my objections?
> Systemically & from first principles and following our precedent?
>
> we want EXTREME performance here.

- A live list is `a-list-stays-current`, where the database tells which row changed. Each client's line stands beside the routes it opens. The routes are the only list. The connection is the design this one depends on.

> Just update the proposal so it's clean, fast & tracks from first principles

- `## Architecture` states each fact, the one place it stands, and what the choice costs.

## Related requests

- **12-25:** "I don't care if we rewrite half of the current web backend."
- **12-25:** "I don't want a backend match. I want a CONGRUENT backend."
- **11-19:** "we don't want implicit stuff".

## Problem

A shop's order search serves its page, its mobile app and an agent. Today a developer writes a handler for the first two and an MCP tool for the third. A handler gives an `HttpResponse`, so nothing knows what is in it: the app's client is typed by hand, and a renamed field breaks it unseen. A new order can't reach an open screen, because no route sends a second value.

### Cause

1. A developer writes the same work once for a page and again for an agent, and no protocol can read a handler's type.
2. `Routes` copied ASP.NET Core's table of endpoints and left out its plain methods, so a handler gives a finished response.

**Root cause:** no decision says where each fact of a request stands, so each protocol brought a list of its own.
**Also causes:** nothing found on the Board or in the other designs.
**Proof:** the handlers of `sharp new web`.
**Decided by:** the language owner.

## Why

An API's types are checked on both sides, and a new kind of client costs one line.

## Goal

"php# compiles to WebAssembly & supports react packages". Its pages call this server.

## Current state

- A handler takes `(HttpContext, TRoute)` and gives an `HttpResponse`.
- `.mcp` serves a class's `[McpTool]` methods, in the protocol of 2025-06-18.
- gRPC, GraphQL, OpenAPI, server-sent events and WebSockets have no call.

## Solution

A handler is a method that takes the route's struct and gives a value. Its return type says how the answer travels. One line in `Routes` turns on each further protocol, for the routes beside it and no others.

## User's perspective

- **An agent** can listen to a live list, as a page does. Its tools are the routes marked `[McpTool]`.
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

**ASP.NET Core's center is good, and PHP# keeps it:** every way into an app is one row in one table, behind the same filters, and a plain method can answer it. Each protocol after OpenAPI has a class of its own there, around the same work, and PHP# leaves that out.

**A protocol's line covers the routes beside it, and no group below.** A group is open to a client when its own lines say so, so a forgotten line keeps a route closed. Two groups that write `.openapi(...)` or `.graphql(...)` with one path share one file and one address. Each route keeps its own group's filters over every protocol. ASP.NET Core opens gRPC one service at a time, and puts a group of routes into a named OpenAPI file with `WithGroupName`.

**The routes are the only list.** `.mcp(path)` gives an agent the routes beside it whose method has `[McpTool]` or `[McpResource]`. `.tool(method)` is a route with no address, for agents alone.

**A live list costs nothing between changes.** `toLiveList()` of `a-list-stays-current` gives an `AsyncIterable`, and a route sends it like any other. The server writes each new value once, and sends the same bytes to every reader of an equal list.

**Each part has one job.** `Routes` finds the method. A filter lets a request in. The method does the work and knows no protocol. A writer turns its value into bytes. The build writes the readers, the writers and each description, so nothing is looked up by reflection.

The five questions:

1. ASP.NET Core, whole, with the deviations under `### Precedent`.
2. It holds for the whole Module.
3. The facts are a path, a method and its types, and which clients a group is open to. Each stands once: in the route, and in the group. Every description and tool list is worked out from them.
4. No. Today's handler hides its type, so it changes.
5. Each verb and each protocol is one call.

```diff title="docs/decisions/107-a-route-maps-a-method-for-every-client.md"
+A handler is a method that takes the route's struct and gives a value, so one method serves REST, a page's call, gRPC, GraphQL and MCP behind the same filters. Its return type says how the answer travels: once, as an `AsyncIterable` over time, or both ways through a `WebSocket`. The build writes each protocol's description from the same types.
+A protocol's line opens the routes beside it alone. Rejected: a line that also opens the groups below, since a forgotten word then publishes a route.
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
- Deviation: a route is in no OpenAPI file until its group says so. There, one with no group name is in every file <- nothing is published by accident.
- Deviation: an `AsyncIterable` is server-sent events with no wrapper. ASP.NET Core sends one JSON list unless `TypedResults.ServerSentEvents` wraps it <- the type decides.
- Deviation: a socket's messages have types. SignalR has them in a protocol that only its own clients speak <- any program connects.

### API

```diff
 Routes: get, post, put, patch, delete, map, group, fallback, mcp
+Routes: socket, openapi, graphql, grpc, tool. mcp takes its path alone. Each protocol covers the routes beside it
-handler: (HttpContext, TRoute) => HttpResponse
+handler: (TRoute) => T, or (TRoute, WebSocket<TIn, TOut>) => void for socket. Each may be async
+WebSocket<TIn, TOut>: an AsyncIterable<TIn>, send, close
+StatusError: Error, with `int status`
+Created<T>: value, and the path of what was made
+FileContent: bytes, contentType, an optional download name
+McpResource: an attribute for a method that gives an AsyncIterable
```

`answers.md` says what each return type and protocol does, and what the build refuses. `usage.md` shows every client against one app.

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
 - A PHP# developer can check a file's text before it is saved, and see what it breaks in other files. (not built)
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

### Depends on

- What it uses today.

## Related work

Decisions: none on routes. Designs: `php-leaves-the-compiler` moves the server this builds on. `a-page-runs-php-sharp-in-the-browser` calls these methods. `mcp-tools` holds today's tools.

## Overlaps

- Decision 107 and `AsyncIterable` stand here, and leave the page design.
- A list that stays current, and an open connection that holds no processor, are designs of their own. This one ships after both.

## Verification

`verification.md` lists each check: every client against one app, and 10,000 open connections beside a Rust server.

## Done when

- The checks of `verification.md` pass on the `sharp` its CI run built.
- `sharp build` names each handler of an old app, and what to write.

## Revisions

- 3: a protocol opens the routes beside it alone, and the routes hold an agent's tools. A list that stays current is a design of its own.
- 2: `Created<T>` and `FileContent`, one client over several groups, and a live list for an agent.
- 1: the server alone, taken out of the page design.
