# How the tests get into one process

Real PHP# tests ran this way, on an optimized compiler and runtime:

```text title="Work of the whole command, in milliseconds"
                                     today           this way
an edit that reaches 11 tests        1,600 to 1,800  about 250
  the check                                          140, from the save's prototype
  compiling one class of 10 methods                  100
the same, with a test file changed too               about 300
  loading, running, recording, writing               3
all 10,001 tests                     4,800 to 5,300  about 1,900
  the check                                          140
  loading them                                       1,000 to 1,100
  running and recording them                         410 to 470
  writing the run                                    250
```

- **Only the app's code and its tests are loaded into memory.** The runtime and the C packages stand in the program that loads them, linked once for each set of packages. C code has variables of its own for each thread, and loading those into memory crashed before. The runtime has them too, and ran this way without a fault.
- **The app's classes are the ones it ships.** An edit compiles its class once, optimized, for `sharp build` and for the tests.
- **Test files compile with LLVM's fast code writer,** at 0.05 seconds for a file of 10 tests, as Rust's debug builds do. Optimized they take 1.1, and ran no faster.
- **The loader records.** A call from one class to another goes through 32 bytes of its own, which start and end a step. That took 0.5 microseconds a step, and no compiled code changed.
- **No start per core.** Threads are added only while the work left repays one. The table never shows how many, because it names the cores a run is meant for.
- **No new executable.** macOS checks each new one for 230 to 256 ms on the clock.
- **A crash or a hang in a C library** ends the child. The guilty test is named, and the rest run in a new child.
- **A new computer, or a new `sharp`,** compiles each test file it runs once, for all checkouts. An edit compiles only the tests it reaches. `--all` compiles 1,000 files in about 53 seconds of work, 3 on 20 cores. Today has no such cost, because PHP's engine reads the text. For PHP#'s own 549 `.phpt` files, whose builder makes a new `sharp` with each edit, it is 29 seconds of work, 1.5 on 20 cores.
- **A branch whose starting code nobody ran** pays once more for the old code: its check, its class and its run, about 250 milliseconds of work.
