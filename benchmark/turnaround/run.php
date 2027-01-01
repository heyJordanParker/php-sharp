<?php

declare(strict_types=1);

/*
 * Times what a developer waits for in the app benchmark/turnaround/app.php writes, in sharp, Go and Bun: a build and a
 * test run from nothing, with nothing changed, and after an edit of one method body.
 *
 * Usage: php benchmark/turnaround/run.php <sharp> <folder> [--rounds <count>] [--only <language>,...] [--rows <row>,...]
 *
 * <sharp> is bin/sharp of an install, and <folder> the folder app.php wrote. Each row prints the least and the median
 * wall time of its rounds, and the least processor time, since a busy machine lengthens the wall time of every one of
 * them. Every command has to succeed, and a test run has to print the count of the tests that pass, so no row times a
 * run that did nothing.
 *
 * Nothing built before is left for a build from nothing: sharp loses the app's .sharp and bin folders, and Go gets a
 * build cache that holds its standard library alone, as an install of Go held it before 1.20. Bun keeps nothing between
 * runs.
 */

$arguments = array_slice($argv, 1);
$options = ['--rounds' => '5', '--only' => 'sharp,go,bun', '--rows' => ''];
$paths = [];
while ($arguments !== []) {
    $argument = array_shift($arguments);
    if (isset($options[$argument]) && $arguments !== []) {
        $options[$argument] = array_shift($arguments);
    } else {
        $paths[] = $argument;
    }
}
if (count($paths) !== 2 || !is_executable($paths[0]) || !is_dir($paths[1]) || !ctype_digit($options['--rounds'])) {
    fwrite(STDERR, "Usage: php {$argv[0]} <sharp> <folder> [--rounds <count>] [--only <language>,...] [--rows <row>,...]\n");
    exit(2);
}
[$sharp, $folder] = array_map('realpath', $paths);
$rounds = max(1, (int) $options['--rounds']);
$only = explode(',', $options['--only']);
$wanted = array_filter(explode(',', $options['--rows']));

$standard = "{$folder}/go-standard";
$cache = "{$folder}/go-cache";
$environment = ['GOCACHE' => $cache, 'GOFLAGS' => '-mod=mod', 'GOTELEMETRY' => 'off', 'NO_COLOR' => '1'] + getenv();
// A cache of Go's standard library: a build and a test of a program that imports what the app imports.
if (in_array('go', $only, true) && !is_dir($standard)) {
    $seed = "{$folder}/go-seed";
    mkdir($seed);
    file_put_contents("{$seed}/go.mod", "module seed\n\ngo 1.27\n");
    file_put_contents("{$seed}/main.go", "package main\n\nimport (\n\t\"errors\"\n\t\"fmt\"\n\t\"strings\"\n)\n\nfunc main() {\n\tfmt.Println(strings.ToUpper(\"a\"), errors.New(\"b\"))\n}\n");
    file_put_contents("{$seed}/main_test.go", "package main\n\nimport \"testing\"\n\nfunc TestNothing(t *testing.T) {}\n");
    run(['go', 'build', '-o', '/dev/null', '.'], $seed, ['GOCACHE' => $standard] + $environment);
    run(['go', 'test', '.'], $seed, ['GOCACHE' => $standard] + $environment);
}

