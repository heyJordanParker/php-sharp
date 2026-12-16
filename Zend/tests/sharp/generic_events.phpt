--TEST--
emit new Saved<Order> runs the listeners on Saved<Order> and on the interface Saved implements, never those on Saved<Invoice>, and so do Events.on, plain PHP's emit and a PSR-14 dispatcher
--FILE--
<?php
require __DIR__ . '/vendor/autoload.php';
use GenericEvents\Hears;
use GenericEvents\Invoice;
use GenericEvents\Order;

// Prints what the listeners heard by the time the raise returned.
function heard(string $case, Closure $raise): void
{
    Hears::$log = [];
    $raise();
    echo $case, ': ', implode(', ', Hears::$log) ?: 'nothing', "\n";
}

// Each emit runs twice, so the JIT runs compile the listeners before the second run.
for ($run = 0; $run < 2; $run++) {
    heard('emit new Saved<Order>', fn () => Sharp\Internal\drive((new Order(7))->save()));
    heard('emit new Saved<Invoice>', fn () => Sharp\Internal\drive((new Invoice(8))->save()));
    $listening = Hears::watchOrders();
    heard('Events.on<Saved<Order>> and a Saved<Order>', fn () => Sharp\Internal\drive((new Order(9))->save()));
    heard('Events.on<Saved<Order>> and a Saved<Invoice>', fn () => Sharp\Internal\drive((new Invoice(10))->save()));
    $listening = null;
    heard('plain PHP emits a Saved<Invoice>', fn () => Sharp\Internal\drive(Sharp\Internal\emit(Hears::invoiceSaved(11), 'Sharp\Dispatcher')));
    $listeners = (new Sharp\Psr\ListenerProvider())->getListenersForEvent(Hears::invoiceSaved(12));
    heard('a PSR-14 dispatcher runs the listeners of a Saved<Invoice>', function () use ($listeners): void {
        foreach ($listeners as $listener) {
            $listener(Hears::invoiceSaved(12));
        }
    });
}
?>
--EXPECT--
emit new Saved<Order>: order 7, entity
emit new Saved<Invoice>: invoice 8, entity
Events.on<Saved<Order>> and a Saved<Order>: order 9, entity, scoped 9
Events.on<Saved<Order>> and a Saved<Invoice>: invoice 10, entity
plain PHP emits a Saved<Invoice>: invoice 11, entity
a PSR-14 dispatcher runs the listeners of a Saved<Invoice>: invoice 12, entity
emit new Saved<Order>: order 7, entity
emit new Saved<Invoice>: invoice 8, entity
Events.on<Saved<Order>> and a Saved<Order>: order 9, entity, scoped 9
Events.on<Saved<Order>> and a Saved<Invoice>: invoice 10, entity
plain PHP emits a Saved<Invoice>: invoice 11, entity
a PSR-14 dispatcher runs the listeners of a Saved<Invoice>: invoice 12, entity
