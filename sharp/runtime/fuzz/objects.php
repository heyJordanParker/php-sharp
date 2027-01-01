<?php

declare(strict_types=1);

/*
 * Makes objects of PHP's own classes, calls random methods of them in random order, loops over them, copies and compares
 * them, and compares what each gives with PHP's. `objects.php <seed> <seconds> [<pattern of classes> [leaks]]`
 */

require __DIR__ . '/compare.php';
require __DIR__ . '/values.php';

const MADE = [
    'ArrayObject' => ['[3, 1, 2]', "['b' => 1, 'a' => [2]]", ''],
    'ArrayIterator' => ['[3, 1, 2]', "['b' => 1, 'a' => [2]]", ''],
    'RecursiveArrayIterator' => ['[3, [1, [4]], 2]'],
    'RecursiveIteratorIterator' => ['new RecursiveArrayIterator([3, [1, [4]], 2])', 'new RecursiveArrayIterator([[1], []]), 1', 'new RecursiveArrayIterator([[1, [2]], 5]), 2'],
    'AppendIterator' => [''],
    'CachingIterator' => ["new ArrayIterator(['a', 'b'])", 'new ArrayIterator([1, 2, 3]), 256', "new ArrayIterator(['x' => 'y']), 1"],
    'LimitIterator' => ['new ArrayIterator([1, 2, 3, 4]), 1, 2', 'new ArrayIterator([1, 2, 3, 4]), 2'],
    'IteratorIterator' => ['new ArrayIterator([1, 2])'],
    'InfiniteIterator' => ['new ArrayIterator([1, 2])'],
    'NoRewindIterator' => ['new ArrayIterator([1, 2])'],
    'CallbackFilterIterator' => ['new ArrayIterator([1, 2, 3]), fn ($one) => $one > 1'],
    'RegexIterator' => ["new ArrayIterator(['a', 'b1', 'c2']), '/\\d/'"],
    'MultipleIterator' => [''],
    'EmptyIterator' => [''],
    'SplDoublyLinkedList' => [''],
    'SplQueue' => [''],
    'SplStack' => [''],
    'SplMinHeap' => [''],
    'SplMaxHeap' => [''],
    'SplPriorityQueue' => [''],
    'SplFixedArray' => ['3', '0'],
    'SplObjectStorage' => [''],
    'WeakMap' => [''],
    'DateTime' => ["'2024-02-29 12:00'", "'2023-01-31', new DateTimeZone('Europe/Berlin')"],
    'DateTimeImmutable' => ["'2024-02-29 12:00'", "'1999-12-31 23:59:59.5', new DateTimeZone('America/New_York')"],
    'DateTimeZone' => ["'Europe/Paris'", "'+02:00'", "'UTC'"],
    'DateInterval' => ["'P1Y2M3DT4H5M6S'", "'P2W'"],
    'DatePeriod' => ["new DateTime('2024-01-01'), new DateInterval('P1D'), 3"],
    'Exception' => ["'why', 3", "'outer', 1, new Error('inner')"],
    'ErrorException' => ["'why', 3, 4, 'f.php', 9"],
];

/** An argument for a parameter of PHP's own method. */
function given(ReflectionParameter $parameter, string $class): string
{
    $name = $parameter->getName();
    $type = (string) ($parameter->getType() ?? 'mixed');
    if (mt_rand(0, 60) === 0) {
        return value();
    }

    return match (true) {
        $name === 'callback' => pick(["'strcmp'", 'fn ($a = 0, $b = 0) => $b <=> $a']),
        in_array($name, ['object', 'obj'], true) => pick(['$o', '$p', '$s', 'new stdClass']),
        $name === 'iterator' => 'new ArrayIterator([5, 6])',
        $name === 'storage' => '$o',
        $name === 'timezone' => "new DateTimeZone('Asia/Tokyo')",
        $name === 'interval' => "new DateInterval('P1M')",
        str_contains($type, 'DateTimeInterface') => "new DateTimeImmutable('2020-05-05')",
        $name === 'modifier' => literal(pick(['+1 day', 'last day of', 'noon', '-3 weeks', 'bogus', '2020-01-01', 'first monday of january 2022', '+1 month'])),
        in_array($name, ['index', 'offset', 'key', 'size', 'flags', 'mode', 'iteratorClass'], true) => $name === 'iteratorClass' ? "'ArrayIterator'" : pick(['0', '1', '2', '3', '-1', "'a'", "'1'", '5', 'null', '$s']),
        $name === 'priority' => (string) mt_rand(0, 3),
        $name === 'format' => literal(pick(['Y-m-d H:i:s.u T P e', 'D, d M y N jS z t L o W', 'U v B G g h A', '%a %R %y-%m-%d %h:%i:%s %f', '%%', '\\Y\\\\ c r'])),
        $name === 'class' => 'null',
        str_contains($type, 'int') => (string) mt_rand(-3, 40),
        str_contains($type, 'array') => pick(['[1, 2]', "['x' => 1]", '[]', '$o', listed()]),
        str_contains($type, 'bool') => pick(['true', 'false']),
        str_contains($type, 'string') => literal(text()),
        default => pick(['1', "'a'", '[1]', '$o', '$s', 'null', '2.5', "'longer than a small text'"]),
    };
}

