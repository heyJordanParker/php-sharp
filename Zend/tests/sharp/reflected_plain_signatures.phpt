--TEST--
Reflection reads every type a plain PHP signature declares: callable as a function type of any shape, iterable, object, mixed, self, static, never, void, null, true, false, an intersection and a DNF type
--FILE--
<?php
require __DIR__ . '/harness/Signatures.inc'; require_once __DIR__ . '/harness/Reach.inc';
require __DIR__ . '/vendor/autoload.php';

foreach (\ReflectedTypes\Reach::stat(\ReflectedTypes\Report::class, 'members', Lib\Signatures::class) as $line) {
    echo $line, "\n";
}
?>
--EXPECT--
done: (Closure)?
call(callback: callable): (callable)?
each(items: Map<int|string, (Any)?>|Traversable): Map<int|string, (Any)?>|Traversable
any(value: Object, extra: (Any)?): (Any)?
same(other: Lib.Signatures): Lib.Signatures
stop(): never
nothing(): void
both(value: Lib.Named & Lib.Sized): (Lib.Named & Lib.Sized)?
either(value: Lib.Named & Lib.Sized|int): bool|string
always(): bool
empty(): (never)?
