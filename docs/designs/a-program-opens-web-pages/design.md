# PHP# has a browser engine of its own

## Request

The language owner, 12-25:

> right now php# can't natively render a browser on the backend
>
> how would that work & what is a good precedent

- `Sharp.Browser`. The Precedents are Playwright for its calls, and Blitz for the engine.

> Also how fast can we get this? Is Chromium the best base? Any other options?

- `### Its cost`. Our own engine is the best base for an app's pages. Chrome is the best one for a page somebody else wrote, and for paper.

> also I want a deeper exploration of this. A slightly better playwright can't be the only thing that we can improve & innovate with in 2026.

- [explored.md](explored.md).

12-26, on revision 9, which drove Chrome for every page:

> I need this to be absurdly fast
>
> the [millisecond-browser-testing-report.md] research needs to happen first & I want to build the most performant browser engine possible

- [shaping.md](shaping.md) has what the research gave. `## Architecture` is that engine.

## Related requests

- **12-24:** "The point is I dind't expect to RUN a bun process."
- **12-26:** "If playwright would take 30 seconds, I want us to take 0.5 seconds. With a browser." `tests-that-click/design.md` stands on this engine.

## Problem

A server program has to photograph a page or print an invoice, and a test has to press a button. PHP# can do neither. A browser beside the program is slow: one test costs Chrome 11 ms of processor time, most of it Chrome's own layout and input.

### Cause

**Root cause:** each revision asked how to drive Chrome better, and none asked who draws the page. An app's own pages need no Chrome.
**Proof:** the table under `### Its cost`.
**Decided by:** the PHP# orchestrator.

## Why

The build checks the code that uses a browser, and a page is as cheap as any other object.

## Goal

"full stack apps on php# natively"

## Current state

`Process.run` can start Chrome once, for one PDF of one address.

## Solution

`Sharp.Browser` holds an engine of its own, in Rust, inside the program. It opens the app's pages, with their PHP# code and with JavaScript of npm. `sharp/chrome` drives Chrome, for a page somebody else wrote and for a PDF. The app says which one it uses, where it binds `Browser`.

## User's perspective

- **They can** do each thing under `### Capabilities`.
- **Stays:** an app without the package.
- **They give up** 17 MB in the app's file, and 48 MB beside it for JavaScript, which a program loads at the first page with a script. Chrome's 520 MB come only with `sharp/chrome`.

## UX

1. The developer runs `sharp add package sharp/browser`, and writes `singleton Browser = SystemBrowser;` in `app/Module.sharp`.
2. A service photographs a view of the app:

```csharp
public async Bytes preview(Offer offer)
{
    using page = await this.browser.newPage();
    await page.setContent(new OfferCard(offer: offer));

    return await page.screenshot();
}
```

3. An invoice needs paper, so its service takes `ChromeBrowser` of `sharp/chrome`. The engine's page has no `pdf`, so the build refuses the call without it.
4. A page that uses something the engine lacks stops there, with its name. It is never drawn wrong in silence:

```text
UnsupportedPageException: /map calls canvas.getContext("webgl"), which SystemBrowser doesn't have. ChromeBrowser of sharp/chrome has it.
```

UX.md: none.

## Architecture

```diff
  app (PHP#)
+ Sharp.Browser      Page, Locator, Route: what to do, when to wait
+   SystemBrowser    the engine, in Rust, in the app's own process
+     html5ever        reads the HTML
+     Stylo            Firefox's styles
+     Taffy, Parley    boxes and text
+     input            finds what lies under the pointer, then focus, keys and events
+     V8               runs a page's JavaScript, on the same boxes
+     Vello            draws, only for a picture
+ sharp/chrome
+   ChromeBrowser    Chrome, in its own process and sandbox
```

- **The engine is Blitz's crates, kept in our repository.** We change what a page needs, as WebKit began from KHTML. The first of those changes are in `prototype/engine/blitz.patch`.
- **A page's PHP# code runs in the engine.** It is compiled for the machine, and calls the same functions of the page that `page.js` gives it in a visitor's browser.
- **A page's JavaScript runs in V8, Chrome's own.** Its `document` calls the same functions as PHP# code does. V8 starts each page from a kept state in which those objects stand ready, so a new page shares nothing with the last one.
- **The engine knows what it lacks.** It holds the web's own list of calls and Stylo's list of styles, with a mark on each it doesn't have. A page that uses a marked one gets the exception above.
- **No page moves between engines,** so none loses its code or its requests.
- **Nothing is drawn until a picture is asked for.**
- **Chrome** runs one process for each four pages. It ends with the app, also after `kill -9`.

