<?php
try {
    $zero = 0;
    echo 1 % $zero;
} catch (\Throwable $error) {
    echo $error::class, "\n";
}
try {
    $one = 1;
    $one[1] = 2;
} catch (\Throwable $error) {
    echo $error::class, "\n";
}