# A PHP# command line app does what a Rust one does

## Request

The language owner, 12-26, on the revision that copied .NET:

> I don't want to copy a draft for the next version. Plus this looks dodgy as hell; the original problem we're solving is running a CLI app, not running a physical terminal. The size thing seems very odd to me.
>
> How does rust deal with this?

- .NET's draft `PseudoTerminal` is out. Everything copied here is released.
- "running a CLI app, not running a physical terminal": the call starts a program. No terminal object is opened, passed or closed.
- "the size thing": no call takes a size to start. `resize` exists for an app that shows the program in a window.
- "How does rust deal with this?": see Precedent. Rust's own library has no terminal, and gives a program the person's with `Stdio::inherit`.

> We need to be an amazing choice for CLI apps. Think of the various needs of those before you design this

- "the various needs": [ways.md](ways.md) has each one, from clig.dev, clap, and the command of the program that asked.

> then design from first principles

- `## Architecture` starts from what exists when a command runs.

> **The trade:** we own a terminal, and version 1 waits until PHP# can open one.

- "own a terminal": `startInTerminal` with `keepAt`. The app that asked for it lets its own holder go for this.

12-27, on revision 8:

> is this clean, precedented, trackign from first principles, and congruent with the rest of our APIs surrounding it?

- [ways.md](ways.md) has the check.

## Related requests

- "we want to use rust as our target numbers".
- **12-26:** "WHY TWO precedented systems". One is copied here: Rust.

## Problem

A developer writes a command line app in PHP#. It can't open `vim` or `git commit` for the person, because every program it starts finds pipes. `list -h` takes `-h` as a path. `list --force .` loses the path. It can't ask `Move it? [y/N]`. A program that keeps Claude Code running can't be written at all, and that one waits today.

### Cause

1. `Process.run` and `Process.start` always open three pipes.
2. `Commands` splits the line without the types of the options, so a flag takes the next word.
3. `Console` knows lines of text alone.

**Root cause:** each class was made for the one need that asked for it. None was drawn from what a command line app needs, and the library's Precedent, .NET, has no answer for a program in a terminal.
**Also causes:** nothing else found.
**Proof:** on release 0.24.223, a program started by `run` says "not a tty", and `list -h`, `-c 3`, `--`, `--version` and a repeated `--tag` each fail.
**Decided by:** the PHP# orchestrator.

## Why

People and agents get good tools written in PHP#, and agents keep working when the program around them crashes.

## Goal

"make php# a great & fast CLI executor"

## Current state

`Commands` reads long options and prints help. `Console` reads and writes lines. `Process` captures a program, or talks to it in text.

## Solution

One way to start a program, where the starter says who gets its streams: the app, the person, or a terminal of the program's own. A `Console` that asks, shows progress and gives keys. And a command line that clap's users already know.

## Ways

[ways.md](ways.md) compares Rust's shape, which is chosen, with revision 6 and with a program that writes its own keeper. It also names what gives each need of a command line app.

## User's perspective

- **They can** do each line above, and test it without a process or a terminal.
- **Stays:** each call of today.
- **Changes:** a flag no longer takes the next word as its value, so `--force true` becomes `--force=true`. Wrong usage exits 2, not 1, as in clap. `write` leaves colors out of a file. `readLine` needs `await`, which `sharp build --fix` writes.

## UX

The app opens the person's editor:

```sharp
const editor = this.environment.variable("EDITOR") ?? "vi";
await this.process.run("sh", ["-c", `${editor} "$1"`, "sh", file], stdio: Stdio.Inherit);
```

It asks before it moves a file. The question shows as `Move it? [y/N]`:

```sharp
if (!await this.console.confirm("Move it?")) {
    return ExitCode.success;
}
```

It keeps Claude Code running. The first start, a crash and an update run the same lines:

```sharp
const claude = await this.process.attach(socket)
    ?? await this.process.startInTerminal("claude", directory: project, keepAt: socket);
while (await claude.readOutputChunk() is Bytes output) {
    this.windows.send(output);
}
this.windows.end(await claude.wait());
```

It shows that program full screen in the person's terminal:

```sharp
using screen = this.console.openScreen();
while (await screen.read() is KeyEvent|TerminalSize input) {
    match (input) {
        KeyEvent key => await claude.writeInputBytes(key.bytes),
        TerminalSize size => await claude.resize(size),
    };
}
```

A second function writes its output to `console.writeBytes`.

The command line, with the options the struct declares:

```text
$ tool list -c 3 --force --tag a --tag b -- -odd-name
$ tool lsit
error: unrecognized command 'lsit'. Did you mean 'list'?
$ tool completions zsh > ~/.zfunc/_tool
```

