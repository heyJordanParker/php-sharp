<?php

declare(strict_types=1);

/*
 * Runs random programs over a few variables, which share, copy, nest, loop over and throw away arrays, objects, closures
 * and references, and compares what each prints and leaves with PHP's. `programs.php <seed> <seconds>`
 * With `leaks` as a third argument, it runs each on the native runtime alone, over and over, and reports one whose
 * memory grows.
 */

require __DIR__ . '/compare.php';
require __DIR__ . '/values.php';

const CLASSES = <<<'PHP'

    class Node {
        public $value; public $next; public static $made = 0; private $own = [];
        public function __construct($value = null, $next = null) { $this->value = $value; $this->next = $next; self::$made++; }
        public function put($key, $value) { $this->own[$key] = $value; return $this; }
        public function &own() { return $this->own; }
        public function each($call) { foreach ($this->own as $key => $one) { $call($one, $key); } return $this; }
    }
    class Loud { public $name; public $holds; public function __construct($name, $holds = null) { $this->name = $name; $this->holds = $holds; } public function __destruct() { echo '~', $this->name; } }
    class Magic implements ArrayAccess, IteratorAggregate, Countable {
        private $held = [];
        public function __get($name) { echo 'g'; return $this->held[$name] ?? null; }
        public function __set($name, $value) { echo 's'; $this->held[$name] = $value; }
        public function __isset($name) { echo 'i'; return isset($this->held[$name]); }
        public function __unset($name) { echo 'u'; unset($this->held[$name]); }
        public function __call($name, $arguments) { return [$name, $arguments]; }
        public function offsetExists(mixed $key): bool { echo 'E'; return isset($this->held[$key]); }
        public function offsetGet(mixed $key): mixed { echo 'G'; return $this->held[$key] ?? null; }
        public function offsetSet(mixed $key, mixed $value): void { echo 'S'; if ($key === null) { $this->held[] = $value; } else { $this->held[$key] = $value; } }
        public function offsetUnset(mixed $key): void { echo 'U'; unset($this->held[$key]); }
        public function getIterator(): Iterator { return new ArrayIterator($this->held); }
        public function count(): int { return count($this->held); }
        public function __clone() { echo 'C'; }
    }
    function change(&$one, $two) { $one = $two; return $one; }
    function pair(&$one, $key) { $one = [$key, $one]; }
    function count_up() { static $n = 0; return ++$n; }
    function grow(array &$one) { $one[] = count($one); }
    function kept($one) { static $kept = []; $kept[] = $one; if (count($kept) > 3) { array_shift($kept); } return count($kept); }
    function walk($one) { try { foreach ($one as $key => $value) { $got = yield $key => $value; if ($got) { echo '<', $got, '>'; } } return 'end'; } finally { echo 'f'; } }
    function deep($one, $left) { return $left > 0 ? [deep($one, $left - 1), $one] : $one; }

    PHP;

const NAMES = ['a', 'b', 'c', 'd', 'e'];

function variable(string $other = ''): string
{
    return '$' . pick(array_diff(NAMES, [substr($other, 1)]));
}

/** A place: a variable, or a part of one. */
function place(int $depth = 0): string
{
    $place = variable();
    for ($more = mt_rand(0, 3) ? mt_rand(0, 1) : 2; $more > 0; $more--) {
        $place .= mt_rand(0, 5) ? '[' . key_() . ']' : '->' . pick(['value', 'next', 'name', 'x']);
    }

    return $place;
}

/** A place a program writes: run text takes a write one level into an array, and refuses a deeper one. */
function target(): string
{
    return match (mt_rand(0, 3)) {
        0 => variable(),
        1 => variable() . '->' . pick(['value', 'next', 'name', 'x']),
        default => variable() . '[' . key_() . ']',
    };
}

function entry(string $other = ''): string
{
    return variable($other) . (mt_rand(0, 2) ? '[' . key_() . ']' : '');
}

function key_(): string
{
    return match (mt_rand(0, 6)) {
        0 => "'x'", 1 => "'y'", 2 => '$i', 3 => "'1'", default => (string) mt_rand(0, 4),
    };
}

