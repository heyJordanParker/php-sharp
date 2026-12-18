--TEST--
A compiled PHP# class in a Composer package, which Composer's autoloader loads after psr/container's interface, implements Psr\Container\ContainerInterface and answers has and get, as Sharp\Psr\Container does in plain PHP
--FILE--
<?php
require __DIR__ . '/program.inc';

$root = compile_project('psr-adapter', array_replace(install_library('vendor'), [
    'vendor/psr/container/src/ContainerInterface.php' => <<<'PHP'
<?php
namespace Psr\Container;

// psr/container 2.0's interface, which Composer loads in a project.
interface ContainerInterface
{
    public function get(string $id);

    public function has(string $id): bool;
}

PHP,
    'vendor/acme/adapter/src/Container.sharp' => <<<'SHARP'
namespace Acme.Adapter;

import Psr.Container.ContainerInterface;

extern ContainerInterface uses none;

public class Container : ContainerInterface
{
    private Map<string, int> services { get; } = ["answer": 42];

    public bool has(string id) => this.services.has(id);

    public int? get(string id) => this.has(id) ? 42 : null;
}

SHARP,
    'vendor/composer/autoload_psr4.php' => <<<'PHP'
<?php

return [
    'App\\' => [dirname(__DIR__, 2) . '/app'],
    'Acme\\Adapter\\' => [dirname(__DIR__) . '/acme/adapter/src'],
    'Psr\\Container\\' => [dirname(__DIR__) . '/psr/container/src'],
    'Sharp\\' => [dirname(__DIR__) . '/heyjordanparker/php-sharp-composer/library/Sharp'],
];
PHP,
    'adapter.php' => <<<'PHP'
<?php
// Composer's autoloader for psr/container's plain PHP, registered as Composer registers it, ahead of the PHP# package's.
spl_autoload_register(static function (string $class): void {
    if (str_starts_with($class, 'Psr\\Container\\')) {
        require __DIR__ . '/vendor/psr/container/src/' . substr($class, strlen('Psr\\Container\\')) . '.php';
    }
});
require __DIR__ . '/vendor/autoload.php';

$container = new Acme\Adapter\Container();
var_dump($container instanceof Psr\Container\ContainerInterface);
var_dump($container->has('answer'), $container->has('question'));
var_dump($container->get('answer'));

PHP,
]));
run_program($root, 'adapter.php');
remove_project($root);
?>
--EXPECT--
php adapter.php
  bool(true)
  bool(true)
  bool(false)
  int(42)
exit 0
