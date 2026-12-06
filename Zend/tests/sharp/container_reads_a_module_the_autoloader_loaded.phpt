--TEST--
A module class the autoloader loaded before the container's first lookup is the module the container reads, spec section 27: its file is read once, by the autoloader, and the container takes its rows from the class
--FILE--
<?php
require __DIR__ . '/Container.inc';

container_project('container-reads-a-module-the-autoloader-loaded', [
    'app/Probe/Module.sharp' => <<<'SHARP'
namespace App.Probe;

module
{
    singleton Exporter = Exporter;
}
SHARP,
    'app/Probe/Exporter.sharp' => <<<'SHARP'
namespace App.Probe;

public class Exporter
{
}
SHARP,
]);
echo "the autoloader loads the module class: ", var_export(class_exists('App\Probe\Module'), true), "\n";
echo "container has Exporter: ", var_export((new Sharp\Container())->has('App\Probe\Exporter'), true), "\n";
?>
--EXPECT--
the autoloader loads the module class: true
container has Exporter: true
