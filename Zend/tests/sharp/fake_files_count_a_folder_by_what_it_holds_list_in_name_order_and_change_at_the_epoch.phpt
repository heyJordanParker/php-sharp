--TEST--
FakeFiles counts a folder by the files it holds, lists and walks it in name order, and every entry last changed at the Unix epoch
--FILE--
<?php
require __DIR__ . '/Container.inc';

use function Sharp\Internal\drive;

$root = container_project('fake-files');
$files = new Sharp\Testing\FakeFiles(['/app/b' => '2', '/app/a/z' => '1']);
var_dump(drive($files->isDirectory('/app')), drive($files->isDirectory('/app/a/')));
echo implode(',', drive($files->list('/app'))), "\n";
echo implode(',', iterator_to_array(drive($files->walk('/app')), false)), "\n";
echo drive($files->lastModified('/app/b'))->epochSeconds, ' ', drive($files->lastModified('/app/a'))->epochSeconds, "\n";
remove_project($root);
?>
--EXPECT--
bool(true)
bool(true)
a,b
/app/a,/app/a/z,/app/b
0 0