## Architecture

From nothing, four things exist when a command runs:

- **The command line** is one typed value.
- **A program** has a folder, an environment and three streams. Whoever starts it says where each goes.
- **The person** has one terminal, and one program uses it at a time.
- **A terminal** belongs to the program that runs in it. Its size belongs to the window that shows it, so starting needs none. It ends with its last holder, so a program that outlives the app needs another holder: the keeper, a small process of the runtime.

```diff
  Sharp.System
    Commands            reads the command line
+                       short and shared options, --, lists, root, completions
    Process             starts programs
+                       the person's streams, exec, startInTerminal, attach
    ChildProcess        a program on pipes
+                       its bytes
+   TerminalProcess     a program in a terminal of its own
+   the keeper          internal: holds a program at a path
  Sharp.IO
    Console             the person: lines of text
+                       bytes, questions, progress, a Screen
+   Style               colors
```

`Sharp.System` owns programs, and `Sharp.IO` owns the person. A terminal of a program and the person's terminal are never one object. [system.md](system.md) says what the runtime does for each, what fails, and what was tried.

[ways.md](ways.md) answers the five questions. One rule changes: the library copies .NET, and what makes a command line app copies Rust. Programs, the console and the command line are one such system. `Files`, `Path`, `ZipArchive` and the rest stay with .NET, and each `Precedent.md` names both by system. `PosixSignal` and `isInputRedirected` keep their names, because apps call them today.

## Sharp.System, `sharp/composer/library/Sharp/System`

### Capabilities

```diff
+- A PHP# developer can run a program in the person's own terminal, such as an editor.
+- A PHP# developer can start a program in a folder, with variables added or removed.
+- A PHP# developer can run a program in a terminal of its own.
+- A PHP# developer can keep that program running when the app crashes or updates.
+- A PHP# developer can ask a program to end with a signal, before ending it.
+- A PHP# developer can turn the app into another program.
+- A PHP# developer can exchange plain bytes with a program.
+- A PHP# developer can write an app with one command and no name for it.
+- A PHP# developer can give an option a short name, a description, and many values.
+- A person can press Tab to complete a command of the app.
```

### Precedent

Rust. Programs are `std::process`: `Stdio` and `CommandExt::exec`. The command line is clap, with clap_complete. A program in a terminal is `portable-pty`, whose size defaults to 80 by 24.

- Deviation: named parameters replace Rust's builder.
- Deviation: `run` does what Rust's `output` and `status` do, and pipes unless told otherwise, as today.
- Deviation: while a program runs on the person's streams, Ctrl+C reaches it alone. In Rust the app ends under an open editor.
- Deviation: the keeper. No crate has one, and `dtach` is the released program that does it: a path, and a program behind it.

### API

Each call of `Process` that starts a program also ends with `string? directory = null, Map<string, string?> environment = [:]`. A variable set to `null` is removed.

```sharp
// Process, beside exit, id and waitForSignal
async ProcessResult run(string program, List<string> arguments = [], Duration? timeout = null,
    Stdio stdio = Stdio.Piped);
ChildProcess start(string program, List<string> arguments = [],
    Stdio stdin = Stdio.Piped, Stdio stdout = Stdio.Piped, Stdio stderr = Stdio.Piped);
never exec(string program, List<string> arguments = []);
async TerminalProcess startInTerminal(string program, List<string> arguments = [],
    string? keepAt = null);
async TerminalProcess? attach(string path);
```

```sharp
public enum Stdio { case Piped; case Inherit; case Discard; }

public synchronized abstract class TerminalProcess
{
    // the same as on ChildProcess
    async void writeInput(string text);
    async void writeInputBytes(Bytes bytes);
    async Bytes? readOutputChunk();     // null once it ended
    async int wait(Duration? timeout = null);
    async void signal(PosixSignal signal);
    async void kill();

    async void resize(TerminalSize size);
}
```

`attach` gives `null` where nothing is kept. Its first bytes set the terminal's modes that the program turned on, then comes what nobody read, up to the newest 1 MiB. The newest `attach` takes over from an older one. A program finds a terminal that knows extended keys and answers for itself, also when no window shows it. `Stdio.Discard` is Rust's `null`, which is a value in PHP#.

```sharp
// ChildProcess, beside today's calls. It becomes abstract, so a test can fake it
async void writeInputBytes(Bytes bytes);
async Bytes? readOutputChunk();
async void signal(PosixSignal signal);

// Commands, beside add and run
Commands(Environment environment, Console console, string? version = null);
Commands root<TOptions : Object>(string description,
    Function<ExitCode|Async<ExitCode>(TOptions)> handler);
[Argument(string description = "")]
[Option(string description = "", string? short = null)]
```

