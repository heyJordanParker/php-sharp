--TEST--
Plain PHP that calls an async PHP# member through its interface gets the result when a plain PHP class implements it, and a PHP# caller awaits the same call
--FILE--
<?php
require __DIR__ . '/program.inc';

$root = program_project('plain-async-implementation', 'vendor', [
    'app/Greeter.sharp' => <<<'SHARP'
namespace App;

internal interface Greeter
{
    async string greet();
}

SHARP,
    'app/Greeting.sharp' => <<<'SHARP'
namespace App;

internal class Greeting
{
    internal static async string of(Greeter greeter) => await greeter.greet();
}

SHARP,
    'app/PlainGreeter.php' => <<<'PHP'
<?php

declare(strict_types=1);

namespace App;

final class PlainGreeter implements Greeter
{
    public function greet(): \Generator
    {
        yield from [];

        return "plain";
    }
}

PHP,
    'app/call.php' => <<<'PHP'
<?php
namespace App;

require __DIR__ . '/../vendor/autoload.php';
require __DIR__ . '/PlainGreeter.php';

function greet(Greeter $greeter): mixed
{
    return $greeter->greet();
}

function show(): void
{
    var_dump(greet(new PlainGreeter()));
    echo Greeting::of(new PlainGreeter()), "\n";
}

show();

PHP,
]);

run_program($root, 'app/call.php');

remove_project($root);
?>
--EXPECT--
php app/call.php
  string(5) "plain"
  plain
exit 0
