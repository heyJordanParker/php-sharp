--TEST--
A backtrace taken inside a PHP# collection member's lambda shows the engine function's frame without an object
--FILE--
<?php
require __DIR__ . '/vendor/autoload.php';

// Plain PHP keeps every frame it got, and uses any object in them after the call ended.
function show(array $frames): void
{
    foreach ($frames as $frame) {
        echo $frame['class'] ?? '', $frame['type'] ?? '', $frame['function'], ': ',
            isset($frame['object']) ? get_class($frame['object']) : 'no object', "\n";
    }
}

try {
    Demo\Inspection::look([1, 2]);
} catch (RuntimeException $thrown) {
    show($thrown->getTrace());
}

$fiber = new Fiber(fn () => Demo\Inspection::pause([3, 4], fn () => Fiber::suspend()));
$fiber->start();
$frames = (new ReflectionFiber($fiber))->getTrace(DEBUG_BACKTRACE_PROVIDE_OBJECT);
$fiber->resume();
$fiber->resume();
echo implode(",", $fiber->getReturn()), "\n";
show($frames);
?>
--EXPECTF--
Demo\Inspection::{closure:Demo\Inspection::look():10}: no object
Sharp\Internal\filter: no object
Demo\Inspection::look: no object
3,4
Fiber::suspend: no object
{closure:{closure:%slambda_backtrace.php:%d}:%d}: no object
Demo\Inspection::paused: no object
Demo\Inspection::{closure:Demo\Inspection::pause():17}: no object
Sharp\Internal\filter: no object
Demo\Inspection::pause: no object
{closure:%slambda_backtrace.php:%d}: no object
