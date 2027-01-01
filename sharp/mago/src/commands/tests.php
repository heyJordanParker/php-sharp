<?php

$root = dirname(__DIR__);
require __DIR__ . '/autoload.php';

const TEST = 'Sharp\Testing\Test';
const BROWSER = 'Sharp\Testing\Browser\BrowserConnection';

// Calls the library's line to the browser, which is internal to it, once a test of this process opened a page.
function browser(string $method): ?string
{
    return class_exists(BROWSER, false) ? (new ReflectionMethod(BROWSER, $method))->invoke(null) : null;
}

// Keeps how the page of a failed test looks, and says where.
function picture(string $class, string $method): string
{
    try {
        $picture = browser('picture');
        if ($picture === null) {
            return '';
        }
        is_dir('.sharp/tests') || mkdir('.sharp/tests', recursive: true);
        $file = '.sharp/tests/' . substr(strrchr("\\$class", '\\'), 1) . ".$method.png";

        return file_put_contents($file, $picture) === false ? '' : "\nthe page: $file";
    } catch (Throwable) {
        return '';
    }
}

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
        browser('begin');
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
            // What the library found wrong is told at the line of the test that asked it.
            $found = $expected || $thrown instanceof Sharp\Testing\Browser\BrowserException;
            $library = $found && !$expected ? dirname((new ReflectionClass(BROWSER))->getFileName()) . '/' : null;
            $asked = fn (array $step): bool => isset($step['file']) && ($library === null || !str_starts_with($step['file'], $library));
            $frame = $found ? (array_values(array_filter($thrown->getTrace(), $asked))[0] ?? []) : [];
            $said = $expected
                ? preg_replace('/^Expectation failed: /', '', ($detailed ? $thrown->full : null) ?? $thrown->getMessage())
                : ($found ? '' : $thrown::class . ': ') . $thrown->getMessage();
            $failure = ($frame['file'] ?? $thrown->getFile()) . ':' . ($frame['line'] ?? $thrown->getLine()) . ': ' . $said . picture($class, $method->getName());
        }
        echo "\x1e", json_encode(['at' => $at, 'failure' => $failure]), "\n";
    }
    exit(0);
}

fwrite(fopen('php://stderr', 'w'), "usage: tests.php run <share> <of>\n");
exit(2);
