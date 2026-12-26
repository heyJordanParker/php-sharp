# Every strategy of the report

The report of 2026-12-25 names 23 projects and six ideas. This is what each gave.

```text
the idea                                      outcome
an engine built from Rust crates, inside      Used: Blitz's crates and V8. 2.2 to 4 ms a test, its new page included
  the program
layout and drawing only when something asks   Used: layout runs after a change, for what it reaches. Nothing is drawn but a
                                              failed test's picture. Layout itself stays, since a press needs it
no protocol: the engine called directly       Used: the engine is a library in the test's process
no new browser for each test, no waits        Used: a new page costs 1.3 to 2.8 ms in the engine, and time is the test's own.
  that ask again, no wait for a frame         Pages kept between tests are refused: a test would find what the last one left
a network that answers inside the process     Used: the page's request is a call of the test's app
a warm browser that stays between runs        Refused: PHP# keeps no program running between commands. The engine starts in 24 ms
a page tree in JavaScript with no layout      Refused: it has no boxes, so a covered button would pass
```

## The projects

Run on the same page, one page, 100 tests, kept between tests:

- **Chrome 159:** 9.2 ms a test.
- **Moli:** 24 to 38 ms.
- **Blood Browser:** about 28 ms, and none of 100 passed.
- **Blitz:** 0.2 ms, with the page's code in Rust in place of JavaScript. With a new page for each test, 2.2 to 4 ms.

Not run, with the reason:

- **Zebkit** calls Chrome's engine inside the program. A fill and a press through the protocol cost 1.6 ms of Chrome's 11, so its gain is at most that.
- **Lightpanda, Obscura:** no layout by default, by the report. A press needs it.
- **Kitesurf:** Blitz with JavaScript, on Cloudflare's servers.
- **Servo:** 0.9.0 was started on the Linux host and did not answer. Its styles are Stylo, which the engine has.
- **Ladybird, Gosub:** whole browsers, each a program of its own beside the test.
- **Happy DOM, LinkeDOM, bunwright:** a page tree with no layout.
- **Flashwright, agent-browser, PinchTab, chromedp, rod, chromiumoxide:** each drives Chrome, whose layout and input are the limit.
- **Taffy:** in the engine. **QuickJS:** V8 runs the JavaScript. **Boa,** which Blitz uses, took 338 ms for a React test, where V8 took 10 to 14. **Lightning CSS:** Stylo reads the styles.
- **Vitest, interceptors:** they answer a page's requests inside the process, as this does.
