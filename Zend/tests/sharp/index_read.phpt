--TEST--
A PHP# index read that the compiler proved in range reads the element, a method that states its index in `when` throws ArgumentException for a caller outside it, and getOrNull reads a missing index as null
--FILE--
<?php

use Illuminate\Support\Collection;

function attempt(callable $call): void
{
    try {
        var_dump($call());
    } catch (Throwable $e) {
        echo get_class($e), ': ', $e->getMessage(), ' in ', basename($e->getFile()), ' on line ', $e->getLine(), "\n";
    }
}
require __DIR__ . '/vendor/autoload.php';

for ($round = 0; $round < 100; $round++) {
    ob_start();
    attempt(fn () => Demo\IndexRead::at([10, 20], 1));
    attempt(fn () => Demo\IndexRead::at([10, 20], 2));
    attempt(fn () => Demo\IndexRead::at([10, 20], -1));
    attempt(fn () => Demo\IndexRead::nested([[1, 2]], 0, 1));
    attempt(fn () => Demo\IndexRead::nested([[1, 2]], 0, 2));
    attempt(fn () => Demo\IndexRead::nested([[1, 2]], 1, 0));
    attempt(fn () => Demo\IndexRead::orZero([10], 3));
    attempt(fn () => Demo\IndexRead::price(['pro' => 5], 'pro'));
    attempt(fn () => Demo\IndexRead::price(['pro' => 5], 'team'));
    attempt(fn () => Demo\IndexRead::literal(2));
    attempt(fn () => Demo\IndexRead::passed([1, 7], 0));
    attempt(fn () => Demo\IndexRead::passed([1, 7], 2));
    attempt(fn () => Demo\IndexRead::size(['a' => new Collection([1, 2, 3, 4])], 'a'));
    attempt(fn () => Demo\IndexRead::size(['a' => new Collection([1, 2, 3, 4])], 'b'));
    attempt(fn () => Demo\IndexRead::count(['a' => [1, 2]], 'a'));
    attempt(fn () => Demo\IndexRead::count(['a' => [1, 2]], 'b'));
    $output = ob_get_clean();
}

echo $output;

// A PHP read keeps PHP's warning, also inside an index, whose AST the compiler marks as the inner part of a chain.
$plain = [];
var_dump(@$plain[0][0], error_get_last()['message']);
?>
--EXPECT--
int(20)
Sharp\ArgumentException: `IndexRead.at` takes index < values.count(), and got values = array, index = 2. in IndexRead.sharp on line 7
Sharp\ArgumentException: `IndexRead.at` takes 0 <= index, and got index = -1. in IndexRead.sharp on line 7
int(2)
Sharp\ArgumentOutOfRangeException: There is no column 2. in IndexRead.sharp on line 15
Sharp\ArgumentException: `IndexRead.nested` takes row < rows.count(), and got rows = array, row = 1. in IndexRead.sharp on line 12
int(0)
int(5)
int(0)
Sharp\ArgumentOutOfRangeException: There is no element 2. in IndexRead.sharp on line 35
bool(false)
Sharp\ArgumentException: `IndexRead.passed` takes index < values.count(), and got values = array, index = 2. in IndexRead.sharp on line 41
int(4)
NULL
int(2)
NULL
NULL
string(37) "Trying to access array offset on null"
