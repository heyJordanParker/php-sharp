# A PHP# program runs another program in a terminal, and hands it to a second process

## Request

The language owner, 12-26, quoting the proposal of a program that keeps agents running:

> **The trade:** we own a terminal, and version 1 waits until PHP# can open one.
>
> Submit this to the php# board & get it triaged, shaped, modeled.

- "own a terminal": a PHP# program starts Claude Code in one, reads it, writes to it and resizes it.
- "version 1 waits": every step that program takes has a call here, and none is left for later.

His words on 12-25: "also submit the request to php# as we plan this".

## Related requests

- **12-18:** "I don't want php to be part of our stack". The calls are PHP#'s own, in its Rust runtime.
- **12-26:** "use BUN as precedent".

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

A `Terminal` beside `ChildProcess`, raw input on `Console`, and sockets in `Sharp.Net`, whose local kind carries a terminal beside a message. Each waits with `await`.

## Ways

- **A, chosen:** Bun's shape. A message between two processes takes a terminal along.
- **B:** Ruby's. The receiver asks for the terminal that came with the last line, so it can ask at the wrong time.
- **C:** each open file as a number, as C and PHP have it. Any number compiles, and nobody owns it.

"we own a terminal" is a yes for all three. PHP#'s rule that a wrong use doesn't compile is a yes for A alone.

## User's perspective

- **They can** run any program that needs a terminal, show it in their own, serve it to others, and hand it to another process.
- **Stays:** `Process.run`, `Process.start` and all of `ChildProcess`.
- **They give up** nothing.

## UX

A holder starts agents and keeps them. [holder.md](holder.md) has it whole.

```sharp
private async void start(LocalConnection builder, Start ask)
{
    using terminal =
        this.process.startInTerminal(ask.program, new TerminalSize(100, 30), ask.arguments, ask.directory);
    await builder.send(ask.id, terminal);

    while (await terminal.read() is Bytes output) {
        await this.show(ask.id, output);
    }
}
```

The builder keeps the copy it got. When the holder crashes, it sends that copy to the next one, which reads on:

```sharp
using message = await builder.receive();
if (message?.terminal is Terminal terminal) {
    await terminal.write("continue\r".toBytes());
}
```

A viewer shows it in the developer's own terminal:

```sharp
using screen = this.console.openRaw();
while (await screen.read() is Bytes typed) {
    await holder.write(typed);
}
```

What doesn't compile: a terminal sent over a network connection, one that nobody closes, and keys read outside raw mode.

What fails when it runs, each as an `IOException` that names it: a program that isn't there, a port or a path in use, and `openRaw` where the input is no terminal.

## Architecture

```diff
  Sharp.System
    ChildProcess        a program on pipes
+   Terminal            a program in a terminal of its own
  Sharp.IO
    Console             lines of text
+   RawConsole          each key, and the size of the window
  Sharp.Net
+   Sockets             listens and connects, on the network and on this computer
```

### Who owns what

- **A terminal lives while any process holds it.** Sending one gives the receiver a second hold, and each process closes its own. When the last one closes, the system ends the program with `SIGHUP`.
- **One process reads.** A byte that one read is gone for the other, so a keeper only keeps its copy. Nothing reads until `read` is called.
- **The started program gets the terminal and no other open file** of the program that started it.
- **A connection belongs to the function `serve` gives it to,** and closes when that ends. An error in it ends that connection alone.

### Waiting

Each wait is the runtime's loop on kqueue or epoll, so 100 idle terminals work 0 seconds. `ChildProcess` moves to it too: its `readOutputLine` lets other calls go on, and its `wait` no longer looks every millisecond.

[system.md](system.md) says which calls of macOS and Linux do each step, and what was tried.

The five questions:

1. Yes, Bun. It hands over sockets only, so the terminal in a message is PHP#'s own step.
2. Yes, for a terminal and the sockets.
3. `Who owns what`.
4. Yes, once the native build runs async methods side by side.
5. Yes. Pipes and terminals are two needs: Claude Code behaves differently on each.

No decision is added.

## Sharp.System, `sharp/composer/library/Sharp/System`

### Capabilities

