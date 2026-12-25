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