function call(ReflectionClass $class, string $on): string
{
    $methods = array_values(array_filter($class->getMethods(ReflectionMethod::IS_PUBLIC), static fn (ReflectionMethod $method): bool =>
        !$method->isStatic() && !$method->isAbstract() && !$method->isConstructor()
            && !in_array($method->getName(), ['__wakeup', '__unserialize', '__debugInfo', '__clone', 'getTrace', 'getTraceAsString', '__toString', '__set_state', 'unserialize'], true)));
    $name = $class->getName();
    $one = pick($methods);
    $arguments = [];
    foreach ($one->getParameters() as $parameter) {
        if ($parameter->isOptional() && mt_rand(0, 1)) {
            break;
        }
        $arguments[] = given($parameter, $name);
    }

    return match (mt_rand($class->implementsInterface(ArrayAccess::class) ? 0 : 8, 24)) {
        0 => "foreach ($on as \$k => \$v) { \$r[] = is_object(\$k) ? 'k' : \$k; \$r[] = is_object(\$v) ? 'v' : \$v; if (count(\$r) > 90) { break; } }",
        1 => '$p = clone $o;',
        2 => "\$r[] = $on == \$p;",
        3 => "\$r[] = gettype($on);",
        4 => "\$r[] = isset({$on}[" . pick(['0', '1', "'a'", '$s']) . ']);',
        5 => "unset({$on}[" . pick(['0', '1', "'a'", '$s']) . ']);',
        6 => "{$on}[" . pick(['0', '1', "'a'", '$s', '']) . '] = ' . pick(['5', "'five'", '[5]', '$s', '$o']) . ';',
        7 => "\$r[] = {$on}[" . pick(['0', '1', "'a'", '$s']) . '];',
        8 => "ob_start(); var_dump($on); \$r[] = preg_replace('/#\\d+/', '#', ob_get_clean());",
        9 => "\$r[] = serialize($on);",
        10 => "\$p = unserialize(serialize($on));",
        11 => "\$r[] = json_encode($on);",
        default => "\$r[] = {$on}->" . $one->getName() . '(' . implode(', ', $arguments) . ');',
    };
}

$leaks = ($argv[4] ?? '') === 'leaks';
$classes = array_values(array_filter(array_keys(MADE), static fn (string $class): bool => preg_match('/^(' . ($argv[3] ?? '.*') . ')$/', $class) === 1));
rounds($leaks ? 'object-leaks' : 'objects', (int) $argv[1], (int) $argv[2], static function () use ($classes, $leaks): array {
    $cases = [];
    for ($case = 0; $case < ($leaks ? 40 : 200); $case++) {
        $name = pick($classes);
        $class = new ReflectionClass($name);
        $code = "\$r = []; \$s = new stdClass; \$o = new $name(" . pick(MADE[$name]) . '); $p = $o; ';
        for ($left = mt_rand(1, 9); $left > 0; $left--) {
            $code .= 'try { ' . call($class, mt_rand(0, 4) ? '$o' : '$p') . ' } catch (\Throwable $t) { ' . ($leaks ? 'Threw::$times++;' : '$r[] = get_class($t) . $t->getMessage();') . ' } ';
        }
        $cases[] = [$name, $leaks ? "return grown(function () { $code });" : "$code return [array_map(fn (\$one) => is_object(\$one) ? get_class(\$one) : \$one, \$r)];"];
    }

    return $cases;
});
