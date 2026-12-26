# Chrome over a pipe, with no Node

`prototype/cdp.py <chrome-headless-shell> <a folder>` starts Chrome, opens a page with a script 20 times, each as a new visitor, and photographs and prints it. Playwright 1.66 did the same with the same Chrome on the MacBook.

```text
                              Linux x86-64, 32 cores, load 17    MacBook M2, load 79
Chrome                        159.0.8154.112                     159.0.8154.6
start                         28 ms                              1,262 ms, then warm 496 by Playwright
open, draw, photograph        47 ms                              128 to 148 ms, Playwright 138 ms
print the PDF                 2 ms                               6 ms
memory with 1 page            397 MB                             239 to 254 MB
memory with 11 pages          1,360 MB                           1,134 to 1,148 MB
memory of the client          none beside the program            102 MB, Playwright's Node process
```

The Linux archive is 132 MB, and 282 MB unpacked. With `kill -9` of the program that held the pipe, Chrome's 8 processes were gone 2 seconds later. Chrome's own sandbox also started there without root.

## One Chrome for several threads, with its sandbox on

Linux x86-64, load 15. `/bin/sh -c 'exec chrome --remote-debugging-pipe --remote-debugging-port=0 3<&0 4>/dev/null'` started Chrome in 68 ms. Four WebSocket connections each drew and photographed 10 pages, each a new visitor, at the same time: 680 to 698 ms. After `kill -9` of the program that held the pipe, no Chrome process was left 2 seconds later.

## In a container with no Debian package

`debian:trixie-slim`, with 25 packages of conda-forge and what they need, 237 MB, in one folder that Chrome's libraries are loaded from:

```text
Docker's own profile, as root                 refuses the sandbox
Docker's own profile, user 1000               refuses the sandbox
Docker's own profile, user 1000, no sandbox   draws the page
Playwright's seccomp profile, user 1000       draws the page, sandbox on
no profile, as Kubernetes, user 1000          draws the page, sandbox on
```

## A visitor who clicks

`prototype/e2e.mjs`: a new visitor opens a page of 100 cards, types a word, clicks a button that asks the server, and reads the answer. `prototype/pw.mjs` does the same through Playwright 1.66. Chrome 159, Linux x86-64, 32 threads, at a load of 60 to 90 from other work, so read each as an upper bound.

```text
one after the other          each        what it is spent on
Playwright                   152 ms
this library, new tab        47 to 50    18 the visitor and its tab, 10 the page, 13 typing, clicking and reading, 2 closing
this library, tab kept       17          10 the page, 11 the rest at its median

many at once                                    a second
Playwright, 32 workers with a Chrome each       59
this library, 1 Chrome, 8 at once               78
this library, 32 Chromes, a new tab each        86 to 154
this library, 16 Chromes, tabs kept, 32 at once 221 to 261
```

Turning off Chrome's frame limit changed nothing that stood out of the noise.

## Fresh visitors, ready visitors and kept tabs

The same visitor, in three rounds on the same Linux host, with Playwright beside them in each round. `SPARE=2` has two unused visitors ready in each Chrome. `KEEP=1` gives a closed tab to the next visitor. Playwright ran as 32 programs with a Chrome each, 1,024 visitors, starts included.

```text
one after the other, load 16     Playwright 83.4 ms   fresh 33.3 ms   ready 16.6 ms   kept 16.7 ms

1,000 visitors, 32 at once       a second, at a load of 14 / 46 / 121 when the round began
Playwright, 32 Chromes           146 / 107 / 46
fresh, 1 Chrome                  132 / 83 / 43
fresh, 4 Chromes                 285 / 198 / 217
fresh, 8 Chromes                 324 / 257 / 278
fresh, 16 Chromes                277 / 182 / 281
fresh, 32 Chromes                284 / 158 / 286
ready, 8 Chromes                 284 / 104 / 279
ready, 16 Chromes                300 / 114 / 267
kept, 16 Chromes                 500 / 195 / 600
```

- A ready visitor helps only one after the other. With many at once the same work is done, so it gains nothing.
- A kept tab is the fastest, and carries over what the last visitor left.
- Memory at its highest with 32 visitors open, each process's shared pages counted once: 788 MB in 1 Chrome, 719 MB in 8.

