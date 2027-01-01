<?php
// A generated program as a tree that prints twice: as PHP#, with the fewest parentheses spec section 19's precedence
// allows, and as the PHP that runs model.php's functions. The reducer cuts the same tree.

declare(strict_types=1);

namespace Fuzz;

/** An expression: its type, how tightly it binds, and the pieces of each print, where a child comes with what it needs. */
final class Ex
{
    /**
     * @param list<string|array{Ex, int}> $sharp
     * @param list<string|Ex> $php
     */
    public function __construct(public string $type, public int $binds, public array $sharp, public array $php) {}

    public function sharp(): string
    {
        $text = '';
        foreach ($this->sharp as $piece) {
            if (is_string($piece)) {
                $text .= $piece;
                continue;
            }
            [$child, $needs] = $piece;
            $inner = $child->sharp();
            // `- -a` is no `--a`.
            $joins = $inner !== '' && ($text !== '' && substr($text, -1) === $inner[0]) && in_array($inner[0], ['-', '+', '&'], true);
            $text .= $child->binds < $needs || $joins ? "($inner)" : $inner;
        }

        return $text;
    }

    public function php(): string
    {
        $text = '';
        foreach ($this->php as $piece) {
            $text .= is_string($piece) ? $piece : $piece->php();
        }

        return $text;
    }

    /** @return list<Ex> */
    public function children(): array
    {
        $children = [];
        foreach ($this->sharp as $piece) {
            if (is_array($piece)) {
                $children[] = $piece[0];
            }
        }

        return $children;
    }

    public function become(Ex $other): void
    {
        [$this->binds, $this->sharp, $this->php] = [$other->binds, $other->sharp, $other->php];
    }
}

/** A block of statements. */
final class Block
{
    /** @param list<St> $of */
    public function __construct(public array $of = []) {}

    public function sharp(string $indent): string
    {
        return implode('', array_map(static fn (St $one): string => $one->sharp($indent), $this->of));
    }

    public function php(): string
    {
        return implode("\n", array_map(static fn (St $one): string => $one->php(), $this->of));
    }
}

/** A statement, whose pieces are text, expressions and blocks. Text of the PHP# print starts a line after each "\n". */
final class St
{
    /**
     * @param list<string|Ex|Block> $sharp
     * @param list<string|Ex|Block> $php
     */
    public function __construct(public array $sharp, public array $php) {}

    public function sharp(string $indent): string
    {
        $text = $indent;
        foreach ($this->sharp as $piece) {
            $text .= match (true) {
                is_string($piece) => str_replace("\n", "\n$indent", $piece),
                $piece instanceof Ex => $piece->sharp(),
                default => "{\n" . $piece->sharp("$indent    ") . "$indent}",
            };
        }

        return "$text\n";
    }

    public function php(): string
    {
        $text = '';
        foreach ($this->php as $piece) {
            $text .= match (true) {
                is_string($piece) => $piece,
                $piece instanceof Ex => $piece->php(),
                default => "{\n" . $piece->php() . "\n}",
            };
        }

        return $text;
    }
}

/** One method that prints what it works out, and the methods it calls. */
final class Method
{
    public function __construct(public string $head, public string $phpHead, public Block $body, public bool $result = false) {}
}

final class Scenario
{
    /** @param list<Method> $helpers */
    public function __construct(
        public int $seed,
        public string $name,
        public array $helpers,
        public Method $main,
        public string $arguments,
        public string $phpArguments,
    ) {}

    public function sharp(): string
    {
        $text = '';
        foreach ([...$this->helpers, $this->main] as $method) {
            $text .= "    private {$method->head}\n    {\n" . $method->body->sharp('        ') . "    }\n\n";
        }

        return $text;
    }

    public function php(): string
    {
        $text = '';
        foreach ([...$this->helpers, $this->main] as $method) {
            $text .= "private function {$method->phpHead}\n{\n" . $method->body->php() . "\n}\n";
        }

        return $text;
    }
}
