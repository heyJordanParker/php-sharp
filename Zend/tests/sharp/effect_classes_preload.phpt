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

// The standard library's effects, the class a module binds each to and its fake, the types their members take and
// return, `Bytes` among them, the members of `string`, whose `split` `SystemHttp` runs, of a `List`, whose `map`
// `SystemMail` runs, of a `Map` and a `Set`, and of a plain PHP date, whose `toInstant` `SystemClock` runs. Each effect
// comes before the classes that extend it.
// A test requires this file, and a test that preloads it finds the classes already declared, so it skips the requires.
if (!class_exists(Sharp\Time\Clock::class, false)) {
    foreach ([
        'Error', 'Result', 'ParseError', 'Int', 'ByteOrder', 'Bytes', 'Time/Duration', 'Time/Instant', 'Interop/PhpDates', 'Net/Url', 'Net/HttpMethod', 'Net/HttpRequest', 'Net/HttpResponse', 'Encoding/Json',
        'Net/MailAddress', 'Net/MailMessage', 'System/ProcessResult', 'System/Environment', 'Time/Clock', 'Random',
        'IO/Console', 'System/Process', 'System/ExitCode', 'System/ChildProcess', 'IO/Files', 'Text/StringMembers', 'Net/Http', 'Data/Cache', 'Net/Mail',
        'Net/IpFamily', 'Net/IpAddress', 'Net/Dns', 'Interop/Superglobal', 'Interop/PhpGlobals', 'Data/Database', 'Data/Notification', 'Data/PostgresDatabase',
        'Data/DatabaseConnection', 'ListMembers', 'MapMembers', 'SetMembers',
        'System/SystemEnvironment', 'Time/SystemClock', 'SystemRandom', 'IO/SystemConsole', 'System/SystemProcess', 'IO/SystemFiles',
        'Net/SystemHttp', 'Net/SystemMail', 'Net/SystemDns', 'Interop/SystemPhpGlobals', 'Data/SystemPostgresDatabase',
        'Data/SystemMySqlDatabase', 'Data/SystemSqliteDatabase', 'Data/SystemCache',
        'Testing/FakeEnvironment', 'Testing/FakeClock', 'Testing/FakeRandom', 'Testing/FakeConsole', 'Testing/FakeProcess',
        'Testing/FakeFiles', 'Testing/FakeHttp', 'Testing/FakeMail', 'Testing/FakeDns', 'Testing/FakePhpGlobals',
        'Testing/FakeAnswers', 'Testing/FakeDatabase', 'Testing/FakePostgresDatabase', 'Testing/FakeCache',
    ] as $class) {
        require TESTS . "/vendor/heyjordanparker/php-sharp-composer/library/Sharp/$class.sharp";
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
(new Sharp\IO\SystemConsole())->writeLine('written');
$result = (new Sharp\System\SystemProcess())->run(getenv('TEST_PHP_EXECUTABLE'), ['-n', '-r', 'echo "ran";']);
var_dump($result->output, $result->successful);
$files = new Sharp\IO\SystemFiles();
$temporary = $files->temporaryFile();
$files->write($temporary, 'kept');
var_dump($files->read($temporary));
$files->delete($temporary);
$database = new Sharp\Data\SystemSqliteDatabase(':memory:');
var_dump($database->scalar('SELECT 6 * 7'));
$path = sys_get_temp_dir() . '/sharp-effect-preload-' . getmypid() . '.sqlite';
$cache = new Sharp\Data\SystemCache($path);
$cache->set('k', 'v');
var_dump($cache->get('k'));
unset($cache);
unlink($path);
try {
    (new Sharp\Net\SystemHttp())->get('not a url');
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
