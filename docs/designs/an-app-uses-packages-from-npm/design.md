# A page of a PHP# app uses a package from npm

## Request

The language owner, 12-24:

> Using arbitrary JS/TS packages
>
> like how would I use react if I were to import it? how would I make components?
>
> I also want to be able to write in Svelte and React and use shadcn in php#

- A line in `sharp.toml` and an `import`. A React component is a tag. A folder of the developer's own React, Svelte or Vue files is a dependency too.

> Also how would non-element packages work? Zod? a helper library? we want broad support
> (might not be perfect)

- A page calls their functions and holds their objects.

> The point is I dind't expect to RUN a bun process.
>
> No SSR for them then.
>
> And didn't we explicitly talk about NOT having server side javascript?

- No JavaScript runs on the server. Server code that calls an npm package doesn't build.

> npm is added as the last parameter (before the package for some reason) is incoherent.

- The registry is part of the package's name: `sharp package add npm:react-day-picker`. The order of all commands is a design of its own, `every-command-names-its-thing-first`.

> wait why do we have TWO precedented systems. How does Astro make the calls?

- One: Astro. It imports a function from the package and calls it, as here.

> and is there a smart way we can apply our checks & correctness to a javascript thing?

- The build checks what goes in against the TypeScript types, and PHP# checks what comes out.

> why the fuck WOULDN'T they? we'd implement a second package system??

- npm is one more registry.

> does this mean "bespoke react, svelte, and vue logic"? I definitely don't want us to be creating custom adapters & shit per framework.

- PHP# names no framework. Astro's `@astrojs/react` draws React's components, as a dependency.

> what do we make implicit & what do we make explicit?
>
> the goal is to make the CORRECT way to do shit the ONLY way in php# & reduce agentic mistakes.

- `usage.md` has both, line by line.

> hmm, shift left & cover the high level too; also I want a high quality state diagram;

- A package that can't run in a page is refused when it is added, and the build finds the rest. `### A package's states` draws it.

> and if our core plan is to use web assembly, what do those packages use?

- JavaScript, as `### WebAssembly and JavaScript` says.

## Related requests

- **12-24:** "Those literally function in separate places & have completely different package machinery." The browser takes packages from npm. The server takes C, C++ and Rust, by `packages-in-other-languages`.
- **12-18:** "no fucking wrappers should be required OBVIOUSLY". No component from npm needs a file of the developer's own, also one that works only inside another.
- **12-12:** "we do NOT want to cover ANY typescript logic ourselves". PHP# compiles none.

## Problem

A page needs a date picker, a map or a card field, and the good one is a JavaScript package. A PHP# view can't import it. The developer writes unchecked glue by hand.

### Cause

PHP#'s import reads C, C++ and Rust, which run in the app's own program. Nobody decided how a page takes a package, because a page ran no code of PHP# yet.

## Why

The developer takes the best package there is, and a wrong attribute stops the build and not a customer.

## Goal

"php# compiles to WebAssembly & supports react packages"

## Current state

A view can load scripts.

## Solution

`sharp.toml` lists an npm package as it lists a crate. `sharp restore` installs it and reads its TypeScript types into PHP# declarations. In a page, a component is a tag, tags nest as in the package's own docs, and everything else is called. It runs in the visitor's browser and nowhere else.

## User's perspective

- **They can** use a React, Svelte or Vue component, or any functions from npm, in a page, with the build checking each use.
- **They no longer** write glue or types.
- **Stays:** an app without an npm package.
- **They give up** what a package draws or works out in the first HTML: its place is empty until its JavaScript has loaded.
- **They have no** npm on the server. A job that reads a partner's file checks it with PHP#'s own types.

## UX

The case from the Problem, on `app.md`:

1. The developer runs `sharp package add npm:react-day-picker`. It prints "Installed react-day-picker 9, and @astrojs/react, which draws it." and names the stylesheet to import in `app/Web.css`.
2. They write `<DayPicker mode="single" onSelect=@this.pick />`. A typo is a compile error.
3. They save, and the calendar stands in the open page. A click on a day calls `pick` with that `Date`, in every time zone.
4. They add Stripe's card field. Its script loads from Stripe and calls Stripe's servers, and the first payment works, with nothing to set.

UX.md: none.

## Architecture

A PHP# app is one program in two halves. Only the half in the browser calls JavaScript.

