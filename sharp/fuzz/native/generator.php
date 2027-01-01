<?php
// Writes random PHP# programs whose statements are the shapes the native compiler's passes look for, and near misses.

declare(strict_types=1);

namespace Fuzz;

use Random\Engine\Xoshiro256StarStar;
use Random\Randomizer;

final class Generator
{
    private const INTS = [0, 1, 2, 3, 4, 5, 7, 8, 10, 16, 31, 63, 64, 100, 127, 128, 255, 256, 1000, 65535, 2147483647, 2147483648, 4294967295, 9007199254740993];
    private const WORDS = ['', 'a', 'b', 'ab', 'abc', 'x,y', '(', 'é', 'aé', 'naïve', '10', '9', '0', ' pad ', "line\nbreak", '日本', '😀', 'Zebra', 'apple', 'aaa'];
    private const FLOATS = ['0.0', '1.0', '0.5', '1.5', '2.25', '0.1', '3.0', '100.0', '1e10', '0.001', '1e-7', '123456789.125'];

    private Randomizer $random;
    /** @var list<array{string, string, bool}> The name, type and whether code may assign it, innermost last. */
    private array $scope = [];
    private int $names = 0;
    private int $depth = 0;
    /** @var list<array{string, list<string>, string}> The helper's name, parameter types and result. */
    private array $callable = [];
    private int $loops = 0;
    private bool $pure = false;
    private string $result = '';

    /** @var list<string> */
    private array $shapes;

    /** How many seeds after each other use the same shapes. */
    public const GROUP = 12;

    public function __construct(private int $seed)
    {
        $this->random = new Randomizer(new Xoshiro256StarStar($seed));
        $this->shapes = Idioms::chosen(intdiv($seed, self::GROUP));
    }

    public function scenario(string $name): Scenario
    {
        $helpers = [];
        for ($i = $this->below(3); $i >= 0; $i--) {
            $helpers[] = $this->helper("{$name}H$i");
        }
        $this->scope = [];
        $given = [];
        $arguments = [];
        $phpArguments = [];
        foreach (['int', 'int', 'string', 'List<int>', 'bool', 'float'] as $at => $type) {
            $given[] = ["p$at", $type];
            $this->scope[] = ["p$at", $type, false];
        }
        $this->result = '';
        $body = $this->block(4 + $this->below(7), fresh: false);
        foreach ($this->scope as [$held, $type]) {
            $body->of[] = $this->shown($held, $type);
        }
        $this->scope = [];
        foreach ($given as [, $type]) {
            $value = $this->literal($type);
            $arguments[] = $value->sharp();
            $phpArguments[] = $value->php();
        }
        $sharp = implode(', ', array_map(static fn (array $one): string => "$one[1] $one[0]", $given));
        $php = implode(', ', array_map(static fn (array $one): string => "\$$one[0]", $given));

        // The checker refuses a method that nothing calls.
        do {
            $count = count($helpers);
            foreach ($helpers as $at => $helper) {
                $rest = $body->sharp('');
                foreach ($helpers as $other => $held) {
                    $rest .= $other === $at ? '' : $held->body->sharp('');
                }
                preg_match("/{$name}H\\d+\\(/", $helper->head, $call);
                if (!str_contains($rest, "this.$call[0]")) {
                    unset($helpers[$at]);
                }
            }
            $helpers = array_values($helpers);
        } while (count($helpers) < $count);

        return new Scenario($this->seed, $name, $helpers, new Method("void $name($sharp)", "$name($php)", $body), implode(', ', $arguments), implode(', ', $phpArguments));
    }

    private function helper(string $name): Method
    {
        $this->scope = [];
        $types = [];
        for ($i = 1 + $this->below(3); $i > 0; $i--) {
            $types[] = $this->one(['int', 'int', 'int', 'string', 'List<int>', 'Point', 'Shape', 'Node', 'int?', 'List<Point>', 'Map<string, int>']);
        }
        foreach ($types as $at => $type) {
            $this->scope[] = ["p$at", $type, false];
        }
        $result = $this->one(['int', 'int', 'string', 'bool', 'List<int>', 'Point', 'int?', 'Shape', 'List<string>']);
        $this->result = $result;
        $body = $this->block(1 + $this->below(3), fresh: false);
        $value = $this->value($result, 2);
        foreach ($this->scope as [$held, $type]) {
            if (!str_starts_with($held, 'p')) {
                $body->of[] = $this->shown($held, $type);
            }
        }
        $body->of[] = new St(['return ', $value, ';'], ['return ', $value, ';']);
        $sharp = implode(', ', array_map(static fn (string $type, int $at): string => "$type p$at", $types, array_keys($types)));
        $php = implode(', ', array_map(static fn (int $at): string => "\$p$at", array_keys($types)));
        $this->callable[] = [$name, $types, $result];

        return new Method("$result $name($sharp)", "$name($php)", $body, true);
    }

    private function below(int $count): int { return $this->random->getInt(0, $count - 1); }
    private function chance(int $percent): bool { return $this->below(100) < $percent; }
    private function one(array $of): mixed { return $of[$this->below(count($of))]; }
    private function name(): string { return 'v' . $this->names++; }

    /** @return list<array{string, string, bool}> */
    private function held(string $type, bool $changes = false): array
    {
        return array_values(array_filter($this->scope, static fn (array $one): bool => $one[1] === $type && (!$changes || $one[2])));
    }

    private function block(int $count, bool $fresh = true): Block
    {
        $outer = $this->scope;
        $this->depth++;
        $of = [];
        for (; $count > 0; $count--) {
            array_push($of, ...$this->statements());
        }
        $this->depth--;
        if ($fresh) {
            // The checker refuses a local that is changed and never read.
            foreach (array_slice($this->scope, count($outer)) as [$name, $type, $changes]) {
                if ($changes) {
                    $of[] = $this->shown($name, $type);
                }
            }
            $this->scope = $outer;
        }

        return new Block($of);
    }

    private static function read(string $name, string $type): Ex { return new Ex($type, 20, [$name], ["\$$name"]); }

    private static function wrap(string $type, int $binds, array $sharp, array $php): Ex { return new Ex($type, $binds, $sharp, $php); }

