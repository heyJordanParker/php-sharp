# A PHP# developer writes a whole web app in PHP#, the part in the browser included

## Request

The language owner, 12-24:

> I want to write full stack apps on php# end to end, natively

- **"full stack apps on php# end to end":** a view's `@code` runs in the browser, and calls the server's methods by name. `prototype/app.md` is one app written whole this way.

> 1. OUR frontend SPA framework (sveltekit inspired & all that; all good)
> 2. Using arbitrary JS/TS packages
>
> I like web assembly & we will vouch for that & lean into this 97% number.

- **"OUR frontend SPA framework":** this design. Packages from npm are a design of their own.
- **"lean into this 97% number":** the page needs only what every browser with WebAssembly has.

> I want this to be ABSURDLY fast too btw. No compromises.

- **"ABSURDLY fast":** a release that is slower or larger than Svelte on one of the timed pages is not published.

> makes this really incomplete

- He wrote it about a list of what a single page app needs. `## UX` has a part for each line.

> just make sure those designs are extension of this discussion & I don't need to correct the same things I already did

- `## Related requests` holds each rule he gave before.

## Related requests

- **12-12**, on views: "this seems best directionally", of components in their own files as Svelte has them, then "okay, the proposal is approved". Views keep that look, and only gain what runs in the browser.
- **12-12:** "And we want to serve both server-side rendered usecases & typical SPA cases with this." On 12-24: "I'm not sold on running everything server rendered." The server draws the first page, and the browser every later one.
- **12-12:** "we DO need to have an API that a typescript client CAN use". Routes answer a React client as today.
- **12-24:** "the routing and folder structure are ours". `Routes` and `app/` stay.
- **12-24:** "Remember the main goal of php# is to create an agentic programming language where the correct way to do things is the ONLY way to do things." Each rule below that refuses code names the one way to write it.
- **12-24:** "we will wait for the native build for sure". The build of this starts after `php-leaves-the-compiler`.

## Problem

A developer wants an order list that filters while they type. A PHP# view gives finished HTML, and `@onclick` is a compile error. So they write JavaScript beside PHP#, and nothing checks that both sides agree on an order's fields or a server method's name. Every page that reacts to a click has this.

## Why

One build checks the page, the browser's code and the server together, so a renamed server method stops the build and not a customer's click.

## Goal

"php# compiles to WebAssembly & supports react packages"

## Current state

A handler returns `HttpResponse.html(new OrdersPage(...))`, and each link and form loads a new page.

## Solution

Every view compiles twice: to native code, which draws the first page on the server, and to WebAssembly, which draws each later one. A view's fields are its state, and the build works out what each one changes. The browser calls a server method that is marked `[Query]` or `[Command]`, with its own types.

## User's perspective

- **They can** write a page that reacts, moves without a reload, checks a form while it is filled in, and shows another user's change.
- **They no longer** write JavaScript or an API client.
- **Stays:** everything else. An app that exists builds unchanged, and its pages now move without a reload.
- **They give up** nothing. The 3% of visitors without WebAssembly see each page and follow its links, and its buttons do nothing.

## UX

The case from the Problem, on the page in `prototype/app.md`:

1. The developer adds `@bind=@this.search` to the input and asks for the orders with `@await (let orders = this.desk.matching(this.search))`.
2. They save. The open page changes, and the text typed in the search stays.
3. They type "ada". Each key asks again, the old rows stay until the new ones come, and a late answer is dropped.
4. They press "Mark as paid". The row says Paid at once. When the server refuses, it goes back.
5. A colleague adds an order in another browser. It appears in the list.

He approved the view's look on 12-12. What a view gains is new and goes to him in the Proposal. Each line stands under `### API` of `sharp/mago`, as the text of the spec's section 33.

UX.md: none, because the Module's User meets text and code only.

## Architecture

```text
BEFORE  handler -> view.render() -> HTML -> browser

AFTER   views, and the classes they use -> one compiler, one middle form
          |
          +-> native code: the server
          |     Routes       a page's address: HTML first, then the view's name and parameters
          |     Remote       a marked method, behind the filters of its group
          |     LiveUpdates  which questions an open page asks again
          |        ^ calls by name
          +-> WebAssembly: the browser
                app.wasm     the views, their structs and the runtime functions they call
                page.js      written by sharp: changes the page, reports events, sends requests
```

- **The browser never sees a server class.** For a view, `[Inject] OrderDesk` is a class with the same marked methods, each of which sends a request. The build writes it.
- **What reaches the browser is decided by effects.** A view may call marked methods and use `Clock`, `Random` and `Console`. Any other effect is a compile error that says to move the call into a `[Query]` or a `[Command]`.
- **A field write updates the page.** The compiler gives each expression in the markup the list of fields it reads. A write marks those fields, and the marked expressions run once the handler ends or awaits. Lists, maps and structs are values in PHP#, so every change of one is a write to a field.
- **`await` needs no new browser feature.** The native build compiles it to an LLVM coroutine, and LLVM writes the same coroutine to WebAssembly. A 490-byte test program waited three times for JavaScript timers and gave the right sum. A throw needs none either, since native code hands it back as a value.

A build also writes `app.wasm`, and its time is measured once the native build exists.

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
+- A PHP# developer can have the build refuse an image or a font a page names and the project lacks. (not built)
 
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

Deviation: it writes WebAssembly.

### API

```diff
 - The commands `sharp --help` lists.
 - sharp.toml, the project's settings.
 - .sharp/, the compiled project the runtime reads.
+- `app/Web.css` is Tailwind's input. The build runs Tailwind's own program, pinned in `sharp.lock`, and adds the stylesheet and the script to each page's `<head>`.
```

