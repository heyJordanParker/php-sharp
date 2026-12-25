# PHP#'s web framework: server pages and SPA pages in one model, SvelteKit's, compiled to WebAssembly

## Request

The language owner, 12-24 and 12-25:

> I want to write full stack apps on php# end to end, natively
>
> OUR frontend SPA framework (sveltekit inspired & all that; all good)
>
> I like web assembly & we will vouch for that & lean into this 97% number.

- A view's `@code` runs in the browser as WebAssembly, and calls the server's methods by name. `prototype/app.md` is one app written whole.
- It gives three of the goal's five results, shadcn's components among them, and `an-app-uses-packages-from-npm` the other two.

> We want ONE congruent & coherent design that has FULL capabilities. NOTHING is set in stone.
>
> server both a blazor-style server side rendered work AND svelte-style SPA stuff

- One kind of page and one kind of route serve both. A page with no `@on...` or `@bind` is HTML from the server and sends no code.

> find a unified system precedent where we'd have the least # of divergences

- SvelteKit, with the four differences under `## Architecture`.

> I don't want a backend match. I want a CONGRUENT backend.
>
> I want a clean API. Make sure [...] we're not duplicating everything, and that all attributes make sense

- A method is written and mapped once, for a page, a React client and a script. For that, a route's handler changes. No attribute is added. `prototype/server.md` says what becomes of each part of today's server.

> I want this to be ABSURDLY fast too btw. No compromises.

- A release that doesn't beat Svelte on every line of `## Done when` is not published.

> if Facebook [...] did it, they PROBABLY had a good fucking reason. So let's learn from that.

- A page that reacts runs in the browser. Its reads start together, its code and data load at the same time, and slow parts come later.

## Related requests

- **12-12**, on views: "this seems best directionally", of components in their own files as Svelte has them, then "okay, the proposal is approved". Views keep that look.
- **12-24:** "I'm not sold on running everything server rendered." The server draws only the first view of a page that reacts.
- **12-12:** "we DO need to have an API that a typescript client CAN use". A React client uses the page's own routes.
- **12-24:** "reimplementing shadcn sounds like a pain". `prototype/components.md` has the wins.

## Problem

A developer wants an order list that filters as they type. A PHP# view gives finished HTML, and `@onclick` is a compile error. So they write JavaScript beside PHP#, and nothing checks that both sides agree on an order's fields or a server method's name.

## Why

One build checks both sides, so a renamed server method stops the build and not a customer's click.

## Goal

"php# compiles to WebAssembly & supports react packages"

## Current state

A handler returns `HttpResponse.html(new OrdersPage(...))`, and each link and form loads a new page.

## Solution

A page loads its data by calling a method, with `@await`, and the server draws it. When one of its views holds `@on...` or `@bind`, its views also compile to WebAssembly and run in the browser. There, a call becomes a request to the route that maps the method. Links between the app's pages then change the page with no reload.

## User's perspective

- **They can** write a page that reacts, moves without a reload and checks its forms, and test it by clicking.
- **They no longer** write JavaScript or an API client.
- **Stays:** what a page shows, and links that load a page, until a view of the app holds `@on...` or `@bind`.
- **They change** each route's handler once: it no longer takes the context, and gives the page itself. The build names each one.
- **They give up** a `<script>` in a page's body, once a view of the app holds one of the two. The build says to move it into `<head>`.

## UX

On the page in `prototype/app.md`:

1. The developer adds `@bind=@this.text` to the input and saves. The open page changes, and the typed text stays.
2. They type "ada". The old rows stay until the new ones come.
3. They press "Mark as paid". The row says Paid at once, and goes back when the server refuses.
4. They pick two orders and open the packing page, which lists them, with no reload.

UX.md: none, because the Module's User meets text and code only.

## Architecture

```text
BEFORE  handler -> view.render() -> HTML -> browser

AFTER   a page's views, and the classes they use -> one compiler
          |
          +-> native code: the server
          |     Routes, behind each group's filters
          |        a page -> HTML, a value -> JSON, a response -> as it is
          |        ^
          |        | a page that reacts calls the method by its name
          +-> WebAssembly: the browser, only for a page that reacts
                app.wasm     the runtime, and views that several pages use
                <page>.wasm  one page's own views
                page.js      written by sharp: changes the page, sends requests
```

**It differs from SvelteKit in four places,** each decided by the request:

- WebAssembly replaces JavaScript, `Routes` the route folders, and the markup approved on 12-12 Svelte's.
- One route for a method replaces `load`, actions, `+server.ts`, `query` and `command`.

- **A field write updates the page.** The compiler gives each expression in the markup the list of fields it reads. A write marks those fields, and the marked expressions run once the handler ends or awaits.
- **Two parts were tested in today's browsers:** an LLVM coroutine waited for JavaScript timers, and page files of 0.7 KB joined a running `app.wasm`.

The five questions:

1. One Precedent, SvelteKit, with those differences.
2. Sharp.Net's handlers keep ASP.NET Core's Minimal APIs, which also give a value or a response.
3. A view and a route are each written once.
4. Today's handler has no type for its answer, so it changes.
5. `get` reads and `post` writes, whatever the method gives.

Decision added:

```diff title="docs/decisions/107-a-route-maps-a-method-for-every-client.md"
+A route's handler is a method that takes the route's struct and gives a page, a value or an `HttpResponse`. A page calls that method by its name, and every other client uses the address, behind the same filters. So a method is written once, and the routes list all an app answers.
+Rejected: a second kind of route for a page's calls, since each method would need a choice. Marks on the methods, which say it twice. SvelteKit's generated addresses, which no other client can use.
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
+- **A page runs in the browser** when one of its views, or a component in them, holds `@on...`, `@bind` or `@attach`. So does its layout, the component the page starts with.
+- **Any other page** is HTML from the server. Its `@await` calls the method directly, so nothing has to be mapped. An app with only such pages gets no script. This is SvelteKit's `csr = false`, which the compiler works out here.
+- **What reaches the browser is decided by effects.** A method that a route maps runs on the server, and a page's call of it is a request. Every other method a page calls runs in the browser, where it may use `Clock`, `Random` and `Console`. Any other effect is a compile error. So the first `@onclick` in a page that reads the database stops the build with "`OrderDesk.search` reads the database, and `OrdersPage` now runs in the browser because of `@onclick` in line 12. Map it, as `.get(OrderPaths.search, this.desk.search)`."
+- **Only what a page reads is sent to it.** The compiler knows each field a view reads. A page that takes a `User` and prints its name gets the name, and the build leaves the other fields out. A mapped method answers with its whole result, as it does to every client, so its type holds only what a visitor may see. SvelteKit does the same.
+- **`@onclick=@this.pay`, any event of the HTML standard.** The value is a method or a lambda that takes nothing, or the event. Copied from Blazor, as the views are.
+- **`@bind=@this.text`** on an input, a select or a textarea writes the field on each change.
+- **`@attributes`** on an element gives it every attribute and event its component was called with and doesn't take itself, checked by that element's table. Copied from Blazor.
+- **`@attach=@this.draw`** hands an element to a method once it stands in the page, as a map or a chart from npm needs it. The function that the method gives runs when the element leaves. A page with it runs in the browser. Copied from Svelte.
+- **`@key=@order.id`** ties a row to its item. Rows that hold an input or a component with fields need it, or typed text would move to another row.
+- **`@await (...) { } loading { } catch { }`** shows a value the server gives. `catch` is required.
+  - **Every read of a page starts at once,** the ones of the components in it too, unless it needs another read's answer. The compiler knows them from the markup. Facebook gets this from Relay's queries.
+  - The server sends a first page as it becomes ready, from the top. The layout shows while a slow read runs, and no script is needed for it. The page holds the data, so the browser doesn't ask for it again. SvelteKit sends the loading state in that place.
+  - `loading` shows when a visitor moves to a page whose answer isn't there yet, and only a page that runs in the browser needs it. While a new answer is on its way, the old one stays.
+  - `catch` shows when the method throws or its filter refuses the visitor.
+- **What it needs of a browser** is WebAssembly alone, which 97% of visitors have. The others see the first page.
+- **A write to the value `@await` holds** shows at once, and lasts until the request that changes it ends. Then the new answer stands there, or the last one when that request failed.
+- **`<form @onsubmit=@this.add>`** gives the method its parameter, built from the inputs. Each input's `name` is a field of that type. A message of the type's constructor shows in the `FieldError` beside its input, and the method runs only when there is none. A wrong name, or a field with no input, is a compile error.
+- **A link** is `<a href>`, as today. In an app with a page that runs in the browser, each link to another page of the app changes the page with no reload, whichever layout that page has. The back button works. When the pointer rests on a link, the next page's code and its data are asked for at the same time, and the page the visitor is on stays until the code is there. Copied from SvelteKit, and Facebook does the same. Any other link is the browser's own.
+- **`<script>`** in an app with a page that runs in the browser stands in the `<head>`, and runs once for each load. Anywhere else it is a compile error, because no link would run it again.
+- **A component that both pages have in the same place stays,** with its fields, its scroll and what was typed in it. Only its parameters change. So a layout both pages start with is never drawn twice. The rest is replaced. Copied from SvelteKit.
+- **A view takes a service as a `[Parameter]`,** and the handler that draws the page passes it. So a view gets its services through its constructor, as every class does.
+- **A `scoped` class that a view takes lives as long as the open tab,** as in Blazor. The first page brings its object, and each later page gets the tab's own. A write to its field updates each view that reads it. On the server it lives for one request, as before.
+- **A call of a server method that no route maps** is a compile error that says to map it, and so is one that two routes map, since a call needs one address. The route of a method that a page calls has a literal path and stands in no `if` or loop, because the build reads it.
+- **An icon** is a component, as `<Check class="size-4" />`, so one the app lacks is a compile error. Its size is in the markup.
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
+- A PHP# developer can call a server method from a page by its name. (not built)
 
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
 - A PHP# developer can send an email.
 - A PHP# developer can look up a name in DNS.
 - A PHP# developer can read and build a URL, an IP address and an email address.
```

