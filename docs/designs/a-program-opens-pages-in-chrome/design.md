# A PHP# program opens web pages in a real browser on the server

## Request

The language owner, 12-25:

> right now php# can't natively render a browser on the backend

- `Sharp.Browser`, a package PHP# publishes. PHP# code drives Chrome itself, with no Node, Bun or other package between them.

> how would that work & what is a good precedent

- `## Architecture`. The Precedent is Playwright.

> shape this & propose

- This design, then its Proposal.

## Related requests

- **12-24, on npm packages:** "The point is I dind't expect to RUN a bun process." No JavaScript program runs beside the app here. Chrome is the only other program.
- **12-24:** "we'd implement a second package system??" and "I definitely don't want us to be creating custom adapters & shit per framework." Chrome installs as every other dependency does, and nothing in `sharp` knows it is a browser.
- **12-24:** "I want to write full stack apps on php# end to end, natively". And on npm components, "No SSR for them then": a page opened here renders none for the app.

## Problem

A server program has to open a page as a visitor sees it: to save it, to photograph it, or to print an invoice as a PDF. PHP# can start a program and read its output, and can't hold a conversation with a browser.

Constructor's library is PHP#, and its design says of the part that saves web pages: "It stays TypeScript, because it drives Chrome." That part is 3,141 lines, and runs under Bun.

## Why

An app that needs a browser is written whole in PHP#, with the build checking the code that drives it.

## Goal

"full stack apps on php# natively"

## Current state

`Process.run` can start Chrome once, for one screenshot or PDF of one address. Nothing can click, wait, or read the drawn page.

## Solution

`Sharp.Browser` opens pages in a headless Chrome. The app adds the package `sharp/browser`, which brings its Chrome. One Chrome serves the whole app, and each page is a visitor of its own.

## User's perspective

- **They can** open any address or their own view, wait for it, read it, click, type, run a script in it, answer or refuse its requests, take a screenshot, and print a PDF.
- **They no longer** need a TypeScript program, Node or Bun for that.
- **Stays:** an app without the package.
- **They give up** about 520 MB in the image of an app with the package, and about 100 MB of memory for each open page. A script that runs inside a page is JavaScript. Firefox and Safari's engine are not driven.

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

UX.md: none. "Installed" is the line every package prints.

## Architecture

```diff
  app (PHP#)
- Process -> Bun -> Playwright's Node code -> Chrome -> files -> app
+ Sharp.Browser      Page, Locator, Route: what to do, when to wait. PHP# alone
+   Process            starts Chrome, and holds its pipe
+   ClientWebSocket    one connection for each of the app's threads
+     Chrome           draws. One process per site, started with the app's first page
```

- **No part of `sharp` or `sharp-runtime` knows a browser.** `Process.start` and the WebSocket client that live connections bring do it all.
- **One Chrome per app, though a web app builds its services once per thread.** The first page of any thread starts it, and holds a file only one thread can create. Chrome writes its address beside that file, and the other threads connect there. Chrome sends each answer to the connection that asked.
- **It never outlives the app.** Chrome ends when the pipe that `Process.start` holds closes, so also after `kill -9`. When Chrome dies, its open pages throw `BrowserClosedException`, and the next page starts it again.
- **The address answers this machine alone,** and holds a random id. Puppeteer connects the same way.
- **Each `newContext` is a visitor of its own** inside that Chrome: cookies, storage, size, language, time zone and proxy. `newPage` on the browser makes both, and disposing the page ends both.
- **With the sandbox on,** a break-in through a page stays in a process that reads no file and no key of the app. A page can still ask for addresses inside the network, as in Playwright. `proxy` and `route` decide what it reaches.
- **Its cost:** a page drawn and photographed as a new visitor takes 47 ms on a Linux server. `prototype/measured.md` holds every run.

The five questions:

1. Playwright is the one Precedent.
2. pixi's stays `sharp`'s, and gives the platform table.
3. The work needs one Chrome, its address, and which page each message belongs to. Chrome keeps the first two, and the library the pages.
4. Today's Architecture supports it once a native program holds a WebSocket. Nothing is written for PHP's engine, which goes.
5. An element has one way to be found and one call per action.

Decision, new:

```diff title="docs/decisions/110-a-browser-on-the-server-is-chrome.md"
+# 110. A browser on the server is Chrome
+
+A PHP# program on the server opens web pages, and they have to look and work as a visitor's do. PHP# drives Chrome in its own process, sandboxed, by the DevTools protocol, modelled on Playwright.
+
+Rejected: Servo, a browser engine in Rust that could be linked into the app. It passed 68% of the web platform tests on 12-25, and a crash or a break-in would be inside the app.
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

- PHP# speaks to Chrome itself. There a Node program does.
- Only Chrome is driven. Its Firefox and WebKit are builds that Playwright patches.
- `Browser` is a service of the app, and Chrome starts with the first page. There the app calls `launch`.
- A page is acted on through a `Locator` alone, as its docs advise.
- `evaluate<T>` checks the answer against `T`, as `Json.parse<T>` does.
- Chrome's sandbox is on. There it is off.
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
+- A PHP# developer can list a package for one platform alone. (not built)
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

- `[dependencies]`: pixi's. `[target.<platform>.dependencies]` is pixi's own table, which `sharp.toml` had left out.

### API

```diff
 - The commands `sharp --help` lists.
 - sharp.toml, the project's settings.
 - .sharp/, the compiled project the runtime reads.
+- `[target.linux-64.dependencies]`, and the same for `linux-aarch64`, `osx-64` and `osx-arm64`: packages for that platform alone. `sharp.lock` pins each platform's archive by its SHA-256, as it pins every archive.
+- `Process` finds the programs of installed packages by their name, as `sharp task` does. `sharp publish` puts them in `lib/` beside the app's file, where conda-forge's libraries already go.
```

### Depends on

- What it uses today.

The package's `sharp.toml` lists, for each platform, Chrome's archive by its `url`, and by `conda` the libraries that Chrome's own list names. With them Chrome drew a page in a bare `debian:trixie-slim`.

## Related work

Decisions: `056-modules.md`, and `106-the-browser-runs-webassembly.md`, which is about a visitor's browser.

Designs:

- `packages-in-other-languages/design.md`: the shape of a `[dependencies]` line, conda-forge, and the `lib/` folder.
- `php-sharp-packages/design.md`: the registry `sharp/browser` is published to. Until it is there, `sharp add package` takes it from git.
- The design of live connections: `ClientWebSocket`.
- `a-page-runs-php-sharp-in-the-browser/design.md`: its `TestBrowser` clicks through the app's own pages in a test.

## Overlaps

- **Chrome and `Page`.** `TestBrowser` had both of its own. `Sharp.Browser` owns them now, and `TestBrowser<Web>.open(path)` gives its `Page`. A project whose tests use it lists `sharp/browser` under `[feature.test.dependencies]`.

## Plan

1. `[target.<platform>.dependencies]`, and `Process` finds a package's program.
2. Contexts, pages, locators, scripts, screenshots and PDFs.
3. Requests, recordings, the clock and `CdpSession`.
4. `TestBrowser` on top. One release turns on all four.

It starts once `ClientWebSocket` is on `master`, and ships in the first release after the one that deletes PHP's engine. Every PHP# app is native from that one on. So constructor's 3,141 lines of TypeScript end with this release.

## Verification

- **Library:** each call has a test on a page the test serves itself, in `sharp/bin/native-program`, on Linux and macOS. 
- **Install:** `sharp restore` in a project with the package, then again offline: both exit 0. A changed archive is refused by its SHA-256.
- **Chrome:** `kill -9` of the app leaves no Chrome process 2 seconds later. A page sent to `chrome://crash` throws, and another open page still answers. A web app of 32 threads runs one Chrome.
- **Sandbox:** in Docker as root, and as a user with Docker's own profile, the first page throws `BrowserSandboxException`. With the profile it names, the page opens.

## Done when

- On Linux and macOS, the invoice of `## UX` is a PDF of one A4 page with the order's number in its text, and the program under `### API` gives the prices and a full-page PNG.
- An image from `sharp publish --container` prints the same PDF, with no Node or Bun in it.
- 100 pages, each opened as a new visitor, drawn and photographed, take no longer than Playwright takes with the same Chrome on the same machine.
- Every browser call constructor's `src/capture` makes has its call in `Sharp.Browser`, shown as a list of both.

## Revisions

- 1: the first.
- 2: Chrome is a dependency of a PHP# package, nothing in the runtime knows a browser, and the sandbox is on.
