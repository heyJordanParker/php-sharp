--TEST--
A test file's class starts each of its tests with the file's module through its __sharpStartTest method, and ends it through __sharpEndTest, which sharp test calls around each test, in its own process and in a child one
--FILE--
<?php
require __DIR__ . '/Container.inc';

$root = container_project('container-test-class-hooks', [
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
$mailer = fn () => (new Sharp\Container())->get('App\Shop\Checkout')->usedMailer()->name();

$test = new App\Shop\CheckoutTest();
echo "before the test: ", $mailer(), "\n";
$test->__sharpStartTest();
echo "while the test runs: ", $mailer(), "\n";
$test->__sharpEndTest();
echo "after it ends: ", $mailer(), "\n";

// A child process loads the test file again and runs the same methods around the test.
$child = <<<'PHP'
require $argv[1] . '/Container.inc';
container_load($argv[2]);
require $argv[2] . '/tests/Shop/CheckoutTest.sharp';
$test = new App\Shop\CheckoutTest();
$test->__sharpStartTest();
echo "in a child process: ", (new Sharp\Container())->get('App\Shop\Checkout')->usedMailer()->name(), "\n";
$test->__sharpEndTest();
PHP;
echo shell_exec(escapeshellarg(getenv('TEST_PHP_EXECUTABLE')) . ' -n -r ' . escapeshellarg($child) . ' ' . escapeshellarg(__DIR__) . ' ' . escapeshellarg($root));
?>
--EXPECT--
before the test: smtp
while the test runs: log
after it ends: smtp
in a child process: log
