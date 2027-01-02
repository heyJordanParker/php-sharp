<?php

declare(strict_types=1);

/*
 * Times each of PHP's functions that sharp-runtime replaces, on the inputs sharp/runtime/benches times, and prints for
 * each the function, the input's size, the CPU nanoseconds of one call, the least of five rounds of 20 ms, and the
 * CRC-32 of what it answers.
 */

function cpu(): int
{
    $time = getrusage();

    return ($time['ru_utime.tv_sec'] + $time['ru_stime.tv_sec']) * 1_000_000_000
        + ($time['ru_utime.tv_usec'] + $time['ru_stime.tv_usec']) * 1_000;
}

// Each case is compiled into its own loop, so the loop calls the function itself, with no closure around each call.
// `SHARP_PART`, as `part/parts`, names the part of the rows this process times, as benches/measure.rs reads it.
[$part, $parts] = array_map(intval(...), explode('/', getenv('SHARP_PART') ?: '0/1'));
define('PART', $part);
define('PARTS', $parts);

// `$answer` is what `$code` leaves to show, where `$code` is statements and not the call alone.
function run(string $name, string $size, string $code, array $given = [], ?Closure $shown = null, string $answer = ''): void
{
    $rounds = eval("return static function (int \$calls, array \$given) { extract(\$given); while (\$calls--) { $code; } };");
    $value = eval('extract($given); ' . ($answer === '' ? "return $code;" : "$code; return $answer;"));
    // A row this process does not time has run once, so what it leaves behind is there for a later row.
    $rows = getenv('SPEED_ROWS');
    if (crc32($name) % PARTS !== PART || ($rows !== false && !in_array("$name/$size", explode(' ', $rows), true))) {
        return;
    }
    $calls = 1;
    $best = INF;
    for ($round = 0; $round < 6;) {
        $start = cpu();
        $rounds($calls, $given);
        $spent = cpu() - $start;
        if ($round === 0 && $spent < 20_000_000) {
            $calls *= 2;
            continue;
        }
        if ($round > 0) {
            $best = min($best, $spent / $calls);
        }
        $round++;
    }
    printf("%s\t%s\t%.2f\t%s\n", $name, $size, $best, $shown === null ? '-' : crc32($shown($value)));
}

$same = static fn (mixed $value): string => (string) $value;
$flag = static fn (mixed $value): string => $value ? '1' : '0';
$joined = static fn (array $parts): string => implode("\0", $parts);

$short = 'Hello, PHP# world!';
$long = str_repeat($short, 227) . ' END42';
$spaced = str_repeat(' ', 512) . $long . str_repeat(' ', 512);
$commas = str_repeat('abcdefgh,', 1000);
$digits = str_repeat('1234567890', 10);
$label = str_repeat('a', 60);
$domain = str_repeat('b', 60);
$numbers = array_map(static fn (int $n): int => ($n * 7919) % 10_007, range(0, 9999));

foreach (['short' => $short, 'long' => $long] as $size => $data) {
    $given = ['data' => $data, 'encoded' => base64_encode($data), 'raw' => rawurlencode($data),
        'length' => strlen($data) - 8];
    // Two compressors write other bytes, so a row answers with what its bytes uncompress to.
    run('gzcompress', $size, 'gzcompress($data)', $given, static fn (string $packed): string => gzuncompress($packed));
    run('gzuncompress', $size, 'gzuncompress($packed)', ['packed' => gzcompress($data)], $same);
    run('base64_encode', $size, 'base64_encode($data)', $given, $same);
    run('base64_decode', $size, 'base64_decode($encoded)', $given, $same);
    run('hash', $size, "hash('sha256', \$data)", $given, $same);
    run('hash_equals', $size, 'hash_equals($data, $data)', $given, $flag);
    $hashed = $given + ['hashed' => password_hash($data, PASSWORD_ARGON2ID)];
    run('password_hash', $size, 'password_hash($data, PASSWORD_ARGON2ID)', $given);
    run('password_verify', $size, 'password_verify($data, $hashed)', $hashed, $flag);
    $cipher = $given + ['key' => str_repeat('k', 32), 'nonce' => str_repeat('n', 24)];
    $cipher['sealed'] = sodium_crypto_aead_xchacha20poly1305_ietf_encrypt($data, 'App.User.token', $cipher['nonce'],
        $cipher['key']);
    run('sodium_crypto_aead_xchacha20poly1305_ietf_encrypt', $size,
        "sodium_crypto_aead_xchacha20poly1305_ietf_encrypt(\$data, 'App.User.token', \$nonce, \$key)", $cipher, $same);
    run('sodium_crypto_aead_xchacha20poly1305_ietf_decrypt', $size,
        "sodium_crypto_aead_xchacha20poly1305_ietf_decrypt(\$sealed, 'App.User.token', \$nonce, \$key)", $cipher, $same);
    run('strlen', $size, 'strlen($data)', $given, $same);
    run('substr', $size, 'substr($data, 7, $length)', $given, $same);
    run('str_starts_with', $size, "str_starts_with(\$data, 'Hello')", $given, $flag);
    run('str_ends_with', $size, "str_ends_with(\$data, 'world!')", $given, $flag);
    run('ord', $size, 'ord($data[0])', $given, $same);
    run('bin2hex', $size, 'bin2hex($data)', $given, $same);
    run('strtolower', $size, 'strtolower($data)', $given, $same);
    run('str_replace', $size, "str_replace(['o'], ['00'], \$data)", $given, $same);
    run('strtr', $size, "strtr(\$data, 'lo', '01')", $given, $same);
    run('addcslashes', $size, "addcslashes(\$data, 'a..z')", $given, $same);
    run('crc32', $size, 'crc32($data)', $given, $same);
    run('rawurlencode', $size, 'rawurlencode($data)', $given, $same);
    run('rawurldecode', $size, 'rawurldecode($raw)', $given, $same);
    run('preg_split', $size, "preg_split('/,\\s*/', \$data)", $given, $joined);
    run('preg_match_all', $size, "preg_match_all('/(\\w+)!/', \$data, \$sets, PREG_SET_ORDER) ? \$sets : []", $given,
        static fn (array $sets): string => implode("\0", array_column($sets, 1)));
    run('preg_grep', $size, "preg_grep('/!\\z/', \$words)", $given + ['words' => explode(' ', $data)], $joined);
    run('preg_replace', $size, "preg_replace('/o/', '0', \$data)", $given, $same);
    run('preg_test', $size, "preg_match('/(w\\w+)!/', \$data)", $given, $flag);
    run('preg_match', $size, "preg_match('/(w\\w+)!/', \$data, \$matches)", $given, $flag);
}

