--TEST--
A plain PHP value arrives in PHP# as its declared type says wherever PHP# holds it: a bare array is a List or a Map, read straight or through a local, whose values() is a List once is narrows it to the Map, and a list its PHPDoc declares is a List, read from Give and UniqueConstraintViolationException, and a plain PHP override of a PHP# method, a generated test double's included, gives its PHP array as the Map the method declares where the call is written, as an argument, a constructor's argument, a literal's element, a spread, a static call through Self or a class value, and a null-safe call, and Arrayable's and Collection's arrays spread into a Map and a List literal, and Sharp\Internal\returned refuses a type text plain PHP passes that is no list the calling code spells
--FILE--
<?php
require __DIR__ . '/vendor/autoload.php';

// A plain PHP override of a PHP# method and of a static method that return a `Map`, which give their PHP arrays.
final class MovedSource extends Arrivals\Source
{
    public function status(): array
    {
        return ['status' => 'moved'];
    }

    public static function made(): array
    {
        return ['status' => 'remade'];
    }
}

$give = new Illuminate\Container\Attributes\Give('records', [['type' => 'TXT', 'name' => 'x']]);
$violation = new Illuminate\Database\UniqueConstraintViolationException('sqlite', 'insert', [], new Exception('unique'));
$violation->columns = ['email'];
$reader = new Arrivals\Reader();
var_dump($reader->records($give), $reader->heldRecords($give), $reader->heldRecordsValues($give));
var_dump($reader->recordsMap($give));
var_dump($reader->listed($violation), $reader->heldListed($violation));

// A double PHPUnit's createMock or Mockery generates while the tests run is a plain PHP subclass made by eval.
eval('namespace Lib; class SourceDouble extends \Arrivals\Source { public function status(): array { return ["status" => "doubled"]; } }');
foreach ([new Arrivals\Source(), new MovedSource(), new Lib\SourceDouble()] as $source) {
    echo $reader->status($source, 'status'), ' ', $reader->heldStatus($source, 'status'), ' ', $reader->typedStatus($source, 'status'), "\n";
    // The call crosses where it is written: as an argument, a constructor's argument, a literal's element, a spread,
    // and a static method `Self.` or a class value reaches on the class the object is of.
    echo $reader->argument($source), ' ', $reader->constructed($source), ' ', $reader->element($source, 'status'), ' ',
        $reader->spread($source, 'status'), ' ', $reader->late($source, 'status'), ' ', $reader->ofClass($source, 'status'), "\n";
}
var_dump($reader->fed(new Illuminate\Support\Collection(['status' => 'fed']), 'status'), $reader->named(new Illuminate\Support\Collection(['first', 'second'])));
// A null-safe call on null gives null, and on an override the `Map` its array crosses into.
var_dump($reader->maybe(null, 'status'), $reader->maybe(new MovedSource(), 'status'));
foreach (['List<', 'List<$0>'] as $types) {
    try {
        \Sharp\Internal\returned([], null, '', $types, 'x');
    } catch (ValueError $error) {
        echo $error->getMessage(), "\n";
    }
}
?>
--EXPECT--
bool(true)
bool(true)
bool(true)
bool(true)
bool(true)
bool(true)
active active active
active active active active made made
moved moved moved
moved moved moved moved remade `MovedSource.made` may have every effect, and `Function<Any?(List<Any?>)>` allows none.
doubled doubled doubled
doubled doubled doubled doubled made made
string(3) "fed"
int(3)
NULL
string(5) "moved"
Sharp\Internal\returned(): Argument #4 ($types) must be a PHP# type list
Sharp\Internal\returned(): Argument #4 ($types) must name only type parameters the calling code has type arguments for
