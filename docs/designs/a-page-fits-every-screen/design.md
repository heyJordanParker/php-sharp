# A PHP# test proves that a page fits every screen

## Request

The language owner, 12-25, with [a post](https://x.com/zack_overflow/status/2102579550496682307) in which an agent writes a game's layout as a pure function and proves that no two icons overlap on any screen:

> formal screen verification sounds fantastic for our own UI framework; see how it matches & how we can do that in your proposal

- `## Architecture` has how it matches.

> We also need the screen validation from the tweet I sent earlier.
>
> separate work goes in separate threads

- This design holds that alone.

> why aren't the 3 other tasks defined?

- This is one of the three.

## Related requests

- **12-24:** "tests basically start supporting our conditions?" and "yeah, that's fine". A test with a parameter puts made up names on the page, and this proves the page fits with each.
- **12-25:** "I want to have absurdly fast E2E tests." `### Its cost` has the time.

## Problem

An agent builds a page and looks at it on a phone and on a laptop. It is broken between them, and a customer finds that.

One case: I had a page written to look right, with a side bar, a header and cards. Its menu button was off the screen from 320 to 462 pixels, and again from 640 to 702.

## Why

A person no longer checks a page at each size, and an agent can't call a broken page done.

## Goal

"full stack apps on php# natively"

## Current state

Nothing in PHP# reads a drawn page. An agent takes a few screenshots and judges them.

## Solution

`page.fits()` lays the page out at every width from 320 to 2560 pixels and checks four rules at each. A page has only 2,241 whole widths there, so checking all of them is the proof.

## User's perspective

- **They can** prove that a page fits every width, and prove a rule of their own at every width.
- **They no longer** compare screenshots to find where a page breaks.
- **Stays:** taste. A page can fit and look bad, so a person still sees it.

## UX

The page from the Problem:

```csharp title="tests/MenuTests.sharp"
[Test]
public async void theMenuFits()
{
    using page = await new TestBrowser<Web>().open("/orders");
    await page.fits();
}
```

1. They run `sharp test`. It fails, and names the button, the widths and a picture:

```text
failed MenuTests.theMenuFits (612 ms)
  tests/MenuTests.sharp:5: the button "Menu" is outside the screen from 320 to 462 and from 640 to 702 pixels
  the page at 320 pixels: .sharp/tests/MenuTests.theMenuFits.png
```

2. They open the picture, change the class, and it passes.
3. The page has a rule of its own, that the total stays above the button:

```csharp
await page.atEveryWidth(() =>
    page.getByText("Total").boundingBox().bottom <= page.getByRole(Role.Button, "Pay").boundingBox().top);
```

UX.md: the message above goes under `Run the tests` of `sharp/mago/UX.md`. He asked for the check, and the text of the message is new to him.

## Architecture

```text
in the post                              here
the layout is a pure function            the layout is CSS, which Chrome computes
a prover covers every screen size        Chrome lays out each of the 2,241 widths
the same code draws and is proven        the same page, stylesheet and browser
a failure gives a screen size            the widths where it breaks, and a picture
```

```diff
  sharp test ─▶ Page, sharp/browser ─▶ Chrome
+   fits     ─▶ one script in the page, for all widths at once
+                 width ─▶ layout ─▶ the box of each element ─▶ four rules
+            ◀─ the widths where a rule breaks, joined into ranges
```

The four rules, each from VizAssert, with WCAG 2.2 for the size:

- The page scrolls only down.
- Two elements beside each other don't overlap, unless one is placed over the other by `position`.
- No text is cut off.
- A button or a link is at least 24 pixels wide and high.

**What it doesn't prove:** other words on the page, since the test decides what stands there, another browser's layout, and heights. A page's height changes no layout but that of `vh`, and `setViewportSize` sets it.

### Its cost

Measured on a page with a side bar, a header and cards, on a Mac at a load of 186 on 12 processors:

```text
125 elements                    0.6 s
1,025 elements                  4.6 s
1,025 elements, long names      7.4 s
```

A layout is nearly all of it, so only a test that calls `fits` pays. The other tests run meanwhile.

The five questions:

1. Yes, VizAssert.
2. Yes. `sharp/browser` stays Playwright's library, and this adds two calls to its `Page`.
3. The box of each element at each width. Chrome keeps it, and nothing is stored.
4. Yes. `evaluate` runs a script in a page already.
5. Yes. `fits` has the rules every page needs, and `atEveryWidth` takes the app's own.

Decision, new:

```diff title="docs/decisions/113-a-page-is-proven-by-chrome-at-every-width.md"
+# 113. A page is proven by Chrome at every width
+
+A page written by an agent breaks at widths nobody looked at. Chrome lays it out at each of the 2,241 widths from 320 to 2560 pixels, and that covers all of them.
+
+Rejected: a model of CSS in a prover, as VizAssert has. It has no flexbox and no grid, and a model can differ from the browser.
```

## Sharp.Browser, `packages/browser`

### Capabilities

```diff
+- A PHP# developer can prove that a page fits every screen width. (not built)
+- A PHP# developer can prove a rule of their own at every screen width. (not built)
```

Every line of `a-program-opens-pages-in-chrome/design.md` stays.

### Precedent

VizAssert (PLDI 2018), for the rules. It proved 14 of them on 62 pages, for widths of 1024 to 1920 pixels.

Deviation: Chrome is asked in place of a model of CSS.

### API

```diff
  Page     every call of a-program-opens-pages-in-chrome/design.md
+          fits()                      throws ExpectationFailed, with the element and its widths
+          atEveryWidth(() => bool)    throws the same, with the widths where the rule is false
```

### Depends on

unchanged

## Related work

Decisions: none.

Designs: `a-program-opens-pages-in-chrome/design.md` brings `Page`, and `tests-that-click/design.md` opens the app's page in a test. Both come first. `a-test-runs-on-many-values/design.md` makes the long and short names.

## Overlaps

- **`fits` and `atEveryWidth`.** `sharp/browser` owns them. `a-page-runs-php-sharp-in-the-browser/design.md` had them in `Sharp.Testing`, and loses them.

## Verification

- **Rules:** for each rule, one page that breaks it in a known range of widths, and one that doesn't.
- **Ranges:** a page that breaks from 640 to 702 pixels is reported with those two numbers.
- **The app's own rule:** `atEveryWidth` with a rule that is false at 1,000 pixels alone names 1,000.

## Done when

- The test of `## UX`, on the page with the side bar, prints both ranges and writes the picture. With the class changed, it passes.
- `fits` on a page of 1,000 elements ends within 5 seconds on Linux and on macOS, with the load beside the time.

## Revisions

- 1: the first. The page design had it before.
