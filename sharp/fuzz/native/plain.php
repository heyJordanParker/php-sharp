<?php
// Writes random plain PHP, which the native compiler's other front compiles for a package, and whose output this
// machine's php gives. Types are loose, so operators see every pair of them.

declare(strict_types=1);

namespace Fuzz;

use Random\Engine\Xoshiro256StarStar;
use Random\Randomizer;

final class Plain
{
    private const VALUES = [
        '0', '1', '-1', '2', '3', '7', '10', '-7', '63', '64', '255', '1000', '9223372036854775807', '(-9223372036854775807 - 1)', '4294967296',
        '0.0', '-0.0', '0.5', '1.5', '-2.5', '1e3', '1e100', '0.1', '9.2233720368547758E+18', 'INF', '3.0',
        "''", "'0'", "'1'", "'a'", "'abc'", "'12'", "'-3'", "' 5'", "'5 '", "'1.5'", "'1e2'", "'0x1A'", "'12abc'", "'é'", "'00'", "'0.0'", "'z'", "'Az9'",
        'null', 'true', 'false',
        '[]', '[1, 2, 3]', "['a' => 1, 'b' => 2]", "[3 => 'x', 'k' => [1, 2]]", "['5' => 1, 5.7 => 2]", '[[1, 2], [3]]', "['x', 'y', 'z']", '[-5 => 1]',
    ];

    /** Calls of PHP's functions, with `@` where a value goes. */
    private const CALLS = [
        'count((array) $this->same(@))', 'strlen((string) $this->same(@))', 'floatval(@)', 'strval(@)', 'boolval(@)', 'is_int(@)',
        'is_string(@)', 'is_numeric(@)', 'is_array(@)', 'gettype(@)', 'abs(@)', 'strrev((string) $this->same(@))', 'strtoupper((string) $this->same(@))',
        'ucfirst((string) $this->same(@))', 'array_values((array) $this->same(@))', 'array_keys((array) $this->same(@))', 'array_reverse((array) $this->same(@))', 'array_reverse((array) $this->same(@), true)',
        'array_sum((array) $this->same(@))', 'array_product((array) $this->same(@))', 'json_encode(@)', 'trim((string) $this->same(@))', 'array_filter((array) $this->same(@))', 'array_unique((array) $this->same(@))',
        'is_null(@)', 'md5((string) $this->same(@))', 'serialize(@)', 'array_is_list((array) $this->same(@))', 'var_export(@, true)', 'current((array) $this->same(@))',
        'round((float) $this->same(@), 1)', 'floor((float) $this->same(@))', 'bin2hex((string) $this->same(@))', 'array_key_last((array) $this->same(@))', 'max(@, @)', 'min(@, @)',
        'max((array) $this->same(@))', 'str_repeat("ab", abs((int) substr((string) $this->same(@), 0, 5)) % 5)', 'array_merge((array) $this->same(@), (array) $this->same(@))', 'in_array(@, (array) $this->same(@))',
        'in_array(@, (array) $this->same(@), true)', 'implode(",", (array) $this->same(@))', 'str_contains((string) $this->same(@), (string) $this->same(@))', 'substr((string) $this->same(@), (int) substr((string) $this->same(@), 0, 5))',
        'substr((string) $this->same(@), (int) substr((string) $this->same(@), 0, 5), (int) substr((string) $this->same(@), 0, 5))', 'array_slice((array) $this->same(@), (int) substr((string) $this->same(@), 0, 5), (int) substr((string) $this->same(@), 0, 5))', 'array_slice((array) $this->same(@), 1, null, true)',
        'intdiv((int) substr((string) $this->same(@), 0, 5), (int) substr((string) $this->same(@), 0, 5))', 'fmod((float) $this->same(@), (float) $this->same(@))', 'str_pad((string) $this->same(@), 6, "-")',
        'explode(",", (string) $this->same(@))', 'range(0, abs((int) substr((string) $this->same(@), 0, 5)) % 6)', 'sprintf("%05.1f|%s|%d|%x", (float) $this->same(@), (string) $this->same(@), (int) substr((string) $this->same(@), 0, 5), 77)',
        'number_format((float) $this->same(@), 2)', '(strcmp((string) $this->same(@), (string) $this->same(@)) <=> 0)', 'array_search(@, (array) $this->same(@))', 'array_key_exists(0, (array) $this->same(@))',
        'array_diff((array) $this->same(@), (array) $this->same(@))', 'array_intersect_key((array) $this->same(@), (array) $this->same(@))', 'array_fill_keys(["p", 1], @)', 'array_pad((array) $this->same(@), 4, @)',
        'array_chunk((array) $this->same(@), 2)', 'array_column([["id" => 1, "v" => @]], "v", "id")', 'strpos((string) $this->same(@), (string) $this->same(@))', 'str_replace("a", (string) $this->same(@), (string) $this->same(@))',
        'ucwords((string) $this->same(@))', 'nl2br((string) $this->same(@))', 'wordwrap((string) $this->same(@), 3, "|", true)', 'str_split((string) $this->same(@), 2)', 'dechex(abs((int) substr((string) $this->same(@), 0, 5)))', 'ord((string) $this->same(@))',
        'is_callable(@)', 'is_iterable(@)', 'settype($a, "integer")', 'htmlspecialchars((string) $this->same(@))', 'addslashes((string) $this->same(@))',
    ];

