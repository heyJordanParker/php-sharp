<?php

declare(strict_types=1);

/*
 * Prints what PHP answers for the inputs of string_members.rs, one SHA-256 of 70,000 answers for each function. Run it
 * on PHP 8.5 with mbstring, and put the lines it prints in that test's table: `php sharp/runtime/tests/string_members.php`.
 */

const CASES = 70_000;

const FRAGMENTS = [
    '', 'a', 'b', 'A', 'Z', ' ', "\t", "\n", "\r", "\r\n", "\0", "\x0B", "\x0C", "\x1C", ',', '"', '.', '-', '_', '1', ':', '^', '`',
    'ß', 'ẞ', 'İ', 'ı', 'Σ', 'ς', 'σ', 'ǅ', 'ǈ', 'ﬁ', 'é', 'É', "e\u{301}", 'Å', "A\u{30A}", '한', '世', '界', '😀',
    "\u{A0}", "\u{2003}", "\u{3000}", "\u{180E}", "\u{85}", "\u{2028}", "\u{200B}", 'ΣΑΣ', "'", "\u{1E9B}", '٣', 'Ⅻ',
    "\x80", "\xC3", "\xE4\xB8", "\xFF", "\xED\xA0\x80", "\xC0\xAF", "\xF4\x90\x80\x80", "\xF0\x9F",
];

final class Inputs
{
    public function __construct(private int $state) {}

    public function below(int $bound): int
    {
        $this->state = (($this->state * 1_103_515_245) + 12_345) & 0x7FFF_FFFF;

        return ($this->state >> 16) % $bound;
    }

    public function fragments(int $count): string
    {
        $text = '';
        while ($count-- > 0) {
            $text .= $this->below(20) === 0 ? chr($this->below(256)) : FRAGMENTS[$this->below(count(FRAGMENTS))];
        }

        return $text;
    }

    public function text(): string
    {
        return $this->fragments($this->below(8) === 0 ? $this->below(60) : $this->below(8));
    }

    /** A text to search `$text` for, which is a part of it three times in four. */
    public function part(string $text): string
    {
        $length = strlen($text);

        return match ($this->below(4)) {
            0 => substr($text, 0, $this->below($length + 1)),
            1 => substr($text, $this->below($length + 1)),
            2 => substr($text, $this->below($length + 1), $this->below(6)),
            default => $this->fragments($this->below(3)),
        };
    }

    public function filled(string $text): string
    {
        return $text === '' ? ',' : $text;
    }

    public function around(int $length): int
    {
        return $this->below((2 * $length) + 7) - $length - 3;
    }
}

function written(mixed $value): string
{
    return match (true) {
        is_string($value) => 's' . strlen($value) . ':' . $value,
        is_int($value) => 'i' . $value . ';',
        is_bool($value) => 'b' . (int) $value,
        $value === null => 'n',
        is_array($value) => 'a' . count($value) . ':' . implode('', array_map(written(...), $value)),
    };
}

