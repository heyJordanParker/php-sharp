--TEST--
A standard library call whose failure the library reads gives the result it documents when the app's error handler throws on every warning: the warning reaches no handler, and Regex.parse names PHP's own compile error. A plain PHP @ still calls the handler
--FILE--
<?php
require __DIR__ . '/vendor/autoload.php';

use Sharp\Encoding\Compression;
use Sharp\Encoding\Hex;
use Sharp\Encoding\Serialized;
use Sharp\IO\SystemFiles;
use Sharp\System\SystemEnvironment;
use Sharp\Text\Regex;

set_error_handler(function (int $level, string $message) {
    throw new ErrorException($message, 0, $level);
});

function outcome(callable $call): void
{
    try {
        var_dump($call());
    } catch (Throwable $error) {
        echo get_class($error), ': ', $error->getMessage(), "\n";
    }
}

$folder = sys_get_temp_dir() . '/sharp-quiet-' . getmypid();
$file = "$folder/file";
mkdir($folder);
touch($file);
$files = new SystemFiles();

outcome(fn () => Regex::parse('([')->ok());
outcome(fn () => Regex::parse('([')->unwrap());
outcome(fn () => Compression::uncompress('nope'));
outcome(fn () => Hex::decode('abc')->ok());
outcome(fn () => Serialized::decode('not serialized')->ok());
outcome(fn () => Sharp\Internal\drive($files->copy("$folder/missing", "$folder/copy")));
outcome(fn () => Sharp\Internal\drive($files->move("$folder/missing", "$folder/moved")));
outcome(fn () => Sharp\Internal\drive($files->createDirectory("$file/below")));
outcome(fn () => Sharp\Internal\drive($files->deleteDirectory("$folder/missing")));
outcome(fn () => Sharp\Internal\drive($files->write("$folder/missing/file", 'text')));
outcome(fn () => (new SystemEnvironment())->changeDirectory("$folder/missing"));
outcome(fn () => @hex2bin('abc'));

unlink($file);
rmdir($folder);
?>
--EXPECTF--
NULL
Sharp\InvalidOperationException: Regex.parse: "([" does not compile: No ending matching delimiter ')' found
Sharp\ArgumentException: Compression.uncompress: the data is not zlib-compressed
NULL
NULL
Sharp\IOException: Files.copy: "%s/missing" cannot be copied to "%s/copy"
Sharp\IOException: Files.move: "%s/missing" cannot be moved to "%s/moved"
Sharp\IOException: Files.createDirectory: "%s/file/below" cannot be created
Sharp\IOException: Files.deleteDirectory: "%s/missing" cannot be deleted
Sharp\IOException: Files.write: "%s/missing/file" cannot be written
Sharp\IOException: Environment.changeDirectory: the directory "%s/missing" cannot be entered
ErrorException: hex2bin(): Hexadecimal input string must have an even length
