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
        body: vec![Statement::WriteLine(vec![Part::Int(call)]), Statement::Return(Some(Expression::Int(0)))],
    };
    let (classes, mut functions) = mago_native::php::lower(sources, class, method, 1)?;
    functions.insert(0, main);
    let mut output = Vec::new();
    let program = Program { classes, functions, main: FunctionId(0) };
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
