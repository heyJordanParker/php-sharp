--TEST--
The migrations scaffolder writes one table for a family of classes, with the tag's column and each class's columns, which another class's row leaves null, and a second run finds no change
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
                .add(name, "20261225000000", [typeof(Platforms)]$snapshot);
    }
    SHARP;
$root = container_project('family-migration', [
    'app/Data/Integration.sharp' => <<<'SHARP'
        namespace App.Data;

        import Sharp.Data.Key;
        import Sharp.Data.Table;

        [Table("integrations")]
        [Tag("type")]
        public abstract class Integration
        {
            [Key]
            public late int id { get; private set; }

            public string name { get; set; } = "";
        }
        SHARP,
    'app/Data/StripeIntegration.sharp' => <<<'SHARP'
        namespace App.Data;

        [Key("stripe")]
        public class StripeIntegration : Integration
        {
            public string account { get; set; } = "";
        }
        SHARP,
    'app/Data/MailgunIntegration.sharp' => <<<'SHARP'
        namespace App.Data;

        [Key("mailgun")]
        public class MailgunIntegration : Integration
        {
            public string domain { get; set; } = "";
            public int sent { get; set; } = 0;
        }
        SHARP,
    'app/Data/Platforms.sharp' => <<<'SHARP'
        namespace App.Data;

        import Sharp.Data.Database;
        import Sharp.Data.DbContext;
        import Sharp.Data.DbSet;

        public class Platforms : DbContext
        {
            public Platforms(Database database) : super(database) {}

            public DbSet<Integration> integrations => this.set<Integration>();
            public DbSet<StripeIntegration> stripes => this.set<StripeIntegration>();
            public DbSet<MailgunIntegration> mailguns => this.set<MailgunIntegration>();
        }
        SHARP,
    'app/Data/Queries.sharp' => $scaffold('Queries', ''),
]);
$files = new Sharp\Testing\FakeFiles();
$add = function (string $class, string $name) use ($files): void {
    $scaffold = new $class($files, new Sharp\CommandLine\SystemConsole());
    Sharp\Internal\drive($scaffold->add($name));
};
$add('App\Data\Queries', 'Platforms');
$migration = Sharp\Internal\drive($files->read('app/Migrations/M20261225000000_Platforms.sharp'));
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
Created app/Migrations/M20261225000000_Platforms.sharp.
schema.createTable("integrations", (TableBuilder table) => {
table.column<int>("id", generated: true);
table.column<string>("name");
table.column<string?>("domain");
table.column<int?>("sent");
table.column<string?>("account");
table.column<string>("type");
No changes: the model matches app/Migrations/ModelSnapshot.sharp.