    private string $called = '';
    private Randomizer $random;
    /** @var list<string> */
    private array $names = ['$a', '$b', '$c'];
    private int $count = 0;
    private int $depth = 0;
    private bool $loops = false;
    /** @var list<int> How many parameters each function takes. */
    private array $functions = [];

    /** Whether the scenario holds variables by reference, to which the interpreter takes no `??=` yet. */
    private bool $refers;

    /** @param bool $maps whether an array_map takes a closure, which compiled code mixes up, as repros/miscompilation says */
    public function __construct(private int $seed, private bool $maps)
    {
        $this->random = new Randomizer(new Xoshiro256StarStar($seed));
        $this->refers = $this->chance(40);
    }

    public function scenario(string $name): Scenario
    {
        $this->called = $name;
        $helpers = [];
        for ($i = $this->below(3); $i > 0; $i--) {
            $this->names = ['$a', '$b', '$c'];
            $at = count($this->functions);
            // No number or text takes a value here, and no reference has a type: repros/miscompilation holds what both do wrong.
            $defaults = ['' => 'null', 'bool ' => 'true', 'array ' => '[1]', '?array ' => 'null', 'iterable ' => '[1]', 'mixed ' => '[2]'];
            $types = array_map(fn (): string => $this->one(['', '', ...array_keys($defaults)]), range(0, 2));
            $result = $this->one(['', '', ': bool', ': mixed', ': mixed']);
            $reference = $this->chance(15) ? '&' : '';
            $types[1] = $reference === '' ? $types[1] : '';
            $body = $this->block(1 + $this->below(4));
            $value = $this->value(2);
            $this->starts($body, $value);
            $body->of[] = new St(['return ', $value, ';'], ['return ', $value, ';']);
            $helpers[] = new Method('', "{$name}f$at($types[0]\$a, $types[1]$reference\$b = {$defaults[$types[1]]}, $types[2]\$c = {$defaults[$types[2]]})$result", $body);
            $this->functions[] = $reference === '' ? 1 : 2;
        }
        $this->names = ['$a', '$b', '$c'];
        $body = $this->block(4 + $this->below(8));
        $this->starts($body);
        foreach ($this->names as $held) {
            $body->of[] = new St(["\$this->show('$held', $held ?? null);"], ["\$this->show('$held', $held ?? null);"]);
        }
        $arguments = implode(', ', [$this->one(self::VALUES), $this->one(self::VALUES), $this->one(self::VALUES)]);

        return new Scenario($this->seed, $name, $helpers, new Method('', "$name(\$a, \$b, \$c)", $body), $arguments, $arguments);
    }

    /** Gives each local of the body a value first, since the interpreter takes none that may have no value. */
    private function starts(Block $body, ?Ex $after = null): void
    {
        preg_match_all('/\$(?:v\d+|e)\b/', $body->php() . ($after?->php() ?? ''), $found);
        $names = array_unique($found[0]);
        array_unshift($body->of, self::st('$turns = 0;' . implode('', array_map(static fn (string $name): string => " $name = null;", $names))));
    }

    private function below(int $count): int { return $this->random->getInt(0, $count - 1); }
    private function chance(int $percent): bool { return $this->below(100) < $percent; }
    /** Whether the value leaves the variable as it is. */
    private function leaves(string $held, Ex $value): bool
    {
        $name = $this->refers ? '\\$\\w+' : preg_quote($held, '/') . '\\b';

        return !preg_match("/(?:\\+\\+|--)$name|$name(?:\\+\\+|--| = )|settype|->c\\d+f/", $value->php());
    }

    private function one(array $of): mixed { return $of[$this->below(count($of))]; }

    private static function ex(string|Ex ...$pieces): Ex
    {
        return new Ex('any', 20, array_map(static fn (string|Ex $piece): string|array => is_string($piece) ? $piece : [$piece, 0], $pieces), $pieces);
    }