### Its cost

Every test has a new page. Linux, 32 processors shared with other work:

```text
                                            the engine            Chrome or Playwright
1,024 tests of a PHP# page                  0.20 to 0.27 s        Playwright 36 to 38 s
10,240 tests of a PHP# page                 1.7 s                 Chrome 13.1 s, new frames
1,024 tests of a React page                 1.5 to 3.1 s          not run
```

The page's PHP# code is a Rust stand-in there, until the native build compiles a page.

**It draws as Chrome does** on the three pages of the prototype, Tailwind's included: every box is within a pixel at 375, 768 and 1,280 pixels. On ten public pages new to it, a press on a link, button or field finds what it finds in Chrome in 1,688 of 1,803 cases. The build ends the three causes of the others: container queries, `clip`, and links that break over two lines. [measured.md](measured.md) has each page.

The five questions:

1. Yes, one for each Module: Playwright for the calls, Blitz for the engine.
2. Yes. `sharp/runtime` stays as it is.
3. The page, in the app's process.
4. Yes, once a native program can link a package's library.
5. Yes. `newPage` opens a page in both, and the binding says in which.

Decision, new:

```diff title="docs/decisions/115-php-sharp-has-its-own-browser-engine.md"
+# 115. PHP# has its own browser engine
+
+Agents test pages after each edit, and programs draw pages of their own. PHP#'s own engine opens an app's pages inside the program, and V8 runs their JavaScript. A page somebody else wrote opens in Chrome, which the app binds by name.
+
+Rejected: Chrome for every page, whose own layout and input cost eleven milliseconds a test. Moving a page from the engine to Chrome while it is open, because its code and its requests stay behind.
```

## Browser engine, `crates/browser-engine`

A Rust library of its own. It solves one problem: laying out and pressing a page inside a program.

### Capabilities

```diff
+# Browser engine
+
+- Another PHP# library can lay out a page of HTML and CSS inside the program. (not built)
+- Another PHP# library can press, type and scroll in that page, and hear its events. (not built)
+- Another PHP# library can run that page's JavaScript. (not built)
+- Another PHP# library can draw that page as a picture. (not built)
+- Another PHP# library can learn which call or style of a page the engine lacks. (not built)
```

### Precedent

Blitz, whole, with its split between the page and its script. Deviations: PHP# code takes the events, where Dioxus does there. V8 stands in the place of Boa, as in Deno.

### API

```diff
+Document    parse, change, resolve(at), box, find, press, type, scroll, picture
+Script      run, step(to), errors, lacks
```

### Depends on

- Stylo, Taffy, Parley, html5ever, V8 and Vello.

## Sharp.Browser, `packages/browser`

A PHP# library, published as `sharp/browser`.

### Capabilities

```diff
+# Sharp.Browser
+
+- A PHP# developer can open an address or a view of the app in a browser on the server. (not built)
+- A PHP# developer can open, press and photograph a page of the app with no browser installed, also one with a package of npm. (not built)
+- A PHP# developer can read what the page shows once its scripts ran. (not built)
+- A PHP# developer can click, type, choose, scroll and upload in a page, and each waits until the element is ready. (not built)
+- A PHP# developer can take a screenshot of a page or one element. (not built)
+- A PHP# developer can run a script in a page and get its answer as a type the build knows. (not built)
+- A PHP# developer can see each request a page makes, and answer, change or refuse it. (not built)
+- A PHP# developer can open each page as a visitor of its own, with a device, a language, a time zone and a proxy. (not built)
+- A PHP# developer can keep a visitor's sign-in and use it again. (not built)
+- A PHP# developer can record what a page loaded, and open it again without the network. (not built)
+- A PHP# developer can open a page on a test's clock and seed, with no wait to sit through and the same page each time. (not built)
```

### Precedent

Playwright's library, with the names of its .NET version.

Deviations:

- The engine above opens the pages, and there is no `launch`.
- `evaluate<T>` checks the answer against `T`.
- A page reads the app's `Clock` and `Random`, where Playwright has `page.clock` beside the app's.
- Left out: its test runner, traces, videos and visible windows.

