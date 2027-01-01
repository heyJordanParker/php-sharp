--TEST--
A transaction runs at the isolation it asks for and refuses another inside it. readTransaction reads one moment, refuses writes and transactions, and takes a body of any effect, on each database
--EXTENSIONS--
pdo_sqlite
--CONFLICTS--
database
--FILE--
<?php
require __DIR__ . '/Container.inc';
require __DIR__ . '/query_project.inc';

$root = container_project('isolation', query_files(<<<'SHARP'
    namespace App.Data;

    import Sharp.Data.Database;
    import Sharp.Data.IsolationLevel;
    import Sharp.CommandLine.Console;

    public class Queries
    {
        public Queries(private Database database, private Console console) {}

        public async void run()
        {
            const committed = await this.database.transaction(
                async () => {
                    await this.database.transaction(() => this.title());

                    return [
                        await this.refused(
                            () => this.database.transaction(() => this.title(), IsolationLevel.Serializable),
                        ),
                        await this.refused(() => this.database.readTransaction(() => this.title())),
                    ];
                },
                IsolationLevel.ReadCommitted,
            );
            for (const line of committed) {
                this.console.writeLine(line);
            }
            this.console.writeLine(
                await this.database.transaction(() => this.database.readTransaction(() => this.title())),
            );
            await this.database.readTransaction(async () => {
                this.console.writeLine(await this.database.readTransaction(() => this.title()));
                this.console.writeLine(await this.refused(() => this.database.execute("DELETE FROM posts")));
                this.console.writeLine(await this.refused(() => this.database.transaction(() => this.title())));
                const data = new Blog(this.database);
                const post = await data.posts.sortedBy(row => row.id).first();
                post.title = "changed";
                this.console.writeLine(await this.refused(() => data.saveChanges()));
            });
            await this.database.transaction(() => this.database.execute("UPDATE posts SET title = 'written after'"));
            this.console.writeLine(await this.title());
        }

        public async void moment(Database other)
        {
            await this.database.readTransaction(async () => {
                this.console.writeLine(await this.title());
                await other.execute("UPDATE posts SET title = 'from another connection'");
                this.console.writeLine(await this.title());
            });
            this.console.writeLine(await this.title());
        }

        private async string title() =>
            await this.database.scalar("SELECT title FROM posts ORDER BY id") as string ?? "none";

        private async string refused<T>(Function<Async<T>()> call)
        {
            try {
                await call();

                return "allowed";
            } catch (InvalidOperationException refused) {
                return refused.getMessage();
            }
        }
    }
    SHARP) + [
    'app/Data/Blog.sharp' => <<<'SHARP'
        namespace App.Data;

        import Sharp.Data.Database;
        import Sharp.Data.DbContext;
        import Sharp.Data.DbSet;

        public class Blog : DbContext
        {
            public Blog(Database database) : super(database) {}

            public DbSet<User> users => this.set<User>();
            public DbSet<Post> posts => this.set<Post>();
        }
        SHARP,
]);

use Sharp\Testing\BlockOn;

$reports = [];
$moments = [];
foreach (query_connections() as $driver => $connect) {
    $database = $connect();
    query_tables($database, $driver);
    BlockOn::run($database->execute("INSERT INTO users (email, created_at) VALUES ('ada@x.com', '2026-01-01 00:00:00')"));
    BlockOn::run($database->execute("INSERT INTO posts (title, author_id) SELECT 'first', min(id) FROM users"));
    $queries = new App\Data\Queries($database, new Sharp\CommandLine\SystemConsole());
    ob_start();
    BlockOn::run($queries->run());
    $reports[$driver] = ob_get_clean();
    // SQLite's memory database is one connection's own.
    if ($driver !== 'sqlite') {
        ob_start();
        BlockOn::run($queries->moment($connect()));
        $moments[$driver] = ob_get_clean();
    }
}
echo reset($reports);
foreach ($reports as $driver => $report) {
    if ($report !== reset($reports)) {
        echo "$driver differs:\n$report";
    }
}
foreach ($moments as $driver => $moment) {
    if ($moment !== "written after\nwritten after\nfrom another connection\n") {
        echo "$driver reads:\n$moment";
    }
}
remove_project($root);
?>
--EXPECT--
Database.transaction: the open transaction is ReadCommitted, so this one can't be Serializable.
Database.readTransaction: the open transaction is ReadCommitted, whose statements each read a later moment.
first
first
Database.execute: a readTransaction is open, which only reads. Write after it returns.
Database.transaction: a readTransaction is open, which only reads. Write after it returns.
Database.transaction: a readTransaction is open, which only reads. Write after it returns.
written after
