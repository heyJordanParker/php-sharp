# A PHP# test clicks through the app in a real browser, as fast as a unit test

## Request

The language owner, 12-26, on revision 4, whose 1,024 tests took 5.3 and 7.5 s:

> Not fast enough.
>
> Dive into those & find everything & every strategy we can use to cut those down: [millisecond-browser-testing-report.md]
>
> I want people to think our browser tests are unit tests because of how fast thy run.
>
> If playwright would take 30 seconds, I want us to take 0.5 seconds. With a browser.
>
> No cute dodging of the requirements. I want raw speed.

- **0.5 seconds:** 0.20 to 0.27 s for 1,024 tests, a new page each. Playwright took 36.1 and 38.1 s.
- **Where it falls short:** a page whose code is React took 1.5 to 3.1 s for 1,024 tests on the busy host. That is 12 to 25 times as fast as Playwright, and he asked for 60.
- **Every strategy:** [strategies.md](strategies.md) has each one of the report, with its test and its outcome.
- **With a browser:** PHP#'s own engine lays the page out, finds what a press meets, and runs the page's code.

On 12-23:

> and another for "Absurdly fast tests" which covers our test suites; we want to be able to run 10,000 tests in <5 seconds and full integration suite tests in <30 seconds)

- 10,240 tests that click take 1.7 s.

## Related requests

- **12-24:** "there's ONE correct way to do shit & agents don't have to use nuance to pick." So a test has one browser and names none.

## Problem

An agent changes the cart and wants to know that a visitor can still pay. PHP# has no test that clicks. So the agent writes TypeScript for Playwright, where 1,024 such tests take 36 to 38 s, too long for every edit.

### Cause

Each test opened a new visitor in Chrome, with a load over the network, and each press waited for Chrome's next frame.

**Root cause:** the design took Playwright's browser as given. An app's own page needs neither Chrome nor a process beside the test.
**Proof:** the same test takes 2.2 to 4 ms of processor time in an engine inside the test, its new page included.
**Decided by:** the PHP# orchestrator.

## Why

An agent learns with every save whether a visitor can still pay.

## Goal

"If playwright would take 30 seconds, I want us to take 0.5 seconds. With a browser."

## Current state

`TestServer<Web>` answers a request in the test's process. No test runs a page's code.

## Solution

`TestBrowser<Web>` opens the app's page in PHP#'s own browser engine, inside the test's process. Each test has its own app, page, visitor and clock. No wait takes real time. A page with a package of npm opens there too.

## User's perspective

- **They can** test the app as a visitor uses it, in PHP#, after each edit.
- **They no longer** need Playwright, a started server or a guessed wait.
- **They give up** 65 MB on the disk, for the engine and its JavaScript.

## UX

They add the package with `sharp add package sharp/browser-testing --feature test`. The cart of the Problem has a search that starts 300 ms after typing, and a message that goes after 5 seconds:

```csharp title="tests/CartTests.sharp"
[Test]
public async void aVisitorPays()
{
    using page = await new TestBrowser<Web>().open("/cart");
    await page.getByLabel("Search").fill("lamp");              // ends when the results stand there
    await page.getByRole(Role.Button, "Add Lamp").click();
    await page.getByLabel("Card").fill("4242 4242 4242 4242");
    await page.getByRole(Role.Button, "Pay").click();
    Expect.that(await page.getByText("Thank you").isVisible());
}
```

1. They run `sharp test`. It passes.
2. An edit removes the button's text. The test fails at once, without 30 real seconds:

```text
failed CartTests.aVisitorPays (18 ms)
  tests/CartTests.sharp:8: no button "Pay". The page has the buttons "Back" and "".
  the page: .sharp/tests/CartTests.aVisitorPays.png
```

3. They open the picture, and fix the button.
4. A page that asks another company's server fails too:

```text
failed CartTests.aVisitorPays (15 ms)
  tests/CartTests.sharp:4: the page asks https://maps.example.com, which is not the app. Answer it with page.route.
```

5. Their checkout loads a payment company's script. The test answers it with `page.route`, and that script runs in the page.

`new TestBrowser<Web>(clock: clock)` takes the test's `FakeClock`, and the open page follows each `clock.advance`.

UX.md: the two messages go under `Run the tests` of `sharp/mago/UX.md`. Their texts are new to him.

## Architecture

```diff
  sharp test
    a test process, one for each processor
      a test, its services from the test module
-       TestServer ─▶ the app ─▶ HTML
+       TestBrowser
+         the app, in the test's process
+         a page of the browser engine, in the test's process
+         the test's FakeClock and FakeRandom ─▶ the app and the page
```

- **The page's code runs in the test,** PHP# compiled for the machine, or JavaScript in a new world for each test. A click calls its handler, and the handler's request goes straight to the test's app.
- **Each `open` asks the test's app and lays out a new page.** A signed-in visitor or a sold-out lamp gets what the app gives them.
- **A run keeps only what no test can change:** the fonts, the parsed style sheets, and the compiled script of a package.
- **A press is the engine's:** it finds what lies at the element's place, then moves the focus and sends each event..
- **What the engine lacks fails the test by name,** as `a-program-opens-web-pages/design.md` defines it. `new TestBrowser<Web>(browser: new ChromeBrowser(...))` runs that one test in Chrome.
- **Each call ends when the page has nothing left to do,** by that design's rule. So `fill` ends when the search results stand there.

