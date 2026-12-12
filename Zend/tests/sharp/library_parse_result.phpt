--TEST--
Every standard library member that reads outside input gives a Result: an Err with a ParseError for malformed input, and Ok with the value for good input
--FILE--
<?php
require __DIR__ . '/vendor/autoload.php'; require_once __DIR__ . '/harness/Reach.inc';

use Demo\ParseResults;

echo \Demo\Reach::stat(\Demo\ParseResults::class, 'jsonValue', ['items' => [1, 'two', null], 'total' => 2.5]), "\n";
echo \Demo\Reach::stat(\Demo\ParseResults::class, 'jsonValue', ['items' => [1, NAN]]), "\n";
echo \Demo\Reach::stat(\Demo\ParseResults::class, 'jsonValue', new stdClass()), "\n";

echo ParseResults::csv('A-1,"Mug, large",12.50'), "\n";
echo ParseResults::csv('a,"b'), "\n";
echo ParseResults::csv('a,b"c'), "\n";
echo ParseResults::csv('"a"b,c'), "\n";

echo ParseResults::timeZone('Europe/Sofia'), "\n";
echo ParseResults::timeZone('Nowhere/City'), "\n";
echo ParseResults::timeZone('CET'), "\n";

echo ParseResults::base64('aGk=', false), "\n";
echo ParseResults::base64('a*k=', false), "\n";
echo ParseResults::base64('-_8', true), "\n";
echo ParseResults::base64('+/8', true), "\n";

echo ParseResults::hex('0aff'), "\n";
echo ParseResults::hex('zz'), "\n";

echo ParseResults::serialized(serialize(['tea' => 2])), "\n";
echo ParseResults::serialized(serialize(null)), "\n";
echo ParseResults::serialized('not serialized'), "\n";
echo ParseResults::serialized('i:5;i:6;'), "\n";
?>
--EXPECT--
Ok: {"items":[1,"two",null],"total":2.5}
Err: ["items"][1]: `JsonValue.parse` reads a value JSON can hold: null, a bool, an int, a finite float, a string, or a List or Map of them, and this one holds NAN.
Err: `JsonValue.parse` reads a value JSON can hold: null, a bool, an int, a finite float, a string, or a List or Map of them, and this one holds stdClass.
Ok: ["A-1","Mug, large","12.50"]
Err: `string.parseCsv` reads one CSV record, such as "a,\"b, c\"", and "a,"b" is not one.
Err: `string.parseCsv` reads one CSV record, such as "a,\"b, c\"", and "a,b"c" is not one.
Err: `string.parseCsv` reads one CSV record, such as "a,\"b, c\"", and ""a"b,c" is not one.
Ok: Europe/Sofia
Err: `TimeZone.parse` takes a name from the time zone database, such as "Europe/Sofia", or an offset from -18:00 to +18:00, such as "+03:00", and "Nowhere/City" is neither.
Err: `TimeZone.parse` takes a zone with the time zone database's rules, and PHP reads "CET" as a fixed abbreviation without them. Name the region instead, such as "Europe/Brussels".
Ok: 6869
Err: `Base64.decode` reads base64 text, such as "aGk=", and the text is not.
Ok: fbff
Err: `Base64.decode` reads URL-safe base64 text, such as "aGk", and the text is not.
Ok: Cv8=
Err: `Hex.decode` reads hexadecimal text of even length, such as "0aff", and the text is not.
Ok: {"tea":2}
Ok: null
Err: `Serialized.decode` reads one value of PHP's serialized text, such as "i:5;", and the text is not one.
Err: `Serialized.decode` reads one value of PHP's serialized text, such as "i:5;", and the text is not one.
