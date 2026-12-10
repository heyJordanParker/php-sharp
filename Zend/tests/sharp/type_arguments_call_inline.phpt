--TEST--
The optimizer never inlines a generic method that reads its type arguments, as `reads<T>()` passes them on to `one<T>()`
--FILE--
<?php
// Opcache's dump after optimization at every level prints each op array. Inlined, the call would be a QM_ASSIGN of 1.
$dump = shell_exec(escapeshellarg(getenv('TEST_PHP_EXECUTABLE'))
    . ' -n -d opcache.enable_cli=1 -d opcache.optimization_level=-1 -d opcache.opt_debug_level=0x20000 -l '
    . escapeshellarg(__DIR__ . '/TypeArgumentsCalls/Repository.sharp') . ' 2>&1');
preg_match('/^Calls\\\\Repository::called:\n.*?\n\n/ms', $dump, $called);
foreach (explode("\n", $called[0] ?? '') as $line) {
    if (preg_match('/^\d{4} /', $line)) {
        echo $line, "\n";
    }
}
preg_match('/^Calls\\\\Repository::reads:\n.*?\n\n/ms', $dump, $reads);
foreach (explode("\n", $reads[0] ?? '') as $line) {
    if (preg_match('/^\d{4} .*SHARP_RECV_TYPE_ARGS/', $line)) {
        echo $line, "\n";
    }
}
?>
--EXPECT--
0000 INIT_STATIC_METHOD_CALL 0 string("Calls\\Repository") string("reads")
0001 T1 = SHARP_TYPE_ARGS string("App.Order")
0002 V0 = DO_UCALL T1
0003 RETURN V0
0000 CV0($) = SHARP_RECV_TYPE_ARGS string("Any?")
