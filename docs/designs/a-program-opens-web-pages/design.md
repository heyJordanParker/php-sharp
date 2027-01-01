# One Sharp.Browser namespace over an internal pure PHP# browser engine

## Request

> ideally we have a custom php# browser not a rust browser
> note that we want to be several TIMES faster than chromium, not just a about as fast
> I want our E2E tests to run faster than typical UNIT tests. I want to be able to run 100s of E2E tests in a second.
> Sharp.Chrome is VERY dodgy as a namespace name
> Approve
> (Architect, 01-01)

This design provides one `Sharp.Browser` namespace (Playwright .NET precedent) backed by an internal pure PHP# browser engine (Ladybird/Servo arena-indexed architecture) with three lazy `cdylib` C ABI leaves (V8, HarfBuzz/FreeType, Skia PNG/PDF), and places `TestBrowser<TFront>` in `Sharp.Testing` beside `TestServer<TFront>`.

## Related requests

- Remove PHP from PHP#'s compiler so no PHP engine runs a PHP# program.
- Foreign packages C ABI core (`docs/designs/packages-in-other-languages/design.md`) for lazy `cdylib` loading of V8, HarfBuzz/FreeType, and Skia.
- Frontend framework (`Sharp.Web.Node`, SvelteKit `ssr`/`csr`, Z3 UI laws, client-side `Sharp.Dom`).

## Problem

Today's Rust Blitz prototype (`engine-js`) runs `dashboard-01` in 611 ms vs Chrome's 140 ms and `react.dev` in 294 ms vs Chrome's 76 ms, while misplacing 29 to 37 of 143 boxes on shadcn's dashboard. Stylo/Blitz re-styles whole documents across 101 synchronous layouts (~130k instructions/element) without `@container` or `iframe`, `deno_core` + `dom.js` adds heavy JS-to-Rust bridge overhead, and the earlier four-package split (`Sharp.Browser.Engine`, `Sharp.Browser`, `Sharp.Browser.Testing`, `Sharp.Chrome`) leaked a vendor name and duplicated `Browser`/`Page`/`BrowserContext`.

## Why

PHP# apps open, drive, screenshot, and print web pages through one clean Playwright-style `Sharp.Browser` API, and `sharp test` runs 100s to 1,000+ real-browser E2E tests per processor-second with one browser, deterministic `FakeClock`/`FakeRandom`, and real `iframe` checkouts.

## Goal

Run 100s to 1,000+ real-browser E2E tests per processor-second (several times faster than Chromium) in a pure PHP# browser.

## Current state

No `Sharp.Browser` package exists in `master`; only an experimental Rust Blitz + `deno_core` prototype exists in design branches.

## Root cause

Bolting Firefox's Stylo + Taffy onto `deno_core` + JS `Proxy` wrappers combines whole-document restyle thrashing with heavy JS-to-Rust marshaling and prevents PHP# pages from executing directly against a PHP# DOM arena.

## Solution

Collapse the four-package split into `Sharp.Browser` (one public namespace, Playwright .NET precedent) and `Sharp.Testing.TestBrowser<TFront>` (matching `Sharp.Testing.TestServer<TFront>`):

1. **Internal pure PHP# engine (hidden inside `Sharp.Browser`):** Flat `uint32` Struct-of-Arrays DOM arena (`O(1)` siblings and reset), HTML5 parser with zero-copy `ByteSlice` spans, indexed Bloom-filter CSS cascade with coalesced dirty-subtree restyle and sibling style sharing, unified incremental Block/Inline/Flex/Grid/`@container`/`iframe` layout (lazy on geometry reads), events/observers, `FakeClock`/`FakeRandom`, and a **zero-JS native fast path** running `.sharphtml`/`Sharp.Web.Node` pages directly in-process with no V8 and no Wasm.
2. **Three lazy `cdylib` C ABI leaves (`docs/designs/packages-in-other-languages/design.md`):**
   - **V8 (`libv8_cabi`, loaded only on `<script>`):** direct `ObjectTemplate` internal-field `NodeId` callbacks, pre-baked app-bundle `v8::SnapshotCreator` (< 0.3 ms context fork), and post-load bytecode cache.
   - **HarfBuzz + FreeType:** faces parsed once per process with a PHP# glyph-run width cache.
   - **Skia (`SkPDF` + PNG):** invoked strictly on `Page.screenshot()` and `Page.pdf()` (zero paint/compositor cost on normal tests).
