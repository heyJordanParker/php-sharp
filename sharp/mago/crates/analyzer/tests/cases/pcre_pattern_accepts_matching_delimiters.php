<?php

function accepted(): void {
    echo preg_match('/^[a-fA-F0-9]*$/', 'x');
    echo preg_match('//', 'x');
    echo preg_match('#foo#i', 'x');
    echo preg_match('+foo+', 'x');
    echo preg_match('{a{2}}', 'x');
    echo preg_match('[a[b]c]', 'x');
    echo preg_match('(a(b)c)', 'x');
    echo preg_match('<a<b>c>', 'x');
    echo preg_match('}foo}', 'x');
    echo preg_match(']foo]', 'x');
    echo preg_match(')foo)', 'x');
    echo preg_match('>foo>', 'x');
    echo preg_match(' /foo/', 'x');
    echo preg_match('/a\/b/', 'x');
    echo preg_match('/a\\\\/i', 'x');
    echo preg_match('{a\}b}', 'x');
    echo preg_match('{a\{b}', 'x');
    echo preg_match_all('/foo/', 'x');
    echo preg_match('/[a/', 'x');
    echo preg_match('/foo/z', 'x');
    echo preg_match('{[}]}', 'x');
}
