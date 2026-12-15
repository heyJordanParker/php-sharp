--TEST--
sharp database update <id> runs down of each applied migration after <id>, newest first, deletes its row, and prints Reverted <id>.
--EXTENSIONS--
pdo_sqlite
--FILE--
<?php
require __DIR__ . '/sharp_run.inc';

$migration = fn (string $id, string $up, string $down) => <<<SHARP
namespace App.Migrations;

import Sharp.Data.Migration;
import Sharp.Data.MigrationBuilder;
import Sharp.Data.TableBuilder;

public class $id : Migration
{
    public override string id => "$id";

    public override void up(MigrationBuilder schema)
    {
        $up
    }

    public override void down(MigrationBuilder schema)
    {
        $down
    }
}
SHARP;
$root = program_project('sharp-database-update-id', 'vendor', [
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
    'app/Migrations/M20261214190000_CreatePosts.sharp' => $migration(
        'M20261214190000_CreatePosts',
        'schema.createTable("posts", (TableBuilder table) => { table.column<int>("id", generated: true); table.column<string>("title"); table.primaryKey(["id"]); });',
        'schema.dropTable("posts");',
    ),
    'app/Migrations/M20261214200000_AddSlug.sharp' => $migration(
        'M20261214200000_AddSlug',
        'schema.addColumn<string?>("posts", "slug");',
        'schema.dropColumn("posts", "slug");',
    ),
]);
sharp_install($root);

$columns = fn () => implode(',', array_column((new PDO("sqlite:$root/app.sqlite"))->query('PRAGMA table_info(posts)')->fetchAll(PDO::FETCH_ASSOC), 'name'));
$rows = fn () => implode(',', (new PDO("sqlite:$root/app.sqlite"))->query('SELECT id FROM sharp_migrations ORDER BY id')->fetchAll(PDO::FETCH_COLUMN));
foreach (['database update', 'database update M20261214190000_CreatePosts', 'database update M20261214200000_AddSlug', 'database update M1_Nope', 'database update "a b"'] as $command) {
    [$output, $status] = sharp($root, $command);
    echo "$command: ", implode(' | ', array_filter(explode("\n", $output), fn ($line) => preg_match('/^(Applied|Reverted|No migration|error)/', $line))), " (exit $status); posts: ", $columns(), '; recorded: ', $rows(), "\n";
}

remove_install($root);
remove_project($root);
?>
--EXPECT--
database update: Applied M20261214190000_CreatePosts. | Applied M20261214200000_AddSlug. (exit 0); posts: id,title,slug; recorded: M20261214190000_CreatePosts,M20261214200000_AddSlug
database update M20261214190000_CreatePosts: Reverted M20261214200000_AddSlug. (exit 0); posts: id,title; recorded: M20261214190000_CreatePosts
database update M20261214200000_AddSlug: Applied M20261214200000_AddSlug. (exit 0); posts: id,title,slug; recorded: M20261214190000_CreatePosts,M20261214200000_AddSlug
database update M1_Nope: No migration has the id M1_Nope. (exit 1); posts: id,title,slug; recorded: M20261214190000_CreatePosts,M20261214200000_AddSlug
database update "a b": error: `a b` is no migration id: an id holds letters, digits and `_`. (exit 1); posts: id,title,slug; recorded: M20261214190000_CreatePosts,M20261214200000_AddSlug
