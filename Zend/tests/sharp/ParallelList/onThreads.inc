<?php
function onThreads(int $count, Closure $run): array
{
    do {
        $results = $run($count);
        $count *= 2;
    } while (end($results)[1] === zend_thread_id());

    return $results;
}
