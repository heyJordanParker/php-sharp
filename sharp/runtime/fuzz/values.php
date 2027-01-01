<?php

declare(strict_types=1);

/* Random values, written as PHP. */

const INTS = [0, 1, -1, 2, 3, 4, 5, 7, 8, 9, 10, 15, 16, 17, 31, 32, 33, 36, 37, 63, 64, 65, 100, 127, 128, 255, 256, 257, 1000, -2, -3, -5, -10,
    -128, -1000, 65535, 65536, 2147483647, 2147483648, -2147483648, 4294967295, 4294967296, 1735689600, PHP_INT_MAX, PHP_INT_MAX - 1];
const FLOATS = ['0.0', '-0.0', '1.0', '-1.0', '0.5', '1.5', '2.5', '-2.5', '0.1', '0.3', '1.005', '1234.5678', '1e15', '1e16', '123456789012345678.0', '1e17',
    '1e22', '1e100', '1.7976931348623157e308', '5e-324', '2.2250738585072014e-308', 'NAN', 'INF', '-INF', '9.2233720368547758e18', '-9.2233720368547758e18',
    '1e-7', '0.00001', '99999999.995', '4503599627370497.5'];
const TEXTS = ['', '0', '1', 'a', 'A', 'abc', 'ABC', 'Hello World', 'hello world', ' ', '  trim me ', "\n", "\r\n", "\t", "\0", "a\0b", "\xff", "\xc3", "\xe2\x82",
    "\xf0\x9f\x98", "\xed\xa0\x80", 'é', 'É', "e\u{301}", 'ß', 'ẞ', 'İ', 'ı', 'Σ', 'ς', 'ŉ', 'ǅ', 'ﬁ', '日本語', '한국어', '😀', '👨‍👩‍👧', "\u{200b}", "\u{a0}", "\u{feff}",
    '12', ' 12', '12 ', '-12', '+12', '012', '1e3', '1E3', '1e1000', '0x1A', '0b11', '.5', '5.', '-.5e-3', '-', '+', '.', 'e', '1_000', '9223372036854775807',
    '9223372036854775808', '-9223372036854775808', '99999999999999999999', '0.1', '1.10', 'true', 'false', 'null', 'inf', 'nan', 'yes', 'no', 'on', 'off',
    '<b>bold</b>', '<a href="x">y</a><!-- c --><?php echo 1 ?>', '&amp;&lt;&#39;&#x27;&eacute;&nbsp;&bogus;&#0;&#1114112;', "it's \"quoted\"", 'a,b;c d', '"a","b ""c""",d', "a\\'b\\\"c\\\\",
    'http://user:pw@host.example:8080/p/a/t/h?query=a%20b&x[]=1&x[]=2#frag', '//host/path', '/a/../b//c/', 'file.tar.gz', '/usr/lib/', 'a/b', '?q', 'x:y', 'http://[::1]:80/',
    'a=1&b[c]=2&b[]=3&d.e=4&f g=5', 'foo@example.com', '127.0.0.1', '256.1.1.1', '::1', 'fe80::1%eth0', '2001:db8::ff00:42:8329', '1.2.3', '1.2.3-beta', '1.2.3RC1', '00:11:22:33:44:55',
    '{"a":1,"b":[1,2.0,null,true],"c":{"":"\u00e9\ud83d\ude00"}}', '[1,2', '"\ud800"', '[[[]]]', '{"a":1,"a":2}', '1.0e5', '-0', '-0.0', ' [1] ', '"\/"',
    'a:2:{i:0;i:1;s:1:"k";d:0.5;}', 'i:5;', 's:3:"ab";', 'O:8:"stdClass":1:{s:1:"x";R:1;}', 'a:1:{i:0;R:1;}', 'b:1;', 'N;', 'd:INF;', 'i:99999999999999999999;',
    '%s', '%d', '%05d', '%-10s|', "%'*10s", '%+d', '%x', '%X', '%o', '%b', '%c', '%e', '%.3e', '%E', '%g', '%G', '%.10g', '%f', '%.1f', '%F', '%u', '%%', '%', '%2$s %1$s', '%1$s %s', '%0$s', '%.60f', '%*d', '%.*f', '%5.2f', '%h',
    '/a/', '/(a)(b)?/', '/[a-z]+/i', '/\d+/', '/^(?<name>\w+)\s/u', '/./su', '/(/', '~x~e', '#a|b#', '/(?:)/', '/\b/', '/(a+)+$/', '/\p{L}/u', '/$/m', 'abc/', '{a}i', '/a/k', "/a\0/", '/(?=b)/', '/\K/', '/(*UTF8)é/', '/é/',
    '2024-02-29', '2024-02-30 25:61:61', 'now', 'tomorrow noon', '+1 week 2 days', 'last monday of january 2023', '@86400', '@-1.5', '2024W101', '2024-12-31T23:59:60.123456Z', '10 September 2000 EST', 'first day of next month', '12/22/78', '1 month ago', '0000-00-00',
    "[s]\na=1\nb[]=x\nc=\"q\"\nd=yes\n", 'a=b', "k = 'v' ; c", 'key=${HOME}', '=?UTF-8?B?w6k=?=', '=?ISO-8859-1?Q?=E9?= x', '=E9=\r\nx', 'w6k=', 'YWJj', 'YW Jj!', '616263', '61626', 'M%C3%BCller+x', '%zz%4', 'begin', 'aaaaaaaaaaaaaaaaaaaaaaaaaaaaaa', 'the quick brown fox jumped over the lazy dog',
    'strlen', 'stdClass', 'ArrayObject', 'Iterator', 'Exception', 'none', 'PHP_EOL', 'E_ALL', 'Foo::BAR', 'PHP_INT_MAX'];
