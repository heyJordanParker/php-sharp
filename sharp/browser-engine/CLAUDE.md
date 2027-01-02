@Module.md
@Capabilities.md
@Precedent.md

- `cargo build --release` and `cargo test --release` in this folder build and check the browser. Its own code builds in seconds, and a change in `blitz/stylo` in minutes.
- `sharp/bin/build-browser <folder>` builds it and puts it in an install's `libexec/sharp`, where `sharp test` looks for it. No release carries it yet.
- `tests/pages/<page>.txt` holds what Chrome 160 said for `<page>.html`, at 1280 by 720. When a page changes, record it again in Chrome with `tests/record.mjs`, and never from this browser.
- An iframe and a worker are each a `Page` with its own run of `src/js`, and `src/js/frames.js` joins them: they share one clock and one queue of tasks.
- `children` and `parent` of a Blitz node are the tree a person sees, where a host holds its shadow tree and a slot what is assigned to it. `dom_kids` and `dom_parent` are the tree of the DOM, which scripts and selectors see.
- `src/js` is one script, joined in the order of `src/scripts.rs`, and runs once into V8's snapshot. So nothing in it may read the page while it loads.
- `blitz` and `blitz/stylo` are copies of the released crates. What PHP# changed in Blitz stands in `held.rs`, `shadow.rs`, `shapes.rs`, `layout/controls.rs`, `layout/fieldset.rs`, `layout/table.rs` and the places that call them, and in Stylo the container queries are on.