## A page whose clock the program owns

`prototype/clock.mjs` and `prototype/real-pages.mjs`, through Chrome's `Emulation.setVirtualTimePolicy`. Chrome 159, the same Linux host, load 42 for the first block and 16 for the second.

```text
                                                      real clock    owned clock
a search 300 ms after typing, a message gone after 5 s  5,311 ms      3 to 5 ms
a page that builds and animates itself for 5 s, then
  its photograph                                        4,845 ms      62 ms
one page with the time, random ids and a random number,
  opened 100 times: different texts                     100           1
30 days of page time, with a live stream and a socket   not run       761 ms
```

CSS animations keep a clock of their own, so each is put on the page's time before a photograph.

Ten pages of other companies. Real: until no request ran for 500 ms and nothing moved, cut at 15 s. Owned: 10 seconds of page time.

```text
page                      real             owned     characters, real and owned
bbc.com/news              2.2 s            2.6 s     7,726     7,726
github.com, a repository  never still      2.9 s     11,018    11,040
wikipedia.org, an article 1.1 s            0.6 s     20,347    20,347
stripe.com                never still      4.2 s     12,489    12,475
apple.com/iphone          3.2 s            1.2 s     88,693    88,830
news.ycombinator.com      1.6 s            1.0 s     4,107     4,107
vercel.com                never still      3.6 s     892       892
nytimes.com               1.5 s            1.0 s     0         0, it refuses a headless Chrome
tailwindcss.com           1.8 s            2.1 s     6,274     6,274
allbirds.com              never still      cut, 15 s 2,381     2,381, requests that never end stop its clock
```

A page with a live stream never has zero open requests, so its clock has to move past that stream. With Chrome's `advance` policy it did, and a value the server sent stood in the page after 2.5 ms.

## A page at rest

`prototype/rest.mjs` is the rule of a call's end, `prototype/pages.mjs` runs it on the ten pages, and `tests-that-click/prototype/tests.mjs` on whole tests. Chrome 159, Linux x86-64, 32 processors.

Ten pages, three visits each, ten visits at once, at a load of 138 to 265. The second call is one press of Tab:

```text
page                      goto, real       ends at                       second call, real
bbc.com/news              10.8 to 13.2 s   30 s of its time              1.3 s, 5 s of its time
github.com, a repository  1.3 to 2.8 s     rest                          0.02 to 0.20 s
wikipedia.org, an article 0.6 to 3.3 s     rest                          0.01 to 0.03 s
stripe.com                1.1 to 2.9 s     rest                          0.01 to 0.03 s
apple.com/iphone          1.0 to 5.6 s     rest                          0.01 to 0.02 s
news.ycombinator.com      1.0 to 1.2 s     rest                          0.01 s
vercel.com                10.2 to 14.4 s   30 s of its time              1.5 to 2.3 s
nytimes.com               1.1 to 1.3 s     rest, it refuses headless     0.01 s
tailwindcss.com           10.0 to 14.6 s   30 s of its time              1.4 to 2.4 s
allbirds.com              4.1 to 5.0 s     rest, 2,349 or 2,855 letters  0.12 to 0.20 s
```

Whole tests, each with an app, a visitor and a clock of its own, and Playwright doing the same visit as 32 programs with a Chrome each, in turn. Bun ran both:

```text
                                    load      real
30, one after the other             61        50 ms each
1,024, 32 at once, 8 Chromes        57, 50    5.3 s, 7.5 s
Playwright, 1,024 by 32 workers     57, 52    31.1 s, 29.4 s
300 with a countdown and a drawing
  loop on the page                  37 to 92  1.8 to 3.1 s, none failed
10,000, 32 at once, 8 Chromes       89        not ended after 100 s
```

Playwright's visit holds the search's 300 real ms, 9.6 s of each worker's time.

**After the two fixes of [shaping.md](shaping.md):**

```text
                                             load       real
2,048, 128 at once on 6 of the processors    173        49 to 55 s, none failed
1,024, 32 at once, 8 Chromes                 84 to 96   15.2 s, 13.5 s, 11.5 s, none failed
Playwright, 1,024 by 32 workers              92         34.8 s
a Mac of 12 processors, 200, 12 at once      140        20.8 s, none failed
the same Mac, 20, one after the other        140        355 ms each
```

