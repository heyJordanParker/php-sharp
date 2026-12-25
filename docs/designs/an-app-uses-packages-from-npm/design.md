# A PHP# developer uses a package from npm, whether it draws something or only holds functions

## Request

The language owner, 12-24:

> Using arbitrary JS/TS packages

- A line in `sharp.toml` and an `import`. `prototype/app.md` uses three packages in one app.

> like how would I use react if I were to import it? how would I make components?

- A React component is a tag. The developer's own components are PHP# views.

> I also want to be able to write in Svelte and React and use shadcn in php#

- A folder of their own React, Svelte or Vue files is a dependency too, and shadcn's command works in it.

> Also how would non-element packages work? Zod? a helper library? we want broad support
> (might not be perfect)

- A function is called, and an object with methods is an object. Where PHP# can't write a type, the developer names the one they expect.

> I'm not sold on running everything server rendered. Or having zero support for actual javascript packages

- Every package runs as its author wrote it.

> and is there a smart way we can apply our checks & correctness to a javascript thing?

- The build checks what goes in against the TypeScript types, PHP# checks what comes out, and the page talks only to listed servers.

> why the fuck WOULDN'T they? we'd implement a second package system??

- npm is one more registry.

> No SSR for them then.

- React, Svelte and Vue components are drawn in the browser only. Bun runs on the server only for a package that server code calls.

> does this mean "bespoke react, svelte, and vue logic"? I definitely don't want us to be creating custom adapters & shit per framework.

- PHP# names no framework. The package that draws React's components is Astro's, `@astrojs/react`, and it is a dependency like any other.

## Related requests

- **12-18:** "the point of this is FLEXIBILITY. I import the BEST package available no matter the language." and "no fucking wrappers should be required OBVIOUSLY". A finished component needs no file of the developer's own.
- **12-19:** "if a dependency is SUPPORTED, it's just a depedency". An npm package is a line of `[dependencies]`.
- **12-12:** "we should support frontend frameworks". Components of any framework Astro has an integration for, and custom elements, are tags.
- **12-12:** "we do NOT want to cover ANY typescript logic ourselves". PHP# reads TypeScript's types and compiles no TypeScript.

## Problem

A page needs a date picker, a map or a card field, and the good one is a JavaScript package. A PHP# view can't import it. The developer writes the glue by hand, and nothing checks it.

## Why

The developer takes the best package there is, and a wrong attribute stops the build and not a customer.

## Goal

"php# compiles to WebAssembly & supports react packages"

## Current state

A view can load a script from `public/`, and PHP# knows nothing about it.

## Solution

`sharp.toml` lists an npm package as it lists a crate. `sharp restore` installs it and reads its TypeScript types into PHP# declarations. A component is used as a tag, and everything else is called. The framework's own part, which draws the component, is an Astro integration from npm. In the browser a package runs in the page. When server code calls a package, it runs in Bun beside the app.

## User's perspective

- **They can** use a React, Svelte or Vue component, or any functions from npm, with the build checking each use.
- **They no longer** write glue, or a type for a package.
- **Stays:** an app that lists no npm package builds and ships as before.
- **They give up** a component in the first HTML: its place is empty until its JavaScript has loaded. Once the app lists an npm package, its pages load pictures, fonts and scripts only from servers in `sharp.toml`. What only a framework's own code can do stands in a component of the developer's own folder: a hook, two components that share data as Stripe's `<Elements>` and `<CardElement>` do, and a function that draws, as a table's `cell`. On the server, a package that keeps data between requests keeps it for each core apart, as in Node.

## UX

The case from the Problem, on `prototype/app.md`:

1. The developer runs `sharp add package react-day-picker --npm`. It prints "Installed react-day-picker 9, and @astrojs/react, which draws it." and names the stylesheet to import in `app/Web.css`. The first npm package also prints "Pages now load only from this app and from [browser] servers."
2. They write `<DayPicker mode="single" onSelect=@this.pick />`. A typo in an attribute is a compile error with the name that fits.
3. They save, and the calendar stands in the open page, with its look.
4. A click on a day calls `pick` with a `Date`, the day that was clicked in every time zone.
5. In a handler, `DateFns.addBusinessDays(paid, 5)` gives the same day as in the page.
6. A map stays empty on its first try, and `sharp run` prints "mapbox-gl was refused api.mapbox.com. Add it to [browser] servers in sharp.toml." They add it, and the map draws.

