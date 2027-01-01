--TEST--
setState on the entry of a tracked row: Modified runs the rules of a save and writes only what differs, Unchanged keeps the values as stored, and Deleted removes the row, on each database
--EXTENSIONS--
pdo_sqlite
--CONFLICTS--
database
--FILE--
<?php
require __DIR__ . '/Container.inc';
require __DIR__ . '/query_project.inc';

$root = container_project('entry-set-state', query_files(<<<'SHARP'
    namespace App.Data;

    import Sharp.Data.Database;
    import Sharp.Data.EntityState;
    import Sharp.CommandLine.Console;

    public class Queries
    {
        public Queries(private Database database, private Console console) {}

        public async void run()
        {
            await this.marked();
            await this.kept();
            await this.removed();
            for (const row of await this.database.query("SELECT text FROM comments ORDER BY id")) {
                for (const value of row.values()) {
                    this.console.writeLine(value as string ?? "");
                }
            }
        }

        private Blog data() => new Blog(this.database);

        private async Post first(Blog data) => await data.posts.sortedBy(row => row.id).first();

        private async string title() =>
            await this.database.scalar("SELECT title FROM posts ORDER BY id") as string ?? "none";

        private async void marked()
        {
            const data = this.data();
            const post = await this.first(data);
            await this.database.execute("UPDATE posts SET title = ?", ["from elsewhere"]);
            data.entry(post).setState(EntityState.Modified);
            const written = await data.saveChanges();
            this.console.writeLine(`marked: ${written} written, ${data.entry(post).state.name}, ${await this.title()}`);
        }

        private async void kept()
        {
            const data = this.data();
            const post = await this.first(data);
            post.title = "not stored";
            data.entry(post).setState(EntityState.Unchanged);
            const written = await data.saveChanges();
            this.console.writeLine(`kept: ${written} written, ${await this.title()}`);
        }

        private async void removed()
        {
            const data = this.data();
            const user = await data.users.sortedBy(row => row.id).first();
            data.entry(user).setState(EntityState.Deleted);
            const written = await data.saveChanges();
            this.console.writeLine(`removed: ${written} written, ${await data.users.count()} left`);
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

        public class Seen : SaveChangesInterceptor
        {
            public Seen(private Database database) {}

            public async void savingChanges(DbContext context)
            {
                for (const entry of context.entries<Post>()) {
                    await this.database.execute(
                        "INSERT INTO comments (author_id, text) VALUES (?, ?)",
                        [entry.entity.authorId, `rule: ${entry.entity.title} ${entry.state.name}`],
                    );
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
marked: 0 written, Unchanged, from elsewhere
kept: 0 written, from elsewhere
removed: 1 written, 1 left
rule: first Modified