### Precedent

```diff
 - MCP tools: the official C# MCP SDK, `McpServerTool`.
+- Routes and their handlers: ASP.NET Core's Minimal APIs.
+- A page's calls: SvelteKit's remote functions.
```

Deviation: after a write, every read the page shows is asked again, as after SvelteKit's `form`. SvelteKit's `command` names each one, and a forgotten one stays old.

### API

```diff
 - `Routes`: `get`, `post`, `put`, `patch`, `delete`, `map`, `mcp`, `group` and `fallback`.
-- A handler is `Function<HttpResponse|Async<HttpResponse>(HttpContext, TRoute)>`.
+- A handler is `Function<TAnswer|Async<TAnswer>(TRoute)>`, as a tool's and a command's method are. The path, the query and the body are read into `TRoute` as today, and a wrong value answers the same 400.
+- **A handler that gives a view** answers with its HTML. `HttpResponse.html(view, status)` stays, for a page with another status.
+- **One that gives a value** answers with JSON, `null` too. One that gives nothing answers 204.
+- **One that gives an `HttpResponse`** answers with it, for text, a file, a redirect or a status.
+- **A class that needs the request** takes `HttpContext` in its constructor, or a `scoped` service built on it, as `CurrentStaff` in the example. That works today, and is now the one way. Filters and `fallback` still take the context.
+- **`get` reads and the others write.** A page's call of a `get` sends the address that `RoutePath.path` builds. Any other sends a JSON body, which needs no antiforgery token, as today. The filters of the group run first, and a redirect, as to a sign-in page, moves the visitor there.
+- **After a write, every read the page shows is asked again,** and the answers come back in the write's own response.
+- **The first page is drawn through the same filters** with the visitor's own request, so it shows nothing that the browser couldn't ask for.
+- **An agent** calls the same method once it also carries `[McpTool]`, which exists today.
```

### Depends on

- What it uses today.

## Sharp.Testing, `sharp/composer/library/Sharp/Testing`

### Capabilities

```diff
+- A PHP# developer can open a page of the app in a real browser, click, type and read it.
```

### Precedent

- Playwright's `Page` and its locators, which wait until an element is there.

### API

```diff
+- `TestBrowser<Web>.open(path)` gives a `TestPage`: `button`, `link`, `field`, `text`, each with `click`, `fill` and `isVisible`.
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
+- The same library for `wasm32-unknown-unknown`, without files, network and processes. The link keeps only the functions the page calls.
```

### Depends on

- What it uses today.

## Related work

Decisions:

- `056-modules.md`: a class, a view too, gets its services through its constructor.
- `106-the-browser-runs-webassembly.md`: WebAssembly, and a framework of PHP#'s own.

Designs:

- `php-leaves-the-compiler/design.md`: this follows it.

## Overlaps

- **`/openapi.json`,** approved on 12-12, isn't built. A handler's answer now has its type.
- **Left out:** an answer that keeps coming, as SvelteKit's `query.live`. It needs `yield` in an `async` method, which changes the language.

## Plan

1. The compiler writes `app.wasm` from a view with fields, `@onclick`, `@bind`, `@key` and `@await`.
2. The new handler, a page's calls, a file for each page, and moving between pages.
3. Forms, and reads that are asked again after a write.
4. Saves in the open page, and `TestBrowser`.
5. Tailwind, then the components. One release then turns on all five.

## Verification

- **The compiler:** the spec's view examples run in a headless Chrome, Firefox and Safari, and each prints what the native build does.
- **Speed:** `browser.php`, new beside `benchmark/speed.php`, times that app and the public benchmark in PHP# and in Svelte, in one run.

## Done when

- The app of `prototype/app.md` builds, and `sharp test` passes the test at its end.
- `browser.php` exits 0, which it does only when PHP# beats Svelte's download of 30 KB, dialog of 1.1 ms, search key of 6 ms over 100,000 orders, and 1.18 in the public benchmark.
- `curl` of the order list gives the JSON that the page gets, and 302 to the sign-in page without its cookie.
- With a read held back for 2 s, `curl` shows the layout within 100 ms.
- A page downloads at most 1 KB more in an app of 200 pages than in an app of one.
- The web projects PHP# tests today, once their handlers changed, give the same HTML.
- The example's sign-in page sends no script, by `curl`.

## Revisions

- 10: Facebook's lessons: reads start together, and the first page is sent as it becomes ready.
- 9: SvelteKit's model with one kind of route and page. Refused in 8: `Routes.query` and `Routes.command` beside `get` and `post`.
