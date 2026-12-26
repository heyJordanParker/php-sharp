--TEST--
A route's handler and a group's filter are refused when they capture a local of the method that maps them, are a value a method returns, or are a parameter of a library method that maps them, each naming what to write; a method reference and a lambda that captures nothing compile
--FILE--
<?php
require __DIR__ . '/project.inc';

$web = static fn (string $main): string => <<<SHARP
namespace App;

import Sharp.Async;
import Sharp.Net.HttpContext;
import Sharp.Net.HttpResponse;
import Sharp.Net.Routes;

public class Web
{
    public void main(HttpContext context)
    {
{$main}
    }

    public HttpResponse show(AdminRoute route) => HttpResponse.text("admin");

    public async HttpResponse signedIn(HttpContext context, Function<Async<HttpResponse>(HttpContext)> next) =>
        await next(context);

    public Function<HttpResponse(OrderRoute)> pick() =>
        (OrderRoute route) => HttpResponse.text("picked");

    public Function<Async<HttpResponse>(HttpContext, Function<Async<HttpResponse>(HttpContext)>)> pickFilter() =>
        (HttpContext c, Function<Async<HttpResponse>(HttpContext)> next) => next(c);

    public HttpResponse old(HttpContext context, OrderRoute route) => HttpResponse.text("old");
}

SHARP;
$crud = <<<'SHARP'
namespace App;

import Sharp.Net.HttpResponse;
import Sharp.Net.Routes;

public class Crud
{
    public Routes map(Routes routes, Function<HttpResponse(OrderRoute)> handler) =>
        routes.get(Paths.order, handler);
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
$cases = [
    'route-captures-a-local' => <<<'SHARP'
        const region = "eu";
        new Routes(context).get(Paths.order, (OrderRoute route) => HttpResponse.text(region));
SHARP,
    'route-handler-a-method-returns' => <<<'SHARP'
        new Routes(context).get(Paths.order, this.pick());
SHARP,
    'route-handler-a-parameter' => '        new Crud().map(new Routes(context), (OrderRoute route) => HttpResponse.text("crud"));',
    'filter-captures-a-local' => <<<'SHARP'
        const role = "admin";
        new Routes(context).group("/admin", (HttpContext c, Function<Async<HttpResponse>(HttpContext)> next) => role.length() > 0 ? next(c) : HttpResponse.statusCode(403), (Routes admin) => admin.get(Paths.admin, this.show));
SHARP,
    'filter-a-method-returns' => <<<'SHARP'
        new Routes(context).group("/admin", this.pickFilter(), (Routes admin) => admin.get(Paths.admin, this.show));
SHARP,
    'route-handler-takes-the-context' => <<<'SHARP'
        new Routes(context).get(Paths.order, this.old);
SHARP,
    'written-at-the-route' => <<<'SHARP'
        new Routes(context)
            .group("/admin", this.signedIn, (Routes admin) => admin.get(Paths.admin, this.show))
            .get(Paths.order, (OrderRoute route) => HttpResponse.text(`order ${route.id}`));
SHARP,
];
foreach ($cases as $name => $main) {
    echo "$name\n";
    try {
        compile_project($name, install_library('vendor') + [
            'app/Web.sharp' => $web($main),
            'app/Paths.sharp' => $paths,
            'app/OrderRoute.sharp' => "namespace App;\n\npublic struct OrderRoute\n{\n    public OrderRoute(\n        public int id { get; },\n    ) {}\n}\n",
            'app/AdminRoute.sharp' => "namespace App;\n\npublic struct AdminRoute\n{\n    public AdminRoute() {}\n}\n",
        ] + ($name === 'route-handler-a-parameter' ? ['app/Crud.sharp' => $crud] : []));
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
route-captures-a-local
error - invalid-argument: The handler of `Paths.order` captures `main`'s local `region`, which is gone once `main` returns. Read it in the handler from a service.
route-handler-a-method-returns
error - invalid-argument: The handler of `Paths.order` is the value `this.pick()` returns, which the compiler can't call after `main`. Name the method, as `this.orders.show`.
route-handler-a-parameter
error - invalid-argument: `Crud.map` maps its parameter `handler`, which the compiler can't call after `main`. Map the route where the handler is written.
filter-captures-a-local
error - invalid-argument: The filter of the group `/admin` captures `main`'s local `role`, which is gone once `main` returns. Read it in the filter from `context`, or from a service.
filter-a-method-returns
error - invalid-argument: The filter of `/admin` is the value `this.pickFilter()` returns, which the compiler can't call after `main`. Name the method, as `this.account.signedIn`.
route-handler-takes-the-context
error - invalid-argument: A route's handler takes only its route, and this one also takes `HttpContext`.
written-at-the-route
compiled