    /** A call the PHP print makes of model.php's function. */
    private static function calls(string $type, int $binds, array $sharp, string $function, Ex|string ...$arguments): Ex
    {
        $php = ["$function("];
        foreach ($arguments as $at => $argument) {
            array_push($php, $at === 0 ? '' : ', ', $argument);
        }
        $php[] = ')';

        return new Ex($type, $binds, $sharp, $php);
    }

    private const HIDES = ['int' => 'number', 'int?' => 'maybe', 'bool' => 'flag', 'string' => 'word', 'float' => 'real', 'Shape' => 'shape', 'Point' => 'point', 'Tag' => 'tag', 'List<int>' => 'numbers', 'List<string>' => 'words', 'Map<string, int>' => 'entries'];

    /** The value through a call, for a place where the checker refuses one it knows. */
    public function hidden(Ex $value, ?string $type = null): Ex
    {
        $type ??= $value->type;

        return self::calls($type, 20, ['Hide.' . self::HIDES[$type] . '(', [$value, 0], $type === 'string' ? ', 0)' : ')'], 'same', $value);
    }

    public function literal(string $type): Ex
    {
        if (str_ends_with($type, '?')) {
            return $this->chance(30) ? self::wrap($type, 20, ['null'], ['null']) : $this->literal(substr($type, 0, -1));
        }
        switch ($type) {
            case 'int':
                $value = $this->chance(80) ? $this->below(12) : ($this->chance(85) ? $this->one(self::INTS) : PHP_INT_MAX - $this->below(3));
                $negative = $this->chance(25);

                $written = self::wrap('int', $negative ? 18 : 20, [($negative ? '-' : '') . $value], ['(' . ($negative ? '-' : '') . $value . ')']);

                // The checker refuses arithmetic on literals that it sees throw.
                return $value > 100_000 ? $this->hidden($written) : $written;
            case 'float':
                $value = $this->one(self::FLOATS);
                $negative = $this->chance(20);

                return self::wrap('float', $negative ? 18 : 20, [($negative ? '-' : '') . $value], ['(' . ($negative ? '-' : '') . $value . ')']);
            case 'bool':
                $value = $this->chance(50) ? 'true' : 'false';

                return self::wrap('bool', 20, [$value], [$value]);
            case 'string':
                $value = $this->one(self::WORDS);

                return self::wrap('string', 20, ['"' . str_replace("\n", '\n', $value) . '"'], [var_export($value, true)]);
            case 'Point':
                return $this->made('Point', $this->literal('int'), $this->literal('int'));
            case 'Tag':
                return $this->made('Tag', $this->literal('string'), $this->literal('int'), $this->literal('Point'));
            case 'Node':
                return $this->made('Node', $this->literal('int'));
            case 'Shape':
                return $this->shape(fn (string $field): Ex => $this->literal($field));
        }
        if (preg_match('/^List<(.*)>$/', $type, $of)) {
            return $this->listed($type, array_map(fn (): Ex => $this->literal($of[1]), range(1, 1 + $this->below(5))));
        }
        if (preg_match('/^Map<(\w+), (.*)>$/', $type, $of)) {
            $entries = [];
            for ($count = 1 + $this->below(4); $count > 0; $count--) {
                $key = $this->literal($of[1]);
                $entries[$key->sharp()] = [$key, $this->literal($of[2])];
            }

            return $this->entries($type, array_values($entries));
        }
        if (preg_match('/^Set<(.*)>$/', $type, $of)) {
            $values = array_map(fn (): Ex => $this->literal($of[1]), range(1, 1 + $this->below(4)));

            return new Ex($type, 20, $this->listed($type, $values)->sharp, $this->parts('group(', $values));
        }
        throw new \LogicException("No literal of $type.");
    }

    /** @param list<Ex> $values */
    private function parts(string $start, array $values, string $end = ')'): array
    {
        $php = [$start];
        foreach ($values as $value) {
            array_push($php, $value, ', ');
        }
        $php[] = $end;

        return $php;
    }

    private function made(string $class, Ex ...$fields): Ex
    {
        $sharp = ["new $class("];
        foreach ($fields as $at => $field) {
            array_push($sharp, $at === 0 ? '' : ', ', [$field, 0]);
        }
        $sharp[] = ')';

        return new Ex($class, 20, $sharp, $this->parts("new $class(", $fields));
    }

    private function shape(\Closure $field): Ex
    {
        [$case, $types] = $this->one([['Dot', []], ['Circle', ['int']], ['Rect', ['int', 'int']], ['Named', ['string']], ['Many', ['List<int>']], ['At', ['Point']]]);
        if ($types === []) {
            return self::wrap('Shape', 20, ["Shape.$case"], ["Shape::of('$case')"]);
        }
        $fields = array_map($field, $types);
        $sharp = ["Shape.$case("];
        foreach ($fields as $at => $one) {
            array_push($sharp, $at === 0 ? '' : ', ', [$one, 0]);
        }
        $sharp[] = ')';

        return new Ex('Shape', 20, $sharp, $this->parts("Shape::of('$case', ", $fields));
    }

    /** @param list<Ex> $values */
    private function listed(string $type, array $values): Ex
    {
        $sharp = ['['];
        foreach ($values as $at => $value) {
            array_push($sharp, $at === 0 ? '' : ', ', [$value, 0]);
        }
        $sharp[] = ']';

        return new Ex($type, 20, $sharp, $this->parts('[', $values, ']'));
    }

    /** @param list<array{Ex, Ex}> $entries */
    private function entries(string $type, array $entries): Ex
    {
        $sharp = ['['];
        $php = ['map('];
        foreach ($entries as $at => [$key, $value]) {
            array_push($sharp, $at === 0 ? '' : ', ', [$key, 5], ': ', [$value, 0]);
            array_push($php, '[', $key, ', ', $value, '], ');
        }
        $sharp[] = ']';
        $php[] = ')';

        return new Ex($type, 20, $sharp, $php);
    }

