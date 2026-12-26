# How the tests get into one process

Real PHP# tests ran this way, compiled by the native compiler of `master`:

```text title="Work, in milliseconds"
                                     today           this way
an edit that reaches 11 tests        1,600 to 1,800  about 270
  the check                                          140, from the save's prototype
  compiling one class and its tests                  130, by a compiler built for debugging
  loading, running and recording them                4
all 10,001 tests                     4,800 to 5,300  about 1,800, on a runtime built for debugging
```

- **Only the app's code is loaded into memory.** The runtime and the C packages stand in the program that loads it, linked once for each set of packages. C code has variables of its own for each thread, and loading those into memory crashed before. The runtime has them too, and ran this way without a fault. A project's C packages are linked beside it.
- **Tests compile without optimizing.** With it, one file of 10 tests costs about nine times as much to compile, and these tests ran no faster.
- **No start per core.** Threads are added only while the work left repays one.
- **No new executable.** macOS checks each new one for 230 to 256 ms on the clock.
- **A crash or a hang in a C library** ends the child. The guilty test is named, and the rest run in a new child.
