# PHP# has a browser engine of its own

## Request

The language owner, 12-25:

> right now php# can't natively render a browser on the backend
>
> how would that work & what is a good precedent

- `Sharp.Browser`. The Precedents are Playwright for its calls, and Blitz for the engine.

> Also how fast can we get this? Is Chromium the best base? Any other options?

- `### Its cost`. For a page with no JavaScript our own engine is the best base, and for the others Chrome.

> also I want a deeper exploration of this. A slightly better playwright can't be the only thing that we can improve & innovate with in 2026.

- [explored.md](explored.md).

12-26, on revision 9, which drove Chrome for every page:

> I need this to be absurdly fast
>
> the [millisecond-browser-testing-report.md] research needs to happen first & I want to build the most performant browser engine possible

- [shaping.md](shaping.md) has what the research gave. `## Architecture` is that engine.

## Related requests

- **12-24:** "The point is I dind't expect to RUN a bun process." No Node or Bun runs.
- **12-26:** "If playwright would take 30 seconds, I want us to take 0.5 seconds. With a browser." `tests-that-click/design.md` stands on this engine.

## Problem

A server program has to photograph a page or print an invoice, and a test has to press a button. PHP# can do neither. A browser beside the program is slow: one test costs Chrome 11 ms of processor time, most of it Chrome's own layout and input.

### Cause

**Root cause:** each revision asked how to drive Chrome better, and none asked who draws the page. A page of a PHP# app runs no JavaScript, so it needs no Chrome.
**Proof:** the same test on the same host takes 0.13 s for 1,024 in an engine inside the program, and 0.51 to 0.71 s in Chrome with pages that stay.
**Decided by:** the PHP# orchestrator.

## Why

The build checks the code that uses a browser, and a page is as cheap as any other object.

## Goal

"full stack apps on php# natively"

## Current state

`Process.run` can start Chrome once, for one PDF of one address.

## Solution

`Sharp.Browser` holds an engine of its own, in Rust, inside the program. It opens every page that runs no JavaScript, and each page a PHP# app draws is one. Chrome opens the others.

## User's perspective

- **They can** do each thing under `### Capabilities`, and choose no engine.
- **Stays:** an app without the package.
- **They give up** 17 MB in the app's file. Chrome's 520 MB come only with `sharp/chrome`.

## UX

1. The developer runs `sharp add package sharp/browser`, and writes `singleton Browser = SystemBrowser;` in `app/Module.sharp`.
2. A service photographs a view of the app, for the picture a shared link shows:

```csharp
public async Bytes preview(Offer offer)
{
    using page = await this.browser.newPage();
    await page.setContent(new OfferCard(offer: offer));

    return await page.screenshot();
}
```

3. The first page that needs Chrome says so:

```text
ChromeMissingException: https://shop.example/offer runs JavaScript, so Chrome opens it. Run sharp add package sharp/chrome.
```

UX.md: none.

## Architecture

```diff
  app (PHP#)
+ Sharp.Browser      Page, Locator, Route: what to do, when to wait
+   the engine       Rust, in the app's own process
+     html5ever        reads the HTML
+     Stylo            Firefox's styles
+     Taffy, Parley    boxes and text
+     input            finds what lies under the pointer, then focus, keys and events
+     Vello            draws, only for a picture
+   Chrome           for a page that runs JavaScript, and for a PDF
```

- **The engine is Blitz's crates, kept in our repository.** We change what a page needs, as WebKit began from KHTML.
- **A page's PHP# code runs in the engine.** It is compiled for the machine, and calls the same functions of the page that `page.js` gives it in a visitor's browser.
- **One rule picks the engine:** what needs JavaScript or paper goes to Chrome. That is a page with a script or a package of npm, a call of `evaluate`, and `pdf`.
- **A page can move to Chrome at any call.** One with no JavaScript is its HTML, what was typed, its focus and its scroll. The library gives Chrome those four.
- **Styles that the engine can't lay out go to Chrome too.** The engine has the list, and reads a page's styles against it. PHP#'s CI lays out all 59 components in both, at three widths. A box that differs by more than a pixel fails the run, until it is fixed or on that list.
- **Nothing is drawn until a picture is asked for.** Layout runs after a change, for the elements it reaches.
- **Chrome** runs in its own sandbox, one for each four pages. It ends with the app, also after `kill -9`. Each call is one message to a script in the page.

### Its cost

