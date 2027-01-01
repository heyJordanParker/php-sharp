--TEST--
A DbTransactionInterceptor runs once after the last write of a transaction with each changed row once, its throw leaves the database as it was, and a transaction the database refuses runs again with the rows a rule added added once and its event heard once
--EXTENSIONS--
pdo_sqlite
pcntl
--SKIPIF--
<?php
if (getenv('SKIP_ASAN')) die('skip LeakSanitizer writes to each forked child\'s output, so the ASAN leak check of forked children covers this fork');
?>
--FILE--
<?php
require __DIR__ . '/Container.inc';
require __DIR__ . '/shop_project.inc';

$root = container_project('interceptors', shop_files(<<<'SHARP'
    namespace App.Data;

    import Sharp.Data.Database;

    public class Queries
    {
        public Queries(private Database database) {}

        public async void refused(int stock)
        {
            await this.database.transaction(async () => {
                const product = await this.database.from<Product>().sortedBy(row => row.id).first();
                product.stock = stock;
                await this.database.updateRow(product).execute();
                await this.database.insert(new Product("never", 1)).execute();
            });
        }

        public async void twice()
        {
            await this.database.transaction(async () => {
                const product = await this.database.from<Product>().sortedBy(row => row.id).first();
                product.stock = 7;
                await this.database.updateRow(product).execute();
                const gone = await this.database.insert(new Product("gone", 1)).returningOne();
                product.stock = 5;
                await this.database.updateRow(product).execute();
                await this.database.deleteRow(gone).execute();
            });
        }

        public async int sell(Function<int() uses none> started, Function<void(int) uses none> read)
        {
            let runs = 0;
            await this.database.transaction(async () => {
                // The caller counts the runs: a build refuses a body that adds to `runs` itself.
                runs = started();
                if (runs > 1) {
                    read(runs);
                }
                const product = await this.database.from<Product>().sortedBy(row => row.id).first();
                if (runs == 1) {
                    read(runs);
                }
                product.stock = product.stock - 1;
                await this.database.updateRow(product).execute();
            });

            return runs;
        }

        public async List<string> rows() =>
            (await this.database.from<Product>().sortedBy(row => row.id).toList()).map(row => `${row.name} ${row.stock}`);
    }
    SHARP) + [
    'app/Data/ProductsChanged.sharp' => <<<'SHARP'
        namespace App.Data;

        public event ProductsChanged(string described);
        SHARP,
    'app/Data/Listener.sharp' => <<<'SHARP'
        namespace App.Data;

        import Sharp.IO.Console;

        public class Listener
        {
            public Listener(private Console console) {}

            public void heard(ProductsChanged changed) on ProductsChanged
            {
                this.console.writeLine(`heard: ${changed.described}`);
            }
        }
        SHARP,
    'app/Data/Restock.sharp' => <<<'SHARP'
        namespace App.Data;

        import Sharp.Data.ChangeKind;
        import Sharp.Data.Database;
        import Sharp.Data.DbTransactionInterceptor;
        import Sharp.Data.TransactionChanges;

        public class Restock : DbTransactionInterceptor
        {
            public async void committing(Database database, TransactionChanges changes)
            {
                for (const change of changes.entries<Product>()) {
                    const stock = change.after?.stock ?? 0;
                    if (change.kind == ChangeKind.Update && stock > 0 && stock < 5) {
                        await database.insert(new Product(`restock ${stock}`, 1)).execute();
                    }
                }
            }
        }
        SHARP,
    'app/Data/Check.sharp' => <<<'SHARP'
        namespace App.Data;

        import Sharp.Data.Database;
        import Sharp.Data.DbTransactionInterceptor;
        import Sharp.Data.TransactionChanges;

        public class Check : DbTransactionInterceptor
        {
            public async void committing(Database database, TransactionChanges changes)
            {
                const products = changes.entries<Product>();
                if (products.any(change => (change.after?.stock ?? 0) < 0)) {
                    throw new InvalidOperationException("refused after the write");
                }
                const described = products.map(
                    change => `${change.after?.name ?? "-"} ${change.kind.name} `
                        + `${change.before?.stock ?? 0}->${change.after?.stock ?? 0}`,
                );
                await emit new ProductsChanged(described.sortedBy(text => text).join(", "));
            }
        }
        SHARP,
]);

$path = sys_get_temp_dir() . '/sharp-interceptors-' . getmypid() . '.sqlite';
$connect = fn () => new Sharp\Data\SystemSqliteDatabase(
    $path,
    transactionInterceptors: [new App\Data\Restock(), new App\Data\Check()],
);
$setup = $connect();
shop_tables($setup, 'sqlite');
Sharp\Internal\drive($setup->execute("INSERT INTO products (name, stock) VALUES ('lamp', 10)"));
unset($setup);

$queries = fn () => new App\Data\Queries($connect());
foreach ([-1] as $stock) {
    try {
        Sharp\Internal\drive($queries()->refused($stock));
    } catch (Throwable $e) {
        echo $e->getMessage(), "\n";
    }
}
echo implode(', ', Sharp\Internal\drive($queries()->rows())), "\n";
Sharp\Internal\drive($queries()->twice());
echo implode(', ', Sharp\Internal\drive($queries()->rows())), "\n";

// Both processes read the stock before either writes, so the database refuses the second writer and runs it again.
[$parentEnd, $childEnd] = stream_socket_pair(STREAM_PF_UNIX, STREAM_SOCK_STREAM, STREAM_IPPROTO_IP);
$sell = function ($peer) use ($queries): int {
    $started = 0;
    $runs = Sharp\Internal\drive($queries()->sell(function () use (&$started): int {
        return ++$started;
    }, function (int $run) use ($peer): void {
        if ($run === 1) {
            fwrite($peer, 'r');
            fread($peer, 1);
        } else {
            fread($peer, 1);
        }
    }));
    if ($runs === 1) {
        fwrite($peer, 'c');
    }

    return $runs;
};
ob_start();
$child = pcntl_fork();
if ($child === 0) {
    ob_end_clean();
    fclose($parentEnd);
    ob_start();
    $runs = $sell($childEnd);
    file_put_contents("$path.child", ob_get_clean());
    exit($runs);
}
fclose($childEnd);
$runs = $sell($parentEnd);
pcntl_waitpid($child, $status);
ob_end_clean();
echo 'runs: ', min($runs, pcntl_wexitstatus($status)), ' and ', max($runs, pcntl_wexitstatus($status)), "\n";
echo implode(', ', Sharp\Internal\drive($queries()->rows())), "\n";
@unlink("$path.child");
unlink($path);
remove_project($root);
?>
--EXPECTF--
refused after the write
lamp 10
heard: lamp Update 10->5
lamp 5
runs: 1 and 2
lamp 3, restock 4 1, restock 3 1
