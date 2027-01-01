# Fuzzers of the native runtime

Each fuzzer runs random work on the runtime and compares it with PHP, with a model of plain values, or with itself. [BUGS.md](BUGS.md) holds what they found, and `tests/` and `bugs/` a failing test for each fault.

| Fuzzer | What it runs | What it compares with |
| --- | --- | --- |
| `functions.php` | calls of PHP's functions with random arguments | PHP |
| `programs.php` | random statements: arrays, references, generators, closures, exceptions | PHP |
| `objects.php` | methods of the built-in classes | PHP |
| `values` | `string`, `List`, `Map` and PHP's array, each with several holders | a model of `Vec`s |
| `heap` | pieces, pages and mappings that grow and go between threads | the bytes they were filled with |
| `threads` | `synchronized` objects, statics, and threads that start and end | counts that only one thread changes |
| `database` | the PostgreSQL driver: each type, changed bytes on the wire, random answers | the text PostgreSQL writes |
| `http` | HTTP/1.1 requests, whole and in parts, well formed and changed | the request that was sent |

## Run one

`env.sh` names what the builds read. They go to `sharp/build/fuzz`, in the checkout, and never to memory. Each fuzzer takes a seed and a number of seconds, and the same seed runs the same work.

```bash
. env.sh
cargo run --bin values 1 20
cargo run --bin heap 1 20 4
cargo run --bin threads owners 20 8
cargo run --bin http 1 20
cargo run --bin database values 1 20 127.0.0.1:5432
```

The PHP fuzzers need the native program that `build.sh` writes. The PHP that runs a fuzzer is the one it compares with, so start it with this repository's own engine.

```bash
./build.sh
php -n functions.php 1 50
php -n functions.php 1 50 'str_.*'
php -n programs.php 1 50 leaks
php -n reduce.php ../../build/fuzz/found/programs/<file>.txt
```

`leaks` runs each case a few thousand times and reports the ones whose memory goes on growing. `known.tsv` names the faults that are filed, so a run reports the others. Take a line out once its fault is fixed.

`asan.sh <binary>` builds a Rust fuzzer under AddressSanitizer, with each piece of memory asked of the system. It needs a nightly toolchain, and changes `src/heap.rs` only while it builds.

## Run the failing tests

```bash
cargo test --no-fail-fast
php -n bugs.php
```

`bugs.php` needs `build.sh` first. Each file of `bugs/` is a `.phpt` test, which `sharp/bin/phpt` runs too. Its expected output is what PHP 8.5.14 prints.
