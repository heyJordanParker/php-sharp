--TEST--
The standard library's effect classes run when opcache preloads them
--EXTENSIONS--
opcache
pdo_sqlite
--SKIPIF--
<?php
if (PHP_OS_FAMILY == 'Windows') die('skip Preloading is not supported on Windows');
?>
--FILE--
<?php
// The server's own preload script, and the request it then serves, each naming this folder as TESTS.
$folder = sys_get_temp_dir() . '/sharp-effect-classes-preload-' . getmypid();
is_dir($folder) || mkdir($folder);
file_put_contents("$folder/preload.php", "<?php const TESTS = " . var_export(__DIR__, true) . ";\n" . <<<'SCRIPT'

// Every class of the standard library but Sharp.Analysis, whose code only mago's hosts load, and Sharp.Psr, whose interfaces Composer installs, loaded by its name through the library's autoload.php, which loads each class
// after the classes it extends.
// A test requires this file, and a test that preloads it finds the classes already declared, so it skips the loads.
if (!class_exists(Sharp\Time\Clock::class, false)) {
    require TESTS . '/vendor/composer/ClassLoader.php';
    $package = TESTS . '/vendor/heyjordanparker/php-sharp-composer';
    $loader = new Composer\Autoload\ClassLoader(TESTS . '/vendor');
    $loader->setPsr4('Sharp\\', "$package/library/Sharp");
    $loader->register();
    require "$package/autoload.php";
    foreach (new RecursiveIteratorIterator(new RecursiveDirectoryIterator("$package/library/Sharp", FilesystemIterator::SKIP_DOTS)) as $file) {
        $name = substr($file->getPathname(), strlen("$package/library/Sharp/"), -strlen('.sharp'));
        if (!str_starts_with($name, 'Analysis/') && !str_starts_with($name, 'Psr/')) {
            class_exists('Sharp\\' . strtr($name, '/', '\\'));
        }
    }
}
SCRIPT);
file_put_contents("$folder/request.php", "<?php const TESTS = " . var_export(__DIR__, true) . ";\n" . <<<'SCRIPT'
// Preloading declared the classes before this request, which never ran the file that declares them.
var_dump(class_exists(Sharp\Data\Database::class, false));

$before = (new DateTimeImmutable())->getTimestamp();
$now = (new Sharp\Time\SystemClock())->now()->epochSeconds;
var_dump($before <= $now && $now <= (new DateTimeImmutable())->getTimestamp());
var_dump((new Sharp\Testing\FakeRandom(7))->nextInt(0, 100) === (new Sharp\Testing\FakeRandom(7))->nextInt(0, 100));
(new Sharp\CommandLine\SystemConsole())->writeLine('written');
$result = Sharp\Internal\drive((new Sharp\CommandLine\SystemProcess())->run(getenv('TEST_PHP_EXECUTABLE'), ['-n', '-r', 'echo "ran";']));
var_dump($result->output, $result->successful);
$files = new Sharp\IO\SystemFiles();
$temporary = Sharp\Internal\drive($files->temporaryFile());
Sharp\Internal\drive($files->write($temporary, 'kept'));
var_dump(Sharp\Internal\drive($files->read($temporary)));
Sharp\Internal\drive($files->delete($temporary));
$database = new Sharp\Data\SystemSqliteDatabase(':memory:');
var_dump(Sharp\Internal\drive($database->scalar('SELECT 6 * 7')));
$path = sys_get_temp_dir() . '/sharp-effect-preload-' . getmypid() . '.sqlite';
$cache = new Sharp\Data\SystemCache($path);
Sharp\Internal\drive($cache->set('k', 'v'));
var_dump(Sharp\Internal\drive($cache->get('k')));
unset($cache);
unlink($path);
try {
    Sharp\Internal\drive((new Sharp\Net\SystemHttp())->get('not a url'));
} catch (ValueError $e) {
    echo $e->getMessage(), "\n";
}
var_dump((new Sharp\Net\MailAddress('ann@example.com', 'Ann'))->header);
var_dump(Sharp\Time\Duration::ofSeconds(2)->seconds);
SCRIPT);
echo shell_exec(escapeshellarg(getenv('TEST_PHP_EXECUTABLE')) . ' -n ' . getenv('TEST_PHP_EXTRA_ARGS') . ' -d opcache.enable=1 -d opcache.enable_cli=1'
    . ' -d ' . escapeshellarg("opcache.preload=$folder/preload.php") . ' ' . escapeshellarg("$folder/request.php") . ' 2>&1');
unlink("$folder/preload.php");
unlink("$folder/request.php");
rmdir($folder);
?>
--EXPECT--
bool(true)
bool(true)
bool(true)
written
string(3) "ran"
bool(true)
string(4) "kept"
int(42)
string(1) "v"
Http.send: "not a url" is not a valid URL
string(21) "Ann <ann@example.com>"
int(2)
