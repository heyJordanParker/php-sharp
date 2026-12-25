--TEST--
indexOf and lastIndexOf ignoring case give an index into the text itself, whatever characters stand before it
--FILE--
<?php
require __DIR__ . '/Container.inc';

$root = container_project('folded-index', [
    'app/Probe.sharp' => <<<'SHARP'
namespace App;

public static class Probe
{
    public static List<int?> found(string text, string other) =>
        [text.indexOf(other, ignoreCase: true), text.lastIndexOf(other, ignoreCase: true)];
}

SHARP,
]);
require "$root/app/Probe.sharp";

echo json_encode(App\Probe::found('Straße ﬁx İX', 'x')), "\n";
remove_project($root);
?>
--EXPECT--
[8,11]
