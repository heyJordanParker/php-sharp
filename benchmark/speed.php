<?php

declare(strict_types=1);

/*
 * Measures what proving and compiling cost, in counts that don't depend on the machine's load, and compares them with
 * a baseline: each law's Lean heartbeats, which Lean counts within a few thousand on every run of the same input, and
 * the instructions sharp's own process retires for a one-file edit, on one worker thread, so no scheduling changes its
 * work.
 * valgrind's cachegrind counts them on Linux, whose hosted runners expose no hardware counter, and `/usr/bin/time -l`
 * on macOS. Lean's work, the cold compiles' proving, is what the heartbeats count.
 *
 * Usage: php benchmark/speed.php <sharp> [--project <folder> --edit <path> [--scenarios <list>] [--refused <count>]]
 *        [--baseline <file> [--messages <file>]] [--write <file>]
 *
 * <sharp> is the release build users run. It writes c2ks, c2kf and the law corpus with
 * benchmark/c2k.php into a temporary folder, has <sharp> compile the standard library package each one installed, as a
 * release compiles the one it ships, and compiles each from cold, then edits app/M66/Score.sharp of c2ks and of c2kf, whose host fails to load, in
 * place, which no law reaches, for a whole `sharp build`. With --write, it writes what it measured and the commit it
 * measured as a baseline, which only the SPEED job writes, since instructions differ between machines. With
 * --baseline, it prints each rise it finds: any law of the baseline counting more than LAW_HEARTBEAT_NOISE heartbeats above its own or ending unproven
 * where the baseline proved it, the corpus counting more than CORPUS_GROWTH times its heartbeats, or, when the
 * baseline counted its instructions on this platform, the edit retiring more than INSTRUCTION_GROWTH times them or its
 * peak resident set passing MEMORY_GROWTH times the baseline's peak_rss_bytes. --write also writes each printed rise as
 * `rises`, which the SPEED job prints in the run's summary and
 * sharp/bin/land-push reads.
 *
 * It exits 1 when a rise passes its failing bar: a law counting more than LAW_FAILING_GROWTH times its heartbeats and
 * more than LAW_HEARTBEAT_NOISE above them, or the corpus, an edit's instructions or the peak resident set passing
 * FAILING_GROWTH times the baseline's, or its bar above where that is wider. A wanted rise passes when a line of
 * --messages, the commit messages since the baseline's commit, reads `Speed rise: <row>, <why>`, the row each failing
 * line names, and it prints the reason. A law the baseline proved and this run didn't fails whatever the messages say.
 * The edit's counted run sets HEAP_STATS, and the
 * `peak rss` of mimalloc's `process:` line is its peak_rss_bytes, which --write writes beside the instructions. Under
 * cachegrind it counts valgrind's process, sharp in it. A baseline without peak_rss_bytes compares no memory.
 *
 * With --project, it measures that folder in place of c2ks and the law corpus, so a real project's before and after is
 * counted as the SPEED job counts, and never waits for a quiet machine (#773). It measures a working copy kept beside
 * the folder, `<folder>-speed-<n>`, the first whose lock no other run holds, cloned once as `cp -cR` on APFS and
 * `cp --reflink=auto` on Linux do, since making and deleting a clone of the frozen project's 105,079 files took 61 s
 * and about 100 s (#1909). Each run resets its copy with `rsync -a --chmod=u+w --delete`, which rewrites or deletes
 * only what the last run changed and gives each folder and file it copies the owner's write bit as it sets its mode, so
 * no folder is read-only when rsync writes into it and no file is when the run or a compile writes it (#2139), deletes
 * its .sharp folder, since a copy keeps each file's modification time and so the stamps an earlier compile recorded,
 * and gives sharp an empty cache, deleted at the end. It puts this checkout's `sharp/composer` in place of the standard library package the folder
 * installed, as a path repository installs it, so sharp and its library come from one commit, compiles that package, as
 * a release compiles the one it ships. A cold `compile` on every thread, as the generated projects' cold compiles run,
 * gives each law's heartbeats and their sum: on the frozen project, eight threads against one moved 22 of 792 laws by
 * 1 thousand heartbeats and the sum by 0.0009%, inside LAW_HEARTBEAT_NOISE and CORPUS_GROWTH, and cut the laws phase
 * from 118.8 s to 37.5 s (#1909). A no-change `compile` and an `analyze` after a newline is appended to the file --edit
 * names, by its path in the project, so a project's reshape can't change which file a target measures, run on one
 * thread, so no scheduling changes their work, and give the instructions they retire. The edit's run also gives its user plus
 * system CPU-seconds and its peak memory footprint, from the same `/usr/bin/time -l` on macOS, which --write writes as
 * cpu_s and peak_mib, and the edit targets of the speed loop read. --baseline compares with what the same project
 * wrote, by the thresholds above, the no-change compile's instructions as the edit's. The run stops when the cold compile
 * refuses more PHP# files than --refused names, the count of the project's own, 0 without it: a copy prepared wrong is
 * another project, and its counts say nothing of this one. Each run's wall time prints beside the counts,
 * and nothing compares it. Then it appends a newline to the same file five times more, and after each runs
 * `sharp build` as a user does, on every thread with every extension host and its laws, on the warm cache: the median
 * of their wall times prints as the edit to feedback, which --write writes as wall_s.
 *
 * Between them, `method` and `constructor` change the code of that file, as `edited_code` says, five times each, and
 * after each change run `sharp build` on every thread under the instruction counter. Each prints the medians of the wall
 * seconds, the instructions and the peak memory, which --write writes under its name.
 *
 * With --project, --scenarios names, comma-separated, which of the scenarios, `no-change`, `edit`, `method`, `constructor` and `feedback`, the run
 * measures, so a
 * round whose criterion names one count never spends its minutes on the others: the reset, the library's compile and
 * the cold compile always run, since every scenario needs the warm cache they leave, and the cold compile's heartbeats
 * print as ever. Without it every scenario runs, as the SPEED job's baseline holds every count, so --scenarios with
 * --write or without --project is refused. --baseline compares only the counts the run measured.
 */

