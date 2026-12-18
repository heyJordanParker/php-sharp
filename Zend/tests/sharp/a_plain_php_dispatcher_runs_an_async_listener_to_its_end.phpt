--TEST--
A plain PHP library's dispatcher that calls each listener Sharp\Psr\ListenerProvider gives, as a PSR-14 one does, for an event whose async on method awaits a faked Http.get runs the listener to its end before its next line, for a PHP# event and for an extern event
--FILE--
<?php
require __DIR__ . '/program.inc';

$root = program_project('plain-dispatcher-async-listener', 'vendor', [
    'app/Paid.sharp' => <<<'SHARP'
namespace App;

internal event Paid(int orderId);

SHARP,
    'app/Saved.php' => <<<'PHP'
<?php
namespace App;

final class Saved {}

PHP,
    'app/Notices.sharp' => <<<'SHARP'
namespace App;

import Sharp.Net.HttpResponse;
import Sharp.Testing.FakeHttp;

extern event Saved uses none;

internal class Notices
{
    internal static List<string> heard { get; set; } = [];

    internal async void paid(Paid paid) on Paid
    {
        const response = await new FakeHttp([new HttpResponse(200, [:], "ok".toBytes())]).get("/paid");
        Notices.heard.add(`paid ${paid.orderId} ${response.body.toText()}`);
    }

    internal async void saved(Saved saved) on Saved
    {
        const response = await new FakeHttp([new HttpResponse(200, [:], "ok".toBytes())]).get("/saved");
        Notices.heard.add(`saved ${response.body.toText()}`);
    }
}

SHARP,
    'app/dispatch.php' => <<<'PHP'
<?php
namespace {
    require __DIR__ . '/../vendor/autoload.php';
    require __DIR__ . '/Saved.php';
}

namespace App {
    // A plain PHP dispatcher, as a PSR-14 one calls each listener Sharp\Psr\ListenerProvider gives.
    final class Dispatcher
    {
        public function dispatch(object $event): object
        {
            foreach (\Sharp\Internal\listenersFor($event) as $listener) {
                $listener($event);
                echo 'next line: ', implode(', ', \App\Notices::$heard), "\n";
            }

            return $event;
        }
    }

    function dispatchBoth(): void
    {
        $dispatcher = new Dispatcher();
        $dispatcher->dispatch(new Paid(7));
        $dispatcher->dispatch(new Saved());
    }

    dispatchBoth();
}

PHP,
]);

run_program($root, 'app/dispatch.php');

remove_project($root);
?>
--EXPECT--
php app/dispatch.php
  next line: paid 7 ok
  next line: paid 7 ok, saved ok
exit 0
