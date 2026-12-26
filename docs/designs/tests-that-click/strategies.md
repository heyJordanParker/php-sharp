# Every strategy of the report

The report of 2026-12-25 names 23 projects and six ideas. This is what each gave.

```text
the idea                                      outcome
an engine built from Rust crates, inside      Used: Blitz's crates. 0.2 ms a test on one thread
  the program
layout and drawing only when something asks   Used: layout runs after a change, for what it reaches. Nothing is drawn but a
                                              failed test's picture. Layout itself stays, since a press needs it
no protocol: the engine called directly       Used: the engine is a library in the test's process
no new browser for each test, no waits        Used: a page stays laid out for the next test, and time is the test's own.
  that ask again, no wait for a frame         For npm pages in Chrome: a new frame for each test, one message a call
a network that answers inside the process     Used: the page's request is a call of the test's app
a warm browser that stays between runs        Refused: PHP# keeps no program running between commands. The engine starts in 24 ms
a page tree in JavaScript with no layout      Refused: it has no boxes, so a covered button would pass
```

## The projects

Run on the same page, one page, 100 tests, kept between tests:

- **Chrome 159:** 9.2 ms a test.
- **Moli:** 24 to 38 ms.
- **Blood Browser:** about 28 ms, and none of 100 passed.
- **Blitz:** 0.2 ms, with the page's code in Rust in place of JavaScript.

Not run, with the reason:

- **Zebkit** calls Chrome's engine inside the program. A fill and a press through the protocol cost 1.6 ms of Chrome's 11, so its gain is at most that.
- **Lightpanda, Obscura:** no layout by default, by the report. A press needs it.
- **Kitesurf:** Blitz with JavaScript, on Cloudflare's servers.
- **Servo, Ladybird, Gosub:** whole browsers with JavaScript, which a PHP# page doesn't need. Servo's styles are Stylo, which the engine has.
- **Happy DOM, LinkeDOM, bunwright:** a page tree with no layout.
- **Flashwright, agent-browser, PinchTab, chromedp, rod, chromiumoxide:** each drives Chrome, whose layout and input are the limit.
- **Taffy:** in the engine. **QuickJS:** no JavaScript runs. **Lightning CSS:** Stylo reads the styles.
- **Vitest, interceptors:** they answer a page's requests inside the process, as this does.
