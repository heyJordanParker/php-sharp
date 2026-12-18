--TEST--
PHP# Localizer reads one JSON file of ICU messages per culture, picks the request's culture from Accept-Language, formats a message with its plural and placeholders, falls back to the fallback culture's message, and refuses a missing message and a missing file
--EXTENSIONS--
intl
--FILE--
<?php
require __DIR__ . '/vendor/autoload.php';

use Sharp\Globalization\Localizer;
use Sharp\IO\SystemFiles;
use Sharp\Net\HttpMethod;
use Sharp\Net\HttpRequest;

function asking(array $headers): HttpRequest
{
    return new HttpRequest(HttpMethod::Get, 'http://example.test/', $headers);
}

$files = new SystemFiles();
$localizer = Sharp\Internal\drive(Localizer::read($files, __DIR__ . '/Localized/lang', ['en', 'fr'], 'en'));

echo $localizer->culture(asking(['Accept-Language' => 'de-DE, fr;q=0.9'])), "\n";
echo $localizer->culture(asking(['accept-language' => 'fr'])), "\n";
echo $localizer->culture(asking([])), "\n";
echo $localizer->culture(asking(['Accept-Language' => 'de-DE'])), "\n";
echo $localizer->culture(asking(['Accept-Language' => 'en;q=0.5, fr;q=0.8'])), "\n";

$swiss = new Localizer(
    ['en' => ['orders' => '{count, plural, one {# order} other {# orders}}'], 'fr_CH' => ['orders' => '{count, plural, one {# order} other {# orders}}']],
    ['en', 'fr_CH'],
    'en',
);
echo $swiss->culture(asking(['Accept-Language' => 'fr-CH'])), "\n";

echo $localizer->text('fr', 'orders', ['count' => 3]), "\n";
echo $localizer->text('fr', 'orders', ['count' => 1]), "\n";
echo $localizer->text('fr', 'greeting'), "\n";

try {
    $localizer->text('fr', 'missing');
} catch (ValueError $e) {
    echo get_class($e), ': ', $e->getMessage(), "\n";
}

try {
    Sharp\Internal\drive(Localizer::read($files, __DIR__ . '/Localized/lang', ['en', 'de'], 'en'));
} catch (RuntimeException $e) {
    echo get_class($e), ': ', str_replace(__DIR__, '%s', $e->getMessage()), "\n";
}
?>
--EXPECT--
fr
fr
en
en
fr
fr_CH
3 orders
1 order
Hello
Sharp\ArgumentOutOfRangeException: Localizer.text: no message "missing" in "fr" or in the fallback "en"
Sharp\IOException: Localizer.read: "%s/Localized/lang/de.json" does not exist
