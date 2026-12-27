--TEST--
.openapi(path) answers with an OpenAPI 3.2 file of the routes beside it and beside each other line with the same path, and of no group without one
--FILE--
<?php
require __DIR__ . '/program.inc';

$root = program_project('openapi', 'vendor', [
    'app/Module.sharp' => <<<'SHARP'
namespace App;

module
{
    transient Desk = Desk;
}

SHARP,
    'app/Paths.sharp' => <<<'SHARP'
namespace App;

import Sharp.Net.RoutePath;

internal static class Paths
{
    internal static RoutePath<NoRoute> openapi => new RoutePath<NoRoute>("/openapi.json");
    internal static RoutePath<NoRoute> own => new RoutePath<NoRoute>("/own.json");
    internal static RoutePath<NoRoute> ping => new RoutePath<NoRoute>("/ping");
    internal static RoutePath<OrderSearch> search => new RoutePath<OrderSearch>("/desk/orders");
    internal static RoutePath<OrderRoute> found => new RoutePath<OrderRoute>("/desk/orders/{id}");
    internal static RoutePath<Order> added => new RoutePath<Order>("/desk/orders");
    internal static RoutePath<OrderRoute> paid => new RoutePath<OrderRoute>("/desk/orders/{id}/pay");
    internal static RoutePath<NoRoute> refunds => new RoutePath<NoRoute>("/staff/refunds");
    internal static RoutePath<NoRoute> mine => new RoutePath<NoRoute>("/own/ping");
}

SHARP,
    'app/NoRoute.sharp' => <<<'SHARP'
namespace App;

internal struct NoRoute
{
    public NoRoute() {}
}

SHARP,
    'app/OrderRoute.sharp' => <<<'SHARP'
namespace App;

internal struct OrderRoute
{
    public OrderRoute(
        internal int id { get; },
    ) {}
}

SHARP,
    'app/OrderSearch.sharp' => <<<'SHARP'
namespace App;

internal struct OrderSearch
{
    public OrderSearch(
        internal string? text { get; } = null,
    ) {}
}

SHARP,
    'app/Order.sharp' => <<<'SHARP'
namespace App;

internal struct Order
{
    public Order(
        internal int id { get; },
        internal string customer { get; },
    ) {}
}

SHARP,
    'app/OrderMissing.sharp' => <<<'SHARP'
namespace App;

import Sharp.Net.StatusError;

internal struct OrderMissing : StatusError
{
    public string message => "This order isn't on your desk.";
    public int status => 404;
}

SHARP,
    'app/Desk.sharp' => <<<'SHARP'
namespace App;

import Sharp.Net.Created;

internal class Desk
{
    internal async List<Order> search(OrderSearch search) => [new Order(7, search.text ?? "Ada")];

    internal async Result<Order, OrderMissing> find(OrderRoute route) => Result.Ok(new Order(route.id, "Ada"));

    internal void pay(OrderRoute route) {}

    internal async Created<Order> add(Order order) => new Created(order, `/desk/orders/${order.id}`);

    internal string ping(NoRoute route) => "pong";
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
            .openapi(Paths.openapi)
            .get(Paths.ping, this.desk.ping)
            .group("/desk", this.open, (Routes desk) => desk
                .openapi(Paths.openapi)
                .get(Paths.search, this.desk.search)
                .get(Paths.found, this.desk.find)
                .post(Paths.added, this.desk.add)
                .post(Paths.paid, this.desk.pay))
            .group("/staff", this.open, (Routes staff) => staff.get(Paths.refunds, this.desk.ping))
            .group("/own", this.open, (Routes own) => own
                .openapi(Paths.own)
                .get(Paths.mine, this.desk.ping));
    }

    private async HttpResponse open(HttpContext context, Function<Async<HttpResponse>(HttpContext)> next) =>
        await next(context);
}

SHARP,
    'app/Console/Probe.sharp' => <<<'SHARP'
namespace App.Console;

import App.Web;
import Sharp.IO.Console;
import Sharp.System.ExitCode;
import Sharp.Testing.TestServer;

public class Probe
{
    public Probe(private Console console) {}

    public ExitCode main()
    {
        for (const url of ["/openapi.json", "/own.json", "/ping", "/desk/orders?text=Mia"]) {
            const served = new TestServer<Web>().get(url);
            this.console.writeLine(`${url}: ${served.status} ${served.body.toText()}`);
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
