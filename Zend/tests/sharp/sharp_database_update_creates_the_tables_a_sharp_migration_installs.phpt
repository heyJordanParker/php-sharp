--TEST--
A PHP# migration calls SystemLocks.install and Jobs.install, sharp database update builds it and creates their tables
--EXTENSIONS--
pdo_sqlite
--FILE--
<?php
require __DIR__ . '/sharp_run.inc';

$root = program_project('sharp-database-update-install', 'vendor', [
    'app/Module.sharp' => <<<'SHARP'
namespace App;

import Sharp.Data.Database;
import Sharp.Data.Migrations;
import Sharp.Data.SystemSqliteDatabase;

module
{
    singleton Database = new SystemSqliteDatabase("app.sqlite");
    transient Migrations = Migrations;
}
SHARP,
    'app/Migrations/M20261222130134_AddTables.sharp' => <<<'SHARP'
namespace App.Migrations;

import Sharp.Data.MigrationBuilder;
import Sharp.Data.Migration;
import Sharp.Data.SystemLocks;
import Sharp.Jobs.Jobs;

public class M20261222130134_AddTables : Migration
{
    public override string id => "M20261222130134_AddTables";

    public override void down(MigrationBuilder schema)
    {
    }

    public override void up(MigrationBuilder schema)
    {
        SystemLocks.install(schema);
        Jobs.install(schema);
    }
}
SHARP,
]);
sharp_install($root);

[$output, $status] = sharp($root, 'database update');
$applied = array_filter(explode("\n", $output), fn ($line) => str_starts_with($line, 'Applied '));
echo implode(' ', $applied), " (exit $status)\n";

$database = new PDO("sqlite:$root/app.sqlite");
$tables = $database->query("SELECT name FROM sqlite_master WHERE name IN ('sharp_locks', 'sharp_jobs') ORDER BY name");
echo implode(' ', $tables->fetchAll(PDO::FETCH_COLUMN)), "\n";
$database = $tables = null;

remove_install($root);
remove_project($root);
?>
--EXPECT--
Applied M20261222130134_AddTables. (exit 0)
sharp_jobs sharp_locks
