# What crosses between PHP# and a package from npm

These lines go into `docs/spec.md` whole.

- Text, `bool`, a list and an object with only data: `string`, `bool`, `List` and the app's own struct, checked field by field.
- `number`: `float`, or `int` where the code declares one. 12.5 for an `int` throws.
- `Date`: the code names `Date` for a day or `Instant` for a moment, and a use that names neither is a compile error. A day crosses as its midnight there, and comes back by its year, month and day. So a day stays that day in every time zone.
- `null` and `undefined`: `null`.
- A set of fixed texts, as `"single" | "multiple"`: each is checked at build.
- An object with methods: an object to call. A call that returns one doesn't wait: it goes with the next call that returns data.
- An element of the page, as a map or a chart draws in: the element that `@attach` gives a view, `(Element place) => MapboxGl.Map(["container": place])`.
- A function: a function value, in both directions. A promise: an `await`.
- An error it throws: a `PackageException` with the package's name and message.
- A type PHP# can't write, or no types at all: the call names the type it expects, as `rules.parse<Signup>(form)`.
- A component's attributes are its props, under the package's own names. TypeScript names them through the framework's JSX types, or its `ComponentProps` type where it has no JSX.
- Content between the tags is `children`: components of the same package or framework, PHP#'s own markup and components with their handlers, or both. Content for another prop that is drawn stands there too, marked `slot="footer"`.
- Tags of a framework that reads no JSX hold PHP#'s markup, and not each other. `app.md` has the compile error that says so.
- A function that draws, as a table's `cell` or a chart's `label`, is a lambda that gives a view: `cell=@((Row row) => new PriceCell(row: row))`. A component that takes such a function as its content takes the lambda between its tags.
- A React hook is React's own code, so a component that calls one is written in React, in the developer's own folder. So are Svelte components that share data, because Svelte reads no JSX.
- A tag is drawn in the browser only. The first HTML holds an empty place for it, or what stands in its `slot="fallback"`.
- A tag that throws in the browser is replaced by nothing. The error reaches the app's `Logger`, and the rest of the page stays.
- A stylesheet is an `@import` in `app/Web.css`. One that a package imports itself comes with it.
- **A package runs in the browser only.** Server code that calls one, or calls a method that does, is a compile error that names the call. What stands in a page's markup and needs one is left out of the first HTML, and stands there once the package has loaded.
- **A page that shows a tag of a package, or calls one, runs in the browser,** as one with `@onclick` does. Without `@rendermode InteractiveWebAssembly` as its first line it is a compile error, which names the place and the line to write. A component on the page counts too.
- **A test that calls a package, or a method that does, runs in the headless Chrome of `sharp test`.** The build compiles its class to WebAssembly, and the tests of one class run in one page, one after another. Such a test may use what a page may use, so one that also reads the database is a compile error. Copied from Vitest's browser tests, which a new SvelteKit project has.
- `sharp package add` and `sharp restore` pack a package for the browser, and run none of its code. One that needs a part of Node is refused there, by the name of that part.
- **A test reaches no real server through a package.** A page that a test opens fails it at the first server the test doesn't answer, and the message names the package and the server.
- A `<script>` that a developer pastes into the `<head>`, such as a chat widget's or an analytics tag, works as before.
- A script or a style in a view from a server that hands out npm's packages is a compile error, because its address is a package: unpkg.com, cdn.jsdelivr.net/npm, esm.sh, esm.run and cdn.skypack.dev. The error names the package and the command that adds it. Any other address loads as written, as Stripe's own script does.
- No code of a package runs on the developer's machine before the app or a test calls it. Its install scripts don't either, which is Bun's default.
- A tag that no listed integration draws is a compile error that names the package to add. An integration draws each component whose package names its framework as a peer.
- A folder of the developer's own components holds a `package.json`. Each export is a tag or a function, as from npm. A save in it shows in the open page.
