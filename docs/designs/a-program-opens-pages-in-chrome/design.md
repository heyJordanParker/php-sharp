# A PHP# program opens web pages in a real browser on the server

## Request

The language owner, 12-25:

> right now php# can't natively render a browser on the backend

- `Sharp.Browser`, PHP# code that drives Chrome itself.

> how would that work & what is a good precedent
>
> shape this & propose

- `## Architecture`. The Precedent is Playwright.

The same day, on that Proposal:

> Why a package instead of in the core library? what's the benefit?

- A security fix of Chrome reaches an app by one line of `sharp.toml`, and waits for no release of PHP#.

> Also how fast can we get this? Is Chromium the best base? Any other options?

- `## Architecture`, its cost and its Decision.

12-26, on revision 9:

> I need this to be absurdly fast
>
> the [millisecond-browser-testing-report.md] research needs to happen first & I want to build the most performant browser engine possible

- **The research** is done. On a page that searches, clicks and lays out, Chrome was the fastest of the three engines that ran, in [measured.md](measured.md).
- **The engine** stays Chrome, driven anew. A press takes 1.6 ms now, and took 61.
- **One written by us** would do layout, style and scripts again. Moli does that, and takes two to four times Chrome's time.

> also I want a deeper exploration of this. A slightly better playwright can't be the only thing that we can improve & innovate with in 2026.

- [explored.md](explored.md) has each idea, its test and its outcome. [shaping.md](shaping.md) compares whose time a page lives on.

## Related requests

- **12-26, on Blood Browser:** "add this to our exploration for faster web browsing." It is in the Decision.
- **12-24:** "The point is I dind't expect to RUN a bun process." Only Chrome runs beside the app.

## Problem

A server program has to save a page as a visitor sees it, or print an invoice as a PDF. PHP# can't hold a conversation with a browser. So one PHP# library keeps 3,141 lines of TypeScript under Bun for it.

## Why

The build checks the code that drives a browser, as it checks the rest of the app.

## Goal

"full stack apps on php# natively"

## Current state

`Process.run` can start Chrome once, for one PDF of one address.

## Solution

`Sharp.Browser` opens pages in a headless Chrome, which its package brings. Each page is a visitor of its own, on the app's own `Clock` and `Random`. In a running app that is real time, as in Playwright. In a test the clock is a `FakeClock`, and Chrome skips the time in which the page only waits.

## User's perspective

- **They can** do each thing under `### Capabilities`, with no Node or Bun.
- **Stays:** an app without the package.
- **They give up** about 520 MB in the image, and up to 100 MB of memory for each open page.

## UX

The invoice from the Problem:

1. The developer runs `sharp add package sharp/browser`, and it prints how many packages it installed
2. In `app/Module.sharp`: `singleton Browser = SystemBrowser;`
3. A service takes `Browser` in its constructor, and prints a view of the app:

```csharp
public async Bytes invoice(Order order)
{
    using page = await this.browser.newPage();
    await page.setContent(new Invoice(order: order));

    return await page.pdf(new PdfOptions(format: PaperFormat.A4));
}
```

A page may be a stranger's, so Chrome's sandbox keeps it from the app's files and keys. A container that runs as root, or with Docker's own profile, refuses the sandbox. There the first page throws:

```text
BrowserSandboxException: this container refuses Chrome's sandbox. Start it as a user other than root, with
--security-opt seccomp=/app/vendor/sharp/browser/seccomp.json. For pages the app wrote itself, new BrowserOptions(sandbox: false)
goes without it.
```

UX.md: none.

## Architecture

```diff
  app (PHP#)
- Process -> Bun -> Playwright's Node code -> Chrome -> files -> app
+ Sharp.Browser      Page, Locator, Route: what to do, when to wait. PHP# alone
+   Process            starts Chrome, and holds its pipe
+   ClientWebSocket    one connection for each of the app's threads
+     Chrome           draws.
```

- **The app's threads share the Chromes.** A new visitor goes to the first with fewer than four. When each has four, the library starts another, up to a quarter of the machine's processors. One after the first ends with its last visitor. Each writes its address, which answers this machine alone, into a numbered folder.
- **Chrome never outlives the app.** It ends when the pipe of `Process.start` closes, also after `kill -9`. When one dies its pages throw `BrowserClosedException`, and the next page starts another.
- **Each `newContext` is a visitor of its own** and starts from nothing. `newPage` on the browser makes both, and disposing the page ends both.
- **Each call is one message,** where Playwright sends one for each step. A script of the library lives in each frame, in a world the page can't see. For a `click` it finds the element, waits until it is ready, and gives its place. Chrome presses there, and the script answers once the press arrived.
- **A press waits for no frame.** The library starts Chrome with its feature `DeferRendererTasksAfterInput` off, which holds a page back after each input until a frame is drawn.
- **With `reuse` a visitor takes the page of one before.** The library empties the document, the cookies and the storage. The page's own JavaScript objects stay, so it is for pages the app wrote.
- **Its cost.** A new visitor takes 33 ms, and 83 ms in Playwright. 1,000 who open a page, type, click and read the answer take 3.1 s, and 6.8 s with Playwright's 32 workers.

