--TEST--
Calls at once on one Database keep apart: two transactions both commit, a write beside a refused one is kept, parallel writes in a body commit and roll back with it, a listener opens its own, only a transaction holds back its own events, a timed out body gives its turn on, and a wait that can never end throws, on SQLite, PostgreSQL and MySQL
--EXTENSIONS--
pdo_sqlite
--CONFLICTS--
database
--FILE--
<?php
require __DIR__ . '/test_database.inc';
require __DIR__ . '/Container.inc';

$root = container_project('database-beside-a-transaction', [
    'app/Shop/Sold.sharp' => <<<'SHARP'
        namespace App.Shop;

        import Sharp.Data.Database;

        public event Sold(Database database, string name);
        SHARP,
    'app/Shop/Audit.sharp' => <<<'SHARP'
        namespace App.Shop;

        public class Audit
        {
            public async void sold(Sold sale) on Sold
            {
                await sale.database.transaction(() => this.note(sale));
            }

            private async int note(Sold sale) =>
                await sale.database.execute("INSERT INTO sales (name) VALUES (?)", [`heard ${sale.name}`]);
        }
        SHARP,
    'app/Shop/Tally.sharp' => <<<'SHARP'
        namespace App.Shop;

        import Sharp.Data.Database;

        public synchronized class Tally
        {
            public async int record(Database database, string name) =>
                await database.execute("INSERT INTO sales (name) VALUES (?)", [name]);
        }
        SHARP,
    'app/Shop/Sales.sharp' => <<<'SHARP'
        namespace App.Shop;

        import Sharp.Async;
        import Sharp.Data.Database;
        import Sharp.DeadlockError;
        import Sharp.Result;
        import Sharp.Time.Clock;
        import Sharp.Time.Duration;
        import Sharp.Time.TimedOut;

        public class Sales
        {
            public Sales(private Database database, private Clock clock, private Database other) { }

            private Tally tally = new Tally();

            public async string twoAtOnce()
            {
                await this.clear();
                await Async.parallel(this.sell("a"), this.sell("b"));

                return await this.stored();
            }

            public async string besideARefusedOne()
            {
                await this.clear();
                await Async.parallel(this.refused(), this.beside());

                return await this.stored();
            }

            public async string parallelInABody()
            {
                await this.clear();
                await this.database.transaction(() => this.both("a", "b"));
                try {
                    await this.database.transaction(() => this.bothThenRefuse());
                } catch (InvalidOperationException) {
                }

                return await this.stored();
            }

            public async string listenerOpensItsOwn()
            {
                await this.clear();
                await Async.parallel(this.announce("a"), this.announce("b"));

                return await this.stored();
            }

            public async string eventBesideARefusedOne()
            {
                await this.clear();
                await Async.parallel(this.refusedAfterStatements(this.database, "held"), this.emitBeside());

                return await this.stored();
            }

            public async string eventsOfTwoDatabases()
            {
                await this.clear();
                await Async.parallel(
                    this.refusedAfterStatements(this.database, "lost"),
                    this.announceOn(this.other, "kept"),
                );

                return `${await this.stored()} and ${await this.storedIn(this.other)}`;
            }

            public async string timedOutBody()
            {
                await this.clear();
                await Async.parallel(this.stopped(), this.beside());

                return await this.stored();
            }

            public async string waitThatCannotEnd()
            {
                await this.clear();
                await Async.parallel(this.tallyInside(), this.tallyBeside());

                return await this.stored();
            }

            private async void clear()
            {
                await this.database.execute("DELETE FROM sales");
            }

            private async int refusedAfterStatements(Database database, string name)
            {
                try {
                    return await database.transaction(() => this.emitThenRefuse(database, name));
                } catch (InvalidOperationException) {
                    return 0;
                }
            }

            private async int emitThenRefuse(Database database, string name)
            {
                await emit new Sold(database, name);
                for (int statement = 0; statement < 20; statement++) {
                    await database.scalar("SELECT count(*) FROM sales");
                }
                throw new InvalidOperationException("refused");
            }

            private async int emitBeside()
            {
                await this.other.scalar("SELECT 1");
                await emit new Sold(this.database, "beside");

                return 1;
            }

            private async int announceOn(Database database, string name) =>
                await database.transaction(() => this.emitOn(database, name));

            private async int emitOn(Database database, string name)
            {
                await database.scalar("SELECT count(*) FROM sales");
                await emit new Sold(database, name);

                return await database.execute("INSERT INTO sales (name) VALUES (?)", [name]);
            }

            private async string stored() => await this.storedIn(this.database);

            private async string storedIn(Database database)
            {
                const rows = await database.query("SELECT name FROM sales ORDER BY name");

                string stored = "";
                for (const row of rows) {
                    stored = `${stored}[${row.values()[0] as string ?? ""}]`;
                }

                return stored;
            }

            private async int add(string name) =>
                await this.database.execute("INSERT INTO sales (name) VALUES (?)", [name]);

            private async int sell(string name) => await this.database.transaction(() => this.add(name));

            private async int beside()
            {
                await this.database.scalar("SELECT count(*) FROM sales");

                return await this.add("beside");
            }

            private async int refused()
            {
                try {
                    return await this.database.transaction(() => this.refusedBody());
                } catch (InvalidOperationException) {
                    return 0;
                }
            }

            private async int refusedBody()
            {
                await this.add("refused");
                await this.database.scalar("SELECT count(*) FROM sales");
                await this.database.scalar("SELECT count(*) FROM sales");
                throw new InvalidOperationException("refused");
            }

            private async int both(string first, string second)
            {
                await Async.parallel(this.add(first), this.sell(second));

                return 2;
            }

            private async int bothThenRefuse()
            {
                await this.both("c", "d");
                throw new InvalidOperationException("refused");
            }

            private async int announce(string name) => await this.database.transaction(() => this.emitSold(name));

            private async int emitSold(string name)
            {
                await emit new Sold(this.database, name);

                return await this.add(name);
            }

            private async int stopped()
            {
                const result = await this.clock.timeout(Duration.ofSeconds(2), this.slow());
                match (result) {
                    Result.Ok(int value) => await this.add("finished"),
                    Result.Err(TimedOut failure) => await this.add("timed out"),
                }

                return 0;
            }

            private async int slow() => await this.database.transaction(() => this.slowBody());

            private async int slowBody()
            {
                await this.add("slow");
                await this.clock.sleep(Duration.ofSeconds(10));

                return 1;
            }

            private async int tallyInside()
            {
                try {
                    await this.database.transaction(() => this.tally.record(this.database, "inside"));
                } catch (DeadlockError failure) {
                    await this.add("deadlock");
                }

                return 0;
            }

            private async int tallyBeside() => await this.tally.record(this.database, "beside");
        }
        SHARP,
]);

