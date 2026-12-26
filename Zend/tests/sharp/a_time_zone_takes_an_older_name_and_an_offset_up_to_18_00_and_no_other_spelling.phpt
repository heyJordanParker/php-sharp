--TEST--
A TimeZone takes a current or an older name of the database, written exactly, and an offset up to 18:00 either way
--FILE--
<?php
require __DIR__ . '/Container.inc';

$root = container_project('time-zone-names');
foreach (['Europe/Kyiv', 'Europe/Kiev', 'europe/kyiv', '+18:00', '-18:00', '+18:01', '+3:00'] as $name) {
    echo $name, ' ', var_export(Sharp\Time\TimeZone::parse($name)->ok() !== null, true), "\n";
}
remove_project($root);
?>
--EXPECT--
Europe/Kyiv true
Europe/Kiev true
europe/kyiv false
+18:00 true
-18:00 true
+18:01 false
+3:00 false