// Each bar is twice the largest move SPEED counted between 70 consecutive master commits that changed no Rust, C,
// header or Lean file (#1690): the edit's instructions moved at most 0.0495%, the corpus's heartbeats at most 0.0022%,
// and one law at most 3 heartbeats. A count past its bar is listed, and one past its failing bar fails the run.
const LAW_HEARTBEAT_NOISE = 6;
const CORPUS_GROWTH = 1.0001;
const INSTRUCTION_GROWTH = 1.001;
// MEMORY_GROWTH is twice the larger move of the edit's peak_rss_bytes between two binaries of one source, as CI's SPEED
// counts a pull request's sharp and its baseline's in one job (#2386). Run 48872944920, on an AMD EPYC 7763, counted
// 435,054,182 and 441,240,781 bytes, 1.014 times, and run 48876903154, on an Intel Xeon 6975P-C, 435,159,040 and
// 438,829,056 bytes, 1.008 times, for the mago-Linux of push run 48854552869 and of the pull request, which differ in
// no ELF section's size but .strtab's, by 7 bytes. The larger move is 1.42%. 20,000,000 more bytes held to exit moved
// it 16.0 MiB (#1843).
const MEMORY_GROWTH = 1.029;
/** The smallest rise that fails a run, of the corpus, an edit's instructions and the peak memory. */
const FAILING_GROWTH = 1.01;
/** The smallest rise of one law that fails a run. */
const LAW_FAILING_GROWTH = 1.1;
/**
 * What the edit's counted run sets: mimalloc prints its statistics at exit, and purges nothing, so no timer decides
 * when pages go back.
 */
const HEAP_STATS = ['MIMALLOC_SHOW_STATS' => '1', 'MIMALLOC_PURGE_DELAY' => '-1'];
/** The PHP# standard library's Composer package, which each measured project installs under `vendor/`. */
const STANDARD_LIBRARY = 'heyjordanparker/php-sharp-composer';
/** The package that held the compiler before a release shipped it as `bin/sharp`, which a release's project does not require. */
const OLD_COMPILER = 'heyjordanparker/mago-sharp';
/** What --project measures after its cold compile, in the order it measures them, and what --scenarios chooses from. */
const SCENARIOS = ['no-change', 'edit', 'method', 'constructor', 'feedback'];

$arguments = array_slice($argv, 1);
$mago = array_shift($arguments);
$options = [];
while ($arguments !== []) {
    $option = array_shift($arguments);
    if (!in_array($option, ['--project', '--edit', '--baseline', '--messages', '--write', '--scenarios', '--refused'], true) || $arguments === []) {
        $mago = null;
        break;
    }
    $options[$option] = array_shift($arguments);
}
if ($mago !== null && isset($options['--project']) && !isset($options['--edit'])) {
    fwrite(STDERR, "--project needs --edit <path>, the file each round edits\n");
    exit(2);
}
$scenarios = isset($options['--scenarios']) ? explode(',', $options['--scenarios']) : SCENARIOS;
if ($mago === null || !is_executable($mago) || (isset($options['--project']) && !is_dir($options['--project']))
    || (isset($options['--edit']) && !isset($options['--project']))
    || (isset($options['--messages']) && (!isset($options['--baseline']) || !is_file($options['--messages'])))
    || (isset($options['--refused']) && (!isset($options['--project']) || !ctype_digit($options['--refused'])))
    || (isset($options['--scenarios'])
        && (!isset($options['--project']) || isset($options['--write']) || array_diff($scenarios, SCENARIOS) !== []))) {
    fwrite(STDERR, "Usage: php {$argv[0]} <mago> [--project <folder> --edit <path> [--scenarios <list>] [--refused <count>]] "
        . "[--baseline <file> [--messages <file>]] [--write <file>]\n"
        . "<list> is a comma-separated choice of " . implode(', ', SCENARIOS) . ", which only --project takes and --write refuses.\n");
    exit(2);
}
$mago = realpath($mago);
if (isset($options['--project']) && on_virtiofs($options['--project'])) {
    fwrite(STDERR, "{$options['--project']} is on a virtiofs mount, where a lock taken on macOS does not hold, so two runs "
        . "can work in one copy. Run speed.php on macOS itself.\n");
    exit(1);
}

$root = sprintf('%s/mago-speed-%010d', sys_get_temp_dir(), getmypid());
register_shutdown_function(static fn () => remove_tree($root));
// PHP runs no shutdown function when a signal's default action ends it, so each run `timeout` stopped left its copy of
// the project, 11 GB (#2609). An exit in the handler runs the shutdown function, which deletes the copy.
pcntl_async_signals(true);
foreach ([SIGTERM, SIGINT] as $signal) {
    pcntl_signal($signal, static fn () => exit(128 + $signal));
}
$measured = isset($options['--project'])
    ? measure_project($mago, $options['--project'], $options['--edit'], $root, $scenarios,
        (int) ($options['--refused'] ?? 0))
    : measure_generated($mago, $root);

$found = isset($options['--baseline'])
    ? rises($measured, json_decode(file_get_contents($options['--baseline']), true, flags: JSON_THROW_ON_ERROR),
        isset($options['--project']))
    : [];
preg_match_all('/^Speed rise: (\S+), (.+)$/m',
    isset($options['--messages']) ? file_get_contents($options['--messages']) : '', $lines);
$wanted = array_combine($lines[1], $lines[2]);
$rises = [];
$failed = false;
foreach ($found as ['row' => $row, 'line' => $line, 'fails' => $fails, 'unproven' => $unproven]) {
    if ($unproven) {
        $line .= ' This fails the run, since the law is no longer proven.';
        $failed = true;
    } elseif ($fails && isset($wanted[$row])) {
        $line .= ' Wanted: ' . trim($wanted[$row]);
    } elseif ($fails) {
        $line .= " This fails the run: fix it, or, when the rise is wanted, add `Speed rise: {$row}, <why>` to its "
            . "commit's message.";
        $failed = true;
    }
    $rises[] = $line;
}
if (isset($options['--write'])) {
    ksort($measured['laws']);
    $measured['rises'] = $rises;
    file_put_contents($options['--write'], json_encode($measured, JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES) . "\n");
}
foreach ($rises as $rise) {
    fwrite(STDERR, "{$rise}\n");
}
exit($failed ? 1 : 0);

