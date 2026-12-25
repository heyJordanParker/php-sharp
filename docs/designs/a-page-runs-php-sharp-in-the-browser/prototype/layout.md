# A page proven at every screen width

The language owner sent [this post](https://x.com/zack_overflow/status/2102579550496682307): a game's layout is a pure function, and Kani proves over it that two icons never overlap, for every screen. A failed proof gives the screen size, and the agent takes a screenshot there.

## How it matches

```text
in the post                              in PHP#
the layout is a pure function            a page's layout is CSS, which the browser computes
Kani proves over every screen size       Chrome lays the page out at each of the 2,241 widths
                                         from 320 to 2560 pixels
the same code draws and is proven        the same page, stylesheet and browser
a failure gives a screen size            the widths where it breaks, and a screenshot
the agent writes the rule                `fits` has the general ones, `atEveryWidth` takes the app's own
```

A page has no need of a model of its layout. A width is a whole number of CSS pixels, so there are few enough to ask for all of them, and the answer is Chrome's own.

## What was run

A page with a side bar, a header and cards, in a headless Chrome, at each of the 2,241 widths:

```text
125 elements                    0.6 s
1,025 elements                  4.6 s
1,025 elements, long names      7.4 s
```

The computer stood at a load of 186 on its 12 cores. The page had been written to look right, and its menu button left the screen between 640 and 702 pixels.

## The rules of `fits`

```text
The page scrolls only down                       VizAssert's rule 5
Two elements beside each other don't overlap     its rule 7, for boxes too
No text is cut off                               its rule 13
A button and a link are 24 pixels or more        its rule 14, with WCAG 2.2's size
```

VizAssert proved its rules on 62 pages for widths of 1024 to 1920 pixels, with up to 30 minutes for one rule. It has no flexbox and no grid.

## What it does not prove

- **Other words on the page.** The test decides what stands there. A `[Test]` with a parameter puts 100 made up values there, long and short.
- **Another browser.** Chrome is asked, as in `TestBrowser`.
- **Taste.** A page can fit and look bad, so the screenshot goes to a person.

A rule about numbers alone, such as "the bars of a chart add up to its width", is a law, as today, and the build proves it.