/** Changes the body of one method of module 25 to a text it never had, so no cache holds it. */
$edit = static function (string $file, string $from) use ($folder): void {
    static $turn = 0;
    $turn++;
    $path = "{$folder}/{$file}";
    $text = file_get_contents($path);
    $changed = preg_replace($from, '${1}' . (1000 + $turn . getmypid() % 1000), $text, 1, $count);
    if ($count !== 1) {
        throw new RuntimeException("{$path} has nothing to edit.");
    }
    file_put_contents($path, $changed);
};
$languages = [
    'sharp' => [
        'folder' => "{$folder}/sharp",
        'build' => [$sharp, 'build'],
        'test' => [$sharp, 'test'],
        'clear' => static function () use ($folder): void {
            clear("{$folder}/sharp/.sharp");
            clear("{$folder}/sharp/bin");
        },
        'edit' => static fn () => $edit('sharp/app/Shop25/Item.sharp', '/(this\.quantity >= )\d+/'),
        'tests' => '/(?:No test to run|Test run with (?:[\d,]+) tests? passed)/',
    ],
    'go' => [
        'folder' => "{$folder}/go",
        'build' => ['go', 'build', '-o', "{$folder}/go-program", '.'],
        'test' => ['go', 'test', './...'],
        'clear' => static function () use ($cache, $standard): void {
            clear($cache);
            run(['cp', '-r', '--reflink=auto', $standard, $cache], '/', getenv());
        },
        'edit' => static fn () => $edit('go/shop25/item.go', '/(i\.Quantity >= )\d+/'),
        'tests' => '/^ok\s/m',
    ],
    'bun' => [
        'folder' => "{$folder}/ts",
        'build' => ['bun', 'build', 'src/main.ts', '--outdir', "{$folder}/ts-out", '--target', 'bun'],
        'test' => ['bun', 'test'],
        'clear' => static fn () => clear("{$folder}/ts-out"),
        'edit' => static fn () => $edit('ts/src/shop25/item.ts', '/(this\.quantity >= )\d+/'),
        'tests' => '/\b\d+ pass\b/',
    ],
];

foreach ($languages as $name => $language) {
    if (!in_array($name, $only, true)) {
        continue;
    }
    $times = [];
    $row = static function (string $row, string $command, ?Closure $before) use ($name, $language, $environment, $rounds, $wanted): void {
        if ($wanted !== [] && !in_array($row, $wanted, true)) {
            return;
        }
        $walls = $processors = [];
        for ($round = 0; $round < $rounds; $round++) {
            $before?->__invoke();
            [$output, $wall, $processor] = run($language[$command], $language['folder'], $environment);
            if ($command === 'test' && preg_match($language['tests'], $output) !== 1) {
                throw new RuntimeException("{$name} ran no test:\n{$output}");
            }
            $walls[] = $wall;
            $processors[] = $processor;
        }
        sort($walls);
        printf("%-6s %-18s %8.1f ms least %8.1f ms median %8.1f ms of processor\n", $name, $row, $walls[0], $walls[intdiv($rounds, 2)], min($processors));
    };
    $row('cold build', 'build', $language['clear']);
    if ($wanted !== [] && !in_array('cold build', $wanted, true)) {
        run($language['build'], $language['folder'], $environment);
    }
    $row('unchanged build', 'build', null);
    $row('edit build', 'build', $language['edit']);
    $row('cold test', 'test', $language['clear']);
    if ($wanted === [] || array_filter($wanted, static fn (string $row): bool => str_ends_with($row, 'test')) !== []) {
        run($language['test'], $language['folder'], $environment);
    }
    $row('unchanged test', 'test', null);
    $row('edit test', 'test', $language['edit']);
}

/** Runs `$command` in `$folder`, and gives what it printed, its wall time and its processor time, both in milliseconds. */
function run(array $command, string $folder, array $environment): array
{
    $before = getrusage(1);
    $start = hrtime(true);
    $process = proc_open($command, [['file', '/dev/null', 'r'], ['pipe', 'w'], ['redirect', 1]], $pipes, $folder, $environment);
    $output = stream_get_contents($pipes[1]);
    fclose($pipes[1]);
    $code = proc_close($process);
    $wall = (hrtime(true) - $start) / 1e6;
    $after = getrusage(1);
    if ($code !== 0) {
        throw new RuntimeException(implode(' ', $command) . " exited with {$code}:\n{$output}");
    }
    $processor = 0.0;
    foreach (['ru_utime', 'ru_stime'] as $kind) {
        $processor += ($after["{$kind}.tv_sec"] - $before["{$kind}.tv_sec"]) * 1e3 + ($after["{$kind}.tv_usec"] - $before["{$kind}.tv_usec"]) / 1e3;
    }

    return [$output, $wall, $processor];
}

/** Deletes `$folder`, which this run's commands wrote. */
function clear(string $folder): void
{
    if (is_dir($folder)) {
        run(['rm', '-rf', $folder], '/', getenv());
    }
}
