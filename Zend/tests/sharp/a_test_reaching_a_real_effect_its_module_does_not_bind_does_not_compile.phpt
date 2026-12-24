--TEST--
A test that reaches a real effect its module doesn't bind is a compile error, through a class it takes, TestServer or an event
--FILE--
<?php
require __DIR__ . '/sharp_run.inc';

$scratch = sys_get_temp_dir() . '/sharp-sharp-real-reach-' . getmypid();
remove_project($scratch);
mkdir($scratch);
$scratch = realpath($scratch);
sharp_install($scratch);

sharp($scratch, 'new web hello');
$hello = "$scratch/hello";
mkdir("$hello/app/Shop");
file_put_contents("$hello/app/Shop/Asker.sharp", <<<'SHARP'
    namespace App.Shop;

    import Sharp.IO.Console;

    public class Asker
    {
        public Asker(private Console console) {}

        public int ask()
        {
            this.console.writeLine("?");

            return 1;
        }
    }
    SHARP);
file_put_contents("$hello/app/Shop/Paid.sharp", <<<'SHARP'
    namespace App.Shop;

    internal event Paid(int total);
    SHARP);
file_put_contents("$hello/app/Shop/Receipts.sharp", <<<'SHARP'
    namespace App.Shop;

    import Sharp.IO.Console;

    internal class Receipts
    {
        public Receipts(private Console console) {}

        internal void send(Paid e) on Paid
        {
            this.console.writeLine("sent");
        }
    }
    SHARP);
file_put_contents("$hello/app/Shop/Till.sharp", <<<'SHARP'
    namespace App.Shop;

    public class Till
    {
        public async int pay(int total)
        {
            await emit new Paid(total);

            return total;
        }
    }
    SHARP);
file_put_contents("$hello/app/Commands.sharp", <<<'SHARP'
    namespace App;

    import App.Shop.Asker;
    import App.Shop.Till;
    import Sharp.System.ExitCode;

    public class Commands
    {
        public Commands(private Asker asker) {}

        public async ExitCode main()
        {
            const total = await new Till().pay(this.asker.ask());

            return total > 0 ? ExitCode.success : ExitCode.failure;
        }
    }
    SHARP);
file_put_contents("$hello/app/Module.sharp", <<<'SHARP'
    namespace App;

    import App.Shop.Asker;

    module
    {
        singleton Asker = Asker;
    }
    SHARP);
file_put_contents("$hello/app/Web.sharp", <<<'SHARP'
    namespace App;

    import App.Home.HomeRoutes;
    import Sharp.IO.Console;
    import Sharp.Net.HttpContext;

    public class Web
    {
        public Web(private Console console) {}

        public void main(HttpContext context)
        {
            this.console.writeLine("request");
            HomeRoutes.map(context);
        }
    }
    SHARP);

// Writes the three tests, each with a test module that binds Console to `$bound`, or with none.
function tests(?string $bound): void
{
    global $hello;
    $module = $bound === null ? '' : "module : App\n{\n    singleton Console = new $bound();\n}\n\n";
    $import = $bound === null ? '' : 'import Sharp.IO.Console;' . "\n" . 'import '
        . ($bound === 'FakeConsole' ? 'Sharp.Testing.FakeConsole' : 'Sharp.IO.SystemConsole') . ";\n";
    $classes = [
        'AskerTests' => [
            'import App.Shop.Asker;',
            "public AskerTests(private Asker asker) {}\n\n    [Test]\n    public void asks()\n    {\n"
                . "        Expect.that(this.asker.ask() == 1);\n    }",
        ],
        'HomeTests' => [
            "import App.Web;\nimport Sharp.Testing.TestServer;",
            "[Test]\n    public void homeAnswers200()\n    {\n"
                . "        Expect.that(new TestServer<Web>().get(\"/\").status == 200);\n    }",
        ],
        'TillTests' => [
            'import App.Shop.Till;',
            "[Test]\n    public async void pays()\n    {\n"
                . "        Expect.that(await new Till().pay(2) == 2);\n    }",
        ],
    ];
    @unlink("$hello/tests/Home/HomeTests.sharp");
    foreach ($classes as $name => [$imports, $body]) {
        file_put_contents(
            "$hello/tests/$name.sharp",
            "namespace App;\n\n$imports\n{$import}import Sharp.Testing.Expect;\nimport Sharp.Testing.Test;\n\n"
                . "{$module}public class $name\n{\n    $body\n}\n",
        );
    }
}

function ran(): void
{
    global $hello, $scratch;
    $command = escapeshellarg("$scratch-install/bin/sharp") . ' --no-version-check --colors never test 2>&1';
    exec('cd ' . escapeshellarg($hello) . " && exec $command", $lines, $status);
    $lines = array_filter($lines, fn ($line) => !str_contains($line, ' INFO '));
    echo preg_replace('/ after [0-9.]+ seconds/', '', implode("\n", $lines)), "\nexit $status\n";
}

tests(null);
ran();
tests('FakeConsole');
ran();
tests('SystemConsole');
ran();

remove_install($scratch);
remove_project($scratch);
?>
--EXPECT--
tests/AskerTests.sharp:12:17:error - real-effect-in-test: `AskerTests.asks` reaches the real `SystemConsole`, through `Asker`.
tests/HomeTests.sharp:11:17:error - real-effect-in-test: `HomeTests.homeAnswers200` reaches the real `SystemConsole`, through `TestServer<Web>` and `Web`.
tests/TillTests.sharp:10:23:error - real-effect-in-test: `TillTests.pays` reaches the real `SystemConsole`, through `Paid`'s listener `Receipts`.
exit 1
✔ Test run with 3 tests passed.
exit 0
✔ Test run with 3 tests passed.
exit 0