```diff
+- A PHP# developer can run a program in a terminal of its own. (not built)
+- A PHP# developer can wait for many programs at once. (not built)
```

### Precedent

```diff
+ - A program in a terminal: Bun, `Bun.spawn` with `terminal`.
+   - Deviation: `read` in place of a `data` callback <- a process that only keeps a copy must not read.
```

### API

```sharp
public effect abstract class Process
{
    public abstract Terminal startInTerminal(
        string program,
        TerminalSize size,
        List<string> arguments = [],
        string? directory = null,
        Map<string, string> environment = [:],
    );
}

public class Terminal : Disposable
{
    public async Bytes? read();             // null once the program ended
    public async void write(Bytes input);
    public void resize(TerminalSize size);
    public void dispose();
}

public struct TerminalSize(int columns, int rows);
```

`environment` adds to the program's own.

### Depends on

`sharp/runtime`.

## Sharp.IO, `sharp/composer/library/Sharp/IO`

### Capabilities

```diff
+- A PHP# developer can read each key as it is typed, and follow the size of the window. (not built)
```

### Precedent

```diff
+ - Raw input: Bun, `process.stdin.setRawMode`, `columns` and `resize`.
+   - Deviation: `using` gives the terminal back as it was <- a crash would leave the developer's shell without echo.
```

### API

```sharp
public effect abstract class Console
{
    public abstract RawConsole openRaw();
}

public class RawConsole : Disposable
{
    public async Bytes? read();
    public async void write(Bytes output);
    public TerminalSize size();
    public async TerminalSize resized(TerminalSize known);   // returns once the size differs from `known`
    public void dispose();
}
```

### Depends on

`Sharp.System`, for `TerminalSize`.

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
+- A PHP# developer can send messages between two programs on one computer. (not built)
+- A PHP# developer can hand an open terminal to another program. (not built)
```

### Precedent

```diff
  - MCP tools: the official C# MCP SDK, `McpServerTool`.
  - Requests to other servers: .NET's `HttpClient` on `SocketsHttpHandler`.
+ - Sockets: Bun, `Bun.listen` and `Bun.connect` with `unix`, and `send(message, handle)` between processes.
+   - Deviation: a message takes a terminal, between any two programs of one user <- Bun's takes a socket, from a parent to its child.
```

### API

```sharp
public effect abstract class Sockets
{
    public abstract Listener<Connection> listen(string host, int port);
    public abstract async Connection connect(string host, int port);
    public abstract Listener<LocalConnection> listenLocal(string path);
    public abstract async LocalConnection connectLocal(string path);
}

public class Listener<T> : Disposable
{
    public async void serve(Function<Async<void>(T)> each);
    public void dispose();
}

public class Connection : Disposable
{
    public async Bytes? read();
    public async void write(Bytes data);
    public void dispose();
}

public class LocalConnection : Disposable
{
    public async void send(string text, Terminal? terminal = null);
    public async Message? receive();
    public void dispose();
}

public class Message : Disposable
{
    public string text { get; }
    public Terminal? terminal { get; }
    public void dispose();
}
```

`listenLocal` lets the user's own programs in alone, and takes over the path of a listener that is gone.

### Depends on

`Sharp.System`, for `Terminal`.

## Related work

Decisions: 093, which leaves plain PHP files out of a project. Designs: `php-leaves-the-compiler/design.md` brings async methods to the native build, and this is built on it.

## Overlaps

`a-test-counts-processor-seconds/design.md` notes each wait in the same loop.

## Verification

On macOS and Linux, in the native build:

- A test for each call, with a shell as the program.
- The holder of [holder.md](holder.md) keeps 100 terminals. While they print nothing, it works 0 seconds in a minute.
- The program it starts lists its open files, and finds the terminal alone.
- A viewer that is ended with an exception leaves the shell with echo.

## Done when

- A PHP# program runs `claude` in a new terminal, reads, writes and resizes it.
- After `kill -9` of the first process, the second types in that terminal and reads the answer.
- A program shows it in its own terminal in raw mode, and follows its size.
- 100 terminals and sockets are waited for at once.

## Revisions

1. The first.
