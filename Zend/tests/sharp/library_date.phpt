--TEST--
A plain PHP date crosses into PHP#'s Instant and DateTime and back, and a zone abbreviation is refused
--INI--
date.timezone=America/New_York
--FILE--
<?php
require __DIR__ . '/vendor/autoload.php';

use Demo\DateCalls;

echo "PHP dates\n";
var_dump(DateCalls::phpZoned('2026-10-22 21:30:00', 'Europe/Sofia'), DateCalls::phpInstant('2026-10-22 21:30:00', 'Europe/Sofia'));
var_dump(DateCalls::phpZoned('2026-10-22 18:30:00', '+00:00'), DateCalls::phpInstant('2026-10-22 21:30:00', '+03:00'), DateCalls::mutablePhpZoned('1969-12-31 23:59:59.5', 'UTC'));
var_dump(DateCalls::phpZoned('2026-10-22 21:30:00', '+03:00'), DateCalls::phpZoned('2026-01-22 12:00:00', 'Europe/London'));
var_dump(DateCalls::zonedCrossedBack('2026-10-22T21:30:00+03:00[Europe/Sofia]'), DateCalls::zonedCrossedBack('2026-10-22T21:30:00.123456789+03:00[Europe/Sofia]'));
var_dump(DateCalls::instantCrossedBack('2026-10-22T18:30:00Z'), DateCalls::instantCrossedBack('1969-12-31T23:59:59.5Z'));
foreach ([
    Sharp\Interop\PhpDateTimes::toPhpDateTime(Sharp\Time\DateTime::parse('2026-10-22T21:30:00.25+03:00[Europe/Sofia]')->unwrap()),
    Sharp\Interop\PhpDates::toPhpDateTime(Sharp\Time\Instant::parse('2026-10-22T18:30:00Z')->unwrap()),
] as $php) {
    echo get_class($php), ' ', $php->format('Y-m-d H:i:s.u e P'), "\n";
}

echo "Refused\n";
foreach ([
    fn () => DateCalls::phpZoned('2026-10-22 21:30:00', 'EEST'),
] as $refused) {
    try {
        $refused();
    } catch (ValueError|LogicException $error) {
        echo get_class($error), ': ', $error->getMessage(), "\n";
    }
}
?>
--EXPECT--
PHP dates
string(39) "2026-10-22T21:30:00+03:00[Europe/Sofia]"
string(20) "2026-10-22T18:30:00Z"
string(30) "2026-10-22T18:30:00+00:00[UTC]"
string(20) "2026-10-22T18:30:00Z"
string(34) "1969-12-31T23:59:59.500+00:00[UTC]"
string(33) "2026-10-22T21:30:00+03:00[+03:00]"
string(40) "2026-01-22T12:00:00+00:00[Europe/London]"
string(39) "2026-10-22T21:30:00+03:00[Europe/Sofia]"
string(46) "2026-10-22T21:30:00.123456+03:00[Europe/Sofia]"
string(20) "2026-10-22T18:30:00Z"
string(24) "1969-12-31T23:59:59.500Z"
DateTimeImmutable 2026-10-22 21:30:00.250000 Europe/Sofia +03:00
DateTimeImmutable 2026-10-22 18:30:00.000000 UTC +00:00
Refused
Sharp\ArgumentException: `toDateTime` needs a zone such as "Europe/Sofia" or an offset such as "+03:00", and "EEST" is an abbreviation, not a zone of the time zone database. `toInstant()` keeps the instant without a zone.