### API

```diff
+Browser           effect: newPage, newContext, version. SystemBrowser(Clock, Random) is the real one
+BrowserContext    Disposable: newPage, pages, cookies, addCookies, clearCookies, storageState,
+                  addInitScript, route, routeFromHar, request, setOffline, onPage
+ContextOptions    device, viewport, scale, userAgent, locale, timezone, colorScheme, headers, proxy,
+                  storageState, serviceWorkers, javaScript, recordHar
+Page              Disposable: goto, setContent, reload, goBack, goForward, url, title, content
+                  screenshot, setViewportSize, frames, context, keyboard, mouse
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
+LoadState         Load, DomContentLoaded, NetworkIdle
+Download, Dialog, ConsoleMessage, Cookie, Role, Device, ScreenshotOptions
+BrowserClosedException, PageCrashedException, NavigationException, UnsupportedPageException. A wait that ends throws TimeoutException
```

**On `SystemClock` a page lives in real time,** and each call ends when Playwright's does. **On a `FakeClock` the page's time stands, and a call moves it** with the app's, until the page has nothing left to do. No test waits for real time. A `FakeRandom` gives a page its random numbers and ids. [time.md](time.md) has the rule for the end of a call, with each limit.

### Depends on

- The browser engine. Sharp.System, Sharp.Time, Sharp, Sharp.Net, Sharp.Text and Sharp.Encoding.

## Sharp.Chrome, `packages/chrome`

A PHP# library, published as `sharp/chrome`. It brings Chrome's files for the server's system.

### Capabilities

```diff
+# Sharp.Chrome
+
+- A PHP# developer can open any page of the web in Chrome, with every call of Sharp.Browser. (not built)
+- A PHP# developer can print a page as a PDF. (not built)
+- A PHP# developer can send Chrome any DevTools command. (not built)
```

### Precedent

Playwright's library, as `Sharp.Browser`.

### API

```diff
+ChromeBrowser     a Browser: newPage and newContext give a ChromePage and a ChromeContext. (Clock, Random, ChromeOptions)
+ChromeOptions     arguments, sandbox (on)
+ChromePage        a Page, with pdf
+ChromeContext     a BrowserContext, with newCdpSession
+CdpSession        Disposable: send<T>, on<T>
+PdfOptions, PaperFormat, BrowserSandboxException
```

### Depends on

- Sharp.Browser, and Sharp.System to start Chrome.

## Related work

Decisions: `056-modules.md`. `106-the-browser-runs-webassembly.md` is about a visitor's browser.

Designs, all first: `php-leaves-the-compiler/design.md` for native programs, `packages-for-one-platform/design.md` for a library for each system, and live connections for `ClientWebSocket`.

## Overlaps

- **`Page`.** `Sharp.Browser` owns it, where `a-page-runs-php-sharp-in-the-browser/design.md` had its own.

## Verification

- **Drawn as Chrome draws:** the 59 components, every class of Tailwind 4 and the three pages of `prototype/engine`, each box within a pixel at 375, 768 and 1,280 pixels.
- **Pressed as Chrome presses:** the ten public pages, saved in the repository. A press on each link, button and field finds what it finds in Chrome.
- **A press:** a covered button gets none, and a hidden one that shows on hover does.
- **JavaScript:** the React page of the prototype, searched and paid. A page that calls WebGL gets the exception, with that name.
- **Alone:** 1,000 pages open at once in one program share no cookie, text or time.
- **Chrome:** `kill -9` of the app leaves no Chrome 2 seconds later.

## Done when

- On Linux and macOS, the program of `## UX` gives the picture with no Chrome installed.
- 1,000 tests that open, press and read a page of a PHP# app, a new page each, take at most 0.5 s on the Linux host, and 10,000 at most 5 s.
- An invoice of the app is a PDF of one A4 page.
- With `ChromeBrowser`, `goto` and `screenshot` give each of the ten companies' pages of [measured.md](measured.md), ten times, while containers start.
- The library that now keeps 3,141 lines of TypeScript to save pages has a call for each of theirs.

## Revisions

- 12: the engine runs JavaScript too, and no page moves to Chrome. Every number is of a new page. Refused in 11: a page with JavaScript in Chrome.
- 1 to 11: Chrome for every page, then for each page with JavaScript.
