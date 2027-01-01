//! Builds a program of the middle form into an executable and runs it. `SHARP_RUNTIME_ARCHIVE` names sharp/runtime's
//! static library, and `SHARP_SYSTEM_LIBRARIES` the macOS SDK or musl's folder. Without the `llvm` feature it holds
//! nothing.

#![cfg(feature = "llvm")]
#![allow(clippy::panic_in_result_fn)]

use std::path::PathBuf;
use std::process::Command;
use std::process::Output;

use mago_database::process;
use mago_native::link::System;
use mago_native::llvm::measured;
use mago_native::mir::Binary;
use mago_native::mir::Expression;
use mago_native::mir::Function;
use mago_native::mir::FunctionId;
use mago_native::mir::Local;
use mago_native::mir::Part;
use mago_native::mir::Program;
use mago_native::mir::Statement;
use mago_native::mir::Type;
use sharp_runtime::layout;

fn run(program: &Program) -> Result<Output, Box<dyn std::error::Error>> {
    Ok(run_linked(program)?.0)
}

/// What the program of the middle form prints and how it ends, and the executable.
fn run_linked(program: &Program) -> Result<(Output, Vec<u8>), Box<dyn std::error::Error>> {
    let runtime = PathBuf::from(std::env::var("SHARP_RUNTIME_ARCHIVE")?);
    let libraries = PathBuf::from(std::env::var("SHARP_SYSTEM_LIBRARIES")?);
    let system = if cfg!(target_os = "macos") { System::MacOs { sdk: libraries } } else { System::Musl { libraries } };
    let folder = tempfile::tempdir()?;
    let object = folder.path().join("program.o");
    let executable = folder.path().join("program");

    let ending = mago_native::llvm::write_object(program, &runtime, &object)?;
    mago_native::link::link(&object, &runtime, ending, &[], &system, &executable)?;

    // The locale of C, so no program answers by the locale of the machine that tests it.
    Ok((process::output(Command::new(&executable).env("LC_ALL", "C"))?, std::fs::read(&executable)?))
}

fn int(value: i64) -> Expression {
    Expression::Int(value)
}

fn binary(operator: Binary, lhs: Expression, rhs: Expression) -> Expression {
    Expression::Binary(operator, Type::Int, Box::new(lhs), Box::new(rhs))
}

#[test]
fn a_package_s_typed_function_gives_php_s_answers() -> Result<(), Box<dyn std::error::Error>> {
    let source = br"<?php

namespace Vendor\Numbers;

class Integer
{
    public static function isPrime(int $n): bool
    {
        if ($n <= 1) {
            return false;
        }

        if ($n === 2 || $n === 3) {
            return true;
        }

        if ($n % 2 === 0 || $n % 3 === 0) {
            return false;
        }

        for ($i = 5; $i <= \sqrt($n); $i += 6) {
            if ($n % $i === 0 || $n % ($i + 2) === 0) {
                return false;
            }
        }

        return true;
    }

    public static function primesBelow(int $limit): int
    {
        $count = 0;
        $n = 0;
        while ($n < $limit) {
            if (self::isPrime($n)) {
                $count++;
            }
            $n++;
        }

        return $count;
    }
}
";
    let count = Expression::Call(FunctionId(1), vec![int(100_000)]);
    let main = main_of(vec![Statement::WriteLine(vec![Part::Int(count)]), Statement::Return(Some(int(0)))], Vec::new());
    let (classes, mut functions) =
        mago_native::php::lower(&[("Integer.php", &source[..])], b"Integer", b"primesBelow", 1)?;
    functions.insert(0, main);

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };

    let output = run(&program)?;

    assert_eq!(String::from_utf8(output.stdout)?, "9592\n");

    Ok(())
}

#[test]
fn a_package_s_function_over_a_php_array_gives_php_s_answers() -> Result<(), Box<dyn std::error::Error>> {
    let package = br"<?php

namespace Vendor\Statistics;

class Distribution
{
    public static function frequency(array $values): array
    {
        $frequencies = array();
        foreach ($values as $value) {
            if (!isset($frequencies[$value])) {
                $frequencies[$value] = 1;
            } else {
                $frequencies[$value]++;
            }
        }
        return $frequencies;
    }
}
";
    let driver = br"<?php

use Vendor\Statistics\Distribution;

class Driver
{
    public static function run(int $turns): int
    {
        $names = ['alpha', 'beta', 'gamma', 'delta', '7'];
        $values = [];
        for ($i = 0; $i < 60; $i++) {
            $values[] = $names[$i * $i % 5] . ($i % 3);
        }
        $total = 0;
        for ($turn = 0; $turn < $turns; $turn++) {
            foreach (Distribution::frequency($values) as $word => $count) {
                $total += (int) $count * \strlen((string) $word) + \count($values);
            }
        }
        return $total;
    }
}
";
    let count = Expression::Call(FunctionId(1), vec![int(3)]);
    let main = main_of(vec![Statement::WriteLine(vec![Part::Int(count)]), Statement::Return(Some(int(0)))], Vec::new());
    let sources = [("Distribution.php", &package[..]), ("Driver.php", &driver[..])];
    let (classes, mut functions) = mago_native::php::lower(&sources, b"Driver", b"run", 1)?;
    functions.insert(0, main);

    let output =
        run(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })?;

    assert_eq!(String::from_utf8(output.stdout)?, "2340\n");
    assert!(output.status.success());

    Ok(())
}

#[test]
fn a_package_s_objects_give_php_s_answers() -> Result<(), Box<dyn std::error::Error>> {
    let source = br"<?php

class Money
{
    public function __construct(private int $cents) {}

    public function add(Money $other, int $fee = 0): Money
    {
        return new Money($this->cents + $other->cents + $fee);
    }

    public function cents(): int
    {
        return $this->cents;
    }
}

class Ledger
{
    private array $lines = [];
    private Money $total;
    public int $count = 0;
    private string $log = '';

    public function __construct()
    {
        $this->total = new Money(0);
    }

    public function record(string $name, Money $amount): void
    {
        $this->lines[] = $name;
        $this->total = $this->total->add($amount);
        $this->count++;
        $this->log .= $name;
    }

    public function summary(): int
    {
        return $this->total->cents() + \count($this->lines) + \strlen($this->log);
    }

    public static function run(int $turns): int
    {
        $sum = 0;
        for ($turn = 0; $turn < $turns; $turn++) {
            $ledger = new Ledger();
            for ($i = 0; $i < 10; $i++) {
                $ledger->record('line' . $i, new Money($i * 3));
            }
            $sum += $ledger->summary() + $ledger->count;
        }

        return $sum;
    }
}
";
    let count = Expression::Call(FunctionId(1), vec![int(100)]);
    let main = main_of(vec![Statement::WriteLine(vec![Part::Int(count)]), Statement::Return(Some(int(0)))], Vec::new());
    let (classes, mut functions) = mago_native::php::lower(&[("Ledger.php", &source[..])], b"Ledger", b"run", 1)?;
    functions.insert(0, main);

    let output =
        run(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })?;

    assert_eq!(String::from_utf8(output.stdout)?, "20500\n");
    assert!(output.status.success());

    Ok(())
}

#[test]
fn a_package_s_values_of_any_type_give_php_s_answers() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Mixer
{
    private int|float $total = 0;

    public function add(int|float $value, ?int $times = null): void
    {
        if ($times === null) {
            $times = 1;
        }
        $this->total += $value * $times;
    }

    public function total(): int|float
    {
        return $this->total;
    }

    private static function read($value): string
    {
        if (!$value) {
            return 'none';
        }
        if ($value > 10) {
            return 'large ' . $value;
        }

        return 'small ' . ($value + 1);
    }

    public static function run(int $turns): string
    {
        $mixer = new Mixer();
        for ($i = 1; $i <= $turns; $i++) {
            $mixer->add($i);
            $mixer->add(0.5, 2);
        }
        $half = $mixer->total() / 2;
        $text = self::read(0) . ',' . self::read(3) . ',' . self::read('42') . ',' . self::read(2.5);
        $equal = '10' == '1e1';
        if ($equal && $half != 0) {
            $text .= ',equal';
        }

        return $text . ',' . $mixer->total() . ',' . $half . ',' . 7 / 2 . ',' . 8 / 2;
    }
}
";
    let text = Expression::Call(FunctionId(1), vec![int(100)]);
    let main =
        main_of(vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(int(0)))], Vec::new());
    let (classes, mut functions) = mago_native::php::lower(&[("Mixer.php", &source[..])], b"Mixer", b"run", 1)?;
    functions.insert(0, main);

    let output =
        run(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })?;

    assert_eq!(String::from_utf8(output.stdout)?, "none,small 4,large 42,small 3.5,equal,5150,2575,3.5,4\n");
    assert!(output.status.success());

    Ok(())
}

#[test]
fn a_package_s_calls_of_php_functions_give_php_s_answers() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Words
{
    public static function run(int $turns): string
    {
        $out = '';
        for ($i = 0; $i < $turns; $i++) {
            $words = explode(' ', trim('  the quick brown fox  '));
            assert(count($words) === 4);
            if (in_array('quick', $words) && array_key_exists(2, $words) && is_array($words) && !is_string($words)) {
                $out = implode(',', array_reverse($words));
            }
            $out = str_replace(['quick', 'brown'], 'slow', $out);
            $out .= sprintf(' %d|%s|%d', 31, strtoupper(substr($out, 0, 3)), strpos($out, 'slow'));
            $out .= ' ' . max(3, 11, 7) . ' ' . min([4, 2, 9]) . ' ' . str_repeat('-', 3);
            $merged = array_merge($words, ['jumps'], array_values(array_flip($words)));
            if (str_contains($out, 'fox') && str_starts_with($out, 'fox') && is_numeric('12')) {
                $out .= ' ' . count($merged) . ' ' . implode('', array_keys(array_slice($merged, 1, 3)));
            }
            // These go through the library's table of PHP's functions.
            $out .= ' ' . str_pad('a', 3, '-') . ' ' . ucwords('big day') . ' ' . array_sum([1, 2, 3]);
            $stack = $words;
            $last = array_pop($stack);
            $found = preg_match('/(\\w+)-(\\d+)/', 'item-42', $matches);
            $out .= ' ' . $last . ' ' . count($stack) . ' ' . $found . ' ' . $matches[2];
            $out .= ' ' . (class_exists('Words') ? 'declared' : 'unknown');
            $out .= ' ' . get_class(new Pair());
            // The left of a `?:` runs once.
            $kept = $words;
            $out .= ' ' . ('' ?: 'none') . ' ' . (count($words) ?: 9) . ' ' . (array_pop($kept) ?: 'x') . ' ' . count($kept);
        }

        return $out;
    }
}

class Pair
{
    public int $left = 1;
}
";
    let text = Expression::Call(FunctionId(1), vec![int(1000)]);
    let main =
        main_of(vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(int(0)))], Vec::new());
    let (classes, mut functions) = mago_native::php::lower(&[("Words.php", &source[..])], b"Words", b"run", 1)?;
    functions.insert(0, main);

    let output =
        run(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })?;

    assert!(output.status.success(), "{} {}", output.status, String::from_utf8_lossy(&output.stderr));
    assert_eq!(
        String::from_utf8(output.stdout)?,
        "fox,slow,slow,the 31|FOX|4 11 2 --- 9 012 a-- Big Day 6 fox 3 1 42 declared Pair none 4 fox 3\n"
    );

    Ok(())
}

#[test]
fn a_package_s_backtrace_lists_the_calls_it_is_in() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Calls
{
    public static function run(int $turns): string
    {
        $calls = new Calls();
        return $calls->outer(1.5, new Calls(), [1], true);
    }

    public function outer(float $f, Calls $o, array $a, bool $b): string
    {
        return self::traced('abcdefghijklmnopqrs');
    }

    public static function traced(string $x, int $y = 5): string
    {
        $x = strtoupper($x);
        $out = '';
        foreach (debug_backtrace() as $call) {
            $out .= $call['function'] . ' ' . count($call['args']) . ';';
        }
        debug_print_backtrace();
        return $out . (new RuntimeException())->getTraceAsString();
    }
}
";
    let text = Expression::Call(FunctionId(1), vec![int(1)]);
    let main =
        main_of(vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(int(0)))], Vec::new());
    let (classes, mut functions) = mago_native::php::lower(&[("Calls.php", &source[..])], b"Calls", b"run", 1)?;
    functions.insert(0, main);

    let output =
        run(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })?;

    assert!(output.status.success(), "{} {}", output.status, String::from_utf8_lossy(&output.stderr));
    let lines = "#0 Calls.php(13): Calls::traced('ABCDEFGHIJKLMNO...')\n\
                 #1 Calls.php(8): Calls->outer(1.5, Object(Calls), Array, true)\n";
    assert_eq!(String::from_utf8(output.stdout)?, format!("{lines}traced 1;outer 4;{lines}#2 {{main}}\n"));

    Ok(())
}

#[test]
fn a_package_s_exception_keeps_the_calls_it_was_made_in() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Calls
{
    public static function run(int $turns): string
    {
        $calls = new Calls();
        return $calls->outer();
    }

    public function outer(): string
    {
        try {
            self::fail();
        } catch (RuntimeException $thrown) {
            return $thrown->getTraceAsString() . ';' . count($thrown->getTrace());
        }
        return '';
    }

    public static function fail(): void
    {
        throw new RuntimeException('no');
    }
}
";
    let text = Expression::Call(FunctionId(1), vec![int(1)]);
    let main =
        main_of(vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(int(0)))], Vec::new());
    let (classes, mut functions) = mago_native::php::lower(&[("Calls.php", &source[..])], b"Calls", b"run", 1)?;
    functions.insert(0, main);

    let output =
        run(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })?;

    assert!(output.status.success(), "{} {}", output.status, String::from_utf8_lossy(&output.stderr));
    assert_eq!(
        String::from_utf8(output.stdout)?,
        "#0 Calls.php(14): Calls::fail()\n#1 Calls.php(8): Calls->outer()\n#2 {main};2\n"
    );

    Ok(())
}

#[test]
fn a_package_s_function_reads_the_arguments_it_is_given() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

function told(string $first = 'a', int $second = 2): string
{
    $first = strtoupper($first);
    return func_num_args() . ':' . implode(',', func_get_args()) . ';';
}

class Calls
{
    public static function run(int $turns): string
    {
        $calls = new Calls();
        $out = told() . told('b') . told('c', 3, 'd', 4) . $calls->one(told('e', 5), 6) . $calls->one('f');
        try {
            $calls->at(1);
        } catch (ValueError $thrown) {
            $out .= $thrown->getMessage();
        }
        return $out;
    }

    public function one(string $value): string
    {
        return func_num_args() . '=' . func_get_arg(0) . ';';
    }

    public function at(int $position): string
    {
        return '' . func_get_arg($position);
    }
}
";
    let text = Expression::Call(FunctionId(1), vec![int(1)]);
    let main =
        main_of(vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(int(0)))], Vec::new());
    let (classes, mut functions) = mago_native::php::lower(&[("Calls.php", &source[..])], b"Calls", b"run", 1)?;
    functions.insert(0, main);

    let output =
        run(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })?;

    assert!(output.status.success(), "{} {}", output.status, String::from_utf8_lossy(&output.stderr));
    assert_eq!(
        String::from_utf8(output.stdout)?,
        "0:;1:B;4:C,3,d,4;2=2:E,5;;1=f;func_get_arg(): Argument #1 ($position) must be less than the number of the \
         arguments passed to the currently executed function\n"
    );

    Ok(())
}

#[test]
fn a_package_s_calls_through_an_interface_give_php_s_answers() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

interface Named
{
    public function name(): string;
}

interface Shape extends Named
{
    public function area(int $scale = 1): int;
}

final class Square implements Shape
{
    public function __construct(private int $side) {}

    public function name(): string
    {
        return 'square';
    }

    public function area(int $scale = 1): int
    {
        return $this->side * $this->side * $scale;
    }
}

final class Line implements Shape
{
    public function name(): string
    {
        return 'line';
    }

    public function area(int $scale = 1): int
    {
        return $scale;
    }
}

class Shapes
{
    private static function read(Shape $shape): string
    {
        return $shape->name() . $shape->area() . '/' . $shape->area(3);
    }

    public static function run(int $turns): string
    {
        $out = '';
        for ($i = 0; $i < $turns; $i++) {
            $out = self::read(new Square(4)) . ' ' . self::read(new Line());
        }

        return $out;
    }
}
";
    let text = Expression::Call(FunctionId(1), vec![int(1000)]);
    let main =
        main_of(vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(int(0)))], Vec::new());
    let (classes, mut functions) = mago_native::php::lower(&[("Shapes.php", &source[..])], b"Shapes", b"run", 1)?;
    functions.insert(0, main);

    let output =
        run(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })?;

    assert!(output.status.success(), "{} {}", output.status, String::from_utf8_lossy(&output.stderr));
    assert_eq!(String::from_utf8(output.stdout)?, "square16/48 line1/3\n");

    Ok(())
}

#[test]
fn a_package_s_classes_that_extend_another_give_php_s_answers() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

abstract class Animal
{
    protected int $legs = 0;
    private string $sound = 'none';

    public function __construct(protected string $name) {}

    abstract protected function kind(): string;

    public function describe(): string
    {
        return $this->name . ' the ' . $this->kind() . ' ' . $this->legs . ' ' . $this->noise();
    }

    public function noise(): string
    {
        return $this->sound;
    }
}

class Dog extends Animal
{
    public function __construct(string $name, private int $tricks = 2)
    {
        parent::__construct($name);
        $this->legs = 4;
    }

    protected function kind(): string
    {
        return 'dog';
    }

    public function noise(): string
    {
        return 'woof ' . parent::noise() . ' ' . $this->tricks;
    }
}

final class Puppy extends Dog
{
    protected function kind(): string
    {
        return 'puppy';
    }
}

class Fish extends Animal
{
    protected function kind(): string
    {
        return 'fish';
    }
}

class Zoo
{
    private static function read(Animal $animal): string
    {
        return $animal->describe();
    }

    public static function run(int $turns): string
    {
        $out = '';
        for ($i = 0; $i < $turns; $i++) {
            $out = self::read(new Dog('rex')) . ',' . self::read(new Puppy('bo', 7)) . ',' . self::read(new Fish('al'));
        }

        return $out;
    }
}
";
    let text = Expression::Call(FunctionId(1), vec![int(1000)]);
    let main =
        main_of(vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(int(0)))], Vec::new());
    let (classes, mut functions) = mago_native::php::lower(&[("Zoo.php", &source[..])], b"Zoo", b"run", 1)?;
    functions.insert(0, main);

    let output =
        run(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })?;

    assert!(output.status.success(), "{} {}", output.status, String::from_utf8_lossy(&output.stderr));
    let expected = "rex the dog 4 woof none 2,bo the puppy 4 woof none 7,al the fish 0 none\n";
    assert_eq!(String::from_utf8(output.stdout)?, expected);

    Ok(())
}

#[test]
fn a_package_s_calls_by_a_computed_name_and_of_a_child_s_method_give_php_s_answers()
-> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

interface Node
{
    public function type(): string;

    public function empty(): ?bool;
}

abstract class Leaf implements Node {}


final class Number extends Leaf
{
    public string $unit = 'm';

    public function __construct(private int $value) {}

    public function type(): string
    {
        return 'Number';
    }

    public function empty(): bool
    {
        return $this->value === 0;
    }

    public function value(): int
    {
        return $this->value;
    }
}

abstract class Printer
{
    public function print(Node $node): string
    {
        $method = 'print' . $node->type();

        return $this->{'print' . $node->type()}($node) . ' ' . $this->{$method}($node) . ' ' . $this->suffix();
    }

    protected function printNumber(Number $node): string
    {
        return 'number ' . $node->value();
    }
}

final class Loud extends Printer
{
    protected function suffix(): string
    {
        return 'loudly';
    }
}

class Printing
{
    private static function read(Node $node): int
    {
        return $node->value();
    }

    private static function unit(Node $node, Leaf $leaf): string
    {
        return $node->unit . $leaf->unit;
    }

    private static function number(Number $number): int
    {
        return $number->value();
    }

    private static function narrowed(Node $node): int
    {
        return self::number($node);
    }

    private static function emptiness(Node $node): string
    {
        return $node->empty() ? 'empty' : 'full';
    }

    private static function named(Number $number): string
    {
        $field = 'unit';

        return $number->$field . $number->{'un' . 'it'} . ' ' . $number::class;
    }

    public static function run(int $turns): string
    {
        $out = '';
        for ($i = 0; $i < $turns; $i++) {
            $number = new Number($i);
            $out = (new Loud())->print($number) . ' ' . self::read($number) . self::unit($number, $number) . self::narrowed($number) . self::emptiness($number) . self::named($number);
        }

        return $out;
    }
}
";
    let text = Expression::Call(FunctionId(1), vec![int(1000)]);
    let main =
        main_of(vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(int(0)))], Vec::new());
    let (classes, mut functions) = mago_native::php::lower(&[("Printing.php", &source[..])], b"Printing", b"run", 1)?;
    functions.insert(0, main);

    let output =
        run(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })?;

    assert!(output.status.success(), "{} {}", output.status, String::from_utf8_lossy(&output.stderr));
    assert_eq!(String::from_utf8(output.stdout)?, "number 999 number 999 loudly 999mm999fullmm Number\n");

    Ok(())
}

#[test]
fn a_package_s_objects_take_php_s_numbers() -> Result<(), Box<dyn std::error::Error>> {
    let source = br"<?php

final class Node
{
    public function __construct(public ?Node $next = null) {}
}

enum Side
{
    case Left;
    case Right;
}

class Numbers
{
    private static function pair(): string
    {
        $outer = new Node(new Node(null));

        return spl_object_id($outer) . ' ' . spl_object_id($outer->next);
    }

    private static function ring(): string
    {
        $ring = new Node(null);
        $ring->next = $ring;

        return ' ' . spl_object_id($ring);
    }

    public static function run(int $turns): string
    {
        $seen = '';
        for ($i = 0; $i < $turns; $i++) {
            $seen = self::pair();
        }
        $first = new Node(null);
        $second = new Node(null);
        $seen = $seen . ' ' . spl_object_id($first) . ' ' . spl_object_id($second);
        $bag = new \stdClass();
        $right = Side::Right;
        $other = new \stdClass();
        $left = Side::Left;
        $seen = $seen . ' ' . spl_object_id($bag) . ' ' . spl_object_id($right);
        $seen = $seen . ' ' . spl_object_id($other) . ' ' . spl_object_id($left);
        $seen = $seen . self::ring();
        gc_collect_cycles();
        $after = new Node(null);

        return $seen . ' ' . spl_object_id($after);
    }
}
";
    let text = Expression::Call(FunctionId(1), vec![int(1000)]);
    let main =
        main_of(vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(int(0)))], Vec::new());
    let (classes, mut functions) = mago_native::php::lower(&[("Numbers.php", &source[..])], b"Numbers", b"run", 1)?;
    functions.insert(0, main);

    let output =
        run(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })?;

    assert!(output.status.success(), "{} {}", output.status, String::from_utf8_lossy(&output.stderr));
    assert_eq!(String::from_utf8(output.stdout)?, "1 2 1 2 3 4 5 6 7 7\n");

    Ok(())
}

#[test]
fn a_fiber_stops_at_any_depth_and_goes_on_where_it_stopped() -> Result<(), Box<dyn std::error::Error>> {
    let source = br"<?php

namespace App;

class Steps
{
    public static function deep(int $step): string
    {
        $given = \Fiber::suspend($step);

        return 'got ' . $given . ' ';
    }

    public static function run(int $turns): string
    {
        $seen = '';
        $fiber = new \Fiber(function (string $name) use ($turns) {
            $first = self::deep(1);
            try {
                \Fiber::suspend(2);
            } catch (\RuntimeException $thrown) {
                $first .= $thrown->getMessage() . ' ';
            }

            return $first . $name . ' ' . $turns;
        });
        $seen .= $fiber->isStarted() ? 'started ' : 'ready ';
        $seen .= $fiber->start('n') . ' ';
        $seen .= $fiber->isSuspended() ? 'suspended ' : 'running ';
        $seen .= $fiber->resume('a') . ' ';
        $fiber->throw(new \RuntimeException('boom'));
        $seen .= $fiber->isTerminated() ? 'ended ' : 'live ';
        $seen .= $fiber->getReturn() . ' ';
        try {
            $fiber->resume();
        } catch (\FiberError $error) {
            $seen .= $error->getMessage() . '; ';
        }
        try {
            \Fiber::suspend();
        } catch (\FiberError $error) {
            $seen .= $error->getMessage() . '; ';
        }
        $failing = new \Fiber(function () {
            throw new \RuntimeException('inside');
        });
        try {
            $failing->start();
        } catch (\RuntimeException $thrown) {
            $seen .= $thrown->getMessage() . '; ';
        }
        for ($i = 0; $i < 100; $i++) {
            $left = new \Fiber(function (int $at) {
                \Fiber::suspend($at);

                return $at;
            });
            $left->start($i);
            $left->resume();
            if ($i === 99) {
                $seen .= $left->getReturn();
            }
        }

        return $seen;
    }
}
";
    let text = Expression::Call(FunctionId(1), vec![int(1)]);
    let main =
        main_of(vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(int(0)))], Vec::new());
    let (classes, mut functions) = mago_native::php::lower(&[("Steps.php", &source[..])], b"App\\Steps", b"run", 1)?;
    functions.insert(0, main);

    let output =
        run(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })?;

    assert!(output.status.success(), "{} {}", output.status, String::from_utf8_lossy(&output.stderr));
    // PHP 8.5's own answer.
    assert_eq!(
        String::from_utf8(output.stdout)?,
        "ready 1 suspended 2 ended got a boom n 1 Cannot resume a fiber that is not suspended; Cannot suspend outside of a fiber; inside; 99\n"
    );

    Ok(())
}

