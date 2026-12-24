--TEST--
sharp test skips more tests than one environment variable can name
--FILE--
<?php
require __DIR__ . '/sharp_run.inc';

$scratch = sys_get_temp_dir() . '/sharp-sharp-long-skip-test-' . getmypid();
remove_project($scratch);
mkdir($scratch);
$scratch = realpath($scratch);
sharp_install($scratch);

sharp($scratch, 'new web hello');
$hello = "$scratch/hello";

// 1,200 names of 1,000 characters are over 1 MB, past what Linux lets one variable hold and macOS a whole process.
$methods = '';
for ($at = 0; $at < 1200; $at++) {
    $name = 'holds' . str_repeat('x', 990) . $at;
    $methods .= "    [Test]\n    public void $name() => Expect.that(new FakeConsole().written == []);\n";
}
file_put_contents("$hello/tests/LongTests.sharp", "namespace Tests;\n\nimport Sharp.Testing.Expect;\n"
    . "import Sharp.Testing.FakeConsole;\nimport Sharp.Testing.Test;\n\npublic class LongTests\n{\n$methods}\n");
file_put_contents("$hello/tests/ShortTests.sharp", <<<'SHARP'
    namespace Tests;

    import Sharp.Testing.Expect;
    import Sharp.Testing.FakeConsole;
    import Sharp.Testing.Test;

    public class ShortTests
    {
        [Test]
        public void writes()
        {
            const console = new FakeConsole();
            console.writeLine("a");
            Expect.that(console.written == ["a\n"]);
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
edit('tests/ShortTests.sharp', '"a', '"b');
ran('one test edited');

remove_install($scratch);
remove_project($scratch);
?>
--EXPECT--
first run: ✔ Test run with 1,202 tests passed.
one test edited: ✔ Test run with 1 test passed. Skipped 1,201 tests this edit can't reach.
