# PHP#'s web framework: server pages and SPA pages in one model, SvelteKit's, compiled to WebAssembly

## Request

The language owner, 12-24 and 12-25:

> I want to write full stack apps on php# end to end, natively

- A view's `@code` runs in the browser as WebAssembly. `prototype/app.md` is one app written whole.

> We want ONE congruent & coherent design that has FULL capabilities.
>
> server both a blazor-style server side rendered work AND svelte-style SPA stuff
>
> Make sure [...] we're not duplicating everything, and that all attributes make sense

- One kind of view and one kind of route serve both. A method is written and mapped once, and no attribute is added.

> we should be able to cleanly have REST, RPCs (are those server methods in your lingo?), MCP, and a every other form of modern connectivity supported in the cleanest possible way, following first principles

- They are ways to reach one handler. A page's call of it is the RPC. A handler has three types, gRPC's: request and response, server streaming, and bidirectional streaming. `prototype/server.md` lists how REST, gRPC, GraphQL, MCP, event streams and WebSockets reach each.

> what do we make implicit & what do we make explicit?

- A page that runs in the browser says so in its first line, by the rule of 11-19: "we don't want implicit stuff".

> I want this to be ABSURDLY fast too btw. No compromises.

- A page's reads start together, and its code and data load at the same time. A release that doesn't beat Svelte is not published.

> formal screen verification sounds fantastic for our own UI framework; see how it matches & how we can do that in your proposal

- A test proves that a page fits every width, in `prototype/layout.md`.

## Related requests

- **12-24:** "reimplementing shadcn sounds like a pain". `prototype/components.md` has the wins.

## Problem

A developer wants an order list that filters as they type. A PHP# view gives finished HTML, and `@onclick` is a compile error. So they write JavaScript beside PHP#, and nothing checks that both sides agree on an order's fields.

## Why

One build checks both sides, so a renamed handler stops the build and not a customer's click.

## Goal

"php# compiles to WebAssembly & supports react packages"

## Current state

A handler returns `HttpResponse.html(new OrdersPage(...))`, and each link and form loads a new page.

## Solution

A page loads its data by calling a method, with `@await`, and the server draws it. When its first line is `@rendermode InteractiveWebAssembly`, it also runs in the browser. There, a call becomes a request, and links change the page with no reload.

## User's perspective

- **They can** write a page that reacts, moves without a reload and checks its forms, and test it by clicking.
- **They no longer** write JavaScript.
- **Stays:** what a page shows, and links that load a page, until a page of the app has that line.
- **They change** each route's handler once, and the build names each one.
- **They give up** a `<script>` in a page's body from then on, and move it into `<head>`.

## UX

On the page in `prototype/app.md`:

1. The developer adds `@bind=@this.text` to the input. The build stops: "`OrdersPage` holds `@bind` in line 14, so it runs in the browser. Write `@rendermode InteractiveWebAssembly` as its first line." They write it, and the open page changes.
2. They type "ada". The old rows stay until the new ones come.
3. They press "Mark as paid". The row says Paid at once, and goes back when the server refuses.
4. They open the packing page, with no reload.
5. A colleague adds an order. It stands in the open list within two seconds.
6. Their test asks `page.fits()`, and fails: "The Menu button is outside the screen from 640 to 702 pixels." It names a screenshot at 702. They change the class, and it passes.

UX.md: none, because the Module's User meets text and code only.

## Architecture

```text
BEFORE  handler -> view.render() -> HTML -> browser

AFTER   a page's views, and the classes they use -> one compiler
          |
          +-> native code: the server
          |     Routes, behind each group's filters
          |        a page -> HTML, a value -> JSON, values over time -> an event stream
          |        ^
          |        | a page calls the method by its name, any program by its address,
          |        | an agent as an MCP tool, a gRPC or GraphQL client by its name there
          +-> WebAssembly: the browser, only for a page that says so
                app.wasm     the runtime, and views that several pages use
                <page>.wasm  one page's own views
                page.js      written by sharp: changes the page, sends requests
```

**It differs from SvelteKit in three places,** by the request: WebAssembly, one line of `Routes` for every way to reach a method, and a page that says when it runs in the browser.

