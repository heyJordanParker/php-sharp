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

- Chrome changes the commands it takes, so the library's code and Chrome have to fit each other, as each version of Playwright fits one Chrome. One line in `sharp.toml` updates both. In the core library, a security fix of Chrome would wait for a release of PHP#, or run with code nobody tested on it.

> Also how fast can we get this? Is Chromium the best base? Any other options?

- `## Architecture`, its cost and its Decision.

> I want to have absurdly fast E2E tests. This thing needs to literally FLY.
>
> We also need the screen validation from the tweet I sent earlier.
>
> separate work goes in separate threads

- 1,000 visitors who click take 3.1 s here and 7 s in Playwright, with nothing to set. Tests, screen validation, and packages for one platform are designs of their own.

## Related requests

- **12-24, on npm packages:** "The point is I dind't expect to RUN a bun process." Chrome is the only program beside the app here.
- **12-24:** "we'd implement a second package system??" Chrome installs as every other dependency does.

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

`Sharp.Browser` opens pages in a headless Chrome, which its package brings. The library starts as many Chromes as the open pages need, and each page is a visitor of its own.

## User's perspective

- **They can** do each thing under `### Capabilities`.
- **They no longer** need a TypeScript program, Node or Bun for that.
- **Stays:** an app without the package.
- **They give up** about 520 MB in the image of an app with the package, and up to 100 MB of memory for each open page. Firefox and Safari's engine are not driven.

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
+     Chrome           draws. The first starts with the app's first page
```

- **A new visitor goes to the first Chrome with fewer than four.** When each has four, the library starts another, up to a quarter of the machine's processors, because one Chrome hands out all its work in one process. A Chrome after the first ends with its last visitor.
- **The app's threads share them.** Each Chrome has a numbered folder that only one thread can create, and writes its address there, which answers this machine alone. Any thread asks a Chrome how many visitors it has, so nobody keeps a second count.
- **It never outlives the app.** Each ends when the pipe that `Process.start` holds closes, so also after `kill -9`. When one dies, its open pages throw `BrowserClosedException`, and the next page starts it again.
- **Each `newContext` is a visitor of its own** and starts from nothing, cached files and permissions too. `newPage` on the browser makes both, and disposing the page ends both. No tab is used twice.
- **With the sandbox on,** a break-in through a page reads no file and no key of the app.
- **Its cost,** for a visitor who opens a page, types, clicks and reads the answer, on Linux with 32 processors and the same Chrome for both:

```text
                                      Playwright            this design
one visitor at a time                 83 ms                 33 ms
1,000, 32 at once, load 14            146 a second          324 a second
1,000, 32 at once, load 45 to 120     46 to 107 a second    257 to 278 a second
```

Playwright ran 32 workers, as its test runner does. [measured.md](measured.md) holds every run.

The five questions:

1. Yes, Playwright.
2. Yes. No other Module changes.
3. Each Chrome's address, how many visitors it has, and which page each message belongs to. Chrome keeps the first two, and the library the third.
4. Yes, once a native program holds a WebSocket.
5. Yes.

Decision, new:

```diff title="docs/decisions/110-a-browser-on-the-server-is-chrome.md"
+# 110. A browser on the server is Chrome
+
+A PHP# program on the server opens web pages, and they have to look and work as a visitor's do. PHP# drives Chrome in its own process, sandboxed, by the DevTools protocol, modelled on Playwright.
+
+Rejected: Servo, which passed 68% of the web platform tests on 12-25, and would put a break-in inside the app.
+
+Rejected: Lightpanda, which draws nothing, so it can't photograph or print. WebKit's WPE runs on Linux alone.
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
- `Browser` is a service of the app, and stands for as many Chromes as the pages need. There the app calls `launch` for each.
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

- **Chrome and `Page`.** `Sharp.Browser` owns them, where `TestBrowser` of `a-page-runs-php-sharp-in-the-browser/design.md` had its own.

## Plan

1. Contexts, pages, locators, scripts, screenshots and PDFs.
2. Requests, recordings, the clock and `CdpSession`. One release turns on both.

It starts once packages for one platform and `ClientWebSocket` are on `master`, and ships in the first release after the one that deletes PHP's engine.

## Verification

- **Library:** each call has a test on a page the test serves itself, in `sharp/bin/native-program`, on Linux and macOS. 
- **Install:** `sharp restore` in a project with the package, then again offline: both exit 0. A changed archive is refused by its SHA-256.
- **Chrome:** `kill -9` of the app leaves no Chrome process 2 seconds later. A page that crashes throws, and another still answers. An app of 32 threads on 32 processors runs one Chrome for one page, eight for 32, and one again after they close.
- **Visitors:** the cookies, storage, cached files, service workers and permissions of one are not there for the next.
- **Sandbox:** in Docker as root, the first page throws `BrowserSandboxException`. With the user and the profile it names, the page opens.

## Done when

- On Linux and macOS, the invoice of `## UX` is a PDF of one A4 page with the order's number in its text, and the program under `### API` gives the prices and a full-page PNG.
- An image from `sharp publish --container` prints the same PDF, with no Node or Bun in it.
- 1,000 visitors who open a page, type, click and read the answer take at most half of the time of Playwright's 32 workers, with the same Chrome and host, starts included. The program creates one `SystemBrowser` and sets nothing.
- Every browser call of those 3,141 lines has its call in `Sharp.Browser`, shown as a list of both.

## Revisions

- 4: the library starts the Chromes itself, and every visitor starts from nothing. Refused in 3: a closed tab for the next visitor, and speed the developer had to build.
- 3: packages for one platform left, and the engines not taken are named.
- 2: Chrome is a dependency of a PHP# package, and its sandbox is on.
- 1: the first.