foreach (['short' => [$short, 'world'], 'long' => [$long, 'END']] as $size => [$data, $needle]) {
    $given = ['data' => $data, 'needle' => $needle, 'first' => $needle[0]];
    run('strpos', $size, 'strpos($data, $needle)', $given, $same);
    run('str_contains', $size, 'str_contains($data, $needle)', $given, $flag);
    run('strpbrk', $size, 'strpbrk($data, $first)', $given, $same);
}
foreach (['short' => [$short, 'o'], 'long' => [$long, 'Hello, PHP# world!Hello']] as $size => [$data, $needle]) {
    run('strrpos', $size, 'strrpos($data, $needle)', ['data' => $data, 'needle' => $needle], $same);
}
foreach (['short' => "  $short  ", 'long' => $spaced] as $size => $data) {
    run('trim', $size, 'trim($data)', ['data' => $data], $same);
    run('rtrim', $size, 'rtrim($data)', ['data' => $data], $same);
}
foreach (['short' => ['a', 'b', 'c'], 'long' => array_fill(0, 1000, 'abcdefgh')] as $size => $list) {
    run('implode', $size, "implode(',', \$list)", ['list' => $list], $same);
}
foreach (['short' => 'a,b,c', 'long' => $commas] as $size => $data) {
    run('explode', $size, "explode(',', \$data)", ['data' => $data], $joined);
}
foreach (['short' => 65, 'long' => 1089] as $size => $value) {
    run('chr', $size, 'chr($value % 256)', ['value' => $value], $same);
}
foreach (['short' => ['1.50', '2.25'], 'long' => ["$digits.50", "$digits.25"]] as $size => [$one, $two]) {
    run('bccomp', $size, 'bccomp($one, $two, 2)', ['one' => $one, 'two' => $two], $same);
}
// What a native program does for each member of a `BcMath\Number`, which `Decimal` and `BigInteger` make from text.
foreach (['short' => ['1.50', '2.25'], 'long' => ["$digits.50", "$digits.25"]] as $size => [$one, $two]) {
    $given = ['one' => $one, 'two' => $two];
    run('numberNew', $size, '(new BcMath\Number($one))->value', $given, $same);
    run('numberAdd', $size, '(new BcMath\Number($one))->add($two)->value', $given, $same);
    run('numberSub', $size, '(new BcMath\Number($one))->sub($two)->value', $given, $same);
    run('numberMul', $size, '(new BcMath\Number($one))->mul($two)->value', $given, $same);
    run('numberDiv', $size, '(new BcMath\Number($one))->div($two, 10)->value', $given, $same);
    run('numberMod', $size, '(new BcMath\Number($one))->mod($two, 0)->value', $given, $same);
    run('numberPow', $size, '(new BcMath\Number($one))->pow(5)->value', $given, $same);
    run('numberRound', $size, '(new BcMath\Number($one))->round(0, RoundingMode::HalfEven)->value', $given, $same);
}
foreach (['short', 'long'] as $size) {
    run('time', $size, 'time()');
    run('hrtime', $size, 'hrtime(true)');
    run('getcwd', $size, 'getcwd()');
}
foreach (['short' => '/etc/hosts', 'long' => '/tmp/' . str_repeat('a', 200)] as $size => $path) {
    // PHP keeps the last file's status, which sharp-runtime does not, so each call starts without it.
    run('is_file', $size, 'clearstatcache() ?? is_file($path)', ['path' => $path], $flag);
}
foreach (['short' => 'yes', 'long' => $long] as $size => $value) {
    run('filter_bool', $size, 'filter_var($value, FILTER_VALIDATE_BOOLEAN, FILTER_NULL_ON_FAILURE)', ['value' => $value],
        static fn (?bool $answer): string => $answer === null ? 'null' : ($answer ? '1' : '0'));
}
foreach (['short' => '192.168.1.1', 'long' => '2001:0db8:85a3:0000:0000:8a2e:0370:7334'] as $size => $value) {
    run('filter_ip', $size, 'filter_var($value, FILTER_VALIDATE_IP)', ['value' => $value], $flag);
    run('inet_pton', $size, 'inet_pton($value)', ['value' => $value], $same);
}
foreach (['short' => 'example.com', 'long' => "$label.$label.$label.$label.com"] as $size => $value) {
    run('filter_domain', $size, 'filter_var($value, FILTER_VALIDATE_DOMAIN, FILTER_FLAG_HOSTNAME)', ['value' => $value], $flag);
}
foreach (['short' => 'a@example.com', 'long' => "$label@$domain.$domain.com"] as $size => $value) {
    run('filter_email', $size, 'filter_var($value, FILTER_VALIDATE_EMAIL)', ['value' => $value], $flag);
}
$url = 'http://user:pw@example.com:8080/' . str_repeat('path/', 100) . '?q=' . str_repeat('v', 1500) . '#f';
foreach (['short' => 'http://example.com/p?q=1#f', 'long' => $url] as $size => $value) {
    run('filter_url', $size, 'filter_var($value, FILTER_VALIDATE_URL)', ['value' => $value], $flag);
    run('parse_url', $size, 'parse_url($value)', ['value' => $value], static fn (array $parts): string
        => implode("\0", [$parts['host'], $parts['path'], $parts['query'], $parts['fragment']]));
}
$formats = ['short' => ['%d items in %s', [3, 'a cart']], 'long' => [str_repeat('%d,', 50), range(0, 49)]];
foreach ($formats as $size => [$format, $arguments]) {
    run('sprintf', $size, 'sprintf($format, ...$arguments)', ['format' => $format, 'arguments' => $arguments], $same);
}
foreach (['short' => -5, 'long' => -5.5] as $size => $value) {
    run('abs', $size, 'abs($value)', ['value' => $value], $same);
}
foreach (['short' => 3.7, 'long' => -1e15 + 0.5] as $size => $value) {
    run('floor', $size, 'floor($value)', ['value' => $value], static fn (float $answer): string => sprintf('%.1f', $answer));
    run('is_finite', $size, 'is_finite($value)', ['value' => $value], $flag);
}
foreach (['short' => [3, 1, 2], 'long' => $numbers] as $size => $list) {
    run('max', $size, 'max($list)', ['list' => $list], $same);
    run('min', $size, 'min($list)', ['list' => $list], $same);
}
foreach (['short' => 42, 'long' => 1 / 3] as $size => $value) {
    run('strval', $size, 'strval($value)', ['value' => $value], $same);
}
foreach (['short' => '12.5', 'long' => $digits] as $size => $value) {
    run('is_numeric', $size, 'is_numeric($value)', ['value' => $value], $flag);
}
foreach (['short' => '42', 'long' => '   -123456789012345 apples and pears'] as $size => $value) {
    run('intval', $size, 'intval($value, 10)', ['value' => $value], $same);
}
foreach (['short' => ['N', [1]], 'long' => ['N100', range(0, 99)]] as $size => [$format, $list]) {
    $given = ['format' => $format, 'list' => $list, 'packed' => pack($format, ...$list)];
    run('pack', $size, 'pack($format, ...$list)', $given, $same);
    run('unpack', $size, 'unpack($format, $packed)', $given, $joined);
}
foreach (['short' => 16, 'long' => 4096] as $size => $length) {
    run('random_bytes', $size, 'random_bytes($length)', ['length' => $length]);
}