The rules of the line, such as options that every command shares, stand in [system.md](system.md).

### Depends on

`Sharp.IO`, as today, now for `TerminalSize` too.

## Sharp.IO, `sharp/composer/library/Sharp/IO`

### Capabilities

```diff
+- A PHP# developer can color what the app writes, and a file gets it plain.
+- A PHP# developer can ask the person a yes or no, a text, a password, or a choice.
+- A PHP# developer can show how far a long job is.
+- A PHP# developer can use the whole terminal, and read each key and the window's size.
+- A PHP# developer can read and write plain bytes on the app's own input and output.
```

### Precedent

Rust. Keys and the full screen are crossterm. The questions are dialoguer's `Confirm`, `Input`, `Password` and `Select`. Progress is indicatif, and colors are `console::style` with anstream.

- Deviation: a `KeyEvent` also holds the bytes that were typed, so an app can pass it on. crossterm drops them.

### API

```sharp
// Console, beside today's calls
async string? readLine();         // waits, so it is async now
async Bytes? readChunk();
void writeBytes(Bytes bytes);
TerminalSize? size();             // null where no window is
async bool confirm(string question, bool defaultValue = false);
async string input(string question, string? defaultValue = null);
async string password(string question);
async T select<T>(string question, List<T> choices, Function<string(T)> label);
Progress progress(string label, int? total = null);
Screen openScreen();
```

```sharp
public abstract class Screen : Disposable
{
    async KeyEvent|TerminalSize|null read();     // null once the terminal is gone
    void draw(string frame);
}
public abstract class Progress : Disposable { void advance(int by = 1); }
public struct KeyEvent(Bytes bytes, string? name);           // "a", "up", "ctrl+c"
public struct TerminalSize(int columns, int rows);
```

`Style` has `bold`, `dim`, `underline`, `red`, `green`, `yellow`, `blue`, `magenta` and `cyan`. Each takes a text and gives it with that style, as in `Style.green("done")`.

Styles are left out where the stream is no terminal, and a question without one throws. [system.md](system.md) has each rule.

### Depends on

None changes.

## Sharp.Testing, `sharp/composer/library/Sharp/Testing`

### Capabilities

```diff
+- A PHP# developer can test an app that asks, draws, or starts programs, with no process and no terminal.
```

### Precedent

None changes: a fake for each effect, as `FakeProcess` is.

### API

- `FakeConsole` takes `answers` for questions, and `keys` and `size` for a `Screen`. `drawn` holds each frame.
- `FakeProcess` takes `terminals` and `kept`. `ran` holds each program, also one of `startInTerminal` and `exec`.
- `FakeProcess.start` gives the next `FakeChildProcess` of `children`. Today it throws, so a test can't start a program.
- `FakeChildProcess` and `FakeTerminalProcess` take `output` and an exit code. `written` and `sizes` hold what it was given.

### Depends on

None changes.

## Related work

Decisions: 093, which leaves plain PHP files out of a project.
Designs: `php-leaves-the-compiler/design.md`, whose native build this needs.
Other projects: the program that keeps agents running calls `startInTerminal` and `attach`.

## Overlaps

none

## Verification

On macOS and Linux, in the native build, in PHP#'s library tests:

- `run("sh", ["-c", "tty"], stdio: Stdio.Inherit)` in a terminal names that terminal. Ctrl+C there ends the program, and the app goes on.
- `less` fed through `start` with `stdout: Stdio.Inherit` reads keys, and quitting it early ends the app's writes with an `IOException`.
- The checks of the keeper in [system.md](system.md).
- An app that ends with an exception while a `Screen` is open leaves the shell with echo.
- `write(Style.red("x"))` into a pipe gives `x`.
- A binary file goes through `readChunk` and `writeBytes` unchanged.
- Each command line under `## UX`, and each one under Proof, gives what clap gives.

## Done when

- A PHP# app runs `claude` in a terminal of its own, and after `kill -9` of the app the next one types in it and reads the answer.
- A PHP# app opens `vim` on a file, and reads what the person saved.
- A PHP# app shows a running `claude` full screen and follows the window's size.
- `tool --json list`, `tool list -h`, `-c 3`, `--`, `--version` and two `--tag` work.

## Revisions

- 9: each name and shape is checked against the calls around it. A program in a terminal has the calls of `ChildProcess`.
- 7 and 8: drawn from Rust. 1 to 6: a terminal object.
