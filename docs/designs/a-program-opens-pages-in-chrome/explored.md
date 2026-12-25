# What a browser of our own can do

A program that starts Chrome, answers its page and holds its clock can do what a tool beside the app can't:

- **No wait to write, and none to sit through.** Kept for tests, where the app answers each request. A search after 300 ms and a message gone after 5 s take 5,311 ms on a real clock, and 24 ms here.
- **The same page each time.** Kept. A page with the time and random ids, opened 100 times, gave 100 texts, and 1 on one clock and seed.
- **A page proven at every screen width.** Kept, in `a-page-fits-every-screen/design.md`.
- **Free clicking against a rule of the app.** It works: 6,885 clicks a second, and a total below zero found after 9 ms with three clicks. It belongs to tests, so it is a task of its own, on the pattern of `a-rule-holds-after-every-short-run/design.md`.
- **A copy of a running browser for each visitor.** Lost: 186 ms at best, where a new visitor takes 33.
- **A tab used again.** Lost: twice as fast, and it carries over what the last visitor left.
- **A model that finds what to click from words.** Lost: it costs money for each click and can choose another button tomorrow.

