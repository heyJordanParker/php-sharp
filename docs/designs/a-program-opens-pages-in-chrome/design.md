# A PHP# program opens web pages in a real browser on the server

## Request

The language owner, 12-25:

> right now php# can't natively render a browser on the backend

- `Sharp.Browser`, a part of the standard library. PHP# code drives Chrome itself, with no Node, Bun or package between them.

> how would that work & what is a good precedent

- `## Architecture`. The Precedent is Playwright.

> shape this & propose

- This design, then its Proposal.

## Related requests

- **12-24, on npm packages:** "The point is I dind't expect to RUN a bun process." No JavaScript program runs beside the app here. Chrome is the only other program.
- **12-19:** "if a dependency is SUPPORTED, it's just a depedency". Chrome is a line in `[dependencies]`.
- **12-18:** "no fucking wrappers should be required OBVIOUSLY". The app writes no glue.

## Problem

A server program has to open a page as a visitor sees it: to save it, to photograph it, or to print an invoice as a PDF. PHP# can start a program and read its output, and can't hold a conversation with a browser.

It happened in constructor. Its library is PHP#, and its design says of the part that saves web pages: "It stays TypeScript, because it drives Chrome." That part is 3,141 lines in a second language. It runs under Bun and hands each saved page over in a folder.

## Why

An app that needs a browser is written whole in PHP#, with the build checking the code that drives it.

## Goal

"full stack apps on php# natively"

## Current state

`Process.run` can start Chrome once for one screenshot or PDF of one address. Nothing can click, wait, sign in, read the drawn page, or answer a request the page makes.

## Solution

`Sharp.Browser` opens pages in a headless Chrome. The app lists Chrome in `sharp.toml`, and `sharp restore` installs it. One Chrome serves the whole app, and each page is a visitor of its own.

## User's perspective

- **They can** open any address or their own view, wait for it, read it, click, type, run a script in it, answer or refuse its requests, take a screenshot, and print a PDF.
- **They no longer** need a TypeScript program, Node or Bun for that.
- **Stays:** an app without the line, as it is.
- **They give up** about 280 MB in the image of an app that lists Chrome, and about 100 MB of memory for each page while it is open. A script that runs inside a page is JavaScript, because the page belongs to its author. Firefox and Safari's engine are not driven.

## UX

The invoice from the Problem:

1. The developer runs `sharp add package chrome --chrome-for-testing`. It prints "Installed Chrome 159.0.8154.112."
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

4. Without the `sharp.toml` line, `sharp build` names `SystemBrowser`, the line to add and the command that adds it.

UX.md of `sharp/mago`:

```diff
 ## Install the packages
+Sees: "Installed Chrome 159.0.8154.112." (not built)
```

## Architecture

```text
BEFORE   app (PHP#) -> Process -> Bun -> Playwright's Node code -> Chrome -> files -> app

AFTER    app (PHP#)
           Sharp.Browser      Page, Locator, Route: what to do, when to wait       PHP#
             sharp-runtime    one Chrome per app, one pipe, each answer to its call  Rust
               Chrome         draws. One process per site, started with the app's first page
```

- **The app talks to Chrome over a pipe,** in the DevTools protocol, as Playwright and Puppeteer do. No port is open.
- **Each `newContext` is a visitor of its own** inside that Chrome: cookies, storage, size, language, time zone and proxy. It costs a call, where a second Chrome costs a start. `newPage` on the browser makes both, and disposing the page ends both.
- **Chrome is a separate process.** A page that crashes throws in the code that holds it, and the app goes on. When all of Chrome dies, its open pages throw `BrowserClosedException` and the next page starts it again.
- **It never outlives the app.** Chrome ends when its pipe closes. After `kill -9` of the parent, all 8 of its processes were gone within 2 seconds.
- **`sharp-runtime` holds the process,** because a native web app builds its services once per thread, and there has to be one Chrome. It splits messages, gives each answer to the call that waits, and queues each page's events. It knows no DevTools command.
- **Its cost** was measured over the pipe with no Node, in `prototype/measured.md`. A page drawn and photographed as a new visitor takes 47 ms on a Linux server.
- **Checks that refuse:** only the missing `sharp.toml` line. Without it the app would fail at its first page, in production.
- **An outsider's page can ask for addresses inside the network,** as in Playwright. `proxy` and `route` decide what it reaches.

The five questions:

1. Playwright is the one Precedent.
2. Each other Module's Precedent holds.
3. The work needs one Chrome, its pipe, and which page each message belongs to. The runtime holds the first two. The library holds the pages.
4. Today's Architecture supports it once the native build runs tasks and classes. It is built there only, so nothing is written for PHP's engine, which goes.
5. An element has one way to be found and one call per action.

Decision, new:

```diff title="docs/decisions/109-a-browser-on-the-server-is-chrome.md"
+# 109. A browser on the server is Chrome
+
+A PHP# program on the server opens web pages, and they have to look and work as a visitor's do. PHP# drives Chrome in its own process, and speaks the DevTools protocol itself, modelled on Playwright.
+
+Rejected: Servo, a browser engine in Rust that could be linked into the app. On 12-25 it passed 68% of the web platform tests, it can't pass Cloudflare's visitor check, and a crash or a break-in would be inside the app.
+
+Rejected: Playwright's own package. Outside JavaScript it runs a Node program beside the app, its .NET version too.
```

## Sharp.Browser, `sharp/composer/library/Sharp/Browser`

New: `Module.md`, `Capabilities.md`, `Precedent.md`, and a `CLAUDE.md` that imports them.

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

- Deviation: PHP# speaks to Chrome itself. There a Node program does.
- Deviation: only Chrome. Its Firefox and WebKit are builds that Playwright patches.
- Deviation: the project's `sharp.lock` pins Chrome. There each Playwright release does.
- Deviation: `Browser` is a service of the app, and Chrome starts with the first page. There the app calls `launch`.
- Deviation: a page is acted on through a `Locator` alone. There `page.click(selector)` does it too, which its docs advise against.
- Deviation: `evaluate<T>` checks the answer against `T`, as `Json.parse<T>` does, and throws when it differs.
- Left out: the test runner, traces, videos and visible windows.

### API

```diff
+Browser           effect: newPage, newContext, version. SystemBrowser(BrowserOptions) is the real one
+BrowserOptions    arguments, sandbox (off, as there, since Docker refuses it by default)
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
+BrowserClosedException, PageCrashedException, NavigationException. A wait that ends throws TimeoutException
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

- sharp-runtime, for Chrome's process and pipe.
- Sharp.Text, for a view, and Sharp.Encoding, for `evaluate<T>`.

## sharp, `sharp/mago`

### Capabilities

```diff
 # Capabilities
 
 ## Projects and packages
 - A developer can install PHP# with one command.
 - A PHP# developer can create a web project in the one shape: app/, tests/ and sharp.toml.
 - A PHP# developer can create a console project in the one shape: app/, tests/ and sharp.toml.
 - A PHP# developer can set a project's name, version, namespace and excluded paths in sharp.toml.
 - A PHP# developer can set the web server in sharp.toml.
 - A PHP# developer can set the extension hosts in sharp.toml.
 - A PHP# developer can write checks of their own, which run in every build.
 - A PHP# developer can name any class, method, property or enum case of the app in a check, and a rename that forgets the check stops the build.
 - A PHP# developer can move a composer.json project to a sharp.toml, once.
 - A PHP# developer can list a project's packages in a composer.json beside sharp.toml.
 - A PHP# developer can pin each package's version in composer.lock.
 - A PHP# developer can install a project's packages.
 - A PHP# developer can require a package and install it.
 - A PHP# developer can use any Composer repository.
 - A PHP# developer can run Composer plugins and scripts.
 - A PHP# developer can set which package versions are stable enough.
 - A PHP# developer can declare which packages a project conflicts with, replaces or provides.
 - A PHP# developer can list a project's packages in sharp.toml, and the packages of one feature alone.
 - A PHP# developer can take a package from a registry, a git repository, a folder or an archive.