The five questions:

1. Pages copy SvelteKit, and the server ASP.NET Core, each whole.
2. Both Modules' Precedents hold.
3. A view, a method and a route are each written once.
4. Today's handler has no type for its answer, so it changes.
5. A method's type decides how its answer travels.

Decisions added:

```diff title="docs/decisions/107-a-route-maps-a-method-for-every-client.md"
+A route's handler is a method that takes the route's struct. Every client reaches it behind the same filters: a page by its name, a program by its address. Its type says how the answer travels: a value once, an `AsyncIterable` as a stream, a `WebSocket` both ways. The build writes each protocol's description from the same structs.
+Rejected: a second kind of route for a page's calls, since each method would need a choice. A contract file written by hand, since it states each type a second time.
```

```diff title="docs/decisions/110-a-page-says-it-runs-in-the-browser.md"
+A page runs in the browser only when its first line is `@rendermode InteractiveWebAssembly`, because that decides what a visitor downloads.
+Rejected: working it out from `@onclick`, since one line deep in a component would move a whole page unseen.
```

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
 - A PHP# developer can write checks of their own, which run in every build.
 - A PHP# developer can name any class, method, property or enum case of the app in a check, and a rename that forgets the check stops the build.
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
+- A PHP# developer can write what a page does in the browser in PHP#. (not built)
+- A PHP# developer can have the build refuse a page that reaches the database, a file or a secret from the browser. (not built)
+- A PHP# developer can style a page with Tailwind's classes. (not built)
+- A PHP# developer can add any of shadcn's components to a project, and change its code. (not built)
+- A PHP# developer can keep a page's frame, and what was typed or opened in it, while the visitor moves between pages. (not built)
 
 ## Run and test
 - A PHP# developer can build a project and run it.
 - A PHP# developer can choose the URL a web project listens on.
 - A PHP# developer can run the last build without building again.
 - A PHP# developer can run a lone file with no project around it.
 - A PHP# developer can keep a project running and restart it when a file changes.
 - A PHP# developer can run the tests an edit can reach, and see how many it skipped.
 - A PHP# developer can run all of a project's tests.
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
+- A PHP# developer can see a save in the open page, with what was typed there kept. (not built)
+- A PHP# developer can test a page by clicking through it in a real browser. (not built)
 
 ## Data
 - A PHP# developer can add an empty migration.
 - A PHP# developer can apply a project's pending migrations.
 - A PHP# developer can print a key for the key ring SHARP_KEYS.
 
 ## Inspect
 - A PHP# developer can see a file's syntax tree.
 - A PHP# developer can see what a declaration is, by its name, and every use of it.
 - A developer can write a highlighter from what each word of a file is.
 - A PHP# developer can see a file's outline.
 - A PHP# developer can draw a machine's graph.
 - A PHP# developer can check the effects a project declares against what its tests ran.
 - A PHP# developer can inspect the configured extensions.
 - A PHP# developer can list the files sharp processes.
 - A PHP# developer can get shell completions.
```

### Precedent

```diff
+- A web app's pages: SvelteKit, and Svelte for how the compiler works out which part of a page each value changes.
```

Deviation: it writes WebAssembly. Components copy shadcn/ui, whose command copies a component's code into the project.

### API

```diff
 - The commands `sharp --help` lists.
 - sharp.toml, the project's settings.
 - .sharp/, the compiled project the runtime reads.
