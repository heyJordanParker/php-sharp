# How long 1,024 tests that click take

One test opens the cart of `design.md` with 100 cards, fills the search, reads the result, clicks Pay and reads the message. Each has an app and a visitor of its own. Linux x86-64, 16 cores with 32 threads, Chrome 159, other work running beside every run.

`prototype/kept-page/run.mjs <chrome> <pages> <tests> <runs> <Chromes> <mode>` runs it. `REAL=1 EXEC=1` press and type through Chrome's own input. `HOPS=1` sends each call and each request of a test to another process and back. `COLD=1` starts from a Chrome that ran nothing before. A run got the first claim on the processors with `systemd-run --user --scope -p CPUWeight=10000`.

## From a cold Chrome

24 pages in 8 Chromes, 8 runs each, at a load of 17 to 40. The second number counts from the start of the first Chrome:

```text
page kept        532/708  706/897  510/714  514/679  571/745  506/669  648/842  664/946 ms     11.5 processor s
new frame        672/831  675/832  706/868  942/1120 836/1008 818/984  1455/1706 1060/1300 ms  18.1 processor s
page kept, with a 1 MB WebAssembly module, one new instance a test
                 643/837  655/857  722/903  729/921  1238/1453 1628/1948 1861/2195 1049/1359 ms 14.3 processor s
```

With other counts of pages, page kept: 16 pages in 4 Chromes 570 to 938 ms, 32 pages in 8 Chromes 515 to 1,145 ms.

## Beside Playwright

The same visit through Playwright 1.66, 32 workers with a Chrome each, starts included and with the same claim on the processors. The rounds ran one after the other:

```text
load       Playwright    page kept            new frame
30 to 46   38.1 s        0.97 s, 1.24 s       1.41 s, 1.65 s
46 to 61   36.1 s        3.16 s, 3.78 s       4.58 s, 5.36 s
```

The machine's load rose to 64 during the second round, so it shows how far other work moves the time.

## Where the time of one test went

```text
                                      before          now
a visitor and its page                18 ms           1 ms, the page is emptied
one press or fill                     61 ms           1.5 ms
drawing                               every frame     none, but for a picture or an observer
```

- **A press waited for Chrome's next frame.** Chrome's feature `DeferRendererTasksAfterInput` holds every task of a page back after an input until a frame is drawn. With it off, a fill and a press take 1.56 ms together on a Mac, and 61 ms with it on.
- **A frame costs 0.34 ms.** `prototype/kept-page/bf.mjs`: `IntersectionObserver`, `ResizeObserver` and `requestAnimationFrame` run only when a frame is drawn, and all three run in the first one.
- **What is left** is 27 ms of a page's main thread under full load, most of it Chrome's own layout and input.

## 10,000 tests

10,240 tests, a new frame each: 13.1 s and 210 processor s, at a load of 49. The next cut is Chrome's own layout and input, which take most of the 27 ms.

## It still finds a broken page

64 tests each, 8 pages, for a kept page and for a new frame:

```text
the app answers "Sorry"          0 of 64 pass: "the message: Sorry"
a sheet lies over the page       0 of 64 pass: "input#q is covered by div"
```

## Other engines

The same page, one page of one engine, 100 tests:

```text
Chrome 159           9.2 ms a test, 100 of 100 pass
Moli 1.1.36          24 to 38 ms a test
Blood Browser 0.1.1  about 28 ms a test, 0 of 100 pass: "the search has no result", and a limit of 63 frames
```

Both are lighter to start than Chrome. Neither is faster at a page that searches, clicks and lays out.