function expression(int $depth = 0): string
{
    $one = static fn (): string => expression($depth + 1);

    return match (mt_rand(0, $depth > 2 ? 8 : 48)) {
        0 => (string) mt_rand(-3, 300),
        1 => pick(['null', 'true', 'false', '1.5', '-0.0']),
        2 => pick(["'a'", "'bc'", "''", "'12'", "'a longer text than any small one'", '"é"']),
        3, 4, 5, 6, 7 => place(),
        8 => variable(),
        9, 10 => '[' . $one() . ', ' . $one() . ']',
        11 => "['x' => " . $one() . ", 'y' => " . $one() . ', ' . $one() . ']',
        12 => '[' . $one() . ', ...(is_array(' . variable() . ') ? ' . variable() . ' : [])]',
        13 => '[' . $one() . ', ' . variable() . ', ' . variable() . ']',
        14 => 'new Node(' . $one() . ', ' . $one() . ')',
        15 => 'new Loud(' . mt_rand(1, 99) . ', ' . $one() . ')',
        16 => 'new Magic',
        17 => '(object) ' . '[' . $one() . ", 'x' => " . $one() . ']',
        18 => 'clone ' . variable(),
        19 => '(array) ' . $one(),
        20 => "($" . pick(NAMES) . " ?? " . $one() . ')',
        21 => '(' . $one() . pick([' . ', ' + ', ' == ', ' === ', ' <=> ', ' && ', ' - ', ' * ', ' ?: ', ' < ']) . $one() . ')',
        22 => 'change(' . entry() . ', ' . $one() . ')',
        23 => 'kept(' . $one() . ')',
        24 => 'deep(' . $one() . ', 2)',
        25 => pick(['array_values', 'array_keys', 'array_reverse', 'array_unique', 'array_flip', 'array_filter', 'serialize', 'count', 'array_sum', 'array_pop', 'array_shift', 'end', 'reset', 'current', 'next', 'key', 'sort', 'rsort', 'ksort', 'asort', 'implode', 'json_encode', 'gettype', 'var_export', 'array_is_list', 'iterator_to_array', 'array_key_last', 'is_callable', 'spl_object_id', 'get_debug_type'])
            . '(' . variable() . ')',
        26 => pick(['array_merge', 'array_replace', 'array_diff_key', 'array_intersect_key', 'array_combine', 'array_push', 'array_unshift', 'array_fill_keys', 'in_array', 'array_search', 'array_merge_recursive', 'array_column', 'array_pad'])
            . '(' . variable() . ', ' . $one() . ')',
        27 => 'array_splice(' . variable() . ', ' . mt_rand(-2, 3) . ', ' . mt_rand(0, 2) . ', ' . $one() . ')',
        28 => 'array_map(fn ($one) => ' . pick(['[$one, $i]', '$one', 'kept($one)']) . ', ' . variable() . ')',
        29 => 'usort(' . variable() . ', fn ($one, $two) => serialize($one) <=> serialize($two))',
        30 => '(fn () => ' . variable() . ')()',
        31 => '(function () use (&' . ($name = variable()) . ') { ' . $name . '[] = 1; return ' . $name . '; })()',
        32 => 'function ($x = 1) use (' . variable() . ') { return [$x]; }',
        33 => 'walk(' . $one() . ')',
        34 => '(' . variable() . ' instanceof Generator ? [' . ($name = variable()) . ' instanceof Generator ? ' . $name . '->current() : 0] : 1)',
        35 => 'match (true) { ' . variable() . ' == 1 => ' . $one() . ', default => ' . $one() . ' }',
        36 => 'isset(' . place() . ')',
        37 => 'empty(' . place() . ')',
        38 => '(string) ' . place(),
        39 => 'new ArrayObject(' . pick(['[1, 2]', '[]', '(array) ' . variable()]) . ')',
        40 => 'SplFixedArray::fromArray([' . $one() . ', 2])',
        41 => 'array_walk(' . variable() . ", 'pair')",
        42 => 'substr((string) ' . place() . ', ' . mt_rand(-3, 3) . ')',
        43 => 'str_replace(' . "'a', " . $one() . ', ' . variable() . ')',
        44 => 'count_up()',
        45 => 'compact(' . "'a', 'b')",
        46 => 'iterator_to_array(walk((array) ' . variable() . '), true)',
        47 => '(int) ' . place(),
        48 => '(bool) ' . place(),
    };
}

function block(int $depth): string
{
    $text = '';
    for ($left = mt_rand(1, 3); $left > 0; $left--) {
        $text .= statement($depth + 1) . ' ';
    }

    return $text;
}

