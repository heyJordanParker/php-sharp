--TEST--
An entity with a List<string> or a Map property and no [ToJson] is a compile error that names [ToJson], and a query filter named by no enum case is one too
--FILE--
<?php
require __DIR__ . '/Container.inc';
require __DIR__ . '/query_project.inc';

try {
    compile_project('unstored-collection', CONTAINER_APP + [
        'app/Data/Note.sharp' => <<<'SHARP'
            namespace App.Data;

            import Sharp.Data.Key;
            import Sharp.Data.Table;

            [Table("notes")]
            public class Note
            {
                public Note(
                    public List<string> labels { get; set; },
                    public Map<string, int>? counts { get; set; } = null,
                ) {}

                [Key]
                public late int id { get; private set; }
            }
            SHARP,
        'app/Data/NoteData.sharp' => <<<'SHARP'
            namespace App.Data;

            import Sharp.Data.Database;
            import Sharp.Data.DbContext;
            import Sharp.Data.DbSet;
            import Sharp.Data.ModelBuilder;

            public class NoteData : DbContext
            {
                public NoteData(Database database) : super(database) {}

                public DbSet<Note> notes => this.set<Note>();

                protected override void onModelCreating(ModelBuilder model)
                {
                    model.entity<Note>().hasQueryFilter(new InvalidOperationException("numbered"), note => note.id > 0);
                }
            }
            SHARP,
    ] + install_library('vendor'));
    echo "compiled\n";
} catch (RuntimeException $e) {
    foreach (preg_grep('/error - /', explode("\n", $e->getMessage())) as $line) {
        echo preg_replace('~^\S+?:\d+:\d+:~', '', $line), "\n";
    }
}
remove_project(sys_get_temp_dir() . '/sharp-test-unstored-collection-' . getmypid());
?>
--EXPECT--
error - invalid-template-parameter: `Note.counts` is a `Map<string, int>`, which no column holds. Store it as JSON: [ToJson].
error - invalid-template-parameter: `Note.labels` is a `List<string>`, which no column holds. Store it as JSON: [ToJson].
error - invalid-template-parameter: `hasQueryFilter` names a filter by a case of an enum, so `ignoreQueryFilters` can name it too. `InvalidOperationException` is none.
