--TEST--
Date refuses a year its text cannot hold, and parse reads back a DateTime of a zone whose offset has seconds
--FILE--
<?php
require __DIR__ . '/Container.inc';

$root = container_project('date-text');
foreach ([-1, 0, 9999, 10000] as $year) {
    try {
        $text = (new Sharp\Time\Date($year, 1, 1))->toString();
        echo Sharp\Time\Date::parse($text)->ok()?->year, "\n";
    } catch (Sharp\ArgumentException $refused) {
        echo $refused->getMessage(), "\n";
    }
}
$sofia = Sharp\Time\TimeZone::parse('Europe/Sofia')->unwrap();
$old = new Sharp\Time\DateTime(new Sharp\Time\Instant(-3029529600, 0), $sofia);
$read = Sharp\Time\DateTime::parse($old->toString())->ok();
echo $old->toString(), ' ', var_export($read !== null && $read->instant->epochSeconds === -3029529600, true), "\n";
// An offset the zone does not have then is refused.
var_dump(Sharp\Time\DateTime::parse('1873-12-31T01:33:16+02:00[Europe/Sofia]')->ok());
remove_project($root);
?>
--EXPECT--
`Date` takes a year from 0 to 9999, which its text holds, and -1 is not one.
0
9999
`Date` takes a year from 0 to 9999, which its text holds, and 10000 is not one.
1873-12-31T01:33:16+01:33[Europe/Sofia] true
NULL
