--TEST--
Sharp\Container builds a class again with each dependency's lifetime: the one singleton, the scope's scoped service, a new transient service, and a test module's binding for a class it built before the test started
--FILE--
<?php
require __DIR__ . '/Container.inc';

$root = container_project('container-activations', [
    'tests/Shop/CheckoutTest.sharp' => <<<'SHARP'
namespace App.Shop;

import App.Mail.Mailer;
import App.Mail.LogMailer;
import Sharp.Testing.Expect;
import Sharp.Testing.Test;

module : App.Shop
{
    singleton Mailer = LogMailer;
}

public class CheckoutTest
{
    [Test]
    public void checks() { Expect.that(this.one() == 1); }

    private int one() => 1;
}
SHARP,
]);
require "$root/tests/Shop/CheckoutTest.sharp";
$container = new Sharp\Container();

$first = $container->get('App\Shop\Checkout');
$second = $container->get('App\Shop\Checkout');
$scoped = Sharp\Scope::run(fn () => $container->get('App\Shop\Checkout'));
echo "singleton: ", var_export($first->usedMailer() === $second->usedMailer(), true), "\n";
echo "scoped in one scope: ", var_export($first->usedVisit() === $second->usedVisit(), true), "\n";
echo "scoped in a new scope: ", var_export($first->usedVisit() === $scoped->usedVisit(), true), "\n";
echo "transient: ", var_export($first->usedStamp() === $second->usedStamp(), true), "\n";
Sharp\Internal\startTest('App\Shop\CheckoutTest');
echo "a test module over a class built before the test: ", $container->get('App\Shop\Checkout')->usedMailer()->name(), "\n";
Sharp\Internal\endTest();
echo "after the test: ", $container->get('App\Shop\Checkout')->usedMailer()->name(), "\n";
?>
--EXPECT--
singleton: true
scoped in one scope: true
scoped in a new scope: false
transient: false
a test module over a class built before the test: log
after the test: smtp