/**
 * Each count of `$measured` that passes its bar over the `$baseline`'s, as the header explains: its row, the line that
 * says it, whether it passes its failing bar, and whether it is a law no longer proven.
 *
 * @param array<string, mixed> $measured
 * @param array<string, mixed> $baseline
 *
 * @return list<array{row: string, line: string, fails: bool, unproven: bool}>
 */
function rises(array $measured, array $baseline, bool $project): array
{
    $rises = [];
    $rise = static function (string $row, string $line, bool $fails, bool $unproven = false) use (&$rises): void {
        $rises[] = ['row' => $row, 'line' => $line, 'fails' => $fails, 'unproven' => $unproven];
    };
    foreach ($baseline['laws'] as $law => $before) {
        $now = $measured['laws'][$law] ?? null;
        if ($before['proved'] && !($now['proved'] ?? false)) {
            $rise($law, $now === null
                ? sprintf("%s was proved with %s thousand heartbeats and is now unjudged.", $law, number_format($before['heartbeats']))
                : sprintf("%s was proved with %s thousand heartbeats and now ends %s after %s.", $law,
                    number_format($before['heartbeats']), $now['ended'], number_format($now['heartbeats'])), true, true);
        } elseif ($now !== null && $now['heartbeats'] > $before['heartbeats'] + LAW_HEARTBEAT_NOISE) {
            $rise($law, sprintf("%s counts %s thousand heartbeats, %s more than its %s.", $law, number_format($now['heartbeats']),
                number_format($now['heartbeats'] - $before['heartbeats']), number_format($before['heartbeats'])),
                $now['heartbeats'] > LAW_FAILING_GROWTH * $before['heartbeats']);
        }
    }
    if ($measured['corpus_heartbeats'] > CORPUS_GROWTH * max($baseline['corpus_heartbeats'], 1)) {
        $rise('corpus_heartbeats', sprintf($project
            ? "The project's laws count %s thousand heartbeats, %.3f times their %s."
            : "The law corpus counts %s thousand heartbeats, %.3f times its %s.",
            number_format($measured['corpus_heartbeats']), $measured['corpus_heartbeats'] / max($baseline['corpus_heartbeats'], 1),
            number_format($baseline['corpus_heartbeats'])),
            $measured['corpus_heartbeats'] > FAILING_GROWTH * max($baseline['corpus_heartbeats'], 1));
    }
    $before = $baseline['instructions'];
    $now = $measured['instructions'];
    if ($before === []) {
        echo "The baseline holds no instruction count, so this run compares none.\n";
    } elseif ($before['platform'] !== $now['platform']) {
        printf("The baseline's instructions were counted on %s, so this run on %s compares none.\n", $before['platform'],
            $now['platform']);
    } else {
        foreach (['no_change' => 'The no-change compile', 'edit' => 'The edit', 'refused_edit' => 'The edit of a project with refused files'] as $run => $named) {
            if (isset($before[$run], $now[$run]) && $now[$run] > INSTRUCTION_GROWTH * $before[$run]) {
                $rise($run, sprintf("%s retires %s instructions, %.3f times its %s.", $named, number_format($now[$run]),
                    $now[$run] / $before[$run], number_format($before[$run])), $now[$run] > FAILING_GROWTH * $before[$run]);
            }
        }
        $before = $baseline['peak_rss_bytes'] ?? null;
        $now = $measured['peak_rss_bytes'] ?? null;
        if ($before !== null && $now !== null && $now > MEMORY_GROWTH * $before) {
            $rise('peak_rss_bytes', sprintf("The edit's peak resident set is %s bytes, %.3f times its %s.",
                number_format($now), $now / $before, number_format($before)),
                $now > max(FAILING_GROWTH, MEMORY_GROWTH) * $before);
        }
    }

    return $rises;
}

/**
 * What the SPEED job measures: c2ks, c2kf and the law corpus, written with benchmark/c2k.php and compiled from cold, and the
 * edits of c2ks's and c2kf's app/M66/Score.sharp, as the header explains.
 */
function measure_generated(string $mago, string $root): array
{
    $measured = [
        'commit' => commit(),
        'laws' => [],
        'corpus_heartbeats' => 0,
        'instructions' => [],
        'peak_rss_bytes' => null,
    ];
    // Each run's own cache, as --project's, so no round reads the extension hosts' compiled folders an earlier round
    // left in the user's cache: a shared folder held every earlier round's object packs, and the edit's count rose with
    // each round and once by 12.7% (#2852).
    $environment = ['XDG_CACHE_HOME' => "{$root}/cache"];
    foreach (['c2ks', 'c2kf', 'laws'] as $kind) {
        $started = microtime(true);
        $project = "{$root}/{$kind}";
        run([PHP_BINARY, __DIR__ . '/c2k.php', $kind, $project], getcwd());
        run_mago($mago, ['build'], "{$project}/vendor/" . STANDARD_LIBRARY, $environment);
        $log = run_mago($mago, ['build'], $project, $environment);
        $laws = laws($log);
        if ($laws === []) {
            fwrite(STDERR, "The cold compile of {$kind} logged no law:\n{$log}\n");
            exit(1);
        }
        $measured['laws'] += $laws;
        if ($kind === 'laws') {
            $measured['corpus_heartbeats'] = array_sum(array_column($laws, 'heartbeats'));
        } else {
            run_mago($mago, ['build'], $project, $environment);
            $score = "{$project}/app/M66/Score.sharp";
            file_put_contents($score, str_replace('line.doubled() * tier.weight()', 'tier.weight() * line.doubled()', file_get_contents($score)));
            $edit = counted($mago, ['--threads', '1', 'build'], $project, 'edit', HEAP_STATS + $environment);
            $measured['instructions']['platform'] = PHP_OS_FAMILY . '-' . php_uname('m');
            if ($kind === 'c2kf') {
                $measured['instructions']['refused_edit'] = $edit['instructions'];
            } else {
                $measured['instructions']['edit'] = $edit['instructions'];
                $measured['peak_rss_bytes'] = $edit['peak_rss_bytes'];
            }
        }
        printf("%s: %d laws, %.1f s\n", $kind, count($laws), microtime(true) - $started);
    }
    printf("edit %s instructions, refused edit %s, %s peak RSS bytes, corpus %s thousand heartbeats\n",
        number_format($measured['instructions']['edit']), number_format($measured['instructions']['refused_edit']),
        number_format($measured['peak_rss_bytes'] ?? 0),
        number_format($measured['corpus_heartbeats']));

    return $measured;
}

