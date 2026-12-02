--TEST--
The engine holds an internal method a machine's case declares to the machine's namespace and the namespaces below it, spec section 5, as the checker does: a class of the machine's namespace calls it, and plain PHP outside that namespace gets the Error that names the machine's namespace
--FILE--
<?php
require __DIR__ . '/project.inc';

$root = compile_project('machine-case-internal-reach', [
    'Probe/Light.sharp' => <<<'SHARP'
namespace Probe;

internal machine Light : string
{
    case Off = "off"
    {
        internal Light.On switchOn() => Light.On;
    }

    case On = "on"
    {
        internal Light.Off switchOff() => Light.Off;
    }

    internal static Light.Off start() => Light.Off;
}

SHARP,
    'Probe/Lamp.sharp' => <<<'SHARP'
namespace Probe;

public class Lamp
{
    public Light.Off off() => Light.start();

    public Light.On light() => Light.start().switchOn();
}

SHARP,
]);

$plain = [
    'Probe/Outside/Caller.php' => <<<'PHP'
<?php
namespace Probe\Outside;

use Probe\Lamp;

final class Caller
{
    public static function switchOn(): object { return (new Lamp())->off()->switchOn(); }
}

PHP,
    'Other/Caller.php' => <<<'PHP'
<?php
namespace Other;

use Probe\Lamp;

final class Caller
{
    public static function switchOn(): object { return (new Lamp())->off()->switchOn(); }
}

PHP,
];
foreach ($plain as $path => $contents) {
    is_dir(dirname("$root/$path")) || mkdir(dirname("$root/$path"), recursive: true);
    file_put_contents("$root/$path", $contents);
}

$runner = <<<'PHP'
<?php
require __DIR__ . '/Probe/Light.sharp';
require __DIR__ . '/Probe/Lamp.sharp';
require __DIR__ . '/Probe/Outside/Caller.php';
require __DIR__ . '/Other/Caller.php';

$calls = [
    "a class of the machine's namespace calls a case's internal method" => fn () => (new Probe\Lamp())->light(),
    "a class of a namespace below the machine's calls it" => fn () => Probe\Outside\Caller::switchOn(),
    "a class outside the machine's namespace calls it" => fn () => Other\Caller::switchOn(),
];
foreach ($calls as $label => $call) {
    try {
        $result = get_class($call());
    } catch (Error $error) {
        $result = $error->getMessage();
    }
    echo "$label: $result\n";
}
PHP;
file_put_contents("$root/run.php", $runner);
echo shell_exec(escapeshellarg(getenv('TEST_PHP_EXECUTABLE')) . ' -n ' . escapeshellarg("$root/run.php") . ' 2>&1');

remove_project($root);
?>
--EXPECT--
a class of the machine's namespace calls a case's internal method: Probe\Light\On
a class of a namespace below the machine's calls it: Probe\Light\On
a class outside the machine's namespace calls it: Call to internal method Probe\Light\Off::switchOn() from Other\Caller, outside namespace Probe
