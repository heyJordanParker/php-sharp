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
pcntl_async_signals(true);
// Sent by `sharp test` alone, at a test's limit, so a test and its program keep SIGTERM for themselves.
pcntl_signal(SIGUSR2, function () use (&$running) {
    $stack = array_values(array_filter((new Exception())->getTrace(), fn ($step) => isset($step['file']) && $step['file'] !== __FILE__));
    echo "\x1e", json_encode(['at' => $running, 'stuck' => array_map(fn ($step) => $step['file'] . ':' . $step['line'], $stack)]), "\n";
    exit(1);
});
if (($_SERVER['argv'][1] ?? '') === 'run') {
    $detailed = getenv('SHARP_TEST_DETAILED') !== false;
    $cases = test_cases();
    $taken = fopen(getenv('SHARP_TEST_NEXT'), 'r+');
    // Takes the first case no process has taken, which the file holds the position of. The process that finds the file
    // empty names the cases.
    $take = function (array $report) use ($cases, $taken): ?int {
        flock($taken, LOCK_EX);
        rewind($taken);
        $held = stream_get_contents($taken);
        $at = (int) $held;
        $next = isset($cases[$at]) ? $at : null;
        rewind($taken);
        fwrite($taken, (string) ($next === null ? $at : $at + 1));
        fflush($taken);
        flock($taken, LOCK_UN);
        if ($held === '') {
            $report['cases'] = array_map(
                fn (int $at, array $case) => ['at' => $at, 'label' => $case[3], 'test' => $case[4]],
                array_keys($cases),
                $cases,
            );
        }
        // A record separator starts each report, which ends whatever was printed before it.
        echo "\x1e", json_encode([...$report, 'next' => $next]), "\n";

        return $next;
    };
    // Each case is taken before the one that ran is reported, so what a process ends without reporting is known.
    for ($at = $take([]); $at !== null; $at = $take(['at' => $at, 'failure' => $failure])) {
        [$class, $method, $values, , , $failure] = $cases[$at];
        if ($failure !== null) {
            continue;
        }
        $running = $at;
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
    }
    exit(0);
}

fwrite(fopen('php://stderr', 'w'), "usage: tests.php run\n");
exit(2);
