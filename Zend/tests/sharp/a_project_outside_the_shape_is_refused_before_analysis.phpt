--TEST--
mago compile reports every PHP# file outside app/ and tests/ and stops there, so an analyzer error in a file under app/ stays unreported until the project holds its shape, and a plain PHP file outside them is not reported
--FILE--
<?php
require __DIR__ . '/program.inc';

$class = fn (string $namespace, string $name): string => "namespace $namespace;\n\npublic class $name\n{\n}\n";
try {
    program_project('shape-before-analysis', 'vendor', [
        'src/Shop/Cart.sharp' => $class('Src.Shop', 'Cart'),
        'src/Shop/Order.sharp' => $class('Src.Shop', 'Order'),
        'lib/Money.sharp' => $class('Lib', 'Money'),
        'config/app.php' => "<?php\n\nreturn ['name' => 'shop'];\n",
        'app/Broken.sharp' => "namespace App;\n\npublic class Broken\n{\n    public int value() => \"text\";\n}\n",
        'mago.toml' => "[source]\npaths = [\"app\", \"src\", \"lib\", \"config\"]\nincludes = [\"vendor\"]\n",
    ]);
    echo "compiled\n";
} catch (RuntimeException $e) {
    foreach (preg_grep('/error - /', explode("\n", $e->getMessage())) as $line) {
        echo preg_replace('/^\S+:\d+:\d+:/', '', $line), "\n";
    }
}
?>
--EXPECT--
error - project-shape: `lib/Money.sharp` is outside app/ and tests/. Move it to app/Money.sharp.
error - project-shape: `src/Shop/Cart.sharp` is outside app/ and tests/. Move it to app/Shop/Cart.sharp.
error - project-shape: `src/Shop/Order.sharp` is outside app/ and tests/. Move it to app/Shop/Order.sharp.
