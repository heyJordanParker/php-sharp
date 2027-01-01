<?php
// A source with a few of its tokens dropped, doubled, swapped, or replaced, for the parsers.

declare(strict_types=1);

namespace Fuzz;

use Random\Engine\Xoshiro256StarStar;
use Random\Randomizer;

final class Broken
{
    private const PIECES = [
        '(', ')', '[', ']', '{', '}', ';', ',', '=>', '->', '?->', '::', '...', '=', '==', '=&', '&', '&&', '|', '|>', '?', ':', '??', '??=', '!', '-', '--', '.',
        '$x', '$', '$$x', '{$x}', '"', "'", '"{$', '`', '<<<A', 'A', '#[', '#', '/*', '*/', '//', '0x', '1_', '1__0', '1e', '0b2', '09', '.5', '1.', '\\', 'fn', 'function', 'static',
        'match', 'new', 'class', 'enum', 'readonly', 'final', 'abstract', 'yield', 'yield from', 'throw', 'use', 'namespace', 'const', 'goto', 'x:', 'catch', 'finally', 'else', 'case',
        'instanceof', 'clone', 'print', 'list', 'array', 'null', 'int', '(int)', '(unset)', '@', 'global', 'declare(ticks=1)', '__halt_compiler();', '?>', '<?php', '<?=', "\0", "\xff", "é",
    ];

    /** PHP that names each form the parsers know. */
    public const SOURCES = [
        "function f(\$a, ?int \$b = null, string ...\$c): ?array { foreach (\$a as \$k => [\$x, 'y' => \$y]) { if (\$x) { continue; } elseif (\$y) { break; } else { return [\$k => \$x, ...\$c]; } } return null; }",
        "final class P extends Q implements R, S { use T { a as protected b; } const int A = 1 + 2 * 3; public readonly ?int \$x; public static \$s = [1, 'a' => 2]; public function __construct(private int \$p = 5, protected readonly array \$q = []) { parent::__construct(); static::\$s[] = \$this->x?->y::\$z; } abstract function n(); }",
        "enum E: string implements I { case A = 'a'; case B = 'b'; const C = self::A; public static function m(): self { return self::from('a'); } }",
        "function g() { \$f = fn (int \$x = 1): int => \$x ** 2 <=> 3; \$g = function () use (\$f, &\$h) { yield \$f => 1; yield from [1]; return match (true) { \$f, \$h => 1, default => throw new \\X('a') }; }; }",
        "function h(\$a) { \$s = \"a {\$a['b']->c} \$a[0] \$a[b] \$a->b \${a} \\n\"; \$t = <<<X\n  a \$a\n  X; switch (\$a) { case 1: case 2; default: echo 1, 2; } do { \$a--; } while (\$a > 0); for (\$i = 0, \$j = 1; \$i < 3; \$i++, \$j *= 2); while (\$a): \$a = 0; endwhile; }",
        "function i() { try { \$a = (int) '5' . -3 % 2; \$b = !\$a instanceof P && isset(\$a[1], \$b->c) || empty(\$a) xor \$c; list(, \$x) = [1, 2]; [\$a, [\$b]] = \$x; } catch (A | B \$e) { unset(\$a['x']); } finally { global \$g; static \$z = 1; goto end; } end: return new class(1) extends P { public int \$v = 1; }; }",
        "namespace N; use A\\B\\{C, D as E}; use function f; use const X; #[Attr(1, name: 2)] interface J extends K { const X = 1; public function m(self|null \$a, A&B \$b, (A&B)|null \$c = null): static; } trait U { private static ?self \$i = null; }",
    ];

    public static function of(string $source, int $seed): string
    {
        $random = new Randomizer(new Xoshiro256StarStar($seed));
        preg_match_all('/"(?:[^"\\\\]|\\\\.)*"|\'(?:[^\'\\\\]|\\\\.)*\'|\s+|\$?\w+|[^\w\s]/s', $source, $found);
        $tokens = $found[0];
        for ($i = $random->getInt(1, 3); $i > 0 && count($tokens) > 3; $i--) {
            $at = $random->getInt(1, count($tokens) - 1);
            $piece = self::PIECES[$random->getInt(0, count(self::PIECES) - 1)];
            match ($random->getInt(0, 5)) {
                0 => array_splice($tokens, $at, 1),
                1 => array_splice($tokens, $at, 0, [$tokens[$at]]),
                2 => array_splice($tokens, $at, 1, [$piece]),
                3, 4 => array_splice($tokens, $at, 0, [' ', $piece, ' ']),
                5 => [$tokens[$at], $tokens[$at - 1]] = [$tokens[$at - 1], $tokens[$at]],
            };
        }

        return implode('', $tokens);
    }
}