+- A PHP# developer can list Chrome in sharp.toml, and have each machine and image run the version sharp.lock pins. (not built)
 - A PHP# developer can choose the registries and their order, and pin a package to one of them.
 - A PHP# developer can limit the version of a package the project doesn't list.
 - A PHP# developer can force the version of a package, whatever another package asks for.
 - A PHP# developer can hold back new releases, allow prereleases, or test the oldest allowed versions.
 - A PHP# developer can trust that no version with a known vulnerability is picked, unless the project lists it.
 - A PHP# developer can restore the exact files sharp.lock pins, offline once they are cached.
 - A PHP# developer can remove and update a package.
 - A PHP# developer can list the packages, the outdated ones and the vulnerable ones.
 - A PHP# developer can see why a package is installed.
 - A PHP# developer can keep a registry's login outside the project.
 - A PHP# developer can keep several projects in one repository under one sharp.lock.
 - A PHP# developer can build, test, format and restore all of them at once.
 - A PHP# developer can use one project of a workspace from another.
 - A PHP# developer can write a library, whose public classes need no user in its own project.
 - A PHP# developer can install a library that has only a sharp.toml from a folder, git or an archive.
 - A PHP# developer can run every command from any folder inside a project.
 - A PHP# developer can split sharp.toml across several files.
 
 ## Build
 - A PHP# developer can check a project.
 - A PHP# developer can see the line of code each error is about.
 - A PHP# developer can state what a method or a constructor takes.
 - A PHP# developer can have the build refuse each call that doesn't show it meets that condition.
 - A PHP# developer can have a project's laws proven.
 - A PHP# developer can see the smallest value tried that breaks a law. (not built)
 - A PHP# developer can have the build refuse a method that reads a table and then writes it outside a transaction. (not built)
 - A PHP# developer can compile a project.
 - A PHP# developer can have a project checked and compiled again after each save.
 - A PHP# developer can format a project.
 - A PHP# developer can apply a project's fixes.
 - A PHP# developer can publish a project with only what the runtime reads.
 - A PHP# developer can publish an app as a container image, with no Dockerfile and no Docker.
 - A PHP# developer can push that image to a registry with the login Docker already keeps.
 - A PHP# developer can write that image to a file, or load it into a running Docker or Podman.
 - A PHP# developer can publish one image for several processor types.
 - A PHP# developer can set an image's name, tags, base image, ports, variables, labels and user in sharp.toml.
 - A PHP# developer can convert PHP files into PHP# files.
 - A PHP# developer can move a class into another namespace.
 - A PHP# developer can move every class of a namespace into another namespace.
 
 ## Run and test
 - A PHP# developer can build a project and run it.
 - A PHP# developer can choose the URL a web project listens on.
 - A PHP# developer can run the last build without building again.
 - A PHP# developer can run a lone file with no project around it.
 - A PHP# developer can keep a project running and restart it when a file changes.
 - A PHP# developer can run the tests an edit can reach, and see how many it skipped.
 - A PHP# developer can run all of a project's tests.
 - A PHP# developer can test an app against a real database or server.
 - A PHP# developer can be sure a test reaches nothing real that its test module doesn't bind.
 - A PHP# developer can have a test of two calls at once run in every order the calls can take. (not built)
 - A PHP# developer can make an outside service fail in a test. (not built)
 - A PHP# developer can have a test with a parameter run on many values that meet its `when` condition, and see the smallest value that fails. (not built)
 - A PHP# developer can run a list's map or filter on every core.
 - A PHP# developer can run a task from sharp.toml, after the tasks it depends on.
 - A PHP# developer can give a task arguments, with defaults and a list of allowed values.
 - A PHP# developer can set a task's folder and its environment variables.
 - A PHP# developer can run any installed package's program in a task, test-only packages included.
 - A PHP# developer can skip a task when nothing it reads or writes changed.
 - A PHP# developer can list the project's tasks with their descriptions.
 
 ## Data
 - A PHP# developer can add an empty migration.
 - A PHP# developer can apply a project's pending migrations.
 - A PHP# developer can print a key for the key ring SHARP_KEYS.
 
 ## Inspect
 - A PHP# developer can see a file's syntax tree.
 - A developer can write a highlighter from what each word of a file is.
 - A PHP# developer can see a file's outline.
 - A PHP# developer can see what a declaration is, by its name, and every use of it.
 - A PHP# developer can draw a machine's graph.
 - A PHP# developer can check the effects a project declares against what its tests ran.
 - A PHP# developer can inspect the configured extensions.
 - A PHP# developer can list the files sharp processes.
 - A PHP# developer can get shell completions.
```

### Precedent

- `[dependencies]`: pixi's, unchanged. Google's Chrome for Testing is one more registry, with a build for Linux and macOS, x86-64 and arm64.

### API

```diff
 - The commands `sharp --help` lists.
 - sharp.toml, the project's settings.
 - .sharp/, the compiled project the runtime reads.
+- `chrome = { chrome-for-testing = "^159" }` in `[dependencies]`. `sharp.lock` holds the version and the SHA-256 of each platform's archive.
+- `sharp add package chrome --chrome-for-testing`. Every other package command takes Chrome as it takes any other package.
+- `sharp publish` puts Chrome in `lib/chrome` beside the app's file. `sharp publish --container` also installs the Debian packages that Chrome's own `deb.deps` lists.
```

### Depends on

- What it uses today, and Google's Chrome for Testing downloads.

## sharp-runtime, `sharp/runtime`

### Capabilities

```diff
 - None yet. A PHP# developer reaches the library through a native build, which no released sharp makes yet.