#[test]
fn a_weak_map_maps_objects_to_values_until_each_key_is_freed() -> Result<(), Box<dyn std::error::Error>> {
    let source = br"<?php

namespace App;

final class Key
{
    public function __construct(public string $name)
    {
    }
}

final class Value
{
    public function __construct(public int $id)
    {
    }
}

class Maps
{
    private static function held(\WeakMap $map): int
    {
        $key = new Key('gone');
        $map[$key] = new Value(2);

        return count($map);
    }

    public static function run(int $turns): string
    {
        $seen = '';
        $map = new \WeakMap();
        $first = new Key('first');
        $map[$first] = new Value(1);
        $seen .= $map[$first]->id . ' ' . count($map) . ' ' . self::held($map) . ' ' . count($map) . ' ';
        $seen .= (isset($map[$first]) ? 'set' : 'unset') . ' ';
        $map[$first] = 'again';
        $seen .= $map[$first] . ' ' . $map->count() . ' ';
        $second = new Key('second');
        $seen .= (isset($map[$second]) ? 'set' : 'unset') . ' ';
        try {
            $seen .= $map[$second];
        } catch (\Error $error) {
            $seen .= \preg_replace('/#\d+/', '#N', $error->getMessage()) . ' ';
        }
        try {
            $map['text'] = 1;
        } catch (\TypeError $error) {
            $seen .= $error->getMessage() . ' ';
        }
        unset($map[$first]);
        $seen .= count($map) . ' ';
        $map[$second] = [1, 2];
        $second = new Key('third');
        $seen .= count($map) . ' ';
        $plain = new \stdClass();
        $plain->keys = 3;
        $map[$plain] = $plain->keys;
        $seen .= count($map) . ' ';
        $plain = new \stdClass();
        $seen .= count($map) . ' ';
        $seen .= (new \ReflectionClass($map))->getShortName();
        $object = new Key('a');
        $reference = \WeakReference::create($object);
        $got = $reference->get();
        $seen .= ' ' . $got->name . ' ';
        $got = null;
        $seen .= \WeakReference::create($object) === $reference ? 'same' : 'other';
        $object = new Key('b');
        $seen .= $reference->get() === null ? ' gone' : ' held';

        return $seen;
    }
}
";
    let text = Expression::Call(FunctionId(1), vec![int(1)]);
    let main =
        main_of(vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(int(0)))], Vec::new());
    let (classes, mut functions) = mago_native::php::lower(&[("Maps.php", &source[..])], b"App\\Maps", b"run", 1)?;
    functions.insert(0, main);

    let output =
        run(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })?;

    assert!(output.status.success(), "{} {}", output.status, String::from_utf8_lossy(&output.stderr));
    // PHP 8.5's own answer.
    assert_eq!(
        String::from_utf8(output.stdout)?,
        "1 1 2 1 set again 1 unset Object App\\Key#N not contained in WeakMap WeakMap key must be an object 0 0 1 0 WeakMap a same gone\n"
    );

    Ok(())
}

#[test]
fn a_package_s_reflection_class_describes_and_makes_the_program_s_classes() -> Result<(), Box<dyn std::error::Error>> {
    let source = br"<?php

namespace App;

class Shape
{
    public string $made = '';

    public function __construct(string $made = 'none')
    {
        $this->made = $made;
    }

    public function area(): int
    {
        return 1;
    }
}

final class Square extends Shape {}

abstract class Base {}

class Sealed
{
    private function __construct() {}
}

class Mirrors
{
    private static function make(string $name): string
    {
        $mirror = new \ReflectionClass($name);
        $made = $mirror->newInstance('new');
        $listed = $mirror->newInstanceArgs(['list']);
        $plain = new \stdClass();
        $plain->name = $mirror->getShortName();
        $parent = $mirror->getParentClass();

        return $mirror->getName() . ' ' . $plain->name . ' ' . $mirror->getNamespaceName() . ' ' . $made->made
            . ' ' . $listed->made . ' ' . ($parent === false ? '-' : $parent->getName())
            . ($mirror->hasMethod('AREA') ? ' area' : ' flat')
            . ($mirror->isInstance($made) ? ' own' : ' other')
            . ($mirror->isSubclassOf('App\\Shape') ? ' below' : ' top');
    }

    public static function run(int $turns): string
    {
        $seen = '';
        for ($i = 0; $i < $turns; $i++) {
            $seen = self::make('App\\Square') . ';' . self::make('\\app\\shape') . ';';
        }
        $object = new \ReflectionClass(new Square('held'));
        $seen = $seen . $object->getName() . ';';
        try {
            new \ReflectionClass('App\\Missing');
        } catch (\ReflectionException $missing) {
            $seen = $seen . $missing->getMessage() . ' ' . $missing->getCode() . ';';
        }
        try {
            (new \ReflectionClass(Sealed::class))->newInstance();
        } catch (\ReflectionException $hidden) {
            $seen = $seen . $hidden->getMessage() . ';';
        }
        try {
            (new \ReflectionClass(Base::class))->newInstance();
        } catch (\Error $abstract) {
            $seen = $seen . $abstract->getMessage() . ';';
        }
        $mirrored = new \ReflectionObject(new Square('held'));
        $secret = new \SensitiveParameterValue('kept');
        $seen = $seen . $mirrored->getName() . ' ' . $mirrored->getShortName() . ' '
            . ($mirrored instanceof \ReflectionClass ? 'class' : 'other') . ' ' . $secret->getValue() . ';';
        try {
            new \ReflectionObject('App\\Square');
        } catch (\TypeError $text) {
            $seen = $seen . $text->getMessage() . ';';
        }

        return $seen;
    }
}
";
    let text = Expression::Call(FunctionId(1), vec![int(100)]);
    let main =
        main_of(vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(int(0)))], Vec::new());
    let (classes, mut functions) =
        mago_native::php::lower(&[("Mirrors.php", &source[..])], b"App\\Mirrors", b"run", 1)?;
    functions.insert(0, main);

    let output =
        run(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })?;

    assert!(output.status.success(), "{} {}", output.status, String::from_utf8_lossy(&output.stderr));
    // PHP 8.5's own answer.
    assert_eq!(
        String::from_utf8(output.stdout)?,
        "App\\Square Square App new list App\\Shape area own below;App\\Shape Shape App new list - area own top;\
         App\\Square;Class \"App\\Missing\" does not exist -1;\
         Access to non-public constructor of class App\\Sealed;Cannot instantiate abstract class App\\Base;\
         App\\Square Square class kept;ReflectionObject::__construct(): Argument #1 ($object) must be of type object, \
         string given;\n"
    );

    Ok(())
}

#[test]
fn a_package_s_reflection_method_describes_and_calls_the_program_s_methods() -> Result<(), Box<dyn std::error::Error>> {
    let source = br"<?php

namespace App;

class Shape
{
    public function __construct(private int $side = 2) {}

    public function area(int $scale = 1): int
    {
        return $this->side * $this->side * $scale;
    }

    protected function hidden(): string
    {
        return 'kept';
    }

    private static function make(string $word): string
    {
        return 'made ' . $word;
    }
}

final class Square extends Shape {}

class Methods
{
    public static function show(\ReflectionMethod $method): string
    {
        return $method->getName() . ' ' . $method->getDeclaringClass()->getShortName()
            . ($method->isPublic() ? ' public' : '') . ($method->isProtected() ? ' protected' : '')
            . ($method->isPrivate() ? ' private' : '') . ($method->isStatic() ? ' static' : '') . ';';
    }

    public static function run(int $turns): string
    {
        $seen = '';
        $square = new Square(3);
        $area = new \ReflectionMethod($square, 'AREA');
        for ($i = 0; $i < $turns; $i++) {
            $area = new \ReflectionMethod($square, 'AREA');
            $seen = self::show($area) . $area->invoke($square) . ' ' . $area->invoke($square, 2) . ' '
                . $area->invokeArgs($square, [10]) . ';';
        }
        $seen .= self::show(new \ReflectionMethod('App\\Square', 'hidden'));
        $made = (new \ReflectionClass(Shape::class))->getMethod('make');
        $seen .= self::show($made) . $made->invoke(null, 'now') . ';';
        $seen .= (new \ReflectionMethod(Shape::class, 'hidden'))->invoke(new Shape()) . ';';
        try {
            new \ReflectionMethod(Shape::class, 'missing');
        } catch (\ReflectionException $missing) {
            $seen .= $missing->getMessage() . ' ' . $missing->getCode() . ';';
        }
        try {
            new \ReflectionMethod('App\\Nothing', 'area');
        } catch (\ReflectionException $missing) {
            $seen .= $missing->getMessage() . ' ' . $missing->getCode() . ';';
        }
        try {
            $area->invoke(null);
        } catch (\ReflectionException $without) {
            $seen .= $without->getMessage() . ';';
        }
        try {
            $area->invoke(new Methods());
        } catch (\ReflectionException $other) {
            $seen .= $other->getMessage() . ';';
        }

        return $seen;
    }
}
";
    let text = Expression::Call(FunctionId(1), vec![int(100)]);
    let main =
        main_of(vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(int(0)))], Vec::new());
    let (classes, mut functions) =
        mago_native::php::lower(&[("Methods.php", &source[..])], b"App\\Methods", b"run", 1)?;
    functions.insert(0, main);

    let output =
        run(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })?;

    assert!(output.status.success(), "{} {}", output.status, String::from_utf8_lossy(&output.stderr));
    // PHP 8.5's own answer.
    assert_eq!(
        String::from_utf8(output.stdout)?,
        "area Shape public;9 18 90;hidden Shape protected;make Shape private static;made now;kept;\
         Method App\\Shape::missing() does not exist 0;Class \"App\\Nothing\" does not exist 0;\
         Trying to invoke non static method App\\Shape::area() without an object;\
         Given object is not an instance of the class this method was declared in;\n"
    );

    Ok(())
}

#[test]
fn a_package_s_functions_are_called_by_name_and_found_by_a_string() -> Result<(), Box<dyn std::error::Error>> {
    let helpers = br"<?php

namespace App\Text {
    function join_all(string $glue, array $parts): string
    {
        $joined = '';
        foreach ($parts as $part) {
            $joined .= ($joined === '' ? '' : $glue) . $part;
        }

        return $joined;
    }

    function wrap(string $word, string $mark = '*'): string
    {
        return $mark . $word . $mark;
    }

    function fact(int $n): int
    {
        return $n < 2 ? 1 : $n * fact($n - 1);
    }
}

namespace {
    if (!function_exists('shout')) {
        function shout(string $word): string
        {
            return strtoupper($word) . '!';
        }
    }

    if (!function_exists('str_contains')) {
        function str_contains(string $haystack, string $needle): bool
        {
            return false;
        }
    }

    function refuse_none(int $count): void
    {
        if ($count > 0) {
            return;
        }
        throw new \LogicException('none');
    }
}
";
    let uses = br"<?php

namespace App;

use function App\Text\wrap;

class Uses
{
    private static function named(string $name, string $word): string
    {
        return call_user_func($name, $word);
    }

    public static function run(int $turns): string
    {
        $seen = '';
        for ($i = 0; $i < $turns; $i++) {
            $seen = wrap('a') . wrap('b', '+') . ' ' . Text\join_all(',', ['x', 'y']) . ' ' . Text\fact(5)
                . ' ' . shout('hi') . (str_contains('haystack', 'hay') ? ' own' : ' theirs');
        }
        $seen .= ';' . self::named('App\\Text\\wrap', 'c') . self::named('\\shout', 'by name');
        $held = 'app\\text\\fact';
        $seen .= ' ' . $held(4);
        $seen .= ' ' . Text\join_all('-', array_map('App\\Text\\wrap', ['1', '2']));
        \refuse_none(1);
        try {
            $gone = 'App\\nothing';
            $gone('x');
        } catch (\Error $missing) {
            $seen .= ' ' . $missing->getMessage();
        }

        return $seen;
    }
}
";
    let text = Expression::Call(FunctionId(1), vec![int(100)]);
    let main =
        main_of(vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(int(0)))], Vec::new());
    let sources: [(&str, &[u8]); 2] = [("helpers.php", helpers), ("Uses.php", uses)];
    let (classes, mut functions) = mago_native::php::lower(&sources, b"App\\Uses", b"run", 1)?;
    functions.insert(0, main);

    let output =
        run(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })?;

    assert!(output.status.success(), "{} {}", output.status, String::from_utf8_lossy(&output.stderr));
    // PHP 8.5's own answer.
    assert_eq!(
        String::from_utf8(output.stdout)?,
        "*a*+b+ x,y 120 HI! own;*c*BY NAME! 24 *1*-*2* Call to undefined function App\\nothing()\n"
    );

    Ok(())
}

#[test]
fn a_package_s_reflection_function_describes_and_calls_functions_and_closures() -> Result<(), Box<dyn std::error::Error>>
{
    let source = br"<?php

namespace App\Tools {
    function pad(string $word, int $width, string $with = ' '): string
    {
        while (strlen($word) < $width) {
            $word .= $with;
        }

        return $word;
    }
}

namespace App {
    class Functions
    {
        private static function show(\ReflectionFunction $function): string
        {
            return $function->getName() . ' ' . $function->getShortName() . ' [' . $function->getNamespaceName() . '] '
                . $function->getNumberOfRequiredParameters() . '/' . $function->getNumberOfParameters()
                . ($function->inNamespace() ? ' spaced' : '') . ($function->isVariadic() ? ' variadic' : '')
                . ($function->isClosure() ? ' closure' : '') . ';';
        }

        public static function run(int $turns): string
        {
            $seen = '';
            for ($i = 0; $i < $turns; $i++) {
                $pad = new \ReflectionFunction('App\\Tools\\PAD');
                $seen = self::show($pad) . $pad->invoke('a', 3, '.') . ' ' . $pad->invokeArgs(['b', 2]) . '|;';
            }
            $seen .= self::show(new \ReflectionFunction('\\str_replace'));
            $seen .= self::show(new \ReflectionFunction('array_map'));
            $times = 3;
            $closure = new \ReflectionFunction(fn (int $n, int $by = 1) => $n * $times * $by);
            $seen .= $closure->getNumberOfRequiredParameters() . '/' . $closure->getNumberOfParameters() . ' '
                . $closure->invoke(2) . ' ' . $closure->invokeArgs([2, 5])
                . ($closure->isClosure() ? ' closure;' : ';');
            try {
                new \ReflectionFunction('App\\nothing');
            } catch (\ReflectionException $missing) {
                $seen .= $missing->getMessage() . ' ' . $missing->getCode();
            }

            return $seen;
        }
    }
}
";
    let text = Expression::Call(FunctionId(1), vec![int(100)]);
    let main =
        main_of(vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(int(0)))], Vec::new());
    let (classes, mut functions) =
        mago_native::php::lower(&[("Functions.php", &source[..])], b"App\\Functions", b"run", 1)?;
    functions.insert(0, main);

    let output =
        run(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })?;

    assert!(output.status.success(), "{} {}", output.status, String::from_utf8_lossy(&output.stderr));
    // PHP 8.5's own answer.
    assert_eq!(
        String::from_utf8(output.stdout)?,
        "App\\Tools\\pad pad [App\\Tools] 2/3 spaced;a.. b |;str_replace str_replace [] 3/4;\
         array_map array_map [] 2/3 variadic;1/2 6 30 closure;Function App\\nothing() does not exist 0\n"
    );

    Ok(())
}

#[test]
fn a_package_s_reflection_property_describes_and_reads_properties() -> Result<(), Box<dyn std::error::Error>> {
    let source = br"<?php

namespace App {
    class Account
    {
        public int $id = 7;
        protected string $owner = 'ada';
        private array $tags = ['a', 'b'];
    }

    class Properties
    {
        private static function show(\ReflectionProperty $property, object $of): string
        {
            $value = $property->getValue($of);

            return $property->getName() . ' ' . $property->getDeclaringClass()->getName() . ' '
                . ($property->isPublic() ? 'public' : '') . ($property->isProtected() ? 'protected' : '')
                . ($property->isPrivate() ? 'private' : '') . ($property->isStatic() ? ' static' : '') . ' '
                . (is_array($value) ? implode(',', $value) : $value) . ';';
        }

        public static function run(int $turns): string
        {
            $account = new Account();
            $seen = '';
            for ($i = 0; $i < $turns; $i++) {
                $seen = self::show(new \ReflectionProperty('App\\Account', 'id'), $account)
                    . self::show(new \ReflectionProperty($account, 'owner'), $account)
                    . self::show(new \ReflectionProperty('\\App\\Account', 'tags'), $account);
            }
            $plain = new \stdClass();
            $plain->added = 'late';
            $seen .= self::show(new \ReflectionProperty($plain, 'added'), $plain);
            try {
                new \ReflectionProperty('App\\Account', 'gone');
            } catch (\ReflectionException $missing) {
                $seen .= $missing->getMessage() . ';';
            }
            try {
                (new \ReflectionProperty('App\\Account', 'id'))->getValue($plain);
            } catch (\ReflectionException $wrong) {
                $seen .= $wrong->getMessage();
            }

            return $seen;
        }
    }
}
";
    let text = Expression::Call(FunctionId(1), vec![int(100)]);
    let main =
        main_of(vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(int(0)))], Vec::new());
    let (classes, mut functions) =
        mago_native::php::lower(&[("Properties.php", &source[..])], b"App\\Properties", b"run", 1)?;
    functions.insert(0, main);

    let output =
        run(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })?;

    assert!(output.status.success(), "{} {}", output.status, String::from_utf8_lossy(&output.stderr));
    // PHP 8.5's own answer.
    assert_eq!(
        String::from_utf8(output.stdout)?,
        "id App\\Account public 7;owner App\\Account protected ada;tags App\\Account private a,b;\
         added stdClass public late;Property App\\Account::$gone does not exist;\
         Given object is not an instance of the class this property was declared in\n"
    );

    Ok(())
}

#[test]
fn a_package_s_array_object_and_iterator_hold_and_walk_arrays() -> Result<(), Box<dyn std::error::Error>> {
    let source = br"<?php

namespace App {
    class Lists
    {
        public static function run(int $turns): string
        {
            $seen = '';
            for ($i = 0; $i < $turns; $i++) {
                $walked = '';
                $iterator = new \ArrayIterator(['a' => 1, 'b' => 2, 'c' => null]);
                foreach ($iterator as $key => $value) {
                    $walked .= $key . '=' . $value . $iterator->current() . ',';
                }
                for ($iterator->rewind(); $iterator->valid(); $iterator->next()) {
                    $walked .= $iterator->key() . $iterator->current();
                }
                $seen = $walked . ';' . count($iterator) . ';' . (isset($iterator['b']) ? 'y' : 'n')
                    . (isset($iterator['c']) ? 'y' : 'n') . ($iterator->offsetExists('c') ? 'y' : 'n');
            }
            $list = new \ArrayObject([10, 20]);
            $list[] = 30;
            $list['name'] = 'n';
            unset($list[0]);
            $seen .= ';' . count($list) . ';' . $list[1] . ';' . implode(',', $list->getArrayCopy()) . ';';
            $each = $list->getIterator();
            $list->append(40);
            foreach ($each as $value) {
                $seen .= $value . ' ';
            }
            $old = $list->exchangeArray([5]);
            $seen .= ';' . count($old) . count($list) . ($list instanceof \ArrayAccess ? ' access' : '')
                . ($list instanceof \Countable ? ' countable' : '')
                . ($list instanceof \IteratorAggregate ? ' aggregate' : '');
            $seen .= ';' . serialize($list) . serialize(new \ArrayIterator([3]));

            return $seen;
        }
    }
}
";
    let text = Expression::Call(FunctionId(1), vec![int(100)]);
    let main =
        main_of(vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(int(0)))], Vec::new());
    let (classes, mut functions) = mago_native::php::lower(&[("Lists.php", &source[..])], b"App\\Lists", b"run", 1)?;
    functions.insert(0, main);

    let output =
        run(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })?;

    assert!(output.status.success(), "{} {}", output.status, String::from_utf8_lossy(&output.stderr));
    // PHP 8.5's own answer.
    assert_eq!(
        String::from_utf8(output.stdout)?,
        "a=11,b=22,c=,a1b2c;3;yny;3;20;20,30,n;20 30 n 40 ;41 access countable aggregate;O:11:\"ArrayObject\":4:{i:0;i:0;i:1;a:1:{i:0;i:5;}i:2;a:0:{}i:3;N;}O:13:\"ArrayIterator\":4:{i:0;i:0;i:1;a:1:{i:0;i:3;}i:2;a:0:{}i:3;N;}\n"
    );

    Ok(())
}

#[test]
fn a_package_s_reflection_class_lists_and_finds_properties() -> Result<(), Box<dyn std::error::Error>> {
    let source = br"<?php

namespace App {
    class Person
    {
        public string $name = 'ada';
        private int $secret = 1;
        protected int $age = 36;
    }

    class Employee extends Person
    {
        public string $role = 'engineer';
        private int $desk = 4;
    }

    class Members
    {
        private static function named(array $properties): string
        {
            $seen = '';
            foreach ($properties as $property) {
                $seen .= $property->getDeclaringClass()->getShortName() . '.' . $property->getName() . ' ';
            }

            return $seen;
        }

        public static function run(int $turns): string
        {
            $seen = '';
            $class = new \ReflectionClass('App\\Employee');
            for ($i = 0; $i < $turns; $i++) {
                $seen = self::named($class->getProperties()) . ';'
                    . $class->getProperty('age')->getValue(new Employee()) . ';'
                    . ($class->hasProperty('name') ? 'y' : 'n') . ($class->hasProperty('secret') ? 'y' : 'n')
                    . ($class->hasProperty('desk') ? 'y' : 'n') . ';';
            }
            try {
                $class->getProperty('secret');
            } catch (\ReflectionException $hidden) {
                $seen .= $hidden->getMessage() . ';';
            }
            try {
                new \ReflectionProperty('App\\Employee', 'secret');
            } catch (\ReflectionException $hidden) {
                $seen .= $hidden->getMessage();
            }

            return $seen;
        }
    }
}
";
    let text = Expression::Call(FunctionId(1), vec![int(100)]);
    let main =
        main_of(vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(int(0)))], Vec::new());
    let (classes, mut functions) =
        mago_native::php::lower(&[("Members.php", &source[..])], b"App\\Members", b"run", 1)?;
    functions.insert(0, main);

    let output =
        run(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })?;

    assert!(output.status.success(), "{} {}", output.status, String::from_utf8_lossy(&output.stderr));
    // PHP 8.5's own answer.
    assert_eq!(
        String::from_utf8(output.stdout)?,
        "Employee.role Employee.desk Person.name Person.age ;36;yny;Property App\\Employee::$secret does not \
         exist;Property App\\Employee::$secret does not exist\n"
    );

    Ok(())
}