$databases = ['sqlite' => new Sharp\Data\SystemSqliteDatabase(':memory:')];
if (is_string($named = getenv('SHARP_TEST_POSTGRES'))) {
    [$connection, $user, $password] = test_database($named, 'postgres');
    $databases['postgres'] = new Sharp\Data\SystemPostgresDatabase($connection, $user, $password);
}
if (is_string($named = getenv('SHARP_TEST_MYSQL'))) {
    [$connection, $user, $password] = test_database($named, 'mysql');
    $databases['mysql'] = new Sharp\Data\SystemMySqlDatabase($connection, $user, $password);
}

$cases = [
    'two transactions at once' => 'twoAtOnce',
    'a write beside a refused transaction' => 'besideARefusedOne',
    'parallel writes in a body' => 'parallelInABody',
    'a listener opens its own' => 'listenerOpensItsOwn',
    'an event beside a refused transaction' => 'eventBesideARefusedOne',
    'events of two databases' => 'eventsOfTwoDatabases',
    'a timed out body' => 'timedOutBody',
    'a wait that cannot end' => 'waitThatCannotEnd',
];
$runs = [];
foreach ($databases as $provider => $database) {
    Sharp\Internal\drive($database->execute('DROP TABLE IF EXISTS sales'));
    Sharp\Internal\drive($database->execute('CREATE TABLE sales (name VARCHAR(20))'));
    $other = new Sharp\Data\SystemSqliteDatabase(':memory:');
    Sharp\Internal\drive($other->execute('CREATE TABLE sales (name VARCHAR(20))'));
    $sales = new App\Shop\Sales($database, new Sharp\Testing\FakeClock(new Sharp\Time\Instant(1_000_000)), $other);
    $lines = [];
    foreach ($cases as $case => $method) {
        try {
            $lines[] = "$case: " . Sharp\Internal\drive($sales->$method());
        } catch (Throwable $e) {
            $lines[] = "$case: " . $e::class . ': ' . $e->getMessage();
        }
    }
    $runs[$provider] = implode("\n", $lines);
    Sharp\Internal\drive($database->execute('DROP TABLE sales'));
}
echo implode("\n", array_unique($runs)), "\n";
echo 'databases agree: ', count(array_unique($runs)) === 1 ? 'yes' : 'no', "\n";
remove_project($root);
?>
--EXPECT--
two transactions at once: [a][b]
a write beside a refused transaction: [beside]
parallel writes in a body: [a][b]
a listener opens its own: [a][b][heard a][heard b]
an event beside a refused transaction: [heard beside]
events of two databases:  and [heard kept][kept]
a timed out body: [beside][timed out]
a wait that cannot end: [beside][deadlock]
databases agree: yes
