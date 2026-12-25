# A PHP# test clicks through the app in a real browser, absurdly fast

## Request

The language owner, 12-25:

> I want to have absurdly fast E2E tests. This thing needs to literally FLY.
>
> separate work goes in separate threads

> why aren't the 3 other tasks defined?

- This is one of the three. `### Its cost` has the time of 1,000 tests, and `## Architecture` how a wait costs none.

On 12-23:

> and another for "Absurdly fast tests" which covers our test suites; we want to be able to run 10,000 tests in <5 seconds and full integration suite tests in <30 seconds)

- `## Done when` holds the 30 seconds, for 1,000 tests that click.

## Related requests

- **12-24, on tests over many values:** "just make sure it's fast, of course", and "there's ONE correct way to do shit & agents don't have to use nuance to pick." So a page is tested in one way, by `TestBrowser`.

## Problem

An agent changes the cart and wants to know that a visitor can still sign in, fill it and pay. PHP#'s `TestServer` gives the HTML and clicks nothing. So the agent writes TypeScript for Playwright, starts the app beside it, and waits.

Such a test is slow. A search that starts 300 ms after typing and a message that goes after 5 s take 5.3 s of it, and a missing button takes Playwright's 30 s to fail. On a busy machine a test that passed fails, and nobody knows why.

## Why

An agent learns in one save whether a visitor can still pay, and a red test always means that the app is broken.

## Goal

"we want to be able to run 10,000 tests in <5 seconds and full integration suite tests in <30 seconds"

## Current state

`TestServer<Web>` answers a request in the test's process. No test runs a page's code.

## Solution

`TestBrowser<Web>` opens the app in Chrome, in the same `sharp test` as every other test. Each test has an app, a visitor and a clock of its own. The page's time is the test's `FakeClock`, so no wait takes real time and no test depends on how busy the machine is.

## User's perspective

- **They can** test the app as a visitor uses it, in PHP#.
- **They no longer** need Playwright, a second language, a started server or a guessed wait.
- **Stays:** every other test, and `TestServer`.
- **They give up** about 280 MB on each machine that runs such tests, for Chrome.

## UX

The cart from the Problem. They add the package for tests alone, with `sharp add package sharp/browser-testing --feature test`. The cart has a search that starts 300 ms after typing, and a message that goes after 5 seconds:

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

1. They run `sharp test`. It passes, and prints the line it prints today.
2. An edit removes the button's text. The test fails at once, without 30 real seconds:

```text
failed CartTests.aVisitorPays (41 ms)
  tests/CartTests.sharp:8: no button "Pay". The page has the buttons "Back" and "".
  the page: .sharp/tests/CartTests.aVisitorPays.png
```

3. They open the picture, see the empty button, and fix it.
4. A page asks another company's server for a map. The test stops, because nothing real is reached by mistake:

```text
failed CartTests.aVisitorPays (38 ms)
  tests/CartTests.sharp:4: the page asks https://maps.example.com, which is not the app. Answer it with page.route.
```

A test tries time as it does today, and the open page follows:

```csharp
const clock = new FakeClock(Instant.parse("2026-12-25T10:00:00Z"));
using page = await new TestBrowser<Web>(clock: clock).open("/offer");
clock.advance(Duration.ofDays(30));
Expect.that(await page.getByText("This offer has ended").isVisible());
```

UX.md: the two messages go under `Run the tests` of `sharp/mago/UX.md`. He asked for the tests, and the texts are new to him.

## Architecture

```diff
  sharp test
    a test process, one for each processor
      a test, its services from the test module
-       TestServer ─▶ the app ─▶ HTML
+       TestBrowser
+         the app, on an address of this machine that this test alone has
+         a visitor of its own ─▶ Chrome ─▶ that address
+         the test's FakeClock and FakeRandom ─▶ the app and the page
```

- **The app is a new one for each test,** built as `TestServer` builds it, with the test module's services. So no test sees the orders of another, and all of them run at once.
- **It has a real address,** which answers this machine alone, because a live list needs a connection.
- **Each call ends when the page is at rest,** which `a-program-opens-pages-in-chrome/design.md` defines: for one second of the page's time nothing changed and no request was open. Chrome skips that second. So `fill` runs the 300 ms, sends the search and shows its results, and `isVisible` after it reads them. Reading moves no time.
- **The test processes share the Chromes,** as the threads of an app do, and `sharp test` ends them.
- **An edit to a page of `Web` reruns the tests that open `Web`,** as an edit does today.

### Its cost