#[test]
fn a_package_s_stacks_queues_and_linked_lists_give_php_s_answers() -> Result<(), Box<dyn std::error::Error>> {
    let source = br"<?php

namespace App {
    class Stacks
    {
        private static function walked(\SplDoublyLinkedList $list): string
        {
            $seen = '';
            foreach ($list as $key => $value) {
                $seen .= $key . $value;
            }
            for ($list->rewind(); $list->valid(); $list->next()) {
                $seen .= $list->current() . $list->key();
            }

            return $seen;
        }

        public static function run(int $turns): string
        {
            $seen = '';
            $stack = new \SplStack();
            $queue = new \SplQueue();
            for ($i = 0; $i < $turns; $i++) {
                $stack = new \SplStack();
                $queue = new \SplQueue();
                foreach (['a', 'b', 'c'] as $letter) {
                    $stack->push($letter);
                    $queue->enqueue($letter);
                }
                $seen = self::walked($stack) . ';' . self::walked($queue) . ';' . $stack->top() . $stack->bottom()
                    . $stack[0] . $queue[0] . ';' . $stack->pop() . $queue->dequeue() . count($stack) . $queue->count();
            }
            $list = new \SplDoublyLinkedList();
            $list[] = 'x';
            $list->unshift('w');
            $list->add(2, 'z');
            $list->add(2, 'y');
            unset($list[0]);
            $list[0] = 'X';
            $seen .= ';' . self::walked($list) . ';' . $list->shift() . count($list) . ($list->isEmpty() ? 'e' : 'n')
                . (isset($list[1]) ? 'y' : 'n') . (isset($list[9]) ? 'y' : 'n')
                . ($stack instanceof \SplDoublyLinkedList ? ' list' : '')
                . ($queue instanceof \Countable ? ' countable' : '')
                . ($queue instanceof \Traversable ? ' traversable' : '') . ';';
            $empty = new \SplStack();
            try {
                $empty->pop();
            } catch (\RuntimeException $none) {
                $seen .= $none->getMessage() . ';';
            }
            try {
                $empty->top();
            } catch (\RuntimeException $none) {
                $seen .= $none->getMessage() . ';';
            }
            try {
                $seen .= $empty[3];
            } catch (\OutOfRangeException $none) {
                $seen .= $none->getMessage();
            }
            $seen .= ';' . $list->key() . ($list->valid() ? 'y' : 'n');
            $seen .= $list->setIteratorMode(\SplDoublyLinkedList::IT_MODE_LIFO) . $list->getIteratorMode() . $list[0] . self::walked($list);
            $list->rewind();
            $list->next();
            $list->prev();
            $seen .= $list->current() . $list->key() . ';';
            $seen .= $queue->setIteratorMode(\SplDoublyLinkedList::IT_MODE_DELETE) . self::walked($queue) . count($queue) . ';';
            $stack->push('d');
            $seen .= $stack->setIteratorMode(\SplStack::IT_MODE_LIFO + \SplStack::IT_MODE_DELETE) . self::walked($stack) . count($stack) . ';';
            try {
                $stack->setIteratorMode(0);
            } catch (\RuntimeException $frozen) {
                $seen .= $frozen->getMessage();
            }
            $seen .= ';' . serialize($list) . serialize($stack);

            return $seen;
        }
    }
}
";
    let text = Expression::Call(FunctionId(1), vec![int(100)]);
    let main =
        main_of(vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(int(0)))], Vec::new());
    let (classes, mut functions) = mago_native::php::lower(&[("Stacks.php", &source[..])], b"App\\Stacks", b"run", 1)?;
    functions.insert(0, main);

    let output =
        run(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })?;

    assert!(output.status.success(), "{} {}", output.status, String::from_utf8_lossy(&output.stderr));
    // PHP 8.5's own answer.
    assert_eq!(
        String::from_utf8(output.stdout)?,
        "2c1b0ac2b1a0;0a1b2ca0b1c2;caca;ca22;0X1y2zX0y1z2;X2nyn list countable traversable;\
         Can't pop from an empty datastructure;Can't peek at an empty datastructure;\
         SplDoublyLinkedList::offsetGet(): Argument #1 ($index) is out of range;3n22z1z0yz1y0z1;50b0c0;72d1b0a0;Iterators' LIFO/FIFO modes for SplStack/SplQueue objects are frozen;O:19:\"SplDoublyLinkedList\":3:{i:0;i:2;i:1;a:2:{i:0;s:1:\"y\";i:1;s:1:\"z\";}i:2;a:0:{}}O:8:\"SplStack\":3:{i:0;i:7;i:1;a:0:{}i:2;a:0:{}}\n"
    );

    Ok(())
}

#[test]
fn a_package_s_object_storage_keeps_objects_with_their_values() -> Result<(), Box<dyn std::error::Error>> {
    let source = br"<?php

namespace App {
    class Node
    {
        public function __construct(public string $name)
        {
        }
    }

    class Storage
    {
        private static function walked(\SplObjectStorage $storage): string
        {
            $seen = '';
            foreach ($storage as $index => $node) {
                $seen .= $index . $node->name . $storage->getInfo() . ',';
            }
            for ($storage->rewind(); $storage->valid(); $storage->next()) {
                $seen .= $storage->key() . $storage->current()->name . $storage[$storage->current()];
            }

            return $seen;
        }

        public static function run(int $turns): string
        {
            $first = new Node('a');
            $second = new Node('b');
            $third = new Node('c');
            $storage = new \SplObjectStorage();
            for ($i = 0; $i < $turns; $i++) {
                $storage = new \SplObjectStorage();
                $storage[$first] = 1;
                $storage[$second] = 2;
                $storage->offsetSet($third);
                $storage[$first] = 3;
            }
            $seen = self::walked($storage) . ';' . count($storage) . $storage->count()
                . (isset($storage[$first]) ? 'y' : 'n') . (isset($storage[$third]) ? 'y' : 'n')
                . ($storage->offsetExists($third) ? 'y' : 'n');
            unset($storage[$second]);
            $storage->rewind();
            $storage->setInfo('set');
            $seen .= ';' . count($storage) . $storage->getInfo() . $storage[$first]
                . ($storage instanceof \ArrayAccess ? ' access' : '') . ($storage instanceof \Iterator ? ' iterator' : '');
            try {
                $seen .= $storage[$second];
            } catch (\UnexpectedValueException $gone) {
                $seen .= ';' . $gone->getMessage();
            }
            $other = new \SplObjectStorage();
            $other[$second] = 'two';
            $other[$third] = 'three';
            $seen .= ';' . $storage->addAll($other) . $storage[$third] . $storage[$second];
            $storage->next();
            $seen .= $storage->removeAll($other) . $storage->key() . $storage->current()->name;
            $storage->addAll($other);
            $seen .= $storage->removeAllExcept($other) . $storage->current()->name;
            $seen .= $storage->addAll($storage) . $storage->removeAll($storage);
            $seen .= ';' . serialize($other);

            return $seen;
        }
    }
}
";
    let text = Expression::Call(FunctionId(1), vec![int(100)]);
    let main =
        main_of(vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(int(0)))], Vec::new());
    let (classes, mut functions) =
        mago_native::php::lower(&[("Storage.php", &source[..])], b"App\\Storage", b"run", 1)?;
    functions.insert(0, main);

    let output =
        run(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })?;

    assert!(output.status.success(), "{} {}", output.status, String::from_utf8_lossy(&output.stderr));
    // PHP 8.5's own answer.
    assert_eq!(
        String::from_utf8(output.stdout)?,
        "0a3,1b2,2c,0a31b22c;33yyy;2setset access iterator;Object not found;3threetwo10a2b20;O:16:\"SplObjectStorage\":2:{i:0;a:4:{i:0;O:8:\"App\\Node\":1:{s:4:\"name\";s:1:\"b\";}i:1;s:3:\"two\";i:2;O:8:\"App\\Node\":1:{s:4:\"name\";s:1:\"c\";}i:3;s:5:\"three\";}i:1;a:0:{}}\n"
    );

    Ok(())
}

#[test]
fn a_package_s_classes_extend_the_array_and_spl_classes() -> Result<(), Box<dyn std::error::Error>> {
    let source = br"<?php

namespace App {
    class Node
    {
        public function __construct(public string $name)
        {
        }
    }

    class Bag extends \ArrayObject
    {
        public string $log = '';

        public function offsetSet(mixed $key, mixed $value): void
        {
            $this->log .= 's';
            parent::offsetSet($key, $value);
        }
    }

    class Nodes extends \SplObjectStorage
    {
        public function names(): string
        {
            $seen = '';
            foreach ($this as $node) {
                $seen .= $node->name;
            }

            return $seen;
        }
    }

    class Jobs extends \SplQueue
    {
        protected string $kind = 'k';
        private int $hidden = 7;

        public function drain(): string
        {
            $seen = '';
            while (!$this->isEmpty()) {
                $seen .= $this->dequeue();
            }

            return $seen;
        }
    }

    class Extending
    {
        public static function run(int $turns): string
        {
            $seen = '';
            for ($i = 0; $i < $turns; $i++) {
                $bag = new Bag(['a' => 1]);
                $bag['b'] = 2;
                $bag[] = 3;
                $walked = '';
                foreach ($bag as $key => $value) {
                    $walked .= $key . $value;
                }
                $nodes = new Nodes();
                $nodes[new Node('x')] = 1;
                $nodes->offsetSet(new Node('y'));
                $jobs = new Jobs();
                $jobs->enqueue('p');
                $jobs[] = 'q';
                $seen = $walked . ';' . $bag['b'] . count($bag) . $bag->log . (isset($bag['a']) ? 'y' : 'n') . ';'
                    . $nodes->names() . count($nodes) . ';' . count($jobs) . $jobs->drain() . count($jobs)
                    . ($bag instanceof \ArrayObject ? ' array' : '') . ($jobs instanceof \SplQueue ? ' queue' : '')
                    . ($jobs instanceof \Countable ? ' countable' : '');
                $seen .= ';' . serialize($bag) . serialize($nodes) . serialize($jobs) . serialize(new Jobs());
            }

            return $seen;
        }
    }
}
";
    let text = Expression::Call(FunctionId(1), vec![int(100)]);
    let main =
        main_of(vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(int(0)))], Vec::new());
    let (classes, mut functions) =
        mago_native::php::lower(&[("Extending.php", &source[..])], b"App\\Extending", b"run", 1)?;
    functions.insert(0, main);

    let output =
        run(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })?;

    assert!(output.status.success(), "{} {}", output.status, String::from_utf8_lossy(&output.stderr));
    // PHP 8.5's own answer.
    assert_eq!(
        String::from_utf8(output.stdout)?,
        "a1b203;23ssy;xy2;2pq0 array queue countable;O:7:\"App\\Bag\":4:{i:0;i:0;i:1;a:3:{s:1:\"a\";i:1;s:1:\"b\";i:2;i:0;i:3;}i:2;a:1:{s:3:\"log\";s:2:\"ss\";}i:3;N;}O:9:\"App\\Nodes\":2:{i:0;a:4:{i:0;O:8:\"App\\Node\":1:{s:4:\"name\";s:1:\"x\";}i:1;i:1;i:2;O:8:\"App\\Node\":1:{s:4:\"name\";s:1:\"y\";}i:3;N;}i:1;a:0:{}}O:8:\"App\\Jobs\":3:{i:0;i:4;i:1;a:0:{}i:2;a:2:{s:7:\"\0*\0kind\";s:1:\"k\";s:16:\"\0App\\Jobs\0hidden\";i:7;}}O:8:\"App\\Jobs\":3:{i:0;i:4;i:1;a:0:{}i:2;a:2:{s:7:\"\0*\0kind\";s:1:\"k\";s:16:\"\0App\\Jobs\0hidden\";i:7;}}\n"
    );

    Ok(())
}

#[test]
fn a_package_s_fixed_array_holds_a_set_number_of_values() -> Result<(), Box<dyn std::error::Error>> {
    let source = br"<?php

namespace App;

class Slots
{
    private static function refused(\SplFixedArray $slots, mixed $at): string
    {
        try {
            $slots[$at] = 1;

            return 'written';
        } catch (\Throwable $refused) {
            return $refused->getMessage();
        }
    }

    private static function appended(\SplFixedArray $slots): string
    {
        try {
            $slots[] = 1;

            return 'appended';
        } catch (\Error $refused) {
            return $refused->getMessage();
        }
    }

    public static function run(int $turns): string
    {
        $slots = new \SplFixedArray(3);
        $slots[0] = 'a';
        $slots['1'] = 'b';
        $seen = $slots->getSize() . \count($slots) . $slots[0] . $slots[1]
            . (isset($slots[0]) ? ' set' : ' unset') . (isset($slots[2]) ? ' set' : ' unset')
            . (isset($slots[9]) ? ' set' : ' unset') . ';';
        foreach ($slots as $at => $value) {
            $seen = $seen . $at . '=' . $value . ' ';
        }
        unset($slots[0]);
        $seen = $seen . ($slots[0] === null ? 'gone' : 'kept') . ';' . self::refused($slots, -1) . ';'
            . self::refused($slots, 3) . ';' . self::refused($slots, 'x') . ';' . self::appended($slots) . ';';
        $slots->setSize(5);
        $seen = $seen . $slots->getSize() . ($slots[4] === null ? 'null' : 'held');
        $slots->setSize(2);
        $from = \SplFixedArray::fromArray([2 => 'x', 4 => 'y']);
        $listed = \SplFixedArray::fromArray([2 => 'x', 4 => 'y'], false);
        $seen = $seen . $slots->getSize() . ';' . $from->getSize() . $from[4] . $listed->getSize() . $listed[0] . ';';
        try {
            \SplFixedArray::fromArray(['k' => 1]);
        } catch (\InvalidArgumentException $named) {
            $seen = $seen . $named->getMessage() . ';';
        }
        try {
            new \SplFixedArray(-1);
        } catch (\ValueError $short) {
            $seen = $seen . $short->getMessage() . ';';
        }

        return $seen . \serialize($from) . \call_user_func('json_encode', $slots->toArray())
            . ($from instanceof \ArrayAccess && $from instanceof \Countable ? ' array' : ' other');
    }
}
";
    let text = Expression::Call(FunctionId(1), vec![int(100)]);
    let main =
        main_of(vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(int(0)))], Vec::new());
    let (classes, mut functions) = mago_native::php::lower(&[("Slots.php", &source[..])], b"App\\Slots", b"run", 1)?;
    functions.insert(0, main);

    let output =
        run(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })?;

    assert!(output.status.success(), "{} {}", output.status, String::from_utf8_lossy(&output.stderr));
    // PHP 8.5's own answer.
    assert_eq!(
        String::from_utf8(output.stdout)?,
        "33ab set unset unset;0=a 1=b 2= gone;Index invalid or out of range;Index invalid or out of range;Can\
         not access offset of type string on SplFixedArray;[] operator not supported for SplFixedArray\
         ;5null2;5y2x;array must contain only positive integer keys;SplFixedArray::__construct(): Argument #\
         1 ($size) must be greater than or equal to 0;O:13:\"SplFixedArray\":5:{i:0;N;i:1;N;i:2;s:1:\"x\";i:3\
         ;N;i:4;s:1:\"y\";}[null,\"b\"] array\n"
    );

    Ok(())
}

#[test]
fn a_package_s_heaps_and_priority_queues_give_php_s_answers() -> Result<(), Box<dyn std::error::Error>> {
    let source = br"<?php

namespace App;

class Heaps
{
    private static function drained(\SplMinHeap $heap): string
    {
        $seen = '';
        foreach ($heap as $left => $value) {
            $seen = $seen . $left . ':' . $value . ' ';
        }

        return $seen . $heap->count();
    }

    public static function run(int $turns): string
    {
        $least = new \SplMinHeap();
        $most = new \SplMaxHeap();
        foreach ([5, 3, 9, 1, 7, 2, 8, 6, 4, 0] as $value) {
            $least->insert($value);
            $most->insert($value);
        }
        $seen = $least->top() . ' ' . $most->top() . ' ' . $least->extract() . $least->extract() . $most->extract()
            . ' ' . $least->count() . ($least->isEmpty() ? ' empty' : ' full') . ';' . self::drained($least) . ';';
        $queue = new \SplPriorityQueue();
        foreach (['a', 'b', 'c', 'd', 'e', 'f', 'g'] as $at => $name) {
            $queue->insert($name, $at % 3);
        }
        $seen = $seen . \count($queue) . $queue->top() . $queue->getExtractFlags() . ' ';
        while ($queue->valid()) {
            $seen = $seen . $queue->extract();
        }
        $queue->insert('low', 1);
        $queue->insert('high', 2);
        $queue->setExtractFlags(\SplPriorityQueue::EXTR_BOTH);
        $both = $queue->top();
        $seen = $seen . ' ' . $both['data'] . $both['priority'];
        $queue->setExtractFlags(\SplPriorityQueue::EXTR_PRIORITY);
        $seen = $seen . ' ' . $queue->extract() . $queue->key() . ';';
        try {
            $queue->setExtractFlags(0);
        } catch (\RuntimeException $none) {
            $seen = $seen . $none->getMessage() . ';';
        }
        try {
            (new \SplMinHeap())->top();
        } catch (\RuntimeException $peeked) {
            $seen = $seen . $peeked->getMessage() . ';';
        }
        try {
            (new \SplPriorityQueue())->extract();
        } catch (\RuntimeException $drawn) {
            $seen = $seen . $drawn->getMessage() . ';';
        }

        return $seen . \serialize($most) . \serialize($queue)
            . ($most instanceof \SplHeap && $most instanceof \Countable ? ' heap' : ' other');
    }
}
";
    let text = Expression::Call(FunctionId(1), vec![int(100)]);
    let main =
        main_of(vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(int(0)))], Vec::new());
    let (classes, mut functions) = mago_native::php::lower(&[("Heaps.php", &source[..])], b"App\\Heaps", b"run", 1)?;
    functions.insert(0, main);

    let output =
        run(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })?;

    assert!(output.status.success(), "{} {}", output.status, String::from_utf8_lossy(&output.stderr));
    // PHP 8.5's own answer.
    assert_eq!(
        String::from_utf8(output.stdout)?,
        "0 9 019 8 full;7:2 6:3 5:4 4:5 3:6 2:7 1:8 0:9 0;7c1 cfebdag high2 20;Must specify at least one extr\
         act flag;Can't peek at an empty heap;Can't extract from an empty heap;O:10:\"SplMaxHeap\":2:{i:0;a:0\
         :{}i:1;a:2:{s:5:\"flags\";i:0;s:13:\"heap_elements\";a:9:{i:0;i:8;i:1;i:7;i:2;i:5;i:3;i:6;i:4;i:3;i:\
         5;i:2;i:6;i:0;i:7;i:1;i:8;i:4;}}}O:16:\"SplPriorityQueue\":2:{i:0;a:0:{}i:1;a:2:{s:5:\"flags\";i:2;s\
         :13:\"heap_elements\";a:1:{i:0;a:2:{s:4:\"data\";s:3:\"low\";s:8:\"priority\";i:1;}}}} heap\n"
    );

    Ok(())
}

#[test]
fn a_package_s_iterators_over_another_give_php_s_answers() -> Result<(), Box<dyn std::error::Error>> {
    let source = br"<?php

namespace App;

class Walks
{
    private static function walked(\Traversable $walk): string
    {
        $seen = '';
        foreach ($walk as $key => $value) {
            $seen = $seen . $key . $value;
        }

        return $seen . ';';
    }

    public static function run(int $turns): string
    {
        $letters = new \ArrayIterator(['a', 'b', 'c', 'd', 'e']);
        $seen = self::walked(new \IteratorIterator($letters))
            . self::walked(new \CallbackFilterIterator($letters, fn($value, $key) => $key % 2 === 0))
            . self::walked(new \LimitIterator($letters, 1, 3)) . self::walked(new \LimitIterator($letters, 3))
            . self::walked(new \EmptyIterator()) . self::walked(new \IteratorIterator(new \ArrayObject([7, 8])));
        $endless = new \InfiniteIterator(new \ArrayIterator(['x', 'y']));
        $taken = 0;
        foreach ($endless as $value) {
            $seen = $seen . $value;
            $taken++;
            if ($taken === 5) {
                break;
            }
        }
        $once = new \NoRewindIterator(new \ArrayIterator([1, 2, 3]));
        foreach ($once as $value) {
            $seen = $seen . $value;
            break;
        }
        $seen = $seen . ';' . self::walked($once);
        $limited = new \LimitIterator($letters, 2, 2);
        $limited->rewind();
        $seen = $seen . $limited->getPosition() . $limited->current() . $limited->key()
            . $limited->getInnerIterator()->current() . ';';
        try {
            new \IteratorIterator([1]);
        } catch (\TypeError $listed) {
            $seen = $seen . $listed->getMessage() . ';';
        }
        try {
            new \LimitIterator($letters, -1);
        } catch (\ValueError $short) {
            $seen = $seen . $short->getMessage() . ';';
        }
        try {
            (new \EmptyIterator())->current();
        } catch (\BadMethodCallException $none) {
            $seen = $seen . $none->getMessage() . ';';
        }

        return $seen . ($endless instanceof \Traversable ? 'walks' : 'other');
    }
}
";
    let text = Expression::Call(FunctionId(1), vec![int(100)]);
    let main =
        main_of(vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(int(0)))], Vec::new());
    let (classes, mut functions) = mago_native::php::lower(&[("Walks.php", &source[..])], b"App\\Walks", b"run", 1)?;
    functions.insert(0, main);

    let output =
        run(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })?;

    assert!(output.status.success(), "{} {}", output.status, String::from_utf8_lossy(&output.stderr));
    // PHP 8.5's own answer.
    assert_eq!(
        String::from_utf8(output.stdout)?,
        "0a1b2c3d4e;0a2c4e;1b2c3d;3d4e;;0718;xyxyx1;011223;2c2c;IteratorIterator::__construct(): Argument #1 \
         ($iterator) must be of type Traversable, array given;LimitIterator::__construct(): Argument #2 ($off\
         set) must be greater than or equal to 0;Accessing the value of an EmptyIterator;walks\n"
    );

    Ok(())
}

#[test]
fn a_package_s_recursive_iterators_walk_arrays_within_arrays() -> Result<(), Box<dyn std::error::Error>> {
    let source = br"<?php

namespace App;

class Trees
{
    private static function walked(mixed $walk): string
    {
        $seen = '';
        foreach ($walk as $key => $value) {
            $seen = $seen . $walk->getDepth() . $key . (\is_array($value) ? '*' : $value) . ' ';
        }

        return $seen . ';';
    }

    public static function run(int $turns): string
    {
        $tree = new \RecursiveArrayIterator(['a' => 1, 'b' => ['c' => 2, 'd' => ['e' => 3]], 'f' => [], 'g' => 4]);
        $seen = self::walked(new \RecursiveIteratorIterator($tree))
            . self::walked(new \RecursiveIteratorIterator($tree, \RecursiveIteratorIterator::SELF_FIRST))
            . self::walked(new \RecursiveIteratorIterator($tree, \RecursiveIteratorIterator::CHILD_FIRST));
        $shallow = new \RecursiveIteratorIterator($tree, \RecursiveIteratorIterator::SELF_FIRST);
        $shallow->setMaxDepth(0);
        $seen = $seen . self::walked($shallow) . $shallow->getMaxDepth() . ';';
        try {
            new \RecursiveIteratorIterator(new \ArrayIterator([1]));
        } catch (\InvalidArgumentException $flat) {
            $seen = $seen . $flat->getMessage() . ';';
        }

        return $seen . \count($tree) . ($tree instanceof \ArrayIterator ? ' array' : ' other');
    }
}
";
    let text = Expression::Call(FunctionId(1), vec![int(100)]);
    let main =
        main_of(vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(int(0)))], Vec::new());
    let (classes, mut functions) = mago_native::php::lower(&[("Trees.php", &source[..])], b"App\\Trees", b"run", 1)?;
    functions.insert(0, main);

    let output =
        run(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })?;

    assert!(output.status.success(), "{} {}", output.status, String::from_utf8_lossy(&output.stderr));
    // PHP 8.5's own answer.
    assert_eq!(
        String::from_utf8(output.stdout)?,
        "0a1 1c2 2e3 0g4 ;0a1 0b* 1c2 1d* 2e3 0f* 0g4 ;0a1 1c2 2e3 1d* 0b* 0f* 0g4 ;0a1 0b* 0f* 0g4 ;0;An ins\
         tance of RecursiveIterator or IteratorAggregate creating it is required;4 array\n"
    );

    Ok(())
}