    /** An expression of the type, with no more than `$deep` levels below it. */
    private function value(string $type, int $deep): Ex
    {
        $held = $this->held($type);
        if ($held !== [] && $this->chance($deep <= 0 ? 75 : 35)) {
            [$name] = $this->one($held);

            return self::read($name, $type);
        }
        if ($deep <= 0) {
            return $this->literal($type);
        }
        $callable = array_values(array_filter($this->callable, static fn (array $one): bool => $one[2] === $type));
        if ($callable !== [] && $this->chance(12)) {
            return $this->called($this->one($callable), $deep - 1);
        }
        // A Map, a Set or a list of enum values that a condition chooses ends the program, as repros/crash says.
        if ($this->chance(8) && !preg_match('/^(?:Map|Set|List<(?!int|string))/', $type)) {
            $test = $this->test($deep - 1);
            $then = $this->value($type, $deep - 1);
            $else = $this->value($type, $deep - 1);

            return self::wrap($type, 4, [[$test, 5], ' ? ', [$then, 4], ' : ', [$else, 4]], ['(', $test, ' ? ', $then, ' : ', $else, ')']);
        }

        return match (true) {
            $type === 'int' => $this->int($deep - 1),
            $type === 'bool' => $this->bool($deep - 1),
            $type === 'string' => $this->string($deep - 1),
            $type === 'float' => $this->float($deep - 1),
            $type === 'Point' => $this->point($deep - 1),
            $type === 'Shape' => $this->shape(fn (string $field): Ex => $this->value($field, $deep - 1)),
            $type === 'Tag' => $this->made('Tag', $this->value('string', $deep - 1), $this->value('int', $deep - 1), $this->value('Point', $deep - 1)),
            $type === 'List<int>' => $this->ints($deep - 1),
            $type === 'List<string>' => $this->strings($deep - 1),
            $type === 'List<Point>' && $this->chance(50) => $this->lambda('each', 'map', 'List<Point>', 'List<int>', ['int'], 'Point', $deep - 1),
            $type === 'int?' && $this->chance(70) => $this->maybe($deep - 1),
            default => $this->literal($type),
        };
    }

    /** A condition that is no literal. */
    public function test(int $deep): Ex
    {
        $test = $this->value('bool', $deep);

        return preg_match('/^\w+$/', $test->sharp()) ? $this->hidden($test) : $test;
    }

    private function called(array $helper, int $deep): Ex
    {
        [$name, $types, $result] = $helper;
        $values = array_map(fn (string $type): Ex => $this->value($type, $deep), $types);
        $sharp = ["this.$name("];
        foreach ($values as $at => $value) {
            array_push($sharp, $at === 0 ? '' : ', ', [$value, 0]);
        }
        $sharp[] = ')';

        return new Ex($result, 20, $sharp, $this->parts("\$this->$name(", $values));
    }

    private function binary(string $type, string $operator, int $binds, string $function, Ex $left, Ex $right, int $leftNeeds, int $rightNeeds): Ex
    {
        return self::calls($type, $binds, [[$left, $leftNeeds], " $operator ", [$right, $rightNeeds]], $function, $left, $right);
    }

    /** A divisor, which the checker refuses where it sees that it is 0. */
    private function divisor(string $type, int $deep): Ex
    {
        $value = $this->value($type, $deep);

        return preg_match('/[a-z]/', $value->sharp()) ? $value : $this->hidden($value);
    }

    private function arithmetic(string $type, int $deep): Ex
    {
        $left = $this->value($type, $deep);
        [$operator, $binds, $function] = $this->one([['+', 14, 'add'], ['-', 14, 'sub'], ['*', 15, 'mul'], ['+', 14, 'add'], ['-', 14, 'sub'], ['/', 15, 'div']]);
        $right = $operator === '/' ? $this->divisor($type, $deep) : $this->value($type, $deep);

        return $this->binary($type, $operator, $binds, $function, $left, $right, $binds, $binds + 1);
    }

    private function small(int $most): Ex
    {
        $value = $this->below($most);

        return self::wrap('int', 20, [(string) $value], [(string) $value]);
    }

    private function int(int $deep): Ex
    {
        switch ($this->below(25)) {
            case 0: case 1: case 2: case 3: case 4:
                return $this->arithmetic('int', $deep);
            case 5:
                return $this->binary('int', '%', 15, 'mod', $this->value('int', $deep), $this->divisor('int', $deep), 15, 16);
            case 6:
                [$operator, $binds, $function] = $this->one([['&', 12, 'band'], ['|', 10, 'bor'], ['^', 11, 'bxor']]);

                return $this->binary('int', $operator, $binds, $function, $this->value('int', $deep), $this->value('int', $deep), $binds, $binds + 1);
            case 7:
                [$operator, $function] = $this->one([['<<', 'shl'], ['>>', 'shr']]);

                return $this->binary('int', $operator, 13, $function, $this->value('int', $deep), $this->small(70), 13, 14);
            case 8:
                [$operator, $function] = $this->one([['-', 'neg'], ['~', 'bnot']]);
                $of = $this->value('int', $deep);

                return self::calls('int', 18, [$operator, [$of, 18]], $function, $of);
            case 9:
                return $this->binary('int', '**', 19, 'pow', $this->value('int', $deep), $this->small(6), 20, 18);
            case 10:
                $of = $this->value('string', $deep);

                return self::calls('int', 20, [[$of, 20], '.length()'], 'length', $of);
            case 11:
                $type = $this->one(['List<int>', 'List<string>', 'List<Point>', 'Map<string, int>']);
                $of = $this->value($type, $deep);

                return self::calls('int', 20, [[$of, 20], '.count()'], 'count', $of);
            case 12:
                $list = $this->value('List<int>', $deep);
                $index = $this->chance(70) ? $this->small(3) : $this->value('int', $deep);

                $list = str_starts_with($list->sharp(), '[') ? $this->hidden($list) : $list;

                return self::calls('int', 20, [[$list, 20], '[', [$index, 0], ']'], 'at', $list, $index);
            case 13:
                $map = $this->hidden($this->value('Map<string, int>', 0));
                $key = $this->hidden($this->value('string', $deep));
                $else = $this->value('int', $deep);

                return self::wrap('int', 5, [[$map, 20], '[', [$key, 0], '] ?? ', [$else, 5]], ['(get(', $map, ', ', $key, ') ?? ', $else, ')']);
            case 14:
                $point = $this->value('Point', $deep);
                $field = $this->one(['x', 'y']);

                return self::wrap('int', 20, [[$point, 20], ".$field"], ['(', $point, ")->$field"]);
            case 15:
                $node = $this->value('Node', 0);

                return self::wrap('int', 20, [[$node, 20], '.value'], ['(', $node, ')->value']);
            case 16:
                [$sharp, $php] = $this->one([['max', '\max'], ['min', '\min']]);
                [$a, $b] = [$this->value('int', $deep), $this->value('int', $deep)];
                if ($this->chance(30)) {
                    $c = $this->value('int', $deep);

                    return self::calls('int', 20, ["Math.$sharp(", [$a, 0], ', ', [$b, 0], ', ', [$c, 0], ')'], $php, $a, $b, $c);
                }

                return self::calls('int', 20, ["Math.$sharp(", [$a, 0], ', ', [$b, 0], ')'], $php, $a, $b);
            case 17:
                return $this->lambda('sumOf', 'sumOf', 'int', $this->one(['List<int>', 'List<Point>', 'List<string>']), null, 'int', $deep);
            case 18:
                $list = $this->value('List<int>', $deep);
                [$sharp, $php] = $this->one([['last', 'last'], ['max', 'greatest'], ['min', 'least']]);

                return self::calls('int', 20, [[$list, 20], ".$sharp()"], $php, $list);
            case 19:
                $of = $this->value('int', $deep);

                return self::calls('int', 20, [[$of, 20], '.abs()'], 'absolute', $of);
            case 20:
                [$a, $b] = [$this->value('int', $deep), $this->divisor('int', $deep)];
                [$sharp, $php] = $this->one([['mod', 'floorMod'], ['floorDiv', 'floorDiv']]);

                return self::calls('int', 20, [[$a, 20], ".$sharp(", [$b, 0], ')'], $php, $a, $b);
            case 21:
                return $this->matched('int', $deep);
            case 22:
                $maybe = $this->hidden($this->value('int?', $deep), 'int?');
                $else = $this->value('int', $deep);

                return self::wrap('int', 5, [[$maybe, 6], ' ?? ', [$else, 5]], ['(', $maybe, ' ?? ', $else, ')']);
            case 23:
                $of = $this->value('float', $deep);

                return self::calls('int', 18, ['(int) ', [$of, 18]], 'toInt', $of);
            default:
                $list = $this->value('List<int>', $deep);
                $initial = $this->value('int', $deep);
                [$total, $item] = [$this->name(), $this->name()];
                $body = $this->within([[$total, 'int', false], [$item, 'int', false]], fn (): Ex => $this->value('int', $deep));

                return new Ex('int', 20, [[$list, 20], '.fold(', [$initial, 0], ", ($total, $item) => ", [$body, 2], ')'], ['fold(', $list, ', ', $initial, ', ', $this->closure([$total, $item], $body), ')']);
        }
    }

