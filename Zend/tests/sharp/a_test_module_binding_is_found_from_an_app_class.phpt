--TEST--
A test module's binding of a service no app module binds is found from an app class that takes it, by the compiler and by the container, whatever namespace the test module's header names
--FILE--
<?php
require __DIR__ . '/Container.inc';

$root = container_project('test-module-adds-a-binding', [
    'app/Orders/Receipts.sharp' => "namespace App.Orders;\n\npublic interface Receipts\n{\n    string number();\n}\n",
    'app/Orders/Archive.sharp' => <<<'SHARP'
namespace App.Orders;

public class Archive
{
    public Archive(private Receipts receipts) { }

    public string label() => `receipt ${this.receipts.number()}`;
}
SHARP,
    'tests/Feature/Orders/FakeReceipts.sharp' => <<<'SHARP'
namespace Tests.Feature.Orders;

import App.Orders.Receipts;

public class FakeReceipts : Receipts
{
    public string number() => "7";
}
SHARP,
    'tests/Feature/Orders/ArchiveTest.sharp' => <<<'SHARP'
namespace Tests.Feature.Orders;

import App.Orders.Archive;
import App.Orders.Receipts;
import Sharp.Testing.Expect;
import Sharp.Testing.Test;

module : Tests.Feature.Orders
{
    singleton Receipts = FakeReceipts;
    transient Archive = Archive;
}

public class ArchiveTest
{
    [Test]
    public void checks() { Expect.that(this.one() == 1); }

    private int one() => 1;

    public ArchiveTest(private Archive archive) { }

    public string labelled() => this.archive.label();
}
SHARP,
]);
require "$root/tests/Feature/Orders/FakeReceipts.sharp";
require "$root/tests/Feature/Orders/ArchiveTest.sharp";

$test = new Tests\Feature\Orders\ArchiveTest('labelled');
$test->__sharpStartTest();
echo $test->labelled(), "\n";
$test->__sharpEndTest();
?>
--EXPECT--
receipt 7