+- `app/Web.css` is Tailwind's input. The build runs Tailwind's own program, pinned in `sharp.lock`, and adds the stylesheet to each page's `<head>`, and `page.js` to each page of an app with a page in the browser.
+- `sharp add component dialog` writes the parts of shadcn's `dialog` into `app/Components/`, one file each. The app owns them, and `sharp` never writes them again. `prototype/components.md` lists all 59 with their parts, and what differs from shadcn's. This is the one way to get a shadcn component into a view. shadcn's own command writes React files, and serves a folder of React components.
+- `sharp add icon check` writes one of Lucide's icons, which shadcn uses, into `app/Components/Icons/`. A component brings the icons it draws.
```

```diff title="docs/spec.md, section 33, Views"
+- **A page runs in the browser** when its first line is `@rendermode InteractiveWebAssembly`. So does all it draws, its layout and its components too. The server still draws its first HTML. Copied from Blazor, whose views these are.
+- **Any other page** is HTML from the server. Its `@await` calls the method directly, so nothing has to be mapped. An app with only such pages gets no script.
+- **The line stands on the page, which is the view a route gives,** never on a component, so one line decides for the whole page. A page that holds `@on...`, `@bind`, `@attach` or an `@await` of values over time, itself or in a component, and lacks the line is a compile error that names the place and the line to write. A page with the line and none of the four is one that says to remove it.
+- **What reaches the browser is decided by effects.** A method that a route maps runs on the server, and a page's call of it is a request. Every other method a page calls runs in the browser, where it may use `Clock`, `Random` and `Console`. Any other effect is a compile error. So the first `@onclick` in a page that reads the database stops the build with "`OrderDesk.search` reads the database, and `OrdersPage` runs in the browser. Map it, as `.get(OrderPaths.search, this.desk.search)`."
+- **Only what a page reads is sent to it.** The compiler knows each field a view reads. A page that takes a `User` and prints its name gets the name, and the build leaves the other fields out. A mapped method answers with its whole result, as it does to every client, so its type holds only what a visitor may see. SvelteKit does the same.
+- **`@onclick=@this.pay`, any event of the HTML standard.** The value is a method or a lambda that takes nothing, or the event. Copied from Blazor, as the views are.
+- **`@bind=@this.text`** on an input, a select or a textarea writes the field on each change.
+- **A write to a field updates the page.** The compiler gives each expression in the markup the fields it reads. A write marks those, and the marked expressions run once the handler ends or awaits.
+- **`@attributes`** on an element gives it every attribute and event its component was called with and doesn't take itself, checked by that element's table. Copied from Blazor.
+- **`@attach=@this.draw`** hands an element to a method once it stands in the page, as a map or a chart from npm needs it. The function that the method gives runs when the element leaves. A page with it runs in the browser. Copied from Svelte.
+- **`@key=@order.id`** ties a row to its item. Rows that hold an input or a component with fields need it, or typed text would move to another row.
+- **`@await (...) { } loading { } catch { }`** shows a value the server gives. `catch` is required.
+  - **Every read of a page starts at once,** the ones of the components in it too, unless it needs another read's answer. The compiler knows them from the markup. Facebook gets this from Relay's queries.
+  - The server sends a first page as it becomes ready, from the top. The layout shows while a slow read runs, and no script is needed for it. The page holds the data, so the browser doesn't ask for it again. SvelteKit sends the loading state in that place.
+  - `loading` shows when a visitor moves to a page whose answer isn't there yet, and only a page that runs in the browser needs it. While a new answer is on its way, the old one stays.
+  - **Of a method that gives values over time,** it shows the newest one, and the page keeps listening until the visitor leaves it. When the connection breaks, and after a write, the page calls the method again. Copied from `query.live`.
+  - `catch` shows when the method throws or its filter refuses the visitor.
+- **What it needs of a browser** is WebAssembly alone, which 97% of visitors have. The others see the first page.
+- **A write to the value `@await` holds** shows at once, and lasts until the request that changes it ends. Then the new answer stands there, or the last one when that request failed.
+- **`<form @onsubmit=@this.add>`** gives the method its parameter, built from the inputs. Each input's `name` is a field of that type. A message of the type's constructor shows in the `FieldError` beside its input, and the method runs only when there is none. A wrong name, or a field with no input, is a compile error.
+- **A link** is `<a href>`, as today. In an app with a page that runs in the browser, each link to another page of the app changes the page with no reload, whichever layout that page has. The back button works. When the pointer rests on a link, the next page's code and its data are asked for at the same time, and the page the visitor is on stays until the code is there. Copied from SvelteKit, and Facebook does the same. Any other link is the browser's own.
+- **`<script>`** in an app with a page that runs in the browser stands in the `<head>`, and runs once for each load. Anywhere else it is a compile error, because no link would run it again.
+- **A component that both pages have in the same place stays,** with its fields, its scroll and what was typed in it. Only its parameters change. So a layout both pages start with is never drawn twice. The rest is replaced. Copied from SvelteKit.
+- **A view takes a service as a `[Parameter]`,** and the handler that draws the page passes it. So a view gets its services through its constructor, as every class does.
+- **A `scoped` class that a view takes lives as long as the open tab,** as in Blazor. The first page brings its object, and each later page gets the tab's own. A write to its field updates each view that reads it. On the server it lives for one request, as before.
+- **A call of a handler that no route maps** is a compile error that says to map it, and so is one that two routes map, since a call needs one address. The route of a method that a page calls has a literal path and stands in no `if` or loop, because the build reads it.
+- **A call of a method that takes a `WebSocket`** gives the page its own end of it, the same class.
+- **An icon** is a component, as `<Check class="size-4" />`, so one the app lacks is a compile error. Its size is in the markup.
```

```diff title="docs/spec.md, section 34, values over time"
+- **An `async` method that gives values over time** has the return type `AsyncIterable<T>` and gives each one with `yield`. A call of it is the `AsyncIterable<T>`, which runs once a loop reads it.
+- **`for await (const orders of this.desk.live(search))`** reads it, in an `async` method. A loop that ends early stops the method at its `yield`, and its `finally` blocks run.
+- `yield` in an `async` method with another return type is a compile error that names `AsyncIterable<T>`, and so is a `for` without `await` over one.
+- The names and the loop are TypeScript's. That the return type is what the call gives is C#'s, as for `yield` today.
```

### Depends on

- What it uses today, and Tailwind's standalone program.

## Sharp.Net, `sharp/composer/library/Sharp/Net`

### Capabilities

```diff
 # Sharp.Net
 
 ## Routes and answers
 - A PHP# developer can answer an address with a page, JSON, text, a file, a redirect or a status.
 - A PHP# developer can read an address, its query, a form or a JSON body into one type.
 - A PHP# developer can trust that a value the type refuses answers 400 and names each wrong field.
 - A PHP# developer can build a link from the same declaration that answers it.
 - A PHP# developer can put a group of addresses behind a filter, such as a sign-in.
 - A PHP# developer can answer every address that no route holds.
 - A PHP# developer can let the pages of another site call an address.
