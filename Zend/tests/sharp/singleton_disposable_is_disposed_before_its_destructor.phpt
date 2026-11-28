--TEST--
The container disposes a Disposable singleton once at the end of the request, before PHP runs its destructor, spec section 32
--FILE--
<?php
require __DIR__ . '/Container.inc';

container_project('singleton-disposed-first');

final class Lease implements Sharp\Disposable
{
    public function dispose(): void
    {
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
$container->get('Lease');
echo "the script ends\n";
?>
--EXPECT--
the script ends
the request disposed its Lease
PHP destroyed its Lease
