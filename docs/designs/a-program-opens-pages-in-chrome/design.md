# A PHP# program opens web pages in a real browser on the server

## Request

The language owner, 12-25:

> right now php# can't natively render a browser on the backend

- `Sharp.Browser`, a package PHP# publishes. PHP# code drives Chrome itself, with no Node, Bun or other package between them.

> how would that work & what is a good precedent
>
> shape this & propose

- `## Architecture`. The Precedent is Playwright.

The same day, on that Proposal:

> Why a package instead of in the core library? what's the benefit?

- Chrome's security fixes reach an app by an update of the package, and wait for no release of PHP#. An app that opens no page carries none of its 520 MB.

> Also how fast can we get this? Is Chromium the best base? Any other options?

- `## Architecture`, its cost and its Decision.

> I want to have absurdly fast E2E tests. This thing needs to literally FLY.
>
> We also need the screen validation from the tweet I sent earlier.
>
> separate work goes in separate threads

- One visitor costs 17 ms here and 152 ms in Playwright. Tests, screen validation, and packages for one platform are each a design of their own.

## Related requests

- **12-24, on npm packages:** "The point is I dind't expect to RUN a bun process." No JavaScript program runs beside the app here. Chrome is the only other program.
- **12-24:** "we'd implement a second package system??" Chrome installs as every other dependency does, and nothing in `sharp` knows it is a browser.
- **12-24:** "I want to write full stack apps on php# end to end, natively".

## Problem

A server program has to open a page as a visitor sees it, to save it, or to print an invoice as a PDF. PHP# can't hold a conversation with a browser.

One library written in PHP# keeps 3,141 lines of TypeScript under Bun, only to save web pages.

## Why

The build checks the code that drives a browser, as it checks the rest of the app.

## Goal

"full stack apps on php# natively"

## Current state

`Process.run` can start Chrome once, for one PDF of one address. Nothing can click, wait, or read the drawn page.

## Solution

`Sharp.Browser` opens pages in a headless Chrome. The app adds the package `sharp/browser`, which brings its Chrome. One Chrome serves the whole app, and each page is a visitor of its own.

## User's perspective

- **They can** open any address or their own view, wait for it, read it, click, type, run a script in it, answer or refuse its requests, take a screenshot, and print a PDF.
- **They no longer** need a TypeScript program, Node or Bun for that.
- **Stays:** an app without the package.
- **They give up** about 520 MB in the image of an app with the package, and about 100 MB of memory for each open page. Firefox and Safari's engine are not driven.

## UX

The invoice from the Problem:

1. The developer runs `sharp add package sharp/browser`. It prints "Installed sharp/browser 1.0.0 and the packages it needs."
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

A page may be a stranger's, so Chrome's sandbox is on. A container started as root refuses it, and so does Docker's own profile. There the first page throws:

```text
BrowserSandboxException: this container refuses Chrome's sandbox. Start it as a user other than root, with
--security-opt seccomp=/app/lib/chrome/seccomp.json. For pages the app wrote itself, new BrowserOptions(sandbox: false)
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
+     Chrome           draws. One process per site, started with the app's first page
```

- **One Chrome per app, though a web app builds its services once per thread.** The first page of any thread starts it, and holds a file only one thread can create. Chrome writes its address, which answers this machine alone, beside that file. The other threads connect there.
- **It never outlives the app.** Chrome ends when the pipe that `Process.start` holds closes, so also after `kill -9`. When Chrome dies, its open pages throw `BrowserClosedException`, and the next page starts it again.
- **Each `newContext` is a visitor of its own** inside that Chrome: cookies, storage, size, language, time zone and proxy. `newPage` on the browser makes both, and disposing the page ends both.
- **With the sandbox on,** a break-in through a page stays in a process that reads no file and no key of the app. `proxy` and `route` decide which addresses a page reaches.
- **Its cost:** a visitor who opens a page, types, clicks and reads the answer takes 47 ms on a Linux server, where Playwright takes 152 with the same Chrome. 18 of the 47 make the visitor and its tab. So the library keeps a closed tab, emptied of cookies and storage, for the next visitor to the app's own pages. That one takes 17 ms. A stranger's page always gets a new tab.
- **Many at once:** one Chrome gave 78 visitors a second, and 16 gave 261, because one process of each hands out all its work. A program that needs more makes another `SystemBrowser`. `prototype/measured.md` holds every run.

The five questions:

1. Playwright is the one Precedent.
2. No other Module changes.
3. The work needs one Chrome, its address, and which page each message belongs to. Chrome keeps the first two, and the library the pages.
4. Today's Architecture supports it once a native program holds a WebSocket.
5. An element has one way to be found and one call per action.

Decision, new:

```diff title="docs/decisions/110-a-browser-on-the-server-is-chrome.md"
+# 110. A browser on the server is Chrome
+
+A PHP# program on the server opens web pages, and they have to look and work as a visitor's do. PHP# drives Chrome in its own process, sandboxed, by the DevTools protocol, modelled on Playwright.
+
+Rejected: Servo, a browser engine in Rust. It passed 68% of the web platform tests on 12-25, and linked into the app, a break-in would be inside it.
+
+Rejected: Lightpanda, a headless browser in Zig. It is several times lighter because it draws nothing, so it can't photograph or print. WebKit's WPE runs on Linux alone.
+
+Rejected: Playwright's own package, which runs a Node program beside the app in every language.
```

## Sharp.Browser, `packages/browser`

A PHP# library of its own, published as `sharp/browser`. New: `sharp.toml`, `Module.md`, `Capabilities.md`, `Precedent.md`, and a `CLAUDE.md` that imports them.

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
+- A PHP# developer can send Chrome any DevTools command. (not built)
```

### Precedent

Playwright's library, with the names of its .NET version.

Deviations:

- PHP# speaks to Chrome itself, where a Node program does there. Only Chrome is driven, and its sandbox is on.
- `Browser` is a service of the app, and Chrome starts with the first page. There the app calls `launch`.
- A page is acted on through a `Locator` alone, as its docs advise. `evaluate<T>` checks the answer against `T`.
- Left out: the test runner, traces, videos and visible windows.

### API

```diff
+Browser           effect: newPage, newContext, version. SystemBrowser(BrowserOptions) is the real one
+BrowserOptions    arguments, sandbox (on)
+BrowserContext    Disposable: newPage, pages, cookies, addCookies, clearCookies, storageState,
+                  addInitScript, route, routeFromHar, request, clock, setOffline, onPage, newCdpSession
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
+Clock             install, pauseAt, runFor, setFixedTime
+CdpSession        Disposable: send<T>, on<T>
+Download, Dialog, ConsoleMessage, Cookie, Role, Device, PdfOptions, ScreenshotOptions, PaperFormat
+BrowserClosedException, BrowserSandboxException, PageCrashedException, NavigationException. A wait that ends throws TimeoutException
```

A page somebody else wrote:

```csharp
using page = await this.browser.newPage();
await page.goto("https://shop.example/offer");
await page.getByRole(Role.Button, "Accept").click();
const prices = await page.locator(".price").allInnerTexts();
const image = await page.screenshot(new ScreenshotOptions(fullPage: true));
```

`click` waits until the button stands still and can be clicked, for up to 30 seconds. Then it throws a `TimeoutException` that names the button.

### Depends on

- Sharp.System, for `Process`. Sharp.Net, for `ClientWebSocket`. Sharp.Text, for a view, and Sharp.Encoding, for `evaluate<T>`.
- In its `sharp.toml`: Chrome from Google's archives, and the libraries Chrome loads from conda-forge.

## Related work

Decisions: `056-modules.md`, and `106-the-browser-runs-webassembly.md`, which is about a visitor's browser.

Designs:

- `packages-for-one-platform/design.md`: how `sharp/browser` lists a Chrome for each system.
- `packages-in-other-languages/design.md`: a `[dependencies]` line and conda-forge.
- The design of live connections brings `ClientWebSocket`.

## Overlaps

- **Chrome and `Page`.** `TestBrowser` of `a-page-runs-php-sharp-in-the-browser/design.md` had both of its own. `Sharp.Browser` owns them now, and the design of tests in a browser uses it.

## Plan

1. Contexts, pages, locators, scripts, screenshots and PDFs.
2. Requests, recordings, the clock and `CdpSession`. One release turns on both.

It starts once packages for one platform and `ClientWebSocket` are on `master`, and ships in the first release after the one that deletes PHP's engine.

## Verification

- **Library:** each call has a test on a page the test serves itself, in `sharp/bin/native-program`, on Linux and macOS. 
- **Install:** `sharp restore` in a project with the package, then again offline: both exit 0. A changed archive is refused by its SHA-256.
- **Chrome:** `kill -9` of the app leaves no Chrome process 2 seconds later. A page that crashes throws, and another still answers. A web app of 32 threads runs one Chrome.
- **Sandbox:** in Docker as root, the first page throws `BrowserSandboxException`. With the user and the profile it names, the page opens.

## Done when

- On Linux and macOS, the invoice of `## UX` is a PDF of one A4 page with the order's number in its text, and the program under `### API` gives the prices and a full-page PNG.
- An image from `sharp publish --container` prints the same PDF, with no Node or Bun in it.
- 1,000 visitors who each open a page, type, click and read the answer take at most a quarter of Playwright's time with 32 workers, with the same Chrome on the same Linux host.
- Every browser call of those 3,141 lines has its call in `Sharp.Browser`, shown as a list of both.

## Revisions

- 3: packages for one platform are a design of their own, and a closed tab serves the next visitor. The engines not taken are named.
- 2: Chrome is a dependency of a PHP# package, nothing in the runtime knows a browser, and the sandbox is on.
- 1: the first.
