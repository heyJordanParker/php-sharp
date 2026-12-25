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

- **12-24:** "tests basically start supporting our conditions?" and "yeah, that's fine". This proof stays apart from such a test, because its 100 values have 200 ms each.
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

`ScreenProof(page).fits()` lays the page out at every width from 320 to 2560 pixels, on the lowest and the tallest screen and on each height the page's styles name, and checks five rules at each. A page has only 2,241 whole widths there, so checking all of them is the proof.

## User's perspective

- **They can** prove that a page fits every width, also on a phone held sideways, and prove a rule of their own at every width.
- **They no longer** compare screenshots to find where a page breaks.
- **Stays:** taste. A page can fit and look bad, so a person still sees it.

## UX

The page from the Problem:

```csharp title="tests/MenuTests.sharp"
[Test]
public async void theMenuFits()
{
    using page = await new TestBrowser<Web>().open("/orders");
    await new ScreenProof(page).fits();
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
await new ScreenProof(page).atEveryWidth(() =>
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
  sharp test ─▶ TestBrowser ─▶ Page ─▶ Chrome
+   ScreenProof ─▶ one script in the page, for all screens at once
+                 height, width ─▶ layout ─▶ the box of each element ─▶ five rules
+            ◀─ the widths where a rule breaks, joined into ranges
```

The five rules, from VizAssert and WCAG 2.2:

- The page scrolls only down.
- Two elements beside each other don't overlap, unless one is placed over the other by `position`.
- No text is cut off.
- A button or a link is at least 24 pixels wide and high, or stands free: a circle of 24 pixels on its middle meets no other target. A link inside a sentence is excepted. Both exceptions are WCAG 2.2's own.
- Each button, link and field can be scrolled to a place where nothing fixed to the screen covers it.

**The heights.** 256 pixels is the lowest screen WCAG's rule on reflow asks for, about a phone held sideways. The browser also lists each height the page's styles ask about, as `(min-height: 600px)`. The page is laid out one pixel below and at each. 1,440 pixels is the tallest, that of a screen 2560 wide. A part that grows with the screen's height, as a headline of `10vmin`, is largest there, and a bar fixed to the bottom covers the most on the lowest.

**What it doesn't prove:** other words than the test puts on the page, another browser's layout, and a part that wraps only at a height between those. A test of the longest name writes that name. A test with a parameter runs on 100 values, each with 200 ms, so it can't hold this proof, and its deadline says so.

### Its cost

[prototype/fits.mjs](prototype/fits.mjs) lays a page of cards out at every width and reads each box. One height:

```text
                    Mac, load 186 on 12    Linux, load 103 on 32
130 elements        0.6 s                  1.5 to 1.9 s
1,005 elements      4.6 s                  11.9 to 12.3 s
```

Both machines were overloaded, so a quiet one is faster, and I have no quiet number. Two heights took 2.9 s for the 130 elements. Laying the page out is nearly all of it. So the proof is a test of its own for each page, beside 1,000 that click, and an app with 20 pages has 20 of them. They run at once, one on each processor, and only an edit that reaches the page runs its proof again.

The five questions:

1. Yes, VizAssert.
2. Yes. `Sharp.Browser` stays Playwright's library, and the proof stands beside `TestBrowser`, where tests are.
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

## Sharp.Browser.Testing, `packages/browser-testing`

### Capabilities

```diff
+- A PHP# developer can prove that a page fits every screen width. (not built)
+- A PHP# developer can prove a rule of their own at every screen width. (not built)
```

Every line of `tests-that-click/design.md` stays.

### Precedent

VizAssert (PLDI 2018), for the rules. It proved 14 of them on 62 pages, for widths of 1024 to 1920 pixels.

Deviations:

- Chrome is asked in place of a model of CSS.
- The size of a target follows WCAG 2.2, with its exceptions, and the lowest screen its rule on reflow.

### API

```diff
  TestBrowser<TFront>    as in tests-that-click/design.md
+ ScreenProof            new ScreenProof(page)
+                        fits()                      throws ExpectationFailed, with the element and its widths
+                        atEveryWidth(() => bool)    throws the same, with the widths where the rule is false
```

### Depends on

unchanged

## Related work

Decisions: none.

Designs: `a-program-opens-pages-in-chrome/design.md` brings `Page`, and `tests-that-click/design.md` opens the app's page in a test. Both come first. `a-test-runs-on-many-values/design.md` makes the long and short names.

## Overlaps

- **`fits` and `atEveryWidth`.** `ScreenProof` in `sharp/browser-testing` owns them, so a running app's `Page` has no call of a test. `a-page-runs-php-sharp-in-the-browser/design.md` had them in `Sharp.Testing`, and loses them.

## Verification

- **Rules:** for each rule, one page that breaks it in a known range of widths, and one that doesn't.
- **Ranges:** a page that breaks from 640 to 702 pixels is reported with those two numbers.
- **A phone held sideways:** a bar fixed to the bottom that covers Pay on a screen 256 pixels high fails. With space below the button it passes.
- **A height the styles name:** a page that breaks below `(min-height: 600px)` alone is reported at 599.
- **A part that grows:** a headline of `10vmin` and a picture `100vh` wide that leave a screen of 390 by 844 fail.
- **Links:** an ordinary link in a paragraph passes, and two small icons side by side fail.
- **The app's own rule:** `atEveryWidth` with a rule that is false at 1,000 pixels alone names 1,000.

## Done when

- The test of `## UX`, on the page with the side bar, prints both ranges and writes the picture. With the class changed, it passes.
- 20 pages of 130 elements, each with its proof at two heights, end within 5 seconds in one `sharp test` on the Linux host, with the load beside the time.

## Revisions

- 3: the tallest screen is laid out too, for parts that grow with the height. A test on many values stays apart from this proof.
- 2: the lowest screen and each height the styles name are laid out too. A link in a sentence passes, as WCAG 2.2 has it. The proof is a type of the test package, and its cost is that of a page, never of 100 values.
- 1: the first. The page design had it before.
