--TEST--
A column whose type argument is no type a database column holds is a compile error that names the call and the column types
--FILE--
<?php
require __DIR__ . '/Container.inc';

try {
    compile_project('migration-column-type', CONTAINER_APP + install_library('vendor') + [
        'mago.toml' => "[source]\npaths = [\"app\"]\nincludes = [\"vendor\"]\n",
        'app/Migrations/M20261214180000_CreateNotes.sharp' => <<<'SHARP'
            namespace App.Migrations;

            import Sharp.Data.Migration;
            import Sharp.Data.MigrationBuilder;
            import Sharp.Data.TableBuilder;

            public class M20261214180000_CreateNotes : Migration
            {
                public override string id => "M20261214180000_CreateNotes";

                public override void up(MigrationBuilder schema)
                {
                    schema.createTable("notes", (TableBuilder table) => {
                        table.column<Map<string, int>>("x");
                    });
                    schema.addColumn<List<int>>("notes", "y");
                }

                public override void down(MigrationBuilder schema)
                {
                    schema.dropTable("notes");
                }
            }
            SHARP,
    ]);
} catch (RuntimeException $e) {
    foreach (preg_grep('/error - /', explode("\n", $e->getMessage())) as $line) {
        echo preg_replace('~^\S+?:\d+:\d+:~', '', $line), "\n";
    }
}
?>
--EXPECT--
error - invalid-template-parameter: `TableBuilder.column<T>` takes a column type: int, float, bool, string, Instant, Date, Decimal or a backed enum, each with `?`. `Map<string, int>` is none of them.
error - invalid-template-parameter: `MigrationBuilder.addColumn<T>` takes a column type: int, float, bool, string, Instant, Date, Decimal or a backed enum, each with `?`. `List<int>` is none of them.
