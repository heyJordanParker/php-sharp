<?php

declare(strict_types=1);

// Writes sapi/http/text-order-<architecture>.txt: the functions php-http runs, request functions first and start-up-only functions after,
// as the linker's --symbol-ordering-file reads them. A Rust symbol carries a hash that changes with the source, and a
// function the compiler outlines carries a number that changes with the compiler, so the list leaves both out. Usage: php benchmark/text-order.php <start-up run> <whole run> <symbols> > sapi/http/text-order-<architecture>.txt,
// the two folders of callgrind files benchmark/text-order.sh leaves, a file for each process php-http ran, and the names php-http defines, one a line: a function of a shared
// library is no place in php-http.

function ran(string $path): array
{
    $names = [];
    $cost = [];
    $current = null;
    $callee = false;
    foreach (file($path, FILE_IGNORE_NEW_LINES) as $line) {
        if (preg_match('/^c?fn=\((\d+)\)(?: (.*))?$/', $line, $match)) {
            if (($match[2] ?? '') !== '') {
                $names[$match[1]] = $match[2];
            }
            if (str_starts_with($line, 'fn=')) {
                $current = $match[1];
            }
            continue;
        }
        if (str_starts_with($line, 'calls=')) {
            $callee = true;
            continue;
        }
        if (preg_match('/^[0-9+*-]/', $line) === 1) {
            if ($callee) {
                $callee = false;
            } elseif ($current !== null) {
                $columns = preg_split('/\s+/', $line);
                $cost[$current] = ($cost[$current] ?? 0) + (int) ($columns[1] ?? 0);
            }
        }
    }
    $ran = [];
    foreach ($cost as $id => $instructions) {
        if ($instructions > 0) {
            $ran[$names[$id] ?? $id] = $instructions;
        }
    }

    return $ran;
}

/** Each function's instructions across every process's file in `$folder`. */
function ran_in(string $folder): array
{
    $ran = [];
    foreach (glob($folder . '/cg.out.*') as $path) {
        foreach (ran($path) as $name => $instructions) {
            $ran[$name] = ($ran[$name] ?? 0) + $instructions;
        }
    }

    return $ran;
}

function symbol(string $name): ?string
{
    $name = preg_replace("/'\\d+$/", '', $name);

    if (preg_match('/17h[0-9a-f]{16}E$|^_R|^OUTLINED_FUNCTION_/', $name) === 1) {
        return null;
    }

    return preg_match('/^[A-Za-z_$.][A-Za-z0-9_$.]*$/', $name) === 1 ? $name : null;
}

[, $startup, $whole, $defined] = $argv;
$defined = array_flip(file($defined, FILE_IGNORE_NEW_LINES));
$started = ran_in($startup);
$request = [];
foreach (ran_in($whole) as $name => $instructions) {
    $request[$name] = $instructions - ($started[$name] ?? 0);
}
arsort($request);
$request = array_filter($request, static fn (int $instructions): bool => $instructions > 0);
$later = $started + ran_in($whole);
$order = [];
foreach ([array_keys($request), array_keys($later)] as $names) {
    foreach ($names as $name) {
        $symbol = symbol((string) $name);
        if ($symbol !== null && isset($defined[$symbol])) {
            $order[$symbol] = true;
        }
    }
}
echo implode("\n", array_keys($order)), "\n";
