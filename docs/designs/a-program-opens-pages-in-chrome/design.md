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

> I want to have absurdly fast E2E tests. This thing needs to literally FLY.
>
> We also need the screen validation from the tweet I sent earlier.
>
> separate work goes in separate threads

> why aren't the 3 other tasks defined?

- The three tasks have their designs, under `## Related work`.

> also I want a deeper exploration of this. A slightly better playwright can't be the only thing that we can improve & innovate with in 2026.

- [explored.md](explored.md) has each idea, its test and its outcome.

## Related requests

- **12-24, on npm packages:** "The point is I dind't expect to RUN a bun process." Only Chrome runs beside the app.
- **12-24:** "we'd implement a second package system??" Chrome is a dependency as any other.

## Problem

A server program has to save a page as a visitor sees it, or print an invoice as a PDF. PHP# can't hold a conversation with a browser. So one PHP# library keeps 3,141 lines of TypeScript under Bun, only to save web pages.

## Why

The build checks the code that drives a browser, as it checks the rest of the app.

## Goal

"full stack apps on php# natively"

## Current state

`Process.run` can start Chrome once, for one PDF of one address.

## Solution

`Sharp.Browser` opens pages in a headless Chrome, which its package brings. Each page is a visitor of its own, and lives on the app's own `Clock` and `Random`. Each call ends when the page is at rest, and Chrome skips the time in which the page only waits. So nobody writes a wait, and one clock and one seed give the same page each time.

## User's perspective

- **They can** do each thing under `### Capabilities`, with no Node or Bun and no guessed wait.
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

A page that loads its parts late needs nothing more:

```csharp
await page.goto(address);     // ends when the page is at rest
return await page.screenshot(new ScreenshotOptions(fullPage: true));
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
+     Chrome           draws. The first starts with the app's first page
```

- **A new visitor goes to the first Chrome with fewer than four.** When each has four, the library starts another, up to a quarter of the machine's processors, because one Chrome hands out all its work in one process. A Chrome after the first ends with its last visitor.
- **The app's threads share them.** Each Chrome writes its address and its count of visitors into a numbered folder that one thread can create. The address answers this machine alone.
- **It never outlives the app.** Each ends when the pipe of `Process.start` closes, also after `kill -9`. The open pages of one that dies throw `BrowserClosedException`, and the next page starts it again.
- **Each `newContext` is a visitor of its own** and starts from nothing. `newPage` on the browser makes both, and disposing the page ends both. No tab is used twice.
- **Each call ends when the page is at rest,** and the app's `Clock` holds the page's time. `### API` says when that is.
- **Its cost.** A visitor who opens an app of its own, searches, clicks and reads the answer takes 50 ms alone. 1,024 of them took 5.3 and 7.5 s, and 31.1 and 29.4 s with Playwright's 32 workers, in turn on one busy Linux machine. Ten pages of other companies all ended, after 0.6 to 14.6 s.

[measured.md](measured.md) holds every run, and why a copy of a running browser gains nothing.

[explored.md](explored.md) holds seven things a browser of our own could do, each tried or measured. Four are kept, two of them here.

The five questions:

1. Yes, Playwright.
2. Yes. No other Module changes.
3. Chrome keeps its address and visitors, the library each message's page, and the app's `Clock` the time.
4. Yes, once a native program holds a WebSocket.
5. Yes.

Decision, new:

```diff title="docs/decisions/115-a-browser-on-the-server-is-chrome.md"
+# 115. A browser on the server is Chrome
+
+A PHP# program on the server opens web pages as a visitor sees them. PHP# drives Chrome in its own process, sandboxed, by the DevTools protocol, modelled on Playwright.
+
+Rejected: Servo, which passed 68% of the web platform tests on 12-25. Lightpanda draws nothing. WebKit's WPE runs on Linux alone. Playwright's own package runs a Node program beside the app.
```

## Sharp.Browser, `packages/browser`

A PHP# library of its own, published as `sharp/browser`, with its four Module files.

### Capabilities

```diff
+# Sharp.Browser
+
+- A PHP# developer can open an address or a view of the app in a real browser on the server. (not built)
+- A PHP# developer can read what the page shows once its scripts ran. (not built)
+- A PHP# developer can click, type, choose, scroll and upload in a page, with no wait to write. (not built)
+- A PHP# developer can take a screenshot of a page or one element. (not built)
+- A PHP# developer can print a page as a PDF. (not built)
+- A PHP# developer can run a script in a page and get its answer as a type the build knows. (not built)
+- A PHP# developer can see each request a page makes, and answer, change or refuse it. (not built)
+- A PHP# developer can open each page as a visitor of its own, with a device, a language, a time zone and a proxy. (not built)
+- A PHP# developer can keep a visitor's sign-in and use it again. (not built)
+- A PHP# developer can record what a page loaded, and open it again without the network. (not built)
+- A PHP# developer can open, click and photograph a page with no wait to write, and none to sit through. (not built)
+- A PHP# developer can open the same page twice and get the same page, on a test's clock and seed. (not built)
+- A PHP# developer can send Chrome any DevTools command. (not built)
```

### Precedent