/**
 * What --project measures of `$folder`: a copy of it, with an empty cache, each sharp run on one thread, as the header
 * explains, and of the scenarios, only those in `$scenarios`.
 *
 * @param list<string> $scenarios
 */
function measure_project(string $mago, string $folder, string $edit, string $root, array $scenarios, int $refused): array
{
    $key = preparation_key($mago);
    $project = working_copy($folder, $key);
    mkdir($root);
    $environment = ['XDG_CACHE_HOME' => "{$root}/cache"];
    $prepared = prepared_copy($mago, $key, $folder, $project, $environment);
    $started = microtime(true);
    run(['rsync', '-a', '--chmod=u+w', '--delete', "{$prepared}/", "{$project}/"], getcwd());
    printf("reset of %s from %s: %.1f s\n", basename($project), basename($prepared), microtime(true) - $started);
    remove_tree("{$project}/.sharp");
    remove_tree("{$root}/cache");

    $started = microtime(true);
    [$output, $log] = mago($mago, ['build'], $project, [], $environment);
    $found = preg_match('/(\d+) PHP# files? (?:was|were) refused/', $output . $log, $summary) === 1 ? (int) $summary[1] : 0;
    if ($found > $refused) {
        fwrite(STDERR, "The cold compile of {$folder} refused {$found} PHP# files, and the project's own count is "
            . "{$refused}, as --refused names it. The copy was prepared wrong, or the project has new errors.\n");
        exit(1);
    }
    $laws = laws($log);
    if ($laws === []) {
        fwrite(STDERR, "The cold compile of {$folder} logged no law:\n{$log}\n");
        exit(1);
    }
    $heartbeats = array_sum(array_column($laws, 'heartbeats'));
    printf("cold compile: %d laws, %s thousand heartbeats, %.1f s\n", count($laws), number_format($heartbeats),
        microtime(true) - $started);

    $instructions = ['platform' => PHP_OS_FAMILY . '-' . php_uname('m')];
    $measured = [];
    $sharp = "{$project}/{$edit}";
    if (!is_file($sharp)) {
        fwrite(STDERR, "{$folder} holds no {$edit} to edit, once brought to this release's shape.\n");
        exit(1);
    }
    if (in_array('no-change', $scenarios, true)) {
        $started = microtime(true);
        $unchanged = counted($mago, ['--threads', '1', 'build'], $project, 'no-change', $environment);
        printf("no-change compile: %s instructions, %.1f s\n", number_format($unchanged['instructions']), microtime(true) - $started);
        $instructions['no_change'] = $unchanged['instructions'];
    }
    if (in_array('edit', $scenarios, true)) {
        file_put_contents($sharp, "\n", FILE_APPEND);
        $started = microtime(true);
        $edit = counted($mago, ['--threads', '1', 'build'], $project, 'edit', HEAP_STATS + $environment);
        printf("edit of %s: %s instructions, %s CPU-s, %s MiB peak footprint, %s peak RSS bytes, %.1f s\n",
            substr($sharp, strlen($project) + 1), number_format($edit['instructions']), $edit['cpu_s'] ?? 'no',
            $edit['peak_mib'] ?? 'no', number_format($edit['peak_rss_bytes'] ?? 0), microtime(true) - $started);
        $instructions['edit'] = $edit['instructions'];
        $measured['cpu_s'] = $edit['cpu_s'];
        $measured['peak_mib'] = $edit['peak_mib'];
        $measured['peak_rss_bytes'] = $edit['peak_rss_bytes'];
    }
    foreach (['method', 'constructor'] as $kind) {
        if (in_array($kind, $scenarios, true)) {
            $measured[$kind] = code_edit($mago, $kind, $sharp, $project, $environment);
        }
    }
    if (in_array('feedback', $scenarios, true)) {
        $measured['wall_s'] = feedback($mago, $sharp, $project, $environment);
    }

    return [
        'commit' => commit(),
        'project' => basename(realpath($folder)),
        'laws' => $laws,
        'corpus_heartbeats' => $heartbeats,
        'instructions' => $instructions,
    ] + $measured;
}

/**
 * Changes the code of the file `$sharp` five times, and after each runs `sharp build` as a user does, on every thread,
 * under the platform's instruction counter. Prints and gives the medians of the wall seconds, the instructions and the
 * peak memory in MiB, which on Linux is the peak resident set and under cachegrind holds seconds no user waits.
 *
 * @return array{wall_s: float, instructions: int, peak_mib: float}
 */
function code_edit(string $mago, string $kind, string $sharp, string $project, array $environment): array
{
    $stats = PHP_OS_FAMILY === 'Linux' ? HEAP_STATS : [];
    $rounds = ['wall_s' => [], 'instructions' => [], 'peak_mib' => []];
    for ($round = 1; $round <= 5; $round++) {
        $code = edited_code(file_get_contents($sharp), $kind, $round);
        if ($code === null) {
            fwrite(STDERR, "The file --edit names has no {$kind} for the {$kind} edit.\n");
            exit(1);
        }
        file_put_contents($sharp, $code);
        $started = microtime(true);
        $run = counted($mago, ['build'], $project, "{$kind}-{$round}", $stats + $environment);
        $rounds['wall_s'][] = microtime(true) - $started;
        $rounds['instructions'][] = $run['instructions'];
        $rounds['peak_mib'][] = $run['peak_mib'] ?? round(($run['peak_rss_bytes'] ?? 0) / 1048576, 1);
    }
    $median = array_map(static function (array $values): int|float {
        sort($values);

        return $values[2];
    }, $rounds);
    [, $load] = output(['uptime'], $project, (array) getenv());
    printf("%s edit: %.2f s, %s instructions, %s MiB peak, the medians of 5 compiles, at %s\n", $kind, $median['wall_s'],
        number_format($median['instructions']), $median['peak_mib'], trim($load));

    return ['wall_s' => round($median['wall_s'], 2)] + $median;
}

