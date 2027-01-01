# PHP#'s frontend framework: SvelteKit model, compiler-inferred hydration, Tailwind + shadcn, and formal UI verification

## Request
> I want to write full stack apps on php# end to end, natively (2025-12-24)
> I want this to be ABSURDLY fast too btw. No compromises. (sveltekit is excellent as precedent here, I like it) (2025-12-25)
> This sounds sensible & both Shape As are fine
> Okay, SvelteKit it is & your proposal is approved; design it fully & get it done (2027-01-01)

Supporting docs: `shaping.md`, `examples.md`, `docs/designs/compile-php-sharp-to-webassembly/design.md`.

## Related requests
- Compiler-inferred hydration with explicit SvelteKit route overrides (`ssr`, `csr`, `prerender`).
- Tailwind v4 Oxide + browser-native HTML + small pure-PHP# `Sharp.UI` + shadcn `sharp ui add` registry.
- Core formal UI verification (`Sharp.Web.Node` + `law`s proved by the Z3 law checker), never `page.fits()`.
- SPA & React/Svelte/Vue adapter coverage tracked in its own thread.

## Problem
Today, interactive PHP# web apps require a PHP# JSON backend plus a separate React/TS SPA. `.sharphtml` views lower to imperative `new Markup()` mutations (`markup.rs`) for static server HTML only, blocking browser execution and Z3 `law` proofs.

## Why
SvelteKit's single component model + compiler-inferred hydration + pure `Sharp.Web.Node` core gives full-stack SSR and SPA in PHP#, 0 B Wasm/JS on static pages/shells with zero island boilerplate, familiar Tailwind v4 + shadcn ergonomics, and compile-time `law` proofs over UI state, DOM structure, and layout geometry.

## Goal
"PHP# compiles to WebAssembly and supports React packages"

## Current state
PHP# runs a JSON backend beside a separate React/TS SPA; `.sharphtml` (`docs/spec.md` §33) lowers to imperative `Markup` (`Sharp.Text.Component`) for static server HTML only.

## Root cause
Views lack a Wasm target, compiler-inferred hydration, pure `Node` AST for the law checker, Tailwind v4/`Sharp.UI` pipeline, and browser test harness.

## Solution
Adopt **SvelteKit** as the single precedent, compiled to `wasm32-unknown-unknown`:

1. **Compiler-inferred hydration + SvelteKit route flags (zero `@client`/`@rendermode`):** Default is `ssr = true, csr = true`. Whole-program analysis of `State`/`Computed`, `@on*`/`@bind`/`@attach`/`onMount`, and `uses Browser` automatically prunes static pages and static wrapper layouts to **0 B Wasm/JS**. Explicit route flags in `@code { }`: `public const bool ssr = false;` (SPA, allows `uses Browser` in `render()`), `public const bool csr = false;` (compiler-enforced 0 B client), `public const bool prerender = true;` (build-time static).
2. **Pure functional UI core (`Sharp.Web.Node`) + formal UI verification:** Replace imperative `Markup` lowering (`markup.rs`) with pure (`uses none`) concrete `State` (`struct`/`machine`), `update(State, Action) -> State`, `view(State) -> Sharp.Web.Node` (`sealed interface`: `Element`, `Text`, `Fragment`, `Empty`), and optional integer `layout(Rect, State) -> List<Rect>`. One pure function drives SSR HTML, fine-grained Wasm DOM slot updates (linear-memory store, zero VDOM/Proxy), and `sharp build` `law` proofs via the Z3 law checker (state reachability, DOM invariants for all states, box geometry `inside` + `disjoint` >= 320 px).
3. **Frontend scripts & effect safety:** DOM, timers, `localStorage`, `fetch`, WebSockets, and client automation compile from PHP# to Wasm (`uses Browser` in `@on*`, `onMount`, `@attach`, or `ssr = false`). `Database`/`Files`/secrets fail at compile time in client code unless called via mapped server routes. Unread SSR props are pruned. Directives: `@on*`, `@bind`, `@key`, `@attributes`, `@attach` (npm escape hatch), `@await` with `loading`/`catch` and optimistic rollback.
4. **Tailwind v4 + browser-native HTML + `Sharp.UI` + shadcn registry:** Tailwind v4 Oxide scanner in `sharp build` over `.sharp`/`.sharphtml` (`app/Web.css`, zero Node). Native HTML handles ~12 widgets (`<dialog>`, Popover API, `<details>`, native inputs; add `<svg>`, `closedby`, `command`/`commandfor` to `elements.rs`). Build ~8-10 pure-PHP# headless primitives (`Tabs`, `Select`, `Combobox`, `Command`, `Slider`, `Toast`, `DataTable`, `DatePicker`) + ~35 `.sharphtml` components. `sharp ui add <component>` copies shadcn-matching components into `app/Components/` with pure PHP# state for `law` proofs.
5. **Testing split:** Pure `State`/`update`/`view` tests and Z3 `law` proofs run with zero browser; `TestBrowser` (`Sharp.Browser`) runs empirical Chrome/CSS/pixel E2E tests.