Playwright's library, with the names of its .NET version.

Deviations:

- PHP# speaks to Chrome itself, where a Node program does there. Only Chrome is driven, and its sandbox is on.
- `Browser` stands for as many Chromes as the pages need. There the app calls `launch` for each.
- A page is acted on through a `Locator` alone, as its docs advise. `evaluate<T>` checks the answer against `T`.
- A call ends when the page is at rest, so `waitForLoadState` goes. There a call ends once its element was clicked.
- A page reads the app's `Clock` and `Random`. Playwright's own clock reaches neither animations nor workers, and it leaves random numbers alone.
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
+                  waitForUrl, waitForFunction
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
+Download, Dialog, ConsoleMessage, Cookie, Role, Device, PdfOptions, ScreenshotOptions, PaperFormat
+BrowserClosedException, BrowserSandboxException, PageCrashedException, NavigationException. A wait that ends throws TimeoutException
```

A call that can change the page, such as `goto` or `click`, ends at the first of these:

- **The page has nothing left to do.** No request is open, no timer that runs once is due within a second, and no animation is on its way to its end. The page's time moves to each such timer and no further, and stands while a request is open. So a slow server changes nothing that the page shows.
- **Nothing on it changed for a second of its time,** with no request open.
- **30 seconds of its time have passed** for `goto`, and 5 for any other call, Playwright's own two limits. A page that moves without end stops there, and the call goes on with what it shows.

A timer that comes back, a drawing loop, a live stream and a worker's own requests hold no call, as Angular's `flush` leaves periodic timers alone. So a countdown beside a cart costs a click nothing. A request with no answer after 30 real seconds throws a `TimeoutException` that names it.

**The app's `Clock` holds the time,** and a call's wait is a `sleep` on it. A `FakeClock` moves the app and the page together. On `SystemClock` the page's time runs ahead by what it skipped, and never waits for the app's.

**On a `FakeRandom` a page's random numbers and ids come from it,** in workers too. On `SystemRandom` Chrome's own stay, since a stranger's page may make a key of them.

A page somebody else wrote:

```csharp
using page = await this.browser.newPage();
await page.goto("https://shop.example/offer");
await page.getByRole(Role.Button, "Accept").click();
const prices = await page.locator(".price").allInnerTexts();
const image = await page.screenshot(new ScreenshotOptions(fullPage: true));
```

`click` waits up to 30 seconds of the page's time until the button can be clicked. Then it throws a `TimeoutException` that names it.

### Depends on

- Sharp.System, for `Process`. Sharp.Time and Sharp, for `Clock` and `Random`. Sharp.Net, for `ClientWebSocket`. Sharp.Text, for a view, and Sharp.Encoding, for `evaluate<T>`.
- In its `sharp.toml`: Chrome from Google, and the libraries it loads from conda-forge.

## Related work

Decisions: `056-modules.md`. `106-the-browser-runs-webassembly.md` is about a visitor's browser.

Designs:

- `tests-that-click/design.md` and `a-page-fits-every-screen/design.md`: tests on this browser.
- `packages-for-one-platform/design.md`: how `sharp/browser` lists a Chrome for each system. It comes first.
- `packages-in-other-languages/design.md`: a `[dependencies]` line and conda-forge.
- The design of live connections brings `ClientWebSocket`, first too.

## Overlaps

- **Chrome and `Page`.** `Sharp.Browser` owns them, where `a-page-runs-php-sharp-in-the-browser/design.md` had its own.

## Verification

- **Library:** each call has a test on a page the test serves itself, in `sharp/bin/native-program`.
- **Chrome:** `kill -9` of the app leaves no Chrome 2 seconds later. A page that crashes throws, and another answers. On 32 processors 32 pages run eight Chromes, and one is left after they close.
- **Visitors:** the cookies, storage, cached files and permissions of one are not there for the next.
- **Time:** a page with a timer, an animation, a worker, an event stream and a socket, moved 30 days on a `FakeClock`: each shows that time, in under 2 seconds.
- **Chance:** a page that shows the time and random ids, opened 100 times on one seed: one text and one photograph.

## Done when

- On Linux and macOS, the invoice of `## UX` is a PDF of one A4 page with the order's number, and the program under `### API` gives the prices and a full-page PNG.
- An image from `sharp publish --container` prints the same PDF, with no Node or Bun in it. As root it throws the exception of `## UX`.
- 1,000 visitors who open a page, type, click and read the answer take at most half of the time of Playwright's 32 workers, starts included. The program sets nothing.
- The program saves the ten pages of [measured.md](measured.md) with `goto` and `screenshot` alone, ten times each, also while other work holds the machine at four times its processors. Each has the text it has after 15 real seconds.
- Every browser call of those 3,141 lines has its call in `Sharp.Browser`, shown as a list of both.

## Revisions

- 8: a call waits for what the page still has to do, and no more, so a countdown holds nothing and a slow server is waited for. The times are of this rule.
- 6, 7: a page lives on the app's clock and chance, and each call ends by itself.
- 1 to 5: Chrome as a dependency of a package, sandboxed, started by the library. Refused in 3: a closed tab for the next visitor.
