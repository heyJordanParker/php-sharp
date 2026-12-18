--TEST--
A compiled project moved to another folder runs there: Position.current() gives the new folder's file and directory, and an uncaught exception names the new folder's file
--EXTENSIONS--
zend_test
--FILE--
<?php
require __DIR__ . '/project.inc';

const WHERE = <<<'SHARP'
namespace Moved;

import DomainException;

extern DomainException uses none;

public class Where
{
    public static Position here() => Position.current();

    public static void fail()
    {
        throw new DomainException("moved");
    }
}

SHARP;

$root = compile_project('moved-from', ['Where.sharp' => WHERE]);
$moved = dirname($root) . '/sharp-test-moved-to-' . getmypid();
remove_project($moved);
rename($root, $moved);
clearstatcache(true);

$code = 'require ' . var_export("$moved/Where.sharp", true) . ';'
    . '$position = Moved\Where::here(); echo $position->file, "\n", $position->directory, "\n";'
    . 'try { Moved\Where::fail(); } catch (DomainException $e) { echo $e->getFile(), "\n"; }'
    . 'echo (new ReflectionClass(Moved\Where::class))->getFileName(), "\n";';
echo str_replace($moved, '<project>', shell_exec(escapeshellarg(getenv('TEST_PHP_EXECUTABLE')) . ' -n -r ' . escapeshellarg($code)));
remove_project($moved);
?>
--EXPECT--
<project>/Where.sharp
<project>
<project>/Where.sharp
<project>/Where.sharp
