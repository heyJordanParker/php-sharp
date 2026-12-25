--TEST--
A Duration gives each whole unit toward zero, and its text reads a day as 24 hours
--FILE--
<?php
require __DIR__ . '/Container.inc';

$root = container_project('duration-units');
$negative = Sharp\Time\Duration::parse('-PT1H30M0.9999S')->unwrap();
echo json_encode([$negative->hours, $negative->minutes, $negative->seconds, $negative->milliseconds]), "\n";
echo Sharp\Time\Duration::parse('P1DT1H')->unwrap()->toString(), "\n";
remove_project($root);
?>
--EXPECT--
[-1,-90,-5400,-5400999]
PT25H