const ENCODINGS = ['UTF-8', 'utf8', 'ASCII', 'ISO-8859-1', 'ISO-8859-15', 'Windows-1252', 'Windows-1251', 'UTF-16', 'UTF-16BE', 'UTF-16LE', 'UTF-32', 'UTF-32LE', 'UCS-2', 'UCS-4', 'SJIS',
    'EUC-JP', 'ISO-2022-JP', 'JIS', 'BIG-5', 'EUC-KR', 'GB18030', 'CP936', 'UTF-7', 'UTF7-IMAP', 'HTML-ENTITIES', 'BASE64', 'Quoted-Printable', 'UUENCODE', '7bit', '8bit', 'KOI8-R', 'CP866', 'SJIS-Mobile#DOCOMO', 'EUC-JP-2004', 'ArmSCII-8', 'bogus', ''];

function pick(array $from): mixed
{
    return $from[array_rand($from)];
}

/** PHP's literal of the text, which holds any byte. */
function literal(string $text): string
{
    return '"' . preg_replace_callback('/[^ !#%-\[\]-~]/', static fn (array $one): string => sprintf('\x%02X', ord($one[0])), $text) . '"';
}

function text(): string
{
    $text = pick(TEXTS);
    while (mt_rand(0, 3) === 0) {
        $other = pick(TEXTS);
        $at = mt_rand(0, strlen($text));
        $text = match (mt_rand(0, 6)) {
            0, 1 => $text . $other,
            2 => substr($text, 0, $at) . $other . substr($text, $at),
            3 => substr($text, $at),
            4 => substr($text, 0, $at) . chr(mt_rand(0, 255)) . substr($text, $at + 1),
            5 => str_repeat($text, mt_rand(2, 9)),
            6 => substr($text, 0, $at),
        };
    }

    return substr($text, 0, 4000);
}

function int(): int
{
    return match (mt_rand(0, 9)) {
        0 => PHP_INT_MIN,
        1, 2, 3 => mt_rand(-20, 20),
        default => pick(INTS),
    };
}

function float(): string
{
    return match (mt_rand(0, 4)) {
        0 => sprintf('%.17e', (mt_rand() - 1e9) * 10 ** mt_rand(-20, 20)),
        1 => sprintf('%.3f', mt_rand(-100000, 100000) / 1000),
        default => pick(FLOATS),
    };
}

function written_int(int $value): string
{
    return $value === PHP_INT_MIN ? 'PHP_INT_MIN' : (string) $value;
}

function value(int $depth = 0): string
{
    return match (mt_rand(0, $depth > 2 ? 9 : 13)) {
        0 => 'null',
        1 => 'true',
        2 => 'false',
        3, 4 => written_int(int()),
        5 => float(),
        6, 7, 8, 9 => literal(text()),
        10 => mt_rand(0, 12) === 0 ? '(object) ' . listed($depth + 1) : listed($depth + 1),
        default => listed($depth + 1),
    };
}

function listed(int $depth = 0): string
{
    $one = match (mt_rand(0, 6)) {
        0, 1 => static fn (): string => written_int(int()),
        2 => float(...),
        3, 4 => static fn (): string => literal(text()),
        default => static fn (): string => value($depth),
    };
    $keyed = mt_rand(0, 2) === 0;
    $items = [];
    for ($left = mt_rand(0, mt_rand(0, 8) === 0 ? 40 : 6); $left > 0; $left--) {
        $items[] = $keyed && mt_rand(0, 3) !== 0
            ? (mt_rand(0, 1) ? written_int(mt_rand(0, 5) ? mt_rand(-3, 12) : pick([-1000, 127, 2147483648, 4294967296, 9223372036854775800])) : literal(mt_rand(0, 2) ? pick(['a', 'b', 'c', '1', '-5', '01', '', 'x', 'A']) : text())) . ' => ' . $one()
            : $one();
    }

    return '[' . implode(', ', $items) . ']';
}