```text
the visitor's browser                       the server
  app.wasm, the app's pages                   the app, one native program
    <-> its npm packages, as JavaScript         no JavaScript, no Bun, no Node
          (one page, direct calls)              C, C++ and Rust packages, inside the program
              app.wasm <-- HTTP, through the app's routes --> the app
```

### A package's states

```mermaid
stateDiagram-v2
  [*] --> Listed: sharp package add
  [*] --> Refused: it needs Node, so no page can run it
  Listed --> Known: sharp restore reads its types
  Known --> Broken: sharp build finds a wrong name, value, type or place
  Broken --> Known: the code is fixed
  Known --> Built: sharp build finds none
  Built --> Failed: sharp test meets a wrong answer
  Failed --> Known: the code is fixed
  Built --> Tested: sharp test passes
  Tested --> Running: sharp publish
  Running --> Listed: sharp package update
  state Running {
    [*] --> Empty: a page that uses it opens
    Empty --> Ready: its JavaScript has loaded
    Ready --> Gone: a tag threw, and the page stays
  }
```

### WebAssembly and JavaScript

The app's own pages are WebAssembly. A package stays the JavaScript its author published, and the browser's own engine runs it beside `app.wasm`, in the same page. Compiling it to WebAssembly would put a second JavaScript engine into the page.

### From `sharp.toml` to the page

[how-it-is-built.md](how-it-is-built.md) has each part. On the machine that builds the app, Bun installs and Vite packs, with Astro's integrations as they are. `prototype/measured.md` has its cost.

The five questions:

1. Astro, for the whole of it: import a package in a page, call its functions, use its components as tags.
2. Yes.
3. A package holds its version, types and peers itself.
4. Yes, once the browser runs PHP#.
5. Yes: one line and one import.

Decision, new:

```diff title="docs/decisions/117-no-javascript-runs-on-the-server.md"
+# 117. No JavaScript runs on the server
+
+A PHP# app is one native program. A package from npm runs in the visitor's browser, and server code that calls one doesn't build. The server takes packages in C, C++ and Rust, which run inside that program.
+
+Rejected: Bun beside the app for packages that server code calls, because it is a second program to run, watch and restart.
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
+- A PHP# developer can use a JavaScript or TypeScript package from npm in a page. (not built)
+- A PHP# developer can show a React, Svelte or Vue component from npm in a page. (not built)
+- A PHP# developer can show a component of their own React, Svelte or Vue folder in a page. (not built)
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

```diff
 - Packages in other languages: Swift's importer.
+- Packages from npm in a page: Astro. A page imports one, calls its functions, and uses its components as tags, which `@astrojs/react` and its kind draw. A package draws only in the browser, as with Astro's `client:only`.
+  - Deviation: nested tags of one framework share their data <- Stripe's card field works as in Stripe's docs.
+  - Deviation: the build checks each use against the package's types <- a wrong attribute stops the build.
```

### API

```diff
 - The commands `sharp --help` lists.
 - sharp.toml, the project's settings.
 - .sharp/, the compiled project the runtime reads.
