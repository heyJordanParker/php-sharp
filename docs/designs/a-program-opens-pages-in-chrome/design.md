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

- One line in `sharp.toml` updates the library and the Chrome it was tested with. In the core library, a security fix of Chrome would wait for a release of PHP#.

> Also how fast can we get this? Is Chromium the best base? Any other options?

- `## Architecture`, its cost and its Decision.

> I want to have absurdly fast E2E tests. This thing needs to literally FLY.
>
> We also need the screen validation from the tweet I sent earlier.
>
> separate work goes in separate threads

- 1,000 visitors who click take 3.1 s here and 7 s in Playwright.

> why aren't the 3 other tasks defined?

- Each has a design now, under `## Related work`.

> also I want a deeper exploration of this. A slightly better playwright can't be the only thing that we can improve & innovate with in 2026.

- The program owns a page's time and its chance, as `## Architecture` says.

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

`Sharp.Browser` opens pages in a headless Chrome, which its package brings. Each page is a visitor of its own, and lives on the app's own `Clock` and `Random`. So ten seconds of a page pass without a wait, and one clock and one seed give the same page each time.

## User's perspective

- **They can** do each thing under `### Capabilities`.
- **They no longer** need Node or Bun for that, or guess how long to wait for a page.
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

A page that loads its parts late, or never stops loading, is finished by its own time:

```csharp
await page.goto(address);
await page.runFor(Duration.ofSeconds(10));     // ten seconds of the page's time, in 0.6 to 4.2 real ones
return await page.screenshot(new ScreenshotOptions(fullPage: true));
```

A page may be a stranger's, so Chrome's sandbox keeps it from the app's files and keys. A container started as root refuses the sandbox, and so does Docker's own profile. There the first page throws:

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
- **The app's threads share them.** Each Chrome writes its address, which answers this machine alone, into a numbered folder that one thread can create. It also says how many visitors it has.
- **It never outlives the app.** Each ends when the pipe of `Process.start` closes, so also after `kill -9`. The open pages of one that dies throw `BrowserClosedException`, and the next page starts it again.
- **Each `newContext` is a visitor of its own** and starts from nothing. `newPage` on the browser makes both, and disposing the page ends both. No tab is used twice.
- **A page lives on the app's `Clock` and `Random`,** as `### API` says.
- **Its cost,** for a visitor who types, clicks and reads the answer, on Linux with 32 processors and one Chrome version:

```text
                                      Playwright            this design
one visitor at a time                 83 ms                 33 ms
1,000, by 32 workers, load 14         146 a second          324 a second
1,000, by 32 workers, load 45 to 120  46 to 107 a second    257 to 278 a second
```
A page that builds and animates itself for 5 s is finished after 0.06 s, and nine of ten pages of other companies after 0.6 to 4.2 s.

[measured.md](measured.md) holds every run, and why a copy of a running browser gains nothing.

The five questions:

1. Yes, Playwright.
2. Yes. No other Module changes.
3. Each Chrome's address and visitors, which Chrome keeps, each message's page, which the library keeps, and the time, which is the app's `Clock`.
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
+- A PHP# developer can move a page through its waits and animations without waiting for them. (not built)
+- A PHP# developer can open the same page twice and get the same page, on a test's clock and seed. (not built)
+- A PHP# developer can send Chrome any DevTools command. (not built)
```

### Precedent

Playwright's library, with the names of its .NET version.

Deviations:

- PHP# speaks to Chrome itself, where a Node program does there. Only Chrome is driven, and its sandbox is on.
- `Browser` stands for as many Chromes as the pages need. There the app calls `launch` for each.
- A page is acted on through a `Locator` alone, as its docs advise. `evaluate<T>` checks the answer against `T`.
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
+                  waitForLoadState, waitForUrl, waitForFunction, runFor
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

A page's time and chance:

- **A page reads the app's `Clock`.** On `SystemClock` its time is real, and `runFor` moves it ahead: Chrome jumps from one timer to the next, and stops while the page waits for a server, but not for a live stream. Animations follow the page's time.
- **On a `FakeClock` a page stands still between two calls,** and catches up with that clock before each. A wait of the library is a `sleep` on the same clock, so it takes no real time.
- **On a `FakeRandom` a page's random numbers and ids come from it,** in workers too. On `SystemRandom` Chrome's own stay, since a stranger's page may make a key of them.

A page somebody else wrote:

```csharp
using page = await this.browser.newPage();
await page.goto("https://shop.example/offer");
await page.getByRole(Role.Button, "Accept").click();
const prices = await page.locator(".price").allInnerTexts();
const image = await page.screenshot(new ScreenshotOptions(fullPage: true));
```

`click` waits up to 30 seconds until the button can be clicked. Then it throws a `TimeoutException` that names it.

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
- **Chrome:** `kill -9` of the app leaves no Chrome 2 seconds later. A page that crashes throws, and another answers. On 32 processors one page runs one Chrome, 32 run eight, and one is left after they close.
- **Visitors:** the cookies, storage, cached files and permissions of one are not there for the next.
- **Time:** a page with a timer, an animation, a worker, an event stream and a socket, moved 30 days on a `FakeClock`: each shows that time, in under 2 seconds.
- **Chance:** a page that shows the time and random ids, opened 100 times on one seed: one text and one photograph.

## Done when

- On Linux and macOS, the invoice of `## UX` is a PDF of one A4 page with the order's number, and the program under `### API` gives the prices and a full-page PNG.
- An image from `sharp publish --container` prints the same PDF, with no Node or Bun in it. As root it throws the exception of `## UX`.
- 1,000 visitors who open a page, type, click and read the answer take at most half of the time of Playwright's 32 workers, starts included. The program sets nothing.
- The program saves nine of the ten pages of [measured.md](measured.md) with `runFor`, none by a time limit.
- Every browser call of those 3,141 lines has its call in `Sharp.Browser`, shown as a list of both.

## Revisions

- 6: a page lives on the app's clock and chance, and Playwright's own `Clock` goes. The three other tasks have their designs.
- 1 to 5: Chrome as a dependency of a package, sandboxed, started by the library. Refused in 3: a closed tab for the next visitor.
