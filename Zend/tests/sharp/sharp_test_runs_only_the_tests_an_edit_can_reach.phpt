--TEST--
sharp test runs the tests an edit can reach, says how many it skipped, and runs every one with --all
--FILE--
<?php
require __DIR__ . '/sharp_run.inc';

$scratch = sys_get_temp_dir() . '/sharp-sharp-skip-test-' . getmypid();
remove_project($scratch);
mkdir($scratch);
$scratch = realpath($scratch);
sharp_install($scratch);

sharp($scratch, 'new web hello');
$hello = "$scratch/hello";

// The classes sit below App, which uses them, as a test's use of a class alone makes it unused.
mkdir("$hello/app/Shop");
file_put_contents("$hello/app/Shop/Greeter.sharp", <<<'SHARP'
    namespace App.Shop;

    public effect abstract class Greeter
    {
        public abstract string greet();
    }
    SHARP);
file_put_contents("$hello/app/Shop/Loud.sharp", <<<'SHARP'
    namespace App.Shop;

    public effect class Loud : Greeter
    {
        public override string greet() => "HELLO";
    }
    SHARP);
file_put_contents("$hello/app/Shop/Price.sharp", <<<'SHARP'
    namespace App.Shop;

    import Sharp.IO.Console;

    public class Price
    {
        public Price(private Console console) {}

        public void printTax() => this.console.writeLine("12");

        public void printNet() => this.console.writeLine("10");
    }
    SHARP);
file_put_contents("$hello/app/Commands.sharp", <<<'SHARP'
    namespace App;

    import App.Shop.Greeter;
    import App.Shop.Price;
    import Sharp.IO.Console;
    import Sharp.System.ExitCode;

    public class Commands
    {
        public Commands(private Greeter greeter, private Console console) {}

        public ExitCode main()
        {
            const price = new Price(this.console);
            price.printTax();
            price.printNet();

            return this.greeter.greet().length() > 0 ? ExitCode.success : ExitCode.failure;
        }
    }
    SHARP);
file_put_contents("$hello/app/Module.sharp", <<<'SHARP'
    namespace App;

    import App.Shop.Greeter;
    import App.Shop.Loud;

    module
    {
        singleton Greeter = new Loud();
    }
    SHARP);
// The fake the test module binds in place of the app's Loud.
file_put_contents("$hello/tests/Quiet.sharp", <<<'SHARP'
    namespace Tests;

    import App.Shop.Greeter;

    public class Quiet : Greeter
    {
        public override string greet() => "hello";
    }
    SHARP);
file_put_contents("$hello/tests/GreeterTests.sharp", <<<'SHARP'
    namespace Tests;

    import App.Shop.Greeter;
    import Sharp.Testing.Expect;
    import Sharp.Testing.Test;

    module : Tests
    {
        singleton Greeter = Quiet;
    }

    public class GreeterTests
    {
        public GreeterTests(private Greeter greeter) {}

        [Test]
        public void greets()
        {
            Expect.that(this.greeter.greet().length() == 5);
        }
    }
    SHARP);
file_put_contents("$hello/tests/PriceTests.sharp", <<<'SHARP'
    namespace Tests;

    import App.Shop.Price;
    import Sharp.Testing.Expect;
    import Sharp.Testing.FakeConsole;
    import Sharp.Testing.Test;

    public class PriceTests
    {
        [Test]
        public void addsTax()
        {
            const console = new FakeConsole();
            new Price(console).printTax();
            Expect.that(console.written == ["12\n"]);
        }

        [Test]
        public void keepsTheNet()
        {
            const console = new FakeConsole();
            new Price(console).printNet();
            Expect.that(console.written == ["10\n"]);
        }
    }
    SHARP);

function ran(string $step, string $options = ''): void
{
    global $hello, $scratch;
    $command = escapeshellarg("$scratch-install/bin/sharp") . " --no-version-check --colors never test $options";
    exec('cd ' . escapeshellarg($hello) . " && exec $command 2>&1", $lines, $status);
    $last = preg_grep('/^(✔|✘ Test run|No test to run)/u', $lines);
    echo "$step: ", $last === [] ? implode("\n", $lines) : preg_replace('/ after [0-9.]+ seconds/', '', end($last)), "\n";
}

function edit(string $file, string $from, string $to): void
{
    global $hello;
    $code = file_get_contents("$hello/$file");
    if (!str_contains($code, $from)) {
        echo "$file holds no $from\n";
    }
    file_put_contents("$hello/$file", str_replace($from, $to, $code));
}

ran('first run');
ran('no edit');
edit('app/Shop/Loud.sharp', '"HELLO"', '"HOWDY"');
ran('the class the test module replaces');
edit('tests/Quiet.sharp', '"hello"', '"howdy"');
ran('the class the test module binds');
edit('app/Shop/Price.sharp', 'writeLine("12")', 'writeLine("13")');
ran('one method of two, which fails its test');
ran('no edit after a failure');
edit('app/Shop/Price.sharp', 'writeLine("13")', 'writeLine("1" + "2")');
ran('the method, fixed');
ran('no edit after the fix');
edit('app/Home/HomeRoutes.sharp', 'title: "hello"', 'title: "howdy"');
ran('a handler behind TestServer');
edit('app/Home/HomePage.sharphtml', '<h1>@this.title</h1>', '<h1>@this.title!</h1>');
ran('the view of that page');
ran('--all', '--all');

remove_install($scratch);
remove_project($scratch);
?>
--EXPECT--
first run: ✔ Test run with 4 tests passed.
no edit: No test to run. Skipped 4 tests this edit can't reach.
the class the test module replaces: No test to run. Skipped 4 tests this edit can't reach.
the class the test module binds: ✔ Test run with 1 test passed. Skipped 3 tests this edit can't reach.
one method of two, which fails its test: ✘ Test run with 1 test failed with 1 issue. Skipped 3 tests this edit can't reach.
no edit after a failure: ✘ Test run with 1 test failed with 1 issue. Skipped 3 tests this edit can't reach.
the method, fixed: ✔ Test run with 1 test passed. Skipped 3 tests this edit can't reach.
no edit after the fix: No test to run. Skipped 4 tests this edit can't reach.
a handler behind TestServer: ✔ Test run with 1 test passed. Skipped 3 tests this edit can't reach.
the view of that page: ✔ Test run with 1 test passed. Skipped 3 tests this edit can't reach.
--all: ✔ Test run with 4 tests passed.
