<?php

function refused(): void {
    // @mago-expect analysis:invalid-argument(12)
    echo preg_match('^[a-fA-F0-9]*$/', 'x');
    echo preg_match('/foo', 'x');
    echo preg_match('/', 'x');
    echo preg_match('/foo\\', 'x');
    echo preg_match('/foo\/', 'x');
    echo preg_match('{foo]', 'x');
    echo preg_match('{a{2}', 'x');
    echo preg_match('[foo', 'x');
    echo preg_match('(foo', 'x');
    echo preg_match('<foo', 'x');
    echo preg_match('{[{]}', 'x');
    echo preg_match_all('/foo', 'x');
}
