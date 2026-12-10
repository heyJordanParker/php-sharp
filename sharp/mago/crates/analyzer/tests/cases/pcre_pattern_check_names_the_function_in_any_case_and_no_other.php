<?php

namespace Shop;

function preg_match_not(string $pattern, string $subject): int {
    return 0;
}

function preg_match(string $pattern, string $subject): int {
    return 0;
}

function run(): void {
    // @mago-expect analysis:invalid-argument
    echo \PREG_MATCH('foo', 'x');
    echo preg_match_not('foo', 'x');
    echo preg_match('foo', 'x');
}
