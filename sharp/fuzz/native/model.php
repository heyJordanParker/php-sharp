<?php
// What each construct a generated PHP# program uses does by docs/spec.md, written in plain PHP. A generated program is
// printed twice, as PHP# and as PHP that calls these functions, so running the PHP gives the output the spec says.
// Every operator is a function, so PHP works out its operands from left to right.

declare(strict_types=1);

namespace Model;

class Thrown extends \Exception {}
class ArgumentException extends Thrown {}
class ArgumentOutOfRangeException extends ArgumentException {}
class InvalidOperationException extends Thrown {}
class DivideByZeroException extends Thrown {}
class OverflowException extends Thrown {}

function fits(int|float $value): int
{
    return is_int($value) ? $value : throw new OverflowException();
}

function add(int|float $a, int|float $b): int|float { return is_int($a) && is_int($b) ? fits($a + $b) : (float) $a + (float) $b; }
function sub(int|float $a, int|float $b): int|float { return is_int($a) && is_int($b) ? fits($a - $b) : (float) $a - (float) $b; }
function mul(int|float $a, int|float $b): int|float { return is_int($a) && is_int($b) ? fits($a * $b) : (float) $a * (float) $b; }

function div(int|float $a, int|float $b): int|float
{
    if ($b == 0) {
        throw new DivideByZeroException();
    }
    if (is_int($a) && is_int($b)) {
        return $a === PHP_INT_MIN && $b === -1 ? throw new OverflowException() : intdiv($a, $b);
    }

    return (float) $a / (float) $b;
}

function mod(int $a, int $b): int { return $b === 0 ? throw new DivideByZeroException() : ($b === -1 ? 0 : $a % $b); }
function neg(int|float $a): int|float { return is_int($a) ? fits(-$a) : -$a; }

function pow(int|float $a, int|float $b): int|float
{
    if (!is_int($a) || !is_int($b)) {
        return (float) $a ** (float) $b;
    }

    return $b < 0 ? throw new OverflowException() : fits($a ** $b);
}

function band(int $a, int $b): int { return $a & $b; }
function bor(int $a, int $b): int { return $a | $b; }
function bxor(int $a, int $b): int { return $a ^ $b; }
function bnot(int $a): int { return ~$a; }
// Spec section 19 names ArithmeticError for a negative count and section 24 OverflowException, so no program makes one.
function shl(int $a, int $b): int { return $b > 63 ? 0 : $a << $b; }
function shr(int $a, int $b): int { return $b > 63 ? ($a < 0 ? -1 : 0) : $a >> $b; }
function lt(mixed $a, mixed $b): bool { return cmp($a, $b) < 0; }
function gt(mixed $a, mixed $b): bool { return cmp($a, $b) > 0 && cmp($a, $b) !== 2; }
function le(mixed $a, mixed $b): bool { return cmp($a, $b) <= 0; }
function ge(mixed $a, mixed $b): bool { return cmp($a, $b) === 0 || cmp($a, $b) === 1; }

function cmp(mixed $a, mixed $b): int
{
    if (is_string($a) && is_string($b)) {
        return strcmp($a, $b) <=> 0;
    }
    if (is_float($a) && is_nan($a) || is_float($b) && is_nan($b)) {
        return 2;
    }

    return $a <=> $b;
}

function eq(mixed $a, mixed $b): bool
{
    if (is_int($a) && is_float($b) || is_float($a) && is_int($b)) {
        return (float) $a === (float) $b;
    }
    if (is_float($a) && is_float($b)) {
        return $a == $b;
    }
    if (is_array($a) && is_array($b)) {
        if (count($a) !== count($b)) {
            return false;
        }
        foreach ($a as $key => $value) {
            if (!array_key_exists($key, $b) || !eq($value, $b[$key])) {
                return false;
            }
        }

        return true;
    }
    if ($a instanceof Value && $b instanceof Value) {
        return $a::class === $b::class && eq(get_object_vars($a), get_object_vars($b));
    }
    if ($a instanceof Group && $b instanceof Group) {
        return eq($a->of, $b->of);
    }

    return $a === $b;
}

/** A struct or a case of an enum, which is equal by its fields. */
class Value
{
    public function with(mixed ...$fields): static
    {
        $copy = clone $this;
        foreach ($fields as $name => $value) {
            $copy->$name = $value;
        }

        return $copy;
    }
}

/** A Set: its elements by their key. */
final class Group
{
    public function __construct(public array $of = []) {}
}