/**
 * `$code` with the edit `$kind` made once more, its `$round`th time, or null when it has no place for it: `method` adds
 * a statement at the start of the first method body, and `constructor` adds a parameter with a default at the end of
 * the constructor's parameters, so no caller changes.
 */
function edited_code(string $code, string $kind, int $round): ?string
{
    if (preg_match('/^[^\n\/*]*\bclass\s+(\w+)/m', $code, $class) !== 1) {
        return null;
    }
    preg_match_all('/^[ \t]*(?:public|protected|internal|private)\b[^\n;=(]*?\b(\w+)\s*\(/m', $code, $members, PREG_OFFSET_CAPTURE);
    foreach ($members[0] as $index => [$head, $at]) {
        if (($members[1][$index][0] === $class[1]) !== ($kind === 'constructor')) {
            continue;
        }
        $close = $at + strlen($head);
        for ($depth = 1; $close < strlen($code); $close++) {
            $depth += ['(' => 1, ')' => -1][$code[$close]] ?? 0;
            if ($depth === 0) {
                break;
            }
        }
        if ($kind === 'constructor') {
            $before = rtrim(substr($code, 0, $close));
            $comma = str_ends_with($before, '(') || str_ends_with($before, ',') ? '' : ',';

            return "{$before}{$comma} int speedProbe{$round} = {$round}" . substr($code, $close);
        }
        if (preg_match('/\G\)\s*\{/', $code, $body, 0, $close) === 1) {
            return substr_replace($code, "\n        const speedProbe{$round} = {$round};", $close + strlen($body[0]), 0);
        }
    }

    return null;
}

/**
 * Brings the working copy of the project to what `$mago` accepts. A release ships its standard library compiled in
 * `bin/library-code` and so has no compile step: Composer installs the release's library in the copy. A build of this
 * checkout, as `checkout_build()` tells, gets this checkout's library in its place, compiled by that `sharp`, so any
 * local build is counted as CI counts a release. Either way Composer updates the library with the old compiler, so a
 * lock that pins another library than the project requires never stops the update, and takes the old compiler out.
 */
function bring_to_release(string $mago, string $project, array $environment): void
{
    [, $printed] = output([$mago, '--version'], $project, (array) getenv());
    $local = checkout_build($mago);
    $release = $local ? 'this checkout' : substr(trim($printed), strlen('sharp '));
    $manifest = "{$project}/composer.json";
    $required = json_decode(file_get_contents($manifest), true, flags: JSON_THROW_ON_ERROR);
    foreach (['require', 'require-dev'] as $list) {
        if (!$local && isset($required[$list][STANDARD_LIBRARY])) {
            $required[$list][STANDARD_LIBRARY] = $release;
        }
        unset($required[$list][OLD_COMPILER]);
    }
    file_put_contents($manifest, json_encode($required, JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES) . "\n");
    run(['composer', 'update', STANDARD_LIBRARY, OLD_COMPILER, '--no-interaction', '--no-plugins',
        '--no-scripts', '--no-progress', '--with-dependencies'], $project);
    if ($local) {
        install_this_library($project);
        run_mago($mago, ['build'], "{$project}/vendor/" . STANDARD_LIBRARY, $environment);
    }
}

/**
 * Whether `$mago` is a build of a checkout, which sharp/bin/build-mago writes under its `sharp/build` folder and CI's
 * SPEED job downloads there, and not a release Composer installed.
 */
function checkout_build(string $mago): bool
{
    return str_contains((string) realpath($mago), '/sharp/build/');
}

/**
 * Runs `sharp format` on `$project` once, as the upgrade notes tell a user to: it moves the copy's `mago.toml` into its
 * `composer.json`, drops each key the release no longer reads, and makes each change the project shape's refusals name.
 * It prints how long format took and how many files and folders it moved.
 */
function format_release(string $mago, string $project, array $environment): void
{
    [, $printed] = output([$mago, '--version'], $project, (array) getenv());
    $release = checkout_build($mago) ? 'this checkout' : substr(trim($printed), strlen('sharp '));
    $started = microtime(true);
    [, , $formatted] = output([$mago, '--no-version-check', '--colors', 'never', 'format'], $project,
        $environment + (array) getenv());
    printf("format: %.1f s\n", microtime(true) - $started);
    $moved = preg_match_all('/^Moved /m', $formatted);
    run(['composer', 'dump-autoload', '--no-interaction', '--no-plugins', '--no-scripts'], $project);
    printf("project shape of release %s: %d files moved\n", $release, $moved);
}

/**
 * Pins the standard library in the copy's `composer.json` and `composer.lock` at the release `$mago` prints for its
 * `--version`, which sharp compares with its own before it compiles. `sharp format` and Composer leave the newest
 * published release there, so a build of this checkout, which prints 0.0.0, refused the copy it prepared.
 */
function pin_release(string $mago, string $project): void
{
    [, $printed] = output([$mago, '--version'], $project, (array) getenv());
    $release = substr(trim($printed), strlen('sharp '));
    $manifest = "{$project}/composer.json";
    $required = json_decode(file_get_contents($manifest), true, flags: JSON_THROW_ON_ERROR);
    foreach (['require', 'require-dev'] as $list) {
        if (isset($required[$list][STANDARD_LIBRARY])) {
            $required[$list][STANDARD_LIBRARY] = $release;
        }
    }
    file_put_contents($manifest, json_encode($required, JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES) . "\n");
    $lock = "{$project}/composer.lock";
    $locked = json_decode(file_get_contents($lock), true, flags: JSON_THROW_ON_ERROR);
    foreach (['packages', 'packages-dev'] as $list) {
        foreach ($locked[$list] ?? [] as $index => $entry) {
            if ($entry['name'] === STANDARD_LIBRARY) {
                $locked[$list][$index]['version'] = "v{$release}";
            }
        }
    }
    file_put_contents($lock, json_encode($locked, JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES) . "\n");
}

