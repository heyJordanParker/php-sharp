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

// What a test that ran too long was doing: the innermost place in the project's own code.
pcntl_async_signals(true);
pcntl_signal(SIGTERM, function () use (&$running) {
    $stack = array_values(array_filter((new Exception())->getTrace(), fn ($step) => isset($step['file']) && $step['file'] !== __FILE__));
    echo "\n", json_encode(['at' => $running, 'stuck' => array_map(fn ($step) => $step['file'] . ':' . $step['line'], $stack)]), "\n";
    exit(1);
});
$mode = $_SERVER['argv'][1] ?? '';
if ($mode === 'run') {
    $share = (int) $_SERVER['argv'][2];
    $of = (int) $_SERVER['argv'][3];
    // The cases are dealt in turn, so a slow class spreads over the processes.
    $mine = array_filter(test_cases(), fn (int $at): bool => $at % $of === $share && $at >= (int) getenv('SKIP_TO'), ARRAY_FILTER_USE_KEY);
    // Named before the first one runs, so each one this process ends without reporting still fails. The line break
    // ends whatever loading a class printed.
    $named = [];
    foreach ($mine as $at => [, , , $label, $test]) {
        $named[] = ['at' => $at, 'label' => $label, 'test' => $test];
    }
    echo "\n", json_encode(['cases' => $named]), "\n";
    foreach ($mine as $at => [$class, $method, $values, , , $failure]) {
        if ($failure !== null) {
            echo json_encode(['at' => $at, 'failure' => $failure]), "\n";
            continue;
        }
        $running = $at;
        echo json_encode(['at' => $at, 'starts' => $label]), "\n";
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
            $failure = ($frame['file'] ?? $thrown->getFile()) . ':' . ($frame['line'] ?? $thrown->getLine()) . ': '
                . ($expected ? $thrown->getMessage() : $thrown::class . ': ' . $thrown->getMessage());
        }
        echo json_encode(['at' => $at, 'failure' => $failure]), "\n";
    }
    exit(0);
}

fwrite(fopen('php://stderr', 'w'), "usage: tests.php run <share> <of>\n");
exit(2);
