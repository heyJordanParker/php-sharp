# From `sharp.toml` to the page

```text
BEFORE  view -> <script> in public/ -> JavaScript nobody checks

AFTER   sharp.toml -> Bun installs -> TypeScript reads the types -> declarations -> checker
                          |
                          +-> Vite, with the plugins each integration brings
                          |      -> one file per framework and page, called from app.wasm
```

- **A package's types** are its own `.d.ts` files, which TypeScript reads in a SvelteKit project too. `sharp restore` writes them as PHP# declarations, with the code that does so for C and Rust packages.
- **A package runs in the page.** A page's first HTML is drawn on the server, so what needs a package there is left out of it and drawn once the package has loaded. The checker follows calls: a method that calls a package can be called by a page that runs in the browser, and by a test.
- **A tag of another framework is drawn by the package the app lists for it,** one of Astro's integrations, used as it is. Each gives Vite plugins and a client file through Astro's Renderer API. PHP# calls that file to draw a component and to update it. Astro's docs leave the second out, and our test holds it. `prototype/tags/host.js` is that call, whole.
- **Nested tags of one framework become one component,** so they share data as its own do. The build writes them as JSX, the format that frameworks share, for each framework that reads it. `prototype/tags/reads-jsx.mjs` finds that out with no list of names.
- **PHP# content inside such a component** is an element of the browser's own, `<sharp-part>`, which the page fills and keeps current.
- **A component finds its integration by a peer.** Both `react-day-picker` and `@astrojs/react` name `react` in `peerDependencies`.
- **Its cost** is in `measured.md`.
