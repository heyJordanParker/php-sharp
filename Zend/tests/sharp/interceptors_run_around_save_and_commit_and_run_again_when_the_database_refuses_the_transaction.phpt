--TEST--
A SaveChangesInterceptor runs inside saveChanges and its throw leaves the database as it was, a DbTransactionInterceptor runs once after the last save of a transaction with each changed row once, its throw rolls back, and a transaction the database refuses runs again with the rows a rule added added once and its event heard once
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

        private ShopData shop() =>
            new ShopData(this.database, new Tenant(), [new Restock(), new Check()]);

        public async void refused(int stock)
        {
            const data = this.shop();
            const product = await data.products.sortedBy(row => row.id).first();
            product.stock = stock;
            data.products.add(new Product("never", 1));
            await data.saveChanges();
        }

        public async void twice()
        {
            const data = this.shop();
            await this.database.transaction(async () => {
                const product = await data.products.sortedBy(row => row.id).first();
                product.stock = 7;
                const gone = new Product("gone", 1);
                data.products.add(gone);
                await data.saveChanges();
                product.stock = 5;
                data.products.remove(gone);
                await data.saveChanges();
            });
        }

        public async int sell(Function<int() uses none> started, Function<void(int) uses none> read)
        {
            const data = this.shop();
            let runs = 0;
            await this.database.transaction(async () => {
                // The caller counts the runs: a build refuses a body that adds to `runs` itself.
                runs = started();
                if (runs > 1) {
                    read(runs);
                }
                const product = await data.products.sortedBy(row => row.id).first();
                if (runs == 1) {
                    read(runs);
                }
                product.stock = product.stock - 1;
                await data.saveChanges();
            });

            return runs;
        }

        public async List<string> rows() =>
            (await this.shop().products.sortedBy(row => row.id).toList()).map(row => `${row.name} ${row.stock}`);
    }
    SHARP) + [
    'app/Data/ProductsChanged.sharp' => <<<'SHARP'
        namespace App.Data;

        public event ProductsChanged(string described);
        SHARP,
    'app/Data/Listener.sharp' => <<<'SHARP'
        namespace App.Data;

        import Sharp.CommandLine.Console;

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

        import Sharp.Data.DbContext;
        import Sharp.Data.EntityState;
        import Sharp.Data.SaveChangesInterceptor;

        public class Restock : SaveChangesInterceptor
        {
            public async void savingChanges(DbContext context)
            {
                for (const entry of context.entries<Product>()) {
                    const stock = entry.entity.stock;
                    if (entry.state == EntityState.Modified && stock > 0 && stock < 5) {
                        context.set<Product>().add(new Product(`restock ${stock}`, 1));
                    }
                }
            }
        }
        SHARP,
    'app/Data/Check.sharp' => <<<'SHARP'
        namespace App.Data;

        import Sharp.Data.DbContext;
        import Sharp.Data.DbTransactionInterceptor;
        import Sharp.Data.TransactionChanges;

        public class Check : DbTransactionInterceptor
        {
            public async void transactionCommitting(DbContext context, TransactionChanges changes)
            {
                const products = changes.entries<Product>();
                if (products.any(entry => entry.entity.stock < 0)) {
                    throw new InvalidOperationException("refused after the write");
                }
                const described = products.map(entry => {
                    const stock = entry.property(product => product.stock);

                    return `${entry.entity.name} ${entry.state.name} ${stock.originalValue}->${entry.entity.stock}`;
                });
                await emit new ProductsChanged(described.sortedBy(text => text).join(", "));
            }
        }
        SHARP,
]);

$path = sys_get_temp_dir() . '/sharp-interceptors-' . getmypid() . '.sqlite';
$connect = fn () => new Sharp\Data\SystemSqliteDatabase($path);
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
heard: lamp Modified 10->5
lamp 5
runs: 1 and 2
lamp 3, restock 4 1, restock 3 1
