--TEST--
A process that forks while its Database.transaction is open keeps its connection: the child reads the table on its own connection and sees nothing the transaction wrote, and once the child exits the parent writes again and commits both rows
--EXTENSIONS--
pdo_sqlite
pcntl
--SKIPIF--
<?php
if (getenv('SKIP_ASAN')) die('skip LeakSanitizer writes to each forked child\'s output, so the ASAN leak check of forked children covers this fork');
?>
--FILE--
<?php
require __DIR__ . '/vendor/autoload.php';

$path = sys_get_temp_dir() . '/sharp-transaction-fork-' . getmypid() . '.sqlite';
$database = new Sharp\Data\SystemSqliteDatabase($path);
Sharp\Internal\drive($database->execute('CREATE TABLE ledger (entry TEXT)'));
Sharp\Internal\drive($database->transaction(function () use ($database, $path): void {
    $database->execute("INSERT INTO ledger (entry) VALUES ('before the fork')");
    $child = pcntl_fork();
    if ($child === 0) {
        $own = new Sharp\Data\SystemSqliteDatabase($path);
        echo 'the child reads ', Sharp\Internal\drive($own->scalar('SELECT count(*) FROM ledger')), " rows\n";
        exit(0);
    }
    pcntl_waitpid($child, $status);
    $database->execute("INSERT INTO ledger (entry) VALUES ('after the child exits')");
}));
echo 'the parent commits ', Sharp\Internal\drive($database->scalar('SELECT count(*) FROM ledger')), " rows\n";
unset($database);
unlink($path);
?>
--EXPECT--
the child reads 0 rows
the parent commits 2 rows
