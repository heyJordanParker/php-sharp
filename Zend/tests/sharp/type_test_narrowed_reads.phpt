--TEST--
A type test that names nothing converts the tested local when it matches where it narrows a later read, so each read the test narrows reads the Map or the Set the type names, a test that fails leaves the local as it was, and a test used as a value leaves it as it was
--FILE--
<?php
require __DIR__ . '/vendor/autoload.php';
require_once __DIR__ . '/harness/Reach.inc';

use TypeTests\Narrowed;

echo 'keys: ', \TypeTests\Reach::stat(\TypeTests\Narrowed::class, 'keys', ['a' => 1]), ', ', \TypeTests\Reach::stat(\TypeTests\Narrowed::class, 'keys', 'x'), "\n";
// The Map test fails on a list of strings and leaves it as it was, so the List test reads the plain array.
echo 'either: ', \TypeTests\Reach::stat(\TypeTests\Narrowed::class, 'either', ['a' => 1, 'b' => 2]), ', ', \TypeTests\Reach::stat(\TypeTests\Narrowed::class, 'either', ['a', 'b', 'c']), ', ', \TypeTests\Reach::stat(\TypeTests\Narrowed::class, 'either', 'x'), "\n";
echo 'matched: ', \TypeTests\Reach::stat(\TypeTests\Narrowed::class, 'matched', ['a' => 1]), ', ', \TypeTests\Reach::stat(\TypeTests\Narrowed::class, 'matched', 'x'), "\n";
var_dump(\TypeTests\Reach::stat(\TypeTests\Narrowed::class, 'holdsTwo', [1, 2]), \TypeTests\Reach::stat(\TypeTests\Narrowed::class, 'holdsTwo', [1]));
var_dump(\TypeTests\Reach::stat(\TypeTests\Narrowed::class, 'onlyA', ['a' => 1], 'a'), \TypeTests\Reach::stat(\TypeTests\Narrowed::class, 'onlyA', ['b' => 1], 'a'));
// Each test in the list is a value, which narrows nothing, so the Map<int, int> test, which an empty list passes, leaves the empty array a plain array the List test passes.
echo 'both: ', json_encode(\TypeTests\Reach::stat(\TypeTests\Narrowed::class, 'both', [])), "\n";
// A test under `!` or `||` in a condition narrows the reads after a failed test, as a guard clause's return leaves them.
echo 'counted: ', \TypeTests\Reach::stat(\TypeTests\Narrowed::class, 'counted', [1, 2]), ', ', \TypeTests\Reach::stat(\TypeTests\Narrowed::class, 'counted', []), "\n";
echo 'keyed: ', \TypeTests\Reach::stat(\TypeTests\Narrowed::class, 'keyed', ['a' => 1]), ', ', \TypeTests\Reach::stat(\TypeTests\Narrowed::class, 'keyed', []), ', ', \TypeTests\Reach::stat(\TypeTests\Narrowed::class, 'keyed', 'x'), "\n";
// The left side of `||` narrows its right side wherever the `||` sits, a returned one too.
var_dump(\TypeTests\Reach::stat(\TypeTests\Narrowed::class, 'missing', ['a' => 1]), \TypeTests\Reach::stat(\TypeTests\Narrowed::class, 'missing', 'x'));
echo 'guarded: ', \TypeTests\Reach::stat(\TypeTests\Narrowed::class, 'guarded', ['a' => 1]), ', ', \TypeTests\Reach::stat(\TypeTests\Narrowed::class, 'guarded', 'x'), "\n";
// A change made through a narrowed read reaches the local.
var_dump(\TypeTests\Reach::stat(\TypeTests\Narrowed::class, 'grown', [1]));
?>
--EXPECT--
keys: a, none
either: map a,b, list of 3, neither
matched: a, none
bool(true)
bool(false)
bool(true)
bool(false)
both: [true,true]
counted: 2, 0
keyed: a, empty, empty
bool(false)
bool(true)
guarded: a, none
array(2) {
  [0]=>
  int(1)
  [1]=>
  int(2)
}
