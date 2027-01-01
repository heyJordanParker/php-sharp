<?php

declare(strict_types=1);

/*
 * Runs cases on PHP's engine and on the native runtime, and reports each kind of difference once.
 *
 * A case is PHP that returns a value. The cases of one batch run in one process, each caught on its own, and one that
 * ends the process is reported as a crash, with the cases after it run in the next process.
 */

const HEAD = <<<'PHP'
    <?php
    error_reporting(E_ALL);
    set_error_handler(function ($level, $message) { echo '[', $level, ' ', $message, ']'; return true; });
    function by_reference(&$a, $b = null, $c = null) { $a = $b; return true; }
    class Threw { public static $times = 0; }
    function grown($case) {
        $ran = function ($times) use ($case) { for ($turn = 0; $turn < $times; $turn++) { ob_start(); try { $case(); } catch (\Throwable $thrown) { Threw::$times++; } ob_end_clean(); } gc_collect_cycles(); return memory_get_usage(); };
        Threw::$times = 0;
        $ran(100);
        if (Threw::$times > 0) { return [0]; }
        for ($left = 4; $left > 0; $left--) {
            $before = $ran(500);
            $grew = $ran(1000) - $before;
            if ($grew <= 0) { return [0]; }
        }
        return [intdiv($grew, 1000)];
    }
    function c($number, $case) {
        echo "\n\x01#", $number, ' ';
        flush();
        ob_start();
        try {
            $given = $case();
            echo serialize(array_shift($given)), $given === [] ? '' : " \x02" . serialize($given);
        } catch (\Throwable $thrown) {
            echo get_class($thrown), ': ', $thrown->getMessage();
        }
        $said = ob_get_clean();
        echo strlen($said) > 20000 ? substr($said, 0, 20000) . md5($said) : $said;
    }

    PHP;

/** What a program prints for each case of the file, by the case's number, and how the program ended. */
function answers(array $command, string $file, int $seconds): array
{
    $output = "$file.out" . ($command[0] === 'timeout' ? '' : 'x') . getmypid();
    $process = proc_open(
        ['timeout', '-s', 'KILL', (string) $seconds, ...$command, $file],
        [0 => ['file', '/dev/null', 'r'], 1 => ['file', $output, 'w'], 2 => ['file', "$output.err", 'w']],
        $pipes,
        dirname($file),
        ['PATH' => getenv('PATH'), 'TZ' => 'UTC', 'LC_ALL' => 'C', 'NO_COLOR' => '1'],
    );
    $status = proc_close($process);
    $printed = explode("\n\x01#", (string) file_get_contents($output));
    $said = array_shift($printed) . file_get_contents("$output.err");
    unlink($output);
    unlink("$output.err");
    $answers = [];
    foreach ($printed as $one) {
        [$number, $answer] = explode(' ', $one, 2) + [1 => ''];
        $answers[(int) $number] = $answer;
    }

    return [$answers, $status, $said];
}

/**
 * What names a kind of difference: the function, and how each answer reads with its values taken out. A case gives its
 * result, then its arguments as the call left them, which count only where the results are the same.
 */
function kind(string $of, string $wanted, string $given): string
{
    if (str_starts_with($given, 'CRASH')) {
        return substr($given, 0, 8);
    }
    if (!function_exists($of)) {
        // A program prints much, so what follows the first place the two differ names the kind.
        $same = strspn($wanted ^ $given, "\0");
        $from = max((int) strrpos(substr($wanted, 0, $same), '['), (int) strrpos(substr($wanted, 0, $same), ':'), $same - 12, 0);
        $read = static fn (string $answer): string => preg_replace(['/\$\w+/', '/-?\d[\d.eE+-]*/', '/"[^"]*"/'], ['$v', 'N', '""'], substr($answer, $from, $same - $from + 24));

        return $read($wanted) . '|' . $read($given);
    }
    [$one, $of_one] = explode(" \x02", $wanted, 2) + [1 => ''];
    [$two, $of_two] = explode(" \x02", $given, 2) + [1 => ''];
    if ($one === $two) {
        return 'arguments';
    }
    $read = static function (string $answer): string {
        $answer = preg_replace('/"(?:[^"\\\\]|\\\\.)*"/s', '"…"', $answer) ?? $answer;
        $answer = preg_replace('/(^|\])([a-zA-Z]):.*$/s', '$1$2', $answer) ?? $answer;
        $answer = preg_replace('/(\[\d+ [^\]]*\])\1+/', '$1', $answer) ?? $answer;

        return substr(preg_replace('/-?\d[\d.eE+-]*/', 'N', $answer) ?? $answer, 0, 120);
    };

    return $read($one) . '|' . $read($two);
}

/**
 * Compares the cases, `[name, code]` each, and gives each difference as `[name, code, PHP's answer, ours]`.
 */
