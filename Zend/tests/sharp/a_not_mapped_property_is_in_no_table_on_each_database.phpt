--TEST--
A [NotMapped] property is in no column and in no statement: the app sets it on a row, writes the row, and reads the row back without it, on each database
--EXTENSIONS--
pdo_sqlite
--CONFLICTS--
database
--FILE--
<?php
require __DIR__ . '/Container.inc';
require __DIR__ . '/query_project.inc';

$files = query_files(<<<'SHARP'
    namespace App.Data;

    import Sharp.Data.Database;
    import Sharp.IO.Console;

    public class Queries
    {
        public Queries(private Database database, private Console console) {}

        public async void run()
        {
            const post = await this.database.from<Post>().include(row => row.author).first();
            this.console.writeLine(post.note ?? "no note");
            post.note = "held in memory";
            post.scores = [3, 4];
            post.title = "second";
            const written = await this.database.updateRow(post).execute();
            this.console.writeLine(`${written} written, ${post.note ?? "lost"}`);
        }
    }
    SHARP);
$post = array_key_first(array_filter($files, fn($source) => str_contains($source, 'class Post')));
$files[$post] = str_replace(
    ['import Sharp.Data.Key;', '[Key]'],
    [
        "import Sharp.Data.Key;\nimport Sharp.Data.NotMapped;",
        "[NotMapped]\n    public string? note { get; set; } = null;\n\n    [NotMapped]\n    public List<int>? scores { get; set; } = null;\n\n    [Key]",
    ],
    $files[$post],
);
$root = container_project('not-mapped', $files);

use Sharp\Testing\BlockOn;

$reports = [];
foreach (query_connections() as $driver => $connect) {
    $database = $connect();
    query_tables($database, $driver);
    BlockOn::run($database->execute("INSERT INTO users (email, created_at) VALUES ('ada@x.com', '2026-01-01 00:00:00')"));
    BlockOn::run($database->execute("INSERT INTO posts (title, author_id) SELECT 'first', min(id) FROM users"));
    ob_start();
    BlockOn::run(new App\Data\Queries($database, new Sharp\IO\SystemConsole())->run());
    $reports[$driver] = ob_get_clean();
}
echo reset($reports);
foreach ($reports as $driver => $report) {
    if ($report !== reset($reports)) {
        echo "$driver differs:\n$report";
    }
}
remove_project($root);
?>
--EXPECT--
no note
1 written, held in memory