+- A PHP# developer can answer an address with what a method gives, a page or a value, for every client. (not built)
+- A PHP# developer can call a handler from a page by its name. (not built)
+- A PHP# developer can send a page or a program each new value as it comes. (not built)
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
 - MCP tools: the official C# MCP SDK, `McpServerTool`.
+- Routes, their handlers, and every way to connect: ASP.NET Core, with its Minimal APIs, server-sent events, WebSockets and OpenAPI. Its gRPC is written from the code, as protobuf-net.Grpc does there, and its GraphQL as Hot Chocolate does.
+- A page's calls: SvelteKit's remote functions.
```

Deviation: after a write, every read the page shows is asked again. SvelteKit's `command` names each one, and a forgotten one stays old.

### API

```diff
 - `Routes`: `get`, `post`, `put`, `patch`, `delete`, `map`, `mcp`, `group` and `fallback`.
+  And `socket`, `openapi`, `grpc` and `graphql`.
-- A handler is `Function<HttpResponse|Async<HttpResponse>(HttpContext, TRoute)>`.
+- **A handler** is a public method that takes the route's one struct, as a tool's and a command's method do. It has three types:
+  1. **Request and response:** `async List<Order> search(OrderSearch search)`, mapped by `get`, `post`, `put`, `patch` or `delete`.
+  2. **Server streaming:** `async AsyncIterable<List<Order>> live(OrderSearch search)`, mapped by the same calls. It answers with server-sent events, each value one JSON event.
+  3. **Bidirectional streaming:** `async void talk(RoomRoute room, WebSocket socket)`, mapped by `socket`. `socket.messages<ChatMessage>()` is an `AsyncIterable`, `socket.send(message)` sends one, and each is checked by its type.
+- The path, the query and the body are read into `TRoute` as today, and a wrong value answers the same 400.
+- **A handler that gives a view** answers with its HTML. `HttpResponse.html(view, status)` stays, for a page with another status.
+- **One that gives a value** answers with JSON, `null` too. One that gives nothing answers 204.
+- **One that gives an `HttpResponse`** answers with it, for text, a file, a redirect or a status.
+- **A class that needs the request** takes `HttpContext` in its constructor, or a `scoped` service built on it, as `CurrentStaff` in the example. That works today, and is now the one way. Filters and `fallback` still take the context.
+- **`get` reads and the others write.** A page's call of a `get` sends the address that `RoutePath.path` builds. Any other sends a JSON body, which needs no antiforgery token, as today. The filters of the group run first, and a redirect, as to a sign-in page, moves the visitor there.
+- **After a write, every read the page shows is asked again,** and the answers come back in the write's own response.
+- **The first page is drawn through the same filters** with the visitor's own request, so it shows nothing that the browser couldn't ask for.
+- **An agent** calls the same method once it also carries `[McpTool]` and `.mcp(path, this.desk)` stands among the routes, as today. In a group, the same filters guard it. A tool gives one answer. One that gives values over time is an MCP resource, which the agent listens to, and it reads the newest value when told of one. MCP has no channel both ways.
+- **`.openapi(path)`** answers with the OpenAPI 3.2 file of every route that gives a value, values over time or a socket, written by the build from the structs and their `[Description]`s. An OpenAPI generator makes a typed TypeScript client from it. Run on such a file, `openapi-typescript` 7.13 typed all three, and `@hey-api/openapi-ts` 0.99 wrote a `live()` that reads the events.
+- **`.grpc()`** serves the same routes to gRPC clients in any language: one answer as unary, values over time as server streaming, and a socket as bidirectional streaming. The build writes `app/Web.proto`, which those clients are generated from. It is committed, because a field keeps its number there for good: a new field gets the next one, and a removed one is reserved. The server answers over HTTP/2, with TLS or behind a proxy without it.
+- **`.graphql(path)`** serves them to GraphQL clients: `get` as a query, the other verbs as a mutation, and values over time as a subscription over server-sent events. A client names the fields it wants of a method's answer. GraphQL has no channel both ways.
+- **A webhook** is a `post` route, behind a filter that checks its signature over `context.request.body`, as today.
```

### Depends on

- What it uses today.

## Sharp.Testing, `sharp/composer/library/Sharp/Testing`

### Capabilities

```diff
+- A PHP# developer can open a page of the app in a real browser, click, type and read it. (not built)
+- A PHP# developer can prove that a page fits every screen width. (not built)
```

### Precedent

- Playwright's `Page` and its locators, which wait until an element is there.
- `fits`: VizAssert (PLDI 2018), which proves a page's layout for every screen.

Deviation: VizAssert models CSS without flexbox or grid, so it can't read Tailwind. Here Chrome lays the page out at every one of the 2,241 widths, which proves it for all of them.

### API

```diff
+- `TestBrowser<Web>.open(path)` gives a `TestPage`: `button`, `link`, `field`, `text`, each with `click`, `fill` and `isVisible`.
+- `TestPage.fits()` passes when, at every width from 320 to 2560 pixels, the page scrolls only down, no two elements beside each other overlap, no text is cut off, and each button and link is at least 24 pixels wide and high, as WCAG 2.2 asks.
+- `TestPage.atEveryWidth(() => ...)` checks a rule of the app's own at each width, as `!page.button("Menu").overlaps(page.button("Add"))`.
+- It proves what the test put on the page. A `[Test]` with a parameter puts long and short names there.
```

### Depends on

- Sharp.Net, and a headless Chrome that `sharp test` downloads once and pins.

## sharp-runtime, `sharp/runtime`

### Capabilities

```diff
 - None yet. A PHP# developer reaches the library through a native build, which no released sharp makes yet.
