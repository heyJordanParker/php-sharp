# A PHP# program runs another program in a terminal, and hands it to a second process

## Request

The language owner, 12-26, quoting the proposal of a program that keeps agents running:

> **The trade:** we own a terminal, and version 1 waits until PHP# can open one.
>
> Submit this to the php# board & get it triaged, shaped, modeled.

- "own a terminal": a PHP# program starts Claude Code in one, reads it, writes to it and resizes it.
- "version 1 waits": every step of that program has a call here, as its builder checked.

On 12-25: "also submit the request to php# as we plan this".

## Related requests

- **12-18:** "I don't want php to be part of our stack". The calls are PHP#'s own, in its Rust runtime.
- **12-26:** "we want to use BUN as a precedent, not dotnet". He said it about the command line, and the library stays with .NET.
- **12-26:** "does this follow the system precedent we have for that system, does it track from first principles & is this clean? update it if not". Revision 3 copied Bun, which the library doesn't, so this one is redrawn.

## Problem

A developer writes a program that keeps an agent running while its window closes, updates or crashes. It has to hold the agent's terminal, and hand it to the next holder. In PHP# it can't: `Process.start` gives pipes, and Claude Code finds no terminal.

### Cause

1. `Process.start` opens three pipes.
2. PHP's calls for the rest write into a variable they are given, and PHP# passes values alone.

**Root cause:** PHP#'s library follows .NET, which has no terminal and no way to hand one over.
**Also causes:** a PHP# program can't listen on a socket, except as a web server. `ChildProcess.readOutputLine` stops every other call while it waits.
**Proof:** `SystemProcess.sharp`, and a prototype in plain PHP that did each step.
**Decided by:** the PHP# orchestrator.

## Why

Agents keep working when the program around them crashes.

## Goal

"version 1 waits until PHP# can open one"

## Current state

`Sharp.System` starts programs on pipes. `Sharp.IO.Console` reads whole lines. `Sharp.Net` has HTTP, mail and DNS.

## Solution

A terminal that a program opens and starts another one in, the bytes of its own console, and sockets whose local kind carries a terminal along.

## Ways

[ways.md](ways.md) compares .NET's shape, which is chosen, with Bun's and C's.

## User's perspective

- **They can** run any program that needs a terminal, show it in their own, hand it to another process, and test the code that does so.
- **Stays:** `Process.run`, `Process.start` and all of `ChildProcess`.
- **They give up** nothing.

## UX

A holder starts agents and keeps them. [holder.md](holder.md) has it whole.

```sharp
private async void start(UnixStream builder, Ask ask)
{
    using terminal = this.process.openTerminal(new TerminalSize(100, 30));
    const claude = this.process.startInTerminal(terminal, "claude", directory: ask.directory);
    await builder.send(`${claude.id}\n`.toBytes(), terminal);

    while (await terminal.read() is Bytes output) {
        await this.show(ask.id, output);
    }
}
```

The builder keeps the copy it got. When the holder crashes, it sends that copy to the next one, which reads on. It asks Claude Code to draw its screen again:

```sharp
const kept = await this.keptBy(builder);
this.process.open(kept.id).signal(PosixSignal.SIGCONT);
await kept.terminal.write("continue\r".toBytes());
```

A viewer shows it in the developer's own terminal with `openRaw`, and follows the size of the window.

What doesn't compile: a terminal sent over a network connection, one that nobody closes, and a program in a terminal asked for its pipes.

## Architecture

```diff
  Sharp.IO
    Console             lines of text
+                       its bytes as they come, and the size of its window
+   Stream              bytes in and out, and a close
+   Terminal            a Stream with a size
  Sharp.System
    ChildProcess        a program on pipes, now a ProcessHandle with pipes
+   ProcessHandle       a program: its id, its signals and its end
  Sharp.Net
+   Sockets             listens and connects, on the network and on this computer
  Sharp.Testing
+   FakeTerminal, FakeStream, FakeSockets
```

