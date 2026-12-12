--TEST--
A plain PHP closure answers `is Function<…>` by its declared PHP signature, spec section 21: an undeclared parameter type takes anything, a declared result fits a wider one, an undeclared result is `Any?`, and no effects, as the checker gives a PHP signature none
--FILE--
<?php
require __DIR__ . '/vendor/autoload.php';
require_once __DIR__ . '/harness/Reach.inc';

use App\PlainClosures\Holder;
use App\PlainClosures\Item;

Holder::setLoader(static fn (): ?Item => new Item());
Holder::setPureLoader(static fn (): ?Item => new Item());
echo 'stored for uses Database: ', Holder::loaderMatches(), "\n";
echo 'stored for uses none: ', Holder::pureLoaderMatches(), "\n";
echo '?Item: ', \App\PlainClosures\Reach::stat(\App\PlainClosures\Holder::class, 'testAny', static fn (): ?Item => new Item()), "\n";
echo 'Item: ', \App\PlainClosures\Reach::stat(\App\PlainClosures\Holder::class, 'testAny', static fn (): Item => new Item()), "\n";
echo 'no result type: ', \App\PlainClosures\Reach::stat(\App\PlainClosures\Holder::class, 'testAny', static fn () => new Item()), "\n";
echo 'no result type as Any?: ', \App\PlainClosures\Reach::stat(\App\PlainClosures\Holder::class, 'testAnyResult', static fn () => new Item()), "\n";
echo 'string: ', \App\PlainClosures\Reach::stat(\App\PlainClosures\Holder::class, 'testAny', static fn (): string => 'item'), "\n";
echo 'PHP# lambda: ', \App\PlainClosures\Reach::stat(\App\PlainClosures\Holder::class, 'testAny', \App\PlainClosures\Reach::stat(\App\PlainClosures\Holder::class, 'lambda')), "\n";
echo 'no parameter type: ', \App\PlainClosures\Reach::stat(\App\PlainClosures\Holder::class, 'testTakesInt', static fn ($id): ?Item => new Item()), "\n";
echo 'int|string parameter: ', \App\PlainClosures\Reach::stat(\App\PlainClosures\Holder::class, 'testTakesInt', static fn (int|string $id): ?Item => new Item()), "\n";
echo 'string parameter: ', \App\PlainClosures\Reach::stat(\App\PlainClosures\Holder::class, 'testTakesInt', static fn (string $id): ?Item => new Item()), "\n";
echo 'a required parameter more: ', \App\PlainClosures\Reach::stat(\App\PlainClosures\Holder::class, 'testAny', static fn (int $id): ?Item => new Item()), "\n";
echo 'an optional parameter more: ', \App\PlainClosures\Reach::stat(\App\PlainClosures\Holder::class, 'testAny', static fn (int $id = 0): ?Item => new Item()), "\n";
echo 'strlen(...): ', \App\PlainClosures\Reach::stat(\App\PlainClosures\Holder::class, 'testLength', strlen(...)), "\n";
?>
--EXPECT--
stored for uses Database: matched
stored for uses none: matched
?Item: matched
Item: matched
no result type: not matched
no result type as Any?: matched
string: not matched
PHP# lambda: matched
no parameter type: matched
int|string parameter: matched
string parameter: not matched
a required parameter more: not matched
an optional parameter more: matched
strlen(...): matched
