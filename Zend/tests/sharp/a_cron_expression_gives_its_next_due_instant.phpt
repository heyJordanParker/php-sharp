--TEST--
Cron.parse reads a five-field cron expression, and Cron.next gives its next due instant in a zone: a daily 02:30 in Europe/Berlin is due at the change's instant on the day its time is skipped, once at the earlier instant on the day its time repeats, and */30 is due at both instants of each repeated half hour. A bad field is an Err whose key names the field
--FILE--
<?php
require __DIR__ . '/Container.inc';

$root = container_project('cron-next', []);

$zone = new Sharp\Time\TimeZone('Europe/Berlin');

function due(string $expression, Sharp\Time\TimeZone $zone, string $after, int $count = 1): void
{
    $cron = Sharp\Jobs\Cron::parse($expression)->unwrap();
    $at = Sharp\Time\Instant::parse($after)->unwrap();
    $lines = [];
    for ($i = 0; $i < $count; $i++) {
        $at = $cron->next($at, $zone);
        $lines[] = $at === null ? 'null' : $at->toString();
    }
    echo $expression, ' after ', $after, ': ', implode(' ', $lines), "\n";
}

due('30 2 * * *', $zone, '2026-03-29T00:00:00Z');
due('30 2 * * *', $zone, '2026-10-25T00:00:00Z');
due('30 2 * * *', $zone, '2026-10-25T00:30:00Z');
due('*/30 * * * *', $zone, '2026-10-24T23:59:00Z', 4);
due('0 9 * * 1-5', $zone, '2026-12-11T09:00:00Z', 3);
due('0 0 1,15 * *', $zone, '2026-12-12T00:00:00Z', 3);
due('0 0 13 * 5', $zone, '2026-12-12T00:00:00Z', 3);
due('0 0 30 2 *', $zone, '2026-12-12T00:00:00Z');

foreach (['61 * * * *', '* 24 * * *', '* * 0 * *', '* * * 13 *', '* * * * 7', '*/0 * * * *', '5-2 * * * *', '* * * JAN *', '@daily'] as $text) {
    $result = Sharp\Jobs\Cron::parse($text);
    echo $text, ' -> ', $result instanceof Sharp\Result\Err ? implode(',', array_map(fn ($key) => $key === '' ? 'expression' : $key, array_keys($result->error->fields))) : 'ok', "\n";
}
remove_project($root);
?>
--EXPECT--
30 2 * * * after 2026-03-29T00:00:00Z: 2026-03-29T01:00:00Z
30 2 * * * after 2026-10-25T00:00:00Z: 2026-10-25T00:30:00Z
30 2 * * * after 2026-10-25T00:30:00Z: 2026-10-26T01:30:00Z
*/30 * * * * after 2026-10-24T23:59:00Z: 2026-10-25T00:00:00Z 2026-10-25T00:30:00Z 2026-10-25T01:00:00Z 2026-10-25T01:30:00Z
0 9 * * 1-5 after 2026-12-11T09:00:00Z: 2026-12-14T08:00:00Z 2026-12-15T08:00:00Z 2026-12-16T08:00:00Z
0 0 1,15 * * after 2026-12-12T00:00:00Z: 2026-12-14T23:00:00Z 2026-12-31T23:00:00Z 2027-01-14T23:00:00Z
0 0 13 * 5 after 2026-12-12T00:00:00Z: 2026-12-12T23:00:00Z 2026-12-17T23:00:00Z 2026-12-24T23:00:00Z
0 0 30 2 * after 2026-12-12T00:00:00Z: null
61 * * * * -> minute
* 24 * * * -> hour
* * 0 * * -> dayOfMonth
* * * 13 * -> month
* * * * 7 -> dayOfWeek
*/0 * * * * -> minute
5-2 * * * * -> minute
* * * JAN * -> month
@daily -> expression