$record = '{"name":"Hello, PHP# world!","id":42,"tags":["a","b"],"ratio":0.5,"ok":true}';
foreach (['short' => $record, 'long' => '[' . implode(',', array_fill(0, 100, $record)) . ']'] as $size => $text) {
    $given = ['text' => $text, 'value' => json_decode($text, true)];
    run('json_encode', $size, 'json_encode($value)', $given, $same);
    run('json_decode', $size, 'json_decode($text, true)', $given, static fn (array $value): string => json_encode($value));
    run('json_validate', $size, 'json_validate($text)', $given, $flag);
    // `Class<T>.encode` gives the stored form as a value, which takes PHP an encode and a decode.
    run('storedValue', $size, 'json_decode(json_encode($value), true)', $given,
        static fn (array $value): string => json_encode($value));
}

// The natives the native compiler writes itself, which `sharp/bin/native-speed` times. `variants` has no function
// in PHP that does its work, so it has no row here.
final class Few
{
    private int $id = 7;

    private string $name = 'Mia';
}

eval('final class Many { ' . implode(' ', array_map(static fn (int $at): string => "private int \$field$at = $at;", range(0, 19))) . ' }');

enum Id: int
{
    case First = 1;
}

enum Email: string
{
    case First = 'a';
}

foreach (['short' => [Few::class, 'id', Id::class], 'long' => [Many::class, 'field19', Email::class]] as $size => [$class, $property, $type]) {
    $given = ['class' => $class, 'property' => $property, 'type' => $type, 'row' => new $class()];
    run('readProperty', $size, '(new ReflectionProperty($class, $property))->getValue($row)', $given, $same);
    run('fill', $size, '(new ReflectionProperty($class, $property))->setValue($row, 0)', $given, $same,
        '(new ReflectionProperty($class, $property))->getValue($row)');
    run('backingType', $size, '(new ReflectionEnum($type))->getBackingType()->getName()', $given, $same);
}

