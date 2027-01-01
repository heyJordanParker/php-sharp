--TEST--
SaveChangesInterceptor.savedChanges runs in the transaction once a save wrote, with what that save changed. It may save again, which runs it again, an empty save doesn't run it, and a throw from it leaves nothing, on each database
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
    import Sharp.CommandLine.Console;

    public class Queries
    {
        public Queries(private Database database, private Console console) {}

        public async void run()
        {
            const data = new Blog(this.database);
            const post = await data.posts.sortedBy(row => row.id).first();
            post.title = "second";
            const written = await data.saveChanges();
            this.console.writeLine(`${written} written, then ${await data.saveChanges()}`);
            await this.log();

            post.title = "refused";
            try {
                await data.saveChanges();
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
    'app/Data/Blog.sharp' => <<<'SHARP'
        namespace App.Data;

        import Sharp.Data.Database;
        import Sharp.Data.DbContext;
        import Sharp.Data.DbSet;

        public class Blog : DbContext
        {
            public Blog(Database database) : super(database, [new Seen(database)]) {}

            public DbSet<User> users => this.set<User>();
            public DbSet<Post> posts => this.set<Post>();
        }
        SHARP,
    'app/Data/Seen.sharp' => <<<'SHARP'
        namespace App.Data;

        import Sharp.Data.Database;
        import Sharp.Data.DbContext;
        import Sharp.Data.SaveChangesInterceptor;
        import Sharp.Data.TransactionChanges;

        public class Seen : SaveChangesInterceptor
        {
            public Seen(private Database database) {}

            public async void savingChanges(DbContext context) {}

            public override async void savedChanges(DbContext context, TransactionChanges changes)
            {
                for (const entry of changes.entries<Post>()) {
                    const stored =
                        await this.database.scalar("SELECT title FROM posts ORDER BY id") as string ?? "none";
                    await this.database.execute(
                        "INSERT INTO comments (author_id, text) VALUES (?, ?)",
                        [entry.entity.authorId, `saw ${stored} ${entry.state.name}`],
                    );
                    if (entry.entity.title.startsWith("refused")) {
                        throw new InvalidOperationException("the rule refuses it");
                    }
                    if (!entry.entity.title.endsWith("!")) {
                        entry.entity.title = `${entry.entity.title}!`;
                        await context.saveChanges();
                    }
                }
            }
        }
        SHARP,
]);

use Sharp\Testing\BlockOn;

$reports = [];
foreach (query_connections() as $driver => $connect) {
    $database = $connect();
    query_tables($database, $driver);
    BlockOn::run($database->execute("INSERT INTO users (email, created_at) VALUES ('ada@x.com', '2026-01-01 00:00:00')"));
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
1 written, then 0
second!
saw second Modified
saw second! Modified
the rule refuses it
second!
saw second Modified
saw second! Modified
