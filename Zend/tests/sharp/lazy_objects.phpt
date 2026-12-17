--TEST--
A lazy proxy of a PHP# class whose collections have initial values initializes and reads them under opcache, and a lazy ghost, which no constructor builds, throws, and reflection finds a collection property of an initialized proxy as it finds a plain array property
--INI--
opcache.enable=1
opcache.enable_cli=1
--EXTENSIONS--
opcache
--FILE--
<?php
require __DIR__ . '/vendor/autoload.php';
use LazyObjects\Holder;

// The plain PHP twin of Holder, whose collections are PHP arrays.
final class PlainHolder
{
    public array $items = [1, 2];
    public array $counts = ['a' => 1];
    public array $tags = ['x'];
}

$holder = new ReflectionClass(Holder::class);
try {
    $holder->newLazyGhost(static function (Holder $holder): void {});
} catch (LogicException $error) {
    echo 'a lazy ghost, which no constructor builds: ', $error->getMessage(), "\n";
}
$proxy = $holder->newLazyProxy(static fn (): Holder => new Holder());
echo 'a lazy proxy reads its collections: ', json_encode([$proxy->items, $proxy->counts, $proxy->tags]), "\n";

// ReflectionProperty::isInitialized() on a lazy proxy that getValue() or getRawValue() initialized, PHP# then plain PHP.
foreach (['items', 'counts', 'tags'] as $name) {
    foreach (['getValue', 'getRawValue'] as $read) {
        $initialized = [];
        foreach ([Holder::class, PlainHolder::class] as $class) {
            $reflection = new ReflectionClass($class);
            $proxy = $reflection->newLazyProxy(static fn (): object => new $class());
            $property = new ReflectionProperty($class, $name);
            $property->$read($proxy);
            $initialized[] = var_export($property->isInitialized($proxy), true);
        }
        echo "isInitialized() of $name after $read() on a lazy proxy: ", implode(', ', $initialized), "\n";
    }
}
?>
--EXPECT--
a lazy ghost, which no constructor builds: LazyObjects.Holder is built only through its constructor, which this creation doesn't run
a lazy proxy reads its collections: [[1,2],{"a":1},["x"]]
isInitialized() of items after getValue() on a lazy proxy: false, false
isInitialized() of items after getRawValue() on a lazy proxy: false, false
isInitialized() of counts after getValue() on a lazy proxy: false, false
isInitialized() of counts after getRawValue() on a lazy proxy: false, false
isInitialized() of tags after getValue() on a lazy proxy: false, false
isInitialized() of tags after getRawValue() on a lazy proxy: false, false