/**
 * The copy of `$folder` brought to the release of `$mago`, as a user upgrades once, kept beside it as
 * `<folder>-prepared-<key>`, `$key` from preparation_key. Each round resets its working copy from it and counts only
 * the compile, since the preparation, `sharp format` above all, took 187 s of a round on the frozen project and pushed
 * rounds past the 300 s a measure step gets. The preparation runs in `$project`, the working copy, in steps that each
 * leave a marker named for the working copy in `<prepared>.steps`, so a run stopped at its time limit goes on from the
 * last step the next run: the reset from `$folder`, the release's library, `sharp format`, and the copy to the
 * prepared folder, which rsync resumes and a rename ends. No marker sits in a copy, where an rsync would carry it to
 * another key's copy. `<project>.preparing` beside the working copy names the key whose steps last changed it, and a
 * key that finds another's name there starts again from the reset. The run holds the copy it uses, as hold_copy says,
 * and once it prepared one, deletes old ones, as delete_old_copies says.
 */
function prepared_copy(string $mago, string $key, string $folder, string $project, array $environment): string
{
    $folder = realpath($folder);
    $prepared = dirname($folder) . '/' . basename($folder) . "-prepared-{$key}";
    hold_copy($prepared);
    if (is_dir($prepared)) {
        printf("prepared copy %s: reused\n", basename($prepared));

        return $prepared;
    }
    $steps = "{$prepared}.steps";
    if (!is_dir($steps)) {
        mkdir($steps);
    }
    $step = static fn (string $name): string => "{$steps}/" . basename($project) . "-{$name}";
    $preparing = "{$project}.preparing";
    if (!is_file($preparing) || file_get_contents($preparing) !== $key) {
        foreach (['reset', 'library', 'format'] as $name) {
            if (is_file($step($name))) {
                unlink($step($name));
            }
        }
        file_put_contents($preparing, $key);
    }
    if (!is_file($step('reset'))) {
        $started = microtime(true);
        run(['rsync', '-a', '--chmod=u+w', '--delete', "{$folder}/", "{$project}/"], getcwd());
        printf("reset of %s: %.1f s\n", basename($project), microtime(true) - $started);
        remove_tree("{$project}/.sharp");
        touch($step('reset'));
    }
    if (!is_file($step('library'))) {
        bring_to_release($mago, $project, $environment);
        touch($step('library'));
    }
    if (!is_file($step('format'))) {
        format_release($mago, $project, $environment);
        pin_release($mago, $project);
        remove_tree("{$project}/.sharp");
        touch($step('format'));
    }
    $started = microtime(true);
    $building = "{$prepared}.building";
    run(['rsync', '-a', '--chmod=u+w', '--delete', "{$project}/", "{$building}/"], getcwd());
    rename($building, $prepared);
    printf("prepared copy %s: %.1f s\n", basename($prepared), microtime(true) - $started);
    delete_old_copies($folder, $prepared);

    return $prepared;
}

/** Whether the mount that holds `$folder` is a virtiofs one, as Docker on a Mac shares its folders. */
function on_virtiofs(string $folder): bool
{
    if (!is_readable('/proc/mounts')) {
        return false;
    }
    $path = realpath($folder) . '/';
    $longest = 0;
    $type = '';
    foreach (file('/proc/mounts', FILE_IGNORE_NEW_LINES) as $line) {
        [, $point, $kind] = explode(' ', $line);
        $point = rtrim(stripcslashes($point), '/') . '/';
        if (strlen($point) >= $longest && str_starts_with($path, $point)) {
            $longest = strlen($point);
            $type = $kind;
        }
    }

    return $type === 'virtiofs';
}

/**
 * Holds a shared lock on the prepared copy `$prepared`, its `<prepared>.lock`, until the run exits, so no other run
 * deletes the copy while this one reads it, and sets the lock file's modification time, which is when the copy was last
 * used. A run that deletes the copy just now is waited for, and the copy is then prepared again.
 */
function hold_copy(string $prepared): void
{
    $lock = fopen("{$prepared}.lock", 'c');
    if ($lock === false || !flock($lock, LOCK_SH) || !touch("{$prepared}.lock")) {
        fwrite(STDERR, "speed.php can't lock {$prepared}.lock.\n");
        exit(1);
    }
    register_shutdown_function(static fn () => flock($lock, LOCK_UN));
}

/**
 * Keeps `$prepared` and the two other prepared copies of `$folder` that were used last, two being enough to compare a
 * change with its base, and deletes each older one that no run holds, with its `.steps` folder, since a copy of the
 * frozen project takes 7.3 GB. A copy is renamed to `<prepared>.deleting` first, so a run stopped while it deletes
 * leaves no half copy that a later one would take for a whole one, and the next deletion ends it.
 */
function delete_old_copies(string $folder, string $prepared): void
{
    $used = [];
    $unfinished = [];
    foreach (glob("{$folder}-prepared-*") as $path) {
        if (preg_match('/^(.*-prepared-[0-9a-f]{12})(\.deleting)?$/', $path, $matched) !== 1 || $path === $prepared) {
            continue;
        }
        if (isset($matched[2])) {
            $unfinished[] = $matched[1];
        } else {
            $used[$path] = is_file("{$path}.lock") ? filemtime("{$path}.lock") : 0;
        }
    }
    arsort($used);
    foreach (array_unique([...array_slice(array_keys($used), 2), ...$unfinished]) as $old) {
        $lock = fopen("{$old}.lock", 'c');
        if ($lock === false || !flock($lock, LOCK_EX | LOCK_NB)) {
            continue;
        }
        $started = microtime(true);
        remove_tree("{$old}.deleting");
        if (is_dir($old)) {
            rename($old, "{$old}.deleting");
            remove_tree("{$old}.deleting");
        }
        remove_tree("{$old}.steps");
        printf("deleted the old prepared copy %s: %.1f s\n", basename($old), microtime(true) - $started);
        fclose($lock);
    }
}

/**
 * The key of the copy of a project prepared for `$mago`, see prepared_copy: its binary and, for a build of this
 * checkout, the commit its library comes from.
 */
function preparation_key(string $mago): string
{
    $library = checkout_build($mago) ? commit() : '';

    return substr(sha1(sha1_file($mago) . $library), 0, 12);
}

/**
 * A working copy of `$folder` beside it, `<folder>-speed-<n>` from 1, whose `<copy>.lock` this run can lock, held until
 * the run exits, so two runs never share a copy. A copy that `$key`'s preparation reset, and whose `.preparing` still
 * names `$key`, comes first, so a preparation a run stopped goes on in the copy that holds its finished steps, then the
 * first copy free. A copy that doesn't exist yet is cloned from `$folder`.
 */
