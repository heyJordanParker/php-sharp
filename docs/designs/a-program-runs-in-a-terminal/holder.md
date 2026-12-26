# A program that keeps agents running

Each agent has a local connection of its own to the builder, which keeps a copy of its terminal. An update and a crash are the same: the holder ends, and the builder gives its copies to the next one.

```sharp title="app/Holder.sharp"
public class Holder
{
    public Holder(private Process process, private Sockets sockets, private Agents agents) {}

    public async void run(string path, int port)
    {
        using builders = this.sockets.listenUnix(path);
        using viewers = this.sockets.listenTcp("127.0.0.1", port);

        await Async.parallel(
            builders.serve(builder => this.hold(builder)),
            viewers.serve(viewer => this.view(viewer)),
        );
    }

    private async void hold(UnixStream builder)
    {
        using lines = new Lines(builder);
        const line = await lines.next();
        if (line is null) {
            return;
        }
        if (lines.terminal is Terminal kept) {
            await this.agents.show(Json.parse<Started>(line).unwrap(), kept);
            return;
        }
        const ask = Json.parse<Ask>(line).unwrap();

        using terminal = this.process.openTerminal(ask.size);
        const program = this.process.startInTerminal(terminal, ask.program, ask.arguments, ask.directory);
        const started = new Started(ask.id, program.id);
        await builder.send(`${Json.encode(started)}\n`.toBytes(), terminal);
        await this.agents.show(started, terminal);
    }

    private async void view(Stream viewer)
    {
        await this.agents.join(viewer);
    }
}
```

`Lines` is the app's own too: it calls `receive` until a line is whole, and keeps the terminal that came with it. `Started` holds the agent's name and its program's id, so each holder can signal it. `Agents` is the app's own: `show` reads a terminal until its program ends, and writes each output to its viewers. `join` reads which agent a viewer wants, and passes on what it types.

When the builder ended instead, the next one asks for all, and `Agents` sends each terminal it holds.

## A viewer

A viewer shows it in the developer's own terminal:

```sharp
using screen = this.console.openRaw();
while (await screen.read() is Bytes typed) {
    await holder.write(typed);
}
```

It follows the window with `await this.process.waitForSignal(PosixSignal.SIGWINCH)` and `this.console.windowSize()`.

## Its test

```sharp title="tests/HolderTests.sharp"
module : App { scoped Process = FakeProcess; scoped Sockets = FakeSockets; }

public final class HolderTests
{
    public HolderTests(private Holder holder, private FakeSockets sockets) {}

    [Test]
    public async void aStartedTerminalReachesTheBuilder()
    {
        await Async.parallel(this.holder.run("/tmp/holder", 7000), this.startsAnAgent());
    }

    private async void startsAnAgent()
    {
        using builder = await this.sockets.connectUnix("/tmp/holder");
        await builder.write(`${Json.encode(new Ask("a1", "claude", new TerminalSize(100, 30)))}\n`.toBytes());

        using answer = await builder.receive();
        Expect.that(answer?.terminal is not null);
        this.sockets.close();
    }
}
```