#[test]
fn a_package_s_filter_iterator_keeps_what_its_class_accepts() -> Result<(), Box<dyn std::error::Error>> {
    let source = br"<?php

namespace App;

class Longer extends \FilterIterator
{
    private int $asked = 0;

    public function __construct(mixed $words, private int $least)
    {
        parent::__construct($words);
    }

    public function accept(): bool
    {
        $this->asked++;

        return \strlen($this->current()) >= $this->least;
    }

    public function asked(): int
    {
        return $this->asked;
    }
}

class Filters
{
    public static function run(int $turns): string
    {
        $words = new \ArrayIterator(['a', 'bbb', 'cc', 'dddd']);
        $longer = new Longer($words, 3);
        $seen = '';
        foreach ($longer as $key => $word) {
            $seen = $seen . $key . $word . ' ';
        }
        $seen = $seen . $longer->asked() . ';';
        $longer->rewind();
        $seen = $seen . $longer->current() . $longer->key();
        $longer->next();
        $seen = $seen . $longer->current() . $longer->getInnerIterator()->key() . ';';
        $none = new Longer($words, 9);
        foreach ($none as $word) {
            $seen = $seen . $word;
        }

        return $seen . ($none->valid() ? 'left' : 'none') . ($none instanceof \FilterIterator ? ' filter' : ' other')
            . ($none instanceof \Traversable ? ' walks' : ' still');
    }
}
";
    let text = Expression::Call(FunctionId(1), vec![int(100)]);
    let main =
        main_of(vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(int(0)))], Vec::new());
    let (classes, mut functions) =
        mago_native::php::lower(&[("Filters.php", &source[..])], b"App\\Filters", b"run", 1)?;
    functions.insert(0, main);

    let output =
        run(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })?;

    assert!(output.status.success(), "{} {}", output.status, String::from_utf8_lossy(&output.stderr));
    // PHP 8.5's own answer.
    assert_eq!(String::from_utf8(output.stdout)?, "1bbb 3dddd 4;bbb1dddd3;none filter walks\n");

    Ok(())
}

#[test]
fn a_package_s_parameters_take_php_s_interfaces() -> Result<(), Box<dyn std::error::Error>> {
    let source = br"<?php

namespace App;

use Countable;

class Bag implements Countable, \IteratorAggregate
{
    public function __construct(private array $held)
    {
    }

    public function count(): int
    {
        return \count($this->held);
    }

    public function getIterator(): \Traversable
    {
        return new \ArrayIterator($this->held);
    }
}

class Takes
{
    private static function sized(Countable $bag): int
    {
        return $bag->count();
    }

    private static function walked(\Traversable $walk): string
    {
        $seen = '';
        foreach ($walk as $value) {
            $seen = $seen . $value;
        }

        return $seen;
    }

    private static function first(?\Iterator $walk): string
    {
        return $walk === null ? 'none' : $walk->current();
    }

    private static function at(\ArrayAccess $entries): string
    {
        return $entries['b'];
    }

    public static function run(int $turns): string
    {
        $bag = new Bag(['a', 'b', 'c']);
        $seen = self::sized($bag) . self::walked($bag) . self::walked(new \ArrayIterator(['d', 'e']))
            . self::first(new \ArrayIterator(['f'])) . self::first(null)
            . self::at(new \ArrayObject(['b' => 'g']));
        try {
            self::sized(7);
        } catch (\TypeError $number) {
            $seen = $seen . ' refused';
        }

        return $seen;
    }
}
";
    let text = Expression::Call(FunctionId(1), vec![int(100)]);
    let main =
        main_of(vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(int(0)))], Vec::new());
    let (classes, mut functions) = mago_native::php::lower(&[("Takes.php", &source[..])], b"App\\Takes", b"run", 1)?;
    functions.insert(0, main);

    let output =
        run(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })?;

    assert!(output.status.success(), "{} {}", output.status, String::from_utf8_lossy(&output.stderr));
    // PHP 8.5's own answer.
    assert_eq!(String::from_utf8(output.stdout)?, "3abcdefnoneg refused\n");

    Ok(())
}

#[test]
fn a_package_s_heaps_order_by_their_class_s_compare() -> Result<(), Box<dyn std::error::Error>> {
    let source = br"<?php

namespace App;

class Shortest extends \SplHeap
{
    public bool $fails = false;

    protected function compare(mixed $one, mixed $other): int
    {
        if ($this->fails) {
            throw new \LogicException('no order');
        }

        return \strlen($other) - \strlen($one);
    }
}

class Least extends \SplMinHeap
{
}

class Latest extends \SplPriorityQueue
{
    public function compare(mixed $one, mixed $other): int
    {
        return $other - $one;
    }
}

class Orders
{
    public static function run(int $turns): string
    {
        $words = new Shortest();
        foreach (['ccc', 'a', 'dddd', 'bb', 'eeeee'] as $word) {
            $words->insert($word);
        }
        $seen = $words->count() . $words->top() . $words->extract() . ' ';
        foreach ($words as $left => $word) {
            $seen = $seen . $left . $word . ' ';
        }
        $least = new Least();
        foreach ([3, 1, 2] as $value) {
            $least->insert($value);
        }
        $seen = $seen . $least->extract() . $least->extract() . $least->extract() . ';';
        $queue = new Latest();
        $queue->insert('late', 9);
        $queue->insert('soon', 1);
        $queue->insert('then', 5);
        $queue->setExtractFlags(\SplPriorityQueue::EXTR_DATA);
        $seen = $seen . $queue->extract() . $queue->extract() . $queue->extract() . ';';
        $words->insert('x');
        $words->fails = true;
        try {
            $words->insert('yy');
        } catch (\LogicException $thrown) {
            $seen = $seen . $thrown->getMessage();
        }
        $seen = $seen . ($words->isCorrupted() ? ' corrupted ' : ' sound ') . $words->count() . ';';
        try {
            $words->top();
        } catch (\RuntimeException $refused) {
            $seen = $seen . $refused->getMessage();
        }
        $words->recoverFromCorruption();
        $words->fails = false;

        return $seen . $words->top() . ($least instanceof \SplMinHeap ? ' min' : ' other')
            . ($words instanceof \SplHeap ? ' heap' : ' other');
    }
}
";
    let text = Expression::Call(FunctionId(1), vec![int(100)]);
    let main =
        main_of(vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(int(0)))], Vec::new());
    let (classes, mut functions) = mago_native::php::lower(&[("Orders.php", &source[..])], b"App\\Orders", b"run", 1)?;
    functions.insert(0, main);

    let output =
        run(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })?;

    assert!(output.status.success(), "{} {}", output.status, String::from_utf8_lossy(&output.stderr));
    // PHP 8.5's own answer.
    assert_eq!(
        String::from_utf8(output.stdout)?,
        "5aa 3bb 2ccc 1dddd 0eeeee 123;soonthenlate;no order corrupted 2;Heap is corrupted, heap properties a\
         re no longer ensured.x min heap\n"
    );

    Ok(())
}

#[test]
fn a_package_s_file_iterators_walk_a_directory() -> Result<(), Box<dyn std::error::Error>> {
    let root = std::env::temp_dir().join(format!("sharp-walk-{}", std::process::id()));
    std::fs::create_dir_all(root.join("b/c"))?;
    std::fs::write(root.join("a.txt"), "abc")?;
    std::fs::write(root.join("b/.h"), "")?;
    std::fs::write(root.join("b/c/d.tar.gz"), "x")?;
    let source = br"<?php

namespace App;

class Files
{
    private static function sorted(array $found): string
    {
        $order = new \SplMinHeap();
        foreach ($found as $one) {
            $order->insert($one);
        }
        $seen = '';
        foreach ($order as $one) {
            $seen = $seen . $one . ' ';
        }

        return $seen . ';';
    }

    public static function run(int $turns): string
    {
        $root = 'ROOT';
        $found = [];
        foreach (new \DirectoryIterator($root . '/') as $file) {
            $found[] = $file->getFilename() . ($file->isDot() ? '*' : '') . ($file->isDir() ? '/' : $file->getSize());
        }
        $seen = self::sorted($found);
        $found = [];
        foreach (new \FilesystemIterator($root) as $path => $file) {
            $found[] = $file->getFilename() . '=' . $file->getType() . ($path === $file->getPathname() ? '' : '?');
        }
        $seen = $seen . self::sorted($found);
        $flags = \FilesystemIterator::KEY_AS_FILENAME + \FilesystemIterator::CURRENT_AS_PATHNAME;
        $named = new \FilesystemIterator($root, $flags);
        $found = [];
        foreach ($named as $name => $path) {
            $found[] = $name . ($path === $root . '/' . $name ? '' : $path);
        }
        $seen = $seen . $named->getFlags() . ' ' . self::sorted($found);
        $walk = new \RecursiveIteratorIterator(
            new \RecursiveDirectoryIterator($root, \FilesystemIterator::SKIP_DOTS),
            \RecursiveIteratorIterator::SELF_FIRST,
        );
        $found = [];
        foreach ($walk as $file) {
            $found[] = $walk->getSubPathname() . '@' . $walk->getDepth() . $file->getExtension()
                . $file->getBasename('.gz') . ($file->isFile() ? 'f' : 'd');
        }
        $seen = $seen . self::sorted($found);
        foreach (['b/c/d.tar.gz/', 'a', '/', '', 'x/.h'] as $path) {
            $info = new \SplFileInfo($path);
            $seen = $seen . $info->getPathname() . ',' . $info->getFilename() . ',' . $info->getPath() . ','
                . $info->getExtension() . ',' . $info->getBasename() . ';';
        }
        try {
            (new \SplFileInfo('nope'))->getSize();
        } catch (\RuntimeException $unread) {
            $seen = $seen . $unread->getMessage() . ';';
        }
        try {
            new \DirectoryIterator('nope');
        } catch (\UnexpectedValueException $unopened) {
            $seen = $seen . $unopened->getMessage() . ';';
        }
        try {
            new \FilesystemIterator('');
        } catch (\ValueError $empty) {
            $seen = $seen . $empty->getMessage() . ';';
        }

        return $seen . (new \SplFileInfo($root))->getRealPath() . (\is_file($root . '/a.txt') ? '' : '?');
    }
}
";
    let source = String::from_utf8(source.to_vec())?.replace("ROOT", &root.to_string_lossy());
    let text = Expression::Call(FunctionId(1), vec![int(100)]);
    let main =
        main_of(vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(int(0)))], Vec::new());
    let (classes, mut functions) =
        mago_native::php::lower(&[("Files.php", source.as_bytes())], b"App\\Files", b"run", 1)?;
    functions.insert(0, main);

    let output =
        run(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })?;
    let real = std::fs::canonicalize(&root)?;
    std::fs::remove_dir_all(&root)?;

    assert!(output.status.success(), "{} {}", output.status, String::from_utf8_lossy(&output.stderr));
    // PHP 8.5's own answer.
    let expected = ".*/ ..*/ a.txt3 b/ ;a.txt=file b=dir ;288 . .. a.txt b ;a.txt@0txta.txtf b/.h@1h.hf b/c/d.tar.gz@2gz\
                    d.tarf b/c@1cd b@0bd ;b/c/d.tar.gz,d.tar.gz,b/c,gz,d.tar.gz;a,a,,,a;/,/,,,;,,,,;x/.h,.h,x,h,.h;SplFi\
                    leInfo::getSize(): stat failed for nope;DirectoryIterator::__construct(nope): Failed to open directo\
                    ry: No such file or directory;FilesystemIterator::__construct(): Argument #1 ($directory) must not b\
                    e empty;ROOT\n"
        .replace("ROOT", &real.to_string_lossy());
    assert_eq!(String::from_utf8(output.stdout)?, expected);

    Ok(())
}

#[test]
fn a_package_s_iterators_that_join_look_ahead_and_filter_trees() -> Result<(), Box<dyn std::error::Error>> {
    let source = br"<?php

namespace App;

class Joins
{
    public static function run(int $turns): string
    {
        $joined = new \AppendIterator();
        $joined->append(new \ArrayIterator([]));
        $joined->append(new \ArrayIterator([1, 2]));
        $joined->append(new \ArrayIterator(['x' => 3]));
        $seen = '';
        foreach ($joined as $key => $value) {
            $seen = $seen . $key . $value . $joined->getIteratorIndex() . ' ';
        }
        $seen = $seen . ($joined->valid() ? 'more' : 'done') . ';';
        $ahead = new \CachingIterator(new \ArrayIterator(['a', 'b', 'c']));
        foreach ($ahead as $value) {
            $seen = $seen . $value . ($ahead->hasNext() ? ',' : '.') . (string) $ahead;
        }
        $cached = new \CachingIterator(new \ArrayIterator(['q' => 'r', 's' => 't']), \CachingIterator::FULL_CACHE);
        foreach ($cached as $value) {
            $seen = $seen . $value;
        }
        foreach ($cached->getCache() as $key => $value) {
            $seen = $seen . $key . $value;
        }
        try {
            $seen = $seen . $cached->__toString();
        } catch (\BadMethodCallException $unread) {
            $seen = $seen . ';' . $unread->getMessage();
        }
        $tree = new \RecursiveCallbackFilterIterator(
            new \RecursiveArrayIterator([1, [2, 3, [4]], 5]),
            fn($value, $key, $inner) => $value !== 3,
        );
        $walk = new \RecursiveIteratorIterator($tree);
        foreach ($walk as $key => $value) {
            $seen = $seen . ' ' . $key . $value . $walk->getDepth();
        }

        return $seen . ($tree instanceof \CallbackFilterIterator ? ' filter' : ' other');
    }
}
";
    let text = Expression::Call(FunctionId(1), vec![int(100)]);
    let main =
        main_of(vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(int(0)))], Vec::new());
    let (classes, mut functions) = mago_native::php::lower(&[("Joins.php", &source[..])], b"App\\Joins", b"run", 1)?;
    functions.insert(0, main);

    let output =
        run(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })?;

    assert!(output.status.success(), "{} {}", output.status, String::from_utf8_lossy(&output.stderr));
    // PHP 8.5's own answer.
    assert_eq!(
        String::from_utf8(output.stdout)?,
        "011 121 x32 done;a,ab,bc.crtqrst;CachingIterator does not fetch string value (see CachingIterator::_\
         _construct) 010 021 042 250 filter\n"
    );

    Ok(())
}

#[test]
fn a_package_s_names_of_php_s_classes_and_interfaces() -> Result<(), Box<dyn std::error::Error>> {
    let source = br"<?php

namespace App;

use Generator;

class Watcher implements \SplObserver
{
    public function update(\SplSubject $subject): void
    {
    }
}

class Named
{
    private static function letters(?Generator $none): string
    {
        return $none === null ? 'ab' : 'c';
    }

    private static function watched(\SplObserver $watcher): string
    {
        return \SplObserver::class;
    }

    public static function run(int $turns): string
    {
        return self::letters(null) . ' ' . \ArrayIterator::class . ' ' . Missing::class . ' ' . \Closure::class . ' '
            . self::watched(new Watcher());
    }
}
";
    let text = Expression::Call(FunctionId(1), vec![int(100)]);
    let main =
        main_of(vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(int(0)))], Vec::new());
    let (classes, mut functions) = mago_native::php::lower(&[("Named.php", &source[..])], b"App\\Named", b"run", 1)?;
    functions.insert(0, main);

    let output =
        run(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })?;

    assert!(output.status.success(), "{} {}", output.status, String::from_utf8_lossy(&output.stderr));
    // PHP 8.5's own answer.
    assert_eq!(String::from_utf8(output.stdout)?, "ab ArrayIterator App\\Missing Closure SplObserver\n");

    Ok(())
}

#[test]
fn a_package_s_exceptions_give_php_s_answers() -> Result<(), Box<dyn std::error::Error>> {
    let source = br"<?php

class Refused extends \InvalidArgumentException {}

class Guard
{
    private static function half(int $value): int
    {
        if ($value % 2 !== 0) {
            throw new Refused('odd ' . $value);
        }
        if ($value === 0) {
            throw new \RuntimeException('zero', 3);
        }

        return intdiv($value, 2);
    }

    public static function run(int $turns): string
    {
        $out = '';
        for ($i = 0; $i < $turns; $i++) {
            $out = '';
            foreach ([4, 7, 0] as $value) {
                try {
                    $out = $out . self::half((int) $value) . ';';
                } catch (\LogicException $refused) {
                    $out = $out . $refused->getMessage() . ';';
                } catch (\RuntimeException | \TypeError $other) {
                    $out = $out . $other->getMessage() . ';';
                } finally {
                    $out = $out . '.';
                }
            }
        }

        return $out;
    }
}
";
    let text = Expression::Call(FunctionId(1), vec![int(1000)]);
    let main =
        main_of(vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(int(0)))], Vec::new());
    let (classes, mut functions) = mago_native::php::lower(&[("Guard.php", &source[..])], b"Guard", b"run", 1)?;
    functions.insert(0, main);

    let output =
        run(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })?;

    assert!(output.status.success(), "{} {}", output.status, String::from_utf8_lossy(&output.stderr));
    assert_eq!(String::from_utf8(output.stdout)?, "2;.odd 7;.zero;.\n");

    Ok(())
}

#[test]
fn a_package_s_trait_names_the_class_it_imports_by_its_full_name() -> Result<(), Box<dyn std::error::Error>> {
    let tags = br"<?php

namespace Lib\Concerns;

use Lib\Attributes\Tag;

trait Tags
{
    public static function tagName(): string
    {
        $names = [Tag::class];
        $reflection = new \ReflectionClass(static::class);
        foreach ([1] as $each) {
            array_push($names, ...$reflection->getAttributes(Tag::class, \ReflectionAttribute::IS_INSTANCEOF));
        }

        $box = (new \Lib\Box($reflection->getAttributes(Tag::class, \ReflectionAttribute::IS_INSTANCEOF)));

        foreach ([1] as $each) {
            $box->push(...$reflection->getAttributes(Tag::class, \ReflectionAttribute::IS_INSTANCEOF));
        }

        return implode(',', $names) . count($box->items);
    }
}
";
    let tag = br"<?php

namespace Lib\Attributes;

class Tag
{
    public function __construct(public string $name = '')
    {
    }
}
";
    let boxed = b"<?php

namespace Lib;

class Box
{
    public $items;

    public function __construct($items = [])
    {
        $this->items = is_array($items) ? $items : [];
    }

    public function push(...$values)
    {
        foreach ($values as $value) {
            $this->items[] = $value;
        }

        return $this;
    }
}
";
    let item = br"<?php

namespace Lib;

class Item
{
    use \Lib\Concerns\Tags;

    public static function run(int $n): string
    {
        return static::tagName();
    }
}
";
    let text = Expression::Call(FunctionId(1), vec![int(1)]);
    let main =
        main_of(vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(int(0)))], Vec::new());
    let (classes, mut functions) = mago_native::php::lower(
        &[("Tags.php", &tags[..]), ("Item.php", &item[..]), ("Tag.php", &tag[..]), ("Box.php", &boxed[..])],
        b"Lib\\Item",
        b"run",
        1,
    )?;
    functions.insert(0, main);

    let output =
        run(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })?;

    assert_eq!(String::from_utf8(output.stdout)?, "Lib\\Attributes\\Tag0\n");

    Ok(())
}

#[test]
fn a_package_s_constants_and_static_properties_give_php_s_answers() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Counter
{
    public const STEP = 3;
    protected const LABEL = 'turns ' . self::STEP;

    private static int $count = 0;
    private static int $limit = 40;
    private static ?string $last = null;

    private int $start;

    public function __construct(int $start)
    {
        $this->refuseNegative($start);
        $this->start = $start;
    }

    private function refuseNegative(int $value): void
    {
        if ($value < 0) {
            throw new \\RuntimeException('negative');
        }
    }

    public function start(): int
    {
        return $this->start;
    }

    public static function add(): int
    {
        self::$count += self::STEP;
        self::$last = self::LABEL . PHP_EOL;

        return self::$count;
    }

    public static function run(int $turns): string
    {
        for ($i = 0; $i < $turns; $i++) {
            static::add();
        }

        return (string) (new self(7))->start() . ' ' . (string) self::$count . ' ' . (string) self::$limit . ' ' . (string) self::$last . Counter::class;
    }
}
";
    let text = Expression::Call(FunctionId(1), vec![int(1000)]);
    let main =
        main_of(vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(int(0)))], Vec::new());
    let (classes, mut functions) = mago_native::php::lower(&[("Counter.php", &source[..])], b"Counter", b"run", 1)?;
    functions.insert(0, main);

    let output =
        run(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })?;

    assert!(output.status.success(), "{} {}", output.status, String::from_utf8_lossy(&output.stderr));
    assert_eq!(String::from_utf8(output.stdout)?, "7 3000 40 turns 3\nCounter\n");

    Ok(())
}

#[test]
fn a_package_s_enums_give_php_s_answers() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

interface Sized
{
    public function size(): int;
}

enum Level: string implements Sized
{
    case Small = 'small';
    case Large = 'large';

    public const PICKED = self::Large;

    public function size(): int
    {
        return $this === self::Large ? 10 : 1;
    }
}

class Picker
{
    private static function measured(Sized $sized): int
    {
        return $sized->size();
    }

    public static function run(int $turns): string
    {
        $out = '';
        for ($i = 0; $i < $turns; $i++) {
            $level = Level::PICKED;
            $out = $level->name . ' ' . $level->value . ' ' . (string) self::measured(Level::Small)
                . ' ' . (string) count(Level::cases());
        }

        return $out;
    }
}
";
    let text = Expression::Call(FunctionId(1), vec![int(1000)]);
    let main =
        main_of(vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(int(0)))], Vec::new());
    let (classes, mut functions) = mago_native::php::lower(&[("Picker.php", &source[..])], b"Picker", b"run", 1)?;
    functions.insert(0, main);

    let output =
        run(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })?;

    assert!(output.status.success(), "{} {}", output.status, String::from_utf8_lossy(&output.stderr));
    assert_eq!(String::from_utf8(output.stdout)?, "Large large 1 2\n");

    Ok(())
}

#[test]
fn a_package_s_calls_of_the_runtime_s_php_functions_give_php_s_answers() -> Result<(), Box<dyn std::error::Error>> {
    let source = "<?php

class Text
{
    public static function run(int $turns): string
    {
        $out = '';
        for ($i = 0; $i < $turns; $i++) {
            $parts = preg_split('/[ ,]+/', 'a, b c,d');
            $out = (string) count($parts) . ' ' . preg_replace('/c/', 'C', 'abc') . ' ' . (string) preg_match('/b+/', 'abbb');
            $out .= ' ' . dirname('/a/b/c.txt') . ' ' . basename('/a/b/c.txt', '.txt') . ' ' . strtr('abc', 'ab', 'xy');
            $out .= ' ' . md5('x') . ' ' . (string) array_sum([1, 2, 3]) . ' ' . gettype($out) . ' ' . serialize([1, 'a']);
            ob_start();
            $out .= ' ' . (string) ob_get_level() . ' ' . (string) ob_get_clean() . var_export([true, null], true);
            $out .= ' ' . (string) mb_strlen('héllo') . ' ' . (string) version_compare('1.2', '1.10') . ' ' . (string) floor(2.5);
            $out .= ' ' . (string) count(explode(',', 'a,b,c', 2)) . ' ' . (string) strpos('abab', 'a', 1);
        }

        return $out;
    }
}
"
        .as_bytes();
    let text = Expression::Call(FunctionId(1), vec![int(100)]);
    let main =
        main_of(vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(int(0)))], Vec::new());
    let (classes, mut functions) = mago_native::php::lower(&[("Text.php", source)], b"Text", b"run", 1)?;
    functions.insert(0, main);

    let output =
        run(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })?;

    assert!(output.status.success(), "{} {}", output.status, String::from_utf8_lossy(&output.stderr));
    let expected = concat!(
        "4 abC 1 /a/b c xyc 9dd4e461268c8034f5c8564e155c67a6 6 string a:2:{i:0;i:1;i:1;s:1:\"a\";} ",
        "1 array (\n  0 => true,\n  1 => NULL,\n) 5 -1 2 2 2\n"
    );
    assert_eq!(String::from_utf8(output.stdout)?, expected);

    Ok(())
}

#[test]
fn a_package_s_functions_that_take_a_closure_give_php_s_answers() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Kept
{
    private static function sums(array $values, int $least): string
    {
        $doubled = array_map(static fn (int $value): int => $value * 2, $values);
        $large = array_filter($values, function ($value) use ($least) {
            return $value > $least;
        });
        $out = implode(',', $doubled) . '|' . implode(',', array_keys($large)) . '|' . implode(',', $large);
        if (array_any($values, fn ($value, $key) => $key === 2 && $value === 3)) {
            $out .= ' any';
        }
        if (!array_all($values, fn (int $value) => $value > $least)) {
            $out .= ' not all';
        }

        return $out;
    }

    public static function run(int $turns): string
    {
        $out = '';
        for ($i = 0; $i < $turns; $i++) {
            $out = self::sums([1, 2, 3, 4], 2);
        }

        return $out;
    }
}
";
    let text = Expression::Call(FunctionId(1), vec![int(1000)]);
    let main =
        main_of(vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(int(0)))], Vec::new());
    let (classes, mut functions) = mago_native::php::lower(&[("Kept.php", &source[..])], b"Kept", b"run", 1)?;
    functions.insert(0, main);

    let output =
        run(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })?;

    assert!(output.status.success(), "{} {}", output.status, String::from_utf8_lossy(&output.stderr));
    assert_eq!(String::from_utf8(output.stdout)?, "2,4,6,8|2,3|3,4 any not all\n");

    Ok(())
}

