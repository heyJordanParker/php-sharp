--TEST--
A Map's and a Set's isEmpty and isNotEmpty read it, a change to a copy of one leaves the original as it was, a change through a List element or a property with a set body reaches where it lives, a change whose value writes the property it changes keeps that write, a filter keeps its keys and its type, and a member of a value that may be any collection or an object runs the one the value holds, makes a Map or a Set of that kind's type, and changes a property plain PHP holds a reference to
--FILE--
<?php
require __DIR__ . '/vendor/autoload.php'; require_once __DIR__ . '/harness/Reach.inc';

use TableChanges\Box;
use TableChanges\Drawer;
use TableChanges\Journal;
use TableChanges\Ledger;
use TableChanges\Memo;
use TableChanges\Registry;
use TableChanges\Shelf;

// Each round runs every change, so the JIT runs compiled code before the last round, whose output is printed.
for ($round = 0; $round < 3; $round++) {
    ob_start();
    echo json_encode(Ledger::emptiness([], [])), ' ', json_encode(Ledger::emptiness(['a' => 1], [1])), "\n";
    echo json_encode(Ledger::copiedSet()), ' ', json_encode(Ledger::copiedMap('z', 'x')), "\n";
    echo json_encode(Ledger::elements('a', 'b')), "\n";

    $journal = new Journal();
    $journal->put('tea', 1);
    $journal->putMissing('tea', 2);
    $journal->putMissing('milk', 3);
    var_dump($journal->tag('vip'), $journal->tag('vip'));
    echo json_encode($journal->stock), ' ', $journal->writes, "\n";

    echo json_encode(\TableChanges\Reach::stat(\TableChanges\Ledger::class, 'kept', ['a' => 1, 'b' => 2, '7' => 3], [1, 2, 3])), "\n";

    $box = new Box();
    echo implode(' ', array_map(fn ($pick) => Ledger::counted($pick, [1], ['a' => 1, 'b' => 2], [1, 2, 3], $box), [0, 1, 2, 3])), "\n";
    var_dump(Ledger::holds(false, [3], $box, 3), Ledger::holds(true, [3], $box, 3), Ledger::holds(true, [3], $box, 7));
    echo json_encode([
        Ledger::found(true, ['tea'], ['milk'], 'tea'),
        Ledger::found(true, ['tea'], ['milk'], 'milk'),
        Ledger::found(false, ['tea'], ['milk'], 'milk'),
        Ledger::found(false, ['tea'], ['milk'], 'tea'),
    ]), "\n";
    echo json_encode(Sharp\Probe\Tables::crossed()), "\n";
    echo Sharp\Probe\Tables::restored(), "\n";
    echo Sharp\Probe\Tables::sorted(), "\n";
    $names = function () {
        yield 'a';
        yield 'b';
        yield 'c';
    };
    echo implode(' ', [
        Ledger::streamed(true, [1], $names()),
        Ledger::streamed(false, [1], $names()),
        ...array_map(fn ($pick) => Ledger::listed($pick, [1], $box, $names()), [0, 1, 2]),
    ]), "\n";

    $shelf = new Shelf();
    $shelf->keep(false, [], [1, -1, 2]);
    echo json_encode($shelf->kept), "\n";
    try {
        $shelf->kept[] = 'x';
    } catch (TypeError $error) {
        echo $error->getMessage(), "\n";
    }
    foreach ([[true, [1, 2, 3], []], [false, [], ['a' => 1, 'b' => 2]]] as [$listed, $items, $counts]) {
        $shelf->group($listed, $items, $counts);
        echo json_encode($shelf->grouped), ' ', json_encode($shelf->associated), "\n";
        foreach (['grouped', 'associated'] as $property) {
            try {
                $shelf->$property[7] = 'x';
            } catch (TypeError $error) {
                echo $error->getMessage(), "\n";
            }
        }
    }

    $drawer = new Drawer();
    $numbers = &$drawer->numbers;
    $prices = &$drawer->prices;
    var_dump($drawer->addNumber(5), $drawer->removePrice('tea'));
    echo json_encode($drawer->numbers), ' ', json_encode($numbers), ' ', json_encode($drawer->prices), ' ', json_encode($prices), "\n";
    unset($numbers, $prices);

    $memo = new Memo();
    echo $memo->at(10), ' ', Memo::cached(10), ' ', json_encode($memo->stepped()), ' ', json_encode($memo->tagged()), "\n";
    echo json_encode(Memo::counted(new TableChanges\Basket(), 'a')), ' ', json_encode(Memo::raised(new TableChanges\Basket())), "\n";

    // The statics keep their values from round to round.
    Registry::count('tea', $round);
    var_dump(Registry::tag("vip$round"), Registry::tag("vip$round"));
    echo Registry::counted('tea'), ' ', json_encode(Registry::tagged()), ' ', Registry::written(), "\n";
    $output = ob_get_clean();
}

echo $output;
?>
--EXPECT--
[true,false,true,false] [false,true,false,true]
[1,2] [2,1,3]
[2,1,2,1,1]
bool(true)
bool(false)
{"tea":1,"milk":3} 3
[true,false,true,false,["b","7"]]
1 2 3 7
bool(true)
bool(false)
bool(true)
[true,false,true,false]
["open=1",{"open":1},{"open":1},5]
string 5=1, string tea=2, has "5": true
string 5=3, string apple=1, string tea=2, closed=1, open=2, has "5": true, has Stage.Open: true
1 3 1 2 3
[1,2]
Cannot assign string to Set<int>: [2] expected int, got string 'x'
{"1":[1,3],"0":[2]} {"10":1,"20":2,"30":3}
Cannot assign string to Map<int, List<int>>: [7] expected List<int>, got string 'x'
Cannot assign string to Map<int, int>: [7] expected int, got string 'x'
{"1":[1],"0":[2]} {"10":1,"20":2}
Cannot assign string to Map<int, List<int>>: [7] expected List<int>, got string 'x'
Cannot assign string to Map<int, int>: [7] expected int, got string 'x'
bool(true)
bool(true)
[1,5] [1,5] {"milk":1} {"milk":1}
55 55 [5,7] ["first","second"]
{"z":1,"a":1} [11,2,9]
bool(true)
bool(false)
2 ["vip0","vip1","vip2"] 6
