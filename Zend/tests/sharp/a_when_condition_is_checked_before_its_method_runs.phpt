--TEST--
A method's and a constructor's `when` is checked before the body runs, for a plain PHP caller, and a class takes what the methods it implements take
--FILE--
<?php
require __DIR__ . '/program.inc';

$root = compile_project('method-conditions', install_library('vendor') + [
    'Room.sharp' => <<<'SHARP'
namespace App;

public class Room
{
    public int capacity { get; }

    public Room(int capacity)
    {
        this.capacity = capacity;
    }

    public string book(int first, int last, int adults, int children)
        when first >= 0 && last > first && adults + children <= this.capacity
    {
        return `booked ${first} to ${last}`;
    }
}

SHARP,
    'Stay.sharp' => <<<'SHARP'
namespace App;

public class Stay
{
    public Stay(public int first { get; }, public int last { get; }) when last > first { }
}

SHARP,
    'Greeter.sharp' => <<<'SHARP'
namespace App;

public class Greeter
{
    public string greet(string name) when !name.isEmpty() => `Hello ${name}`;
}

SHARP,
    'Payment.sharp' => <<<'SHARP'
namespace App;

public interface Payment
{
    int pay(int cents) when cents >= 1;
}

SHARP,
    'Refund.sharp' => <<<'SHARP'
namespace App;

public interface Refund
{
    int pay(int cents) when cents == -1;
}

SHARP,
    'Anything.sharp' => <<<'SHARP'
namespace App;

public interface Anything
{
    int pay(int cents);
}

SHARP,
    'Cash.sharp' => <<<'SHARP'
namespace App;

public class Cash : Payment
{
    public int pay(int cents) => cents;
}

SHARP,
    'Both.sharp' => <<<'SHARP'
namespace App;

public class Both : Payment, Refund
{
    public int pay(int cents) => cents;
}

SHARP,
    'Open.sharp' => <<<'SHARP'
namespace App;

public class Open : Payment, Anything
{
    public int pay(int cents) => cents;
}

SHARP,
    'main.php' => <<<'PHP'
<?php
require __DIR__ . '/vendor/autoload.php';
require __DIR__ . '/Payment.sharp';
require __DIR__ . '/Refund.sharp';
require __DIR__ . '/Anything.sharp';
foreach (['Room', 'Stay', 'Greeter', 'Cash', 'Both', 'Open'] as $class) {
    require __DIR__ . "/$class.sharp";
}

function show(Closure $call): void
{
    try {
        echo var_export($call(), true), "\n";
    } catch (Sharp\ArgumentException $refused) {
        echo $refused->getMessage(), "\n";
    }
}

$room = new App\Room(4);
show(fn () => $room->book(3, 5, 2, 1));
show(fn () => $room->book(3, 5, 4, 1));
show(fn () => $room->book(-1, 5, 2, 1));
show(fn () => (new App\Stay(3, 1))->last);
show(fn () => (new App\Stay(1, 3))->last);
show(fn () => (new App\Greeter())->greet(''));
show(fn () => (new App\Greeter())->greet('Ann'));
show(fn () => (new App\Cash())->pay(0));
show(fn () => (new App\Cash())->pay(5));
show(fn () => (new App\Both())->pay(-1));
show(fn () => (new App\Both())->pay(0));
show(fn () => (new App\Open())->pay(0));
PHP,
]);

run_program($root, 'main.php');

remove_project($root);
?>
--EXPECTF--
php main.php
  'booked 3 to 5'
  `Room.book` takes adults + children <= this.capacity, and got adults = 4, children = 1.
  `Room.book` takes first >= 0, and got first = -1.
  `new Stay` takes last > first, and got first = 3, last = 1.
  3
  `Greeter.greet` takes !name.isEmpty(), and got name = "".
  'Hello Ann'
  `Cash.pay` takes cents >= 1, and got cents = 0.
  5
  -1
  `Both.pay` takes cents >= 1 || cents == -1, and got cents = 0.
  0
exit 0
