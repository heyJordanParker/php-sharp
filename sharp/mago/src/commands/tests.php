<?php

// This process starts while `sharp test` still builds the project, so what most tests load of the standard library is
// read first, and what the last build wrote, which most edits leave as it was.
$library = Sharp\Internal\libraryFolder();
// A build writes a file by a rename, so one it wrote has another number.
$written = fn (string $file) => is_file($file) ? [fileinode($file), filesize($file), filectime($file)] : null;
$read = [];
foreach ([__DIR__ . '/autoload.php', __DIR__ . '/exports.php', __DIR__ . '/classes.php', "$library/autoload.php",
    "$library/library/Sharp/Module.sharp", "$library/library/Sharp/Internal/Expectations.sharp",
    "$library/library/Sharp/Testing/Expect.sharp", "$library/library/Sharp/Testing/FakeClock.sharp",
    "$library/library/Sharp/Time/Clock.sharp", "$library/library/Sharp/Time/Instant.sharp"] as $file) {
    if (is_file($file)) {
        $read[$file] = $written($file);
        Sharp\Internal\readAhead($file);
    }
}
$listed = json_decode(Sharp\Internal\waitForBuild(), true);
clearstatcache();
foreach ($read as $file => $before) {
    if ($written($file) !== $before) {
        opcache_invalidate($file, true);
    }
}

require __DIR__ . '/autoload.php';

const TEST = 'Sharp\Testing\Test';

// The cases of the listed test `$name`, `Class::method`: its class, its method, and the arguments of each case, or why
// no case can be read for it. Only the classes of the tests a process takes are loaded.
function cases_of(string $name): array
{
    [$class, $method] = explode('::', $name, 2);
    try {
        $reflected = method_exists($class, $method) ? new ReflectionMethod($class, $method) : null;
        $attributes = $reflected?->isPublic() ? $reflected->getAttributes(TEST) : [];
        if ($attributes === []) {
            return ['why' => "sharp can't run it: the class has no public [Test] method of this name"];
        }
        $given = $attributes[0]->getArguments();
        $arguments = $given['arguments'] ?? $given[0] ?? null;

        return [
            'class' => $class,
            'method' => $reflected,
            'values' => $arguments === null ? [[]] : array_map(fn ($argument) => [$argument], array_values($arguments)),
            'filled' => method_exists($class, '__sharpStartTest'),
        ];
    } catch (Throwable $thrown) {
        return ['why' => "sharp can't run it: " . $thrown::class . ': ' . $thrown->getMessage()];
    }
}

// Each report starts with a record separator, which ends whatever was printed before it.
function report(array $said): void
{
    echo "\x1e" . json_encode($said) . "\n";
}

// Runs one case on a fresh object, in an app of its own: no service and no static holds what an earlier test left there.
// Returns how it failed, or null.
function failure_of(array $test, array $values, bool $detailed): ?string
{
    try {
        try {
            $object = new $test['class']();
            if ($test['filled']) {
                $object->__sharpStartTest();
            } else {
                Sharp\Internal\startTest($test['class']);
            }
            $test['method']->invokeArgs($object, $values);
        } finally {
            Sharp\Internal\endTest();
        }
    } catch (Throwable $thrown) {
        $expected = $thrown instanceof Sharp\Testing\ExpectationFailed;
        $frame = $expected ? (array_values(array_filter($thrown->getTrace(), fn ($step) => isset($step['file'])))[0] ?? []) : [];
        $said = $expected
            ? preg_replace('/^Expectation failed: /', '', ($detailed ? $thrown->full : null) ?? $thrown->getMessage())
            : $thrown::class . ': ' . $thrown->getMessage();

        return ($frame['file'] ?? $thrown->getFile()) . ':' . ($frame['line'] ?? $thrown->getLine()) . ': ' . $said;
    }

    return null;
}

// What a test that ran past its limit was doing: the places in the project's own code, the innermost first.
pcntl_async_signals(true);
// Sent by `sharp test` alone, at a test's limit, so a test and its program keep SIGTERM for themselves.
pcntl_signal(SIGUSR2, function () {
    $stack = array_values(array_filter((new Exception())->getTrace(), fn ($step) => isset($step['file']) && $step['file'] !== __FILE__));
    report(['stuck' => array_map(fn ($step) => $step['file'] . ':' . $step['line'], $stack)]);
    exit(1);
});

$detailed = getenv('SHARP_TEST_DETAILED') !== false;
$known = [];
// Every class of the project is found through this map, so each copy of this process finds it read.
$files = require __DIR__ . '/classes.php';
$file = $files[explode('::', $listed[0], 2)[0]] ?? null;
if ($file !== null) {
    Sharp\Internal\prepareTests($file);
}
// What runs above this line runs once. Each process of the run is a copy of this one, and goes on from here.
Sharp\Internal\copyProcess();
// The processes take their jobs from one pipe, until `sharp test` closes it.
while ([$test, $case, $count, $stride] = Sharp\Internal\testJob()) {
    // Said before the first case runs, so each one this process ends without reporting still fails.
    report(['took' => [$test, $case, $count, $stride]]);
    if ($count === 0) {
        $known[$test] ??= cases_of($listed[$test]);
        report(['named' => array_map(
            fn (array $values) => '(' . implode(', ', array_map(fn ($value) => json_encode($value), $values)) . ')',
            $known[$test]['values'] ?? [[]],
        )]);
        continue;
    }
    $taken = hrtime(true);
    for ($left = $count; $left > 0;) {
        $known[$test] ??= cases_of($listed[$test]);
        $failure = $known[$test]['why'] ?? failure_of($known[$test], $known[$test]['values'][$case], $detailed);
        if ($failure === null) {
            echo "\x1e{\"failure\":null}\n";
        } else {
            report(['failure' => $failure]);
        }
        $left--;
        // The tests of a slow job are for whichever process is free.
        if ($left > 0 && hrtime(true) - $taken > 10_000_000) {
            report(['gives' => $left]);
            break;
        }
        // A job is of many tests with one case each, or of many cases of one test.
        if ($stride > 0) {
            $test += $stride;
        } else {
            $case++;
        }
    }
}
exit(0);
