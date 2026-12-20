--TEST--
A test class takes its services in its main constructor, filled from its file's test module over the base modules at the start of each test, so each test's are new, in sharp test's process and in a child one
--FILE--
<?php
require __DIR__ . '/Container.inc';

$root = container_project('container-test-class-services', [
    'app/Billing/Mailer.sharp' => "namespace App.Billing;\n\npublic effect abstract class Mailer\n{\n    public abstract void send(string to);\n}\n",
    'app/Billing/NullMailer.sharp' => "namespace App.Billing;\n\npublic class NullMailer : Mailer\n{\n    public override void send(string to) { }\n}\n",
    'app/Billing/FakeMailer.sharp' => "namespace App.Billing;\n\npublic class FakeMailer : Mailer\n{\n    public List<string> sent { get; private set; } = [];\n\n    public override void send(string to)\n    {\n        this.sent.add(to);\n    }\n}\n",
    'app/Billing/Checkout.sharp' => "namespace App.Billing;\n\npublic class Checkout\n{\n    public Checkout(private Mailer mailer) { }\n\n    public void pay(string to)\n    {\n        this.mailer.send(to);\n    }\n}\n",
    'app/Billing/Module.sharp' => "namespace App.Billing;\n\nmodule\n{\n    singleton Mailer = NullMailer;\n    transient Checkout = Checkout;\n}\n",
    'tests/Billing/CheckoutTest.sharp' => <<<'SHARP'
namespace App.Billing;

import Sharp.Testing.Expect;
import Sharp.Testing.Test;

module : App.Billing
{
    singleton FakeMailer = FakeMailer;
    singleton Mailer(FakeMailer fake) = fake;
}

public class CheckoutTest
{
    [Test]
    public void checks() { Expect.that(this.one() == 1); }

    private int one() => 1;

    public CheckoutTest(private Checkout checkout, private FakeMailer mailer) { }

    public string sendsTheReceipt()
    {
        this.checkout.pay("ada@example.com");

        return this.sent();
    }

    public string sendsNothing() => this.sent();

    private string sent() => ["sent:", ...this.mailer.sent].join(" ");
}
SHARP,
]);
require "$root/tests/Billing/CheckoutTest.sharp";

// sharp test creates a new test object for each test, and runs its start and end methods around the test.
foreach (['sendsTheReceipt', 'sendsNothing'] as $name) {
    $test = new App\Billing\CheckoutTest();
    $test->__sharpStartTest();
    echo $test->$name(), "\n";
    $test->__sharpEndTest();
}

// A child process loads the test file again and runs the same methods around the test.
$child = <<<'PHP'
require $argv[1] . '/Container.inc';
container_load($argv[2]);
require $argv[2] . '/tests/Billing/CheckoutTest.sharp';
$test = new App\Billing\CheckoutTest();
$test->__sharpStartTest();
echo "in a child process: ", $test->sendsTheReceipt(), "\n";
$test->__sharpEndTest();
PHP;
echo shell_exec(escapeshellarg(getenv('TEST_PHP_EXECUTABLE')) . ' -n -r ' . escapeshellarg($child) . ' ' . escapeshellarg(__DIR__) . ' ' . escapeshellarg($root));
?>
--EXPECT--
sent: ada@example.com
sent:
in a child process: sent: ada@example.com
