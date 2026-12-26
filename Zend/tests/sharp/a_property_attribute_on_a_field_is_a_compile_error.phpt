--TEST--
An attribute of Sharp.Data that describes a column, written on a field, is a compile error that says to declare a property
--FILE--
<?php
require __DIR__ . '/Container.inc';

try {
    compile_project('field-attributes', CONTAINER_APP + [
        'app/Visit.sharp' => <<<'SHARP'
            namespace App;

            import Sharp.Data.Column;
            import Sharp.Data.Key;
            import Sharp.Data.Table;
            import Sharp.Data.ToJson;

            [Table("visits")]
            public class Visit
            {
                [Key]
                private late int id;

                [Column("seen_at")]
                private string seen = "";

                [ToJson]
                private List<string> labels = [];

                public string text() => `${this.id} ${this.seen} ${this.labels.count()}`;
            }
            SHARP,
    ] + install_library('vendor'));
    echo "compiled\n";
} catch (RuntimeException $e) {
    foreach (preg_grep('/invalid-attribute-target/', explode("\n", $e->getMessage())) as $line) {
        echo preg_replace('~^\S+?:\d+:\d+:~', '', $line), "\n";
    }
}
remove_project(sys_get_temp_dir() . '/sharp-test-field-attributes-' . getmypid());
?>
--EXPECT--
error - invalid-attribute-target: `[Key]` goes on a property, and `Visit.id` is a field, which `Sharp.Data` doesn't map. Declare it with `{ get; set; }`.
error - invalid-attribute-target: `[Column]` goes on a property, and `Visit.seen` is a field, which `Sharp.Data` doesn't map. Declare it with `{ get; set; }`.
error - invalid-attribute-target: `[ToJson]` goes on a property, and `Visit.labels` is a field, which `Sharp.Data` doesn't map. Declare it with `{ get; set; }`.
