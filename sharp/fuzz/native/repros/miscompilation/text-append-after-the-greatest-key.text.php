<?php
try {
    $list = [PHP_INT_MAX => 1, 2];
    echo count($list), "\n";
} catch (\Throwable $error) {
    echo $error::class, "\n";
}
