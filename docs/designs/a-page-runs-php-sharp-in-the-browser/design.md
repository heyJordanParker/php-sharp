# PHP#'s SPA framework: SvelteKit's model, compiled to WebAssembly

## Request

The language owner, 12-24:

> I want to write full stack apps on php# end to end, natively

- **"full stack apps on php# end to end":** a view's `@code` runs in the browser, and calls the server's methods by name. `prototype/app.md` is one app written this way.

The goal's five results, and what gives each:

```text
1. A full stack app in PHP#, end to end        this design
2. PHP# in the browser, as WebAssembly         this design
3. A React package in a PHP# app               an-app-uses-packages-from-npm
4. shadcn's components in a PHP# app           this design, written in PHP#
5. Components written in React and in Svelte   an-app-uses-packages-from-npm, as tags
```

> 1. OUR frontend SPA framework (sveltekit inspired & all that; all good)
> 2. Using arbitrary JS/TS packages
>
> I like web assembly & we will vouch for that & lean into this 97% number.

- **"OUR frontend SPA framework":** this design. The npm design is the second.
- **"97%":** the page needs only what every browser with WebAssembly has.

> I want this to be ABSURDLY fast too btw. No compromises.

- **"ABSURDLY fast":** a release that doesn't beat Svelte on every line of `## Done when` is not published.

> makes this really incomplete

- He wrote it about a list of what a single page app needs. This design holds every line of it, tests that click through a page included.

> Stop making stupid shit up for proposals

- What stands here is in the goal or in SvelteKit.

> just make sure those designs are extension of this discussion & I don't need to correct the same things I already did

- `## Related requests` holds each earlier rule.

## Related requests

- **12-12**, on views: "this seems best directionally", of components in their own files as Svelte has them, then "okay, the proposal is approved". Views keep that look, and only gain what runs in the browser.
- **12-24:** "I'm not sold on running everything server rendered." A page that reacts runs in the browser, and the server only draws it first.
- **12-12:** "we DO need to have an API that a typescript client CAN use". Routes answer a React client as today.
- **12-24:** "reimplementing shadcn sounds like a pain; it's acceptable if we gain major wins here but not ideal". The wins were measured on one page with a dialog, with Rust in PHP#'s place: a download of 10 KB, where shadcn's React files take 101 KB, and a dialog that opens in 1 ms, where theirs takes 5 to 6.
- **12-24:** "the routing and folder structure are ours". `Routes` and `app/` stay.
- **12-24:** "the correct way to do things is the ONLY way to do things". Each rule below that refuses code names the one way to write it.

## Problem

A developer wants an order list that filters while they type. A PHP# view gives finished HTML, and `@onclick` is a compile error. So they write JavaScript beside PHP#, and nothing checks that both sides agree on an order's fields or a server method's name.

## Why

One build checks the page and the server together, so a renamed server method stops the build and not a customer's click.

## Goal

"php# compiles to WebAssembly & supports react packages"

## Current state

A handler returns `HttpResponse.html(new OrdersPage(...))`, and each link and form loads a new page.

## Solution

A page with `@on...`, `@bind` or `@await` in a view runs in the browser. Its views compile twice: to native code, which draws its first page on the server, and to WebAssembly. Every page of that app then opens without a reload. A view's fields are its state, and the build works out what each one changes. The browser calls a server method that is marked `[Query]` or `[Command]`, with its own types.

## User's perspective

- **They can** write a page that reacts, moves without a reload, and checks a form as it is filled in, and test it by clicking.
- **They no longer** write JavaScript or an API client.
- **Stays:** every app that exists, with its scripts and its links that load a page, until a view of it holds one of the three.
- **They give up** a `<script>` in a page's body, once a view of the app holds one of the three. It would run on the first page only, so the build says to move it into `<head>`.

## UX

On the page in `prototype/app.md`:

1. The developer adds `@bind=@this.search` to the input, reads the orders with `@await`, and saves.
2. The open page changes, and the typed text stays.
3. They type "ada". Each key asks again, and the old rows stay until the new ones come.
4. They press "Mark as paid". The row says Paid at once, and goes back when the server refuses.
5. They pick two orders and open the packing page, which lists them, with no reload.

