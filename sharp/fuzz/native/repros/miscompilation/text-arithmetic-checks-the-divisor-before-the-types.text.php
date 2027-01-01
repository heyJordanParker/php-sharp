<?php
try {
    $one = 'z';
    $other = null;
    echo $one / $other;
} catch (\Throwable $error) {
    echo $error::class, "\n";
}
try {
    $one = '';
    $other = 0.5;
    echo $one % $other;
} catch (\Throwable $error) {
    echo $error::class, "\n";
}
