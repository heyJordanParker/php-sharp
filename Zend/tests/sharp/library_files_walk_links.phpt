--TEST--
Files.walk gives a folder before its contents and each folder's entries in name order, gives a link to a folder and a link to a file without following them, and gives a file whose name is a number as its path
--FILE--
<?php
require __DIR__ . '/vendor/autoload.php';

use Demo\TimeAndPaths;
use Sharp\IO\SystemFiles;

$root = sys_get_temp_dir() . '/sharp-walk-links-' . getmypid();
mkdir("$root/a", 0777, true);
file_put_contents("$root/a/z.txt", 'z');
file_put_contents("$root/b.txt", 'b');
file_put_contents("$root/10", '10');
symlink("$root/a", "$root/c");
symlink("$root/b.txt", "$root/d.txt");
echo json_encode(array_map(fn (string $path) => substr($path, strlen($root)), TimeAndPaths::walked(new SystemFiles(), $root))), "\n";
unlink("$root/d.txt");
unlink("$root/c");
unlink("$root/10");
unlink("$root/b.txt");
unlink("$root/a/z.txt");
rmdir("$root/a");
rmdir($root);
?>
--EXPECT--
["\/10","\/a","\/a\/z.txt","\/b.txt","\/c","\/d.txt"]