### Its cost

```text
a new page for each test         1,024 tests          10,240 tests   beside
PHP#'s engine, a PHP# page       0.20 to 0.27 s       1.7 s          load 20 to 48
PHP#'s engine, a React page      1.5 to 3.1 s         not run        load 58 to 80
Playwright, 32 workers           36.1 and 38.1 s                     load 30 to 61
```

Linux, 16 cores. 1,024 React tests take 10 to 14 processor seconds. The app and a PHP# page's own code were stand-ins in Rust. Nothing ran on a Mac. [measured.md](measured.md) has every run.

The five questions:

1. Yes, Playwright.
2. Yes. `Sharp.Browser` owns the engine and the calls.
3. The app, the visitor, the time and the document of one test, which end with it.
4. Yes, once the page and the app read one clock.
5. Yes, `open`.

Two Decisions, new:

```diff title="docs/decisions/114-a-test-owns-the-time-of-its-page.md"
+# 114. A test owns the time of its page
+
+A test that waits for real time is slow, and fails on a busy machine. The app and its page read the test's one `FakeClock`, and a call ends when the page is at rest on it.
+
+Rejected: asking the page again until a limit, as Playwright does. A slow machine turns a good test red.
```

```diff title="docs/decisions/119-a-test-of-a-page-runs-in-its-own-process.md"
+# 119. A test of a page runs in its own process
+
+Agents run browser tests after each edit, so these have to be fast. The page, its code and the app live in the test's process, on PHP#'s browser engine.
+
+Rejected: Chrome for every test, whose own layout and input take eleven milliseconds. Pages kept between tests, because no rule finds all that a test changed in one.
```

## Sharp.Browser.Testing, `packages/browser-testing`

A PHP# library of its own, published as `sharp/browser-testing`, with its four Module files. It solves one problem: testing an app's pages.

### Capabilities

```diff
+# Sharp.Browser.Testing
+
+- A PHP# developer can test a page by clicking through it in a real browser. (not built)
+- A PHP# developer can see the page as it was when a test failed. (not built)
```

### Precedent

Playwright for .NET, whose test classes come in packages of their own beside the library.

Deviations:

- The app runs inside the test. Playwright starts it as a program that all tests share.
- No program runs beside the test.
- A check reads the page once, because the call before it ended at rest.
- A picture stands in place of a second try, a recording and a trace.

### API

```diff
+ TestBrowser<TFront>    new TestBrowser<Web>(clock, random, browser, options), each with a default
+                        open(path) gives the library's Page
```

By default the clock is a `FakeClock` at 1 January 2000, 00:00 UTC, as .NET's `FakeTimeProvider` starts, and `Random` a `FakeRandom` seeded with the test's name. The browser is `SystemBrowser`.

**The app and the page read the test's one `FakeClock`,** so an offer that ended on the page has ended in the app.

### Depends on

- Sharp.Browser, for `Page` and the engine. Sharp.Testing, for `FakeClock`, `FakeRandom` and `ExpectationFailed`. Sharp.Net, for the app's `Routes`.

## Related work

Decisions: none that stand today.

Designs, both first: `a-program-opens-web-pages/design.md` brings `Page` and the engine. `a-page-runs-php-sharp-in-the-browser/design.md` brings the pages worth clicking.

## Overlaps

- **`TestBrowser` and what `open` gives.** `sharp/browser-testing` owns it, and `open` gives the `Page` of `Sharp.Browser`. `a-page-runs-php-sharp-in-the-browser/design.md` had a `TestPage` with other names, and loses it.
- **`fits` and `atEveryWidth`.** `a-page-fits-every-screen/design.md` has them, as `ScreenProof` in this same package.

## Verification

- **Alone:** 2,000 tests in a random order. Each finds no cookie, stored value, field, scroll position, focus or order of another, and then writes all of them.
- **A press is real:** a button under a sheet fails and names the sheet. One outside the screen, and one that shows on hover, are pressed.
- **At rest:** `isVisible` right after `fill`, with an answer that takes 200 real ms, is true 1,000 times in a row.
- **Drawn when needed:** a list that loads more rows as its end comes into view does so.
- **A countdown:** after ten calls, an offer that ends in five minutes is still open.

## Done when

- `sharp test` runs the test of `## UX` on Linux and on macOS, and prints each message above for its cause.
- 1,000 such tests of a real PHP# app end within 0.5 s after the build on the Linux host, beside other work. 10,000 end within 5 s.
- Beside Playwright's 32 workers on the same app, in the same minute, they take at most a sixtieth of the time.
- With React on the page, 1,000 take at most 14 processor seconds.
- They pass 10 times in a row at a load of three times the processors.

## Revisions

- 7: a new page for each test, and JavaScript in the engine. Refused in 6: pages kept between tests, and Chrome for npm.
