--TEST--
Under a coding agent, sharp build, test and run show each error's line of code, its second place included
--FILE--
<?php
require __DIR__ . '/sharp_run.inc';

$scratch = sys_get_temp_dir() . '/sharp-sharp-error-lines-' . getmypid();
remove_project($scratch);
mkdir($scratch);
$scratch = realpath($scratch);
sharp_install($scratch);

sharp($scratch, 'new console hello');
$hello = "$scratch/hello";
// One error with a second place in another file: the method a class leaves out.
file_put_contents("$hello/app/Word.sharp", <<<'SHARP'
namespace App;

internal abstract class Word
{
    public abstract string text();
}
SHARP);
file_put_contents("$hello/app/Loud.sharp", <<<'SHARP'
namespace App;

internal class Loud : Word
{
}
SHARP);

// The output of `sharp $command` in the project under the environment $variable names, and no format of CI or the suite.
function under(string $scratch, string $variable, string $command): string
{
    exec('cd ' . escapeshellarg("$scratch/hello") . " && exec env -u MAGO_REPORTING_FORMAT -u GITHUB_ACTIONS -u GITLAB_CI $variable " . escapeshellarg("$scratch-install/bin/sharp") . " --no-version-check --colors never $command 2>&1", $output);

    return implode("\n", $output);
}

$shown = fn (string $output): string => str_contains($output, 'internal class Loud : Word')
    && str_contains($output, 'public abstract string text();') ? 'both lines' : $output;

foreach (['CLAUDECODE=1', 'CODEX_SANDBOX=1', 'GEMINI_CLI=1', 'OPENCODE_CLIENT=1'] as $agent) {
    echo "$agent build: ", $shown(under($scratch, $agent, 'build')), "\n";
}
foreach (['test', 'run'] as $command) {
    echo "CLAUDECODE=1 $command: ", $shown(under($scratch, 'CLAUDECODE=1', $command)), "\n";
}

remove_install($scratch);
remove_project($scratch);
?>
--EXPECT--
CLAUDECODE=1 build: both lines
CODEX_SANDBOX=1 build: both lines
GEMINI_CLI=1 build: both lines
OPENCODE_CLIENT=1 build: both lines
CLAUDECODE=1 test: both lines
CLAUDECODE=1 run: both lines
