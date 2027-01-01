<?php

declare(strict_types=1);

/*
 * Makes a case a fuzzer found as short as it can be while the two answers still differ in the same way: `reduce.php
 * <found file> [<seconds>]`. It takes out whole statements, then tokens with what their brackets hold.
 */

require __DIR__ . '/compare.php';

[$of, $rest] = explode("\n", file_get_contents($argv[1]), 2);
$code = explode("\nPHP:    ", $rest)[0];
$first = explode("\nnative: ", $rest, 2)[1];
// A leak's program is what `grown` runs over and over.
[$before, $after] = $of === 'leak' ? ['return grown(function () { ', ' });'] : ['', ''];
$code = substr($code, strlen($before), strlen($code) - strlen($before) - strlen($after));
$crash = str_starts_with($first, 'CRASH') ? substr($first, 0, 8) : null;
preg_match('/const CLASSES = <<<\'PHP\'\n(.*?)\n    PHP;/s', file_get_contents(__DIR__ . '/programs.php'), $classes);
$head = HEAD . (in_array($of, ['program', 'leak'], true) ? preg_replace('/^    /m', '', $classes[1]) . "\n" : '');
$folder = sys_get_temp_dir();
// A program's difference stays the one it was found for.
$kind = $of !== 'leak' && $crash === null ? kind($of, explode("\nnative: ", explode("\nPHP:    ", $rest, 2)[1])[0], $first) : null;
$until = time() + (int) ($argv[2] ?? 50);

/** The text with each piece that stands alone: what its brackets hold is a part of it. */
$pieces = static function (string $code): array {
    $tokens = array_map(static fn (array|string $token): string => is_array($token) ? $token[1] : $token, token_get_all('<?php ' . $code));
    array_shift($tokens);

    return $tokens;
};

$differs = static function (array $candidates) use ($folder, $head, $crash, $of, $kind, $before, $after): array {
    $cases = array_map(static fn (string $code): array => [$of, $before . $code . $after], $candidates);
    $holds = [];
    foreach (differences($cases, $folder, $head, 10, '64M') as [, $code, $wanted, $given]) {
        if ($crash === null ? !str_starts_with($given, 'CRASH') && !str_contains($wanted, 'ParseError') && !known($of, $wanted, $given) && ($kind === null || kind($of, $wanted, $given) === $kind) : str_starts_with($given, $crash)) {
            $holds[] = [substr($code, strlen($before), strlen($code) - strlen($before) - strlen($after)), $wanted, $given];
        }
    }

    return $holds;
};

/** Every text one cut shorter: a token with the brackets it opens, a statement up to its `;`, or what a bracket holds without it. */
$cuts = static function (string $code) use ($pieces): array {
    $tokens = $pieces($code);
    $close = [];
    $open = [];
    foreach ($tokens as $at => $token) {
        if (in_array($token, ['(', '[', '{', '${', '{$'], true)) {
            $open[] = $at;
        } elseif (in_array($token, [')', ']', '}'], true)) {
            $close[array_pop($open)] = $at;
        }
    }
    $made = [];
    $without = static function (int $from, int $to) use ($tokens, &$made): void {
        $made[] = implode('', [...array_slice($tokens, 0, $from), ...array_slice($tokens, $to + 1)]);
    };
    foreach ($tokens as $at => $token) {
        if (trim($token) === '' || $token === 'return' && $close === []) {
            continue;
        }
        // The statement or the item that starts here.
        $to = $at;
        for ($end = $at; isset($tokens[$end]); $end++) {
            $end = $close[$end] ?? $end;
            if (in_array($tokens[$end], [';', ',', '}'], true)) {
                $without($at, $end);
                break;
            }
            if (in_array($tokens[$end + 1] ?? '', [')', ']', ';', ','], true)) {
                $without($at, $end);
                $made[] = implode('', [...array_slice($tokens, 0, $at), '1', ...array_slice($tokens, $end + 1)]);
            }
        }
        if (isset($close[$at])) {
            $made[] = implode('', [...array_slice($tokens, 0, $at), ...array_slice($tokens, $at + 1, $close[$at] - $at - 1), ...array_slice($tokens, $close[$at] + 1)]);
            $without($at, $close[$at]);
        } else {
            $without($at, $at);
        }
    }
    usort($made, static fn (string $one, string $two): int => strlen($one) <=> strlen($two));

    return array_values(array_unique($made));
};

$best = [$code, '', $first];
do {
    $before = $best[0];
    foreach (array_chunk(array_filter($cuts($before), static function (string $code) use ($of): bool {
        try {
            token_get_all('<?php ' . $code, TOKEN_PARSE);

            // A variable alone is no statement PHP runs, and a case returns what the batch compares.
            return ($of === 'leak' || str_contains($code, 'return [')) && preg_match('/[;{}]\s*\$\w+\s*;/', $code) === 0;
        } catch (ParseError) {
            return false;
        }
    }), 14) as $some) {
        if (time() > $until) {
            break;
        }
        $holds = $differs($some);
        if ($holds !== []) {
            usort($holds, static fn (array $one, array $two): int => strlen($one[0]) <=> strlen($two[0]));
            $best = $holds[0];
            break;
        }
    }
} while ($best[0] !== $before && time() <= $until);
echo "$of\n$best[0]\nPHP:    $best[1]\nnative: $best[2]\n";
if ($best[1] !== '') {
    file_put_contents($argv[1], "$of\n$before$best[0]$after\nPHP:    $best[1]\nnative: $best[2]\n");
}