/** An argument for the parameter, which is mostly one its function has a use for. */
function argument(string $type, string $name, string $function): string
{
    if (mt_rand(0, 300) === 0) {
        return value();
    }
    if ($type[0] === '?' || str_contains($type, '|null')) {
        if (mt_rand(0, 3) === 0) {
            return 'null';
        }
        $type = str_replace('|null', '', ltrim($type, '?'));
    }
    $types = explode('|', $type);
    $type = pick($types);
    $special = match ($name) {
        'encoding', 'to_encoding', 'from_encoding', 'encodings' => static fn (): string => $type === 'array' ? '[' . literal(pick(ENCODINGS)) . ', ' . literal(pick(ENCODINGS)) . ']'
            : literal(mt_rand(0, 2) ? 'UTF-8' : pick(ENCODINGS)),
        'callback', 'callable' => static fn (): string => pick(["'strlen'", "'intval'", "'is_int'", 'fn ($a = null, $b = null) => $a <=> $b', 'fn ($a = null, $b = null) => $b <=> $a', 'fn ($a = null) => !$a', 'fn ($a = null, $b = null) => [$b => 1]', 'fn ($a = null, $b = null) => (string) $b', 'fn ($a = null, $b = null) => strcmp(serialize($a), serialize($b))', "'strcmp'", 'fn () => throw new Exception("no")']),
        'times', 'count', 'width', 'precision', 'decimals', 'scale', 'max_phonemes', 'chunk_size', 'key_length' => static fn (): string => (string) mt_rand(-3, mt_rand(0, 5) ? 20 : 400),
        'length' => static fn (): string => (string) mt_rand(-20, mt_rand(0, 5) ? 30 : 400),
        'flags', 'mode', 'type', 'sort_flags', 'pad_type', 'options', 'filter', 'case' => static fn (): string => in_array('array', $types, true) && mt_rand(0, 1) ? listed()
            : ($type === 'int' ? (string) match (mt_rand(0, 3)) { 0 => mt_rand(0, 16), 1 => 1 << mt_rand(0, 23), 2 => mt_rand(0, 1023), 3 => mt_rand(0, 3) } : argument_of($type)),
        'from_base', 'to_base', 'base' => static fn (): string => $type === 'int' ? (string) mt_rand(-1, 40) : argument_of($type),
        'num1', 'num2', 'num', 'exponent', 'modulus' => static fn (): string => $type === 'string' ? literal(mt_rand(0, 12) ? sprintf('%s%d%s', pick(['', '', '-', '+']), $name === 'exponent' ? mt_rand(0, 30) : mt_rand(0, mt_rand(0, 2) ? 999 : PHP_INT_MAX), pick(['', '', '.5', '.0001', '.' . mt_rand(), '.000'])) : text()) : argument_of($type),
        'algo' => static fn (): string => literal(mt_rand(0, 20) ? pick(hash_algos()) : text()),
        'iterations' => static fn (): string => (string) mt_rand(-1, 5),
        'pattern' => static fn (): string => literal(mt_rand(0, 3) ? pick(array_filter(TEXTS, static fn (string $one): bool => preg_match('~^[/#{\~]~', $one) === 1)) : text()),
        'format' => static fn (): string => literal(mt_rand(0, 3) ? implode(pick(['', ' ', '|']), array_map(static fn () => pick(array_filter(TEXTS, static fn (string $one): bool => str_starts_with($one, '%'))), range(0, mt_rand(0, 3)))) : text()),
        'array', 'arrays' => static fn (): string => str_starts_with($function, 'array_sum') || !in_array('object', $types, true) || mt_rand(0, 8) ? listed() : '(object) ' . listed(),
        default => null,
    };

    return $special === null ? argument_of($type) : $special();
}

function argument_of(string $type): string
{
    return match ($type) {
        'int' => written_int(int()),
        'float' => mt_rand(0, 4) ? float() : written_int(int()),
        'bool' => pick(['true', 'false']),
        'true' => 'true',
        'string', 'path', 'opened' => literal(text()),
        'array' => listed(),
        'object' => '(object) ' . listed(),
        'callable' => "'strlen'",
        default => value(),
    };
}
