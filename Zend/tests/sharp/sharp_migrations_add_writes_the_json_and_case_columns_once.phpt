--TEST--
The migrations scaffolder writes a column of JSON for each [ToJson] property and the columns of a family's tag and fields, and a second run finds no change
--EXTENSIONS--
pdo_sqlite
--FILE--
<?php
require __DIR__ . '/Container.inc';
require __DIR__ . '/shop_project.inc';

$scaffold = fn (string $class, string $snapshot, string $import = ''): string => <<<SHARP
    namespace App.Data;

    import Sharp.Data.MigrationsScaffolder;
    import Sharp.IO.Console;
    import Sharp.IO.Files;
    import Sharp.System.ExitCode;
    $import

    public class $class
    {
        public $class(private Files files, private Console console) {}

        public async ExitCode add(string name) =>
            await new MigrationsScaffolder(this.files, this.console)
                .add(name, "20261225000000", [typeof(Customer), typeof(Order), typeof(OrderLine), typeof(Product), typeof(Account)]$snapshot);
    }
    SHARP;
$root = container_project('migration-columns', shop_files($scaffold('Queries', '')));
$files = new Sharp\Testing\FakeFiles();
$add = function (string $class, string $name) use ($files): void {
    $scaffold = new $class($files, new Sharp\IO\SystemConsole());
    Sharp\Internal\drive($scaffold->add($name));
};
$add('App\Data\Queries', 'Shop');
$migration = Sharp\Internal\drive($files->read('app/Migrations/M20261225000000_Shop.sharp'));
echo implode("\n", array_map('trim', preg_grep('/"(labels|details|status|status_plan|paused_until)"/', explode("\n", $migration)))), "\n";
mkdir("$root/app/Migrations", recursive: true);
file_put_contents(
    "$root/app/Migrations/ModelSnapshot.sharp",
    Sharp\Internal\drive($files->read('app/Migrations/ModelSnapshot.sharp')),
);
file_put_contents(
    "$root/app/Data/Again.sharp",
    $scaffold('Again', ', new ModelSnapshot().build', 'import App.Migrations.ModelSnapshot;'),
);
run_mago($root);
$add('App\Data\Again', 'Again');
remove_project($root);
?>
--EXPECT--
Created app/Migrations/M20261225000000_Shop.sharp.
table.column<JsonValue>("labels");
table.column<JsonValue>("details");
table.column<string>("status");
table.column<string?>("status_plan");
table.column<Instant?>("paused_until");
No changes: the model matches app/Migrations/ModelSnapshot.sharp.
