<?php

declare(strict_types=1);

/*
 * Judges each of PHP's functions that sharp-runtime replaces against its two speed lines: less CPU time than PHP's
 * function, and at most 1.2 times the CPU time of the same work in Rust. `php natives-lines.php <ours> <theirs>` takes
 * the two bench binaries of sharp/runtime/benches. Each round runs ours, theirs and benchmarks/natives.php in turn.
 * Each side's rows are split over one process a core, up to eight, which run side by side, so a round stays short as
 * rows are added.
 *
 * A row whose least time is under two thirds of its line after 4 rounds passes, and every other row runs until it has
 * 20 rounds. It misses a line only when its times are proven slower than the line's in the Mann-Whitney U test at
 * p < 0.001, as Go's benchstat compares two sets of times, and is level with the line when they are proven neither
 * slower nor faster. It exits 1 on a missed line, a named function's row a side did not time, or an answer that isn't
 * PHP's. SPEED_PART splits a run too long for one job.
 */

const ROUNDS = 4;
const MOST_ROUNDS = 20;
const CLEAR = 2 / 3;
const LINE = 1.2;
// The standard normal's two-sided critical value at p = 0.001.
const PROVEN = 3.2905267;

// Functions whose Rust line another task keeps, since it needs the native compiler. A null size is both sizes.
const MOVED = [
    'pack' => [null, 'th_ue5fw4j7ocna'],
    'unpack' => [null, 'th_ue5fw4j7ocna'],
    'mb_ord' => [null, 'th_hm2rzbqkdzlc'],
    'strlen' => [null, 'th_hm2rzbqkdzlc'],
    'substr' => [null, 'th_hm2rzbqkdzlc'],
    'abs' => [null, 'th_hm2rzbqkdzlc'],
    'strpbrk' => [null, 'th_hm2rzbqkdzlc'],
    'rtrim' => [null, 'th_hm2rzbqkdzlc'],
    'inet_pton' => ['short', 'th_hm2rzbqkdzlc'],
];

// The functions that must have a row on every side and both sizes, so none drops out of the judging unseen. Any other
// row a side did not time is printed and counted, and fails nothing.
const NAMED = [
    'abs', 'addcslashes', 'base64_decode', 'base64_encode', 'bccomp', 'bin2hex', 'chr', 'crc32', 'explode',
    'filter_bool', 'filter_domain', 'filter_email', 'filter_ip', 'filter_url', 'floor', 'getcwd', 'hash', 'hash_equals',
    'hrtime', 'implode', 'inet_pton', 'intval', 'is_file', 'is_finite', 'is_numeric', 'max', 'min', 'ord', 'pack',
    'parse_url', 'preg_match', 'preg_replace', 'preg_split', 'random_bytes', 'rawurldecode', 'rawurlencode', 'rtrim',
    'sprintf', 'str_contains', 'str_ends_with', 'str_replace', 'str_starts_with', 'strlen', 'strpbrk', 'strpos',
    'strrpos', 'strtolower', 'strtr', 'strval', 'substr', 'time', 'trim', 'unpack',
];

/** Whether this run judges the function, which is every function unless SPEED_PART, as `2/3`, splits the run. */
function judged(string $name): bool
{
    [$part, $parts] = array_map(intval(...), explode('/', getenv('SPEED_PART') ?: '1/1'));

    return crc32($name) % $parts === $part - 1;
}

/** 1 when `$ours` is proven slower than `$line`, -1 when it is proven faster, and 0 when neither is. */
function compared(array $ours, array $line): int
{
    $times = [...array_map(static fn (float $time): array => [$time, true], $ours),
        ...array_map(static fn (float $time): array => [$time, false], $line)];
    usort($times, static fn (array $one, array $two): int => $one[0] <=> $two[0]);
    [$first, $second, $all] = [count($ours), count($line), count($times)];
    $ranks = 0;
    $ties = 0;
    for ($at = 0; $at < $all; $at = $end) {
        for ($end = $at + 1; $end < $all && $times[$end][0] === $times[$at][0]; $end++) {
        }
        $ties += ($end - $at) ** 3 - ($end - $at);
        for ($tied = $at; $tied < $end; $tied++) {
            $ranks += $times[$tied][1] ? ($at + $end + 1) / 2 : 0;
        }
    }
    $from = $ranks - $first * ($first + 1) / 2 - $first * $second / 2;
    $variance = $first * $second / 12 * ($all + 1 - $ties / ($all * ($all - 1)));

    return $variance > 0 && (abs($from) - 0.5) / sqrt($variance) > PROVEN ? $from <=> 0 : 0;
}

function median(array $times): float
{
    sort($times);
    $half = intdiv(count($times), 2);

    return count($times) % 2 === 1 ? $times[$half] : ($times[$half - 1] + $times[$half]) / 2;
}

/** The lines `$row` is judged by, each the times `$times` holds for it, and nothing for a row a side did not time. */
function lines(array $times, string $row): array
{
    [$name, $size] = explode("\t", $row);
    if (!isset($times['ours'][$row], $times['php'][$row], $times['theirs'][$row])) {
        return [];
    }
    [$moved] = MOVED[$name] ?? ['none'];
    $lines = ['PHP' => $times['php'][$row]];
    if ($moved !== null && $moved !== $size) {
        $lines['Rust'] = array_map(static fn (float $time): float => LINE * $time, $times['theirs'][$row]);
    }

    return $lines;
}

function clear(array $ours, array $line): bool
{
    return min($ours) < CLEAR * min($line);
}

if ($argc !== 3) {
    fwrite(STDERR, "usage: php benchmark/natives-lines.php <ours> <theirs>\n");
    exit(2);
}

