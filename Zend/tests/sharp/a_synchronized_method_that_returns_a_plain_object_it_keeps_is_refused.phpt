--TEST--
mago compile refuses a synchronized method that returns a plain object it keeps in a field
--FILE--
<?php
require __DIR__ . '/async.inc';

$source = <<<'SHARP'
namespace App;

class Page {}
SHARP;

$more = [
    'app/Inbox.sharp' => <<<'SHARP'
namespace App;

public synchronized final class Inbox
{
    private Message draft = new Message("");

    public Message latest() => this.draft;
}
SHARP,
    'app/Message.sharp' => <<<'SHARP'
namespace App;

public final class Message
{
    public Message(public string text { get; set; }) {}
}
SHARP,
];

$root = async_project('a-synchronized-method-that-returns-a-pla', $source, $more);
echo implode("\n", async_errors($root)), "\n";
remove_project($root);
?>
--EXPECT--
`Inbox.latest` returns `this.draft`, a plain Message it keeps in a field, so callers could change it outside their turn. Return a struct or a copy, or make Message synchronized.
