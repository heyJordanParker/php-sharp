--TEST--
A .sharphtml view is a PHP# class, and a route answers with it: the response is text/html, the markup the file wrote prints as written, and every value it prints is escaped
--FILE--
<?php
require __DIR__ . '/program.inc';

$root = program_project('views', 'vendor', [
    'app/Views/Order.sharp' => <<<'SHARP'
namespace App.Views;

public final class Order
{
    public Order(
        internal string number { get; },
        internal string customer { get; },
    ) {}
}

SHARP,
    'app/Views/OrderRow.sharphtml' => <<<'SHARP'
<tr><td>@this.order.number</td><td>@this.order.customer</td></tr>

@code {
    [Parameter] public Order order { get; init; }
}
SHARP,
    'app/Views/Page.sharphtml' => <<<'SHARP'
<!doctype html>
<html><head><title>@this.title</title></head>
<body>@this.content</body></html>

@code {
    [Parameter] public string title { get; init; }
    [Parameter] public Html content { get; init; }
}
SHARP,
    'app/Views/OrderList.sharphtml' => <<<'SHARP'
<Page title="Orders">
  @if (this.orders.isEmpty()) {
    <p>No orders yet.</p>
  } else {
    <table>
    @for (const order of this.orders) {
      <OrderRow order=@order />
    }
    </table>
  }
  <a href="/orders/export">Export</a>
</Page>

@code {
    [Parameter] public List<Order> orders { get; init; }
}
SHARP,
    'app/Pages/OrdersRoute.sharp' => <<<'SHARP'
namespace App.Pages;

public struct OrdersRoute
{
    public OrdersRoute() {}
}

SHARP,
    'app/Web.sharp' => <<<'SHARP'
namespace App;

import App.Pages.OrdersRoute;

import App.Views.Order;
import App.Views.OrderList;
import Sharp.Net.HttpContext;
import Sharp.Net.HttpResponse;
import Sharp.Net.RoutePath;
import Sharp.Net.Routes;

public class Web
{
    public void main(HttpContext context)
    {
        new Routes(context).get(
            new RoutePath<OrdersRoute>("/orders"),
            (HttpContext c, OrdersRoute route) => HttpResponse.html(new OrderList(orders: [
                new Order("A-1", "Ada"),
                new Order("A-2", "<b>Bob</b>"),
            ])),
        );
    }
}

SHARP,
    'app/Console/Probe.sharp' => <<<'SHARP'
namespace App.Console;

import App.Web;
import Sharp.CommandLine.Console;
import Sharp.Testing.TestServer;

public class Probe
{
    public Probe(private Console console) {}

    public void main()
    {
        const server = new TestServer<Web>();
        const response = server.get("/orders");
        this.console.writeLine(`${response.status} ${Probe.header(response.headers, "content-type")}`);
        const page = response.body.toText();
        this.console.writeLine(`${page.contains("<td>Ada</td>")} ${page.contains("<td>&lt;b&gt;Bob&lt;/b&gt;</td>")} ${page.contains("<b>")} ${page.contains("<a href=\"/orders/export\">Export</a>")}`);
    }

    private static string header(Map<string, List<string>> headers, string wanted)
    {
        for (const [name, values] of headers) {
            if (name == wanted) {
                return values[0];
            }
        }

        return "";
    }
}

SHARP,
]);

run_program($root, 'app/Console/Probe.sharp');

remove_project($root);
?>
--EXPECT--
php app/Console/Probe.sharp
  200 text/html; charset=utf-8
  true true false true
exit 0