    private static function st(string|Ex|Block ...$pieces): St { return new St($pieces, $pieces); }

    private function block(int $count): Block
    {
        $this->depth++;
        $of = [];
        for (; $count > 0; $count--) {
            $of[] = $this->statement();
        }
        $this->depth--;

        return new Block($of);
    }

    private function name(): string { return $this->one($this->names); }

    private function target(): string
    {
        if ($this->chance(25) && count($this->names) < 9) {
            $this->names[] = $name = '$v' . $this->count++;

            return $name;
        }

        return $this->name();
    }

    private function written(string $template, \Closure $value): Ex
    {
        $pieces = [];
        foreach (explode('@', $template) as $at => $text) {
            if ($at > 0) {
                $pieces[] = $value();
            }
            $pieces[] = $text;
        }

        return self::ex(...$pieces);
    }

    private function value(int $deep): Ex
    {
        if ($deep <= 0 || $this->chance(15)) {
            return self::ex($this->chance(65) ? '(' . $this->name() . ' ?? null)' : $this->one(self::VALUES));
        }
        $next = fn (): Ex => $this->value($deep - 1);
        // What repros/ says goes wrong already stays out: an int of a float past its range, a key that is an array or the
        // greatest int, and a divisor of 0 beside a value that is no number.
        $short = fn (): Ex => self::ex('substr((string) $this->same(', $next(), '), 0, 5)');
        $whole = fn (): Ex => self::ex('(int) ', $short());
        switch ($this->below(30)) {
            case 0: case 1: case 2: case 3: case 4: case 5:
                // An array written out is no text yet, so one that a value holds stands in its place.
                return $this->chance(70)
                    ? self::ex('(', $next(), ' ' . $this->one(['+', '-', '*', '**']) . ' ', $next(), ')')
                    : self::ex('($this->same(', $next(), ') . $this->same(', $next(), '))');
            case 6: case 7: case 8:
                return self::ex('(', $next(), ' ' . $this->one(['==', '!=', '===', '!==', '<', '<=', '>', '>=', '<=>']) . ' ', $next(), ')');
            case 9:
                return self::ex('(', $whole(), ' ' . $this->one(['&', '|', '^', '<<', '>>', '%', '/']) . ' ', $whole(), ')');
            case 10:
                return self::ex('(', $next(), ' ' . $this->one(['&&', '||', 'xor', 'and', 'or']) . ' ', $next(), ')');
            case 11: case 12:
                return self::ex('(' . $this->one(['(float)', '(string)', '(bool)', '(array)', '-', '+', '!', '(int) (string)']) . ' $this->same(', $next(), '))');
            case 13:
                return self::ex('(', $next(), ' ? ', $next(), ' : ', $next(), ')');
            case 14:
                return self::ex('(', $next(), ' ?: ', $next(), ')');
            case 15:
                $name = $this->name();

                return self::ex("((!is_array($name) ? null : {$name}[", $short(), ']) ?? ', $next(), ')');
            case 16:
                return self::ex('[', $next(), ', $this->same(', $short(), ') => ', $next(), ', ', $next(), ']');
            case 17:
                return self::ex('[...(array) ', $next(), ', ', $next(), ']');
            case 18: case 19: case 20: case 21:
                return $this->written($this->one(self::CALLS), $next);
            case 22:
                if ($this->functions !== []) {
                    $at = $this->below(count($this->functions));

                    return $this->functions[$at] === 2
                        ? self::ex("\$this->{$this->called}f$at(", $next(), ', ' . $this->name() . ')')
                        : self::ex("\$this->{$this->called}f$at(", $next(), ', ', $next(), ')');
                }

                return $next();
            case 23:
                return self::ex('(match (true) { ', $next(), ' == ', $next(), ' => ', $next(), ', default => ', $next(), ' })');
            case 24:
                return self::ex('"<{' . $this->name() . '}> $a"');
            case 25:
                if (!$this->maps) {
                    return $next();
                }
                $parameter = '$v' . $this->count++;
                $this->names[] = $parameter;
                $body = $next();
                array_pop($this->names);

                return self::ex("array_map(fn ($parameter) => ", $body, ', (array) ', $next(), ')');
            case 26:
                $name = $this->name();

                return self::ex("($name = ", $next(), ')');
            case 27:
                $name = $this->name();

                // `++` and `--` of any other value add 1 as `+` does, as repros/miscompilation says.
                return self::ex("(!is_int($name) && !is_float($name) ? 5 : " . $this->one(['++', '--']) . "$name)");
            case 28:
                $name = $this->name();

                return self::ex("(!is_int($name) && !is_float($name) ? 5 : $name" . $this->one(['++', '--']) . ')');
            default:
                $name = $this->name();

                return self::ex("(!is_string($name) && isset({$name}[", $short(), ']))');
        }
    }

