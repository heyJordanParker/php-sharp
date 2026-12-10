<?php

function refused(): void {
    // @mago-expect analysis:invalid-argument(5)
    echo preg_match('', 'x');
    echo preg_match(' ', 'x');
    echo preg_match('foo', 'x');
    echo preg_match('1foo1', 'x');
    echo preg_match('\\foo\\', 'x');
}
