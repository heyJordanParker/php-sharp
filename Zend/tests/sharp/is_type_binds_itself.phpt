--TEST--
A type test that binds a variable to itself runs no assignment, and tests the variable the way it tests one it binds
--FILE--
<?php
// Opcache's dump after optimization at every level prints each op array.
$dump = shell_exec(escapeshellarg(getenv('TEST_PHP_EXECUTABLE'))
    . ' -n -d opcache.enable_cli=1 -d opcache.optimization_level=-1 -d opcache.opt_debug_level=0x20000 -l '
    . escapeshellarg(__DIR__ . '/TypeArgumentsCalls/Repository.sharp') . ' 2>&1');
preg_match('/^Calls\\\\Repository::declared:\n.*?\n\n/ms', $dump, $declared);
foreach (explode("\n", $declared[0] ?? '') as $line) {
    if (preg_match('/^\d{4} /', $line)) {
        echo $line, "\n";
    }
}
?>
--EXPECT--
0000 CV0($type) = RECV 1
0001 T2 = SHARP_TYPE_ARGS string("Class<Object>")
0002 T1 = SHARP_IS_TYPE CV0($type) T2
0003 JMPZ T1 0006
0004 T1 = QM_ASSIGN CV0($type)
0005 JMP 0007
0006 T1 = QM_ASSIGN null
0007 RETURN T1
