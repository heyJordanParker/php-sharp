--TEST--
A test module's binding serves every class while its test runs, whatever namespace its header names: a listener of App.Orders takes the test module's FakeConsole for Console, and the test reads what the listener wrote from the same instance
--FILE--
<?php
require __DIR__ . '/Container.inc';

$root = container_project('test-module-serves-every-class', [
    'app/Orders/Placed.sharp' => "namespace App.Orders;\n\npublic event Placed(string path);\n",
    'app/Orders/Archive.sharp' => <<<'SHARP'
namespace App.Orders;

import Sharp.CommandLine.Console;

public class Archive
{
    public Archive(private Console console) { }

    public void keep(Placed placed) on Placed
    {
        this.console.write("kept");
    }
}
SHARP,
    'app/Orders/Placer.sharp' => <<<'SHARP'
namespace App.Orders;

public class Placer
{
    public async void place(string path)
    {
        await emit new Placed(path);
    }
}
SHARP,
    'app/Orders/Module.sharp' => "namespace App.Orders;\n\nmodule\n{\n    transient Placer = Placer;\n}\n",
    'tests/Feature/Orders/ArchiveTest.sharp' => <<<'SHARP'
namespace Tests.Feature.Orders;

import App.Orders.Placer;
import Sharp.Testing.Expect;
import Sharp.Testing.Test;
import Sharp.CommandLine.Console;
import Sharp.Testing.FakeConsole;

module : Tests.Feature.Orders
{
    singleton FakeConsole = new FakeConsole();
    singleton Console(FakeConsole fake) = fake;
}

public class ArchiveTest
{
    [Test]
    public void checks() { Expect.that(this.one() == 1); }

    private int one() => 1;

    public ArchiveTest(private FakeConsole fake) { }

    public async string placing(string path)
    {
        await new Placer().place(path);

        return this.fake.written.count() == 0 ? "nothing" : this.fake.written[0];
    }
}
SHARP,
]);
require "$root/tests/Feature/Orders/ArchiveTest.sharp";

$path = "archived";
$test = new Tests\Feature\Orders\ArchiveTest('placing');
$test->__sharpStartTest();
echo 'the fake console holds: ', Sharp\Internal\drive($test->placing($path)), "\n";
$test->__sharpEndTest();
?>
--EXPECT--
the fake console holds: kept
