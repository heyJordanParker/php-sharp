--TEST--
A PHP# interface's constant reads through the interface and each implementer, its default property body runs unless a class overrides it, and each operator use runs the most specific operator the static types of both operands declare, in every operand order, for enums, unions and sub-interfaces, as sortedBy, Set and Map do
--FILE--
<?php
require __DIR__ . '/vendor/autoload.php';
require_once __DIR__ . '/harness/Reach.inc';
use InterfaceMembers\Book;
use InterfaceMembers\Priced;
use InterfaceMembers\Rare;
use InterfaceMembers\Report;
use InterfaceMembers\Weight;

/** A plain PHP class gets a PHP# interface's default bodies and operator by using the trait `<Interface>\Defaults`, spec section 22. */
final class LegacyBook implements Priced
{
    use Priced\Defaults;

    public function __construct(public int $cents)
    {
    }

    // A computed property's default body is the trait's method that the property runs, and the class writes its type.
    public string $label {
        get => $this->{'label@InterfaceMembers\Priced'}();
    }
}

/** Each row reads an interface's constant, default body or operator, from PHP# and from plain PHP. */
function rows(): array
{
    return [
        'Priced.CURRENCY and Book.CURRENCY' => fn () => Report::currencies(),
        'an interface constant takes every constant-value form' => fn () => \InterfaceMembers\Reach::stat(\InterfaceMembers\Report::class, 'constantForms'),
        'a default body and an override' => fn () => Report::labels(),
        'two Priced values' => fn () => \InterfaceMembers\Reach::stat(\InterfaceMembers\Report::class, 'priced', new Book(1), new Book(2)),
        'two Rares as Priced, by the interface' => fn () => \InterfaceMembers\Reach::stat(\InterfaceMembers\Report::class, 'priced', new Rare(1), new Rare(2)),
        'two Books, by the interface' => fn () => \InterfaceMembers\Reach::stat(\InterfaceMembers\Report::class, 'books'),
        'two Rares, by their own' => fn () => \InterfaceMembers\Reach::stat(\InterfaceMembers\Report::class, 'rares'),
        'a plain PHP class as Priced' => fn () => \InterfaceMembers\Reach::stat(\InterfaceMembers\Report::class, 'priced', new LegacyBook(5), new Book(2)),
        'sortedBy agrees with <: Priced by the interface, Rare by its own' => fn () => [
            Report::sorted([new Book(3), new LegacyBook(1), new Book(2)]),
            Report::sorted([new Rare(1), new Rare(3), new Rare(2)]),
            Report::rareSorted([new Rare(1), new Rare(3), new Rare(2)]),
        ],
        'a Rare and a Book, in either order, by the interface' => fn () => \InterfaceMembers\Reach::stat(\InterfaceMembers\Report::class, 'either', new Rare(1), new Book(2), new Book(2)),
        'two Gems by the sub-interface, and as Priced' => fn () => [
            \InterfaceMembers\Reach::stat(\InterfaceMembers\Report::class, 'gems', new InterfaceMembers\Gem(1), new InterfaceMembers\Gem(2)),
            \InterfaceMembers\Reach::stat(\InterfaceMembers\Report::class, 'priced', new InterfaceMembers\Gem(1), new InterfaceMembers\Gem(2)),
        ],
        'an enum gets the interface operator' => fn () => \InterfaceMembers\Reach::stat(\InterfaceMembers\Report::class, 'cash'),
        'sortedBy on a list of Books and Rares' => fn () => Report::mixedSorted(),
        'a Set and a Map of Measure key by its ==' => fn () => Report::keyed(new Weight(1000), new InterfaceMembers\Kilo(1)),
        'enum cases' => fn () => \InterfaceMembers\Reach::stat(\InterfaceMembers\Report::class, 'sizes'),
        'an enum compares its cases by its own ==' => fn () => \InterfaceMembers\Reach::stat(\InterfaceMembers\Report::class, 'coins'),
        'an interface ==, + and unary -' => fn () => \InterfaceMembers\Reach::stat(\InterfaceMembers\Report::class, 'measures', new Weight(2), new Weight(5), null),
        'plain PHP reads the constant and the default body' => fn () => [Priced::CURRENCY, (new LegacyBook(250))->label],
        'the trait holds the operator once' => fn () => array_map(
            static fn (ReflectionMethod $method): string => $method->name,
            (new ReflectionClass(Priced\Defaults::class))->getMethods(ReflectionMethod::IS_STATIC),
        ),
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
--EXPECT--
Priced.CURRENCY and Book.CURRENCY: ["USD","USD"]
an interface constant takes every constant-value form: ["EUR","euro","near 9","Small",8]
a default body and an override: ["250 USD","rare"]
two Priced values: [true,true,false,false,-1]
two Rares as Priced, by the interface: [true,true,false,false,-1]
two Books, by the interface: [true,-1]
two Rares, by their own: [false,1]
a plain PHP class as Priced: [false,false,true,true,1]
sortedBy agrees with <: Priced by the interface, Rare by its own: [[1,2,3],[1,2,3],[3,2,1]]
a Rare and a Book, in either order, by the interface: [true,false,-1,1]
two Gems by the sub-interface, and as Priced: [[false,1],[true,true,false,false,-1]]
an enum gets the interface operator: [true,1,"1 USD"]
sortedBy on a list of Books and Rares: [1,2,3]
a Set and a Map of Measure key by its ==: [1,1,1]
enum cases: [true,false,-1]
an enum compares its cases by its own ==: [true,true,true,2]
an interface ==, + and unary -: [7,-2,7,false,true,true,false,false,true]
plain PHP reads the constant and the default body: ["USD","250 USD"]
the trait holds the operator once: ["op_Comparison@InterfaceMembers\\Priced"]
