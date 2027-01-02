<?php

// Trial division over 3,000,000 numbers: a loop of int arithmetic and comparisons on values of no declared type, in a
// function called once for each number. sharp/bin/interpreter-speed times it.

function is_prime(int $n): bool
{
    if ($n == 2 || $n == 3) {
        return true;
    }
    if ($n == 1 || $n % 2 == 0 || $n % 3 == 0) {
        return false;
    }
    $i = 5;
    $w = 2;
    while ($i * $i <= $n) {
        if ($n % $i == 0) {
            return false;
        }
        $i += $w;
        $w = 6 - $w;
    }

    return true;
}

$count = 0;
for ($n = 1; $n < 3000000; $n++) {
    if (is_prime($n)) {
        $count++;
    }
}

echo $count, "\n";