foreach (['short' => 'D, d M Y H:i:s \\G\\M\\T', 'long' => str_repeat('D, d M Y H:i:s|', 20)] as $size => $format) {
    run('gmdate', $size, 'gmdate($format, 1798113600)', ['format' => $format], $same);
}

foreach (['short' => $short, 'long' => $long] as $size => $data) {
    $path = "/tmp/sharp-runtime-bench-$size-" . PART;
    $given = ['path' => $path, 'data' => $data];
    // A run of only some rows still reads and removes these.
    file_put_contents($path, $data);
    file_put_contents("$path.copy", $data);
    run('file_put_contents', $size, 'file_put_contents($path, $data)', $given, $same);
    run('file_get_contents', $size, 'file_get_contents($path)', $given, $same);
    run('file_exists', $size, 'clearstatcache() ?? file_exists($path)', $given, $flag);
    run('is_readable', $size, 'clearstatcache() ?? is_readable($path)', $given, $flag);
    run('is_writable', $size, 'clearstatcache() ?? is_writable($path)', $given, $flag);
    run('realpath', $size, 'clearstatcache(true) ?? realpath($path)', $given, $same);
    run('copy', $size, 'copy($path, "$path.copy")', $given, $flag);
    run('tempnam', $size, "unlink(tempnam('/tmp', 'sharp'))");
    unlink($path);
    unlink("$path.copy");
}

$record = 'name,"Hello, PHP#",42';
$paths = ['short' => '/srv/app/report.tar.gz', 'long' => '/srv/' . str_repeat('folder/', 100) . 'app/report.tar.gz'];
foreach (['short' => $record, 'long' => implode(',', array_fill(0, 100, $record))] as $size => $line) {
    $given = ['line' => $line, 'path' => $paths[$size]];
    run('str_getcsv', $size, 'str_getcsv($line, ",", "\"", "")', $given, $joined);
    run('pathinfo', $size, 'pathinfo($path, PATHINFO_EXTENSION)', $given, $same);
    run('is_dir', $size, 'is_dir($path)', $given, $flag);
}

$lines = static function (string $text): int {
    $file = tmpfile();
    fwrite($file, $text);
    rewind($file);
    for ($read = 0; ($line = fgets($file)) !== false; $read += strlen($line)) {
    }
    fclose($file);

    return $read;
};
foreach (['short' => 1, 'long' => 100] as $size => $count) {
    $text = str_repeat("Hello, PHP# world!\n", $count);
    run('fgets', $size, '$lines($text)', ['lines' => $lines, 'text' => $text], static fn (): string => $text);
}
run('proc_open', 'short', 'proc_close(proc_open(["true"], [["pipe", "r"], ["pipe", "w"]], $pipes))');

