# From `sharp.toml` to the page

```text
BEFORE  view -> <script> in public/ -> JavaScript nobody checks

AFTER   sharp.toml -> Bun installs -> TypeScript reads the types -> declarations -> checker
                          |
                          +-> Vite, with the plugins each integration brings
                          |      -> one file per framework and page, called from app.wasm
                          +-> packs for the server  -> only when server code calls it:
                                 Bun beside the app, over a pipe, one per processor core
```

- **It is the importer of `packages-in-other-languages`,** with a reader for TypeScript.
- **Where the calling code runs decides where the package runs.** A handler, a job or a service calls it on the server. A view's first HTML is drawn on the server, so a function in its markup, as `DateFns.format(day, "PPP")`, runs there first, and then in the page if that runs in the browser. Only a component waits for the browser.
- **Tags copy Astro, and use its integrations as they are.** Each gives Vite plugins and a client file through Astro's Renderer API. PHP# calls that file to draw a component and to update it. Astro's docs leave the second out, and our test holds it. `prototype/tags/host.js` is that call, whole.
- **Nested tags of one framework become one component,** so they share data as its own do. The build writes them as JSX, the format that frameworks share, for each framework that reads it. `prototype/tags/reads-jsx.mjs` finds that out with no list of names.
- **PHP# content inside such a component** is an element of the browser's own, `<sharp-part>`, which the page fills and keeps current.
- **A component finds its integration by a peer.** Both `react-day-picker` and `@astrojs/react` name `react` in `peerDependencies`.
- **The server runs one package program for each processor core,** outside the app, as Node's `cluster` does. A crash there doesn't end the app.
- **Its cost** is in `prototype/measured.md`.
