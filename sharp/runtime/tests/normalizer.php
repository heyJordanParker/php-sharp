<?php

declare(strict_types=1);

/*
 * The PHP side of normalizer.rs, on PHP 8.5 with intl, whose ICU knows Unicode 16. `php normalizer.php characters`
 * prints normalizer_characters.txt, each range of the characters normalization can change or compose. With no argument
 * it prints the digest of what PHP answers for the 70,000 inputs that test makes from those ranges.
 */

const CASES = 70_000;

final class Inputs
{
    public function __construct(private int $state) {}

    public function below(int $bound): int
    {
        $this->state = (($this->state * 1_103_515_245) + 12_345) & 0x7FFF_FFFF;

        return ($this->state >> 16) % $bound;
    }
}

function marked(int $code): bool
{
    return IntlChar::getCombiningClass($code) !== 0;
}

/** Whether normalization changes the character, orders it, or composes it with another. */
function touched(int $code, array $parts): bool
{
    $character = IntlChar::chr($code);

    return marked($code)
        || isset($parts[$code])
        || Normalizer::normalize($character, Normalizer::FORM_KD) !== $character;
}

if (($argv[1] ?? '') === 'characters') {
    $assigned = [];
    $parts = [];
    for ($code = 0; $code <= 0x10FFFF; $code++) {
        if (($code >= 0xD800 && $code <= 0xDFFF) || !IntlChar::isdefined($code)) {
            continue;
        }
        $assigned[] = $code;
        $whole = Normalizer::normalize(IntlChar::chr($code), Normalizer::FORM_KD);
        if ($whole !== IntlChar::chr($code)) {
            foreach (mb_str_split($whole) as $part) {
                $parts[IntlChar::ord($part)] = true;
            }
        }
    }
    $ranges = [];
    foreach ($assigned as $code) {
        if (!touched($code, $parts)) {
            continue;
        }
        $kind = marked($code) ? 'mark' : 'other';
        $last = array_key_last($ranges);
        if ($last !== null && $ranges[$last][0] === $kind && $ranges[$last][2] === $code - 1) {
            $ranges[$last][2] = $code;
        } else {
            $ranges[] = [$kind, $code, $code];
        }
    }
    foreach ($ranges as [$kind, $from, $to]) {
        printf("%s %X %X\n", $kind, $from, $to);
    }

    return;
}

$pools = ['mark' => [], 'other' => []];
foreach (file(__DIR__ . '/normalizer_characters.txt', FILE_IGNORE_NEW_LINES) as $line) {
    [$kind, $from, $to] = explode(' ', $line);
    for ($code = hexdec($from); $code <= hexdec($to); $code++) {
        $pools[$kind][] = IntlChar::chr($code);
    }
}
const PLAIN = ['a', 'e', 'o', 'A', ' ', '.', '1', '世', '😀', "\x80", "\xC3", "\xED\xA0\x80", "\xC0\xAF", "\xF4\x90\x80\x80"];

$inputs = new Inputs(1);
$hash = hash_init('sha256');
for ($case = 0; $case < CASES; $case++) {
    $text = '';
    for ($count = $inputs->below(12); $count > 0; $count--) {
        $kind = $inputs->below(20);
        $text .= match (true) {
            $kind < 8 => $pools['mark'][$inputs->below(count($pools['mark']))],
            $kind < 14 => $pools['other'][$inputs->below(count($pools['other']))],
            // Invalid bytes are the last five, drawn seldom, since one makes the whole text false.
            $kind === 14 && $inputs->below(4) === 0 => PLAIN[9 + $inputs->below(5)],
            default => PLAIN[$inputs->below(9)],
        };
    }
    foreach ([Normalizer::FORM_D, Normalizer::FORM_KD, Normalizer::FORM_C, Normalizer::FORM_KC] as $form) {
        $answer = Normalizer::normalize($text, $form);
        hash_update($hash, $answer === false ? 'b0' : 's' . strlen($answer) . ':' . $answer);
    }
}
echo hash_final($hash), "\n";
