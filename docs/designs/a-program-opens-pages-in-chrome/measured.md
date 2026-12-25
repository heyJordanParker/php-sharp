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

`prototype/finish.mjs`, the same ten pages, each finished once nothing changed for one second of its own time. Load 12 to 51. "Real" is wall time.

```text
page                      real, each run                    ends
bbc.com/news              2.5 to 4.1 s                      at rest
github.com, a repository  4.3, 4.5 s                        30 s of its time, it moves without end
wikipedia.org, an article 0.7 s                             at rest
stripe.com                5.0, 5.8 s                        30 s of its time, it moves without end
apple.com/iphone          1.8 s                             at rest
news.ycombinator.com      1.1 s, once 8.6 s                 at rest
vercel.com                4.1 s                             at rest
nytimes.com               1.2 s                             at rest, it refuses a headless Chrome
tailwindcss.com           1.4, 2.4 s                        at rest, once 30 s of its time
allbirds.com              6.5 to 12.2 s                     at rest, a request held for 3 real seconds given up
```

github.com and stripe.com ran with half a second. With half a second, allbirds.com once ended at 1,496 of its 2,381 characters. With one second, 4 of 4 runs had all of them.

A live stream is a request that never ends, and so is a shop's open connection to its chat. A request without an end after 3 real seconds therefore no longer holds the page. The 3 is our own number: allbirds.com came to rest with it in each of 6 runs with one second, and never without it.

## Copies of a running browser

Their authors give 186 ms for a new browser from a snapshot of a small virtual machine, and 400 to 750 ms for a copy of a running one ([Baton](https://github.com/vedantxn/chromebox), [PandaStack](https://www.pandastack.ai/blog/microvm-linux-desktop-gui-agent-session-isolation/)). A new visitor here takes 33 ms.