## Ten pages beside a real visit

`prototype/same.mjs` reads a page's text on real visits after 4, 10 and 25 s, and under the rule of a test's page. Three visits each, and eight of Apple's:

```text
page                   real visit, letters        the rule of a test's page
bbc.com/news           7,149 │ 7,352 │ 7,352      7,352
github.com             9,274 │ 10,878 │ 10,878    10,895 or 10,878
stripe.com             11,283 │ 11,364 │ 12,412   10,938 or 12,412
apple.com/iphone       3,871 to 87,797 │ 87,694 │ 87,694   87,344 or 87,831, the first without the prices
tailwindcss.com        6,264 │ 6,268 │ 6,268      6,264
allbirds.com           1,464 │ 2,349 │ 2,349      2,349, and 2,855 on other visits, with the list of countries
```

A real visit reads another text at 4 s than at 25 s. allbirds.com also gives real visitors 2,349 or 2,855 letters, so the shop itself changes. The other four pages gave one text everywhere.

## Copies of a running browser

Their authors give 186 ms for a new browser from a snapshot of a small virtual machine, and 400 to 750 ms for a copy of a running one ([Baton](https://github.com/vedantxn/chromebox), [PandaStack](https://www.pandastack.ai/blog/microvm-linux-desktop-gui-agent-session-isolation/)). A new visitor here takes 33 ms.

## Other engines

The same page, one page of one engine, 100 tests:

```text
Chrome 159           9.2 ms a test, 100 of 100 pass
Moli 1.1.36          24 to 38 ms a test
Blood Browser 0.1.1  about 28 ms a test, 0 of 100 pass: "the search has no result", and a limit of 63 frames
```

Both are lighter to start than Chrome. Neither is faster at a page that searches, clicks and lays out. Moli and Chrome ran the page the same three ways: a new frame for each test, a page written again, and a page kept and emptied. The time is of the test's own code in the page, with no protocol in it.

## One press

A fill and a press take 61 ms together on a Mac with Chrome's feature `DeferRendererTasksAfterInput` on, and 1.56 ms with it off.

## An engine of our own

`prototype/engine`, from Blitz 0.3.0-beta.8: Stylo for styles, Taffy for boxes, Parley for text, html5ever for HTML. Linux x86-64, 32 threads, one page for each thread, at a load of 62 to 75. A test is the one of the cart with 100 cards: press the field, type, read the result, press Pay, read the message. Every press goes through the engine's own hit test. The page's code and the app are Rust functions, because PHP# compiles no page yet.

```text
                          a page that stays        a new page for each test
1,024 tests               134, 134, 139 ms         368, 382, 383 ms
10,240 tests              260, 261, 264 ms         2,893 to 3,102 ms
one thread, 1,024 tests   202 ms                   3,933 ms
```

- One program with one test takes 24 ms with its start, and 19 MB. 32 threads take 122 MB.
- The program is 17 MB without its debug data.
- A wrong answer and a covered button both fail each of 64 tests: "the message: Sorry", and "covered by `<div #cover>`".

One test on a page that stays, one thread: 0.04 ms to put the page back, 0.02 to press and type, 0.06 to lay the result out, 0.01 to press Pay, 0.05 to lay the message out. A new page costs 0.26 ms to parse and 2.4 to lay out the first time.

## Beside Chrome's own boxes

`prototype/engine/make.mjs` writes three pages: the cart, a page with a side bar and cards in a grid, and a dashboard with Tailwind 4.3. `boxes.mjs` reads each element's box from Chrome 159, and `boxes.rs` from the engine, at 375, 768 and 1,280 pixels:

```text
                       as it comes             with Chrome's sheet for controls, `ua.css`
cart, 306 elements     1 within 1 px           2 within 1 px, the other 304 within 4
grid, 130 elements     54 to 104 within 1 px   130, 80 and 80 within 1 px
Tailwind, 179          17 to 23 within 1 px    17 to 22 within 1 px
```

One wrong box moves all below it, so the third page has few causes and many moved boxes. What differs there:

- Text cut after two lines by `line-clamp` shows all its lines.
- A cut title has no "…".
- A table's collapsed borders are missing, its rows are 2 pixels higher, and its columns have other widths.
- A shape inside an SVG gives no box.
- A field shows no placeholder.
- A line that holds a button gives the text beside it a taller box.

Side by side the two pictures look like one page with taller cards. The engine drew 1,280 by 900 pixels in 14 ms.

Blitz passes 54.1% of the web's own CSS tests, Servo 53.8%, Firefox 85.6% and Chrome 95.3%, by its own page of 2026-12-26. It passes none of the tests that need JavaScript.

## After the engine's first repairs

`prototype/engine/blitz.patch` changes Blitz at `5a130bc`: line-clamp, a span's own box, the width of a field, the columns and shared borders of a table, the baseline of a field, a select and a flex box in a line, the boxes of a row and of a shape in an SVG, a space at a line's end. `dump.rs` counts the boxes:

```text
                 within 1 px at 375, 768 and 1,280
cart, 306        all, all, all
grid, 130        all, all, all
Tailwind, 179    all that are shown, at each width
```

**Pages the engine had never seen.** `pages.mjs` saves each with its styles inside and its scripts out, and both engines draw it in Liberation Sans. `reach.mjs` asks Chrome what lies in the middle of each link, button, field and label, and `dump.rs` asks the engine:

```text
                         places    the same as in Chrome at 375, 768, 1,280
Bootstrap, album         32        32, 32, 32
Bootstrap, checkout      46        46, 46, 46
Bootstrap, dashboard     25        25, 25, 25
Bootstrap, pricing       26        26, 26, 26
Bootstrap, sign-in       11        11, 11, 11
gov.uk, VAT rates        94        91, 91, 91
Hacker News              199       188, 199, 199
shadcn, dashboard        143       114, 114, 106
shadcn, login            12        12, 12, 12
shadcn, sign-up          13        13, 13, 13
together                 601       558, 569, 561
```

Wikipedia's article is not counted, because the two read its HTML into 1,549 and 1,548 elements.

- **shadcn's dashboard** sets its columns by container queries, which Blitz doesn't have, and holds selects hidden by `clip`.
- **Hacker News** at 375 pixels has links that break over two lines. Their middle lies beside the text in Chrome.

Boxes are further off than presses: from 98 of the dashboard's 777 to 45 of the sign-up page's 48 are within a pixel, and one wrong box moves all below it.

## JavaScript in the engine

`prototype/engine/script`: the React page `app.jsx`, 100 cards, a search 300 ms after typing and a message after paying, on a clock the program moves. V8 158.1.0 runs it over 21 calls of the page. Each test has a new page and a new script world.

```text
one thread, a test                      Boa, Blitz's own     V8
parse                                   30 ms                0.1
new script world                        in the next          0.6
React runs, first layout                248 ms               5 to 7
search, with 350 ms of its clock        38 ms                3 to 5
pay                                     21 ms                1 to 1.5
together                                338 ms               10 to 14

1,024 tests, 32 threads                 24.2 s               1.5, 2.2, 3.1 s, at a load of 58 to 80
```

- All 1,024 passed in each.
- One test makes 2,746 calls into the page.
- Made once for the program in 34 to 95 ms: a state of 448 KB with the page's objects, and the script compiled, 435 KB.
- The program is 65 MB with V8, and 17 MB without.
- Chrome takes 7.5 to 8.5 ms of processor time to load the same page in a tab that stays, with no search and no press.

**A new page with no JavaScript,** with fonts the engine brings itself: 1,024 tests in 200, 244 and 270 ms on 32 threads, and 10,240 in 1,695 ms, at a load of 20 to 48.

## Every width of a screen

`widths.rs` lays a page out at each of the 2,241 widths from 320 to 2,560 pixels, on one thread, and reads every box:

```text
the grid, 130 elements      590 ms
Tailwind, 179 elements      635 ms, and it leaves the screen from 320 to 342 pixels
the cart, 306 elements      185 ms
```

Chrome took 1.5 to 1.9 s for the grid, on the same host at a load of 103.
