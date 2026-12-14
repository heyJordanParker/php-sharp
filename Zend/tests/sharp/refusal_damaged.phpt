--TEST--
The engine refuses a compiled file whose length or offsets disagree with its header, or whose tree it can't translate, as not compiled
--EXTENSIONS--
zend_test
--FILE--
<?php
require __DIR__ . '/refusal_damaged.inc';
?>
--EXPECT--
one byte too long: CompileError: Shop.sharp isn't compiled. Run vendor/bin/sharp build.
one byte too short: CompileError: Shop.sharp isn't compiled. Run vendor/bin/sharp build.
shorter than a header: CompileError: Shop.sharp isn't compiled. Run vendor/bin/sharp build.
a root past the nodes: CompileError: Shop.sharp isn't compiled. Run vendor/bin/sharp build.
a library version past the texts: CompileError: Shop.sharp isn't compiled. Run vendor/bin/sharp build.
a child past the nodes: CompileError: Shop.sharp isn't compiled. Run vendor/bin/sharp build.
a text past the texts: CompileError: Shop.sharp isn't compiled. Run vendor/bin/sharp build.
a kind php-src does not declare: CompileError: Shop.sharp isn't compiled. Run vendor/bin/sharp build.
a return with two children: CompileError: Shop.sharp isn't compiled. Run vendor/bin/sharp build.
a statement list that holds itself: CompileError: Shop.sharp isn't compiled. Run vendor/bin/sharp build.
a statement two places hold: CompileError: Shop.sharp isn't compiled. Run vendor/bin/sharp build.
a value tag past SHARP_STRING: CompileError: Shop.sharp isn't compiled. Run vendor/bin/sharp build.
the file as mago wrote it: ran
