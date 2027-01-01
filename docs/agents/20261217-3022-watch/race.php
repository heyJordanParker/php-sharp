<?php
// Starts the engine's I/O thread as SystemLogger with export on does, then counts the sharp-io threads at once and
// again after polling up to 10 s. Prints "<at once> <after polling>".
function io_threads(): int
{
    $count = 0;
    foreach (glob('/proc/self/task/*/comm') as $comm) {
        $count += trim(file_get_contents($comm)) === 'sharp-io' ? 1 : 0;
    }
    return $count;
}
Sharp\Internal\configureLogExport('http://127.0.0.1:9/v1/logs', '', 'shop');
Sharp\Internal\exportLog('x');
$now = io_threads();
$until = hrtime(true) + 10_000_000_000;
while (io_threads() !== 1 && hrtime(true) < $until) {
    usleep(1000);
}
echo $now, ' ', io_threads(), "\n";
