--TEST--
The container disposes a Disposable singleton once at the end of the request, after every shutdown function, which may still use it, and before PHP runs its destructor, spec section 32
--FILE--
<?php
require __DIR__ . '/Container.inc';

container_project('singleton-disposed-first');

final class Lease implements Sharp\Disposable
{
    public bool $disposed = false;

    public function dispose(): void
    {
        $this->disposed = true;
        echo "the request disposed its Lease\n";
    }

    public function __destruct()
    {
        echo "PHP destroyed its Lease\n";
    }
}

Sharp\Internal\testModule('LeaseTest', [['', 'lease', null, 'singleton', 'Lease']]);
Sharp\Internal\startTest('LeaseTest');
$container = new Sharp\Container();
$container->get('Lease');
register_shutdown_function(function () use ($container): void {
    echo 'a shutdown function reads its Lease, disposed: ', var_export($container->get('Lease')->disposed, true), "\n";
});
echo "the script ends\n";
?>
--EXPECT--
the script ends
a shutdown function reads its Lease, disposed: false
the request disposed its Lease
PHP destroyed its Lease
