<?php

// Writes into the folder $argv[1] a front controller, Routes.sharp, that maps $argv[2] routes, `/r0/{id}` to
// `/r<n - 1>/{id}`, each declared in Paths.sharp as the spec's `Paths` class declares a route, and each answering its
// own number, so benchmark/runtime.sh --built --routes counts a request to the last route of a table that size (#2723).
// Each route is a statement of its own, since a chain of 1,040 calls nests deeper than PHP# parses.

[, $folder, $count] = $argv;
$count = (int) $count;
$paths = '';
$routes = '';
for ($route = 0; $route < $count; $route++) {
    $paths .= "    public static RoutePath<IdRoute> r$route { get; } = new RoutePath<IdRoute>(\"/r$route/{id}\");\n\n";
    $routes .= "        routes.get(Paths.r$route, (HttpContext c, IdRoute route) => HttpResponse.text(\"$route\"));\n";
}
file_put_contents("$folder/IdRoute.sharp", <<<SHARP
namespace Bench;

public struct IdRoute
{
    public IdRoute(public int id { get; }) {}
}

SHARP);
file_put_contents("$folder/Paths.sharp", "namespace Bench;\n\nimport Sharp.Net.RoutePath;\n\npublic static class Paths\n{\n"
    . rtrim($paths) . "\n}\n");
file_put_contents("$folder/Routes.sharp", <<<SHARP
namespace Bench;

import Sharp.Net.HttpContext;
import Sharp.Net.HttpResponse;
import Sharp.Net.Routes as RouteTable;

// A front controller that maps $count routes, the last of which a request to `/r{$route}/7` reaches.
public class Routes
{
    public void main(HttpContext context)
    {
        const routes = new RouteTable(context);
$routes
    }
}

SHARP);