    private function statement(): St
    {
        $pick = $this->below(40);
        if ($this->depth > 3 && $pick >= 20) {
            $pick = $this->below(20);
        }
        switch (true) {
            case $pick < 6:
                $value = $this->value(3);

                return self::st($this->target() . ' = ', $value, ';');
            case $pick < 9:
                // A right side that changes the variable is read too late, as repros/miscompilation says.
                $held = $this->name();
                $value = $this->value(2);
                if (!$this->leaves($held, $value)) {
                    $value = $this->value(0);
                }

                return self::st($held . ' ' . $this->one(['+=', '-=', '*=', '.=', '**=', '.=', $this->refers ? '+=' : '??=']) . ' $this->same(', $value, ');');
            case $pick < 11:
                $name = $this->name();

                return self::st("if (!is_string($name)) { {$name}[substr((string) \$this->same(", $this->value(1), '), 0, 5)] = ', $this->value(2), '; }');
            case $pick < 12:
                return self::st($this->name() . '[] = ', $this->value(2), ';');
            case $pick < 14:
                $name = $this->name();

                return self::st("if (is_array($name)) { unset({$name}[substr((string) \$this->same(", $this->value(1), '), 0, 5)]); }');
            case $pick < 15:
                $name = $this->name();

                return self::st("if (is_int($name) || is_float($name)) { $name" . $this->one(['++', '--']) . '; }');
            case $pick < 16:
                return self::st('[' . $this->target() . ', ' . $this->target() . '] = (array) $this->same(', $this->value(2), ');');
            case $pick < 17:
                return self::st($this->target() . ($this->refers ? ' =& ' : ' = ') . $this->name() . ';');
            case $pick < 20:
                return self::st("\$this->show('x', ", $this->value(3), ');');
            case $pick < 25:
                $test = $this->value(2);
                $then = $this->block(1 + $this->below(3));

                return $this->chance(50) ? self::st('if (', $test, ') ', $then) : self::st('if (', $test, ') ', $then, ' else ', $this->block(1 + $this->below(2)));
            case $pick < 29:
                $value = $this->target();
                $key = '$v' . $this->count++;
                $of = $this->value(2);
                $body = $this->body();

                return self::st('foreach ((array) $this->same(', $of, ") as $key => $value) { if (++\$turns > 60) { break; } ", $body, ' }');
            case $pick < 32:
                $counter = '$v' . $this->count++;

                return self::st("for ($counter = 0; $counter < " . $this->below(5) . '; ' . $counter . '++) { if (++$turns > 60) { break; } ', $this->body(), ' }');
            case $pick < 34:
                $tries = $this->block(1 + $this->below(3));
                // No try stands in a finally, whose code doubles with each, as repros/compiler says.
                [$deep, $this->depth] = [$this->depth, 4];
                $last = $this->block(1);
                $this->depth = $deep;

                return self::st('try ', $tries, ' catch (' . $this->one(['\Throwable', '\TypeError', '\DivisionByZeroError', '\ArithmeticError', '\ValueError']) . " \$e) { \$this->show('caught', \$e::class); } finally ", $last);
            case $pick < 36:
                return self::st('switch (', $this->value(2), ') { case ', $this->value(0), ': ', $this->block(1), $this->one([' break;', '']) . ' case ', $this->value(1), ': ', $this->block(1), ' break; default: ', $this->block(1), ' }');
            case $pick < 38:
                $turn = '$v' . $this->count++;

                return self::st("$turn = " . $this->below(5) . "; while ($turn-- > 0 && ", $this->value(2), ') { if (++$turns > 60) { break; } ', $this->body(), ' }');
            default:
                $held = $this->name();
                $reference = $this->refers && $this->chance(50) ? '&' : '';
                $call = '$v' . $this->count++;

                // The body sees what it takes alone.
                $outer = $this->names;
                $this->names = [$held, '$x'];
                $body = $this->value(1);
                $this->names = $outer;

                return self::st("$call = function (\$x = 1) use ($reference$held) { $held = ", $body, "; return [\$x, $held]; }; \$this->show('call', $call(", $this->value(1), '));');
        }
    }

    private function body(): Block
    {
        $body = $this->block(1 + $this->below(3));
        if ($this->chance(30)) {
            array_unshift($body->of, self::st('if (', $this->value(1), ') { ' . $this->one(['break;', 'continue;']) . ' }'));
        }

        return $body;
    }
}
