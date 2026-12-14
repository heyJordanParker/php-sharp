--TEST--
mago compile refuses a module that binds List<Migration>, naming the module and the folder whose classes the compiler binds
--FILE--
<?php
require __DIR__ . '/program.inc';

try {
    program_project('migrations-list-bound', 'vendor', [
        'app/Module.sharp' => <<<'SHARP'
            namespace App;

            import Sharp.Data.Migration;

            module
            {
                singleton List<Migration> = [];
            }
            SHARP,
    ]);
    echo "compiled\n";
} catch (RuntimeException $e) {
    foreach (preg_grep('/project-shape/', explode("\n", $e->getMessage())) as $line) {
        echo preg_replace('/^\S+:\d+:\d+:/', '', $line), "\n";
    }
}
?>
--EXPECT--
error - project-shape: `app/Module.sharp` binds List<Migration>. The migrations are the classes in app/Migrations/, in name order.
