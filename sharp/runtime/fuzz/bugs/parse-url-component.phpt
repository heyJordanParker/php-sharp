--TEST--
parse_url() refuses a component below -1
--FILE--
<?php
try {
    var_dump(parse_url("http://a/b", -2));
} catch (ValueError $e) {
    echo $e->getMessage(), "\n";
}
?>
--EXPECT--
array(3) {
  ["scheme"]=>
  string(4) "http"
  ["host"]=>
  string(1) "a"
  ["path"]=>
  string(2) "/b"
}