/** A Map's or a Set's key as PHP holds it, so "5" and 5 stay two keys. */
function key(mixed $key): string { return is_int($key) ? "i$key" : (is_string($key) ? "s$key" : 'o' . serialize($key)); }

function same(mixed $value): mixed { return $value; }

function show(mixed $value): string
{
    return is_bool($value) ? ($value ? 'true' : 'false') : (string) $value;
}

function cat(mixed ...$parts): string { return implode('', array_map(show(...), $parts)); }
function toInt(float $value): int
{
    return is_nan($value) || $value >= 9223372036854775808.0 || $value < -9223372036854775808.0 ? throw new OverflowException() : (int) $value;
}
function toFloat(int $value): float { return (float) $value; }

function at(array $list, int $index): mixed
{
    return array_key_exists($index, $list) ? $list[$index] : throw new ArgumentOutOfRangeException();
}

function put(array &$list, int $index, mixed $value): mixed
{
    at($list, $index);

    return $list[$index] = $value;
}

function insert(array &$list, int $index, mixed $value): void
{
    if ($index < 0 || $index > count($list)) {
        throw new ArgumentOutOfRangeException();
    }
    array_splice($list, $index, 0, [$value]);
}

function removeAt(array &$list, int $index): mixed
{
    $value = at($list, $index);
    array_splice($list, $index, 1);

    return $value;
}

function removeLast(array &$list): mixed { return $list === [] ? throw new InvalidOperationException() : array_pop($list); }

function remove(array &$list, mixed $value): bool
{
    foreach ($list as $index => $held) {
        if (eq($held, $value)) {
            array_splice($list, $index, 1);

            return true;
        }
    }

    return false;
}

function contains(array $list, mixed $value): bool { return indexOf($list, $value) !== null; }

function indexOf(array $list, mixed $value): ?int
{
    foreach ($list as $index => $held) {
        if (eq($held, $value)) {
            return $index;
        }
    }

    return null;
}

/** Each entry of a Map is its key and its value under the key's name. */
function map(array ...$entries): array
{
    $map = [];
    foreach ($entries as [$key, $value]) {
        $map[key($key)] = [$key, $value];
    }

    return $map;
}

function get(array $map, mixed $key): mixed { return $map[key($key)][1] ?? null; }
function has(array $map, mixed $key): bool { return isset($map[key($key)]); }
function set(array &$map, mixed $key, mixed $value): mixed { $map[key($key)] = [isset($map[key($key)]) ? $map[key($key)][0] : $key, $value]; return $value; }

function drop(array &$map, mixed $key): bool
{
    $had = has($map, $key);
    unset($map[key($key)]);

    return $had;
}

function keys(array $map): array { return array_column($map, 0); }
function values(array $map): array { return array_column($map, 1); }

function group(mixed ...$values): array
{
    $set = [];
    foreach ($values as $value) {
        $set[key($value)] ??= $value;
    }

    return $set;
}

function filter(array $list, \Closure $test): array
{
    $kept = [];
    foreach ($list as $value) {
        if ($test($value)) {
            $kept[] = $value;
        }
    }

    return $kept;
}

function each(array $list, \Closure $change): array
{
    $changed = [];
    foreach ($list as $value) {
        $changed[] = $change($value);
    }

    return $changed;
}

function any(array $list, \Closure $test): bool
{
    foreach ($list as $value) {
        if ($test($value)) {
            return true;
        }
    }

    return false;
}

function all(array $list, \Closure $test): bool { return !any($list, static fn (mixed $value): bool => !$test($value)); }

function first(array $list, \Closure $test): mixed
{
    foreach ($list as $value) {
        if ($test($value)) {
            return $value;
        }
    }

    throw new InvalidOperationException();
}

function firstOrNull(array $list, \Closure $test): mixed
{
    foreach ($list as $value) {
        if ($test($value)) {
            return $value;
        }
    }

    return null;
}

function sumOf(array $list, \Closure $of): int|float
{
    $sum = 0;
    foreach ($list as $value) {
        $sum = add($sum, $of($value));
    }

    return $sum;
}

function fold(array $list, mixed $initial, \Closure $with): mixed
{
    foreach ($list as $value) {
        $initial = $with($initial, $value);
    }

    return $initial;
}

function sortedBy(array $list, \Closure $by, bool $falling = false): array
{
    $keys = each($list, $by);
    $order = array_keys($list);
    usort($order, static fn (int $a, int $b): int => $falling ? cmp($keys[$b], $keys[$a]) : cmp($keys[$a], $keys[$b]));

    return array_map(static fn (int $at): mixed => $list[$at], $order);
}

