# What the runtime calls

- **Start on macOS:** `posix_spawn` with `POSIX_SPAWN_SETSID` and `POSIX_SPAWN_CLOEXEC_DEFAULT`, which opens the new terminal as file 0.
- **Start on Linux:** `openpty`, `fork`, `login_tty`, `close_range`, `exec`.
- **The end of a program:** macOS reads 0 bytes, and Linux gives `EIO`. Both are `null`.
- **Resize:** `TIOCSWINSZ`. The system tells the program with `SIGWINCH`.
- **Hand over:** `sendmsg` with `SCM_RIGHTS`. A message is its length in 4 bytes, then its text.
- **Raw mode:** `tcsetattr`. `SIGWINCH` wakes `resized`.
- **Listen on a path:** the socket is bound under a name of its own with mode 0600, then renamed over the path.

## Tried

Two agents ran these steps in other languages, on a Mac and in a Linux container:

- After `kill -9` of the first process, the second read, typed and resized, on both.
- 100 idle terminals on a Mac woke nothing, and all 100 woke when they printed.
- A program started the macOS way had the terminal as its own, and none of its starter's open files.
- A prototype in plain PHP kept a real Claude Code running through `kill -9`.

Not tried: `close_range` in the start on Linux.
