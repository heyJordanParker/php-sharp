--TEST--
The optimizer inlines a generic method whose body never reads its type arguments, as `one<T>() => 1` inlines into `reads<T>()`
--FILE--
<?php
// Opcache's dump after optimization at every level prints each op array. Inlined, the call is a QM_ASSIGN of 1.
$dump = shell_exec(escapeshellarg(getenv('TEST_PHP_EXECUTABLE'))
    . ' -n -d opcache.enable_cli=1 -d opcache.optimization_level=-1 -d opcache.opt_debug_level=0x20000 -l '
    . escapeshellarg(__DIR__ . '/TypeArgumentsCalls/Repository.sharp') . ' 2>&1');
preg_match('/^Calls\\\\Repository::reads:\n.*?\n\n/ms', $dump, $reads);
foreach (explode("\n", $reads[0] ?? '') as $line) {
    if (preg_match('/^\d{4} /', $line)) {
        echo $line, "\n";
    }
}
?>
--EXPECT--
0000 CV0($) = SHARP_RECV_TYPE_ARGS string("Any?")
0001 T1 = SHARP_TYPE_ARGS CV0($) string("#0")
0002 V1 = QM_ASSIGN int(1)
0003 RETURN V1
