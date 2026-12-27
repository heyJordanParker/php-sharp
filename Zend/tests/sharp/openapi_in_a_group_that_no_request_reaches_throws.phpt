--TEST--
.openapi in a group, for a path no request reaches there and no line above writes, throws and names both
--FILE--
<?php
require __DIR__ . '/program.inc';

$root = program_project('openapi-unreached', 'vendor', [
    'app/Paths.sharp' => <<<'SHARP'
namespace App;

import Sharp.Net.RoutePath;

internal static class Paths
{
    internal static RoutePath<NoRoute> file => new RoutePath<NoRoute>("/openapi");
    internal static RoutePath<NoRoute> desks => new RoutePath<NoRoute>("/desk/openapi");
    internal static RoutePath<NoRoute> desk => new RoutePath<NoRoute>("/desk/ping");
    internal static RoutePath<NoRoute> staff => new RoutePath<NoRoute>("/staff/ping");
}

SHARP,
    'app/NoRoute.sharp' => <<<'SHARP'
namespace App;

internal struct NoRoute
{
    public NoRoute() {}
}

SHARP,
    'app/Web.sharp' => <<<'SHARP'
namespace App;

import Sharp.Net.HttpContext;
import Sharp.Net.HttpResponse;
import Sharp.Net.Routes;

public class Web
{
    public void main(HttpContext context)
    {
        new Routes(context)
            .group("/desk", this.open, (Routes desk) => desk
                .openapi(Paths.file)
                .openapi(Paths.desks)
                .get(Paths.desk, this.ping))
            .group("/staff", this.open, (Routes staff) => staff
                .openapi(Paths.desks)
                .get(Paths.staff, this.ping));
    }

    private async HttpResponse open(HttpContext context, Function<Async<HttpResponse>(HttpContext)> next) =>
        await next(context);

    private string ping(NoRoute route) => "pong";
}

SHARP,
    'app/Console/Probe.sharp' => <<<'SHARP'
namespace App.Console;

import App.Web;
import Sharp.IO.Console;
import Sharp.InvalidOperationException;
import Sharp.System.ExitCode;
import Sharp.Testing.TestServer;

public class Probe
{
    public Probe(private Console console) {}

    public ExitCode main()
    {
        for (const url of ["/desk/ping", "/staff/ping"]) {
            try {
                this.console.writeLine(`${url}: ${new TestServer<Web>().get(url).status}`);
            } catch (InvalidOperationException refused) {
                this.console.writeLine(`${url}: ${refused.message}`);
            }
        }

        return ExitCode.success;
    }
}

SHARP,
]);

run_program($root, 'app/Console/Probe.sharp');

remove_project($root);
?>
--EXPECT--
php app/Console/Probe.sharp
  /desk/ping: `.openapi` in the group `/desk` writes `/openapi`, which no request reaches there: write the same line above the group too
  /staff/ping: `.openapi` in the group `/staff` writes `/desk/openapi`, which no request reaches there: write the same line above the group too
exit 0