/** @return array<string, Closure(Inputs): mixed> */
function functions(): array
{
    $classes = ['\p{L}', '\p{Nd}', '\p{L}\p{Nd}', '\p{Z}\t\n\x{0B}\f\r\x{1C}-\x{1F}', '\p{Lu}', '\p{Ll}'];
    $csv = "/\\A(?:\"(?:[^\"]|\"\")*\"|[^\",]*)(?:,(?:\"(?:[^\"]|\"\")*\"|[^\",]*))*\\z/";

    return [
        'strlen' => static fn (Inputs $in) => strlen($in->text()),
        'substr' => static function (Inputs $in) {
            $text = $in->text();
            $from = $in->around(strlen($text));

            return substr($text, $from, $in->below(3) === 0 ? null : $in->around(strlen($text)));
        },
        'str_contains' => static fn (Inputs $in) => str_contains($text = $in->text(), $in->part($text)),
        'str_starts_with' => static fn (Inputs $in) => str_starts_with($text = $in->text(), $in->part($text)),
        'str_ends_with' => static fn (Inputs $in) => str_ends_with($text = $in->text(), $in->part($text)),
        'str_repeat' => static fn (Inputs $in) => str_repeat($in->text(), $in->below(6)),
        'str_replace' => static function (Inputs $in) {
            $text = $in->text();
            $old = $in->filled($in->part($text));

            return str_replace($old, $in->fragments($in->below(3)), $text);
        },
        'explode' => static function (Inputs $in) {
            $text = $in->text();
            $delimiter = $in->filled($in->part($text));

            return explode($delimiter, $text, [PHP_INT_MAX, 1, 2, 3, 0, -1, -3][$in->below(7)]);
        },
        'implode' => static function (Inputs $in) {
            $separator = $in->fragments($in->below(3));
            $pieces = [];
            for ($count = $in->below(6); $count > 0; $count--) {
                $pieces[] = $in->text();
            }

            return implode($separator, $pieces);
        },
        'mb_strlen' => static fn (Inputs $in) => mb_strlen($in->text(), 'UTF-8'),
        'mb_substr' => static function (Inputs $in) {
            $text = $in->text();
            $from = $in->around(strlen($text));

            return mb_substr($text, $from, $in->below(3) === 0 ? null : $in->around(strlen($text)), 'UTF-8');
        },
        'mb_strpos' => static function (Inputs $in) {
            $text = $in->text();
            $needle = $in->part($text);

            return mb_strpos($text, $needle, $in->below(2) === 0 ? 0 : $in->around(mb_strlen($text)), 'UTF-8');
        },
        'mb_strrpos' => static function (Inputs $in) {
            $text = $in->text();
            $needle = $in->part($text);

            return mb_strrpos($text, $needle, $in->below(2) === 0 ? 0 : $in->around(mb_strlen($text)), 'UTF-8');
        },
        'mb_convert_case' => static fn (Inputs $in) => mb_convert_case($in->text(), $in->below(8), 'UTF-8'),
        'mb_strtolower' => static fn (Inputs $in) => mb_strtolower($in->text(), 'UTF-8'),
        'mb_strtoupper' => static fn (Inputs $in) => mb_strtoupper($in->text(), 'UTF-8'),
        'mb_ucfirst' => static fn (Inputs $in) => mb_ucfirst($in->text(), 'UTF-8'),
        'mb_lcfirst' => static fn (Inputs $in) => mb_lcfirst($in->text(), 'UTF-8'),
        'mb_ord' => static fn (Inputs $in) => mb_ord($in->text(), 'UTF-8'),
        'mb_str_split' => static fn (Inputs $in) => mb_str_split($in->text(), 1 + $in->below(3), 'UTF-8'),
        'mb_str_pad' => static function (Inputs $in) {
            $text = $in->text();
            $width = $in->below(30);
            $pad = $in->fragments($in->below(4));

            return mb_str_pad($text, $width, $pad, $in->below(3), 'UTF-8');
        },
        'mb_trim' => static fn (Inputs $in) => mb_trim($in->text(), $in->below(2) === 0 ? null : $in->text()),
        'mb_ltrim' => static fn (Inputs $in) => mb_ltrim($in->text(), $in->below(2) === 0 ? null : $in->text()),
        'mb_rtrim' => static fn (Inputs $in) => mb_rtrim($in->text(), $in->below(2) === 0 ? null : $in->text()),
        'preg_match' => static function (Inputs $in) use ($classes, $csv) {
            $text = $in->text();
            $class = $in->below(count($classes) + 1);

            return preg_match($class === count($classes) ? $csv : "/\\A[{$classes[$class]}]+\\z/u", $text);
        },
        'preg_split' => static fn (Inputs $in) => preg_split("/\\r\\n|\\n|\\r/", $in->text()),
        'str_getcsv' => static fn (Inputs $in) => str_getcsv($in->text(), ',', '"', ''),
    ];
}

$seed = 0;
foreach (functions() as $name => $call) {
    $inputs = new Inputs(++$seed);
    $hash = hash_init('sha256');
    for ($case = 0; $case < CASES; $case++) {
        try {
            $answer = written($call($inputs));
        } catch (ValueError $error) {
            $answer = 'E' . $error->getMessage() . ';';
        }
        hash_update($hash, $answer);
        if (($argv[1] ?? '') === $name) {
            echo $case, ' ', bin2hex($answer), "\n";
        }
    }
    if (!isset($argv[1])) {
        printf("    (\"%s\", \"%s\"),\n", $name, hash_final($hash));
    }
}
