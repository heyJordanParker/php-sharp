# Shaping: PHP#'s Frontend Framework (SvelteKit + Explicit Signals + `@client` Islands in WebAssembly)

## Frame
- **Problem:** PHP# `.sharphtml` views currently render static server HTML only (`@onclick` is a compile error). Developers must write untyped JavaScript beside PHP# for interactive UI, losing end-to-end type safety, SPA navigation, and fast fine-grained DOM updates.
- **Why rev 13 failed `/shift-left`:**
  1. **Stitched two precedents:** claimed SvelteKit while copying Blazor syntax (`@rendermode InteractiveWebAssembly`, `@onclick`, `@bind`, `@key`, `@attributes`) alongside Svelte's implicit field mutation and `@attach`.
  2. **Implicit field tracking breaks in compiled Wasm:** Svelte 5 relies on runtime JS `Proxy` objects for nested mutations and external stores (`this.picked.toggle(id)`). Compiled `wasm32` has no JS `Proxy`, and PHP# `List<T>`/structs are copy-on-write values — implicit tracking silently misses updates across helper functions and shared services.
  3. **Page-only `@rendermode` forces static shells into Wasm:** a mostly static page with one interactive dialog or shared `Layout` badge cannot hydrate just that island.
  4. **59 hand-ported shadcn components:** reimplementing `Calendar`, `Combobox`, `Command`, `Chart`, and `Resizable` in PHP# duplicates massive WAI-ARIA/keyboard/positioning code instead of using real npm/React/Svelte packages via `#th_sqk2xehj5j5q`.
  5. **`page.fits()` overclaimed formal verification:** sweeping Chrome viewport widths tests one DOM snapshot across widths (valuable responsive testing), not formal verification across all app states.

## Requirements (R)
- **R0:** Write full-stack apps end-to-end in PHP# natively (SSR + SPA in one coherent model, compiled to WebAssembly, beating Svelte on speed and download size, with zero hidden implicit magic). (Source: Architect 12-24, 12-25, 01-01.)
- **R1:** One clean, modern System Precedent (SvelteKit + Svelte 5 reactivity, NOT Blazor-first or a stitched hybrid). (Source: Architect 12-25: *"sveltekit is excellent as precedent here, I like it"*, *"I'm not confident in Blazor"*.)
- **R2:** Explicit over implicit: browser execution, reactive state, and server calls are explicit and checked at compile time by PHP#'s effect system (`Clock`, `Random`, `Console` allowed in browser; `Database`, `Files`, secrets require a mapped route from the approved server design). (Source: Architect 11-19, 12-25.)
- **R3:** Zero JS/Wasm on static pages AND island-level hydration on mixed pages (no forcing static layouts into `.wasm`). (Source: first principles + Architect 12-25 *"ABSURDLY fast, no compromises"*.)
- **R4:** Reactivity works identically for local component state, value-type `List<T>`/structs, helper functions, and shared `scoped` services in compiled `wasm32` without JS Proxies or VDOM diffing. (Source: first principles.)
- **R5:** Clean styling + UI ecosystem without reimplementing 59 complex ARIA widgets from scratch (Tailwind + ~12 thin native primitives + real npm/React/Svelte/shadcn packages via `@attach` and `#th_sqk2xehj5j5q`). (Source: Architect 12-24: *"reimplementing shadcn sounds like a pain"*.)
- **R6:** Browser interaction testing (`TestBrowser`) and honest responsive-width verification (`page.fits()` across 320–2560 px). (Source: Architect 12-25.)
- **R7:** Frontend-only scope: consumes typed server handlers from the already-approved server design (`#th_mn44xemf5fwt`) and WebAssembly compiler target (`#th_a3h6tdigj7c5`), with zero server protocol duplication. (Source: Architect 12-25.)