    /** @param list<array{string, string, bool}> $names */
    private function within(array $names, \Closure $write): mixed
    {
        $outer = $this->scope;
        array_push($this->scope, ...$names);
        $written = $write();
        $this->scope = $outer;

        return $written;
    }

    /** PHP's function that holds each variable of the code around it by reference, as spec section 14.2 says. */
    private function closure(array $parameters, Ex $body): Ex
    {
        $php = new Closed($parameters, $body);

        return new Ex('', 20, [], [$php]);
    }

    private function lambda(string $php, string $sharp, string $type, string $from, ?array $unused, string $gives, int $deep): Ex
    {
        $list = $this->value($from, $deep);
        $item = $this->name();
        $element = substr($from, 5, -1);
        $body = $this->within([[$item, $element, false]], fn (): Ex => $this->value($gives, $deep));
        $head = $this->chance(50) ? $item : "($element $item)";

        return new Ex($type, 20, [[$list, 20], ".$sharp($head => ", [$body, 2], ')'], ["$php(", $list, ', ', $this->closure([$item], $body), ')']);
    }

    private function maybe(int $deep): Ex
    {
        switch ($this->below(6)) {
            case 0:
                $list = $this->value('List<int>', $deep);
                $index = $this->value('int', $deep);

                return self::wrap('int?', 20, [[$list, 20], '.getOrNull(', [$index, 0], ')'], ['((', $list, ')[', $index, '] ?? null)']);
            case 1:
                $map = $this->hidden($this->value('Map<string, int>', 0));
                $key = $this->hidden($this->value('string', $deep));

                return self::calls('int?', 20, [[$map, 20], '.get(', [$key, 0], ')'], 'get', $map, $key);
            case 2:
                [$sharp, $php] = $this->one([['checkedAdd', 'add'], ['checkedSubtract', 'sub'], ['checkedMultiply', 'mul']]);
                [$a, $b] = [$this->value('int', $deep), $this->value('int', $deep)];

                return new Ex('int?', 20, [[$a, 20], ".$sharp(", [$b, 0], ')'], ['within(', $a, ', ', $b, ", $php(...))"]);
            case 3:
                $list = $this->value('List<int>', $deep);
                $of = $this->value('int', $deep);

                return self::calls('int?', 20, [[$list, 20], '.indexOf(', [$of, 0], ')'], 'indexOf', $list, $of);
            case 4:
                [$a, $b] = [$this->value('string', $deep), $this->value('string', $deep)];

                return self::calls('int?', 20, [[$a, 20], '.indexOf(', [$b, 0], ')'], 'find', $a, $b);
            default:
                return $this->lambda('firstOrNull', 'firstOrNull', 'int?', 'List<int>', null, 'bool', $deep);
        }
    }