preg_match('/^Model name:\s*(.+)$/m', (string) shell_exec('lscpu'), $model);
printf("processor: %s %s\n", php_uname('m'), $model[1] ?? 'of no name');

$commands = [
    'ours' => [$argv[1]],
    'theirs' => [$argv[2]],
    'php' => [PHP_BINARY, '-d', 'opcache.enable_cli=1', '-d', 'opcache.jit=tracing', '-d', 'opcache.jit_buffer_size=64M',
        __DIR__ . '/natives.php'],
];
$parts = max(1, min(8, (int) shell_exec('nproc')));
$times = ['ours' => [], 'theirs' => [], 'php' => []];
$answers = [];
$read = [];

for ($round = 0; $round < MOST_ROUNDS; $round++) {
    if ($round === 1 && getenv('SPEED_PART') !== false) {
        // The first round times everything, which names every side's rows, and the rest time this run's part.
        $part = [];
        foreach (array_keys($times['ours'] + $times['php'] + $times['theirs']) as $row) {
            if (judged(explode("\t", $row)[0])) {
                $part[] = strtr($row, "\t", '/');
            } else {
                unset($times['ours'][$row], $times['php'][$row], $times['theirs'][$row], $answers[$row]);
            }
        }
        putenv('SPEED_ROWS=' . implode(' ', $part));
    }
    if ($round === ROUNDS) {
        $unsettled = [];
        foreach (array_keys($times['ours']) as $row) {
            foreach (lines($times, $row) as $line) {
                if (!clear($times['ours'][$row], $line)) {
                    $unsettled[] = strtr($row, "\t", '/');
                    break;
                }
            }
        }
        if ($unsettled === []) {
            break;
        }
        // The sides time only the rows named here.
        putenv('SPEED_ROWS=' . implode(' ', $unsettled));
    }
    foreach ($commands as $side => $command) {
        $running = [];
        for ($part = 0; $part < $parts; $part++) {
            $process = proc_open($command, [1 => ['pipe', 'w']], $pipes, null, ['SHARP_PART' => "$part/$parts"] + getenv());
            $running[] = [$process, $pipes[1]];
        }
        $output = '';
        foreach ($running as [$process, $pipe]) {
            $output .= stream_get_contents($pipe);
            if (proc_close($process) !== 0) {
                fwrite(STDERR, implode(' ', $command) . " failed.\n");
                exit(1);
            }
        }
        foreach (explode("\n", trim($output)) as $printed) {
            [$name, $size, $time, $answer] = explode("\t", $printed);
            // A twin named with a `~` suffix, such as the `regex` crate's, judges nothing. A `~read` one, which reads where
            // its row's twin copies, has its time printed beside its row.
            if (str_contains($name, '~')) {
                if (str_ends_with($name, '~read')) {
                    $of = substr($name, 0, -strlen('~read')) . "\t$size";
                    $read[$of] = min($read[$of] ?? INF, (float) $time);
                }
                continue;
            }
            $row = "$name\t$size";
            $times[$side][$row][] = (float) $time;
            if ($side !== 'theirs' && $answer !== '-') {
                $answers[$row][$side] = $answer;
            }
        }
    }
}

$misses = [];
$untimed = [];
foreach (NAMED as $name) {
    foreach (['short', 'long'] as $size) {
        $row = "$name\t$size";
        if (judged($name) && !isset($times['ours'][$row], $times['php'][$row], $times['theirs'][$row])) {
            $misses[] = "$name $size: a side timed no such row";
        }
    }
}
printf("%-16s %-6s %10s %10s %10s %7s %7s %7s\n", 'name', 'size', 'ours', 'PHP', 'Rust', '/PHP', '/Rust', 'rounds');
foreach ($times['php'] + $times['ours'] as $row => $unused) {
    [$name, $size] = explode("\t", $row);
    if (!isset($times['ours'][$row], $times['php'][$row], $times['theirs'][$row])) {
        if (!in_array($name, NAMED, true)) {
            $untimed[] = "$name $size";
        }
        continue;
    }
    $ours = $times['ours'][$row];
    [$mine, $php, $rust] = [median($ours), median($times['php'][$row]), median($times['theirs'][$row])];
    $lines = lines($times, $row);
    printf("%-16s %-6s %10.1f %10.1f %10.1f %7.2f %7.2f %7d%s\n", $name, $size, $mine, $php, $rust, $mine / $php,
        $mine / $rust, count($ours), isset($lines['Rust']) ? '' : '  Rust line in ' . MOVED[$name][1]);
    if (isset($read[$row])) {
        printf("%-23s Rust reads each entry where it lies in %.1f ns\n", '', $read[$row]);
    }
    foreach ($lines as $language => $line) {
        $verdict = clear($ours, $line) ? -1 : compared($ours, $line);
        $against = sprintf('%.1f ns against %.1f in %s', $mine, $language === 'PHP' ? $php : $rust, $language);
        if ($verdict > 0) {
            $misses[] = "$name $size: $against";
        } elseif ($verdict === 0) {
            printf("%-23s level with the %s line: %s\n", '', $language, $against);
        }
    }
    if (($answers[$row]['ours'] ?? null) !== ($answers[$row]['php'] ?? null)) {
        $misses[] = "$name $size: the answer is not PHP's";
    }
}
foreach ($untimed as $row) {
    echo "$row: a side timed no such row, which fails nothing yet\n";
}
printf("%d rows a side timed no such row.\n", count($untimed));
foreach ($misses as $miss) {
    echo "$miss\n";
}
printf("%d rows, %d missed lines.\n", count($times['ours']), count($misses));
exit($misses === [] ? 0 : 1);
