<?php
try {
    $list = 'abc';
    $at = [1];
    var_dump(isset($list[$at]));
} catch (\Throwable $error) {
    echo $error::class, "\n";
}