From first principles there are three things: a terminal, which is an open file with a size. A program, which is an id. A connection, which carries bytes. Each is one type, and whatever carries bytes is a `Stream`.

### Who owns what

- **A terminal lives while any process holds it.** Sending one gives the receiver a second hold, and each process closes its own. When the last one closes, the system tells the program with `SIGHUP`.
- **A program lives by itself.** A process that has its id signals or kills it, whoever holds its terminal.
- **One process reads.** A byte that one read is gone for the other, so a keeper only keeps its copy. Nothing reads until `read` is called.
- **The started program gets the terminal and no other open file** of the program that started it.
- **A connection belongs to the function `serve` gives it to,** and closes when that ends. An error in it ends that connection alone.

### Waiting

Each wait is the runtime's loop on kqueue or epoll, so 100 idle terminals work 0 seconds. `ChildProcess` moves to it too, and lets other calls go on.

[system.md](system.md) says which calls of macOS and Linux do each step, what fails and how, and what was tried.

The five questions:

1. The library's one Precedent: .NET's base library, and Rust's standard library where .NET has no type.
2. Yes. Each part below names its type there. Raw mode alone has none in either, and says so.
3. The three things above.
4. Yes, once the native build runs async methods side by side.
5. Yes. Pipes and terminals are two needs.

No decision is added. The library's Precedent stood in a list outside the repository, so it goes into both files below.

## Sharp.System, `sharp/composer/library/Sharp/System`

### Capabilities

```diff
+- A PHP# developer can run a program in a terminal of its own. (not built)
+- A PHP# developer can wait for many programs at once. (not built)
+- A PHP# developer can send a signal to another program by its id, or kill it. (not built)
+- A PHP# developer can turn the running program into another one, in the same terminal. (not built)
```

### Precedent

```diff
+ - The library: .NET's base library, and Rust's standard library where .NET has no type.
+ - A program in a terminal: .NET's draft for version 12, `PseudoTerminal` and `Process.StartInPseudoTerminal`.
+ - A program by its id: .NET 11's `SafeProcessHandle`, with `Open`, `ProcessId`, `Signal`, `Kill` and `WaitForExit`.
+ - Turning into another program: Rust's `CommandExt::exec`.
```

### API

```sharp
public effect abstract class Process
{
    public abstract Terminal openTerminal(TerminalSize size);

    public abstract ProcessHandle startInTerminal(
        Terminal terminal,
        string program,
        List<string> arguments = [],
        string? directory = null,
        Map<string, string> environment = [:],
    );

    public abstract ProcessHandle open(int id);

    public abstract never exec(string program, List<string> arguments = []);
}

public abstract class ProcessHandle
{
    public abstract int id { get; }
    public abstract async void signal(PosixSignal signal);
    public abstract async void kill();
    public abstract async int? wait(Duration? timeout = null);   // its exit code
}

public synchronized class ChildProcess : ProcessHandle   // the rest as today
```

`wait` gives null for a program that another one started, because the system tells its exit code to the parent alone. `environment` adds to the program's own. `PosixSignal` gains `SIGCONT` and `SIGWINCH`, as .NET's has them. A signal that came since the last `waitForSignal` ends the next one at once.

### Depends on

`Sharp.IO`, as today, now for `Terminal` too.

## Sharp.IO, `sharp/composer/library/Sharp/IO`

### Capabilities

```diff
+- A PHP# developer can read each key as it is typed, and follow the size of the window. (not built)
+- A PHP# developer can read and write bytes on a program's standard input and output, also through a pipe. (not built)
```

### Precedent

```diff
+ - The library: .NET's base library, and Rust's standard library where .NET has no type.
+ - Bytes in and out: .NET's `Stream`.
+ - A terminal: .NET's draft for version 12, `PseudoTerminal`, with `Resize`.
+ - The window: .NET's `Console.WindowWidth` and `WindowHeight`.
+ - Raw input: .NET's `Console.OpenStandardInput`.
+   - Deviation: `openRaw` turns the terminal's own editing off until it is closed <- neither .NET nor Rust can, and Ctrl+C has to reach Claude Code.
```

