--TEST--
A test module's binding serves every class while its test runs, whatever namespace its header names: a listener of App.Orders takes the test module's FakeFiles for Files, and the test reads what the listener wrote from the same instance
--FILE--
<?php
require __DIR__ . '/Container.inc';

$root = container_project('test-module-serves-every-class', [
    'app/Orders/Placed.sharp' => "namespace App.Orders;\n\npublic event Placed(string path);\n",
    'app/Orders/Archive.sharp' => <<<'SHARP'
namespace App.Orders;

import Sharp.IO.Files;

public class Archive
{
    public Archive(private Files files) { }

    public void keep(Placed placed) on Placed
    {
        this.files.write(placed.path, "kept");
    }
}
SHARP,
    'app/Orders/Placer.sharp' => <<<'SHARP'
namespace App.Orders;

public class Placer
{
    public void place(string path)
    {
        emit new Placed(path);
    }
}
SHARP,
    'app/Orders/Module.sharp' => "namespace App.Orders;\n\nmodule\n{\n    transient Placer = Placer;\n}\n",
    'tests/Feature/Orders/ArchiveTest.sharp' => <<<'SHARP'
namespace Tests.Feature.Orders;

import App.Orders.Placer;
import PHPUnit.Framework.TestCase;
import Sharp.IO.Files;
import Sharp.Testing.FakeFiles;

module : Tests.Feature.Orders
{
    singleton FakeFiles = new FakeFiles();
    singleton Files(FakeFiles fake) = fake;
}

public class ArchiveTest : TestCase
{
    public ArchiveTest(private FakeFiles fake) { }

    public string placing(string path)
    {
        new Placer().place(path);

        return this.fake.files.get(path) ?? "nothing";
    }
}
SHARP,
]);
require "$root/tests/Feature/Orders/ArchiveTest.sharp";

$path = "$root/archived.txt";
$test = new Tests\Feature\Orders\ArchiveTest('placing');
$test->__sharpStartTest();
echo 'the fake files hold: ', $test->placing($path), "\n";
$test->__sharpEndTest();
echo 'the real file: ', is_file($path) ? 'written' : 'absent', "\n";
?>
--EXPECT--
the fake files hold: kept
the real file: absent