#[test]
fn a_package_s_closure_that_takes_a_parameter_by_reference_writes_the_caller_s_variable()
-> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Kept
{
    public static function run(int $turns): string
    {
        $out = '';
        for ($i = 0; $i < $turns; $i++) {
            $add = static function (string &$text, int $times): void {
                $text = $text . $times;
            };
            $word = 'a';
            $add($word, 1);
            $add($word, 2);
            $out = $word;
        }

        return $out;
    }
}
";
    let text = Expression::Call(FunctionId(1), vec![int(3)]);
    let main =
        main_of(vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(int(0)))], Vec::new());
    let (classes, mut functions) = mago_native::php::lower(&[("Kept.php", &source[..])], b"Kept", b"run", 1)?;
    functions.insert(0, main);

    let output =
        run(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })?;

    assert!(output.status.success(), "{} {}", output.status, String::from_utf8_lossy(&output.stderr));
    assert_eq!(String::from_utf8(output.stdout)?, "a12\n");

    Ok(())
}

#[test]
fn a_package_s_closure_that_could_be_called_with_a_value_is_refused_when_it_takes_a_reference() {
    let source = b"<?php

class Kept
{
    public static function run(array $rows): array
    {
        $each = static function (string &$row): void {
            $row = $row . '!';
        };
        array_map($each, $rows);

        return $rows;
    }
}
";
    let refused = mago_native::php::lower(&[("Kept.php", &source[..])], b"Kept", b"run", 1).err();

    assert_eq!(
        refused.map(|refused| refused.construct),
        Some("A closure that takes a parameter by reference, used as a value")
    );
}

#[test]
fn a_package_s_get_hook_gives_the_property_it_makes_once() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

final class Crate
{
    public function __construct(public string $label) {}
}

final class Kept
{
    public private(set) ?Crate $made {
        get {
            if ($this->label === '') {
                return null;
            }

            return $this->made ??= new Crate($this->label . '!');
        }
    }

    public function __construct(private string $label) {}

    public static function run(int $turns): string
    {
        $out = '';
        for ($i = 0; $i < $turns; $i++) {
            $kept = new Kept('a' . $i);
            $first = $kept->made;
            $second = $kept->made;
            $out = $out . $first->label . ($first === $second ? '=' : '#');
        }

        return $out . (new Kept(''))->made?->label;
    }
}
";
    let text = Expression::Call(FunctionId(1), vec![int(2)]);
    let main =
        main_of(vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(int(0)))], Vec::new());
    let (classes, mut functions) = mago_native::php::lower(&[("Kept.php", &source[..])], b"Kept", b"run", 1)?;
    functions.insert(0, main);

    let output =
        run(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })?;

    assert!(output.status.success(), "{} {}", output.status, String::from_utf8_lossy(&output.stderr));
    assert_eq!(String::from_utf8(output.stdout)?, "a0!=a1!=\n");

    Ok(())
}

#[test]
fn a_package_s_loop_by_reference_over_its_own_value_variable_walks_the_array_it_started_with()
-> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Kept
{
    public static function run(int $turns): string
    {
        $out = '';
        for ($i = 0; $i < $turns; $i++) {
            $v = [1, 2, 3];
            $log = '';
            foreach ($v as $k => &$v) {
                $v = $v * 10;
                $log = $log . $k . ':' . $v . ' ';
            }
            $out = $out . $log . $v . '|';
        }

        return $out;
    }
}
";
    let text = Expression::Call(FunctionId(1), vec![int(2)]);
    let main =
        main_of(vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(int(0)))], Vec::new());
    let (classes, mut functions) = mago_native::php::lower(&[("Kept.php", &source[..])], b"Kept", b"run", 1)?;
    functions.insert(0, main);

    let output =
        run(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })?;

    assert!(output.status.success(), "{} {}", output.status, String::from_utf8_lossy(&output.stderr));
    assert_eq!(String::from_utf8(output.stdout)?, "0:10 1:20 2:30 30|0:10 1:20 2:30 30|\n");

    Ok(())
}

#[test]
fn a_package_s_reference_into_a_nested_entry_is_written_through() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Kept
{
    public static function run(int $turns): string
    {
        $out = '';
        for ($i = 0; $i < $turns; $i++) {
            $a = [];
            $v = [1, 2, 3];
            foreach ($v as $k => &$v) {
                if ($v > 1) {
                    $a['use']['$' . $k] = 0;
                } else {
                    $a['use']['$' . $k] = &$v;
                }
            }
            unset($v);
            $a['use']['$0'] = $a['use']['$0'] + 5;
            $out = $out . $a['use']['$0'] . ',' . count($a['use']) . '|';
        }

        return $out;
    }
}
";
    let text = Expression::Call(FunctionId(1), vec![int(2)]);
    let main =
        main_of(vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(int(0)))], Vec::new());
    let (classes, mut functions) = mago_native::php::lower(&[("Kept.php", &source[..])], b"Kept", b"run", 1)?;
    functions.insert(0, main);

    let output =
        run(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })?;

    assert!(output.status.success(), "{} {}", output.status, String::from_utf8_lossy(&output.stderr));
    assert_eq!(String::from_utf8(output.stdout)?, "6,3|6,3|\n");

    Ok(())
}

#[test]
fn a_package_s_type_parent_is_the_class_it_extends() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Base
{
    public function __construct(public string $name) {}
}

class Kept extends Base
{
    public function same(parent $other): parent
    {
        return $other;
    }

    public static function run(int $turns): string
    {
        $out = '';
        for ($i = 0; $i < $turns; $i++) {
            $kept = new Kept('a' . $i);
            $out = $out . $kept->same(new Base('b' . $i))->name . $kept->same($kept)->name;
        }

        return $out;
    }
}
";
    let text = Expression::Call(FunctionId(1), vec![int(2)]);
    let main =
        main_of(vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(int(0)))], Vec::new());
    let (classes, mut functions) = mago_native::php::lower(&[("Kept.php", &source[..])], b"Kept", b"run", 1)?;
    functions.insert(0, main);

    let output =
        run(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })?;

    assert!(output.status.success(), "{} {}", output.status, String::from_utf8_lossy(&output.stderr));
    assert_eq!(String::from_utf8(output.stdout)?, "b0a0b1a1\n");

    Ok(())
}

#[test]
fn a_package_s_unary_plus_gives_the_number_of_its_value() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Kept
{
    public static function number(string $text): int|float
    {
        return +$text;
    }

    public static function run(int $turns): string
    {
        $out = '';
        for ($i = 0; $i < $turns; $i++) {
            $out = $out . (self::number('1' . $i) + 1) . ',' . self::number('2.5') . ',' . +$i . ';';
        }

        return $out;
    }
}
";
    let text = Expression::Call(FunctionId(1), vec![int(2)]);
    let main =
        main_of(vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(int(0)))], Vec::new());
    let (classes, mut functions) = mago_native::php::lower(&[("Kept.php", &source[..])], b"Kept", b"run", 1)?;
    functions.insert(0, main);

    let output =
        run(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })?;

    assert!(output.status.success(), "{} {}", output.status, String::from_utf8_lossy(&output.stderr));
    assert_eq!(String::from_utf8(output.stdout)?, "11,2.5,0;12,2.5,1;\n");

    Ok(())
}

#[test]
fn a_package_s_traits_give_php_s_answers() -> Result<(), Box<dyn std::error::Error>> {
    let shared = b"<?php

namespace Vendor\\Shared;

class Sign
{
    public static function of(int $value): string
    {
        return $value > 0 ? '+' : '-';
    }
}

trait Counts
{
    private int $count = 0;
    public const MARK = 'n';

    public function add(int $value): string
    {
        $this->count += $value;

        return self::MARK . $this->count . Sign::of($value) . $this->kind();
    }

    abstract public function kind(): string;
}
";
    let source = b"<?php

use Vendor\\Shared\\Counts;

class Apples
{
    use Counts;

    public function kind(): string
    {
        return 'apple';
    }
}

class Basket
{
    public static function run(int $turns): string
    {
        $apples = new Apples();
        $out = '';
        for ($i = 0; $i < $turns; $i++) {
            $out = $apples->add(2);
        }

        return $out . ' ' . Apples::MARK;
    }
}
";
    let text = Expression::Call(FunctionId(1), vec![int(1000)]);
    let main =
        main_of(vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(int(0)))], Vec::new());
    let files = [("Counts.php", &shared[..]), ("Basket.php", &source[..])];
    let (classes, mut functions) = mago_native::php::lower(&files, b"Basket", b"run", 1)?;
    functions.insert(0, main);

    let output =
        run(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })?;

    assert!(output.status.success(), "{} {}", output.status, String::from_utf8_lossy(&output.stderr));
    assert_eq!(String::from_utf8(output.stdout)?, "n2000+apple n\n");

    Ok(())
}

#[test]
fn a_method_only_a_call_by_name_reaches_gives_php_s_answer() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Named
{
    public function __construct(protected int $count)
    {
    }

    public function label(int $extra): string
    {
        return 'apples ' . ($this->count + $extra);
    }
}

class Fruit extends Named
{
}

class Basket
{
    public static function run(int $turns): string
    {
        $items = [new Fruit(2)];
        $out = '';
        for ($i = 0; $i < $turns; $i++) {
            foreach ($items as $item) {
                $out = (string) $item->label(3);
            }
        }

        return $out;
    }
}
";
    let text = Expression::Call(FunctionId(1), vec![int(1000)]);
    let main =
        main_of(vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(int(0)))], Vec::new());
    let (classes, mut functions) = mago_native::php::lower(&[("Basket.php", &source[..])], b"Basket", b"run", 1)?;
    functions.insert(0, main);

    let output =
        run(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })?;

    assert!(output.status.success(), "{} {}", output.status, String::from_utf8_lossy(&output.stderr));
    assert_eq!(String::from_utf8(output.stdout)?, "apples 5\n");

    Ok(())
}

fn main_of(body: Vec<Statement>, locals: Vec<Type>) -> Function {
    let name = b"App\\Commands::main".to_vec();

    Function { name, parameters: 0, locals, returns: Some(Type::Int), asynchronous: false, yields: None, body }
}

#[test]
fn a_recursive_function_writes_its_value_and_main_gives_the_exit_code() -> Result<(), Box<dyn std::error::Error>> {
    let n = || Expression::Local(Local(0));
    let smaller = |by| Expression::Call(FunctionId(1), vec![binary(Binary::Subtract, n(), int(by))]);
    let fib = Function {
        name: b"App\\Commands::fib".to_vec(),
        parameters: 1,
        locals: vec![Type::Int],
        returns: Some(Type::Int),
        asynchronous: false,
        yields: None,
        body: vec![
            Statement::If {
                condition: binary(Binary::Less, n(), int(2)),
                then: vec![Statement::Return(Some(n()))],
                otherwise: Vec::new(),
            },
            Statement::Return(Some(binary(Binary::Add, smaller(1), smaller(2)))),
        ],
    };
    let line = vec![Part::Text(b"fib(20) is ".to_vec()), Part::Int(Expression::Call(FunctionId(1), vec![int(20)]))];
    let main = main_of(vec![Statement::WriteLine(line), Statement::Return(Some(int(3)))], Vec::new());

    let output = run(&Program {
        classes: Vec::new(),
        functions: vec![main, fib],
        main: FunctionId(0),
        worker: None,
        facts: Vec::new(),
        acyclic: false,
    })?;

    assert_eq!(String::from_utf8(output.stdout)?, "fib(20) is 6765\n");
    assert_eq!(output.status.code(), Some(3));

    Ok(())
}

#[test]
fn an_int_past_its_range_throws_and_ends_the_program() -> Result<(), Box<dyn std::error::Error>> {
    let largest = Local(0);
    let main = main_of(
        vec![
            Statement::Set(largest, int(i64::MAX)),
            Statement::Return(Some(binary(Binary::Add, Expression::Local(largest), int(1)))),
        ],
        vec![Type::Int],
    );

    let output = run(&Program {
        classes: Vec::new(),
        functions: vec![main],
        main: FunctionId(0),
        worker: None,
        facts: Vec::new(),
        acyclic: false,
    })?;

    assert_eq!(String::from_utf8(output.stderr)?, "error: OverflowException: Integer overflow\n  at :0\n");
    assert_eq!(output.status.code(), Some(101));

    Ok(())
}

#[test]
fn a_call_of_a_runtime_function_gives_its_value() -> Result<(), Box<dyn std::error::Error>> {
    let root = Expression::Runtime("sharp_sqrt", Type::Float, vec![Expression::Float(1764.0)]);
    let main = main_of(vec![Statement::Return(Some(Expression::FloatToInt(Box::new(root))))], Vec::new());

    let output = run(&Program {
        classes: Vec::new(),
        functions: vec![main],
        main: FunctionId(0),
        worker: None,
        facts: Vec::new(),
        acyclic: false,
    })?;

    assert_eq!(output.status.code(), Some(42));

    Ok(())
}

/// A call of PHP's function of the name through the library's table, `&` before the name for what it wrote.
fn library(name: &[u8], arguments: Vec<Expression>) -> Expression {
    let row = sharp_runtime::library::row(name).map_or(-1, i64::from);

    Expression::Runtime("sharp_library_row", Type::Mixed, [vec![int(row)], arguments].concat())
}

fn boxed(kind: Type, value: Expression) -> Expression {
    Expression::Boxed(kind, Box::new(value))
}

#[test]
fn a_program_links_the_library_functions_it_calls_and_no_class_of_php() -> Result<(), Box<dyn std::error::Error>> {
    let text = |value: &[u8]| boxed(Type::Text, Expression::Text(value.to_vec()));
    let turned = library(b"str_rot13", vec![text(b"uryyb")]);
    let replaced =
        library(b"&str_ireplace", vec![text(b"L"), text(b"_"), text(b"hello"), Expression::Null(Type::Mixed)]);
    let entry = |at: i64| {
        let array = Expression::Cast(Type::Array, Box::new(replaced.clone()));

        Expression::ArrayGet(Box::new(array), Box::new(boxed(Type::Int, int(at))))
    };
    let text_of = |value: Expression| Part::Value(Expression::Unboxed(Type::Text, Box::new(value)));
    let count = Part::Int(Expression::Unboxed(Type::Int, Box::new(entry(4))));
    let line = |parts: Vec<Part>| Statement::WriteLine(parts);
    let body = vec![line(vec![text_of(turned)]), line(vec![text_of(entry(0)), Part::Text(b" ".to_vec()), count])];

    let (output, executable) = run_linked(&Program {
        classes: Vec::new(),
        functions: vec![main_of([body, vec![Statement::Return(Some(int(0)))]].concat(), Vec::new())],
        main: FunctionId(0),
        worker: None,
        facts: Vec::new(),
        acyclic: true,
    })?;

    assert_eq!(String::from_utf8(output.stdout)?, "hello\nhe__o 2\n");
    let holds = |name: &[u8]| executable.windows(name.len()).any(|bytes| bytes == name);
    assert!(holds(b"str_rot13"), "the program holds the row it calls");
    assert!(!holds(b"quotemeta("), "the program holds no other row");
    assert!(!holds(b"RecursiveDirectoryIterator"), "the program holds no class of PHP");

    Ok(())
}

#[test]
fn a_runtime_function_reads_a_string_and_gives_a_new_one() -> Result<(), Box<dyn std::error::Error>> {
    let text = Expression::Text(b"php".to_vec());
    let raised = Expression::Runtime("sharp_strtoupper", Type::Text, vec![text]);
    let length = Expression::Runtime("sharp_strlen", Type::Int, vec![raised.clone()]);
    let main =
        main_of(vec![Statement::WriteLine(vec![Part::Value(raised)]), Statement::Return(Some(length))], Vec::new());

    let output = run(&Program {
        classes: Vec::new(),
        functions: vec![main],
        main: FunctionId(0),
        worker: None,
        facts: Vec::new(),
        acyclic: false,
    })?;

    assert_eq!(String::from_utf8(output.stdout)?, "PHP\n");
    assert_eq!(output.status.code(), Some(3));

    Ok(())
}

#[test]
fn compiled_code_lays_out_each_object_as_the_runtime_does() -> Result<(), String> {
    let runtime = [
        layout::HEADER,
        layout::TABLE,
        layout::HANDLES,
        layout::STRING,
        layout::LIST,
        layout::KEYED,
        layout::ENTRY,
        layout::SLOT,
        layout::ANY,
        layout::EXCEPTION_TEXT,
        layout::EXCEPTION,
    ];
    let compiled = measured()?;
    assert_eq!(compiled.len(), runtime.len(), "an object one side lays out and the other does not");

    for (built, held) in compiled.iter().zip(runtime) {
        assert_eq!(built.name, held.name);
        let offsets: Vec<u64> = held.offsets.iter().map(|offset| *offset as u64).collect();
        assert_eq!(built.offsets, offsets, "the offsets of the {} object's fields", held.name);
        if let Some(size) = held.size {
            assert_eq!(built.size, size as u64, "the size of the {} object", held.name);
        }
    }

    Ok(())
}

/// A typed property the constructor leaves unset holds nothing until a write, and a read of it then throws `Error`, as
/// does a read after `unset`.
#[test]
fn a_package_s_unset_properties_throw_until_a_write() -> Result<(), Box<dyn std::error::Error>> {
    let source = br"<?php

class Money
{
    public function __construct(public int $cents) {}
}

class Account
{
    private string $balance;
    private Money $fee;

    public function open(string $start): void
    {
        $this->balance = $start;
        $this->fee = new Money(3);
    }

    public function read(): string
    {
        return $this->balance;
    }

    public function close(): void
    {
        unset($this->balance);
    }

    private function refused(): int
    {
        try {
            $this->read();
        } catch (\Error $error) {
            return $error->getMessage() === 'Typed property Account::$balance must not be accessed before initialization' ? 1 : 0;
        }

        return 0;
    }

    public static function run(string $start): int
    {
        $account = new Account();
        $answer = $account->refused();
        $account->open($start);
        $account->balance .= '!';
        $answer = $answer * 10 + \strlen($account->read()) + $account->fee->cents;
        $account->close();

        return $answer * 10 + $account->refused();
    }
}
";
    let count = Expression::Call(FunctionId(1), vec![Expression::Text(b"four".to_vec())]);
    let main = main_of(vec![Statement::WriteLine(vec![Part::Int(count)]), Statement::Return(Some(int(0)))], Vec::new());
    let (classes, mut functions) = mago_native::php::lower(&[("Account.php", &source[..])], b"Account", b"run", 1)?;
    functions.insert(0, main);

    let output =
        run(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })?;

    assert_eq!(String::from_utf8(output.stdout)?, "181\n");
    assert!(output.status.success());

    Ok(())
}

#[test]
fn a_package_s_variables_that_change_their_type_give_php_s_answers() -> Result<(), Box<dyn std::error::Error>> {
    let source = br"<?php

class Swap
{
    public static function run(int $n): int
    {
        $held = $n;
        $sum = 0;
        for ($i = 0; $i < 3; $i++) {
            $sum += (int) $held;
            $held = $held . '0';
        }
        $n = 'n=' . $n;

        return $sum * 10 + \strlen($held) + \strlen($n);
    }
}
";
    let count = Expression::Call(FunctionId(1), vec![int(4)]);
    let main = main_of(vec![Statement::WriteLine(vec![Part::Int(count)]), Statement::Return(Some(int(0)))], Vec::new());
    let (classes, mut functions) = mago_native::php::lower(&[("Swap.php", &source[..])], b"Swap", b"run", 1)?;
    functions.insert(0, main);

    let output =
        run(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })?;

    assert_eq!(String::from_utf8(output.stdout)?, "4447\n");
    assert!(output.status.success());

    Ok(())
}

#[test]
fn a_package_s_unset_numbers_and_retyped_values_give_php_s_answers() -> Result<(), Box<dyn std::error::Error>> {
    let source = br"<?php

class Tally
{
    private int $count;
    private float $rate;
    private bool $open;
    private array $items;
    public int $total = 0;

    public function start(int $n): void
    {
        $this->count = $n;
        $this->rate = 1.5;
        $this->open = true;
        $this->items = [1, 2];
    }

    public function add(array $more): int
    {
        foreach ($more as $value) {
            $this->total += $value;
            $this->count += $value;
        }
        $this->items[] = $this->count;
        $this->rate += 2;

        return $this->total;
    }

    public function read(): int
    {
        return $this->open ? $this->count + (int) $this->rate + \count($this->items) : 0;
    }

    public function close(): void
    {
        unset($this->count);
    }

    private function refused(): int
    {
        try {
            $this->read();
        } catch (\Error $error) {
            return 1;
        }

        return 0;
    }

    public static function run(int $n): int
    {
        $tally = new Tally();
        $answer = $tally->refused();
        $tally->start($n);
        $tally->add([10, 20]);
        $answer = $answer * 1000 + $tally->read();
        $tally->close();
        $relabel = \array_map(function (int $id) {
            $id = 'v' . $id;

            return $id;
        }, [7, 8]);

        return $answer * 100 + $tally->refused() * 10 + \strlen($relabel[1]) + Tally::label(5);
    }

    private static function label(int $code): int
    {
        $code = 'c' . $code;

        return \strlen($code);
    }
}
";
    let count = Expression::Call(FunctionId(1), vec![int(4)]);
    let main = main_of(vec![Statement::WriteLine(vec![Part::Int(count)]), Statement::Return(Some(int(0)))], Vec::new());
    let (classes, mut functions) = mago_native::php::lower(&[("Tally.php", &source[..])], b"Tally", b"run", 1)?;
    functions.insert(0, main);

    let output =
        run(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })?;

    assert_eq!(String::from_utf8(output.stdout)?, "104014\n");
    assert!(output.status.success());

    Ok(())
}

#[test]
fn a_package_s_backed_enum_finds_its_case_by_value() -> Result<(), Box<dyn std::error::Error>> {
    let source = br#"<?php

enum Level: int
{
    case Debug = 100;
    case Info = 200;

    public static function at(int $value): self
    {
        return self::from($value);
    }
}

enum Color: string
{
    case Red = 'r';
    case Blue = 'b';
}

class Levels
{
    private static function missing(mixed $value): string
    {
        try {
            Level::from($value);

            return 'found';
        } catch (\ValueError $error) {
            return $error->getMessage();
        }
    }

    private static function colored(string $value): string
    {
        try {
            return Color::from($value)->name;
        } catch (\ValueError $error) {
            return $error->getMessage();
        }
    }

    public static function run(int $turns): string
    {
        $out = '';
        for ($i = 0; $i < $turns; $i++) {
            $none = Level::tryFrom($i + 5) === null ? 'none' : 'some';
            $info = Level::tryFrom(200) === Level::Info ? 'info' : 'other';
            $out = Level::from(100)->name . Level::at(200)->name . " $none $info " . self::missing('200') . ' '
                . self::missing(7) . ' ' . self::colored('b') . ' ' . self::colored('x');
        }

        return $out;
    }
}
"#;
    let text = Expression::Call(FunctionId(1), vec![int(1000)]);
    let main =
        main_of(vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(int(0)))], Vec::new());
    let (classes, mut functions) = mago_native::php::lower(&[("Levels.php", &source[..])], b"Levels", b"run", 1)?;
    functions.insert(0, main);

    let output =
        run(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })?;

    assert!(output.status.success(), "{} {}", output.status, String::from_utf8_lossy(&output.stderr));
    assert_eq!(
        String::from_utf8(output.stdout)?,
        "DebugInfo none info found 7 is not a valid backing value for enum Level Blue \"x\" is not a valid backing value for enum Color\n"
    );

    Ok(())
}

#[test]
fn a_package_s_private_properties_of_one_name_hold_their_own_values() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Base
{
    private string $name = 'base';
    private int $count = 1;

    public function __construct(private int $id = 0) {}

    public function baseName(): string
    {
        return $this->name . $this->count . '#' . $this->id;
    }

    public function renameBase(string $name): void
    {
        $this->name = $name;
    }
}

class Child extends Base
{
    private string $name = 'child';
    private int $count = 2;

    public function __construct(private int $id)
    {
        parent::__construct(7);
    }

    public function childName(): string
    {
        return $this->name . $this->count . '#' . $this->id;
    }

    public function renameChild(string $name): void
    {
        $this->name = $name;
    }
}

class Grand extends Child
{
    private string $name = 'grand';

