# A program that keeps agents running

Each agent has a local connection of its own to the builder, which keeps a copy of its terminal. An update and a crash are the same: the holder ends, and the builder gives its copies to the next one.

```sharp title="app/Holder.sharp"
public class Holder
{
    public Holder(private Process process, private Sockets sockets, private Agents agents) {}

    public async void run(string path, int port)
    {
        using builders = this.sockets.listenLocal(path);
        using viewers = this.sockets.listen("127.0.0.1", port);

        await Async.parallel(
            builders.serve(builder => this.hold(builder)),
            viewers.serve(viewer => this.view(viewer)),
        );
    }

    private async void hold(LocalConnection builder)
    {
        using message = await builder.receive();
        if (message is null) {
            return;
        }
        const ask = Json.parse<Ask>(message.text).unwrap();
        if (message.terminal is Terminal kept) {
            await this.agents.show(ask.id, kept);
            return;
        }

        using terminal = this.process.startInTerminal(ask.program, ask.size, ask.arguments, ask.directory);
        await builder.send(ask.id, terminal);
        await this.agents.show(ask.id, terminal);
    }

    private async void view(Connection viewer)
    {
        await this.agents.join(viewer);
    }
}
```

`Agents` is the app's own: `show` reads a terminal until its program ends, and writes each output to its viewers. `join` reads which agent a viewer wants, and passes on what it types.