```

### Precedent

- Swift's runtime, unchanged.

### API

```diff
 - PHP's functions, each answering as it does on PHP's engine: `string`, `number`, `math`, `bcmath`, `pcre`, `filter`, `format`, `pack`, `base64`, `child`, `stream`, `csv`, `date`, `process`, `hash`, `html`, `json`, `url`, `clock`, `file`, `network`, `random`, `resource`, `sort`, `ctype`, `mbstring`, `mt`, `var`, `ini`, `memory`, `version` and `array`.
 - PHP's `mixed` and `array`: `mixed` holds a value of any type, and an ordered array of them.
 - The values compiled code and these functions pass each other: `value` holds a `string`, a `List`, a `Map`, a `Set` and a closure, each one pointer to a counted object.
 - The functions compiled code calls: `value` joins and compares `string`s and builds and grows a `List`, a `Map` and a `Set`, `console` writes a line to standard output, or to PHP's output buffer when one is open, `record` writes the values a checked spec example claims, and `throw` names an exception's class, and ends the program on an exception no code catches, or when it has no memory left. `cycles` frees objects that only hold each other, and answers PHP's `gc_` functions. `builtin` holds PHP's functions as compiled code calls them.
 - The HTTP server, in `server`: `run` serves an `App`, such as a Rust function of a `Request` that returns a `Response`, over HTTP/1.1, and HTTP/2 on TLS. An app calls `flush`, `finish` and the rate limits while a request runs. php-http serves PHP's engine with it. `run_replaceable` serves it from a worker process, so the app's file can be replaced while it serves.
 - A native web program links `web`, which holds the library and the server, and calls `sharp_serve` with the function that answers a request. In such a program each function and each turn of a loop reads `sharp_ending`, and asks `sharp_request_ended` once it isn't 0, which ends a request past `request-timeout`, or one that allocates past `heap-hard-limit`.
+- `browser` starts the app's one Chrome in a process group of its own, sends it a message and gives back its answer, and gives a page's next event. It ends Chrome when the app ends.
```

### Depends on

- What it uses today.

## Related work

Decisions:

- `056-modules.md`: a class gets `Browser` through its constructor.
- `106-the-browser-runs-webassembly.md`: what runs in a visitor's browser. This design is the browser on the server.

Designs:

- `php-leaves-the-compiler/design.md`: the native build this is written for.
- `packages-in-other-languages/design.md`: the shape of a `[dependencies]` line, and the `lib/` folder.
- `a-page-runs-php-sharp-in-the-browser/design.md`: its `TestBrowser` clicks through the app's own pages in a test.

## Overlaps

- **Chrome and `Page`.** `TestBrowser` had a `TestPage` of its own and a Chrome that `sharp test` downloads. `Sharp.Browser` owns both now. `TestBrowser<Web>.open(path)` stays, and gives a `Page`. A project whose tests use it lists Chrome under `[feature.test.dependencies]`. That design changes with this one.

## Plan

1. Chrome as a dependency, and `browser` in the runtime.
2. Contexts, pages, locators, scripts, screenshots and PDFs.
3. Requests, recordings, the clock and `CdpSession`.
4. `TestBrowser` on top. One release turns on all four.

It starts once a native program runs tasks and classes.

## Verification

- **Library:** each call has a test on a page the test serves itself, in `sharp/bin/native-program`, on Linux and macOS. Each passes.
- **Install:** `sharp restore` in a project with the line, then again offline: both exit 0. A changed archive is refused by its SHA-256.
- **Runtime:** `kill -9` of the app leaves no Chrome process 2 seconds later. A page sent to `chrome://crash` throws, and another open page still answers.

## Done when

- On Linux and macOS, the invoice of `## UX` is a PDF of one A4 page with the order's number in its text, and the program under `### API` gives the prices and a full-page PNG.
- An image from `sharp publish --container` prints the same PDF, with no Node or Bun in it.
- 100 pages, each opened as a new visitor, drawn and photographed, take no longer than Playwright takes with the same Chrome on the same machine.
- Every browser call constructor's `src/capture` makes has its call in `Sharp.Browser`, shown as a list of both.

## Revisions

- 1: the first.
