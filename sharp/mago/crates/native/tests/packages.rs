//! What a compiled package does that only libraries from Packagist showed: each program is written from the lines of one.
//! It runs as a program of PHP# runs a package, where a function that is not compiled yet throws as it is called.

use mago_native::mir::Expression;
use mago_native::mir::FunctionId;
use mago_native::mir::Program;
use mago_native::php::Outside;

/// Compiles the files, runs the static method `Main::run` of one, and gives what it printed.
fn printed(files: &[(&str, &str)]) -> Result<String, Box<dyn std::error::Error>> {
    let sources: Vec<(&str, &[u8])> = files.iter().map(|(name, text)| (*name, text.as_bytes())).collect();
    let calls: [(&[u8], &[u8]); 1] = [(b"Main", b"run")];
    let linked = mago_native::php::lower_linked(&sources, &[], &calls, &Outside::default(), 1)?;
    let run = linked.functions.iter().position(|held| held.name == b"Main::run").ok_or("no file declares Main::run")?;
    let mut functions = linked.functions;
    functions.insert(0, crate::printing(Expression::Call(FunctionId(1 + run), Vec::new())));
    let program = Program {
        classes: linked.classes,
        functions,
        main: FunctionId(0),
        worker: None,
        facts: Vec::new(),
        acyclic: false,
    };
    let printed = crate::compiled(&program)?;

    // `printing` writes the number `run` gives after it.
    Ok(printed.strip_suffix("0\n").unwrap_or(&printed).to_owned())
}

#[test]
fn a_default_makes_an_object_whose_constructor_counts_its_arguments() -> Result<(), Box<dyn std::error::Error>> {
    let source = r#"<?php
final class Validator
{
    public array $rules;
    public function __construct(string $first = 'none')
    {
        $this->rules = func_get_args();
    }
}
final class Facade
{
    public function __construct(private readonly Validator $validator = new Validator('strict'))
    {
    }
    public function rules(): string
    {
        return implode(',', $this->validator->rules);
    }
}
final class Main
{
    public static function run(): int
    {
        echo (new Facade())->rules(), ' ', (new Facade(new Validator('a', 'b')))->rules(), "\n";

        return 0;
    }
}
"#;

    assert_eq!(printed(&[("Main.php", source)])?, "strict a,b\n");

    Ok(())
}

#[test]
fn a_catch_names_a_class_and_one_that_extends_it() -> Result<(), Box<dyn std::error::Error>> {
    let source = r#"<?php
class Broken extends RuntimeException
{
}
final class Main
{
    public static function run(): int
    {
        foreach ([new Broken('one'), new RuntimeException('two'), new LogicException('three')] as $thrown) {
            try {
                throw $thrown;
            } catch (Broken | RuntimeException | LogicException $caught) {
                echo get_class($caught), ' ', $caught->getMessage(), "\n";
            }
        }

        return 0;
    }
}
"#;

    assert_eq!(printed(&[("Main.php", source)])?, "Broken one\nRuntimeException two\nLogicException three\n");

    Ok(())
}

#[test]
fn a_class_whose_trait_no_file_declares_stops_only_the_code_that_makes_it() -> Result<(), Box<dyn std::error::Error>> {
    let proxy = r#"<?php
namespace Vendor;

final class Proxy extends \RedisCluster
{
    use ClusterTrait;

    public static function make(): object
    {
        return new self();
    }
}
"#;
    let cache = r#"<?php
namespace Vendor;

final class Cache
{
    public static function open(bool $cluster): string
    {
        return $cluster ? get_class(Proxy::make()) : 'array';
    }
}
"#;
    let main = r#"<?php
final class Main
{
    public static function run(): int
    {
        echo Vendor\Cache::open(false), "\n";
        try {
            echo Vendor\Cache::open(true), "\n";
        } catch (Error $error) {
            echo $error->getMessage(), "\n";
        }

        return 0;
    }
}
"#;

    assert_eq!(
        printed(&[("Proxy.php", proxy), ("Cache.php", cache), ("Main.php", main)])?,
        "array\nClass \"RedisCluster\" not found\n"
    );

    Ok(())
}

#[test]
fn a_function_that_is_not_compiled_yet_names_its_own_line() -> Result<(), Box<dyn std::error::Error>> {
    let source = r#"<?php
final class Main
{
    private static function jumps(): void
    {
        $read = 'never';

        echo (fn () => $GLOBALS[$read])();
    }

    public static function run(): int
    {
        try {
            self::jumps();
        } catch (Error $error) {
            echo $error->getLine(), "\n";
        }

        return 0;
    }
}
"#;

    assert_eq!(printed(&[("Main.php", source)])?, "8\n");

    Ok(())
}
