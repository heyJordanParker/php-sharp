# Whose time a page lives on

Three rules for moving a page's time were refused, in revisions 6, 7 and 8. This starts again from what each user needs.

## Requirements

```text
R0  a program saves, photographs or prints pages, strangers' too, and gets what a visitor gets   the Problem
R1  a page that hangs in one part is still opened                       Playwright, and any visitor
R2  a test that clicks never waits for real time                        "absurdly fast E2E tests"
R3  a red test means that the app is broken, on a busy machine too      the reason for a test
R4  one Page, one set of calls, and one owner of its time               "ONE correct way"
R5  no number of our own that decides when a stranger's page is done    three refusals
```

Boundary: a page changes for as long as it is open. No rule finds the moment a stranger's page is done.

## Shapes

```text
                                                             R0  R1  R2  R3  R4  R5
A  every page's time is moved until the page is at rest      no  no  yes yes yes no    revisions 6 to 8
B  every page lives on real time, as in Playwright           yes yes no  no  yes yes   revision 5
C  the app's Clock decides: real on SystemClock, moved       yes yes yes yes yes yes   chosen
   on a test's FakeClock
```

- **A fails R0:** apple.com/iphone was at rest without its prices on 5 of 11 visits. Real visits had them between 4 and 10 seconds.
- **A fails R1:** a tracker that never answers holds the page.
- **B fails R2 and R3:** one test with a search and a message takes 5.3 s, and a slow machine runs past its limits.
- **C needs no new part.** The page reads the app's `Clock` already. In a test the app is the developer's own, runs beside the page and answers each request.

## The fault that lost an answer

**Chrome held the answer back, by a rule that waits on the page's time.** After a click Chrome puts off a page's other work until it has drawn, for up to 100 ms. Those 100 ms are the page's. While a request is open that time stands, so the answer waited for a time that never came.

- With 128 tests at once on 6 processors, 94 of 400 lost an answer. The answer had left the socket, and 100 ms of page time brought it out.
- With `--disable-features=DeferRendererTasksAfterInput` none of 800 did, and none of the 22,000 that ran after them.

**A second fault looked the same.** When the machine gets a new network, as a starting container brings, Chrome drops its open requests with `ERR_NETWORK_CHANGED`. Seven of ten real pages failed that way at once, while another project's containers started. With 16 networks made during 1,400 tests, 9 tests failed. With 24 networks and a rule that starts such a test again, 15 started again and all 1,400 passed.

So owning the time is sound where the app answers, and both faults came from Chrome's own rules.
