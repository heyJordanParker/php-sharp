--TEST--
A lazy `map` of a plain PHP closure is an `Iterable` of the result type the closure declares, spec section 12, read without running it, and of `Any?` when it declares none
--FILE--
<?php
require __DIR__ . '/vendor/autoload.php'; require_once __DIR__ . '/harness/Reach.inc';

use App\PlainClosures\Labels;

$calls = 0;
$typed = \App\PlainClosures\Reach::stat(\App\PlainClosures\Labels::class, 'of', [1, 2, 3], static function (int $id) use (&$calls): string { $calls++; return "#$id"; });
echo 'string result: ', var_export(\App\PlainClosures\Reach::stat(\App\PlainClosures\Labels::class, 'areStrings', $typed), true), ', ran ', $calls, "\n";
echo 'int result: ', var_export(\App\PlainClosures\Reach::stat(\App\PlainClosures\Labels::class, 'areStrings', \App\PlainClosures\Reach::stat(\App\PlainClosures\Labels::class, 'of', [1, 2, 3], static fn (int $id): int => $id)), true), "\n";
echo 'no result type: ', var_export(\App\PlainClosures\Reach::stat(\App\PlainClosures\Labels::class, 'areStrings', \App\PlainClosures\Reach::stat(\App\PlainClosures\Labels::class, 'of', [1, 2, 3], static fn ($id) => "#$id")), true), "\n";
echo implode(' ', iterator_to_array($typed)), ', ran ', $calls, "\n";
?>
--EXPECT--
string result: true, ran 0
int result: false
no result type: false
#1 #2 #3, ran 3
