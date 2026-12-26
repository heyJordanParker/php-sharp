--TEST--
parallelMap gives what map gives for objects, enum cases, maps, sets, statics and values that can't be copied
--EXTENSIONS--
opcache
--SKIPIF--
<?php
if (!PHP_ZTS) die('skip the threads need a thread-safe engine');
if ((int) shell_exec('getconf _NPROCESSORS_ONLN') < 2) die('skip one core');
?>
--INI--
opcache.enable_cli=1
opcache.file_update_protection=0
--FILE--
<?php
// A project whose .sharp/autoload.php gives each thread the classes the functions use.
$project = sys_get_temp_dir() . '/sharp-parallel-values-' . getmypid();
is_dir("$project/.sharp") || mkdir("$project/.sharp", 0777, true);
file_put_contents("$project/classes.php", <<<'CLASSES'
<?php
function work(): void
{
    for ($i = 0, $x = 0; $i < 100000; $i++) {
        $x += $i;
    }
}

enum Colour { case Red; case Green; }

final class Node
{
    public function __construct(public readonly int $id, public ?Node $next = null) {}
}

final class Rates
{
    public static array $used = [];
    public static int $late = 0;
}

final class Holder
{
    public DateTimeImmutable $opened;
    public int $width = 7;

    public function __construct()
    {
        $this->opened = new DateTimeImmutable('2026-01-01');
    }

    public function widths(array $items): array
    {
        return Sharp\Internal\parallelMap($items, function (int $n): int {
            work();

            return $n * $this->width;
        });
    }
}
CLASSES);
file_put_contents("$project/.sharp/autoload.php", "<?php require_once dirname(__DIR__) . '/classes.php';\n");
file_put_contents("$project/program.php", <<<'PROGRAM'
<?php
require __DIR__ . '/classes.php';

function ran(array $items, Closure $function): array
{
    return Sharp\Internal\parallelMap($items, static function (mixed $item) use ($function): array {
        work();

        return [$function($item), zend_thread_id()];
    });
}

function same(string $what, Closure $items, Closure $function): void
{
    $results = onThreads(500, static fn (int $count): array => ran($items($count), $function));
    report($what, $items(count($results)), $function, $results);
}

function report(string $what, array $items, Closure $function, array $results): void
{
    $alone = array_map($function, $items);
    $parallel = array_column($results, 0);
    $identical = count($alone) === count($parallel);
    foreach ($alone as $i => $value) {
        $identical = $identical && ($value === $parallel[$i] || (is_object($value) && $value == $parallel[$i]));
    }
    echo $what, ': ', var_export($identical, true), ', threads ', count(array_unique(array_column($results, 1))) > 1 ? 'many' : 'one', "\n";
}

$nodes = array_map(static fn (int $i): Node => new Node($i, new Node(-$i)), range(1, 500));
$back = Sharp\Internal\parallelMap($nodes, static function (Node $node): Node {
    work();

    return $node;
});
$nexts = Sharp\Internal\parallelMap($nodes, static function (Node $node): Node {
    work();

    return $node->next;
});
$pairs = Sharp\Internal\parallelMap($nodes, static function (Node $node): Node {
    work();

    return new Node($node->id, $node);
});
var_dump($back === $nodes, $nexts[499] === $nodes[499]->next, $pairs[499]->next === $nodes[499], $pairs[499] !== $nodes[499]);

$colours = static fn (int $count): array =>
    array_map(static fn (int $i): Colour => $i % 2 ? Colour::Red : Colour::Green, range(1, $count));
$numbers = static fn (int $count): array => range(1, $count);
$green = Colour::Green;
same('enum', $colours, static fn (Colour $colour): array => [$colour, $colour === Colour::Green, $colour === $green]);

$map = new Sharp\Map();
$map[Colour::Red] = 'r';
$map[Colour::Green] = 'g';
$set = Sharp\Internal\toSet([Colour::Green]);
same('map', $numbers, static fn (int $n): string => $map[$n % 2 ? Colour::Red : Colour::Green]);
same('set', $colours, static fn (Colour $colour): bool => isset($set[$colour]));
same('number', $numbers, static fn (int $n): string => (string) (new BcMath\Number('1.50') + $n));

Rates::$used = ['eur' => 2];
same('static', $numbers, static fn (int $n): int => Rates::$used['eur'] * $n + Rates::$late);

$double = static fn (int $n): int => $n * 2;
same('function', $numbers, static fn (int $n): int => $double($n));
$generators = array_map(static fn (int $i): Generator => (static fn () => yield $i)(), range(1, 100));
$one = static fn (Generator $made): int => 1;
report('generator', $generators, $one, ran($generators, $one));

$holder = new Holder();
var_dump($holder->widths(range(1, 500)) === range(7, 3500, 7));
PROGRAM);
require __DIR__ . '/ParallelList/onThreads.inc';
require "$project/program.php";
?>
--CLEAN--
<?php
foreach (glob(sys_get_temp_dir() . '/sharp-parallel-values-*') as $project) {
    @unlink("$project/.sharp/autoload.php");
    @unlink("$project/classes.php");
    @unlink("$project/program.php");
    @rmdir("$project/.sharp");
    @rmdir($project);
}
?>
--EXPECT--
bool(true)
bool(true)
bool(true)
bool(true)
enum: true, threads many
map: true, threads many
set: true, threads many
number: true, threads many
static: true, threads many
function: true, threads many
generator: true, threads one
bool(true)