    private function bool(int $deep): Ex
    {
        switch ($this->below(14)) {
            case 0: case 1: case 2: case 3:
                $type = $this->one(['int', 'int', 'int', 'string', 'float']);
                [$operator, $binds, $function] = $this->one([['<', 9, 'lt'], ['<=', 9, 'le'], ['>', 9, 'gt'], ['>=', 9, 'ge'], ['==', 8, 'eq'], ['!=', 8, '!eq']]);

                return $this->binary('bool', $operator, $binds, $function, $this->hidden($this->value($type, $deep)), $type === 'string' ? $this->hidden($this->value($type, $deep)) : $this->value($type, $deep), $binds + 1, $binds + 1);
            case 4:
                $of = $this->test($deep);

                return self::wrap('bool', 16, ['!', [$of, 16]], ['!(', $of, ')']);
            case 5: case 6:
                [$operator, $binds] = $this->one([['&&', 7], ['||', 6]]);
                [$a, $b] = [$this->test($deep), $this->test($deep)];

                return self::wrap('bool', $binds, [[$a, $binds], " $operator ", [$b, $binds + 1]], ['(', $a, " $operator ", $b, ')']);
            case 7:
                $list = $this->value('List<int>', $deep);
                $of = $this->value('int', $deep);

                return self::calls('bool', 20, [[$list, 20], '.contains(', [$of, 0], ')'], 'contains', $list, $of);
            case 8:
                [$sharp, $php] = $this->one([['contains', 'str_contains'], ['startsWith', 'str_starts_with'], ['endsWith', 'str_ends_with']]);
                [$a, $b] = [$this->value('string', $deep), $this->value('string', $deep)];

                return self::calls('bool', 20, [[$a, 20], ".$sharp(", [$b, 0], ')'], $php, $a, $b);
            case 9:
                $sharp = $this->one(['any', 'all']);

                return $this->lambda($sharp, $sharp, 'bool', $this->one(['List<int>', 'List<string>', 'List<Point>']), null, 'bool', $deep);
            case 10:
                $type = $this->one(['Point', 'Shape', 'List<int>', 'List<string>', 'Tag', 'Map<string, int>']);
                [$operator, $function] = $this->one([['==', 'eq'], ['!=', '!eq']]);

                return $this->binary('bool', $operator, 8, $function, $this->hidden($this->value($type, $deep)), $this->hidden($this->value($type, $deep)), 9, 9);
            case 11:
                $map = $this->hidden($this->value('Map<string, int>', 0));
                $key = $this->hidden($this->value('string', $deep));

                return self::calls('bool', 20, [[$map, 20], '.has(', [$key, 0], ')'], 'has', $map, $key);
            case 12:
                $of = $this->value('string', $deep);
                [$sharp, $php] = $this->one([['isLetter', 'letter'], ['isDigit', 'digit']]);

                return self::calls('bool', 20, [[$of, 20], ".$sharp()"], $php, $of);
            default:
                return $this->matched('bool', $deep);
        }
    }

    private function string(int $deep): Ex
    {
        switch ($this->below(16)) {
            case 0: case 1: case 2:
                return $this->binary('string', '+', 14, 'cat', $this->value('string', $deep), $this->value('string', $deep), 14, 15);
            case 3: case 4: case 5:
                $sharp = ['`'];
                $parts = [];
                for ($i = 1 + $this->below(3); $i > 0; $i--) {
                    $text = $this->one(['', ' ', 'n', '-', 'é']);
                    $part = $this->value($this->one(['int', 'string', 'bool', 'float']), $deep);
                    array_push($sharp, $text . '${', [$part, 0], '}');
                    array_push($parts, new Ex('', 20, [], [var_export($text, true)]), $part);
                }
                $sharp[] = '`';

                return new Ex('string', 20, $sharp, $this->parts('cat(', $parts));
            case 6: case 7:
                $of = $this->value('string', $deep);
                $from = $this->small(3);
                if ($this->chance(30)) {
                    return self::calls('string', 20, [[$of, 20], '.substring(', [$from, 0], ')'], 'substring', $of, $from);
                }
                $to = $this->value('int', $deep);

                return self::calls('string', 20, [[$of, 20], '.substring(', [$from, 0], ', ', [$to, 0], ')'], 'substring', $of, $from, $to);
            case 8:
                $of = $this->value('string', $deep);
                [$sharp, $php] = $this->one([['uppercase', 'mb_strtoupper'], ['lowercase', 'mb_strtolower'], ['trim', 'mb_trim'], ['capitalized', 'mb_ucfirst']]);

                return self::calls('string', 20, [[$of, 20], ".$sharp()"], $php, $of);
            case 9:
                $of = $this->value('string', $deep);
                $times = $this->small(4);

                return self::calls('string', 20, [[$of, 20], '.repeat(', [$times, 0], ')'], 'repeat', $of, $times);
            case 10: case 11:
                $of = $this->value('List<string>', $deep);
                $by = $this->literal('string');

                return self::calls('string', 20, [[$of, 20], '.join(', [$by, 0], ')'], 'implode', $by, $of);
            case 12:
                [$of, $old, $new] = [$this->value('string', $deep), $this->one(['a', 'é', ',', 'ab']), $this->value('string', $deep)];
                $old = self::wrap('string', 20, ["\"$old\""], ["'$old'"]);

                return new Ex('string', 20, [[$of, 20], '.replace(', [$old, 0], ', ', [$new, 0], ')'], ['replace(', $of, ', ', $old, ', ', $new, ')']);
            case 13:
                $of = $this->value('int', $deep);

                return self::calls('string', 18, ['(string) ', [$of, 18]], 'strval', $of);
            case 14:
                $of = $this->value('string', $deep);
                [$length, $with] = [$this->small(9), $this->one(['0', ' ', 'é', 'ab'])];

                return self::calls('string', 20, [[$of, 20], '.padStart(', [$length, 0], ", \"$with\")"], 'pad', $of, $length, "'$with'");
            default:
                return $this->matched('string', $deep);
        }
    }

    private function float(int $deep): Ex
    {
        switch ($this->below(8)) {
            case 0: case 1: case 2:
                return $this->arithmetic('float', $deep);
            case 3:
                $of = $this->value('int', $deep);

                return self::calls('float', 18, ['(float) ', [$of, 18]], 'toFloat', $of);
            case 4:
                [$a, $b] = [$this->hidden($this->value('int', $deep)), $this->hidden($this->value('float', $deep))];
                [$operator, $binds, $function] = $this->one([['+', 14, 'add'], ['-', 14, 'sub'], ['*', 15, 'mul'], ['/', 15, 'div']]);

                return $this->chance(50)
                    ? $this->binary('float', $operator, $binds, $function, $a, $b, $binds, $binds + 1)
                    : $this->binary('float', $operator, $binds, $function, $b, $a, $binds, $binds + 1);
            case 5:
                $of = $this->value('float', $deep);

                return self::calls('float', 18, ['-', [$of, 18]], 'neg', $of);
            case 6:
                $of = $this->value('float', $deep);
                [$sharp, $php] = $this->one([['floor', 'floor'], ['ceil', 'ceil'], ['abs', '\abs']]);

                return self::calls('float', 20, [[$of, 20], ".$sharp()"], $php, $of);
            default:
                return $this->lambda('sumOfFloats', 'sumOf', 'float', 'List<int>', null, 'float', $deep);
        }
    }