UX.md: none, because the Module's User meets text and code only.

## Architecture

```text
BEFORE  view -> <script> in public/ -> JavaScript nobody checks

AFTER   sharp.toml -> Bun installs -> TypeScript reads the types -> declarations -> checker
                          |
                          +-> Vite, with the plugins each integration brings
                          |      -> one file per framework and page, called from app.wasm
                          +-> packs for the server  -> only when server code calls it:
                                 Bun beside the app, over a pipe, one per processor core
```

- **It is the importer of `packages-in-other-languages`,** with a reader for TypeScript and two places a package runs.
- **Where the calling code runs decides where the package runs.** A view's code calls it in the page. A handler, a job or a service calls it on the server. A part of a view that shows a package's answer is drawn in the browser too, so the first HTML never needs Bun.
- **Tags copy Astro, and use its integrations as they are.** An integration gives its Vite plugins and a client file through Astro's documented Renderer API. PHP# calls that file to draw and to update a component, and sends its element `astro:unmount` to remove it. `prototype/tags/host.js` is that call, whole.
- **A component finds its integration by a peer.** Both `react-day-picker` and `@astrojs/react` name `react` in `peerDependencies`.
- **Astro's docs leave out the update.** Each of the four integrations does it, and the test under `## Verification` holds it.
- **Each framework is packed by itself,** so the plugins of two that both use `.tsx` never meet.
- **The server runs one package program for each processor core,** as Node's `cluster` runs an app. A request's first call takes an idle one, and another starts when none is.
- **They stand outside the app** because packages expect all of Node, and a crash then doesn't end the app.

- **Time:** a call takes up to 1.5 µs in the page and 75 µs on the server. A React component adds 58 KB to its page, and a Bun program takes 39 MB of memory. `prototype/measured.md` has each number.

The five questions:

1. Swift's importer is the Precedent for declarations and calls, and Astro for tags.
2. Each Module's Precedent holds.
3. The facts are a package's version, types and peers, all held by the package.
4. Today's Architecture supports it once the browser runs PHP#.
5. A package has one line and one import, wherever it runs.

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
+- A PHP# developer can use a JavaScript or TypeScript package from npm. (not built)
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
 - Packages in other languages: Swift's importer.
+- Components of a JavaScript framework in a page: Astro, and its integrations from npm.
```

### API

```diff
 - The commands `sharp --help` lists.
 - sharp.toml, the project's settings.
 - .sharp/, the compiled project the runtime reads.
