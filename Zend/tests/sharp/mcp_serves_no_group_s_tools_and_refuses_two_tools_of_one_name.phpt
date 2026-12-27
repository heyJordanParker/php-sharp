--TEST--
.mcp serves no tool of a group below it, a group's .mcp answers past its filter, and two tools of one name throw
--FILE--
<?php
require __DIR__ . '/program.inc';

$root = program_project('mcp-groups', 'vendor', [
    'app/Paths.sharp' => <<<'SHARP'
namespace App;

import Sharp.Net.RoutePath;

internal static class Paths
{
    internal static RoutePath<NoRoute> mcp => new RoutePath<NoRoute>("/mcp");
    internal static RoutePath<NoRoute> desk => new RoutePath<NoRoute>("/desk/mcp");
    internal static RoutePath<NoRoute> twice => new RoutePath<NoRoute>("/twice/mcp");
}

SHARP,
    'app/NoRoute.sharp' => <<<'SHARP'
namespace App;

internal struct NoRoute
{
    public NoRoute() {}
}

SHARP,
    'app/Desk.sharp' => <<<'SHARP'
namespace App;

import Sharp.Net.McpTool;

public class Desk
{
    [McpTool("Orders more.", name: "restock")]
    public string restock(NoRoute route) => "done";
}

SHARP,
    'app/Shop.sharp' => <<<'SHARP'
namespace App;

import Sharp.Net.McpTool;

public class Shop
{
    [McpTool("Orders more too.", name: "restock")]
    public string again(NoRoute route) => "done";
}

SHARP,
    'app/Module.sharp' => <<<'SHARP'
namespace App;

module
{
    transient Desk = Desk;
    transient Shop = Shop;
}

SHARP,
    'app/Web.sharp' => <<<'SHARP'
namespace App;

import Sharp.Net.HttpContext;
import Sharp.Net.HttpResponse;
import Sharp.Net.Routes;

public class Web
{
    public Web(private Desk desk, private Shop shop) {}

    public void main(HttpContext context)
    {
        new Routes(context)
            .mcp(Paths.mcp)
            .group("/desk", this.closed, (Routes desk) => desk
                .mcp(Paths.desk)
                .tool(this.desk.restock))
            .group("/twice", this.open, (Routes twice) => twice
                .mcp(Paths.twice)
                .tool(this.desk.restock)
                .tool(this.shop.again));
    }

    private async HttpResponse open(HttpContext context, Function<Async<HttpResponse>(HttpContext)> next) =>
        await next(context);

    private async HttpResponse closed(HttpContext context, Function<Async<HttpResponse>(HttpContext)> next) =>
        HttpResponse.statusCode(401);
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
        for (const url of ["/mcp", "/desk/mcp", "/twice/mcp"]) {
            const answer = new TestServer<Web>().send(new HttpRequest(
                HttpMethod.Post,
                `http://localhost${url}`,
                ["content-type" : "application/json"],
                body: `{"jsonrpc":"2.0","id":1,"method":"tools/list"}`.toBytes(),
            ));
            this.console.writeLine(`${answer.status} ${answer.body.toText()}`);
        }

        return ExitCode.success;
    }
}

SHARP,
]);

run_program($root, 'app/Console/Agent.sharp');

remove_project($root);
?>
--EXPECT--
php app/Console/Agent.sharp
  200 {"jsonrpc":"2.0","id":1,"result":{"tools":[]}}
  401
  error: InvalidOperationException: `App.Desk.restock` and `App.Shop.again` are both the tool `restock` of one MCP server: give one another name in its `[McpTool]`
    at app/Web.sharp:21
exit 101
