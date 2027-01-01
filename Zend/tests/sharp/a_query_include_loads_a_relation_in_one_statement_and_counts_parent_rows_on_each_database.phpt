--TEST--
A query include loads a list and a reference relation in one SELECT, take, skip and first count parents, count ignores the include, and an unloaded relation throws, on each database
--EXTENSIONS--
pdo_sqlite
--CONFLICTS--
database
--FILE--
<?php
require __DIR__ . '/test_database.inc';
require __DIR__ . '/Container.inc';
require __DIR__ . '/query_project.inc';

$root = container_project('query-include', query_files(<<<'SHARP'
    namespace App.Data;

    import Sharp.Data.Database;

    public class Queries
    {
        public Queries(private Database database) {}

        public async List<User> firstTwo() =>
            await this.database.from<User>().sortedBy(user => user.id).include(user => user.posts).take(2).toList();

        public async List<User> skippingOne() =>
            await this.database.from<User>().sortedBy(user => user.id).include(user => user.posts).skip(1).take(1).toList();

        public async User first() => await this.database.from<User>().sortedBy(user => user.id).include(user => user.posts).first();

        public async int count() => await this.database.from<User>().include(user => user.posts).count();

        public async List<User> withoutPosts() => await this.database.from<User>().sortedBy(user => user.id).toList();

        public async List<Post> postsWithAuthors() =>
            await this.database.from<Post>().sortedBy(post => post.id).include(post => post.author).take(4).toList();

        public async List<User> childless() =>
            await this.database.from<User>().filter(user => user.email.startsWith("lone")).include(user => user.posts).toList();
    }
    SHARP));

use Sharp\Testing\BlockOn;
use Sharp\Time\Instant;

trait StatementLog
{
    public array $log = [];

    public function query(string $sql, array $parameters = [])
    {
        $this->log[] = $sql;

        return parent::query($sql, $parameters);
    }
}
class LoggedSqlite extends Sharp\Data\SystemSqliteDatabase { use StatementLog; }
class LoggedPostgres extends Sharp\Data\SystemPostgresDatabase { use StatementLog; }
class LoggedMySql extends Sharp\Data\SystemMySqlDatabase { use StatementLog; }

$shape = fn (array $users): string => implode('; ', array_map(
    fn ($user) => $user->email . ' has ' . count($user->posts) . ' posts: ' . implode(',', array_map(fn ($post) => $post->title, $user->posts)),
    $users,
));
$reports = [];
$connections = ['sqlite' => fn () => new LoggedSqlite(':memory:')];
if (is_string($named = getenv('SHARP_TEST_POSTGRES'))) {
    [$connection, $user, $password] = test_database($named, 'postgres');
    $connections['pgsql'] = fn () => new LoggedPostgres($connection, $user, $password);
}
if (is_string($named = getenv('SHARP_TEST_MYSQL'))) {
    [$connection, $user, $password] = test_database($named, 'mysql');
    $connections['mysql'] = fn () => new LoggedMySql($connection, $user, $password);
}
foreach ($connections as $driver => $connect) {
    $database = $connect();
    query_tables($database, $driver);
    $rows = new App\Data\Rows($database);
    foreach (['a', 'b', 'c'] as $name) {
        $user = new App\Data\User("$name@x.com", new Instant(1790000000, 0));
        $user = BlockOn::run($rows->user($user));
        foreach ([1, 2, 3] as $number) {
            $post = new App\Data\Post("$name$number");
            $post->author = $user;
            BlockOn::run($rows->post($post));
        }
    }
    BlockOn::run($rows->user(new App\Data\User('lone@x.com', new Instant(1790000000, 0))));

    $queries = new App\Data\Queries($database);
    $lines = [];
    $database->log = [];
    BlockOn::run($queries->firstTwo());
    $lines[] = 'selects for take 2 with include: ' . count(array_filter($database->log, fn ($sql) => str_starts_with($sql, 'SELECT')));
    $lines[] = 'take 2: ' . $shape(BlockOn::run($queries->firstTwo()));
    $lines[] = 'skip 1 take 1: ' . $shape(BlockOn::run($queries->skippingOne()));
    $lines[] = 'first: ' . $shape([BlockOn::run($queries->first())]);
    $lines[] = 'count: ' . BlockOn::run($queries->count());
    $lines[] = 'a user with no posts: ' . $shape(BlockOn::run($queries->childless()));
    $lines[] = 'authors: ' . implode(', ', array_map(fn ($post) => "$post->title by {$post->author->email}", BlockOn::run($queries->postsWithAuthors())));
    $database->log = [];
    BlockOn::run((new App\Data\Queries($database))->withoutPosts());
    $lines[] = 'selects without include: ' . count(array_filter($database->log, fn ($sql) => str_starts_with($sql, 'SELECT')));
    try {
        BlockOn::run((new App\Data\Queries($database))->withoutPosts())[0]->posts;
    } catch (Throwable $e) {
        $lines[] = 'unloaded posts throw ' . get_class($e);
    }
    $reports[$driver] = $lines;
}
foreach (reset($reports) as $line) {
    echo $line, "\n";
}
foreach ($reports as $driver => $lines) {
    if ($lines !== reset($reports)) {
        echo "$driver differs:\n", implode("\n", $lines), "\n";
    }
}
remove_project($root);
?>
--EXPECT--
selects for take 2 with include: 1
take 2: a@x.com has 3 posts: a1,a2,a3; b@x.com has 3 posts: b1,b2,b3
skip 1 take 1: b@x.com has 3 posts: b1,b2,b3
first: a@x.com has 3 posts: a1,a2,a3
count: 4
a user with no posts: lone@x.com has 0 posts: 
authors: a1 by a@x.com, a2 by a@x.com, a3 by a@x.com, b1 by b@x.com
selects without include: 1
unloaded posts throw Sharp\InvalidOperationException
