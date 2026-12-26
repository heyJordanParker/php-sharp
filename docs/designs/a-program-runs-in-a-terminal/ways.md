# The ways, against what he asked and what apps need

- **A, chosen:** Rust's shape. A program is started, and a terminal is a place it can run in. A program kept at a path has a keeper of the runtime.
- **B:** revision 6. The app opens a terminal, starts a program in it, and sends the open terminal to a second process over a socket.
- **C:** A, without a keeper: the app writes its own second process.

| What he asked, and what apps need | A | B | C |
|---|---|---|---|
| "I don't want to copy a draft" | yes | no | yes |
| "running a CLI app, not running a physical terminal" | yes | no | yes |
| No size to start | yes | no | yes |
| "How does rust deal with this?" | yes | no | yes |
| The kept program outlives a crash of the app | yes | yes | by hand |
| The app updates while the program runs | yes | yes | by hand |
| Opens an editor for the person | yes | no | yes |
| Everything `run`, `start` and `ChildProcess` do today | yes | yes | yes |

B needs a second process that already holds a copy, because a crashed app sends nothing. So each app would write the keeper that A has once. C does too, and then needs local sockets in the library.

## Each need, and what gives it

- Short options, options that each command takes, `--`, flags, lists, enum values, `-h`, `--version`, typo hints, an app with one command: `Commands`.
- Tab completion: `completions`.
- Color that stays out of files: `Style`.
- Progress, questions, a password: `Console`.
- Full screen, each key, the window's size: `Screen`.
- An editor, a pager, `ssh`: `run` and `start` with `Stdio.inherit`.
- Asking a program to end: `signal`.
- Turning into another program: `exec`.
- Plain bytes through a pipe: `readBytes` and `writeBytes`.
- Ctrl+C and exit codes: there today.
- A start as fast as Rust's: `php-leaves-the-compiler/design.md`, not this one.

## The five questions

1. One: Rust, as a command line app in it is written. The keeper alone is not in it, and stands as a deviation under Precedent.
2. Yes, by system. Programs, the console and the command line copy Rust. Files, paths and archives in the same two folders stay with .NET.
3. The four things under Architecture.
4. Yes. `Commands` reads the types first, and `Process` gets one place that decides the streams.
5. Yes. `run` waits, `start` talks, and `startInTerminal` owns a terminal. Each takes the same folder and environment.
