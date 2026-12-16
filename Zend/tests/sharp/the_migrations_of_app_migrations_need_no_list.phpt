--TEST--
The compiler binds List<Migration> to the classes of app/Migrations/ in name order, so the Migrations service applies each without a list its module writes
--EXTENSIONS--
pdo_sqlite
--FILE--
<?php
require __DIR__ . '/Container.inc';

$root = compile_project('migrations-folder', install_library('vendor') + [
    'composer.json' => '{"type": "project", "autoload": {"psr-4": {"App\\\\": "app/"}}}' . "\n",
    'mago.toml' => "[source]\npaths = [\"app\"]\nincludes = [\"vendor\"]\n",
    'app/Module.sharp' => <<<'SHARP'
        namespace App;

        import Sharp.Data.Database;
        import Sharp.Data.Migration;
        import Sharp.Data.Migrations;
        import Sharp.Data.SystemSqliteDatabase;
        import Sharp.IO.Console;

        module
        {
            singleton Database = new SystemSqliteDatabase(":memory:");
            transient Migrations(Database database, Console console, List<Migration> all) =
                new Migrations(database, console, all);
            transient Commands = Commands;
        }
        SHARP,
    'app/Commands.sharp' => <<<'SHARP'
        namespace App;

        import Sharp.Data.MigrateOptions;
        import Sharp.Data.Migrations;
        import Sharp.System.ExitCode;

        public class Commands
        {
            public Commands(private Migrations migrations) { }

            public async ExitCode main() => await this.migrations.migrate(new MigrateOptions());
        }
        SHARP,
    'app/Migrations/M20261213000002_AddTotal.sharp' => <<<'SHARP'
        namespace App.Migrations;

        import Sharp.Data.MigrationBuilder;
        import Sharp.Data.Migration;

        public class M20261213000002_AddTotal : Migration
        {
            public override string id => "M20261213000002_AddTotal";

            public override void down(MigrationBuilder schema)
            {
            }

            public override void up(MigrationBuilder schema)
            {
                schema.sql("ALTER TABLE orders ADD COLUMN total INTEGER");
            }
        }
        SHARP,
    'app/Migrations/M20261213000001_CreateOrders.sharp' => <<<'SHARP'
        namespace App.Migrations;

        import Sharp.Data.MigrationBuilder;
        import Sharp.Data.Migration;

        public class M20261213000001_CreateOrders : Migration
        {
            public override string id => "M20261213000001_CreateOrders";

            public override void down(MigrationBuilder schema)
            {
            }

            public override void up(MigrationBuilder schema)
            {
                schema.sql("CREATE TABLE orders (id INTEGER PRIMARY KEY)");
            }
        }
        SHARP,
]);
container_load($root);

$container = new Sharp\Container();
echo Sharp\Internal\drive($container->get('App\Commands')->main())->code, "\n";
remove_project($root);
?>
--EXPECT--
Applied M20261213000001_CreateOrders.
Applied M20261213000002_AddTotal.
0
