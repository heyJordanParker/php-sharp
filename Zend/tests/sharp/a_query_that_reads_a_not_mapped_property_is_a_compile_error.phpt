--TEST--
A lambda of a query that reads a [NotMapped] property is a compile error, and so is [NotMapped] on a field
--FILE--
<?php
require __DIR__ . '/Container.inc';

try {
    compile_project('not-mapped-errors', CONTAINER_APP + install_library('vendor') + [
        'app/Data/Funnel.sharp' => <<<'SHARP'
            namespace App.Data;

            import Sharp.Data.Key;
            import Sharp.Data.NotMapped;
            import Sharp.Data.Table;

            [Table("funnels")]
            public class Funnel
            {
                [Key]
                public late int id { get; private set; }

                [NotMapped]
                public int totals { get; set; } = 0;

                [NotMapped]
                private int seen = 0;
            }
            SHARP,
        'app/Data/Funnels.sharp' => <<<'SHARP'
            namespace App.Data;

            import Sharp.Data.Database;

            public class Funnels
            {
                public Funnels(private Database database) {}

                public async List<Funnel> busy() => await this.database.from<Funnel>().filter(row => row.totals > 0).toList();
            }
            SHARP,
    ]);
} catch (RuntimeException $e) {
    $lines = preg_grep('/error - /', explode("\n", $e->getMessage()));
    $lines = preg_grep('/NotMapped/', $lines);
    $lines = array_map(fn ($line) => preg_replace('~^\S+?:\d+:\d+:~', '', $line), $lines);
    sort($lines);
    echo implode("\n", $lines), "\n";
}
?>
--EXPECT--
error - invalid-argument: `Funnel.totals` is in no table, because it is [NotMapped], so a query can't read it.
error - invalid-attribute-target: `[NotMapped]` goes on a property, and `Funnel.seen` is a field, which `Sharp.Data` doesn't map. Declare it with `{ get; set; }`.