    private function point(int $deep): Ex
    {
        switch ($this->below(4)) {
            case 0:
                return $this->made('Point', $this->value('int', $deep), $this->value('int', $deep));
            case 1:
                [$of, $x, $y] = [$this->value('Point', $deep), $this->value('int', $deep), $this->value('int', $deep)];

                return new Ex('Point', 20, [[$of, 20], '.moved(', [$x, 0], ', ', [$y, 0], ')'], ['(', $of, ')->moved(', $x, ', ', $y, ')']);
            case 2:
                [$a, $b] = [$this->value('Point', $deep), $this->value('Point', $deep)];

                return new Ex('Point', 14, [[$a, 14], ' + ', [$b, 15]], ['(', $a, ')->plus(', $b, ')']);
            default:
                [$of, $x, $field] = [$this->value('Point', $deep), $this->value('int', $deep), $this->one(['x', 'y'])];

                return new Ex('Point', 17, [[$of, 17], " with { $field: ", [$x, 0], ' }'], ['(', $of, ")->with($field: ", $x, ')']);
        }
    }

    private function ints(int $deep): Ex
    {
        switch ($this->below(13)) {
            case 0:
                return $this->listed('List<int>', array_map(fn (): Ex => $this->value('int', $deep), range(0, $this->below(4))));
            case 1: case 2:
                return $this->lambda('each', 'map', 'List<int>', $this->one(['List<int>', 'List<string>', 'List<Point>']), null, 'int', $deep);
            case 3: case 4:
                return $this->lambda('filter', 'filter', 'List<int>', 'List<int>', null, 'bool', $deep);
            case 5:
                [$a, $b] = [$this->value('List<int>', $deep), $this->value('List<int>', $deep)];

                return new Ex('List<int>', 20, ['[...', [$a, 20], ', ...', [$b, 20], ']'], ['[...', $a, ', ...', $b, ']']);
            case 6:
                [$a, $b] = [$this->value('List<int>', $deep), $this->value('int', $deep)];

                return new Ex('List<int>', 20, ['[...', [$a, 20], ', ', [$b, 0], ']'], ['[...', $a, ', ', $b, ']']);
            case 7:
                [$sharp, $php] = $this->one([['sortedBy', 'sortedBy'], ['sortedByDescending', 'falling']]);

                return $this->lambda($php, $sharp, 'List<int>', 'List<int>', null, $this->one(['int', 'string']), $deep);
            case 8:
                $of = $this->value('List<int>', $deep);

                return self::calls('List<int>', 20, [[$of, 20], '.reversed()'], 'array_reverse', $of);
            case 9:
                $of = $this->value('List<int>', $deep);
                [$from, $to] = [$this->small(3), $this->value('int', $deep)];
                if ($this->chance(40)) {
                    return self::calls('List<int>', 20, [[$of, 20], '.slice(', [$from, 0], ')'], 'slice', $of, $from);
                }

                return self::calls('List<int>', 20, [[$of, 20], '.slice(', [$from, 0], ', ', [$to, 0], ')'], 'slice', $of, $from, $to);
            case 10:
                $of = $this->value('List<int>', $deep);

                return self::calls('List<int>', 20, [[$of, 20], '.distinct()'], 'distinct', $of);
            case 11:
                $of = $this->value('List<int>', $deep);
                [$size, $sharp] = [$this->small(4), $this->one(['windowed', 'chunked'])];
                $item = $this->name();
                $body = $this->within([[$item, 'List<int>', false]], fn (): Ex => $this->value('int', $deep));

                return new Ex('List<int>', 20, [[$of, 20], ".$sharp(", [$size, 0], ").map($item => ", [$body, 2], ')'], ["each($sharp(", $of, ', ', $size, '), ', $this->closure([$item], $body), ')']);
            default:
                $of = $this->value('Map<string, int>', 0);

                return self::calls('List<int>', 20, [[$of, 20], '.values()'], 'values', $of);
        }
    }

    private function strings(int $deep): Ex
    {
        switch ($this->below(6)) {
            case 0:
                return $this->listed('List<string>', array_map(fn (): Ex => $this->value('string', $deep), range(0, $this->below(4))));
            case 1: case 2:
                return $this->lambda('each', 'map', 'List<string>', $this->one(['List<int>', 'List<string>', 'List<Point>']), null, 'string', $deep);
            case 3:
                $of = $this->value('string', $deep);

                return self::calls('List<string>', 20, [[$of, 20], '.characters()'], 'characters', $of);
            case 4:
                [$of, $by] = [$this->value('string', $deep), $this->one([',', 'a', 'é', ' '])];

                return self::calls('List<string>', 20, [[$of, 20], ".split(\"$by\")"], 'split', $of, "'$by'");
            default:
                return $this->lambda('filter', 'filter', 'List<string>', 'List<string>', null, 'bool', $deep);
        }
    }

    private function matched(string $type, int $deep): Ex
    {
        if ($this->chance(40)) {
            $on = $this->hidden($this->value('int', $deep));
            $sharp = ['match (', [$on, 0], ') { '];
            $php = ['(static fn ($at) => 0)(0) ?: '];
            $held = $this->name();
            $arms = [];
            [$least, $most] = [$this->below(4), 8 + $this->below(4)];
            $patterns = [["< $least", "lt(\$$held, $least)"], [(string) $least, "eq(\$$held, $least)"], [(string) ($least + 2), "eq(\$$held, $least + 2)"], [">= $most", "ge(\$$held, $most)"], [(string) ($most - 1), "eq(\$$held, $most - 1)"]];
            foreach ($this->random->pickArrayKeys($patterns, 1 + $this->below(4)) as $at) {
                [$pattern, $test] = $patterns[$at];
                $arm = $this->value($type, $deep);
                array_push($sharp, "$pattern => ", [$arm, 2], ', ');
                array_push($arms, $test, ' ? ', $arm, ' : (');
            }
            $else = $this->value($type, $deep);
            array_push($sharp, 'default => ', [$else, 2], ' }');
            $php = ["([\$$held = ", $on, '] ? (', ...$arms, $else, str_repeat(')', intdiv(count($arms), 4)), ') : 0)'];

            return new Ex($type, 20, $sharp, $php);
        }
        $on = $this->hidden($this->value('Shape', $deep));
        $held = $this->name();
        $sharp = ['match (', [$on, 0], ') { '];
        $php = ["([\$$held = ", $on, "] ? match (\$$held" . '->case) { '];
        foreach ([['Dot', []], ['Circle', ['int']], ['Rect', ['int', 'int']], ['Named', ['string']], ['Many', ['List<int>']], ['At', ['Point']]] as [$case, $types]) {
            $names = array_map(fn (string $field): array => [$this->name(), $field, false], $types);
            $arm = $this->within($names, fn (): Ex => $this->value($type, $deep));
            $pattern = $names === [] ? "Shape.$case" : "Shape.$case(" . implode(', ', array_map(static fn (array $one): string => "$one[1] $one[0]", $names)) . ')';
            array_push($sharp, "$pattern => ", [$arm, 2], ', ');
            $binds = implode(', ', array_map(static fn (array $one, int $at): string => "\$$one[0] = \$$held" . "->of[$at]", $names, array_keys($names)));
            array_push($php, "'$case' => ([$binds] === 0 ? null : ", $arm, '), ');
        }
        $sharp[] = '}';
        $php[] = '} : 0)';

        return new Ex($type, 20, $sharp, $php);
    }

