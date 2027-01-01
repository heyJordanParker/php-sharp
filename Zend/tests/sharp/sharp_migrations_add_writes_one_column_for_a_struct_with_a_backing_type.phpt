--TEST--
The migrations scaffolder writes one column, of the backing type, for each property of a struct with a backing type, as a key the database fills in and as a foreign key, and a second run finds no change
--EXTENSIONS--
pdo_sqlite
--FILE--
<?php
require __DIR__ . '/Container.inc';

$scaffold = fn (string $class, string $snapshot, string $import = ''): string => <<<SHARP
    namespace App.Data;

    import Sharp.Data.MigrationsScaffolder;
    import Sharp.CommandLine.Console;
    import Sharp.IO.Files;
    import Sharp.CommandLine.ExitCode;
    $import

    public class $class
    {
        public $class(private Files files, private Console console) {}

        public async ExitCode add(string name) =>
            await new MigrationsScaffolder(this.files, this.console)
                .add(name, "20261225000000", [typeof(Sites)]$snapshot);
    }
    SHARP;
$root = container_project('backed-migration', [
    'app/Data/Id.sharp' => <<<'SHARP'
        namespace App.Data;

        public struct Id<T> : int { }
        SHARP,
    'app/Data/Email.sharp' => <<<'SHARP'
        namespace App.Data;

        public struct Email : string { }
        SHARP,
    'app/Data/Domain.sharp' => <<<'SHARP'
        namespace App.Data;

        import Sharp.Data.Key;
        import Sharp.Data.Table;

        [Table("domains")]
        public class Domain
        {
            public Email owner { get; set; } = new Email("");
            public Email? backup { get; set; } = null;

            [Key]
            public late Id<Domain> id { get; private set; }
        }
        SHARP,
    'app/Data/Page.sharp' => <<<'SHARP'
        namespace App.Data;

        import Sharp.Data.ComputedColumnSql;
        import Sharp.Data.ForeignKey;
        import Sharp.Data.Key;
        import Sharp.Data.Table;

        [Table("pages")]
        public class Page
        {
            public string title { get; set; } = "";

            [ComputedColumnSql("length(\"title\")")]
            public late int size { get; private set; }

            [Key]
            public late int id { get; private set; }

            public late Id<Domain> domainId { get; private set; }

            [ForeignKey(nameof(Page.domainId))]
            public late Domain domain { get; set; }
        }
        SHARP,
    'app/Data/Sites.sharp' => <<<'SHARP'
        namespace App.Data;

        import Sharp.Data.Database;
        import Sharp.Data.DbContext;
        import Sharp.Data.DbSet;

        public class Sites : DbContext
        {
            public Sites(Database database) : super(database) {}

            public DbSet<Domain> domains => this.set<Domain>();
            public DbSet<Page> pages => this.set<Page>();
        }
        SHARP,
    'app/Data/Queries.sharp' => $scaffold('Queries', ''),
]);
$files = new Sharp\Testing\FakeFiles();
$add = function (string $class, string $name) use ($files): void {
    $scaffold = new $class($files, new Sharp\CommandLine\SystemConsole());
    Sharp\Internal\drive($scaffold->add($name));
};
$add('App\Data\Queries', 'Sites');
$migration = Sharp\Internal\drive($files->read('app/Migrations/M20261225000000_Sites.sharp'));
echo implode("\n", array_map('trim', preg_grep('/createTable|table\.column/', explode("\n", $migration)))), "\n";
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
Created app/Migrations/M20261225000000_Sites.sharp.
schema.createTable("domains", (TableBuilder table) => {
table.column<string>("owner");
table.column<string?>("backup");
table.column<int>("id", generated: true);
schema.createTable("pages", (TableBuilder table) => {
table.column<string>("title");
table.column<int>("size", computedSql: "length(\"title\")");
table.column<int>("id", generated: true);
table.column<int>("domainId");
No changes: the model matches app/Migrations/ModelSnapshot.sharp.
