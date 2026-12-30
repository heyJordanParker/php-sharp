# sharp-runtime

- The values and the library linked into each program: Swift's runtime.
- PHP's functions: PHP's own. A function PHP answers from a C library calls that library, and any other is PHP's algorithm in Rust.
- A program in a terminal: `portable-pty`. Its keeper, which outlives the program that started it: `dtach`. What a terminal is asked about itself, answered by the one that holds it: tmux.
- The database drivers: sqlx. The query runs in the task that asks, and a connection keeps its last 100 statements.
- `normalizer_normalize`, which PHP answers from ICU: the `unicode-normalization` crate, since ICU is C++ that no static native program links.
- Keys, raw mode and the full screen of the person's terminal: crossterm.