function working_copy(string $folder, string $key): string
{
    $folder = realpath($folder);
    $copy = static fn (int $number): string => dirname($folder) . '/' . basename($folder) . "-speed-{$number}";
    $take = static function (string $copy): bool {
        $lock = fopen("{$copy}.lock", 'c');
        if ($lock === false || !flock($lock, LOCK_EX | LOCK_NB)) {
            return false;
        }
        register_shutdown_function(static fn () => flock($lock, LOCK_UN));

        return true;
    };
    $steps = dirname($folder) . '/' . basename($folder) . "-prepared-{$key}.steps";
    for ($number = 1; is_dir($copy($number)); $number++) {
        $preparing = "{$copy($number)}.preparing";
        $started = is_file("{$steps}/" . basename($copy($number)) . '-reset');
        if ($started && is_file($preparing) && file_get_contents($preparing) === $key && $take($copy($number))) {
            return $copy($number);
        }
    }
    for ($number = 1; !$take($copy($number)); $number++) {
    }
    $copy = $copy($number);
    if (!is_dir($copy)) {
        $clone = PHP_OS_FAMILY === 'Darwin' ? ['cp', '-cR'] : ['cp', '-R', '--reflink=auto'];
        run([...$clone, $folder, $copy], getcwd());
    }

    return $copy;
}

/**
 * Puts this checkout's `sharp/composer` in place of the standard library package `$project` installed, as a Composer
 * path repository installs it: the package's files, without a `.sharp` folder an earlier compile left, and its
 * `installed.json` and `composer.lock` entries at a dev version, which names no release, so sharp's check of its
 * library's release and its check of the release the lock pins both pass.
 */
function install_this_library(string $project): void
{
    $package = "{$project}/vendor/" . STANDARD_LIBRARY;
    remove_tree($package);
    run(['cp', '-R', realpath(__DIR__ . '/../sharp/composer'), $package], getcwd());
    remove_tree("{$package}/.sharp");
    foreach (["{$project}/vendor/composer/installed.json" => ['packages'],
        "{$project}/composer.lock" => ['packages', 'packages-dev']] as $listing => $lists) {
        if (!is_file($listing)) {
            continue;
        }
        $installed = json_decode(file_get_contents($listing), true, flags: JSON_THROW_ON_ERROR);
        foreach ($lists as $list) {
            foreach ($installed[$list] ?? [] as $index => $entry) {
                if ($entry['name'] === STANDARD_LIBRARY) {
                    $installed[$list][$index]['version'] = 'dev-master';
                    $installed[$list][$index]['version_normalized'] = 'dev-master';
                }
            }
        }
        file_put_contents($listing, json_encode($installed, JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES) . "\n");
    }
}

/** Deletes the folder `$path` and everything under it, when it exists. */
function remove_tree(string $path): void
{
    if (!is_dir($path)) {
        return;
    }
    $entries = new RecursiveIteratorIterator(new RecursiveDirectoryIterator($path, FilesystemIterator::SKIP_DOTS),
        RecursiveIteratorIterator::CHILD_FIRST);
    foreach ($entries as $entry) {
        $entry->isDir() && !$entry->isLink() ? rmdir($entry->getPathname()) : unlink($entry->getPathname());
    }
    rmdir($path);
}

/**
 * The commit this script measures: SPEED_COMMIT, which the SPEED job sets to its pull request's head, since a pull
 * request's run checks out GitHub's merge of it, which no branch holds, or else the checkout's own, with `-dirty` when
 * the tree holds changes no commit holds.
 */
function commit(): string
{
    $named = getenv('SPEED_COMMIT');
    if ($named !== false && $named !== '') {
        return substr($named, 0, 11);
    }
    [, $head] = output(['git', 'rev-parse', '--short=11', 'HEAD'], __DIR__, getenv());
    [, $changes] = output(['git', 'status', '--porcelain', '--untracked-files=no'], __DIR__, getenv());

    return trim($head) . ($changes === '' ? '' : '-dirty');
}

/** Runs `$command` in `$folder`, and stops the script with its output when it fails. */
function run(array $command, string $folder): void
{
    [$status, $output, $errors] = output($command, $folder, getenv());
    if ($status !== 0) {
        fwrite(STDERR, implode(' ', $command) . " failed:\n{$output}{$errors}");
        exit(1);
    }
}

/**
 * Runs `$command` in `$folder` with `$environment`, and gives its exit status, its standard output and its standard
 * error. Both go to files while it runs, so a process that writes much to one, as sharp's debug log, never waits on a
 * pipe the script isn't reading yet.
 *
 * @return array{int, string, string}
 */
function output(array $command, string $folder, array $environment): array
{
    $files = [tempnam(sys_get_temp_dir(), 'mago-speed-out'), tempnam(sys_get_temp_dir(), 'mago-speed-err')];
    // A signal that stops the run during the command ends it through the handler above, which runs this and the shutdown
    // function that deletes the project's copy, and leaves no file in the temp folder (#2609).
    register_shutdown_function(static function () use ($files): void {
        array_map(static fn (string $file): bool => !is_file($file) || unlink($file), $files);
    });
    $process = proc_open($command, [1 => ['file', $files[0], 'w'], 2 => ['file', $files[1], 'w']], $pipes, $folder,
        $environment);
    $status = proc_close($process);
    $written = array_map(static fn (string $file): string => file_get_contents($file), $files);
    array_map(unlink(...), $files);

    return [$status, ...$written];
}

/** Runs `sharp $arguments` in `$folder` at MAGO_LOG=debug, with `$environment` over the script's, and gives its log. */
function run_mago(string $mago, array $arguments, string $folder, array $environment = []): string
{
    return mago($mago, $arguments, $folder, [], $environment)[1];
}

