//! Runs the middle form in the interpreter, on the programs a package's PHP gives.

#![allow(clippy::panic_in_result_fn)]

use mago_native::mir::Expression;
use mago_native::mir::Function;
use mago_native::mir::FunctionId;
use mago_native::mir::Part;
use mago_native::mir::Program;
use mago_native::mir::Statement;
use mago_native::mir::Type;

/// Interprets the static method of the PHP files, called with `argument`, and gives what `main` prints of its `int`.
fn interpreted(
    sources: &[(&str, &[u8])],
    class: &[u8],
    method: &[u8],
    argument: i64,
) -> Result<String, Box<dyn std::error::Error>> {
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(argument)]);
    let main = Function {
        name: b"App\\Commands::main".to_vec(),
        parameters: 0,
        locals: Vec::new(),
        returns: Some(Type::Int),
        asynchronous: false,
        yields: None,
        body: vec![Statement::WriteLine(vec![Part::Int(call)]), Statement::Return(Some(Expression::Int(0)))],
    };
    let (classes, mut functions) = mago_native::php::lower(sources, class, method, 1)?;
    functions.insert(0, main);
    let mut output = Vec::new();
    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    mago_native::interpret::run(&program, &mut output)?;

    Ok(String::from_utf8(output)?)
}

#[test]
fn a_package_s_typed_function_gives_php_s_answers() -> Result<(), Box<dyn std::error::Error>> {
    let source = br"<?php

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

    assert_eq!(interpreted(&[("Integer.php", source)], b"Integer", b"primesBelow", 100_000)?, "9592\n");

    Ok(())
}

#[test]
fn a_package_s_function_over_a_php_array_gives_php_s_answers() -> Result<(), Box<dyn std::error::Error>> {
    let package = b"<?php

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
    let sources: [(&str, &[u8]); 2] = [("Distribution.php", package), ("Driver.php", driver)];

    assert_eq!(interpreted(&sources, b"Driver", b"run", 3)?, "2340\n");

    Ok(())
}

#[test]
fn a_package_s_function_over_values_of_any_type_gives_php_s_answers() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Sums
{
    public static function run(int $turns): int
    {
        $values = [1, '2', 3.5, true, null];
        $total = 0;
        for ($turn = 0; $turn < $turns; $turn++) {
            foreach ($values as $value) {
                if ($value == '2' || $value === true) {
                    $total += 100;
                }
                $total += (int) ($value * 2);
            }
        }
        return $total;
    }
}
";

    assert_eq!(interpreted(&[("Sums.php", source)], b"Sums", b"run", 2)?, "430\n");

    Ok(())
}

#[test]
fn a_count_of_values_in_an_array_gives_php_s_answers() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Tally
{
    public static function run(int $turns): int
    {
        $total = 0;
        for ($turn = 0; $turn < $turns; $turn++) {
            $counts = [];
            $counts['b'] = null;
            $counts['c'] = 5;
            foreach (['a', 'b', 'a', 'c', '7', 'a'] as $word) {
                if (!isset($counts[$word])) {
                    $counts[$word] = 1;
                } else {
                    $counts[$word]++;
                }
            }
            $total += (int) $counts['a'] * 1000 + (int) $counts['b'] * 100 + (int) $counts['c'] * 10
                + (int) $counts['7'];
        }
        return $total;
    }
}
";

    assert_eq!(interpreted(&[("Tally.php", source)], b"Tally", b"run", 2)?, "6322\n");

    Ok(())
}

#[test]
fn text_given_to_eval_prints_php_s_output() -> Result<(), Box<dyn std::error::Error>> {
    let text = b"
$sum = 0;
for ($i = 1; $i <= 4; $i++) {
    $sum += $i;
    echo $i, ';';
}
$word = 'sum';
$word .= ' is ';
if ($sum > 5) {
    echo $word . $sum, PHP_EOL;
}
$word = 7;
echo $word * 3, ';';

function fibonacci($n)
{
    if ($n < 2) {
        return $n;
    }
    return fibonacci($n - 1) + fibonacci($n - 2);
}

function greet(string $name, $end = '!')
{
    echo 'hi ', $name, $end;
}

echo fibonacci(10), ';';
greet('you');
";
    let mut output = Vec::new();
    mago_native::eval::run(text, &mut output)?;

    assert_eq!(String::from_utf8(output)?, "1;2;3;4;sum is 10\n21;55;hi you!");

    Ok(())
}

#[test]
fn a_text_names_its_arguments_as_php_does() -> Result<(), Box<dyn std::error::Error>> {
    // What a function called by name prints goes to the console, so each gives back its text.
    let text = b"
function pair($a, $b = 'b', $c = 'c')
{
    return $a . $b . $c . ';';
}
function said($word)
{
    echo $word;

    return $word;
}
function numbers($a, $b = 2 * 3)
{
    yield $a;
    yield $b;
}
class Held
{
    public function __construct($left = 'l', $right = 'r')
    {
        echo $left, $right, ';';
    }

    public function both($one = 1, $two = 2)
    {
        return $one . $two . ';';
    }

    public static function last($first = 'f', $second = 's')
    {
        return $first . $second . ';';
    }
}

echo pair(a: 'A');
echo pair(c: 'C', a: 'A');
echo pair('A', c: 'C');
echo pair(b: said('2'), a: said('1'));
$held = new Held(right: 'R');
echo $held->both(two: 'T');
echo Held::last(second: 'S');
echo pair(...['a' => 'x'], c: 'z');
$value = function ($one = 'o', $two = 't') {
    return $one . $two . ';';
};
echo $value();
echo $value(two: 'W');
echo (new Held(...['L']))->both(...[9]);
echo call_user_func('pair', 'd');
echo call_user_func('pair', c: 'u', a: 'a');
foreach (call_user_func('numbers', 1) as $number) {
    echo $number;
}
echo ';';
echo implode(',', array_slice([4, 5, 6], 1, preserve_keys: true)), ';';
";
    let mut output = Vec::new();
    mago_native::eval::run(text, &mut output)?;

    assert_eq!(String::from_utf8(output)?, "Abc;AbC;AbC;2112c;lR;1T;fS;xbz;ot;oW;Lr;92;dbc;abu;16;5,6;");

    Ok(())
}

/// What PHP 8.5 prints: a text that is no number is no operand, only a `Throwable` is thrown into a generator, and a
/// `WeakReference` lets go of an object before the object drops what it holds.
#[cfg(feature = "llvm")]
#[test]
fn a_text_refuses_operands_and_throws_and_frees_weakly_as_php_does() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Made
{
    public static function run(string $view): int
    {
        return (int) require $view;
    }
}
";
    let folder = tempfile::tempdir()?;
    let view = folder.path().join("view.php");
    std::fs::write(
        &view,
        r#"<?php

foreach (['null', '2', '"a"'] as $value) {
    try {
        eval("return $value + 'foo';");
    } catch (TypeError $error) {
        echo $error->getMessage(), ';';
    }
}
try {
    eval("return 'foo' ** 2;");
} catch (TypeError $error) {
    echo $error->getMessage(), ';';
}
function waits() { yield; }
try {
    waits()->throw(new stdClass);
} catch (Error $error) {
    echo $error->getMessage(), ';';
}
class Held {
    public array $first = [];
    public array $handlers = [];
    public function __construct() {
        $this->first[] = 1;
        $this->handlers[] = new class($this) {
            private WeakReference $owner;
            public function __construct(Held $owner) {
                $this->owner = WeakReference::create($owner);
            }
            public function __destruct() {
                var_dump($this->owner->get());
            }
        };
    }
}
new Held();
echo 'done';
return 0;
"#,
    )?;
    let path = view.as_os_str().as_encoded_bytes().to_vec();
    let call = Expression::Call(FunctionId(1), vec![Expression::Text(path)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Made.php", source)], b"Made", b"run", 1)?;
    functions.insert(0, printing(call));

    let said = "Unsupported operand types: null + string;Unsupported operand types: int + string;Unsupported operand \
                types: string + string;Unsupported operand types: string ** int;Generator::throw(): Argument #1 ($exception) must be of type Throwable, stdClass given;NULL\ndone0\n";
    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, said);

    Ok(())
}

/// A text's read of a variable that is not set warns as PHP does, and `??`, `isset`, `empty` and `@` read it quietly.
#[cfg(feature = "llvm")]
#[test]
fn a_text_warns_of_a_variable_that_is_not_set() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Made
{
    public static function run(string $view): int
    {
        return (int) require $view;
    }
}
";
    let folder = tempfile::tempdir()?;
    let view = folder.path().join("view.php");
    std::fs::write(
        &view,
        "<?php

echo 'a', @$d, 'b;';
set_error_handler(function (int $level, string $message, string $file, int $line) {
    echo $message, '@', $line, ';';
    return true;
});
echo $top;
function inside() {
    echo $within;
}
inside();
echo $a ?? 1, isset($b) ? 'y' : 'n', empty($c) ? 'y' : 'n';
$e ??= 2;
echo $e, isset($f['x']) ? 'y' : 'n', $g['x'] ?? 3, ';';
echo $h + 1, ';';
return 0;
",
    )?;
    let path = view.as_os_str().as_encoded_bytes().to_vec();
    let call = Expression::Call(FunctionId(1), vec![Expression::Text(path)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Made.php", source)], b"Made", b"run", 1)?;
    functions.insert(0, printing(call));

    let said = "ab;Undefined variable $top@8;Undefined variable $within@10;1ny2n3;Undefined variable $h@16;1;0\n";
    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, said);

    Ok(())
}

/// A `yield` of a function declared with `&` gives a reference, which a loop by reference writes through.
#[cfg(feature = "llvm")]
#[test]
fn a_text_yields_by_reference_as_php_does() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Made
{
    public static function run(string $view): int
    {
        return (int) require $view;
    }
}
";
    let folder = tempfile::tempdir()?;
    // macOS reaches its temporary folder through a link, and a notice names the file itself.
    let view = folder.path().canonicalize()?.join("view.php");
    std::fs::write(
        &view,
        "<?php

function &each_of(array &$list) {
    foreach ($list as $key => &$value) {
        yield $key => $value;
    }
}

function &first(array &$list) {
    yield $list[0];
}

function &same(&$var) {
    return $var;
}

function &through(&$var) {
    yield same($var);
}

function &made() {
    yield $v = 1;
}

class Box implements IteratorAggregate
{
    private $held = [1, 2];

    public function &getIterator(): Traversable {
        foreach ($this->held as &$value) {
            yield $value;
        }
    }

    public function shown() {
        return implode(',', $this->held);
    }
}

$list = [1, 2, 3];
foreach (each_of($list) as $key => &$value) {
    $value *= 10;
}
unset($value);
echo implode(',', $list), \"\\n\";

$walk = first($list);
foreach ($walk as &$one) {
    $one += 1;
}
unset($one);
echo $list[0], ' ', first($list)->current(), \"\\n\";

$word = 'foo';
foreach (through($word) as &$one) {
    $one = 'bar';
}
unset($one);
$kept = &same($word);
$kept .= '!';
echo $word, \"\\n\";

$box = new Box();
foreach ($box as &$value) {
    $value *= -1;
}
unset($value);
echo $box->shown(), \"\\n\";

foreach (each_of($list) as $value) {
    echo $value, ';';
}
echo \"\\n\";

foreach (made() as $value) {
    echo $value, \"\\n\";
}

function plain() {
    yield 1;
}

try {
    foreach (plain() as &$value) {
    }
} catch (Exception $caught) {
    echo $caught->getMessage(), \"\\n\";
}
$held = [1, 2];
foreach ($held as &$one) {
}
var_dump($held);
unset($one);
var_dump($held);
return 0;
",
    )?;
    let path = view.as_os_str().as_encoded_bytes().to_vec();
    let call = Expression::Call(FunctionId(1), vec![Expression::Text(path)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Made.php", source)], b"Made", b"run", 1)?;
    functions.insert(0, printing(call));

    let said = format!(
        "10,20,30\n11 11\nbar!\n-1,-2\n11;20;30;\n\nNotice: Only variable references should be yielded by \
         reference in {} on line 22\n1\nYou can only iterate a generator by-reference if it declared that it yields \
         by-reference\narray(2) {{\n  [0]=>\n  int(1)\n  [1]=>\n  &int(2)\n}}\narray(2) {{\n  [0]=>\n  \
         int(1)\n  [1]=>\n  int(2)\n}}\n0\n",
        view.display()
    );
    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, said);

    Ok(())
}

#[test]
fn an_eval_writes_arrays_and_returns_a_value() -> Result<(), Box<dyn std::error::Error>> {
    let text = b"
$list[] = 'a';
$list[] = 'b';
$list['c'] = 3;
if (count($list) > 2) {
    $last = $list['c'];
}
foreach ($list as $key => $value) {
    echo $key, '=', $value, ';';
}
return $last * 2;
";
    let mut output = Vec::new();
    let returned = mago_native::eval::run(text, &mut output)?;

    assert_eq!(String::from_utf8(output)?, "0=a;1=b;c=3;");
    assert!(matches!(returned, sharp_runtime::mixed::Mixed::Int(6)));

    Ok(())
}

/// PHP 8.5 reads a list of any length, as a package's data file holds one.
#[test]
fn an_array_literal_holds_more_entries_than_a_function_has_registers() -> Result<(), Box<dyn std::error::Error>> {
    let source = format!(
        "<?php
class Posting
{{
    public static function run(int $turns): int
    {{
        $held = [{}];

        return count($held);
    }}
}}
",
        "1,".repeat(70000)
    );

    assert_eq!(interpreted(&[("Posting.php", source.as_bytes())], b"Posting", b"run", 1)?, "70000\n");

    Ok(())
}

/// What PHP 8.5 gives for the same code: a write to a literal array leaves the literal as it was written.
#[test]
fn an_array_literal_is_as_written_each_time_it_runs() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php
class Posting
{
    public static function run(int $turns): int
    {
        $told = 0;
        for ($turn = 0; $turn < $turns; $turn++) {
            $held = ['7' => 'b', 'a' => [1, 2]];
            $held[] = 'c';
            $told = $told * 10 + count($held);
        }

        return $told;
    }
}
";

    assert_eq!(interpreted(&[("Posting.php", source)], b"Posting", b"run", 2)?, "33\n");

    Ok(())
}

#[test]
fn an_eval_calls_by_a_computed_name_and_a_child_s_method() -> Result<(), Box<dyn std::error::Error>> {
    let text = b"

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
echo Printing::run(10), PHP_EOL;
";
    let mut output = Vec::new();
    mago_native::eval::run(text, &mut output)?;

    assert_eq!(String::from_utf8(output)?, "number 9 number 9 loudly 9mm9fullmm Number\n");

    Ok(())
}

/// What PHP 8.5 prints for the same calls of ext/intl's calendars, time zones and date formatters.
#[cfg(feature = "llvm")]
#[test]
fn a_compiled_package_reads_dates_through_icu() -> Result<(), Box<dyn std::error::Error>> {
    let source = br#"<?php

class Dates
{
    private static function zone(string $name): IntlTimeZone
    {
        return IntlTimeZone::createTimeZone($name);
    }

    private static function calendar(IntlTimeZone $zone): IntlCalendar
    {
        return new IntlGregorianCalendar($zone, 'en_US_POSIX');
    }

    private static function formatter(string $pattern, string $zone): IntlDateFormatter
    {
        return new IntlDateFormatter('en_US_POSIX', IntlDateFormatter::FULL,
            IntlDateFormatter::FULL, self::zone($zone), IntlDateFormatter::GREGORIAN, $pattern);
    }

    public static function run(int $turns): int
    {
        $paris = self::zone('Europe/Paris');
        echo $paris->getID(), ' ', self::zone('GMT+0530')->getID(), ' ',
            self::zone('Nowhere/City')->getID(), ' ', $paris->getRawOffset(), PHP_EOL;
        $paris->getOffset(1_700_000_000_000.0, false, $raw, $saving);
        echo $raw, ' ', $saving, PHP_EOL;
        $paris->getOffset(1_719_792_000_000, true, $_, $summer);
        echo $summer, ' ', (int) $paris->useDaylightTime(), PHP_EOL;
        $calendar = self::calendar($paris);
        $calendar->clear();
        $calendar->setDateTime(2024, 2, 31, 2, 30, 0);
        $calendar->set(IntlCalendar::FIELD_EXTENDED_YEAR, 2024);
        echo (int) ($calendar->getTime() / 1000), ' ', $calendar->get(IntlCalendar::FIELD_HOUR_OF_DAY), PHP_EOL;
        $calendar->setSkippedWallTimeOption(IntlCalendar::WALLTIME_NEXT_VALID);
        $calendar->clear();
        $calendar->setDateTime(2024, 2, 31, 2, 30, 0);
        echo (int) ($calendar->getTime() / 1000), ' ', (int) ($calendar instanceof IntlCalendar), PHP_EOL;
        $calendar->setTime(-86_400_000 * 700_000);
        echo $calendar->get(IntlCalendar::FIELD_EXTENDED_YEAR), ' ',
            $calendar->get(IntlCalendar::FIELD_JULIAN_DAY), PHP_EOL;
        $formatter = self::formatter("uuuu-MM-dd'T'HH:mm:ssxxx", 'GMT+05:00');
        echo $formatter->format(1_700_000_000), ' ', $formatter->format($calendar), PHP_EOL;
        $reader = self::formatter('uuuu-MM-dd HH:mm:ss.SSS', 'UTC');
        $read = $reader->getCalendarObject();
        $read->clear();
        $reader->setCalendar($read);
        echo (int) (false === $reader->parseToCalendar('not a date')), ' ';
        $reader->parseToCalendar('2023-11-14 22:13:20.500');
        echo (int) $reader->getCalendarObject()->getTime(), PHP_EOL;
        $at = new DateTimeImmutable('2024-07-01 00:00:00 UTC');
        echo (new DateTimeZone('Europe/Paris'))->getOffset($at), ' ', INTL_ICU_VERSION[0], ' ',
            IntlTimeZone::getIanaID('US/Eastern'), ' ', locale_get_default(), PHP_EOL;

        return $turns;
    }
}
"#;
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Dates.php", source)], b"Dates", b"run", 1)?;
    functions.insert(0, printing(call));
    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };

    assert_eq!(
        compiled(&program)?,
        "Europe/Paris GMT+05:30 Etc/Unknown 3600000\n3600000 0\n3600000 1\n1711848600 3\n1711846800 1\n53 1740588\n2023-11-15T03:13:20+05:00 0053-06-21T05:00:00+05:00\n1 1700000000500\n7200 7 America/New_York en_US_POSIX\n0\n"
    );

    Ok(())
}

/// What PHP 8.5 prints for the same reads of a constant of a class a value names.
#[cfg(feature = "llvm")]
#[test]
fn a_compiled_package_reads_the_constant_of_a_class_a_value_names() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

interface Coded
{
    public const CODE = 'interface';
}

class Prefixes_33
{
    public const DATA = [33 => 'France', 331 => 'Paris'];
    protected const KEPT = 'kept';

    public static function read(string $class): string
    {
        return $class::KEPT;
    }
}

final class Prefixes_331 extends Prefixes_33
{
}

final class Named implements Coded
{
}

enum Side
{
    case Left;
}

final class Constants
{
    public static function run(int $turns): int
    {
        foreach (['33', '331'] as $prefix) {
            $class = 'Prefixes_' . $prefix;
            echo (int) class_exists($class), ' ', $class::DATA[33], ' ', Prefixes_33::read($class), PHP_EOL;
        }
        $named = new Named();
        $side = 'Side';
        echo $named::CODE, ' ', $side::Left->name, PHP_EOL;
        foreach (['Prefixes_1', 'Named', 'Prefixes_33', 7] as $class) {
            try {
                echo $class::KEPT, PHP_EOL;
            } catch (Error $error) {
                echo $error->getMessage(), PHP_EOL;
            }
        }

        return $turns;
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Constants.php", source)], b"Constants", b"run", 1)?;
    functions.insert(0, printing(call));
    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };

    assert_eq!(
        compiled(&program)?,
        "1 France kept\n1 France kept\ninterface Left\nClass \"Prefixes_1\" not found\nUndefined constant Named::KEPT\nCannot access protected constant Prefixes_33::KEPT\nClass name must be a valid object or a string\n0\n"
    );

    Ok(())
}

/// What PHP 8.5 prints for the same reads of XML through ext/dom.
#[cfg(feature = "llvm")]
#[test]
fn a_compiled_package_reads_xml_through_dom() -> Result<(), Box<dyn std::error::Error>> {
    let source = br#"<?php

class Xml
{
    private static function parse(string $xml): DOMElement
    {
        $document = new DOMDocument();
        $document->loadXML($xml);

        return $document->documentElement;
    }

    private static function walk(DOMElement $element): void
    {
        $formats = $element->getElementsByTagName('format');
        echo $formats->length, ' ', count($formats), ' ', $formats->item(0)->firstChild->nodeValue, PHP_EOL;
        echo (int) (null === $formats->item(2)), ' ', (int) ($formats->item(0) instanceof DOMElement), PHP_EOL;
        foreach ($formats as $at => $format) {
            echo $at, ' [', $format->getAttribute('pattern'), '] ', (int) $format->hasAttribute('pattern'), ' ',
                $format->nodeValue, PHP_EOL;
        }
        $copy = $element->cloneNode(true);
        $copy->removeChild($copy->getElementsByTagName('format')->item(0));
        echo $copy->getElementsByTagName('format')->length, ' ', $formats->length, PHP_EOL;
    }

    public static function run(int $turns): int
    {
        $root = self::parse(<<<'XML'
            <?xml version="1.0" encoding="UTF-8"?>
            <!DOCTYPE territory [<!ELEMENT territory ANY>]>
            <territory id="33"><!-- national --><format pattern="(\d)
                x">$1 &amp; &lt;2&#62;</format><format>$2</format></territory>
            XML);
        echo $root->getAttribute('id'), ' [', $root->getAttribute('none'), ']', PHP_EOL;
        self::walk($root);
        $document = new DOMDocument();
        echo (int) (null === $document->documentElement), PHP_EOL;
        echo (int) @$document->loadXML('<a><b></a>'), PHP_EOL;
        echo (int) @$document->load('/nowhere.xml'), PHP_EOL;
        try {
            $document->loadXML('');
        } catch (ValueError $error) {
            echo $error->getMessage(), PHP_EOL;
        }
        file_put_contents('/tmp/sharp-dom.xml', '<a><format>one</format></a>');
        $document->load('/tmp/sharp-dom.xml');
        $document->normalizeDocument();
        foreach ($document->getElementsByTagName('format') as $format) {
            echo $format->nodeValue, PHP_EOL;
        }
        unlink('/tmp/sharp-dom.xml');

        return $turns;
    }
}
"#;
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Xml.php", source)], b"Xml", b"run", 1)?;
    functions.insert(0, printing(call));
    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };

    assert_eq!(
        compiled(&program)?,
        "33 []\n2 2 $1 & <2>\n1 1\n0 [(\\d)     x] 1 $1 & <2>\n1 [] 0 $2\n1 2\n1\n0\n0\nDOMDocument::loadXML(): Argument #1 ($source) must not be empty\none\n0\n"
    );

    Ok(())
}

/// A polyfill declares each function PHP lacks, and PHP runs its own where it has one.
#[cfg(feature = "llvm")]
#[test]
fn a_compiled_package_runs_php_s_own_function_over_a_polyfill() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

if (!function_exists('mb_substr')) {
    function mb_substr($string, $start, $length = null)
    {
        return 'polyfill';
    }
}

if (!function_exists('no_such_function')) {
    function no_such_function()
    {
        return 'declared';
    }
}

final class Polyfilled
{
    public static function run(int $turns): int
    {
        echo mb_substr('abc', 1), ' ', no_such_function(), PHP_EOL;

        return $turns;
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Polyfilled.php", source)], b"Polyfilled", b"run", 1)?;
    functions.insert(0, printing(call));
    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };

    assert_eq!(compiled(&program)?, "bc declared\n0\n");

    Ok(())
}

/// What PHP 8.5 prints as it reads a serialized enum case.
#[cfg(feature = "llvm")]
#[test]
fn a_compiled_package_unserializes_an_enum_case() -> Result<(), Box<dyn std::error::Error>> {
    let source = br#"<?php

enum Source: int
{
    case Unspecified = 0;
    case Dialed = 5;

    public const Home = self::Dialed;
}

final class PhoneNumber
{
    public ?Source $source = Source::Unspecified;

    public function __serialize(): array
    {
        return [$this->source];
    }

    public function __unserialize(array $data): void
    {
        [$this->source] = $data;
    }
}

final class Reads
{
    public static function run(int $turns): int
    {
        $number = new PhoneNumber();
        $number->source = Source::Dialed;
        $read = unserialize(serialize($number));
        echo (int) ($read->source === Source::Dialed), ' ', $read->source->value, ' ',
            (int) (unserialize('E:18:"source:Unspecified";') === Source::Unspecified), PHP_EOL;
        echo serialize([Source::Dialed, Source::Dialed]), PHP_EOL;
        echo (int) @unserialize('E:11:"Source:Nope";'), (int) @unserialize('E:11:"Source:Home";'),
            (int) @unserialize('E:6:"Nope:A";'), (int) @unserialize('E:13:"PhoneNumber:A";'), PHP_EOL;

        return $turns;
    }
}
"#;
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Reads.php", source)], b"Reads", b"run", 1)?;
    functions.insert(0, printing(call));
    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };

    assert_eq!(compiled(&program)?, "1 5 1\na:2:{i:0;E:13:\"Source:Dialed\";i:1;r:2;}\n0000\n0\n");

    Ok(())
}

#[cfg(feature = "llvm")]
#[test]
fn a_compiled_package_unserializes_an_object_held_twice() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

final class Node
{
    public ?Node $peer = null;
    public int $value = 0;
}

final class Reads
{
    public static function run(int $turns): int
    {
        $node = new Node();
        $twice = unserialize(serialize([$node, $node]));
        $twice[0]->value = 7;
        echo (int) ($twice[0] === $twice[1]), $twice[1]->value, PHP_EOL;
        $node->peer = $node;
        $read = unserialize(serialize($node));
        $read->value = 3;
        echo (int) ($read->peer === $read), $read->peer->value, PHP_EOL;

        return $turns;
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Reads.php", source)], b"Reads", b"run", 1)?;
    functions.insert(0, printing(call));
    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };

    assert_eq!(compiled(&program)?, "17\n13\n0\n");

    Ok(())
}

/// What PHP 8.5 prints for the same code: an `int` past its range is a `float`.
#[cfg(feature = "llvm")]
#[test]
fn a_compiled_package_s_int_past_its_range_is_a_float() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

final class Reads
{
    private static function add(int $one, int $two)
    {
        return $one + $two;
    }

    private static function typed(int $one, int $two): int
    {
        return $one * $two;
    }

    public static function run(int $turns): int
    {
        $most = 9223372036854775807;
        $least = -9223372036854775807 - 1;
        echo self::add($most, 1), ' ', $most * 2, ' ', $least - 1, ' ', -$least, PHP_EOL;
        $sum = $most;
        $sum += 1;
        $count = $most;
        $count++;
        $down = $least;
        --$down;
        echo $sum, ' ', $count, ' ', $down, PHP_EOL;
        for ($at = 0, $hash = 0; $at < 3; $at++) {
            $hash = $hash * 1000000000 + 999999999;
        }
        echo $at, ' ', $hash, PHP_EOL;
        try {
            self::typed($most, 2);
        } catch (TypeError $error) {
            echo 'TypeError', PHP_EOL;
        }

        return $turns;
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Reads.php", source)], b"Reads", b"run", 1)?;
    functions.insert(0, printing(call));
    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };

    let past = "9.2233720368548E+18 1.844674407371E+19 -9.2233720368548E+18 9.2233720368548E+18\n\
                9.2233720368548E+18 9.2233720368548E+18 -9.2233720368548E+18\n3 1.0E+27\nTypeError\n0\n";
    assert_eq!(compiled(&program)?, past);

    Ok(())
}

#[cfg(feature = "llvm")]
#[test]
fn a_compiled_package_walks_a_generator() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

final class Reads
{
    public static function pairs(): iterable
    {
        yield 'a' => 1;
        yield 'b' => 2;
    }

    public static function breaks(): iterable
    {
        yield 1;
        throw new RuntimeException('broke');
    }

    public static function run(int $turns): int
    {
        foreach (self::pairs() as $key => $value) {
            echo $key, $value;
        }
        $pairs = self::pairs();
        foreach ($pairs as $value) {
            echo $value;
        }
        try {
            foreach ($pairs as $value) {
                echo $value;
            }
        } catch (Exception $e) {
            echo ' ', $e->getMessage();
        }
        try {
            foreach (self::breaks() as $value) {
                echo ' ', $value;
            }
        } catch (RuntimeException $e) {
            echo ' ', $e->getMessage(), PHP_EOL;
        }

        return $turns;
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Reads.php", source)], b"Reads", b"run", 1)?;
    functions.insert(0, printing(call));
    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };

    assert_eq!(compiled(&program)?, "a1b212 Cannot traverse an already closed generator 1 broke\n0\n");

    Ok(())
}

/// A `main` that writes the number the call gives.
#[cfg(feature = "llvm")]
fn printing(call: Expression) -> Function {
    Function {
        name: b"App\\Commands::main".to_vec(),
        parameters: 0,
        locals: Vec::new(),
        returns: Some(Type::Int),
        asynchronous: false,
        yields: None,
        body: vec![Statement::WriteLine(vec![Part::Int(call)]), Statement::Return(Some(Expression::Int(0)))],
    }
}

/// Builds the program with the interpreter's library, runs it, and gives what it printed.
#[cfg(feature = "llvm")]
fn compiled(program: &Program) -> Result<String, Box<dyn std::error::Error>> {
    use std::path::PathBuf;
    use std::process::Command;

    use mago_native::link::Library;
    use mago_native::link::System;

    let libraries = PathBuf::from(std::env::var("SHARP_SYSTEM_LIBRARIES")?);
    let system = if cfg!(target_os = "macos") { System::MacOs { sdk: libraries } } else { System::Musl { libraries } };
    let folder = tempfile::tempdir()?;
    let object = folder.path().join("program.o");
    let executable = folder.path().join("program");

    let archive = PathBuf::from(std::env::var("SHARP_EVAL_ARCHIVE")?);
    let ending = mago_native::llvm::write_object(program, &archive, &object)?;
    // A library stands beside the archive where its script in sharp/bin put it, which only a musl program links.
    let libraries: Vec<Library> = Library::ALL.into_iter().filter(|one| one.folder(&archive).is_dir()).collect();
    mago_native::link::link(&object, &archive, ending, &libraries, &system, &executable)?;

    let output = mago_database::process::output(&mut Command::new(&executable))?;
    if !output.status.success() {
        let [printed, told] = [&output.stdout, &output.stderr].map(|bytes| String::from_utf8_lossy(bytes));
        return Err(format!("{}: {printed}{told}", output.status).into());
    }

    Ok(String::from_utf8(output.stdout)?)
}

/// Built with LLVM too, a compiled program calls the interpreter, which `SHARP_EVAL_ARCHIVE` names the static library of.
#[cfg(feature = "llvm")]
#[test]
fn compiled_php_runs_the_text_it_evals() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Made
{
    public static function run(string $view): int
    {
        $code = 'echo 7 * 6, PHP_EOL; return 7;';
        self::twice(1);
        $rows = (int) require $view;
        require_once $view;
        return (int) eval($code) + $rows;
    }

    public static function twice(int $n): int
    {
        return $n * 2;
    }
}
";
    let folder = tempfile::tempdir()?;
    // Written after the build would be: the program reads it when it runs.
    let view = folder.path().join("view.php");
    std::fs::write(
        &view,
        "<ul>\n<?php for ($i = 0; $i < 2; $i++): ?>\n<li><?= $i ?></li>\n<?php endfor; ?>\n</ul>\n<?php return Made::twice(1);",
    )?;
    let path = view.as_os_str().as_encoded_bytes().to_vec();
    let call = Expression::Call(FunctionId(1), vec![Expression::Text(path)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Made.php", source)], b"Made", b"run", 1)?;
    functions.insert(0, printing(call));

    let view = "<ul>\n<li>0</li>\n<li>1</li>\n</ul>\n";
    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, format!("{view}42\n9\n"));

    Ok(())
}

#[cfg(feature = "llvm")]
#[test]
fn a_package_s_dates_from_a_timestamp_are_php_s() -> Result<(), Box<dyn std::error::Error>> {
    let source = br#"<?php

class Dates
{
    public static function run(int $n): int
    {
        foreach ([86401, 1.5, -1.25, 1.9999999] as $stamp) {
            echo DateTimeImmutable::createFromTimestamp($stamp)->format("Y-m-d H:i:s.u P e U"), PHP_EOL;
        }
        $at = DateTime::createFromTimestamp($n);
        echo $at->setMicrosecond(7)->format("s.u"), " ", $at->format("s.u"), PHP_EOL;
        $immutable = new DateTimeImmutable("@5");
        echo $immutable->setMicrosecond(8)->format("s.u"), " ", $immutable->format("s.u"), PHP_EOL;
        return 0;
    }
}
"#;

    let call = Expression::Call(FunctionId(1), vec![Expression::Int(3)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Dates.php", source)], b"Dates", b"run", 1)?;
    functions.insert(0, printing(call));
    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };

    assert_eq!(
        compiled(&program)?,
        concat!(
            "1970-01-02 00:00:01.000000 +00:00 +00:00 86401\n",
            "1970-01-01 00:00:01.500000 +00:00 +00:00 1\n",
            "1969-12-31 23:59:58.750000 +00:00 +00:00 -2\n",
            "1970-01-01 00:00:02.000000 +00:00 +00:00 2\n",
            "03.000007 03.000007\n",
            "05.000008 05.000000\n",
            "0\n",
        ),
    );

    Ok(())
}

#[cfg(feature = "llvm")]
#[test]
fn a_package_s_file_objects_give_php_s_answers() -> Result<(), Box<dyn std::error::Error>> {
    let source = br#"<?php

class Files
{
    public static function run(int $n): int
    {
        $file = new SplTempFileObject();
        var_dump($file->fwrite("one\r\ntwo\n\nfour,\"fi\nve\",6\nlast"), $file->fwrite("abc", $n), $file->fwrite(""));
        echo $file->getFilename(), "|", $file->getPath(), "|", $file->getPathname(), "\n";
        $file->rewind();
        var_dump($file->fgets(), $file->key(), $file->current(), $file->key());
        $file->setFlags(SplFileObject::DROP_NEW_LINE | SplFileObject::SKIP_EMPTY | SplFileObject::READ_AHEAD);
        foreach ($file as $at => $line) {
            echo $at, "=", $line, ";";
        }
        echo "\n", $file->getFlags(), " ", (int) $file->eof(), (int) $file->valid(), "\n";
        $file->setFlags(0);
        $file->seek(1);
        echo $file->key(), ":", $file->current(), $file, $file->ftell(), "\n";
        $file->rewind();
        $file->setMaxLineLen(2);
        var_dump($file->fgets(), $file->getMaxLineLen(), $file->fgetc(), $file->fread(4), $file->fseek(0), $file->fgetc());
        $file->setMaxLineLen(0);
        $file->fseek(0);
        $file->setCsvControl(",", '"', "");
        while (!$file->eof()) {
            echo json_encode($file->fgetcsv()), ";";
        }
        echo "\n", json_encode($file->getCsvControl()), "\n";
        $file->ftruncate(0);
        $file->fseek(0);
        var_dump($file->fputcsv(["a b", "c"], ";"), $file->fflush(), $file->fstat()["size"]);
        $file->rewind();
        var_dump($file->fscanf("%s %s"), $file->hasChildren(), $file->getChildren());
        try {
            $file->fgets();
            $file->fgets();
        } catch (RuntimeException $error) {
            echo $error->getMessage(), "\n";
        }
        try {
            $file->fread(0);
        } catch (ValueError $error) {
            echo $error->getMessage(), "\n";
        }
        try {
            new SplFileObject("/nowhere/file");
        } catch (RuntimeException $error) {
            echo $error->getMessage(), "\n";
        }
        try {
            new SplFileObject("/tmp");
        } catch (LogicException $error) {
            echo $error->getMessage(), "\n";
        }
        $null = new SplFileInfo("/dev/null");
        $opened = $null->openFile("w");
        var_dump(get_class($opened), $opened->getFilename(), $opened->getPath(), $opened instanceof SplFileInfo);
        $out = new SplFileObject("php://output", "w");
        ob_start();
        $out->fwrite("buffered");
        $held = ob_get_clean();
        $out->fwrite("printed $held\n");
        echo $out->getFilename(), " ", $out->getPath(), "\n";
        return 0;
    }
}
"#;

    let call = Expression::Call(FunctionId(1), vec![Expression::Int(2)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Files.php", source)], b"Files", b"run", 1)?;
    functions.insert(0, printing(call));
    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };

    assert_eq!(
        compiled(&program)?,
        concat!(
            "int(29)\n",
            "int(2)\n",
            "int(0)\n",
            "php://temp||php://temp\n",
            "string(5) \"one\r\n",
            "\"\n",
            "int(1)\n",
            "string(5) \"one\r\n",
            "\"\n",
            "int(1)\n",
            "0=one;1=two;2=four,\"fi;3=ve\",6;4=lastab;\n",
            "7 10\n",
            "1:two\n",
            "two\n",
            "9\n",
            "string(2) \"on\"\n",
            "int(2)\n",
            "string(1) \"e\"\n",
            "string(4) \"\r\n",
            "tw\"\n",
            "int(0)\n",
            "string(1) \"o\"\n",
            "[\"one\"];[\"two\"];[null];[\"four\",\"fi\\nve\",\"6\"];[\"lastab\"];\n",
            "[\",\",\"\\\"\",\"\"]\n",
            "int(8)\n",
            "bool(true)\n",
            "int(8)\n",
            "array(2) {\n",
            "  [0]=>\n",
            "  string(2) \"\"a\"\n",
            "  [1]=>\n",
            "  string(4) \"b\";c\"\n",
            "}\n",
            "bool(false)\n",
            "NULL\n",
            "Cannot read from file php://temp\n",
            "SplFileObject::fread(): Argument #1 ($length) must be greater than 0\n",
            "SplFileObject::__construct(/nowhere/file): Failed to open stream: No such file o",
            "r directory\n",
            "Cannot use SplFileObject with directories\n",
            "string(13) \"SplFileObject\"\n",
            "string(4) \"null\"\n",
            "string(4) \"/dev\"\n",
            "bool(true)\n",
            "printed buffered\n",
            "output php:/\n",
            "0\n",
        ),
    );

    Ok(())
}

#[cfg(feature = "llvm")]
#[test]
fn a_package_s_direct_calls_give_php_s_answers() -> Result<(), Box<dyn std::error::Error>> {
    let source = br#"<?php

class Direct
{
    public static function run(int $n): int
    {
        echo lcfirst("Ab"), " ", stripcslashes('a\tb'), " ", inet_ntop("\x7f\0\0\1"), PHP_EOL;
        var_dump(ip2long("192.168.10.1"), ip2long("Ab"), inet_ntop("abc"));
        self::classes("Ab", $n + 48);
        return 0;
    }

    private static function classes(string $word, int $code): void
    {
        var_dump(ctype_alpha($word), ctype_upper($word), ctype_alnum(""), ctype_alpha($code), ctype_digit($code));
    }
}
"#;

    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Direct.php", source)], b"Direct", b"run", 1)?;
    functions.insert(0, printing(call));
    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };

    assert_eq!(
        compiled(&program)?,
        "ab a\tb 127.0.0.1\nint(3232238081)\nbool(false)\nbool(false)\nbool(true)\nbool(false)\nbool(false)\nbool(false)\nbool(true)\n0\n"
    );

    Ok(())
}

/// A program that links ICU answers its functions.
#[cfg(all(feature = "llvm", target_os = "linux"))]
#[test]
fn a_program_that_links_icu_normalizes_text() -> Result<(), Box<dyn std::error::Error>> {
    let source = br#"<?php

class Forms
{
    public static function run(int $n): int
    {
        eval('echo bin2hex(normalizer_normalize("e\u{301}")), " ", (int) normalizer_is_normalized("e\u{301}"), PHP_EOL;');
        return 0;
    }
}
"#;
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Forms.php", source)], b"Forms", b"run", 1)?;
    functions.insert(0, printing(call));
    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };

    assert_eq!(compiled(&program)?, "c3a9 0\n0\n");

    Ok(())
}

/// A compiled program that links libcurl fetches from a server, with a callback the transfer calls.
#[cfg(all(feature = "llvm", target_os = "linux"))]
#[test]
fn a_program_that_links_curl_fetches_from_a_server() -> Result<(), Box<dyn std::error::Error>> {
    use std::io::Read;
    use std::io::Write;

    let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
    let port = listener.local_addr()?.port();
    let server = std::thread::spawn(move || -> std::io::Result<()> {
        let (mut stream, _) = listener.accept()?;
        let mut request = Vec::new();
        let mut chunk = [0; 1024];
        while !request.ends_with(b"\r\n\r\n") {
            let read = stream.read(&mut chunk)?;
            if read == 0 {
                break;
            }
            request.extend_from_slice(&chunk[..read]);
        }
        stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\nConnection: close\r\n\r\nhello")
    });
    let source = format!(
        "<?php

class Fetch
{{
    public static function run(int $n): int
    {{
        $lines = 0;
        $handle = curl_init('http://127.0.0.1:{port}/');
        curl_setopt($handle, CURLOPT_RETURNTRANSFER, true);
        curl_setopt($handle, CURLOPT_HEADERFUNCTION, function ($ch, $line) use (&$lines) {{
            $lines++;

            return strlen($line);
        }});
        $body = curl_exec($handle);
        echo $body, ' ', curl_getinfo($handle, CURLINFO_HTTP_CODE), ' ', $lines, PHP_EOL;

        return 0;
    }}
}}
"
    );
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Fetch.php", source.as_bytes())], b"Fetch", b"run", 1)?;
    functions.insert(0, printing(call));
    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };

    assert_eq!(compiled(&program)?, "hello 200 4\n0\n");
    server.join().map_err(|_| "the server stopped")??;

    Ok(())
}

#[test]
fn an_eval_declares_an_enum_and_a_trait_and_prints() -> Result<(), Box<dyn std::error::Error>> {
    let text = b"
trait Greets { public function greet(): string { return 'hi'; } }
enum Suit: string { case Hearts = 'h'; }
print 'hi';
";
    let mut output = Vec::new();
    mago_native::eval::run(text, &mut output)?;

    assert_eq!(String::from_utf8(output)?, "hi");

    Ok(())
}

/// A compiled program evaluates a text that declares backed enums, and finds their cases by value.
#[cfg(feature = "llvm")]
#[test]
fn an_eval_finds_a_backed_enum_s_case_by_value() -> Result<(), Box<dyn std::error::Error>> {
    let source = br#"<?php

class Made
{
    public function run(): string
    {
        return eval('enum Level: int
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
    case Red = \'r\';
    case Blue = \'b\';
}

class Levels
{
    private static function missing(mixed $value): string
    {
        try {
            Level::from($value);

            return \'found\';
        } catch (\\ValueError $error) {
            return $error->getMessage();
        }
    }

    private static function colored(string $value): string
    {
        try {
            return Color::from($value)->name;
        } catch (\\ValueError $error) {
            return $error->getMessage();
        }
    }

    public static function run(int $turns): string
    {
        $out = \'\';
        for ($i = 0; $i < $turns; $i++) {
            $none = Level::tryFrom($i + 5) === null ? \'none\' : \'some\';
            $info = Level::tryFrom(200) === Level::Info ? \'info\' : \'other\';
            $out = Level::from(100)->name . Level::at(200)->name . " $none $info " . self::missing(\'200\') . \' \'
                . self::missing(7) . \' \' . self::colored(\'b\') . \' \' . self::colored(\'x\');
        }

        return $out;
    }
}
return Levels::run(10);');
    }

    public static function start(int $n): int
    {
        return (new Made())->run() === 'DebugInfo none info found 7 is not a valid backing value for enum Level Blue "x" is not a valid backing value for enum Color' ? 1 : 0;
    }
}
"#;
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Made.php", source)], b"Made", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "1\n");

    Ok(())
}

#[test]
fn an_eval_private_properties_of_one_name_hold_their_own_values() -> Result<(), Box<dyn std::error::Error>> {
    let text = b"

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

echo Names::run(10), PHP_EOL;
";
    let mut output = Vec::new();
    mago_native::eval::run(text, &mut output)?;

    assert_eq!(String::from_utf8(output)?, "first1#7 second2#9 grand shown hidden1#9 shown\n");

    Ok(())
}

#[test]
fn an_eval_calls_before_every_property_is_set_read_them_as_php_does() -> Result<(), Box<dyn std::error::Error>> {
    let text = br"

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
            $out = (new Version('2'))->shown();
        }

        return $out;
    }
}

echo Versions::run(10), PHP_EOL;
";
    let mut output = Vec::new();
    mago_native::eval::run(text, &mut output)?;

    assert_eq!(String::from_utf8(output)?, "2.1 3 2.1,3\n");

    Ok(())
}

#[test]
fn an_eval_reads_by_a_computed_name_alone() -> Result<(), Box<dyn std::error::Error>> {
    let text = b"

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

echo Reads::run(10), PHP_EOL;
";
    let mut output = Vec::new();
    mago_native::eval::run(text, &mut output)?;

    assert_eq!(String::from_utf8(output)?, "mm\n");

    Ok(())
}

#[test]
fn an_eval_calls_a_method_by_a_name_it_makes() -> Result<(), Box<dyn std::error::Error>> {
    let text = b"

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

echo Printers::run(10), PHP_EOL;
";
    let mut output = Vec::new();
    mago_native::eval::run(text, &mut output)?;

    assert_eq!(String::from_utf8(output)?, "s2d3d2d3\n");

    Ok(())
}

#[test]
fn an_eval_makes_objects_of_the_classes_it_declares() -> Result<(), Box<dyn std::error::Error>> {
    let text = b"
class Counter
{
    private int $total = 10;
    public string $label;

    public function __construct(string $label)
    {
        $this->label = $label;
    }

    public function add(int $by): static
    {
        $this->total += $by;
        return $this;
    }

    public function total(): int
    {
        return $this->total;
    }
}

class Report
{
    public static function of(Counter $counter): void
    {
        $same = $counter;
        $counter->add(2);
        echo $counter->label, ' ', $same->total();
    }
}

Report::of((new Counter('sum'))->add(5));
";
    let mut output = Vec::new();
    mago_native::eval::run(text, &mut output)?;

    assert_eq!(String::from_utf8(output)?, "sum 17");

    Ok(())
}

#[test]
fn a_text_calls_a_function_another_text_declares() -> Result<(), Box<dyn std::error::Error>> {
    let mut output = Vec::new();
    mago_native::eval::run(b"function thrice(int $n): int { return $n * 3; }", &mut output)?;
    let returned = mago_native::eval::run(b"return thrice(14);", &mut output)?;

    assert!(matches!(returned, sharp_runtime::mixed::Mixed::Int(42)));

    Ok(())
}

/// A method called on a value of no known class finds it in the table the compiled program fills.
#[cfg(feature = "llvm")]
#[test]
fn compiled_php_calls_a_method_of_a_value_of_any_type() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

namespace App;

class Made
{
    public function __construct(private int $n)
    {
    }

    public function label(int $by): int
    {
        return $this->n * $by;
    }

    public static function named(mixed $one): int
    {
        return (int) $one->label(6);
    }

    public static function run(int $n): int
    {
        (new Made($n))->label(1);
        return self::named(new Made($n));
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(7)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Made.php", source)], b"Made", b"run", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "42\n");

    Ok(())
}

#[test]
fn a_text_makes_and_calls_what_another_text_declares() -> Result<(), Box<dyn std::error::Error>> {
    let mut output = Vec::new();
    let declaring = b"
class Tally
{
    private int $total;
    public function __construct(int $start) { $this->total = $start; }
    public function add(int $by): int { $this->total += $by; return $this->total; }
}
";
    mago_native::eval::run(declaring, &mut output)?;
    let returned = mago_native::eval::run(b"$tally = new Tally(40); return $tally->add(2);", &mut output)?;

    assert!(matches!(returned, sharp_runtime::mixed::Mixed::Int(42)));

    Ok(())
}

/// Compiled code calls the methods of an object a text made of its own class, and the text makes a compiled class.
#[cfg(feature = "llvm")]
#[test]
fn compiled_php_calls_the_class_a_text_declares() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Base
{
    public function __construct(private int $n)
    {
    }

    public function label(int $by): int
    {
        return $this->n * $by;
    }
}

class Made
{
    public static function run(int $n): int
    {
        $text = 'class Tripled { public function of($base) { return $base->label(3); } } return new Tripled();';
        $tripled = eval($text);
        $base = eval('return new Base(7);');
        (new Base($n))->label(1);
        return (int) $tripled->of($base) * $n;
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(2)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Made.php", source)], b"Made", b"run", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "42\n");

    Ok(())
}

#[test]
fn a_text_reads_and_sets_the_variables_of_the_code_that_runs_it() -> Result<(), Box<dyn std::error::Error>> {
    use sharp_runtime::mixed::Array;
    use sharp_runtime::mixed::Mixed;
    use sharp_runtime::value::Key;
    use sharp_runtime::value::Text;

    let key = |name: &str| Key::Text(Text::new(name.as_bytes().to_vec()));
    let mut scope = Array::new();
    scope.insert(key("x"), Mixed::Int(5));
    scope.insert(key("untouched"), Mixed::Int(1));
    let mut output = Vec::new();
    mago_native::eval::run_in(b"$y = $x + 2; $x = 9; echo $unset;", "eval", &mut scope, Mixed::Null, b"", &mut output)?;

    assert!(matches!(scope.get(&key("x")), Some(Mixed::Int(9))));
    assert!(matches!(scope.get(&key("y")), Some(Mixed::Int(7))));
    assert!(matches!(scope.get(&key("untouched")), Some(Mixed::Int(1))));
    assert!(scope.get(&key("unset")).is_none());

    Ok(())
}

#[test]
fn compiled_code_runs_a_text_in_its_scope_with_its_object() -> Result<(), Box<dyn std::error::Error>> {
    use sharp_runtime::mixed::Array;
    use sharp_runtime::mixed::Mixed;
    use sharp_runtime::names::Words;
    use sharp_runtime::value::Key;
    use sharp_runtime::value::Text;

    let text = |held: &str| Text::new(held.as_bytes().to_vec());
    // The class is declared as compiled code declares one, so the next text finds it.
    let declaring = text("class Held { public function seven(): int { return 7; } } return new Held();");
    let mut empty = Words::new(Mixed::Array(Array::new()));
    let none = Words::new(Mixed::Null);
    // SAFETY: `empty` holds an array.
    let this =
        unsafe { mago_native::eval::sharp_eval(declaring, text("eval"), &raw mut empty, none, text(""), text("")) };
    // SAFETY: the call puts an array back.
    drop(unsafe { empty.take() });
    let mut variables = Array::new();
    variables.insert(Key::Text(text("x")), Mixed::Int(5));
    let mut scope = Words::new(Mixed::Array(variables));
    let code = text("$sum = $this->seven() + $x; return $sum;");
    // SAFETY: `scope` holds an array.
    let returned =
        unsafe { mago_native::eval::sharp_eval(code, text("eval"), &raw mut scope, this, text("Held"), text("Held")) };
    // SAFETY: the call gives one holder of its result.
    assert!(matches!(unsafe { returned.take() }, Mixed::Int(12)));
    // SAFETY: the call puts an array back.
    let Mixed::Array(variables) = (unsafe { scope.take() }) else {
        return Err("the scope is no array".into());
    };
    assert!(matches!(variables.get(&Key::Text(text("sum"))), Some(Mixed::Int(12))));

    Ok(())
}

/// The program PHP prints 12 for: the text calls a private method and reads a variable of the method that evals it.
#[cfg(feature = "llvm")]
#[test]
fn compiled_php_runs_an_eval_in_the_scope_of_its_method() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Made
{
    private $n = 7;

    private function hidden()
    {
        return $this->n;
    }

    public function run($code)
    {
        $x = 5;
        return eval($code);
    }

    public static function start(int $n): int
    {
        return (int) (new Made())->run('return $this->hidden() + $x;');
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Made.php", source)], b"Made", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "12\n");

    Ok(())
}

/// A file written after the build reads and sets the variables of the method that includes it.
#[cfg(feature = "llvm")]
#[test]
fn compiled_php_shares_its_variables_with_a_file_it_includes() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Made
{
    public static function run(string $view): int
    {
        $greeting = 'hello';
        $count = 1;
        require $view;
        require $view;
        return (int) $count;
    }
}
";
    let folder = tempfile::tempdir()?;
    let view = folder.path().join("view.php");
    std::fs::write(&view, "<?php echo $greeting, ' ', $count, PHP_EOL; $greeting = 'bye'; $count += 4;")?;
    let path = view.as_os_str().as_encoded_bytes().to_vec();
    let call = Expression::Call(FunctionId(1), vec![Expression::Text(path)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Made.php", source)], b"Made", b"run", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "hello 1\nbye 5\n9\n");

    Ok(())
}

/// A view reads the variables `extract` made, whose names no code of the method that includes it has.
#[cfg(feature = "llvm")]
#[test]
fn compiled_php_gives_an_included_file_what_extract_wrote() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Made
{
    public static function run(string $view): int
    {
        $data = ['title' => 'from the page', 'a-b' => 'no name', 7 => 'no name'];
        $count = extract($data);
        require $view;
        return (int) $count;
    }
}
";
    let folder = tempfile::tempdir()?;
    let view = folder.path().join("view.php");
    std::fs::write(&view, "<?php echo $title, PHP_EOL;")?;
    let path = view.as_os_str().as_encoded_bytes().to_vec();
    let call = Expression::Call(FunctionId(1), vec![Expression::Text(path)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Made.php", source)], b"Made", b"run", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "from the page\n1\n");

    Ok(())
}

#[test]
fn a_constant_that_refers_back_to_itself_is_refused() {
    let source: &[u8] = b"<?php class Loop {
    const C = Loop::D;
    const D = [Loop::C];
    public static function run(int $n): int { $read = Loop::C; return $n; }
}
";
    let refused = mago_native::php::lower(&[("Loop.php", source)], b"Loop", b"run", 1);

    assert!(refused.is_err_and(|error| error.to_string().contains("A constant whose value refers back to itself")));
}

/// The lines PHP 8.5 prints for the same code.
#[test]
fn a_constant_is_declared_and_read_by_its_bare_name() -> Result<(), Box<dyn std::error::Error>> {
    let source: &[u8] = b"<?php class Made {
    public static function run(int $n): string {
        eval('const LIMIT = 4; const TWICE = LIMIT * 2;');
        define('NAMED', 'ada');
        $said = TWICE . ' ' . NAMED . ' ' . eval('return NAMED . LIMIT;') . ' ';
        $said .= eval('namespace App; const OWN = 1; return OWN . NAMED . \\App\\OWN;');
        try {
            $said .= MISSING;
        } catch (Error $e) {
            $said .= ' ' . $e->getMessage();
        }
        return $said;
    }
}
";
    let (classes, mut functions) = mago_native::php::lower(&[("Made.php", source)], b"Made", b"run", 1)?;
    let mut main = printing(Expression::Int(0));
    main.body = vec![
        Statement::WriteLine(vec![Part::Value(Expression::Call(FunctionId(1), vec![Expression::Int(1)]))]),
        Statement::Return(Some(Expression::Int(0))),
    ];
    functions.insert(0, main);

    let output = compiled(&Program {
        classes,
        functions,
        main: FunctionId(0),
        worker: None,
        facts: Vec::new(),
        acyclic: false,
    })?;

    assert_eq!(output, "8 ada ada4 1ada1 Undefined constant \"MISSING\"\n");

    Ok(())
}

/// The lines PHP 8.5 prints for the same code.
#[test]
fn a_text_includes_files_and_evals_with_its_own_variables() -> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let set = folder.path().join("set.php");
    std::fs::write(&set, b"<?php $later = $given . '!'; $given = 'changed'; return 'set';")?;
    let code = format!(
        "<?php
function load($path, $given) {{ $back = require $path; return $back . ' ' . $later . ' ' . $given; }}
$given = 'ada';
$back = include '{set}';
echo $back, ' ', $later, ' ', $given, ' ';
echo load('{set}', 'bo'), ' ';
$count = 2;
echo eval('$count++; return $count * 2;'), ' ', $count, ' ';
",
        set = set.display()
    );
    let main_file = folder.path().join("main.php");
    std::fs::write(&main_file, code)?;
    let mut output = Vec::new();

    mago_native::eval::include(&main_file, false, &mut output)?;

    assert_eq!(String::from_utf8(output)?, "set ada! changed set bo! changed 6 3 ");

    Ok(())
}

#[test]
fn a_request_that_has_to_end_stops_a_text_in_its_loop_and_its_recursion() -> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let main_file = folder.path().join("main.php");
    for code in ["<?php while (true) {}", "<?php function down() { down(); } down();"] {
        std::fs::write(&main_file, code)?;
        sharp_runtime::ending::ENDED.with(|ended| sharp_runtime::ending::set_ended(ended, true));

        let ran = mago_native::eval::include(&main_file, false, &mut Vec::new());
        sharp_runtime::ending::ENDED.with(|ended| sharp_runtime::ending::set_ended(ended, false));

        assert_eq!(ran.err().map(|why| why.to_string()), Some("Maximum execution time exceeded".to_owned()), "{code}");
    }

    Ok(())
}

#[test]
fn runs_inside_runs_end_before_the_native_stack_does() -> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let main_file = folder.path().join("main.php");
    std::fs::write(&main_file, "<?php function down() { yield from down(); } foreach (down() as $one) {}")?;

    let ran = mago_native::eval::include(&main_file, false, &mut Vec::new());

    let why = ran.err().map(|why| why.to_string()).unwrap_or_default();
    assert!(why.contains("Maximum call stack size reached"), "{why}");

    Ok(())
}

/// The line PHP 8.5 prints for the same code.
#[test]
fn four_thousand_runs_inside_one_another_end() -> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let main_file = folder.path().join("main.php");
    std::fs::write(
        &main_file,
        "<?php function down($n) { return $n > 0 ? array_map(fn($m) => down($m), [$n - 1])[0] + 1 : 0; } echo down(4000);",
    )?;
    let mut output = Vec::new();

    mago_native::eval::include(&main_file, false, &mut output)?;

    assert_eq!(String::from_utf8(output)?, "4000");

    Ok(())
}

/// A function of more `int`s than the narrow register window holds, so the program runs in the wide one. The lines PHP
/// 8.5 prints for the same code.
#[test]
fn deep_recursion_in_the_wide_register_window_ends() -> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let main_file = folder.path().join("main.php");
    let parameters: Vec<String> = (0..300).map(|at| format!("int $p{at}")).collect();
    let arguments: Vec<String> = (0..300).map(|at| at.to_string()).collect();
    std::fs::write(
        &main_file,
        format!(
            "<?php function wide({}) {{ return $p0 * 1000 + $p299; }} \
             function down($n) {{ return $n > 0 ? array_map(fn($m) => down($m), [$n - 1])[0] + 1 : 0; }} \
             function deep(int $n): int {{ return $n > 0 ? deep($n - 1) + 1 : 0; }} \
             echo wide({}), ' ', down(4000), ' ', deep(100000);",
            parameters.join(", "),
            arguments.join(", "),
        ),
    )?;
    let mut output = Vec::new();

    mago_native::eval::include(&main_file, false, &mut output)?;

    assert_eq!(String::from_utf8(output)?, "299 4000 100000");

    Ok(())
}

/// The lines PHP 8.5 prints for the same code.
#[test]
fn an_included_file_sets_a_variable_the_next_one_reads_without_the_includer_naming_it()
-> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    std::fs::write(folder.path().join("a.php"), b"<?php $x = 'set by a';")?;
    std::fs::write(folder.path().join("b.php"), b"<?php return $x . ';' . count(get_defined_vars()) . ' ';")?;
    let main_file = folder.path().join("main.php");
    std::fs::write(
        &main_file,
        b"<?php
function load() { include __DIR__ . '/a.php'; echo include __DIR__ . '/b.php'; echo count(get_defined_vars()); }
include __DIR__ . '/a.php';
echo include __DIR__ . '/b.php';
load();
",
    )?;
    let mut output = Vec::new();

    mago_native::eval::include(&main_file, false, &mut output)?;

    assert_eq!(String::from_utf8(output)?, "set by a;1 set by a;1 1");

    Ok(())
}

/// The lines PHP 8.5 prints for the same code.
#[test]
fn a_text_asks_the_class_of_a_value() -> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let main_file = folder.path().join("main.php");
    std::fs::write(
        &main_file,
        b"<?php class Box {} $box = new Box; $held = [$box]; echo $box::class, ' ', $held[0]::class;",
    )?;
    let mut output = Vec::new();

    mago_native::eval::include(&main_file, false, &mut output)?;

    assert_eq!(String::from_utf8(output)?, "Box Box");

    Ok(())
}

/// The lines PHP 8.5 prints for the same code.
#[test]
fn a_text_makes_objects_of_anonymous_classes() -> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let main_file = folder.path().join("main.php");
    std::fs::write(
        &main_file,
        b"<?php
interface Title { public function name(); }
function make($n) { return new class($n) implements Title {
    public function __construct(private $held = null) {}
    public function name() { return $this->held; }
}; }
$a = make('ada'); $b = make('bo');
echo $a->name(), $b->name(), ' ', substr($a::class, 0, 15), ' ', $a instanceof Title ? 'named' : 'not';
",
    )?;
    let mut output = Vec::new();

    mago_native::eval::include(&main_file, false, &mut output)?;

    assert_eq!(String::from_utf8(output)?, "adabo Title@anonymous named");

    Ok(())
}

/// The lines PHP 8.5 prints for the same code.
#[test]
fn a_text_matches_a_value_against_each_arm_in_order() -> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let main_file = folder.path().join("main.php");
    std::fs::write(
        &main_file,
        b"<?php
function say($x) { echo $x, ' '; return $x; }
function name($n) { return match ($n) { default => 'many', say(1), 2 => 'few', '3' => 'text', 3 => 'three' }; }
echo name(1), ' ', name(2), ' ', name(3), ' ', name('3'), ' ', name(9);
",
    )?;
    let mut output = Vec::new();

    mago_native::eval::include(&main_file, false, &mut output)?;

    assert_eq!(String::from_utf8(output)?, "1 few 1 few 1 three 1 text 1 many");

    Ok(())
}

/// The lines PHP 8.5 prints for the same code.
#[test]
fn a_text_clones_an_object_and_runs_its_clone_method() -> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let main_file = folder.path().join("main.php");
    std::fs::write(
        &main_file,
        b"<?php
class Chest { public $held = 'a'; public $copies = 0; public function __clone() { $this->copies++; } }
$one = new Chest; $two = clone $one; $two->held = 'b';
$plain = new stdClass; $plain->held = 'p'; $other = clone $plain; $other->held = 'q';
echo $one->held, $one->copies, $two->held, $two->copies, ' ', $plain->held, $other->held;
",
    )?;
    let mut output = Vec::new();

    mago_native::eval::include(&main_file, false, &mut output)?;

    assert_eq!(String::from_utf8(output)?, "a0b1 pq");

    Ok(())
}

/// The lines PHP 8.5 prints for the same code.
#[test]
fn a_text_calls_a_static_method_of_the_class_a_value_holds() -> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let main_file = folder.path().join("main.php");
    std::fs::write(
        &main_file,
        b"<?php
class Maker { public static function make($x) { return 'made ' . $x; } }
$class = 'Maker'; $object = new Maker; $method = 'make';
echo $class::make(1), ', ', $object::make(2), ', ', $class::$method(3);
",
    )?;
    let mut output = Vec::new();

    mago_native::eval::include(&main_file, false, &mut output)?;

    assert_eq!(String::from_utf8(output)?, "made 1, made 2, made 3");

    Ok(())
}

/// The lines PHP 8.5 prints for the same code.
#[test]
fn a_text_runs_a_do_loop_and_asks_what_is_empty() -> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let main_file = folder.path().join("main.php");
    std::fs::write(
        &main_file,
        b"<?php
$i = 0; do { $i += 1; if ($i == 2) continue; echo $i; } while ($i < 3);
$held = ['a' => 0, 'b' => 'x'];
echo ' ', (int) empty($none), (int) empty($held['a']), (int) empty($held['b']), (int) empty($held['c']['d']);
",
    )?;
    let mut output = Vec::new();

    mago_native::eval::include(&main_file, false, &mut output)?;

    assert_eq!(String::from_utf8(output)?, "13 1101");

    Ok(())
}

/// The lines PHP 8.5 prints for the same code.
#[test]
fn a_text_s_static_variables_keep_their_value_between_calls() -> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let main_file = folder.path().join("main.php");
    std::fs::write(
        &main_file,
        b"<?php
function first($x) { static $held = null, $never; if ($held === null) { $held = $x; } return $held . $never; }
class Teller { public function next() { static $at = 'a'; $at = $at . '!'; return $at; } }
echo first(1), first(2), ' ', (new Teller)->next(), ' ', (new Teller)->next();
",
    )?;
    let mut output = Vec::new();

    mago_native::eval::include(&main_file, false, &mut output)?;

    assert_eq!(String::from_utf8(output)?, "11 a! a!!");

    Ok(())
}

/// The lines PHP 8.5 prints for the same code.
#[test]
fn a_script_s_variables_are_the_globals_its_functions_name() -> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let main_file = folder.path().join("main.php");
    std::fs::write(
        &main_file,
        b"<?php
function add($x) { global $held, $count; $held[] = $x; $count += 1; if ($count < 2) add('b'); return $count; }
$held = []; $count = 0;
echo add('a'), ' ', $count, ' ', implode(',', $held), ' ';
$held[] = 'c';
function read() { global $held, $unset; return count($held) . (int) isset($unset); }
echo read();
$set = function ($x) { $y = $x; global $count; $count = $y; };
global $held;
$set(7); echo ' ', $count;
",
    )?;
    let mut output = Vec::new();

    mago_native::eval::include(&main_file, false, &mut output)?;

    assert_eq!(String::from_utf8(output)?, "2 2 a,b 30 7");

    Ok(())
}

/// What PHP prints: a step or a test on a variable that holds no `int` does as it does for any value.
#[test]
fn a_text_steps_and_tests_variables_of_any_type() -> Result<(), Box<dyn std::error::Error>> {
    let text = b"
function steps($i) { $i++; return $i; }
function count_up($from, $to) { for ($i = $from; $i < $to; $i++) { echo $i, ','; } $i += $from; return $i; }
echo steps(1), ' ', steps(1.5), ' ', steps('3'), ' ', steps(null), ' ', steps(9223372036854775807), ' ';
echo count_up(1, 3), ' ', count_up('1', 2.5), ' ';
$n = 2; $unset += $n; if ($unset == $n) echo 'same'; if ($missing < $n) echo ' less';
";
    let mut output = Vec::new();

    mago_native::eval::run(text, &mut output)?;

    assert_eq!(String::from_utf8(output)?, "2 2.5 4 1 9.2233720368548E+18 1,2,4 1,2,4 same less");

    Ok(())
}

/// What PHP prints: a function reads and writes the script's globals through `$GLOBALS`.
#[test]
fn a_script_s_functions_read_and_write_globals_in_their_array() -> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let main_file = folder.path().join("main.php");
    std::fs::write(
        &main_file,
        b"<?php
function add($x) { $held = $GLOBALS['held']; $held[] = $x; $GLOBALS['held'] = $held; $GLOBALS['count'] += 1; if ($GLOBALS['count'] < 3) add($x + 1); }
$held = []; $count = 0;
add(1);
echo $count, ' ', implode(',', $held), ' ';
function drop() { unset($GLOBALS['count']); $GLOBALS['made'] = 'new'; return count($GLOBALS['held']); }
echo drop(), (int) isset($count), ' ';
function read($name) { $all = $GLOBALS; return $all[$name] . (int) isset($GLOBALS['count']); }
echo read('made');
",
    )?;
    let mut output = Vec::new();

    mago_native::eval::include(&main_file, false, &mut output)?;

    assert_eq!(String::from_utf8(output)?, "3 1,2,3 30 new0");

    Ok(())
}

/// What PHP 8.5 prints: a `global` in a block of a method reads and writes the script's variable.
#[test]
fn a_method_reads_and_writes_a_global_a_block_of_it_names() -> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let main_file = folder.path().join("main.php");
    std::fs::write(
        &main_file,
        br#"<?php
$said = '';
$last = null;
$count = 1;
class Keeps
{
    public function __construct(private int $id) {}

    public function __destruct()
    {
        global $said;
        if ($this->id === 1) {
            global $last;
            $said .= var_export($last, true);
            $last = "one";
        }
        switch ($this->id) {
            case 2:
                global $count;
                $count++;
                break;
            case 3:
                global $count;
                $count += 10;
                break;
        }
        $said .= " end {$this->id};";
    }
}

class Reads
{
    public function __destruct()
    {
        global $never;
        $seen = var_export($never, true);
        global $last, $said;
        $said .= " $seen $last;";
    }
}

new Keeps(1);
new Keeps(2);
new Keeps(3);
new Reads();
echo "$said $last $count\n";
"#,
    )?;
    let mut output = Vec::new();

    mago_native::eval::include(&main_file, false, &mut output)?;

    assert_eq!(String::from_utf8(output)?, "NULL end 1; end 2; end 3; NULL one; one 12\n");

    Ok(())
}

/// What PHP prints: an object with `__toString` as text, and an entry of a value that is no array.
#[test]
fn a_text_reads_an_object_as_text_and_a_byte_of_a_string() -> Result<(), Box<dyn std::error::Error>> {
    let text = b"
class Named { public function __toString() { return 'named'; } }
function last($text) { return $text[-1] . $text[0] . $text[9]; }
$named = new Named();
echo $named, \" is $named \";
echo last('abc'), ' '; $five = 5; $nothing = null; echo (int) ($five[0] === null), (int) ($nothing['a'] === null);
";
    let mut output = Vec::new();

    mago_native::eval::run(text, &mut output)?;

    assert_eq!(String::from_utf8(output)?, "named is named ca 11");

    Ok(())
}

/// Each call PHP 8.5 answers this way: who reaches a private and a protected method, and what `__call` takes.
#[test]
fn a_call_by_name_reaches_what_php_lets_the_caller_reach() -> Result<(), Box<dyn std::error::Error>> {
    let declaring = b"
class Base {
    private function hidden() { return 'base'; }
    protected function shared() { return 'shared'; }
    public function reach($o) { return $o->hidden(); }
}
class Child extends Base { private function hidden() { return 'child'; } }
class Sibling extends Base { public function peek($o) { return $o->shared(); } }
class Magic {
    private function hidden() { return 'real'; }
    public function __call($name, $arguments) { return '__call ' . $name; }
    public static function __callStatic($name, $arguments) { return '__callStatic ' . $name; }
    public function inside($o) { return $o->hidden(); }
}
";
    mago_native::eval::run(declaring, &mut Vec::new())?;
    let mut output = Vec::new();
    let calls = b"
echo (new Base())->reach(new Child()), ' ';
echo (new Sibling())->peek(new Child()), ' ';
$magic = new Magic();
echo $magic->hidden(), ' ', $magic->inside($magic), ' ', Magic::nope();
";
    mago_native::eval::run(calls, &mut output)?;

    assert_eq!(String::from_utf8(output)?, "base shared __call hidden real __callStatic nope");

    Ok(())
}

/// Throws as a compiled method does through its call by name. The test reads the address and holds nothing at it.
unsafe extern "C" fn throws(
    _: *const std::ffi::c_void,
    _: *const sharp_runtime::names::Words,
    _: usize,
) -> sharp_runtime::names::Words {
    if let Ok(object) = mago_native::eval::run(b"return new stdClass;", &mut Vec::new()) {
        sharp_runtime::names::rethrow(object);
    }

    sharp_runtime::names::Words::default()
}

#[test]
fn an_exception_a_text_s_call_throws_ends_the_text_with_its_variables_put_back() {
    use sharp_runtime::mixed::Array;
    use sharp_runtime::mixed::Mixed;
    use sharp_runtime::value::Key;
    use sharp_runtime::value::Text;

    sharp_runtime::names::declare_function(b"throws", throws, std::ptr::null());
    let mut scope = Array::new();
    let ran =
        mago_native::eval::run_in(b"$x = 2; throws(); $x = 3;", "eval", &mut scope, Mixed::Null, b"", &mut Vec::new());

    assert!(matches!(ran, Err(error) if error.to_string() == "An exception left the text"));
    assert!(!sharp_runtime::throw::sharp_thrown().is_null());
    assert!(matches!(scope.get(&Key::Text(Text::new(b"x".to_vec()))), Some(Mixed::Int(2))));
}

/// PHP prints 2: the exception leaves the text, and the method that catches it reads what the text set.
#[cfg(feature = "llvm")]
#[test]
fn compiled_php_catches_what_a_method_the_text_calls_throws() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Made
{
    public function fail(): int
    {
        throw new Exception('no');
    }

    public function run(): int
    {
        $x = 1;
        try {
            eval('$x = 2; $this->fail(); $x = 3;');
        } catch (Exception $caught) {
        }
        return (int) $x;
    }

    public static function start(int $n): int
    {
        return (new Made())->run();
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Made.php", source)], b"Made", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "2\n");

    Ok(())
}

/// PHP prints "from the page": `$title` is set only after the text runs, so `extract` keeps the page's.
#[cfg(feature = "llvm")]
#[test]
fn compiled_php_leaves_a_variable_not_yet_set_out_of_a_text_s_scope() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Made
{
    public function render(array $data): string
    {
        extract($data, EXTR_SKIP);
        $r = eval('$fresh = null; return $title ?? \\'no title\\';');
        $title = 'later';
        return (string) $r;
    }

    public static function start(string $title): int
    {
        return strlen((new Made())->render(['title' => $title]));
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Text(b"from the page".to_vec())]);
    let (classes, mut functions) = mago_native::php::lower(&[("Made.php", source)], b"Made", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "13\n");

    Ok(())
}

#[test]
fn a_text_adds_a_variable_it_sets_to_null_and_drops_one_it_unsets() -> Result<(), Box<dyn std::error::Error>> {
    use sharp_runtime::mixed::Array;
    use sharp_runtime::mixed::Mixed;
    use sharp_runtime::value::Key;
    use sharp_runtime::value::Text;

    let key = |name: &str| Key::Text(Text::new(name.as_bytes().to_vec()));
    let mut scope = Array::new();
    scope.insert(key("gone"), Mixed::Int(1));
    let mut output = Vec::new();
    let code =
        b"$fresh = null; unset($gone); unset($never); $list[] = 2; echo $missing ?? 'none', isset($gone) ? 1 : 0;";
    mago_native::eval::run_in(code, "eval", &mut scope, Mixed::Null, b"", &mut output)?;

    assert_eq!(String::from_utf8(output)?, "none0");
    assert!(matches!(scope.get(&key("fresh")), Some(Mixed::Null)));
    assert!(scope.get(&key("gone")).is_none());
    assert!(scope.get(&key("never")).is_none());
    assert!(scope.get(&key("missing")).is_none());
    assert!(matches!(scope.get(&key("list")), Some(Mixed::Array(_))));

    Ok(())
}

/// A key and a spread add what PHP adds, in a compiled method and in the text it runs.
#[cfg(feature = "llvm")]
#[test]
fn compiled_php_and_its_text_write_arrays_with_keys_and_spreads() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Made
{
    public static function run(string $view): int
    {
        $rows = [5 => 'a', 'k' => 'old'];
        $all = [9 => 'z', ...$rows, 'k' => 'new'];
        require $view;
        return (int) count($all);
    }
}
";
    let folder = tempfile::tempdir()?;
    let view = folder.path().join("view.php");
    std::fs::write(&view, "<?php $t = ['x' => 1, ...$all]; echo $all[9], $all[10], $all['k'], count($t), PHP_EOL;")?;
    let path = view.as_os_str().as_encoded_bytes().to_vec();
    let call = Expression::Call(FunctionId(1), vec![Expression::Text(path)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Made.php", source)], b"Made", b"run", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "zanew4\n3\n");

    Ok(())
}

/// A call of a method the class lacks, or keeps from the caller, runs `__call`, as PHP does.
#[cfg(feature = "llvm")]
#[test]
fn compiled_php_sends_a_call_the_class_does_not_take_to_call() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Magic
{
    private function hidden(): string
    {
        return 'hidden';
    }

    public function __call(string $name, array $arguments): string
    {
        return '__call ' . $name . ' ' . count($arguments);
    }

    public static function __callStatic(string $name, array $arguments): string
    {
        return '__callStatic ' . $name;
    }
}

class Made
{
    public static function run(string $view): int
    {
        $magic = new Magic();
        $said = [$magic->hidden(), $magic->lacks(1, 2), Magic::gone()];
        require $view;
        return count($said);
    }
}
";
    let folder = tempfile::tempdir()?;
    let view = folder.path().join("view.php");
    std::fs::write(&view, "<?php echo $said[0], '|', $said[1], '|', $said[2], PHP_EOL;")?;
    let path = view.as_os_str().as_encoded_bytes().to_vec();
    let call = Expression::Call(FunctionId(1), vec![Expression::Text(path)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Made.php", source)], b"Made", b"run", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "__call hidden 0|__call lacks 2|__callStatic gone\n3\n");

    Ok(())
}

/// Text calls a `protected` method that a class no code uses stands between.
#[cfg(feature = "llvm")]
#[test]
fn compiled_php_declares_the_parents_a_protected_call_follows() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Base
{
    protected function shared()
    {
        return 3;
    }
}

class Middle extends Base
{
}

class Leaf extends Base
{
}

class Made extends Middle
{
    public function reach($other)
    {
        return eval('return $other->shared();');
    }

    public static function start(int $n): int
    {
        return (int) (new Made())->reach(new Leaf());
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Made.php", source)], b"Made", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "3\n");

    Ok(())
}

/// PHP prints 2 then the messages: the text throws PHP's own exceptions, which the method's `catch` takes.
#[cfg(feature = "llvm")]
#[test]
fn compiled_php_catches_what_a_text_throws() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Made
{
    public function run(): string
    {
        $x = 1;
        $said = '';
        try {
            eval('$x = 2; throw new Exception(\\'no\\');');
        } catch (Exception $caught) {
            $said = $caught->getMessage();
        }
        try {
            eval('$inner = new RangeException(\\'deep\\'); throw new InvalidArgumentException(\\'bad\\', 3, $inner);');
        } catch (LogicException $caught) {
            $said = $said . ' ' . $caught->getMessage() . ' ' . $caught->getPrevious()->getMessage();
        }
        return (string) $x . ' ' . $said;
    }

    public static function start(int $n): int
    {
        return (new Made())->run() === '2 no bad deep' ? 1 : 0;
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Made.php", source)], b"Made", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "1\n");

    Ok(())
}

/// PHP prints these messages: a compiled `catch` takes each error the text itself causes.
#[cfg(feature = "llvm")]
#[test]
fn compiled_php_catches_the_errors_a_text_causes() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Made
{
    private static function hidden(): void {}

    public static function said(string $text): string
    {
        try {
            eval($text);
        } catch (ParseError $caught) {
            return $caught->getMessage();
        } catch (DivisionByZeroError $caught) {
            return $caught->getMessage();
        } catch (Error $caught) {
            return $caught->getMessage();
        }
        return 'none';
    }

    public static function run(int $n): int
    {
        $texts = [
            'intdiv(1, 0);',
            '$n = 0; return 1 % $n;',
            'nope(1);',
            'new Missing();',
            'Made::gone();',
            'return (;',
            '$a = 1 $b;',
            'foo bar;',
        ];
        $said = [];
        foreach ($texts as $text) {
            $said[] = self::said($text);
        }
        return $said === [
            'Division by zero',
            'Modulo by zero',
            'Call to undefined function nope()',
            'Class \"Missing\" not found',
            'Call to undefined method Made::gone()',
            'syntax error, unexpected token \";\"',
            'syntax error, unexpected variable \"$b\"',
            'syntax error, unexpected identifier \"bar\"',
        ] ? 1 : 0;
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Made.php", source)], b"Made", b"run", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "1\n");

    Ok(())
}

/// PHP 8.5 prints this line: the text catches, runs each `finally` with a call that succeeds, and lets the last
/// exception out to the method's `catch`.
#[cfg(feature = "llvm")]
#[test]
fn compiled_php_runs_the_try_catch_and_finally_of_a_text() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Made
{
    public static function works(): string
    {
        return 'w';
    }

    public static function fail(string $why): void
    {
        throw new RuntimeException($why);
    }

    public static function run(string $view): int
    {
        $made = new Made();
        $said = '';
        try {
            require $view;
        } catch (Exception $caught) {
            $said = $caught->getMessage();
        }
        eval('echo $said, PHP_EOL;');
        return 0;
    }
}
";
    let text = "<?php
try {
    Made::fail('compiled');
} catch (RuntimeException $e) {
    echo $e->getMessage(), ';';
} finally {
    Made::works();
    echo 'f1;';
}
try {
    throw new LogicException('own');
} catch (InvalidArgumentException | LogicException $e) {
    echo $e->getMessage(), ';';
}
foreach ([1, 2, 3] as $i) {
    try {
        if ($i === 1) {
            continue;
        }
        if ($i === 3) {
            break;
        }
        echo 'body', $i, ';';
    } finally {
        echo 'f', Made::works(), $i, ';';
    }
}
function out() {
    try {
        try {
            throw new Exception('deep');
        } finally {
            Made::works();
            echo 'inner;';
        }
    } catch (Exception $e) {
        return $e->getMessage();
    } finally {
        echo 'outer;';
    }
}
echo out(), ';';
try {
    try {
        Made::fail('through');
    } finally {
        Made::works();
        echo 'kept;';
    }
} catch (Throwable $e) {
    echo $e->getMessage(), ';';
}
try {
    intdiv(1, 0);
} catch (DivisionByZeroError $e) {
    echo $e->getMessage(), ';';
}
try {
    nope();
} catch (Error $e) {
    echo $e->getMessage(), ';';
}
try {
    throw new Exception('left');
} finally {
    Made::works();
    echo 'last;';
}
";
    let folder = tempfile::tempdir()?;
    let view = folder.path().join("view.php");
    std::fs::write(&view, text)?;
    let path = view.as_os_str().as_encoded_bytes().to_vec();
    let call = Expression::Call(FunctionId(1), vec![Expression::Text(path)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Made.php", source)], b"Made", b"run", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    let said = concat!(
        "compiled;f1;own;fw1;body2;fw2;fw3;inner;outer;deep;kept;through;",
        "Division by zero;Call to undefined function nope();last;left\n0\n",
    );
    assert_eq!(compiled(&program)?, said);

    Ok(())
}

/// Text calls a static method of a class that the program only calls statically, and never calls itself.
#[cfg(feature = "llvm")]
#[test]
fn compiled_php_declares_every_method_of_a_class_it_only_calls_statically() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Util
{
    public static function used(): int
    {
        return 1;
    }

    public static function works(): int
    {
        return 2;
    }
}

class Made
{
    public static function start(int $n): int
    {
        return Util::used() + (int) eval('return Util::works();');
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Made.php", source)], b"Made", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "3\n");

    Ok(())
}

/// PHP 8.5 prints this line: a compiled `catch` takes an exception of a class the text declares by the class above it.
#[cfg(feature = "llvm")]
#[test]
fn compiled_php_catches_an_exception_of_a_class_a_text_declares() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Made
{
    public static function run(string $view): int
    {
        $said = '';
        try {
            require $view;
        } catch (RuntimeException $caught) {
            $said = $caught->getMessage() . ' ' . $caught->getPrevious()->getMessage();
        }
        eval('echo $said, PHP_EOL;');
        return 0;
    }
}
";
    let text = "<?php
class Mine extends RuntimeException {}
class Deeper extends Mine {}
try {
    throw new Deeper('first');
} catch (Mine $e) {
    echo $e->getMessage(), ';';
}
throw new Deeper('m', 2, new Mine('before'));
";
    let folder = tempfile::tempdir()?;
    let view = folder.path().join("view.php");
    std::fs::write(&view, text)?;
    let path = view.as_os_str().as_encoded_bytes().to_vec();
    let call = Expression::Call(FunctionId(1), vec![Expression::Text(path)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Made.php", source)], b"Made", b"run", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "first;m before\n0\n");

    Ok(())
}

/// A web program starts in the server's `main`, and its call by name finds the class there too.
#[cfg(feature = "llvm")]
#[test]
fn a_compiled_web_program_calls_a_method_by_name() -> Result<(), Box<dyn std::error::Error>> {
    use std::io::BufRead;
    use std::io::Read;
    use std::io::Write;
    use std::path::PathBuf;
    use std::process::Command;
    use std::process::Stdio;

    use mago_native::link::System;

    let source = b"<?php

class Made
{
    public function label(int $by): int
    {
        return $by;
    }

    public static function named(mixed $one): int
    {
        return (int) $one->label(6);
    }

    public static function run(int $n): int
    {
        (new Made())->label($n);
        return self::named(new Made());
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(7)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Made.php", source)], b"Made", b"run", 1)?;
    // A web program's start gives no value.
    let start = Function {
        returns: None,
        body: vec![Statement::Evaluate(call), Statement::Return(None)],
        ..printing(Expression::Int(0))
    };
    functions.insert(0, start);
    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    let settings = br#"{"listen": "127.0.0.1:0", "max-request-body-size": 1024, "max-request-headers-total-size": 8192,
        "max-request-header-count": 100, "max-request-line-size": 4096, "keep-alive-timeout": 5,
        "request-headers-timeout": 5, "min-request-body-data-rate": 240, "min-response-data-rate": 240,
        "request-timeout": null, "shutdown-timeout": 5, "heap-hard-limit": null, "known-proxies": [],
        "known-networks": [], "forward-limit": 1, "certificate": null}"#;

    let libraries = PathBuf::from(std::env::var("SHARP_SYSTEM_LIBRARIES")?);
    let system = if cfg!(target_os = "macos") { System::MacOs { sdk: libraries } } else { System::Musl { libraries } };
    let folder = tempfile::tempdir()?;
    let object = folder.path().join("program.o");
    let executable = folder.path().join("program");
    let archive = PathBuf::from(std::env::var("SHARP_WEB_ARCHIVE")?);
    let ending = mago_native::llvm::write_web_object(&program, settings, &archive, &object)?;
    mago_native::link::link(&object, &archive, ending, &[], &system, &executable)?;

    let mut server = mago_database::process::spawn(Command::new(&executable).stdout(Stdio::piped()))?;
    let mut said = std::io::BufReader::new(server.stdout.take().ok_or("the server has no output")?);
    let mut listening = String::new();
    said.read_line(&mut listening)?;
    let address = listening.split_whitespace().last().ok_or("the server named no address")?;
    let address = address.trim_start_matches("http://").trim_end_matches('/');
    let mut connection = std::net::TcpStream::connect(address)?;
    connection.set_read_timeout(Some(std::time::Duration::from_secs(10)))?;
    connection.write_all(b"GET / HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")?;
    let mut answer = String::new();
    connection.read_to_string(&mut answer)?;
    server.kill()?;
    server.wait()?;

    assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");

    Ok(())
}

/// PHP 8.5 gives these but for `, called in <file> on line 1` and `in <file> on line 1`, which hold lines.
#[cfg(feature = "llvm")]
#[test]
fn compiled_php_checks_the_arguments_a_text_passes() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Shop
{
    public static function f(int $a): int
    {
        return $a;
    }

    public static function g(int $a, int $b = 7, string $c = 'x'): string
    {
        return $a . ' ' . $b . ' ' . $c;
    }

    public function h(?string $name = 'none', int|float $n = 2): string
    {
        return $name . ' ' . $n;
    }
}

class Made
{
    public static function run(string $view): int
    {
        $shop = new Shop();
        require $view;
        return 0;
    }
}
";
    let text = "<?php
echo Shop::g(1), ';', Shop::g('2', 3), ';', Shop::g(4, 5, 'y', 'dropped'), ';', $shop->h(), ';', $shop->h(null, 1.5), ';';
foreach (['x', 'none', 'array'] as $call) {
    try {
        if ($call === 'x') {
            Shop::f('x');
        }
        if ($call === 'none') {
            Shop::f();
        }
        Shop::g(1, []);
    } catch (ArgumentCountError $e) {
        echo $e->getMessage(), ';';
    } catch (TypeError $e) {
        echo $e->getMessage(), ';';
    }
}
echo PHP_EOL;
";
    let folder = tempfile::tempdir()?;
    let view = folder.path().join("view.php");
    std::fs::write(&view, text)?;
    let path = view.as_os_str().as_encoded_bytes().to_vec();
    let call = Expression::Call(FunctionId(1), vec![Expression::Text(path)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Made.php", source)], b"Made", b"run", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    let said = concat!(
        "1 7 x;2 3 x;4 5 y;none 2; 1.5;",
        "Shop::f(): Argument #1 ($a) must be of type int, string given;",
        "Too few arguments to function Shop::f(), 0 passed and exactly 1 expected;",
        "Shop::g(): Argument #2 ($b) must be of type int, array given;\n0\n",
    );
    assert_eq!(compiled(&program)?, said);

    Ok(())
}

/// PHP 8.5 gives these.
#[cfg(feature = "llvm")]
#[test]
fn a_call_of_php_s_function_is_checked_as_php_checks_it() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Made
{
    public static function run(string $view): int
    {
        require $view;
        return 0;
    }
}
";
    let text = "<?php
try {
    strlen();
} catch (TypeError $e) {
    echo $e->getMessage(), ';';
}
try {
    strlen('a', 'b');
} catch (TypeError $e) {
    echo $e->getMessage(), ';';
}
try {
    str_repeat('a');
} catch (TypeError $e) {
    echo $e->getMessage(), ';';
}
try {
    strlen([]);
} catch (TypeError $e) {
    echo $e->getMessage(), ';';
}
try {
    str_repeat('a', 'b');
} catch (TypeError $e) {
    echo $e->getMessage(), ';';
}
try {
    array_values(1);
} catch (TypeError $e) {
    echo $e->getMessage(), ';';
}
echo strlen(null), str_repeat('a', '2'), print_r([1], true), count(range('a', 'c')), PHP_EOL;
function odd($n) {
    return $n % 2 == 1;
}
echo implode(',', array_filter([1, 2, 3], 'odd')), ';', array_any([2, 4], 'odd') ? 'any' : 'none', ';';
echo implode(',', array_diff([1, 2, 3], [2])), ';', str_pad('a', 3, '-'), ';', dirname('/a/b/c'), ';', hexdec('ff');
echo ';', strstr('name@host', '@'), ';', stripos('abc', 'z') === false ? 'no' : 'yes', PHP_EOL;
echo count(array_flip([1.5]));
error_reporting(0);
echo count(array_flip([1.5])), PHP_EOL;
ob_start();
echo strrev('olleh');
echo ':', ob_get_clean(), ':', implode(',', unserialize('a:2:{i:0;i:4;i:1;i:5;}')), PHP_EOL;
assert(true);
try {
    assert(false, 'broken');
} catch (AssertionError $e) {
    echo $e->getMessage(), PHP_EOL;
}
";
    let folder = tempfile::tempdir()?;
    let view = folder.path().join("view.php");
    std::fs::write(&view, text)?;
    let path = view.as_os_str().as_encoded_bytes().to_vec();
    let call = Expression::Call(FunctionId(1), vec![Expression::Text(path)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Made.php", source)], b"Made", b"run", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    let said = format!(
        concat!(
            "strlen() expects exactly 1 argument, 0 given;",
            "strlen() expects exactly 1 argument, 2 given;",
            "str_repeat() expects exactly 2 arguments, 1 given;",
            "strlen(): Argument #1 ($string) must be of type string, array given;",
            "str_repeat(): Argument #2 ($times) must be of type int, string given;",
            "array_values(): Argument #1 ($array) must be of type array, int given;",
            "\nDeprecated: strlen(): Passing null to parameter #1 ($string) of type string is deprecated in {0} on line 32\n",
            "0aaArray\n(\n    [0] => 1\n)\n3\n",
            "1,3;none;1,3;a--;/a/b;255;@host;no\n",
            "\nWarning: array_flip(): Can only flip string and integer values, entry skipped in {0} on line 39\n",
            "00\nhello::4,5\nbroken\n0\n",
        ),
        view.canonicalize()?.display()
    );
    assert_eq!(compiled(&program)?, said);

    Ok(())
}

/// PHP 8.5 prints these.
#[cfg(feature = "llvm")]
#[test]
fn a_text_s_handlers_take_its_errors_and_the_exception_no_code_catches() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Made
{
    public static function run(string $view): int
    {
        require $view;
        return 0;
    }
}
";
    let text = "<?php
function h($no, $msg, $file, $line) { echo 'H(', $no, ',', $msg, ',', $line, ')'; return $no !== 2; }
function g($a, $b, $c, $d) { echo 'G(4)'; }
function inside($no, $msg) { echo '[in:', $msg, ']'; trigger_error('again'); echo '[out]'; }
function e($x) { echo 'E(', $x->getMessage(), ')'; }
var_dump(set_error_handler('h'));
array_flip([1.5]);
trigger_error(\"plain\");
trigger_error(\"warned\", E_USER_WARNING);
error_reporting(0);
trigger_error(\"silent\");
error_reporting(E_ALL);
var_dump(set_error_handler('g', E_USER_WARNING));
trigger_error(\"filtered\");
trigger_error(\"kept\", E_USER_WARNING);
var_dump(restore_error_handler(), get_error_handler());
set_error_handler(null);
trigger_error(\"none\");
trigger_error(\"dep\", E_USER_DEPRECATED);
var_dump(user_error(\"u\", E_USER_WARNING));
set_error_handler('inside');
trigger_error(\"first\");
try { trigger_error(\"x\", 3); } catch (ValueError $v) { echo $v->getMessage(), \"\\n\"; }
var_dump(set_exception_handler('e'), set_exception_handler('e'), restore_exception_handler(), get_exception_handler());
throw new Exception(\"boom\");
";
    let folder = tempfile::tempdir()?;
    let view = folder.path().join("view.php");
    std::fs::write(&view, text)?;
    let path = view.as_os_str().as_encoded_bytes().to_vec();
    let call = Expression::Call(FunctionId(1), vec![Expression::Text(path)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Made.php", source)], b"Made", b"run", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    let path = view.canonicalize()?.display().to_string();
    let said = [
        "NULL\n",
        "H(2,array_flip(): Can only flip string and integer values, entry skipped,7)\nWarning: array_flip(): Can only flip string and integer values, entry skipped in {path} on line 7\n",
        "H(1024,plain,8)H(512,warned,9)H(1024,silent,11)string(1) \"h\"\n",
        "\nNotice: filtered in {path} on line 14\n",
        "G(4)bool(true)\nstring(1) \"h\"\n",
        "\nNotice: none in {path} on line 18\n",
        "\nDeprecated: dep in {path} on line 19\n",
        "\nWarning: u in {path} on line 20\nbool(true)\n",
        "[in:first]\nNotice: again in {path} on line 4\n[out]",
        "trigger_error(): Argument #2 ($error_level) must be one of E_USER_ERROR, E_USER_WARNING, E_USER_NOTICE, or E_USER_DEPRECATED\n",
        "NULL\nstring(1) \"e\"\nbool(true)\nstring(1) \"e\"\n",
        "E(boom)",
    ];
    assert_eq!(compiled(&program)?, said.concat().replace("{path}", &path));

    Ok(())
}

/// PHP 8.5 prints this line.
#[cfg(feature = "llvm")]
#[test]
fn a_text_s_loaders_are_asked_for_a_class_it_lacks() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Made
{
    public static function run(string $view): int
    {
        require $view;
        return 0;
    }
}
";
    let text = "<?php
function load($name) {
    echo 'load:', $name, ';';
}
function second($name) {
    echo 'second:', $name, ';';
}
spl_autoload_register('load');
spl_autoload_register('second', true, true);
spl_autoload_register('load');
echo count(spl_autoload_functions()), ';';
echo class_exists('Foo\\Bar') ? 'yes' : 'no', ';';
echo class_exists('Quiet', false) ? 'yes' : 'no', ';';
try {
    new Missing();
} catch (Error $e) {
    echo $e->getMessage(), ';';
}
echo spl_autoload_unregister('second') ? 'gone' : 'kept', ';';
spl_autoload_call('Last');
echo PHP_EOL;
";
    let folder = tempfile::tempdir()?;
    let view = folder.path().join("view.php");
    std::fs::write(&view, text)?;
    let path = view.as_os_str().as_encoded_bytes().to_vec();
    let call = Expression::Call(FunctionId(1), vec![Expression::Text(path)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Made.php", source)], b"Made", b"run", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    let said = concat!(
        "2;second:Foo\\Bar;load:Foo\\Bar;no;no;",
        "second:Missing;load:Missing;Class \"Missing\" not found;gone;load:Last;\n0\n",
    );
    assert_eq!(compiled(&program)?, said);

    Ok(())
}

/// PHP 8.5 writes the buffer its script leaves open once the shutdown functions have written into it.
#[cfg(feature = "llvm")]
#[test]
fn a_program_that_ends_runs_its_shutdown_functions() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Made
{
    public static function run(string $view): int
    {
        require $view;
        return 0;
    }
}
";
    let text = "<?php
function last($word) {
    echo $word, ';';
}
function first() {
    echo 'first;';
    register_shutdown_function('last', 'added');
}
register_shutdown_function('first');
register_shutdown_function('last', 'second');
ob_start();
echo 'held;';
";
    let folder = tempfile::tempdir()?;
    let view = folder.path().join("view.php");
    std::fs::write(&view, text)?;
    let path = view.as_os_str().as_encoded_bytes().to_vec();
    let call = Expression::Call(FunctionId(1), vec![Expression::Text(path)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Made.php", source)], b"Made", b"run", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "held;0\nfirst;second;added;");

    Ok(())
}

/// PHP 8.5 prints these.
#[cfg(feature = "llvm")]
#[test]
fn a_text_reads_and_writes_streams_as_php_does() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Made
{
    public static function run(string $view): int
    {
        require $view;
        return 0;
    }
}
";
    let text = "<?php
$path = __DIR__ . '/held.txt';
$w = fopen($path, 'w');
echo is_resource($w) ? 'open' : 'none', ';', fwrite($w, \"one\\ntwo\\n\"), ';', fputs($w, 'three', 3), ';';
echo fclose($w) ? 'closed' : 'kept', ';', is_resource($w) ? 'open' : 'none', ';';
$r = fopen($path, 'r');
echo fgets($r), fread($r, 3), ';', feof($r) ? 'end' : 'more', ';', stream_get_contents($r), ';', feof($r) ? 'end' : 'more', ';';
echo var_export(fgets($r), true), ';';
echo rewind($r) ? 'back' : 'stuck', ';', fgets($r);
echo var_export(fwrite($r, 'no'), true), \"\\n\";
fclose($r);
$a = fopen($path, 'a+');
fwrite($a, '!');
rewind($a);
echo fgets($a);
$p = fopen($path, 'r+');
echo fgets($p);
fwrite($p, 'TWO');
rewind($p);
echo stream_get_contents($p), \"\\n\";
echo var_export(fopen($path, 'x'), true), var_export(fopen('/nope/x', 'r'), true), var_export(fopen($path, 'q'), true), \"\\n\";
$m = fopen('php://memory', 'w+');
fwrite($m, 'mem');
rewind($m);
echo fread($m, 100), ';', fflush($m) ? 'ok' : 'no', \"\\n\";
$t = tmpfile();
fwrite($t, 'tmp');
rewind($t);
echo fread($t, 100), \"\\n\";
fclose($t);
try { fread($t, 1); } catch (TypeError $e) { echo $e->getMessage(), \"\\n\"; }
try { fread(1, 1); } catch (TypeError $e) { echo $e->getMessage(), \"\\n\"; }
try { fread($m, 0); } catch (ValueError $e) { echo $e->getMessage(), \"\\n\"; }
";
    let folder = tempfile::tempdir()?;
    let view = folder.path().join("view.php");
    std::fs::write(&view, text)?;
    let path = view.as_os_str().as_encoded_bytes().to_vec();
    let call = Expression::Call(FunctionId(1), vec![Expression::Text(path)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Made.php", source)], b"Made", b"run", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    let view = view.canonicalize()?;
    let folder = view.parent().ok_or("the view has a folder")?.display().to_string();
    let said = concat!(
        "open;8;3;closed;none;one\ntwo;more;\nthr;end;false;back;one\n",
        "\nNotice: fwrite(): Write of 2 bytes failed with errno=9 Bad file descriptor in {view} on line 10\n",
        "false\none\none\none\nTWO\nthr!\n",
        "\nWarning: fopen({folder}/held.txt): Failed to open stream: File exists in {view} on line 21\n",
        "false\nWarning: fopen(/nope/x): Failed to open stream: No such file or directory in {view} on line 21\n",
        "false\nWarning: fopen({folder}/held.txt): Failed to open stream: `q' is not a valid mode for fopen in {view} on line 21\n",
        "false\nmem;ok\ntmp\n",
        "fread(): Argument #1 ($stream) must be an open stream resource\n",
        "fread(): Argument #1 ($stream) must be of type resource, int given\n",
        "fread(): Argument #2 ($length) must be greater than 0\n0\n",
    );
    assert_eq!(compiled(&program)?, said.replace("{view}", &view.display().to_string()).replace("{folder}", &folder));

    Ok(())
}

/// PHP 8.5 prints these.
#[cfg(feature = "llvm")]
#[test]
fn a_text_reads_and_writes_json_as_php_does() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Made
{
    public static function run(string $view): int
    {
        require $view;
        return 0;
    }
}
";
    let text = "<?php
echo json_encode([1, 'a' => 2.5]), ';', json_last_error(), ';', json_last_error_msg(), \"\\n\";
var_export(json_encode(\"\\xff\"));
echo ';', json_last_error(), ';', json_last_error_msg(), \"\\n\";
var_export(json_decode('{\"a\":[1,true,null,\"x\"]}', true));
echo ';', json_last_error(), \"\\n\";
var_export(json_decode('[1,', true));
echo ';', json_last_error(), ';', json_last_error_msg(), \"\\n\";
var_export(json_decode('[[1]]', true, 1));
echo ';', json_last_error(), \"\\n\";
var_export(json_decode('[5]'));
echo \"\\n\";
var_export(json_decode('{\"b\":1}', null, 512, 1));
echo \"\\n\";
echo json_validate('{}') ? 'valid' : 'bad', ';', json_validate('{') ? 'valid' : 'bad', ';', json_last_error(), \"\\n\";
try { json_decode('nope', false, 512, 4194304); } catch (JsonException $e) { echo $e->getMessage(), ';', $e->getCode(), ';', json_last_error(), \"\\n\"; }
try { json_encode(\"\\xff\", 4194304); } catch (JsonException $e) { echo $e->getMessage(), ';', $e->getCode(), \"\\n\"; }
try { json_decode('1', true, 0); } catch (ValueError $e) { echo $e->getMessage(), \"\\n\"; }
try { json_validate('1', 0); } catch (ValueError $e) { echo $e->getMessage(), \"\\n\"; }
";
    let folder = tempfile::tempdir()?;
    let view = folder.path().join("view.php");
    std::fs::write(&view, text)?;
    let path = view.as_os_str().as_encoded_bytes().to_vec();
    let call = Expression::Call(FunctionId(1), vec![Expression::Text(path)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Made.php", source)], b"Made", b"run", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    let said = concat!(
        "{\"0\":1,\"a\":2.5};0;No error\n",
        "false;5;Malformed UTF-8 characters, possibly incorrectly encoded\n",
        "array (\n  'a' => \n  array (\n    0 => 1,\n    1 => true,\n    2 => NULL,\n    3 => 'x',\n  ),\n);0\n",
        "NULL;4;Syntax error\nNULL;1\narray (\n  0 => 5,\n)\narray (\n  'b' => 1,\n)\n",
        "valid;bad;4\nSyntax error;4;4\nMalformed UTF-8 characters, possibly incorrectly encoded;5\n",
        "json_decode(): Argument #3 ($depth) must be greater than 0\n",
        "json_validate(): Argument #2 ($depth) must be greater than 0\n0\n",
    );
    assert_eq!(compiled(&program)?, said);

    Ok(())
}

/// PHP 8.5 prints these.
#[cfg(feature = "llvm")]
#[test]
fn a_text_defines_and_reads_constants_as_php_does() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Made
{
    public static function run(string $view): int
    {
        require $view;
        return 0;
    }
}
";
    let text = "<?php
echo define('A', 1) ? 'yes' : 'no', ';';
echo define('A', 2) ? 'yes' : 'no', ';', constant('A'), constant('\\\\A');
echo defined('A') ? 'd' : 'u', defined('a') ? 'd' : 'u', defined('\\\\A') ? 'd' : 'u', ';';
define('Ns\\\\Sub\\\\Name', 'n');
echo constant('ns\\\\sub\\\\Name'), defined('NS\\\\SUB\\\\Name') ? 'd' : 'u', defined('Ns\\\\Sub\\\\name') ? 'd' : 'u', ';';
var_export([constant('true'), constant('NULL'), constant('PHP_INT_SIZE')]);
echo defined('False') ? 'd' : 'u', defined('null') ? 'd' : 'u', \"\\n\";
echo define('TRUE', 0) ? 'yes' : 'no', define('E_ALL', 0) ? 'yes' : 'no', \"\\n\";
try { constant('Missing'); } catch (Error $e) { echo $e->getMessage(), \"\\n\"; }
try { constant('\\\\Missing\\\\One'); } catch (Error $e) { echo $e->getMessage(), \"\\n\"; }
try { define('X::Y', 1); } catch (ValueError $e) { echo $e->getMessage(), \"\\n\"; }
echo define('B', 1, true) ? 'yes' : 'no', defined('b') ? 'd' : 'u', ';';
define('C', [1, 2]);
echo count(constant('C')), ';', define('', 1) ? 'yes' : 'no', defined('') ? 'd' : 'u', constant(''), ';';
echo fwrite(constant('STDOUT'), 'out;'), ';', is_resource(constant('STDERR')) ? 'r' : 'n', ';';
echo PHP_VERSION_ID > 80500 ? 'new' : 'old', ';', PREG_PATTERN_ORDER, ';', IMAGETYPE_PNG, ';', PHP_OS_FAMILY === constant('PHP_OS_FAMILY') ? 'same' : 'other', \"\\n\";
";
    let folder = tempfile::tempdir()?;
    let view = folder.path().join("view.php");
    std::fs::write(&view, text)?;
    let path = view.as_os_str().as_encoded_bytes().to_vec();
    let call = Expression::Call(FunctionId(1), vec![Expression::Text(path)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Made.php", source)], b"Made", b"run", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    let view = view.canonicalize()?.display().to_string();
    let said = concat!(
        "yes;\nWarning: Constant A already defined, this will be an error in PHP 9 in {view} on line 3\n",
        "no;11dud;ndu;array (\n  0 => true,\n  1 => NULL,\n  2 => 8,\n)dd\n",
        "\nWarning: Constant TRUE already defined, this will be an error in PHP 9 in {view} on line 9\n",
        "no\nWarning: Constant E_ALL already defined, this will be an error in PHP 9 in {view} on line 9\nno\n",
        "Undefined constant \"Missing\"\nUndefined constant \"Missing\\One\"\n",
        "define(): Argument #1 ($constant_name) cannot be a class constant\n",
        "\nWarning: define(): Argument #3 ($case_insensitive) is ignored since declaration of case-insensitive ",
        "constants is no longer supported in {view} on line 13\n",
        "yesu;2;yesd1;out;4;r;new;1;3;same\n0\n",
    );
    assert_eq!(compiled(&program)?, said.replace("{view}", &view));

    Ok(())
}

/// PHP 8.5 prints these.
#[cfg(feature = "llvm")]
#[test]
fn a_text_quotes_runs_and_aliases_as_php_does() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Made
{
    public static function run(string $view): int
    {
        require $view;
        return 0;
    }
}
";
    let text = "<?php
foreach ([\"\", \"a b\", \"it's\", \"\\xff\\xfe\", \"é\"] as $s) echo bin2hex(escapeshellarg($s)), ';';
try { escapeshellarg(\"a\\x00b\"); } catch (ValueError $e) { echo $e->getMessage(), \"\\n\"; }
echo sys_get_temp_dir() !== '' ? 't' : 'f', getmypid() > 0 ? 'p' : 'n', \"\\n\";
var_export([shell_exec(\"echo hi; echo there\"), shell_exec(\"true\")]);
try { shell_exec(\"\"); } catch (ValueError $e) { echo $e->getMessage(), \"\\n\"; }
function first($name) { echo 'load:', $name, ';'; }
spl_autoload_register('first');
echo class_alias('Nope', 'C') ? 'yes' : 'no', ';', class_alias('Error', 'Ns\\\\D') ? 'yes' : 'no', ';';
echo class_exists('\\\\ns\\\\d', false) ? 'yes' : 'no', ';', class_alias('Error', 'NS\\\\D') ? 'yes' : 'no', ';';
try { throw new \\Ns\\D('aliased'); } catch (\\Ns\\D $e) { echo $e->getMessage(), \"\\n\"; }
";
    let folder = tempfile::tempdir()?;
    let view = folder.path().join("view.php");
    std::fs::write(&view, text)?;
    let path = view.as_os_str().as_encoded_bytes().to_vec();
    let call = Expression::Call(FunctionId(1), vec![Expression::Text(path)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Made.php", source)], b"Made", b"run", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    let said = concat!(
        "2727;2761206227;276974275c27277327;2727;27c3a927;",
        "escapeshellarg(): Argument #1 ($arg) must not contain any null bytes\ntp\n",
        "array (\n  0 => 'hi\nthere\n',\n  1 => NULL,\n)shell_exec(): Argument #1 ($command) must not be empty\n",
        "load:Nope;\nWarning: Class \"Nope\" not found in {view} on line 9\nno;yes;yes;",
        "\nWarning: Cannot redeclare class NS\\D in {view} on line 10\nno;aliased\n0\n",
    );
    let view = view.canonicalize()?.display().to_string();
    assert_eq!(compiled(&program)?, said.replace("{view}", &view));

    Ok(())
}

/// PHP 8.5 prints these.
#[cfg(feature = "llvm")]
#[test]
fn a_function_calls_back_what_the_calling_class_reaches() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Made
{
    public static function run(string $view): int
    {
        require $view;
        return 0;
    }
}
";
    let text = "<?php
class Order {
    private const SECRET = 4;
    private function double($n) { return $n * 2; }
    public function rows() { return array_map([$this, 'double'], [1, 2]); }
}
$rows = (new Order())->rows();
echo $rows[0], $rows[1], \"\\n\";
try { array_map([new Order(), 'double'], [1]); } catch (Error $e) { echo 'refused', \"\\n\"; }
";
    let folder = tempfile::tempdir()?;
    let view = folder.path().join("view.php");
    std::fs::write(&view, text)?;
    let path = view.as_os_str().as_encoded_bytes().to_vec();
    let call = Expression::Call(FunctionId(1), vec![Expression::Text(path)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Made.php", source)], b"Made", b"run", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "24\nrefused\n0\n");

    Ok(())
}

/// PHP 8.5 prints these.
#[cfg(feature = "llvm")]
#[test]
fn a_callback_kept_for_later_is_reached_as_the_class_that_gave_it() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Made
{
    public static function run(string $view): int
    {
        require $view;
        return 0;
    }
}
";
    let text = "<?php
class App {
    public function boot() {
        spl_autoload_register([$this, 'load']);
        register_shutdown_function('self::bye');
    }
    private function load($name) { echo 'load:', $name, ';'; }
    private static function bye() { echo 'bye', \"\\n\"; }
}
class Other {
    public static function ask() {
        echo class_exists('Missing') ? 'yes' : 'no', ';';
        echo \"\\n\";
    }
}
(new App())->boot();
Other::ask();
";
    let folder = tempfile::tempdir()?;
    let view = folder.path().join("view.php");
    std::fs::write(&view, text)?;
    let path = view.as_os_str().as_encoded_bytes().to_vec();
    let call = Expression::Call(FunctionId(1), vec![Expression::Text(path)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Made.php", source)], b"Made", b"run", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "load:Missing;no;\n0\nbye\n");

    Ok(())
}

/// PHP 8.5 prints these.
#[cfg(feature = "llvm")]
#[test]
fn a_text_greps_converts_and_formats_as_php_does() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Made
{
    public static function run(string $view): int
    {
        require $view;
        return 0;
    }
}
";
    let text = "<?php
var_export(preg_grep(\"/a/\", [\"x\"=>\"ab\", 3=>\"c\", 4=>\"xa\"])); echo \"\\n\";
var_export(preg_grep(\"/(/\", [\"a\"])); echo \"\\n\";
echo sleep(0), \";\", usleep(1), base_convert(\"ff\", 16, 2), \";\", strlen(random_bytes(4)), \";\", random_int(5, 5), \";\";
echo is_int(hrtime(true)) ? \"i\" : \"n\", count(hrtime()), \";\", number_format(1234567.891, 2), \";\", number_format(0.5), \";\", number_format(1234.5, 1, \",\", \" \"), \"\\n\";
echo wordwrap(\"The quick brown fox\", 9, \"\\n\", false), \";\", levenshtein(\"kitten\", \"sitting\"), \";\", preg_quote(\"a.b*c#\", \"#\"), \";\", gethostname() !== \"\" ? \"h\" : \"n\", \"\\n\";
var_export(array_column([[\"id\"=>2,\"n\"=>\"a\"],[\"id\"=>5,\"n\"=>\"b\"]], \"n\", \"id\")); echo \"\\n\";
echo var_export(realpath(\"/nonexistent\"), true), \";\", realpath(\"/tmp/../tmp\") !== false ? \"r\" : \"f\", \"\\n\";
try { base_convert(\"1\", 1, 2); } catch (ValueError $e) { echo $e->getMessage(), \"\\n\"; }
try { sleep(-1); } catch (ValueError $e) { echo $e->getMessage(), \"\\n\"; }
try { random_int(2, 1); } catch (ValueError $e) { echo $e->getMessage(), \"\\n\"; }
try { random_bytes(0); } catch (ValueError $e) { echo $e->getMessage(), \"\\n\"; }
";
    let folder = tempfile::tempdir()?;
    let view = folder.path().join("view.php");
    std::fs::write(&view, text)?;
    let path = view.as_os_str().as_encoded_bytes().to_vec();
    let call = Expression::Call(FunctionId(1), vec![Expression::Text(path)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Made.php", source)], b"Made", b"run", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    let view = view.canonicalize()?.display().to_string();
    let said = concat!(
        "array (\n  'x' => 'ab',\n  4 => 'xa',\n)\n",
        "\nWarning: preg_grep(): Compilation failed: missing closing parenthesis at offset 1 in {view} on line 3\n",
        "false\n0;11111111;4;5;i2;1,234,567.89;1;1 234,5\nThe quick\nbrown fox;3;a\\.b\\*c\\#;h\n",
        "array (\n  2 => 'a',\n  5 => 'b',\n)\nfalse;r\n",
        "base_convert(): Argument #2 ($from_base) must be between 2 and 36 (inclusive)\n",
        "sleep(): Argument #1 ($seconds) must be greater than or equal to 0\n",
        "random_int(): Argument #1 ($min) must be less than or equal to argument #2 ($max)\n",
        "random_bytes(): Argument #1 ($length) must be greater than 0\n0\n",
    );
    assert_eq!(compiled(&program)?, said.replace("{view}", &view));

    Ok(())
}

/// PHP 8.5 prints these.
#[cfg(feature = "llvm")]
#[test]
fn a_text_asks_about_its_classes_as_php_does() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Made
{
    public static function run(string $view): int
    {
        require $view;
        return 0;
    }
}
";
    let text = "<?php
class Base {
    public $a = 1;
    protected $b = 2;
    private $c = 3;
    public function vars() { return array_keys(get_object_vars($this)); }
    public static function who() { return get_called_class(); }
    private function hidden() {}
    public function open() {}
    public function check() { return [is_callable([$this, 'hidden']), get_parent_class($this)]; }
}
class Child extends Base {}
$c = new Child();
var_export($c->vars()); echo \"\\n\";
var_export(array_keys(get_object_vars($c))); echo \"\\n\";
echo Base::who(), ';', get_parent_class($c), ';', get_parent_class('child'), ';';
var_export([get_parent_class(new Base()), method_exists($c, 'HIDDEN'), method_exists('Base', 'open'), method_exists('Nope', 'x'), method_exists($c, 'nope')]); echo \"\\n\";
var_export([is_callable('strlen'), is_callable('nope'), is_callable([$c, 'open']), is_callable([$c, 'hidden']), is_callable('Base::who'), is_callable('Base::open'), is_callable([$c, 'nope']), is_callable(1)]); echo \"\\n\";
var_export($c->check()); echo \"\\n\";
echo get_called_class(), \"\\n\";
try { get_parent_class('Nope'); } catch (TypeError $e) { echo $e->getMessage(), \"\\n\"; }
ob_start(); echo 'gone'; ob_clean(); echo 'kept'; ob_flush(); echo 'last'; $held = ob_get_flush(); echo ';', $held, \"\\n\";
";
    let folder = tempfile::tempdir()?;
    let view = folder.path().join("view.php");
    std::fs::write(&view, text)?;
    let path = view.as_os_str().as_encoded_bytes().to_vec();
    let call = Expression::Call(FunctionId(1), vec![Expression::Text(path)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Made.php", source)], b"Made", b"run", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(
        compiled(&program)?,
        "array (\n  0 => 'a',\n  1 => 'b',\n  2 => 'c',\n)\narray (\n  0 => 'a',\n)\nBase;Base;Base;array (\n  0 => false,\n  1 => true,\n  2 => true,\n  3 => false,\n  4 => false,\n)\narray (\n  0 => true,\n  1 => false,\n  2 => true,\n  3 => false,\n  4 => true,\n  5 => false,\n  6 => false,\n  7 => false,\n)\narray (\n  0 => true,\n  1 => 'Base',\n)\nMade\nget_parent_class(): Argument #1 ($object_or_class) must be an object or a valid class name, string given\nkeptlast;last\n0\n"
    );

    Ok(())
}

/// PHP 8.5 prints these.
#[cfg(feature = "llvm")]
#[test]
fn a_text_encodes_splits_and_copies_as_php_does() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Made
{
    public static function run(string $view): int
    {
        require $view;
        return 0;
    }
}
";
    let text = "<?php
echo bin2hex(pack(\"NC2\", 1, 2, 97)), \";\", strtr(\"Hi all, I said hello\", [\"Hi\" => \"Hello\", \"Hello\" => \"Hi\", \"hello\" => \"hi\"]), \";\", strtr(\"abc\", \"ab\", \"xy\"), \"\\n\";
var_export(strtr(\"abc\", [\"\" => \"x\", \"a\" => \"b\"])); echo \"\\n\";
echo round(1.955, 2), \";\", round(-2.5), \";\", round(5), \";\", base64_encode(\"hey\"), \";\", base64_decode(\"aGV5!!\"), \";\", var_export(base64_decode(\"aGV5!\", true), true), \"\\n\";
echo http_build_query([\"a\" => 1, \"b\" => [2, \"c d\"]]), \";\", substr_replace(\"Hello\", \"J\", 0, 1), \";\", htmlentities(\"<é'\\\"\"), \";\", html_entity_decode(\"&lt;&amp;&#039;&eacute;\"), \";\", htmlspecialchars_decode(\"&lt;a&gt;\"), \"\\n\";
var_export(array_diff_assoc([\"a\" => \"g\", \"b\" => \"x\", 0 => \"y\"], [\"a\" => \"g\"], [0 => \"y\"])); echo \"\\n\";
var_export(parse_url(\"http://u:p@h.example:81/p?q=1#f\")); echo \"\\n\";
var_export(parse_url(\"http://h/p\", PHP_URL_HOST)); echo \"\\n\";
echo strcspn(\"abcd\", \"cd\"), strspn(\"aabc\", \"a\"), substr_count(\"hello hello\", \"ll\"), \";\", version_compare(\"1.0\", \"1.1\"), var_export(version_compare(\"2\", \"1\", \"gt\"), true), \";\", strpbrk(\"This is\", \"st\"), \";\", urldecode(\"a+b%21\"), rawurldecode(\"a+b%21\"), \";\", round(atan2(1, 1), 4), var_export(is_infinite(INF), true), \"\\n\";
var_export(str_getcsv('a,\"b c\",', \",\", '\"', \"\")); echo \"\\n\";
var_export(array_fill_keys([\"a\", 5], 0)); echo \"\\n\";
$t = tempnam(sys_get_temp_dir(), \"zz\"); var_export([is_writable($t), is_readable($t), is_writeable($t), copy($t, $t . \"c\")]); echo \"\\n\"; unlink($t); unlink($t . \"c\");
var_export(copy(\"/nonexistent\", \"/tmp/never\")); echo \"\\n\";
try { version_compare(\"1\", \"2\", \"no\"); } catch (ValueError $e) { echo $e->getMessage(), \"\\n\"; }
";
    let folder = tempfile::tempdir()?;
    let view = folder.path().join("view.php");
    std::fs::write(&view, text)?;
    let path = view.as_os_str().as_encoded_bytes().to_vec();
    let call = Expression::Call(FunctionId(1), vec![Expression::Text(path)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Made.php", source)], b"Made", b"run", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    let view = view.canonicalize()?.display().to_string();
    let said = "000000010261;Hello all, I said hi;xyc\n\nWarning: strtr(): Ignoring replacement of empty string in {view} on line 3\n'bbc'\n1.96;-3;5;aGV5;hey;false\na=1&b%5B0%5D=2&b%5B1%5D=c+d;Jello;&lt;&eacute;&#039;&quot;;<&'é;<a>\narray (\n  'b' => 'x',\n)\narray (\n  'scheme' => 'http',\n  'host' => 'h.example',\n  'port' => 81,\n  'user' => 'u',\n  'pass' => 'p',\n  'path' => '/p',\n  'query' => 'q=1',\n  'fragment' => 'f',\n)\n'h'\n222;-1true;s is;a b!a+b!;0.7854true\narray (\n  0 => 'a',\n  1 => 'b c',\n  2 => '',\n)\narray (\n  'a' => 0,\n  5 => 0,\n)\narray (\n  0 => true,\n  1 => true,\n  2 => true,\n  3 => true,\n)\n\nWarning: copy(/nonexistent): Failed to open stream: No such file or directory in {view} on line 13\nfalse\nversion_compare(): Argument #3 ($operator) must be a valid comparison operator\n0\n";
    assert_eq!(compiled(&program)?, said.replace("{view}", &view));

    Ok(())
}

/// PHP 8.5 prints these.
#[cfg(feature = "llvm")]
#[test]
fn a_text_dumps_and_stores_its_objects_as_php_does() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Made
{
    public static function run(string $view): int
    {
        require $view;
        return 0;
    }
}
";
    let text = "<?php
class Held { public $a = 1; protected $b = [2.5, \"x\"]; private $c = null; public $o = null; }
class Shown { private $secret = 1; public function __debugInfo() { return [\"seen\" => 2]; } }
class Stored { public $a = 1; protected $b = 2; private $c = 3; public function __serialize() { return [\"k\" => $this->a]; } public function __unserialize(array $d) {} }
class Slept { public $a = 1; protected $b = 2; private $c = 3; public function __sleep() { return [\"c\", \"a\"]; } }
$h = new Held(); $h->o = new Held();
var_dump($h); print_r($h); echo \"\\n\"; var_export($h); echo \"\\n\"; echo str_replace(\"\\0\", \"~\", serialize($h)), \"\\n\";
var_export([$h->o]); echo \"\\n\"; var_dump([$h->o]);
var_dump(new Shown()); print_r(new Shown()); echo \"\\n\"; var_export(new Shown()); echo \"\\n\";
echo serialize(new Stored()), \"\\n\", str_replace(\"\\0\", \"~\", serialize(new Slept())), \"\\n\";
$s = new stdClass(); $s->x = 1; var_dump($s); echo serialize([$s, $s, 5, $s]), \"\\n\"; echo serialize([1, [2], $h->o, $h->o]) === \"\" ? \"\" : str_replace(\"\\0\", \"~\", serialize([1, [2], $s, $s])), \"\\n\";
$s->self = $s; var_dump($s); print_r($s); echo \"\\n\"; echo serialize($s), \"\\n\";
function make() { $t = new stdClass(); return spl_object_id($t); }
echo make() === make() ? \"same\" : \"other\", \";\", spl_object_id($h) < spl_object_id($h->o) ? \"lt\" : \"ge\", \";\", strlen(spl_object_hash($h)), \"\\n\";
class Forgetful { public $a = 1; public function __sleep() { return [\"a\", \"gone\"]; } }
echo serialize(new Forgetful()), \"\\n\";
try { serialize(function () {}); } catch (Exception $e) { echo $e->getMessage(), \"\\n\"; }
";
    let folder = tempfile::tempdir()?;
    let view = folder.path().join("view.php");
    std::fs::write(&view, text)?;
    let path = view.as_os_str().as_encoded_bytes().to_vec();
    let call = Expression::Call(FunctionId(1), vec![Expression::Text(path)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Made.php", source)], b"Made", b"run", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    let said = "object(Held)#1 (4) {\n  [\"a\"]=>\n  int(1)\n  [\"b\":protected]=>\n  array(2) {\n    [0]=>\n    float(2.5)\n    [1]=>\n    string(1) \"x\"\n  }\n  [\"c\":\"Held\":private]=>\n  NULL\n  [\"o\"]=>\n  object(Held)#2 (4) {\n    [\"a\"]=>\n    int(1)\n    [\"b\":protected]=>\n    array(2) {\n      [0]=>\n      float(2.5)\n      [1]=>\n      string(1) \"x\"\n    }\n    [\"c\":\"Held\":private]=>\n    NULL\n    [\"o\"]=>\n    NULL\n  }\n}\nHeld Object\n(\n    [a] => 1\n    [b:protected] => Array\n        (\n            [0] => 2.5\n            [1] => x\n        )\n\n    [c:Held:private] => \n    [o] => Held Object\n        (\n            [a] => 1\n            [b:protected] => Array\n                (\n                    [0] => 2.5\n                    [1] => x\n                )\n\n            [c:Held:private] => \n            [o] => \n        )\n\n)\n\n\\Held::__set_state(array(\n   'a' => 1,\n   'b' => \n  array (\n    0 => 2.5,\n    1 => 'x',\n  ),\n   'c' => NULL,\n   'o' => \n  \\Held::__set_state(array(\n     'a' => 1,\n     'b' => \n    array (\n      0 => 2.5,\n      1 => 'x',\n    ),\n     'c' => NULL,\n     'o' => NULL,\n  )),\n))\nO:4:\"Held\":4:{s:1:\"a\";i:1;s:4:\"~*~b\";a:2:{i:0;d:2.5;i:1;s:1:\"x\";}s:7:\"~Held~c\";N;s:1:\"o\";O:4:\"Held\":4:{s:1:\"a\";i:1;s:4:\"~*~b\";a:2:{i:0;d:2.5;i:1;s:1:\"x\";}s:7:\"~Held~c\";N;s:1:\"o\";N;}}\narray (\n  0 => \n  \\Held::__set_state(array(\n     'a' => 1,\n     'b' => \n    array (\n      0 => 2.5,\n      1 => 'x',\n    ),\n     'c' => NULL,\n     'o' => NULL,\n  )),\n)\narray(1) {\n  [0]=>\n  object(Held)#2 (4) {\n    [\"a\"]=>\n    int(1)\n    [\"b\":protected]=>\n    array(2) {\n      [0]=>\n      float(2.5)\n      [1]=>\n      string(1) \"x\"\n    }\n    [\"c\":\"Held\":private]=>\n    NULL\n    [\"o\"]=>\n    NULL\n  }\n}\nobject(Shown)#3 (1) {\n  [\"seen\"]=>\n  int(2)\n}\nShown Object\n(\n    [seen] => 2\n)\n\n\\Shown::__set_state(array(\n   'secret' => 1,\n))\nO:6:\"Stored\":1:{s:1:\"k\";i:1;}\nO:5:\"Slept\":2:{s:8:\"~Slept~c\";i:3;s:1:\"a\";i:1;}\nobject(stdClass)#3 (1) {\n  [\"x\"]=>\n  int(1)\n}\na:4:{i:0;O:8:\"stdClass\":1:{s:1:\"x\";i:1;}i:1;r:2;i:2;i:5;i:3;r:2;}\na:4:{i:0;i:1;i:1;a:1:{i:0;i:2;}i:2;O:8:\"stdClass\":1:{s:1:\"x\";i:1;}i:3;r:5;}\nobject(stdClass)#3 (2) {\n  [\"x\"]=>\n  int(1)\n  [\"self\"]=>\n  *RECURSION*\n}\nstdClass Object\n(\n    [x] => 1\n    [self] => stdClass Object\n *RECURSION*\n)\n\nO:8:\"stdClass\":2:{s:1:\"x\";i:1;s:4:\"self\";r:1;}\nsame;lt;32\n\nWarning: serialize(): \"gone\" returned as member variable from __sleep() but does not exist in {view} on line 16\nO:9:\"Forgetful\":1:{s:1:\"a\";i:1;}\nSerialization of 'Closure' is not allowed\n0\n";
    let view = view.canonicalize()?.display().to_string();
    assert_eq!(compiled(&program)?, said.replace("{view}", &view));

    Ok(())
}

/// PHP 8.5 prints these.
#[cfg(feature = "llvm")]
#[test]
fn a_text_calls_the_functions_that_write_their_arguments() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Made
{
    public static function run(string $view): int
    {
        require $view;
        return 0;
    }
}
";
    let text = r#"<?php
$rows = [3, 1, 2];
var_dump(sort($rows));
echo implode(",", $rows), "\n";
rsort($rows);
echo implode(",", $rows), "\n";
$map = ['b' => 2, 'a' => 1, 'c' => 3];
asort($map); echo json_encode($map), "\n";
arsort($map); echo json_encode($map), "\n";
ksort($map); echo json_encode($map), "\n";
krsort($map); echo json_encode($map), "\n";
uasort($map, function ($a, $b) { return $a - $b; }); echo json_encode($map), "\n";
uksort($map, 'strcmp'); echo json_encode($map), "\n";
usort($map, function ($a, $b) { return $b - $a; }); echo json_encode($map), "\n";
$files = ['img10', 'img2', 'IMG1'];
natsort($files); echo json_encode($files), "\n";
natcasesort($files); echo json_encode($files), "\n";
mt_srand(7); $deck = [1, 2, 3, 4, 5]; shuffle($deck); echo implode($deck), "\n";
$stack = [1];
echo array_push($stack, 2, 3), " ", array_pop($stack), " ", array_unshift($stack, 0), " ", array_shift($stack), "\n";
$stack = array_pop($stack);
var_dump($stack);
$list = [1, 2, 3, 4];
$cut = array_splice($list, 1, 2, ['a', 'b', 'c']);
echo json_encode($cut), json_encode($list), "\n";
$held = ['in' => [2, 1]];
sort($held['in']); array_push($held['in'], 9); echo json_encode($held), "\n";
echo preg_match('/(?<word>[a-z]+)(\d)?/', "12 abc", $found), " ", json_encode($found), "\n";
echo preg_match('/(a)(x)?(c)/', "zac", $found, PREG_OFFSET_CAPTURE), " ", json_encode($found), "\n";
echo preg_match('/(a)(x)?/', "a", $found, PREG_UNMATCHED_AS_NULL), " ", json_encode($found), "\n";
echo preg_match('/q/', "abc", $none), " ", json_encode($none), "\n";
echo preg_match('/b/', "abc"), "\n";
echo preg_match_all('/(?<d>\d)([a-z])?/', "1a 2 3c", $all), " ", json_encode($all), "\n";
echo preg_match_all('/\d/', "1a 2", $all, PREG_SET_ORDER), " ", json_encode($all), "\n";
echo preg_match_all('/(z)/', "abc", $all), " ", json_encode($all), "\n";
echo str_replace('a', 'o', "banana", $count), " $count\n";
echo str_replace('a', 'o', "banana"), "\n";
echo json_encode(array_map(null, [1, 2, 3], ['a' => 4])), "\n";
echo json_encode(array_map(function ($a, $b) { return $a . $b; }, ['x' => 'p', 'y' => 'q'], [1])), "\n";
try { array_map(null, [1], 2); } catch (TypeError $e) { echo $e->getMessage(), "\n"; }
$value = "12px"; settype($value, "integer"); var_dump($value);
try { $text = "x"; array_push($text, 1); } catch (TypeError $e) { echo $e->getMessage(), "\n"; } var_dump($text);
try { settype($value, "nope"); } catch (ValueError $e) { echo $e->getMessage(), "\n"; }
"#;
    let folder = tempfile::tempdir()?;
    let view = folder.path().join("view.php");
    std::fs::write(&view, text)?;
    let path = view.as_os_str().as_encoded_bytes().to_vec();
    let call = Expression::Call(FunctionId(1), vec![Expression::Text(path)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Made.php", source)], b"Made", b"run", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    let said = "bool(true)\n1,2,3\n3,2,1\n{\"a\":1,\"b\":2,\"c\":3}\n{\"c\":3,\"b\":2,\"a\":1}\n{\"a\":1,\"b\":2,\"c\":3}\n{\"c\":3,\"b\":2,\"a\":1}\n{\"a\":1,\"b\":2,\"c\":3}\n{\"a\":1,\"b\":2,\"c\":3}\n[3,2,1]\n{\"2\":\"IMG1\",\"1\":\"img2\",\"0\":\"img10\"}\n{\"2\":\"IMG1\",\"1\":\"img2\",\"0\":\"img10\"}\n34251\n3 3 3 0\nint(2)\n[2,3][1,\"a\",\"b\",\"c\",4]\n{\"in\":[1,2,9]}\n1 {\"0\":\"abc\",\"word\":\"abc\",\"1\":\"abc\"}\n1 [[\"ac\",1],[\"a\",1],[\"\",-1],[\"c\",2]]\n1 [\"a\",\"a\",null]\n0 []\n1\n3 {\"0\":[\"1a\",\"2\",\"3c\"],\"d\":[\"1\",\"2\",\"3\"],\"1\":[\"1\",\"2\",\"3\"],\"2\":[\"a\",\"\",\"c\"]}\n2 [[\"1\"],[\"2\"]]\n0 [[],[]]\nbonono 3\nbonono\n[[1,4],[2,null],[3,null]]\n[\"p1\",\"q\"]\narray_map(): Argument #3 must be of type array, int given\nint(12)\narray_push(): Argument #1 ($array) must be of type array, string given\nstring(1) \"x\"\nsettype(): Argument #2 ($type) must be a valid type\n0\n";
    assert_eq!(compiled(&program)?, said);

    Ok(())
}

/// PHP 8.5 prints these.
#[cfg(feature = "llvm")]
#[test]
fn a_text_formats_as_php_does() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Made
{
    public static function run(string $view): int
    {
        require $view;
        return 0;
    }
}
";
    let text = r##"<?php
try { echo sprintf('%s|%5s|%-5s|%05s|%\'*6s|%.2s', "ab","ab","ab","ab","ab","abc"), "\n"; } catch (Throwable $e) { echo get_class($e), ": ", $e->getMessage(), "\n"; }
try { echo sprintf('%d|%5d|%-5d|%05d|%+d|%+05d|%-05d|%\'x5d', 42,42,42,-42,42,-7,-3,9), "\n"; } catch (Throwable $e) { echo get_class($e), ": ", $e->getMessage(), "\n"; }
try { echo sprintf('%u|%x|%X|%o|%b|%c%c', -1,255,255,8,5,65,322), "\n"; } catch (Throwable $e) { echo get_class($e), ": ", $e->getMessage(), "\n"; }
try { echo sprintf('%10x|%-10b|%010X', -1,5,48879), "\n"; } catch (Throwable $e) { echo get_class($e), ": ", $e->getMessage(), "\n"; }
try { echo sprintf('%f|%.2f|%10.3f|%-10.1f|%010.2f|%+.1f|%F', 3.14159,2.345,-3.5,1.05,-1.5,2.0,1e20), "\n"; } catch (Throwable $e) { echo get_class($e), ": ", $e->getMessage(), "\n"; }
try { echo sprintf('%e|%.3E|%.0e|%e|%+e', 12345.678,0.000123,25,0,-1), "\n"; } catch (Throwable $e) { echo get_class($e), ": ", $e->getMessage(), "\n"; }
try { echo sprintf('%g|%g|%g|%g|%G|%.3g|%.20g|%h|%H', 0.00001,100000.0,1000000.0,-0.0,1.5e-10,3.14159,0.1,0.5,1e100), "\n"; } catch (Throwable $e) { echo get_class($e), ": ", $e->getMessage(), "\n"; }
try { echo sprintf('%.15F|%.53f|%f|%.3f|%e|%g|%s', 0.1,1.5,INF,-INF,NAN,INF,1.0E+25), "\n"; } catch (Throwable $e) { echo get_class($e), ": ", $e->getMessage(), "\n"; }
try { echo sprintf('%2$s %1$s %2$05d', "a","7"), "\n"; } catch (Throwable $e) { echo get_class($e), ": ", $e->getMessage(), "\n"; }
try { echo sprintf('%*d|%-*d|%.*f|%*.*f', 5,1,4,2,2,3.14159,8,3,2.5), "\n"; } catch (Throwable $e) { echo get_class($e), ": ", $e->getMessage(), "\n"; }
try { echo sprintf('%ld|%lf|%%|%x', 1,2), "\n"; } catch (Throwable $e) { echo get_class($e), ": ", $e->getMessage(), "\n"; }
try { echo sprintf('%d %d %f %d %s %s %d', "12abc",true,"3.5e2",null,false,1.5,[1]), "\n"; } catch (Throwable $e) { echo get_class($e), ": ", $e->getMessage(), "\n"; }
try { echo sprintf('%.1f|%.0f|%.0f|%.2f|%.15g', 0.05,0.5,1.5,1.005,0.1), "\n"; } catch (Throwable $e) { echo get_class($e), ": ", $e->getMessage(), "\n"; }
try { echo sprintf('[%-#3s]', "a"), "\n"; } catch (Throwable $e) { echo get_class($e), ": ", $e->getMessage(), "\n"; }
try { echo sprintf('%d %d', 1), "\n"; } catch (Throwable $e) { echo get_class($e), ": ", $e->getMessage(), "\n"; }
try { echo sprintf('%y', 1), "\n"; } catch (Throwable $e) { echo get_class($e), ": ", $e->getMessage(), "\n"; }
try { echo sprintf('%', 1), "\n"; } catch (Throwable $e) { echo get_class($e), ": ", $e->getMessage(), "\n"; }
try { echo sprintf('%0$d', 1), "\n"; } catch (Throwable $e) { echo get_class($e), ": ", $e->getMessage(), "\n"; }
try { echo sprintf('%*d', "a",1), "\n"; } catch (Throwable $e) { echo get_class($e), ": ", $e->getMessage(), "\n"; }
try { echo sprintf('%.*f', -1,1.5), "\n"; } catch (Throwable $e) { echo get_class($e), ": ", $e->getMessage(), "\n"; }
try { echo sprintf('%3$s', 1), "\n"; } catch (Throwable $e) { echo get_class($e), ": ", $e->getMessage(), "\n"; }
try { echo sprintf('%\'', 1), "\n"; } catch (Throwable $e) { echo get_class($e), ": ", $e->getMessage(), "\n"; }
try { echo sprintf('%99999999999d', 1), "\n"; } catch (Throwable $e) { echo get_class($e), ": ", $e->getMessage(), "\n"; }
try { echo sprintf('%.*g', -1,0.1), "\n"; } catch (Throwable $e) { echo get_class($e), ": ", $e->getMessage(), "\n"; }
echo sprintf("%+f|%+e|%+g|%10.2f|%-10F|%05f|%E|%G", INF, INF, INF, -INF, NAN, -INF, NAN, -INF), "\n";
try { echo vsprintf("%s %s", [1]); } catch (Throwable $e) { echo get_class($e), ": ", $e->getMessage(), "\n"; }
echo printf("%05.1f\n", 3), "\n";
"##;
    let folder = tempfile::tempdir()?;
    let view = folder.path().join("view.php");
    std::fs::write(&view, text)?;
    let path = view.as_os_str().as_encoded_bytes().to_vec();
    let call = Expression::Call(FunctionId(1), vec![Expression::Text(path)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Made.php", source)], b"Made", b"run", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    let said = "ab|   ab|ab   |000ab|****ab|ab\n42|   42|42   |-0042|+42|-0007|-3   |xxxx9\n18446744073709551615|ff|FF|10|101|AB\nffffffffffffffff|101       |000000BEEF\n3.141590|2.35|    -3.500|1.1       |-000001.50|+2.0|100000000000000000000.000000\n1.234568e+4|1.230E-4|2e+1|0.000000e+0|-1.000000e+0\n1.0e-5|100000|1.0e+6|-0|1.5E-10|3.14|0.10000000000000000555|0.5|1.0E+100\n0.100000000000000|1.50000000000000000000000000000000000000000000000000000|INF|-INF|NaN|INF|1.0E+25\n7 a 00007\n    1|2   |3.14|   2.500\nArgumentCountError: 4 arguments are required, 3 given\n12 1 350.000000 0  1.5 1\n0.1|0|2|1.00|0.1\nValueError: Unknown format specifier \"#\"\nArgumentCountError: 3 arguments are required, 2 given\nValueError: Unknown format specifier \"y\"\nValueError: Missing format specifier at end of string\nValueError: Argument number specifier must be greater than zero and less than 2147483647\nValueError: Width must be an integer\nValueError: Precision -1 is only supported for %g, %G, %h and %H\nArgumentCountError: 4 arguments are required, 2 given\nValueError: Missing padding character\nValueError: Width must be between 0 and 2147483647\n0.1\nINF|INF|INF|-INF|NaN|-INF|NaN|-INF\nValueError: The arguments array must contain 2 items, 1 given\n003.0\n6\n0\n";
    assert_eq!(compiled(&program)?, said);

    Ok(())
}

/// PHP 8.5 prints these.
#[cfg(feature = "llvm")]
#[test]
fn a_text_reads_a_directory_and_moves_in_a_stream() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Made
{
    public static function run(string $view): int
    {
        require $view;
        return 0;
    }
}
";
    let text = r##"<?php
$d = __DIR__ . '/dirt';
mkdir($d); file_put_contents("$d/b", "hello\nworld"); file_put_contents("$d/a", "");
var_dump(scandir($d), scandir($d, 1));
$h = opendir($d); $seen = [];
$e = readdir($h); while ($e !== false) { $seen[] = $e; $e = readdir($h); }
sort($seen); echo json_encode($seen), "\n";
rewinddir($h); var_dump(is_string(readdir($h))); closedir($h);
try { readdir($h); } catch (TypeError $e) { echo $e->getMessage(), "\n"; }
var_dump(opendir("$d/none"), scandir("$d/none"));
try { scandir(""); } catch (ValueError $e) { echo $e->getMessage(), "\n"; }
$f = fopen("$d/b", "r+");
var_dump(fgetc($f), ftell($f), fseek($f, 2, SEEK_CUR), ftell($f), fgetc($f), fseek($f, -5, SEEK_END), fgets($f), fseek($f, -1), ftell($f));
rewind($f); echo "[", fpassthru($f), "]\n";
var_dump(ftruncate($f, 4), ftell($f)); rewind($f); var_dump(fread($f, 100), fgetc($f));
try { ftruncate($f, -1); } catch (ValueError $e) { echo $e->getMessage(), "\n"; }
var_dump(fclose($f));
unlink("$d/a"); unlink("$d/b"); rmdir($d);
"##;
    let folder = tempfile::tempdir()?;
    let view = folder.path().join("view.php");
    std::fs::write(&view, text)?;
    let path = view.as_os_str().as_encoded_bytes().to_vec();
    let call = Expression::Call(FunctionId(1), vec![Expression::Text(path)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Made.php", source)], b"Made", b"run", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    let said = "array(4) {\n  [0]=>\n  string(1) \".\"\n  [1]=>\n  string(2) \"..\"\n  [2]=>\n  string(1) \"a\"\n  [3]=>\n  string(1) \"b\"\n}\narray(4) {\n  [0]=>\n  string(1) \"b\"\n  [1]=>\n  string(1) \"a\"\n  [2]=>\n  string(2) \"..\"\n  [3]=>\n  string(1) \".\"\n}\n[\".\",\"..\",\"a\",\"b\"]\nbool(true)\nreaddir(): Argument #1 ($dir_handle) must be an open stream resource\n\nWarning: opendir({folder}/dirt/none): Failed to open directory: No such file or directory in {view} on line 10\n\nWarning: scandir({folder}/dirt/none): Failed to open directory: No such file or directory in {view} on line 10\n\nWarning: scandir(): (errno 2): No such file or directory in {view} on line 10\nbool(false)\nbool(false)\nscandir(): Argument #1 ($directory) must not be empty\nstring(1) \"h\"\nint(1)\nint(0)\nint(3)\nstring(1) \"l\"\nint(0)\nstring(5) \"world\"\nint(-1)\nint(11)\n[hello\nworld11]\nbool(true)\nint(11)\nstring(4) \"hell\"\nbool(false)\nftruncate(): Argument #2 ($size) must be greater than or equal to 0\nbool(true)\n0\n";
    let view = view.canonicalize()?;
    let folder = view.parent().ok_or("no folder")?.display().to_string();
    let said = said.replace("{view}", &view.display().to_string()).replace("{folder}", &folder);
    assert_eq!(compiled(&program)?, said);

    Ok(())
}

/// PHP 8.5 prints these.
#[cfg(feature = "llvm")]
#[test]
fn a_text_packs_and_unpacks_as_php_does() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Made
{
    public static function run(string $view): int
    {
        require $view;
        return 0;
    }
}
";
    let text = r##"<?php
try { echo bin2hex(pack("a3A3Z3", "a", "b", "cdef")), "\n"; } catch (ValueError $e) { echo $e->getMessage(), "\n"; }
try { echo bin2hex(pack("a*A*Z*", "ab", "cd", "ef")), "\n"; } catch (ValueError $e) { echo $e->getMessage(), "\n"; }
try { echo bin2hex(pack("h3H3", "abc", "abc")), "\n"; } catch (ValueError $e) { echo $e->getMessage(), "\n"; }
try { echo bin2hex(pack("H*", "0g")), "\n"; } catch (ValueError $e) { echo $e->getMessage(), "\n"; }
try { echo bin2hex(pack("cCsSnv", -1, 255, -2, 65535, 258, 258)), "\n"; } catch (ValueError $e) { echo $e->getMessage(), "\n"; }
try { echo bin2hex(pack("iIlLNV", -1, 2, -3, 4, 5, 6)), "\n"; } catch (ValueError $e) { echo $e->getMessage(), "\n"; }
try { echo bin2hex(pack("qQJP", -1, 2, 3, 4)), "\n"; } catch (ValueError $e) { echo $e->getMessage(), "\n"; }
try { echo bin2hex(pack("fgGdeE", 1.5, 1.5, 1.5, -2.5, -2.5, -2.5)), "\n"; } catch (ValueError $e) { echo $e->getMessage(), "\n"; }
try { echo bin2hex(pack("x3a1", "z")), "\n"; } catch (ValueError $e) { echo $e->getMessage(), "\n"; }
try { echo bin2hex(pack("a4X2a1", "abcd", "Z")), "\n"; } catch (ValueError $e) { echo $e->getMessage(), "\n"; }
try { echo bin2hex(pack("C@4C", 1, 2)), "\n"; } catch (ValueError $e) { echo $e->getMessage(), "\n"; }
try { echo bin2hex(pack("C3X2@2", 1,2,3)), "\n"; } catch (ValueError $e) { echo $e->getMessage(), "\n"; }
try { echo bin2hex(pack("y", 1)), "\n"; } catch (ValueError $e) { echo $e->getMessage(), "\n"; }
try { echo bin2hex(pack("N")), "\n"; } catch (ValueError $e) { echo $e->getMessage(), "\n"; }
try { echo bin2hex(pack("a")), "\n"; } catch (ValueError $e) { echo $e->getMessage(), "\n"; }
try { echo bin2hex(pack("H5", "ab")), "\n"; } catch (ValueError $e) { echo $e->getMessage(), "\n"; }
try { echo bin2hex(pack("X")), "\n"; } catch (ValueError $e) { echo $e->getMessage(), "\n"; }
try { echo bin2hex(pack("C", 1, 2)), "\n"; } catch (ValueError $e) { echo $e->getMessage(), "\n"; }
$d = pack("nNa4H4c", 1, 2, "ab ", "beef", -3);
try { echo json_encode(unpack("nshort/Nlong/a4name/H4hex/clast", $d)), "\n"; } catch (ValueError $e) { echo $e->getMessage(), "\n"; }
try { echo json_encode(unpack("n/Nb", $d)), "\n"; } catch (ValueError $e) { echo $e->getMessage(), "\n"; }
try { echo json_encode(unpack("C*", "AB")), "\n"; } catch (ValueError $e) { echo $e->getMessage(), "\n"; }
try { echo json_encode(unpack("C2x/nrest", "abcd")), "\n"; } catch (ValueError $e) { echo $e->getMessage(), "\n"; }
try { echo json_encode(unpack("A*t", "hi  \0 ")), "\n"; } catch (ValueError $e) { echo $e->getMessage(), "\n"; }
try { echo json_encode(unpack("Z*z", "ab\0cd")), "\n"; } catch (ValueError $e) { echo $e->getMessage(), "\n"; }
try { echo json_encode(unpack("a2/a2", "abcd")), "\n"; } catch (ValueError $e) { echo $e->getMessage(), "\n"; }
try { echo json_encode(unpack("h*", "\x1f")), "\n"; } catch (ValueError $e) { echo $e->getMessage(), "\n"; }
try { echo json_encode(unpack("c2/x/C", "\xff\x01\x00\x05")), "\n"; } catch (ValueError $e) { echo $e->getMessage(), "\n"; }
try { echo json_encode(unpack("@2/a2", "abcd")), "\n"; } catch (ValueError $e) { echo $e->getMessage(), "\n"; }
try { echo json_encode(unpack("C/X/Cagain", "q")), "\n"; } catch (ValueError $e) { echo $e->getMessage(), "\n"; }
try { echo json_encode(unpack("N", "ab")), "\n"; } catch (ValueError $e) { echo $e->getMessage(), "\n"; }
try { echo json_encode(unpack("a5", "ab")), "\n"; } catch (ValueError $e) { echo $e->getMessage(), "\n"; }
try { echo json_encode(unpack("y", "ab")), "\n"; } catch (ValueError $e) { echo $e->getMessage(), "\n"; }
try { echo json_encode(unpack("x9", "ab")), "\n"; } catch (ValueError $e) { echo $e->getMessage(), "\n"; }
try { echo json_encode(unpack("n", "ab", 3)), "\n"; } catch (ValueError $e) { echo $e->getMessage(), "\n"; }
try { echo json_encode(unpack("n", "xab", 1)), "\n"; } catch (ValueError $e) { echo $e->getMessage(), "\n"; }
try { echo json_encode(unpack("f1f/gg/Ee", pack("fgE", 0.5, 2, 3))), "\n"; } catch (ValueError $e) { echo $e->getMessage(), "\n"; }
try { echo json_encode(unpack("s2v", pack("s2", -5, 6))), "\n"; } catch (ValueError $e) { echo $e->getMessage(), "\n"; }
try { echo json_encode(unpack("C1", "a")), "\n"; } catch (ValueError $e) { echo $e->getMessage(), "\n"; }
try { echo json_encode(unpack("C1k", "a")), "\n"; } catch (ValueError $e) { echo $e->getMessage(), "\n"; }
try { echo json_encode(unpack("C2k", "ab")), "\n"; } catch (ValueError $e) { echo $e->getMessage(), "\n"; }
try { echo json_encode(unpack("Cone/C*", "abc")), "\n"; } catch (ValueError $e) { echo $e->getMessage(), "\n"; }
"##;
    let folder = tempfile::tempdir()?;
    let view = folder.path().join("view.php");
    std::fs::write(&view, text)?;
    let path = view.as_os_str().as_encoded_bytes().to_vec();
    let call = Expression::Call(FunctionId(1), vec![Expression::Text(path)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Made.php", source)], b"Made", b"run", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    let said = "610000622020636400\n61626364656600\nba0cabc0\n\nWarning: pack(): Type H: illegal hex digit g in {view} on line 5\n00\nfffffeffffff01020201\nffffffff02000000fdffffff040000000000000506000000\nffffffffffffffff020000000000000000000000000000030400000000000000\n0000c03f0000c03f3fc0000000000000000004c000000000000004c0c004000000000000\n0000007a\n61625a\n0100000002\n0100\nType y: unknown format code\nType N: too few arguments\nType a: not enough arguments\n\nWarning: pack(): Type H: not enough characters in string in {view} on line 17\nab\n\nWarning: pack(): Type X: outside of string in {view} on line 18\n\n\nWarning: pack(): 1 arguments unused in {view} on line 19\n01\n{\"short\":1,\"long\":2,\"name\":\"ab \\u0000\",\"hex\":\"beef\",\"last\":-3}\n{\"1\":1,\"b\":2}\n{\"1\":65,\"2\":66}\n{\"x1\":97,\"x2\":98,\"rest\":25444}\n{\"t\":\"hi\"}\n{\"z\":\"ab\"}\n{\"1\":\"cd\"}\n{\"1\":\"f1\"}\n{\"1\":5,\"2\":1}\n{\"1\":\"cd\"}\n{\"1\":113,\"again\":113}\n\nWarning: unpack(): Type N: not enough input values, need 4 values but only 2 were provided in {view} on line 32\nfalse\n\nWarning: unpack(): Type a: not enough input values, need 5 values but only 2 were provided in {view} on line 33\nfalse\nInvalid format type y\n\nWarning: unpack(): Type x: not enough input values, need 1 values but only 0 were provided in {view} on line 35\nfalse\nunpack(): Argument #3 ($offset) must be contained in argument #2 ($data)\n{\"1\":24930}\n{\"f\":0.5,\"g\":2,\"e\":3}\n{\"v1\":-5,\"v2\":6}\n{\"1\":97}\n{\"k\":97}\n{\"k1\":97,\"k2\":98}\n{\"one\":97,\"1\":98,\"2\":99}\n0\n";
    let view = view.canonicalize()?;
    let folder = view.parent().ok_or("no folder")?.display().to_string();
    let said = said.replace("{view}", &view.display().to_string()).replace("{folder}", &folder);
    assert_eq!(compiled(&program)?, said);

    Ok(())
}

/// PHP 8.5 prints these.
#[cfg(feature = "llvm")]
#[test]
fn a_text_links_moves_and_splits_as_php_does() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Made
{
    public static function run(string $view): int
    {
        require $view;
        return 0;
    }
}
";
    let text = "<?php
$d = sys_get_temp_dir() . \"/zc-fs-\" . getmypid(); mkdir($d); chdir($d);
var_export([file_put_contents(\"a\", \"hello\"), filesize(\"a\"), symlink(\"a\", \"s\"), readlink(\"s\"), link(\"a\", \"h\"), rename(\"h\", \"r\"), touch(\"t\"), touch(\"a\", 1000000000), filemtime(\"a\"), chmod(\"a\", 0600), fileperms(\"a\") % 512, clearstatcache(), filetype(\"a\"), filetype(\"s\"), filetype(\".\"), fileinode(\"a\") === fileinode(\"r\")]); echo \"\\n\";
var_dump(filesize(\"no\"), symlink(\"a\", \"s\"), readlink(\"no\"), link(\"no\", \"x\"), rename(\"no\", \"x\"), chmod(\"no\", 0600), touch(\"no/such\"), filetype(\"no\"));
vprintf(\"%s-%d\\n\", [\"a\", 5]); echo vsprintf(\"%s%s\", [\"c\", \"b\"]), \";\", chunk_split(\"abcd\", 3, \"|\"), \";\", strrchr(\"a/b/c\", \"/\"), var_export(strrchr(\"abc\", \"x\"), true), \";\", strripos(\"abcABC\", \"B\"), var_export(strripos(\"abc\", \"z\"), true), \"\\n\";
var_export(array_intersect_assoc([\"a\" => \"g\", \"b\" => \"x\", 0 => \"y\"], [\"a\" => \"g\", 0 => \"z\"])); echo \"\\n\";
echo setlocale(LC_ALL, \"C\"), \";\", setlocale(LC_CTYPE, 0), \";\", \"\\n\";
foreach ([\"a\", \"s\", \"r\", \"t\"] as $f) { unlink($f); } chdir(\"/\"); rmdir($d);
try { chunk_split(\"a\", 0); } catch (ValueError $e) { echo $e->getMessage(), \"\\n\"; }
";
    let folder = tempfile::tempdir()?;
    let view = folder.path().join("view.php");
    std::fs::write(&view, text)?;
    let path = view.as_os_str().as_encoded_bytes().to_vec();
    let call = Expression::Call(FunctionId(1), vec![Expression::Text(path)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Made.php", source)], b"Made", b"run", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    let view = view.canonicalize()?.display().to_string();
    let said = "array (\n  0 => 5,\n  1 => 5,\n  2 => true,\n  3 => 'a',\n  4 => true,\n  5 => true,\n  6 => true,\n  7 => true,\n  8 => 1000000000,\n  9 => true,\n  10 => 384,\n  11 => NULL,\n  12 => 'file',\n  13 => 'link',\n  14 => 'dir',\n  15 => true,\n)\n\nWarning: filesize(): stat failed for no in {view} on line 4\n\nWarning: symlink(): File exists in {view} on line 4\n\nWarning: readlink(): No such file or directory in {view} on line 4\n\nWarning: link(): No such file or directory in {view} on line 4\n\nWarning: rename(no,x): No such file or directory in {view} on line 4\n\nWarning: chmod(): No such file or directory in {view} on line 4\n\nWarning: touch(): Unable to create file no/such because No such file or directory in {view} on line 4\n\nWarning: filetype(): Lstat failed for no in {view} on line 4\nbool(false)\nbool(false)\nbool(false)\nbool(false)\nbool(false)\nbool(false)\nbool(false)\nbool(false)\na-5\ncb;abc|d|;/cfalse;4false\narray (\n  'a' => 'g',\n)\nC;C;\nchunk_split(): Argument #2 ($length) must be greater than 0\n0\n";
    assert_eq!(compiled(&program)?, said.replace("{view}", &view));

    Ok(())
}

/// PHP 8.5 prints this line.
#[cfg(feature = "llvm")]
#[test]
fn compiled_php_gives_a_text_self_static_and_parent() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Base
{
    protected function who(): string
    {
        return 'base';
    }
}

class Made extends Base
{
    private static function secret(): string
    {
        return 'secret';
    }

    protected function who(): string
    {
        return 'made';
    }

    public function run(string $view): int
    {
        require $view;
        return 0;
    }

    public static function start(int $n): int
    {
        return (new Made())->run(Made::path());
    }

    public static function path(): string
    {
        return 'view.php';
    }
}
";
    let text = "<?php
echo self::secret(), ';', static::secret(), ';', self::who(), ';', parent::who(), ';';
echo self::class, ';', static::class, ';', parent::class, ';';
$other = new self();
echo $other->who(), ';', (new static())->who(), PHP_EOL;
";
    let folder = tempfile::tempdir()?;
    let view = folder.path().join("view.php");
    std::fs::write(&view, text)?;
    let path = view.as_os_str().as_encoded_bytes().to_vec();
    let source = String::from_utf8_lossy(source).replace("view.php", &String::from_utf8_lossy(&path));
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Made.php", source.as_bytes())], b"Made", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "secret;secret;made;base;Made;Made;Base;made;made\n0\n");

    Ok(())
}

/// PHP sets an exception's line and file where `new` runs, before the constructor, which may set them itself.
#[cfg(feature = "llvm")]
#[test]
fn a_compiled_exception_knows_the_line_and_file_of_its_new() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Moved extends Exception
{
    public function __construct()
    {
        $this->line = $this->line + 100;
    }
}

class Made
{
    public static function run(int $n): int
    {
        $first = new RuntimeException('a');
        $moved =
            new Moved();
        $said = $first->getLine() . ' ' . $first->getFile() . ' ' . $moved->getLine();
        return $said === '15 Made.php 117' ? 1 : 0;
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Made.php", source)], b"Made", b"run", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "1\n");

    Ok(())
}

/// PHP 8.5 prints this line.
#[cfg(feature = "llvm")]
#[test]
fn compiled_php_gives_a_text_isset_unset_and_assignments_to_entries() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Made
{
    public ?int $p = null;
    public int $q = 3;

    public function run(string $text): int
    {
        eval($text);
        return 0;
    }

    public static function start(string $text): int
    {
        return (new Made())->run($text);
    }
}
";
    let text = "$a = 1; $b = null; echo isset($a, $b) ? 1 : 0, ';';
$row = ['x' => 1]; echo isset($row['x']['y']) ? 1 : 0, isset($row['x']) ? 1 : 0, ';';
$o = $this; echo isset($o->p) ? 1 : 0, isset($o->q) ? 1 : 0, isset($o->gone) ? 1 : 0, ';';
$row = ['x' => ['y' => 1]]; unset($row['x']['y']); unset($none['x']); echo isset($none) ? 1 : 0, ';';
echo count($row['x']), ';', $row['no']['no'] ?? 'd', ';', $o->p ?? 'n', ';';
$m ??= 4; $m ??= 5; echo $m, ';';
$row = ['n' => 1, 's' => 'b']; $row['n'] += 1; $row['s'] .= 'c'; $row['z'] ??= 7; $row['n'] ??= 9;
echo $row['n'], $row['s'], $row['z'], PHP_EOL;
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Text(text.as_bytes().to_vec())]);
    let (classes, mut functions) = mago_native::php::lower(&[("Made.php", source)], b"Made", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "0;01;010;0;0;d;n;4;2bc7\n0\n");

    Ok(())
}

/// PHP 8.5 gives these for a file of the name.
#[cfg(feature = "llvm")]
#[test]
fn compiled_php_and_its_text_give_the_magic_constants() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Made
{
    public function run(string $text): int
    {
        $said = __LINE__ . ' ' . __FILE__ . ' ' . __DIR__ . ' ' . __CLASS__ . ' ' . __METHOD__ . ' ' . __FUNCTION__;
        eval($text);
        return 0;
    }

    public static function start(string $text): int
    {
        return (new Made())->run($text);
    }
}
";
    let text =
        "echo $said, ';', __LINE__, ' ', __FILE__, ' ', __DIR__, ' ', __CLASS__, ' ', __FUNCTION__ === '' ? 1 : 0, ';';
function named() { echo __FUNCTION__; }
named(); echo PHP_EOL;";
    let call = Expression::Call(FunctionId(1), vec![Expression::Text(text.as_bytes().to_vec())]);
    let (classes, mut functions) = mago_native::php::lower(&[("/app/Made.php", source)], b"Made", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(
        compiled(&program)?,
        "7 /app/Made.php /app Made Made::run run;1 /app/Made.php(8) : eval()'d code /app Made 1;named\n0\n"
    );

    Ok(())
}

/// PHP 8.5 gives these file names and lines.
#[cfg(feature = "llvm")]
#[test]
fn compiled_php_gets_the_line_and_file_of_what_a_text_throws() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Made
{
    private static function said(string $text): string
    {
        try {
            eval($text);
        } catch (Throwable $thrown) {
            return $thrown->getFile() . ':' . $thrown->getLine();
        }
        return '';
    }

    public static function start(int $n): int
    {
        $said = self::said('\n\nthrow new RuntimeException(\"a\");');
        $mine = self::said('class Mine extends Exception {}\nthrow new Mine();');
        $broken = self::said('\n$a = ;');
        $all = $said . ' ' . $mine . ' ' . $broken;
        eval('echo $all, PHP_EOL;');
        return 0;
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Made.php", source)], b"Made", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    let ran = "Made.php(8) : eval()'d code";
    assert_eq!(compiled(&program)?, format!("{ran}:3 {ran}:2 {ran}:2\n0\n"));

    Ok(())
}

/// A text the interpreter refuses, and one the runtime stops, give the program an `Error` and leave it running.
#[cfg(feature = "llvm")]
#[test]
fn compiled_php_catches_a_text_that_is_refused_or_stops() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Made
{
    private static function said(string $text): string
    {
        try {
            eval($text);
        } catch (TypeError $thrown) {
            return 'type';
        } catch (Error $thrown) {
            return 'error';
        }
        return 'none';
    }

    public static function start(int $n): int
    {
        $refused = self::said('$a = ;');
        $stopped = self::said('$a = [1]; $b = $a + 1;');
        $twice = self::said('function declaring() { class Twice {} } declaring(); declaring();');
        $keyed = self::said('$a[[]] = 1;');
        $inside = self::said('try { $a[[]] = 1; } catch (TypeError $e) {}');
        $deeper = self::said('function keyed() { $a[[]] = 1; } try { keyed(); } catch (TypeError $e) { echo 1; }');
        $all = $refused . ' ' . $stopped . ' ' . $twice . ' ' . $keyed . ' ' . $inside . ' ' . $deeper;
        eval('echo $all, PHP_EOL;');
        return 0;
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Made.php", source)], b"Made", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "1error type error type none none\n0\n");

    Ok(())
}

#[cfg(feature = "llvm")]
#[test]
fn a_constructor_calls_its_parents_before_it_sets_its_own_properties() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Base
{
    protected string $name;

    public function __construct(string $name)
    {
        $this->name = $name;
    }
}

class Made extends Base
{
    private string $greeting;

    public function __construct()
    {
        parent::__construct('Ada');
        $this->greeting = 'Hello, ' . $this->name;
    }

    private static function said(): string
    {
        $made = new Made();
        return $made->greeting;
    }

    public static function start(int $n): int
    {
        $all = self::said();
        eval('echo $all, PHP_EOL;');
        return 0;
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Made.php", source)], b"Made", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "Hello, Ada\n0\n");

    Ok(())
}

/// PHP throws "must not be accessed before initialization" for both, so native code refuses them.
#[cfg(feature = "llvm")]
#[test]
fn a_constructor_that_runs_a_text_before_every_property_is_set_is_refused() -> Result<(), Box<dyn std::error::Error>> {
    let child = "class Made extends Base
{
    private string $greeting;

    public function __construct()
    {
        parent::__construct();
        $this->greeting = 'Hello';
    }

    public function said(): string
    {
        return $this->greeting;
    }

    public static function start(int $n): int
    {
        new Made();
        return 0;
    }
}
";
    let parent = format!(
        "<?php

class Base
{{
    public function __construct()
    {{
        eval('echo $this->said();');
    }}
}}

{child}"
    );
    let own = "<?php

class Made
{
    private string $greeting;

    public function __construct()
    {
        eval('echo $this->greeting;');
        $this->greeting = 'Hello';
    }

    public static function start(int $n): int
    {
        new Made();
        return 0;
    }
}
";
    for source in [parent.as_str(), own] {
        let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
        match mago_native::php::lower(&[("Made.php", source.as_bytes())], b"Made", b"start", 1) {
            Ok((classes, mut functions)) => {
                functions.insert(0, printing(call));
                let program = Program {
                    classes,
                    functions,
                    main: FunctionId(0),
                    worker: None,
                    facts: Vec::new(),
                    acyclic: false,
                };
                panic!("compiled, and ran: {:?}", compiled(&program));
            }
            Err(refused) => assert!(refused.construct.contains("before every property is set"), "{refused:?}"),
        }
    }

    Ok(())
}

#[cfg(feature = "llvm")]
#[test]
fn a_countable_object_is_counted_by_its_count_method() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Pair implements Countable
{
    public function count(): int
    {
        return 2;
    }
}

class Three extends Pair
{
    public function count(): int
    {
        return 3;
    }
}

class Made
{
    private static function said(): string
    {
        $pair = new Pair();
        $three = new Three();
        return count($pair) . ' ' . count($three);
    }

    public static function start(int $n): int
    {
        $all = self::said();
        eval('echo $all, PHP_EOL;');
        return 0;
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Made.php", source)], b"Made", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "2 3\n0\n");

    Ok(())
}

#[cfg(feature = "llvm")]
#[test]
fn a_value_of_any_type_goes_where_its_class_is_declared() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

interface Shape
{
    public function name(): string;
}

class Box implements Shape
{
    public function name(): string
    {
        return 'box';
    }
}

class Made
{
    private static function held(mixed $value): Shape
    {
        return $value;
    }

    private static function said(): string
    {
        return self::held(new Box())->name();
    }

    public static function start(int $n): int
    {
        $all = self::said();
        eval('echo $all, PHP_EOL;');
        return 0;
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Made.php", source)], b"Made", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "box\n0\n");

    Ok(())
}

/// PHP 8.5 prints these lines.
#[cfg(feature = "llvm")]
#[test]
fn compiled_php_gives_a_text_php_s_functions() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Made
{
    public static function start(string $text): int
    {
        eval($text);
        return 0;
    }
}
";
    let text = "$a = [1, 'b' => 'x']; var_dump(1.5, $a); var_export($a); echo json_encode($a), ';';
echo implode(',', array_map('strtoupper', ['a', 'b'])), ';', str_repeat('-', 3), ';', sprintf('%03d', 7), ';';
print_r([2]); echo call_user_func('max', 1, 9), ';', gettype($a), ';', abs(-4), ';', E_ALL, PHP_EOL;";
    let call = Expression::Call(FunctionId(1), vec![Expression::Text(text.as_bytes().to_vec())]);
    let (classes, mut functions) = mago_native::php::lower(&[("Made.php", source)], b"Made", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(
        compiled(&program)?,
        "float(1.5)\narray(2) {\n  [0]=>\n  int(1)\n  [\"b\"]=>\n  string(1) \"x\"\n}\n\
         array (\n  0 => 1,\n  'b' => 'x',\n){\"0\":1,\"b\":\"x\"};A,B;---;007;\
         Array\n(\n    [0] => 2\n)\n9;array;4;30719\n0\n"
    );

    Ok(())
}

/// PHP 8.5 prints `int(2) string(1) "4"` for the methods, and `count` gives an `int` of each.
#[cfg(feature = "llvm")]
#[test]
fn count_of_an_object_gives_an_int_whatever_its_count_declares() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Untyped implements Countable
{
    public function count()
    {
        return 2;
    }
}

class Loose implements Countable
{
    public function count(): mixed
    {
        return '4';
    }
}

class Made
{
    private static function said(): string
    {
        $untyped = new Untyped();
        $loose = new Loose();
        return count($untyped) + 1 . ' ' . count($loose) + 1;
    }

    public static function start(int $n): int
    {
        $all = self::said();
        eval('echo $all, PHP_EOL;');
        return 0;
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Made.php", source)], b"Made", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "3 5\n0\n");

    Ok(())
}

/// PHP 8.5 prints these lines.
#[cfg(feature = "llvm")]
#[test]
fn compiled_php_runs_the_closures_of_a_text() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Made
{
    public static function start(string $text): int
    {
        eval($text);
        return 0;
    }
}
";
    let text =
        "$by = 3; $times = fn($x) => $x * $by; $add = function (int $a, int $b) use ($by) { return $a + $b + $by; };
$by = 100; echo $times(2), ' ', $add(1, 2), ' ', implode(',', array_map($times, [1, 2])), PHP_EOL;
$upper = 'strtoupper'; echo $upper('a'), call_user_func(fn() => 'b'), PHP_EOL;
class Held { private int $n = 4; public function reads() { $get = fn() => $this->n; return $get(); } }
$held = new Held(); echo $held->reads(), PHP_EOL;";
    let call = Expression::Call(FunctionId(1), vec![Expression::Text(text.as_bytes().to_vec())]);
    let (classes, mut functions) = mago_native::php::lower(&[("Made.php", source)], b"Made", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "6 6 3,6\nAb\n4\n0\n");

    Ok(())
}

/// PHP 8.5 prints these lines.
#[cfg(feature = "llvm")]
#[test]
fn compiled_php_runs_the_switch_of_a_package() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Made
{
    private static function said(int $n): int
    {
        $said = 0;
        switch ($n) {
            case 1:
                $said += 1;
            case 2:
                $said += 10;
                break;
            default:
                $said += 100;
            case 3:
                $said += 1000;
        }
        return $said;
    }

    public static function start(string $text): int
    {
        $all = self::said(1) . ' ' . self::said(2) . ' ' . self::said(3) . ' ' . self::said(4);
        eval($text);
        return 0;
    }
}
";
    let text = "echo $all, ' '; foreach (['a', 'b'] as $x) {
switch ($x) { case 'a': echo 1; continue; default: echo 2; } } echo PHP_EOL;";
    let call = Expression::Call(FunctionId(1), vec![Expression::Text(text.as_bytes().to_vec())]);
    let (classes, mut functions) = mago_native::php::lower(&[("Made.php", source)], b"Made", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "11 10 1000 1100 12\n0\n");

    Ok(())
}

const STD_CLASS: &str = "$o = new stdClass();
$o->name = 'Ada';
$o->count = 1;
$o->count += 2;
$o->count++;
$o->inner = new \\stdClass;
$o->inner->word = $o->name . '!';
echo $o->name, ' ', $o->count, ' ', $o->inner->word, PHP_EOL;
echo $o->missing;
foreach ($o as $name => $value) { echo $name, ';'; }
$held = (array) $o->inner;
echo $held['word'], PHP_EOL;
echo isset($o->name) ? 'y' : 'n', isset($o->none) ? 'y' : 'n', PHP_EOL;
unset($o->inner, $o->count);
echo isset($o->inner) ? 'y' : 'n', isset($o->count) ? 'y' : 'n', PHP_EOL;
$p = new stdClass($o->absent);
$p->a = 1;
foreach ($p as $k => $v) {
    echo $k;
    if ($k == 'a') {
        $p->b = 2;
    }
}
echo PHP_EOL;
new stdClass($o->first, $o->second);
echo 2, PHP_EOL;
try {
    new stdClass(...5);
} catch (Error $e) {
    echo $e->getMessage(), PHP_EOL;
}
new stdClass(...[1, 2]);
$o->nothing = null;
foreach ($o->nothing as $v) {
}
try {
    $o->name->a = 1;
} catch (Error $e) {
    echo $e->getMessage(), PHP_EOL;
}
";

/// What PHP 8.5 prints, around the warning's file and line.
const STD_CLASS_STARTS: &str = "Ada 4 Ada!\n\nWarning: Undefined property: stdClass::$missing in ";
const STD_CLASS_ENDS: &str = "name;count;inner;Ada!\nyn\nnn\n\nWarning: Undefined property: stdClass::$absent in ";

/// The functions that print an object, which a text reaches.
const STD_CLASS_PRINTED: &str = "$o = new stdClass();
$o->name = 'Ada';
$o->inner = new stdClass;
$o->inner->word = 'Ada!';
var_export($o); echo PHP_EOL;
print_r($o->inner);
echo json_encode($o), PHP_EOL;
";

const STD_CLASS_PRINTS: &str = r#"(object) array(
   'name' => 'Ada',
   'inner' => 
  (object) array(
     'word' => 'Ada!',
  ),
)
stdClass Object
(
    [word] => Ada!
)
{"name":"Ada","inner":{"word":"Ada!"}}
"#;

/// A compiled program that gives `text` to `eval`, and what it prints.
#[cfg(feature = "llvm")]
fn evaluated(text: &str) -> Result<String, Box<dyn std::error::Error>> {
    let source = b"<?php

class Made
{
    public static function start(string $text): int
    {
        eval($text);
        return 0;
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Text(text.as_bytes().to_vec())]);
    let (classes, mut functions) = mago_native::php::lower(&[("Made.php", source)], b"Made", b"start", 1)?;
    functions.insert(0, printing(call));

    compiled(&Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false })
}

#[cfg(feature = "llvm")]
#[test]
fn a_text_s_std_class_gives_php_s_answers() -> Result<(), Box<dyn std::error::Error>> {
    let output = evaluated(STD_CLASS)?;

    assert!(output.starts_with(STD_CLASS_STARTS) && output.contains(STD_CLASS_ENDS), "{output}");
    let cases = "\nab\n\n\
                 Warning: Undefined property: stdClass::$first in ";
    assert!(output.contains(cases), "{output}");
    assert!(output.find("::$first") < output.find("::$second"), "{output}");
    let cases = "\n2\nOnly arrays and Traversables can be unpacked, int given\n\n\
                 Warning: foreach() argument must be of type array|object, null given in ";
    assert!(output.contains(cases), "{output}");
    assert!(output.ends_with("\nAttempt to assign property \"a\" on string\n0\n"), "{output}");
    assert_eq!(evaluated(STD_CLASS_PRINTED)?, format!("{STD_CLASS_PRINTS}0\n"));

    Ok(())
}

/// PHP 8.5 prints these lines, and goes on after each.
#[cfg(feature = "llvm")]
#[test]
fn a_value_of_the_wrong_type_throws_php_s_type_error_where_a_catch_takes_it() -> Result<(), Box<dyn std::error::Error>>
{
    let source = b"<?php

class Held
{
}

class Other
{
}

class Made
{
    private Held $held;

    public function __construct()
    {
        $this->held = new Held();
    }

    private static function take(Held $held): void {}

    private static function give(mixed $any): Held
    {
        return $any;
    }

    private function set(mixed $any): void
    {
        $this->held = $any;
    }

    public static function start(int $n): int
    {
        $any = $n > 0 ? new Other() : 0;
        $said = '';
        try {
            self::take($any);
        } catch (TypeError $e) {
            $said = $said . $e->getMessage() . \"\\n\";
        } finally {
            $said = $said . \"finally\\n\";
        }
        try {
            self::give($any);
        } catch (TypeError $e) {
            $said = $said . $e->getMessage() . \"\\n\";
        }
        try {
            (new Made())->set($any);
        } catch (TypeError $e) {
            $said = $said . $e->getMessage() . \"\\n\";
        }
        eval('echo $said;');
        eval('
            function take(int $count): void {}
            function give(mixed $any): string { return $any; }
            try { take([]); } catch (TypeError $e) { echo $e->getMessage(), PHP_EOL; } finally { echo \\'finally\\', PHP_EOL; }
            try { give([]); } catch (TypeError $e) { echo $e->getMessage(), PHP_EOL; }
        ');
        eval('echo \\'on\\', PHP_EOL;');
        return 0;
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(1)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Made.php", source)], b"Made", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(
        compiled(&program)?,
        "Made::take(): Argument #1 ($held) must be of type Held, Other given\nfinally\n\
         Made::give(): Return value must be of type Held, Other returned\n\
         Cannot assign Other to property Made::$held of type Held\n\
         take(): Argument #1 ($count) must be of type int, array given\nfinally\n\
         give(): Return value must be of type string, array returned\non\n0\n"
    );

    Ok(())
}

/// PHP 8.5 prints these lines, and ends each message of an argument with the caller's file and line.
#[cfg(feature = "llvm")]
#[test]
fn a_class_is_of_the_interfaces_its_parent_implements() -> Result<(), Box<dyn std::error::Error>> {
    let source = br#"<?php

interface Named
{
}

interface Refused
{
}

class Base implements Named
{
}

class Child extends Base
{
}

class Other
{
}

class Denied extends Exception implements Refused
{
}

class Late extends Denied
{
}

class Made
{
    private ?Named $held = null;

    private static function take(Named $named): void {}

    private static function maybe(?Named $named): void {}

    private static function give(mixed $any): ?Named
    {
        return $any;
    }

    private function set(mixed $any): void
    {
        $this->held = $any;
    }

    private static function of(mixed $any): string
    {
        $said = $any instanceof Named ? "is\n" : "is not\n";
        try {
            self::take($any);
            $said = $said . "taken\n";
        } catch (TypeError $e) {
            $said = $said . $e->getMessage() . "\n";
        }
        try {
            self::maybe($any);
            $said = $said . "maybe\n";
        } catch (TypeError $e) {
            $said = $said . $e->getMessage() . "\n";
        }
        try {
            self::give($any);
            $said = $said . "given\n";
        } catch (TypeError $e) {
            $said = $said . $e->getMessage() . "\n";
        }
        try {
            (new Made())->set($any);
            $said = $said . "set\n";
        } catch (TypeError $e) {
            $said = $said . $e->getMessage() . "\n";
        }

        return $said;
    }

    private static function thrown(int $late): string
    {
        try {
            if ($late > 0) {
                throw new Late('late');
            }
            throw new Exception('other');
        } catch (Refused $e) {
            return 'refused ' . $e->getMessage() . "\n";
        } catch (Throwable $e) {
            return 'thrown ' . $e->getMessage() . "\n";
        }
    }

    public static function start(int $n): int
    {
        $said = self::of(new Child()) . self::of(new Other()) . self::thrown($n) . self::thrown(0);
        eval('echo $said;');
        $said = self::of(eval('class Written implements Named {} return new Written();'));
        eval('echo $said;');
        eval('
            interface Kept {}
            interface Lost {}
            class Root implements Kept {}
            class Leaf extends Root {}
            class Bare {}
            class Gone extends Exception implements Lost {}
            class Gone2 extends Gone {}
            function take(Kept $kept): void {}
            function give(mixed $any): ?Kept { return $any; }
            foreach ([new Leaf(), new Bare()] as $any) {
                echo $any instanceof Kept ? "is\n" : "is not\n";
                try { take($any); echo "taken\n"; } catch (TypeError $e) { echo $e->getMessage(), "\n"; }
                try { give($any); echo "given\n"; } catch (TypeError $e) { echo $e->getMessage(), "\n"; }
            }
            try { throw new Gone2("late"); } catch (Lost $e) { echo "lost ", $e->getMessage(), "\n"; }
            try { throw new Exception("other"); }
            catch (Lost $e) { echo "lost\n"; }
            catch (Throwable $e) { echo "thrown ", $e->getMessage(), "\n"; }
        ');

        return 0;
    }
}
"#;
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(1)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Made.php", source)], b"Made", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(
        compiled(&program)?,
        "is\ntaken\nmaybe\ngiven\nset\n\
         is not\nMade::take(): Argument #1 ($named) must be of type Named, Other given\n\
         Made::maybe(): Argument #1 ($named) must be of type ?Named, Other given\n\
         Made::give(): Return value must be of type ?Named, Other returned\n\
         Cannot assign Other to property Made::$held of type ?Named\n\
         refused late\nthrown other\n\
         is\ntaken\nmaybe\ngiven\nset\n\
         is\ntaken\ngiven\nis not\n\
         take(): Argument #1 ($kept) must be of type Kept, Bare given\n\
         give(): Return value must be of type ?Kept, Bare returned\n\
         lost late\nthrown other\n0\n"
    );

    Ok(())
}

#[cfg(feature = "llvm")]
#[test]
fn an_instanceof_and_a_type_answer_as_php_does_for_a_class_of_a_text() -> Result<(), Box<dyn std::error::Error>> {
    let source = br#"<?php

interface Root
{
}

interface Child extends Root
{
}

interface Nobody
{
}

enum Plain
{
    case One;
}

enum Sized: int implements Root
{
    case Big = 1;
}

class Other
{
}

class Made
{
    private static function nobody(?Nobody $nobody): void {}

    private static function root(?Root $root): void {}

    private static function is(mixed $any, mixed $name): string
    {
        return $any instanceof $name ? "yes " : "no ";
    }

    private static function of(mixed $any): string
    {
        $said = ($any instanceof Root ? "yes " : "no ") . ($any instanceof Nobody ? "yes " : "no ");
        try {
            self::nobody($any);
            $said = $said . "taken\n";
        } catch (TypeError $e) {
            $said = $said . $e->getMessage() . "\n";
        }
        try {
            self::root($any);
            $said = $said . "taken\n";
        } catch (TypeError $e) {
            $said = $said . $e->getMessage() . "\n";
        }

        return $said;
    }

    public static function start(int $n): int
    {
        $written = eval('class Written implements Child {} return new Written();');
        $said = self::of($written) . self::of(new Other()) . self::of(Sized::Big);
        eval('echo $said;');
        $double = eval('return fn ($i) => $i * 2;');
        $said = ($double instanceof Closure ? "yes " : "no ") . ($n instanceof Closure ? "yes " : "no ");
        $said = $said . (Sized::Big instanceof UnitEnum ? "yes " : "no ");
        $said = $said . (Sized::Big instanceof BackedEnum ? "yes " : "no ");
        $said = $said . (Plain::One instanceof BackedEnum ? "yes " : "no ");
        $said = $said . (Plain::One instanceof Plain ? "yes\n" : "no\n");
        $said = $said . self::is($written, 'Root') . self::is($written, '\\Child') . self::is($written, 'root');
        $said = $said . self::is($written, new Other()) . self::is(new Other(), new Other());
        $said = $said . self::is($double, 'Closure') . self::is($n, 'Root') . "\n";
        try {
            self::is($written, $n);
        } catch (Error $e) {
            $said = $said . $e->getMessage() . "\n";
        }
        eval('echo $said;');
        eval('
            interface Far extends Child {}
            class Near implements Far {}
            function far(?Root $root): void {}
            function none(?Nobody $nobody): void {}
            $double = fn ($i) => $i * 2;
            $near = new Near();
            echo $near instanceof Root ? "yes " : "no ";
            $name = "Child";
            echo $near instanceof $name ? "yes " : "no ";
            echo $double instanceof Closure ? "yes\n" : "no\n";
            far($near);
            try { none($near); } catch (TypeError $e) { echo $e->getMessage(), "\n"; }
        ');

        return 0;
    }
}
"#;
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(1)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Made.php", source)], b"Made", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(
        compiled(&program)?,
        "yes no Made::nobody(): Argument #1 ($nobody) must be of type ?Nobody, Written given\n\
         taken\n\
         no no Made::nobody(): Argument #1 ($nobody) must be of type ?Nobody, Other given\n\
         Made::root(): Argument #1 ($root) must be of type ?Root, Other given\n\
         yes no Made::nobody(): Argument #1 ($nobody) must be of type ?Nobody, Sized given\n\
         taken\n\
         yes no yes yes no yes\n\
         yes yes yes no yes yes no \n\
         Class name must be a valid object or a string\n\
         yes yes yes\n\
         none(): Argument #1 ($nobody) must be of type ?Nobody, Near given\n\
         0\n"
    );

    Ok(())
}

#[cfg(feature = "llvm")]
#[test]
fn an_assignment_inside_an_expression_gives_the_value_the_variable_then_holds() -> Result<(), Box<dyn std::error::Error>>
{
    let source = br#"<?php

class Made
{
    private int $left = 3;

    private float $rate = 0.5;

    private ?string $name = null;

    private array $seen = [];

    private function next(): ?string
    {
        if ($this->left === 0) {
            return null;
        }
        $this->left = $this->left - 1;

        return "line" . $this->left;
    }

    private static function both(int $a, int $b): string
    {
        return "$a,$b";
    }

    private function cached(string $key): string
    {
        return $this->seen[$key] ??= "made $key " . $this->next();
    }

    private static function say(string $said): void
    {
        eval('echo $said;');
    }

    public static function start(int $n): int
    {
        $made = new Made();
        $said = '';
        while (($line = $made->next()) !== null) {
            $said = $said . $line . ";";
        }
        if ($copy = $said) {
            $said = $said . "\n";
        }
        $said = $said . self::both($i = $n, $i += 4) . " " . (($j = 2) * $j) . "\n";
        $list = [$a = 1, $b = $a + 1];
        $said = $said . $list[0] . $list[1] . $b . " " . ($text = "x") . ($text .= "y") . $text . "\n";
        $said = $said . ($made->rate = 2) . " " . ($made->name ??= "first") . " " . ($made->name ??= "second") . "\n";
        $map = [];
        $said = $said . ($map['k'] = 'v') . $map['k'] . "\n";
        $made->left = 2;
        $said = $said . $made->cached('a') . "|" . $made->cached('a') . "|" . $made->left . "\n";
        $unset ??= 7;
        $unset ??= 8;
        $said = $said . $unset . "\n";
        self::say($said);

        return 0;
    }
}
"#;
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(1)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Made.php", source)], b"Made", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(
        compiled(&program)?,
        "line2;line1;line0;\n1,5 4\n122 xxyxy\n2 first first\nvv\nmade a line1|made a line1|1\n7\n0\n"
    );

    Ok(())
}

#[cfg(feature = "llvm")]
#[test]
fn an_assignment_to_a_computed_key_runs_the_key_once() -> Result<(), Box<dyn std::error::Error>> {
    let source = br#"<?php

class Held
{
    private array $seen = [];

    private string $name = 'n';

    private int $asked = 0;

    private function key(): string
    {
        $this->asked = $this->asked + 1;

        return 'k' . $this->asked;
    }

    private static function say(string $said): void
    {
        eval('echo $said;');
    }

    public static function start(int $n): int
    {
        $held = new Held();
        $said = ($held->seen[$held->key()] = "a") . ($held->seen[$held->key()] ??= "b") . $held->asked . "\n";
        $said = $said . ($held->seen['x' . $held->name] ??= "c") . ($held->seen['x' . $held->name] ??= "d") . "\n";
        $list = [];
        $i = 0;
        $said = $said . ($list[$i += 0] = "e") . ($list[] = "f") . $i . $list[0] . $list[1] . "\n";
        self::say($said);

        return 0;
    }
}
"#;
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(1)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Held.php", source)], b"Held", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "ab2\ncc\nef0ef\n0\n");

    Ok(())
}

#[cfg(feature = "llvm")]
#[test]
fn a_text_reads_the_value_an_assignment_inside_an_expression_stores() -> Result<(), Box<dyn std::error::Error>> {
    let source = br#"<?php

class Read
{
    public static function start(int $n): int
    {
        eval('$rows = [3, 2, 1]; $n = 0;
            while (($line = $rows[$n] ?? null) !== null) { echo $line; $n++; }
            $m = []; $i = 0;
            echo " ", ($m[$i += 0] = "a"), ($m[] = "b"), ($m["k"] ??= "c"), ($m["k"] ??= "d"), $i, "\\n";');

        return 0;
    }
}
"#;
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(1)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Read.php", source)], b"Read", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "321 abcc0\n0\n");

    Ok(())
}

#[cfg(feature = "llvm")]
#[test]
fn compiled_php_holds_a_closure_as_a_value_and_calls_it() -> Result<(), Box<dyn std::error::Error>> {
    let source = br#"<?php

class Keeps
{
    private Closure $held;

    private array $all = [];

    private int $base = 10;

    private ?Closure $later = null;

    public function __construct()
    {
        $this->held = fn (int $x): int => $x + $this->base;
    }

    private static function make(int $by): Closure
    {
        return function (int $x) use ($by): int {
            $twice = $x * $by;

            return $twice;
        };
    }

    private function held(int $x): int
    {
        return ($this->held)($x);
    }

    private function add(string $name, callable $run): void
    {
        $this->all[$name] = $run;
    }

    public static function start(int $n): int
    {
        $keeps = new Keeps();
        $greet = static fn (string $name = "you"): string => "hi $name";
        $triple = self::make(3);
        $keeps->add('greet', $greet);
        $keeps->add('triple', $triple);
        $said = $greet("a") . " " . $greet() . " " . $triple($n) . " " . $keeps->held(5) . "\n";
        foreach ($keeps->all as $name => $run) {
            $said = $said . $name . "=" . ($name === 'greet' ? $run("b") : $run(4)) . " ";
        }
        $said = $said . call_user_func($triple, 7) . " " . $keeps->all['triple'](8) . "\n";
        $said = $said . ($greet instanceof Closure ? "closure" : "other") . "\n";
        $keeps->later = fn (int $a): Closure => fn (int $b): int => $a * $b + $keeps->base;
        $said = $said . (($keeps->later)(2))(3) . " " . (($keeps->later)(4))(5) . "\n";
        for ($i = 0; $i < 1000; $i++) {
            $again = fn (): string => $said;
            $keeps->add('again', $again);
        }
        $said = '' . $keeps->all['again']();
        try {
            $triple("x");
        } catch (TypeError $error) {
            $said = $said . "refused\n";
        }
        self::say($said);

        return 0;
    }

    private static function say(string $said): void
    {
        eval('echo $said;');
    }
}
"#;
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(2)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Keeps.php", source)], b"Keeps", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "hi a hi you 6 15\ngreet=hi b triple=12 21 24\nclosure\n16 30\nrefused\n0\n");

    Ok(())
}

/// PHP 8.5 prints these lines.
#[cfg(feature = "llvm")]
#[test]
fn compiled_php_and_a_text_join_the_parts_of_a_string() -> Result<(), Box<dyn std::error::Error>> {
    let source = br##"<?php

class Made
{
    public static function start(string $text): int
    {
        $n = 2;
        $word = 'x';
        $all = "a$n-{$word}b\n" . <<<END
            $word
              two {$n}
            END . <<<'NOW'
            $word

            NOW;
        eval($text);
        return 0;
    }
}
"##;
    let text = r#"echo $all, ';'; $a = ['k' => 1.5]; echo "v=$a[k] {$a['k']}", PHP_EOL;"#;
    let call = Expression::Call(FunctionId(1), vec![Expression::Text(text.as_bytes().to_vec())]);
    let (classes, mut functions) = mago_native::php::lower(&[("Made.php", source)], b"Made", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "a2-xb\nx\n  two 2$word\n;v=1.5 1.5\n0\n");

    Ok(())
}

/// PHP 8.5 prints these lines.
#[cfg(feature = "llvm")]
#[test]
fn compiled_php_and_a_text_write_an_element_to_any_target() -> Result<(), Box<dyn std::error::Error>> {
    let source = br#"<?php

class Made
{
    private string $last = '';

    private static int $total = 0;

    private function walk(): string
    {
        $out = '';
        foreach (['p' => [1, 'x' => 2], 'q' => [3, 'x' => 4]] as $key => [0 => $a, 'x' => $b]) {
            $out .= "$key$a$b ";
        }
        foreach ([[1, [2, 3]]] as list($a, list(, $b))) {
            $out .= "$a$b ";
        }
        $keys = [];
        $values = [];
        foreach (['m' => 'n'] as $keys[] => $values['v']) {
            $out .= "{$keys[0]}{$values['v']} ";
        }
        foreach (['s', 't'] as $this->last) {
        }
        foreach ([5, 6] as self::$total) {
        }
        [$c, $d] = [1, 3];
        [$c, $d] = [$d, $c];
        $last = $this->last;
        $total = self::$total;

        return $out . "$last$total $c$d\n";
    }

    private static function loose(mixed $rows): string
    {
        $out = '';
        $seen = [];
        foreach ($rows as $seen['k'] => [$a]) {
            $out .= "{$seen['k']}$a ";
        }

        return $out;
    }

    public static function start(string $text): int
    {
        $made = new Made();
        $all = $made->walk() . self::loose(['u' => [9]]) . "\n";
        eval($text);
        return 0;
    }
}
"#;
    let text = r#"
echo $all;
$o = [];
foreach ([[1, 2], [3, 4]] as [$a, $o['b']]) { echo "$a{$o['b']} "; }
foreach (['k' => 'v'] as $o['key'] => $o['value']) { echo "{$o['key']}{$o['value']} "; }
function pairs() { yield [1, 2] => [3, 4]; }
foreach (pairs() as $key => [$c, $d]) { echo "$key[0]$key[1]$c$d "; }
[$a, [$o['c']]] = [7, [8]];
echo "$a{$o['c']}", PHP_EOL;
"#;
    let call = Expression::Call(FunctionId(1), vec![Expression::Text(text.as_bytes().to_vec())]);
    let (classes, mut functions) = mago_native::php::lower(&[("Made.php", source)], b"Made", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "p12 q34 13 mn t6 31\nu9 \n12 34 kv 1234 78\n0\n");

    Ok(())
}

/// PHP 8.5 prints these lines.
#[cfg(feature = "llvm")]
#[test]
fn a_text_reads_and_writes_the_properties_of_its_own_objects_from_outside() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Made
{
    public static function start(string $text): int
    {
        eval($text);
        return 0;
    }
}
";
    let text = r#"
class Box {
    public $value = 4;
    public int $n = 1;
    public float $half = 0.5;
    public function get() { return $this->value; }
}
$box = new Box();
echo get_class($box), $box->value, $box->get(), isset($box->value) ? " set " : " unset ";
$value = 7;
$box->value = $value;
echo $box->value, $box->get(), " ";
$box->n = 5;
$box->half = 2;
echo $box->n, $box->half, " ";
try { $box->n = "x"; } catch (TypeError $e) { echo $e->getMessage(); }
echo PHP_EOL;
"#;
    let call = Expression::Call(FunctionId(1), vec![Expression::Text(text.as_bytes().to_vec())]);
    let (classes, mut functions) = mago_native::php::lower(&[("Made.php", &source[..])], b"Made", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    let printed = "Box44 set 77 52 Cannot assign string to property Box::$n of type int\n0\n";
    assert_eq!(compiled(&program)?, printed);

    Ok(())
}

/// PHP 8.5 prints these lines.
#[cfg(feature = "llvm")]
#[test]
fn a_method_that_reaches_its_end_gives_null_or_throws_php_s_type_error() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Made
{
    private static function untyped(int $n)
    {
        if ($n > 5) {
            return 'big';
        }
    }

    private static function typed(int $n): string
    {
        if ($n > 5) {
            return 'big';
        }
    }

    private static function nullable(int $n): ?int
    {
        while ($n < 0) {
            return $n;
        }
    }

    public static function start(int $n): int
    {
        $said = self::typed(9) . (self::untyped($n) === null ? ' null ' : ' other ');
        try {
            self::typed($n);
        } catch (TypeError $e) {
            $said = $said . $e->getMessage() . ' ';
        }
        try {
            self::nullable($n);
        } catch (TypeError $e) {
            $said = $said . $e->getMessage();
        }
        eval('echo $said, PHP_EOL;');
        eval('
            function fallen(): int {}
            try { fallen(); } catch (TypeError $e) { echo $e->getMessage(), PHP_EOL; }
        ');
        return 0;
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(1)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Made.php", source)], b"Made", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(
        compiled(&program)?,
        "big null Made::typed(): Return value must be of type string, none returned \
         Made::nullable(): Return value must be of type ?int, none returned\n\
         fallen(): Return value must be of type int, none returned\n0\n"
    );

    Ok(())
}

/// PHP 8.5 refuses an object of another class. The last message is of a check this compiler words itself.
#[cfg(feature = "llvm")]
#[test]
fn a_text_s_function_takes_only_an_object_of_its_parameter_s_class() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Held
{
}

class Below extends Held
{
}

class Other
{
}

class Made
{
    private static function long(Held $held, mixed $any): int
    {
        return strlen($any);
    }

    public static function start(int $n): int
    {
        $held = new Held();
        $below = new Below();
        $other = new Other();
        eval('
            interface Named {}
            class Known implements Named {}
            function held(Held $held): string { return \\'held\\'; }
            function maybe(?Held $held): ?Held { return $held; }
            function named(Named $named): string { return \\'named\\'; }
            function wrong(mixed $any): Held { return $any; }
            echo held($held), held($below), named(new Known()), PHP_EOL;
            maybe(null);
            try { held($other); } catch (TypeError $e) { echo $e->getMessage(), PHP_EOL; }
            try { maybe($other); } catch (TypeError $e) { echo $e->getMessage(), PHP_EOL; }
            try { wrong($other); } catch (TypeError $e) { echo $e->getMessage(), PHP_EOL; }
        ');
        $said = '';
        try {
            self::long($held, []);
        } catch (TypeError $e) {
            $said = $e->getMessage();
        }
        eval('echo $said, PHP_EOL;');
        return 0;
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(1)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Made.php", source)], b"Made", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(
        compiled(&program)?,
        "heldheldnamed\n\
         held(): Argument #1 ($held) must be of type Held, Other given\n\
         maybe(): Argument #1 ($held) must be of type ?Held, Other given\n\
         wrong(): Return value must be of type Held, Other returned\n\
         A value of type array where another type is taken\n0\n"
    );

    Ok(())
}

/// PHP 8.5 prints these lines.
#[cfg(feature = "llvm")]
#[test]
fn compiled_php_runs_the_generators_of_a_text() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Made
{
    public static function start(string $text): int
    {
        eval($text);
        return 0;
    }
}
";
    let text = r#"
function counted(int $from): Generator {
    $sum = 0;
    for ($i = $from; $i < $from + 3; $i++) {
        $sent = yield $i;
        $sum += $sent ?? 1;
    }
    return $sum;
}
foreach (counted(5) as $key => $value) { echo "$key:$value "; }
$run = counted(1);
echo $run->current(), $run->send(10), $run->send(20), " ";
$run->send(30);
echo $run->valid() ? "open " : "done ", $run->getReturn(), PHP_EOL;

function outer() {
    $got = yield from counted(7);
    yield 'k' => $got;
    yield from ['a' => 1, 'b' => 2];
}
foreach (outer() as $key => $value) { echo "$key=$value "; }
echo PHP_EOL;

class Held {
    private $step = 2;
    public function steps() { yield $this->step; yield $this->step * 2; }
}
foreach ((new Held())->steps() as $value) { echo $value; }

$guarded = function () {
    try { yield 1; } catch (Exception $caught) { yield $caught->getMessage(); } finally { echo " finally "; }
};
$run = $guarded();
echo " ", $run->current(), " ", $run->throw(new Exception("thrown in"));
$run->next();
try { $run->rewind(); } catch (Exception $caught) { echo $caught->getMessage(); }
echo PHP_EOL;

function inner() {
    try { yield 1; } catch (Exception $e) { yield 'inner ' . $e->getMessage(); }
}
function delegates() {
    try { yield from inner(); } catch (Exception $e) { yield 'outer ' . $e->getMessage(); }
}
$g = delegates(); $g->current();
echo $g->throw(new Exception('x')), PHP_EOL;

function fails() { yield 1; throw new Exception('stop'); }
$g = fails(); $g->current();
try { $g->next(); } catch (Exception) {}
try { $g->getReturn(); } catch (Exception $e) { echo $e->getMessage(), PHP_EOL; }

function cleans() { try { yield 1; yield 2; } finally { echo "finally "; } }
foreach (cleans() as $v) { echo $v, " "; break; }
echo "after", PHP_EOL;
$g = cleans(); $g->current(); $g = null; echo "after ";
function nested() { try { try { yield 1; } finally { echo "in "; } } finally { echo "out "; } }
function holds() { $held = nested(); foreach ($held as $v) { return $v; } }
echo holds(), PHP_EOL;

class Counted implements Iterator {
    private $at = 0;
    private $all = ['a' => 1, 'b' => 2];
    public function rewind() { $this->at = 0; }
    public function valid() { return $this->at < 2; }
    public function current() { return $this->all[$this->key()]; }
    public function key() { return $this->at == 0 ? 'a' : 'b'; }
    public function next() { $this->at++; }
}
function many() { yield from new Counted(); }
foreach (many() as $k => $v) { echo "$k=$v "; }
function held($say) { try { $self = yield 1; yield 2; } finally { echo $say; } }
function leave($say) { $g = held($say); $g->current(); $g->send($g); }
for ($i = 0; $i < 20000; $i++) { leave($i == 0 ? "closed " : ""); }
echo "end", PHP_EOL;
class Bag implements IteratorAggregate { public function getIterator(): Iterator { return new Counted(); } }
class Deferred implements IteratorAggregate { public function getIterator(): Generator { yield 'x' => 3; } }
function bags() { yield from new Bag(); yield from new Deferred(); }
foreach (bags() as $k => $v) { echo "$k=$v "; }
echo PHP_EOL;
"#;
    let call = Expression::Call(FunctionId(1), vec![Expression::Text(text.as_bytes().to_vec())]);
    let (classes, mut functions) = mago_native::php::lower(&[("Made.php", source)], b"Made", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(
        compiled(&program)?,
        "0:5 1:6 2:7 123 done 60\n0=7 1=8 2=9 k=3 a=1 b=2 \n24 1 thrown in finally Cannot rewind a generator that was already run\n\
         inner x\nCannot get return value of a generator that hasn't returned\n\
         1 finally after\nfinally after in out 1\na=1 b=2 closed end\na=1 b=2 x=3 \n0\n"
    );

    Ok(())
}

#[cfg(feature = "llvm")]
#[test]
fn compiled_php_yields_by_reference_as_php_does() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Box
{
    private $held = [1, 2];

    public function &walk()
    {
        foreach ($this->held as &$value) {
            yield $value;
        }
    }

    public function shown()
    {
        return implode(',', $this->held);
    }
}

class Made
{
    public static function start(): int
    {
        $box = new Box();
        foreach ($box->walk() as &$value) {
            $value *= 10;
        }
        unset($value);
        echo $box->shown(), PHP_EOL;
        foreach ($box->walk() as $value) {
            echo $value, ';';
        }
        echo PHP_EOL;
        return 0;
    }
}
";
    let call = Expression::Call(FunctionId(1), Vec::new());
    let (classes, mut functions) = mago_native::php::lower(&[("Made.php", source)], b"Made", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "10,20\n10;20;\n0\n");

    Ok(())
}

#[cfg(feature = "llvm")]
#[test]
fn compiled_php_s_std_class_gives_php_s_answers() -> Result<(), Box<dyn std::error::Error>> {
    let source = br"<?php

class Made
{
    public static function run(int $turns): string
    {
        $o = new stdClass();
        $o->name = 'Ada';
        $o->count = 1;
        $o->count += 2;
        $o->count++;
        $o->inner = new \stdClass;
        $o->inner->word = $o->name . '!';
        $said = $o->name . ' ' . $o->count . ' ' . $o->inner->word . PHP_EOL;
        $said .= $o->missing;
        foreach ($o as $name => $value) {
            $said .= $name . ';';
        }
        $held = (array) $o->inner;
        $said .= $held['word'] . PHP_EOL;
        $said .= (isset($o->name) ? 'y' : 'n') . (isset($o->none) ? 'y' : 'n') . PHP_EOL;
        unset($o->inner, $o->count);
        $said .= (isset($o->inner) ? 'y' : 'n') . (isset($o->count) ? 'y' : 'n') . PHP_EOL;
        $p = new stdClass($o->absent);
        $p->a = 1;
        foreach ($p as $k => $v) {
            $said .= $k;
            if ($k == 'a') {
                $p->b = 2;
            }
        }
        $said .= PHP_EOL;
        new stdClass($o->first, $o->second);
        $said .= 2 . PHP_EOL;
        try {
            new stdClass(...5);
        } catch (Error $e) {
            $said .= $e->getMessage() . PHP_EOL;
        }
        new stdClass(...[1, 2]);
        $o->nothing = null;
        foreach ($o->nothing as $v) {
        }
        // A loop in a loop takes no more stack on each turn.
        $i = 0;
        while ($i < 1000000) {
            foreach ([$i] as $v) {
            }
            $i++;
        }
        // One line reads objects whose properties stand at different places, and reads them after an `unset`.
        $first = new stdClass;
        $first->a = 'a1';
        $first->b = 'b1';
        $second = new stdClass;
        $second->b = 'b2';
        $second->a = 'a2';
        foreach ([$first, $second, $first] as $each) {
            $said .= $each->a;
            $said .= $each->b;
        }
        unset($first->a);
        foreach ([$second, $first, $second] as $each) {
            $said .= isset($each->a) ? $each->a : '-';
            $said .= $each->b;
        }
        $said .= PHP_EOL;
        try {
            $o->name->a = 1;
        } catch (Error $e) {
            $said .= $e->getMessage();
        }
        return $said;
    }
}
";
    let (classes, mut functions) = mago_native::php::lower(&[("Made.php", source)], b"Made", b"run", 1)?;
    let mut main = printing(Expression::Int(0));
    main.body = vec![
        Statement::WriteLine(vec![Part::Value(Expression::Call(FunctionId(1), vec![Expression::Int(1)]))]),
        Statement::Return(Some(Expression::Int(0))),
    ];
    functions.insert(0, main);

    let output = compiled(&Program {
        classes,
        functions,
        main: FunctionId(0),
        worker: None,
        facts: Vec::new(),
        acyclic: false,
    })?;

    assert_eq!(
        output,
        "\nWarning: Undefined property: stdClass::$missing in Made.php on line 15\n\
         \nWarning: Undefined property: stdClass::$absent in Made.php on line 24\n\
         \nWarning: Undefined property: stdClass::$first in Made.php on line 33\n\
         \nWarning: Undefined property: stdClass::$second in Made.php on line 33\n\
         \nWarning: foreach() argument must be of type array|object, null given in Made.php on line 42\n\
         Ada 4 Ada!\nname;count;inner;Ada!\nyn\nnn\nab\n2\n\
         Only arrays and Traversables can be unpacked, int given\n\
         a1b1a2b2a1b1a2b2-b1a2b2\n\
         Attempt to assign property \"a\" on string\n"
    );

    Ok(())
}

/// PHP 8.5 prints these lines.
#[cfg(feature = "llvm")]
#[test]
fn compiled_php_hands_a_callback_no_loop_takes_to_the_library() -> Result<(), Box<dyn std::error::Error>> {
    let source = br#"<?php

class Walks
{
    private static function double(int $x): int
    {
        return $x * 2;
    }

    public static function start(int $n): int
    {
        $numbers = [1, $n, 3];
        $twice = fn (int $x): int => $x * 2;
        $said = implode(",", array_map($twice, $numbers));
        $said = $said . " " . implode(",", array_map('strrev', ['xy', 'cd']));
        $said = $said . " " . implode(",", array_map(function (int $x): int {
            $next = $x + 1;

            return $next;
        }, $numbers));
        $said = $said . " " . implode(",", array_map(fn (int $a, int $b): int => $a + $b, $numbers, $numbers));
        $said = $said . " " . implode(",", array_filter($numbers, fn (int $key): bool => $key > 0, ARRAY_FILTER_USE_KEY));
        $said = $said . " " . implode(",", array_filter([0, 1, null, 2]));
        $said = $said . (array_any($numbers, $twice) ? " any" : " none");
        $said = $said . (array_all($numbers, $twice) ? " all" : " some") . "\n";
        eval('echo $said;');

        return 0;
    }
}
"#;
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(2)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Walks.php", source)], b"Walks", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "2,4,6 yx,dc 2,3,4 2,4,6 2,3 1,2 any all\n0\n");

    Ok(())
}

/// PHP 8.5 prints these lines.
#[cfg(feature = "llvm")]
#[test]
fn compiled_php_and_a_text_call_a_function_that_never_returns() -> Result<(), Box<dyn std::error::Error>> {
    let source = br#"<?php

class Stops
{
    private static function fail(string $why): never
    {
        throw new RuntimeException($why);
    }

    private static function forgets(): never
    {
    }

    private static function half(int $n): int
    {
        if ($n % 2 === 0) {
            return intdiv($n, 2);
        }

        self::fail("odd $n");
    }

    public static function start(string $text): int
    {
        $said = self::half(8);
        try {
            self::half(3);
        } catch (RuntimeException $error) {
            $said = $said . " " . $error->getMessage();
        }
        try {
            self::forgets();
        } catch (TypeError $error) {
            $said = $said . " " . $error->getMessage();
        }
        $halve = function (): never {
            self::fail("closure");
        };
        try {
            $halve();
        } catch (RuntimeException $error) {
            $said = $said . " " . $error->getMessage();
        }
        eval($text);

        return 0;
    }
}
"#;
    let text = r#"function stop(): never {} try { stop(); } catch (TypeError $e) { echo $said, " | ", $e->getMessage(), "\n"; }"#;
    let call = Expression::Call(FunctionId(1), vec![Expression::Text(text.as_bytes().to_vec())]);
    let (classes, mut functions) = mago_native::php::lower(&[("Stops.php", source)], b"Stops", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(
        compiled(&program)?,
        "4 odd 3 Stops::forgets(): never-returning method must not implicitly return closure | stop(): \
         never-returning function must not implicitly return\n0\n"
    );

    Ok(())
}

/// PHP 8.5 prints this line.
#[cfg(feature = "llvm")]
#[test]
fn two_variables_of_a_function_hold_one_value() -> Result<(), Box<dyn std::error::Error>> {
    let source = br#"<?php

class Counts
{
    private static function counted(int $start): string
    {
        $count = &$start;
        $count = $count + 1;
        $count++;
        $count += 10;
        $text = "a";
        $same = &$text;
        $same .= "b";
        for ($turn = 0; $turn < 3; $turn++) {
            $text = $text . $turn;
        }

        return $start . " " . $count . " " . $same;
    }

    public static function start(string $text): int
    {
        eval('function both($given) { $one = &$given; $one = [$one, 2]; return count($given); }');
        eval($text);

        return 0;
    }
}
"#;
    let text = r#"echo Counts::counted(5), " ", both(1), "\n";
function counted(int $start): string { $one = &$start; $one++; return $start; } echo counted(1), "\n";"#;
    let call = Expression::Call(FunctionId(1), vec![Expression::Text(text.as_bytes().to_vec())]);
    let (classes, mut functions) = mago_native::php::lower(&[("Counts.php", source)], b"Counts", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "17 17 ab012 2\n2\n0\n");

    Ok(())
}

/// PHP 8.5 prints this line.
#[cfg(feature = "llvm")]
#[test]
fn a_variable_and_an_array_s_entry_hold_one_value() -> Result<(), Box<dyn std::error::Error>> {
    let source = br#"<?php

class Held
{
    public static function counted(): array
    {
        $counts = [1, 2];
        $first = &$counts[0];
        $first = $first + 10;
        $copy = $counts;
        $total = 5;
        $counts[1] = &$total;
        $total++;
        $counts[1] = $counts[1] + 1;
        $new = &$counts[7];
        $new = "seven";

        return [$counts, $total, $copy];
    }

    public static function start(string $text): int
    {
        eval($text);

        return 0;
    }
}
"#;
    let text = r#"echo json_encode(Held::counted()), " ", filled(), "\n";
function filled(): string { $slot = &$made["a"]; $slot = 3; return json_encode($made); }"#;
    let call = Expression::Call(FunctionId(1), vec![Expression::Text(text.as_bytes().to_vec())]);
    let (classes, mut functions) = mago_native::php::lower(&[("Held.php", source)], b"Held", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "[{\"0\":11,\"1\":7,\"7\":\"seven\"},7,[11,2]] {\"a\":3}\n0\n");

    Ok(())
}

/// PHP 8.5 prints this line.
#[cfg(feature = "llvm")]
#[test]
fn an_array_keeps_a_variable_it_appends_by_reference() -> Result<(), Box<dyn std::error::Error>> {
    let source = br#"<?php

class Held
{
    private array $arrays = [];

    public function add(array &$array): void
    {
        $this->arrays[] = &$array;
        $array[] = "marked";
    }

    public static function counted(): array
    {
        $held = new Held();
        $one = [1];
        $held->add($one);
        $one[] = 2;

        return [$one, $held->arrays];
    }

    public static function start(string $text): int
    {
        eval($text);

        return 0;
    }
}
"#;
    let text = r#"echo json_encode(Held::counted()), " ", filled(), "\n";
function filled(): string { $slot = 5; $list = [1]; $list[] = &$slot; $slot = 7; return json_encode($list); }"#;
    let call = Expression::Call(FunctionId(1), vec![Expression::Text(text.as_bytes().to_vec())]);
    let (classes, mut functions) = mago_native::php::lower(&[("Held.php", source)], b"Held", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "[[1,\"marked\",2],[[1,\"marked\",2]]] [1,7]\n0\n");

    Ok(())
}

/// PHP 8.5 prints this line.
#[cfg(feature = "llvm")]
#[test]
fn a_reference_a_call_keeps_stays_the_caller_s_variable() -> Result<(), Box<dyn std::error::Error>> {
    let source = br#"<?php

interface Keeper
{
    public function keep(array &$values): void;
}

class Held implements Keeper
{
    private array $arrays = [];

    public function keep(array &$values): void
    {
        $this->arrays["key"] = &$values;
    }

    public function through(array &$values): void
    {
        $this->keep($values);
    }

    public function later(array &$values): Closure
    {
        return function () use (&$values): string {
            $values[] = "closure";

            return json_encode($values);
        };
    }

    public function add(string $mark): void
    {
        $this->arrays["key"][] = $mark;
    }

    public function kept(): string
    {
        return json_encode($this->arrays);
    }

    private static function by(Keeper $keeper): string
    {
        $one = [1];
        $keeper->keep($one);
        $one[] = 2;

        return json_encode($one);
    }

    public static function counted(): array
    {
        $held = new Held();
        $keyed = [1];
        $held->keep($keyed);
        $keyed[] = 2;
        $held->add("kept");
        $first = [json_encode($keyed), $held->kept()];

        $nested = new Held();
        $passed = [3];
        $nested->through($passed);
        $passed[] = 4;
        $nested->add("kept");
        $second = [json_encode($passed), $nested->kept()];

        $closed = [5];
        $call = $held->later($closed);
        $closed[] = 6;
        $third = [$call(), json_encode($closed)];

        $entry = new Held();
        $list = ["a" => [7]];
        $entry->keep($list["a"]);
        $list["a"][] = 8;
        $entry->add("kept");

        return [$first, $second, $third, self::by(new Held()), json_encode($list), $entry->kept()];
    }

    public static function start(string $text): int
    {
        eval($text);

        return 0;
    }
}
"#;
    let text = r#"echo json_encode(Held::counted()), "\n";"#;
    let call = Expression::Call(FunctionId(1), vec![Expression::Text(text.as_bytes().to_vec())]);
    let (classes, mut functions) = mago_native::php::lower(&[("Held.php", source)], b"Held", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    let expected = concat!(
        r#"[["[1,2,\"kept\"]","{\"key\":[1,2,\"kept\"]}"],"#,
        r#"["[3,4,\"kept\"]","{\"key\":[3,4,\"kept\"]}"],"#,
        r#"["[5,6,\"closure\"]","[5,6,\"closure\"]"],"#,
        r#""[1,2]","{\"a\":[7,8,\"kept\"]}","{\"key\":[7,8,\"kept\"]}"]"#,
        "\n0\n",
    );
    assert_eq!(compiled(&program)?, expected);

    Ok(())
}

#[test]
fn a_property_passed_to_a_call_that_keeps_its_reference_is_refused() {
    let source = b"<?php

class Held
{
    private array $list = [];
    private array $arrays = [];

    public function keep(array &$values): void
    {
        $this->arrays[] = &$values;
    }

    public static function counted(): void
    {
        $held = new Held();
        $held->keep($held->list);
    }
}
";
    let refused =
        mago_native::php::lower(&[("Held.php", source)], b"Held", b"counted", 1).err().map(|why| why.construct);

    assert_eq!(refused, Some("A property passed by reference to a call that keeps the reference"));
}

/// PHP 8.5 prints these lines.
#[cfg(feature = "llvm")]
#[test]
fn a_closure_and_a_text_s_statements_hold_a_variable_by_reference() -> Result<(), Box<dyn std::error::Error>> {
    let source = br#"<?php

class Tally
{
    public static function counted(): string
    {
        $count = 0;
        $add = function (int $by) use (&$count) { $count = $count + $by; };
        $add(2);
        $add(3);
        $count++;
        $later = 1;
        $read = function () use (&$later) { return $later; };
        $later = 2;
        return $count . " " . $read();
    }

    public static function start(string $text): int
    {
        $seen = 1;
        eval($text);

        return $seen;
    }
}
"#;
    let text = r#"function pushed(array &$list, ?int &$count = 0) { $list[] = "b"; $count++; }
$found = 0; $keep = function () use (&$found) {}; preg_match("/b+/", "abba", $found); echo $found[0], " "; function bumped(&$x) { $x++; echo $x; } $n = 1; call_user_func("bumped", $n); echo $n, " "; $held = ["a"]; pushed($held, $calls); pushed($held, $calls); pushed($held); echo implode("", $held), $calls, " ";
$other = &$seen; $other = 9; $one = 1; $two = &$one; $two++; $total = 0;
$sum = function (int $by) use (&$total) { $total += $by; };
$sum(4); $self = &$self;
echo Tally::counted(), " ", $one, " ", $total, "\n";"#;
    let call = Expression::Call(FunctionId(1), vec![Expression::Text(text.as_bytes().to_vec())]);
    let (classes, mut functions) = mago_native::php::lower(&[("Tally.php", source)], b"Tally", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "bb 21 abbb2 6 2 2 4\n9\n");

    Ok(())
}

/// PHP 8.5 prints this line.
#[cfg(feature = "llvm")]
#[test]
fn a_variadic_parameter_takes_the_arguments_left_over() -> Result<(), Box<dyn std::error::Error>> {
    let source = br#"<?php

function added(int ...$numbers): int
{
    $sum = 0;
    foreach ($numbers as $number) {
        $sum += $number;
    }

    return $sum;
}

class Path
{
    private array $parts = [];

    public function __construct(string ...$parts)
    {
        $this->parts = $parts;
    }

    public function join(string $separator, ...$more): string
    {
        $said = "";
        foreach ($this->parts as $part) {
            $said .= $separator . $part;
        }
        foreach ($more as $part) {
            $said .= $separator . $part;
        }

        return $said;
    }

    public static function counted(float ...$numbers): int
    {
        return count($numbers);
    }

    public static function said(int $n): string
    {
        $path = new Path("a", "b");
        $rest = ["x", "y"];
        $said = $path->join("/", "c") . " " . $path->join("-") . " " . $path->join("+", ...$rest);

        return $said . " " . self::counted(1, 2.5, $n) . " " . self::counted() . " " . added(1, $n, 3);
    }

    public static function start(string $text): int
    {
        eval($text);

        return 0;
    }
}
"#;
    let text = r#"echo Path::said(5), "\n";"#;
    let call = Expression::Call(FunctionId(1), vec![Expression::Text(text.as_bytes().to_vec())]);
    let (classes, mut functions) = mago_native::php::lower(&[("Path.php", source)], b"Path", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "/a/b/c -a-b +a+b+x+y 3 0 9\n0\n");

    Ok(())
}

/// PHP 8.5 prints this line.
#[cfg(feature = "llvm")]
#[test]
fn a_parameter_by_reference_writes_the_variable_it_is_given() -> Result<(), Box<dyn std::error::Error>> {
    let source = br#"<?php

function filled(array &$out, string $word): void
{
    $out[] = $word;
}

class Refs
{
    public int $held = 5;

    private static function renamed(string $word): string
    {
        self::named($word);

        return $word;
    }

    private static function bumped(int &$number, int $by = 1): int
    {
        $number += $by;
        $number++;

        return $by;
    }

    private static function named(?string &$name = null): void
    {
        $name = "set";
    }

    private function walk(int $depth, array &$seen): void
    {
        $seen[] = $depth;
        if ($depth > 0) {
            $this->walk($depth - 1, $seen);
        }
    }

    public static function said(): string
    {
        $list = [];
        filled($list, "a");
        filled($list, "b");
        $count = 1;
        $sum = self::bumped($count) + self::bumped($count, 3);
        self::named($missing);
        self::named();
        $seen = [];
        (new Refs())->walk(2, $seen);

        $box = new Refs();
        $rows = ["a" => 1];
        self::bumped($box->held);
        self::bumped($rows["a"]);
        $parts = $box->held . " " . $rows["a"] . " " . self::renamed("old");

        return implode(",", $list) . " " . $count . " " . $sum . " " . $missing . " " . implode(",", $seen) . " " . $parts;
    }

    public static function start(string $text): int
    {
        eval($text);

        return 0;
    }
}
"#;
    let text = r#"echo Refs::said(), "\n";"#;
    let call = Expression::Call(FunctionId(1), vec![Expression::Text(text.as_bytes().to_vec())]);
    let (classes, mut functions) = mago_native::php::lower(&[("Refs.php", source)], b"Refs", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "a,b 7 4 set 2,1,0 7 3 set\n0\n");

    Ok(())
}

/// PHP 8.5 prints this line.
#[cfg(feature = "llvm")]
#[test]
fn a_nullable_property_the_constructor_leaves_unset_throws_until_it_is_written()
-> Result<(), Box<dyn std::error::Error>> {
    let source = br#"<?php

class Late
{
    public ?string $name;
    public mixed $any;

    private function forget(): void
    {
        unset($this->name);
    }

    private function read(): string
    {
        try {
            return json_encode($this->name);
        } catch (Error $error) {
            return $error->getMessage();
        }
    }

    public static function said(): string
    {
        $late = new Late();
        $said = $late->read() . "|" . json_encode([isset($late->name), isset($late->any), $late->name ?? "none"]);
        $late->name = null;
        $said .= "|" . $late->read();
        $late->name = "n";
        $said .= "|" . $late->read();
        $late->forget();

        return $said . "|" . $late->read();
    }

    public static function start(string $text): int
    {
        eval($text);

        return 0;
    }
}
"#;
    let text = r#"echo Late::said(), "\n";"#;
    let call = Expression::Call(FunctionId(1), vec![Expression::Text(text.as_bytes().to_vec())]);
    let (classes, mut functions) = mago_native::php::lower(&[("Late.php", source)], b"Late", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    let unset = "Typed property Late::$name must not be accessed before initialization";
    assert_eq!(compiled(&program)?, format!("{unset}|[false,false,\"none\"]|null|\"n\"|{unset}\n0\n"));

    Ok(())
}

/// PHP 8.5 prints this line.
#[cfg(feature = "llvm")]
#[test]
fn a_superglobal_is_one_value_that_every_function_reads_and_writes() -> Result<(), Box<dyn std::error::Error>> {
    let source = br#"<?php

function named(string $name): string
{
    return $_ENV[$name] ?? "none";
}

class Server
{
    private static function written(): void
    {
        $_ENV["SHARP_TEST"] = "set";
        $_SERVER["counts"]["x"] = 1;
        $_SERVER["counts"]["x"] += 2;
        $_SESSION["k"] = "s";
    }

    public static function said(): string
    {
        $before = isset($_ENV["SHARP_TEST"], $_SESSION);
        self::written();
        $read = fn() => $_SERVER["counts"]["x"] . $_SESSION["k"];
        $said = json_encode($before) . named("SHARP_TEST") . $read() . count($_GET);
        unset($_ENV["SHARP_TEST"]);

        return $said . named("SHARP_TEST") . json_encode(isset($_SERVER["PATH"], $_SERVER["argv"][0]));
    }

    public static function start(string $text): int
    {
        eval($text);

        return 0;
    }
}
"#;
    let text = r#"echo Server::said(), "\n";"#;
    let call = Expression::Call(FunctionId(1), vec![Expression::Text(text.as_bytes().to_vec())]);
    let (classes, mut functions) = mago_native::php::lower(&[("Server.php", source)], b"Server", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "falseset3s0nonetrue\n0\n");

    Ok(())
}

/// PHP 8.5 prints this line.
#[cfg(feature = "llvm")]
#[test]
fn a_type_that_names_a_class_no_file_declares_takes_no_other_value() -> Result<(), Box<dyn std::error::Error>> {
    let source = br#"<?php

class Mailer extends \Acme\Mail {}

class Job
{
    private Logger $logger;

    public function __construct(private ?Clock $clock = null) {}

    private function log(Logger $logger): string
    {
        return "logged";
    }

    private function made(): string
    {
        try {
            return \Acme\Mail::send($this->log("x")) . "sent";
        } catch (\Acme\Refused) {
            return "caught";
        } catch (Error $error) {
            try {
                new Mailer();

                return "made";
            } catch (Error $again) {
                return $error->getMessage() . "," . $again->getMessage();
            }
        }
    }

    private function started(): string
    {
        try {
            return get_debug_type($this->logger);
        } catch (Error $error) {
            return $error->getMessage();
        }
    }

    public static function said(): string
    {
        $job = new Job();
        try {
            $said = $job->log("text");
        } catch (TypeError) {
            $said = "refused";
        }

        return $said . "|" . json_encode($job->clock === null) . "|" . $job->started() . "|" . $job->made();
    }

    public static function start(string $text): int
    {
        eval($text);

        return 0;
    }
}
"#;
    let text = r#"echo Job::said(), "\n";"#;
    let call = Expression::Call(FunctionId(1), vec![Expression::Text(text.as_bytes().to_vec())]);
    let (classes, mut functions) = mago_native::php::lower(&[("Job.php", source)], b"Job", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    let unset = "Typed property Job::$logger must not be accessed before initialization";
    let missing = "Class \"Acme\\Mail\" not found";
    assert_eq!(compiled(&program)?, format!("refused|true|{unset}|{missing},{missing}\n0\n"));

    Ok(())
}

/// PHP 8.5 prints this line.
#[cfg(feature = "llvm")]
#[test]
fn a_value_of_any_type_is_an_object_where_an_object_is_declared() -> Result<(), Box<dyn std::error::Error>> {
    let source = br#"<?php

class Held
{
    private static function object(mixed $value): object
    {
        return $value;
    }

    public static function said(): string
    {
        $said = self::object(new Held()) instanceof Held ? "object" : "none";
        try {
            self::object(1);
        } catch (TypeError) {
            $said .= "|refused";
        }

        return $said;
    }

    public static function start(string $text): int
    {
        eval($text);

        return 0;
    }
}
"#;
    let text = r#"echo Held::said(), "\n";"#;
    let call = Expression::Call(FunctionId(1), vec![Expression::Text(text.as_bytes().to_vec())]);
    let (classes, mut functions) = mago_native::php::lower(&[("Held.php", source)], b"Held", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "object|refused\n0\n");

    Ok(())
}

/// PHP 8.5 prints this line.
#[cfg(feature = "llvm")]
#[test]
fn a_typed_static_property_with_no_first_value_throws_until_it_is_written() -> Result<(), Box<dyn std::error::Error>> {
    let source = br#"<?php

class Held
{
    private static Held $one;
    private static int $count;
    private static array $list;
    private static ?string $name;
    private Held $next;

    private function after(): string
    {
        $this->next ??= new Held();

        return get_debug_type($this->next);
    }

    private static function read(int $which): string
    {
        try {
            if ($which === 0) {
                return get_debug_type(self::$one);
            }
            if ($which === 1) {
                return json_encode(self::$count);
            }
            if ($which === 2) {
                return json_encode(self::$list);
            }

            return json_encode(self::$name);
        } catch (Error $error) {
            return $error->getMessage();
        }
    }

    public static function said(): string
    {
        $said = json_encode([isset(self::$one), isset(self::$count), isset(self::$list), isset(self::$name)]);
        $said .= self::read(0) . "|" . self::read(1) . "|" . self::read(2) . "|" . self::read(3);
        $said .= json_encode([self::$count ?? 7, self::$name ?? "none"]);
        self::$one ??= new Held();
        self::$count = 1;
        self::$list["a"] = 2;
        self::$name = null;

        return $said . "|" . self::read(0) . self::read(1) . self::read(2) . self::read(3) . (new Held())->after();
    }

    public static function start(string $text): int
    {
        eval($text);

        return 0;
    }
}
"#;
    let text = r#"echo Held::said(), "\n";"#;
    let call = Expression::Call(FunctionId(1), vec![Expression::Text(text.as_bytes().to_vec())]);
    let (classes, mut functions) = mago_native::php::lower(&[("Held.php", source)], b"Held", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    let unset = |name: &str| format!("Typed static property Held::${name} must not be accessed before initialization");
    let thrown = [unset("one"), unset("count"), unset("list"), unset("name")].join("|");
    let expected = format!("[false,false,false,false]{thrown}[7,\"none\"]|Held1{{\"a\":2}}nullHeld\n0\n");
    assert_eq!(compiled(&program)?, expected);

    Ok(())
}

/// PHP 8.5 prints this line.
#[cfg(feature = "llvm")]
#[test]
fn an_array_that_another_array_holds_is_written_in_place() -> Result<(), Box<dyn std::error::Error>> {
    let source = br#"<?php

class Deep
{
    private array $seen = [];
    private static array $made = [];
    public int $typed;
    public ?Deep $next = null;

    private function key(string $key): string
    {
        $this->seen["keys"][] = $key;

        return $key;
    }

    public static function said(): string
    {
        $deep = new Deep();
        $deep->seen["a"][] = "one";
        $deep->seen["a"][] = "two";
        $deep->seen[$deep->key("b")][$deep->key("c")]["d"] = count($deep->seen["a"]);
        $deep->seen["a"][] = $deep->seen["a"][0];
        $deep->seen["once"]["y"] ??= "first";
        $deep->seen["once"]["y"] ??= "second";
        $deep->seen["n"]["x"]++;
        $deep->seen["n"]["x"] += 5;
        $deep->seen["n"]["x"]--;
        $deep->seen["n"]["s"] .= "ab";
        $deep->seen["n"]["s"] .= $deep->key("c");
        unset($deep->seen["b"]["c"]["d"], $deep->seen["gone"]["x"]["y"], $deep->seen["n"]["s"]);
        $kept = $deep->seen["kept"]["k"] ??= "made";
        $text = "abc";
        $text[0] = "X";
        $text[-1] = "Zq";
        $text[5] = 7;
        $text[-20] = "!";
        $shared = ["a" => ["n" => 1], "b" => 2, "c" => 3];
        $other = function () use (&$shared) {
            unset($shared["b"], $shared["a"]["gone"]);
            $shared["a"]["n"]++;
            ++$shared["c"];
        };
        $other();
        $mail = ["p" => [["to" => []]]];
        $mail["p"][]["to"][]["email"] = $text;
        array_shift($deep->seen["a"]);
        $nothing = null;
        $word = "word";
        $asked = [
            isset($deep->seen), isset($deep->typed), isset($deep->next), isset($deep->next->seen), isset($word),
            isset($nothing), isset($word, $deep->seen["a"]), isset($deep->seen["gone"]["x"]["y"]),
            isset($deep->seen["kept"]["k"], $deep->seen["kept"]["gone"]), isset(self::$made["list"]),
        ];
        $counts = ["a" => 1];
        $counts["a"] += 2;
        $counts["a"] *= 4;
        $counts["a"]--;
        $counts["b"]++;
        self::$made["list"][] = 1;
        $local = [[1]];
        $copy = $local;
        $local[0][] = 2;
        $local[1][0] = $local;

        return json_encode($mail) . $text . json_encode($shared) . json_encode($asked) . $kept . json_encode($counts) . json_encode($deep->seen) . json_encode(self::$made) . json_encode($copy) . json_encode($local);
    }

    public static function start(string $text): int
    {
        eval($text);

        return 0;
    }
}
"#;
    let text = r#"echo Deep::said(), "\n";"#;
    let call = Expression::Call(FunctionId(1), vec![Expression::Text(text.as_bytes().to_vec())]);
    let (classes, mut functions) = mago_native::php::lower(&[("Deep.php", source)], b"Deep", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    let said = concat!(
        r#"{"p":[{"to":[]},{"to":[{"email":"XbZ  7"}]}]}XbZ  7{"a":{"n":2},"c":4}[true,false,false,false,true,false,true,false,false,false]made{"a":11,"b":1}"#,
        r#"{"a":["two","one"],"keys":["b","c","c"],"b":{"c":[]},"once":{"y":"first"},"#,
        r#""n":{"x":5},"kept":{"k":"made"}}"#,
        r#"{"list":[1]}[[1]][[1,2],[[[1,2]]]]"#,
    );
    assert_eq!(compiled(&program)?, format!("{said}\n0\n"));

    Ok(())
}

/// PHP 8.5 prints this line.
#[cfg(feature = "llvm")]
#[test]
fn a_call_names_its_arguments_and_spreads_an_array_into_a_variadic_parameter() -> Result<(), Box<dyn std::error::Error>>
{
    let source = br#"<?php

function joined(string $first = "a", bool $second = false, string $third = "c"): string
{
    return $first . ($second ? "1" : "0") . $third;
}

class Part
{
    public function __construct(public string $name)
    {
    }
}

class Sums
{
    private static function mixedOnes(mixed ...$values): int
    {
        return count($values);
    }

    private static function added(int ...$numbers): int
    {
        $sum = 0;
        foreach ($numbers as $number) {
            $sum += $number;
        }

        return $sum;
    }

    private static function names(Part ...$parts): string
    {
        $said = "";
        foreach ($parts as $part) {
            $said .= $part->name;
        }

        return $said;
    }

    private static function padded(int $width = 2, string $with = "-"): string
    {
        return $width . $with;
    }

    public static function said(): string
    {
        $numbers = [1, 2];
        $parts = [new Part("x"), new Part("y")];
        $said = self::mixedOnes(...$numbers) . " " . self::added(10, ...$numbers) . " " . self::names(...$parts);
        $said = $said . " " . self::padded(with: "+") . " " . self::padded(with: "*", width: 5);

        return $said . " " . joined(third: "z") . " " . joined("q", third: "r") . " " . joined(second: true, first: "w");
    }

    public static function start(string $text): int
    {
        eval($text);

        return 0;
    }
}
"#;
    let text = r#"echo Sums::said(), "\n";"#;
    let call = Expression::Call(FunctionId(1), vec![Expression::Text(text.as_bytes().to_vec())]);
    let (classes, mut functions) = mago_native::php::lower(&[("Sums.php", source)], b"Sums", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "2 13 xy 2+ 5* a0z q0r w1c\n0\n");

    Ok(())
}

/// PHP 8.5 prints this line.
#[cfg(feature = "llvm")]
#[test]
fn a_property_with_no_type_is_null_until_it_is_set() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Waits
{
    public $later;
    public $first, $second;

    public function __construct()
    {
        $this->first = 1;
    }

    public static function made(): Waits
    {
        return new Waits();
    }

    public static function start(string $text): int
    {
        eval($text);

        return 0;
    }
}
";
    let text = r#"$waits = Waits::made(); echo serialize($waits), " "; var_dump($waits->later);
class Lazy { public $none; public function set() { $this->none = 2; } } $lazy = new Lazy(); echo serialize($lazy), "\n";"#;
    let call = Expression::Call(FunctionId(1), vec![Expression::Text(text.as_bytes().to_vec())]);
    let (classes, mut functions) = mago_native::php::lower(&[("Waits.php", source)], b"Waits", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(
        compiled(&program)?,
        "O:5:\"Waits\":3:{s:5:\"later\";N;s:5:\"first\";i:1;s:6:\"second\";N;} NULL\nO:4:\"Lazy\":1:{s:4:\"none\";N;}\n0\n"
    );

    Ok(())
}

/// PHP 8.5 prints these lines.
#[cfg(feature = "llvm")]
#[test]
fn an_object_serialized_twice_is_written_once_however_it_is_reached() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Kept
{
    public static function referenced(): array
    {
        $one = new Kept();
        $list = [0, 0];
        $list[0] = &$one;
        $list[1] = &$one;

        return $list;
    }

    public static function start(string $text): int
    {
        eval($text);

        return 0;
    }
}
";
    let text = r#"class Pair { public $left; public $right; }
function twice() { $one = new Kept(); return [$one, $one]; }
function nested() { $inner = [new Kept()]; return [$inner, $inner, new Kept()]; }
function fields() { $pair = new Pair(); $pair->left = new Kept(); $pair->right = $pair->left; return [$pair]; }
function itself() { $pair = new Pair(); $pair->left = [$pair]; return $pair; }
foreach ([twice(), nested(), fields(), itself(), Kept::referenced(), [new Kept(), new Kept()]] as $value) {
    echo serialize($value), "\n";
}"#;
    let call = Expression::Call(FunctionId(1), vec![Expression::Text(text.as_bytes().to_vec())]);
    let (classes, mut functions) = mago_native::php::lower(&[("Kept.php", source)], b"Kept", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(
        compiled(&program)?,
        "a:2:{i:0;O:4:\"Kept\":0:{}i:1;r:2;}\n\
    a:3:{i:0;a:1:{i:0;O:4:\"Kept\":0:{}}i:1;a:1:{i:0;r:3;}i:2;O:4:\"Kept\":0:{}}\n\
    a:1:{i:0;O:4:\"Pair\":2:{s:4:\"left\";O:4:\"Kept\":0:{}s:5:\"right\";r:3;}}\n\
    O:4:\"Pair\":2:{s:4:\"left\";a:1:{i:0;r:1;}s:5:\"right\";N;}\n\
    a:2:{i:0;O:4:\"Kept\":0:{}i:1;R:2;}\n\
    a:2:{i:0;O:4:\"Kept\":0:{}i:1;O:4:\"Kept\":0:{}}\n\
    0\n"
    );

    Ok(())
}

#[cfg(feature = "llvm")]
#[test]
fn a_text_s_unset_properties_throw_until_a_write() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Made
{
    public static function run(string $code): int
    {
        eval($code);
        return 0;
    }
}
";
    let text = br"class Money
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
        $answer = (int) ($answer * 10 + \strlen($account->read()) + $account->fee->cents);
        $account->close();

        return $answer * 10 + $account->refused();
    }
}
echo Account::run('four');
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Text(text.to_vec())]);
    let (classes, mut functions) = mago_native::php::lower(&[("Made.php", source)], b"Made", b"run", 1)?;
    functions.insert(0, printing(call));
    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };

    assert_eq!(compiled(&program)?, "1810\n");

    Ok(())
}

#[cfg(feature = "llvm")]
#[test]
fn a_text_s_variables_that_change_their_type_give_php_s_answers() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Made
{
    public static function run(string $code): int
    {
        eval($code);
        return 0;
    }
}
";
    let text = br"class Swap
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
echo Swap::run(4);
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Text(text.to_vec())]);
    let (classes, mut functions) = mago_native::php::lower(&[("Made.php", source)], b"Made", b"run", 1)?;
    functions.insert(0, printing(call));
    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };

    assert_eq!(compiled(&program)?, "44470\n");

    Ok(())
}

/// The line PHP 8.5 prints for the same code.
#[cfg(feature = "llvm")]
#[test]
fn a_package_s_static_properties_start_as_their_first_values() -> Result<(), Box<dyn std::error::Error>> {
    let source: &[u8] = b"<?php

class Registry
{
    private const DEFAULTS = ['b' => 2];
    private static array $seen = [];
    private static array $known = self::DEFAULTS;
    protected static string $name = 'ada';
    private static int|false $last = false;
    private static $rate = 1.5;

    public static function add(string $word): string
    {
        self::$seen[] = $word;
        self::$known[$word] = count(self::$seen);
        $before = self::$last === false ? 'none' : (string) self::$last;
        self::$last = count(self::$seen);
        self::$name .= '!';

        return self::$name . ' ' . $before . ' ' . count(self::$known) . ' ' . self::$known['b'] . ' ' . self::$rate;
    }

    public static function run(int $turns): string
    {
        return self::add('x') . ';' . self::add('y');
    }
}
";
    let text = Expression::Call(FunctionId(1), vec![Expression::Int(1)]);
    let main = Function {
        name: b"App\\Commands::main".to_vec(),
        parameters: 0,
        locals: Vec::new(),
        returns: Some(Type::Int),
        asynchronous: false,
        yields: None,
        body: vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(Expression::Int(0)))],
    };
    let (classes, mut functions) = mago_native::php::lower(&[("Registry.php", source)], b"Registry", b"run", 1)?;
    functions.insert(0, main);

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "ada! none 2 2 1.5;ada!! 1 3 2 1.5\n");

    Ok(())
}

/// The line PHP 8.5 prints for the same code.
#[cfg(feature = "llvm")]
#[test]
fn static_names_the_class_s_own_member_where_no_class_below_declares_it_again() -> Result<(), Box<dyn std::error::Error>>
{
    let source: &[u8] = b"<?php

class Base
{
    public const KIND = 'kind';
    protected static int $made = 0;

    public static function word(): string
    {
        return 'word';
    }

    public static function show(): string
    {
        static::$made += 1;

        return static::KIND . ' ' . static::word() . ' ' . static::$made;
    }
}

class More extends Base
{
    public static function run(int $turns): string
    {
        return More::show() . ';' . Base::show();
    }
}
";
    let text = Expression::Call(FunctionId(1), vec![Expression::Int(1)]);
    let main = Function {
        name: b"App\\Commands::main".to_vec(),
        parameters: 0,
        locals: Vec::new(),
        returns: Some(Type::Int),
        asynchronous: false,
        yields: None,
        body: vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(Expression::Int(0)))],
    };
    let (classes, mut functions) = mago_native::php::lower(&[("More.php", source)], b"More", b"run", 1)?;
    functions.insert(0, main);

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "kind word 1;kind word 2\n");

    Ok(())
}

#[cfg(feature = "llvm")]
#[test]
fn a_text_s_unset_numbers_and_retyped_values_give_php_s_answers() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Made
{
    public static function run(string $code): int
    {
        eval($code);
        return 0;
    }
}
";
    let text = br"class Tally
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
        $this->items = [1, 2, $this->count];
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
echo Tally::run(4);
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Text(text.to_vec())]);
    let (classes, mut functions) = mago_native::php::lower(&[("Made.php", source)], b"Made", b"run", 1)?;
    functions.insert(0, printing(call));
    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };

    assert_eq!(compiled(&program)?, "1040140\n");

    Ok(())
}

/// The line PHP 8.5 prints for the same code.
#[cfg(feature = "llvm")]
#[test]
fn a_write_of_a_property_with_a_set_hook_calls_the_hook() -> Result<(), Box<dyn std::error::Error>> {
    let source: &[u8] = b"<?php

class Bag
{
    public int $writes = 0;

    public string $name = 'none' {
        set {
            $this->writes += 1;
            $this->name = $value . '!';
        }
    }

    public int $size = 0 {
        set(int $given) => $given * 2;
    }

    public static function run(int $turns): string
    {
        $bag = new Bag();
        $said = $bag->name . $bag->writes;
        $bag->name = 'ada';
        $bag->name .= '?';
        $bag->size = 4;

        return $said . ' ' . $bag->name . ' ' . $bag->writes . ' ' . $bag->size;
    }
}
";
    let text = Expression::Call(FunctionId(1), vec![Expression::Int(1)]);
    let main = Function {
        name: b"App\\Commands::main".to_vec(),
        parameters: 0,
        locals: Vec::new(),
        returns: Some(Type::Int),
        asynchronous: false,
        yields: None,
        body: vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(Expression::Int(0)))],
    };
    let (classes, mut functions) = mago_native::php::lower(&[("Bag.php", source)], b"Bag", b"run", 1)?;
    functions.insert(0, main);

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "none0 ada!?! 2 8\n");

    Ok(())
}

#[test]
fn a_text_runs_the_bitwise_operators_as_php_does() -> Result<(), Box<dyn std::error::Error>> {
    let file = std::env::temp_dir().join("sharp-interpret-bitwise.php");
    let text = "<?php $a = 6; $b = '3'; echo $a | 1, ',', $a & 3, ',', $a ^ 5, ',', $a << 2, ',', $a >> 1, ',', ~$a, ',', \
        $b | 4, ',', 'AB' | '  ', ',', 1 << 70, ','; $a |= 9; $a &= 13; $a ^= 1; $a <<= 3; $a >>= 1; echo $a;";
    std::fs::write(&file, text)?;
    let mut output = Vec::new();
    mago_native::eval::include(&file, false, &mut output)?;
    assert_eq!(String::from_utf8(output)?, "7,2,3,24,3,-7,7,ab,0,48");

    Ok(())
}

/// The line PHP 8.5 prints for the same code.
#[cfg(feature = "llvm")]
#[test]
fn a_package_s_bitwise_operators_give_php_s_answers() -> Result<(), Box<dyn std::error::Error>> {
    let source: &[u8] = b"<?php

class Bits
{
    public static function run(int $a): string
    {
        $b = '3';
        $line = ($a | 1) . ',' . ($a & 3) . ',' . ($a ^ 5) . ',' . ($a << 2) . ',' . ($a >> 1) . ',' . ~$a;
        $line .= ',' . ($b | 4) . ',' . ('AB' | '  ') . ',' . (1 << 70) . ',';
        $a |= 9;
        $a &= 13;
        $a ^= 1;
        $a <<= 3;
        $a >>= 1;

        return $line . $a;
    }
}
";
    let text = Expression::Call(FunctionId(1), vec![Expression::Int(6)]);
    let main = Function {
        name: b"App\\Commands::main".to_vec(),
        parameters: 0,
        locals: Vec::new(),
        returns: Some(Type::Int),
        asynchronous: false,
        yields: None,
        body: vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(Expression::Int(0)))],
    };
    let (classes, mut functions) = mago_native::php::lower(&[("Bits.php", source)], b"Bits", b"run", 1)?;
    functions.insert(0, main);

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "7,2,3,24,3,-7,7,ab,0,48\n");

    Ok(())
}

/// The line PHP 8.5 prints for the same code.
#[cfg(feature = "llvm")]
#[test]
fn a_package_s_null_coalesce_takes_the_right_side_where_there_is_no_value() -> Result<(), Box<dyn std::error::Error>> {
    let source: &[u8] = b"<?php

class Box
{
    public ?string $word = null;
    private static array $held = ['a' => 1];

    public static function name(?string $name): string
    {
        return $name ?? 'none';
    }

    public static function run(int $turns): string
    {
        $box = new Box();
        $list = ['x' => [1 => 'one']];

        return Box::name(null) . Box::name('ada') . ($box->word ?? 'w') . ($list['x'][1] ?? 'no')
            . ($list['y'][1] ?? 'no') . (self::$held['a'] ?? 2) . (self::$held['b'] ?? 2);
    }
}
";
    let text = Expression::Call(FunctionId(1), vec![Expression::Int(1)]);
    let main = Function {
        name: b"App\\Commands::main".to_vec(),
        parameters: 0,
        locals: Vec::new(),
        returns: Some(Type::Int),
        asynchronous: false,
        yields: None,
        body: vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(Expression::Int(0)))],
    };
    let (classes, mut functions) = mago_native::php::lower(&[("Box.php", source)], b"Box", b"run", 1)?;
    functions.insert(0, main);

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "noneadawoneno12\n");

    Ok(())
}

/// The line PHP 8.5 prints for the same code.
#[cfg(feature = "llvm")]
#[test]
fn a_package_s_compare_power_and_word_operators_give_php_s_answers() -> Result<(), Box<dyn std::error::Error>> {
    let source: &[u8] = b"<?php

class Sum
{
    public static function run(int $a): string
    {
        $word = 'b';
        $line = ($a <=> 2) . ',' . ($word <=> 'c') . ',' . $a ** 2 . ',' . 2 ** -1 . ',' . 2 ** 64 . ',';
        $line .= (int) ($a > 1 and $a < 3) . (int) ($a > 9 or $a > 1) . (int) ($a > 1 xor $a > 2) . ',';
        $a **= 3;

        return $line . $a;
    }
}
";
    let text = Expression::Call(FunctionId(1), vec![Expression::Int(6)]);
    let main = Function {
        name: b"App\\Commands::main".to_vec(),
        parameters: 0,
        locals: Vec::new(),
        returns: Some(Type::Int),
        asynchronous: false,
        yields: None,
        body: vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(Expression::Int(0)))],
    };
    let (classes, mut functions) = mago_native::php::lower(&[("Sum.php", source)], b"Sum", b"run", 1)?;
    functions.insert(0, main);

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "1,-1,36,0.5,1.844674407371E+19,010,216\n");

    Ok(())
}

#[test]
fn a_text_reads_the_cases_of_an_enum() -> Result<(), Box<dyn std::error::Error>> {
    let file = std::env::temp_dir().join("sharp-interpret-cases.php");
    let text = "<?php enum Pips: string { case Hearts = 'h'; case Spades = 's'; } $one = Pips::Hearts; \
        echo $one->name, $one->value, (int) ($one === Pips::Hearts), (int) ($one === Pips::Spades), \
        (int) ($one instanceof Pips), count(Pips::cases());";
    std::fs::write(&file, text)?;
    let mut output = Vec::new();
    mago_native::eval::include(&file, false, &mut output)?;
    assert_eq!(String::from_utf8(output)?, "Heartsh1012");

    Ok(())
}

#[test]
fn a_text_s_property_with_no_type_starts_as_null() -> Result<(), Box<dyn std::error::Error>> {
    let file = std::env::temp_dir().join("sharp-interpret-untyped.php");
    let text = "<?php class Shelf { public $held; public ?int $set; public function __construct() { $this->set = 1; } } \
        $box = new Shelf(); echo (int) ($box->held === null), $box->set; $box->held = 'a'; echo $box->held;";
    std::fs::write(&file, text)?;
    let mut output = Vec::new();
    mago_native::eval::include(&file, false, &mut output)?;
    assert_eq!(String::from_utf8(output)?, "11a");

    Ok(())
}

#[test]
fn a_text_runs_the_operators_only_php_has() -> Result<(), Box<dyn std::error::Error>> {
    let file = std::env::temp_dir().join("sharp-interpret-operators.php");
    let text = "<?php $a = 6; $b = 3; $s = 'AB'; \
        echo $a & $b, $a | $b, $a ^ $b, $a << $b, $a >> 1, $a ** $b, $a <=> $b, ~$a, '|', $s | '  ', '|'; \
        $a &= 3; $a <<= 4; $a /= 2; $a **= 2; echo $a, '|', +'7', @$b, (int) (true xor false), (false or true and true);";
    std::fs::write(&file, text)?;
    let mut output = Vec::new();
    mago_native::eval::include(&file, false, &mut output)?;
    assert_eq!(String::from_utf8(output)?, "2754832161-7|ab|256|7311");

    Ok(())
}

#[test]
fn a_text_reads_an_increment_s_value() -> Result<(), Box<dyn std::error::Error>> {
    let file = std::env::temp_dir().join("sharp-interpret-stepped.php");
    let text = "<?php class Stepped { public static int $n = 0; public static $none; public $a = 5; } $i = 0; $list = [3]; $c = new Stepped(); \
        echo $i++, ++$i, $i--, --$i, '|', $list[0]++, $list[0], '|', $c->a++, $c->a, '|', ++Stepped::$n, Stepped::$n++, Stepped::$n, (int) (Stepped::$none === null); \
        while ($i++ < 3) echo '.'; echo $i;";
    std::fs::write(&file, text)?;
    let mut output = Vec::new();
    mago_native::eval::include(&file, false, &mut output)?;
    assert_eq!(String::from_utf8(output)?, "0220|34|56|1121...4");

    Ok(())
}

#[test]
fn a_text_runs_a_statement_for_what_it_calls() -> Result<(), Box<dyn std::error::Error>> {
    let file = std::env::temp_dir().join("sharp-interpret-dropped.php");
    let text = "<?php function say($word, $held) { echo $word; return $held; } $x = 1; \
        say('a', false) || say('b', true); say('c', true) && say('d', true); $x; 42; $x ? say('e', 1) : say('f', 1);";
    std::fs::write(&file, text)?;
    let mut output = Vec::new();
    mago_native::eval::include(&file, false, &mut output)?;
    assert_eq!(String::from_utf8(output)?, "abcde");

    Ok(())
}

#[test]
fn a_text_takes_a_type_that_names_a_class_of_php_s_own() -> Result<(), Box<dyn std::error::Error>> {
    let file = std::env::temp_dir().join("sharp-interpret-own-types.php");
    let text = "<?php function two(): Generator { yield 1; yield 2; } function sum(Traversable $all) { $sum = 0; \
        foreach ($all as $one) $sum += $one; return $sum; } echo sum(two());";
    std::fs::write(&file, text)?;
    let mut output = Vec::new();
    mago_native::eval::include(&file, false, &mut output)?;
    assert_eq!(String::from_utf8(output)?, "3");

    Ok(())
}

/// PHP 8.5 prints these lines.
#[cfg(feature = "llvm")]
#[test]
fn a_text_runs_the_hooks_of_a_property() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Made
{
    public static function start(string $text): int
    {
        eval($text);
        return 0;
    }
}
";
    let text = "
class C {
    public string $name = 'a' { get => strtoupper($this->name); set => $value . '!'; }
    public int $twice { get { return $this->held * 2; } }
    public $held = 2;
    public $seen { set(string $text) { echo $text, __PROPERTY__; } }
    public function greet() { $this->name = 'b'; return $this->name; }
}
$c = new C();
echo $c->name, $c->greet(), $c->name, $c->twice, (int) isset($c->twice), '|';
$c->seen = 'x';
try { $c->twice = 1; } catch (Error $e) { echo '|', $e->getMessage(); }
try { echo $c->seen; } catch (Error $e) { echo '|', $e->getMessage(); }
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Text(text.as_bytes().to_vec())]);
    let (classes, mut functions) = mago_native::php::lower(&[("Made.php", source)], b"Made", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    let printed = "AB!B!41|xseen|Property C::$twice is read-only|Property C::$seen is write-only0\n";
    assert_eq!(compiled(&program)?, printed);

    Ok(())
}

#[test]
fn a_text_makes_a_closure_of_what_it_names() -> Result<(), Box<dyn std::error::Error>> {
    let file = std::env::temp_dir().join("sharp-interpret-callable.php");
    let text = "<?php function twice($n) { return $n * 2; } class Closed { public $by = 3; public function times($n) { \
        return $n * $this->by; } public static function add($a, $b) { return $a + $b; } } $f = twice(...); \
        $m = (new Closed())->times(...); $s = Closed::add(...); $l = strtoupper(...); $again = $f(...); \
        echo $f(2), $m(2), $s(2, 3), $l('a'), $again(5), (int) ($f instanceof Closure), implode(array_map($f, [1, 2]));";
    std::fs::write(&file, text)?;
    let mut output = Vec::new();
    mago_native::eval::include(&file, false, &mut output)?;
    assert_eq!(String::from_utf8(output)?, "465A10124");

    Ok(())
}

#[test]
fn a_text_finds_a_property_by_a_name_it_computes() -> Result<(), Box<dyn std::error::Error>> {
    let file = std::env::temp_dir().join("sharp-interpret-computed-property.php");
    let text = "<?php class Computed { public $ab = 1; public function get($name) { return $this->$name; } } \
        $c = new Computed(); $name = 'ab'; $c->$name = 5; $c->{'a' . 'b'} += 2; \
        echo $c->$name, $c->get('ab'), $c->{$name}, (int) isset($c->$name);";
    std::fs::write(&file, text)?;
    let mut output = Vec::new();
    mago_native::eval::include(&file, false, &mut output)?;
    assert_eq!(String::from_utf8(output)?, "7771");

    Ok(())
}

#[test]
fn a_text_starts_a_static_property_as_any_constant_value() -> Result<(), Box<dyn std::error::Error>> {
    let file = std::env::temp_dir().join("sharp-interpret-static-starts.php");
    let text = "<?php class Started { const B = 'b'; public static $text = 'a' . self::B; public static array $list = [1, 2]; \
        public static float $half = 0.5; public static string $typed = self::B; public static function add() { \
        return count(self::$list); } } echo Started::$text, Started::$half, Started::$typed, Started::add(), Started::$list[1];";
    std::fs::write(&file, text)?;
    let mut output = Vec::new();
    mago_native::eval::include(&file, false, &mut output)?;
    assert_eq!(String::from_utf8(output)?, "ab0.5b22");

    Ok(())
}

#[test]
fn a_text_drops_the_arguments_no_parameter_takes() -> Result<(), Box<dyn std::error::Error>> {
    let file = std::env::temp_dir().join("sharp-interpret-extra-arguments.php");
    let text = "<?php function one($a) { return $a; } class Dropped { public function two($b) { return $b; } \
        public static function three($c) { return $c; } } $x = 9; \
        echo one(1, $x), (new Dropped())->two(2, 'x'), Dropped::three(3, $x, 4); __halt_compiler(); not printed";
    std::fs::write(&file, text)?;
    let mut output = Vec::new();
    mago_native::eval::include(&file, false, &mut output)?;
    assert_eq!(String::from_utf8(output)?, "123");

    Ok(())
}

#[test]
fn a_text_jumps_to_a_label_and_out_of_two_loops() -> Result<(), Box<dyn std::error::Error>> {
    let file = std::env::temp_dir().join("sharp-interpret-jumps.php");
    let text = "<?php function count_up() { $i = 0; again: $i++; if ($i < 3) goto again; return $i; } \
        for ($i = 0; $i < 3; $i++) { while (true) { if ($i == 1) continue 2; if ($i == 2) break 2; echo $i; break; } } \
        echo '|', count_up(), '|'; $n = 0; top: switch (++$n) { case 1: goto top; case 2: break; } echo $n; \
        goto end; echo 'skipped'; end: echo '.';";
    std::fs::write(&file, text)?;
    let mut output = Vec::new();
    mago_native::eval::include(&file, false, &mut output)?;
    assert_eq!(String::from_utf8(output)?, "0|3|2.");
    for refused in ["a: a: goto a;", "goto in; while (false) { in: }", "out: try {} finally { goto out; }"] {
        std::fs::write(&file, format!("<?php {refused}"))?;
        assert!(mago_native::eval::include(&file, false, &mut Vec::new()).is_err(), "{refused}");
    }

    Ok(())
}

#[test]
fn a_text_declares_a_class_as_its_statement_runs() -> Result<(), Box<dyn std::error::Error>> {
    let file = std::env::temp_dir().join("sharp-interpret-nested.php");
    let text = "<?php function build() { class Inner { public $n = 4; public function n() { return $this->n; } } } \
        echo class_exists('Inner') ? 'early ' : ''; build(); $one = new Inner(); echo $one->n();";
    std::fs::write(&file, text)?;
    let mut output = Vec::new();
    mago_native::eval::include(&file, false, &mut output)?;
    assert_eq!(String::from_utf8(output)?, "4");

    Ok(())
}

#[test]
fn a_text_declares_a_function_as_its_statement_runs() -> Result<(), Box<dyn std::error::Error>> {
    let file = std::env::temp_dir().join("sharp-interpret-inner.php");
    let text = "<?php function outer_one() { function inner_one($n) { return __FUNCTION__ . $n; } } \
        echo function_exists('inner_one') ? 'early ' : ''; outer_one(); echo inner_one(7); \
        if (true) { function chosen_one() { return ' c'; } } echo chosen_one();";
    std::fs::write(&file, text)?;
    let mut output = Vec::new();
    mago_native::eval::include(&file, false, &mut output)?;
    assert_eq!(String::from_utf8(output)?, "inner_one7 c");

    Ok(())
}

/// The line PHP 8.5 prints for the same code.
#[test]
fn a_text_extends_php_s_classes_and_uses_their_entries() -> Result<(), Box<dyn std::error::Error>> {
    let text = b"
class Bag extends ArrayObject
{
    public function sum(): int
    {
        $sum = 0;
        foreach ($this as $value) {
            $sum += (int) $value;
        }
        return $sum;
    }
}
class Loud extends ArrayIterator
{
    public int $moves = 0;

    public function next(): void
    {
        $this->moves = $this->moves + 1;
        ArrayIterator::next();
    }
}
class Fixed extends SplFixedArray
{
}
class Longest extends SplMaxHeap
{
    protected function compare($one, $other): int
    {
        return strlen($one) - strlen($other);
    }
}
$bag = new Bag([1, 2]);
$bag[] = 3;
$bag['last'] = 4;
echo $bag->count(), ' ', $bag['last'], ' ', $bag->sum(), ' ';
echo isset($bag['last']) ? 'set ' : 'unset ', isset($bag['none']) ? 'set ' : 'unset ';
$loud = new Loud(['a' => 'b', 'c' => 'd']);
foreach ($loud as $key => $value) {
    echo $key, '=', $value, ' ';
}
echo $loud->moves, ' ';
$fixed = new Fixed(2);
$fixed[0] = 'x';
echo $fixed[0], ' ', $fixed->getSize(), ' ', $bag instanceof ArrayObject ? 'yes ' : 'no ';
$heap = new Longest();
$heap->insert('aa');
$heap->insert('a');
$heap->insert('aaaa');
echo $heap->extract(), ' ', $heap->top(), ' ', $heap->count();
";
    let mut output = Vec::new();
    mago_native::eval::run(text, &mut output)?;

    assert_eq!(String::from_utf8(output)?, "4 4 10 set unset a=b c=d 2 x 2 yes aaaa aa 2");

    Ok(())
}

/// The line PHP 8.5 prints for the same code.
#[test]
fn a_text_reads_the_constants_of_php_s_classes() -> Result<(), Box<dyn std::error::Error>> {
    let text = b"
class Bag extends ArrayIterator { static function read() { return self::STD_PROP_LIST + parent::ARRAY_AS_PROPS; } }
echo ReflectionClass::IS_FINAL, ' ', ReflectionProperty::IS_PRIVATE, ' ', ArrayObject::ARRAY_AS_PROPS, ' ';
echo constant('SplStack::IT_MODE_LIFO'), ' ', Bag::read(), ' ', Bag::ARRAY_AS_PROPS;
echo ' ', Attribute::TARGET_ALL, ' ', DateTimeZone::ALL, ' ', ReflectionAttribute::IS_INSTANCEOF;
";
    let mut output = Vec::new();
    mago_native::eval::run(text, &mut output)?;

    assert_eq!(String::from_utf8(output)?, "32 4 2 2 3 2 127 2047 2");

    Ok(())
}

/// The line PHP 8.5 prints for the same code.
#[test]
fn a_text_reads_the_attributes_it_writes() -> Result<(), Box<dyn std::error::Error>> {
    let text = b"
#[Attribute]
class Route { public function __construct(public string $path = '') {} }
#[Route('/home')]
class Home {
    #[Route('/p')] public $title;
    #[Route('/go')] public function go() {}
}
foreach ((new ReflectionClass('Home'))->getAttributes() as $held) {
    echo $held->getName(), ' ', $held->getTarget(), ' ', $held->getArguments()[0], ' ', $held->newInstance()->path;
}
echo ' ', (new ReflectionMethod('Home', 'go'))->getAttributes()[0]->newInstance()->path;
echo ' ', (new ReflectionProperty('Home', 'title'))->getAttributes('Route')[0]->getArguments()[0];
";
    let mut output = Vec::new();
    mago_native::eval::run(text, &mut output)?;

    assert_eq!(String::from_utf8(output)?, "Route 1 /home /home /go /p");

    Ok(())
}

/// The line PHP 8.5 prints for the same code.
#[test]
fn a_text_reads_and_changes_dates() -> Result<(), Box<dyn std::error::Error>> {
    let text = b"
$at = new DateTime('2024-03-05 06:07:08.123456', new DateTimeZone('Europe/Sofia'));
echo $at->format('Y-m-d H:i:s.u P T e U'), '|';
$at->modify('+1 month -2 days')->setTime(23, 59);
echo $at->format(DATE), '|';
$day = new DateTimeImmutable('2000-01-31T12:00:00+05:30');
$next = $day->modify('+1 month')->setDate(2001, 2, 3);
echo $day->format('c T e'), '|', $next->format('c'), '|';
$utc = $next->setTimezone(new DateTimeZone('UTC'));
echo $utc->format('c e'), ' ', $utc->getTimezone()->getName(), ' ', $utc->getOffset(), '|';
echo (new DateTime('@0'))->format('c e'), '|';
echo $day instanceof DateTimeInterface ? 'yes' : 'no';
";
    let text = String::from_utf8_lossy(text).replace("DATE", "'D, d M Y H:i:s'");
    let mut output = Vec::new();
    mago_native::eval::run(text.as_bytes(), &mut output)?;

    let printed = [
        "2024-03-05 06:07:08.123456 +02:00 EET Europe/Sofia 1709611628|Wed, 03 Apr 2024 23:59:00|",
        "2000-01-31T12:00:00+05:30 GMT+0530 +05:30|2001-02-03T12:00:00+05:30|",
        "2001-02-03T06:30:00+00:00 UTC UTC 0|1970-01-01T00:00:00+00:00 +00:00|yes",
    ];

    assert_eq!(String::from_utf8(output)?, printed.concat());

    Ok(())
}

/// The line PHP 8.5 prints for the same code.
#[test]
fn a_text_adds_and_compares_dates_by_intervals() -> Result<(), Box<dyn std::error::Error>> {
    let text = b"
$from = new DateTimeImmutable('2024-01-31 10:00:00.5', new DateTimeZone('UTC'));
$to = new DateTime('2024-03-05 08:30:00', new DateTimeZone('UTC'));
$gap = $from->diff($to);
echo $gap->y, $gap->m, $gap->d, $gap->h, $gap->i, $gap->s, ' ', $gap->f, ' ', $gap->invert, ' ', $gap->days, '|';
echo $gap->format('%R %a days %H:%I:%S.%F %m month %d %% %q'), '|';
echo $to->diff($from)->format('%r%a'), ' ', $to->diff($from, true)->format('%R%a'), '|';
$month = new DateInterval('P1M2DT3H4M5S');
echo $from->add($month)->format('Y-m-d H:i:s'), ' ', $from->sub($month)->format('Y-m-d H:i:s'), '|';
$to->add($month)->sub(new DateInterval('P1D'));
echo $to->format('Y-m-d H:i:s'), '|', $month->days === false ? 'no days' : 'days', ' ', $month->f, '|';
$month->invert = 1; $month->m = 2;
echo $from->add($month)->format('Y-m-d H:i:s'), '|';
echo $from->add(DateInterval::createFromDateString('next weekday'))->format('D d'), '|';
";
    let mut output = Vec::new();
    mago_native::eval::run(text, &mut output)?;

    let printed = [
        "012222959 0.5 0 33|+ 33 days 22:29:59.500000 1 month 2 % %q|-33 +33|",
        "2024-03-04 13:04:05 2023-12-29 06:55:55|2024-04-06 11:34:05|no days 0|2023-11-29 06:55:55|Thu 01|",
    ];

    assert_eq!(String::from_utf8(output)?, printed.concat());

    Ok(())
}

/// The line PHP 8.5 prints for the same code.
#[test]
fn a_text_makes_dates_by_a_format_and_reads_their_constants() -> Result<(), Box<dyn std::error::Error>> {
    let text = b"
function show(DateTimeInterface $at) { return $at->format(DateTimeInterface::ATOM); }
$utc = new DateTimeZone('UTC');
$at = DateTime::createFromFormat('d/m/Y H:i', '05/03/2024 13:45', $utc);
echo show($at), ' ', $at->format(DateTime::RSS), '|';
echo DateTimeImmutable::createFromFormat('!Y-m', '2024-03', $utc)->format(DateTimeImmutable::COOKIE), '|';
echo json_encode(DateTime::getLastErrors()), '|';
echo DateTime::createFromFormat('Y-m-d', 'nope') === false ? 'no' : 'yes', ' ';
$errors = DateTime::getLastErrors();
echo $errors['warning_count'], ' ', $errors['error_count'], ' ', $errors['errors'][0], '|';
DateTime::createFromFormat('Y-m-d', '2024-02-31');
$errors = DateTimeImmutable::getLastErrors();
foreach ($errors['warnings'] as $place => $warning) { echo $place, ':', $warning, '|'; }
$copy = DateTimeImmutable::createFromMutable($at);
$at->modify('+1 day');
echo show($copy), ' ', show(DateTime::createFromImmutable($copy)), ' ', show(DateTimeImmutable::createFromInterface($at)), '|';
echo DateTimeZone::UTC, ' ', DateTimeZone::ALL, '|', DateTime::W3C;
";
    let mut output = Vec::new();
    mago_native::eval::run(text, &mut output)?;

    let printed = [
        "2024-03-05T13:45:00+00:00 Tue, 05 Mar 2024 13:45:00 +0000|Friday, 01-Mar-2024 00:00:00 UTC|false|",
        "no 0 3 A four digit year could not be found|10:The parsed date was invalid|",
        "2024-03-05T13:45:00+00:00 2024-03-05T13:45:00+00:00 2024-03-06T13:45:00+00:00|",
        "1024 2047|Y-m-d\\TH:i:sP",
    ];

    assert_eq!(String::from_utf8(output)?, printed.concat());

    Ok(())
}

/// The line PHP 8.5 prints for the same code.
#[test]
fn a_text_clones_and_compares_dates() -> Result<(), Box<dyn std::error::Error>> {
    let text = b"
$at = new DateTime('2024-03-05 10:00', new DateTimeZone('UTC'));
$later = clone $at;
$later->modify('+1 second');
$same = new DateTimeImmutable('2024-03-05 12:00', new DateTimeZone('+02:00'));
echo $at->format('s'), $later->format('s'), '|';
echo $at < $later ? '<' : '>=', $at == $same ? '=' : '!', $at === $same ? '=' : '!', $later > $same ? '>' : '<=', '|';
echo max($at, $later)->format('s'), min($later, $same)->format('s'), '|';
$gap = new DateInterval('P1D');
$other = clone $gap;
$other->d = 5;
echo $gap->d, $other->d;
";
    let mut output = Vec::new();
    mago_native::eval::run(text, &mut output)?;

    assert_eq!(String::from_utf8(output)?, "0001|<=!>|0100|15");

    Ok(())
}

/// The line PHP 8.5 prints for the same code.
#[test]
fn a_text_extends_the_date_classes() -> Result<(), Box<dyn std::error::Error>> {
    let text = b"
class Day extends DateTime
{
    public function __construct($time = 'now', $zone = null) { parent::__construct($time, $zone); }
    public function tomorrow() { return (clone $this)->modify('+1 day'); }
    public function format(string $format): string { return 'day ' . parent::format($format); }
}
class Fixed extends DateTimeImmutable
{
    public function plain() { return $this->format('Y-m-d H:i'); }
}
$utc = new DateTimeZone('UTC');
$day = new Day('2024-03-05 10:00', $utc);
$next = $day->tomorrow();
echo $day->format('d'), ',', $next->format('d'), ',', get_class($next), '|';
echo $day instanceof DateTime ? 'y' : 'n', $day instanceof DateTimeInterface ? 'y' : 'n', '|';
echo $day->modify('+2 days') === $day ? 'same ' : 'other ', $day->format('d'), '|';
echo $day->diff($next)->format('%R%a'), ' ', $day > $next ? '>' : '<=', '|';
$fixed = new Fixed('2024-03-05 10:00', $utc);
$later = $fixed->add(new DateInterval('P1D'))->setTime(12, 30)->setDate(2025, 1, 2);
echo $fixed->plain(), ',', $later->plain(), ',', get_class($later), '|';
echo $later->getTimestamp(), ' ', $later->getTimezone()->getName(), ' ', $later->setTimestamp(0)->plain(), '|';
echo DateTime::createFromInterface($later)->format('Y'), '|';
class Zone extends DateTimeZone
{
    public function short() { return strtolower($this->getName()); }
}
class Span extends DateInterval
{
    public $note = 'kept';
    public function days_left() { return $this->d; }
}
$zone = new Zone('Europe/Sofia');
$there = new DateTime('2024-03-05 10:00', $zone);
echo $zone->short(), ' ', $there->format('P T'), ' ', $zone instanceof DateTimeZone ? 'y' : 'n', '|';
$span = new Span('P2D');
echo $span->days_left(), ' ', $span->format('%a %d'), ' ', $span instanceof DateInterval ? 'y' : 'n';
$span->d = 5;
echo ' ', $there->add($span)->format('m-d'), ' ', $span->note, ' ', get_class(Span::createFromDateString('1 day'));
";
    let mut output = Vec::new();
    mago_native::eval::run(text, &mut output)?;

    let printed = [
        "day 05,day 06,Day|yy|same day 07|-1 >|2024-03-05 10:00,2025-01-02 12:30,Fixed|",
        "1735821000 UTC 1970-01-01 00:00|2025|",
        "europe/sofia +02:00 EET y|2 (unknown) 2 y 03-10 kept DateInterval",
    ];

    assert_eq!(String::from_utf8(output)?, printed.concat());

    Ok(())
}

/// The line PHP 8.5 prints for the same code.
#[test]
fn a_text_names_the_class_it_is_called_on_by_static() -> Result<(), Box<dyn std::error::Error>> {
    let text = b"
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
    public static function make() { return new static(); }
    public static function named(string $name) { $made = self::make(); $made->name = $name; return $made; }
    public static function evaled() { return eval('return get_called_class();'); }
    public static function kind() { return static::KIND . ' ' . get_called_class(); }
    public static function table() { return static::KIND . 's'; }
    public function describe() { return static::class . ':' . static::table() . ':' . $this->secret(); }
    private function secret() { return static::KIND; }
    public function copy() { $made = new static(); $made->name = $this->name . '2'; return $made; }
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
    public static function make() { $made = parent::make(); $made->name = 'root'; return $made; }
}
$seen = get_class(Model::make()) . ' ' . get_class(User::make()) . ' ' . get_class(Admin::make()) . '|';
$a = Admin::named('x'); $u = User::named('bob'); $m = Model::named('m');
$seen .= get_class($a) . $a->name . ' ' . get_class($u) . $u->name . ' ' . get_class($m) . '|';
$seen .= User::kind() . ',' . Model::kind() . ',' . Admin::table() . '|';
$seen .= $u->describe() . ' ' . $a->describe() . ' ' . $m->describe() . '|';
$seen .= get_class($u->copy()) . $u->copy()->name . '|' . $u->is($a) . $a->is($u) . $m->is($u) . '|' . User::evaled() . Model::evaled();
$seen .= '|' . get_class(User::fresh()) . get_class($m->again());
echo $seen;
";
    let mut output = Vec::new();
    mago_native::eval::run(text, &mut output)?;

    assert_eq!(
        String::from_utf8(output)?,
        "Model User Admin|Adminx Userbob Model|user User,model Model,people|User:people:user Admin:people:admin Model:models:model|Userbob2|yny|UserModel|UserModel"
    );

    Ok(())
}

/// The line PHP 8.5 prints for the same code.
#[cfg(feature = "llvm")]
#[test]
fn a_package_s_match_empty_and_throw_expressions_give_php_s_answers() -> Result<(), Box<dyn std::error::Error>> {
    let source: &[u8] = b"<?php

class Pick
{
    public static function name(mixed $given): string
    {
        return match ($given) {
            1, 2 => 'low',
            '1' => 'text',
            9 => throw new \\RuntimeException('nine'),
            default => 'other',
        };
    }

    public static function strict(int $given): int
    {
        return match ($given) {
            1 => 10,
        };
    }

    public static function run(int $turns): string
    {
        $list = ['a' => 0];
        $line = Pick::name(2) . Pick::name('1') . Pick::name(3) . (Pick::strict(1) + 1);
        $line .= (int) empty($list['a']) . (int) empty($list['b']) . (int) empty($list);
        $held = null;
        try {
            $used = $held ?? throw new \\LogicException('gone');
        } catch (\\LogicException $error) {
            $line .= $error->getMessage();
        }
        try {
            Pick::name(9);
        } catch (\\RuntimeException $error) {
            $line .= $error->getMessage();
        }
        try {
            Pick::strict(5);
        } catch (\\UnhandledMatchError $error) {
            $line .= $error->getMessage();
        }

        return $line;
    }
}

";
    let text = Expression::Call(FunctionId(1), vec![Expression::Int(1)]);
    let main = Function {
        name: b"App\\Commands::main".to_vec(),
        parameters: 0,
        locals: Vec::new(),
        returns: Some(Type::Int),
        asynchronous: false,
        yields: None,
        body: vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(Expression::Int(0)))],
    };
    let (classes, mut functions) = mago_native::php::lower(&[("Pick.php", source)], b"Pick", b"run", 1)?;
    functions.insert(0, main);

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "lowtextother11110gonenineUnhandled match case 5\n");

    Ok(())
}

/// The line PHP 8.5 prints for the same code.
#[cfg(feature = "llvm")]
#[test]
fn a_package_s_clone_copies_an_object_and_runs_its_clone() -> Result<(), Box<dyn std::error::Error>> {
    let source: &[u8] = b"<?php

class Tag
{
    public int $copies = 0;
    public array $words = [];

    public function __clone()
    {
        $this->copies += 1;
    }

    public static function run(int $turns): string
    {
        $first = new Tag();
        $first->words[] = 'a';
        $second = clone $first;
        $second->words[] = 'b';
        $third = clone $second;

        return $first->copies . count($first->words) . $second->copies . count($second->words) . $third->copies;
    }
}
";
    let text = Expression::Call(FunctionId(1), vec![Expression::Int(1)]);
    let main = Function {
        name: b"App\\Commands::main".to_vec(),
        parameters: 0,
        locals: Vec::new(),
        returns: Some(Type::Int),
        asynchronous: false,
        yields: None,
        body: vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(Expression::Int(0)))],
    };
    let (classes, mut functions) = mago_native::php::lower(&[("Tag.php", source)], b"Tag", b"run", 1)?;
    functions.insert(0, main);

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "01122\n");

    Ok(())
}

/// The line PHP 8.5 prints for the same code.
#[cfg(feature = "llvm")]
#[test]
fn a_package_s_error_control_silences_and_restores_as_php_does() -> Result<(), Box<dyn std::error::Error>> {
    let source: &[u8] = b"<?php

class Quiet
{
    private static function level(): int
    {
        return error_reporting();
    }

    private static function fail(): int
    {
        throw new \\RuntimeException('failed');
    }

    public static function run(int $turns): string
    {
        $line = @Quiet::level() . ',' . Quiet::level() . ',';
        @trigger_error('unheard', \\E_USER_WARNING);
        try {
            @Quiet::fail();
        } catch (\\RuntimeException $error) {
            $line .= $error->getMessage() . ',';
        }

        return $line . Quiet::level();
    }
}
";
    let text = Expression::Call(FunctionId(1), vec![Expression::Int(1)]);
    let main = Function {
        name: b"App\\Commands::main".to_vec(),
        parameters: 0,
        locals: Vec::new(),
        returns: Some(Type::Int),
        asynchronous: false,
        yields: None,
        body: vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(Expression::Int(0)))],
    };
    let (classes, mut functions) = mago_native::php::lower(&[("Quiet.php", source)], b"Quiet", b"run", 1)?;
    functions.insert(0, main);

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "4437,30719,failed,30719\n");

    Ok(())
}

/// The line PHP 8.5 prints for the same text.
#[cfg(feature = "llvm")]
#[test]
fn a_text_restores_the_level_after_at_and_refuses_not_of_an_array() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Made
{
    public static function run(string $view): int
    {
        require $view;
        return 0;
    }
}
";
    let text = "<?php
function level() { return error_reporting(); }
function fail() { throw new RuntimeException('failed'); }
echo @level(), ',', level(), ',';
try {
    @fail();
} catch (RuntimeException $error) {
    echo $error->getMessage(), ',';
}
echo level(), ',';
$values = [1, 2];
try {
    echo ~$values;
} catch (TypeError $error) {
    echo $error->getMessage();
}
echo PHP_EOL;
";
    let folder = tempfile::tempdir()?;
    let view = folder.path().join("view.php");
    std::fs::write(&view, text)?;
    let path = view.as_os_str().as_encoded_bytes().to_vec();
    let call = Expression::Call(FunctionId(1), vec![Expression::Text(path)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Made.php", source)], b"Made", b"run", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "4437,30719,failed,30719,Cannot perform bitwise not on array\n0\n");

    Ok(())
}

/// The line PHP 8.5 prints for the same code.
#[cfg(feature = "llvm")]
#[test]
fn a_package_s_clone_copies_the_class_the_object_has() -> Result<(), Box<dyn std::error::Error>> {
    let source: &[u8] = b"<?php

interface Named
{
    public function name(): string;
}

class Base implements Named
{
    public int $copies = 0;

    public function name(): string
    {
        return 'base' . $this->copies;
    }
}

class Sub extends Base
{
    public string $extra = 'x';

    public function __clone()
    {
        $this->copies += 1;
    }

    public function name(): string
    {
        return 'sub' . $this->extra . $this->copies;
    }
}

class Picker
{
    private static function copy(Base $one): Base
    {
        return clone $one;
    }

    private static function other(Named $one): Named
    {
        return clone $one;
    }

    public static function run(int $turns): string
    {
        $sub = new Sub();

        return Picker::copy(new Base())->name() . Picker::copy($sub)->name() . Picker::other($sub)->name() . $sub->name();
    }
}
";
    let text = Expression::Call(FunctionId(1), vec![Expression::Int(1)]);
    let main = Function {
        name: b"App\\Commands::main".to_vec(),
        parameters: 0,
        locals: Vec::new(),
        returns: Some(Type::Int),
        asynchronous: false,
        yields: None,
        body: vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(Expression::Int(0)))],
    };
    let (classes, mut functions) = mago_native::php::lower(&[("Picker.php", source)], b"Picker", b"run", 1)?;
    functions.insert(0, main);

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "base0subx1subx1subx0\n");

    Ok(())
}

/// The line PHP 8.5 prints for the same code.
#[cfg(feature = "llvm")]
#[test]
fn a_package_s_increment_gives_the_value_php_gives_inside_an_expression() -> Result<(), Box<dyn std::error::Error>> {
    let source: &[u8] = b"<?php

class Counter
{
    private int $count = 5;
    private static int $all = 0;

    public static function run(int $turns): string
    {
        $counter = new Counter();
        $i = 0;
        $words = ['a', 'b'];
        $said = $words[$i++] . $words[$i] . $i-- . $i . ++$i . --$i . '|';

        return $said . $counter->count++ . $counter->count . ++$counter->count . '|' . Counter::$all++ . Counter::$all;
    }
}
";
    let text = Expression::Call(FunctionId(1), vec![Expression::Int(1)]);
    let main = Function {
        name: b"App\\Commands::main".to_vec(),
        parameters: 0,
        locals: Vec::new(),
        returns: Some(Type::Int),
        asynchronous: false,
        yields: None,
        body: vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(Expression::Int(0)))],
    };
    let (classes, mut functions) = mago_native::php::lower(&[("Counter.php", source)], b"Counter", b"run", 1)?;
    functions.insert(0, main);

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "ab1010|567|01\n");

    Ok(())
}

/// The line PHP 8.5 prints for the same code.
#[cfg(feature = "llvm")]
#[test]
fn a_package_s_function_named_by_three_dots_is_a_closure_of_it() -> Result<(), Box<dyn std::error::Error>> {
    let source: &[u8] = b"<?php

class Lengths
{
    public static function run(int $turns): string
    {
        $length = strlen(...);

        return implode(',', array_map(strlen(...), ['a', 'bcd'])) . ',' . $length('ef');
    }
}
";
    let text = Expression::Call(FunctionId(1), vec![Expression::Int(1)]);
    let main = Function {
        name: b"App\\Commands::main".to_vec(),
        parameters: 0,
        locals: Vec::new(),
        returns: Some(Type::Int),
        asynchronous: false,
        yields: None,
        body: vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(Expression::Int(0)))],
    };
    let (classes, mut functions) = mago_native::php::lower(&[("Lengths.php", source)], b"Lengths", b"run", 1)?;
    functions.insert(0, main);

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "1,3,2\n");

    Ok(())
}

/// The line PHP 8.5 prints for the same code.
#[cfg(feature = "llvm")]
#[test]
fn a_package_s_method_named_by_three_dots_is_a_closure_that_may_call_it() -> Result<(), Box<dyn std::error::Error>> {
    let source: &[u8] = b"<?php

class Marker
{
    private string $mark = '!';

    private function marked(string $word): string
    {
        return $word . $this->mark;
    }

    private static function twice(string $word): string
    {
        return $word . $word;
    }

    public static function run(int $turns): string
    {
        $marker = new Marker();
        $marked = $marker->marked(...);
        $words = array_map(self::twice(...), ['a', 'b']);

        return implode(',', array_map($marked, $words)) . ',' . $marked('c');
    }
}
";
    let text = Expression::Call(FunctionId(1), vec![Expression::Int(1)]);
    let main = Function {
        name: b"App\\Commands::main".to_vec(),
        parameters: 0,
        locals: Vec::new(),
        returns: Some(Type::Int),
        asynchronous: false,
        yields: None,
        body: vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(Expression::Int(0)))],
    };
    let (classes, mut functions) = mago_native::php::lower(&[("Marker.php", source)], b"Marker", b"run", 1)?;
    functions.insert(0, main);

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "aa!,bb!,c!\n");

    Ok(())
}

/// The line PHP 8.5 prints for the same code.
#[cfg(feature = "llvm")]
#[test]
fn a_package_s_nullsafe_call_skips_the_call_and_its_arguments() -> Result<(), Box<dyn std::error::Error>> {
    let source: &[u8] = b"<?php

class Node
{
    private int $asked = 0;

    private function word(int $at): string
    {
        return 'w' . $at;
    }

    public static function run(int $turns): string
    {
        $node = new Node();
        $none = null;
        $i = 0;
        $said = $node?->word($i++) . '.' . $none?->word($i++) . '.' . $i;
        $none?->word($i++);
        $node?->word($i++);

        return $said . '.' . $i;
    }
}
";
    let text = Expression::Call(FunctionId(1), vec![Expression::Int(1)]);
    let main = Function {
        name: b"App\\Commands::main".to_vec(),
        parameters: 0,
        locals: Vec::new(),
        returns: Some(Type::Int),
        asynchronous: false,
        yields: None,
        body: vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(Expression::Int(0)))],
    };
    let (classes, mut functions) = mago_native::php::lower(&[("Node.php", source)], b"Node", b"run", 1)?;
    functions.insert(0, main);

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "w0..1.2\n");

    Ok(())
}

/// The lines PHP 8.5 prints for the same code.
#[cfg(feature = "llvm")]
#[test]
fn a_package_s_exit_prints_runs_the_shutdown_functions_and_ends() -> Result<(), Box<dyn std::error::Error>> {
    let source: &[u8] = b"<?php

class Leaving
{
    private static function last(): void
    {
        echo 'last,';
        exit('inside,');
    }

    private static function never(): void
    {
        echo 'never';
    }

    public static function run(int $turns): string
    {
        register_shutdown_function(self::last(...));
        register_shutdown_function(self::never(...));
        ob_start();
        echo 'buffered,';
        try {
            $turns > 0 && exit('leaving,');
        } finally {
            echo 'finally';
        }

        return 'returned';
    }
}
";
    let text = Expression::Call(FunctionId(1), vec![Expression::Int(1)]);
    let main = Function {
        name: b"App\\Commands::main".to_vec(),
        parameters: 0,
        locals: Vec::new(),
        returns: Some(Type::Int),
        asynchronous: false,
        yields: None,
        body: vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(Expression::Int(0)))],
    };
    let (classes, mut functions) = mago_native::php::lower(&[("Leaving.php", source)], b"Leaving", b"run", 1)?;
    functions.insert(0, main);

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "buffered,leaving,last,inside,");

    Ok(())
}

/// The line PHP 8.5 prints for the same code.
#[cfg(feature = "llvm")]
#[test]
fn a_text_s_error_exception_takes_a_severity_and_a_place() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Made
{
    public static function run(string $view): int
    {
        require $view;
        return 0;
    }
}
";
    let text = "<?php
$e = new ErrorException('a', 1, E_WARNING, 'abc.php', 12);
echo $e->getMessage(), $e->getCode(), ':', $e->getSeverity(), ':', $e->getFile(), ':', $e->getLine(), ';';
$e = new ErrorException('b', 0, E_ERROR, 'abc.php');
echo $e->getMessage(), $e->getSeverity(), ':', $e->getLine(), ';';
$e = new ErrorException();
echo $e->getSeverity(), ':', basename($e->getFile()), ':', $e->getLine(), \"\\n\";
";
    let folder = tempfile::tempdir()?;
    let view = folder.path().join("view.php");
    std::fs::write(&view, text)?;
    let path = view.as_os_str().as_encoded_bytes().to_vec();
    let call = Expression::Call(FunctionId(1), vec![Expression::Text(path)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Made.php", source)], b"Made", b"run", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "a1:2:abc.php:12;b1:0;1:view.php:6\n0\n");

    Ok(())
}

/// A request that calls `exit` ends alone: its shutdown functions run, no `catch` and no `finally` sees it, and the
/// server answers the next request.
#[cfg(feature = "llvm")]
#[test]
fn a_compiled_web_program_ends_only_the_request_that_calls_exit() -> Result<(), Box<dyn std::error::Error>> {
    use std::io::BufRead;
    use std::io::Read;
    use std::io::Write;
    use std::path::PathBuf;
    use std::process::Command;
    use std::process::Stdio;

    use mago_native::link::System;

    let source = b"<?php

class Made
{
    public function last(string $folder): void
    {
        file_put_contents($folder . '/last', 'x', FILE_APPEND);
    }

    public static function named(mixed $one, string $folder): void
    {
        $one->last($folder);
    }

    public static function run(string $folder): int
    {
        if (!file_exists($folder . '/left')) {
            file_put_contents($folder . '/left', '');
            register_shutdown_function([new Made(), 'last'], $folder);
            try {
                exit('left');
            } catch (Throwable $e) {
                file_put_contents($folder . '/caught', '');
            } finally {
                file_put_contents($folder . '/finally', '');
            }
        }
        self::named(new Made(), $folder);

        return 0;
    }
}
";
    let folder = tempfile::tempdir()?;
    let path = folder.path().as_os_str().as_encoded_bytes().to_vec();
    let call = Expression::Call(FunctionId(1), vec![Expression::Text(path)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Made.php", source)], b"Made", b"run", 1)?;
    let page = Statement::Respond(vec![Part::Value(Expression::Text(b"page".to_vec()))]);
    let start = Function {
        returns: None,
        body: vec![Statement::Evaluate(call), page, Statement::Return(None)],
        ..printing(Expression::Int(0))
    };
    functions.insert(0, start);
    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    let settings = br#"{"listen": "127.0.0.1:0", "max-request-body-size": 1024, "max-request-headers-total-size": 8192,
        "max-request-header-count": 100, "max-request-line-size": 4096, "keep-alive-timeout": 5,
        "request-headers-timeout": 5, "min-request-body-data-rate": 240, "min-response-data-rate": 240,
        "request-timeout": null, "shutdown-timeout": 5, "heap-hard-limit": null, "known-proxies": [],
        "known-networks": [], "forward-limit": 1, "certificate": null}"#;

    let libraries = PathBuf::from(std::env::var("SHARP_SYSTEM_LIBRARIES")?);
    let system = if cfg!(target_os = "macos") { System::MacOs { sdk: libraries } } else { System::Musl { libraries } };
    let object = folder.path().join("program.o");
    let executable = folder.path().join("program");
    let archive = PathBuf::from(std::env::var("SHARP_WEB_ARCHIVE")?);
    let ending = mago_native::llvm::write_web_object(&program, settings, &archive, &object)?;
    mago_native::link::link(&object, &archive, ending, &[], &system, &executable)?;

    let mut server = mago_database::process::spawn(Command::new(&executable).stdout(Stdio::piped()))?;
    let mut said = std::io::BufReader::new(server.stdout.take().ok_or("the server has no output")?);
    let mut listening = String::new();
    said.read_line(&mut listening)?;
    let address = listening.split_whitespace().last().ok_or("the server named no address")?;
    let address = address.trim_start_matches("http://").trim_end_matches('/');
    let mut answers = Vec::new();
    for _ in 0..2 {
        let mut connection = std::net::TcpStream::connect(address)?;
        connection.set_read_timeout(Some(std::time::Duration::from_secs(10)))?;
        connection.write_all(b"GET / HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")?;
        let mut answer = String::new();
        connection.read_to_string(&mut answer)?;
        answers.push(answer);
    }
    server.kill()?;
    server.wait()?;

    let pages: Vec<bool> = answers.iter().map(|answer| answer.contains("page")).collect();
    assert!(answers.iter().all(|answer| answer.starts_with("HTTP/1.1 200")), "{answers:?}");
    assert_eq!(pages, [false, true], "{answers:?}");
    assert_eq!(std::fs::read_to_string(folder.path().join("last"))?, "xx");
    assert!(!folder.path().join("caught").exists(), "a `catch` saw the `exit`");
    assert!(!folder.path().join("finally").exists(), "a `finally` ran for the `exit`");

    Ok(())
}

/// The line PHP 8.5 prints for the same code.
#[cfg(feature = "llvm")]
#[test]
fn a_package_s_object_cast_gives_the_properties_php_gives() -> Result<(), Box<dyn std::error::Error>> {
    let source: &[u8] = b"<?php

class Cast
{
    public static function run(int $turns): string
    {
        $made = (object) ['a' => 1, 'b' => 'two'];
        $same = (object) $made;
        $same->a = 3;
        $one = (object) 'word';
        $none = (object) null;
        $binary = (binary) $turns;

        return $made->a . $made->b . $one->scalar . count((array) $none) . $binary;
    }
}
";
    let text = Expression::Call(FunctionId(1), vec![Expression::Int(7)]);
    let main = Function {
        name: b"App\\Commands::main".to_vec(),
        parameters: 0,
        locals: Vec::new(),
        returns: Some(Type::Int),
        asynchronous: false,
        yields: None,
        body: vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(Expression::Int(0)))],
    };
    let (classes, mut functions) = mago_native::php::lower(&[("Cast.php", source)], b"Cast", b"run", 1)?;
    functions.insert(0, main);

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "3twoword07\n");

    Ok(())
}

/// A package echoes, exits and evals while each request is answered. PHP's usual web servers give the echoed text in
/// the body, before what the request writes after it.
#[cfg(feature = "llvm")]
#[test]
fn a_compiled_web_program_puts_what_a_package_echoes_in_the_page() -> Result<(), Box<dyn std::error::Error>> {
    use std::io::BufRead;
    use std::io::Read;
    use std::io::Write;

    use std::path::PathBuf;
    use std::process::Command;
    use std::process::Stdio;

    use mago_native::link::Library;
    use mago_native::link::System;

    let source: &[u8] = br#"<?php

class Made
{
    public static function note(): void
    {
        echo "f ";
    }

    public static function run(string $folder): void
    {
        echo "a ";
        $noted = self::note(...);
        $noted();
        $text = 'echo "b "; return str_repeat("c", 1);';
        echo eval($text), " ";
        ob_start();
        echo "held ";
        $held = ob_get_clean();
        echo strlen($held), " ";
        ob_start();
        echo "left open ";
        if (is_file("$folder/asked")) {
            eval('echo "d "; exit("e ");');
        }
        file_put_contents("$folder/asked", 'x');
    }
}
"#;
    let folder = tempfile::tempdir()?;
    let path = folder.path().to_str().ok_or("the folder is not text")?.as_bytes().to_vec();
    let call = Expression::Call(FunctionId(0), vec![Expression::Text(path)]);
    let page = Statement::Respond(vec![Part::Value(Expression::Text(b"page".to_vec()))]);
    let main = Function {
        name: b"App\\Web::main".to_vec(),
        parameters: 0,
        locals: Vec::new(),
        returns: None,
        asynchronous: false,
        yields: None,
        body: vec![Statement::Evaluate(call), page, Statement::Return(None)],
    };
    let (classes, mut functions) = mago_native::php::lower(&[("Made.php", source)], b"Made", b"run", 0)?;
    let entry = FunctionId(functions.len());
    functions.push(main);
    let program = Program { classes, functions, main: entry, worker: None, facts: Vec::new(), acyclic: false };
    let libraries = PathBuf::from(std::env::var("SHARP_SYSTEM_LIBRARIES")?);
    let system = if cfg!(target_os = "macos") { System::MacOs { sdk: libraries } } else { System::Musl { libraries } };
    let settings = br#"{"listen": "127.0.0.1:0", "max-request-body-size": 1024, "max-request-headers-total-size": 8192,
        "max-request-header-count": 100, "max-request-line-size": 4096, "keep-alive-timeout": 5,
        "request-headers-timeout": 5, "min-request-body-data-rate": 240, "min-response-data-rate": 240,
        "request-timeout": null, "shutdown-timeout": 5, "heap-hard-limit": null, "known-proxies": [],
        "known-networks": [], "forward-limit": 1, "certificate": null}"#;
    let object = folder.path().join("program.o");
    let executable = folder.path().join("program");
    let archive = PathBuf::from(std::env::var("SHARP_WEB_ARCHIVE")?);
    let ending = mago_native::llvm::write_web_object(&program, settings, &archive, &object)?;
    // A library stands beside the archive where its script in sharp/bin put it, which only a musl program links.
    let libraries: Vec<Library> = Library::ALL.into_iter().filter(|one| one.folder(&archive).is_dir()).collect();
    mago_native::link::link(&object, &archive, ending, &libraries, &system, &executable)?;

    let mut server = mago_database::process::spawn(Command::new(&executable).stdout(Stdio::piped()))?;
    let mut said = std::io::BufReader::new(server.stdout.take().ok_or("the server has no output")?);
    let mut listening = String::new();
    said.read_line(&mut listening)?;
    let address = listening.split_whitespace().last().ok_or("the server named no address")?;
    let address = address.trim_start_matches("http://").trim_end_matches('/');
    let mut answers = Vec::new();
    for _ in 0..3 {
        let mut connection = std::net::TcpStream::connect(address)?;
        connection.write_all(b"GET / HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")?;
        let mut answer = String::new();
        connection.read_to_string(&mut answer)?;
        answers.push(answer);
    }
    server.kill()?;
    server.wait()?;

    let answered: Vec<(bool, &str)> = answers
        .iter()
        .map(|answer| (answer.starts_with("HTTP/1.1 200"), answer.split_once("\r\n\r\n").map_or("", |(_, body)| body)))
        .collect();
    // The response goes where `echo` does, so it stands inside the buffer the package left open.
    let first = "a f b c 5 left open page";
    let exited = "a f b c 5 left open d e ";
    assert_eq!(answered, [(true, first), (true, exited), (true, exited)], "{answers:?}");

    Ok(())
}

/// The line PHP 8.5 prints for the same code.
#[test]
fn a_text_walks_the_dates_of_a_period() -> Result<(), Box<dyn std::error::Error>> {
    let text = b"
$utc = new DateTimeZone('UTC');
$start = new DateTime('2024-01-30 10:00', $utc);
$day = new DateInterval('P1D');
$out = '';
foreach (new DatePeriod($start, $day, 2) as $key => $date) {
    $out .= $key . ':' . $date->format('m-d') . ',';
}
$out .= '|';
$end = new DateTimeImmutable('2024-02-02 10:00', $utc);
$first = new DateTimeImmutable('2024-01-30 10:00', $utc);
$between = new DatePeriod($first, $day, $end, DatePeriod::EXCLUDE_START_DATE);
foreach ($between as $date) {
    $out .= get_class($date) . ' ' . $date->format('m-d') . ',';
}
$out .= '|';
foreach (new DatePeriod($first, $day, $end, DatePeriod::INCLUDE_END_DATE) as $date) {
    $out .= $date->format('d') . ',';
}
$counted = new DatePeriod($start, $day, 3);
$out .= '|' . $counted->getRecurrences() . ' ' . $counted->recurrences . ' ';
$out .= $counted->getEndDate() === null ? 'none ' : 'end ';
$out .= $between->getRecurrences() === null ? 'none ' : 'count ';
$out .= $between->getEndDate()->format('m-d') . ' ' . $counted->getDateInterval()->format('%d') . ' ';
$out .= $counted->getStartDate()->format('m-d') . ' ' . ($counted instanceof Traversable ? 'y' : 'n');
$iso = DatePeriod::createFromISO8601String('R2/2012-07-01T00:00:00Z/P7D');
foreach ($iso as $date) {
    $out .= ' ' . $date->format('m-d');
}
class Span extends DatePeriod
{
    public function days(): int { return iterator_count($this); }
}
$out .= '|' . (new Span($first, $day, $end))->days();
echo $out;
";
    let mut output = Vec::new();
    mago_native::eval::run(text, &mut output)?;

    assert_eq!(
        String::from_utf8(output)?,
        "0:01-30,1:01-31,2:02-01,|DateTimeImmutable 01-31,DateTimeImmutable 02-01,|30,31,01,02,|3 4 none none 02-02 1 01-30 y 07-01 07-08 07-15|3"
    );

    Ok(())
}

/// The bytes PHP 8.5 prints for the same code.
#[test]
fn a_text_writes_dates_as_php_writes_them() -> Result<(), Box<dyn std::error::Error>> {
    let mut output = Vec::new();
    mago_native::eval::run(include_bytes!("text/dates.php"), &mut output)?;
    assert_eq!(String::from_utf8(output)?, include_str!("text/dates.out"));

    Ok(())
}

/// The line PHP 8.5 prints for the same code.
#[cfg(feature = "llvm")]
#[test]
fn a_package_makes_an_object_of_a_class_a_value_names() -> Result<(), Box<dyn std::error::Error>> {
    let source: &[u8] = b"<?php

class Tag
{
    public function __construct(public string $name = 'none') {}
}

class Made
{
    public static function run(int $turns): string
    {
        $class = 'Tag';
        $one = new $class('a');
        $two = new $one();
        $three = new ('T' . 'ag')('c');
        try {
            $bad = new $turns();
        } catch (Error $error) {
            return $one->name . $two->name . $three->name . ' ' . $error->getMessage();
        }

        return 'made';
    }
}
";
    let text = Expression::Call(FunctionId(1), vec![Expression::Int(7)]);
    let main = Function {
        name: b"App\\Commands::main".to_vec(),
        parameters: 0,
        locals: Vec::new(),
        returns: Some(Type::Int),
        asynchronous: false,
        yields: None,
        body: vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(Expression::Int(0)))],
    };
    let (classes, mut functions) = mago_native::php::lower(&[("Made.php", source)], b"Made", b"run", 1)?;
    functions.insert(0, main);

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "anonec Class name must be a valid object or a string\n");

    Ok(())
}

/// Two files declare one parent behind a guard, each with other parameter types, and a third file extends it. The
/// `require` that ran picks the parent, as it does on PHP's engine, and each branch prints what PHP 8.5 prints.
#[cfg(feature = "llvm")]
#[test]
fn a_class_takes_the_parent_the_required_file_declared() -> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let parent = |hint: &str, which: &str| {
        format!(
            "<?php\n\nif (!class_exists(Lazy::class, false)) {{\n    abstract class Lazy\n    {{\n        public function format({hint} $word): string\n        {{\n            return '{which} ' . $this->mark($word);\n        }}\n\n        abstract protected function mark($word);\n    }}\n}}\n"
        )
    };
    let (weak, strong) = (parent("", "weak"), parent("string", "strong"));
    let child = "<?php

final class Mapper extends Lazy
{
    protected function mark($word)
    {
        return $word . '!';
    }

    public function names(): string
    {
        return self::class . ' ' . __CLASS__ . ' ' . __METHOD__ . ' ' . get_class($this);
    }
}
";
    std::fs::write(folder.path().join("weak.php"), &weak)?;
    std::fs::write(folder.path().join("strong.php"), &strong)?;
    std::fs::write(folder.path().join("Mapper.php"), child)?;
    let made = b"<?php

class Made
{
    public static function run(string $parent, string $child): string
    {
        $before = class_exists('Lazy', false) ? 'declared' : 'none';
        require $parent;
        require $child;
        $mapper = new Mapper();

        return $before . ', ' . $mapper->format('a') . ', ' . ($mapper instanceof Lazy ? 'yes' : 'no') . ', ' . $mapper->names();
    }
}
";
    for which in ["weak", "strong"] {
        let path = |name: &str| -> Result<Expression, Box<dyn std::error::Error>> {
            let path = folder.path().join(name);

            Ok(Expression::Text(path.to_str().ok_or("the folder is not text")?.as_bytes().to_vec()))
        };
        let text = Expression::Call(FunctionId(1), vec![path(&format!("{which}.php"))?, path("Mapper.php")?]);
        let main = Function {
            name: b"App\\Commands::main".to_vec(),
            parameters: 0,
            locals: Vec::new(),
            returns: Some(Type::Int),
            asynchronous: false,
            yields: None,
            body: vec![Statement::WriteLine(vec![Part::Value(text)]), Statement::Return(Some(Expression::Int(0)))],
        };
        let sources: [(&str, &[u8]); 4] = [
            ("Made.php", made),
            ("weak.php", weak.as_bytes()),
            ("strong.php", strong.as_bytes()),
            ("Mapper.php", child.as_bytes()),
        ];
        let (classes, mut functions) = mago_native::php::lower(&sources, b"Made", b"run", 1)?;
        functions.insert(0, main);
        let program =
            Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
        assert_eq!(compiled(&program)?, format!("none, {which} a!, yes, Mapper Mapper Mapper::names Mapper\n"));
    }

    Ok(())
}

#[test]
fn a_class_s_own_file_runs_the_first_time_the_class_is_used() -> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let parent = "<?php

if (!class_exists(Base::class, false)) {
    abstract class Base
    {
        public function format($word): string
        {
            return $this->mark($word);
        }

        abstract protected function mark($word);
    }
}
";
    let child = "<?php

require PHP_VERSION_ID < 80000 ? __DIR__ . '/none.php' : __DIR__ . '/base.php';

final class Loud extends Base
{
    protected function mark($word)
    {
        return $word . '!';
    }
}
";
    let made = b"<?php

class Made
{
    public static function run(): string
    {
        return (new Loud())->format('a') . (new Loud())->format('b');
    }
}
";
    std::fs::write(folder.path().join("base.php"), parent)?;
    std::fs::write(folder.path().join("Loud.php"), child)?;
    let file = |name: &str| -> Result<String, Box<dyn std::error::Error>> {
        Ok(folder.path().join(name).to_str().ok_or("the folder is not text")?.to_owned())
    };
    let (base, loud) = (file("base.php")?, file("Loud.php")?);
    let main = Function {
        name: b"App\\Commands::main".to_vec(),
        parameters: 0,
        locals: Vec::new(),
        returns: Some(Type::Int),
        asynchronous: false,
        yields: None,
        body: vec![
            Statement::WriteLine(vec![Part::Value(Expression::Call(FunctionId(1), Vec::new()))]),
            Statement::Return(Some(Expression::Int(0))),
        ],
    };
    let sources: [(&str, &[u8]); 3] = [("Made.php", made), (&base, parent.as_bytes()), (&loud, child.as_bytes())];
    let (classes, mut functions) = mago_native::php::lower(&sources, b"Made", b"run", 1)?;
    functions.insert(0, main);
    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "a!b!\n");

    Ok(())
}

/// The dates PHP 8.5 prints for the same files.
#[test]
fn a_period_whose_base_its_own_file_requires_walks_php_s_dates() -> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let base = "<?php

if (!class_exists(PeriodBase::class, false)) {
    class PeriodBase extends DatePeriod
    {
    }
}
";
    let period = "<?php

require PHP_VERSION_ID < 80000 ? __DIR__ . '/none.php' : __DIR__ . '/base.php';

final class Period extends PeriodBase
{
}
";
    let made = b"<?php

class Made
{
    public static function run(): string
    {
        $utc = new DateTimeZone('UTC');
        $dates = '';
        foreach (new Period(new DateTime('2024-01-30', $utc), new DateInterval('P1D'), 2) as $date) {
            $dates .= $date->format('Y-m-d') . ' ';
        }

        return $dates;
    }
}
";
    std::fs::write(folder.path().join("base.php"), base)?;
    std::fs::write(folder.path().join("Period.php"), period)?;
    let file = |name: &str| -> Result<String, Box<dyn std::error::Error>> {
        Ok(folder.path().join(name).to_str().ok_or("the folder is not text")?.to_owned())
    };
    let (base_file, period_file) = (file("base.php")?, file("Period.php")?);
    let main = Function {
        name: b"App\\Commands::main".to_vec(),
        parameters: 0,
        locals: Vec::new(),
        returns: Some(Type::Int),
        asynchronous: false,
        yields: None,
        body: vec![
            Statement::WriteLine(vec![Part::Value(Expression::Call(FunctionId(1), Vec::new()))]),
            Statement::Return(Some(Expression::Int(0))),
        ],
    };
    let sources: [(&str, &[u8]); 3] =
        [("Made.php", made), (&base_file, base.as_bytes()), (&period_file, period.as_bytes())];
    let (classes, mut functions) = mago_native::php::lower(&sources, b"Made", b"run", 1)?;
    functions.insert(0, main);
    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "2024-01-30 2024-01-31 2024-02-01 \n");

    Ok(())
}

#[test]
fn a_class_s_file_runs_before_a_compiled_call_of_the_class() -> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let tag = "<?php

define('TAG_MARK', '!');
class_alias(Tag::class, 'Label');

class Tag
{
    public const END = '.';

    public static function of(string $word): string
    {
        return $word . constant('TAG_MARK');
    }
}
";
    let made = b"<?php

class Made
{
    public static function run(): string
    {
        $before = defined('TAG_MARK') ? 'defined' : 'none';
        $said = Tag::of('a');

        return $before . ' ' . $said . Tag::END . ' ' . (class_exists('Label') ? 'aliased' : 'no') . ' ' . get_class(new Tag());
    }
}
";
    std::fs::write(folder.path().join("Tag.php"), tag)?;
    let file = folder.path().join("Tag.php").to_str().ok_or("the folder is not text")?.to_owned();
    let main = Function {
        name: b"App\\Commands::main".to_vec(),
        parameters: 0,
        locals: Vec::new(),
        returns: Some(Type::Int),
        asynchronous: false,
        yields: None,
        body: vec![
            Statement::WriteLine(vec![Part::Value(Expression::Call(FunctionId(1), Vec::new()))]),
            Statement::Return(Some(Expression::Int(0))),
        ],
    };
    let sources: [(&str, &[u8]); 2] = [("Made.php", made), (&file, tag.as_bytes())];
    let (classes, mut functions) = mago_native::php::lower(&sources, b"Made", b"run", 1)?;
    functions.insert(0, main);
    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "none a!. aliased Tag\n");

    Ok(())
}

/// The line PHP 8.5 prints for the same code.
#[test]
fn a_compiled_class_takes_its_traits_methods_as_use_adapts_them() -> Result<(), Box<dyn std::error::Error>> {
    let source: &[u8] = b"<?php

trait Loud
{
    public function say(): string
    {
        return 'LOUD ' . __FUNCTION__ . ' ' . __TRAIT__;
    }

    public function count(): int
    {
        static $count = 0;

        return ++$count;
    }
}

trait Soft
{
    public function say(): string
    {
        return 'soft ' . __FUNCTION__ . ' ' . self::class;
    }

    private function hidden(): string
    {
        return 'hidden';
    }
}

class Voice
{
    use Loud, Soft {
        Loud::say insteadof Soft;
        Soft::say as protected whisper;
        hidden as public shown;
    }

    public function both(): string
    {
        return $this->say() . ', ' . $this->whisper();
    }
}

class Echoed
{
    use Loud;
}

class Made
{
    public static function run(): string
    {
        $voice = new Voice();
        $first = $voice->count() . $voice->count() . (new Echoed())->count();

        return $voice->both() . ', ' . $voice->shown() . ', ' . $first;
    }
}
";
    let main = Function {
        name: b"App\\Commands::main".to_vec(),
        parameters: 0,
        locals: Vec::new(),
        returns: Some(Type::Int),
        asynchronous: false,
        yields: None,
        body: vec![
            Statement::WriteLine(vec![Part::Value(Expression::Call(FunctionId(1), Vec::new()))]),
            Statement::Return(Some(Expression::Int(0))),
        ],
    };
    let (classes, mut functions) = mago_native::php::lower(&[("Made.php", source)], b"Made", b"run", 1)?;
    functions.insert(0, main);
    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "LOUD say Loud, soft say Voice, hidden, 121\n");

    Ok(())
}

/// PHP 8.5's fatal error for the same code.
#[test]
fn two_traits_that_give_one_method_stop_the_build_with_php_s_error() {
    let source: &[u8] = b"<?php

trait Loud { public function say() {} }
trait Soft { public function say() {} }
class Voice
{
    use Loud, Soft;

    public static function run(): void {}
}
";
    let refused = mago_native::php::lower(&[("Voice.php", source)], b"Voice", b"run", 0).map(|_| ());

    assert_eq!(
        refused.map_err(|error| error.construct),
        Err("Trait method Soft::say has not been applied as Voice::say, because of collision with Loud::say")
    );
}

/// The line PHP 8.5 prints for the same code.
#[test]
fn a_compiled_call_of_a_static_method_of_a_computed_class_gives_php_s_answer() -> Result<(), Box<dyn std::error::Error>>
{
    let source: &[u8] = b"<?php

class Tag
{
    public static function of(string $word, string $end = '!'): string
    {
        return $word . $end . ' ' . static::class;
    }
}

class Child extends Tag
{
}

class Provider extends Vendor\\Missing
{
}

class Made
{
    public static function run(): string
    {
        $class = 'Tag';
        $object = new Child();

        return $class::of('a') . ', ' . $object::of('b', '?');
    }
}
";
    let main = Function {
        name: b"App\\Commands::main".to_vec(),
        parameters: 0,
        locals: Vec::new(),
        returns: Some(Type::Int),
        asynchronous: false,
        yields: None,
        body: vec![
            Statement::WriteLine(vec![Part::Value(Expression::Call(FunctionId(1), Vec::new()))]),
            Statement::Return(Some(Expression::Int(0))),
        ],
    };
    let (classes, mut functions) = mago_native::php::lower(&[("Made.php", source)], b"Made", b"run", 1)?;
    functions.insert(0, main);
    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "a! Tag, b? Child\n");

    Ok(())
}

/// The line PHP 8.5 prints for the same code.
#[test]
fn a_compiled_clone_of_a_value_of_no_known_class_gives_php_s_answer() -> Result<(), Box<dyn std::error::Error>> {
    let source: &[u8] = b"<?php

class Box
{
    public function __construct(public string $name = 'a', public array $held = [1])
    {
    }

    public function __clone()
    {
        $this->name .= '*';
    }
}

class Plain
{
    public int $count = 1;
}

class Made
{
    private static function shown(Box $box): string
    {
        return $box->name . count($box->held);
    }

    private static function counted(Plain $plain): int
    {
        return $plain->count;
    }

    private static function grown(Box $box): Box
    {
        $box->held[] = 2;

        return $box;
    }

    public static function copy(mixed $value): mixed
    {
        return clone $value;
    }

    public static function run(): string
    {
        $box = new Box();
        $copy = self::copy($box);
        $copy = self::grown($copy);
        $plain = self::copy(new Plain());
        try {
            self::copy(5);
        } catch (Error $error) {
            return self::shown($box) . ' ' . self::shown($copy) . ' ' . self::counted($plain) . ' ' . $error->getMessage();
        }

        return 'cloned';
    }
}
";
    let main = Function {
        name: b"App\\Commands::main".to_vec(),
        parameters: 0,
        locals: Vec::new(),
        returns: Some(Type::Int),
        asynchronous: false,
        yields: None,
        body: vec![
            Statement::WriteLine(vec![Part::Value(Expression::Call(FunctionId(1), Vec::new()))]),
            Statement::Return(Some(Expression::Int(0))),
        ],
    };
    let (classes, mut functions) = mago_native::php::lower(&[("Made.php", source)], b"Made", b"run", 1)?;
    functions.insert(0, main);
    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "a1 a*2 1 clone(): Argument #1 ($object) must be of type object, int given\n");

    Ok(())
}

/// The line PHP 8.5 prints for the same code.
#[test]
fn a_text_walks_the_properties_of_an_object_of_its_own_class() -> Result<(), Box<dyn std::error::Error>> {
    let mut output = Vec::new();
    let text = br#"class Walked
{
    public $a = 1;
    protected $b = 2;
    private $c = 3;

    public function each(): string
    {
        $seen = '';
        foreach ($this as $name => $held) {
            $seen .= "$name$held;";
        }

        return $seen;
    }
}
$bag = new Walked();
echo $bag->each(), ' ';
foreach ($bag as $name => $held) {
    echo "$name$held;";
}
"#;
    mago_native::eval::run(text, &mut output)?;
    assert_eq!(String::from_utf8(output)?, "a1;b2;c3; a1;");

    Ok(())
}

/// What PHP 8.5 prints for the same code.
#[cfg(feature = "llvm")]
#[test]
fn a_text_leaves_out_a_property_that_holds_nothing_yet() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Made
{
    public static function run(string $code): int
    {
        eval($code);
        return 0;
    }
}
";
    let text = br#"class Sparse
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
echo $seen;
"#;
    let call = Expression::Call(FunctionId(1), vec![Expression::Text(text.to_vec())]);
    let (classes, mut functions) = mago_native::php::lower(&[("Made.php", source)], b"Made", b"run", 1)?;
    functions.insert(0, printing(call));
    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };

    assert_eq!(
        compiled(&program)?,
        "u;k;u,k O:6:\"Sparse\":2:{s:1:\"u\";N;s:1:\"k\";i:3;} \\Sparse::__set_state(array(\n   'u' => NULL,\n   'k' => 3,\n))Sparse Object\n(\n    [u] => \n    [k] => 3\n)\nu,kobject(Sparse) (2) {\n  [\"n\"]=>\n  uninitialized(int)\n  [\"s\"]=>\n  uninitialized(?string)\n  [\"u\"]=>\n  NULL\n  [\"k\"]=>\n  int(3)\n  [\"a\"]=>\n  uninitialized(array)\n  [\"o\"]=>\n  uninitialized(stdClass)\n  [\"t\"]=>\n  uninitialized(string)\n  [\"next\"]=>\n  uninitialized(?Sparse)\n}\ns;u;k;O:6:\"Sparse\":3:{s:1:\"s\";N;s:1:\"u\";N;s:1:\"k\";i:3;}s;u;k;t;0\n"
    );

    Ok(())
}

/// The bytes PHP 8.5 prints for the same code.
#[test]
fn a_compiled_method_with_yield_gives_php_s_generator() -> Result<(), Box<dyn std::error::Error>> {
    let source: &[u8] = b"<?php

class Made
{
    private $base = 10;

    private function counted(int $to, string $mark = '!'): Generator
    {
        for ($i = 0; $i < $to; $i++) {
            $sent = yield $this->base + $i;
            echo $sent, $mark;
        }

        yield 'last' => 'end';

        return 'done';
    }

    private static function doubled(array $of)
    {
        foreach ($of as $key => $value) {
            yield $key => $value * 2;
        }
    }

    private function failing(): iterable
    {
        yield 1;
        throw new RuntimeException('broke');
    }

    public static function run(): string
    {
        $made = new Made();
        $seen = '';
        foreach ($made->counted(2) as $key => $value) {
            $seen .= \"$key=$value;\";
        }
        $generator = $made->counted(2, '?');
        $seen .= $generator->current() . ';' . $generator->send('a') . ';' . $generator->key() . ';';
        $generator->next();
        $seen .= $generator->current() . ';';
        $generator->next();
        $seen .= $generator->getReturn() . ';';
        foreach (self::doubled(['x' => 1, 'y' => 2]) as $key => $value) {
            $seen .= \"$key$value;\";
        }
        try {
            foreach ($made->failing() as $value) {
                $seen .= \"$value;\";
            }
            $seen .= 'after;';
        } catch (RuntimeException $error) {
            $seen .= 'caught:' . $error->getMessage() . ';';
        }
        try {
            $failing = $made->failing();
            $failing->current();
            $failing->next();
            $seen .= 'quiet;';
        } catch (RuntimeException $error) {
            $seen .= 'called:' . $error->getMessage();
        }

        return $seen;
    }
}
";
    let main = Function {
        name: b"App\\Commands::main".to_vec(),
        parameters: 0,
        locals: Vec::new(),
        returns: Some(Type::Int),
        asynchronous: false,
        yields: None,
        body: vec![
            Statement::WriteLine(vec![Part::Value(Expression::Call(FunctionId(1), Vec::new()))]),
            Statement::Return(Some(Expression::Int(0))),
        ],
    };
    let (classes, mut functions) = mago_native::php::lower(&[("Made.php", source)], b"Made", b"run", 1)?;
    functions.insert(0, main);
    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "!!a??0=10;1=11;last=end;10;11;1;end;done;x2;y4;1;caught:broke;called:broke\n");

    Ok(())
}

/// The bytes PHP 8.5 prints for the same code.
#[test]
fn a_compiled_variadic_parameter_by_reference_writes_the_callers_variables() -> Result<(), Box<dyn std::error::Error>> {
    let source: &[u8] = b"<?php

class Changed
{
    private static function fill($with, &...$vars)
    {
        foreach ($vars as $i => &$var) {
            $var = $with . $i . $var;
        }
        unset($var);

        return count($vars);
    }

    private static function forwarded($with, &...$vars)
    {
        return self::fill($with, ...$vars);
    }

    private static function marked(array $of)
    {
        foreach ($of as &$value) {
            $value .= '.';
        }
        unset($value);

        return $of[0] . $of['k'];
    }

    private static function led(&$first, &...$vars)
    {
        return self::fill('w', $first, ...$vars);
    }

    private static function first(&...$vars)
    {
        $vars[0] = 'set';
    }

    public static function run(): string
    {
        $a = 'a';
        $b = 'b';
        $list = ['k' => 'c'];
        $seen = self::fill('x', $a, $b, $list['k']) . \";$a;$b;\" . $list['k'] . ';';
        $seen .= self::forwarded('y', $a, $b) . \";$a;$b;\";
        $many = ['d', 'e'];
        $copy = $many;
        self::fill('z', ...$many);
        $seen .= $many[0] . $many[1] . ';' . $copy[0] . $copy[1] . ';';
        self::first($a);
        $seen .= self::fill('n') . \";$a;\" . self::marked(['p', 'k' => 'q']);
        $seen .= ';' . self::led($a, $b, $list['k']) . \";$a;$b;\" . $list['k'];

        return $seen;
    }
}
";
    let main = Function {
        name: b"App\\Commands::main".to_vec(),
        parameters: 0,
        locals: Vec::new(),
        returns: Some(Type::Int),
        asynchronous: false,
        yields: None,
        body: vec![
            Statement::WriteLine(vec![Part::Value(Expression::Call(FunctionId(1), Vec::new()))]),
            Statement::Return(Some(Expression::Int(0))),
        ],
    };
    let (classes, mut functions) = mago_native::php::lower(&[("Changed.php", source)], b"Changed", b"run", 1)?;
    functions.insert(0, main);
    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "3;x0a;x1b;x2c;2;y0x0a;y1x1b;z0dz1e;de;0;set;p.q.;3;w0set;w1y1x1b;w2x2c\n");

    Ok(())
}

#[test]
fn a_call_by_name_reaches_no_function_of_a_script_nothing_names() -> Result<(), Box<dyn std::error::Error>> {
    let main: &[u8] = b"<?php class Shown { public static function run(): string {
        $arguments = ['a']; $name = 'shown_of'; return $name(...$arguments); } }";
    let helpers: &[u8] = b"<?php function shown_of($one) { return $one; }";
    let script: &[u8] = b"<?php echo 'started'; function read_of($path) { return new ByHandOnly($path); }";
    let sources = [("Shown.php", main), ("helpers.php", helpers), ("by-hand.php", script)];
    let loaded = ["Shown.php", "helpers.php"];
    mago_native::php::lower_package(&sources, &loaded, b"Shown", b"run", 1)?;
    let every = mago_native::php::lower(&sources, b"Shown", b"run", 1);
    assert_eq!(every.err().map(|refused| refused.construct), Some("A class that no file declares"));

    Ok(())
}

/// The bytes PHP 8.5 prints for the same code.
#[test]
fn a_compiled_class_answers_for_a_property_it_does_not_declare() -> Result<(), Box<dyn std::error::Error>> {
    let source: &[u8] = b"<?php

class Answering
{
    private $held = [];
    public $declared = 'own';

    public function __get($name)
    {
        echo \"get $name;\";

        return $this->held[$name] ?? \"none of $name\";
    }

    public function __set($name, $value)
    {
        echo \"set $name;\";
        $this->held[$name] = $value;
    }

    public function __isset($name)
    {
        echo \"isset $name;\";

        return isset($this->held[$name]);
    }

    public function __unset($name)
    {
        echo \"unset $name;\";
        unset($this->held[$name]);
    }

    public function inside(): string
    {
        $this->years = 3;
        $this->years += 2;

        return $this->years . ';' . $this->declared;
    }
}

class Asked
{
    public static function run(): string
    {
        $bag = new Answering();
        $seen = $bag->inside() . ';';
        $seen .= $bag->months . ';';
        $bag->months = 4;
        $seen .= $bag->months . ';';
        $seen .= (isset($bag->months) ? 'y' : 'n') . (isset($bag->weeks) ? 'y' : 'n') . ';';
        unset($bag->months);
        $seen .= (isset($bag->months) ? 'y' : 'n') . ';';
        $seen .= $bag->declared;

        return $seen;
    }
}
";
    let main = Function {
        name: b"App\\Commands::main".to_vec(),
        parameters: 0,
        locals: Vec::new(),
        returns: Some(Type::Int),
        asynchronous: false,
        yields: None,
        body: vec![
            Statement::WriteLine(vec![Part::Value(Expression::Call(FunctionId(1), Vec::new()))]),
            Statement::Return(Some(Expression::Int(0))),
        ],
    };
    let (classes, mut functions) = mago_native::php::lower(&[("Asked.php", source)], b"Asked", b"run", 1)?;
    functions.insert(0, main);
    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(
        compiled(&program)?,
        "set years;get years;set years;get years;get months;set months;get months;isset months;isset weeks;unset months;isset months;5;own;none of months;4;yn;n;own\n"
    );

    Ok(())
}

/// The bytes PHP 8.5 prints for the same code.
#[test]
fn a_compiled_variable_that_holds_nothing_reads_as_null_with_a_warning() -> Result<(), Box<dyn std::error::Error>> {
    let source: &[u8] = b"<?php

class Emptied
{
    private static function taken(&$one)
    {
        $one = 'filled';
    }

    private static function parsed(int $count)
    {
        for ($i = 0; $i < $count; $i++) {
            $parsed = \"p$i\";
        }

        return $parsed;
    }

    public static function run(): string
    {
        set_error_handler(function (int $level, string $message, string $file, int $line) {
            echo \"$message at $line;\";

            return true;
        });
        $seen = self::parsed(2) . ';' . (self::parsed(0) ?? 'none') . ';';
        $seen .= self::parsed(0) === null ? 'n;' : 'v;';
        $a = 1;
        $b = 'b';
        unset($a, $b);
        $seen .= (isset($a) ? 'y' : 'n') . (isset($b) ? 'y' : 'n') . ';';
        $seen .= ($b ?? 'gone') . ';';
        $seen .= $a . ';';
        if (strlen($seen) > 100) {
            $never = 1;
        }
        self::taken($never);
        $seen .= $never . ';';
        $a = 5;
        $seen .= $a;

        return $seen;
    }
}
";
    let main = Function {
        name: b"App\\Commands::main".to_vec(),
        parameters: 0,
        locals: Vec::new(),
        returns: Some(Type::Int),
        asynchronous: false,
        yields: None,
        body: vec![
            Statement::WriteLine(vec![Part::Value(Expression::Call(FunctionId(1), Vec::new()))]),
            Statement::Return(Some(Expression::Int(0))),
        ],
    };
    let (classes, mut functions) = mago_native::php::lower(&[("Emptied.php", source)], b"Emptied", b"run", 1)?;
    functions.insert(0, main);
    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(
        compiled(&program)?,
        "Undefined variable $parsed at 16;Undefined variable $parsed at 16;Undefined variable $a at 33;p1;none;n;nn;gone;;filled;5\n"
    );

    Ok(())
}

/// The bytes PHP 8.5 prints for the same code.
#[test]
fn a_compiled_method_extracts_and_compacts_its_variables() -> Result<(), Box<dyn std::error::Error>> {
    let source: &[u8] = b"<?php

class Listed
{
    private static function options(): array
    {
        return ['short' => true, 'parts' => 3, 'other' => 'x', 0 => 'zero', 'bad name' => 1];
    }

    private static function read(int $parts = 1, $short = null)
    {
        $join = 'kept';
        $count = extract(self::options());
        $seen = \"$count;$parts;\" . ($short ? 'y' : 'n') . \";$join;\";
        $count = extract(['parts' => 9, 'late' => 'l', 'join' => 'j'], EXTR_SKIP);
        $seen .= \"$count;$parts;$late;$join;\";
        $seen .= extract(['short' => 'p', 7 => 's'], EXTR_PREFIX_ALL, 'pre') . \";$pre_short;$pre_7;\";
        extract(['join' => 'o', 'nothing' => 1], EXTR_IF_EXISTS);
        $seen .= \"$join;\" . (isset($nothing) ? 'set' : 'unset') . ';';
        foreach (compact('join', ['parts', 'late'], 'missing', 1) as $name => $value) {
            $seen .= \"$name=$value,\";
        }

        return $seen;
    }

    public static function run(): string
    {
        set_error_handler(function (int $level, string $message) {
            echo \"$message;\";

            return true;
        });

        return self::read();
    }
}
";
    let main = Function {
        name: b"App\\Commands::main".to_vec(),
        parameters: 0,
        locals: Vec::new(),
        returns: Some(Type::Int),
        asynchronous: false,
        yields: None,
        body: vec![
            Statement::WriteLine(vec![Part::Value(Expression::Call(FunctionId(1), Vec::new()))]),
            Statement::Return(Some(Expression::Int(0))),
        ],
    };
    let (classes, mut functions) = mago_native::php::lower(&[("Listed.php", source)], b"Listed", b"run", 1)?;
    functions.insert(0, main);
    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(
        compiled(&program)?,
        "compact(): Undefined variable $missing;compact(): Argument #4 must be string or array of strings, int given;3;3;y;kept;1;3;l;kept;2;p;s;o;unset;join=o,parts=3,late=l,\n"
    );

    Ok(())
}

/// The bytes PHP 8.5 prints for the same code.
#[test]
fn a_compiled_object_that_a_closure_shares_is_read_and_written() -> Result<(), Box<dyn std::error::Error>> {
    let source: &[u8] = b"<?php

class Kept
{
    public $strict = false;
    private $count = 1;

    public function add(int $more): int
    {
        return $this->count += $more;
    }

    public static function run(): string
    {
        $held = new static();
        $before = $held->strict;
        $held->strict = true;
        $change = function () use (&$held) {
            return $held->add(2);
        };
        $seen = ($before ? 'y' : 'n') . ';' . $change() . ';';
        $held->strict = $before;
        $seen .= ($held->strict ? 'y' : 'n') . ';' . $held->add(1);

        return $seen;
    }
}
";
    let main = Function {
        name: b"App\\Commands::main".to_vec(),
        parameters: 0,
        locals: Vec::new(),
        returns: Some(Type::Int),
        asynchronous: false,
        yields: None,
        body: vec![
            Statement::WriteLine(vec![Part::Value(Expression::Call(FunctionId(1), Vec::new()))]),
            Statement::Return(Some(Expression::Int(0))),
        ],
    };
    let (classes, mut functions) = mago_native::php::lower(&[("Kept.php", source)], b"Kept", b"run", 1)?;
    functions.insert(0, main);
    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "n;3;n;4\n");

    Ok(())
}

/// The bytes PHP 8.5 prints for the same code.
#[test]
fn a_compiled_function_reads_the_arguments_its_caller_passed() -> Result<(), Box<dyn std::error::Error>> {
    let source: &[u8] = b"<?php

class Counted
{
    public function __construct($first = 0)
    {
        echo 'new ', func_num_args(), ';';
    }

    public function take($a, $b = 2, $c = 3)
    {
        $seen = func_num_args() . ':' . implode(',', func_get_args());
        $a = 'changed';

        return $seen . ' ' . func_get_arg(0) . ';';
    }

    public static function none()
    {
        return func_num_args() . ':' . implode(',', func_get_args()) . ';';
    }

    private function inner($x = null)
    {
        return func_num_args();
    }

    public static function run(): string
    {
        $made = new Counted();
        $made = new Counted(1);
        $seen = $made->take(1) . $made->take(1, 5) . $made->take(1, 2, 3, 4, 5);
        $seen .= self::none() . self::none('p', 'q');
        $seen .= $made->take($made->inner()) . $made->take($made->inner(9), $made->inner());
        $seen .= call_user_func([$made, 'take'], 'n');
        try {
            $made->past();
        } catch (ValueError $error) {
            $seen .= $error->getMessage();
        }

        return $seen;
    }

    public function past()
    {
        return func_get_arg(0);
    }
}
";
    let main = Function {
        name: b"App\\Commands::main".to_vec(),
        parameters: 0,
        locals: Vec::new(),
        returns: Some(Type::Int),
        asynchronous: false,
        yields: None,
        body: vec![
            Statement::WriteLine(vec![Part::Value(Expression::Call(FunctionId(1), Vec::new()))]),
            Statement::Return(Some(Expression::Int(0))),
        ],
    };
    let (classes, mut functions) = mago_native::php::lower(&[("Counted.php", source)], b"Counted", b"run", 1)?;
    functions.insert(0, main);
    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(
        compiled(&program)?,
        "new 0;new 1;1:1 changed;2:1,5 changed;5:1,2,3,4,5 changed;0:;2:p,q;1:0 changed;2:1,0 changed;1:n changed;func_get_arg(): Argument #1 ($position) must be less than the number of the arguments passed to the currently executed function\n"
    );

    Ok(())
}

/// The bytes PHP 8.5 prints for the same code.
#[test]
fn a_compiled_comparison_of_two_objects_gives_php_s_order() -> Result<(), Box<dyn std::error::Error>> {
    let source: &[u8] = b"<?php

class Price
{
    public function __construct(public int $units = 0, private string $currency = 'eur')
    {
    }

    private static function compared(object $one, object $two): string
    {
        $seen = ($one < $two ? 'l' : '-') . ($one <= $two ? 'L' : '-') . ($one > $two ? 'g' : '-');
        $seen .= ($one >= $two ? 'G' : '-') . ($one == $two ? 'e' : '-') . ($one != $two ? 'n' : '-');

        return $seen . ($one <=> $two) . ';';
    }

    public static function run(): string
    {
        $seen = self::compared(new Price(1), new Price(2)) . self::compared(new Price(2), new Price(2));
        $seen .= self::compared(new Price(3, 'eur'), new Price(3, 'chf'));
        $seen .= self::compared(new Price(1), new ArrayObject([]));
        $early = new DateTimeImmutable('2026-01-01');
        $seen .= self::compared($early, new DateTime('2026-02-01'));

        return $seen . self::compared($early, $early);
    }
}
";
    let main = Function {
        name: b"App\\Commands::main".to_vec(),
        parameters: 0,
        locals: Vec::new(),
        returns: Some(Type::Int),
        asynchronous: false,
        yields: None,
        body: vec![
            Statement::WriteLine(vec![Part::Value(Expression::Call(FunctionId(1), Vec::new()))]),
            Statement::Return(Some(Expression::Int(0))),
        ],
    };
    let (classes, mut functions) = mago_native::php::lower(&[("Price.php", source)], b"Price", b"run", 1)?;
    functions.insert(0, main);
    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "lL---n-1;-L-Ge-0;--gG-n1;-----n1;lL---n-1;-L-Ge-0;\n");

    Ok(())
}

/// The bytes PHP 8.5 prints for the same code.
#[test]
fn a_compiled_throw_of_either_exception_and_a_negated_value() -> Result<(), Box<dyn std::error::Error>> {
    let source: &[u8] = b"<?php

class Rethrown
{
    private static function chosen(bool $first): string
    {
        try {
            try {
                throw new OutOfRangeException('range');
            } catch (Throwable $second) {
                $other = new LogicException('logic');
                throw $first ? $second : $other;
            }
        } catch (Exception $caught) {
            return get_class($caught) . ':' . $caught->getMessage() . ';';
        }
    }

    private static function negated(array $values): string
    {
        $seen = '';
        foreach ($values as $value) {
            $seen .= var_export(-$value, true) . ';';
        }

        return $seen;
    }

    public static function run(): string
    {
        return self::chosen(true) . self::chosen(false) . self::negated([3, -2.5, '7', '0.5', true, null]);
    }
}
";
    let main = Function {
        name: b"App\\Commands::main".to_vec(),
        parameters: 0,
        locals: Vec::new(),
        returns: Some(Type::Int),
        asynchronous: false,
        yields: None,
        body: vec![
            Statement::WriteLine(vec![Part::Value(Expression::Call(FunctionId(1), Vec::new()))]),
            Statement::Return(Some(Expression::Int(0))),
        ],
    };
    let (classes, mut functions) = mago_native::php::lower(&[("Rethrown.php", source)], b"Rethrown", b"run", 1)?;
    functions.insert(0, main);
    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "OutOfRangeException:range;LogicException:logic;-3;2.5;-7;-0.5;-1;0;\n");

    Ok(())
}

/// The bytes PHP 8.5 prints for the same code.
#[test]
fn a_compiled_variable_variable_reads_and_writes_by_name() -> Result<(), Box<dyn std::error::Error>> {
    let source: &[u8] = b"<?php

class Named
{
    private static function read(int $days = 9, int $hours = 2): string
    {
        $seen = '';
        foreach (['days', 'hours'] as $unit) {
            $seen .= $$unit . ',' . ${'ho' . 'urs'} . ';';
        }
        $key = 'days';
        if ($$key === 9) {
            $$key = 'changed';
        }
        $seen .= \"$days;\";
        $new = 'later';
        $$new = 'made';
        extract(['extra' => 'x']);
        foreach (['later', 'extra', 'nothing'] as $name) {
            $seen .= ($$name ?: 'none') . ';';
        }
        $result = 9;
        $result /= 2;
        $seen .= $result . ';';
        $result /= 9;

        return $seen . var_export($result, true);
    }

    public static function run(): string
    {
        set_error_handler(function (int $level, string $message) {
            echo \"$message;\";

            return true;
        });

        return self::read();
    }
}
";
    let main = Function {
        name: b"App\\Commands::main".to_vec(),
        parameters: 0,
        locals: Vec::new(),
        returns: Some(Type::Int),
        asynchronous: false,
        yields: None,
        body: vec![
            Statement::WriteLine(vec![Part::Value(Expression::Call(FunctionId(1), Vec::new()))]),
            Statement::Return(Some(Expression::Int(0))),
        ],
    };
    let (classes, mut functions) = mago_native::php::lower(&[("Named.php", source)], b"Named", b"run", 1)?;
    functions.insert(0, main);
    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "Undefined variable $nothing;9,2;2,2;changed;made;x;none;4.5;0.5\n");

    Ok(())
}

/// The bytes PHP 8.5 prints for the same code.
#[test]
fn a_compiled_closure_gathers_the_arguments_of_a_variadic_parameter() -> Result<(), Box<dyn std::error::Error>> {
    let source: &[u8] = b"<?php

class Gathered
{
    public static function run(): string
    {
        $all = function (...$parameters) {
            return count($parameters) . ':' . implode(',', $parameters) . ';';
        };
        $after = function ($first, $second = 's', ...$rest) {
            return \"$first$second \" . count($rest) . implode('', $rest) . ';';
        };
        $seen = $all() . $all(1) . $all(1, 2, 3);
        $seen .= $after('a') . $after('a', 'b') . $after('a', 'b', 'c', 'd');
        $list = [4, 5, 6];
        $seen .= $all(...$list) . $after(...$list);

        return $seen . call_user_func_array($all, ['x', 'y']);
    }
}
";
    let main = Function {
        name: b"App\\Commands::main".to_vec(),
        parameters: 0,
        locals: Vec::new(),
        returns: Some(Type::Int),
        asynchronous: false,
        yields: None,
        body: vec![
            Statement::WriteLine(vec![Part::Value(Expression::Call(FunctionId(1), Vec::new()))]),
            Statement::Return(Some(Expression::Int(0))),
        ],
    };
    let (classes, mut functions) = mago_native::php::lower(&[("Gathered.php", source)], b"Gathered", b"run", 1)?;
    functions.insert(0, main);
    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "0:;1:1;3:1,2,3;as 0;ab 0;ab 2cd;3:4,5,6;45 16;2:x,y;\n");

    Ok(())
}

/// The bytes PHP 8.5 prints for the same code.
#[test]
fn a_compiled_call_that_gives_nothing_reads_as_null() -> Result<(), Box<dyn std::error::Error>> {
    let source: &[u8] = b"<?php

class Voided
{
    private static function said(string $what): void
    {
        echo \"$what;\";
    }

    public static function run(): string
    {
        $first = true;
        $first ? self::said('one') : self::said('two');
        !$first ? self::said('three') : self::said('four');
        $given = self::said('five');

        return $given === null ? 'null' : 'value';
    }
}
";
    let main = Function {
        name: b"App\\Commands::main".to_vec(),
        parameters: 0,
        locals: Vec::new(),
        returns: Some(Type::Int),
        asynchronous: false,
        yields: None,
        body: vec![
            Statement::WriteLine(vec![Part::Value(Expression::Call(FunctionId(1), Vec::new()))]),
            Statement::Return(Some(Expression::Int(0))),
        ],
    };
    let (classes, mut functions) = mago_native::php::lower(&[("Voided.php", source)], b"Voided", b"run", 1)?;
    functions.insert(0, main);
    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "one;four;five;null\n");

    Ok(())
}

/// The bytes PHP 8.5 prints for the same code.
#[test]
fn a_compiled_property_of_a_computed_name_is_read_and_written() -> Result<(), Box<dyn std::error::Error>> {
    let source: &[u8] = b"<?php

class Keyed
{
    public $days = 1;
    protected $weeks = 2;
    private $months = 3;

    public static function run(): string
    {
        $made = new self();
        $seen = '';
        foreach (['days', 'weeks', 'months'] as $key) {
            $value = $made->$key;
            $made->$key = $value * 10;
            $seen .= $made->{$key} . ';';
            $made->$key += 1;
            $seen .= $made->$key . (isset($made->$key) ? 'y' : 'n') . ';';
        }
        foreach (['days' => 4, 'months' => 5] as $key => $value) {
            $made->$key = $value;
        }

        return $seen . $made->sum();
    }

    private function sum(): int
    {
        foreach (['weeks' => 6] as $key => $value) {
            $this->$key = $value;
        }

        return $this->days + $this->weeks + $this->months;
    }
}
";
    let main = Function {
        name: b"App\\Commands::main".to_vec(),
        parameters: 0,
        locals: Vec::new(),
        returns: Some(Type::Int),
        asynchronous: false,
        yields: None,
        body: vec![
            Statement::WriteLine(vec![Part::Value(Expression::Call(FunctionId(1), Vec::new()))]),
            Statement::Return(Some(Expression::Int(0))),
        ],
    };
    let (classes, mut functions) = mago_native::php::lower(&[("Keyed.php", source)], b"Keyed", b"run", 1)?;
    functions.insert(0, main);
    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "10;11y;20;21y;30;31y;15\n");

    Ok(())
}

/// The bytes PHP 8.5 prints for the same code.
#[test]
fn a_compiled_loop_by_reference_over_a_variable_variable_writes_it() -> Result<(), Box<dyn std::error::Error>> {
    let source: &[u8] = b"<?php

class Looped
{
    public static function run(): string
    {
        $months = ['a', 'b'];
        $days = ['c', 'd'];
        $more = ['1', '2'];
        foreach (['months', 'days'] as $variable) {
            foreach ($$variable as $index => &$name) {
                $name .= '|' . $more[$index];
            }
        }
        $name = 'last';

        return implode(',', $months) . ';' . implode(',', $days);
    }
}
";
    let main = Function {
        name: b"App\\Commands::main".to_vec(),
        parameters: 0,
        locals: Vec::new(),
        returns: Some(Type::Int),
        asynchronous: false,
        yields: None,
        body: vec![
            Statement::WriteLine(vec![Part::Value(Expression::Call(FunctionId(1), Vec::new()))]),
            Statement::Return(Some(Expression::Int(0))),
        ],
    };
    let (classes, mut functions) = mago_native::php::lower(&[("Looped.php", source)], b"Looped", b"run", 1)?;
    functions.insert(0, main);
    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "a|1,b|2;c|1,last\n");

    Ok(())
}

/// The bytes PHP 8.5 prints for the same code.
#[test]
fn a_compiled_call_of_php_s_function_names_an_argument_past_one_it_leaves_out() -> Result<(), Box<dyn std::error::Error>>
{
    let source: &[u8] = b"<?php

class Skipped
{
    public static function run(): string
    {
        $seen = preg_replace_callback('/(a)|(b)/', static fn (array $found) => $found[0][1], 'abab', flags: PREG_OFFSET_CAPTURE);
        $seen .= ';' . implode(',', preg_split('/-/', '1-2-3', flags: PREG_SPLIT_NO_EMPTY));

        return $seen . ';' . preg_replace('/x/', 'y', 'xxx', limit: 2);
    }
}
";
    let main = Function {
        name: b"App\\Commands::main".to_vec(),
        parameters: 0,
        locals: Vec::new(),
        returns: Some(Type::Int),
        asynchronous: false,
        yields: None,
        body: vec![
            Statement::WriteLine(vec![Part::Value(Expression::Call(FunctionId(1), Vec::new()))]),
            Statement::Return(Some(Expression::Int(0))),
        ],
    };
    let (classes, mut functions) = mago_native::php::lower(&[("Skipped.php", source)], b"Skipped", b"run", 1)?;
    functions.insert(0, main);
    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "0123;1,2,3;yyx\n");

    Ok(())
}

/// The bytes PHP 8.5 prints for the same code.
#[test]
fn a_compiled_property_of_a_nullable_property_s_object_is_written() -> Result<(), Box<dyn std::error::Error>> {
    let source: &[u8] = b"<?php

class Span
{
    public int $invert = 0;
}

class Spanned
{
    public ?Span $span = null;

    public static function run(): string
    {
        $made = new self();
        $made->span = new Span();
        $made->span->invert = 1;
        $seen = $made->span->invert;
        $made->span->invert += 4;

        return $seen . ';' . $made->span->invert;
    }
}
";
    let main = Function {
        name: b"App\\Commands::main".to_vec(),
        parameters: 0,
        locals: Vec::new(),
        returns: Some(Type::Int),
        asynchronous: false,
        yields: None,
        body: vec![
            Statement::WriteLine(vec![Part::Value(Expression::Call(FunctionId(1), Vec::new()))]),
            Statement::Return(Some(Expression::Int(0))),
        ],
    };
    let (classes, mut functions) = mago_native::php::lower(&[("Spanned.php", source)], b"Spanned", b"run", 1)?;
    functions.insert(0, main);
    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "1;5\n");

    Ok(())
}

/// The bytes PHP 8.5 prints for the same code.
#[test]
fn a_compiled_date_period_is_serialized_and_read_back() -> Result<(), Box<dyn std::error::Error>> {
    let source: &[u8] = b"<?php

class Weekly extends DatePeriod
{
    private $label = 'none';
    protected $tag = 't';

    public function labelled(string $label): string
    {
        $this->label = $label;
        $copy = unserialize(serialize($this));

        return $copy->label . ',' . $copy->tag . ',' . $copy->getStartDate()->format('Y-m-d');
    }
}

class Stored
{
    public static function run(): string
    {
        $period = new Weekly(new DateTime('2026-01-01'), new DateInterval('P7D'), 2);
        $seen = $period->labelled('mine') . ';' . implode(',', array_keys($period->__serialize())) . ';';
        $period->__unserialize(['recurrences' => 5] + $period->__serialize());
        $seen .= count(iterator_to_array($period));
        try {
            $period->__unserialize(['start' => 1]);
        } catch (Error $thrown) {
            $seen .= ';' . $thrown->getMessage();
        }

        return str_replace(\"\\0\", '.', $seen);
    }
}
";
    let main = Function {
        name: b"App\\Commands::main".to_vec(),
        parameters: 0,
        locals: Vec::new(),
        returns: Some(Type::Int),
        asynchronous: false,
        yields: None,
        body: vec![
            Statement::WriteLine(vec![Part::Value(Expression::Call(FunctionId(1), Vec::new()))]),
            Statement::Return(Some(Expression::Int(0))),
        ],
    };
    let (classes, mut functions) = mago_native::php::lower(&[("Stored.php", source)], b"Stored", b"run", 1)?;
    functions.insert(0, main);
    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(
        compiled(&program)?,
        "mine,t,2026-01-01;start,current,end,interval,recurrences,include_start_date,include_end_date,.Weekly.label,.*.tag;5;Invalid serialization data for DatePeriod object\n"
    );

    Ok(())
}

/// The bytes PHP 8.5 prints for the same code.
#[test]
fn a_compiled_static_method_is_called_on_an_object() -> Result<(), Box<dyn std::error::Error>> {
    let source: &[u8] = b"<?php

class Unit
{
    public static function isMutable(): bool
    {
        return true;
    }

    protected static function named(): string
    {
        return static::class;
    }

    private static function secret(): string
    {
        return 's';
    }

    public function describe(): string
    {
        return ($this->isMutable() ? 'm' : 'i') . ',' . $this->named() . ',' . $this->secret();
    }

    public static function run(): string
    {
        $made = [new self(), new Fixed()];

        return $made[0]->describe() . ';' . $made[1]->describe() . ';' . (new Fixed())->isMutable()
            . ';' . (new self())->isMutable();
    }
}

class Fixed extends Unit
{
    public static function isMutable(): bool
    {
        return false;
    }
}
";
    let main = Function {
        name: b"App\\Commands::main".to_vec(),
        parameters: 0,
        locals: Vec::new(),
        returns: Some(Type::Int),
        asynchronous: false,
        yields: None,
        body: vec![
            Statement::WriteLine(vec![Part::Value(Expression::Call(FunctionId(1), Vec::new()))]),
            Statement::Return(Some(Expression::Int(0))),
        ],
    };
    let (classes, mut functions) = mago_native::php::lower(&[("Unit.php", source)], b"Unit", b"run", 1)?;
    functions.insert(0, main);
    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "m,Unit,s;i,Fixed,s;;1\n");

    Ok(())
}

#[cfg(feature = "llvm")]
#[test]
fn an_uncaught_error_of_a_library_function_is_reported_with_its_place() -> Result<(), Box<dyn std::error::Error>> {
    let source: &[u8] = b"<?php

class Refused
{
    public static function run(): string
    {
        return (string) count(getenv());
    }
}
";
    let main = Function {
        name: b"App\\Commands::main".to_vec(),
        parameters: 0,
        locals: Vec::new(),
        returns: Some(Type::Int),
        asynchronous: false,
        yields: None,
        body: vec![
            Statement::WriteLine(vec![Part::Value(Expression::Call(FunctionId(1), Vec::new()))]),
            Statement::Return(Some(Expression::Int(0))),
        ],
    };
    let (classes, mut functions) = mago_native::php::lower(&[("Refused.php", source)], b"Refused", b"run", 1)?;
    functions.insert(0, main);
    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    let report = compiled(&program).unwrap_or_else(|refused| refused.to_string());
    assert_eq!(
        report,
        "exit status: 255: \nFatal error: Uncaught Error: getenv() of every variable is not answered yet in Refused.php:7\n\
         Stack trace:\n#0 {main}\n  thrown in Refused.php on line 7\n"
    );

    Ok(())
}

/// The bytes PHP 8.5 prints for the same code.
#[cfg(feature = "llvm")]
#[test]
fn what_a_compiled_call_throws_has_php_s_line() -> Result<(), Box<dyn std::error::Error>> {
    let source: &[u8] = b"<?php

class Placed
{
    private int $hidden = 1;

    private function rows(): array
    {
        return [strtoupper('a'),
            NAN];
    }

    public static function run(): string
    {
        $made = new self();
        $seen = [];
        try {
            json_encode(
                $made->rows(), JSON_THROW_ON_ERROR);
        } catch (Exception $thrown) {
            $seen[] = $thrown->getLine();
        }
        try {
            $list = [3, 1, 2];
            usort($list, static function ($a, $b) {
                strlen(strtoupper('b'));

                return $a <=> $b;
            });
            preg_replace_callback_array([
                '/a/' => static fn ($found) => strtoupper($found[0]),
                5 => static fn ($found) => ''],
                'a');
        } catch (Error $thrown) {
            $seen[] = $thrown->getLine() . ' ' . basename($thrown->getFile());
        }
        $any = [new self()];
        try {
            $any[0]->missing();
        } catch (Error $thrown) {
            $seen[] = $thrown->getLine() . ' ' . $thrown->getMessage();
        }
        try {
            $any[0]->hidden = 2;
            $none = [null];
            $none[0]->missing();
        } catch (Error $thrown) {
            $seen[] = $thrown->getLine();
        }

        return implode(';', $seen);
    }
}
";
    let main = Function {
        name: b"App\\Commands::main".to_vec(),
        parameters: 0,
        locals: Vec::new(),
        returns: Some(Type::Int),
        asynchronous: false,
        yields: None,
        body: vec![
            Statement::WriteLine(vec![Part::Value(Expression::Call(FunctionId(1), Vec::new()))]),
            Statement::Return(Some(Expression::Int(0))),
        ],
    };
    let (classes, mut functions) = mago_native::php::lower(&[("Placed.php", source)], b"Placed", b"run", 1)?;
    functions.insert(0, main);
    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(
        compiled(&program).unwrap_or_else(|refused| refused.to_string()),
        "18;30 Placed.php;39 Call to undefined method Placed::missing();46\n"
    );

    Ok(())
}

/// The bytes PHP 8.5 prints for the same code.
#[cfg(feature = "llvm")]
#[test]
fn what_a_name_reaches_throws_has_php_s_line() -> Result<(), Box<dyn std::error::Error>> {
    let source: &[u8] = b"<?php

class Kept
{
    private int $hidden = 1;

    public function __construct(public readonly int $at = 1)
    {
    }
}

class Asked
{
    public static function run(): string
    {
        $any = [new Kept()];
        $seen = [];
        try {
            $any[0]->hidden = 2;
        } catch (Error $thrown) {
            $seen[] = $thrown->getLine() . ' ' . basename($thrown->getFile()) . ' ' . $thrown->getMessage();
        }
        try {
            $any[0]->at = 2;
        } catch (Error $thrown) {
            $seen[] = $thrown->getLine() . ' ' . $thrown->getMessage();
        }
        try {
            $name = 'gone';
            $any[0]->$name();
        } catch (Error $thrown) {
            $seen[] = $thrown->getLine() . ' ' . $thrown->getMessage();
        }
        try {
            $called = ['absent'];
            $called[0]();
        } catch (Error $thrown) {
            $seen[] = $thrown->getLine() . ' ' . $thrown->getMessage();
        }

        return implode(';', $seen);
    }
}
";
    let main = Function {
        name: b"App\\Commands::main".to_vec(),
        parameters: 0,
        locals: Vec::new(),
        returns: Some(Type::Int),
        asynchronous: false,
        yields: None,
        body: vec![
            Statement::WriteLine(vec![Part::Value(Expression::Call(FunctionId(1), Vec::new()))]),
            Statement::Return(Some(Expression::Int(0))),
        ],
    };
    let (classes, mut functions) = mago_native::php::lower(&[("Asked.php", source)], b"Asked", b"run", 1)?;
    functions.insert(0, main);
    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(
        compiled(&program).unwrap_or_else(|refused| refused.to_string()),
        "19 Asked.php Cannot access private property Kept::$hidden;24 Cannot modify readonly property Kept::$at;30 Call to undefined method Kept::gone();36 Call to undefined function absent()\n"
    );

    Ok(())
}

/// The bytes PHP 8.5 prints for the same code.
#[cfg(feature = "llvm")]
#[test]
fn the_abbreviations_and_mime_headers_read_as_php_s() -> Result<(), Box<dyn std::error::Error>> {
    let source: &[u8] = b"<?php

class Three
{
    public static function run(): string
    {
        $seen = [];
        $all = DateTimeZone::listAbbreviations();
        $seen[] = count($all);
        $seen[] = json_encode($all['utc']);
        $seen[] = json_encode($all['cet'][0]);
        $seen[] = var_export(timezone_name_from_abbr('CET'), true);
        $seen[] = var_export(timezone_name_from_abbr('', 3600, 0), true);
        $seen[] = var_export(timezone_name_from_abbr('nothing'), true);
        foreach ([
            '=?UTF-8?B?UHLDvGZ1bmc=?=',
            'Subject: =?ISO-8859-1?Q?Keld_J=F8rn?= =?UTF-8?Q?_Simonsen?= <k@dk>',
            \"=?utf-8?q?folded?=\\r\\n =?utf-8?q?line?=\",
            'plain =?broken?x?abc?= end',
            '=?none?q?a?= b',
            '=?utf-8*en?q?lang?=',
            \"first\\r\\nsecond\",
        ] as $header) {
            foreach ([0, 2] as $mode) {
                $read = @iconv_mime_decode($header, $mode, 'UTF-8');
                $seen[] = $read === false ? 'false' : $read;
            }
        }

        return implode('|', $seen);
    }
}
";
    let main = Function {
        name: b"App\\Commands::main".to_vec(),
        parameters: 0,
        locals: Vec::new(),
        returns: Some(Type::Int),
        asynchronous: false,
        yields: None,
        body: vec![
            Statement::WriteLine(vec![Part::Value(Expression::Call(FunctionId(1), Vec::new()))]),
            Statement::Return(Some(Expression::Int(0))),
        ],
    };
    let (classes, mut functions) = mago_native::php::lower(&[("Three.php", source)], b"Three", b"run", 1)?;
    functions.insert(0, main);
    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(
        compiled(&program).unwrap_or_else(|refused| refused.to_string()),
        "144|[{\"dst\":false,\"offset\":0,\"timezone_id\":\"Etc\\/Universal\"},{\"dst\":false,\"offset\":0,\"timezone_id\":\"Etc\\/UTC\"},{\"dst\":false,\"offset\":0,\"timezone_id\":\"Etc\\/Zulu\"},{\"dst\":false,\"offset\":0,\"timezone_id\":\"UTC\"},{\"dst\":false,\"offset\":0,\"timezone_id\":\"UTC\"}]|{\"dst\":false,\"offset\":3600,\"timezone_id\":\"Europe\\/Berlin\"}|'Europe/Berlin'|'Europe/Paris'|false|Prüfung|Prüfung|Subject: Keld Jørn Simonsen <k@dk>|Subject: Keld Jørn Simonsen <k@dk>|foldedline|foldedline|false|plain =?broken?x?abc?= end|false|=?none?q?a?= b|lang|lang|first|first\n"
    );

    Ok(())
}

/// The bytes PHP 8.5 prints for the same code.
#[cfg(feature = "llvm")]
#[test]
fn an_unset_a_class_refuses_throws_php_s_error() -> Result<(), Box<dyn std::error::Error>> {
    let source: &[u8] = b"<?php

class Locked
{
    private int $hidden = 1;
    protected int $kin = 2;
    public private(set) int $seen = 3;
    public readonly int $at;
    private readonly int $deep;
    public int $open = 4;
    public function __construct() { $this->at = 1; $this->deep = 1; }
}
class Unsetter
{
    public static function run(): string
    {
        $any = [new Locked()];
        $seen = [];
        foreach (['hidden', 'kin', 'seen', 'at', 'deep', 'nothing'] as $name) {
            try {
                unset($any[0]->$name);
                $seen[] = $name . ' unset';
            } catch (Error $thrown) {
                $seen[] = $thrown->getLine() . ' ' . $thrown->getMessage();
            }
        }
        try {
            unset($any[0]->hidden);
        } catch (Error $thrown) {
            $seen[] = $thrown->getLine() . ' ' . $thrown->getMessage();
        }

        return implode(';', $seen);
    }
}
";
    let main = Function {
        name: b"App\\Commands::main".to_vec(),
        parameters: 0,
        locals: Vec::new(),
        returns: Some(Type::Int),
        asynchronous: false,
        yields: None,
        body: vec![
            Statement::WriteLine(vec![Part::Value(Expression::Call(FunctionId(1), Vec::new()))]),
            Statement::Return(Some(Expression::Int(0))),
        ],
    };
    let (classes, mut functions) = mago_native::php::lower(&[("Unsetter.php", source)], b"Unsetter", b"run", 1)?;
    functions.insert(0, main);
    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(
        compiled(&program).unwrap_or_else(|refused| refused.to_string()),
        "21 Cannot access private property Locked::$hidden;21 Cannot access protected property Locked::$kin;21 Cannot unset private(set) property Locked::$seen from scope Unsetter;21 Cannot unset readonly property Locked::$at;21 Cannot access private property Locked::$deep;nothing unset;28 Cannot access private property Locked::$hidden\n"
    );

    Ok(())
}

/// The bytes PHP 8.5 prints for the same code.
#[cfg(feature = "llvm")]
#[test]
fn a_call_tells_its_function_the_arguments_as_php_does() -> Result<(), Box<dyn std::error::Error>> {
    let source: &[u8] = b"<?php

function seen(array $args, int $count, $a, $b, $c): string
{
    return $count . '[' . implode(',', $args) . ']' . $a . $b . $c . ';';
}

function free($a, $b = 2, $c = 3)
{
    return seen(func_get_args(), func_num_args(), $a, $b, $c);
}

function loose($a, ...$rest)
{
    return func_num_args() . '[' . implode(',', func_get_args()) . ']' . $a . count($rest) . ';';
}

class Told
{
    public function take($a, $b = 2, $c = 3)
    {
        return seen(func_get_args(), func_num_args(), $a, $b, $c);
    }

    public static function fixed($a, $b = 2, $c = 3)
    {
        return seen(func_get_args(), func_num_args(), $a, $b, $c);
    }

    public function many($a, ...$rest)
    {
        return func_num_args() . '[' . implode(',', func_get_args()) . ']' . $a . count($rest) . ';';
    }

    public static function lots($a, ...$rest)
    {
        return func_num_args() . '[' . implode(',', func_get_args()) . ']' . $a . count($rest) . ';';
    }

    public static function run(): string
    {
        $made = new Told();
        $seen = '';
        foreach ([[$made, 'take'], 'Told::fixed', 'free'] as $callee) {
            $seen .= \"\\n\" . call_user_func_array($callee, [1, 4, 5, 6]) . call_user_func_array($callee, [1]);
            $seen .= call_user_func_array($callee, ['c' => 9, 'a' => 1]) . call_user_func($callee, 1, 4, 5, 6);
            $seen .= call_user_func($callee, 1) . call_user_func($callee, c: 9, a: 1);
        }
        foreach ([[$made, 'many'], 'Told::lots', 'loose'] as $callee) {
            $seen .= \"\\n\" . call_user_func_array($callee, [1, 4, 5]) . call_user_func_array($callee, [1]);
            $seen .= call_user_func($callee, 1, 4, 5) . call_user_func($callee, 1);
        }
        $long = [1, 4, 5, 6];
        $short = [1];
        $named = ['c' => 9, 'a' => 1];
        $seen .= \"\\n\" . $made->take(...$long) . $made->take(...$short) . $made->take(...$named) . $made->take(0, ...$short);
        $seen .= \"\\n\" . self::fixed(...$long) . self::fixed(...$short) . self::fixed(...$named) . self::fixed(0, ...$short);
        $seen .= \"\\n\" . free(...$long) . free(...$short) . free(...$named) . free(0, ...$short);
        $seen .= \"\\n\" . $made->many(...$long) . $made->many(...$short) . self::lots(...$long) . loose(...$long) . loose(0, ...$short);

        $seen .= \"\\n\" . $made->many('a', 'b', 'c') . self::lots('a', 'b') . loose('a', 'b');

        return $seen;
    }
}
";
    let main = Function {
        name: b"App\\Commands::main".to_vec(),
        parameters: 0,
        locals: Vec::new(),
        returns: Some(Type::Int),
        asynchronous: false,
        yields: None,
        body: vec![
            Statement::WriteLine(vec![Part::Value(Expression::Call(FunctionId(1), Vec::new()))]),
            Statement::Return(Some(Expression::Int(0))),
        ],
    };
    let (classes, mut functions) = mago_native::php::lower(&[("Told.php", source)], b"Told", b"run", 1)?;
    functions.insert(0, main);
    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(
        compiled(&program).unwrap_or_else(|refused| refused.to_string()),
        "\n4[1,4,5,6]145;1[1]123;3[1,2,9]129;4[1,4,5,6]145;1[1]123;3[1,2,9]129;\n4[1,4,5,6]145;1[1]123;3[1,2,9]129;4[1,4,5,6]145;1[1]123;3[1,2,9]129;\n4[1,4,5,6]145;1[1]123;3[1,2,9]129;4[1,4,5,6]145;1[1]123;3[1,2,9]129;\n3[1,4,5]12;1[1]10;3[1,4,5]12;1[1]10;\n3[1,4,5]12;1[1]10;3[1,4,5]12;1[1]10;\n3[1,4,5]12;1[1]10;3[1,4,5]12;1[1]10;\n4[1,4,5,6]145;1[1]123;3[1,2,9]129;2[0,1]013;\n4[1,4,5,6]145;1[1]123;3[1,2,9]129;2[0,1]013;\n4[1,4,5,6]145;1[1]123;3[1,2,9]129;2[0,1]013;\n4[1,4,5,6]13;1[1]10;4[1,4,5,6]13;4[1,4,5,6]13;2[0,1]01;\n3[a,b,c]a2;2[a,b]a1;2[a,b]a1;\n"
    );

    Ok(())
}

/// The bytes PHP 8.5 prints for the same code, less its frame of the call of `run`, which no line of a file makes here.
#[cfg(feature = "llvm")]
#[test]
fn a_compiled_trace_lists_closures_and_goes_on_past_a_fiber() -> Result<(), Box<dyn std::error::Error>> {
    let source: &[u8] = b"<?php
function shown(): void { echo (new \\Exception(\"x\"))->getTraceAsString(), \"\\n\"; }
final class Walkf
{
    private int $k = 1;
    public function go(): void
    {
        $f = function (int $a) { $g = fn () => shown(); $g(); };
        $f(5);
        $s = static function () { shown(); };
        $s();
    }
    public static function fibers(): void
    {
        $outer = new \\Fiber(function (string $first) {
            $inner = new \\Fiber(function () {
                $got = \\Fiber::suspend();
                shown();
                \\Fiber::suspend();
            });
            $inner->start();
            shown();
            $inner->resume(7);
            \\Fiber::suspend();
            shown();
        });
        $outer->start('one');
        shown();
        $outer->resume();
        $calls = new \\Fiber(function (int $one, int $two) {
            foreach (debug_backtrace() as $frame) {
                echo $frame['function'], ':', $frame['line'] ?? '-', ':', count($frame['args'] ?? []), ';';
            }
            echo \"\\n\";
        });
        $calls->start(1, 2);
    }
    public static function run(): string
    {
        (new Walkf())->go();
        self::fibers();
        return '';
    }
}
";
    let main = Function {
        name: b"App\\Commands::main".to_vec(),
        parameters: 0,
        locals: Vec::new(),
        returns: Some(Type::Int),
        asynchronous: false,
        yields: None,
        body: vec![
            Statement::WriteLine(vec![Part::Value(Expression::Call(FunctionId(1), Vec::new()))]),
            Statement::Return(Some(Expression::Int(0))),
        ],
    };
    let (classes, mut functions) = mago_native::php::lower(&[("Walkf.php", source)], b"Walkf", b"run", 1)?;
    functions.insert(0, main);
    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(
        compiled(&program).unwrap_or_else(|refused| refused.to_string()),
        "#0 Walkf.php(8): shown()\n#1 Walkf.php(8): Walkf->{closure:{closure:Walkf::go():8}:8}()\n#2 Walkf.php(9): Walkf->{closure:Walkf::go():8}(5)\n#3 Walkf.php(40): Walkf->go()\n#4 {main}\n#0 Walkf.php(10): shown()\n#1 Walkf.php(11): Walkf::{closure:Walkf::go():10}()\n#2 Walkf.php(40): Walkf->go()\n#3 {main}\n#0 Walkf.php(22): shown()\n#1 [internal function]: Walkf::{closure:Walkf::fibers():15}('one')\n#2 Walkf.php(27): Fiber->start('one')\n#3 Walkf.php(41): Walkf::fibers()\n#4 {main}\n#0 Walkf.php(18): shown()\n#1 [internal function]: Walkf::{closure:{closure:Walkf::fibers():15}:16}()\n#2 Walkf.php(23): Fiber->resume(7)\n#3 [internal function]: Walkf::{closure:Walkf::fibers():15}('one')\n#4 Walkf.php(27): Fiber->start('one')\n#5 Walkf.php(41): Walkf::fibers()\n#6 {main}\n#0 Walkf.php(28): shown()\n#1 Walkf.php(41): Walkf::fibers()\n#2 {main}\n#0 Walkf.php(25): shown()\n#1 [internal function]: Walkf::{closure:Walkf::fibers():15}('one')\n#2 Walkf.php(29): Fiber->resume()\n#3 Walkf.php(41): Walkf::fibers()\n#4 {main}\n{closure:Walkf::fibers():30}:-:2;start:36:2;fibers:41:0;\n\n"
    );

    Ok(())
}

/// The bytes PHP 8.5 prints for the same code, less its frame of the call of `run`, which no line of a file makes here.
#[cfg(feature = "llvm")]
#[test]
fn a_trace_of_a_text_s_calls_is_php_s() -> Result<(), Box<dyn std::error::Error>> {
    let source: &[u8] = b"<?php
final class Walkb
{
    public static function run(): string
    {
        eval('function innerb($a, $b = 2) { echo (new Exception(\"x\"))->getTraceAsString(), \"\\n\"; debug_print_backtrace(); }
function outerb() {
    $f = new Fiber(function () { Fiber::suspend(); innerb(1); });
    $f->start();
    $f->resume();
}
outerb();');
        return '';
    }
}
";
    let main = Function {
        name: b"App\\Commands::main".to_vec(),
        parameters: 0,
        locals: Vec::new(),
        returns: Some(Type::Int),
        asynchronous: false,
        yields: None,
        body: vec![
            Statement::WriteLine(vec![Part::Value(Expression::Call(FunctionId(1), Vec::new()))]),
            Statement::Return(Some(Expression::Int(0))),
        ],
    };
    let (classes, mut functions) = mago_native::php::lower(&[("Walkb.php", source)], b"Walkb", b"run", 1)?;
    functions.insert(0, main);
    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(
        compiled(&program).unwrap_or_else(|refused| refused.to_string()),
        "#0 Walkb.php(6) : eval()'d code(3): innerb(1)\n#1 [internal function]: {closure:outerb():3}()\n#2 Walkb.php(6) : eval()'d code(5): Fiber->resume()\n#3 Walkb.php(6) : eval()'d code(7): outerb()\n#4 Walkb.php(6): eval()\n#5 {main}\n#0 Walkb.php(6) : eval()'d code(3): innerb(1)\n#1 [internal function]: {closure:outerb():3}()\n#2 Walkb.php(6) : eval()'d code(5): Fiber->resume()\n#3 Walkb.php(6) : eval()'d code(7): outerb()\n#4 Walkb.php(6): eval()\n\n"
    );

    Ok(())
}

/// The bytes PHP 8.5 prints for the same code, less its frame of the call of `run`, which no line of a file makes here.
#[cfg(feature = "llvm")]
#[test]
fn a_trace_lists_compiled_and_interpreted_calls_together() -> Result<(), Box<dyn std::error::Error>> {
    let source: &[u8] = b"<?php
final class Walkc
{
    public static function inner(): void { eval('(new Kc)->m(1, [2]);'); }
    public static function outer(): void
    {
        $f = new Fiber(function () { Fiber::suspend(); self::inner(); });
        $f->start();
        $f->resume();
    }
    public static function thrown(int $n, string $s): void { echo (new Exception(\"x\"))->getTraceAsString(), \"\\n\"; debug_print_backtrace(); }
    public static function run(): string
    {
        eval('class Kc { function m(int $a, array $b) { $f = function ($s) { Walkc::thrown(5, $s); }; $f(\"y\"); $this->n(); } function n() { try { throw new LogicException(\"in\"); } catch (LogicException $e) { echo $e->getTraceAsString(), \"\\n\"; } foreach (debug_backtrace() as $held) { echo $held[\"function\"], \":\", $held[\"line\"] ?? \"-\", \":\", $held[\"class\"] ?? \"\", \";\"; } echo \"\\n\"; } }');
        self::outer();
        return '';
    }
}
";
    let main = Function {
        name: b"App\\Commands::main".to_vec(),
        parameters: 0,
        locals: Vec::new(),
        returns: Some(Type::Int),
        asynchronous: false,
        yields: None,
        body: vec![
            Statement::WriteLine(vec![Part::Value(Expression::Call(FunctionId(1), Vec::new()))]),
            Statement::Return(Some(Expression::Int(0))),
        ],
    };
    let (classes, mut functions) = mago_native::php::lower(&[("Walkc.php", source)], b"Walkc", b"run", 1)?;
    functions.insert(0, main);
    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(
        compiled(&program).unwrap_or_else(|refused| refused.to_string()),
        "#0 Walkc.php(14) : eval()'d code(1): Walkc::thrown(5, 'y')\n#1 Walkc.php(14) : eval()'d code(1): Kc->{closure:Kc::m():1}('y')\n#2 Walkc.php(4) : eval()'d code(1): Kc->m(1, Array)\n#3 Walkc.php(4): eval()\n#4 Walkc.php(7): Walkc::inner()\n#5 [internal function]: Walkc::{closure:Walkc::outer():7}()\n#6 Walkc.php(9): Fiber->resume()\n#7 Walkc.php(15): Walkc::outer()\n#8 {main}\n#0 Walkc.php(14) : eval()'d code(1): Walkc::thrown(5, 'y')\n#1 Walkc.php(14) : eval()'d code(1): Kc->{closure:Kc::m():1}('y')\n#2 Walkc.php(4) : eval()'d code(1): Kc->m(1, Array)\n#3 Walkc.php(4): eval()\n#4 Walkc.php(7): Walkc::inner()\n#5 [internal function]: Walkc::{closure:Walkc::outer():7}()\n#6 Walkc.php(9): Fiber->resume()\n#7 Walkc.php(15): Walkc::outer()\n#0 Walkc.php(14) : eval()'d code(1): Kc->n()\n#1 Walkc.php(4) : eval()'d code(1): Kc->m(1, Array)\n#2 Walkc.php(4): eval()\n#3 Walkc.php(7): Walkc::inner()\n#4 [internal function]: Walkc::{closure:Walkc::outer():7}()\n#5 Walkc.php(9): Fiber->resume()\n#6 Walkc.php(15): Walkc::outer()\n#7 {main}\nn:1:Kc;m:1:Kc;eval:4:;inner:7:Walkc;{closure:Walkc::outer():7}:-:Walkc;resume:9:Fiber;outer:15:Walkc;\n\n"
    );

    Ok(())
}

/// The bytes PHP 8.5 prints for the same code, less its frame of the call of `run`, which no line of a file makes here.
#[cfg(feature = "llvm")]
#[test]
fn an_uncaught_error_lists_the_calls_of_compiled_and_interpreted_code() -> Result<(), Box<dyn std::error::Error>> {
    let source: &[u8] = b"<?php
final class Walku
{
    public static function post(string $why): void { if ($why === '') { echo (new Exception())->getTraceAsString(); } eval('function boomu($why) { throw new RuntimeException($why); } boomu($why);'); }
    public static function run(): string
    {
        self::post(\"boom\");
        return '';
    }
}
";
    let main = Function {
        name: b"App\\Commands::main".to_vec(),
        parameters: 0,
        locals: Vec::new(),
        returns: Some(Type::Int),
        asynchronous: false,
        yields: None,
        body: vec![
            Statement::WriteLine(vec![Part::Value(Expression::Call(FunctionId(1), Vec::new()))]),
            Statement::Return(Some(Expression::Int(0))),
        ],
    };
    let (classes, mut functions) = mago_native::php::lower(&[("Walku.php", source)], b"Walku", b"run", 1)?;
    functions.insert(0, main);
    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(
        compiled(&program).unwrap_or_else(|refused| refused.to_string()),
        "exit status: 255: \nFatal error: Uncaught RuntimeException: boom in Walku.php(4) : eval()'d code:1\nStack trace:\n#0 Walku.php(4) : eval()'d code(1): boomu('boom')\n#1 Walku.php(4): eval()\n#2 Walku.php(7): Walku::post('boom')\n#3 {main}\n  thrown in Walku.php(4) : eval()'d code on line 1\n"
    );

    Ok(())
}

/// PHP 8.5 prints this line, beside its deprecation notices.
#[cfg(feature = "llvm")]
#[test]
fn a_function_that_asks_who_calls_it_answers_compiled_code_as_php_does() -> Result<(), Box<dyn std::error::Error>> {
    let source = br#"<?php

class Base
{
    private int $hidden = 1;
    protected int $shared = 2;
    public int $open = 3;

    private function own(): void {}

    protected function family(): void {}

    private static function made(): void {}

    public function asks(object $other): array
    {
        return [
            is_callable([$this, "own"]),
            is_callable([$other, "family"]),
            is_callable("self::made"),
            is_callable("static::extra"),
            get_object_vars($other),
            get_parent_class($other),
        ];
    }
}

class Child extends Base
{
    protected static function extra(): void {}
}

class Outside
{
    public static function ask(): array
    {
        $child = new Child();

        return [
            $child->asks($child),
            is_callable([$child, "own"]),
            is_callable([$child, "family"]),
            get_object_vars($child),
        ];
    }

    public static function counted(): array
    {
        return self::ask();
    }

    public static function start(int $none): int
    {
        echo json_encode(Outside::counted()), "\n";

        return $none;
    }
}
"#;
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Base.php", source)], b"Outside", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    let expected =
        concat!(r#"[[true,true,true,true,{"hidden":1,"shared":2,"open":3},"Base"],false,false,{"open":3}]"#, "\n0\n",);
    assert_eq!(compiled(&program)?, expected);

    Ok(())
}

/// PHP 8.5 prints this line.
#[cfg(feature = "llvm")]
#[test]
fn an_object_as_text_gives_what_its_to_string_gives() -> Result<(), Box<dyn std::error::Error>> {
    let source = br#"<?php

interface Named extends Stringable {}

class Name implements Named
{
    public function __construct(private string $held) {}

    public function __toString(): string
    {
        return "name " . $this->held;
    }
}

class Plain {}

class Held
{
    private static function cast(Named $named): string
    {
        return (string) $named;
    }

    private static function joined(Name $name): string
    {
        return "a " . $name . " {$name}";
    }

    private static function refused(Plain $plain): string
    {
        try {
            return (string) $plain;
        } catch (Error $error) {
            return $error->getMessage();
        }
    }

    public static function start(int $none): int
    {
        $name = new Name("x");
        echo json_encode([self::cast($name), self::joined($name), self::refused(new Plain())]), "\n";

        return $none;
    }
}
"#;
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Name.php", source)], b"Held", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    let expected =
        concat!(r#"["name x","a name x name x","Object of class Plain could not be converted to string"]"#, "\n0\n",);
    assert_eq!(compiled(&program)?, expected);

    Ok(())
}

#[test]
fn a_bare_return_leaves_a_closure_and_a_function_with_null() -> Result<(), Box<dyn std::error::Error>> {
    let source: &[u8] = br#"<?php
function until(int $limit) {
    if ($limit < 1) {
        return;
    }

    return $limit;
}

class Held
{
    public static function start(int $none): int
    {
        $seen = [];
        $keep = function (int $value) use (&$seen): void {
            if ($value < 1) {
                return;
            }
            $seen[] = $value;
        };
        echo json_encode([$keep(0), $keep(2), until(0), until(3), $seen]), "\n";

        return $none;
    }
}
"#;
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Held.php", source)], b"Held", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "[null,null,null,3,[2]]\n0\n");

    Ok(())
}

#[cfg(feature = "llvm")]
#[test]
fn a_parent_constructor_that_calls_a_method_runs_before_the_child_s_properties_are_set()
-> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Base
{
    protected string $name = 'Ada';

    public function __construct()
    {
        $this->setUp();
    }

    protected function setUp(): void {}
}

class Quiet extends Base
{
    public int $count;

    public function __construct()
    {
        parent::__construct();
        $this->count = 2;
    }
}

class Early extends Base
{
    public int $count;

    public function __construct()
    {
        parent::__construct();
        $this->count = 3;
    }

    protected function setUp(): void
    {
        echo $this->count;
    }
}

class Held
{
    public static function start(int $none): int
    {
        $quiet = new Quiet();
        echo $quiet->count, PHP_EOL;
        try {
            new Early();
        } catch (Error $error) {
            echo $error->getMessage(), PHP_EOL;
        }

        return $none;
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Held.php", source)], b"Held", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    let expected = "2\nTyped property Early::$count must not be accessed before initialization\n0\n";
    assert_eq!(compiled(&program)?, expected);

    Ok(())
}

/// The processor time this thread has used.
#[cfg(unix)]
fn processor_time() -> std::time::Duration {
    let mut time = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: `clock_gettime` writes one `timespec` at the pointer.
    let read = unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &raw mut time) };
    assert_eq!(read, 0, "no processor clock");

    std::time::Duration::new(time.tv_sec.unsigned_abs(), u32::try_from(time.tv_nsec).unwrap_or_default())
}

/// A package declares thousands of classes, so none of them is found by reading all the others.
#[cfg(unix)]
#[test]
fn a_package_of_a_thousand_classes_builds_within_seconds_of_processor_time() -> Result<(), Box<dyn std::error::Error>> {
    use std::fmt::Write as _;

    let classes = 1000;
    let mut source = String::from("<?php\n");
    for at in 0..classes {
        writeln!(
            source,
            "class C{at} extends Base {{ public static function take(Leaf $x): int {{ return {at}; }} }}"
        )?;
    }
    source.push_str("class Held { public static function start(int $none): int { $leaf = new Leaf(); $sum = $none;\n");
    // A text may call any method by its name, so the program records what each method takes.
    source.push_str("eval('');\n");
    for at in 0..classes {
        writeln!(source, "$sum += C{at}::take($leaf);")?;
    }
    source.push_str("return $sum; } }\nclass Leaf extends Base {}\nclass Base {}\n");

    let started = processor_time();
    mago_native::php::lower(&[("Held.php", source.as_bytes())], b"Held", b"start", 1)?;
    let used = processor_time() - started;

    assert!(used < std::time::Duration::from_secs(5), "lowering used {used:?} of processor time");

    Ok(())
}

/// After `instanceof`, a value of one interface is called as its own class declares, which no class of the program may.
#[cfg(feature = "llvm")]
#[test]
fn a_call_after_instanceof_of_a_method_its_interface_lacks_reaches_the_object_s_class()
-> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

interface Named
{
}

interface Spoken
{
}

class Ada implements Named
{
    public function said(): string
    {
        return 'Ada';
    }
}

class Nameless implements Named
{
}

class Held
{
    private static function tell(Named $named): void
    {
        if ($named instanceof Spoken) {
            echo $named->spoken(), PHP_EOL;
        }
        echo $named->said(), PHP_EOL;
    }

    public static function start(int $none): int
    {
        self::tell(new Ada());
        try {
            self::tell(new Nameless());
        } catch (Error $error) {
            echo str_ends_with($error->getMessage(), '::said()') ? 'undefined' : $error->getMessage(), PHP_EOL;
        }

        return $none;
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Held.php", source)], b"Held", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "Ada\nundefined\n0\n");

    Ok(())
}

/// `$value(...)` makes a closure of whatever a call of the value would call, with the visibility of where it is written.
#[cfg(feature = "llvm")]
#[test]
fn a_closure_of_a_value_calls_what_a_call_of_the_value_would() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Twice
{
    public function __invoke(string $said): string
    {
        return $said . $said;
    }
}

class Held
{
    private function quietly(string $said): string
    {
        return strtolower($said);
    }

    private static function closed(mixed $value): Closure
    {
        return $value(...);
    }

    public function all(): void
    {
        $loudly = fn(string $said): string => $said . '!';
        foreach ([$loudly, [$this, 'quietly'], new Twice(), 'Held::said'] as $value) {
            echo self::closed($value)('Ada'), PHP_EOL;
        }
    }

    public static function said(string $said): string
    {
        return $said . '?';
    }

    public static function start(int $none): int
    {
        (new Held())->all();

        return $none;
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Held.php", source)], b"Held", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "Ada!\nada\nAdaAda\nAda?\n0\n");

    Ok(())
}

/// PHP's `goto` leaves loops, a `switch` and a `try`, which runs its `finally`, goes forward and back, and reaches a
/// label only a `goto` reaches.
#[cfg(feature = "llvm")]
#[test]
fn a_compiled_method_goes_to_a_label_as_php_does() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Held
{
    private static function read(int $digit): string
    {
        $said = '';
        $at = 0;
        again:
        ++$at;
        if ($at < 3) {
            goto again;
        }
        switch ($digit) {
            case 1:
                goto evaluation;
            case 2:
                $said = 'two ';
                break;
            default:
                return 'none';
        }
        $said .= 'switched ';
        evaluation:
        foreach (['a', 'b'] as $letter) {
            try {
                $said .= $letter;
                if ($letter === 'a') {
                    goto done;
                }
            } finally {
                $said .= ' finally ';
            }
        }
        return 'never';
        done:
        return $said . $at;
    }

    public static function start(int $none): int
    {
        foreach ([1, 2, 3] as $digit) {
            echo self::read($digit), PHP_EOL;
        }

        return $none;
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Held.php", source)], b"Held", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "a finally 3\ntwo switched a finally 3\nnone\n0\n");

    Ok(())
}

/// PHP writes into the array a property holds, of an object whose class only the running program knows.
#[cfg(feature = "llvm")]
#[test]
fn a_compiled_write_into_a_property_s_array_of_an_unknown_object_reaches_the_property()
-> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Bag
{
    public array $items = [];
    public $later;
}

class Held
{
    private static function fill($bag): void
    {
        $copy = $bag->items;
        $bag->items[] = 'a';
        $bag->items['n'] = 1;
        $bag->items['n']++;
        $bag->items[0] .= $bag->items[0];
        $bag->later['deep'][] = 'b';
        echo count($copy), ' ', $bag->items[0], ' ', $bag->items['n'], ' ', $bag->later['deep'][0];
        echo PHP_EOL;
    }

    public static function start(int $none): int
    {
        self::fill(new Bag());

        return $none;
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Held.php", source)], b"Held", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "0 aa 2 b\n0\n");

    Ok(())
}

/// PHP's `foreach` writes its key and its value into a variable a reference holds, which every holder then sees.
#[cfg(feature = "llvm")]
#[test]
fn a_compiled_foreach_writes_the_variables_a_reference_holds() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Walk
{
    private static function mark(mixed &$held): void
    {
        $held .= '!';
    }

    private static function fill(array $from): void
    {
        $k = 'none';
        $v = 'none';
        $seen = function () use (&$k, &$v) {
            echo $k, '=', $v, ';';
        };
        foreach ($from as $k => $v) {
            self::mark($k);
            self::mark($v);
            $seen();
        }
        echo PHP_EOL, $k, $v, ' ', $from['a'], PHP_EOL;
    }

    public static function start(int $none): int
    {
        self::fill(['a' => 1, 'b' => 2]);

        return $none;
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Walk.php", source)], b"Walk", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "a!=1!;b!=2!;\nb!2! 1\n0\n");

    Ok(())
}

/// PHP makes a reference of an entry of an array that is itself held by reference, where the call keeps it.
#[cfg(feature = "llvm")]
#[test]
fn a_compiled_call_keeps_the_reference_to_an_entry_of_an_array_held_by_reference()
-> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Walk
{
    private static function keep(mixed &$held): Closure
    {
        return function () use (&$held) {
            $held .= '!';
        };
    }

    private static function walk(array &$value): void
    {
        $copy = $value;
        $later = self::keep($value['a']);
        $later();
        echo $value['a'], $copy['a'], PHP_EOL;
    }

    public static function start(int $none): int
    {
        $data = ['a' => 'x'];
        self::walk($data);
        echo $data['a'], PHP_EOL;

        return $none;
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Walk.php", source)], b"Walk", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "x!x\nx!\n0\n");

    Ok(())
}

/// PHP counts an object of an abstract `Countable` class by the `count` of the class that extends it.
#[cfg(feature = "llvm")]
#[test]
fn a_compiled_count_of_an_abstract_countable_class_asks_the_object_s_class() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

abstract class Node implements Countable
{
}

class Leaf extends Node
{
    public function count(): int
    {
        return 3;
    }
}

class Tree
{
    private static function size(Node $node): int
    {
        return count($node) - 1;
    }

    public static function start(int $none): int
    {
        echo self::size(new Leaf()), PHP_EOL;

        return $none;
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Tree.php", source)], b"Tree", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "2\n0\n");

    Ok(())
}

/// PHP's `foreach ($this->list as &$one)` writes into the property's array, also an array inside it.
#[cfg(feature = "llvm")]
#[test]
fn a_compiled_loop_by_reference_writes_into_a_property_s_array() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Kept
{
    private array $list = [1, 2];
    private array $deep = ['a' => [3, 4], 'b' => [5]];

    private function raise(): void
    {
        $copy = $this->list;
        foreach ($this->list as &$one) {
            $one += 10;
        }
        unset($one);
        $name = 'a';
        foreach ($this->deep[$name] as $at => &$one) {
            $one += $at + 20;
            $name = 'b';
        }
        echo $this->list[0], ',', $this->list[1], ' ', $copy[0], ' ';
        echo $this->deep['a'][0], ',', $this->deep['a'][1], ' ', $this->deep['b'][0], PHP_EOL;
    }

    public static function start(int $none): int
    {
        (new Kept())->raise();

        return $none;
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Kept.php", source)], b"Kept", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "11,12 1 23,25 5\n0\n");

    Ok(())
}

/// PHP makes an object of a `new class` that a method writes, which a check or a call written before it then meets.
#[cfg(feature = "llvm")]
#[test]
fn a_compiled_method_makes_an_object_of_an_anonymous_class() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Base
{
    public function name(): string
    {
        return 'base';
    }
}

class Made
{
    public static function unused(): object
    {
        return new class extends Base
        {
            use Gone;
        };
    }

    private static function asked(Base $of): string
    {
        return ($of instanceof Base ? 'a ' : 'no ') . $of->name() . ', ';
    }

    private static function counted(int $from): object
    {
        return new class($from) implements Countable
        {
            public function __construct(private int $from)
            {
            }

            public function count(): int
            {
                return $this->from + 1;
            }
        };
    }

    private static function sub(): Base
    {
        return new class extends Base
        {
            public function name(): string
            {
                return 'sub of ' . parent::name();
            }
        };
    }

    public static function start(int $none): int
    {
        echo self::asked(new Base());
        echo self::asked(self::sub());
        echo count(self::counted(4)), count(self::counted(1)), PHP_EOL;

        return $none;
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Made.php", source)], b"Made", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "a base, a sub of base, 52\n0\n");

    Ok(())
}

/// PHP makes the array where a write meets a variable that nothing was written to on the way there.
#[cfg(feature = "llvm")]
#[test]
fn a_compiled_write_into_a_variable_that_holds_nothing_makes_the_array() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Sent
{
    private static function options(): array
    {
        $options['now'] = 1;
        $options['errors'] = 0;

        return $options;
    }

    private static function kept(bool $first): void
    {
        if ($first) {
            $kept['a'] = 1;
        }
        $kept['b'] = 2;
        echo implode(',', array_keys($kept)), ' ';
    }

    public static function start(int $none): int
    {
        echo implode(',', array_keys(self::options())), ' ';
        self::kept(true);
        self::kept(false);
        foreach ([1, 2, 3] as $one) {
            $seen[$one % 2][] = $one;
        }
        echo count($seen[1]), count($seen[0]);
        $next[] = 7;
        echo $next[0], PHP_EOL;

        return $none;
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Sent.php", source)], b"Sent", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "now,errors a,b b 217\n0\n");

    Ok(())
}

/// PHP loops by reference over an array that the loop's variable itself holds by reference.
#[cfg(feature = "llvm")]
#[test]
fn a_compiled_loop_by_reference_writes_into_an_array_held_by_reference() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Sorted
{
    private static function raise(array &$list): void
    {
        foreach ($list as &$one) {
            $one += 10;
        }
    }

    public static function start(int $none): int
    {
        $list = [1, 2];
        self::raise($list);
        echo $list[0], ',', $list[1], ' ';
        $groups = ['a' => [3, 4], 'b' => [5]];
        foreach ($groups as &$group) {
            foreach ($group as $at => &$one) {
                $one += $at + 20;
            }
        }
        unset($group, $one);
        echo $groups['a'][0], ',', $groups['a'][1], ' ', $groups['b'][0], PHP_EOL;

        return $none;
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Sorted.php", source)], b"Sorted", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "11,12 23,25 25\n0\n");

    Ok(())
}

/// PHP walks down a tree by taking a reference to an entry of the array the walker already holds by reference.
#[cfg(feature = "llvm")]
#[test]
fn a_compiled_reference_into_an_array_held_by_reference_walks_down_a_tree() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Walked
{
    private static function put(array &$tree, string $path, string $value): void
    {
        $node = &$tree;
        foreach (explode('.', $path) as $key) {
            $node = &$node[$key];
        }
        $node = $value;
    }

    public static function start(int $none): int
    {
        $tree = [];
        self::put($tree, 'a.b', 'x');
        self::put($tree, 'a.c', 'y');
        self::put($tree, 'd', 'z');
        echo json_encode($tree), PHP_EOL;

        return $none;
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Walked.php", source)], b"Walked", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "{\"a\":{\"b\":\"x\",\"c\":\"y\"},\"d\":\"z\"}\n0\n");

    Ok(())
}

/// PHP calls a static method on a class that a value names, with a method that a variable names.
#[cfg(feature = "llvm")]
#[test]
fn a_compiled_static_call_on_a_class_a_value_names_runs_that_class_s_method() -> Result<(), Box<dyn std::error::Error>>
{
    let source = b"<?php

class Made
{
    public static function double(int $of): int
    {
        return $of * 2;
    }

    public static function greet(string $to): string
    {
        return 'hello ' . $to;
    }
}

class Factory
{
    private string $className = Made::class;

    public function call(string $name, array $arguments): mixed
    {
        return $this->className::$name(...$arguments);
    }

    public function direct(string $of): string
    {
        $class = $this->className;

        return $class::greet($of);
    }

    public static function start(int $none): int
    {
        $factory = new Factory();
        echo $factory->call('double', [21]), ' ', $factory->call('greet', ['you']), ' ', $factory->direct('me'), PHP_EOL;

        return $none;
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Factory.php", source)], b"Factory", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "42 hello you hello me\n0\n");

    Ok(())
}

/// PHP lets a constructor call a method that sets a property before it reads it, while another property is unset.
#[cfg(feature = "llvm")]
#[test]
fn a_compiled_constructor_calls_a_method_that_sets_the_properties_it_reads() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Base
{
    protected string $date;

    public function __construct(?string $date = null)
    {
        $this->date = $date === null ? 'today' : $date;
    }
}

class Line extends Base
{
    protected string $format;
    protected bool $include;
    protected bool $breaks = false;

    public function __construct(?string $format = null, ?string $date = null, bool $include = false)
    {
        $this->format = $format === null ? 'simple' : $format;
        $this->includeTraces($include);
        parent::__construct($date);
    }

    public function includeTraces(bool $include = true): self
    {
        $this->include = $include;
        if ($this->include) {
            $this->breaks = true;
        }

        return $this;
    }

    public function show(): string
    {
        return $this->format . ' ' . $this->date . ' ' . ($this->include ? 'with' : 'without') . ' ' . ($this->breaks ? 'breaks' : 'one line');
    }

    public static function start(int $none): int
    {
        echo (new Line())->show(), ', ', (new Line('long', 'now', true))->show(), PHP_EOL;

        return $none;
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Line.php", source)], b"Line", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "simple today without one line, long now with breaks\n0\n");

    Ok(())
}

/// PHP lets a class that extends a built-in exception implement an interface that extends `Throwable`.
#[cfg(feature = "llvm")]
#[test]
fn a_compiled_exception_of_a_namespace_extends_a_built_in_one_and_implements_an_interface()
-> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

namespace Shop\\Event;

interface Exception extends \\Throwable
{
}

final class InvalidArgumentException extends \\InvalidArgumentException implements Exception
{
}

class Start
{
    public static function start(int $none): int
    {
        try {
            throw new InvalidArgumentException('bad');
        } catch (\\Throwable $caught) {
            echo $caught->getMessage(), ' ', $caught instanceof Exception ? 'ours' : 'plain', PHP_EOL;
        }

        return $none;
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) =
        mago_native::php::lower(&[("Start.php", source)], b"Shop\\Event\\Start", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "bad ours\n0\n");

    Ok(())
}

/// PHP lets a method take more parameters than the interface's, when each has a default.
#[cfg(feature = "llvm")]
#[test]
fn a_compiled_method_takes_a_default_parameter_past_the_interface_s() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

interface Comparator
{
    public function check(int $left, int $right): string;
}

class Narrow implements Comparator
{
    public function check(int $left, int $right, array &$seen = [], string $unit = 'units'): string
    {
        $seen[] = $left;

        return $left < $right ? 'less by ' . ($right - $left) . ' ' . $unit . ' after ' . count($seen) : 'not less';
    }
}

class Start
{
    public static function through(Comparator $comparator, int $left): string
    {
        return $comparator->check($left, 4);
    }

    public static function start(int $none): int
    {
        $comparator = new Narrow();
        echo self::through($comparator, 1), ', ', self::through($comparator, 5), PHP_EOL;

        return $none;
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Start.php", source)], b"Start", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "less by 3 units after 1, not less\n0\n");

    Ok(())
}

/// PHP lets a constructor call a method that calls another on `$this` after it set the property that one reads.
#[cfg(feature = "llvm")]
#[test]
fn a_compiled_constructor_calls_a_method_that_checks_what_it_set_through_another()
-> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Reply
{
    protected int $code;
    protected string $text;
    protected string $body;

    public function __construct(string $body = '', int $code = 200)
    {
        $this->body = $body;
        $this->setCode($code);
    }

    public function setCode(int $code, ?string $text = null): static
    {
        $this->code = $code;
        if ($this->isInvalid()) {
            throw new InvalidArgumentException('bad code ' . $code);
        }
        if ($text === null) {
            $this->text = $code === 200 ? 'OK' : 'other';

            return $this;
        }
        $this->text = $text;

        return $this;
    }

    public function isInvalid(): bool
    {
        return $this->code < 100 || $this->code >= 600;
    }

    public function show(): string
    {
        return $this->code . ' ' . $this->text . ' ' . $this->body;
    }

    public static function start(int $none): int
    {
        echo (new Reply('hi'))->show(), ', ', (new Reply('there', 404))->show(), PHP_EOL;
        try {
            new Reply('', 7);
        } catch (InvalidArgumentException $error) {
            echo $error->getMessage(), PHP_EOL;
        }

        return $none;
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Reply.php", source)], b"Reply", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "200 OK hi, 404 other there\nbad code 7\n0\n");

    Ok(())
}

/// PHP lets a constructor call a method that a class below declares again, when each sets the property it touches.
#[cfg(feature = "llvm")]
#[test]
fn a_compiled_constructor_calls_a_method_that_a_class_below_declares_again() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Page
{
    protected string $title;
    protected int $views;

    public function __construct(string $title)
    {
        $this->views = 1;
        $this->label($title);
    }

    public function label(string $title): static
    {
        $this->title = $title;

        return $this;
    }

    public function show(): string
    {
        return $this->title . ' ' . $this->views;
    }

    public static function start(int $none): int
    {
        echo (new Page('plain'))->show(), ', ', (new Loud('quiet'))->show(), PHP_EOL;

        return $none;
    }
}

class Loud extends Page
{
    public function label(string $title): static
    {
        $this->title = strtoupper($title);

        return $this;
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Page.php", source)], b"Page", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "plain 1, QUIET 1\n0\n");

    Ok(())
}

/// PHP lets a method remove a property that has no type, which reads as null with a warning until it is written again.
#[cfg(feature = "llvm")]
#[test]
fn a_compiled_method_removes_a_property_that_has_no_type() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Handle
{
    private $stream;
    private $note = 'kept';

    public function __construct($stream)
    {
        $this->stream = $stream;
    }

    public function detach()
    {
        if (!isset($this->stream)) {
            return null;
        }

        $result = $this->stream;
        unset($this->stream);

        return $result;
    }

    public function has(): bool
    {
        return isset($this->stream);
    }

    public function read()
    {
        return $this->stream;
    }

    public function give($stream): void
    {
        $this->stream = $stream;
    }

    public static function start(int $none): int
    {
        $handle = new Handle('one');
        echo $handle->detach(), '|', var_export($handle->detach(), true), '|', var_export($handle->has(), true), PHP_EOL;
        echo var_export($handle->read(), true), PHP_EOL;
        $handle->give('two');
        echo $handle->read(), PHP_EOL;

        return $none;
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Handle.php", source)], b"Handle", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    let shown = compiled(&program)?;
    assert!(
        shown.starts_with("one|NULL|false\n\nWarning: Undefined property: Handle::$stream in Handle.php on line 32\n"),
        "{shown}"
    );
    assert!(shown.ends_with("NULL\ntwo\n0\n"), "{shown}");

    Ok(())
}

/// PHP lets code remove several properties at once, and a property of another object of a known class.
#[cfg(feature = "llvm")]
#[test]
fn a_compiled_method_removes_several_properties_and_one_of_another_object() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Easy
{
    public $handle = 'curl';
}

class Pair
{
    private $left = 1;
    private $right = 2;

    public function clear(Easy $easy): void
    {
        unset($this->left, $this->right);
        unset($easy->handle);
    }

    public function has(Easy $easy): string
    {
        return var_export(isset($this->left), true) . var_export(isset($this->right), true) . var_export(isset($easy->handle), true);
    }

    public static function start(int $none): int
    {
        $pair = new Pair();
        $easy = new Easy();
        echo $pair->has($easy), PHP_EOL;
        $pair->clear($easy);
        echo $pair->has($easy), PHP_EOL;

        return $none;
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Pair.php", source)], b"Pair", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "truetruetrue\nfalsefalsefalse\n0\n");

    Ok(())
}

/// PHP lets a constructor call a method that sets the property it needs, and then goes on to call anything.
#[cfg(feature = "llvm")]
#[test]
fn a_compiled_constructor_calls_a_method_that_goes_on_once_the_properties_are_set()
-> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Bag
{
    protected array $items;

    public function put(string $key, string $value): void
    {
        $this->items[$key] = $value;
    }

    public function all(): string
    {
        return implode(',', $this->items);
    }
}

class Files extends Bag
{
    public function __construct(array $items = [])
    {
        $this->fill($items);
    }

    public function fill(array $items): void
    {
        $this->items = [];
        foreach ($items as $key => $value) {
            $this->put($key, $value);
        }
    }

    public function put(string $key, string $value): void
    {
        parent::put($key, strtoupper($value));
    }

    public static function start(int $none): int
    {
        echo (new Files(['a' => 'x', 'b' => 'y']))->all(), PHP_EOL;

        return $none;
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Files.php", source)], b"Files", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "X,Y\n0\n");

    Ok(())
}

/// PHP lets an expression write into an array that a `static` variable holds.
#[cfg(feature = "llvm")]
#[test]
fn a_compiled_expression_writes_into_the_array_of_a_static_variable() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Names
{
    public static function upper(string $key): string
    {
        static $cache = [];

        return $cache[$key] ??= strtoupper($key) . count($cache);
    }

    public static function seen(string $key): bool
    {
        static $seen = [];

        if ($seen[$key] ??= false) {
            return true;
        }
        $seen[$key] = true;

        return false;
    }

    public static function start(int $none): int
    {
        echo self::upper('a'), self::upper('b'), self::upper('a'), PHP_EOL;
        echo var_export(self::seen('x'), true), var_export(self::seen('x'), true), PHP_EOL;

        return $none;
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Names.php", source)], b"Names", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "A0B1A0\nfalsetrue\n0\n");

    Ok(())
}

/// PHP lets a method that runs text keep a `static` variable, which the text reads and writes as the method does.
#[cfg(feature = "llvm")]
#[test]
fn a_compiled_method_that_runs_text_keeps_a_static_variable() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Loader
{
    public static function load(string $code): int
    {
        static $count = 0;
        static $files = [];

        $count++;
        $files[$code] ??= strlen($code);
        eval($code);

        return $count * 100 + count($files);
    }

    public static function start(int $none): int
    {
        echo self::load('$count += 10;'), ' ', self::load('$count += 10;'), ' ', self::load('$count = 0;'), PHP_EOL;

        return $none;
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Loader.php", source)], b"Loader", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "1101 2201 2\n0\n");

    Ok(())
}

/// PHP lets a generator of a compiled class hand its work to an array or another generator with `yield from`.
#[cfg(feature = "llvm")]
#[test]
fn a_compiled_generator_yields_from_an_array_and_from_another_generator() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Steps
{
    public static function inner(): \\Generator
    {
        yield 1;
        yield 2;

        return 'r';
    }

    public static function outer(): \\Generator
    {
        yield 0;
        $returned = yield from self::inner();
        yield from ['a' => 'x', 'b' => 'y'];
        yield $returned;

        return 3;
    }

    public static function start(int $none): int
    {
        $steps = self::outer();
        foreach ($steps as $key => $value) {
            echo $key, '=', $value, ' ';
        }
        echo $steps->getReturn(), PHP_EOL;

        return $none;
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Steps.php", source)], b"Steps", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "0=0 0=1 1=2 a=x b=y 1=r 3\n0\n");

    Ok(())
}

/// PHP gives what `send` passes to the generator that a `yield from` delegates to.
#[cfg(feature = "llvm")]
#[test]
fn a_compiled_generator_passes_a_sent_value_to_the_one_it_delegates_to() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Talk
{
    public static function inner(): \\Generator
    {
        $got = yield 'a';
        echo 'inner got ', $got, \"\\n\";

        return 'done';
    }

    public static function outer(): \\Generator
    {
        $returned = yield from self::inner();
        echo 'outer ', $returned, \"\\n\";
    }

    public static function start(int $none): int
    {
        $talk = self::outer();
        echo $talk->current(), \"\\n\";
        $talk->send('S');

        return $none;
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Talk.php", source)], b"Talk", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "a\ninner got S\nouter done\n0\n");

    Ok(())
}

/// PHP throws what `throw` gives into the generator that a `yield from` delegates to, where it can catch it.
#[cfg(feature = "llvm")]
#[test]
fn a_compiled_generator_throws_into_the_one_it_delegates_to() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Fall
{
    public static function inner(): \\Generator
    {
        try {
            yield 'b';
        } catch (\\Exception $caught) {
            echo 'inner caught ', $caught->getMessage(), \"\\n\";
            yield 'c';
        }

        return 'done';
    }

    public static function outer(): \\Generator
    {
        $returned = yield from self::inner();
        echo 'outer ', $returned, \"\\n\";
    }

    public static function start(int $none): int
    {
        $fall = self::outer();
        echo $fall->current(), \"\\n\";
        echo $fall->throw(new \\Exception('boom')), \"\\n\";
        $fall->next();

        return $none;
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Fall.php", source)], b"Fall", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "b\ninner caught boom\nc\nouter done\n0\n");

    Ok(())
}

/// PHP lets a method of a class take more parameters than the one it overrides, and a call with those arguments runs it.
#[cfg(feature = "llvm")]
#[test]
fn a_call_with_more_arguments_than_the_interface_method_takes_reaches_the_override()
-> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

interface Maker
{
    public function make(string $name): string;
}

class Loud implements Maker
{
    public function make(string $name, ?string $mark = null): string
    {
        return strtoupper($name) . ($mark ?? '');
    }
}

class Shop
{
    public static function start(int $none): int
    {
        $maker = new Loud();
        if ($maker instanceof Maker) {
            echo self::run($maker), \"\\n\";
        }

        return $none;
    }

    private static function run(Maker $maker): string
    {
        return $maker->make('a', '!');
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Shop.php", source)], b"Shop", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "A!\n0\n");

    Ok(())
}

/// PHP works out the arguments of a call in the order it writes them, whatever order their parameters stand in.
#[cfg(feature = "llvm")]
#[test]
fn named_arguments_out_of_order_run_in_the_order_they_are_written() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Line
{
    public function __construct(public readonly string $first, public readonly string $second)
    {
    }

    public static function say(string $word): string
    {
        echo $word, ' ';

        return $word;
    }

    public static function start(int $none): int
    {
        $line = new Line(second: self::say('b'), first: self::say('a'));
        echo $line->first, $line->second, \"\\n\";
        echo self::join(second: self::say('d'), first: self::say('c')), \"\\n\";

        return $none;
    }

    private static function join(string $first, string $second): string
    {
        return $first . $second;
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Line.php", source)], b"Line", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "b a ab\nd c cd\n0\n");

    Ok(())
}

/// PHP takes a call with more arguments than the function has parameters, and ignores the ones left over.
#[cfg(feature = "llvm")]
#[test]
fn a_call_with_a_value_no_parameter_takes_runs_without_it() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Plain
{
    public function __construct()
    {
        echo \"made\\n\";
    }

    public static function make(string $word): static
    {
        return new static($word);
    }

    public static function start(int $none): int
    {
        self::make('x');

        return $none;
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Plain.php", source)], b"Plain", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "made\n0\n");

    Ok(())
}

/// PHP's `??=` gives an uninitialized typed property its value, which a constructor may count on.
#[cfg(feature = "llvm")]
#[test]
fn a_constructor_sets_a_typed_property_with_a_coalescing_assignment() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Held
{
    protected string $value;

    public function __construct(?string $value = null, string $message = 'none')
    {
        $this->value ??= $value ?? $message;
    }

    public function value(): string
    {
        return $this->value;
    }

    public static function start(int $none): int
    {
        echo (new Held('a'))->value(), (new Held(null, 'b'))->value(), \"\\n\";

        return $none;
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Held.php", source)], b"Held", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "ab\n0\n");

    Ok(())
}

/// PHP calls the static method that a variable or an expression names after `self::` or `static::`.
#[cfg(feature = "llvm")]
#[test]
fn a_static_method_calls_a_static_method_of_its_class_by_a_computed_name() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Match_
{
    public static function exact(string $a, string $b): bool
    {
        return $a === $b;
    }

    public static function prefix(string $a, string $b): bool
    {
        return str_starts_with($a, $b);
    }

    public static function check(string $kind, string $a, string $b): bool
    {
        $method = $kind;

        return self::$method($a, $b) || static::{'pre' . 'fix'}($a, $b);
    }

    public static function start(int $none): int
    {
        echo var_export(self::check('exact', 'ab', 'ab'), true), var_export(self::check('exact', 'ab', 'a'), true);
        echo \"\\n\";

        return $none;
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Match.php", source)], b"Match_", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "truetrue\n0\n");

    Ok(())
}

/// PHP leaves a typed property of a parent unset where the constructor of a child class does not run the parent's.
#[cfg(feature = "llvm")]
#[test]
fn a_child_constructor_may_leave_a_property_of_its_parent_unset() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Base
{
    protected int $size;

    public function __construct(int $size)
    {
        $this->size = $size;
    }

    public function size(): int
    {
        return $this->size;
    }
}

class Empty_ extends Base
{
    public function __construct()
    {
    }
}

class Sized extends Base
{
    public function __construct()
    {
        parent::__construct(7);
    }

    public static function start(int $none): int
    {
        $empty = new Empty_();
        $sized = new Sized();
        echo $sized->size(), \"\\n\";
        try {
            echo $empty->size();
        } catch (\\Error $error) {
            echo $error->getMessage(), \"\\n\";
        }

        return $none;
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Sized.php", source)], b"Sized", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "7\nTyped property Base::$size must not be accessed before initialization\n0\n");

    Ok(())
}

/// PHP lets a class read and write a protected property of an object of a sibling class, which both inherit.
#[cfg(feature = "llvm")]
#[test]
fn a_class_reaches_a_protected_property_of_a_sibling_class() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

abstract class Id
{
    protected string $uid = '';

    public function uid(): string
    {
        return $this->uid;
    }
}

class Plain extends Id
{
}

class Maker extends Id
{
    public static function start(int $none): int
    {
        $plain = new Plain();
        $plain->uid = 'abc';
        echo $plain->uid, $plain->uid(), \"\\n\";

        return $none;
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Maker.php", source)], b"Maker", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "abcabc\n0\n");

    Ok(())
}

/// PHP gives a function that takes a string the text of an object that has `__toString`, where the file is not strict.
#[cfg(feature = "llvm")]
#[test]
fn a_string_parameter_takes_an_object_with_a_to_string_method() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Path
{
    public function __toString(): string
    {
        return '*/a';
    }
}

class Check
{
    public static function start(int $none): int
    {
        $path = new Path();
        echo str_starts_with($path, '*/') ? 'yes' : 'no', \"\\n\";
        echo self::length($path), \"\\n\";

        return $none;
    }

    private static function length(string $text): int
    {
        return strlen($text);
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Check.php", source)], b"Check", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "yes\n3\n0\n");

    Ok(())
}

/// A variable that a `catch` holds and the function writes another class to keeps both.
#[cfg(feature = "llvm")]
#[test]
fn a_caught_exception_variable_takes_an_exception_of_another_class() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Outer extends Exception
{
}

class Wrap
{
    public static function start(int $none): int
    {
        try {
            throw new RuntimeException('inner');
        } catch (Exception $e) {
            if (!$e instanceof Outer) {
                $e = new Outer('wrapped ' . $e->getMessage());
            }
            echo get_class($e), ' ', $e->getMessage(), \"\\n\";
        }

        return $none;
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Wrap.php", source)], b"Wrap", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "Outer wrapped inner\n0\n");

    Ok(())
}

/// What PHP 8.5 prints: an object is closed where its last holder lets go, also when a temporary read it first.
#[test]
fn a_variable_read_by_an_operator_is_closed_at_its_unset() -> Result<(), Box<dyn std::error::Error>> {
    let reads = ["(int) $a", "(bool) $a", "(float) $a", "$a == null", "$a === null", "$a instanceof T", "$a != $a"];
    for read in reads {
        let text = format!(
            "
class Log {{ public static $said = ''; }}
class T {{ public function __destruct() {{ Log::$said .= 'closed '; }} }}
function once() {{ $a = new T(); $x = {read}; unset($a); Log::$said .= 'unset '; }}
once();
for ($i = 0; $i < 2; $i++) {{ $a = new T(); $x = {read}; unset($a); Log::$said .= 'unset '; }}
echo Log::$said;
"
        );
        let mut output = Vec::new();

        mago_native::eval::run(text.as_bytes(), &mut output)?;

        assert_eq!(String::from_utf8(output)?, "closed unset closed unset closed unset ", "{read}");
    }

    Ok(())
}

/// What PHP 8.5 prints: `array_pop` gives its element away, so the object closes where the result is dropped.
#[test]
fn a_popped_object_is_closed_where_the_result_is_dropped() -> Result<(), Box<dyn std::error::Error>> {
    let text = b"
class Log { public static $said = ''; }
class T {
    public function __construct(public string $n) {}
    public function __destruct() { Log::$said .= \"closed {$this->n}\\n\"; }
}
$l = [new T('one'), new T('two')];
array_pop($l); Log::$said .= \"popped\\n\";
unset($l[0]);  Log::$said .= \"unset\\n\";
echo Log::$said;
";
    let mut output = Vec::new();

    mago_native::eval::run(text, &mut output)?;

    assert_eq!(String::from_utf8(output)?, "closed two\npopped\nclosed one\nunset\n");

    Ok(())
}

/// PHP ends a whole chain with null where a `?->` in it finds null, and runs none of the rest.
#[cfg(feature = "llvm")]
#[test]
fn a_call_after_a_null_safe_call_is_skipped_with_it() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Limit
{
    public function next(): Limit
    {
        echo \"next\\n\";

        return $this;
    }

    public function done(): string
    {
        return 'done';
    }
}

class Chain
{
    private static function make(bool $present): ?Limit
    {
        return $present ? new Limit() : null;
    }

    public static function start(int $none): int
    {
        $found = self::make(true);
        $missing = self::make(false);
        echo $found?->next()->done(), \"\\n\";
        var_export($missing?->next()->done());
        echo \"\\n\";
        $missing?->next()->next();
        echo \"end\\n\";

        return $none;
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Chain.php", source)], b"Chain", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "next\ndone\nNULL\nend\n0\n");

    Ok(())
}

/// PHP gives the value assigned where an assignment to a property by a computed name, or a list, is read.
#[cfg(feature = "llvm")]
#[test]
fn an_assignment_to_a_computed_property_or_a_list_gives_its_value() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Bag
{
    public string $first = '';
    public string $second = '';
    private int $left = 2;

    public function set(string $name, string $value): string
    {
        return $this->{$name} = $value;
    }

    public function take(): ?array
    {
        if ($this->left === 0) {
            return null;
        }
        --$this->left;

        return [$this->left, 'row' . $this->left];
    }

    public static function start(int $none): int
    {
        $bag = new Bag();
        $copy = $bag->set('first', 'a');
        echo $copy, $bag->first, \"\\n\";
        while (list($index, $row) = $bag->take()) {
            echo $index, $row, \"\\n\";
        }

        return $none;
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Bag.php", source)], b"Bag", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "aa\n1row1\n0row0\n0\n");

    Ok(())
}

/// PHP 8.5 gives the same: a plain function runs text in its own scope, and what the text holds is closed at its `unset`.
#[cfg(feature = "llvm")]
#[test]
fn compiled_php_runs_text_in_a_plain_function() -> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let view = folder.path().join("view.php");
    std::fs::write(&view, b"<?php $b = new Closing(); $c = (int) $b; unset($b); echo 'included ';")?;
    let source = format!(
        "<?php

class Closing {{ public function __destruct() {{ echo 'closed '; }} }}

function evaluated(string $code) {{ $x = 5; $y = eval($code); return $x . $y; }}
function included() {{ include '{}'; return 'done'; }}

class Made
{{
    public static function start(int $none): int
    {{
        $kept = new Closing();
        unset($kept);
        echo evaluated('$x = $x + 1; return 7;'), ' ';
        echo evaluated('$a = new Closing(); $b = $a == $a; unset($a); echo \"evaluated \"; return 1;'), ' ';
        echo included(), ' ';
        echo evaluated('$a = new Closing(); unset($a); echo \"A \"; return 1;'), ' ';
        echo evaluated('$a = new Closing(); $a = null; echo \"B \"; return 1;'), ' ';
        echo evaluated('$a = new Closing(); $b = (int) $a; unset($a); echo \"C \"; return 1;'), ' ';
        echo evaluated('$a = new Closing(); $b = $a === $a; unset($a); echo \"D \"; return 1;'), ' ';

        return $none;
    }}
}}
",
        view.display()
    );
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Made.php", source.as_bytes())], b"Made", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(
        compiled(&program)?,
        "closed 67 closed evaluated 51 closed included done closed A 51 closed B 51 closed C 51 closed D 51 0\n"
    );

    Ok(())
}

/// What PHP 8.5 prints: text that a plain function runs reads and writes a static property of a class the program
/// compiled, also one a class below it names, and a destructor the text runs writes one too.
#[cfg(feature = "llvm")]
#[test]
fn compiled_php_text_reads_and_writes_a_static_property() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Log { public static $said = 'x'; public static int $count = 2; }
class Sub extends Log {}
class Seen { public static $said = ''; }
class Closing { public function __destruct() { Seen::$said .= 'closed '; } }

function evaluated(string $code) { $x = 5; $y = eval($code); return $x . $y; }

class Made
{
    public static function start(int $none): int
    {
        echo evaluated('Log::$said .= \"a\"; Log::$count++; Sub::$count += 5; Sub::$said = Sub::$said . \"b\"; return Log::$said . Log::$count;'), ' ';
        $sub = new Sub();
        $kept = new Closing();
        unset($kept);
        echo Log::$said, Log::$count, ' ', Sub::$said, ' ';
        echo evaluated('$a = new Closing(); unset($a); return Seen::$said;'), ' ';

        return $none;
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Made.php", source)], b"Made", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "5xab8 xab8 xab 5closed closed  0\n");

    Ok(())
}

/// What PHP 8.5 prints: a function, a method and a constructor a text calls by name take the defaults they leave out.
#[cfg(feature = "llvm")]
#[test]
fn compiled_php_fills_the_defaults_of_what_a_text_calls_by_name() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

function helper($a, $b = 5) { return $a . '-' . $b; }

class Box
{
    public function __construct(public $size = 7, public $tag = 'plain') {}

    public function show($prefix, $suffix = '!') { return $prefix . $this->size . $this->tag . $suffix; }

    public static function build($n = 2) { return new Box($n); }

    public function warn() { return $this->missing['key'] ?? @$undefined; }
}

class Made
{
    public static function start(int $none): int
    {
        $box = new Box();
        echo helper(1), ' ', $box->show('a'), ' ', Box::build()->show('b'), ' ';
        echo eval('$f = \"helper\"; $m = \"show\"; $c = \"Box\"; $s = \"build\";
            $made = new $c();
            return $f(1) . \" \" . $made->$m(\"x\") . \" \" . (new $c(3))->$m(\"y\") . \" \" . $c::$s()->$m(\"z\") . \" \" . call_user_func(\"helper\", 2) . \" \" . call_user_func([$made, \"show\"], \"w\");');

        return $none;
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Made.php", source)], b"Made", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "1-5 a7plain! b2plain! 1-5 x7plain! y3plain! z2plain! 2-5 w7plain!0\n");

    Ok(())
}

/// What PHP 8.5 prints: a warning a method of a text raises names the file and the line of the statement that raised it.
#[cfg(feature = "llvm")]
#[test]
fn a_warning_from_a_method_names_its_line() -> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let main_file = folder.path().join("main.php");
    std::fs::write(
        &main_file,
        b"<?php
class Warns
{
    public function plain()
    {
        $list = [1.5];

        return array_flip($list);
    }

    public static function fixed()
    {
        $list = [2.5];

        return array_flip($list);
    }

    public function __construct()
    {
        $list = [3.5];
        array_flip($list);
    }
}
$warns = new Warns();
$warns->plain();
Warns::fixed();
function free()
{
    $list = [4.5];

    return array_flip($list);
}
free();
",
    )?;
    let source = b"<?php

class Made
{
    public static function run(string $view): int
    {
        require $view;

        return 0;
    }
}
";
    let path = main_file.canonicalize()?;
    let call = Expression::Call(FunctionId(1), vec![Expression::Text(path.as_os_str().as_encoded_bytes().to_vec())]);
    let (classes, mut functions) = mago_native::php::lower(&[("Made.php", source)], b"Made", b"run", 1)?;
    functions.insert(0, printing(call));
    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };

    let file = path.display();
    let warning = |line: u32| {
        format!(
            "\nWarning: array_flip(): Can only flip string and integer values, entry skipped in {file} on line {line}\n"
        )
    };
    let expected = [warning(21), warning(8), warning(15), warning(31)];
    assert_eq!(compiled(&program)?, format!("{}0\n", expected.concat()));

    Ok(())
}

/// PHP lets a variable hold a reference to a new entry of an array, and the entry takes what the variable is given.
#[cfg(feature = "llvm")]
#[test]
fn a_variable_takes_a_reference_to_a_new_entry_of_an_array_property() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Queue
{
    private array $items = [];

    public function add(string $kind, string $value): void
    {
        $slot = &$this->items[$kind][];
        $slot = $value;
    }

    public function show(): string
    {
        $parts = [];
        foreach ($this->items as $kind => $values) {
            $parts[] = $kind . ':' . implode(',', $values);
        }

        return implode(' ', $parts);
    }

    public static function start(int $none): int
    {
        $queue = new Queue();
        $queue->add('a', 'x');
        $queue->add('b', 'y');
        $queue->add('a', 'z');
        echo $queue->show(), \"\\n\";

        return $none;
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Queue.php", source)], b"Queue", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "a:x,z b:y\n0\n");

    Ok(())
}

/// PHP lets a property hold the reference a variable holds, so a change either makes shows in the other.
#[cfg(feature = "llvm")]
#[test]
fn a_property_holds_the_reference_of_a_by_reference_parameter() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Bag
{
    private array $attributes = [];

    public function initialize(array &$attributes): void
    {
        $this->attributes = &$attributes;
    }

    public function get(string $key): string
    {
        return $this->attributes[$key] ?? 'none';
    }

    public function size(): int
    {
        return count($this->attributes);
    }

    public function replace(array $values): void
    {
        $this->attributes = $values;
    }

    public function stamp(string $a, string $b): void
    {
        $this->attributes[$a] = $this->attributes[$b] = 'z';
    }

    public function take(string $key): string
    {
        return $this->attributes[$key];
    }

    public function drop(string $key): void
    {
        unset($this->attributes[$key]);
    }

    public static function start(int $none): int
    {
        $data = ['a' => 'x'];
        $bag = new Bag();
        $bag->initialize($data);
        echo $bag->get('a'), $bag->size(), \"\\n\";
        $bag->replace(['a' => 'y', 'b' => 'z']);
        echo $data['a'], count($data), \"\\n\";
        $bag->stamp('p', 'q');
        echo $data['p'], $data['q'], $bag->take('p'), count($data), \"\\n\";
        $bag->drop('p');
        echo count($data), \"\\n\";

        return $none;
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Bag.php", source)], b"Bag", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "x1\ny2\nzzz4\n3\n0\n");

    Ok(())
}

/// A property that holds the reference a variable holds reads and writes through it where it is reached by its name.
#[cfg(feature = "llvm")]
#[test]
fn a_property_bound_to_a_variable_is_read_and_written_by_its_name() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Hook
{
    public $closure = 'none';

    public function bind(&$value): void
    {
        $this->closure = &$value;
    }

    public function read(string $name)
    {
        return $this->$name;
    }

    public function write(string $name, $value): void
    {
        $this->$name = $value;
    }

    public static function start(int $none): int
    {
        $x = 'first';
        $hook = new Hook();
        $hook->bind($x);
        $x = 'second';
        echo $hook->read('closure'), \"\\n\";
        $hook->write('closure', 'third');
        echo $x, \"\\n\";

        return $none;
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Hook.php", source)], b"Hook", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "second\nthird\n0\n");

    Ok(())
}

/// PHP lets a property hold the reference a static property holds, so every object of the class shares its entries.
#[cfg(feature = "llvm")]
#[test]
fn a_property_holds_the_reference_of_a_static_property() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Converter
{
    private static array $cache = ['seed' => 'a'];

    private array $entries;

    public function __construct()
    {
        $this->entries = &self::$cache;
    }

    public function remember(string $key, string $value): void
    {
        $this->entries[$key] = $value;
    }

    public function recall(string $key): string
    {
        return $this->entries[$key] ?? 'none';
    }

    public function keep(string $key, string $value): string
    {
        return $this->entries[$key] = $value;
    }

    public static function size(): int
    {
        return count(self::$cache);
    }

    public static function reset(): void
    {
        self::$cache = [];
    }

    public static function start(int $none): int
    {
        $one = new Converter();
        $two = new Converter();
        $one->remember('k', 'v');
        $one->keep('w', 'x');
        echo $two->recall('w'), $two->recall('k'), $two->recall('seed'), Converter::size(), \"\\n\";
        Converter::reset();
        echo $one->recall('k'), Converter::size(), \"\\n\";

        return $none;
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Converter.php", source)], b"Converter", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "xva3\nnone0\n0\n");

    Ok(())
}

/// PHP lets one property hold the reference another holds, and a call keeps the reference a property is passed as.
#[cfg(feature = "llvm")]
#[test]
fn a_property_holds_the_reference_another_property_holds() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Pair
{
    private array $stream = [];

    private array $in;

    private array $out;

    public function __construct()
    {
        $this->in = &$this->stream;
        $this->out = &$this->stream;
    }

    public function send(string $line): void
    {
        $this->out[] = $line;
    }

    public function count(): int
    {
        return count($this->in);
    }

    public function share(): Keeper
    {
        return new Keeper($this->stream);
    }

    public static function start(int $none): int
    {
        $pair = new Pair();
        $pair->send('a');
        $pair->send('b');
        $keeper = $pair->share();
        $keeper->add('c');
        echo $pair->count(), \"\\n\";

        return $none;
    }
}

class Keeper
{
    private array $lines;

    public function __construct(array &$lines)
    {
        $this->lines = &$lines;
    }

    public function add(string $line): void
    {
        $this->lines[] = $line;
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Pair.php", source)], b"Pair", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "3\n0\n");

    Ok(())
}

/// A property of an object whose type is an interface is the property of its own class, found by its name.
#[cfg(feature = "llvm")]
#[test]
fn a_property_of_an_object_typed_by_an_interface_is_found_by_name() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

interface Shape
{
    public function name(): string;
}

class Circle implements Shape
{
    public int $radius = 3;

    public array $sizes = [3, 1, 2];

    public function name(): string
    {
        return 'circle';
    }
}

class Report
{
    public static function describe(Shape $shape): string
    {
        $shape->radius = $shape->radius + 1;
        sort($shape->sizes);
        foreach ($shape->sizes as &$size) {
            $size = $size * 2;
        }
        unset($size);

        return $shape->name() . $shape->radius . implode(',', $shape->sizes);
    }

    public static function start(int $none): int
    {
        echo Report::describe(new Circle()), \"\\n\";

        return $none;
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Report.php", source)], b"Report", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "circle42,4,6\n0\n");

    Ok(())
}

/// A variable bound to a property shares the property's value in both directions.
#[cfg(feature = "llvm")]
#[test]
fn a_variable_holds_the_reference_of_a_property() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Keys
{
    private array $keys = [];

    public function add(string $name): int
    {
        $keys = &$this->keys;
        $keys[$name] = count($keys);
        $keys[$name . '2'] = count($keys);

        return count($this->keys);
    }

    public static function start(int $none): int
    {
        $one = new Keys();
        echo $one->add('a'), \"\\n\";

        return $none;
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Keys.php", source)], b"Keys", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "2\n0\n");

    Ok(())
}

/// A property bound to an entry of an array shares the entry's value in both directions.
#[cfg(feature = "llvm")]
#[test]
fn a_property_holds_the_reference_of_an_entry() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Pipes
{
    private $in = null;

    public function open(): int
    {
        $pipes = [3, 4];
        $this->in = &$pipes[0];
        $this->in = 9;
        $pipes[1] = 5;

        return (int) $pipes[0] * 10 + (int) $pipes[1];
    }

    public static function start(int $none): int
    {
        $one = new Pipes();
        echo $one->open(), \"\\n\";

        return $none;
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Pipes.php", source)], b"Pipes", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "95\n0\n");

    Ok(())
}

/// An entry bound to another entry of the same array shares its value in both directions.
#[cfg(feature = "llvm")]
#[test]
fn an_entry_holds_the_reference_of_another_entry() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Cache
{
    private static array $paths = ['a' => 1];

    public static function start(int $none): int
    {
        self::$paths['b'] = &self::$paths['a'];
        self::$paths['b'] = 7;
        self::$paths['a'] = self::$paths['a'] + 1;
        echo self::$paths['b'], \"\\n\";

        return $none;
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Cache.php", source)], b"Cache", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "8\n0\n");

    Ok(())
}

/// `self::name(...)` in a trait makes a closure of the method of the class that uses the trait.
#[cfg(feature = "llvm")]
#[test]
fn a_closure_of_a_method_of_self_in_a_trait_names_the_class_using_it() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

trait Doubles
{
    public static function all(array $numbers): array
    {
        return array_map(self::double(...), $numbers);
    }
}

class Numbers
{
    use Doubles;

    private static function double(int $number): int
    {
        return $number * 2;
    }

    public static function start(int $none): int
    {
        echo implode(',', self::all([1, 2, 3])), \"\\n\";

        return $none;
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Numbers.php", source)], b"Numbers", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "2,4,6\n0\n");

    Ok(())
}

/// A function declared with `&` gives back the variable it returns, which `= &call()` binds to.
#[cfg(feature = "llvm")]
#[test]
fn a_function_returns_a_reference_to_a_variable() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Tree
{
    public static function expand(): array
    {
        $tree = [];
        $paths = [['a', 'b'], ['a', 'c']];
        $values = ['x', 'y'];
        foreach ($paths as $at => $parts) {
            $reference = &self::find($tree, $parts);
            $reference = $values[$at];
            unset($reference);
        }

        return $tree;
    }

    private static function &find(array &$tree, array $parts): mixed
    {
        $elem = &$tree;
        foreach ($parts as $part) {
            $elem = &$elem[$part];
        }

        return $elem;
    }

    public static function start(int $none): int
    {
        $tree = self::expand();
        echo $tree['a']['b'], $tree['a']['c'], \"\\n\";

        return $none;
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Tree.php", source)], b"Tree", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "xy\n0\n");

    Ok(())
}

/// `$a = $b = &call()` binds `$b` to the reference the function returns, and gives `$a` its value.
#[cfg(feature = "llvm")]
#[test]
fn a_chained_assignment_binds_to_the_reference_a_function_returns() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Counter
{
    private int $index = 5;

    public function &index(): int
    {
        return $this->index;
    }

    public static function start(int $none): int
    {
        $counter = new Counter();
        $before = $reference = &$counter->index();
        $reference = 9;
        echo $before, $counter->index(), \"\\n\";

        return $none;
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Counter.php", source)], b"Counter", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "59\n0\n");

    Ok(())
}

/// A call of a method with no body throws PHP's `Error`, and a call that never takes that path runs.
#[cfg(feature = "llvm")]
#[test]
fn a_call_of_a_method_with_no_body_throws_an_error() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

abstract class Number
{
    abstract protected static function from(int $value): static;

    final public static function of(int|Number $value): static
    {
        if ($value instanceof static) {
            return $value;
        }

        return static::from($value);
    }
}

final class Whole extends Number
{
    public function __construct(public int $value)
    {
    }

    protected static function from(int $value): static
    {
        return new Whole($value);
    }
}

class Report
{
    public static function start(int $none): int
    {
        echo Whole::of(4)->value, \"\\n\";
        try {
            Number::of(4);
        } catch (Error $error) {
            echo $error->getMessage(), \"\\n\";
        }

        return $none;
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Report.php", source)], b"Report", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "4\nCannot call abstract method Number::from()\n0\n");

    Ok(())
}

/// `new parent(...)` makes an object of the class the method's class extends.
#[cfg(feature = "llvm")]
#[test]
fn new_parent_makes_an_object_of_the_class_above() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Base
{
    public function __construct(public int $value)
    {
    }

    public function name(): string
    {
        return 'base';
    }
}

class Child extends Base
{
    public function name(): string
    {
        return 'child';
    }

    public function plain(): Base
    {
        return new parent($this->value + 1);
    }

    public static function start(int $none): int
    {
        $plain = (new Child(4))->plain();
        echo $plain->name(), $plain->value, \"\\n\";

        return $none;
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Child.php", source)], b"Child", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "base5\n0\n");

    Ok(())
}

/// `$object->$method(...)` makes a closure of the method a value names.
#[cfg(feature = "llvm")]
#[test]
fn a_closure_of_a_method_a_value_names_calls_it() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Greeter
{
    public function hello(string $name): string
    {
        return 'hello ' . $name;
    }

    public static function bye(string $name): string
    {
        return 'bye ' . $name;
    }
}

class Caller
{
    public static function start(int $none): int
    {
        $method = 'hello';
        $closure = (new Greeter())->$method(...);
        echo $closure('a'), \"\\n\";
        $static = 'bye';
        $closure = Greeter::$static(...);
        echo $closure('b'), \"\\n\";

        return $none;
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Caller.php", source)], b"Caller", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "hello a\nbye b\n0\n");

    Ok(())
}

/// A named argument no parameter has goes to the variadic parameter under its name.
#[cfg(feature = "llvm")]
#[test]
fn a_named_argument_of_a_variadic_parameter_keeps_its_name() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Record
{
    public function with(mixed ...$args): string
    {
        $out = '';
        foreach ($args as $key => $value) {
            $out .= $key . '=' . $value . ';';
        }

        return $out;
    }

    public static function start(int $none): int
    {
        echo (new Record())->with(message: 'a', level: 3), \"\\n\";

        return $none;
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Record.php", source)], b"Record", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "message=a;level=3;\n0\n");

    Ok(())
}

/// A call's arguments are read where the call is written, also those a variadic parameter takes.
#[cfg(feature = "llvm")]
#[test]
fn a_spread_argument_is_read_in_the_class_of_the_call() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

final class Collection
{
    private array $items;

    public static function fromList(int ...$items): self
    {
        return new self($items);
    }

    private function __construct(array $items)
    {
        $this->items = $items;
    }

    public function count(): int
    {
        return count($this->items);
    }
}

final class Visitor
{
    private array $result = [1, 2, 3];

    public function result(): Collection
    {
        return Collection::fromList(...$this->result);
    }

    public static function start(int $none): int
    {
        echo (new Visitor())->result()->count(), \"\\n\";

        return $none;
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Visitor.php", source)], b"Visitor", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "3\n0\n");

    Ok(())
}

/// An argument a constructor takes no parameter for is dropped, whatever constant it reads.
#[cfg(feature = "llvm")]
#[test]
fn a_constant_argument_past_the_parameters_of_a_constructor_is_dropped() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Uid
{
    const NIL = 'nil';

    public function __construct(public ?string $value = null)
    {
    }

    public static function make(): static
    {
        return new static(self::NIL);
    }
}

class Empty_ extends Uid
{
    public function __construct()
    {
        $this->value = 'empty';
    }
}

class Maker
{
    public static function start(int $none): int
    {
        echo Uid::make()->value, Empty_::make()->value, \"\\n\";

        return $none;
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Maker.php", source)], b"Maker", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "nilempty\n0\n");

    Ok(())
}

/// What follows `&&` after `instanceof` of a class that no file declares is never run.
#[cfg(feature = "llvm")]
#[test]
fn an_instanceof_of_a_class_no_file_declares_is_false() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

namespace App;

use Vendor\\Package\\Templated;

class Message
{
}

class Sender
{
    public static function start(int $none): int
    {
        $message = new Message();
        if ($message instanceof Templated && !$message->isRendered()) {
            echo \"rendered\\n\";
        }
        echo \"sent\\n\";

        return $none;
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Sender.php", source)], b"App\\Sender", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "sent\n0\n");

    Ok(())
}

/// A closure with `yield` gives a generator of the values it yields.
#[cfg(feature = "llvm")]
#[test]
fn a_closure_with_yield_gives_a_generator() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Listing
{
    public static function start(int $none): int
    {
        $keep = 2;
        $filter = static function (iterable $items) use ($keep): Generator {
            foreach ($items as $item) {
                if ($item >= $keep) {
                    yield $item * 10;
                }
            }
        };
        foreach ($filter([1, 2, 3]) as $value) {
            echo $value, ';';
        }
        echo \"\\n\";

        return $none;
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Listing.php", source)], b"Listing", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "20;30;\n0\n");

    Ok(())
}

/// A method that never returns implements an interface's `void` method.
#[cfg(feature = "llvm")]
#[test]
fn a_method_that_never_returns_implements_a_void_method() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

interface Listeners
{
    public function add(string $name): void;
}

final class Frozen implements Listeners
{
    public function add(string $name): never
    {
        throw new LogicException('frozen ' . $name);
    }
}

class Registry
{
    public static function start(int $none): int
    {
        $listeners = new Frozen();
        try {
            $listeners->add('a');
        } catch (LogicException $error) {
            echo $error->getMessage(), \"\\n\";
        }
        $through = self::through($listeners);
        echo $through, \"\\n\";

        return $none;
    }

    private static function through(Listeners $listeners): string
    {
        try {
            $listeners->add('b');
        } catch (LogicException $error) {
            return $error->getMessage();
        }

        return 'none';
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Registry.php", source)], b"Registry", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "frozen a\nfrozen b\n0\n");

    Ok(())
}

/// An abstract class reads a property that only the classes below it declare.
#[cfg(feature = "llvm")]
#[test]
fn an_abstract_class_reads_a_property_a_class_below_declares() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

abstract class Lazy
{
    public function format(string $text): string
    {
        return $this->formatter . ':' . $text;
    }
}

final class Mapper extends Lazy
{
    public function __construct(protected string $formatter)
    {
    }
}

class Runner
{
    public static function start(int $none): int
    {
        echo (new Mapper('f'))->format('x'), \"\\n\";

        return $none;
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Runner.php", source)], b"Runner", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "f:x\n0\n");

    Ok(())
}

/// A constructor that assigns a property with a `set` hook has set it.
#[cfg(feature = "llvm")]
#[test]
fn a_constructor_that_assigns_a_property_with_a_set_hook_has_set_it() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Bag
{
    public string $name {
        set {
            $this->name = strtoupper($value);
        }
    }

    public function __construct(string $name)
    {
        $this->name = $name;
    }

    public function read(): string
    {
        return $this->name;
    }
}

class Runner
{
    public static function start(int $none): int
    {
        echo (new Bag('ab'))->read(), \"\\n\";

        return $none;
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Runner.php", source)], b"Runner", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "AB\n0\n");

    Ok(())
}

/// `??=` of a property whose name a call gives.
#[cfg(feature = "llvm")]
#[test]
fn a_coalesce_assignment_to_a_property_a_call_names_runs_the_call_once() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Box1
{
    public ?int $a = null;
    public ?int $b = 7;
    public int $calls = 0;

    private function name(string $name): string
    {
        $this->calls++;

        return $name;
    }

    public function fill(): string
    {
        $this->{$this->name('a')} ??= 5;
        $this->{$this->name('b')} ??= 9;

        return $this->a . ',' . $this->b . ',' . $this->calls;
    }
}

class Runner
{
    public static function start(int $none): int
    {
        echo (new Box1())->fill(), \"\\n\";

        return $none;
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Runner.php", source)], b"Runner", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "5,7,2\n0\n");

    Ok(())
}

/// An object of a class as a condition is true.
#[cfg(feature = "llvm")]
#[test]
fn an_object_of_a_class_as_a_condition_is_true() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Door
{
    public function name(): string
    {
        return 'door';
    }
}

class Runner
{
    public static function check(Door $door, ?Door $other): string
    {
        $first = $door ?: $other;
        if ($door && !$door) {
            return 'wrong';
        }

        return $first->name() . ($door ? ',yes' : ',no') . ($other ? ',some' : ',none');
    }

    public static function start(int $none): int
    {
        echo self::check(new Door(), null), \"\\n\";

        return $none;
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Runner.php", source)], b"Runner", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "door,yes,none\n0\n");

    Ok(())
}

/// An ancestor named by its class runs its own method on this object.
#[cfg(feature = "llvm")]
#[test]
fn an_ancestor_named_by_its_class_runs_its_method_on_this_object() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Base
{
    public function label(): string
    {
        return 'base:' . $this->name();
    }

    public function name(): string
    {
        return 'base';
    }
}

class Middle extends Base
{
    public function name(): string
    {
        return 'middle';
    }
}

class Runner extends Middle
{
    public function name(): string
    {
        return 'runner';
    }

    public function both(): string
    {
        return Base::label() . ',' . Middle::name() . ',' . Runner::name();
    }

    public static function start(int $none): int
    {
        echo (new Runner())->both(), \"\\n\";

        return $none;
    }
}
";
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Runner.php", source)], b"Runner", b"start", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "base:runner,middle,runner\n0\n");

    Ok(())
}

/// The classes and functions of a package join those of a program, and each still finds its own.
#[cfg(feature = "llvm")]
#[test]
fn a_package_joins_the_program_after_its_classes() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"<?php

class Queue
{
    private array $items = [];

    public function add(string $kind, string $value): void
    {
        $this->items[$kind][] = $value;
    }

    public function show(): string
    {
        $parts = [];
        foreach ($this->items as $kind => $values) {
            $parts[] = $kind . ':' . implode(',', $values);
        }

        return implode(' ', $parts);
    }

    public static function start(int $none): int
    {
        $queue = new Queue();
        $queue->add('a', 'x');
        $queue->add('b', 'y');
        $queue->add('a', 'z');
        echo $queue->show(), \"\\n\";

        return $none;
    }
}
";
    let (own, mut own_functions) = mago_native::php::lower(&[("Queue.php", source)], b"Queue", b"start", 1)?;
    own_functions.insert(0, printing(Expression::Int(0)));
    let program = Program {
        classes: own,
        functions: own_functions,
        main: FunctionId(0),
        worker: None,
        facts: Vec::new(),
        acyclic: false,
    };
    let (classes, functions) = mago_native::php::lower(&[("Queue.php", source)], b"Queue", b"start", 0)?;
    let at = program.functions.len();
    let mut joined = mago_native::package::join(program, classes, functions, &[], &[], &[], &[]);
    joined.functions[0] = printing(Expression::Call(FunctionId(at), vec![Expression::Int(0)]));
    assert_eq!(compiled(&joined)?, "a:x,z b:y\n0\n");

    Ok(())
}

/// What PHP 8.5 prints: a loop by reference writes the entries of the array at the top level of a text, and `compact`
/// gives the variables a text and its function name.
#[test]
fn a_text_loops_by_reference_at_its_top_and_compacts_its_variables() -> Result<(), Box<dyn std::error::Error>> {
    let text = b"
$a = [1, 2];
foreach ($a as &$r) { $r *= 10; }
unset($r);
echo implode(',', $a), ';';
$rows = ['x' => ['n' => 1], 'y' => ['n' => 2]];
foreach ($rows as $key => &$row) { $row['n'] += 5; $row['k'] = $key; }
unset($row);
echo json_encode($rows), ';';
$one = 1; $two = 'b';
echo json_encode(compact('one', ['two'])), ';';
function f() { $left = 3; return compact('left'); }
echo json_encode(f());
";
    let mut output = Vec::new();

    mago_native::eval::run(text, &mut output)?;

    let said = r#"10,20;{"x":{"n":6,"k":"x"},"y":{"n":7,"k":"y"}};{"one":1,"two":"b"};{"left":3}"#;
    assert_eq!(String::from_utf8(output)?, said);

    Ok(())
}

/// What PHP 8.5 prints: a property's array takes writes and `unset`, a property takes a reference, and a call passes
/// the arguments of an array.
#[test]
fn a_text_writes_and_references_properties_and_spreads_arguments() -> Result<(), Box<dyn std::error::Error>> {
    let text = b"
class Bag {
    public array $items = [];
    public int $count = 0;
    public function fill() {
        $this->items['a'] = 1;
        $this->items[] = 2;
        $this->items['b'] = count($this->items);
        $kept = $this->items;
        unset($this->items['a']);
        return json_encode($this->items) . json_encode($kept);
    }
}
$bag = new Bag();
echo $bag->fill(), ';';
$count = &$bag->count;
$count = 7;
echo $bag->count, ';';
function joined($first, $second = 'none') { return \"$first,$second\"; }
$in_order = [1, 2];
echo joined(...$in_order), ';', joined(...[3, 4]);
";
    let mut output = Vec::new();

    mago_native::eval::run(text, &mut output)?;

    let said = r#"{"0":2,"b":2}{"a":1,"0":2,"b":2};7;1,2;3,4"#;
    assert_eq!(String::from_utf8(output)?, said);

    Ok(())
}

/// What PHP 8.5 prints: `...` walks a `Traversable` into an array, and a write at an offset of a string changes it.
#[test]
fn a_text_spreads_a_generator_and_writes_an_offset_of_a_string() -> Result<(), Box<dyn std::error::Error>> {
    let text = b"
function two() { yield 1; yield 'k' => 2; }
echo json_encode([0, ...two()]), ';';
$word = 'ab';
$word[1] = 'z';
echo $word;
";
    let mut output = Vec::new();

    mago_native::eval::run(text, &mut output)?;

    let said = r#"{"0":0,"1":1,"k":2};az"#;
    assert_eq!(String::from_utf8(output)?, said);

    Ok(())
}

#[test]
fn a_text_compares_arrays_and_joins_objects() -> Result<(), Box<dyn std::error::Error>> {
    let text = b"
class Word { public function __toString(): string { return 'ab'; } }
$nan = fdiv(0, 0);
echo [1, 2] <=> [], [] <=> [1], [1] <=> [1], $nan <=> 1, [] <=> $nan, ';';
$joined = new Word;
$joined .= new Word;
echo $joined;
";
    let mut output = Vec::new();

    mago_native::eval::run(text, &mut output)?;

    assert_eq!(String::from_utf8(output)?, "1-1011;abab");

    Ok(())
}

#[test]
fn a_text_s_jump_to_nowhere_is_refused_at_its_line() {
    for (text, why) in [
        ("\nbreak;", "'break' not in the 'loop' or 'switch' context"),
        ("\nwhile (true) { continue 2; }", "Cannot 'continue' 2 levels"),
        ("a: echo 1;\na: echo 2;", "Label 'a' already defined"),
        ("\ngoto nowhere;", "'goto' to undefined label 'nowhere'"),
    ] {
        let refused = mago_native::eval::run(text.as_bytes(), &mut Vec::new()).map_err(|error| error.to_string());

        let said = refused.err().unwrap_or_default();
        assert!(said.starts_with(&format!("Fatal error: {why} in ")) && said.ends_with(" on line 2"), "{said}");
    }
}

#[test]
fn a_text_loops_by_reference_over_an_object_s_properties() -> Result<(), Box<dyn std::error::Error>> {
    let text = b"
class Prices { public int $apple = 1; public int $pear = 2; }
$prices = new Prices();
foreach ($prices as $name => &$price) { $price = $price * 10; echo $name, ' '; }
unset($price);
echo $prices->apple, ' ', $prices->pear;
";
    let mut output = Vec::new();

    mago_native::eval::run(text, &mut output)?;

    assert_eq!(String::from_utf8(output)?, "apple pear 10 20");

    Ok(())
}

#[test]
fn a_text_reads_and_tests_offsets_of_a_string() -> Result<(), Box<dyn std::error::Error>> {
    let text = br#"
class Warned { public static string $all = ''; }
function warned(int $level, string $message) { Warned::$all .= "[$message]"; }
set_error_handler('warned');
$word = 'abc';
echo $word['1'], $word[-1], $word[1.9], $word[null], $word[9], $word['2x'], ';';
foreach (['1', 2, 1.5, 9, 'x', '1x'] as $at) { echo isset($word[$at]) ? 'y' : 'n'; }
echo Warned::$all;
"#;
    let mut output = Vec::new();

    mago_native::eval::run(text, &mut output)?;

    let said = concat!(
        "bcbac;yyynnn",
        "[String offset cast occurred][String offset cast occurred]",
        "[Uninitialized string offset 9][Illegal string offset \"2x\"]",
    );
    assert_eq!(String::from_utf8(output)?, said);

    Ok(())
}

#[cfg(feature = "llvm")]
#[test]
fn a_fault_after_a_loop_jumps_back_is_thrown_on_its_own_line() -> Result<(), Box<dyn std::error::Error>> {
    let source = br#"<?php

class Made
{
    public static function run(int $n): int
    {
        try {
            eval("for (\$i = 3; \$i > -1; \$i--) {\n\$left = 10 % \$i;\n}");
        } catch (DivisionByZeroError $caught) {
            return $caught->getMessage() === 'Modulo by zero' && $caught->getLine() === 2 ? 1 : 0;
        }
        return 0;
    }
}
"#;
    let call = Expression::Call(FunctionId(1), vec![Expression::Int(0)]);
    let (classes, mut functions) = mago_native::php::lower(&[("Made.php", source)], b"Made", b"run", 1)?;
    functions.insert(0, printing(call));

    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    assert_eq!(compiled(&program)?, "1\n");

    Ok(())
}

#[test]
fn a_text_answers_each_operator_on_ints_and_on_what_is_none_in_a_loop() -> Result<(), Box<dyn std::error::Error>> {
    let text = b"
function answers($a, $b): string {
    $all = '';
    for ($turn = 0; $turn < 2; $turn++) {
        $sum = $a + $b;
        $difference = 10 - $a;
        $product = $sum * 3;
        $remainder = $product % 4;
        $all .= $sum . ' ' . $difference . ' ' . $product . ' ' . $remainder . ' ';
        if ($a == $b) { $all .= 'eq '; }
        if ($a != $b) { $all .= 'ne '; }
        if ($a < $b) { $all .= 'lt '; }
        if ($a <= $b) { $all .= 'le '; }
        if ($a > $b) { $all .= 'gt '; }
        if ($a >= $b) { $all .= 'ge '; }
    }
    return $all;
}
echo answers(7, 2), '|', answers(2, 2), '|', answers(1.5, '2');
";
    let mut output = Vec::new();

    mago_native::eval::run(text, &mut output)?;

    let turn = |answers: &str| answers.repeat(2);
    let expected = [turn("9 3 27 3 ne gt ge "), turn("4 8 12 0 eq le ge "), turn("3.5 8.5 10.5 2 ne lt le ")].join("|");
    assert_eq!(String::from_utf8(output)?, expected);

    Ok(())
}

#[test]
fn a_text_s_loop_works_out_ints_in_any_variable_and_leaves_them_past_the_range()
-> Result<(), Box<dyn std::error::Error>> {
    let text = b"
function loops(int $n, $held): string {
    $i = 5;
    $w = 2;
    $turns = 0;
    while ($i * $i <= $n) {
        if ($n % $i == 0) { break; }
        $i += $w;
        $w = 6 - $w;
        $turns++;
    }
    $big = 1;
    for ($k = 0; $k < 70; $k++) { $big = $big * 2; }
    for ($k = 0; $k < 3; $k++) { $held = $held + 1; }
    return $turns . ' ' . $i . ' ' . var_export($big, true) . ' ' . var_export($held, true);
}
echo loops(10007, 9223372036854775806);
";
    let mut output = Vec::new();

    mago_native::eval::run(text, &mut output)?;

    assert_eq!(String::from_utf8(output)?, "32 101 1.1805916207174113E+21 9.223372036854776E+18");

    Ok(())
}
