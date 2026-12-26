# What the runtime calls

- **Start on macOS:** `posix_spawn` with `POSIX_SPAWN_SETSID` and `POSIX_SPAWN_CLOEXEC_DEFAULT`, which opens the new terminal as file 0.
- **Start on Linux:** `openpty`, `fork`, `login_tty`, `close_range`, `exec`.
- **The end of a program:** macOS reads 0 bytes, and Linux gives `EIO`. Both are `null`.
- **Resize:** `TIOCSWINSZ`. The system tells the program with `SIGWINCH`.
- **Hand over:** `sendmsg` with `SCM_RIGHTS`. The system never joins bytes that came with a terminal to the ones before them.
- **Signal and kill:** `kill` with the program's id. `open` first asks whether it is there.
- **A program that ended:** the runtime waits for each program it started, also when nobody calls `wait`, so none stays in the system's list, and `open` on its id fails.
- **A port at once:** `SO_REUSEADDR`.
- **`exec`:** `execve`, with every open file but the three standard ones closed.
- **Raw mode:** `tcsetattr`. `SIGWINCH` ends a `waitForSignal`.
- **Listen on a path:** the socket is bound under a name of its own with mode 0600, then renamed over the path.

## What fails

Each is an `IOException` that names it: a program or an id that isn't there, and a port or a path in use. The port of a program that was just ended is free at once.

## Tried

Two agents ran these steps in other languages, on a Mac and in a Linux container:

- After `kill -9` of the first process, the second read, typed and resized, on both.
- 100 idle terminals on a Mac woke nothing, and all 100 woke when they printed.
- A program started the macOS way had the terminal as its own, and none of its starter's open files.
- A prototype in plain PHP kept a real Claude Code running through `kill -9`.
- After a crash, `SIGCONT` sent this way on a Mac made Claude Code draw its whole screen. A resize gave 29 of 30 lines.
- On Linux a second process sent `SIGCONT` to a program that ignores `SIGHUP`, read its answer, and ended it.

Not tried: `close_range` in the start on Linux.