[measured.md](measured.md) holds every run, and why a copy of a running browser gains nothing.

The five questions:

1. Yes, Playwright.
2. Yes. No other Module changes.
3. Chrome keeps its address and visitors, and the app's `Clock` the time.
4. Yes, once a native program holds a WebSocket.
5. Yes.

Decision, new:

```diff title="docs/decisions/115-a-browser-on-the-server-is-chrome.md"
+# 115. A browser on the server is Chrome
+
+A PHP# program on the server opens web pages as a visitor sees them. PHP# drives Chrome in its own process, sandboxed, by the DevTools protocol, modelled on Playwright.
+
+Rejected: Servo, which passed 68% of the web platform tests on 12-25. Lightpanda draws nothing. WebKit's WPE runs on Linux alone. Moli took 24 to 38 ms for a page where Chrome took 9, and Blood Browser finished none of 100. Playwright's own package runs a Node program beside the app.
```

## Sharp.Browser, `packages/browser`

A PHP# library of its own, published as `sharp/browser`, with its four Module files.

### Capabilities

```diff
+# Sharp.Browser
+
+- A PHP# developer can open an address or a view of the app in a real browser on the server. (not built)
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

- PHP# speaks to Chrome itself, where a Node program does there. Only Chrome is driven, and its sandbox is on.
- `Browser` stands for as many Chromes as the pages need, with no `launch`.
- A page is acted on through a `Locator` alone, as its docs advise. `evaluate<T>` checks the answer against `T`.
- `reuse` stands on the context, where Playwright has `reuseContext` as an option of its test runner.
- A page reads the app's `Clock` and `Random`, where Playwright has `page.clock` beside the app's. That one reaches neither animations nor workers.
- Left out: its test runner, traces, videos and visible windows.

### API

```diff
+Browser           effect: newPage, newContext, version. SystemBrowser(Clock, Random, BrowserOptions) is the real one
+BrowserOptions    arguments, sandbox (on)
+BrowserContext    Disposable: newPage, pages, cookies, addCookies, clearCookies, storageState,
+                  addInitScript, route, routeFromHar, request, setOffline, onPage, newCdpSession
+ContextOptions    device, viewport, scale, userAgent, locale, timezone, colorScheme, headers, proxy,
+                  storageState, serviceWorkers, javaScript, recordHar, reuse (off)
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

- Sharp.System, for `Process`. Sharp.Time and Sharp, for `Clock` and `Random`. Sharp.Net, for `ClientWebSocket`. Sharp.Text, for a view, and Sharp.Encoding, for `evaluate<T>`.
- In its `sharp.toml`: Chrome from Google, and the libraries it loads from conda-forge.

## Related work

Decisions: `056-modules.md`. `106-the-browser-runs-webassembly.md` is about a visitor's browser.

Designs:

- `tests-that-click/design.md` and `a-page-fits-every-screen/design.md` test on this browser.
- First come `packages-for-one-platform/design.md`, for a Chrome for each system, and the design of live connections, for `ClientWebSocket`.
- `packages-in-other-languages/design.md` has conda-forge.

## Overlaps

- **Chrome and `Page`.** `Sharp.Browser` owns them, where `a-page-runs-php-sharp-in-the-browser/design.md` had its own.

## Verification

- **Library:** each call has a test on a page the test serves itself, in `sharp/bin/native-program`.
- **Chrome:** `kill -9` of the app leaves no Chrome 2 seconds later. A page that crashes throws, and another answers. After 32 pages at once, one Chrome is left.
- **Visitors:** the cookies, storage, cached files and permissions of one are not there for the next. One with `reuse` also finds no text or scroll position.
- **A press:** 1,000 on an open page take under 3 ms each at the median.
- **Time and chance:** a page with a timer, an animation, a worker, an event stream and a socket, moved 30 days on a `FakeClock`, shows that time in each. Opened 100 times on one seed, a page gives one text and one photograph.

## Done when

- On Linux and macOS, the invoice of `## UX` is a PDF of one A4 page with the order's number, and the program under `### API` gives the prices and a full-page PNG.
- An image from `sharp publish --container` prints the same PDF, with no Node or Bun in it. As root it throws the exception of `## UX`.
- 1,000 visitors who open a page, type, click and read the answer take at most half of the time of Playwright's 32 workers, starts included.
- `goto` and `screenshot` give each of the ten pages of [measured.md](measured.md), ten times, while containers start on the machine.
- On a `FakeClock`, 2,000 visits with a search and a click all read the app's answer, with 20 at once for each processor.
- Every browser call of those 3,141 lines has its call in `Sharp.Browser`.

## Revisions

- 10: a call is one message, a press waits for no frame, and `reuse` is new.
- 6 to 9: a page lives in real time in an app, and on a test's clock its time is moved. Refused: moving the time of a stranger's page.
- 1 to 5: Chrome as a dependency of a package, sandboxed.
