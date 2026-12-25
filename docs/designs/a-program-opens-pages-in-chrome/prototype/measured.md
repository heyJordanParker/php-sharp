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
