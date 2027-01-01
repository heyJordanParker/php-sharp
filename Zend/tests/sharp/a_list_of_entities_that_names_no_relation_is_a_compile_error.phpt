--TEST--
A List of entities with no [InverseProperty], [UsingEntity] or [ToJson], or with one that names no relation it can read, is a compile error that says what to write, also on an entity only another one reaches
--FILE--
<?php
require __DIR__ . '/Container.inc';

$model = fn (string $name, string $members, string $constructor = '') => [
    "app/Data/$name.sharp" => <<<SHARP
        namespace App.Data;

        import Sharp.Data.ForeignKey;
        import Sharp.Data.InverseProperty;
        import Sharp.Data.Key;
        import Sharp.Data.Table;
        import Sharp.Data.UsingEntity;

        [Table("{$name}s")]
        public class $name
        {
            $constructor

            [Key]
            public late int id { get; private set; }

            $members
        }
        SHARP,
];
$reference = fn (string $to) => "public late int {$to}Id { get; set; } [ForeignKey(\"{$to}Id\")] public late " . ucfirst($to) . " $to { get; set; }";
$files = $model('Post', implode("\n", [
    'public late List<Label> labels { get; set; }',
    'public late List<Comment> comments { get; set; }',
    '[InverseProperty("text")] public late List<Comment> texts { get; set; }',
    '[UsingEntity(typeof(Plain))] public late List<Label> plain { get; set; }',
    '[UsingEntity(typeof(Half))] public late List<Label> half { get; set; }',
    '[UsingEntity(typeof(Made))] public late List<Label> made { get; set; }',
    '[UsingEntity(typeof(Half))] [InverseProperty("post")] public late List<Label> both { get; set; }',
    '[UsingEntity(typeof(Half))] public late string title { get; set; }',
    '[UsingEntity(typeof(Half))] public late List<Post> related { get; set; }',
]))
    + $model('Label', 'public late List<Post> posts { get; set; }')
    + $model('Comment', 'public late string text { get; set; } ' . $reference('post'))
    + $model('Half', $reference('post'))
    + $model('Made', $reference('post') . ' ' . $reference('label'), 'public Made(public string note { get; set; }) { }')
    + [
        'app/Data/Plain.sharp' => <<<'SHARP'
            namespace App.Data;

            public class Plain {}
            SHARP,
        'app/Data/AppData.sharp' => <<<'SHARP'
            namespace App.Data;

            import Sharp.Data.Database;
            import Sharp.Data.DbContext;
            import Sharp.Data.DbSet;

            public class AppData : DbContext
            {
                public AppData(Database database) : super(database) { }

                public DbSet<Post> posts => this.set<Post>();
            }
            SHARP,
    ];
try {
    compile_project('list-errors', CONTAINER_APP + $files + install_library('vendor') + [
    ]);
    echo "compiled\n";
} catch (RuntimeException $e) {
    foreach (preg_grep('/error - /', explode("\n", $e->getMessage())) as $line) {
        echo preg_replace('~^\S+?:\d+:\d+:~', '', $line), "\n";
    }
}
remove_project(sys_get_temp_dir() . '/sharp-test-list-errors-' . getmypid());
?>
--EXPECT--
error - invalid-template-parameter: `Post.comments` is a `List<Comment>` that names no relation. Declare `[InverseProperty]` where each `Comment` points at one `Post`, `[UsingEntity(typeof(…))]` for many to many, or `[ToJson]` to store it in a column.
error - invalid-template-parameter: `[UsingEntity]` of `Post.plain` names `Plain`, which has no `[Table]`.
error - invalid-template-parameter: `Half` needs one reference to `Label` with a `[ForeignKey]` for `Post.half`, and has none.
error - invalid-template-parameter: `Post.both` names `[InverseProperty]` and `[UsingEntity]`. Keep one.
error - invalid-template-parameter: `[UsingEntity]` goes on a `List` of entities, and `Post.title` is a `string`.
error - invalid-template-parameter: `Post.labels` is a `List<Label>` that names no relation. Declare `[InverseProperty]` where each `Label` points at one `Post`, `[UsingEntity(typeof(…))]` for many to many, or `[ToJson]` to store it in a column.
error - invalid-template-parameter: `[InverseProperty]` of `Post.texts` names `Comment.text`, which is no reference to `Post` with a `[ForeignKey]`.
error - invalid-template-parameter: `Post.related` is many to many between rows of one table, whose two references of `Half` can't be told apart. Declare `[InverseProperty]` lists of `Half`.
error - invalid-template-parameter: `Made`'s constructor requires `note`, and `saveChanges` creates its rows with no arguments. Give it a default.
error - invalid-template-parameter: `Label.posts` is a `List<Post>` that names no relation. Declare `[InverseProperty]` where each `Post` points at one `Label`, `[UsingEntity(typeof(…))]` for many to many, or `[ToJson]` to store it in a column.