3. **Delete `Sharp.Chrome` and `ScreenProof.fits()`:** `Page.pdf()` lives directly on `Sharp.Browser.Page` via Skia `SkPDF`; WebGL, WebRTC, codecs, and DRM throw `UnsupportedPageException`; formal UI proofs live in Z3 `law`s over `Sharp.Web.Node`; `TestBrowser<TFront>` has no `browser` argument.

## Ways

| Requirement / Capability | CURRENT (Rust Blitz + `deno_core`) | Pure PHP# engine + lazy C ABI leaves (picked) | PHP# core + QuickJS | Headless Chrome CDP |
|---|---|---|---|---|
| Custom PHP# browser (not Rust) | no | yes | yes | no |
| Several times faster than Chromium (PHP# + JS/React) | no (1.4x-4.9x slower) | yes (3x-50x faster) | no (QuickJS lacks JIT) | no (is Chrome) |
| Clean `Sharp.Browser` + `Sharp.Testing` (no `Sharp.Chrome`) | no | yes | yes | no |
| 1 px layout parity (`@container`, `iframe`) | no (29-37/143 wrong) | yes | yes | yes |

- `CURRENT` loses to Chrome on JS pages and lacks `@container`/`iframe`.
- QuickJS has no JIT and loses to Chrome by 5x to 15x on React/SPA pages.
- Headless Chrome cannot be several times faster than Chromium.

## User's perspective

- Developers import `Sharp.Browser` for server automation (`Browser`, `Page`, `Locator`, `Route`, `screenshot`, `pdf`) and `Sharp.Testing.TestBrowser<TFront>` for E2E tests (identical pattern to `TestServer<TFront>`).
- No browser install, no `Sharp.Chrome` namespace, no `browser` picker in tests.

## UX

```sharp
[Test]
public async void aVisitorPays() {
    using page = await new TestBrowser<Web>().open("/checkout");
    await page.frameLocator("iframe[name='card']").getByLabel("Card").fill("4242");
    await page.getByRole(Role.Button, "Pay").click();
    Expect.that(await page.getByText("Thank you").isVisible());
}
```

No `UX.md` changes.

## Architecture

```text
Sharp.Testing.TestBrowser<TFront> -> Sharp.Browser (Playwright .NET API)
  -> internal PHP# engine (SoA DOM, HTML5, Bloom CSS, dirty-subtree Flex/Grid/@container/iframe, zero-JS PHP# fast path)
  -> lazy cdylib C ABI leaves (libv8_cabi ObjectTemplate+Snapshot, HarfBuzz/FreeType, Skia PNG+SkPDF)
```

### Architect's five questions

1. **One Precedent:** Yes. Playwright (.NET) for `Sharp.Browser`, Ladybird (LibWeb)/Servo for its internal PHP# engine, and `Sharp.Testing.TestServer<TFront>` for `TestBrowser<TFront>`.
2. **Module Precedent holds:** Yes. Matches PHP#'s effect (`Browser`, `Clock`, `Random`) and `Sharp.Testing` conventions.
3. **First principles:** One SoA DOM arena owns node/style/layout state; mutations set dirty bits and run one incremental pass on geometry reads; V8 and Skia load lazily only when `<script>`, `screenshot()`, or `pdf()` is invoked.
4. **Architecture support:** Yes. Depends on native PHP removal and C ABI FFI (`docs/designs/packages-in-other-languages/design.md`) for lazy `cdylib` loading while keeping static-musl Linux binaries clean.
5. **Simple, consistent API:** One `Sharp.Browser` namespace and one `TestBrowser<TFront>` class; frontend client-side Wasm DOM uses `Sharp.Dom` so names never collide.

### Pre-build spikes

1. **V8 C ABI spike:** Measure `dashboard-01` (< 35 ms vs Chrome 140 ms) and `react.dev` (< 20 ms vs Chrome 76 ms) with `ObjectTemplate` `NodeId` callbacks, pre-baked app-bundle `v8::SnapshotCreator` (< 0.3 ms context fork), and post-load bytecode cache.
2. **PHP# DOM/CSS spike:** Measure pure PHP# SoA DOM + dirty-subtree Bloom-filter CSS cascade on `dashboard-01`'s 101 mutations against Stylo's 130k instructions/element.

### Breadboard

none

## Sharp.Browser, `packages/sharp-browser`

### Capabilities

```diff
+ # Capabilities
+ - A PHP# developer can open an address or app view in a browser on the server with no browser installed.
+ - A PHP# developer can read, click, type, choose, scroll, drag, and upload in a page with auto-waiting locators and cross-origin iframes.
+ - A PHP# developer can take a PNG screenshot or print a PDF of a page or element.
+ - A PHP# developer can run a script in a page with a statically typed result (`evaluate<T>`).
+ - A PHP# developer can intercept, fulfill, modify, or abort page requests (`route`), isolate visitor contexts, reuse `storageState`, and record/replay HAR traffic.
+ - A PHP# developer can drive pages deterministically on `FakeClock` and `FakeRandom`.
+ - A PHP# developer sees `UnsupportedPageException` naming the missing API when a page uses WebGL, WebRTC, codecs, or DRM.
```

### Precedent

- `Sharp.Browser` copies Playwright (.NET).
  - Deviation: runs our internal in-process PHP# engine instead of launching Chromium <- 100s to 1,000+ E2E tests/processor-second and zero browser install.
  - Deviation: reads PHP#'s `Clock` and `Random` effects instead of `page.clock` <- shared `FakeClock`/`FakeRandom`.
  - Deviation: `evaluate<T>` checks static PHP# type `T`; omits Playwright's runner, traces, and videos.
- Internal engine copies Ladybird (LibWeb)/Servo arena-indexed architecture.

### API

```diff
+ - `Browser` effect (`SystemBrowser`): `newPage`, `newContext`, `version`
+ - `BrowserContext` (`Disposable`): `newPage`, `pages`, `cookies`, `addCookies`, `clearCookies`, `storageState`, `addInitScript`, `route`, `routeFromHar`, `request`, `setOffline`, `onPage`
+ - `Page` (`Disposable`): `goto`, `setContent`, `reload`, `goBack`, `goForward`, `url`, `title`, `content`, `screenshot`, `pdf`, `setViewportSize`, `frames`, `context`, `keyboard`, `mouse`, `evaluate<T>`, `addInitScript`, `exposeFunction`, `route`, `locator`, `getByRole`, `getByText`, `getByLabel`, `getByPlaceholder`, `getByTestId`, `frameLocator`, `waitFor*`, `on*`
+ - `Frame`, `Locator`, `Route`, `Request`, `Response`, `Keyboard`, `Mouse`, `LoadState`, `UnsupportedPageException`
```

### Depends on

`Sharp.Interop` (`docs/designs/packages-in-other-languages/design.md`), `Sharp.Net`, `Sharp.Web`.

## Sharp.Testing, `sharp/composer/library/Sharp/Testing`

### Capabilities

```diff
+ - A PHP# developer can test an app's pages in `sharp test` with `TestBrowser<TFront>` (one browser, no picker, shared `FakeClock`/`FakeRandom`, real `iframe` checkouts, failure screenshots).
```

### Precedent

- Copies PHP#'s own `Sharp.Testing.TestServer<TFront>`.

### API

```diff
  - `TestServer<TFront>`
+ - `TestBrowser<TFront>`: `open(path)` returning `Sharp.Browser.Page`
```

### Depends on

`Sharp.Browser`, `Sharp.Testing`.

## Related work

- Decisions: none.
- Designs: `docs/designs/packages-in-other-languages/design.md` (C ABI FFI prerequisite), `docs/designs/a-page-runs-php-sharp-in-the-browser/design.md` (frontend `Sharp.Dom` + Z3 UI laws).
- Other projects: none.

## Overlaps

none. `Sharp.Browser` owns server/test browser automation; frontend Wasm DOM uses `Sharp.Dom`.

## Verification

1. **Speed bar (processor-seconds, Linux and Mac, real PHP# app):** 1,000 PHP# E2E tests `<= 0.5 s` (10,000 `<= 5 s`); `dashboard-01` `< 35 ms` (Chrome 140 ms); `react.dev` `< 20 ms` (Chrome 76 ms); 1,000 React E2E tests `<= 3 s`.
2. **Fidelity & real checkout:** Within 1 px of Chrome across Tailwind v4, shadcn (`@container`), Bootstrap, and a cross-origin `iframe` payment form driven via `frameLocator` + `page.route`.
3. **PDF, isolation, and fail-loud:** `Page.pdf()` produces a valid PDF via Skia `SkPDF` with no Chrome installed; 1,000 concurrent pages share zero state; `canvas.getContext("webgl")` throws `UnsupportedPageException`.

## Done when

Both pre-build spikes and all three verification checks pass on macOS and Linux CI runners with zero `Sharp.Chrome` namespace and zero browser binary installed.

## Revisions

- 13: Replaced Rust Blitz + `deno_core` and four-package `Sharp.Chrome` split with one `Sharp.Browser` namespace (Playwright .NET precedent) over an internal pure PHP# engine + lazy V8/HarfBuzz/Skia C ABI leaves, plus `Sharp.Testing.TestBrowser<TFront>`.
- 1 to 12: Rust Blitz + V8 + `Sharp.Chrome` prototypes (superseded).
