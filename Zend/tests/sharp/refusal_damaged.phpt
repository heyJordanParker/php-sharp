--TEST--
The engine refuses a compiled file whose length or offsets disagree with its header, or whose code it can't restore, as not compiled, and one compiled by another build as that
--EXTENSIONS--
zend_test
--FILE--
<?php
require __DIR__ . '/refusal_damaged.inc';
?>
--EXPECT--
one byte too long: CompileError: Shop.sharp isn't compiled. Run vendor/bin/mago compile.
one byte too short: CompileError: Shop.sharp isn't compiled. Run vendor/bin/mago compile.
shorter than a header: CompileError: Shop.sharp isn't compiled. Run vendor/bin/mago compile.
a library version past the texts: CompileError: Shop.sharp isn't compiled. Run vendor/bin/mago compile.
the code of another engine build: CompileError: Shop.sharp was compiled for a different PHP# engine. Install the mago-sharp release that matches this engine.
a count of `extern` lines past the code: CompileError: Shop.sharp isn't compiled. Run vendor/bin/mago compile.
a stored script past the code: CompileError: Shop.sharp isn't compiled. Run vendor/bin/mago compile.
a stored script that is none: CompileError: Shop.sharp isn't compiled. Run vendor/bin/mago compile.
the file as mago wrote it: ran