[prototype/tests.mjs](prototype/tests.mjs) runs whole tests. Each starts an app on an address of its own, opens a page of 100 cards as a new visitor on a clock of its own, types into the search, reads its result, clicks Pay and reads the message. Each call waits for the page's rest. Linux, 32 processors, 32 tests at once:

```text
load of the machine     one test, alone     1,000 tests
7 to 39                 50 to 65 ms         6.1 s, 9.0 s, 10.7 s
45 to 70                69 ms               17.8 s, 17.9 s
```

So 1,000 tests fit his 30 seconds, also on a busy machine. The app was a stand-in in Bun, since PHP# has no page to click yet.

The five questions:

1. Yes, Playwright's own tests, with the app inside the test as ASP.NET Core's `WebApplicationFactory` has it. The second is `TestServer`'s Precedent today.
2. Yes. `Sharp.Browser` stays Playwright's library, and the tests stand beside it.
3. The app, the visitor and the time of one test. Each stands in the test and ends with it.
4. Yes, once the page and the app read one clock, which `a-program-opens-pages-in-chrome/design.md` brings.
5. Yes. `open` starts all of it.

Decision, new:

```diff title="docs/decisions/114-a-test-owns-the-time-of-its-page.md"
+# 114. A test owns the time of its page
+
+A test of a page that waits for real time is slow, and fails on a busy machine. The app and its page read the test's one `FakeClock`, and a call ends when the page is at rest on it.
+
+Rejected: asking the page again until a limit, as Playwright does. A missing button costs the whole limit, and a slow machine turns a good test red.
+
+Rejected: running a failed test again. It hides which one is wrong.
```

## Sharp.Browser.Testing, `packages/browser-testing`

A PHP# library of its own, published as `sharp/browser-testing`, with its four Module files. It solves one problem: a test of an app's pages. `Sharp.Browser` opens pages for a running app and knows no test.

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

- The app runs inside the test, where Playwright starts it as a program and shares it between all tests.
- A check reads the page once, because the call before it ended at rest. There a check asks again until a limit.
- No second try of a failed test, no recording and no trace. The picture and the same failure on each run take their place.

### API

```diff
+ TestBrowser<TFront>    new TestBrowser<Web>(clock, random, options), each with a default
+                        open(path) gives the library's Page
```

The default clock is a `FakeClock` at 1 January 2000, 00:00 UTC, and the default `Random` a `FakeRandom` seeded with the test's name.

**The test's `FakeClock` is the one clock,** and moves by what the page waited. The app reads the same clock, so an offer that ended on the page has ended in the app.

**A failure is the same on every machine and on every day.** The first time is that of .NET's `FakeTimeProvider`. A test of the last day of a month passes a clock that stands there.

### Depends on

- Sharp.Browser, for `Page`. Sharp.Testing, for `FakeClock`, `FakeRandom` and `ExpectationFailed`. Sharp.Net, for the app's `Routes`.

## Related work

Decisions: `103-a-check-reads-the-app.md` stays as it is.

Designs:

- `a-program-opens-pages-in-chrome/design.md` brings `Page`, and comes first.
- `a-page-runs-php-sharp-in-the-browser/design.md` brings the pages worth clicking. It comes first too.
- `a-page-fits-every-screen/design.md` builds on this one.

## Overlaps

- **`TestBrowser`.** `sharp/browser-testing` owns it. The page design had it in `Sharp.Testing`, with a `TestPage` of its own, and loses both. The core library can't hold it, since it would bring Chrome to every app.

## Verification

- **Alone:** 32 tests that each add an order and count them, at once: each counts one.
- **At rest:** `isVisible` right after `fill`, on a page with a live list, whose search starts after 300 ms and is answered after 200 real ms: true 1,000 times in a row, at a load of three times the processors.
- **Never at rest:** a page with a countdown that changes each second. `click` ends after 30 seconds of the test's clock, and the test passes.
- **Days:** the same failing test, run with the machine's date on two days: one text and one picture.
- **Missing:** a test for a button that isn't there fails within 1 second, and names the buttons there are.
- **Outside:** a page that asks another address fails the test, and nothing leaves the machine.

## Done when

- `sharp test` runs the test of `## UX` on Linux and on macOS, and prints each message above for its cause.
- 1,000 such tests, each with its own app and visitor, end within 30 seconds on the Linux host with 32 processors, with the load beside the time, and sooner than Playwright's 32 workers on the same app.
- The same 1,000 pass 10 times in a row while other work holds the machine at three times its processors.

## Revisions

- 2: a call ends when the page is at rest, so a search that starts late is read without a wait. The tests are a package of their own, each starts at one fixed time, and the times are of whole tests.
- 1: the first. The page design had `TestBrowser` before.
