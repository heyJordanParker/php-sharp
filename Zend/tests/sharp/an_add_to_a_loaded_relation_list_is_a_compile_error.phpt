--TEST--
shelf.volumes.add(v) on a loaded one-to-many list is a compile error, since the list is read-only and a row is written through the database
--FILE--
<?php
require __DIR__ . '/Container.inc';

$entity = fn (string $name, string $imports, string $members) => [
    "app/Data/$name.sharp" => <<<SHARP
        namespace App.Data;

        $imports
        import Sharp.Data.Key;
        import Sharp.Data.Table;

        [Table("{$name}s")]
        public class $name
        {
            [Key]
            public late int id { get; private set; }

            $members
        }
        SHARP,
];
$files = $entity('Shelf', 'import Sharp.Data.InverseProperty;', '[InverseProperty("shelf")] public late List<Volume> volumes { get; }')
    + $entity('Volume', 'import Sharp.Data.ForeignKey;', 'public late int shelfId { get; set; } [ForeignKey("shelfId")] public late Shelf shelf { get; set; }')
    + [
        'app/Data/Library.sharp' => <<<'SHARP'
            namespace App.Data;

            import Sharp.Data.Database;

            public class Library
            {
                public Library(private Database database) {}

                public async void add(Volume volume)
                {
                    const shelf = await this.database.from<Shelf>().include(row => row.volumes).first();
                    shelf.volumes.add(volume);
                }
            }
            SHARP,
    ];
try {
    compile_project('list-add', CONTAINER_APP + $files + install_library('vendor'));
    echo "compiled\n";
} catch (RuntimeException $e) {
    foreach (preg_grep('/error - /', explode("\n", $e->getMessage())) as $line) {
        echo preg_replace('~^\S+?:\d+:\d+:~', '', $line), "\n";
    }
}
remove_project(sys_get_temp_dir() . '/sharp-test-list-add-' . getmypid());
?>
--EXPECT--
error - invalid-property-write: Cannot initialize readonly property `Shelf.volumes` from within `Library`.