+- `name = { npm = "^9" }` in `[dependencies]`.
+- `"@astrojs/react" = { npm = "^7" }` draws every component whose package has `react` as a peer. `sharp add package` writes it with the first such component. A tag that no listed integration draws is a compile error that names the package to add.
+- `charts = { path = "frontend" }` takes a folder with a `package.json`, for components the developer writes in one framework. Each export is a tag or a function, as from npm. shadcn's command runs in that folder and its files work there. A save in it shows in the open page.
+- `sharp add package <name> --npm`
+- Every other package command and setting takes an npm package as it takes any other, the hold on new releases and the check for vulnerabilities too.
+- `import ReactDayPicker.DayPicker;` names an export. `react-day-picker` is `ReactDayPicker`, and `@stripe/react-stripe-js` is `Stripe.ReactStripeJs`. A default export is `default`.
```

```diff title="docs/spec.md, what crosses between PHP# and a package"
+- Text, `bool`, a list and an object with only data: `string`, `bool`, `List` and the app's own struct, checked field by field.
+- `number`: `float`, or `int` where the code declares one. 12.5 for an `int` throws.
+- `Date`: the code names `Date` for a day or `Instant` for a moment, and a use that names neither is a compile error. A day crosses as its midnight where the package runs, and comes back by its year, month and day. So a day stays that day in every time zone. The server's program runs in UTC.
+- `null` and `undefined`: `null`.
+- A set of fixed texts, as `"single" | "multiple"`: each is checked at build.
+- An object with methods: an object to call. A call that returns one doesn't wait: it goes with the next call that returns data. So rules built in five calls and used once cross once.
+- On the server a request stays in one package program, and has it alone until it awaits, as in Node. So `locale("bg")` holds for the date that the next line formats.
+- Each program first makes the app's startup calls, as `dayjs.extend(utc)`, and holds the objects the app keeps in its module.
+- After a program crashed or was restarted, a call on an object a request made there throws a `PackageException` that says so. The app's startup objects are in the new one.
+- A call that never returns ends with the caller's `Clock.timeout`, and its program is restarted then, or after 30 seconds. The others go on answering.
+- A call that takes an object of another program throws a `PackageException` that says to make that one when the app starts.
+- An element of the page, as a map or a chart draws in: the element that `@attach` gives a view, `(Element place) => MapboxGl.Map(["container": place])`.
+- A function: a function value, in both directions. A promise: an `await`.
+- An error it throws: a `PackageException` with the package's name and message.
+- A type PHP# can't write, or no types at all: the call names the type it expects, as `rules.parse<Signup>(form)`.
+- A component's attributes are its props, under the package's own names. TypeScript names them through the framework's JSX types, or its `ComponentProps` type where it has no JSX.
+- Content between the tags is `children`. Content for another prop that is drawn stands there too, marked `slot="footer"`, as in Astro. It is HTML, so a component that reacts, or a handler, inside it is a compile error.
+- A tag is drawn in the browser only. The first HTML holds an empty place for it, or what stands in its `slot="fallback"`, as in Astro.
+- A tag that throws in the browser is replaced by nothing. The error reaches the app's `Logger`, and the rest of the page stays.
+- A stylesheet is an `@import` in `app/Web.css`. One that a package imports itself comes with it.
+- What a package needs and its place lacks, as a file in the browser, fails there with the package's own error.
+- A page in the browser may call an npm package, because it runs in that page. A package in another language there is a compile error.
+- No install script of a package runs, which is Bun's default.
+- `[browser] servers = ["images.shop.com", "api.stripe.com"]` lists every other server that the app's pages load or send anything from or to: pictures, fonts, scripts, frames and requests. It applies once the app lists an npm package, through the page's Content-Security-Policy. An address in a view or in `app/Web.css` that it lacks is a compile error. One that only shows while the page runs is blocked, and `sharp run` and the app's log name the server and the package or view.
```

### Depends on

- What it uses today, Bun and Vite. `sharp restore` downloads them for a project with an npm package, to install and pack it. A published app holds it only when its server code calls a package.

## Related work

Decisions:

- `106-the-browser-runs-webassembly.md`: packages from npm are used as they are, with broad support first.

Designs:

- `packages-in-other-languages/design.md`: the importer this extends.
- `a-page-runs-php-sharp-in-the-browser/design.md`: views in the browser, which this needs first. Its list of what a page may use gains npm packages.

## Overlaps

- npm is one more registry of PHP#'s one package system. Bun's own lock is kept inside `sharp.lock`, as Cargo's is.

## Plan

1. The npm line, the install, and the TypeScript reader.
2. Calls in the browser, then tags.
3. Calls on the server. One release then turns on all three.

## Verification

- **The reader:** import the 15 packages the discussion counted, and each export is imported or named with its reason.
- **Tags:** `prototype/tags/` drew, updated and removed components of React, Svelte, Vue and Solid in a headless Chrome, and each called back. The build's test does the same from PHP#, and a day crosses in six time zones for 800 days.
- **Server:** 64 clients each set a language and format a date at once, and each gets its own, also while one program is ended and another never returns.

## Done when

- The app of `prototype/app.md` builds and passes its tests by `sharp test`.
- The two mistakes there stop the build with those messages.
- A Solid component works in that app once `@astrojs/solid-js` is listed, and `grep -riE "svelte|solid-js|vue" sharp/mago/crates sharp/runtime` finds only tests.
- At least 501 of the 670 functions of the 15 packages need no type named, by `sharp list package`.
- An app without an npm package builds to the same bytes as before.
- An app that only shows components starts no Bun process, by the list of its processes under load, and its published files hold no Bun.

## Revisions

- 9: Astro's own integrations draw the components. Refused in 8: an adapter in PHP# for each framework.
- 1 to 8: Bun's weight, days, one list of servers, and components drawn in the browser only.
