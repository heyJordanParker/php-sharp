--TEST--
a migration sharp migrations add writes builds with no casing warning, and a class named otherwise outside app/Migrations/ still draws one
--EXTENSIONS--
pdo_sqlite
--FILE--
<?php
require __DIR__ . '/sharp_run.inc';

$root = program_project('sharp-migration-casing', 'vendor', [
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
    'app/Migrations/M20261213153000_Seed.sharp' => <<<'SHARP'
namespace App.Migrations;

import Sharp.Data.MigrationBuilder;
import Sharp.Data.Migration;

public class M20261213153000_Seed : Migration
{
    public override string id => "M20261213153000_Seed";

    public override void down(MigrationBuilder schema)
    {
    }

    public override void up(MigrationBuilder schema)
    {
        schema.sql("CREATE TABLE seeds (id INTEGER PRIMARY KEY)");
    }
}
SHARP,
]);
sharp_install($root);

[$output, $status] = sharp($root, 'migrations add CreateUsers');
echo "add: exit $status\n";
[$output, $status] = sharp($root, 'build');
echo "build: ", str_contains($output, 'Pascal case') ? "warns" : "no casing warning", " (exit $status)\n";

mkdir("$root/app/Shop");
file_put_contents("$root/app/Shop/Bad_Name.sharp", "namespace App.Shop;\n\npublic class Bad_Name\n{\n}\n");
[$output] = sharp($root, 'build');
echo "build with Bad_Name: ", str_contains($output, 'Type name `Bad_Name` should be in Pascal case') ? "warns" : "no casing warning", "\n";

remove_install($root);
remove_project($root);
?>
--EXPECT--
add: exit 0
build: no casing warning (exit 0)
build with Bad_Name: warns
