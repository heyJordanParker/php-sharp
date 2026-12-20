--TEST--
sharp test runs the tests on the engine of its own install, whatever php the PATH names, and an install with no engine prints the one error
--FILE--
<?php
require __DIR__ . '/sharp_run.inc';

// vendor/bin/phpunit starts with the shebang of Composer's binaries, which runs it on the php the PATH names.
$phpunit = "#!/usr/bin/env php\n<?php\necho \"OK (1 test, 1 assertion)\\n\";\n";
$root = program_project('sharp-test-engine', 'vendor', ['vendor/bin/phpunit' => $phpunit, 'tests/phpunit.xml' => "<phpunit/>\n"]);
chmod("$root/vendor/bin/phpunit", 0755);
sharp_install($root);

// A plain php that only prints `plain`, first on the PATH.
$plain = "$root-plain";
mkdir($plain);
file_put_contents("$plain/php", "#!/bin/sh\necho plain\n");
chmod("$plain/php", 0755);

exec('export PATH=' . escapeshellarg($plain . ':' . getenv('PATH')) . '; ' . sharp_command($root, 'test') . ' 2>&1', $output, $status);
$output = array_filter($output, fn ($line) => !str_contains($line, ' INFO '));
echo implode("\n", $output), "\nexit $status\n";

// An install with no engine.
unlink("$root-install/libexec/sharp/php-http");
[$output, $status] = sharp($root, 'test');
echo str_replace($root, '<root>', $output), "\nexit $status\n";

remove_install($root);
remove_project($plain);
remove_project($root);
?>
--EXPECT--
OK (1 test, 1 assertion)
exit 0
error: <root>-install/libexec/sharp/php-http is missing, so <root>-install/bin/sharp is no install. Unpack the sharp release archive for this platform.
exit 1
