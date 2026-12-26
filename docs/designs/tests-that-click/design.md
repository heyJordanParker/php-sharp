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

- **Time:** 0.5 to 0.7 s, and up to 0.95 s with Chrome's start.
- **The report:** `## Architecture` has three of its strategies. The fourth, another engine, is slower here.
- **A browser:** Chrome lays the page out and takes each press itself.

On 12-23:

> and another for "Absurdly fast tests" which covers our test suites; we want to be able to run 10,000 tests in <5 seconds and full integration suite tests in <30 seconds)

- 10,240 tests that click took 13.1 s, so 10,000 within 5 s is not reached.

## Related requests

- **12-24:** "there's ONE correct way to do shit & agents don't have to use nuance to pick." So `TestBrowser` alone tests a page, and it decides how a page is kept.

## Problem

An agent changes the cart and wants to know that a visitor can still pay. PHP# has no test that clicks. So the agent writes TypeScript for Playwright, where 1,024 such tests take 36 to 38 s, too long for every edit.

### Cause

Each test opened a new visitor in Chrome, with a load over the network, and each press waited for Chrome's next frame.

**Root cause:** the design took a visitor of the browser as the unit of a test, as Playwright's end-to-end tests do. A test needs only an app, a clock and an empty page to be alone.
**Also causes:** each call of `Sharp.Browser` sends several messages to Chrome.
**Proof:** the same visit in the same Chrome, with pages that stay, in `### Its cost`.
**Decided by:** the PHP# orchestrator.

## Why

An agent learns with every save whether a visitor can still pay.

## Goal

"If playwright would take 30 seconds, I want us to take 0.5 seconds. With a browser."

## Current state

`TestServer<Web>` answers a request in the test's process. No test runs a page's code.

## Solution

`TestBrowser<Web>` runs the app's pages in Chrome, in the same `sharp test` as every other test. A few pages stay open for the whole run, and each test gets one of them empty. Each call is one message to the page, and no wait takes real time.

## User's perspective

- **They can** test the app as a visitor uses it, in PHP#, after each edit.
- **They no longer** need Playwright, a started server or a guessed wait.
- **Stays:** every other test.
- **They give up** about 280 MB of disk, for Chrome.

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

3. They open the picture, and fix the empty button.
4. A page that asks another company's server fails too:

```text
failed CartTests.aVisitorPays (15 ms)
  tests/CartTests.sharp:4: the page asks https://maps.example.com, which is not the app. Answer it with page.route.
```

`new TestBrowser<Web>(clock: clock)` takes the test's `FakeClock`, and the open page follows each `clock.advance`.

UX.md: the two messages go under `Run the tests` of `sharp/mago/UX.md`. Their texts are new to him.

## Architecture

```diff
  sharp test
+   Chrome, started as the command starts, while the project builds
+     pages that stay for the whole run, three for every four processors, up to four in one Chrome
    a test process, one for each processor
      a test, its services from the test module
-       TestServer ─▶ the app ─▶ HTML
+       TestBrowser
+         takes a page nobody uses, and gives it back empty
+         the app, in the test's process, answers what that page asks
+         the test's FakeClock and FakeRandom ─▶ the app and the page
+         one message for each call ─▶ the driver in the page, which answers once the page is at rest
```

- **A test is alone because everything it can write is its own:** a new app, an emptied document, and its own clock, random numbers, cookies and storage.
- **A page that runs PHP# alone keeps its Chrome page.** Its state is its WebAssembly module, new for each test. A package of npm leaves state in the page itself, so such a page gets a new frame for each test. The build knows which pages those are.
- **Chrome itself takes each press and key,** and finds what lies at the element's place. So a covered button fails the test, and focus and hover are Chrome's own.
- **Chrome draws no frame,** and still lays the page out for each press. It draws one for a failed test's picture, and when an observer waits for one.
- **Each call ends when the page has nothing left to do,** as `a-program-opens-pages-in-chrome/design.md` defines it. So `fill` ends when the search results stand there, and the clock moved by those 300 ms alone.
- **The page's requests go to the test that holds it.** The test process answers each with that test's app, and adds the visitor's cookies, which Chrome never stores.

### Its cost

1,024 whole tests take 0.51 to 0.71 s on Linux with 16 cores, and 0.67 to 0.95 s with the start of a cold Chrome. Pages with a package of npm take 0.67 to 1.46 s. Beside heavy other work they took 3.2 and 3.8 s, and Playwright 36.1 s. A script stood in for the PHP# app, so its own time is not in the numbers. [measured.md](measured.md) has every run.

The five questions:

1. Yes, Playwright, whose component tests keep a page, with `reuseContext`.
2. Yes. `Sharp.Browser` stays Playwright's library.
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

```diff title="docs/decisions/119-a-browser-test-keeps-the-page.md"
+# 119. A browser test keeps the page
+
+Agents run browser tests after each edit, so these have to be fast. Chrome's pages stay open for a whole run, and each test gets one emptied, with its own app, visitor and clock.
+
+Rejected: a new visitor of the browser for each test. It is seven to ten times slower.
+
+Rejected: events made by a script in place of Chrome's own input. A script presses a button that no visitor can reach.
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
- Every test keeps the page. Playwright does it for component tests.
- A check reads the page once, because the call before it ended at rest.
- A picture stands in place of a second try, a recording and a trace.

### API

```diff
+ TestBrowser<TFront>    new TestBrowser<Web>(clock, random, options), each with a default
+                        open(path) gives the library's Page
```

By default the clock is a `FakeClock` at 1 January 2000, 00:00 UTC, as .NET's `FakeTimeProvider` starts, and `Random` a `FakeRandom` seeded with the test's name.

**The app and the page read the test's one `FakeClock`,** so an offer that ended on the page has ended in the app.

### Depends on

- Sharp.Browser, for `Page` and its `ContextOptions.reuse`. Sharp.Testing, for `FakeClock`, `FakeRandom` and `ExpectationFailed`. Sharp.Net, for the app's `Routes`.

## Related work

Decisions: none that stand today.

Designs, both first: `a-program-opens-pages-in-chrome/design.md` brings `Page`, its driver and `reuse`. `a-page-runs-php-sharp-in-the-browser/design.md` brings the pages worth clicking.

## Overlaps

`sharp/browser-testing` owns `TestBrowser`. The page design had it in `Sharp.Testing`, which would bring Chrome to every app.

## Verification

- **Alone:** 2,000 tests in a random order on 24 pages. Each finds no cookie, stored value, field, scroll position, focus or order of another, and then writes all of them. The same with a package of npm.
- **A press is real:** a button under a sheet fails and names the sheet. One outside the screen, and one that shows on hover, are pressed.
- **At rest:** `isVisible` right after `fill`, with an answer that takes 200 real ms, is true 1,000 times in a row.
- **Drawn when needed:** a list that loads more rows as its end comes into view does so.
- **A countdown:** after ten calls, an offer that ends in five minutes is still open.

## Done when

- `sharp test` runs the test of `## UX` on Linux and on macOS, and prints each message above for its cause.
- 1,000 such tests of a real PHP# app end within 0.5 s after the build on the Linux host, in the best of five runs, and take at most a sixtieth of Playwright's time in the same minute.
- They pass 10 times in a row at a load of three times the processors.

## Revisions

- 5: shaped again from what a test needs to be alone.
- 2 to 4: a package of its own.
