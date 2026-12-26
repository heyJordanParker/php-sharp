--TEST--
A route handler that takes HttpContext beside its route, as PHP# wrote it before, is a compile error that names the handler and what to write
--FILE--
<?php
require __DIR__ . '/project.inc';

try {
    compile_project('context-handler', install_library('vendor') + [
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
        new Routes(context)
            .get(new RoutePath<OrderRoute>("/orders/{id}"), this.show)
            .post(new RoutePath<OrderRoute>("/orders/{id}"), this.pay)
            .put(new RoutePath<OrderRoute>("/orders/{id}"), (HttpContext c, OrderRoute route) => HttpResponse.text("put"));
    }

    public HttpResponse show(HttpContext context, OrderRoute route) => HttpResponse.text("order");

    public async HttpResponse pay(HttpContext context, OrderRoute route) => HttpResponse.text("paid");
}

SHARP,
        'app/OrderRoute.sharp' => "namespace App;\n\npublic struct OrderRoute\n{\n    public OrderRoute(\n        public int id { get; },\n    ) {}\n}\n",
    ]);
    echo "compiled\n";
} catch (RuntimeException $e) {
    foreach (preg_grep('/error - /', explode("\n", $e->getMessage())) as $line) {
        echo preg_replace('~^\S+?:\d+:\d+:~', '', $line), "\n";
    }
}
remove_project(sys_get_temp_dir() . "/sharp-test-context-handler-" . getmypid());
?>
--EXPECT--
error - invalid-argument: A route's handler takes its route alone, and `this.show` takes an `HttpContext` too. Write `show(OrderRoute route)`, and take `HttpContext` in its class's constructor.
error - invalid-argument: A route's handler takes its route alone, and `this.pay` takes an `HttpContext` too. Write `pay(OrderRoute route)`, and take `HttpContext` in its class's constructor.
error - invalid-argument: A route's handler takes its route alone, and this one takes an `HttpContext` too. Write it `(OrderRoute route) => …`, and take `HttpContext` in the class's constructor.