foreach (['short' => $short, 'long' => $long] as $size => $data) {
    run('str_repeat', $size, 'str_repeat($data, 4)', ['data' => $data], $same);
}
foreach (['short' => ['7', 9], 'long' => [$long, strlen($long) + 4096]] as $size => [$data, $length]) {
    run('str_pad', $size, "str_pad(\$data, \$length, '0')", ['data' => $data, 'length' => $length], $same);
}
// What `Sharp.Time.TimeZone` asks of a zone.
foreach (['short' => 'UTC', 'long' => 'America/Argentina/Buenos_Aires'] as $size => $zone) {
    run('timezone_offset_get', $size, '(new DateTimeZone($zone))->getOffset(new DateTimeImmutable("@1798113600"))',
        ['zone' => $zone], $same);
    run('timezone_transitions_get', $size, 'count((new DateTimeZone($zone))->getTransitions()) > 1',
        ['zone' => $zone], $flag);
}
run('timezone_identifiers_list', 'short', 'timezone_identifiers_list()', [], $joined);
foreach (['short' => 1, 'long' => 200] as $size => $count) {
    $text = str_repeat('Héllo, PHP# wörld! 世界 ', $count);
    $given = ['text' => $text, 'spaced' => "  \t$text \n ", 'width' => 24 * $count];
    run('mb_strlen', $size, 'mb_strlen($text, "UTF-8")', $given);
    run('mb_substr', $size, 'mb_substr($text, 7, 8, "UTF-8")', $given);
    run('mb_strpos', $size, "mb_strpos(\$text, '世界', 0, 'UTF-8')", $given);
    run('mb_strrpos', $size, "mb_strrpos(\$text, 'PHP', 0, 'UTF-8')", $given);
    run('mb_str_split', $size, 'mb_str_split($text, 1, "UTF-8")', $given);
    run('mb_strtoupper', $size, 'mb_strtoupper($text, "UTF-8")', $given);
    run('mb_strtolower', $size, 'mb_strtolower($text, "UTF-8")', $given);
    run('mb_convert_case', $size, 'mb_convert_case($text, MB_CASE_TITLE, "UTF-8")', $given);
    run('mb_ucfirst', $size, 'mb_ucfirst($text, "UTF-8")', $given);
    run('mb_lcfirst', $size, 'mb_lcfirst($text, "UTF-8")', $given);
    run('mb_trim', $size, 'mb_trim($spaced)', $given);
    run('mb_ltrim', $size, 'mb_ltrim($spaced)', $given);
    run('mb_rtrim', $size, 'mb_rtrim($spaced)', $given);
    run('mb_str_pad', $size, "mb_str_pad(\$text, \$width, '·', STR_PAD_RIGHT, 'UTF-8')", $given);
    run('mb_ord', $size, "mb_ord('世', 'UTF-8')");
    run('normalizer_normalize', $size, 'normalizer_normalize($text)', $given);
}
foreach (['short' => 0.5, 'long' => 0.123456789] as $size => $value) {
    foreach (['sqrt', 'sin', 'log'] as $name) {
        run($name, $size, "$name(\$value)", ['value' => $value]);
    }
    run('round', $size, 'round($value, 2)', ['value' => $value], static fn (float $answer): string => sprintf('%.6f', $answer));
    run('random_int', $size, 'random_int(1, 1000000)');
    foreach (['acos', 'asin', 'asinh', 'atan', 'atanh', 'cos', 'cosh', 'deg2rad', 'exp', 'expm1', 'log10', 'log1p', 'rad2deg', 'sinh', 'tan', 'tanh'] as $name) {
        run($name, $size, "$name(\$value)", ['value' => $value]);
    }
    run('acosh', $size, 'acosh($value)', ['value' => $value + 1.0]);
    run('fmod', $size, 'fmod(100.5, $value)', ['value' => $value]);
    run('fpow', $size, 'fpow($value, 3.5)', ['value' => $value]);
    run('hypot', $size, 'hypot($value, 3.5)', ['value' => $value]);
    run('pi', $size, 'pi()');
    run('atan2', $size, 'atan2($value, 3.5)', ['value' => $value]);
    run('ceil', $size, 'ceil($value)', ['value' => $value]);
    run('is_nan', $size, 'is_nan($value)', ['value' => $value], $flag);
}
// The same folder by a short and a long name, and a variable of one byte and of 100.
foreach (['short' => ['/tmp', 'a'], 'long' => ['/tmp' . str_repeat('/../tmp', 30), str_repeat('a', 100)]] as $size => [$folder, $value]) {
    run('chdir', $size, 'chdir($folder)', ['folder' => $folder], $flag);
    run('putenv', $size, 'putenv("BENCH_SET=$value")', ['value' => $value], $flag);
}
run('gethostname', 'short', 'gethostname()');
foreach (['short' => 255, 'long' => PHP_INT_MAX] as $size => $value) {
    run('intdiv', $size, 'intdiv($value, 7)', ['value' => $value], $same);
    run('dechex', $size, 'dechex($value)', ['value' => $value], $same);
    run('decbin', $size, 'decbin($value)', ['value' => $value], $same);
    run('decoct', $size, 'decoct($value)', ['value' => $value], $same);
}
foreach (['short' => 'ff', 'long' => '7fffffffffffff'] as $size => $value) {
    run('hexdec', $size, 'hexdec($value)', ['value' => $value], $same);
    run('base_convert', $size, 'base_convert($value, 16, 36)', ['value' => $value], $same);
}

