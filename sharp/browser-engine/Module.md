# browser-engine

The browser that the tests of one `sharp test` open pages in: V8 runs a page's scripts, and Blitz styles, lays out and draws it.

## Public API
- `browser-engine`: serves the Unix socket it gets as its standard input, as `sharp test` starts it, and ends with the program that started it. `browser-engine <path>` makes the socket at `<path>`.
- A connection is one visitor, with its own cookies, storage, history and page, in a process that serves no other at the time. So a page that breaks ends no other one.
- A message is the size of its JSON and the size of its bytes, four bytes each with the lowest first, then the JSON and the bytes.
- The test sends `{"do": <command>, "now": <its time in milliseconds>}` and the command's fields. `Command` in `src/wire.rs` lists them: `visit`, `open`, `click`, `fill`, `read`, `wait`, `screenshot` and the others.
- The browser answers `{"is": "done", "value": …}` or `{"is": "failed", "error": …}`. Until then it sends `{"is": "request", …}` for each thing the page asks for, and the test sends back the answer. So a page reaches no network.
- `at` in a command finds an element: a list of steps, each within what the one before it found. `Step` in `src/locate.rs` lists them.

## Depends on
- V8, which runs the scripts.
- Blitz, a copy in `blitz`, with Stylo for styles, Taffy for layout, Parley for text and Vello for pictures.
- html5ever, which reads HTML.