## Ways
| Requirement | CURRENT | Rev 13 | Rev 16 `@client` | Rev 18 SvelteKit + Compiler Hydration + `Node` |
| --- | --- | --- | --- | --- |
| True SvelteKit precedent (no Astro `@client`) | no | no | no | yes |
| Compiler 0 B static pruning + `ssr`/`csr`/`prerender` | no | no | no | yes |
| Proxy-free Wasm reactivity + PHP# browser scripts | no | no | yes | yes |
| Core formal UI proofs (`Sharp.Web.Node` + Z3 `law`s) | no | no | no | yes |
| Tailwind v4 + shadcn without 59 hand-ported widgets | no | no | no | yes |

## User's perspective
Static sites, server pages, and SPAs share one `.sharphtml` model with zero `@client` ceremony, Tailwind v4 + `sharp ui add`, PHP# browser scripts, build-time `law` proofs, and `TestBrowser` E2E tests.

## UX
See `examples.md` for 5-language comparisons (PHP#, SvelteKit, Blazor 10, Leptos, React).

## Architecture
Before: `PHP# JSON Backend` + `Separate React/TS SPA` (plus static `.sharphtml -> Markup`).
After: `.sharphtml -> sharp (Sharp.Web.Node + compiler hydration + effect checks + Z3 law checker + Tailwind v4 Oxide)` -> `Server SSR + Routes` AND `app.wasm + <unit>.wasm + page.js (~1.5 KB router/DOM/RPC/@attach) + Web.css`.

Five questions:
1. Precedent: SvelteKit whole (one departure: compiler prunes static pages/shells to 0 B Wasm/JS); Tailwind v4 + shadcn registry; Dafny/Z3 `law`s.
2. Module precedents hold (`sharp/mago`, `sharp/runtime`).
3. First principles: one pure `view`/`update` for SSR, Wasm, and the Z3 law checker; compiler infers hydration; explicit route flags override; native HTML handles top-layer widgets.
4. Builds on `docs/designs/compile-php-sharp-to-webassembly/design.md`, server `Routes`, and `sharp-lean`.
5. Zero manual island directives; explicit `ssr`/`csr`/`prerender`; one `Sharp.Web.Node` tree; one `sharp ui add` workflow; one `TestBrowser`.

### Breadboard
none

## sharp-runtime, `sharp/runtime`
### Capabilities
```diff
 - None yet. A PHP# developer reaches the library through a native build, which no released sharp makes yet.
```

### Precedent
Swift's runtime (`sharp/runtime/Precedent.md`), PHP's functions, `unicode-normalization`. No deviations.

### API
```diff
 - PHP's functions, each answering as it does on PHP's engine: `string`, `number`, `math`, `bcmath`, `pcre`, `filter`, `format`, `pack`, `password`, `base64`, `child`, `stream`, `csv`, `date`, `process`, `hash`, `html`, `json`, `url`, `clock`, `file`, `network`, `random`, `resource`, `sort`, `ctype`, `mbstring`, `mt`, `normalizer`, `var`, `ini`, `ini_file`, `memory`, `version`, `scan`, `signal`, `socket`, `syslog`, `iconv`, `idn`, `grapheme` and `array`.
 - PHP's `mixed` and `array`: `mixed` holds a value of any type, and an ordered array of them.
 - The values compiled code and these functions pass each other: `value` holds a `string`, a `List`, a `Map`, a `Set` and a closure, each one pointer to a counted object, and `shared` the value that variables hold together, as PHP's reference.
 - What compiled code and interpreted code find each other by: `names` declares a function, a class and its methods, and calls one by its name.
 - The functions compiled code calls: `value` joins and compares `string`s and builds and grows a `List`, a `Map` and a `Set`, `console` writes a line to standard output, or to PHP's output buffer when one is open, `record` writes the values a checked spec example claims, and `throw` names an exception's class, and ends the program on an exception no code catches, or when it has no memory left. `cycles` frees objects that only hold each other, and answers PHP's `gc_` functions. `any` makes a collection that goes into a `mixed` the array PHP reads it as. `any` puts a collection into a `mixed`: a `List` as the array PHP reads it as, a `Map` and a `Set` as themselves. `builtin` holds PHP's functions as compiled code calls them.
 - What a native test program says to `sharp test`, in `tests`: the tests of its share, then what each one threw.
 - The HTTP server, in `server`: `run` serves an `App`, such as a Rust function of a `Request` that returns a `Response`, over HTTP/1.1, and HTTP/2 on TLS. An app calls `flush`, `finish` and the rate limits while a request runs. php-http serves PHP's engine with it. `first_process` runs every server's first process, which starts each worker and serves nothing, and `run_replaceable` serves an app from such a worker, so the app's file can be replaced, and a full cache moves the app to a new worker, while it serves.
 - A native web program links `web`, which holds the library, the server and the interpreter, and calls `sharp_serve` with the function that answers a request. What PHP writes while a request is answered is in its response, and a `Console` line or a warning goes to standard output. In such a program each function and each turn of a loop reads `sharp_ending`, and asks `sharp_request_ended` once it isn't 0, which ends a request past `request-timeout`, or one that allocates past `heap-hard-limit`.
+- Browser `wasm32-unknown-unknown` signal/store runtime, `Sharp.Browser` DOM/RPC bridge, and pure `Sharp.Web.Node` renderer.
```

### Depends on
`docs/designs/compile-php-sharp-to-webassembly/design.md`, server `Routes`, `sharp-lean`, Tailwind v4 Oxide, `Sharp.Browser`.

## Related work
Decisions: `056-modules.md`, `106-the-browser-runs-webassembly.md`.
Designs: `shaping.md`, `examples.md`, `docs/designs/compile-php-sharp-to-webassembly/design.md`.
Other projects: none.

## Overlaps
none

## Verification
- Static pages/shells emit 0 B Wasm/JS; `csr = false` refuses interactive code; `ssr = false` allows `uses Browser` in `render()`.
- `sharp build` proves `law`s over `State`, `view(state) -> Sharp.Web.Node`, and integer `layout(viewport, state)` via the Z3 law checker.
- Tailwind v4 Oxide, `sharp ui add`, `Sharp.UI` primitives, and `TestBrowser` pass; browser benchmark beats Svelte.

## Done when
- Order Desk passes `sharp build` (with Z3 UI `law` proofs) and `sharp test` (`TestBrowser` + pure `Sharp.Web.Node` tests).
- Static pages ship 0 B JS/Wasm automatically; interactive pages hydrate, update via Wasm, roll back optimistic errors, and navigate without reload.
- Tailwind v4 Oxide, `Sharp.UI`, `sharp ui add`, and `@attach` pass CI.

## Revisions
- rev 18: Replaced all Lean 4 references with the Z3 law checker (`sharp-lean` asks Z3 and writes no Lean).
- rev 17: SvelteKit precedent + compiler-inferred hydration & `ssr`/`csr`/`prerender` flags (dropped `@client`), Tailwind v4 Oxide + browser-native HTML + `Sharp.UI` + shadcn registry, and core formal UI verification (`Sharp.Web.Node` + `law`s).
- rev 16: Drop `page.fits()` and keep SvelteKit + Svelte 5 as single precedent.
- rev 15: Ground-up `/shift-left` + `/shaping` redesign.
- rev 14: Split server work out to the approved server design.
- rev 13: Combined frontend and server proposal.