$count = static fn (array $array): string => (string) count($array);
foreach (['short' => 3, 'long' => 1000] as $size => $entries) {
    $array = range(0, $entries - 1);
    $given = ['array' => $array, 'other' => range(0, $entries - 1), 'last' => $entries - 1, 'entries' => $entries];
    run('in_array', $size, 'in_array($last, $array, true)', $given, $flag);
    run('array_search', $size, 'array_search($last, $array, true)', $given, static fn (mixed $key): string => $flag($key !== false));
    foreach ([
        'array_keys' => 'array_keys($array)',
        'array_values' => 'array_values($array)',
        'array_merge' => 'array_merge($array, $other)',
        'array_reverse' => 'array_reverse($array)',
        'array_slice' => 'array_slice($array, 1)',
        'array_flip' => 'array_flip($array)',
        'array_fill_keys' => 'array_fill_keys($array, $last)',
        'array_combine' => 'array_combine($array, $other)',
        'array_diff' => 'array_diff($array, $other)',
        'array_diff_key' => 'array_diff_key($array, $other)',
        'array_unique' => 'array_unique($array)',
        'array_pad' => 'array_pad($array, $entries + 2, $last)',
        'array_replace' => 'array_replace($array, $other)',
        'array_replace_recursive' => 'array_replace_recursive($array, $other)',
        'array_merge_recursive' => 'array_merge_recursive($other)',
        'array_count_values' => 'array_count_values($array)',
        'array_fill' => 'array_fill(0, $entries, $last)',
        'array_chunk' => 'array_chunk($array, 10)',
        'array_map' => 'array_map(static fn ($value) => $value, $array)',
        'array_filter' => 'array_filter($array)',
    ] as $name => $code) {
        run($name, $size, $code, $given, $count);
    }
    run('array_implode', $size, "implode(',', \$array)", $given, $same);
    run('array_is_list', $size, 'array_is_list($array)', $given, $flag);
    run('array_reduce', $size, 'array_reduce($array, static fn ($carried, $value) => $value)', $given, static fn (mixed $value): string => $flag($value));
    run('array_find', $size, 'array_find($array, static fn ($value) => $value === $last)', $given, static fn (mixed $found): string => $flag($found !== null));
    foreach ([
        'array_pop' => 'array_pop($copy)',
        'array_shift' => 'array_shift($copy)',
        'array_unshift' => 'array_unshift($copy, $last)',
        'array_splice' => 'array_splice($copy, 1, 1, $other)',
    ] as $name => $change) {
        run($name, $size, "\$copy = \$array; $change", $given, $same, 'count($copy)');
    }
    $unsorted = array_map(static fn (int $n): int => ($n * 7919) % 10_007, $array);
    $given = ['unsorted' => $unsorted];
    run('ksort', $size, '$copy = $unsorted; ksort($copy)', $given);
    $both = static fn ($one, $two) => $one <=> $two;
    foreach (['array_udiff', 'array_udiff_assoc', 'array_diff_uassoc', 'array_diff_ukey', 'array_uintersect', 'array_uintersect_assoc', 'array_intersect_uassoc', 'array_intersect_ukey'] as $name) {
        run($name, $size, "$name(\$unsorted, \$unsorted, \$both)", $given + ['both' => $both]);
    }
    foreach (['array_udiff_uassoc', 'array_uintersect_uassoc'] as $name) {
        run($name, $size, "$name(\$unsorted, \$unsorted, \$both, \$both)", $given + ['both' => $both]);
    }
    $named = [];
    foreach ($array as $n) {
        $named["Key$n"] = $n;
    }
    run('array_change_key_case', $size, 'array_change_key_case($named)', ['named' => $named]);
    run('array_rand', $size, 'array_rand($array, 2)', ['array' => $array]);
    run('usort', $size, '$copy = $unsorted; usort($copy, static fn ($one, $two) => $one <=> $two)', $given);
    run('sort_ints', $size, '$copy = $unsorted; sort($copy)', $given);
    run('sort_strings', $size, '$copy = $strings; sort($copy)', ['strings' => array_map(static fn (int $n): string => "key$n", $unsorted)]);
}

foreach (['int', 'string'] as $size) {
    $keys = array_map(static fn (int $n): int|string => $size === 'int' ? $n * 7 : "key$n", range(0, 999));
    $build = static function (array $keys): array {
        $array = [];
        foreach ($keys as $n => $key) {
            $array[$key] = $n;
        }

        return $array;
    };
    $read = static function (array $array, array $keys): int {
        $ints = 0;
        foreach ($keys as $key) {
            $ints += is_int($array[$key]) ? 1 : 0;
        }

        return $ints;
    };
    $isset = static function (array $array, array $keys): int {
        $set = 0;
        foreach ($keys as $key) {
            $set += isset($array[$key]) ? 1 : 0;
        }

        return $set;
    };
    $walk = static function (array $array): void {
        foreach ($array as $key => $value) {
        }
    };
    $given = ['keys' => $keys, 'array' => $build($keys), 'build' => $build, 'read' => $read, 'isset' => $isset, 'walk' => $walk];
    run('table_build', $size, '$build($keys)', $given);
    run('table_read', $size, '$read($array, $keys)', $given);
    run('table_isset', $size, '$isset($array, $keys)', $given);
    run('table_foreach', $size, '$walk($array)', $given);
}

