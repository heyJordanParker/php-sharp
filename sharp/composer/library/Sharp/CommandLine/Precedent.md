# Sharp.CommandLine

Rust. Programs are `std::process`: `Stdio` and `CommandExt::exec`. The command line is clap, with clap_complete. A program in a terminal is `portable-pty`, whose size defaults to 80 by 24. Keys and the full screen are crossterm. The questions are dialoguer's `Confirm`, `Input`, `Password` and `Select`. Progress is indicatif, and colors are `console::style` with anstream.

- Deviation: a `KeyEvent` also holds the bytes that were typed <- an app can pass it on, and crossterm drops them.
- Deviation: named parameters replace Rust's builder.
- Deviation: `run` does what Rust's `output` and `status` do, and pipes unless told otherwise.
- Deviation: while a program runs on the person's streams, Ctrl+C reaches it alone <- in Rust the app ends under an open editor.
- Deviation: the keeper. No crate has one, and `dtach` is the released program that does it: a path, and a program behind it.
