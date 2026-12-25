--TEST--
A localizer picks the culture the header names first among equal qualities, and never one of quality 0
--EXTENSIONS--
intl
--FILE--
<?php
require __DIR__ . '/Container.inc';

use Sharp\Globalization\Localizer;
use Sharp\Net\HttpMethod;
use Sharp\Net\HttpRequest;

$root = container_project('localizer-79');
$localizer = new Localizer([], ['en', 'fr', 'it'], 'en');
foreach (['it, fr', 'fr;q=0.8, it;q=0.8', 'fr;q=0, it;q=0.1', 'fr;q=0'] as $header) {
    $request = new HttpRequest(HttpMethod::Get, 'http://example.test/', ['Accept-Language' => $header]);
    echo $localizer->culture($request), "\n";
}
remove_project($root);
?>
--EXPECT--
it
fr
it
en
