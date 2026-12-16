--TEST--
mago compile refuses an Events.on listener whose body gives a plain value, and the fix writes `async` before it
--FILE--
<?php
require __DIR__ . '/async.inc';

$source = <<<'SHARP'
namespace App;

import Sharp.Listening;

public class Page
{
    public static List<int> seen { get; set; } = [];

    public Listening watch() => Events.on<Paid>(e => Page.seen.clear());
}
SHARP;

$root = async_project('an_events_on_listener_that_is_not_async_', $source, ['app/Paid.sharp' => "namespace App;\n\npublic event Paid(int orderId);\n"]);
echo implode("\n", async_errors($root)), "\n";
$fixed = async_fix($root);
echo str_contains($fixed, 'Events.on<Paid>(async e => Page.seen.clear())') ? "the fix writes it" : $fixed, "\n";
echo implode("\n", async_errors($root)), "--\n";
remove_project($root);
?>
--EXPECT--
`Events.on` takes a listener that gives `Async<void>`, and this one gives `void`. Write `async` before it.
the fix writes it
--
