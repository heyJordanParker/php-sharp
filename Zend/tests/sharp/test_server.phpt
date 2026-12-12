--TEST--
TestServer sends a request through a web front controller's own routes in the test's process, with no server, and gives the HttpResponse the app answered: its status, headers and body
--FILE--
<?php
require __DIR__ . '/program.inc';

$root = program_project('test-server', 'vendor', [
    'app/Web/HealthRoute.sharp' => <<<'SHARP'
namespace App.Web;

public struct HealthRoute
{
    public HealthRoute() {}
}

SHARP,
    'app/Web/Routes/OrderRoute.sharp' => <<<'SHARP'
namespace App.Web.Routes;

public struct OrderRoute
{
    public OrderRoute(
        public int id { get; },
    ) {}
}

SHARP,
    'app/Web/Front.sharp' => <<<'SHARP'
namespace App.Web;

import App.Web.Routes.OrderRoute;
import Sharp.Net.HttpContext;
import Sharp.Net.HttpResponse;
import Sharp.Net.RoutePath;
import Sharp.Net.Routes;

public class Front
{
    public void main(HttpContext context)
    {
        new Routes(context)
            .get(new RoutePath<HealthRoute>("/health"), (HttpContext c, HealthRoute route) => HttpResponse.text("ok"))
            .get(new RoutePath<OrderRoute>("/orders/{id}"), (HttpContext c, OrderRoute route) => HttpResponse.text(`order ${route.id}`));
    }
}

SHARP,
    'app/Console/Probe.sharp' => <<<'SHARP'
namespace App.Console;

import App.Web.Front;
import Sharp.IO.Console;
import Sharp.Testing.TestServer;

public class Probe
{
    public Probe(private Console console) {}

    public void main()
    {
        const server = new TestServer<Front>();
        const health = server.get("/health");
        this.console.writeLine(`${health.status} ${health.body.toText()}`);
        const order = server.get("/orders/x");
        this.console.writeLine(`${order.status} ${Probe.header(order.headers, "content-type")}`);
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
  200 ok
  400 application/problem+json
exit 0