foreach (['short' => $short, 'long' => $long] as $size => $data) {
    $given = ['data' => $data];
    run('ltrim', $size, 'ltrim($data)', $given, $same);
    run('str_repeat', $size, 'str_repeat($data, 4)', $given, $same);
    run('strcasecmp', $size, 'strcasecmp($data, $data)', $given, $same);
    run('strncmp', $size, 'strncmp($data, $data, 1 << 20)', $given, $same);
    run('strspn', $size, "strspn(\$data, 'Hello, PHP# wrd!')", $given, $same);
    run('strcspn', $size, 'strcspn($data, "\n\r")', $given, $same);
    run('stripos', $size, "stripos(\$data, 'WORLD')", $given, $same);
    run('strstr', $size, "strstr(\$data, 'world')", $given, $same);
    run('strtoupper', $size, 'strtoupper($data)', $given, $same);
    run('substr_count', $size, "substr_count(\$data, 'lo')", $given, $same);
    run('substr_replace', $size, "substr_replace(\$data, 'J', 0, 1)", $given, $same);
    run('ucfirst', $size, 'ucfirst($data)', $given, $same);
    run('ucwords', $size, 'ucwords($data)', $given, $same);
    run('preg_quote', $size, 'preg_quote($data)', $given, $same);
    run('str_split', $size, 'str_split($data, 3)', $given);
    foreach (['addslashes', 'stripslashes', 'quotemeta', 'str_rot13', 'nl2br', 'soundex'] as $name) {
        run($name, $size, "$name(\$data)", $given, $same);
    }
    foreach (['strnatcmp', 'strnatcasecmp'] as $name) {
        run($name, $size, "$name(\$data, \$data)", $given, $same);
    }
    run('quoted_printable_encode', $size, 'quoted_printable_encode($data)', $given, $same);
    run('quoted_printable_decode', $size, 'quoted_printable_decode($data)', $given, $same);
    $settings = str_repeat("[section]\nname = \"$data\"\nflags[] = on\n", $size === 'short' ? 1 : 20);
    run('parse_ini_string', $size, 'parse_ini_string($settings, true)', ['settings' => $settings]);
    $file = sys_get_temp_dir() . "/natives-$size-" . PART . '.ini';
    file_put_contents($file, $settings);
    run('parse_ini_file', $size, 'parse_ini_file($file, true)', ['file' => $file]);
    run('pathinfo', $size, 'pathinfo($data)', $given);
    run('readfile', $size, 'ob_start() && readfile($file) !== false && ob_end_clean()', ['file' => $file]);
    run('glob', $size, 'glob($file)', ['file' => $file]);
    run('metaphone', $size, 'metaphone($data)', $given, $same);
    run('strtok', $size, 'strtok($data, " ")', $given, $same);
    run('str_ireplace', $size, 'str_ireplace("PHP", "Rust", $data)', $given, $same);
    run('escapeshellcmd', $size, 'escapeshellcmd($data)', $given, $same);
    run('filegroup', $size, 'clearstatcache() ?? filegroup($file)', ['file' => $file]);
    run('stat', $size, 'clearstatcache() ?? stat($file)', ['file' => $file]);
    run('lstat', $size, 'clearstatcache() ?? lstat($file)', ['file' => $file]);
    run('linkinfo', $size, 'linkinfo($file)', ['file' => $file]);
    run('disk_total_space', $size, 'disk_total_space("/tmp")');
    run('disk_free_space', $size, 'disk_free_space("/tmp")');
    run('diskfreespace', $size, 'diskfreespace("/tmp")');
    $hash = password_hash('secret', PASSWORD_BCRYPT, ['cost' => 4]);
    run('crypt', $size, 'crypt($data, "rl")', $given, $same);
    run('password_hash_bcrypt', $size, 'password_hash($data, PASSWORD_BCRYPT, ["cost" => 4])', $given);
    run('password_verify_bcrypt', $size, 'password_verify("secret", $hash)', ['hash' => $hash]);
    run('password_get_info', $size, 'password_get_info($hash)', ['hash' => $hash]);
    run('password_needs_rehash', $size, 'password_needs_rehash($hash, PASSWORD_BCRYPT)', ['hash' => $hash]);
    run('substr_compare', $size, "substr_compare(\$data, 'Hello', 0, 5)", $given, $same);
    run('hex2bin', $size, 'hex2bin($hex)', ['hex' => bin2hex($given['data'])]);
    run('stristr', $size, "stristr(\$data, 'WORLD')", $given, $same);
}
foreach (['short' => '/etc/hosts', 'long' => '/tmp/' . str_repeat('a', 200)] as $size => $path) {
    run('basename', $size, 'basename($path)', ['path' => $path], $same);
    run('dirname', $size, 'dirname($path)', ['path' => $path], $same);
}
foreach (['short' => ['8.5.1', '8.4.0'], 'long' => ['10.20.30.40-alpha1', '10.20.30.40-beta2']] as $size => [$one, $two]) {
    run('version_compare', $size, 'version_compare($one, $two)', ['one' => $one, 'two' => $two], $same);
}
foreach (['short' => 8, 'long' => 1000] as $size => $entries) {
    $given = [
        'numbers' => range(0, $entries - 1),
        'words' => array_map(static fn (int $at): string => "it's $at", range(0, $entries - 1)),
        'text' => str_repeat('abcdefgh', $entries),
    ];
    run('array_sum', $size, 'array_sum($numbers)', $given);
    run('array_product', $size, 'array_product($numbers)', $given);
    run('md5', $size, 'md5($text)', $given);
    run('serialize', $size, 'serialize($words)', $given);
    run('var_export', $size, 'var_export($words, true)', $given);
}