```

### Precedent

- Swift's runtime, unchanged.

### API

```diff
 - PHP's functions, each answering as it does on PHP's engine: `string`, `number`, `math`, `bcmath`, `pcre`, `filter`, `format`, `pack`, `base64`, `child`, `stream`, `csv`, `date`, `process`, `hash`, `html`, `json`, `url`, `clock`, `file`, `network`, `random`, `resource`, `sort`, `ctype`, `mbstring`, `mt`, `var`, `ini`, `memory`, `version` and `array`.
 - PHP's `mixed` and `array`: `mixed` holds a value of any type, and an ordered array of them.
 - The values compiled code and these functions pass each other: `value` holds a `string`, a `List`, a `Map`, a `Set` and a closure, each one pointer to a counted object.
 - The functions compiled code calls: `value` joins and compares `string`s and builds and grows a `List`, a `Map` and a `Set`, `console` writes a line to standard output, or to PHP's output buffer when one is open, `record` writes the values a checked spec example claims, and `throw` names an exception's class, and ends the program on an exception no code catches, or when it has no memory left. `cycles` frees objects that only hold each other, and answers PHP's `gc_` functions. `builtin` holds PHP's functions as compiled code calls them.
 - The HTTP server, in `server`: `run` serves an `App`, such as a Rust function of a `Request` that returns a `Response`, over HTTP/1.1, and HTTP/2 on TLS. An app calls `flush`, `finish` and the rate limits while a request runs. php-http serves PHP's engine with it. `run_replaceable` serves it from a worker process, so the app's file can be replaced while it serves.
 - A native web program links `web`, which holds the library and the server, and calls `sharp_serve` with the function that answers a request. In such a program each function and each turn of a loop reads `sharp_ending`, and asks `sharp_request_ended` once it isn't 0, which ends a request past `request-timeout`, or one that allocates past `heap-hard-limit`.
