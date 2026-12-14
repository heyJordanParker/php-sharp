--TEST--
Database.transaction: a call awaited inside a transaction's function runs in that transaction, and a call another chain makes on the same Database does not, so a rolled back transaction takes only its own writes
--FILE--
<?php
require __DIR__ . '/vendor/autoload.php';

$database = new Sharp\Testing\FakeDatabase([[], [], []]);

// One chain opens a transaction and parks inside it.
$inside = $database->transaction(function () use ($database): Generator {
    yield from $database->execute('INSERT inside');
    yield 'parked';
    throw new RuntimeException('roll back');
});
echo 'first chain: ', $inside->current(), "\n";

// Another chain makes its own transaction on the same Database while the first is open.
$outside = $database->transaction(function () use ($database): Generator {
    yield from $database->execute('INSERT outside');

    return 'kept';
});
echo 'second chain: ', Sharp\Internal\drive($outside), "\n";

try {
    $inside->next();
} catch (RuntimeException $e) {
    echo 'first chain: ', $e->getMessage(), "\n";
}

echo implode(', ', array_map(fn (array $ran) => $ran[0], $database->ran)), "\n";
?>
--EXPECT--
first chain: parked
second chain: kept
first chain: roll back
BEGIN, INSERT inside, BEGIN, INSERT outside, COMMIT, ROLLBACK
