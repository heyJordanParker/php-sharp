# A PHP# developer uses a package from npm, whether it draws something or only holds functions

## Request

The language owner, 12-24:

> Using arbitrary JS/TS packages

- An entry in `sharp.toml` and an `import` are all it takes. `prototype/app.md` uses three packages in one app.

> like how would I use react if I were to import it? how would I make components?

- A React component is a tag in a view. The developer's own components are PHP# views.

> Also how would non-element packages work? Zod? a helper library? we want broad support
> (might not be perfect)

- A function is called, and an object with methods is an object. Where PHP# can't write a type, the developer names the one they expect.

> I'm not sold on running everything server rendered. Or having zero support for actual javascript packages

- Every package keeps working as its author wrote it. None is rebuilt.

> and is there a smart way we can apply our checks & correctness to a javascript thing?

- The build checks what goes in against the package's TypeScript types. PHP# checks each value that comes out while the app runs.

> Okay so Bun isn't particularly useful. And imports work. The big picture makes sense.

- Bun packs the packages and runs them on the server, as the discussion says. PHP#'s own code never touches it.

## Related requests

- **12-18:** "the point of this is FLEXIBILITY. I import the BEST package available no matter the language." and "no fucking wrappers should be required OBVIOUSLY". No file is written for a package.
- **12-19:** "if a dependency is SUPPORTED, it's just a depedency". An npm package is a line of `[dependencies]`, beside a crate and a C library.
- **12-12:** "Im saying that we should support frontend code & we should support frontend frameworks". React, Svelte and Vue components, and custom elements, are tags.
- **12-12:** "we do NOT want to cover ANY typescript logic ourselves". PHP# reads TypeScript's types and compiles no TypeScript.
- **12-05:** "we most certainly want to cache 3rd party shit so we don't recompile". A package's types are read once per version.
- **12-19:** "I want the minimum surface area so those 3rd party plugins can work". No syntax is added.
- **12-23**, on C: "This needs to work, not stop all mistakes." Nothing inside a package is checked.
- **12-24:** "we will wait for the native build for sure".

## Problem

A page needs a date picker, a map or a card field, and the good one is a JavaScript package. A PHP# view can't import it. The developer writes the glue in JavaScript by hand, and nothing checks it. PHP#'s own framework replaces no such package, so every app meets this once it needs one.

## Why

The developer takes the best package there is, and a wrong attribute stops the build and not a customer.

## Goal

"php# compiles to WebAssembly & supports react packages"

## Current state

A view can load a script from `public/`, and PHP# knows nothing about it.

## Solution

`sharp.toml` lists an npm package as it lists a crate. `sharp restore` installs it and reads its TypeScript types into PHP# declarations. A component is used as a tag, and everything else is called. In the browser a package runs in the page, and on the server it runs in a second program beside the app.

## User's perspective

- **They can** use a React, Svelte or Vue component, or any functions from npm, with the build checking each use.
- **They no longer** write glue, or a type for a package.
- **Stays:** an app that lists no npm package builds and ships as before.
- **They give up** on what a package needs and its place lacks. One that opens files fails in the browser, and one that draws fails on the server.

## UX

The case from the Problem, on `prototype/app.md`:

1. The developer runs `sharp add package react-day-picker --npm`. It prints "Installed react-day-picker 9 and 3 packages it needs."
2. They write `<DayPicker mode="single" onSelect=@this.pick />`. A typo in an attribute is a compile error with the name that fits.
3. They save, and the calendar stands in the open page.
4. A click on a day calls `pick` with an `Instant`.
5. In a handler, `DateFns.addBusinessDays(paid, 5)` gives the same day as in the page.

He saw the tag, the calls and the table under `### API` in the discussion, and wrote "imports work". The Proposal shows them again with the app whole.

UX.md: none, because the Module's User meets text and code only.

## Architecture

```text
BEFORE  view -> <script> in public/ -> JavaScript nobody checks

AFTER   sharp.toml -> Bun installs -> TypeScript reads the types -> declarations -> checker
                          |
                          +-> packs for the browser -> one file per page that needs it
                          |      called from app.wasm, in the same page
                          +-> packs for the server  -> npm, a program beside the app
                                 called over a pipe, one per processor core
```

