--TEST--
A class holding a generic class of a tagged family, as Box<Node>, parses the field as the generic class with its type arguments, whether the generic declares its own parse or the compile writes it
--FILE--
<?php
require __DIR__ . '/vendor/autoload.php';

function dotted(object $object): string
{
    return str_replace('\\', '.', get_class($object));
}

$parses = [
    fn () => Repro\Holder::parsed('{"nodes": [{"@type": "leaf", "name": "a"}]}'),
    fn () => Repro\BareHolder::parsed('{"nodes": {"entries": [{"@type": "leaf", "name": "a"}]}}'),
];
foreach ($parses as $parse) {
    try {
        $holder = $parse();
        echo 'variant: ', dotted($holder->nodes->entries[0]), "\n";
        echo dotted($holder->nodes), '<', implode(', ', (new ReflectionObject($holder->nodes))->getTypeArguments()), ">\n";
    } catch (Throwable $error) {
        echo get_class($error), ': ', $error->getMessage(), "\n";
    }
}
?>
--EXPECT--
variant: Repro.Leaf
Repro.Box<Repro.Node>
variant: Repro.Leaf
Repro.BareBox<Repro.Node>