    public function grandName(): string
    {
        return $this->name;
    }
}

class Shown extends Base
{
    public string $name = 'shown';
}

class Names
{
    private static function read(mixed $held, string $field): string
    {
        return $held->$field;
    }

    public static function run(int $turns): string
    {
        $out = '';
        for ($i = 0; $i < $turns; $i++) {
            $grand = new Grand($i);
            $grand->renameChild('second');
            $grand->renameBase('first');
            $shown = new Shown($i);
            $shown->renameBase('hidden');
            $out = $grand->baseName() . ' ' . $grand->childName() . ' ' . $grand->grandName() . ' '
                . $shown->name . ' ' . $shown->baseName() . ' ' . self::read($shown, 'na' . 'me');
        }

        return $out;
    }
}
";
    let text = Expression::Call(FunctionId(1), vec![int(1000)]);
    let main =
        main_of(vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(int(0)))], Vec::new());
    let (classes, mut functions) = mago_native::php::lower(&[("Names.php", &source[..])], b"Names", b"run", 1)?;
    functions.insert(0, main);

    let output =
        run(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })?;

    assert!(output.status.success(), "{} {}", output.status, String::from_utf8_lossy(&output.stderr));
    assert_eq!(String::from_utf8(output.stdout)?, "first1#7 second2#999 grand shown hidden1#999 shown\n");

    Ok(())
}

#[test]
fn a_package_s_calls_before_every_property_is_set_read_them_as_php_does() -> Result<(), Box<dyn std::error::Error>> {
    let source = br"<?php

class Version
{
    private int $length;
    private string $value;
    private array $parts;

    public function __construct(private string $release)
    {
        $this->value = $this->generate();
        $this->length = strlen($this->value);
        $this->parts = $this->split();
    }

    private function generate(): string
    {
        return $this->release . '.1';
    }

    private function split(): array
    {
        return [$this->value, (string) $this->length];
    }

    public function shown(): string
    {
        return $this->value . ' ' . $this->length . ' ' . implode(',', $this->parts);
    }
}

class Early
{
    private string $name;
    private int $count;

    public function __construct()
    {
        $this->name = $this->describe();
        $this->count = 1;
    }

    private function describe(): string
    {
        try {
            return 'n' . $this->count;
        } catch (\Error $error) {
            return $error->getMessage();
        }
    }

    public function name(): string
    {
        return $this->name . ' ' . $this->count;
    }
}

class Versions
{
    public static function run(int $turns): string
    {
        $out = '';
        for ($i = 0; $i < $turns; $i++) {
            $out = (new Version('2'))->shown() . '; ' . (new Early())->name();
        }

        return $out;
    }
}
";
    let text = Expression::Call(FunctionId(1), vec![int(1000)]);
    let main =
        main_of(vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(int(0)))], Vec::new());
    let (classes, mut functions) = mago_native::php::lower(&[("Versions.php", &source[..])], b"Versions", b"run", 1)?;
    functions.insert(0, main);

    let output =
        run(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })?;

    assert!(output.status.success(), "{} {}", output.status, String::from_utf8_lossy(&output.stderr));
    assert_eq!(
        String::from_utf8(output.stdout)?,
        "2.1 3 2.1,3; Typed property Early::$count must not be accessed before initialization 1\n"
    );

    Ok(())
}

#[test]
fn a_package_s_reads_by_a_computed_name_alone() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Held
{
    public string $unit = 'm';
}

class Reads
{
    public static function run(int $turns): string
    {
        $field = 'unit';
        $held = new Held();

        return $held->$field . $held->{'un' . 'it'};
    }
}
";
    let text = Expression::Call(FunctionId(1), vec![int(1000)]);
    let main =
        main_of(vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(int(0)))], Vec::new());
    let (classes, mut functions) = mago_native::php::lower(&[("Reads.php", &source[..])], b"Reads", b"run", 1)?;
    functions.insert(0, main);

    let output =
        run(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })?;

    assert!(output.status.success(), "{} {}", output.status, String::from_utf8_lossy(&output.stderr));
    assert_eq!(String::from_utf8(output.stdout)?, "mm\n");

    Ok(())
}

#[test]
fn a_package_s_calls_a_method_by_a_name_it_makes() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Printer
{
    public function print(string $kind): string
    {
        $name = 'p' . $kind;

        return $this->$name(2) . $this->{'p' . 'Diff'}(3);
    }

    private function pSum(int $n): string
    {
        return 's' . $n;
    }

    private function pDiff(int $n): string
    {
        return 'd' . $n;
    }
}

class Printers
{
    public static function run(int $turns): string
    {
        $printer = new Printer();

        return $printer->print('Sum') . $printer->print('Diff');
    }
}
";
    let text = Expression::Call(FunctionId(1), vec![int(1000)]);
    let main =
        main_of(vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(int(0)))], Vec::new());
    let (classes, mut functions) = mago_native::php::lower(&[("Printers.php", &source[..])], b"Printers", b"run", 1)?;
    functions.insert(0, main);

    let output =
        run(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })?;

    assert!(output.status.success(), "{} {}", output.status, String::from_utf8_lossy(&output.stderr));
    assert_eq!(String::from_utf8(output.stdout)?, "s2d3d2d3\n");

    Ok(())
}

/// The line PHP 8.5 prints for the same code.
#[test]
fn a_compiled_package_catches_what_the_date_classes_throw() -> Result<(), Box<dyn std::error::Error>> {
    let source = br"<?php
namespace App;

final class Dates
{
    public static function run(int $turns): string
    {
        $seen = '';
        try {
            new \DateTime('nonsense');
        } catch (\DateMalformedStringException $thrown) {
            $seen = $seen . $thrown->getMessage() . ';';
        }
        try {
            new \DateTimeZone('No/Where');
        } catch (\DateInvalidTimeZoneException $thrown) {
            $seen = $seen . $thrown->getMessage() . ';';
        }
        try {
            new \DateInterval('bad');
        } catch (\DateMalformedIntervalStringException $thrown) {
            $seen = $seen . $thrown->getMessage() . ';';
        }

        return $seen;
    }
}
";
    let text = Expression::Call(FunctionId(1), vec![int(1)]);
    let main =
        main_of(vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(int(0)))], Vec::new());
    let (classes, mut functions) = mago_native::php::lower(&[("Dates.php", &source[..])], b"App\\Dates", b"run", 1)?;
    functions.insert(0, main);

    let output =
        run(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })?;

    assert!(output.status.success(), "{} {}", output.status, String::from_utf8_lossy(&output.stderr));
    assert_eq!(
        String::from_utf8(output.stdout)?,
        "Failed to parse time string (nonsense) at position 0 (n): \
         The timezone could not be found in the database;\
         DateTimeZone::__construct(): Unknown or bad timezone (No/Where);\
         Unknown or bad format (bad);\n"
    );

    Ok(())
}

/// The line PHP 8.5 prints for the same code.
#[test]
fn a_compiled_package_names_the_class_it_is_called_on_by_static() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php
namespace App;

abstract class Record
{
    public static function fresh(): static { return new static(); }
    public function again(): static { return static::fresh(); }
}
class Model extends Record
{
    public const KIND = 'model';
    protected static $count = 0;
    public $name = 'none';
    public static function make(): static { return new static(); }
    public static function named(string $name): static { $made = self::make(); $made->name = $name; return $made; }
    public function who(): string { return static::class; }
    public static function kind() { return static::KIND . ' ' . get_called_class(); }
    public static function table() { return static::KIND . 's'; }
    public function describe() { return static::class . ':' . static::table() . ':' . $this->secret(); }
    private function secret() { return static::KIND; }
    public function copy(): static { $made = new static(); $made->name = $this->name . '2'; return $made; }
    public function is($other) { return $other instanceof static ? 'y' : 'n'; }
}
class User extends Model
{
    public const KIND = 'user';
    public static function table() { return 'people'; }
}
class Admin extends User
{
    public const KIND = 'admin';
    public static function make(): static { $made = parent::make(); $made->name = 'root'; return $made; }
}
final class Statics
{
    private static function held(mixed $record): string { return $record->again()->who(); }
    public static function run(int $turns): string
    {
        $seen = Model::make()->who() . ' ' . User::make()->who() . ' ' . Admin::make()->who() . '|';
        $a = Admin::named('x'); $u = User::named('bob'); $m = Model::named('m');
        $seen .= $a->who() . $a->name . ' ' . $u->who() . $u->name . ' ' . $m->who() . '|';
        $seen .= User::kind() . ',' . Model::kind() . ',' . Admin::table() . '|';
        $seen .= $u->describe() . ' ' . $a->describe() . ' ' . $m->describe() . '|';
        $seen .= $u->copy()->who() . $u->copy()->name . '|' . $u->is($a) . $a->is($u) . $m->is($u);

        $seen .= '|' . User::fresh()->who() . self::held($m);

        return $seen;
    }
}
";
    let text = Expression::Call(FunctionId(1), vec![int(1)]);
    let main =
        main_of(vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(int(0)))], Vec::new());
    let (classes, mut functions) =
        mago_native::php::lower(&[("Statics.php", &source[..])], b"App\\Statics", b"run", 1)?;
    functions.insert(0, main);

    let output =
        run(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })?;

    assert!(output.status.success(), "{} {}", output.status, String::from_utf8_lossy(&output.stderr));
    assert_eq!(
        String::from_utf8(output.stdout)?,
        "App\\Model App\\User App\\Admin|App\\Adminx App\\Userbob App\\Model|user App\\User,model App\\Model,people|App\\User:people:user App\\Admin:people:admin App\\Model:models:model|App\\Userbob2|yny|App\\UserApp\\Model\n"
    );

    Ok(())
}

/// The line PHP 8.5 prints for the same code.
#[test]
fn a_compiled_package_reads_an_inherited_default_in_the_file_that_writes_it() -> Result<(), Box<dyn std::error::Error>>
{
    let day = br"<?php
namespace App\Days;

final class Day
{
    public const SATURDAY = 6;
}
";
    let week = br"<?php
namespace App\Days;

class Week
{
    protected array $weekend = [Day::SATURDAY, 0];
    public function ends(): int { return $this->weekend[0]; }
}
";
    let shop = br"<?php
namespace App;

final class Shop extends \App\Days\Week
{
    public static function run(int $turns): int
    {
        return (new Shop())->ends() + $turns;
    }
}
";
    let text = Expression::Call(FunctionId(1), vec![int(1)]);
    let main =
        main_of(vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(int(0)))], Vec::new());
    let files: [(&str, &[u8]); 3] = [("Day.php", day), ("Week.php", week), ("Shop.php", shop)];
    let (classes, mut functions) = mago_native::php::lower(&files, b"App\\Shop", b"run", 1)?;
    functions.insert(0, main);

    let output =
        run(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })?;

    assert!(output.status.success(), "{} {}", output.status, String::from_utf8_lossy(&output.stderr));
    assert_eq!(String::from_utf8(output.stdout)?, "7\n");

    Ok(())
}

/// The line PHP 8.5 prints for the same code.
#[test]
fn a_compiled_package_walks_the_dates_of_a_period_and_catches_its_errors() -> Result<(), Box<dyn std::error::Error>> {
    let source = br#"<?php
namespace App;

final class Periods
{
    public static function run(int $turns): string
    {
        $utc = new \DateTimeZone('UTC');
        $start = new \DateTime('2024-01-30 10:00', $utc);
        $day = new \DateInterval('P1D');
        $seen = '';
        $walk = new \DatePeriod($start, $day, 2);
        foreach ($walk as $date) {
            $seen .= $date->format('m-d') . ',';
        }
        $end = new \DateTimeImmutable('2024-02-02 10:00', $utc);
        $first = new \DateTimeImmutable('2024-01-30 10:00', $utc);
        $between = new \DatePeriod($first, $day, $end, \DatePeriod::EXCLUDE_START_DATE);
        foreach ($between as $date) {
            $seen .= $date->format('d') . ',';
        }
        try {
            new \DatePeriod($start, $day, 0);
        } catch (\Exception $e) {
            $seen .= $e->getMessage() . '|';
        }
        try {
            \DatePeriod::createFromISO8601String('nonsense');
        } catch (\Exception $e) {
            $seen .= $e->getMessage() . '|';
        }
        try {
            \DatePeriod::createFromISO8601String('2012-07-01T00:00:00Z/P7D');
        } catch (\Exception $e) {
            $seen .= $e->getMessage() . '|';
        }
        try {
            \DatePeriod::createFromISO8601String('R2/P7D');
        } catch (\Exception $e) {
            $seen .= $e->getMessage() . '|';
        }

        return $seen;
    }
}
"#;
    let text = Expression::Call(FunctionId(1), vec![int(1)]);
    let main =
        main_of(vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(int(0)))], Vec::new());
    let (classes, mut functions) =
        mago_native::php::lower(&[("Periods.php", &source[..])], b"App\\Periods", b"run", 1)?;
    functions.insert(0, main);

    let output =
        run(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })?;

    assert!(output.status.success(), "{} {}", output.status, String::from_utf8_lossy(&output.stderr));
    assert_eq!(
        String::from_utf8(output.stdout)?,
        "01-30,01-31,02-01,31,01,DatePeriod::__construct(): Recurrence count must be greater or equal to 1 and lower than 2147483640|Unknown or bad format (nonsense)|DatePeriod::createFromISO8601String(): ISO interval must contain an end date or a recurrence count, \"2012-07-01T00:00:00Z/P7D\" given|DatePeriod::createFromISO8601String(): ISO interval must contain a start date, \"R2/P7D\" given|\n"
    );

    Ok(())
}

/// The line PHP 8.5 prints for the same code.
#[test]
fn a_compiled_package_extends_the_date_classes() -> Result<(), Box<dyn std::error::Error>> {
    let source = br"<?php
namespace App;

final class Day extends \DateTime
{
    public function tomorrow(): string { $next = clone $this; $next->modify('+1 day'); return $next->format('d'); }
}
final class Fixed extends \DateTimeImmutable
{
}
final class Zone extends \DateTimeZone
{
}
final class Span extends \DateInterval
{
}
final class Days
{
    public static function run(int $turns): string
    {
        $zone = new Zone('Europe/Sofia');
        $day = new Day('2024-03-05 10:00', $zone);
        $fixed = new Fixed('2024-03-05 10:00', $zone);
        $span = new Span('P2D');
        $seen = $day->format('d T') . ' ' . $day->tomorrow() . ' ' . $day->format('d') . ' ';
        $day->add($span);
        $seen .= $day->format('d') . ' ' . $fixed->add($span)->format('d') . ' ' . $fixed->format('d') . ' ';
        $seen .= $zone->getName() . ' ' . $span->format('%a');

        return $seen;
    }
}
";
    let text = Expression::Call(FunctionId(1), vec![int(1)]);
    let main =
        main_of(vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(int(0)))], Vec::new());
    let (classes, mut functions) = mago_native::php::lower(&[("Days.php", &source[..])], b"App\\Days", b"run", 1)?;
    functions.insert(0, main);

    let output =
        run(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })?;

    assert!(output.status.success(), "{} {}", output.status, String::from_utf8_lossy(&output.stderr));
    assert_eq!(String::from_utf8(output.stdout)?, "05 EET 06 05 07 07 05 Europe/Sofia (unknown)\n");

    Ok(())
}

/// The line PHP 8.5 prints for the same code.
#[test]
fn a_compiled_package_walks_an_object_made_in_the_head_of_a_loop() -> Result<(), Box<dyn std::error::Error>> {
    let source = br"<?php
namespace App;

final class Bag implements \IteratorAggregate
{
    public function getIterator(): \Iterator { return new \ArrayIterator(['a' => 1, 'b' => 2]); }
    public static function full(): self { return new self(); }
}
final class Heads
{
    public static function run(int $turns): string
    {
        $utc = new \DateTimeZone('UTC');
        $seen = '';
        foreach (new \DatePeriod(new \DateTime('2024-01-30', $utc), new \DateInterval('P1D'), 2) as $date) {
            $seen .= $date->format('m-d') . ',';
        }
        foreach (new Bag() as $key => $value) {
            $seen .= $key . $value;
        }
        foreach (Bag::full() as $key => $value) {
            $seen .= $key . $value;
        }

        return $seen;
    }
}
";
    let text = Expression::Call(FunctionId(1), vec![int(1)]);
    let main =
        main_of(vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(int(0)))], Vec::new());
    let (classes, mut functions) = mago_native::php::lower(&[("Heads.php", &source[..])], b"App\\Heads", b"run", 1)?;
    functions.insert(0, main);

    let output =
        run(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })?;

    assert!(output.status.success(), "{} {}", output.status, String::from_utf8_lossy(&output.stderr));
    assert_eq!(String::from_utf8(output.stdout)?, "01-30,01-31,02-01,a1b2a1b2\n");

    Ok(())
}

/// The line PHP 8.5 prints for the same code.
#[test]
fn a_compiled_package_writes_and_reads_dates() -> Result<(), Box<dyn std::error::Error>> {
    let source = br#"<?php
namespace App;

final class Stamp extends \DateTime
{
    public $extra = 'e';
}
final class Stamps
{
    public static function run(int $turns): string
    {
        $zone = new \DateTimeZone('Europe/Sofia');
        $first = new \DateTime('2024-03-05 10:00', $zone);
        $written = serialize($first);
        $read = unserialize($written);
        $seen = $written . ' ' . ($read == $first ? 'same' : 'differs') . ' ' . json_encode($zone) . ' ';
        $day = new Stamp('2024-03-05 10:00', $zone);
        $seen .= serialize($day) . ' ';
        try {
            unserialize('O:8:"DateTime":0:{}');
        } catch (\Error $error) {
            $seen .= $error->getMessage();
        }

        return $seen;
    }
}
"#;
    let text = Expression::Call(FunctionId(1), vec![int(1)]);
    let main =
        main_of(vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(int(0)))], Vec::new());
    let (classes, mut functions) = mago_native::php::lower(&[("Stamps.php", &source[..])], b"App\\Stamps", b"run", 1)?;
    functions.insert(0, main);

    let output =
        run(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })?;

    assert!(output.status.success(), "{} {}", output.status, String::from_utf8_lossy(&output.stderr));
    assert_eq!(String::from_utf8(output.stdout)?, include_str!("text/stamps.out"));

    Ok(())
}

/// The line PHP 8.5 prints for the same code.
#[test]
fn a_compiled_package_reads_the_default_locale() -> Result<(), Box<dyn std::error::Error>> {
    let source = br#"<?php
namespace App;

final class Places
{
    public static function run(int $turns): string
    {
        $seen = (class_exists(\Locale::class) ? \Locale::getDefault() : 'en') . ' ' . \Locale::getDefault();

        return $seen;
    }
}
"#;
    let text = Expression::Call(FunctionId(1), vec![int(1)]);
    let main =
        main_of(vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(int(0)))], Vec::new());
    let (classes, mut functions) = mago_native::php::lower(&[("Places.php", &source[..])], b"App\\Places", b"run", 1)?;
    functions.insert(0, main);

    let output =
        run(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })?;

    assert!(output.status.success(), "{} {}", output.status, String::from_utf8_lossy(&output.stderr));
    assert_eq!(String::from_utf8(output.stdout)?, "en_US_POSIX en_US_POSIX\n");

    Ok(())
}

/// The line PHP 8.5 prints for the same code.
#[test]
fn a_compiled_package_calls_nothing_of_a_class_that_is_not_installed() -> Result<(), Box<dyn std::error::Error>> {
    let source = br#"<?php
namespace App;

final class Box
{
    private ?\Vendor\Gone\Cache $cache = null;

    public function cache(): ?\Vendor\Gone\Cache { return $this->cache; }
    public function other(): ?Box { return null; }
    public function take(string $note): void {}
    public static function noted(string &$seen, string $note): string { $seen .= $note; return $note; }
}
final class Absent
{
    public static function run(int $turns): string
    {
        $box = new Box();
        $seen = '';
        try {
            $box->cache()->getPath(Box::noted($seen, 'never '));
        } catch (\Error $error) {
            $seen .= $error->getMessage() . '|';
        }
        try {
            Box::noted($seen, 'before ');
            $box->cache()->make()->getPath();
        } catch (\Error $error) {
            $seen .= $error->getMessage() . '|';
        }
        $seen .= ($box->cache()?->getPath() ?? 'null') . '|';
        $seen .= ($box->cache()?->path ?? 'null') . '|';
        $seen .= (@$box->cache()->path ?? 'null') . '|';
        $held = $box->cache();
        try {
            $held->getPath();
        } catch (\Error $error) {
            $seen .= $error->getMessage() . '|';
        }
        try {
            $box->other()->take(Box::noted($seen, 'never '));
        } catch (\Error $error) {
            $seen .= $error->getMessage();
        }

        return $seen;
    }
}
"#;
    let text = Expression::Call(FunctionId(1), vec![int(1)]);
    let main =
        main_of(vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(int(0)))], Vec::new());
    let (classes, mut functions) = mago_native::php::lower(&[("Absent.php", &source[..])], b"App\\Absent", b"run", 1)?;
    functions.insert(0, main);

    let output =
        run(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })?;

    assert!(output.status.success(), "{} {}", output.status, String::from_utf8_lossy(&output.stderr));
    assert_eq!(
        String::from_utf8(output.stdout)?,
        "Call to a member function getPath() on null|before Call to a member function make() on null|null|null|null|Call to a member function getPath() on null|Call to a member function take() on null\n"
    );

    Ok(())
}

/// The line PHP 8.5 prints for the same code.
#[test]
fn a_compiled_package_keeps_static_variables_as_php_does() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php
namespace App;

trait Counts
{
    public function traited(): int { static $n = 0; return ++$n; }
}
class Till
{
    public function next(): int { static $n = 0; return ++$n; }
    public static function files(string $name): int { static $files = []; $files[] = $name; return count($files); }
    public static function start(int $turns): int { static $first = null; $first ??= $turns; return $first; }
    public static function made(): string { static $once = str_repeat('x', 3); $once .= '.'; return $once; }
    public static function deep(int $left): int { static $calls = 0; $calls++; return $left > 0 ? self::deep($left - 1) : $calls; }
}
class Drawer extends Till {}
final class Red { use Counts; }
final class Blue { use Counts; }
final class Tally
{
    public static function run(int $turns): string
    {
        $till = new Till();
        $drawer = new Drawer();
        $seen = $till->next() . $till->next() . $drawer->next() . (new Till())->next() . ' ';
        $seen .= Till::files('a') . Drawer::files('b') . ' ' . Till::start(7) . Till::start(8) . ' ';
        $seen .= Till::made() . Till::made() . ' ' . Till::deep(3) . ' ';
        $seen .= (new Red())->traited() . (new Red())->traited() . (new Blue())->traited() . ' ';
        $make = fn() => function (): int { static $n = 0; return ++$n; };
        $one = $make();
        $two = $make();
        $seen .= $one() . $one() . $two();

        return $seen;
    }
}
";
    let text = Expression::Call(FunctionId(1), vec![int(1)]);
    let main =
        main_of(vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(int(0)))], Vec::new());
    let (classes, mut functions) = mago_native::php::lower(&[("Tally.php", &source[..])], b"App\\Tally", b"run", 1)?;
    functions.insert(0, main);

    let output =
        run(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })?;

    assert!(output.status.success(), "{} {}", output.status, String::from_utf8_lossy(&output.stderr));
    assert_eq!(String::from_utf8(output.stdout)?, "1234 12 77 xxx.xxx.. 4 121 121\n");

    Ok(())
}

