--TEST--
A test module may bind a real effect: sharp test runs on a real database, real files and a real server
--CONFLICTS--
database
--FILE--
<?php
require __DIR__ . '/sharp_run.inc';
require __DIR__ . '/test_database.inc';
require __DIR__ . '/vendor/autoload.php';
require __DIR__ . '/../../../sapi/cli/tests/php_cli_server.inc';

php_cli_server_start(<<<'PHP'
    echo 'answered';
    PHP);

$scratch = sys_get_temp_dir() . '/sharp-sharp-real-test-' . getmypid();
remove_project($scratch);
mkdir($scratch);
$scratch = realpath($scratch);
sharp_install($scratch);

sharp($scratch, 'new console hello');
$hello = "$scratch/hello";

// Writes tests/<name>.sharp: a test module that binds $service to $bound, and one test that takes the service.
function real_test(string $hello, string $name, string $import, string $real, string $service, string $bound, string $body): void
{
    file_put_contents("$hello/tests/$name.sharp", <<<SHARP
        namespace Tests;

        import Sharp.Testing.Expect;
        import Sharp.Testing.Test;
        import $import.$service;
        import $import.$real;

        module : Tests
        {
            singleton $service = $bound;
        }

        public class $name
        {
            public $name(private $service real) { }

            [Test]
            public async void reaches()
            {
                $body
            }
        }
        SHARP);
}

$rows = <<<'SHARP'
await this.real.execute("DROP TABLE IF EXISTS notes");
        await this.real.execute("CREATE TABLE notes (body TEXT)");
        await this.real.execute("INSERT INTO notes (body) VALUES (?)", ["kept"]);
        Expect.that(await this.real.scalar("SELECT body FROM notes") == "kept");
SHARP;
$databases = [
    'MemoryTests' => ['SystemSqliteDatabase', 'new SystemSqliteDatabase(":memory:")'],
    'FileTests' => ['SystemSqliteDatabase', 'new SystemSqliteDatabase(' . json_encode("$scratch/notes.db", JSON_UNESCAPED_SLASHES) . ')'],
];
foreach (['postgres' => 'SystemPostgresDatabase', 'mysql' => 'SystemMySqlDatabase'] as $driver => $class) {
    if (is_string($named = getenv('SHARP_TEST_' . strtoupper($driver)))) {
        $arguments = implode(', ', array_map(fn (string $value): string => json_encode($value, JSON_UNESCAPED_SLASHES), test_database($named, $driver)));
        $databases[ucfirst($driver) . 'Tests'] = [$class, "new $class($arguments)"];
    }
}
foreach ($databases as $name => [$class, $bound]) {
    real_test($hello, $name, 'Sharp.Data', $class, 'Database', $bound, $rows);
}

$note = json_encode("$scratch/note.txt", JSON_UNESCAPED_SLASHES);
real_test($hello, 'FilesTests', 'Sharp.IO', 'SystemFiles', 'Files', 'SystemFiles', <<<SHARP
    await this.real.write($note, "kept");
            Expect.that(await this.real.read($note) == "kept");
    SHARP);
$url = json_encode('http://' . PHP_CLI_SERVER_ADDRESS . '/', JSON_UNESCAPED_SLASHES);
real_test($hello, 'HttpTests', 'Sharp.Net', 'SystemHttp', 'Http', 'SystemHttp', <<<SHARP
    const response = await this.real.get($url);
            Expect.that(response.body.toText() == "answered");
    SHARP);

exec('cd ' . escapeshellarg($hello) . ' && exec ' . escapeshellarg("$scratch-install/bin/sharp") . ' --no-version-check --colors never test 2>&1', $lines, $status);
$output = implode("\n", array_filter($lines, fn ($line) => !str_contains($line, ' INFO ')));
// The two databases or more, the files, the server, and the one test of the new project.
$expected = count($databases) + 3;
echo str_contains($output, "Test run with $expected tests passed") ? "each real effect reached\n" : "$output\n";
echo "exit $status\n";
// With nothing changed, each test on a real effect runs again, and only the new project's own test is skipped.
exec('cd ' . escapeshellarg($hello) . ' && exec ' . escapeshellarg("$scratch-install/bin/sharp") . ' --no-version-check --colors never test 2>&1', $again, $status);
$again = implode("\n", $again);
$real = $expected - 1;
echo str_contains($again, "Test run with $real tests passed") ? "each runs again\n" : "$again\n";
echo file_get_contents("$scratch/note.txt"), "\n";

remove_install($scratch);
remove_project($scratch);
?>
--EXPECT--
each real effect reached
exit 0
each runs again
kept
