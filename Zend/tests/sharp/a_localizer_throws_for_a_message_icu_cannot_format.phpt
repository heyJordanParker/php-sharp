--TEST--
A localizer throws for a message ICU cannot format, and names its key
--EXTENSIONS--
intl
--FILE--
<?php
require __DIR__ . '/Container.inc';

use Sharp\Globalization\Localizer;
use Sharp\Net\HttpMethod;
use Sharp\Net\HttpRequest;

$root = container_project('localizer-50');
$localizer = new Localizer(['en' => ['broken' => '{count, plural,']], ['en'], 'en');
try {
    $localizer->text('en', 'broken', ['count' => 1]);
} catch (Sharp\ArgumentException $refused) {
    echo $refused->getMessage(), "\n";
}
remove_project($root);
?>
--EXPECT--
Localizer.text: the message "broken" can't be formatted