```diff title="docs/spec.md, section 33, Views"
+- **`@onclick=@this.pay`, any event of the HTML standard.** The value is a method or a lambda that takes nothing, or the event. Copied from Blazor, as the views are.
+- **`@bind=@this.search`** on an input, a select or a textarea writes the field on each change.
+- **`@key=@order.id`** ties a row to its item. A `@for` over rows that hold an input or a component with fields, and no `@key`, is a compile error, because typed text would move to another row.
+- **`@await (...) { } loading { } catch { }`** shows a value the server gives. Both later blocks are required. `loading` shows until the first answer, and never again while the page is open.
+- **A write to the value `@await` holds** shows at once, and the server's next answer replaces it. A command that throws brings the last answer back, as with Svelte's `$derived`.
+- **`<form @onsubmit=@this.add>`** gives the method its parameter, built from the inputs. Each input's `name` is a field of that type. A message of the type's constructor shows at its input, and the method runs only when there is none. A wrong name, or a field with no input, is a compile error.
+- **A link** is `<a href>`, as today. The page changes with no reload, the back button works, and the next page loads when the pointer rests on its link.
+- **Sixty-five components**, one for each of shadcn's, in PHP# with shadcn's look and Tailwind's classes.
+- **An error in the browser** that no `catch` takes reaches the app's `Logger` with the PHP# file and line.
+- **A `[Remote]` class that no `Routes.remote` maps** is a compile error, since the page would get a 404.
+- **A `[Query]` or a `[Command]` whose parameter or result can't be written as JSON** is a compile error.
+- **An `<img src="/x.png">` that `public/` doesn't hold** is a compile error. The build writes the file's width and height on the rest, so the page doesn't jump.
```

### Depends on

- What it uses today, and Tailwind's standalone program.

## Sharp.Web, `sharp/composer/library/Sharp/Web`

### Capabilities

```diff
+- A PHP# developer can call a server method from the browser by its name.
+- A PHP# developer can choose which methods the browser may call, and behind which sign-in.
+- A PHP# developer can see one user's change in every open page.
+- A PHP# developer can read in the app's log what failed in a visitor's browser.
```

### Precedent

- SvelteKit's remote functions: `query`, `command`, `form` and `query.live`. Deviations: attributes mark them, a command also refreshes the page's data, and an event says when a live answer changed.

### API

```diff
+- `[Remote("/desk")]` on a class, `[Query]` and `[Command]` on its methods, and `on <Event>` on a `[Query]`.
+- `Routes.remote(desk)`, in `Sharp.Net`, maps a `[Remote]` class inside a group.
+- **After a command, the page's data is fresh.** The answer to a command also holds new answers to each question the page shows. SvelteKit does this after a form only.
+- **`on OrdersChanged` on a `[Query]`** asks again in each open page when the event is raised. One server needs nothing more. An app on several servers binds `LiveUpdates` to Redis or Postgres, as it binds `Cache` and `Locks`.
+- `LiveUpdates`, with `SystemLiveUpdates`, `RedisLiveUpdates` and `PostgresLiveUpdates`.
```

### Depends on

- Sharp.Net, Sharp.Encoding, Sharp.Data.

## Sharp.Components, `sharp/composer/library/Sharp/Components`

### Capabilities

```diff
+- A PHP# developer can use each of shadcn's 65 components in a page.
+- A PHP# developer can give them the look of a shadcn theme.
```

### Precedent

- shadcn/ui. Deviation: the components ship with sharp, and an app sets their look and never copies their code.

### API

```diff
+- One view for each component shadcn lists, under shadcn's name: `Button`, `Dialog`, `Input`, `DropdownMenu` and the rest.
```

### Depends on

- Sharp.Text.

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
 - PHP's functions, each answering as it does on PHP's engine: `string`, `number`, `math`, `bcmath`, `pcre`, `filter`, `format`, `pack`, `base64`, `hash`, `url`, `clock`, `file`, `network` and `random`.
 - The values compiled code and these functions pass each other: `value` holds a `string`, a `List` and a closure, each one pointer to a counted object.
 - The functions compiled code calls: `console` writes a line to standard output, and `throw` ends the program with an exception.
+- The same library for `wasm32-unknown-unknown`, without files, network and processes. The link keeps only the functions the page calls.
```

### Depends on

- What it uses today.

## Related work

Decisions:

- `106-the-browser-runs-webassembly.md`: WebAssembly, and a framework of PHP#'s own.
- `049-events.md`: `emit` and `on`, which live answers reuse.

Designs:

- `php-leaves-the-compiler/design.md`: the native build this starts from.

## Overlaps

- `Sharp.Net.Form` reads a posted form, and a view's form builds the same type in the browser. Both read it through the type's `parse`, so its rules stand once.

## Plan

1. The compiler writes `app.wasm` from a view with fields, `@onclick`, `@bind`, `@key` and `@await`.
2. `[Remote]`, `[Query]`, `[Command]`, `Routes.remote`, and moving between pages.
3. Forms, fresh data after a command, and live answers.
4. Saves in the open page, `TestBrowser`, and errors in the log.
5. Tailwind, then the 65 components.

The release turns it on once all five hold.

## Verification

- **The compiler:** the spec's view examples run in a headless Chrome, Firefox and Safari, and each prints what the native build prints.
- **Speed:** `browser.php`, new beside `benchmark/speed.php`, times the order desk and the public benchmark beside Svelte.

## Done when

- The order desk of `prototype/app.md` builds and its test passes, by `sharp test`.
- `browser.php` exits 0, which it does only at Svelte's numbers or better: a download under 30 KB compressed, a dialog open in 1.1 ms, a key in a search over 100,000 orders in 6 ms, and 1.18 on the public benchmark.

## Revisions

- 1: the first.
