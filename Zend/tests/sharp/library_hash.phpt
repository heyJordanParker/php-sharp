--TEST--
A PHP# class calls every method of Sharp.Security.Hash and Sharp.Security.Hmac, each gives what PHP's hash and hash_hmac give with its algorithm, Hmac's verify members accept only the signature of the data and the key, and a program that names an algorithm by a string, or MD5, no longer compiles
--FILE--
<?php
require __DIR__ . '/vendor/autoload.php';
require __DIR__ . '/project.inc';

use Demo\HashCalls;

var_dump(HashCalls::sha256('abc'));
var_dump(HashCalls::sha256('abc') === hash('sha256', 'abc'), HashCalls::sha512('abc') === hash('sha512', 'abc'));
var_dump(HashCalls::hmacSha256('data', 'key') === hash_hmac('sha256', 'data', 'key'));
var_dump(HashCalls::hmacSha512('data', 'key') === hash_hmac('sha512', 'data', 'key'));

$signature = hash_hmac('sha256', 'data', 'key');
var_dump(HashCalls::verifiedSha256('data', 'key', $signature), HashCalls::verifiedSha256('data', 'other', $signature), HashCalls::verifiedSha256('data', 'key', ''));
$signature = hash_hmac('sha512', 'data', 'key');
var_dump(HashCalls::verifiedSha512('data', 'key', $signature), HashCalls::verifiedSha512('data', 'other', $signature));
var_dump(HashCalls::equals('abc', 'abc'), HashCalls::equals('abc', 'xyz'));

// A program written against the members that left: the checker refuses each call as a member Hash doesn't have.
$library = 'vendor/heyjordanparker/php-sharp-composer';
$name = 'library-hash-removed';
try {
    remove_project(compile_project($name, standard_library($library) + [
        'mago.toml' => "[source]\npaths = [\"app\"]\nincludes = [\"vendor\"]\n",
        "$library/composer.json" => '{"name": "heyjordanparker/php-sharp-composer"}',
        // A dev version names no release, so mago compiles against it.
        'vendor/composer/installed.json' => '{"packages": [{"name": "heyjordanparker/php-sharp-composer", "version": "9.9.x-dev"}]}',
        'app/Digests.sharp' => <<<'SHARP'
            namespace Probe;

            import Sharp.Security.Hash;

            public static class Digests
            {
                public static string named(Bytes data) => Hash.of("sha256", data);

                public static string md5(Bytes data) => Hash.md5(data);
            }
            SHARP,
    ]));
    echo "compiled\n";
} catch (RuntimeException $e) {
    remove_project(sys_get_temp_dir() . "/sharp-test-$name-" . getmypid());
    echo implode("\n", preg_grep('/Hash\.(of|md5)/', explode("\n", $e->getMessage()))), "\n";
}
?>
--EXPECT--
string(64) "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
bool(true)
bool(true)
bool(true)
bool(true)
bool(true)
bool(false)
bool(false)
bool(true)
bool(false)
bool(true)
bool(false)
app/Digests.sharp:7:52:error - non-existent-method: Method `Hash.of` does not exist.
app/Digests.sharp:9:50:error - non-existent-method: Method `Hash.md5` does not exist.
