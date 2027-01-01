--TEST--
entry(row).reload() reads a tracked row again into the same object, its loaded relation included, and the object counts as unchanged. A row that is gone, and a row the context doesn't track, throw, on each database
--EXTENSIONS--
pdo_sqlite
--CONFLICTS--
database
--FILE--
<?php
require __DIR__ . '/Container.inc';
require __DIR__ . '/query_project.inc';

$root = container_project('entry-reload', query_files(<<<'SHARP'
    namespace App.Data;

    import Sharp.Data.Database;
    import Sharp.CommandLine.Console;

    public class Queries
    {
        public Queries(private Database database, private Console console) {}

        public async void run()
        {
            const data = new AppData(this.database);
            const post = await data.posts.include(row => row.author).sortedBy(row => row.id).first();
            post.title = "mine";
            await this.database.execute("UPDATE posts SET title = 'theirs', author_id = (SELECT max(id) FROM users)");
            await data.entry(post).reload();
            const written = await data.saveChanges();
            this.console.writeLine(
                `${post.title} by ${post.author.email}, ${data.entry(post).state.name}, ${written} written`,
            );

            await this.database.execute("DELETE FROM posts");
            try {
                await data.entry(post).reload();
            } catch (InvalidOperationException gone) {
                this.console.writeLine(gone.getMessage());
            }
            try {
                data.entry(new User("loose@x.com", post.author.createdAt));
            } catch (InvalidOperationException loose) {
                this.console.writeLine(loose.getMessage());
            }
        }
    }
    SHARP));

use Sharp\Testing\BlockOn;

$reports = [];
foreach (query_connections() as $driver => $connect) {
    $database = $connect();
    query_tables($database, $driver);
    BlockOn::run($database->execute("INSERT INTO users (email, created_at) VALUES ('ada@x.com', '2026-01-01 00:00:00'), ('mia@x.com', '2026-01-01 00:00:00')"));
    BlockOn::run($database->execute("INSERT INTO posts (title, author_id) SELECT 'first', min(id) FROM users"));
    ob_start();
    BlockOn::run(new App\Data\Queries($database, new Sharp\CommandLine\SystemConsole())->run());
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
theirs by mia@x.com, Unchanged, 0 written
`Post` with key 1 is gone, so reload can't read it.
The context doesn't track this `User`. Read it, or add it first.