    private function shown(string $name, string $type): St
    {
        [$sharp, $php] = self::text($name, "\$$name", $type);

        return new St(["this.out(`$name $sharp`);"], ["\$this->out(cat('$name ', $php));"]);
    }

    /** The template part and the PHP expression that show a value of the type. */
    private static function text(string $sharp, string $php, string $type): array
    {
        return match ($type) {
            'int', 'string', 'bool', 'float' => ["\${{$sharp}}", $php],
            'int?' => ["\${{$sharp} ?? -99}", "($php ?? -99)"],
            'string?' => ["\${{$sharp} ?? \"null\"}", "($php ?? 'null')"],
            default => ['${Show.' . lcfirst(preg_replace('/[^A-Za-z]/', '', $type)) . "($sharp)}", "\\Model\\text('$type', $php)"],
        };
    }

    /** Declares a local of a value, and keeps its name. */
    private function declared(string $type, ?Ex $value = null): St
    {
        $value ??= $this->value($type, 3);
        $name = $this->name();
        $constant = $this->chance(20) && $type !== 'int?';
        $this->scope[] = [$name, $type, !$constant];

        return new St([($constant ? 'const ' : '') . "$type $name = ", $value, ';'], ["unset(\$$name); \$$name = ", $value, ';']);
    }

    /** @return list<St> */
    private function statements(): array
    {
        $pick = $this->below(100);
        if ($pick < 22 || $this->scope === []) {
            return [$this->declared($this->one(['int', 'int', 'int', 'string', 'string', 'bool', 'float', 'List<int>', 'List<int>', 'List<string>', 'Map<string, int>', 'Map<string, List<int>>', 'List<List<int>>', 'Point', 'Shape', 'Node', 'List<Point>', 'int?', 'Tag', 'List<Node>', 'List<Shape>', 'Map<int, Point>', 'Set<int>']))];
        }
        if ($pick < 38) {
            return $this->assigned();
        }
        if ($this->depth < 4) {
            if ($pick < 46) {
                return [$this->branch()];
            }
            if ($pick < 60) {
                return $this->loop();
            }
            if ($pick < 65) {
                return [$this->attempt()];
            }
        }
        if ($pick < 88) {
            $written = Idioms::write($this, $this->random, $this->shapes);
            if ($written !== null) {
                return $written;
            }
        }
        if ($this->scope !== [] && $this->result === '') {
            [$name, $type] = $this->one($this->scope);

            return [$this->shown($name, $type)];
        }

        return $this->assigned();
    }

    /** @return list<St> */
    private function assigned(): array
    {
        $changes = array_values(array_filter($this->scope, static fn (array $one): bool => $one[2]));
        if ($changes === []) {
            return [$this->declared('int')];
        }
        [$name, $type] = $this->one($changes);
        if ($type === 'int' || $type === 'float') {
            $operators = [['+=', 'add'], ['-=', 'sub'], ['*=', 'mul'], ['+=', 'add']];
            if ($type === 'int') {
                if ($this->chance(25)) {
                    [$sign, $function] = $this->one([['++', 'add'], ['--', 'sub']]);

                    return [new St([$this->chance(50) ? "$name$sign;" : "$sign$name;"], ["\$$name = $function(\$$name, 1);"])];
                }
                array_push($operators, ['&=', 'band'], ['|=', 'bor'], ['^=', 'bxor'], ['%=', 'mod'], ['/=', 'div']);
            }
            [$operator, $function] = $this->one($operators);
            $value = $this->value($type, 2);

            return [new St(["$name $operator ", $value, ';'], ["\$$name = $function(\$$name, ", $value, ');'])];
        }
        if ($type === 'string' && $this->chance(60)) {
            $value = $this->value('string', 2);

            return [new St(["$name += ", $value, ';'], ["\$$name = cat(\$$name, ", $value, ');'])];
        }
        $value = $this->value($type, 2);

        return [new St(["$name = ", $value, ';'], ["\$$name = ", $value, ';'])];
    }

    private function branch(): St
    {
        $test = $this->test(3);
        $then = $this->block(1 + $this->below(3));
        if ($this->chance(50)) {
            return new St(['if (', $test, ') ', $then], ['if (', $test, ') ', $then]);
        }
        $else = $this->block(1 + $this->below(2));

        return new St(['if (', $test, ') ', $then, ' else ', $else], ['if (', $test, ') ', $then, ' else ', $else]);
    }

    private function attempt(): St
    {
        $body = $this->block(1 + $this->below(3));
        [$sharp, $php] = $this->one([['Throwable', '\Throwable'], ['OverflowException', 'OverflowException'], ['DivideByZeroException', 'DivideByZeroException'], ['ArgumentOutOfRangeException', 'ArgumentOutOfRangeException']]);
        $caught = $this->block(1);
        $error = $this->name();
        $written = [' catch (' . "$sharp $error) "];
        $writtenPhp = [" catch ($php \$$error) "];
        if ($this->result === '') {
            array_unshift($caught->of, new St(["this.out(`caught \${Class.of($error).name()}`);"], ["\$this->out(cat('caught ', \\Model\\called(\$$error)));"]));
        }
        if ($this->chance(40)) {
            $last = $this->block(1);

            return new St(['try ', $body, ...$written, $caught, ' finally ', $last], ['try ', $body, ...$writtenPhp, $caught, ' finally ', $last]);
        }

        return new St(['try ', $body, ...$written, $caught], ['try ', $body, ...$writtenPhp, $caught]);
    }

