--TEST--
DbTransactionInterceptor.committing runs in the transaction of a write, with the rows it changed. It may write more rows, and a throw from it leaves nothing, on each database
--EXTENSIONS--
pdo_sqlite
--CONFLICTS--
database
--FILE--
<?php
require __DIR__ . '/Container.inc';
require __DIR__ . '/query_project.inc';

$root = container_project('saved-changes', query_files(<<<'SHARP'
    namespace App.Data;

    import Sharp.Data.Database;
    import Sharp.IO.Console;

    public class Queries
    {
        public Queries(private Database database, private Console console) {}

        public async void run()
        {
            const post = await this.database.from<Post>().sortedBy(row => row.id).first();
            post.title = "second";
            this.console.writeLine(`${await this.database.updateRow(post).execute()} written`);
            await this.log();

            post.title = "refused";
            try {
                await this.database.updateRow(post).execute();
            } catch (InvalidOperationException refused) {
                this.console.writeLine(refused.getMessage());
            }
            await this.log();
        }

        private async void log()
        {
            this.console.writeLine(
                await this.database.scalar("SELECT title FROM posts ORDER BY id") as string ?? "none",
            );
            for (const row of await this.database.query("SELECT text FROM comments ORDER BY id")) {
                for (const value of row.values()) {
                    this.console.writeLine(value as string ?? "");
                }
            }
        }
    }
    SHARP) + [
    'app/Data/Seen.sharp' => <<<'SHARP'
        namespace App.Data;

        import Sharp.Data.Database;
        import Sharp.Data.DbTransactionInterceptor;
        import Sharp.Data.TransactionChanges;

        public class Seen : DbTransactionInterceptor
        {
            public async void committing(Database database, TransactionChanges changes)
            {
                for (const change of changes.entries<Post>()) {
                    const post = change.after;
                    if (post == null) {
                        continue;
                    }
                    const stored =
                        await database.scalar("SELECT title FROM posts ORDER BY id") as string ?? "none";
                    await database.execute(
                        "INSERT INTO comments (author_id, text) VALUES (?, ?)",
                        [post.authorId, `saw ${stored} ${change.kind.name}`],
                    );
                    if (post.title.startsWith("refused")) {
                        throw new InvalidOperationException("the rule refuses it");
                    }
                    if (!post.title.endsWith("!")) {
                        post.title = `${post.title}!`;
                        await database.updateRow(post).execute();
                    }
                }
            }
        }
        SHARP,
]);

use Sharp\Testing\BlockOn;

$reports = [];
foreach (query_connections(committing: [new App\Data\Seen()]) as $driver => $connect) {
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
1 written
second!
saw second Update
the rule refuses it
second!
saw second Update
