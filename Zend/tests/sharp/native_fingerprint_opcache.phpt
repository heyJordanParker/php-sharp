--TEST--
A .sharp file opcache holds in shared memory, and one it serves from the compiled file when only the file cache is on, runs while its compiled file names the engine's own native fingerprint, and is refused once a compile against a library built for other native bodies rewrites it: opcache's revalidation reads the compiled file's fingerprint
--EXTENSIONS--
opcache
--CONFLICTS--
server
--FILE--
<?php

require __DIR__ . '/project.inc';
include __DIR__ . '/../../../sapi/cli/tests/php_cli_server.inc';

$package = dirname(__DIR__, 3) . '/sharp/composer';
$files = [
    'vendor/heyjordanparker/php-sharp-composer/composer.json' => '{"name": "heyjordanparker/php-sharp-composer"}',
    'vendor/heyjordanparker/php-sharp-composer/native.php' => file_get_contents("$package/native.php"),
    // A dev version names no release, so mago compiles against it, and the engine's refusal names it.
    'vendor/composer/installed.json' => '{"packages": [{"name": "heyjordanparker/php-sharp-composer", "version": "9.9.x-dev"}]}',
    'app/Clock.sharp' => "namespace App;\n\npublic class Clock\n{\n    public string now() => \"noon\";\n}\n",
];
$root = compile_project('native-fingerprint-opcache', $files + standard_library('vendor/heyjordanparker/php-sharp-composer'));
$clock = var_export("$root/app/Clock.sharp", true);
$other = '<?php return ' . var_export(['fingerprint' => '0123456789abcdef0123456789abcdef', 'bodies' => []], true) . ';';
$run = <<<PHP
    try {
        require $clock;
        echo (new App\\Clock())->now();
    } catch (CompileError \$e) {
        echo str_replace(phpversion('sharp'), '<engine version>', \$e->getMessage());
    }

    PHP;

// The file cache: each process is new, and reads the op array another one stored. Its script sits beside the project,
// whose builds check only the project's own code.
$cache = "$root/opcache";
mkdir($cache);
file_put_contents("$root-file_cache.php", "<?php\n$run    echo ', ', opcache_get_status(false)['file_cache_only'] ? 'file cache only' : 'shared memory', ', ', iterator_count(new CallbackFilterIterator(new RecursiveIteratorIterator(new RecursiveDirectoryIterator('$cache', FilesystemIterator::SKIP_DOTS)), static fn (SplFileInfo \$file) => str_ends_with(\$file->getFilename(), '.sharp.bin'))), \" compiled files in the file cache\\n\";\n");
$fileCache = static fn (string $step) => print("$step: " . shell_exec(escapeshellarg(getenv('TEST_PHP_EXECUTABLE'))
    . ' -n -d opcache.enable_cli=1 -d opcache.file_cache_only=1 -d ' . escapeshellarg("opcache.file_cache=$cache")
    . ' -d opcache.validate_timestamps=1 -d opcache.file_update_protection=0 ' . escapeshellarg("$root-file_cache.php") . ' 2>&1'));
$fileCache('the file cache, first');
$fileCache('the file cache, again');

// Shared memory: one server keeps the op array across requests.
php_cli_server_start($run . "echo ', ', opcache_is_script_cached($clock) ? 'cached' : 'not cached', \"\\n\";", null, [
    '-d', 'opcache.enable=1',
    '-d', 'opcache.enable_cli=1',
    '-d', 'opcache.validate_timestamps=1',
    '-d', 'opcache.revalidate_freq=0',
    // The files are seconds old, and a compiled file's revision is no time, so the protection must not apply.
    '-d', 'opcache.file_update_protection=2',
]);
$sharedMemory = static fn (string $step) => print("$step: " . file_get_contents('http://' . PHP_CLI_SERVER_ADDRESS . '/index.php'));
$sharedMemory('shared memory, first');
$sharedMemory('shared memory, again');

file_put_contents("$root/vendor/heyjordanparker/php-sharp-composer/native.php", $other);
run_mago($root);
$fileCache('the file cache, compiled against other native bodies');
$sharedMemory('shared memory, compiled against other native bodies');

unlink("$root-file_cache.php");
remove_project($root);
?>
--EXPECT--
the file cache, first: noon, file cache only, 0 compiled files in the file cache
the file cache, again: noon, file cache only, 0 compiled files in the file cache
shared memory, first: noon, cached
shared memory, again: noon, cached
the file cache, compiled against other native bodies: This project's PHP# library is 9.9.x-dev, and the PHP# engine is <engine version>. Install PHP# 9.9.x-dev, or require heyjordanparker/php-sharp-composer <engine version>., file cache only, 0 compiled files in the file cache
shared memory, compiled against other native bodies: This project's PHP# library is 9.9.x-dev, and the PHP# engine is <engine version>. Install PHP# 9.9.x-dev, or require heyjordanparker/php-sharp-composer <engine version>., not cached
