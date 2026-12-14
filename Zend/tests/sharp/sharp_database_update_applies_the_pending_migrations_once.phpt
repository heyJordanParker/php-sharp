--TEST--
sharp database update builds the app and applies its pending migrations, and a second run applies nothing
--EXTENSIONS--
pdo_sqlite
--FILE--
<?php
require __DIR__ . '/sharp_run.inc';

$root = program_project('sharp-database-update', 'vendor', [
    'app/Module.sharp' => <<<'SHARP'
namespace App;

import Sharp.Data.Database;
import Sharp.Data.Migration;
import Sharp.Data.Migrations;
import Sharp.Data.SystemSqliteDatabase;
import Sharp.IO.Console;

module
{
    singleton Database = new SystemSqliteDatabase("app.sqlite");
    transient Migrations(Database database, Console console, List<Migration> all) =
        new Migrations(database, console, all);
}
SHARP,
    'app/Migrations/M20261213153000_CreateUsers.sharp' => <<<'SHARP'
namespace App.Migrations;

import Sharp.Data.Database;
import Sharp.Data.Migration;

public class M20261213153000_CreateUsers : Migration
{
    public override string id => "M20261213153000_CreateUsers";

    public override void up(Database database)
    {
        database.execute("CREATE TABLE users (id INTEGER PRIMARY KEY)");
    }
}
SHARP,
]);
sharp_install($root);

foreach (['first', 'second'] as $run) {
    [$output, $status] = sharp($root, 'database update');
    $applied = array_filter(explode("\n", $output), fn ($line) => str_starts_with($line, 'Applied '));
    echo "$run: ", implode(' ', $applied), " (exit $status)\n";
}
echo is_file("$root/app/SharpDatabaseUpdate.sharp") ? "left a file\n" : "left no file\n";

remove_install($root);
remove_project($root);
?>
--EXPECT--
first: Applied M20261213153000_CreateUsers. (exit 0)
second:  (exit 0)
left no file
