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

import Sharp.Data.MigrationBuilder;
import Sharp.Data.Migration;

public class M20261213153000_CreateUsers : Migration
{
    public override string id => "M20261213153000_CreateUsers";

    public override void down(MigrationBuilder schema)
    {
    }

    public override void up(MigrationBuilder schema)
    {
        schema.sql("CREATE TABLE users (id INTEGER PRIMARY KEY)");
    }
}
SHARP,
]);
sharp_install($root);

// The files of the project's own tree, which the compiled folder `.sharp/` and the database file the migrations make
// are not part of.
function tree(string $root): array
{
    exec('cd ' . escapeshellarg($root) . ' && find . -type f -not -path "./.sharp/*" -not -name app.sqlite | sort', $files);

    return $files;
}

// A killed run leaves what it generated in the compiled folder, which the next run takes in place.
mkdir("$root/.sharp/database-update", recursive: true);
file_put_contents("$root/.sharp/database-update/SharpDatabaseUpdate.sharp", "left by a run that was killed\n");
$before = tree($root);

foreach (['first', 'second'] as $run) {
    [$output, $status] = sharp($root, 'database update');
    $applied = array_filter(explode("\n", $output), fn ($line) => str_starts_with($line, 'Applied '));
    echo "$run: ", implode(' ', $applied), " (exit $status)\n";
}
echo tree($root) === $before ? "left the tree as it was\n" : "changed the tree\n";

// A migration added to the compiled project is applied by the next update, with no `.sharp/` deleted between them.
[$output, $status] = sharp($root, 'migrations add AddEmail');
[$output, $status] = sharp($root, 'database update');
$applied = array_filter(explode("\n", $output), fn ($line) => preg_match('/^Applied M\d{14}_AddEmail\.$/', $line));
echo "added: ", count($applied) === 1 ? "applied AddEmail" : $output, " (exit $status)\n";

remove_install($root);
remove_project($root);
?>
--EXPECT--
first: Applied M20261213153000_CreateUsers. (exit 0)
second:  (exit 0)
left the tree as it was
added: applied AddEmail (exit 0)
