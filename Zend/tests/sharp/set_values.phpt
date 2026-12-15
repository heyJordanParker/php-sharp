--TEST--
Two Sets are == when they hold equal elements in any order, also in a List, a Map, a Set, a struct and a union, a List of Sets searches by ==, a list literal is a Set wherever one is expected, and an event's, a case's and a struct's Set, nested or not, holds the object, also when plain PHP passes an array
--FILE--
<?php
require __DIR__ . '/vendor/autoload.php';
use SetValues\Badge;
use SetValues\Grid;
use SetValues\Labels;
use SetValues\Report;
use SetValues\Rows;
use SetValues\Tagged;

/** Each row compares sets, in PHP# from its literals and from the PHP arrays plain PHP passes. */
function rows(): array
{
    return [
        '[1, 2] and [2, 1] as Set<int>' => fn () => Report::inAnyOrder(),
        'from plain PHP' => fn () => Report::same([1, 2], [2, 1]),
        'sets of different sizes' => fn () => Report::sizesDiffer(),
        'sets of different elements' => fn () => Report::elementsDiffer(),
        'a nullable set' => fn () => [Report::lifted(null, null), Report::lifted([1], null), Report::lifted(null, [1]), Report::lifted([1, 2], [2, 1])],
        'a List<Set<int>>' => fn () => [Report::rowsInAnyOrder(), Report::rows([[1, 2], [3]], [[3], [1, 2]])],
        'a Map<string, Set<int>>' => fn () => [Report::named(['a' => [1, 2]], ['a' => [2, 1]]), Report::named(['a' => [1]], ['a' => [2]])],
        'a Set<Set<int>>' => fn () => Report::groups([[1, 2], [3]], [[3], [2, 1]]),
        'contains on a List<Set<int>>' => fn () => [Report::holdsInAnyOrder(), Report::holds([[1, 2]], [1])],
        'indexOf on a List<Set<int>>' => fn () => [Report::at([[3], [1, 2]], [2, 1]), Report::at([[3]], [1])],
        'remove on a List<Set<int>>' => fn () => Report::left([[3], [1, 2], [2, 1]], [2, 1], 'left'),
        'equal sets hash alike in any order' => fn () => Report::distinct([[1, 2], [2, 1], [3]]),
        'a struct with a Set field' => fn () => [
            Report::labels(new Labels(['a', 'b']), new Labels(['b', 'a'])),
            Report::labels(new Labels(['a']), new Labels(['a', 'b'])),
            Report::distinctLabels([new Labels(['a', 'b']), new Labels(['b', 'a'])]),
        ],
        'an event with a Set parameter, emitted and heard' => fn () => Sharp\Internal\drive(Report::emitted()),
        'an event built in plain PHP' => function () {
            $tagged = new Tagged(['vip', 'new'], 8);
            return [Report::described($tagged, 'vip'), Report::taggedHolds($tagged), $tagged->tags];
        },
        'a case with a Set field, built and matched' => function () {
            $marked = new Badge\Marked(['new', 'vip']);
            return [Report::marked(), Report::matched($marked, 'vip'), Report::badgeHolds($marked), $marked->tags, Report::sameBadges()];
        },
        'a case with a Map field, built in plain PHP' => function () {
            $counted = new Badge\Counted(['vip' => 3]);
            return [Report::matched($counted, 'vip'), Report::badgeHolds($counted), $counted->counts];
        },
        'an event checks the elements plain PHP passes' => fn () => new Tagged([1, 2], 9),
        'a case checks the elements plain PHP passes' => fn () => new Badge\Marked([1, 2]),
        'an event with a List<Set<int>>, built in plain PHP and in PHP#' => function () {
            $rows = new Rows(1, [[1, 2]]);
            return [Report::rowsHold($rows), $rows->rows, Report::rowsOf($rows), Report::rowsFromSharp()];
        },
        'a case with a List<Set<int>>, built in plain PHP' => function () {
            $nested = new Badge\Nested([[1, 2]]);
            return [Report::badgeHolds($nested), $nested->rows, Report::matched($nested, 'vip'), Report::sameNested()];
        },
        'a struct whose only collection is a List<Set<int>>' => fn () => [
            Report::gridHolds(new Grid([[1, 2]])),
            (new Grid([[1, 2]]))->rows,
            Report::sameGrids(new Grid([[1, 2]]), new Grid([[2, 1]])),
            Report::gridCount(),
        ],
        'a list literal where a Set is expected, at any depth' => fn () => [
            Report::literals([1, 2]),
            Report::literalGroups(),
            Report::literalArguments(),
            Report::literalSearch([[1, 2]]),
        ],
        'a Set<Set<int|string>>' => fn () => Report::mixedGroups(),
        'a union that holds a collection' => fn () => [Report::unionRows(), Report::eitherRows()],
    ];
}

/** Each row's name and what it gave, or the exception it threw. Every row runs twice, so the JIT variants compile it before the last run, whose lines are printed. */
function run_rows(): void
{
    for ($run = 0; $run < 2; $run++) {
        ob_start();
        foreach (rows() as $name => $row) {
            try {
                $given = json_encode($row());
            } catch (Throwable $error) {
                $given = $error::class . ': ' . $error->getMessage();
            }
            echo $name, ': ', $given, "\n";
        }
        $printed = ob_get_clean();
    }
    echo $printed;
}

run_rows();
?>
--EXPECTF--
[1, 2] and [2, 1] as Set<int>: true
from plain PHP: true
sets of different sizes: true
sets of different elements: true
a nullable set: [true,false,false,true]
a List<Set<int>>: [true,false]
a Map<string, Set<int>>: [true,false]
a Set<Set<int>>: true
contains on a List<Set<int>>: [true,false]
indexOf on a List<Set<int>>: [1,null]
remove on a List<Set<int>>: 2
equal sets hash alike in any order: 2
a struct with a Set field: [true,false,1]
an event with a Set parameter, emitted and heard: ["7 2 vip same"]
an event built in plain PHP: ["8 2 vip same",true,["vip","new"]]
a case with a Set field, built and matched: ["marked 2 same","marked 2 same",true,["new","vip"],true]
a case with a Map field, built in plain PHP: ["counted 3",true,{"vip":3}]
an event checks the elements plain PHP passes: TypeError: SetValues\Tagged::__construct(): Argument #1 ($tags) must be of type Set<string>, array given: [0] expected string, got int 1, called in %s on line %d
a case checks the elements plain PHP passes: TypeError: SetValues\Badge\Marked::__construct(): Argument #1 ($tags) must be of type Set<string>, array given: [0] expected string, got int 1, called in %s on line %d
an event with a List<Set<int>>, built in plain PHP and in PHP#: [true,[[1,2]],"1 true true","1 true true"]
a case with a List<Set<int>>, built in plain PHP: [true,[[1,2]],"nested 1 true",true]
a struct whose only collection is a List<Set<int>>: [true,[[1,2]],true,2]
a list literal where a Set is expected, at any depth: [[true,false,true],1,true,true]
a Set<Set<int|string>>: 22
a union that holds a collection: [[[true,false,true,false,true],[false,true,true,true,false]],[true,false]]
