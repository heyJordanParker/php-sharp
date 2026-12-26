--TEST--
Serialized.decode takes an allowed class by its PHP# name, and gives a stored null as Ok, not as an Err
--FILE--
<?php
require __DIR__ . '/Container.inc';

$root = container_project('serialized-names', [
    'app/Probe.sharp' => <<<'SHARP'
namespace App;

import Sharp.Encoding.Serialized;

public static class Probe
{
    public static string read(string text, List<string> allowed) => match (Serialized.decode(text, allowed)) {
        Result.Ok(Any? value) => value == null ? "null" : (value is Crate ? "a Crate" : "something else"),
        Result.Err(Any error) => "Err",
    };
}

SHARP,
    'app/Crate.sharp' => <<<'SHARP'
namespace App;

public class Crate {}

SHARP,
]);
require "$root/app/Probe.sharp";
require "$root/app/Crate.sharp";

echo App\Probe::read('O:9:"App\Crate":0:{}', ['App.Crate']), "\n";
echo App\Probe::read('N;', []), "\n";
remove_project($root);
?>
--EXPECT--
a Crate
null
