--TEST--
A route's handler takes its route and gives a value: a value is JSON, nothing is 204, Created is 201, FileContent is a file, and an Err is problem details with its StatusError's status
--FILE--
<?php
require __DIR__ . '/program.inc';

$root = program_project('plain-handlers', 'vendor', [
    'app/Module.sharp' => <<<'SHARP'
namespace App;

module
{
    transient OrderDesk = OrderDesk;
}

SHARP,
    'app/Paths.sharp' => <<<'SHARP'
namespace App;

import Sharp.Net.RoutePath;

internal static class Paths
{
    internal static RoutePath<OrderRoute> found => new RoutePath<OrderRoute>("/orders/{id}");
    internal static RoutePath<OrderRoute> listed => new RoutePath<OrderRoute>("/list/{id}");
    internal static RoutePath<OrderRoute> paid => new RoutePath<OrderRoute>("/pay/{id}");
    internal static RoutePath<OrderRoute> added => new RoutePath<OrderRoute>("/add/{id}");
    internal static RoutePath<OrderRoute> invoice => new RoutePath<OrderRoute>("/invoice/{id}");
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
    'app/OrderRoute.sharp' => <<<'SHARP'
namespace App;

internal struct OrderRoute
{
    public OrderRoute(
        internal int id { get; },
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
    'app/OrderDesk.sharp' => <<<'SHARP'
namespace App;

import Sharp.Net.Created;
import Sharp.Net.FileContent;

internal class OrderDesk
{
    internal Result<Order, OrderMissing> find(OrderRoute route) =>
        route.id == 7 ? Result.Ok(new Order(7, "Ada")) : Result.Err(new OrderMissing());

    internal async List<Order> list(OrderRoute route) => [new Order(route.id, "Ada")];

    internal async void pay(OrderRoute route) {}

    internal Created<Order> add(OrderRoute route) => new Created(new Order(route.id, "Mia"), `/orders/${route.id}`);

    internal FileContent invoice(OrderRoute route) =>
        new FileContent("%PDF".toBytes(), "application/pdf", `invoice ${route.id}.pdf`);
}

SHARP,
    'app/Web.sharp' => <<<'SHARP'
namespace App;

import Sharp.Net.HttpContext;
import Sharp.Net.Routes;

public class Web
{
    public Web(private OrderDesk desk) {}

    public void main(HttpContext context)
    {
        new Routes(context)
            .get(Paths.found, this.desk.find)
            .get(Paths.listed, this.desk.list)
            .get(Paths.paid, this.desk.pay)
            .get(Paths.added, this.desk.add)
            .get(Paths.invoice, this.desk.invoice);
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
        for (const url of ["/orders/7", "/orders/9", "/list/3", "/pay/3", "/add/8", "/invoice/7"]) {
            const served = new TestServer<Web>().get(url);
            this.console.writeLine(`${url}: ${served.status} ${served.body.toText()}`);
            for (const [name, values] of served.headers) {
                this.console.writeLine(`  ${name}: ${values[0]}`);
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
  /orders/7: 200 {"id":7,"customer":"Ada"}
    content-type: application/json
  /orders/9: 404 {"title":"This order isn't on your desk.","status":404}
    content-type: application/problem+json
  /list/3: 200 [{"id":3,"customer":"Ada"}]
    content-type: application/json
  /pay/3: 204 
  /add/8: 201 {"id":8,"customer":"Mia"}
    content-type: application/json
    location: /orders/8
  /invoice/7: 200 %PDF
    content-type: application/pdf
    content-disposition: attachment; filename=invoice%207.pdf; filename*=UTF-8''invoice%207.pdf
exit 0
