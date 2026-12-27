--TEST--
Beside .openapi, a route in a loop or an if, a bare HttpResponse and a line below a route or a group are compile errors, and a group with no such line takes both
--FILE--
<?php
require __DIR__ . '/project.inc';

try {
    compile_project('openapi-refused', install_library('vendor') + [
        'app/Web.sharp' => <<<'SHARP'
namespace App;

import Sharp.Net.HttpContext;
import Sharp.Net.HttpResponse;
import Sharp.Net.RoutePath;
import Sharp.Net.Routes;

public class Web
{
    public void main(HttpContext context)
    {
        const debug = context.request.host.startsWith("debug");
        new Routes(context)
            .group("/open", this.pass, (Routes open) => {
                open.openapi(new RoutePath<NoRoute>("/openapi.json"));
                if (debug) {
                    open.get(new RoutePath<NoRoute>("/open/debug"), this.ping);
                }
                for (const name of ["a", "b"]) {
                    open.get(new RoutePath<NoRoute>("/open/each"), this.ping);
                }
                open.get(new RoutePath<NoRoute>("/open/moved"), this.moved);
                open.get(new RoutePath<NoRoute>("/open/later"), this.later);
                open.get(new RoutePath<NoRoute>("/open/inline"), (NoRoute route) => HttpResponse.text("inline"));
            })
            .group("/closed", this.pass, (Routes closed) => {
                if (debug) {
                    closed.get(new RoutePath<NoRoute>("/closed/moved"), this.moved);
                }
            })
            .openapi(new RoutePath<NoRoute>("/late"))
            .group("/after", this.pass, (Routes after) => after
                .get(new RoutePath<NoRoute>("/after/ping"), this.ping)
                .openapi(new RoutePath<NoRoute>("/after/openapi")));
    }

    private async HttpResponse pass(HttpContext context, Function<Async<HttpResponse>(HttpContext)> next) =>
        await next(context);

    private string ping(NoRoute route) => "pong";

    private HttpResponse moved(NoRoute route) => HttpResponse.redirect("/open/ping");

    private async HttpResponse later(NoRoute route) => HttpResponse.text("later");
}

SHARP,
        'app/NoRoute.sharp' => "namespace App;\n\npublic struct NoRoute\n{\n    public NoRoute() {}\n}\n",
    ]);
    echo "compiled\n";
} catch (RuntimeException $e) {
    foreach (preg_grep('/error - /', explode("\n", $e->getMessage())) as $line) {
        echo preg_replace('~^\S+?:\d+:\d+:~', '', $line), "\n";
    }
}
remove_project(sys_get_temp_dir() . "/sharp-test-openapi-refused-" . getmypid());
?>
--EXPECT--
error - invalid-argument: `Web.main` maps `/open/debug` in an `if` beside `.openapi`, and its address isn't known when the build runs. Write it outside the `if`, or in a group with no `.openapi`.
error - invalid-argument: `Web.main` maps `/open/each` in a loop beside `.openapi`, and its address isn't known when the build runs. Write it outside the loop, or in a group with no `.openapi`.
error - invalid-argument: The handler of `/open/moved` gives a bare `HttpResponse`, which `.openapi` can't describe. Give `Created<T>` or `FileContent`, or move a redirect to a group of its own.
error - invalid-argument: The handler of `/open/later` gives a bare `HttpResponse`, which `.openapi` can't describe. Give `Created<T>` or `FileContent`, or move a redirect to a group of its own.
error - invalid-argument: The handler of `/open/inline` gives a bare `HttpResponse`, which `.openapi` can't describe. Give `Created<T>` or `FileContent`, or move a redirect to a group of its own.
error - invalid-argument: `Web.main` writes `.openapi` below a route or a group. Write it first.
error - invalid-argument: `Web.main` writes `.openapi` below a route or a group. Write it first.
