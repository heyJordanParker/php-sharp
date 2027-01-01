<?php

const TEST = 'Sharp\Testing\Test';

// `sharp test` starts some of its processes while it still builds the project, so a process reads nothing of the
// project before `sharp test` says which tests to run. The library is the install's, which no build writes, so its
// files that every test reads are read before that.
// Opened without waiting for a writer, so a process whose `sharp test` is gone reads the end and ends too.
$deals = fopen(getenv('SHARP_TEST_DEALS'), 'rn');
stream_set_blocking($deals, true);
$library = \Sharp\Internal\libraryFolder() . '/library/Sharp';
include_once "$library/Internal/Expectations.sharp";
include_once "$library/Testing/Test.sharp";
// So is the project's class map, which stands when the build leaves it as it is.
$written = @file_get_contents(__DIR__ . '/classes.php');
try {
    $classes = eval('?>' . $written);
} catch (ParseError) {
    $written = false;
}
$list = fgets($deals);
if ($list === false) {
    exit(0);
}
if ($written !== false && $written === @file_get_contents(__DIR__ . '/classes.php')) {
    spl_autoload_register(static function (string $class) use ($classes): void {
        if (isset($classes[$class])) {
            include_once $classes[$class];
        }
    });
}
require __DIR__ . '/autoload.php';

// The cases of the tests the command that starts the runner lists, in a file, as `Class::method`. Only their classes are
// loaded. A test that no case can be read for is a case of its own, with why as its failure.
function test_cases(string $list): array
{
    $listed = [];
    foreach (json_decode(file_get_contents(rtrim($list, "\n")), true) as $test) {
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
$detailed = getenv('SHARP_TEST_DETAILED') !== false;
$cases = test_cases($list);
// Each report starts with a record separator, which ends whatever was printed before it.
echo "\x1e", json_encode(['ready' => true]), "\n";
// A line asks for the name of every case, or deals cases by their places. An empty one ends the process.
while (($told = fgets($deals)) !== false && $told !== "\n") {
    if ($told === "name\n") {
        $named = [];
        foreach ($cases as $at => [, , , $label, $test]) {
            $named[] = ['at' => $at, 'label' => $label, 'test' => $test];
        }
        echo "\x1e", json_encode(['cases' => $named]), "\n";
        continue;
    }
    foreach (array_map(intval(...), explode(' ', rtrim($told, "\n"))) as $at) {
        [$class, $method, $values, , , $failure] = $cases[$at];
        if ($failure !== null) {
            echo "\x1e", json_encode(['at' => $at, 'failure' => $failure]), "\n";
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
        echo "\x1e", json_encode(['at' => $at, 'failure' => $failure]), "\n";
    }
}
