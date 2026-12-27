--TEST--
.mcp(path) serves each [McpTool] route beside it and each .tool, in the protocols of 2026-07-28 and 2025-06-18
--FILE--
<?php
require __DIR__ . '/program.inc';

$root = program_project('mcp-routes', 'vendor', [
    'app/Paths.sharp' => <<<'SHARP'
namespace App;

import Sharp.Net.RoutePath;

internal static class Paths
{
    internal static RoutePath<NoRoute> mcp => new RoutePath<NoRoute>("/desk/mcp");
    internal static RoutePath<Search> search => new RoutePath<Search>("/desk/orders");
    internal static RoutePath<Find> find => new RoutePath<Find>("/desk/orders/{id}");
    internal static RoutePath<NoRoute> ping => new RoutePath<NoRoute>("/desk/ping");
    internal static RoutePath<NoRoute> other => new RoutePath<NoRoute>("/staff/mcp");
}

SHARP,
    'app/NoRoute.sharp' => <<<'SHARP'
namespace App;

internal struct NoRoute
{
    public NoRoute() {}
}

SHARP,
    'app/Search.sharp' => <<<'SHARP'
namespace App;

internal struct Search
{
    public Search(internal string text { get; }, internal string state { get; }) {}
}

SHARP,
    'app/Find.sharp' => <<<'SHARP'
namespace App;

internal struct Find
{
    public Find(internal int id { get; }) {}
}

SHARP,
    'app/Order.sharp' => <<<'SHARP'
namespace App;

internal struct Order
{
    public Order(internal int id { get; }, internal string customer { get; }) {}
}

SHARP,
    'app/Missing.sharp' => <<<'SHARP'
namespace App;

import Sharp.Net.StatusError;

internal struct Missing : StatusError
{
    public Missing(public int status { get; }) {}

    public string message => "This order isn't on your desk.";
}

SHARP,
    'app/Desk.sharp' => <<<'SHARP'
namespace App;

import Sharp.Net.Created;
import Sharp.Net.FileContent;
import Sharp.Net.McpTool;

public class Desk
{
    [McpTool("Finds orders.")]
    public List<Order> search(Search search) => [new Order(7, `${search.text} ${search.state}`)];

    [McpTool("Finds one order.")]
    public Result<Order, Missing> find(Find find) =>
        find.id == 7 ? Result.Ok(new Order(7, "Ada")) : Result.Err(new Missing(find.id == 3 ? 403 : 404));

    [McpTool("Adds an order.", name: "add")]
    public Created<Order> create(Find find) => new Created(new Order(find.id, "Mia"), "/desk/orders/8");

    [McpTool("Prints an order.")]
    public FileContent print(Find find) => new FileContent("ab".toBytes(), "application/pdf");

    internal string ping(NoRoute route) => "pong";
}

SHARP,
    'app/Module.sharp' => <<<'SHARP'
namespace App;

module
{
    transient Desk = Desk;
}

SHARP,
    'app/Web.sharp' => <<<'SHARP'
namespace App;

import Sharp.Net.HttpContext;
import Sharp.Net.HttpResponse;
import Sharp.Net.Routes;

public class Web
{
    public Web(private Desk desk) {}

    public void main(HttpContext context)
    {
        new Routes(context)
            .group("/desk", this.open, (Routes desk) => desk
                .mcp(Paths.mcp)
                .tool(this.desk.create)
                .tool(this.desk.print)
                .get(Paths.search, this.desk.search, ["state" : "open"])
                .get(Paths.find, this.desk.find)
                .get(Paths.ping, this.desk.ping));
    }

    private async HttpResponse open(HttpContext context, Function<Async<HttpResponse>(HttpContext)> next) =>
        await next(context);
}

SHARP,
    'app/Console/Agent.sharp' => <<<'SHARP'
namespace App.Console;

import App.Web;
import Sharp.IO.Console;
import Sharp.Net.HttpMethod;
import Sharp.Net.HttpRequest;
import Sharp.System.ExitCode;
import Sharp.Testing.TestServer;

public class Agent
{
    public Agent(private Console console) {}

    public ExitCode main()
    {
        this.modern("server/discover", null, "");
        this.modern("tools/list", null, "");
        this.modern("tools/call", "search", `,"arguments":{"text":"ada"}`);
        this.modern("tools/call", "find", `,"arguments":{"id":9}`);
        this.modern("tools/call", "find", `,"arguments":{"id":3}`);
        this.modern("tools/call", "add", `,"arguments":{"id":8}`);
        this.modern("tools/call", "print", `,"arguments":{"id":7}`);
        this.modern("tools/call", "ping", "");
        this.modern("resources/list", null, "");
        this.send(["content-type" : "application/json"], `{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}`);
        this.send(["content-type" : "application/json"], `{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"search","arguments":{"text":"bo"}}}`);
        this.send(
            ["content-type" : "application/json", "mcp-protocol-version" : "2026-07-28", "mcp-method" : "tools/list"],
            `{"jsonrpc":"2.0","id":3,"method":"ping","params":{"_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientCapabilities":{}}}}`,
        );
        this.send(
            ["content-type" : "application/json", "mcp-protocol-version" : "1900-01-01", "mcp-method" : "tools/list"],
            `{"jsonrpc":"2.0","id":4,"method":"tools/list","params":{"_meta":{"io.modelcontextprotocol/protocolVersion":"1900-01-01","io.modelcontextprotocol/clientCapabilities":{}}}}`,
        );
        this.send(["content-type" : "text/plain"], "{}");

        return ExitCode.success;
    }

    private void modern(string method, string? name, string rest)
    {
        const named = name is string tool ? `"name":"${tool}",` : "";
        this.send(
            [
                "content-type" : "application/json",
                "mcp-protocol-version" : "2026-07-28",
                "mcp-method" : method,
                "mcp-name" : name ?? "",
            ],
            `{"jsonrpc":"2.0","id":1,"method":"${method}","params":{${named}"_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientCapabilities":{}}${rest}}}`,
        );
    }

    private void send(Map<string, string> headers, string body)
    {
        const answer = new TestServer<Web>().send(
            new HttpRequest(HttpMethod.Post, "http://localhost/desk/mcp", headers, body: body.toBytes()),
        );
        this.console.writeLine(`${answer.status} ${answer.body.toText()}`);
    }
}

SHARP,
]);

run_program($root, 'app/Console/Agent.sharp');

remove_project($root);
?>
--EXPECT--
