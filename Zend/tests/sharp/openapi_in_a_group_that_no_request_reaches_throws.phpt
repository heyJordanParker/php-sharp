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
    'app/Console/Desk.sharp' => <<<'SHARP'
namespace App.Console;

import App.Web;
import Sharp.IO.Console;
import Sharp.System.ExitCode;
import Sharp.Testing.TestServer;

public class Desk
{
    public Desk(private Console console) {}

    public ExitCode main()
    {
        this.console.writeLine(`${new TestServer<Web>().get("/desk/ping").status}`);

        return ExitCode.success;
    }
}

SHARP,
    'app/Console/Staff.sharp' => <<<'SHARP'
namespace App.Console;

import App.Web;
import Sharp.IO.Console;
import Sharp.System.ExitCode;
import Sharp.Testing.TestServer;

public class Staff
{
    public Staff(private Console console) {}

    public ExitCode main()
    {
        this.console.writeLine(`${new TestServer<Web>().get("/staff/ping").status}`);

        return ExitCode.success;
    }
}

SHARP,
]);

run_program($root, 'app/Console/Desk.sharp');
run_program($root, 'app/Console/Staff.sharp');

remove_project($root);
?>
--EXPECT--
php app/Console/Desk.sharp
  error: InvalidOperationException: `.openapi` in the group `/desk` writes `/openapi`, which no request reaches there: write the same line above the group too
    at app/Web.sharp:13
exit 101
php app/Console/Staff.sharp
  error: InvalidOperationException: `.openapi` in the group `/staff` writes `/desk/openapi`, which no request reaches there: write the same line above the group too
    at app/Web.sharp:17
exit 101