He approved the view's look on 12-12. What a view gains is new, and goes to him in the Proposal.

UX.md: none, because the Module's User meets text and code only.

## Architecture

```text
BEFORE  handler -> view.render() -> HTML -> browser

AFTER   a page's views, and the classes they use -> one compiler, one middle form
          |
          +-> native code: the server
          |     Routes       HTML first, then only the page's name and what it reads
          |     Remote       a marked method, behind the filters of its group
          |        ^ calls by name
          +-> WebAssembly: the browser
                app.wasm     the runtime functions, and views that several pages use
                <page>.wasm  one page's own views, loaded with it
                page.js      written by sharp: changes the page, reports events, sends requests
```

- **A field write updates the page.** The compiler gives each expression in the markup the list of fields it reads. A write marks those fields, and the marked expressions run once the handler ends or awaits.
- **`await` and a page's own file work in today's browsers.** Two test programs show it: an LLVM coroutine waited for JavaScript timers, and two page files of 0.7 KB joined a running `app.wasm` and called it.

The five questions:

1. One Precedent, SvelteKit. A view keeps Blazor's look, approved before.
2. Each Module's Precedent holds.
3. The facts are one source per view, one mark per method the browser may call, and one place that maps it.
4. Today's Architecture supports it: views are classes, effects say what code touches, and the middle form serves a second target.
5. A read is `[Query]`, a write is `[Command]`.

Decision added:

```diff title="docs/decisions/107-the-browser-calls-marked-methods.md"
+The browser calls a server method by its name, when the class is `[Remote]` with a path, the method is `[Query]` or `[Command]`, and a route group maps it.
+So each address the app answers stands in its routes, behind their filters.
+Rejected: every public method, since an agent then opens one by accident.
+Rejected: a file name that marks it, as SvelteKit's, since PHP# marks things with attributes.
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
+- What a page does in the browser: Svelte. The compiler works out which part of the page each value changes.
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
+- **A page runs in the browser** when one of its views, or a component in them, holds `@on...`, `@bind` or `@await`. So does its layout, the component the page starts with.
+- **Any other page** stays HTML from the server, so its views may still read the database. An app with only such pages gets no script.
+- **What reaches the browser is decided by effects.** A page in the browser may call marked methods and use `Clock`, `Random` and `Console`. Any other effect is a compile error that says to move the call into a `[Query]` or a `[Command]`.
+- **Only what a page reads is sent to it.** The compiler knows each field a view reads. A page that takes a `User` and prints its name gets the name, and the build leaves the other fields out of the answer. The same holds for what a `[Query]` returns.
+- **`@onclick=@this.pay`, any event of the HTML standard.** The value is a method or a lambda that takes nothing, or the event. Copied from Blazor, as the views are.
+- **`@bind=@this.search`** on an input, a select or a textarea writes the field on each change.
+- **`@attributes`** on an element gives it every attribute and event its component was called with and doesn't take itself, checked by that element's table. Copied from Blazor.
+- **`@key=@order.id`** ties a row to its item. Rows that hold an input or a component with fields need it, or typed text would move to another row.
+- **`@await (...) { } loading { } catch { }`** shows a value the server gives. Both later blocks are required.
+  - The server waits for the answers before it sends a first page, so that page holds the data, and the browser doesn't ask for it again. SvelteKit sends the loading state there.
+  - `loading` shows when a visitor moves to a page whose answer isn't there yet. While a new answer is on its way, the old one stays.
+  - `catch` shows when the method throws or its filter refuses the visitor.
+- **A write to the value `@await` holds** shows at once, and lasts until the command ends. Then the new answer stands there, or the last one when the command threw.
+- **`<form @onsubmit=@this.add>`** gives the method its parameter, built from the inputs. Each input's `name` is a field of that type. A message of the type's constructor shows in the `FieldError` beside its input, and the method runs only when there is none. A wrong name, or a field with no input, is a compile error.
+- **A link** is `<a href>`, as today. In an app with a page that runs in the browser, each link to another page of the app changes the page with no reload, whichever layout that page has. The back button works, and the next page loads when the pointer rests on its link. Copied from SvelteKit. Any other link is the browser's own.
+- **`<script>`** in an app with a page that runs in the browser stands in the `<head>`, and runs once for each load. Anywhere else it is a compile error, because no link would run it again.
+- **A component that both pages have in the same place stays,** with its fields, its scroll and what was typed in it. Only its parameters change. So a layout both pages start with is never drawn twice. The rest is replaced. Copied from SvelteKit.
+- **`[Inject]` of a `scoped` class gives each open tab one,** which every view shares until the tab closes or reloads, as in Blazor. A write to its field updates each view that reads it. On the server it lives for one request, as before.
+- **A `[Remote]` class that no `Routes.remote` maps** is a compile error, since the page would get a 404.
+- **A `[Query]` or a `[Command]` whose parameter or result can't be written as JSON** is a compile error.
+- **An icon** is a component, as `<Check class="size-4" />`, so one the app lacks is a compile error. Its size is in the markup.
```

