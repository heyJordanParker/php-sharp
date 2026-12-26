--TEST--
A route handler takes the route's struct alone and gives a value: JSON, 204 for nothing, 201 with its Location for Created, a file for FileContent, problem details with the error's status for a Result.Err, and an HttpResponse as it is
--FILE--
<?php
require __DIR__ . '/program.inc';

$root = program_project('plain-handler', 'vendor', [
    'app/Paths.sharp' => <<<'SHARP'
namespace App;

import Sharp.Net.RoutePath;

internal static class Paths
{
    internal static RoutePath<OrderRoute> found => new RoutePath<OrderRoute>("/orders/{id}");
    internal static RoutePath<OrderRoute> paid => new RoutePath<OrderRoute>("/orders/{id}/pay");
    internal static RoutePath<OrderRoute> added => new RoutePath<OrderRoute>("/added/{id}");
    internal static RoutePath<OrderRoute> invoice => new RoutePath<OrderRoute>("/orders/{id}/invoice");
    internal static RoutePath<OrderRoute> moved => new RoutePath<OrderRoute>("/moved/{id}");
    internal static RoutePath<OrderRoute> listed => new RoutePath<OrderRoute>("/listed/{id}");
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
    'app/Order.sharp' => <<<'SHARP'
namespace App;

public struct Order
{
    public Order(
        public int id { get; },
        public string customer { get; },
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
import Sharp.Net.FileContent;
import Sharp.Net.HttpResponse;

public class Desk
{
    internal async Result<Order, OrderMissing> find(OrderRoute route) =>
        route.id == 7 ? Result.Ok(new Order(7, "Ada")) : Result.Err(new OrderMissing());

    internal void pay(OrderRoute route) {}

    internal async Created<Order> add(OrderRoute route) => new Created(new Order(route.id, "Mia"), `/orders/${route.id}`);

    internal FileContent invoice(OrderRoute route) =>
        new FileContent("paid".toBytes(), "text/plain", `invoice-${route.id}.txt`);

    internal HttpResponse moved(OrderRoute route) => HttpResponse.redirect(`/orders/${route.id}`);

    internal async List<Order> listed(OrderRoute route) => [new Order(route.id, "Ada")];
}

SHARP,
    'app/Web.sharp' => <<<'SHARP'
namespace App;

import Sharp.Net.HttpContext;
import Sharp.Net.Routes;

public class Web
{
    public Web(private Desk desk) {}

    public void main(HttpContext context)
    {
        new Routes(context)
            .get(Paths.found, this.desk.find)
            .get(Paths.paid, this.desk.pay)
            .get(Paths.added, this.desk.add)
            .get(Paths.invoice, this.desk.invoice)
            .get(Paths.moved, this.desk.moved)
            .get(Paths.listed, this.desk.listed);
    }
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
        for (const url of ["/orders/7", "/orders/9", "/orders/7/pay", "/added/8", "/orders/7/invoice", "/moved/7", "/listed/3"]) {
            const served = new TestServer<Web>().get(url);
            const type = served.headers["content-type"]?.first() ?? "";
            const extra = served.headers["location"]?.first() ?? served.headers["content-disposition"]?.first() ?? "";
            this.console.writeLine(`${url}: ${served.status} ${type} ${extra} ${served.body.toText()}`);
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