```text
Linux, 32 threads, load 62 to 75      the engine       Chrome, pages that stay
1,024 tests that click                0.13 s           0.51 to 0.71 s
10,240 tests that click               0.26 s           13.1 s, with new frames
the first page, with the start        24 ms            140 to 280 ms
memory with 32 pages                  122 MB           719 MB
```

A page that Chrome opens costs a new visitor 33 ms, where Playwright takes 83. That is Chrome's own work.

**How near it draws to Chrome,** on three pages at three widths: with Chrome's sizes for controls, every box of the first page is within 4 pixels, and 340 of 390 on the second within one. The third uses Tailwind, and there text cut after two lines, table borders and column widths differ. [measured.md](measured.md) has the pictures and the list.

The five questions:

1. Yes, Playwright and Blitz, one for each Module.
2. Yes. `sharp/runtime` stays as it is.
3. The page, in the app's process.
4. Yes, once a native program can link a package's library.
5. Yes.

Decision, new:

```diff title="docs/decisions/115-php-sharp-has-its-own-browser-engine.md"
+# 115. PHP# has its own browser engine
+
+Agents test pages after each edit, and programs draw pages of their own. PHP#'s own engine opens each page that runs no JavaScript, inside the program. Chrome opens the rest.
+
+Rejected: Chrome for every page, whose own layout and input cost eleven milliseconds a test. An engine of ours that runs JavaScript, because a visitor's browser is then guessed at, call by call.
```

## Browser engine, `crates/browser-engine`

A Rust library of its own. It solves one problem: laying out and pressing a page inside a program.

### Capabilities

```diff
+# Browser engine
+
+- Another PHP# library can lay out a page of HTML and CSS inside the program. (not built)
+- Another PHP# library can press, type and scroll in that page, and hear its events. (not built)
+- Another PHP# library can draw that page as a picture. (not built)
```

### Precedent

Blitz, whole. Deviation: PHP# code takes the events, where Dioxus does there.

### API

```diff
+Document    parse, change, resolve(at), box, find, press, type, scroll, picture, handover
```

### Depends on

- Stylo, Taffy, Parley, html5ever and Vello.

## Sharp.Browser, `packages/browser`

A PHP# library, published as `sharp/browser`. `sharp/chrome` holds Chrome alone.

### Capabilities

```diff
+# Sharp.Browser
+
+- A PHP# developer can open an address or a view of the app in a browser on the server. (not built)
+- A PHP# developer can open, press and photograph a page of the app with no browser installed. (not built)
+- A PHP# developer can read what the page shows once its scripts ran. (not built)
+- A PHP# developer can click, type, choose, scroll and upload in a page, and each waits until the element is ready. (not built)
+- A PHP# developer can take a screenshot of a page or one element. (not built)
+- A PHP# developer can print a page as a PDF. (not built)
+- A PHP# developer can run a script in a page and get its answer as a type the build knows. (not built)
+- A PHP# developer can see each request a page makes, and answer, change or refuse it. (not built)
+- A PHP# developer can open each page as a visitor of its own, with a device, a language, a time zone and a proxy. (not built)
+- A PHP# developer can keep a visitor's sign-in and use it again. (not built)
+- A PHP# developer can record what a page loaded, and open it again without the network. (not built)
+- A PHP# developer can open a page on a test's clock and seed, with no wait to sit through and the same page each time. (not built)
+- A PHP# developer can send Chrome any DevTools command. (not built)
```

### Precedent

Playwright's library, with the names of its .NET version.

Deviations:

- The engine above opens most pages, and there is no `launch`.
- `evaluate<T>` checks the answer against `T`.
- A page reads the app's `Clock` and `Random`, where Playwright has `page.clock` beside the app's.
- Left out: its test runner, traces, videos and visible windows.

### API

