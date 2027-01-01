--TEST--
A query filters with a lambda that ends with a captured domain, orders by an Instant column, and takes, skips, counts and pages its rows, on each database
--EXTENSIONS--
pdo_sqlite
--CONFLICTS--
database
--FILE--
<?php
require __DIR__ . '/Container.inc';
require __DIR__ . '/query_project.inc';

$root = container_project('query-lambda', query_files(<<<'SHARP'
    namespace App.Data;

    import Sharp.Data.Database;
    import Sharp.Data.Page;
    import Sharp.Time.Instant;

    public class Queries
    {
        public Queries(private Database database) {}

        public async List<User> newestAt(string domain) =>
            await this.database.from<User>().filter(user => user.email.endsWith(domain)).sortedByDescending(user => user.createdAt).take(2).toList();

        public async List<User> since(Instant at) =>
            await this.database.from<User>().filter(user => user.createdAt > at).sortedBy(user => user.createdAt).toList();

        public async List<User> skipping(int count) =>
            await this.database.from<User>().sortedBy(user => user.id).skip(count).toList();

        public async int count(string domain) => await this.database.from<User>().filter(user => user.email.endsWith(domain)).count();

        public async User first(string domain) => await this.database.from<User>().filter(user => user.email.endsWith(domain)).first();

        public async User? firstOrNull(string domain) =>
            await this.database.from<User>().filter(user => user.email.endsWith(domain)).firstOrNull();

        public async Page<User> page(int index, int size) => await this.database.from<User>().sortedBy(user => user.createdAt).page(index, size);

        public async List<User> takingTwice() => await this.database.from<User>().sortedBy(user => user.id).take(1).take(4).toList();

        public async List<User> skippingTwice() => await this.database.from<User>().sortedBy(user => user.id).skip(1).skip(2).toList();

        public async List<User> skippingTaken() => await this.database.from<User>().sortedBy(user => user.id).take(4).skip(2).toList();

        public async int countingPast() => await this.database.from<User>().take(2).skip(3).count();

        public async List<User> sortedTwice() =>
            await this.database.from<User>().sortedByDescending(user => user.createdAt).sortedBy(user => user.id).toList();
    }
    SHARP));

use Sharp\Testing\BlockOn;
use Sharp\Time\Instant;

$emails = function (array $users): string {
    return implode(', ', array_map(fn ($user) => $user->email, $users));
};
$reports = [];
foreach (query_connections() as $driver => $connect) {
    $database = $connect();
    query_tables($database, $driver);
    $rows = new App\Data\Rows($database);
    foreach ([['a@x.com', 1000], ['b@y.com', 2000], ['c@x.com', 3000], ['d@x.com', 4000], ['e@y.com', 5000]] as [$email, $seconds]) {
        BlockOn::run($rows->user(new App\Data\User($email, new Instant(1790000000 + $seconds, 0))));
    }

    $queries = new App\Data\Queries($database);
    $lines = [];
    $lines[] = 'newest two at x.com: ' . $emails(BlockOn::run($queries->newestAt('@x.com')));
    $lines[] = 'after 2000s: ' . $emails(BlockOn::run($queries->since(new Instant(1790000000 + 2000, 0))));
    $lines[] = 'skipping 3: ' . $emails(BlockOn::run($queries->skipping(3)));
    $lines[] = 'count at x.com: ' . BlockOn::run($queries->count('@x.com'));
    $lines[] = 'first at y.com: ' . BlockOn::run($queries->first('@y.com'))->email;
    $lines[] = 'firstOrNull at z.com: ' . var_export(BlockOn::run($queries->firstOrNull('@z.com')), true);
    try {
        BlockOn::run($queries->first('@z.com'));
    } catch (Throwable $e) {
        $lines[] = 'first at z.com throws ' . get_class($e);
    }
    $page = BlockOn::run($queries->page(2, 2));
    $lines[] = "page 2 of size 2: {$emails($page->items)}, total $page->total, pages {$page->totalPages()}";
    $lines[] = 'take 1 then 4: ' . $emails(BlockOn::run($queries->takingTwice()));
    $lines[] = 'skip 1 then 2: ' . $emails(BlockOn::run($queries->skippingTwice()));
    $lines[] = 'take 4 then skip 2: ' . $emails(BlockOn::run($queries->skippingTaken()));
    $lines[] = 'take 2 then skip 3: ' . BlockOn::run($queries->countingPast());
    $lines[] = 'the last sort leads: ' . $emails(BlockOn::run($queries->sortedTwice()));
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
newest two at x.com: d@x.com, c@x.com
after 2000s: c@x.com, d@x.com, e@y.com
skipping 3: d@x.com, e@y.com
count at x.com: 3
first at y.com: b@y.com
firstOrNull at z.com: NULL
first at z.com throws Sharp\InvalidOperationException
page 2 of size 2: c@x.com, d@x.com, total 5, pages 3
take 1 then 4: a@x.com
skip 1 then 2: d@x.com, e@y.com
take 4 then skip 2: c@x.com, d@x.com
take 2 then skip 3: 0
the last sort leads: a@x.com, b@y.com, c@x.com, d@x.com, e@y.com