### API

```sharp
public effect abstract class Console
{
    public abstract Stream openRaw();
    public abstract TerminalSize? windowSize();   // null where no window is
}

public abstract class Stream : Disposable
{
    public abstract async Bytes? read();          // null at the end
    public abstract async void write(Bytes data);
    public abstract void dispose();
}

public abstract class Terminal : Stream
{
    public abstract void resize(TerminalSize size);
}

public struct TerminalSize(int columns, int rows);
```

On a pipe, `openRaw` reads and writes the same bytes and changes no mode.

### Depends on

None changes.

## Sharp.Net, `sharp/composer/library/Sharp/Net`

### Capabilities

```diff
 # Sharp.Net
 
 ## Routes and answers
 - A PHP# developer can answer an address with a page, JSON, text, a file, a redirect or a status.
 - A PHP# developer can read an address, its query, a form or a JSON body into one type.
 - A PHP# developer can trust that a value the type refuses answers 400 and names each wrong field.
 - A PHP# developer can build a link from the same declaration that answers it.
 - A PHP# developer can put a group of addresses behind a filter, such as a sign-in.
 - A PHP# developer can answer every address that no route holds.
 - A PHP# developer can let the pages of another site call an address.
 
 ## Visitors
 - A PHP# developer can sign a visitor in and out, and remember them.
 - A PHP# developer can sign in a second kind of user, such as an admin, beside the first.
 - A PHP# developer can end every sign-in of a user whose password changed.
 - A PHP# developer can decide what a signed-in user may do.
 - A PHP# developer can sign in a program with a bearer token.
 - A PHP# developer can send a link that resets a password or confirms an email address.
 - A PHP# developer can keep values for a visitor between requests.
 - A PHP# developer can read and write a cookie, and encrypt what it holds.
 - A PHP# developer can sign a link, so it can't be changed and ends in time.
 - A PHP# developer can trust that another site can't post a form in a visitor's name.
 - A PHP# developer can limit how often a client calls an address.
 - A PHP# developer can serve several tenants from one app.
 
 ## Agents
 - A PHP# developer can let an agent call a method as an MCP tool.
 - A PHP# developer can give an MCP tool its own name.
 - A PHP# developer can answer an MCP tool's call with structured content, or with a refusal.
 - A PHP# developer can await in an MCP tool.
 - A PHP# developer can serve a base class's MCP tools beside a class's own.
 - A PHP# developer can get the JSON Schema of a type that holds itself.
 
 ## Other servers
 - A PHP# developer can send a request to another server.
 - A PHP# developer can send a request to the exact address the app checked.
 - A PHP# developer can limit how long a request takes to connect.
 - A PHP# developer can choose whether a request follows redirects.
 - A PHP# developer can send an email.
 - A PHP# developer can look up a name in DNS.
 - A PHP# developer can read and build a URL, an IP address and an email address.
+
+## Sockets
+- A PHP# developer can listen on a port, and connect to one. (not built)
+- A PHP# developer can connect to a program on the same computer by a path, and listen on one. (not built)
+- A PHP# developer can hand an open terminal to another program. (not built)
```

### Precedent

```diff
  - MCP tools: the official C# MCP SDK, `McpServerTool`.
  - Requests to other servers: .NET's `HttpClient` on `SocketsHttpHandler`.
+ - Connections: .NET's `TcpListener` and `TcpClient`, whose bytes are a `Stream`.
+ - Serving each connection: Kestrel's `ConnectionHandler`. The connection closes when its function ends.
+ - Handing over a terminal: Rust's `UnixListener` and `UnixStream`, with `SocketAncillary`. .NET has no such call on macOS and Linux.
```

### API