+- `name = { npm = "^9" }` in `[dependencies]`.
+- `"@astrojs/react" = { npm = "^7" }` draws every component whose package has `react` as a peer. `sharp package add` writes it with the first such component. A tag that no listed integration draws is a compile error that names the package to add.
+- `charts = { path = "frontend" }` takes a folder with a `package.json`, for components the developer writes in one framework. Each export is a tag or a function, as from npm. shadcn's command runs in that folder and its files work there. A save in it shows in the open page.
+- `sharp package add npm:<name>`, and `npm:<name>@<version>`.
+- Every other package command and setting takes an npm package as it takes any other, the hold on new releases and the check for vulnerabilities too.
+- `import ReactDayPicker.DayPicker;` names an export. `react-day-picker` is `ReactDayPicker`, and `@stripe/react-stripe-js` is `Stripe.ReactStripeJs`. A default export is `default`.
```

```diff title="docs/spec.md, what crosses between PHP# and a package"
+- Text, `bool`, a list and an object with only data: `string`, `bool`, `List` and the app's own struct, checked field by field.
+- `number`: `float`, or `int` where the code declares one. 12.5 for an `int` throws.
+- `Date`: the code names `Date` for a day or `Instant` for a moment, and a use that names neither is a compile error. A day crosses as its midnight there, and comes back by its year, month and day. So a day stays that day in every time zone.
+- `null` and `undefined`: `null`.
+- A set of fixed texts, as `"single" | "multiple"`: each is checked at build.
+- An object with methods: an object to call. A call that returns one doesn't wait: it goes with the next call that returns data.
+- An element of the page, as a map or a chart draws in: the element that `@attach` gives a view, `(Element place) => MapboxGl.Map(["container": place])`.
+- A function: a function value, in both directions. A promise: an `await`.
+- An error it throws: a `PackageException` with the package's name and message.
+- A type PHP# can't write, or no types at all: the call names the type it expects, as `rules.parse<Signup>(form)`.
+- A component's attributes are its props, under the package's own names. TypeScript names them through the framework's JSX types, or its `ComponentProps` type where it has no JSX.
+- Content between the tags is `children`: components of the same package or framework, PHP#'s own markup and components with their handlers, or both. Content for another prop that is drawn stands there too, marked `slot="footer"`, as in Astro.
+- Tags of a framework that reads no JSX hold PHP#'s markup, and not each other. `app.md` has the compile error that says so.
+- A function that draws, as a table's `cell` or a chart's `label`, is a lambda that gives a view: `cell=@((Row row) => new PriceCell(row: row))`. A component that takes such a function as its content takes the lambda between its tags.
+- A React hook is React's own code, so a component that calls one is written in React, in the developer's own folder. So are Svelte components that share data, because Svelte reads no JSX.
+- A tag is drawn in the browser only. The first HTML holds an empty place for it, or what stands in its `slot="fallback"`, as in Astro.
+- A tag that throws in the browser is replaced by nothing. The error reaches the app's `Logger`, and the rest of the page stays.
+- A stylesheet is an `@import` in `app/Web.css`. One that a package imports itself comes with it.
+- **A package runs in the browser only.** Server code that calls one, or calls a method that does, is a compile error that names the call. What stands in a page's markup and needs one is left out of the first HTML, and stands there once the package has loaded.
+- `sharp package add` and `sharp restore` pack a package for the browser, and run none of its code. One that needs a part of Node is refused there, by the name of that part.
+- **A test reaches no real server through a package.** A page that a test opens fails it at the first server the test doesn't answer, and the message names the package and the server.
+- A `<script>` that a developer pastes into the `<head>`, such as a chat widget's or an analytics tag, works as before.
+- A script or a style in a view from a server that hands out npm's packages is a compile error, because its address is a package: unpkg.com, cdn.jsdelivr.net/npm, esm.sh, esm.run and cdn.skypack.dev. The error names the package and the command that adds it. Any other address loads as written, as Stripe's own script does.
+- No code of a package runs on the developer's machine before the app or a test calls it. Its install scripts don't either, which is Bun's default.
```

### Depends on

- What it uses today, Bun and Vite. `sharp restore` downloads them for a project with an npm package, to install and pack it. A published app holds neither.

## Related work

Decisions:

- `106-the-browser-runs-webassembly.md`: packages from npm are used as they are, with broad support first.

Designs:

- `packages-in-other-languages/design.md`: the server's packages, and the declarations this writes for npm's types.
- `every-command-names-its-thing-first/design.md`: `sharp package add`.
- `a-page-runs-php-sharp-in-the-browser/design.md`: views in the browser, which this needs first. Its list of what a page may use gains npm packages.

## Overlaps

- npm is one more registry of PHP#'s one package system. Bun's own lock is kept inside `sharp.lock`, as Cargo's is.

## Verification

- **Tags:** the build's test draws, updates and removes components of React, Svelte, Vue and Solid in a headless Chrome, nested ones that share data too, as `prototype/tags/` did.

## Done when

- The app of `app.md` builds and passes its tests by `sharp test`.
- Each mistake of `usage.md` gives its message, at the time it says.
- `sharp run` of `app.md` takes a payment with Stripe's test card, also with the card that asks the buyer to confirm, and `sharp.toml` names no server.
- A Solid component works in that app once `@astrojs/solid-js` is listed, and `grep -riE "react|svelte|solid-js|vue" sharp/mago/crates sharp/runtime` finds only tests.
- A job that calls date-fns, and a job that calls a method that does, each stop the build. `sharp package add npm:pg` is refused, and names the part of Node.
- The 15 packages the discussion counted are imported whole, and at least 501 of their 670 functions need no type named, by `sharp package list`.
- An app without an npm package builds to the same bytes as before.
- `sharp publish` of `app.md` holds no Bun, no Node and no JavaScript outside the pages' files.

## Revisions

- 18: no JavaScript on the server, one Precedent, and the registry inside the package's name.
- 17: a package from a CDN is refused by its address.
