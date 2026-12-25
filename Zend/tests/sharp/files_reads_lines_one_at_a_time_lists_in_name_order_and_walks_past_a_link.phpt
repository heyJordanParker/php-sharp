--TEST--
Files reads a byte that is not UTF-8 as U+FFFD, lists a folder in name order, walks to a link without following it, deletes a missing file without an error, and reads lines lazily with no more memory for a large file
--FILE--
<?php
require __DIR__ . '/Container.inc';

$root = container_project('files-edges');
$files = new Sharp\IO\SystemFiles();
$folder = sys_get_temp_dir() . '/sharp-files-edges-' . getmypid();
$files->createDirectory("$folder/inside");
foreach (['b', 'c', 'a', 'inside/z'] as $name) {
    $files->write("$folder/$name", "\xff");
}
symlink("$folder/inside", "$folder/link");

var_dump($files->read("$folder/a") === "\u{FFFD}", implode(',', $files->list($folder)));
foreach ($files->walk($folder) as $path) {
    echo substr($path, strlen($folder) + 1), ' ';
}
echo "\n";
$files->delete("$folder/missing");

$large = fopen("$folder/large", 'w');
for ($line = 0; $line < 200_000; $line++) {
    fwrite($large, str_repeat('x', 99) . "\n");
}
fclose($large);
memory_reset_peak_usage();
$before = memory_get_usage();
$read = 0;
foreach ($files->readLinesLazily("$folder/large") as $text) {
    $read++;
}
var_dump($read, memory_get_peak_usage() - $before < 1_000_000);

unlink("$folder/link");
foreach (['a', 'b', 'c', 'inside/z', 'large'] as $name) {
    $files->delete("$folder/$name");
}
$files->deleteDirectory("$folder/inside");
$files->deleteDirectory($folder);
remove_project($root);
?>
--EXPECT--
bool(true)
string(17) "a,b,c,inside,link"
a b c inside inside/z link 
int(200000)
bool(true)
