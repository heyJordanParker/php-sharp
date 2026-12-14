--TEST--
PHP# Files reads and writes whole files and folders, returns null for a missing one, and refuses a URL
--FILE--
<?php
require __DIR__ . '/vendor/autoload.php';

$files = new Sharp\IO\SystemFiles();
$folder = sys_get_temp_dir() . '/sharp-effect-files-' . getmypid();
Sharp\Internal\drive($files->createDirectory("$folder/nested/deeper"));
Sharp\Internal\drive($files->createDirectory("$folder/nested/deeper"));
var_dump(Sharp\Internal\drive($files->isDirectory("$folder/nested/deeper")), Sharp\Internal\drive($files->exists("$folder/nested")));

$file = "$folder/notes.txt";
var_dump(Sharp\Internal\drive($files->read($file)), Sharp\Internal\drive($files->readLines($file)), Sharp\Internal\drive($files->size($file)), Sharp\Internal\drive($files->lastModified($file)));
$written = (new DateTimeImmutable())->getTimestamp();
Sharp\Internal\drive($files->write($file, "one\r\ntwo\n"));
Sharp\Internal\drive($files->append($file, "three\n"));
var_dump(json_encode(Sharp\Internal\drive($files->read($file))), Sharp\Internal\drive($files->readLines($file)), Sharp\Internal\drive($files->size($file)), Sharp\Internal\drive($files->exists($file)));
// The write's time is between the second before it and the second after, however long it takes. A file's time comes
// from the kernel's coarse clock, which can be a tick behind, so its second can be the one before.
$modified = Sharp\Internal\drive($files->lastModified($file))->epochSeconds;
var_dump($written - 1 <= $modified && $modified <= (new DateTimeImmutable())->getTimestamp());
// Lines read one at a time, each line ending dropped, and null for a missing file.
$lazy = Sharp\Internal\drive($files->readLinesLazily($file));
foreach ($lazy as $line) {
    echo $line, '|';
}
echo "\n";
var_dump($lazy instanceof Generator, Sharp\Internal\drive($files->readLinesLazily("$folder/missing.txt")));

Sharp\Internal\drive($files->copy($file, "$folder/copy.txt"));
Sharp\Internal\drive($files->move("$folder/copy.txt", "$folder/moved.txt"));
$listed = Sharp\Internal\drive($files->list($folder));
sort($listed);
var_dump($listed, Sharp\Internal\drive($files->list("$folder/missing")));

Sharp\Internal\drive($files->write("$folder/empty.txt", ''));
var_dump(Sharp\Internal\drive($files->readLines("$folder/empty.txt")));

$temporary = Sharp\Internal\drive($files->temporaryFile());
var_dump(Sharp\Internal\drive($files->exists($temporary)), Sharp\Internal\drive($files->read($temporary)));

foreach ([fn () => Sharp\Internal\drive($files->read('http://example.com/')), fn () => Sharp\Internal\drive($files->write('php://memory', 'x'))] as $refused) {
    try {
        $refused();
    } catch (ValueError $e) {
        echo $e::class, ': ', $e->getMessage(), "\n";
    }
}
foreach ([fn () => Sharp\Internal\drive($files->copy("$folder/missing.txt", "$folder/other.txt")), fn () => Sharp\Internal\drive($files->deleteDirectory($folder))] as $refused) {
    try {
        $refused();
    } catch (RuntimeException $e) {
        echo $e::class, ': ', str_replace($folder, '<folder>', $e->getMessage()), "\n";
    }
}

foreach ([$file, "$folder/moved.txt", "$folder/empty.txt", $temporary, "$folder/never-written.txt"] as $written) {
    Sharp\Internal\drive($files->delete($written));
}
var_dump(Sharp\Internal\drive($files->exists($file)));
Sharp\Internal\drive($files->deleteDirectory("$folder/nested/deeper"));
Sharp\Internal\drive($files->deleteDirectory("$folder/nested"));
Sharp\Internal\drive($files->deleteDirectory($folder));
var_dump(Sharp\Internal\drive($files->isDirectory($folder)));
?>
--EXPECT--
bool(true)
bool(false)
NULL
NULL
NULL
NULL
string(21) ""one\r\ntwo\nthree\n""
array(3) {
  [0]=>
  string(3) "one"
  [1]=>
  string(3) "two"
  [2]=>
  string(5) "three"
}
int(15)
bool(true)
bool(true)
one|two|three|
bool(true)
NULL
array(3) {
  [0]=>
  string(9) "moved.txt"
  [1]=>
  string(6) "nested"
  [2]=>
  string(9) "notes.txt"
}
NULL
array(0) {
}
bool(true)
string(0) ""
ValueError: Files.read: "http://example.com/" is a URL, and Files reads only files
ValueError: Files.write: "php://memory" is a URL, and Files reads only files
RuntimeException: Files.copy: "<folder>/missing.txt" cannot be copied to "<folder>/other.txt"
RuntimeException: Files.deleteDirectory: "<folder>" cannot be deleted
bool(false)
bool(false)
