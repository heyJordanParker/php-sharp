<?php

declare(strict_types=1);

/*
 * Judges each of PHP's functions that sharp-runtime replaces against its two speed lines: less CPU time than PHP's
 * function, and at most 1.2 times the CPU time of the same work in Rust. `php natives-lines.php <ours> <theirs>` takes
 * the two bench binaries of sharp/runtime/benches. Each round runs ours, theirs and benchmarks/natives.php in turn.
 * Each side's rows are split over one process a core, up to eight, which run side by side.
 *
 * A row whose least time is under two thirds of its line after 4 rounds passes, and every other row runs until it has
 * 20 rounds. It misses a line only when its times are proven slower than the line's in the Mann-Whitney U test at
 * p < 0.001, as Go's benchstat compares two sets of times, and is level with the line when they are proven neither
 * slower nor faster. It exits 1 on a missed line, a row no side timed, or an answer that isn't PHP's.
 */

const ROUNDS = 4;
const MOST_ROUNDS = 20;
const CLEAR = 2 / 3;
const LINE = 1.2;
// The standard normal's two-sided critical value at p = 0.001.
const PROVEN = 3.2905267;

// The natives the native compiler writes itself. They are timed on a compiled program, by `--compiled`, and the others
// on the runtime's functions.
const COMPILED = ['readProperty', 'fill', 'backingType', 'variants'];
// The sizes PHP has no function for, so only the Rust line judges them: `variants` lists the classes of a family.
const NO_PHP = ['variants'];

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

/** Whether each side that has the row's function timed it. */
function timed(array $times, string $row): bool
{
    [$name] = explode("\t", $row);

    return isset($times['ours'][$row], $times['theirs'][$row])
        && (in_array($name, NO_PHP, true) || isset($times['php'][$row]));
}

/** The lines `$row` is judged by, each the times `$times` holds for it, and nothing for a row a side did not time. */
function lines(array $times, string $row): array
{
    [$name, $size] = explode("\t", $row);
    if (!timed($times, $row)) {
        return [];
    }
    [$moved] = MOVED[$name] ?? ['none'];
    $lines = in_array($name, NO_PHP, true) ? [] : ['PHP' => $times['php'][$row]];
    if ($moved !== null && $moved !== $size) {
        $lines['Rust'] = array_map(static fn (float $time): float => LINE * $time, $times['theirs'][$row]);
    }

    return $lines;
}

function clear(array $ours, array $line): bool
{
    return min($ours) < CLEAR * min($line);
}

$compiled = ($argv[1] ?? '') === '--compiled';
if ($compiled) {
    array_splice($argv, 1, 1);
    $argc--;
    // No side times a row the program doesn't hold.
    putenv('SPEED_ROWS=' . implode(' ', array_merge(...array_map(
        static fn (string $name): array => ["$name/short", "$name/long"],
        COMPILED,
    ))));
}
if ($argc !== 3) {
    fwrite(STDERR, "usage: php benchmark/natives-lines.php [--compiled] <ours> <theirs>\n");
    exit(2);
}

preg_match('/^Model name:\s*(.+)$/m', (string) shell_exec('lscpu'), $model);
printf("processor: %s %s\n", php_uname('m'), $model[1] ?? 'of no name');

$commands = [
    'ours' => $compiled ? [PHP_BINARY, __DIR__ . '/natives-compiled.php', $argv[1]] : [$argv[1]],
    'theirs' => [$argv[2]],
    'php' => [PHP_BINARY, '-d', 'opcache.enable_cli=1', '-d', 'opcache.jit=tracing', '-d', 'opcache.jit_buffer_size=64M',
        __DIR__ . '/natives.php'],
];
$parts = max(1, min(8, (int) shell_exec('nproc')));
$times = ['ours' => [], 'theirs' => [], 'php' => []];
$parts = max(1, min(8, (int) shell_exec('nproc')));
$answers = [];
$read = [];

for ($round = 0; $round < MOST_ROUNDS; $round++) {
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
            // A part with no row prints nothing.
            if ($printed === '') {
                continue;
            }
            [$name, $size, $time, $answer] = explode("\t", $printed);
            if (in_array(explode('~', $name)[0], COMPILED, true) !== $compiled) {
                continue;
            }
            // A twin named with a `~` suffix, such as the `regex` crate's, is printed for information and judges nothing.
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
printf("%-16s %-6s %10s %10s %10s %7s %7s %7s\n", 'name', 'size', 'ours', 'PHP', 'Rust', '/PHP', '/Rust', 'rounds');
foreach ($times['php'] + $times['ours'] as $row => $unused) {
    [$name, $size] = explode("\t", $row);
    if (!timed($times, $row)) {
        $misses[] = "$name $size: a side timed no such row";
        continue;
    }
    $ours = $times['ours'][$row];
    $php = isset($times['php'][$row]) ? median($times['php'][$row]) : NAN;
    [$mine, $rust] = [median($ours), median($times['theirs'][$row])];
    $lines = lines($times, $row);
    printf("%-16s %-6s %10.1f %10.1f %10.1f %7.2f %7.2f %7d%s\n", $name, $size, $mine, $php, $rust, $mine / $php,
        $mine / $rust, count($ours), isset($lines['Rust']) ? '' : '  Rust line in ' . MOVED[$name][1]);
    foreach ($lines as $language => $line) {
        $verdict = clear($ours, $line) ? -1 : compared($ours, $line);
        $against = sprintf('%.1f ns against %.1f in %s', $mine, $language === 'PHP' ? $php : $rust, $language);
        if ($verdict > 0) {
            $misses[] = "$name $size: $against";
        } elseif ($verdict === 0) {
            printf("%-23s level with the %s line: %s\n", '', $language, $against);
        }
    }
    if (!in_array($name, NO_PHP, true) && ($answers[$row]['ours'] ?? null) !== ($answers[$row]['php'] ?? null)) {
        $misses[] = "$name $size: the answer is not PHP's";
    }
}
foreach ($misses as $miss) {
    echo "$miss\n";
}
printf("%d rows, %d missed lines.\n", count($times['ours']), count($misses));
exit($misses === [] ? 0 : 1);
