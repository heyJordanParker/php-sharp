<?php

$root = dirname(__DIR__);
require __DIR__ . '/autoload.php';

const TEST = 'Sharp\Testing\Test';

// The cases of the tests the command that starts the runner lists, in a file, as `Class::method`. Only their classes are
// loaded. A test that no case can be read for is a case of its own, with why as its failure.
function test_cases(): array
{
    $listed = [];
    foreach (json_decode(file_get_contents(getenv('SHARP_TEST_LIST')), true) as $test) {
        [$class, $method] = explode('::', $test, 2);
        $listed[$class][$method] = $test;
    }
    $cases = [];
    foreach ($listed as $class => $tests) {
        $why = 'the class has no public [Test] method of this name';
        try {
            foreach ((new ReflectionClass($class))->getMethods(ReflectionMethod::IS_PUBLIC) as $method) {
                $name = $method->getName();
                $attributes = $method->getAttributes(TEST);
                if (!isset($tests[$name]) || $attributes === []) {
                    continue;
                }
                $given = $attributes[0]->getArguments();
                $arguments = $given['arguments'] ?? $given[0] ?? null;
                foreach ($arguments === null ? [[]] : array_map(fn ($argument) => [$argument], $arguments) as $values) {
                    $label = $name . '(' . implode(', ', array_map(fn ($value) => json_encode($value), $values)) . ')';
                    $cases[] = [$class, $method, $values, $label, $tests[$name], null];
                }
                unset($tests[$name]);
            }
        } catch (Throwable $thrown) {
            $why = $thrown::class . ': ' . $thrown->getMessage();
        }
        foreach ($tests as $test) {
            $cases[] = [$class, null, [], $test, $test, "sharp can't run it: $why"];
        }
    }

    return $cases;
}

// What a test that ran past its limit was doing: the places in the project's own code, the innermost first.
// What this process has used: the clock, the processor time of its threads and of the programs it reaped, and the time
// it stood in line for a processor, each in nanoseconds.
function test_used(bool $running = false): array
{
    $work = 0;
    foreach ([getrusage(), getrusage(1)] as $used) {
        $work += ($used['ru_utime.tv_sec'] + $used['ru_stime.tv_sec']) * 1_000_000_000
            + ($used['ru_utime.tv_usec'] + $used['ru_stime.tv_usec']) * 1_000;
    }

    // What the database servers of the test's connections did counts as the test's own. With `$running`, a query that
    // still runs is asked too.
    $servers = explode("\n", Sharp\Internal\serversUsed(true, $running));
    [$served, $stood] = array_map('intval', explode(' ', $servers[0]));

    return [hrtime(true), $work + $served, Sharp\Internal\timeInLine() + $stood, array_slice($servers, 1), $stood];
}

// A case's work, and what it takes on an idle computer: the clock without the time in line, where threads that work
// side by side count once. `stood` is the part of that line its database servers stood in.
function test_took(array $started, bool $running = false): array
{
    [$clock, $work, $inLine, $unseen, $stood] = test_used($running);
    $work -= $started[1];
    $time = max(0, $clock - $started[0] - ($inLine - $started[2]));

    return ['work' => $work, 'time' => $time, 'unseen' => $unseen, 'stood' => $stood - $started[4]];
}

pcntl_async_signals(true);
// Sent by `sharp test` alone, at a test's limit, so a test and its program keep SIGTERM for themselves.
pcntl_signal(SIGUSR2, function () use (&$running, &$started) {
    // A case its servers kept waiting in line may still be under its limit, and runs on.
    // Asking queues for a processor as the queries do, so the time it took counts as time in line.
    static $case = null, $asking = 0;
    if ($case !== $running) {
        [$case, $asking] = [$running, 0];
    }
    $asked = hrtime(true);
    $took = test_took($started, true);
    $asking += hrtime(true) - $asked;
    if ($took['stood'] > 0 && $took['time'] - $asking < (int) getenv('SHARP_TEST_LIMIT')) {
        echo "\x1e", json_encode(['at' => $running, 'still' => true, 'stood' => $took['stood'] + $asking]), "\n";

        return;
    }
    $stack = array_values(array_filter((new Exception())->getTrace(), fn ($step) => isset($step['file']) && $step['file'] !== __FILE__));
    echo "\x1e", json_encode(['at' => $running, 'stuck' => array_map(fn ($step) => $step['file'] . ':' . $step['line'], $stack)] + $took), "\n";
    exit(1);
});
$mode = $_SERVER['argv'][1] ?? '';
if ($mode === 'run') {
    $share = (int) $_SERVER['argv'][2];
    $of = (int) $_SERVER['argv'][3];
    // The cases are dealt in turn, so a slow class spreads over the processes.
    $from = (int) getenv('SHARP_TEST_FROM');
    $detailed = getenv('SHARP_TEST_DETAILED') !== false;
    $mine = array_filter(test_cases(), fn (int $at): bool => $at % $of === $share && $at >= $from, ARRAY_FILTER_USE_KEY);
    // Named before the first one runs, so each one this process ends without reporting still fails. Each report starts
    // with a record separator, which ends whatever was printed before it.
    $named = [];
    foreach ($mine as $at => [, , , $label, $test]) {
        $named[] = ['at' => $at, 'label' => $label, 'test' => $test];
    }
    echo "\x1e", json_encode(['cases' => $named]), "\n";
    foreach ($mine as $at => [$class, $method, $values, , , $failure]) {
        if ($failure !== null) {
            echo "\x1e", json_encode(['at' => $at, 'failure' => $failure]), "\n";
            continue;
        }
        $running = $at;
        $started = test_used();
        try {
            $object = new $class();
            $filled = method_exists($object, '__sharpStartTest');
            if ($filled) {
                $object->__sharpStartTest();
            }
            try {
                $method->invokeArgs($object, $values);
            } finally {
                if ($filled) {
                    $object->__sharpEndTest();
                }
            }
        } catch (Throwable $thrown) {
            $expected = $thrown instanceof Sharp\Testing\ExpectationFailed;
            $frame = $expected ? (array_values(array_filter($thrown->getTrace(), fn ($step) => isset($step['file'])))[0] ?? []) : [];
            $said = $expected
                ? preg_replace('/^Expectation failed: /', '', ($detailed ? $thrown->full : null) ?? $thrown->getMessage())
                : $thrown::class . ': ' . $thrown->getMessage();
            $failure = ($frame['file'] ?? $thrown->getFile()) . ':' . ($frame['line'] ?? $thrown->getLine()) . ': ' . $said;
        }
        echo "\x1e", json_encode(['at' => $at, 'failure' => $failure] + test_took($started)), "\n";
    }
    exit(0);
}

fwrite(fopen('php://stderr', 'w'), "usage: tests.php run <share> <of>\n");
exit(2);