function distinct(array $list): array
{
    $kept = [];
    foreach ($list as $value) {
        if (!contains($kept, $value)) {
            $kept[] = $value;
        }
    }

    return $kept;
}

function last(array $list): mixed { return $list === [] ? throw new InvalidOperationException() : $list[count($list) - 1]; }
function greatest(array $list): int { return $list === [] ? throw new InvalidOperationException() : max($list); }
function least(array $list): int { return $list === [] ? throw new InvalidOperationException() : min($list); }

function slice(array $list, int $start, ?int $end = null): array
{
    $stop = $end ?? count($list);

    return $start < 0 || $stop < $start || $stop > count($list)
        ? throw new ArgumentOutOfRangeException() : array_slice($list, $start, $stop - $start);
}

function windowed(array $list, int $size): array
{
    if ($size < 1) {
        throw new ArgumentException();
    }
    $windows = [];
    for ($start = 0; $start + $size <= count($list); $start++) {
        $windows[] = array_slice($list, $start, $size);
    }

    return $windows;
}

function chunked(array $list, int $size): array { return $size < 1 ? throw new ArgumentException() : array_chunk($list, $size); }
function clamp(int $value, int $min, int $max): int { return $min > $max ? throw new ArgumentException() : max($min, min($value, $max)); }
function absolute(int $value): int { return $value === PHP_INT_MIN ? throw new OverflowException() : abs($value); }
function floorDiv(int $a, int $b): int { $q = div($a, $b); return mod($a, $b) !== 0 && $a < 0 !== $b < 0 ? $q - 1 : $q; }
function floorMod(int $a, int $b): int { $r = mod($a, $b); return $r !== 0 && $r < 0 !== $b < 0 ? $r + $b : $r; }

function checked(\Closure $of): ?int
{
    try {
        return $of();
    } catch (OverflowException) {
        return null;
    }
}

function length(string $text): int { return mb_strlen($text, 'UTF-8'); }

function substring(string $text, int $start, ?int $end = null): string
{
    $stop = $end ?? length($text);

    return $start < 0 || $stop < $start || $stop > length($text)
        ? throw new ArgumentOutOfRangeException() : mb_substr($text, $start, $stop - $start, 'UTF-8');
}

function find(string $text, string $part): ?int { $at = mb_strpos($text, $part, 0, 'UTF-8'); return $at === false ? null : $at; }
function repeat(string $text, int $times): string { return $times < 0 ? throw new ArgumentException() : str_repeat($text, $times); }
function pad(string $text, int $length, string $with): string { return mb_str_pad($text, $length, $with, STR_PAD_LEFT, 'UTF-8'); }
function characters(string $text): array { return $text === '' ? [] : mb_str_split($text, 1, 'UTF-8'); }
function split(string $text, string $by): array { return explode($by, $text); }
function letter(string $text): bool { return preg_match('/\A\p{L}+\z/u', $text) === 1; }
function digit(string $text): bool { return preg_match('/\A\p{Nd}+\z/u', $text) === 1; }

final class Node
{
    public ?Node $next = null;
    public array $items = [];
    public ?string $label = null;

    public function __construct(public int $value) {}

    public function add(int $by): int
    {
        $this->items[] = $by;

        return $this->value = add($this->value, $by);
    }

    public function relabel(string $to): string
    {
        $was = $this->label ?? 'null';
        $this->label = $to . '!';

        return $was . $to;
    }

    public function total(): int { return sumOf($this->items, static fn (int $item): int => $item); }

    public function push(Node $node): Node
    {
        $node->next = $this;

        return $node;
    }
}

final class Point extends Value
{
    public function __construct(public int $x, public int $y) {}

    public function moved(int $dx, int $dy): Point { return $this->with(x: add($this->x, $dx), y: add($this->y, $dy)); }

    public function plus(Point $other): Point { return new Point(add($this->x, $other->x), add($this->y, $other->y)); }
}

final class Tag extends Value
{
    public function __construct(public string $name, public int $n, public Point $at) {}
}

final class Shape extends Value
{
    private function __construct(public string $case, public array $of) {}

    public static function of(string $case, mixed ...$of): Shape { return new Shape($case, $of); }
}

final class Cell
{
    public function __construct(private \Closure $change, public int $held) {}

    public function step(int $by): int { return $this->held = ($this->change)($this->held, $by); }
}