foreach (['short' => 1, 'long' => 200] as $size => $repeats) {
    $text = str_repeat('Héllo, PHP# wörld! 世界 ', $repeats);
    $given = ['text' => $text, 'spaced' => "  \t$text \n ", 'width' => 24 * $repeats];
    foreach ([
        'mb_strlen' => 'mb_strlen($text)',
        'mb_substr' => 'mb_substr($text, 7, 8)',
        'mb_strpos' => "mb_strpos(\$text, '世界')",
        'mb_stripos' => "mb_stripos(\$text, 'WÖRLD')",
        'mb_strrpos' => "mb_strrpos(\$text, 'PHP')",
        'mb_strstr' => "mb_strstr(\$text, '世')",
        'mb_substr_count' => "mb_substr_count(\$text, 'l')",
        'mb_str_split' => 'mb_str_split($text)',
        'mb_strtoupper' => 'mb_strtoupper($text)',
        'mb_strtolower' => 'mb_strtolower($text)',
        'mb_trim' => 'mb_trim($spaced)',
        'mb_str_pad' => "mb_str_pad(\$text, \$width, '·')",
        'mb_check_encoding' => 'mb_check_encoding($text)',
        'mb_scrub' => 'mb_scrub($text)',
        'mb_ord' => "mb_ord('世')",
        'mb_chr' => 'mb_chr(0x4E16)',
        'mb_convert_encoding' => "mb_convert_encoding(\$text, 'UTF-16LE', 'UTF-8')",
        'mb_detect_encoding' => 'mb_detect_encoding($text)',
        'mb_convert_case' => 'mb_convert_case($text, MB_CASE_TITLE)',
        'mb_ucfirst' => 'mb_ucfirst($text)',
        'mb_strwidth' => 'mb_strwidth($text)',
        'mb_strimwidth' => "mb_strimwidth(\$text, 0, \$width >> 1, '...')",
        'mb_strcut' => 'mb_strcut($text, 2, 16)',
        'iconv_strlen' => 'iconv_strlen($text)',
        'iconv_substr' => 'iconv_substr($text, 7, 8)',
    ] as $name => $code) {
        run($name, $size, $code, $given);
    }
}

foreach (['short' => 1, 'long' => 200] as $size => $repeats) {
    $text = str_repeat('Héllo, PHP# wörld! 世界 ', $repeats);
    $query = str_repeat('name=Caf%C3%A9+menu&tags[]=a&tags[]=b&page=2&', min($repeats, 50));
    run('iconv', $size, "iconv('UTF-8', 'UTF-16LE', \$text)", ['text' => $text], $same);
    run('parse_str', $size, 'parse_str($query, $parsed)', ['query' => $query]);
}

foreach (['short' => 8, 'long' => 1000] as $size => $count) {
    run('ctype_digit', $size, 'ctype_digit($digits)', ['digits' => str_repeat('7', $count)]);
}

date_default_timezone_set('UTC');
run('date', 'short', "date('Y-m-d H:i:s', 1798113600)");
run('date_default_timezone_get', 'short', 'date_default_timezone_get()');
run('mb_internal_encoding', 'short', 'mb_internal_encoding()');
run('preg_last_error', 'short', 'preg_last_error()');
run('preg_last_error_msg', 'short', 'preg_last_error_msg()');
run('extension_loaded', 'short', "extension_loaded('ctype')");
run('getrusage', 'short', 'getrusage()');

interface BenchShape {}
class BenchBase {}
class BenchChild extends BenchBase implements BenchShape {}

run('filter_var', 'short', <<<'PHP'
    filter_var('user@example.com', 274)
    PHP);
run('microtime', 'short', <<<'PHP'
    microtime(true)
    PHP);
run('is_a', 'short', <<<'PHP'
    is_a('BenchChild', 'BenchBase', true)
    PHP);
run('is_subclass_of', 'short', <<<'PHP'
    is_subclass_of('BenchChild', 'BenchBase')
    PHP);
run('interface_exists', 'short', <<<'PHP'
    interface_exists('BenchShape')
    PHP);
run('class_implements', 'short', <<<'PHP'
    class_implements('BenchChild')
    PHP);
run('is_iterable', 'short', <<<'PHP'
    is_iterable([1])
    PHP);
run('ob_get_level', 'short', <<<'PHP'
    ob_get_level()
    PHP);
run('ctype_alpha', 'short', <<<'PHP'
    ctype_alpha('Sharp')
    PHP);
run('ctype_upper', 'short', <<<'PHP'
    ctype_upper('SHARP')
    PHP);
run('ctype_xdigit', 'short', <<<'PHP'
    ctype_xdigit('c0ffee')
    PHP);
run('ctype_space', 'short', <<<'PHP'
    ctype_space(" \t\n")
    PHP);
run('lcfirst', 'short', <<<'PHP'
    lcfirst('Hello')
    PHP);
run('stripcslashes', 'short', <<<'PHP'
    stripcslashes('a\\tb\\n')
    PHP);
run('ip2long', 'short', <<<'PHP'
    ip2long('192.168.10.1')
    PHP);
run('inet_ntop', 'short', <<<'PHP'
    inet_ntop("\xc0\xa8\x0a\x01")
    PHP);
run('count_chars', 'short', <<<'PHP'
    count_chars('Hello, PHP# world!', 3)
    PHP);
run('strtotime', 'short', <<<'PHP'
    strtotime('2027-01-01 00:00:00')
    PHP);
run('posix_geteuid', 'short', <<<'PHP'
    posix_geteuid()
    PHP);
run('array_first', 'short', <<<'PHP'
    array_first([1])
    PHP);
run('sscanf', 'short', <<<'PHP'
    sscanf('age: 42 name: ada', 'age: %d name: %s')
    PHP, [], static fn(array $read) => implode(',', $read));
run('sscanf', 'long', 'sscanf($text, $format)', ['text' => str_repeat('123 abc ', 20), 'format' => str_repeat('%d %s ', 20)], static fn(array $read) => implode(',', $read));
