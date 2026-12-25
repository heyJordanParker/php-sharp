--TEST--
A ZipArchive replaces the entry of a name it writes again, ends a folder's name in "/", and takes no call after it is disposed
--FILE--
<?php
require __DIR__ . '/Container.inc';

$root = container_project('zip-edges');
$path = sys_get_temp_dir() . '/sharp-zip-edges-' . getmypid() . '.zip';
$php = new ZipArchive();
$php->open($path, ZipArchive::CREATE);
$php->addEmptyDir('data');
$php->close();

$zip = Sharp\IO\ZipArchive::open($path);
$zip->write('a.txt', 'first');
$zip->write('a.txt', 'second');
echo json_encode($zip->list()), ' ', $zip->read('a.txt'), "\n";
$zip->dispose();
try {
    $zip->write('b.txt', 'late');
} catch (Throwable $refused) {
    echo get_class($refused), ': ', $refused->getMessage(), "\n";
}
unlink($path);
remove_project($root);
?>
--EXPECT--
["data\/","a.txt"] second
ValueError: Invalid or uninitialized Zip object
