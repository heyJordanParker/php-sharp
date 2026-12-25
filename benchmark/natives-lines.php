<?php

declare(strict_types=1);

/*
 * Judges each of PHP's functions that sharp-runtime replaces against its two speed lines: less CPU time than PHP's
 * function, and at most 1.2 times the CPU time of the same work in Rust. `php natives-lines.php <ours> <theirs>` takes
 * the two bench binaries of sharp/runtime/benches. Each round runs ours, theirs and benchmarks/natives.php in turn,
 * and each time is the least of every round's. Each side's rows are split over one process a core, up to eight, which
 * run side by side, so a round stays short as rows are added. It exits 1 on a missed line, a row no side timed, or an answer that
 * isn't PHP's.
 */

const ROUNDS = 4;
const LINE = 1.2;

// Functions whose Rust line another task keeps, since it needs the native compiler. A null size is both sizes.
const MOVED = [
    'pack' => [null, 'th_ue5fw4j7ocna'],
    'unpack' => [null, 'th_ue5fw4j7ocna'],
    'strlen' => [null, 'th_hm2rzbqkdzlc'],
    'substr' => [null, 'th_hm2rzbqkdzlc'],
    'abs' => [null, 'th_hm2rzbqkdzlc'],
    'strpbrk' => [null, 'th_hm2rzbqkdzlc'],
    'rtrim' => [null, 'th_hm2rzbqkdzlc'],
    'inet_pton' => ['short', 'th_hm2rzbqkdzlc'],
];

// Rows measured too close to PHP's time to be proven faster, so their PHP line is reported and fails nothing. A null
// size is both sizes. getcwd, random_bytes, is_file and time are each one system call, which PHP makes too.
const LEVEL = ['getcwd' => null, 'random_bytes' => null, 'is_file' => 'long', 'time' => 'long'];

if ($argc !== 3) {
    fwrite(STDERR, "usage: php benchmark/natives-lines.php <ours> <theirs>\n");
    exit(2);
}

$commands = [
    'ours' => [$argv[1]],
    'theirs' => [$argv[2]],
    'php' => [PHP_BINARY, '-d', 'opcache.enable_cli=1', '-d', 'opcache.jit=tracing', '-d', 'opcache.jit_buffer_size=64M',
        __DIR__ . '/natives.php'],
];
$parts = max(1, min(8, (int) shell_exec('nproc')));
$least = ['ours' => [], 'theirs' => [], 'php' => []];
$answers = [];
$read = [];

for ($round = 0; $round < ROUNDS; $round++) {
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
        foreach (explode("\n", trim($output)) as $line) {
            [$name, $size, $time, $answer] = explode("\t", $line);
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
            $least[$side][$row] = min($least[$side][$row] ?? INF, (float) $time);
            if ($side !== 'theirs' && $answer !== '-') {
                $answers[$row][$side] = $answer;
            }
        }
    }
}

$misses = [];
printf("%-16s %-6s %10s %10s %10s %7s %7s\n", 'name', 'size', 'ours', 'PHP', 'Rust', '/PHP', '/Rust');
foreach ($least['php'] + $least['ours'] as $row => $unused) {
    [$name, $size] = explode("\t", $row);
    $ours = $least['ours'][$row] ?? null;
    $php = $least['php'][$row] ?? null;
    $rust = $least['theirs'][$row] ?? null;
    if ($ours === null || $php === null || $rust === null) {
        $misses[] = "$name $size: a side timed no such row";
        continue;
    }
    [$moved, $task] = MOVED[$name] ?? ['none', ''];
    $judged = $moved !== null && $moved !== $size;
    printf("%-16s %-6s %10.1f %10.1f %10.1f %7.2f %7.2f%s\n", $name, $size, $ours, $php, $rust, $ours / $php,
        $ours / $rust, $judged ? '' : "  Rust line in $task");
    if (isset($read[$row])) {
        printf("%-23s Rust reads each entry where it lies in %.1f ns\n", '', $read[$row]);
    }
    if (array_key_exists($name, LEVEL) && (LEVEL[$name] ?? $size) === $size) {
        printf("%-23s not proven faster than PHP: %.1f ns against %.1f\n", '', $ours, $php);
    } elseif ($ours >= $php) {
        $misses[] = sprintf('%s %s: %.1f ns against %.1f in PHP', $name, $size, $ours, $php);
    }
    if ($judged && $ours > LINE * $rust) {
        $misses[] = sprintf('%s %s: %.1f ns against %.1f in Rust', $name, $size, $ours, $rust);
    }
    if (($answers[$row]['ours'] ?? null) !== ($answers[$row]['php'] ?? null)) {
        $misses[] = "$name $size: the answer is not PHP's";
    }
}
foreach ($misses as $miss) {
    echo "$miss\n";
}
printf("%d rows, %d missed lines.\n", count($least['ours']), count($misses));
exit($misses === [] ? 0 : 1);
