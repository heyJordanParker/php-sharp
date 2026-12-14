--TEST--
A DbContext set of a class that has no table, no key, a key that is not late, a property no column holds, or a foreign key of the wrong type or on a plain property is a compile error that says what to write
--FILE--
<?php
require __DIR__ . '/Container.inc';

$model = fn (string $name, string $attributes, string $members) => [
    "app/Data/$name.sharp" => <<<SHARP
        namespace App.Data;

        import Sharp.Data.ForeignKey;
        import Sharp.Data.Key;
        import Sharp.Data.Table;

        $attributes
        public class $name
        {
            public $name(public string email { get; set; }) { }

            $members
        }
        SHARP,
];
$files = $model('NoTable', '', '[Key] public late int id { get; private set; }')
    + $model('NoKey', '[Table("no_keys")]', '')
    + $model('EagerKey', '[Table("eager_keys")]', '[Key] public int id { get; private set; } = 0;')
    + $model('Tagged', '[Table("taggeds")]', '[Key] public late int id { get; private set; } public Function<int()> tags { get; set; } = () => 1;')
    + $model('Owner', '[Table("owners")]', '[Key] public late int id { get; private set; }')
    + $model('Child', '[Table("children")]', '[Key] public late int id { get; private set; } public late int? ownerId { get; set; } [ForeignKey(nameof(Child.ownerId))] public required late Owner owner { get; set; } [ForeignKey(nameof(Child.email))] public late string label { get; set; }')
    + [
        'app/Data/AppData.sharp' => <<<'SHARP'
            namespace App.Data;

            import Sharp.Data.Database;
            import Sharp.Data.DbContext;
            import Sharp.Data.DbSet;

            public class AppData : DbContext
            {
                public AppData(Database database) : super(database) { }

                public DbSet<NoTable> noTables => this.set<NoTable>();
                public DbSet<NoKey> noKeys => this.set<NoKey>();
                public DbSet<EagerKey> eagerKeys => this.set<EagerKey>();
                public DbSet<Tagged> taggeds => this.set<Tagged>();
                public DbSet<Child> children => this.set<Child>();
            }
            SHARP,
    ];
try {
    compile_project('entity-errors', CONTAINER_APP + $files + install_library('vendor') + [
        'mago.toml' => "[source]\npaths = [\"app\"]\nincludes = [\"vendor\"]\n",
    ]);
    echo "compiled\n";
} catch (RuntimeException $e) {
    foreach (preg_grep('/error - /', explode("\n", $e->getMessage())) as $line) {
        echo preg_replace('~^\S+?:\d+:\d+:~', '', $line), "\n";
    }
}
remove_project(sys_get_temp_dir() . '/sharp-test-entity-errors-' . getmypid());
?>
--EXPECT--
error - invalid-template-parameter: `NoTable` has no `[Table]`. Name its table: `[Table("notables")]`.
error - invalid-template-parameter: `NoKey` has no key. Mark it: `[Key]` on `public late int id { get; private set; }`.
error - invalid-template-parameter: `EagerKey.id` is the key and isn't `late`. Declare it `public late int id { get; private set; }`, which `saveChanges` fills.
error - invalid-template-parameter: `Tagged.tags` is a `Function`, which no column holds.
error - invalid-template-parameter: `Child.ownerId` is an `int?`, and `Owner`'s key is an `int`. A foreign key has its key's type.
error - invalid-template-parameter: `[ForeignKey]` goes on a `late` relation to an entity. `Child.label` is a `string`.
