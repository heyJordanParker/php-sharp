--TEST--
A string gives its UTF-8 bytes, which read back as text with U+FFFD for each byte sequence that is not UTF-8, trims the characters it is given, Json.encode takes its switches, Json.parse compares by structure, and a string-backed enum case gives its value, and no other name becomes one
--FILE--
<?php
require __DIR__ . '/vendor/autoload.php'; require_once __DIR__ . '/harness/Reach.php';

use Payloads\Report;
use Payloads\SortColumn;

echo json_encode(\Payloads\Reach::stat(\Payloads\Report::class, 'bytes'), JSON_UNESCAPED_UNICODE), "\n";
foreach ([[0, 9], [3, 2], [-1, 2]] as [$start, $end]) {
    try {
        Report::byteRange($start, $end);
    } catch (LogicException|ValueError $e) {
        echo get_class($e), ": ", $e->getMessage(), "\n";
    }
}
echo json_encode(Report::trims(), JSON_UNESCAPED_UNICODE | JSON_UNESCAPED_SLASHES), "\n";
foreach (Report::encodings() as $encoded) {
    echo $encoded, "\n";
}
var_dump(Report::comparisons());
var_dump(\Payloads\Reach::stat(\Payloads\Report::class, 'value', '{"a":[1,2]}'));
echo Report::column(SortColumn::CreatedAt), "\n";
try {
    Report::column(SortColumn::from('name; drop table orders'));
} catch (ValueError $e) {
    echo get_class($e), ": ", $e->getMessage(), "\n";
}
?>
--EXPECT--
[5,6,[195,169,99,111,108,101],"é","cole",[192,168,0,1],16,[],"�"]
Sharp\ArgumentOutOfRangeException: `slice` takes a range inside the bytes, and the range is outside it.
Sharp\ArgumentOutOfRangeException: `slice` takes a range inside the bytes, and the range is outside it.
Sharp\ArgumentOutOfRangeException: `slice` takes a range inside the bytes, and the range is outside it.
["sku","sku","sku--","/path","-a-","a"]
{"url":"https://example.com/a","name":"école","total":1.0}
{"url":"https:\/\/example.com\/a","name":"\u00e9cole","total":1}
{"url":"https://example.com/a","name":"école","total":1}
{"url":"https:\/\/example.com\/a","name":"école","total":1.0}
{"a":[1,2.5,null]}
array(10) {
  [0]=>
  bool(true)
  [1]=>
  bool(true)
  [2]=>
  bool(false)
  [3]=>
  bool(true)
  [4]=>
  bool(false)
  [5]=>
  bool(false)
  [6]=>
  bool(true)
  [7]=>
  bool(false)
  [8]=>
  bool(true)
  [9]=>
  bool(false)
}
array(1) {
  ["a"]=>
  array(2) {
    [0]=>
    int(1)
    [1]=>
    int(2)
  }
}
created_at
ValueError: "name; drop table orders" is not a valid backing value for enum Payloads\SortColumn
