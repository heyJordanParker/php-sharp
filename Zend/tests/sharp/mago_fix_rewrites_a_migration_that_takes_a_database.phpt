--TEST--
mago fix rewrites a migration whose up takes a Database: it takes a MigrationBuilder, each database.execute(x) is schema.sql(x), and it gains an empty down, and the fixed migration applies
--EXTENSIONS--
pdo_sqlite
--FILE--
<?php
require __DIR__ . '/Container.inc';

$path = 'app/Migrations/M20261214180000_CreateUsers.sharp';
$files = [
    $path => <<<'SHARP'
        namespace App.Migrations;

        import Sharp.Data.Database;
        import Sharp.Data.Migration;

        public class M20261214180000_CreateUsers : Migration
        {
            public override string id => "M20261214180000_CreateUsers";

            public override void up(Database database)
            {
                database.execute("CREATE TABLE users (id INTEGER PRIMARY KEY)");
            }
        }
        SHARP,
];
$name = 'migration-fix';
try {
    compile_project($name, CONTAINER_APP + $files + install_library('vendor') + [
        'mago.toml' => "[source]\npaths = [\"app\"]\nincludes = [\"vendor\"]\n",
    ]);
} catch (RuntimeException $e) {
    echo "before the fix: refused\n";
}
$root = sys_get_temp_dir() . "/sharp-test-$name-" . getmypid();
exec(escapeshellarg(getenv('TEST_MAGO_EXECUTABLE')) . ' --no-version-check --workspace ' . escapeshellarg($root) . ' fix --no-guard --no-lint --no-fmt 2>&1', $output, $status);
echo rtrim(file_get_contents("$root/$path")), "\n";
run_mago($root);
container_load($root);
$database = new Sharp\Data\SystemSqliteDatabase(':memory:');
$console = new Sharp\Testing\FakeConsole();
Sharp\Internal\drive((new Sharp\Data\Migrations($database, $console, [new App\Migrations\M20261214180000_CreateUsers()]))->migrate(new Sharp\Data\MigrateOptions()));
echo trim($console->written[0]), "\n";
echo 'users table: ', Sharp\Internal\drive($database->scalar("SELECT name FROM sqlite_master WHERE name = 'users'")), "\n";
remove_project($root);
?>
--EXPECT--
before the fix: refused
namespace App.Migrations;

import Sharp.Data.MigrationBuilder;
import Sharp.Data.Migration;

public class M20261214180000_CreateUsers : Migration
{
    public override string id => "M20261214180000_CreateUsers";

    public override void down(MigrationBuilder schema)
    {
    }

    public override void up(MigrationBuilder schema)
    {
        schema.sql("CREATE TABLE users (id INTEGER PRIMARY KEY)");
    }
}
Applied M20261214180000_CreateUsers.
users table: users