function differences(array $cases, string $folder, string $head = HEAD, int $seconds = 20, string $memory = '512M'): array
{
    $root = dirname(__DIR__, 3) . '/sharp/build/fuzz';
    $file = "$folder/batch-" . getmypid() . '.php';
    $found = [];
    $left = $cases;
    while ($left !== []) {
        $text = $head;
        foreach ($left as $number => [, $code]) {
            $text .= "c($number, function () { $code });\n";
        }
        file_put_contents($file, $text);
        [$wanted, $ended, $said] = answers([PHP_BINARY, '-n', '-d', "memory_limit=$memory"], $file, $seconds);
        // What ends PHP itself, as its memory limit does, compares with nothing.
        if ($ended !== 0) {
            $last = array_key_last($wanted);
            if ($last === null) {
                // A case that does not compile stands on the line the message names, one line a case.
                preg_match('/ on line (\d+)/', $said, $line) || exit("PHP refused the batch: $said\n$file\n");
                $last = array_keys($left)[$line[1] - 1 - substr_count($head, "\n")] ?? exit("PHP refused the batch: $said\n$file\n");
            }
            unset($left[$last]);
            continue;
        }
        [$given, $ended, $said] = answers(["$root/bin/php"], $file, $seconds);
        foreach ($given as $number => $answer) {
            // A build that links no ICU has none of the functions it answers.
            if (str_contains($answer, 'Call to undefined function')) {
                continue;
            }
            if ($answer !== $wanted[$number] && ($ended === 0 || $number !== array_key_last($given))) {
                $found[] = [$left[$number][0], $left[$number][1], $wanted[$number], $answer];
            }
        }
        if ($ended === 0) {
            break;
        }
        $last = array_key_last($given);
        if ($last === null) {
            preg_match('/ at offset (\d+): ([^\n]*)/', $said, $offset) || exit("The native program refused the batch: $said\n$file\n");
            $last = array_keys($left)[substr_count(substr($text, 0, (int) $offset[1]), "\n") - substr_count($head, "\n")]
                ?? exit("The native program refused the batch: $said\n$file\n");
            // What the lowering of run text refuses is no fault of the runtime.
            global $refused;
            $refused[$offset[2]] = ($refused[$offset[2]] ?? 0) + 1;
            unset($left[$last]);
            continue;
        }
        $found[] = [$left[$last][0], $left[$last][1], $wanted[$last], "CRASH $ended after " . $given[$last] . ' ' . substr($said, -600)];
        $left = array_filter($left, static fn (int $number): bool => $number > $last, ARRAY_FILTER_USE_KEY);
    }
    unlink($file);

    return $found;
}

/** Whether known.tsv names the fault, so a run shows what is new. Each line holds its bug, its functions, and a pattern of the answers. */
function known(string $of, string $wanted, string $given): bool
{
    static $known = null;
    $known ??= array_map(static fn (string $line): array => explode("\t", $line), file(__DIR__ . '/known.tsv', FILE_IGNORE_NEW_LINES));
    foreach ($known as [, $functions, $pattern]) {
        if (preg_match("~^($functions)$~", $of) === 1 && preg_match("~$pattern~s", "$wanted\x03$given") === 1) {
            return true;
        }
    }

    return false;
}

/** Runs rounds of `$make`'s cases until the time is up, and writes each new kind of difference to the folder. */
function rounds(string $name, int $seed, int $seconds, callable $make, string $head = HEAD): void
{
    $folder = dirname(__DIR__, 3) . "/sharp/build/fuzz/found/$name";
    is_dir($folder) || mkdir($folder, 0777, true);
    $until = hrtime(true) + $seconds * 1e9;
    $ran = 0;
    $GLOBALS['refused'] = [];
    $seen = [];
    while (hrtime(true) < $until) {
        mt_srand($seed++);
        $cases = $make();
        $ran += count($cases);
        foreach (differences($cases, $folder, $head, 10, $head === HEAD ? '512M' : '32M') as [$of, $code, $wanted, $given]) {
            if (known($of, $wanted, $given)) {
                continue;
            }
            $key = $of . '|' . kind($of, $wanted, $given);
            $seen[$key] = ($seen[$key] ?? 0) + 1;
            $known = "$folder/" . preg_replace('/\W+/', '_', $of) . '-' . substr(md5($key), 0, 8) . '.txt';
            // The shortest case of a kind shows it best.
            $text = "$of\n$code\nPHP:    $wanted\nnative: $given\n";
            if (str_contains($given, ' answered yet')) {
                $known = "$folder/unanswered-$of.txt";
            }
            if (!is_file($known) || strlen($text) < filesize($known)) {
                file_put_contents($known, $text);
            }
        }
    }
    global $refused;
    arsort($refused);
    echo json_encode($refused), "\n";
    echo "$name: $ran cases up to seed $seed, ", count($seen), " kinds of difference\n";
}