    /** @return list<St> */
    private function loop(): array
    {
        $outer = $this->loops++;
        try {
            switch ($this->below(5)) {
                case 0:
                    $count = $this->name();
                    $most = $this->chance(70) ? $this->small(7) : $this->bounded('int');
                    $body = $this->within([[$count, 'int', false]], fn (): Block => $this->body());
                    [$sharp, $php] = $this->one([["let $count = 0; $count < ", "\$$count = 0; \$$count < "], ["let $count = -2; $count <= ", "\$$count = -2; \$$count <= "]]);

                    return [new St(['for (' . $sharp, $most, "; $count++) ", $body], ['for (' . $php, $most, "; \$$count++) ", $body])];
                case 1:
                    $count = $this->name();
                    $from = $this->small(7);
                    $body = $this->within([[$count, 'int', false]], fn (): Block => $this->body());

                    return [new St(["for (let $count = ", $from, "; $count >= 0; $count--) ", $body], ["for (\$$count = ", $from, "; \$$count >= 0; \$$count--) ", $body])];
                case 2:
                    $left = $this->name();
                    $body = $this->body();
                    $test = $this->test(2);
                    $start = $this->small(6);

                    return [new St(["let $left = ", $start, ";\nwhile ($left-- > 0 && ", new Ex('bool', 20, ['(', [$test, 0], ')'], ['(', $test, ')']), ') ', $body], ["\$$left = ", $start, "; while (\$$left-- > 0 && ", $test, ') ', $body])];
                default:
                    [$type, $element] = $this->one([['List<int>', 'int'], ['List<int>', 'int'], ['List<string>', 'string'], ['List<Point>', 'Point'], ['List<Node>', 'Node'], ['List<Shape>', 'Shape'], ['List<List<int>>', 'List<int>'], ['Map<string, int>', '']]);
                    $held = $this->name();
                    $of = $this->value($type, 2);
                    $item = $this->name();
                    $turn = $this->name();
                    if ($element === '') {
                        $value = $this->name();
                        $body = $this->within([[$item, 'string', false], [$value, 'int', false]], fn (): Block => $this->body());

                        return [new St(["Map<string, int> $held = ", $of, ';'], ["\$$held = ", $of, ';']), new St(["for (const [$item, $value] of $held) ", $body], ["foreach (\$$held as \$$turn) { unset(\$$item, \$$value); [\$$item, \$$value] = \$$turn;", $body, '}'])];
                    }
                    $constant = $this->chance(70);
                    $body = $this->within([[$item, $element, !$constant]], fn (): Block => $this->body());

                    return [new St(['for (' . ($constant ? 'const' : 'let') . " $item of ", $of, ') ', $body], ['foreach (', $of, " as \$$turn) { unset(\$$item); \$$item = \$$turn; ", $body, '}'])];
            }
        } finally {
            $this->loops = $outer;
        }
    }

    private function bounded(string $type): Ex
    {
        $of = $this->value('int', 2);

        return self::calls('int', 20, ['Math.min(', [$of, 0], ', 9)'], '\min', $of, '9');
    }

    private function body(): Block
    {
        $body = $this->block(1 + $this->below(3));
        if ($this->chance(30)) {
            $test = $this->test(2);
            if (!in_array($test->sharp(), ['true', 'false'], true)) {
                $leave = new Block([new St([$word = $this->one(['break;', 'continue;'])], [$word])]);
                array_splice($body->of, 0, 0, [new St(['if (', $test, ') ', $leave], ['if (', $test, ') ', $leave])]);
            }
        }

        return $body;
    }

    // What Idioms writes its statements of.

    public function pick(string $type, bool $changes = false): ?string
    {
        $held = $this->held($type, $changes);

        return $held === [] ? null : $this->one($held)[0];
    }

    /** A value that can stand beside any operator. */
    public function of(string $type, int $deep = 2): Ex
    {
        $value = $this->value($type, $deep);

        return $value->binds === 20 ? $value : new Ex($type, 20, ['(', [$value, 0], ')'], [$value]);
    }

    public function fresh(): string { return $this->name(); }
    /** The name is of a block that closed. */
    public function forget(string $name): void { $this->scope = array_values(array_filter($this->scope, static fn (array $one): bool => $one[0] !== $name)); }

    /** Forgets each name that the statements declare in a block of theirs. */
    public function closes(string $written): void
    {
        $depth = 0;
        $open = '';
        foreach (str_split($written) as $letter) {
            $depth -= $letter === '}' ? 1 : 0;
            $open .= $depth === 0 ? $letter : '';
            $depth += $letter === '{' ? 1 : 0;
        }
        $this->scope = array_values(array_filter($this->scope, static function (array $one) use ($written, $open): bool {
            $declares = "/\\b(?:let|const|[\\w<>?, ]*[\\w>?]) $one[0]\\b(?: =| of)/";

            return !preg_match($declares, $written) || preg_match($declares, preg_replace('/for \\([^)]*\\)/', '', $open));
        }));
    }

    public function keep(string $name, string $type, bool $changes = true): void { $this->scope[] = [$name, $type, $changes]; }
    public function around(array $names, \Closure $write): mixed { return $this->within($names, $write); }
    public function some(int $count): Block { return $this->block($count); }
    public function shows(string $name, string $type): ?St { return $this->result === '' ? $this->shown($name, $type) : null; }
    public function closed(array $parameters, Ex $body): Ex { return $this->closure($parameters, $body); }
    public function deepest(): bool { return $this->depth >= 4; }
}

/** PHP's function around a body, which takes each variable the body names from around it by reference. */
final class Closed
{
    /** @param list<string> $parameters */
    public function __construct(private array $parameters, private Ex $body) {}

    public function php(): string
    {
        $body = $this->body->php();
        preg_match_all('/\$(v\d+|p\d+)\b/', $body, $found);
        $held = array_diff(array_unique($found[1]), $this->parameters);
        $uses = $held === [] ? '' : ' use (' . implode(', ', array_map(static fn (string $name): string => "&\$$name", $held)) . ')';

        return 'function (' . implode(', ', array_map(static fn (string $name): string => "\$$name", $this->parameters)) . ")$uses { return $body; }";
    }
}