```diff
+Browser           effect: newPage, newContext, version. SystemBrowser(Clock, Random, BrowserOptions) is the real one
+BrowserOptions    arguments, sandbox (on)
+BrowserContext    Disposable: newPage, pages, cookies, addCookies, clearCookies, storageState,
+                  addInitScript, route, routeFromHar, request, setOffline, onPage, newCdpSession
+ContextOptions    device, viewport, scale, userAgent, locale, timezone, colorScheme, headers, proxy,
+                  storageState, serviceWorkers, javaScript, recordHar
+Page              Disposable: goto, setContent, reload, goBack, goForward, url, title, content
+                  screenshot, pdf, setViewportSize, frames, context, keyboard, mouse
+                  evaluate<T>, addInitScript, exposeFunction, route
+                  locator, getByRole, getByText, getByLabel, getByPlaceholder, getByTestId, frameLocator
+                  waitForLoadState, waitForUrl, waitForFunction
+                  runAndWaitForResponse, runAndWaitForDownload, runAndWaitForPage
+                  onRequest, onResponse, onRequestFailed, onConsole, onDialog, onDownload, onError
+                  each on… gives a Listening, as Events.on does
+Frame             url, name, content, evaluate<T>, and Page's locator calls
+Locator           locator, getBy…, filter, first, last, nth, count, all, waitFor
+                  click, doubleClick, hover, fill, press, type, check, uncheck, select, setFiles,
+                  focus, scrollIntoView, dragTo
+                  innerText, allInnerTexts, innerHtml, value, attribute, isVisible, isEnabled,
+                  isChecked, boundingBox, evaluate<T>, screenshot
+Route             request, fulfill, abort, continueWith, fetch
+Request, Response url, method, headers, body, status, frame, isNavigation, redirectedFrom, failure
+Keyboard, Mouse   press, type, down, up │ move, click, wheel, down, up
+CdpSession        Disposable: send<T>, on<T>
+LoadState         Load, DomContentLoaded, NetworkIdle
+Download, Dialog, ConsoleMessage, Cookie, Role, Device, PdfOptions, ScreenshotOptions, PaperFormat
+BrowserClosedException, BrowserSandboxException, PageCrashedException, NavigationException. A wait that ends throws TimeoutException
```

**On `SystemClock` a page lives in real time,** and each call ends when Playwright's does: `goto` once the page has loaded, `click` once its element was clicked. A tracker that never answers holds neither. The limits are Playwright's, 30 seconds each, and a wait that reaches one throws a `TimeoutException` that names it.

**On a `FakeClock` the page's time stands, and a call moves it.** The call moves the app's clock with it, and ends at the first of these:

- **The page has nothing left to do.** No request is open, no timer that runs once is due within a second, and no animation is on its way to its end. The time moves to each such timer and no further, and stands while a request is open. So a slow machine changes nothing that the page shows.
- **Nothing on it changed for a second of its time,** with no request open.
- **30 seconds of its time have passed** for `goto`, and 5 for any other call.

A timer that comes back, a drawing loop and a live stream hold no call, as Angular's `flush` leaves periodic timers alone. The app answers each request, so one without an answer after 30 real seconds throws a `TimeoutException` that names it.

**On a `FakeRandom` a page's random numbers and ids come from it,** in workers too. On `SystemRandom` Chrome's own stay, since a stranger's page may make a key of them.

A page somebody else wrote:

```csharp
using page = await this.browser.newPage();
await page.goto("https://shop.example/offer");
await page.getByRole(Role.Button, "Accept").click();
const prices = await page.locator(".price").allInnerTexts();
const image = await page.screenshot(new ScreenshotOptions(fullPage: true));
```

### Depends on

- The browser engine. Sharp.System, Sharp.Time, Sharp, Sharp.Net, Sharp.Text and Sharp.Encoding.

## Related work

Decisions: `056-modules.md`. `106-the-browser-runs-webassembly.md` is about a visitor's browser.

Designs, all first: `php-leaves-the-compiler/design.md` for native programs, `packages-for-one-platform/design.md` for a library for each system, and live connections for `ClientWebSocket`.

## Overlaps

- **`Page`.** `Sharp.Browser` owns it, where `a-page-runs-php-sharp-in-the-browser/design.md` had its own.

## Verification

- **Drawn as Chrome draws:** the 59 components and the three pages of `prototype/engine`, each box within a pixel at 375, 768 and 1280 pixels, or on the list.
- **A press:** a covered button gets none, and a hidden one that shows on hover does.
- **Moved to Chrome:** a page with typed text, then `evaluate`: the text, the focus and the scroll are there.
- **Alone:** 1,000 pages open at once in one program share no cookie, text or time.
- **Chrome:** `kill -9` of the app leaves no Chrome 2 seconds later.

## Done when

- On Linux and macOS, the program of `## UX` gives the picture with no Chrome installed, and the one under `### API` gives its prices with `sharp/chrome`.
- 1,000 pages of a PHP# app opened, pressed and read take at most 0.2 s on the Linux host.
- An invoice of the app is a PDF of one A4 page.
- `goto` and `screenshot` give each of the ten pages of [measured.md](measured.md), ten times, while containers start.
- The library that now keeps 3,141 lines of TypeScript to save pages has a call for each of theirs.

## Revisions

- 11: an engine of our own, with Chrome for JavaScript and paper. Refused in 10: Chrome for every page.
- 1 to 10: Chrome as a dependency, sandboxed, on the app's clock.
