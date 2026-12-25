--TEST--
isWhitespace takes Unicode's separators, tabs, line breaks and the controls from 0x1C to 0x1F, and no other control
--FILE--
<?php
require __DIR__ . '/Container.inc';

$root = container_project('whitespace', [
    'app/Probe.sharp' => <<<'SHARP'
namespace App;

public static class Probe
{
    public static bool blank(string text) => text.isWhitespace();
}

SHARP,
]);
require "$root/app/Probe.sharp";

var_dump(App\Probe::blank("\t\n\x0B\f\r\x1C\x1D\x1E\x1F \u{A0}\u{2028}\u{2029}\u{3000}"));
foreach (["\x00", "\x08", "\x0E", "\x1B", "\u{85}", "\u{200B}"] as $other) {
    var_dump(App\Probe::blank($other));
}
remove_project($root);
?>
--EXPECT--
bool(true)
bool(false)
bool(false)
bool(false)
bool(false)
bool(false)
bool(false)