### Depends on

- What it uses today, and Tailwind's standalone program.

## Sharp.Web, `sharp/composer/library/Sharp/Web`

### Capabilities

```diff
+- A PHP# developer can call a server method from the browser by its name.
+- A PHP# developer can choose which methods the browser may call, and behind which sign-in.
```

### Precedent

- SvelteKit's remote functions: `query`, `command` and `form`. Deviations: attributes mark them, and a command refreshes every query of the page, as `form` does there. There a command names each query it refreshes, and a forgotten one stays old.

### API

```diff
+- `[Remote("/desk")]` on a class, `[Query]` and `[Command]` on its methods.
+- **The browser never sees a server class.** For a view, `[Inject] OrderDesk` is a class with the same marked methods, each of which sends a request. The build writes it.
+- **A method knows its visitor as every service does today:** its class takes `HttpContext`, or a `scoped` service built on it, as `CurrentStaff` in the example. The first page is drawn through the same filters with the visitor's own request, so it shows nothing that the browser couldn't ask for.
+- **After a `[Command]`, every `[Query]` the page shows is asked again,** and the answers come back in the command's own response, as after a `form` in SvelteKit.
+- `Routes.remote(desk)`, in `Sharp.Net`, maps a `[Remote]` class inside a group. A filter that answers with a redirect, as to a sign-in page, sends the visitor there.
```

### Depends on

- Sharp.Net, Sharp.Encoding, Sharp.Data.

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

- `106-the-browser-runs-webassembly.md`: WebAssembly, and a framework of PHP#'s own.
- `049-events.md`: `on` keeps its one meaning.

Designs:

- `php-leaves-the-compiler/design.md`: "we will wait for the native build for sure", so this starts after it.

## Overlaps

- **Left out,** because the goal doesn't ask for them: live updates of other visitors' pages, browser errors in the server's log, and a check of images and fonts.
- `Sharp.Net.Form` reads a posted form through the type's `parse`, and so does a view's form in the browser.

## Plan

1. The compiler writes `app.wasm` from a view with fields, `@onclick`, `@bind`, `@key` and `@await`.
2. `[Remote]`, `[Query]`, `[Command]`, `Routes.remote`, a file for each page, and moving between pages.
3. Forms, and queries that refresh after a command.
4. Saves in the open page, and `TestBrowser`.
5. Tailwind, then the components.

The release turns it on once all five hold.

## Verification

- **The compiler:** the spec's view examples run in a headless Chrome, Firefox and Safari, and each prints what the native build prints.
- **Speed:** `browser.php`, new beside `benchmark/speed.php`, times that app and the public benchmark in PHP# and in Svelte, in one run.

## Done when

- The app of `prototype/app.md` builds, and `sharp test` passes the test at its end.
- `browser.php` exits 0, which it does only when PHP# is below Svelte on each line: the download, 30 KB at Svelte, opening a dialog, 1.1 ms, a key in a search over 100,000 orders, 6 ms, and the public benchmark, 1.18.
- One page downloads at most 1 KB more in an app of 200 pages than in an app of one.
- The web projects PHP# tests today give the same HTML as before, byte for byte.

## Revisions

- 7: browser tests, what shadcn in PHP# wins, and where a `<script>` stands.
- 6: only the goal's results.