```sharp
public effect abstract class Sockets
{
    public abstract Listener<Stream> listenTcp(string host, int port);
    public abstract async Stream connectTcp(string host, int port);
    public abstract Listener<UnixStream> listenUnix(string path);
    public abstract async UnixStream connectUnix(string path);
}

public abstract class Listener<T> : Disposable
{
    public abstract async void serve(Function<Async<void>(T)> each);
    public abstract void dispose();
}

public abstract class UnixStream : Stream
{
    public abstract async void send(Bytes data, Terminal terminal);
    public abstract async Received? receive();
}

public class Received : Disposable
{
    public Bytes data { get; }
    public Terminal? terminal { get; }
    public void dispose();
}
```

`receive` gives the next bytes, and the terminal that came with them. Nothing of PHP#'s own stands in the bytes, so `connectUnix` also reaches Docker or an ssh agent. `listenUnix` lets the user's own programs in alone, and takes over the path of a listener that is gone.

### Depends on

`Sharp.IO`, for `Stream` and `Terminal`.

## Sharp.Testing, `sharp/composer/library/Sharp/Testing`

### Capabilities

```diff
+- A PHP# developer can test a program that uses a terminal or a socket, with no process and no port. (not built)
```

### Precedent

None changes: a fake for each effect, as `FakeProcess` is.

### API

```sharp
public class FakeStream : Stream
{
    public FakeStream(List<string> input = []);
    public string written { get; }
}

public class FakeTerminal : Terminal
{
    public FakeTerminal(List<string> output = []);
    public string written { get; }
    public List<TerminalSize> sizes { get; }
}

public class FakeSockets : Sockets
{
    public void close();   // each `serve` ends, as when its listener is disposed
}
```

- `FakeProcess` takes `terminals`, and `openTerminal` gives the next. `ran` holds each program, also one that `exec` turned into. `signals` and `killed` hold what a `ProcessHandle` was told, by id.
- `FakeConsole` takes `raw` and `sizes`, for `openRaw` and `windowSize`.
- `FakeSockets` joins a `connect` of the test with its `listen`, in memory. `send` carries a `FakeTerminal` along.

### Depends on

None changes.

## Related work

Decisions: 093, which leaves plain PHP files out of a project. Designs: `php-leaves-the-compiler/design.md` brings async methods to the native build, and this is built on it.

## Overlaps

`a-test-counts-processor-seconds/design.md` notes each wait in the same loop.

## Verification

On macOS and Linux, in the native build:

- A test for each call, with a shell as the program.
- The holder of [holder.md](holder.md) keeps 100 terminals. While they print nothing, it works 0 seconds in a minute.
- The program it starts lists its open files, and finds the terminal alone.
- After `wait` gave the exit code, `open` on the program's id fails. `wait` also ends while a program that was started inside holds the terminal.
- `connectUnix` asks a running ssh agent for its keys.
- A viewer that is ended with an exception leaves the shell with echo.
- A program that ignores `SIGHUP` ends on `kill` from the second holder, and so does a shell while a command runs in it.
- The test in [holder.md](holder.md) runs with fakes alone.
- A binary frame comes through a pipe unchanged, while a socket is waited for.

## Done when

- A PHP# program runs `claude` in a new terminal, reads, writes and resizes it.
- After `kill -9` of the first process, the second types in that terminal and reads the answer.
- A program shows it in its own terminal in raw mode, and follows its size.
- 100 terminals and sockets are waited for at once.

## Revisions

1. The first.
2. A terminal takes signals and an end, `openRaw` works on a pipe, `exec` is added, and each new type has a fake. `TerminalSize` moved to `Sharp.IO`, so no two parts use each other.
3. The wording of `signal` and `kill`.
4. The library's own Precedent, .NET and then Rust, in place of Bun's. A terminal and the program in it are two things, all bytes go through one `Stream`, and `RawConsole`, `Connection` and `resized` are gone.
5. A program that ended leaves the system's list.
6. Each program is a `ProcessHandle`, with its end. `ChildProcess` is one with pipes. A local connection is a plain `Stream` that can take a terminal along, so `Message` is gone.
