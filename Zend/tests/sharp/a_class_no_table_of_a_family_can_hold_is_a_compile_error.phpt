--TEST--
A class no table can hold in a family's table is a compile error: one with no key, one that names a table of its own, two with one key, and two properties of one column that differ in type
--FILE--
<?php
require __DIR__ . '/Container.inc';

$entity = fn (string $body): string => "namespace App.Data;\n\n$body\n";
try {
    compile_project('family-errors', CONTAINER_APP + install_library('vendor') + [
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
            }
            SHARP,
        'app/Data/Mailgun.sharp' => <<<'SHARP'
            namespace App.Data;

            public class Mailgun : Integration
            {
                public string limit { get; set; } = "";
            }
            SHARP,
        'app/Data/Stripe.sharp' => <<<'SHARP'
            namespace App.Data;

            [Key("stripe")]
            public class Stripe : Integration
            {
                public int limit { get; set; } = 0;
            }
            SHARP,
        'app/Data/Second.sharp' => <<<'SHARP'
            namespace App.Data;

            import Sharp.Data.Table;

            [Key("stripe")]
            [Table("seconds")]
            public class Second : Integration
            {
                public string limit { get; set; } = "";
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
            }
            SHARP,
    ]);
} catch (RuntimeException $e) {
    $lines = preg_grep('/error - /', explode("\n", $e->getMessage()));
    $lines = preg_grep('/key|table|column/', $lines);
    $lines = array_map(fn ($line) => preg_replace('~^\S+?:\d+:\d+:~', '', $line), $lines);
    sort($lines);
    echo implode("\n", $lines), "\n";
}
?>
--EXPECT--
error - invalid-struct: `Mailgun` is a class of the table `integrations` and has no key. Name it: [Key("mailgun")].
error - invalid-struct: `Second` and `Stripe` both have the key `stripe`. Each class of a table has its own.
error - invalid-struct: `Stripe` and `Second` both have the key `stripe`. Each class of a table has its own.
error - invalid-template-parameter: `Second.limit` is a `string` and `Stripe.limit` an `int`, in one column. Name another: [Column("…")].
error - invalid-template-parameter: `Second` names a table of its own, and `Integration` already names `integrations`. Remove one.