+- The same library for `wasm32-unknown-unknown`, without files, network and processes. The link keeps only the functions the page calls. Two parts of it ran in today's browsers: an LLVM coroutine waited for JavaScript timers, and page files of 0.7 KB joined a running `app.wasm`.
```

### Depends on

- What it uses today.

## Related work

Decisions:

- `056-modules.md`: a view, as each class, gets its services through its constructor.
- `106-the-browser-runs-webassembly.md`: WebAssembly.

Designs:

- `php-leaves-the-compiler/design.md`: this follows it.

## Overlaps

- **`/openapi.json`,** approved on 12-12, is part of this.
- **Live connections,** a design of its own, has how many one server holds, and PHP# as the client.

## Plan

1. The compiler writes `app.wasm` from a view.
2. The new handler, a page's calls, a file for each page, and links.
3. Forms, reads asked again after a write, the OpenAPI file, and GraphQL.
4. `AsyncIterable`, values over time, `socket` and gRPC, once the native server holds an open connection without a thread.
5. Saves in the open page, `TestBrowser` and `fits`.
6. Tailwind and the components. One release then turns on all six.

## Verification

- The spec's view examples run in a headless Chrome, Firefox and Safari, and each prints what the native build does.
- `browser.php`, new beside `benchmark/speed.php`, times PHP# and Svelte in one run.

## Done when

- The app of `prototype/app.md` builds, and passes its tests by `sharp test`. Its sign-in page sends no script.
- `browser.php` exits 0, only when PHP# beats Svelte's download of 30 KB, dialog of 1.1 ms, search key of 6 ms over 100,000 orders, and 1.18 in the public benchmark.
- `curl` of the order list gives the page's JSON, and 302 to the sign-in page without its cookie. `curl -N` of the live list prints an added order within 2 s.
- With the files the build wrote, a TypeScript, a gRPC, a GraphQL and an MCP client each do all that `prototype/server.md` lists for them. A field added in the middle of `Order` changes no number in `app/Web.proto`.
- Without `@rendermode`, `OrdersPage` stops the build with the message in `## UX`.
- With a read of 2 s, the layout shows within 100 ms.
- A page downloads at most 1 KB more in an app of 200 pages than in an app of one.
- `fits` finds the menu of `## UX`, and takes at most 5 s for a page of 1,000 elements.
- PHP#'s own web test projects give the same HTML as before.

## Revisions

- 12: gRPC, GraphQL, typed streams and sockets, and a page proven at every width. Refused in 11: a form of connecting left out.
