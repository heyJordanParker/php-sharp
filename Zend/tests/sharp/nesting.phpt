--TEST--
PHP# runs the deepest nesting it allows, on the main stack and inside a Fiber
--FILE--
<?php

require __DIR__ . '/project.inc';

// A method returning a sum of 509 terms nests its innermost term 512 levels deep, the most PHP# allows. mago compile
// refuses anything deeper.
$sum = implode(' + ', array_fill(0, 509, 'extra'));
$root = compile_project('nesting', [
    'DeepMain.sharp' => "namespace App;\n\npublic class DeepMain\n{\n    public int run(int extra)\n    {\n        return $sum;\n    }\n}\n",
]);

require "$root/DeepMain.sharp";

function run(string $where): void {
    echo "$where: ", (new App\\DeepMain())->run(1), "\n";
}

run('Main');
(new Fiber(fn () => run('Fiber')))->start();
remove_project($root);
?>
--EXPECT--
Main: 509
Fiber: 509