function falling(array $list, \Closure $by): array { return sortedBy($list, $by, true); }
function sumOfFloats(array $list, \Closure $of): int|float { return sumOf($list, $of); }
function minBy(array $list, \Closure $by): mixed { return $list === [] ? throw new InvalidOperationException() : sortedBy($list, $by)[0]; }
function maxBy(array $list, \Closure $by): mixed { return $list === [] ? throw new InvalidOperationException() : falling($list, $by)[0]; }
function replace(string $text, string $old, string $new): string { return str_replace($old, $new, $text); }

/** What the operator gives, or null where no int holds it. */
function within(int $a, int $b, \Closure $operator): ?int
{
    try {
        return $operator($a, $b);
    } catch (OverflowException) {
        return null;
    }
}

function with(array $list, \Closure $order): array { usort($list, $order); return $list; }

function sortedPairs(array $list, \Closure $by): array
{
    usort($list, static fn (mixed $a, mixed $b): int => $by($a) <=> $by($b));

    return $list;
}

function swapped(array &$list, int $index, mixed $value): mixed
{
    $held = at($list, $index);
    $list[$index] = $value;

    return $held;
}

function scale(string $number): int { return strlen(strrchr($number, '.') ?: '.') - 1; }

/** An operator of Decimal, whose scale is the larger of both, or the sum of both for a product. */
function exact(string $function, string $a, string $b): string
{
    return $function($a, $b, $function === 'bcmul' ? scale($a) + scale($b) : max(scale($a), scale($b)));
}

function rounded(string $number): string { return bcround($number, 1, \RoundingMode::HalfEven); }

/** Runs the `finally` of each generator a loop left. */
function gone(): void { gc_collect_cycles(); }

function called(\Throwable $error): string { return 'Sharp.' . substr(strrchr($error::class, '\\'), 1); }

/** The text Show.sharp writes for a value of the type. */
function text(string $type, mixed $value): string
{
    if (str_ends_with($type, '?')) {
        return $value === null ? 'null' : text(substr($type, 0, -1), $value);
    }
    if (preg_match('/^(?:List|Set)<(.*)>$/', $type, $of)) {
        return '[' . implode(' ', array_map(static fn (mixed $one): string => text($of[1], $one), array_values($value))) . ']';
    }
    if (preg_match('/^Map<(\w+), (.*)>$/', $type, $of)) {
        return '{' . implode(' ', array_map(static fn (array $one): string => text($of[1], $one[0]) . '=' . text($of[2], $one[1]), array_values($value))) . '}';
    }

    return match ($type) {
        'Point' => "($value->x $value->y)",
        'Tag' => "<$value->name $value->n " . text('Point', $value->at) . '>',
        'Node' => "#$value->value" . text('List<int>', $value->items) . text('string?', $value->label) . ($value->next === null ? '' : '>' . $value->next->value),
        'Shape' => match ($value->case) {
            'Dot' => 'Dot',
            'Circle', 'Named' => $value->case . ' ' . $value->of[0],
            'Rect' => "Rect {$value->of[0]} {$value->of[1]}",
            'Many' => 'Many ' . text('List<int>', $value->of[0]),
            'At' => 'At ' . text('Point', $value->of[0]),
        },
        default => show($value),
    };
}

final class Streams
{
    public static array $seen = [];
    public static int $last = 0;

    public static function plain(array $from, Node $log): \Generator
    {
        foreach ($from as $one) {
            yield $one;
            $log->items[] = mod($one, 7);
        }
    }

    public static function guarded(array $from, Node $log): \Generator
    {
        $held = 'held' . count($from);
        try {
            foreach ($from as $one) {
                try {
                    yield $one;
                } finally {
                    $log->items[] = 1;
                }
            }
        } finally {
            $log->items[] = length($held);
        }
    }

    public static function nested(array $from, Node $log): \Generator
    {
        foreach (self::guarded($from, $log) as $one) {
            if ($one === 3) {
                continue;
            }
            yield $one;
            yield from $from;
        }
    }

    public static function escape(string $letter): string
    {
        return match ($letter) {
            '&', 'a' => '&amp;',
            '<' => '&lt;',
            default => digit($letter) ? '0' : $letter,
        };
    }

    public static function pick(int $at, int $other): string { return $at === 0 ? "zero $other;" : ($at > 2 ? 'many;' : "$at $other;"); }

    public static function pair(string $text, int $n): string { return "$text:" . mod($n, 10) . ':' . ($n > 3 ? 'big' : $text); }

    public static function added(array $list, int $item): array { $list[] = $item; return $list; }

    public static function both(array $a, array $b, array $c): array { $a[] = -1; return [...$a, ...$b, ...$c]; }

    public static function touched(Node $node): Node { $node->value = add($node->value, 1); return $node; }
}