/// The line PHP 8.5 prints for the same code.
#[test]
fn a_compiled_package_spreads_arguments_as_php_does() -> Result<(), Box<dyn std::error::Error>> {
    let source = br#"<?php
namespace App;

function joined(string $a, int $b = 7, string ...$rest): string { return "$a$b" . implode(',', $rest); }
class Format
{
    public function __construct(public string $a = '', public string $b = 'b') {}
    public function pair(string $a, string $b = '-'): string { return $a . $b; }
    public static function of(int $x, float $y = 1.5): string { return "$x/$y"; }
    public function sum(int $first, int ...$more): int { return $first + array_sum($more); }
}
class Wide extends Format {}
final class Spreads
{
    public static function run(int $turns): string
    {
        $format = new Format();
        $seen = $format->pair(...['x', 'y']) . $format->pair(...['x']) . $format->pair(...['b' => 'B', 'a' => 'A']);
        $seen .= ' ' . Format::of(...[3]) . ' ' . Format::of(...['y' => 2, 'x' => 1]);
        $seen .= ' ' . $format->sum(...[1, 2, 3]) . $format->sum(1, ...[4, 5]);
        $seen .= ' ' . joined(...['a']) . joined(...['a', 2, 'c', 'd']) . ' ' . (new Format(...['p']))->b;
        $call = fn(string $a, string $b = '!') => $a . $b;
        $method = 'pair';
        $seen .= ' ' . $call(...['q']) . $call(...['b' => '2', 'a' => '1']) . $format->$method(...['m', 'n']);
        $seen .= ' ' . (new Wide())->{$method}(...['w']) . sprintf(...['%s-%s', 'u', 'v']);
        $named = [Format::class, 'of'];
        $seen .= ' ' . $named(...[2, 3]);
        foreach ([fn() => $format->pair(...[]), fn() => $format->pair(...['c' => 1]), fn() => Format::of(...['no'])] as $fails) {
            try {
                $fails();
            } catch (\Error $error) {
                $seen .= ' ' . get_class($error) . ': ' . preg_replace('/, called in .*/', '', preg_replace('/ passed in .* and /', ' passed and ', $error->getMessage())) . ';';
            }
        }

        return $seen;
    }
}
"#;
    let text = Expression::Call(FunctionId(1), vec![int(1)]);
    let main =
        main_of(vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(int(0)))], Vec::new());
    let (classes, mut functions) =
        mago_native::php::lower(&[("Spreads.php", &source[..])], b"App\\Spreads", b"run", 1)?;
    functions.insert(0, main);

    let output =
        run(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })?;

    assert!(output.status.success(), "{} {}", output.status, String::from_utf8_lossy(&output.stdout));
    assert_eq!(
        String::from_utf8(output.stdout)?,
        "xyx-AB 3/1.5 1/2 610 a7a2c,d b q!12mn w-u-v 2/3 ArgumentCountError: Too few arguments to function App\\Format::pair(), 0 passed and at least 1 expected; Error: Unknown named parameter $c; TypeError: App\\Format::of(): Argument #1 ($x) must be of type int, string given;\n"
    );

    Ok(())
}

/// The line PHP 8.5 prints for the same code.
#[test]
fn a_compiled_package_walks_an_object_s_properties_as_php_does() -> Result<(), Box<dyn std::error::Error>> {
    let source = br#"<?php
namespace App;

class Base
{
    public $a = 'A';
    protected $b = 'B';
    private $c = 'C';
    public function inBase(object $of): string { $seen = ''; foreach ($of as $k => $v) { $seen .= "$k$v,"; } return $seen; }
}
class Child extends Base
{
    public $d = 'D';
    private $e = 'E';
    public function mine(): string { $seen = ''; foreach ($this as $k => $v) { $seen .= "$k$v,"; } return $seen; }
}
class Other
{
    public static function outside(Child $of): string { $seen = ''; foreach ($of as $v) { $seen .= $v; } return $seen; }
    public static function live(Child $of): string
    {
        $seen = '';
        foreach ($of as $k => $v) {
            $seen .= $v;
            if ($k === 'a') { $of->d = 'Z'; }
        }
        return $seen;
    }
}
final class Walks
{
    public static function run(int $turns): string
    {
        $child = new Child();
        $seen = $child->mine() . ' ' . $child->inBase($child) . ' ' . Other::outside($child) . ' ';
        foreach (new Child() as $k => $v) { $seen .= "$k=$v;"; }
        $seen .= ' ' . Other::live($child);

        return $seen;
    }
}
"#;
    let text = Expression::Call(FunctionId(1), vec![int(1)]);
    let main =
        main_of(vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(int(0)))], Vec::new());
    let (classes, mut functions) = mago_native::php::lower(&[("Walks.php", &source[..])], b"App\\Walks", b"run", 1)?;
    functions.insert(0, main);

    let output =
        run(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })?;

    assert!(output.status.success(), "{} {}", output.status, String::from_utf8_lossy(&output.stderr));
    assert_eq!(String::from_utf8(output.stdout)?, "aA,bB,dD,eE, aA,bB,cC,dD, AD a=A;d=D; AZ\n");

    Ok(())
}

/// The line PHP 8.5 prints for the same code.
#[test]
fn a_compiled_package_restores_dates_from_their_properties() -> Result<(), Box<dyn std::error::Error>> {
    let source = br"<?php
namespace App;

class Moment extends \DateTime
{
    public static function __set_state($dump): static
    {
        $date = parent::__set_state((array) $dump);

        return new static($date->format('Y-m-d H:i:s.u'), $date->getTimezone());
    }
    public function __unserialize(array $data): void
    {
        parent::__unserialize($data);
    }
}
class Zone extends \DateTimeZone {}
final class Restores
{
    public static function run(int $turns): string
    {
        $data = ['date' => '2024-01-02 03:04:05.000000', 'timezone_type' => 3, 'timezone' => 'Europe/Sofia'];
        $moment = Moment::__set_state($data);
        $seen = get_class($moment) . ' ' . $moment->format('c');
        $other = new Moment('2000-01-01 00:00:00', new \DateTimeZone('UTC'));
        $other->__unserialize($data);
        $seen .= ' ' . $other->format('c');
        $plain = new \DateTimeImmutable('2000-01-01', new \DateTimeZone('UTC'));
        $plain->__unserialize($data);
        $seen .= ' ' . $plain->format('c') . ' ' . \DateTime::__set_state($data)->format('H:i');
        $seen .= ' ' . get_class(Zone::__set_state(['timezone_type' => 3, 'timezone' => 'UTC']));
        $span = \DateInterval::__set_state((array) new \DateInterval('P1Y2M3DT4H'));
        $seen .= ' ' . $span->format('%y %m %d %h');
        try {
            \DateTime::__set_state([]);
        } catch (\Error $error) {
            $seen .= ' ' . $error->getMessage();
        }

        return $seen;
    }
}
";
    let text = Expression::Call(FunctionId(1), vec![int(1)]);
    let main =
        main_of(vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(int(0)))], Vec::new());
    let (classes, mut functions) =
        mago_native::php::lower(&[("Restores.php", &source[..])], b"App\\Restores", b"run", 1)?;
    functions.insert(0, main);

    let output =
        run(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })?;

    assert!(output.status.success(), "{} {}", output.status, String::from_utf8_lossy(&output.stderr));
    assert_eq!(
        String::from_utf8(output.stdout)?,
        "App\\Moment 2024-01-02T03:04:05+02:00 2024-01-02T03:04:05+02:00 2024-01-02T03:04:05+02:00 03:04 DateTimeZone 1 2 3 4 Invalid serialization data for DateTime object\n"
    );

    Ok(())
}

/// The line PHP 8.5 prints for the same code.
#[test]
fn a_compiled_package_leaves_out_a_property_that_holds_nothing_yet() -> Result<(), Box<dyn std::error::Error>> {
    let source = br#"<?php
namespace App;

class Sparse
{
    public int $n;
    public ?string $s;
    public $u;
    public int $k = 3;
    public array $a;
    public \stdClass $o;
    public string $t;
    public ?Sparse $next;
    public function each(): string { $seen = ''; foreach ($this as $k => $v) { $seen .= "$k;"; } return $seen; }
    public function write(): void { $this->s = null; }
}
final class Unwritten
{
    public static function run(int $turns): string
    {
        $a = new Sparse();
        $seen = $a->each() . implode(',', array_keys(get_object_vars($a))) . ' ' . serialize($a);
        $seen .= ' ' . var_export($a, true) . print_r($a, true) . implode(',', array_keys((array) $a));
        ob_start();
        var_dump($a);
        $seen .= preg_replace('/#\d+/', '', ob_get_clean());
        $a->write();
        $seen .= $a->each() . serialize($a);
        foreach ($a as $k => $v) {
            $seen .= "$k;";
            if ($k === 'u') { $a->t = 'now'; }
        }

        return $seen;
    }
}
"#;
    let text = Expression::Call(FunctionId(1), vec![int(1)]);
    let main =
        main_of(vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(int(0)))], Vec::new());
    let (classes, mut functions) =
        mago_native::php::lower(&[("Unwritten.php", &source[..])], b"App\\Unwritten", b"run", 1)?;
    functions.insert(0, main);

    let output =
        run(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })?;

    assert!(output.status.success(), "{} {}", output.status, String::from_utf8_lossy(&output.stderr));
    assert_eq!(
        String::from_utf8(output.stdout)?,
        "u;k;u,k O:10:\"App\\Sparse\":2:{s:1:\"u\";N;s:1:\"k\";i:3;} \\App\\Sparse::__set_state(array(\n   'u' => NULL,\n   'k' => 3,\n))App\\Sparse Object\n(\n    [u] => \n    [k] => 3\n)\nu,kobject(App\\Sparse) (2) {\n  [\"n\"]=>\n  uninitialized(int)\n  [\"s\"]=>\n  uninitialized(?string)\n  [\"u\"]=>\n  NULL\n  [\"k\"]=>\n  int(3)\n  [\"a\"]=>\n  uninitialized(array)\n  [\"o\"]=>\n  uninitialized(stdClass)\n  [\"t\"]=>\n  uninitialized(string)\n  [\"next\"]=>\n  uninitialized(?App\\Sparse)\n}\ns;u;k;O:10:\"App\\Sparse\":3:{s:1:\"s\";N;s:1:\"u\";N;s:1:\"k\";i:3;}s;u;k;t;\n"
    );

    Ok(())
}

/// The line PHP 8.5 prints for the same code.
#[test]
fn a_compiled_package_makes_objects_with_no_constructor() -> Result<(), Box<dyn std::error::Error>> {
    let source = br"<?php
namespace App;

class Stamp extends \DateTimeImmutable
{
    public string $label = 'none';

    public function __construct(string $label = 'built')
    {
        parent::__construct('2026-01-02 03:04:05', new \DateTimeZone('UTC'));
        $this->label = $label;
    }
}

class Day extends \DateTime
{
    public function __construct()
    {
        parent::__construct('2000-01-01', new \DateTimeZone('UTC'));
    }
}

class Plain
{
    public int $n = 3;
    public $u;
    public function __construct() { $this->u = 'set'; }
}
final class Bare
{
    public static function run(int $turns): string
    {
        $zone = new \DateTimeZone('UTC');
        $a = Stamp::createFromFormat('Y-m-d H:i', '2024-05-06 07:08', $zone);
        $seen = get_class($a) . ' ' . $a->label . ' ' . $a->format('c');
        $seen .= var_export(Stamp::createFromFormat('Y', 'no'), true);
        $b = Stamp::createFromMutable(new \DateTime('2001-02-03', $zone));
        $seen .= ' ' . get_class($b) . $b->format(' Y-m-d ') . get_class($b->modify('+1 day'));
        $c = Stamp::createFromInterface($a);
        $seen .= ' ' . get_class($c) . $c->format(' H:i ') . $c->label;
        $d = Day::createFromImmutable($a);
        $seen .= ' ' . get_class($d) . $d->format(' Y ');
        $e = Day::createFromFormat('!d/m/Y', '03/04/2022', $zone);
        $seen .= get_class($e) . $e->format(' c ');
        $p = (new \ReflectionClass(Plain::class))->newInstanceWithoutConstructor();
        $seen .= get_class($p) . ' ' . $p->n . var_export($p->u, true);
        $s = (new \ReflectionClass('stdClass'))->newInstanceWithoutConstructor();
        $seen .= ' ' . get_class($s);
        $h = (new \ReflectionClass(Stamp::class))->newInstanceWithoutConstructor();
        $seen .= ' ' . $h->label;

        return $seen;
    }
}
";
    let text = Expression::Call(FunctionId(1), vec![int(1)]);
    let main =
        main_of(vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(int(0)))], Vec::new());
    let (classes, mut functions) = mago_native::php::lower(&[("Bare.php", &source[..])], b"App\\Bare", b"run", 1)?;
    functions.insert(0, main);

    let output =
        run(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })?;

    assert!(output.status.success(), "{} {}", output.status, String::from_utf8_lossy(&output.stderr));
    assert_eq!(
        String::from_utf8(output.stdout)?,
        "App\\Stamp none 2024-05-06T07:08:00+00:00false App\\Stamp 2001-02-03 App\\Stamp App\\Stamp 07:08 none App\\Day 2024 App\\Day 2022-04-03T00:00:00+00:00 App\\Plain 3NULL stdClass none\n"
    );

    Ok(())
}

/// The line PHP 8.5 prints for the same code.
#[test]
fn a_compiled_package_encodes_its_objects_as_json() -> Result<(), Box<dyn std::error::Error>> {
    let source = br"<?php
namespace App;

class Line
{
    public int $count = 2;
    public string $name;
    private int $secret = 9;
    protected ?string $hidden = null;
    public ?Line $next = null;
    public int $later;
}

class Blank {}

class Told implements \JsonSerializable
{
    public int $n = 5;
    public function __construct(private bool $itself) {}
    public function jsonSerialize(): mixed { return $this->itself ? $this : ['told' => [$this->n, new Blank()]]; }
}
final class Encodes
{
    public static function run(int $turns): string
    {
        $line = new Line();
        $line->name = 'tea';
                $line->next = new Line();
        $seen = json_encode($line) . ' ' . json_encode([new Blank(), new Told(true), new Told(false)]);
        $seen .= ' ' . json_encode(new Blank(), JSON_PRETTY_PRINT) . json_encode(fn() => 1);
                $line->next = $line;
        $seen .= ' ' . var_export(json_encode($line), true) . ' ' . json_last_error() . ' ' . json_last_error_msg();

        return $seen;
    }
}
";
    let text = Expression::Call(FunctionId(1), vec![int(1)]);
    let main =
        main_of(vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(int(0)))], Vec::new());
    let (classes, mut functions) =
        mago_native::php::lower(&[("Encodes.php", &source[..])], b"App\\Encodes", b"run", 1)?;
    functions.insert(0, main);

    let output =
        run(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })?;

    assert!(output.status.success(), "{} {}", output.status, String::from_utf8_lossy(&output.stderr));
    assert_eq!(
        String::from_utf8(output.stdout)?,
        "{\"count\":2,\"name\":\"tea\",\"next\":{\"count\":2,\"next\":null}} [{},{\"n\":5},{\"told\":[5,{}]}] {}{} false 6 Recursion detected\n"
    );

    Ok(())
}

/// The line PHP 8.5 prints for the same code.
#[test]
fn a_compiled_package_reads_an_enum_case_by_name() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php
namespace App;

enum Suit: string
{
    case Hearts = 'h';
    case Spades = 's';
}

enum Rank: int
{
    case Low = 2;
    case High = 14;
}

enum Status: string
{
    const PREFIX = 'order.';

    case Paid = self::PREFIX . 'paid';
    case Sent = 'sent';
}

enum Side { case Left; case Right; }

class Held
{
    public static function any(mixed $held): mixed { return $held; }
}
final class Cases
{
    public static function run(int $turns): string
    {
        $all = [Suit::Spades, Rank::High, Status::Paid, Status::Sent];
        $seen = json_encode($all) . ' ' . json_encode(['s' => Suit::Hearts, 'r' => Rank::Low]);
        $seen .= ' ' . var_export(json_encode(Side::Left), true) . ' ' . json_last_error() . ' ' . json_last_error_msg();
        foreach ([Status::Paid, Side::Right, Rank::Low] as $case) {
            $seen .= ' ' . implode(',', (array) $case) . ' ' . Held::any($case)->name;
        }
        $seen .= ' ' . Held::any(Status::Paid)->value . ' ' . Held::any(Rank::High)->value;
        ob_start();
        var_dump(Suit::Hearts, Side::Left, [Status::Paid]);
        var_export([Suit::Hearts, Side::Left]);
print_r([Rank::Low, Side::Right, Status::Sent]);
        $seen .= ' ' . ob_get_clean();

        return $seen;
    }
}
";
    let text = Expression::Call(FunctionId(1), vec![int(1)]);
    let main =
        main_of(vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(int(0)))], Vec::new());
    let (classes, mut functions) = mago_native::php::lower(&[("Cases.php", &source[..])], b"App\\Cases", b"run", 1)?;
    functions.insert(0, main);

    let output =
        run(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })?;

    assert!(output.status.success(), "{} {}", output.status, String::from_utf8_lossy(&output.stderr));
    assert_eq!(
        String::from_utf8(output.stdout)?,
        "[\"s\",14,\"order.paid\",\"sent\"] {\"s\":\"h\",\"r\":2} false 11 Non-backed enums have no default serialization Paid,order.paid Paid Right Right Low,2 Low order.paid 14 enum(App\\Suit::Hearts)\nenum(App\\Side::Left)\narray(1) {\n  [0]=>\n  enum(App\\Status::Paid)\n}\narray (\n  0 => \n  \\App\\Suit::Hearts,\n  1 => \n  \\App\\Side::Left,\n)Array\n(\n    [0] => App\\Rank Enum:int\n        (\n            [name] => Low\n            [value] => 2\n        )\n\n    [1] => App\\Side Enum\n        (\n            [name] => Right\n        )\n\n    [2] => App\\Status Enum:string\n        (\n            [name] => Sent\n            [value] => sent\n        )\n\n)\n\n"
    );

    Ok(())
}

#[test]
fn a_compiled_package_unserializes_its_objects() -> Result<(), Box<dyn std::error::Error>> {
    let source = br#"<?php
namespace App;

class User
{
    public function __construct(public string $name = 'ada') {}
}

class Job
{
    protected ?string $queue = null;
    private array $seen = [];

    public function __construct(private int $tries, private User $user) {}

    public function ran(): string { $this->seen[] = $this->tries; $this->tries++; return "{$this->user->name} {$this->tries} " . count($this->seen); }
}

class Woken
{
    public int $n;
    public string $late;
    public function __construct() { $this->n = 1; $this->late = 'built'; }
    public function __serialize(): array { return ['count' => 7]; }
    public function __unserialize(array $data): void { $this->n = $data['count']; }
}

class Sealed
{
    public readonly int $at;
    public private(set) int $mine = 1;
    public function __construct() { $this->at = 2; }
}

class Wakes
{
    public int $id = 0;
    private $handle;
    public function __wakeup(): void { $this->handle = 'open'; }
    public function handle(): ?string { return $this->handle; }
}

class Child extends Job
{
    public bool $done = false;
}
final class Stores
{
    public static function run(int $turns): string
    {
        $stored = serialize(new Job(3, new User('grace')));
        $job = unserialize($stored);
        $seen = get_class($job) . ' ' . (serialize($job) === $stored ? 'same' : 'changed') . ' ' . $job->ran();
        $child = unserialize(serialize(new Child(5, new User())));
        $seen .= ' ' . get_class($child) . ' ' . $child->ran();
        try {
            unserialize(str_replace(':4:{', ':3:{', preg_replace('/s:\d+:"\0App\\\\Job\0tries";i:3;/', '', $stored)))->ran();
        } catch (\Error $error) {
            $seen .= ' ' . $error->getMessage();
        }
        $woken = unserialize(serialize(new Woken()));
        $seen .= ' ' . $woken->n;
        try {
            $seen .= $woken->late;
        } catch (\Error $error) {
            $seen .= ' ' . $error->getMessage();
        }
        $seen .= ' ' . unserialize(serialize(new Wakes()))->handle();
        $any = unserialize(serialize(new Wakes()));
        $any->id = 9;
        $seen .= ' ' . $any->id;
$sealed = unserialize(serialize(new Sealed()));
try {
    $sealed->at = 5;
} catch (\Error $error) {
    $seen .= ' ' . $error->getMessage();
}
try {
    $sealed->mine = 5;
} catch (\Error $error) {
    $seen .= ' ' . $error->getMessage();
}
$seen .= ' ' . $sealed->at . $sealed->mine;

        return $seen;
    }
}
"#;
    let text = Expression::Call(FunctionId(1), vec![int(1)]);
    let main =
        main_of(vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(int(0)))], Vec::new());
    let (classes, mut functions) = mago_native::php::lower(&[("Stores.php", &source[..])], b"App\\Stores", b"run", 1)?;
    functions.insert(0, main);

    let output =
        run(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })?;

    assert!(output.status.success(), "{} {}", output.status, String::from_utf8_lossy(&output.stderr));
    assert_eq!(
        String::from_utf8(output.stdout)?,
        "App\\Job same grace 4 1 App\\Child ada 6 1 Typed property App\\Job::$tries must not be accessed before initialization 7 Typed property App\\Woken::$late must not be accessed before initialization open 9 Cannot modify readonly property App\\Sealed::$at Cannot modify private(set) property App\\Sealed::$mine from scope App\\Stores 21\n"
    );

    Ok(())
}

/// The line PHP 8.5 prints for the same code.
#[test]
fn a_compiled_package_runs_each_destructor_as_php_does() -> Result<(), Box<dyn std::error::Error>> {
    let source = br#"<?php
namespace App;

class Log
{
    public static string $seen = '';
    public static ?object $kept = null;
}

class Held
{
    public function __construct(public string $name) {}
    public function __destruct() { Log::$seen .= " end {$this->name}"; }
}

class Child extends Held
{
    private ?Held $inner = null;
    public function hold(Held $inner): void { $this->inner = $inner; }
}

class Cycle
{
    private ?Cycle $self = null;
    public function __construct(private int $at) { $this->self = $this; }
    public function __destruct() { Log::$seen .= " cycle {$this->at}"; }
}

class Back
{
    public function __destruct() { Log::$kept = $this; Log::$seen .= ' back'; }
}

class Fails
{
    public function __construct() { throw new \RuntimeException('no'); }
    public function __destruct() { Log::$seen .= ' never'; }
}

class Last
{
    public function __destruct() { echo "last\n"; }
}

class Kept
{
    public static ?Last $last = null;
}
final class Ends
{
    public static function run(int $turns): string
    {
        $a = new Held('a');
        $a = null;
        Log::$seen .= ' after';
        $outer = new Child('outer');
        $outer->hold(new Held('inner'));
        $outer = null;
        new Held('dropped');
        Log::$seen .= ' ;';
        new Cycle(1);
        new Cycle(2);
        Log::$seen .= ' collects';
        gc_collect_cycles();
        $back = new Back();
        $back = null;
        Log::$seen .= ' ' . get_class(Log::$kept);
        Log::$kept = null;
        Log::$seen .= ' gone';
        try {
            new Fails();
        } catch (\RuntimeException $error) {
            Log::$seen .= " {$error->getMessage()}";
        }
        Kept::$last = new Last();
        $seen = Log::$seen . "\n";

        return $seen;
    }
}
"#;
    let text = Expression::Call(FunctionId(1), vec![int(1)]);
    let main =
        main_of(vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(int(0)))], Vec::new());
    let (classes, mut functions) = mago_native::php::lower(&[("Ends.php", &source[..])], b"App\\Ends", b"run", 1)?;
    functions.insert(0, main);

    let output =
        run(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })?;

    assert!(output.status.success(), "{} {}", output.status, String::from_utf8_lossy(&output.stderr));
    assert_eq!(
        String::from_utf8(output.stdout)?,
        " end a after end outer end inner end dropped ; collects cycle 1 cycle 2 back App\\Back gone no\n\nlast\n"
    );

    Ok(())
}

#[test]
fn a_compiled_package_tells_a_function_its_variadic_arguments() -> Result<(), Box<dyn std::error::Error>> {
    let source = br#"<?php
namespace App;

function free(int $first = 7, int ...$rest): string
{
    $read = func_num_args() . ':' . implode(',', func_get_args());
    $rest[] = 9;

    return $read . '|' . implode(',', func_get_args()) . '|' . (func_num_args() > 1 ? func_get_arg(1) : '-');
}

final class Posting
{
    private static function all(string $to, string ...$parts): string
    {
        return func_num_args() . ':' . implode(',', func_get_args()) . ' ' . $to;
    }

    private static function thrown(int ...$numbers): string
    {
        $trace = (new \Exception('x'))->getTraceAsString();

        return substr($trace, strpos($trace, ': ') + 2, strpos($trace, "\n") - strpos($trace, ': ') - 2);
    }

    public static function run(int $turns): string
    {
        $more = [3, 4];

        return implode("\n", [
            free(), free(1), free(1, 2), free(1, 2, ...$more), free(1, ...$more),
            self::all('a'), self::all('a', 'b', 'c'), self::all('a', ...['d', 'e']),
            self::thrown(1, 2, ...$more), self::thrown(),
        ]);
    }
}
"#;
    let text = Expression::Call(FunctionId(1), vec![int(1)]);
    let main =
        main_of(vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(int(0)))], Vec::new());
    let (classes, mut functions) = mago_native::php::lower(&[("Posting.php", source)], b"App\\Posting", b"run", 1)?;
    functions.insert(0, main);
    let output =
        run(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })?;
    assert_eq!(
        (output.status.code(), String::from_utf8_lossy(&output.stdout).as_ref()),
        (
            Some(0),
            "0:||-\n\
                1:1|1|-\n\
                2:1,2|1,2|2\n\
                4:1,2,3,4|1,2,3,4|2\n\
                3:1,3,4|1,3,4|3\n\
                1:a a\n\
                3:a,b,c a\n\
                3:a,d,e a\n\
                App\\Posting::thrown(1, 2, 3, 4)\n\
                App\\Posting::thrown()\n"
        )
    );

    Ok(())
}

