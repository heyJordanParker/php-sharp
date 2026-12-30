<?php
// The floor of #2723's count: benchmark/runtime/routes.php's app of $argv[2] routes, but each route before the last is
// a call to Floor.get, which has Routes.get's signature and returns at once, so the count is what the calls themselves
// cost. The last route maps on Routes, so the request answers as routes.php's does.
require '/src/benchmark/runtime/routes.php';
[, $folder, $count] = $argv;
$last = $count - 1;
$web = file_get_contents("$folder/Web.sharp");
$web = preg_replace('/^        routes\.get\(Paths\.r(\d+),/m', '        floor.get(Paths.r$1,', $web);
$web = str_replace("        floor.get(Paths.r$last,", "        routes.get(Paths.r$last,", $web);
$web = str_replace("        const routes = new RouteTable(context);\n", "        const routes = new RouteTable(context);\n        const floor = new Floor(context);\n", $web);
file_put_contents("$folder/Web.sharp", $web);
file_put_contents("$folder/Floor.sharp", <<<'SHARP'
namespace App;

import Sharp.Async;
import Sharp.Net.HttpContext;
import Sharp.Net.HttpResponse;
import Sharp.Net.RoutePath;

// Routes.get's signature, returning at once.
internal final class Floor
{
    public Floor(private HttpContext context) { }

    public Floor get<TRoute : Object>(
        RoutePath<TRoute> path,
        Function<HttpResponse|Async<HttpResponse>(HttpContext, TRoute)> handler,
        Map<string, Any?> defaults = [:],
    ) => this;
}

SHARP);