function statement(int $depth = 0): string
{
    $name = variable();

    return match (mt_rand(0, $depth > 2 ? 18 : 33)) {
        0, 1, 2, 3 => $name . ' = ' . expression() . ';',
        4, 5 => target() . ' = ' . expression() . ';',
        6 => $name . '[] = ' . expression() . ';',
        7 => $name . ' = &' . variable() . ';',
        8 => $name . ' = &' . entry($name) . ';',
        9 => $name . '[' . key_() . '] = &' . variable($name) . ';',
        10 => 'unset(' . variable() . '->' . pick(['value', 'name', 'x']) . ');',
        11 => 'unset(' . $name . ');',
        12 => entry() . pick([' .= ', ' += ', ' ??= ', ' -= ', ' *= ']) . expression(1) . ';',
        13 => entry() . pick(['++', '--']) . ';',
        14 => '[' . variable() . ', ' . variable() . '] = [' . expression(1) . ', ' . expression(1) . '];',
        15 => "['x' => " . variable() . ', 1 => ' . variable() . '] = ' . expression(1) . ';',
        16 => 'grow(' . $name . ');',
        17 => 'if (is_array(' . $name . ')) { ' . $name . '[] = ' . expression(1) . '; ' . $name . '[' . key_() . '] = ' . $name . '; }',
        18 => 'if (is_string(' . $name . ') && ' . $name . " !== '') { " . $name . '[' . mt_rand(0, 3) . "] = 'Z'; }",
        19, 20 => 'foreach ((array) ' . $name . ' as $i => $v) { ' . block($depth) . '}',
        21, 22 => 'if (is_array(' . $name . ')) { $n = 0; foreach (' . $name . ' as $i => &$v) { if ($n++ > 6) { break; } ' . block($depth) . pick(['', '$v = ' . expression(1) . ';']) . '} ' . pick(['unset($v); ', '']) . '}',
        23 => 'for ($i = 0; $i < 3; $i++) { ' . block($depth) . '}',
        24 => 'try { ' . block($depth) . 'throw new Exception("t"); } catch (Exception $t) { echo $t->getMessage(); ' . block($depth) . '} finally { ' . block($depth) . '}',
        25 => 'if (' . expression(1) . ') { ' . block($depth) . '} else { ' . block($depth) . '}',
        26 => 'if (' . $name . ' instanceof Node) { ' . $name . '->put(' . key_() . ', ' . expression(1) . '); $o = ' . $name . '->own(); $o[] = ' . expression(1) . '; unset($o); }',
        27 => 'if (' . $name . ' instanceof Magic) { ' . $name . '[] = ' . expression(1) . '; ' . $name . '->x = 1; isset(' . $name . '[0]); echo count(' . $name . '); }',
        28 => 'if (' . $name . ' instanceof Generator) { try { ' . $name . '->' . pick(['next()', 'send(5)', 'current()', 'rewind()', 'valid()', 'getReturn()', 'throw(new Exception("g"))']) . '; } catch (Exception $t) { echo $t->getMessage(); } }',
        29 => '$f = function () use (&' . $name . ', $i) { ' . block($depth) . 'return ' . $name . '; }; ' . variable() . ' = $f(); unset($f);',
        30 => 'echo gettype(' . place() . ');',
        31 => 'switch (' . $name . ') { case 1: ' . block($depth) . 'break; case "a": ' . block($depth) . 'default: ' . block($depth) . '}',
        32 => '$w = ' . expression(1) . '; if (is_object($w)) { $r = WeakReference::create($w); unset($w); echo $r->get() === null ? "gone" : "held"; }',
        33 => $name . ' = ' . expression() . '; $c = ' . $name . '; ' . $name . '[' . key_() . '] = ' . expression(1) . ';',
    };
}

function program(): string
{
    // Each exception leaks, so a run for leaks counts none that throws.
    $text = '$a = [1, 2, 3]; $b = [7, \'x\' => 5]; $c = \'text\'; $d = new Node(1); $e = [[4], \'y\' => 6]; $i = $v = $n = 0; $t = null; ';
    for ($left = mt_rand(3, 9); $left > 0; $left--) {
        $text .= 'try { ' . statement() . ' } catch (\Throwable $thrown) { echo get_class($thrown), ":", $thrown->getMessage(); } ';
    }

    return $text;
}

$leaks = ($argv[3] ?? '') === 'leaks';
$head = HEAD . CLASSES;
rounds($leaks ? 'leaks' : 'programs', (int) $argv[1], (int) $argv[2], static function () use ($leaks): array {
    $cases = [];
    for ($case = 0; $case < ($leaks ? 20 : 120); $case++) {
        $program = program();
        $cases[] = [$leaks ? 'leak' : 'program', $leaks ? 'return grown(function () { ' . str_replace(['$thrown) {', '$t) {'], ['$thrown) { Threw::$times++;', '$t) { Threw::$times++;'], $program) . ' });' : $program . 'return [[$a, $b, $c, $d, $e]];'];
    }

    return $cases;
}, $head);