- **It is the importer of `packages-in-other-languages` with a fourth reader.** The mapping, the declarations and the list of what stays out are its own. npm adds the TypeScript reader and the two places a package runs.
- **Where the calling code runs decides where the package runs.** A view's code calls it in the page. A handler, a job, a `[Query]` or a `[Command]` calls it on the server.
- **An object with methods stays in JavaScript,** and PHP# holds a number that names it. It is let go with the PHP# object.
- **Tags of one framework inside each other are one tree,** so two packages that share data find each other. PHP# content inside a tag gets an element of its own, which React keeps and PHP# draws into. Both hold in a test page with `react-day-picker`: after a pick, a second component read the new day, and the PHP# button inside kept its element and its click.
- **The first page a visitor opens** has an empty place where such a tag stands, until its package has loaded.
- **A tag that throws** is replaced by nothing, the error goes to the app's `Logger`, and the rest of the page lives on.
- **A package reaches only the addresses its line lists,** as `connect = ["https://api.mapbox.com"]`. The build writes them into the page's Content-Security-Policy, and the browser refuses the rest. A bad package then can't send customers' data away.
- **No install script of a package runs,** which is Bun's default.

Time and load, on a Mac under a load of 77:

- A call from WebAssembly takes 5 ns with numbers, 0.4 µs with a text of 20 letters, and 1.5 µs with an object of two fields.
- A call from a server program into Zod took 79 µs in the middle, and 1 of 100 took over 2 ms. So a server loop over many rows belongs in PHP#.
- A page downloads React, 58 KB, only when it shows a React tag. An app that calls a package on the server ships about 89 MB more, Bun's program.

The five questions:

1. One Precedent, Swift's importer, which `packages-in-other-languages` copies too.
2. Each Module's Precedent holds.
3. The facts are the package's version and its types, each held by the package.
4. Today's Architecture supports it once the browser runs PHP#.
5. A package has one line and one import, wherever it runs.

Decisions: none new. `106-the-browser-runs-webassembly.md` already says that packages are used as they are.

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
+- A PHP# developer can limit which addresses an npm package may reach. (not built)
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
```

### API

```diff
 - The commands `sharp --help` lists.
 - sharp.toml, the project's settings.
 - .sharp/, the compiled project the runtime reads.
+- `name = { npm = "^9" }` in `[dependencies]`, with `connect` for the addresses it may reach.
+- `{ path = "packages/charts" }` takes a folder with a `package.json`, as React a developer wrote.
+- `sharp add package <name> --npm`
+- `import ReactDayPicker.DayPicker;` names an export. `react-day-picker` is `ReactDayPicker`, and `@stripe/react-stripe-js` is `Stripe.ReactStripeJs`. A default export is `default`.
```

```diff title="docs/spec.md, what crosses between PHP# and a package"
+- Text, `bool`, a list and an object with only data: `string`, `bool`, `List` and the app's own struct, checked field by field.
+- `number`: `float`, or `int` where the code declares one. 12.5 for an `int` throws.
+- `Date`: `Instant`. `null` and `undefined`: `null`.
+- A set of fixed texts, as `"single" | "multiple"`: each is checked at build.
+- An object with methods: an object to call.
+- A function: a function value, in both directions. A promise: an `await`.
+- An error it throws: a `PackageException` with the package's name and message.
+- A type PHP# can't write, or no types at all: the call names the type it expects, as `rules.parse<Signup>(form)`.
+- A component's attributes are its props, under the package's own names.
```

### Depends on

- What it uses today, and Bun, which `sharp restore` downloads once a project lists an npm package.

## Related work

Decisions:

- `106-the-browser-runs-webassembly.md`: packages from npm are used as they are, with broad support first.

Designs:

- `packages-in-other-languages/design.md`: the importer this extends.
- `a-page-runs-php-sharp-in-the-browser/design.md`: views in the browser, which this needs first.

## Overlaps

- `sharp.lock` holds each package's version. Bun's own lock is kept inside it, as Cargo's is.

## Plan

1. The npm line, the install, and the TypeScript reader.
2. Calls in the browser, then tags for React, Svelte, Vue and custom elements.
3. Calls on the server.

The release turns it on once all three hold.

## Verification

- **The reader:** import the 15 packages the discussion counted, and each export is imported or named with its reason.
- **Tags:** the test page of `## Architecture` runs in a headless Chrome.
- **Server:** 64 clients call Zod at once, and each gets its own answer.

## Done when

- The app of `prototype/app.md` builds and passes its tests by `sharp test`.
- The two mistakes shown there stop the build with those messages.
- At least 501 of the 670 functions of the 15 packages need no type named, by `sharp list package`.
- An app without an npm package builds to the same bytes as before.

## Revisions

- 1: the first.
