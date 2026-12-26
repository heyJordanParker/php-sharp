<?php

declare(strict_types=1);

/*
 * Times each native the native compiler writes itself, on the program `sharp/bin/native-speed` compiles from
 * benchmark/compiled, and prints the rows benchmark/natives.php prints. `BENCH_ROW` names the row the program runs and
 * `BENCH_CALLS` how often. The time is the CPU time of the whole program less that of the program run for no calls.
 */

const ROWS = ['readProperty', 'fill', 'backingType', 'variants'];

/** Runs the program, and gives what it prints and the CPU nanoseconds it used. */
function program(string $path, string $row, int $calls): array
{
    $used = static function (): int {
        $time = getrusage(1);

        return ($time['ru_utime.tv_sec'] + $time['ru_stime.tv_sec']) * 1_000_000_000
            + ($time['ru_utime.tv_usec'] + $time['ru_stime.tv_usec']) * 1_000;
    };
    $start = $used();
    $process = proc_open([$path], [1 => ['pipe', 'w']], $pipes, null, ['BENCH_ROW' => $row, 'BENCH_CALLS' => (string) $calls]);
    $printed = stream_get_contents($pipes[1]);
    if (proc_close($process) !== 0) {
        fwrite(STDERR, "$path failed on $row.\n");
        exit(1);
    }

    return [rtrim($printed, "\n"), $used() - $start];
}

[$part, $parts] = array_map(intval(...), explode('/', getenv('SHARP_PART') ?: '0/1'));
$wanted = getenv('SPEED_ROWS');
foreach (ROWS as $name) {
    foreach (['short', 'long'] as $size) {
        $row = "$name/$size";
        if (crc32($name) % $parts !== $part || ($wanted !== false && !in_array($row, explode(' ', $wanted), true))) {
            continue;
        }
        $started = INF;
        for ($round = 0; $round < 5; $round++) {
            $started = min($started, program($argv[1], $row, 0)[1]);
        }
        $calls = 1;
        while (program($argv[1], $row, $calls)[1] - $started < 20_000_000) {
            $calls *= 2;
        }
        $best = INF;
        for ($round = 0; $round < 5; $round++) {
            $best = min($best, (program($argv[1], $row, $calls)[1] - $started) / $calls);
        }
        printf("%s\t%s\t%.2f\t%s\n", $name, $size, $best, crc32(program($argv[1], $row, 1)[0]));
    }
}
