--TEST--
Database.transaction commits a body that returns and rolls back one that throws, runs the listeners of each emit in it once it commits and never after a rollback, runs a body a conflict refused again up to five times with only the last run's emits heard, and runs a transaction inside a body in the open one, for the standard library's dispatcher and for one a test module binds
--EXTENSIONS--
pdo_sqlite
--FILE--
<?php
require __DIR__ . '/Container.inc';

$root = container_project('database-transaction', [
    'app/Shop/Reserved.sharp' => <<<'SHARP'
        namespace App.Shop;

        public event Reserved(string sku);
        SHARP,
    'app/Shop/Hears.sharp' => <<<'SHARP'
        namespace App.Shop;

        public class Hears
        {
            public static List<string> log { get; set; } = [];

            public static void hear(string line) => Hears.log.add(line);

            public void reserved(Reserved e) on Reserved
            {
                Hears.hear(`heard ${e.sku}`);
                if (e.sku.startsWith("cake")) {
                    throw new IOException("the listener failed");
                }
            }
        }
        SHARP,
    // Each run of a body notes itself here, in plain PHP: a build refuses a body that adds to a PHP# list itself.
    'app/Shop/Runs.php' => <<<'PHP'
        <?php

        namespace App\Shop;

        final class Runs
        {
            public static function note(string $line): void
            {
                Hears::$log[] = $line;
            }
        }
        PHP,
    'app/Shop/Stock.sharp' => <<<'SHARP'
        namespace App.Shop;

        import Sharp.Data.Database;

        extern Runs.note uses none;

        public class Stock
        {
            public Stock(private Database database) { }

            public async int reserve(string sku, bool fails)
            {
                return await this.database.transaction(() => this.hold(sku, fails));
            }

            public async int reserveTwice(string sku)
            {
                return await this.database.transaction(() => this.both(sku));
            }

            private async int hold(string sku, bool fails)
            {
                const changed = await this.database.execute("UPDATE stock SET count = count - 1 WHERE sku = ?", [sku]);
                await emit new Reserved(sku);
                Runs.note(`body ${sku}`);
                if (fails) {
                    throw new IOException(`no courier for ${sku}`);
                }

                return changed;
            }

            private async int both(string sku) => await this.reserve(sku, false) + await this.reserve(sku, false);
        }
        SHARP,
    'app/Testing/Recorder.sharp' => <<<'SHARP'
        namespace App.Testing;

        import App.Shop.Hears;
        import App.Shop.Reserved;
        import Sharp.Dispatcher;

        public class Recorder : Dispatcher
        {
            public async void dispatch(Any emitted, List<Function<Async<void>(Any)>> listeners)
            {
                Hears.hear(emitted is Reserved reserved ? `dispatched ${reserved.sku}` : "dispatched another event");
            }
        }
        SHARP,
]);
require "$root/app/Shop/Runs.php";

// The refusal SQLite gives a writer another transaction's write blocks, SQLITE_BUSY.
final class Conflict extends PDOException
{
    public ?array $errorInfo = ['HY000', 5, 'database is locked'];
}

$database = new Sharp\Data\SystemSqliteDatabase(':memory:');
Sharp\Internal\drive($database->execute('CREATE TABLE stock (sku TEXT PRIMARY KEY, count INTEGER)'));
Sharp\Internal\drive($database->execute("INSERT INTO stock (sku, count) VALUES ('tea', 10)"));
$stock = new App\Shop\Stock($database);
$count = fn (): int => Sharp\Internal\drive($database->scalar("SELECT count FROM stock WHERE sku = 'tea'"));

function heard(string $case, Closure $run): void
{
    App\Shop\Hears::$log = [];
    try {
        $result = $run();
    } catch (Throwable $e) {
        $result = $e::class . ': ' . $e->getMessage();
    }
    echo $case, ': ', $result, '; ', implode(', ', App\Shop\Hears::$log) ?: 'nothing heard', "\n";
}

heard('a body that returns', fn () => Sharp\Internal\drive($stock->reserve('tea', false)));
echo 'count: ', $count(), "\n";
heard('a body that throws', fn () => Sharp\Internal\drive($stock->reserve('tea', true)));
echo 'count: ', $count(), "\n";
Sharp\Internal\drive($database->execute("INSERT INTO stock (sku, count) VALUES ('cake', 10)"));
heard('a listener that throws after the commit', fn () => Sharp\Internal\drive($stock->reserve('cake', false)));
echo 'cakes: ', Sharp\Internal\drive($database->scalar("SELECT count FROM stock WHERE sku = 'cake'")), "\n";
heard('a transaction inside a body', fn () => Sharp\Internal\drive($stock->reserveTwice('tea')));
echo 'count: ', $count(), "\n";

$tries = 0;
heard('a body a conflict refused once', fn () => Sharp\Internal\drive($database->transaction(function () use (&$tries, $database): int {
    $tries++;
    $database->execute("UPDATE stock SET count = count - 1 WHERE sku = 'tea'");
    Sharp\Internal\drive(Sharp\Internal\emit(new App\Shop\Reserved("try $tries"), 'Sharp\Dispatcher'));
    if ($tries === 1) {
        throw new Conflict('could not serialize access due to read/write dependencies among transactions');
    }

    return $tries;
})));
echo 'count: ', $count(), "\n";

$tries = 0;
heard('a body every run conflicts', function () use (&$tries, $database): int {
    return Sharp\Internal\drive($database->transaction(function () use (&$tries): never {
        $tries++;
        Sharp\Internal\drive(Sharp\Internal\emit(new App\Shop\Reserved("try $tries"), 'Sharp\Dispatcher'));
        throw new Conflict('could not serialize access due to concurrent update');
    }));
});
echo 'runs: ', $tries, ', previous: ', get_class((function () use ($database) {
    try {
        Sharp\Internal\drive($database->transaction(function (): never { throw new Conflict('again'); }));
    } catch (RuntimeException $e) {
        return $e->getPrevious();
    }
})()), "\n";

heard('an emit outside a transaction', fn () => Sharp\Internal\drive(Sharp\Internal\emit(new App\Shop\Reserved('now'), 'Sharp\Dispatcher')));

Sharp\Internal\testModule('Tests\RecorderTest', [['app', 'Sharp\Dispatcher', null, 'singleton', 'App\Testing\Recorder']]);
Sharp\Internal\startTest('Tests\RecorderTest');
heard("the app's dispatcher, a body that returns", fn () => Sharp\Internal\drive($stock->reserve('tea', false)));
heard("the app's dispatcher, a body that throws", fn () => Sharp\Internal\drive($stock->reserve('tea', true)));
Sharp\Internal\endTest();
echo 'count: ', $count(), "\n";
remove_project($root);
?>
--EXPECT--
a body that returns: 1; body tea, heard tea
count: 9
a body that throws: Sharp\IOException: no courier for tea; body tea
count: 9
a listener that throws after the commit: Sharp\IOException: the listener failed; body cake, heard cake
cakes: 9
a transaction inside a body: 2; body tea, body tea, heard tea, heard tea
count: 7
a body a conflict refused once: 2; heard try 2
count: 6
a body every run conflicts: Sharp\IOException: Database.transaction: the transaction conflicted with another 5 times, so it was not run again; nothing heard
runs: 5, previous: Conflict
an emit outside a transaction: ; heard now
the app's dispatcher, a body that returns: 1; body tea, dispatched tea
the app's dispatcher, a body that throws: Sharp\IOException: no courier for tea; body tea
count: 5