/// What PHP 8.5 prints for the same code.
#[test]
fn a_compiled_package_decodes_objects_limits_backtracks_and_writes_a_private_property()
-> Result<(), Box<dyn std::error::Error>> {
    let source = br#"<?php
namespace App;

class Posting
{
    private string $held = 'first';

    public static function run(int $turns): string
    {
        $decoded = json_decode('{"a":{"b":[{"c":1}]},"2":true}');
        $read = $decoded->a->b[0]->c . get_class($decoded) . count((array) $decoded);

        ini_set('pcre.backtrack_limit', '1');
        $limited = @preg_match('/(a+)+b/', 'aaaaaaaaaaaaaaaaaaaab') === false ? 'limited' : 'matched';
        ini_set('pcre.backtrack_limit', '1000000');
        $limited .= preg_match('/a+b/', 'aab');

        $posting = new self();
        (new \ReflectionProperty($posting, 'held'))->setValue($posting, 'written');

        return $read . ' ' . $limited . ' ' . $posting->held;
    }
}
"#;
    let text = Expression::Call(FunctionId(1), vec![int(1)]);
    let main =
        main_of(vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(int(0)))], Vec::new());
    let (classes, mut functions) = mago_native::php::lower(&[("Posting.php", source)], b"App\\Posting", b"run", 1)?;
    functions.insert(0, main);
    let output =
        run(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })?;
    assert_eq!(
        (output.status.code(), String::from_utf8_lossy(&output.stdout).as_ref()),
        (Some(0), "1stdClass2 limited1 written\n")
    );

    Ok(())
}

/// What PHP 8.5 prints for the same code.
#[test]
fn a_compiled_package_reads_the_bytes_of_a_text() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php
namespace App;

class Posting
{
    public static function run(int $turns): string
    {
        return self::read('ab', 1);
    }

    private static function read(string $bytes, int $at): string
    {
        return $bytes[0] . $bytes[$at] . $bytes[-1] . ord($bytes[$at]) . (isset($bytes[2]) ? 'held' : 'none');
    }
}
";
    let text = Expression::Call(FunctionId(1), vec![int(1)]);
    let main =
        main_of(vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(int(0)))], Vec::new());
    let (classes, mut functions) = mago_native::php::lower(&[("Posting.php", source)], b"App\\Posting", b"run", 1)?;
    functions.insert(0, main);
    let output =
        run(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })?;
    assert_eq!((output.status.code(), String::from_utf8_lossy(&output.stdout).as_ref()), (Some(0), "abb98none\n"));

    Ok(())
}

/// PHP 8.5 without gmp prints the same, and a method with a construct that is not compiled throws where it runs.
#[test]
fn a_linked_package_throws_where_it_reaches_what_there_is_none_of() -> Result<(), Box<dyn std::error::Error>> {
    let source = br#"<?php
namespace App;

class Posting
{
    public static function run(int $turns): string
    {
        $held = self::total(0);
        try {
            self::total($turns);
        } catch (\Throwable $error) {
            $held .= ' ' . get_class($error) . ': ' . $error->getMessage();
        }
        try {
            return $held . ', ' . self::made();
        } catch (\Throwable $error) {
            return $held . ', ' . get_class($error);
        }
    }

    private static function total(int $number): string
    {
        if ($number > 0) {
            return gmp_strval(gmp_add($number, 1));
        }

        return 'none';
    }

    private static function made(): string
    {
        $posting = new Draft();

        return 'made';
    }
}

abstract class Draft
{
}
"#;
    let called: [(&[u8], &[u8]); 1] = [(b"app\\posting", b"run")];
    let outside = mago_native::php::Outside::default();
    let linked = mago_native::php::lower_linked(&[("Posting.php", source)], &["Posting.php"], &called, &outside, 1)?;
    let mut functions = linked.functions;
    let run_at = functions.iter().position(|function| function.name.ends_with(b"::run")).ok_or("no `run`")?;
    let text = Expression::Call(FunctionId(run_at + 1), vec![int(1)]);
    let main =
        main_of(vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(int(0)))], Vec::new());
    functions.insert(0, main);
    let program = Program {
        classes: linked.classes,
        functions,
        main: FunctionId(0),
        worker: None,
        facts: Vec::new(),
        acyclic: false,
    };
    let output = run(&program)?;
    assert_eq!(
        (output.status.code(), String::from_utf8_lossy(&output.stdout).as_ref()),
        (Some(0), "none Error: Call to undefined function gmp_strval(), Error\n")
    );

    Ok(())
}

/// What PHP 8.5 prints for the same code.
#[test]
fn a_compiled_package_returns_early_from_a_constructor_that_set_every_property()
-> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php
namespace App;

class Posting
{
    public readonly string $name;
    public readonly int $rank;

    public function __construct(array $names)
    {
        if ($names === []) {
            $this->name = 'none';
            $this->rank = 0;

            return;
        }
        $this->rank = 1;
        foreach ($names as $name) {
            if ($name !== '') {
                $this->name = $name;

                return;
            }
        }
        $this->name = 'empty';
    }

    public static function run(int $turns): string
    {
        $made = [new self([]), new self(['', 'ada']), new self([''])];

        return implode(' ', array_map(fn ($one) => $one->name . $one->rank, $made));
    }
}
";
    let text = Expression::Call(FunctionId(1), vec![int(1)]);
    let main =
        main_of(vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(int(0)))], Vec::new());
    let (classes, mut functions) = mago_native::php::lower(&[("Posting.php", source)], b"App\\Posting", b"run", 1)?;
    functions.insert(0, main);
    let output =
        run(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })?;
    assert_eq!(
        (output.status.code(), String::from_utf8_lossy(&output.stdout).as_ref()),
        (Some(0), "none0 ada1 empty1\n")
    );

    Ok(())
}

/// What PHP 8.5 prints for the same code.
#[test]
fn a_compiled_package_gathers_objects_of_a_class_from_a_call_by_name() -> Result<(), Box<dyn std::error::Error>> {
    let source = br#"<?php
namespace App;

class Thing
{
    public function __construct(public readonly string $name)
    {
    }
}

class Posting
{
    public static function run(int $turns): string
    {
        $with = 'named';
        $gathered = (new self())->$with(new Thing('one'), new Thing('two'));
        try {
            (new self())->$with(new Thing('one'), new self());
        } catch (\TypeError $error) {
            return $gathered . ' ' . $error->getMessage();
        }

        return 'no TypeError';
    }

    public function named(Thing ...$things): string
    {
        return implode(' ', array_map(fn (Thing $thing) => $thing->name, $things));
    }
}
"#;
    let text = Expression::Call(FunctionId(1), vec![int(1)]);
    let main =
        main_of(vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(int(0)))], Vec::new());
    let (classes, mut functions) = mago_native::php::lower(&[("Posting.php", source)], b"App\\Posting", b"run", 1)?;
    functions.insert(0, main);
    let output =
        run(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })?;
    let told = "one two App\\Posting::named(): Argument #2 ($things) must be of type App\\Thing, App\\Posting given\n";
    assert_eq!((output.status.code(), String::from_utf8_lossy(&output.stdout).as_ref()), (Some(0), told));

    Ok(())
}

/// What PHP 8.5 prints for the same code.
#[test]
fn a_compiled_package_catches_a_failed_assert() -> Result<(), Box<dyn std::error::Error>> {
    let source = br#"<?php
namespace App;

class Posting
{
    public static function run(int $turns): string
    {
        $told = '';
        foreach ([0, $turns] as $count) {
            try {
                assert($count !== 0);
                assert($count > 1, 'too few');
            } catch (\AssertionError $error) {
                $told .= $error->getMessage() . '; ';
            }
        }

        return $told;
    }
}
"#;
    let text = Expression::Call(FunctionId(1), vec![int(1)]);
    let main =
        main_of(vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(int(0)))], Vec::new());
    let (classes, mut functions) = mago_native::php::lower(&[("Posting.php", source)], b"App\\Posting", b"run", 1)?;
    functions.insert(0, main);
    let output =
        run(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })?;
    assert_eq!(
        (output.status.code(), String::from_utf8_lossy(&output.stdout).as_ref()),
        (Some(0), "assert($count !== 0); too few; \n")
    );

    Ok(())
}

/// What PHP 8.5 prints for the same code: an array of many literals holds each entry under the key it is written with.
#[test]
fn a_compiled_package_reads_a_large_array_of_literals() -> Result<(), Box<dyn std::error::Error>> {
    let listed = "'a\\0b\"', 7, -3, 1.5, 1.0E+25, true, null, [], ".repeat(10);
    let keyed = (0..70).map(|at| format!("'{at}' => [{at} => 'n{at}'], ")).collect::<Vec<_>>().concat();
    let source = format!(
        "<?php
namespace App;

class Posting
{{
    public static function run(int $turns): string
    {{
        $listed = [{listed}];
        $keyed = [{keyed}'x' => 'first', 'x' => 'last'];
        $told = [count($listed), strlen($listed[72]), $listed[75] === 1.5, $listed[76] === 1.0E+25, $listed[78]];

        return json_encode($told) . count($keyed) . $keyed[69][69] . $keyed['x'];
    }}
}}
"
    );
    let text = Expression::Call(FunctionId(1), vec![int(1)]);
    let main =
        main_of(vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(int(0)))], Vec::new());
    let (classes, mut functions) =
        mago_native::php::lower(&[("Posting.php", source.as_bytes())], b"App\\Posting", b"run", 1)?;
    functions.insert(0, main);
    let output =
        run(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })?;
    assert_eq!(
        (output.status.code(), String::from_utf8_lossy(&output.stdout).as_ref()),
        (Some(0), "[80,5,true,true,null]71n69last\n")
    );

    Ok(())
}

/// What PHP 8.5 prints for the same code.
#[test]
fn a_compiled_package_returns_its_own_interface_named_as_a_built_in_one() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php
namespace App;

interface DateTimeInterface
{
    public function zone(): string;
}

class Stamp implements DateTimeInterface
{
    public function zone(): string
    {
        return 'UTC';
    }

    public function at(): DateTimeInterface
    {
        return new Stamp();
    }
}

class Posting
{
    public static function run(int $turns): string
    {
        return (new Stamp())->at()->zone();
    }
}
";
    let text = Expression::Call(FunctionId(1), vec![int(1)]);
    let main =
        main_of(vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(int(0)))], Vec::new());
    let (classes, mut functions) = mago_native::php::lower(&[("Posting.php", source)], b"App\\Posting", b"run", 1)?;
    functions.insert(0, main);
    let output =
        run(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })?;
    assert_eq!((output.status.code(), String::from_utf8_lossy(&output.stdout).as_ref()), (Some(0), "UTC\n"));

    Ok(())
}

/// What PHP 8.5 prints for the same code.
#[test]
fn a_compiled_package_loops_over_an_iterator_whose_keys_are_objects() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php
namespace App;

class Name
{
    public function __construct(public string $held)
    {
    }
}

class Named implements \\Iterator
{
    private int $at = 0;

    public function rewind(): void
    {
        $this->at = 0;
    }

    public function valid(): bool
    {
        return $this->at < 2;
    }

    public function current(): mixed
    {
        return $this->at;
    }

    public function key(): mixed
    {
        return new Name('n');
    }

    public function next(): void
    {
        $this->at++;
    }
}

class Posting
{
    public static function run(int $turns): string
    {
        $told = '';
        foreach (new Named() as $name => $value) {
            $told .= $name->held . $value;
        }

        return $told;
    }
}
";
    let text = Expression::Call(FunctionId(1), vec![int(1)]);
    let main =
        main_of(vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(int(0)))], Vec::new());
    let (classes, mut functions) = mago_native::php::lower(&[("Posting.php", source)], b"App\\Posting", b"run", 1)?;
    functions.insert(0, main);
    let output =
        run(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })?;
    assert_eq!((output.status.code(), String::from_utf8_lossy(&output.stdout).as_ref()), (Some(0), "n0n1\n"));

    Ok(())
}

/// What PHP 8.5 prints for the same code: a property a class below declares, of an object another property holds, and a
/// call of one of PHP's functions that names its arguments.
#[test]
fn a_compiled_package_reads_what_a_class_below_declares_and_names_arguments() -> Result<(), Box<dyn std::error::Error>>
{
    let source = b"<?php
namespace App;

abstract class Node
{
}

class Literal extends Node
{
    public function __construct(public int $value)
    {
    }
}

class Binary
{
    public function __construct(public Node $left)
    {
    }
}

class Posting
{
    public static function run(int $turns): string
    {
        $binary = new Binary(new Literal(7));
        $told = '';
        if ($binary->left instanceof Literal) {
            $told .= $binary->left->value;
        }

        return $told . implode('', array_slice([1, 2, 3], offset: 0, length: 2));
    }
}
";
    let text = Expression::Call(FunctionId(1), vec![int(1)]);
    let main =
        main_of(vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(int(0)))], Vec::new());
    let (classes, mut functions) = mago_native::php::lower(&[("Posting.php", source)], b"App\\Posting", b"run", 1)?;
    functions.insert(0, main);
    let output =
        run(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })?;
    assert_eq!((output.status.code(), String::from_utf8_lossy(&output.stdout).as_ref()), (Some(0), "712\n"));

    Ok(())
}

/// What PHP 8.5 prints for the same code: an array beside a number or another array, and `assert` that names what it
/// says.
#[test]
fn a_compiled_package_orders_arrays_and_names_what_assert_says() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php
namespace App;

class Posting
{
    private static function over(mixed $one, mixed $two): int
    {
        return $one > $two ? 1 : 0;
    }

    public static function run(int $turns): string
    {
        $told = self::over([1, 2], 0) . self::over(0, [1]) . self::over([1, 3], [1, 2]) . self::over([1], [1, 2]);
        try {
            assert($turns > 1, description: 'too few');
        } catch (\\AssertionError $error) {
            return $told . ' ' . $error->getMessage();
        }

        return $told;
    }
}
";
    let text = Expression::Call(FunctionId(1), vec![int(1)]);
    let main =
        main_of(vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(int(0)))], Vec::new());
    let (classes, mut functions) = mago_native::php::lower(&[("Posting.php", source)], b"App\\Posting", b"run", 1)?;
    functions.insert(0, main);
    let output =
        run(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })?;
    assert_eq!((output.status.code(), String::from_utf8_lossy(&output.stdout).as_ref()), (Some(0), "1010 too few\n"));

    Ok(())
}

/// What PHP 8.5 prints for the same code: `%` and `/` of two values of any type by zero, which a `catch` takes.
#[test]
fn a_compiled_package_catches_a_division_by_zero_of_any_values() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php
namespace App;

class Posting
{
    private static function left(mixed $one, mixed $two): string
    {
        try {
            return (string) ($one % $two);
        } catch (\\DivisionByZeroError $error) {
            return $error->getMessage();
        }
    }

    private static function over(mixed $one, mixed $two): string
    {
        try {
            return (string) ($one / $two);
        } catch (\\DivisionByZeroError $error) {
            return $error->getMessage();
        }
    }

    private static function whole(int $one, int $two): string
    {
        $told = [];
        try {
            $told[] = $one % $two;
        } catch (\\DivisionByZeroError $error) {
            $told[] = get_class($error);
        }
        try {
            $told[] = intdiv($one, $two);
        } catch (\\DivisionByZeroError $error) {
            $told[] = $error->getMessage();
        }

        return implode(', ', $told);
    }

    public static function run(int $turns): string
    {
        $mixed = self::left(7, 0) . ', ' . self::over(7, 0) . ', ' . self::left(7, 2);

        return $mixed . ', ' . self::whole(7, 0) . ', ' . self::whole(7, 2);
    }
}
";
    let text = Expression::Call(FunctionId(1), vec![int(1)]);
    let main =
        main_of(vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(int(0)))], Vec::new());
    let (classes, mut functions) = mago_native::php::lower(&[("Posting.php", source)], b"App\\Posting", b"run", 1)?;
    functions.insert(0, main);
    let output =
        run(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })?;
    assert_eq!(
        (output.status.code(), String::from_utf8_lossy(&output.stdout).as_ref()),
        (Some(0), "Modulo by zero, Division by zero, 1, DivisionByZeroError, Division by zero, 1, 3\n")
    );

    Ok(())
}

/// What PHP 8.5 prints for the same code: a sum and a product past the range of an `int` are `float`s, which the code
/// that asks tells apart.
#[test]
fn a_compiled_package_sees_an_int_past_its_range_as_a_float() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php
namespace App;

class Posting
{
    private static function add(int $one, int $two): ?int
    {
        $result = $one + $two;

        return is_int($result) ? $result : null;
    }

    private static function multiply(int $one, int $two): string
    {
        $result = $one * $two;

        return is_float($result) ? 'past' : (string) $result;
    }

    private static function negate(int $value): string
    {
        $result = -$value;

        return is_int($result) ? (string) $result : 'past';
    }

    public static function run(int $turns): string
    {
        $told = self::add(9223372036854775807, $turns) ?? 'past';

        $told .= ' ' . self::add(1, 2) . ' ' . self::multiply(9223372036854775807, 2) . ' ' . self::multiply(2, 3);

        return $told . ' ' . self::negate(-9223372036854775807 - 1) . ' ' . self::negate(4);
    }
}
";
    let text = Expression::Call(FunctionId(1), vec![int(1)]);
    let main =
        main_of(vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(int(0)))], Vec::new());
    let (classes, mut functions) = mago_native::php::lower(&[("Posting.php", source)], b"App\\Posting", b"run", 1)?;
    functions.insert(0, main);
    let output =
        run(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })?;
    assert_eq!(
        (output.status.code(), String::from_utf8_lossy(&output.stdout).as_ref()),
        (Some(0), "past 3 past 6 past -4\n")
    );

    Ok(())
}

/// What PHP 8.5 prints for the same code, with the file of constants loaded as composer's `files` loads it: a constant
/// of another file, read by its import and by `namespace\\`.
#[test]
fn a_compiled_package_reads_the_constants_another_file_declares() -> Result<(), Box<dyn std::error::Error>> {
    let constants = b"<?php
namespace App\\Time;

const PER_HOUR = 3_600;
const UNIT = 'h';
";
    let relative = b"<?php
namespace App\\Time;

class Hours
{
    public static function seconds(int $hours): int
    {
        return $hours * namespace\\PER_HOUR;
    }
}
";
    let source = b"<?php
namespace App;

use App\\Time\\Hours;
use const App\\Time\\PER_HOUR;
use const App\\Time\\UNIT;

class Posting
{
    public static function run(int $turns): string
    {
        return Hours::seconds(2) . ' ' . PER_HOUR . UNIT;
    }
}
";
    let text = Expression::Call(FunctionId(1), vec![int(1)]);
    let main =
        main_of(vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(int(0)))], Vec::new());
    let files: [(&str, &[u8]); 3] = [("constants.php", constants), ("Hours.php", relative), ("Posting.php", source)];
    let (classes, mut functions) = mago_native::php::lower(&files, b"App\\Posting", b"run", 1)?;
    functions.insert(0, main);
    let output =
        run(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })?;
    assert_eq!((output.status.code(), String::from_utf8_lossy(&output.stdout).as_ref()), (Some(0), "7200 3600h\n"));

    Ok(())
}

/// What PHP 8.5 prints for the same code: a loop over a property walks the array it started with, while the body
/// removes its entries.
#[test]
fn a_compiled_package_removes_entries_of_the_property_it_loops_over() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php
namespace App;

class Format
{
    public function __construct(public string $name)
    {
    }
}

class Posting
{
    private array $formats = [];

    private function narrow(string $drop): void
    {
        foreach ($this->formats as $key => $format) {
            if ($format->name === $drop) {
                unset($this->formats[$key]);
            }
        }
    }

    private function told(): string
    {
        $told = '';
        foreach ($this->formats as $format) {
            $told .= $format->name;
        }

        return $told;
    }

    public static function run(int $turns): string
    {
        $posting = new Posting();
        foreach (['a', 'b', 'c', 'd'] as $name) {
            $posting->formats[] = new Format($name);
        }
        $posting->narrow('b');
        $first = $posting->told();
        $posting->narrow('a');
        $posting->formats[] = new Format('e');

        return $first . ' ' . $posting->told();
    }
}
";
    let text = Expression::Call(FunctionId(1), vec![int(1)]);
    let main =
        main_of(vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(int(0)))], Vec::new());
    let (classes, mut functions) = mago_native::php::lower(&[("Posting.php", source)], b"App\\Posting", b"run", 1)?;
    functions.insert(0, main);
    let output =
        run(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })?;
    assert_eq!((output.status.code(), String::from_utf8_lossy(&output.stdout).as_ref()), (Some(0), "acd cde\n"));

    Ok(())
}

/// What PHP 8.5 prints: a function that calls what it is given reaches the methods the class that calls it reaches.
#[test]
fn a_compiled_package_hands_its_protected_method_to_array_map() -> Result<(), Box<dyn std::error::Error>> {
    let source = br#"<?php
namespace App;

class Posting
{
    public static function run(int $turns): string
    {
        return implode('|', (new self())->mapped(['a', 'b']));
    }

    public function mapped(array $items): array
    {
        return array_map([$this, 'bound'], $items);
    }

    protected function bound(string $item): string
    {
        return "<$item>";
    }
}
"#;
    let text = Expression::Call(FunctionId(1), vec![int(1)]);
    let main =
        main_of(vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(int(0)))], Vec::new());
    let (classes, mut functions) = mago_native::php::lower(&[("Posting.php", source)], b"App\\Posting", b"run", 1)?;
    functions.insert(0, main);
    let output =
        run(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })?;
    assert_eq!((output.status.code(), String::from_utf8_lossy(&output.stdout).as_ref()), (Some(0), "<a>|<b>\n"));

    Ok(())
}

/// The line PHP 8.5 prints for the same code, and the exception it reports for the object alive at the end.
#[test]
fn a_compiled_package_catches_what_a_destructor_throws() -> Result<(), Box<dyn std::error::Error>> {
    let source = br#"<?php
namespace App;

class Log
{
    public static string $seen = '';
}

class Fails
{
    public function __construct(private string $name) {}

    public function __destruct()
    {
        throw new \Exception($this->name);
    }
}

class Keeps
{
    public ?Fails $held = null;

    public function make(): void
    {
        $local = new Fails('return');
        Log::$seen .= ' made';
    }
}

class Ring
{
    public ?Ring $next = null;

    public function __destruct()
    {
        throw new \Exception('cycle');
    }
}

final class Raises
{
    public static ?Fails $last = null;

    public static function run(int $turns): string
    {
        $one = new Fails('set');
        try {
            $one = null;
            Log::$seen .= ' not';
        } catch (\Exception $e) {
            Log::$seen .= " caught {$e->getMessage()}";
        }
        $keeps = new Keeps();
        try {
            $keeps->make();
            Log::$seen .= ' not';
        } catch (\Exception $e) {
            Log::$seen .= " caught {$e->getMessage()}";
        }
        $keeps->held = new Fails('property');
        try {
            $keeps->held = null;
        } catch (\Exception $e) {
            Log::$seen .= " caught {$e->getMessage()}";
        }
        $list = [new Fails('list')];
        try {
            $list = [];
        } catch (\Exception $e) {
            Log::$seen .= " caught {$e->getMessage()}";
        }
        $ring = new Ring();
        $ring->next = $ring;
        $ring = null;
        try {
            gc_collect_cycles();
            Log::$seen .= ' not';
        } catch (\Exception $e) {
            Log::$seen .= " caught {$e->getMessage()}";
        }
        $seen = Log::$seen;
        Raises::$last = new Fails('last');

        return $seen;
    }
}
"#;
    let text = Expression::Call(FunctionId(1), vec![int(1)]);
    let main =
        main_of(vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(int(0)))], Vec::new());
    let (classes, mut functions) = mago_native::php::lower(&[("Raises.php", &source[..])], b"App\\Raises", b"run", 1)?;
    functions.insert(0, main);

    let output =
        run(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })?;
    let printed = String::from_utf8(output.stdout)?;

    assert_eq!(printed.lines().next(), Some(" caught set made caught return caught property caught list caught cycle"));
    let reported = String::from_utf8(output.stderr)?;
    assert!(reported.contains("last"), "{} {printed} {reported}", output.status);

    Ok(())
}
