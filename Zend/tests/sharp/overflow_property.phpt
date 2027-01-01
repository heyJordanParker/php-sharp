--TEST--
PHP# throws ArithmeticError when ++, -- or += overflows a property
--FILE--
<?php

namespace Demo;

require __DIR__ . '/harness/Overflow.php';

final class MagicCounter extends Cell
{
    private array $values = [];

    public function __construct(int $value)
    {
        unset($this->value);
        $this->values['value'] = $value;
    }

    public function __get(string $name): int
    {
        return $this->values[$name];
    }

    public function __set(string $name, int $value): void
    {
        $this->values[$name] = $value;
    }
}

function attempt(callable $call): void
{
    try {
        var_dump($call());
    } catch (\Throwable $e) {
        echo get_class($e), ': ', $e->getMessage(), ' in ', basename($e->getFile()), ' on line ', $e->getLine(), "\n";
    }
}
require __DIR__ . '/vendor/autoload.php';

$counter = new Cell(PHP_INT_MAX);
attempt(fn () => CellOverflow::incProperty($counter));
var_dump($counter->value);
attempt(fn () => CellOverflow::decProperty(new Cell(PHP_INT_MIN)));
attempt(fn () => CellOverflow::addProperty(new Cell(PHP_INT_MAX), 1));
attempt(fn () => CellOverflow::addProperty(new Cell(1), 2));

$held = new Cell(PHP_INT_MAX);
$reference = &$held->value;
attempt(fn () => CellOverflow::addProperty($held, 1));
attempt(fn () => CellOverflow::incProperty($held));
var_dump($held->value);

$magic = new MagicCounter(PHP_INT_MAX);
attempt(fn () => CellOverflow::incProperty($magic));
var_dump($magic->value);
attempt(fn () => CellOverflow::decProperty(new MagicCounter(PHP_INT_MIN)));
attempt(fn () => CellOverflow::addProperty(new MagicCounter(PHP_INT_MAX), 1));
attempt(fn () => CellOverflow::addProperty(new MagicCounter(1), 2));
?>
--EXPECT--
Sharp\OverflowException: Integer overflow in CellOverflow.sharp on line 7
int(9223372036854775807)
Sharp\OverflowException: Integer overflow in CellOverflow.sharp on line 13
Sharp\OverflowException: Integer overflow in CellOverflow.sharp on line 18
int(3)
Sharp\OverflowException: Integer overflow in CellOverflow.sharp on line 18
Sharp\OverflowException: Integer overflow in CellOverflow.sharp on line 7
int(9223372036854775807)
Sharp\OverflowException: Integer overflow in CellOverflow.sharp on line 7
int(9223372036854775807)
Sharp\OverflowException: Integer overflow in CellOverflow.sharp on line 13
Sharp\OverflowException: Integer overflow in CellOverflow.sharp on line 18
int(3)
