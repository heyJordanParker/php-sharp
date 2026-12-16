<?php

declare(strict_types=1);

// Writes sapi/http/text-order.txt: the functions php-http runs, request functions first and start-up-only functions after,
// as the linker's --symbol-ordering-file reads them. Usage: php benchmark/text-order.php <start-up dump> <load dump>
// <whole-run dump> > sapi/http/text-order.txt, the three callgrind files benchmark/text-order.sh leaves.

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

function symbol(string $name): ?string
{
    $name = preg_replace("/'\\d+$/", '', $name);

    return preg_match('/^[A-Za-z_$.][A-Za-z0-9_$.]*$/', $name) === 1 ? $name : null;
}

[, $startup, $load, $whole] = $argv;
$request = ran($load);
arsort($request);
$later = ran($startup) + ran($whole);
$order = [];
foreach ([array_keys($request), array_keys($later)] as $names) {
    foreach ($names as $name) {
        $symbol = symbol((string) $name);
        if ($symbol !== null) {
            $order[$symbol] = true;
        }
    }
}
echo implode("\n", array_keys($order)), "\n";
