# Whose engine draws a page

He refused revision 9 for its speed, and ordered "the most performant browser engine possible". So this starts again from what each user needs. The time a page lives on was settled before, under `## Whose time a page lives on`.

## Requirements

```text
R0  an agent knows after each edit whether a visitor can still pay     the Problem of tests-that-click
R1  1,000 tests in 0.5 s, 10,000 in 5 s                                "I want us to take 0.5 seconds", "10,000 tests in <5 seconds"
R2  a real browser: styles, layout, and presses that find a covered button    "With a browser. No cute dodging"
R3  an engine of our own, the fastest possible                         "build the most performant browser engine possible"
R4  a red test means that the app is broken in a visitor's browser     the reason for a test
R5  every page works, also one with a package of npm                   an-app-uses-packages-from-npm
R6  a program on the server saves, photographs and prints any page     the Problem of this thread
```

Boundary: the engine is for an app's own pages. A page somebody else wrote opens in Chrome, which the app binds by name.

## Shapes

```text
                                                              R0  R1  R2  R3  R4  R5  R6
A  Chrome, with pages that stay                               yes no  yes no  yes yes yes   revision 5 of the click tests
B  Chrome's engine called inside the program, as Zebkit does  yes no  yes no  yes yes yes
C  an engine somebody else runs: Moli, Obscura, Lightpanda    yes no  yes no  no  no  no
D  our own, for each page with no JavaScript, and Chrome      no  no  yes yes no  yes yes   revision 11
   for the others
E  our own, with JavaScript in Boa, as Blitz has it           yes no  yes yes no  yes no
F  our own, with JavaScript in V8, for an app's pages, and    yes yes yes yes yes yes yes   chosen
   Chrome by name for a stranger's page and for paper
```

- **A fails R1.** 10,240 tests took 13.1 s with a new frame for each. One test costs 11 ms of processor time, and most of that is Chrome's own layout and input.
- **B fails R1 for the same reason.** It removes the messages. A fill and a press take 1.6 ms with messages, of the 11. I did not run Zebkit, so this rests on where Chrome's own time goes.
- **C fails R1.** On the same page, kept between tests, Moli took 24 to 38 ms and Blood Browser finished none of 100. Lightpanda and Obscura lay nothing out unless asked. Kitesurf runs only at Cloudflare.
- **D fails R0, R1 and R4.** A checkout loads a payment company's script, so the page that matters most opens in Chrome, at Chrome's speed. A page that moves there while it is open loses its code, its timers and its requests.
- **E fails R1.** One React test took 330 ms with Boa.
- **F passes R1:** 1,024 tests of a PHP# page in 0.20 to 0.27 s and 10,240 in 1.7 s, with a new page each. One React test takes 10 to 14 ms of processor time.
- **F passes R4** by two facts. On ten pages it had never seen, a press finds what it finds in Chrome on 1,688 of 1,803 places, and the rest has three causes. A page that uses what the engine lacks stops with that name, so nothing is wrong in silence.
- **What F costs:** the calls of the page that JavaScript makes, written once for V8. The React page needed 21. The web has thousands, and the marked list says which are there.

## Whose time a page lives on`.

## Requirements

```text
R0  an agent knows after each edit whether a visitor can still pay     the Problem of tests-that-click
R1  1,000 tests in 0.5 s, 10,000 in 5 s                                "I want us to take 0.5 seconds", "10,000 tests in <5 seconds"
R2  a real browser: styles, layout, and presses that find a covered button    "With a browser. No cute dodging"
R3  an engine of our own, the fastest possible                         "build the most performant browser engine possible"
R4  a red test means that the app is broken in a visitor's browser     the reason for a test
R5  every page works, also one with a package of npm                   an-app-uses-packages-from-npm
R6  a program on the server saves, photographs and prints any page     the Problem of this thread
```

Boundary: the engine is for an app's own pages. A page somebody else wrote opens in Chrome, which the app binds by name.

## Shapes

```text
                                                              R0  R1  R2  R3  R4  R5  R6
A  Chrome, with pages that stay                               yes no  yes no  yes yes yes   revision 5 of the click tests
B  Chrome's engine called inside the program, as Zebkit does  yes no  yes no  yes yes yes
C  an engine somebody else runs: Moli, Obscura, Lightpanda    yes no  yes no  no  no  no
D  our own, for each page with no JavaScript, and Chrome      no  no  yes yes no  yes yes   revision 11
   for the others
E  our own, with JavaScript in Boa, as Blitz has it           yes no  yes yes no  yes no
F  our own, with JavaScript in V8, for an app's pages, and    yes yes yes yes yes yes yes   chosen
   Chrome by name for a stranger's page and for paper
```

- **A fails R1.** 10,240 tests took 13.1 s with a new frame for each. One test costs 11 ms of processor time, and most of that is Chrome's own layout and input.
- **B fails R1 for the same reason.** It removes the messages. A fill and a press take 1.6 ms with messages, of the 11. I did not run Zebkit, so this rests on where Chrome's own time goes.
- **C fails R1.** On the same page, kept between tests, Moli took 24 to 38 ms and Blood Browser finished none of 100. Lightpanda and Obscura lay nothing out unless asked. Kitesurf runs only at Cloudflare.
- **D passes R1:** 1,024 tests in 0.13 s and 10,240 in 0.26 s, at a load of 62 to 75.
- **D passes R5 and R6 through Chrome.** The rule needs no choice: a page that runs JavaScript opens in Chrome.
- **E fails R4 and R5 today.** Blitz has a first version with JavaScript, and passes none of the web's tests of the DOM.

## Whose time a page lives on

The app's `Clock` decides: real time on `SystemClock`, and moved on a test's `FakeClock`. Moving the time of a stranger's page was refused three times, because no rule finds the moment such a page is done.
