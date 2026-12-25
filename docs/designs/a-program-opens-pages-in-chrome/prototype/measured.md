# Chrome over a pipe, with no Node

`cdp.py <chrome-headless-shell> <a folder>` starts Chrome, opens a page with a script 20 times, each as a new visitor, and photographs and prints it. Playwright 1.66 did the same with the same Chrome on the MacBook.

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