/**
 * Runs `sharp $arguments` in `$folder` under the platform's instruction counter, and gives the instructions sharp's own
 * process retired: cachegrind's "I refs" on Linux, and `/usr/bin/time -l`'s "instructions retired" on macOS. On macOS
 * the same report gives the run's user plus system CPU-seconds and its peak memory footprint in MiB, the memory macOS
 * charges the process. The maximum resident set also counts the clean pages mimalloc gave back, which macOS leaves
 * resident until it needs them, and the footprint doesn't. Cachegrind's emulation would distort both, so on Linux both
 * are null. When `$environment` holds HEAP_STATS, mimalloc prints its statistics at exit on both platforms, and the
 * `peak rss` of their `process:` line is the run's peak_rss_bytes, else null. With SPEED_PROFILE set to a folder, as
 * sharp/bin/check's SPEED_BASELINE names the baseline's, cachegrind writes its per-function counts to
 * `<folder>/<$label>.cachegrind`, so a count that fails its bar on CI's x86_64 runner is found by `cg_annotate --diff`
 * against master's, which no aarch64 machine can count (#1890). Without it, they go to /dev/null.
 *
 * @return array{instructions: int, cpu_s: ?float, peak_mib: ?float, peak_rss_bytes: ?int}
 */
function counted(string $mago, array $arguments, string $folder, string $label, array $environment = []): array
{
    $linux = PHP_OS_FAMILY === 'Linux';
    $profile = getenv('SPEED_PROFILE');
    if ($linux && $profile !== false && $profile !== '' && !is_dir($profile)) {
        mkdir($profile, 0777, true);
    }
    $counter = $linux
        ? ['valgrind', '--tool=cachegrind', '--cache-sim=no', '--cachegrind-out-file='
            . ($profile !== false && $profile !== '' ? "{$profile}/{$label}.cachegrind" : '/dev/null')]
        : ['/usr/bin/time', '-l'];
    $log = mago($mago, $arguments, $folder, $counter, $environment)[1];
    $pattern = $linux ? '/I\s+refs:\s+([\d,]+)/' : '/^\s*(\d+)\s+instructions retired/m';
    if (preg_match($pattern, $log, $match) !== 1) {
        fwrite(STDERR, "No instruction count in:\n{$log}\n");
        exit(1);
    }
    $measured = [
        'instructions' => (int) str_replace(',', '', $match[1]),
        'cpu_s' => null,
        'peak_mib' => null,
        'peak_rss_bytes' => null,
    ];
    if (preg_match('/peak rss: ([\d.]+) (B|KiB|MiB|GiB|TiB),/', $log, $rss) === 1) {
        $power = (int) array_search($rss[2], ['B', 'KiB', 'MiB', 'GiB', 'TiB'], true);
        $measured['peak_rss_bytes'] = (int) round((float) $rss[1] * 1024 ** $power);
    }
    if (!$linux && preg_match('/([\d.]+)\s+user\s+([\d.]+)\s+sys/', $log, $times) === 1
        && preg_match('/^\s*(\d+)\s+peak memory footprint/m', $log, $footprint) === 1) {
        $measured['cpu_s'] = round((float) $times[1] + (float) $times[2], 2);
        $measured['peak_mib'] = round((int) $footprint[1] / 1048576, 1);
    }

    return $measured;
}

/**
 * Runs `sharp $arguments` in `$folder` as a user does, with no debug log and no counter, with `$environment` over the
 * script's, and gives the seconds from its start to its exit, by `hrtime`. A status other than 0 or 1 stops the script
 * with its output, as `sharp` does.
 */
function timed(string $mago, array $arguments, string $folder, array $environment): float
{
    $command = [$mago, '--no-version-check', '--colors', 'never', ...$arguments];
    $inherited = (array) getenv();
    $started = (int) hrtime(as_number: true);
    [$status, $output, $errors] = output($command, $folder, array_merge($inherited, $environment));
    $seconds = ((int) hrtime(as_number: true) - $started) / 1e9;
    if ($status !== 0 && $status !== 1) {
        fwrite(STDERR, implode(' ', $arguments) . " in {$folder} exited {$status}:\n{$output}{$errors}");
        exit(1);
    }

    return $seconds;
}

/**
 * The edit to feedback of the project in `$folder`: five times, appends a newline to `$sharp` and times a
 * `sharp build` as a user runs it, and gives the median of their seconds, which it prints beside the load.
 */
function feedback(string $mago, string $sharp, string $folder, array $environment): float
{
    $count = 5;
    $rounds = [];
    for ($round = 0; $round < $count; $round++) {
        file_put_contents($sharp, data: "\n", flags: FILE_APPEND);
        $rounds[] = timed($mago, ['build'], $folder, $environment);
    }
    sort($rounds);
    /** @var float $median */
    $median = $rounds[intdiv($count, num2: 2)];
    $wall = round($median, precision: 2);
    [, $load] = output(['uptime'], $folder, (array) getenv());
    printf("edit to feedback: %.2f s, the median of %d compiles, at %s\n", $wall, $count, trim($load));

    return $wall;
}

/**
 * Runs `sharp $arguments` in `$folder` at MAGO_LOG=debug, with `$environment` over the script's, after `$counter`, and
 * gives its standard output and its standard error, which holds the log and the counter's report. sharp exits 1 when it
 * reports issues, as a refused law, which the log's outcomes count, so only another status, a crash or a tool error,
 * stops the script with both.
 *
 * @return array{string, string}
 */
function mago(string $mago, array $arguments, string $folder, array $counter, array $environment = []): array
{
    $command = [...$counter, $mago, '--no-version-check', '--colors', 'never', ...$arguments];
    [$status, $output, $log] = output($command, $folder, ['MAGO_LOG' => 'debug'] + $environment + getenv());
    if ($status !== 0 && $status !== 1) {
        fwrite(STDERR, implode(' ', $arguments) . " in {$folder} exited {$status}:\n{$output}{$log}");
        exit(1);
    }

    return [$output, $log];
}

/**
 * Each law the compile's log judged, by name, with how its proof ended, whether that is proved, and the thousands of
 * heartbeats Lean counted for it.
 *
 * @return array<string, array{ended: string, proved: bool, heartbeats: int}>
 */
function laws(string $log): array
{
    preg_match_all('/The law (\S+) ended (.+?) after [\d.]+ s and (\d+) thousand heartbeats of the provers\' time\./', $log,
        $matches, PREG_SET_ORDER);
    $laws = [];
    foreach ($matches as [, $law, $ended, $heartbeats]) {
        $laws[$law] = ['ended' => $ended, 'proved' => $ended === 'proved', 'heartbeats' => (int) $heartbeats];
    }

    return $laws;
}
