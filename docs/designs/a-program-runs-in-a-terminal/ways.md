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
- An editor, a pager, `ssh`: `run` and `start` with `Stdio.Inherit`.
- Asking a program to end: `signal`.
- Turning into another program: `exec`.
- Plain bytes through a pipe: `readOutputChunk` and `writeInputBytes`, and `readChunk` and `writeBytes` for the app itself.
- Ctrl+C and exit codes: there today.
- A start as fast as Rust's: `php-leaves-the-compiler/design.md`, not this one.

## The five questions

1. One: Rust, as a command line app in it is written. The keeper alone is not in it, and stands as a deviation under Precedent.
2. Yes. `Sharp.CommandLine` copies Rust, and each other folder .NET.
3. The four things under Architecture.
4. Yes. `Commands` reads the types first, and `Process` gets one place that decides the streams.
5. Yes. `run` waits, `start` talks, and `startInTerminal` owns a terminal. Each takes the same folder and environment.

## The calls, against the library around them

Revision 8 missed the library's own shape in seven places:

1. **`readBytes` meant two things.** On `Files` and `ZipArchive` it gives everything. Here it gave the next piece. The next piece is a chunk now, as `chunk()` of Rust's reqwest gives it.
2. **`ChildProcess` names the stream,** as `writeInput` and `readOutputLine` do. The new calls left it out.
3. **`TerminalProcess` had names of its own** for what `ChildProcess` does, and a `wait` with no timeout. A program in a terminal is a `ChildProcess` now, as both are a `Child` in portable-pty. It adds `resize`.
4. **`Stdio.piped`:** every enum of the library writes its cases as `RoundingMode.HalfEven`.
5. **`Key` is taken.** `Sharp.Key` is an attribute that each file sees with no import. Crossterm's name is `KeyEvent`.
6. **`readLine` waits and isn't `async`.** Each new question of `Console` is, as `Files`, `Http` and `Clock.sleep` are.
7. **`FakeProcess.start` throws,** so an app that starts a program can't be tested without one.

`fallback` becomes `defaultValue`, as on `getOrPut` and `Parameter`. `keptAt` becomes `path`.

**Two Precedents met in one folder.** `Console`, from Rust, stood beside `Files`, from .NET, and most of the seven came from that. `Sharp.CommandLine` holds what makes a command line app, and copies Rust alone. `Sharp.IO` and `Sharp.System` copy .NET alone.

What holds: a command is one typed value, a program has three streams, the person has one terminal, and a terminal belongs to its program. No call mixes two of the four.

One system, one Precedent: Rust, for the whole command line app. Its own library has the programs, and clap the command line. Its crates `console`, `dialoguer` and `indicatif` are one family, and crossterm gives the full screen. The keeper alone is from elsewhere.
