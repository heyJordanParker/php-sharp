--TEST--
A method that maps routes runs nothing with an effect after its first Routes call, and maps them outside a try, a using and a lambda another call takes, since the matched route's handler runs once main returns
--FILE--
<?php
require __DIR__ . '/project.inc';

// The clock is a member only in a `main` that reads it, since a member nothing reads is an error.
$member = static fn (string $main): string => str_contains($main, 'this.clock') ? 'private ' : '';
$web = static fn (string $main): string => <<<SHARP
namespace App;


import Sharp.Net.HttpContext;
import Sharp.Net.HttpResponse;
import Sharp.Net.Routes;
import Sharp.Time.Clock;

public class Web
{
    public Web({$member($main)}Clock clock) {}

    public void main(HttpContext context)
    {
{$main}
    }

    public HttpResponse show(HttpContext context, OrderRoute route) => HttpResponse.text("order");

    public HttpResponse admin(HttpContext context, AdminRoute route) => HttpResponse.text("admin");

    public void timed(Function<Routes()> body)
    {
        body();
    }
}

SHARP;
$paths = <<<'SHARP'
namespace App;

import Sharp.Net.RoutePath;

public static class Paths
{
    public static RoutePath<OrderRoute> order { get; } = new RoutePath<OrderRoute>("/orders/{id}");

    public static RoutePath<AdminRoute> admin { get; } = new RoutePath<AdminRoute>("/admin/home");
}

SHARP;
$lease = <<<'SHARP'
namespace App;

import Sharp.Disposable;

public class Lease : Disposable
{
    public void dispose() {}
}

SHARP;
$cases = [
    'an-effect-after-the-routes' => <<<'SHARP'
        new Routes(context).get(Paths.order, this.show);
        this.clock.now();
SHARP,
    'an-effect-in-a-lambda-after-the-routes' => <<<'SHARP'
        new Routes(context).get(Paths.order, this.show);
        const stamps = [1, 2].map((int i) => this.clock.now());
SHARP,
    'a-pure-step-after-the-routes' => <<<'SHARP'
        const routes = new Routes(context).get(Paths.order, this.show);
        const beta = [1, 2].count() > 1;
        if (beta) {
            routes.get(Paths.admin, this.admin);
        }
SHARP,
    'routes-inside-a-try' => <<<'SHARP'
        try {
            new Routes(context).get(Paths.order, this.show);
        } catch (IOException failure) {
            return;
        }
SHARP,
    'routes-inside-a-using' => <<<'SHARP'
        using lease = new Lease();
        new Routes(context).get(Paths.order, this.show);
SHARP,
    'routes-inside-a-lambda-another-call-takes' => <<<'SHARP'
        this.timed(() => new Routes(context).get(Paths.order, this.show));
SHARP,
];
foreach ($cases as $name => $main) {
    echo "$name\n";
    try {
        compile_project($name, install_library('vendor') + [
            'app/Web.sharp' => $web($main),
            'app/Paths.sharp' => $paths,
            'app/Lease.sharp' => $lease,
            'app/OrderRoute.sharp' => "namespace App;\n\npublic struct OrderRoute\n{\n    public OrderRoute(\n        public int id { get; },\n    ) {}\n}\n",
            'app/AdminRoute.sharp' => "namespace App;\n\npublic struct AdminRoute\n{\n    public AdminRoute() {}\n}\n",
        ]);
        echo "compiled\n";
    } catch (RuntimeException $e) {
        foreach (preg_grep('/error - /', explode("\n", $e->getMessage())) as $line) {
            echo preg_replace('~^\S+?:\d+:\d+:~', '', $line), "\n";
        }
    }
    remove_project(sys_get_temp_dir() . "/sharp-test-$name-" . getmypid());
}
?>
--EXPECT--
an-effect-after-the-routes
error - invalid-effect: `Web.main` runs `this.clock.now(…)` after `new Routes(context).get(Paths.order, …)` on line 15. The matched route's handler runs once `main` returns: move it before the routes, or into a filter.
an-effect-in-a-lambda-after-the-routes
error - invalid-effect: `Web.main` runs `[1, 2].map(…)` after `new Routes(context).get(Paths.order, …)` on line 15. The matched route's handler runs once `main` returns: move it before the routes, or into a filter.
a-pure-step-after-the-routes
compiled
routes-inside-a-try
error - invalid-argument: `Web.main` maps its routes inside a `try`. The matched route's handler runs once `main` returns, outside it: catch in a filter around the routes, as `.group("", this.errors.handle, …)`.
routes-inside-a-using
error - invalid-argument: `Web.main` maps its routes inside a `using`. The matched route's handler runs once `main` returns, outside it: dispose in the handler's own scope, which ends with the request.
routes-inside-a-lambda-another-call-takes
error - invalid-argument: `Web.main` maps its routes inside a lambda passed to `this.timed`. The matched route's handler runs once `main` returns, outside it: wrap the work in a filter.