## Competing Shapes
- **CURRENT:** Static server-only `.sharphtml` views; `@onclick` is a compile error.
- **Rev 13 Hybrid:** Blazor syntax + page-only `@rendermode InteractiveWebAssembly` + implicit field tracking + 59 hand-ported shadcn components. Fails R1, R2, R3, R4, R5.
- **Shape A (Pure Blazor 10):** `@rendermode InteractiveWebAssembly` on components/pages + `StateHasChanged()` + `<EditForm>` + `[JSImport]`. Fails R1 (Architect explicitly rejected Blazor as precedent) and R4 (manual `StateHasChanged()` on streams/external stores).
- **Shape B (SvelteKit + Explicit `State<T>`/`Computed<T>` Signals + `@client` Islands in Wasm — PICKED):**
  - **B1 (`@client` directive):** Any interactive page OR component writes `@client` on line 1. Static pages ship 0 B JS/Wasm; static pages with a `@client` component hydrate only that island; `@client` on a page/layout gives full SPA interactivity. Missing `@client` when using `@on*`/`@bind`/`@attach`/`State<T>` is a compile error; unused `@client` is a compile error.
  - **B2 (Explicit fine-grained signals `State<T>` / `Computed<T>`):** Integer signal handles in Wasm linear memory (Svelte 5 `$state`/`$derived` semantics + Rust Leptos `Signal`/`Memo` Wasm execution). Reading subscribes the exact DOM text/attribute node; `.set()`/`.update()` patches only subscribed DOM nodes (zero VDOM, zero JS Proxy, works across helpers and shared `scoped` services).
  - **B3 (Minimal `.sharphtml` syntax extending Section 33):** `@client`, `@onclick`/`@on*`, `@bind`, `@key`, `@attributes`, `@attach` (for npm/JS DOM mount + cleanup), and `@await (let x = ...)` with required `loading { }` / `catch { }` and optimistic rollback.
  - **B4 (Effect-checked RPC & payload pruning):** Browser code allows only `Clock`, `Random`, `Console`; calling a mapped route from the approved server design compiles to a typed RPC call; initial SSR payloads prune unread fields.
  - **B5 (Tailwind + ~12 native primitives + real npm/shadcn via `#th_sqk2xehj5j5q`):** Pinned Tailwind (`app/Web.css`), ~12 thin `.sharphtml` primitives (`Button`, `Input`, `Label`, `Badge`, `Card`, `Table`, `Field`, `Skeleton`, native `<dialog>`/`popover`), and real React/Svelte/Radix/shadcn packages via `#th_sqk2xehj5j5q` instead of maintaining 59 custom PHP# ports.
  - **B6 (`TestBrowser` + `page.fits()`):** Headless Chrome interaction testing + fast responsive-width overflow sweep (honestly scoped as responsive-width verification, not formal state-space proof).

## Fit Check
| Requirement | CURRENT | Rev 13 Hybrid | Shape A (Blazor 10) | Shape B (SvelteKit + Signals + `@client`) |
| --- | --- | --- | --- | --- |
| R0 Full-stack native Wasm, fast & explicit | ❌ | ❌ | ❌ | ✅ |
| R1 Clean SvelteKit/Svelte 5 precedent | ❌ | ❌ | ❌ | ✅ |
| R2 Explicit boundary + effect checks | ❌ | ✅ | ✅ | ✅ |
| R3 Zero-JS static + island hydration | ❌ | ❌ | ✅ | ✅ |
| R4 Proxy-free Wasm reactivity (values + services) | ❌ | ❌ | ❌ | ✅ |
| R5 No 59 hand-ported ARIA widgets | ✅ | ❌ | ✅ | ✅ |
| R6 `TestBrowser` + honest `page.fits()` | ❌ | ❌ | ✅ | ✅ |
| R7 Frontend-only (depends on server + wasm) | ✅ | ❌ | ✅ | ✅ |

## Picked Shape
**Shape B** — passes every R (R0–R7) with one clean precedent (SvelteKit + Svelte 5 reactivity compiled to Wasm via explicit `State<T>`/`Computed<T>` signals and `@client` islands).
