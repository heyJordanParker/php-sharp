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
    let proxy = r"<?php
namespace Vendor;

final class Proxy extends \RedisCluster
{
    use ClusterTrait;

    public static function make(): object
    {
        return new self();
    }
}
";
    let cache = "<?php
namespace Vendor;

final class Cache
{
    public static function open(bool $cluster): string
    {
        return $cluster ? get_class(Proxy::make()) : 'array';
    }
}
";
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
fn a_call_names_the_arguments_of_php_s_functions() -> Result<(), Box<dyn std::error::Error>> {
    let source = r#"<?php
final class Main
{
    private static function told(string $name, mixed $value): mixed
    {
        echo $name, ' ';

        return $value;
    }

    public static function run(): int
    {
        var_dump(json_decode('{"a":1}', flags: JSON_OBJECT_AS_ARRAY));
        echo json_encode(array_slice([1, 2, 3], offset: 1, preserve_keys: true)), "\n";
        echo json_encode(array_keys(['a' => 1, 'b' => '1'], filter_value: 1, strict: true)), "\n";
        echo implode(separator: '-', array: explode(string: 'a,b', separator: ',')), "\n";
        echo number_format(num: 1234.5, decimals: 2, thousands_separator: ' '), "\n";
        echo htmlspecialchars('<"é">', double_encode: false), "\n";
        var_dump(in_array('1', [1, 2], strict: true), strlen(string: 'four'), count(value: [1, 2]));
        // The values are worked out in the order the call writes them.
        echo str_replace(subject: self::told('subject', 'abc'), replace: self::told('replace', 'x'), search: 'b'), "\n";
        // A variable the call names is written, and one it leaves out is not.
        echo preg_match(subject: 'k=v', pattern: '/(\w)=(\w)/', matches: $found), $found[2], "\n";
        echo preg_replace('/a/', 'b', 'aaa', limit: 2, count: $count), $count, "\n";
        echo preg_replace_callback('/a/', fn (array $m): string => '[' . $m[0][1] . ']', 'ba', flags: PREG_OFFSET_CAPTURE), "\n";

        return 0;
    }
}
"#;
    let expected = "array(1) {\n  [\"a\"]=>\n  int(1)\n}\n{\"1\":2,\"2\":3}\n[\"a\"]\na-b\n1 234.50\n&lt;&quot;é&quot;&gt;\n\
                    bool(false)\nint(4)\nint(2)\nsubject replace axc\n1v\nbba2\nb[1]\n";

    assert_eq!(printed(&[("Main.php", source)])?, expected);

    Ok(())
}

/// The names of the parameters of the function that `declared` starts the list of, each with whether it has a default.
fn parameters(declared: &str) -> Vec<(String, bool)> {
    let (mut depth, mut quote) = (0, None);
    let mut list = vec![String::new()];
    let mut letters = declared.chars();
    while let Some(letter) = letters.next() {
        match (quote, letter) {
            (Some(_), '\\') => drop(letters.next()),
            (Some(opened), closed) if opened == closed => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(letter),
            (None, ')' | ']') if depth == 0 => break,
            (None, '(' | '[') => depth += 1,
            (None, ')' | ']') => depth -= 1,
            (None, ',') if depth == 0 => list.push(String::new()),
            (None, _) => {
                if let Some(last) = list.last_mut() {
                    last.push(letter);
                }
            }
        }
    }

    list.iter()
        .filter_map(|one| {
            let name = one.split_once('$')?.1;

            Some((name.split([' ', '=']).next().unwrap_or(name).to_owned(), name.contains('=')))
        })
        .collect()
}

#[test]
fn signatures_php_holds_each_library_function_as_php_declares_it() -> Result<(), Box<dyn std::error::Error>> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../..");
    let mut stubs = std::fs::read_to_string(root.join("Zend/zend_builtin_functions.stub.php"))?;
    for folder in std::fs::read_dir(root.join("ext"))? {
        let folder = folder?.path();
        if !folder.is_dir() || folder.ends_with("sharp") {
            continue;
        }
        for file in std::fs::read_dir(folder)? {
            let file = file?.path();
            if file.to_string_lossy().ends_with(".stub.php") {
                stubs.push_str(&std::fs::read_to_string(file)?);
            }
        }
    }
    let signatures = std::fs::read_to_string(root.join("sharp/runtime/signatures.php"))?;
    for row in std::fs::read_to_string(root.join("sharp/runtime/rows.txt"))?.lines() {
        let name = row.split(' ').next().unwrap_or(row);
        // No file can declare a function of this name, so the compiler reads its arguments itself.
        if name == "clone" {
            continue;
        }
        let declared = |text: &str| {
            let found = [format!("\nfunction {name}("), format!("\n    function {name}(")];
            let list = found.iter().find_map(|start| Some(text.split_once(start.as_str())?.1))?;

            Some(parameters(list))
        };
        assert_eq!(declared(&signatures), declared(&stubs), "write {name} into sharp/runtime/signatures.php");
    }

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

#[test]
fn a_closure_bound_to_a_class_reaches_what_only_that_class_may() -> Result<(), Box<dyn std::error::Error>> {
    let source = r"<?php
namespace Cache;

final class Item
{
    private string $key = 'none';
    protected bool $hit = false;
    private static int $made = 0;
    private const PREFIX = 'item:';

    public function told(): string
    {
        return self::PREFIX . $this->key . ($this->hit ? ' hit' : ' miss') . ' ' . self::$made;
    }
}
final class Pool
{
    private static ?\Closure $create = null;

    public function __construct(private bool $hit)
    {
        self::$create ??= \Closure::bind(
            static function (string $key, bool $hit): Item {
                $item = new Item();
                $item->key = self::PREFIX . $key;
                $item->hit = $hit;
                ++static::$made;

                return $item;
            },
            null,
            Item::class
        );
    }

    public function get(string $key): Item
    {
        return (self::$create)($key, $this->hit);
    }

    /** @param list<Item> $items */
    public static function keys(array $items): string
    {
        return implode(',', array_map(\Closure::bind(fn (Item $item) => $item->key, null, Item::class), $items));
    }
}
";
    let main = r#"<?php
use Cache\Pool;

final class Main
{
    public static function run(): int
    {
        $pool = new Pool(true);
        $items = [$pool->get('a'), $pool->get('b')];
        echo $items[1]->told(), ' ', Pool::keys($items), "\n";

        return 0;
    }
}
"#;

    assert_eq!(printed(&[("Pool.php", source), ("Main.php", main)])?, "item:item:b hit 2 item:a,item:b\n");

    Ok(())
}

#[test]
fn closure_from_callable_calls_what_its_own_class_may() -> Result<(), Box<dyn std::error::Error>> {
    let source = r#"<?php
final class Main
{
    private int $sum = 0;

    private function add(int $value): int
    {
        return $this->sum += $value;
    }

    private static function double(int $value): int
    {
        return $value * 2;
    }

    public function adder(): Closure
    {
        return Closure::fromCallable([$this, 'add']);
    }

    public static function run(): int
    {
        $add = (new self())->adder();
        $add(2);
        echo $add(3), ' ', Closure::fromCallable('self::double')(4), ' ', Closure::fromCallable('strtoupper')('up'), "\n";
        $closure = fn () => 1;
        var_dump(Closure::fromCallable($closure) === $closure);
        foreach (['nowhere', 'Nowhere::run', [new self(), 'missing'], 4] as $value) {
            try {
                Closure::fromCallable($value);
            } catch (TypeError $error) {
                echo $error->getMessage(), "\n";
            }
        }
        try {
            $called = nowhere(...);
            echo 'not reached';
        } catch (Error $error) {
            echo $error->getMessage(), "\n";
        }

        return 0;
    }
}
"#;
    let expected = "5 8 UP\nbool(true)\n\
                    Failed to create closure from callable: function \"nowhere\" not found or invalid function name\n\
                    Failed to create closure from callable: class \"Nowhere\" not found\n\
                    Failed to create closure from callable: class Main does not have a method \"missing\"\n\
                    Failed to create closure from callable: no array or string given\n\
                    Call to undefined function nowhere()\n";

    assert_eq!(printed(&[("Main.php", source)])?, expected);

    Ok(())
}

#[test]
fn a_closure_that_takes_its_argument_by_reference_is_a_value() -> Result<(), Box<dyn std::error::Error>> {
    let source = r#"<?php
function add(array &$list, string $item = 'none'): int
{
    $list[] = $item;

    return count($list);
}
final class Pool
{
    private array $held = ['n' => 1];
    public array $log = [];

    public function get(string $key, callable $callback, ?array &$metadata = null): mixed
    {
        $save = true;
        $value = $callback($key, $save);
        $this->log[] = $key . ($save ? ' kept' : ' dropped');
        $metadata = ['key' => $key];

        return $value;
    }

    public function each(Closure $change): string
    {
        $change($this->held['n'], 2);
        $change($this->held['m'], 3);

        return json_encode($this->held);
    }

    public function renamed(?string &$name = 'nobody'): string
    {
        $was = $name ?? 'null';
        $name = strtoupper($was);

        return $was;
    }
}
final class Main
{
    private static array $steps = [];

    private static function step(string $name): Closure
    {
        return self::$steps[$name] ??= static function (array &$list, &$count) use ($name): void {
            $list[] = $name;
            ++$count;
        };
    }

    public static function run(): int
    {
        $pool = new Pool();
        echo $pool->get('a', function (string $key, bool &$save) { $save = false; return $key . '!'; }, $metadata);
        echo $pool->get('b', fn (string $key) => $key . '?'), ' ', implode(',', $pool->log), ' ', $metadata['key'], "\n";
        echo $pool->each(function (?int &$value, int $by): void { $value = ($value ?? 10) + $by; }), "\n";

        $list = ['first'];
        (self::step('second'))($list, $count);
        self::step('third')($list, $count);
        echo implode(',', $list), ' ', $count, "\n";

        $values = ['x' => 1, 'y' => 2];
        $copy = $values;
        array_walk($values, function (int &$value, string $key, int $by): void { $value = $key . $value * $by; }, 5);
        echo json_encode([$values, $copy]), "\n";
        $deep = [1, [2, ['three' => 3]]];
        array_walk_recursive($deep, function (&$value, $key) { $value = "$key:$value"; });
        echo json_encode($deep), "\n";
        $seen = '';
        array_walk($deep, function ($value, $key) use (&$seen) { $value = null; $seen .= $key; });
        echo $seen, ' ', count($deep), "\n";

        $callables = ['add', [$pool, 'renamed']];
        $strings = ['s'];
        echo $callables[0]($strings, 't'), $callables[0]($strings), ' ', implode(',', $strings), ' ';
        $name = 'ann';
        echo $callables[1]($name), $name, $callables[1](), "\n";
        $wrong = 'text';
        try {
            $callables[0]($wrong);
        } catch (TypeError $error) {
            echo explode(' given', $error->getMessage())[0], ' ', $wrong, "\n";
        }

        return 0;
    }
}
"#;
    let expected = "a!b? a dropped,b kept a\n{\"n\":3,\"m\":13}\nfirst,second,third 2\n\
                    [{\"x\":\"x5\",\"y\":\"y10\"},{\"x\":1,\"y\":2}]\n[\"0:1\",[\"0:2\",{\"three\":\"three:3\"}]]\n01 2\n\
                    23 s,t,none annANNnobody\n\
                    add(): Argument #1 ($list) must be of type array, string text\n";

    assert_eq!(printed(&[("Main.php", source)])?, expected);

    Ok(())
}

#[test]
fn only_the_part_that_is_not_compiled_yet_throws() -> Result<(), Box<dyn std::error::Error>> {
    let source = r#"<?php
final class Main
{
    private static function told(int $number): string
    {
        $name = 'name';
        $steps = '';
        foreach ([1, 2] as $step) {
            if ($number === 3 && $step === 2) {
                $steps .= (fn () => $GLOBALS[$name])();
            }
            $steps .= $step;
        }

        return $number === 2 ? (fn () => $GLOBALS[$name])() : $steps;
    }

    public static function run(): int
    {
        foreach ([1, 2, 3] as $number) {
            try {
                echo self::told($number), "\n";
            } catch (Error $error) {
                echo $error->getLine(), ' ', $error->getMessage(), "\n";
            }
        }

        return 0;
    }
}
"#;
    let why = "`$GLOBALS` in an arrow function is not compiled yet, in Main::told.";

    assert_eq!(printed(&[("Main.php", source)])?, format!("12\n15 {why}\n10 {why}\n"));

    Ok(())
}

#[test]
fn a_constant_of_a_class_no_file_declares_throws_where_it_is_read() -> Result<(), Box<dyn std::error::Error>> {
    let source = r#"<?php
use Vendor\Package\Mode;

final class Main
{
    private static function told(string $mode): string
    {
        return match ($mode) {
            'name' => Mode::class,
            'fast' => 'fast',
            default => Mode::SLOW . ' ' . $mode,
        };
    }

    public static function run(): int
    {
        foreach (['fast', 'name', 'slow'] as $mode) {
            try {
                echo self::told($mode), "\n";
            } catch (Error $error) {
                echo $error->getMessage(), "\n";
            }
        }

        return 0;
    }
}
"#;

    assert_eq!(
        printed(&[("Main.php", source)])?,
        "fast\nVendor\\Package\\Mode\nClass \"Vendor\\Package\\Mode\" not found\n"
    );

    Ok(())
}

#[test]
fn code_with_no_object_has_no_this() -> Result<(), Box<dyn std::error::Error>> {
    let source = r#"<?php
class Named
{
    public function name(): string
    {
        return 'named';
    }

    public static function maker(): Closure
    {
        return function () {
            $context = isset($this) ? $this->name() : 'none';

            return $context . ($this->name ?? '!');
        };
    }

    public static function asked(bool $asks): string
    {
        $text = isset($this) ? 'an object' : 'nothing';

        return $asks ? $this->name() : $text;
    }
}
final class Main
{
    public static function run(): int
    {
        echo Named::asked(false), "\n";
        foreach ([fn () => Named::asked(true), Named::maker()] as $call) {
            try {
                echo $call(), "\n";
            } catch (Error $error) {
                echo $error->getLine(), ' ', $error->getMessage(), "\n";
            }
        }

        return 0;
    }
}
"#;

    assert_eq!(
        printed(&[("Main.php", source)])?,
        "nothing\n22 Using $this when not in object context\n14 Using $this when not in object context\n"
    );

    Ok(())
}

#[test]
fn a_call_through_an_interface_runs_a_method_of_wider_and_narrower_types() -> Result<(), Box<dyn std::error::Error>> {
    let source = r#"<?php
interface Pool
{
    public function get(string $key, int $limit);
    public function keep(string $key): bool;
    public function size();
    public function log(string $line);
}
final class Plain implements Pool
{
    public function get(string $key, int $limit)
    {
        return $key . $limit;
    }

    public function keep(string $key): bool
    {
        return $key !== '';
    }

    public function size()
    {
        return 'many';
    }

    public function log(string $line)
    {
        return $line;
    }
}
final class Wide implements Pool, Countable, IteratorAggregate
{
    private array $lines = [];

    public function get(mixed $key, int|string $limit, string $more = '!'): string
    {
        return gettype($key) . gettype($limit) . $more;
    }

    public function keep(?string $key, bool $deep = true): bool
    {
        return $deep;
    }

    public function size(): int
    {
        return count($this->lines);
    }

    public function log(string $line): void
    {
        $this->lines[] = $line;
    }

    #[ReturnTypeWillChange]
    public function count()
    {
        return 7;
    }

    #[ReturnTypeWillChange]
    public function getIterator()
    {
        return new ArrayIterator($this->lines);
    }
}
final class Main
{
    private static function used(Pool $pool): void
    {
        var_dump($pool->log('line'), $pool->get('key', 3), $pool->keep('k'), $pool->size());
    }

    public static function run(): int
    {
        self::used(new Plain());
        self::used($wide = new Wide());
        echo count($wide), ' ';
        foreach ($wide as $line) {
            echo $line, "\n";
        }

        return 0;
    }
}
"#;
    let expected = "string(4) \"line\"\nstring(4) \"key3\"\nbool(true)\nstring(4) \"many\"\nNULL\n\
                    string(14) \"stringinteger!\"\nbool(true)\nint(1)\n7 line\n";

    assert_eq!(printed(&[("Main.php", source)])?, expected);

    Ok(())
}

#[test]
fn a_read_or_a_write_by_name_runs_the_property_s_hooks() -> Result<(), Box<dyn std::error::Error>> {
    let source = r#"<?php
class Named
{
    public array $log = [];
    public string $name = 'none' {
        get => ucfirst($this->name);
        set(string $value) {
            $this->log[] = $value;
            $this->name = trim($value);
        }
    }
    public int $length {
        get => strlen($this->name);
    }
    public ?Named $next = null {
        set => $value ?? $this;
    }
}
final class Child extends Named
{
}
final class Main
{
    private static function told(mixed $object, string $property, mixed $value): void
    {
        try {
            $object->$property = $value;
            $read = $object->$property;
            echo $property, ' ', is_object($read) ? get_class($read) : $read, "\n";
        } catch (Error $error) {
            echo get_class($error), ' ', $error->getMessage(), "\n";
        }
    }

    public static function run(): int
    {
        foreach ([new Named(), new Child()] as $object) {
            self::told($object, 'name', ' bob ');
            self::told($object, 'length', 3);
            self::told($object, 'next', null);
            echo json_encode($object->log), ' ', $object->length, "\n";
        }

        return 0;
    }
}
"#;
    let expected = "name Bob\nError Property Named::$length is read-only\nnext Named\n[\" bob \"] 3\n\
                    name Bob\nError Property Child::$length is read-only\nnext Child\n[\" bob \"] 3\n";

    assert_eq!(printed(&[("Main.php", source)])?, expected);

    Ok(())
}

#[test]
fn a_call_spreads_names_and_computes_what_it_runs() -> Result<(), Box<dyn std::error::Error>> {
    let source = r#"<?php
function counted(): int
{
    return func_num_args();
}
class Model
{
    public static function make(mixed ...$given): static
    {
        return new static(...$given);
    }

    public function told(string $name, string $mark = '.', string ...$more): string
    {
        return static::class . ' ' . $name . $mark . implode('', $more);
    }

    public function reset(): string
    {
        return 'reset';
    }

    private static function scaled(int $value, int $by = 2): int
    {
        return $value * $by;
    }

    public function computed(string $name): string
    {
        return $this->told('a') . static::{'sca' . $name}(3) . static::{'scaled'}(by: 5, value: 3)
            . static::$name(...['name' => 'led']);
    }

    public static function led(string $name): string
    {
        return $name;
    }
}
final class Post extends Model
{
    public function reset(): string
    {
        return parent::reset(...func_get_args()) . func_num_args();
    }
}
final class Main
{
    private static function numbers(): Generator
    {
        yield 1;
        yield 'mark' => '!';
        yield 2;
    }

    public static function run(): int
    {
        echo Post::make(1, 2)->reset(1, 2, 3), ' ', counted(...[1, 2], ...[3]), "\n";
        echo json_encode([0, ...self::numbers(), ...new ArrayObject(['k' => 'v', 5 => 'w'])]), "\n";
        $told = (new Model())->told(...);
        echo $told(mark: '?', name: 'b'), ' ', $told('c', ...['!', 'd', 'e']), "\n";
        $string = fn (?string $format = null, ?string $pattern = null): string => ($format ?? 'none') . ($pattern ?? '-');
        echo $string(pattern: 'x'), ' ', $string(pattern: 'y', format: 'z'), "\n";
        $arguments = fn () => func_get_args();
        $count = function (int $first = 1) {
            return func_num_args();
        };
        echo json_encode($arguments(1, 'b')), $count(), $count(1, 2), json_encode(array_map(fn () => func_get_args(), [1], [2])), "\n";
        echo (new Post())->computed('led'), "\n";
        foreach ([fn ($one) => [...$one], fn ($one) => counted(...$one)] as $wrong) {
            try {
                $wrong(5);
            } catch (Error $error) {
                echo get_class($error), ' ', $error->getMessage(), "\n";
            }
        }

        return 0;
    }
}
"#;
    let expected = "reset3 3\n{\"0\":0,\"1\":1,\"mark\":\"!\",\"2\":2,\"k\":\"v\",\"3\":\"w\"}\nModel b? Model c!de\n\
                    nonex zy\n[1,\"b\"]02[[1,2]]\nPost a.615led\n\
                    Error Only arrays and Traversables can be unpacked, int given\n\
                    TypeError Only arrays and Traversables can be unpacked, int given\n";

    assert_eq!(printed(&[("Main.php", source)])?, expected);

    Ok(())
}

#[test]
fn reflection_tells_what_the_program_s_files_declare() -> Result<(), Box<dyn std::error::Error>> {
    let source = r#"<?php
#[Attribute(Attribute::TARGET_ALL | Attribute::IS_REPEATABLE)]
final class Tag
{
    public function __construct(public string $name, public array $more = [], public ?Suit $suit = null)
    {
    }
}
enum Suit: string
{
    #[Tag('red')]
    case Hearts = 'h';
    case Spades = 's';
    const Wild = self::Spades;
}
interface Shape
{
    const SIDES = 2 + 1;

    public function area(int $scale): float;
}
trait Named
{
    /** What it is called. */
    protected ?string $label = 'none';

    public function label(): ?string
    {
        return $this->label;
    }
}
/** The base of every figure. */
#[Tag('base', more: ['a' => 1, Suit::Hearts->value], suit: Suit::Spades)]
abstract class Figure implements Shape
{
    const KIND = 'figure';
    private const HIDDEN = 1;
    protected static int $count = 4;
    private int $secret = 1;

    abstract protected function draw(Shape|string|null $on, self ...$rest): static;

    private function hidden(): void
    {
    }
}
final class Square extends Figure implements Countable
{
    use Named;

    protected const int DEEP = self::SIDES * 2;
    public readonly int $size;

    public function __construct(private ?Suit $suit = null, protected int|string $by = self::DEEP, array $no = ['k' => PHP_INT_SIZE], &$out = null)
    {
        $this->size = 3;
    }

    public function area(int $scale = 1, string $unit = 'cm' . '2'): float
    {
        return $this->size * $scale;
    }

    protected function draw(Shape|string|null $on, Figure ...$rest): static
    {
        return $this;
    }

    public static function make(#[Tag('in')] int $size, string $mark = '-'): string
    {
        return $mark . $size;
    }

    public function count(): int
    {
        return 1;
    }

    private function parts(): Generator
    {
        yield 1;
    }
}
/** Adds. */
function added(int $one, float $two = 1.5): int|float
{
    return $one + $two;
}
final class Main
{
    /** @param ReflectionParameter[] $parameters */
    private static function parameters(array $parameters): void
    {
        foreach ($parameters as $at => $parameter) {
            echo '  ', $parameter->getPosition() === $at ? '' : '!', $parameter->getType() ?? 'untyped', ' $', $parameter->name;
            echo $parameter->isOptional() ? ' optional' : '', $parameter->isPassedByReference() ? ' by reference' : '';
            echo $parameter->isVariadic() ? ' variadic' : '', $parameter->isPromoted() ? ' promoted' : '';
            echo $parameter->allowsNull() ? ' nullable' : '';
            if ($parameter->isDefaultValueAvailable()) {
                echo ' = ', json_encode($parameter->getDefaultValue());
                echo $parameter->isDefaultValueConstant() ? ' ' . $parameter->getDefaultValueConstantName() : '';
            }
            echo "\n";
        }
    }

    private static function named(array $members): string
    {
        return implode(' ', array_map(fn ($member) => $member->class . '.' . $member->name, $members));
    }

    public static function run(): int
    {
        $square = new ReflectionClass('Square');
        $figure = new ReflectionClass(Figure::class);
        foreach ([$square, $figure, new ReflectionClass('Shape'), new ReflectionClass('Named'), new ReflectionEnum('Suit')] as $class) {
            echo $class->name, ' ', $class->getModifiers(), ' ';
            foreach (['isFinal', 'isAbstract', 'isInterface', 'isTrait', 'isEnum', 'isInstantiable', 'isCloneable', 'isIterable', 'isInternal'] as $asks) {
                echo $class->$asks() ? $asks . ' ' : '';
            }
            echo json_encode($class->getInterfaceNames()), json_encode($class->getTraitNames()), "\n";
            echo ' ', self::named($class->getProperties()), "\n ", json_encode($class->getConstants()), "\n";
        }
        echo self::named($square->getMethods()), "\n", self::named($square->getMethods(ReflectionMethod::IS_STATIC)), "\n";
        echo self::named($figure->getMethods()), "\n", self::named($square->getReflectionConstants()), "\n";
        echo $figure->getDocComment(), $square->getProperty('label')->getDocComment(), $square->getStartLine(), ' ', $square->getEndLine(), "\n";
        echo json_encode([$square->getDefaultProperties(), $figure->getStaticPropertyValue('count'), $square->getConstant('DEEP'), $square->hasConstant('NO')]), "\n";
        echo $square->getParentClass()->getShortName(), ' ', $square->implementsInterface('Shape') ? 'shape' : '', ' ', $square->isSubclassOf('Figure') ? 'figure' : '', "\n";
        self::parameters($square->getConstructor()->getParameters());
        foreach (['area', 'draw', 'parts', 'make'] as $name) {
            $method = $square->getMethod($name);
            echo $name, ' ', $method->getModifiers(), ' ', $method->getReturnType(), ' ', $method->getNumberOfParameters(), $method->getNumberOfRequiredParameters();
            echo $method->isGenerator() ? ' generator' : '', $method->hasPrototype() ? ' of ' . $method->getPrototype()->class : '', "\n";
            self::parameters($method->getParameters());
        }
        echo $square->getMethod('make')->invokeArgs(null, ['mark' => '+', 'size' => 2]), ' ', $square->newInstanceArgs(['by' => 7])->area(2), "\n";
        $type = (new ReflectionProperty('Square', 'by'))->getType();
        echo get_class($type), ' ', implode(',', array_map(fn (ReflectionNamedType $one) => $one->getName() . (int) $one->isBuiltin(), $type->getTypes())), "\n";
        foreach ([$figure->getAttributes()[0], (new ReflectionEnumBackedCase('Suit', 'Hearts'))->getAttributes()[0], (new ReflectionParameter(['Square', 'make'], 'size'))->getAttributes()[0]] as $attribute) {
            echo $attribute->getName(), ' ', json_encode($attribute->getArguments()), ' ', json_encode($attribute->newInstance()), "\n";
        }
        $suit = new ReflectionEnum(Suit::class);
        echo $suit->getBackingType(), ' ', $suit->getCase('Spades')->getBackingValue(), ' ', count($suit->getCases()), ' ', $suit->getCase('Hearts')->getValue()->name, "\n";
        $added = new ReflectionFunction('added');
        echo $added->getDocComment(), ' ', $added->getReturnType(), ' ', $added->invoke(1), "\n";
        self::parameters($added->getParameters());
        $closure = new ReflectionFunction(static fn (Shape&Countable $both, ?int $many = null): ?Shape => $both);
        echo $closure->getReturnType(), ' ', $closure->isStatic() ? 'static' : '', ' ', $closure->getClosureScopeClass()->name, "\n";
        self::parameters($closure->getParameters());
        $object = $square->newInstanceWithoutConstructor();
        $size = $square->getProperty('size');
        echo $size->isReadOnly() ? 'readonly' : '', $size->isInitialized($object) ? ' set' : ' unset', "\n";

        return 0;
    }
}
"#;
    let expected = r#"Square 32 isFinal isInstantiable isCloneable ["Shape","Countable"]["Named"]
 Square.size Square.suit Square.by Square.label Figure.count
 {"DEEP":6,"KIND":"figure","SIDES":3}
Figure 64 isAbstract ["Shape"][]
 Figure.count Figure.secret
 {"KIND":"figure","HIDDEN":1,"SIDES":3}
Shape 0 isAbstract isInterface [][]
 
 {"SIDES":3}
Named 0 isTrait [][]
 Named.label
 []
Suit 32 isFinal isEnum ["UnitEnum","BackedEnum"][]
 Suit.name Suit.value
 {"Hearts":"h","Spades":"s","Wild":"s"}
Square.__construct Square.area Square.draw Square.make Square.count Square.parts Square.label
Square.make
Figure.draw Figure.hidden Shape.area
Square.DEEP Figure.KIND Shape.SIDES
/** The base of every figure. *//** What it is called. */47 83
[{"count":4,"label":"none"},4,6,false]
Figure shape figure
  ?Suit $suit optional promoted nullable = null
  string|int $by optional promoted = 6 self::DEEP
  array $no optional = {"k":8}
  untyped $out optional by reference nullable = null
area 1 float 20 of Shape
  int $scale optional = 1
  string $unit optional = "cm2"
draw 2 static 21 of Figure
  Shape|string|null $on nullable
  Figure $rest optional variadic
parts 4 Generator 00 generator
make 17 string 21
  int $size
  string $mark optional = "-"
+2 6
ReflectionUnionType string1,int1
Tag {"0":"base","more":{"a":1,"0":"h"},"suit":"s"} {"name":"base","more":{"a":1,"0":"h"},"suit":"s"}
Tag ["red"] {"name":"red","more":[],"suit":null}
Tag ["in"] {"name":"in","more":[],"suit":null}
string s 2 Hearts
/** Adds. */ int|float 2.5
  int $one
  float $two optional = 1.5
?Shape static Main
  Shape&Countable $both
  ?int $many optional nullable = null
readonly unset
"#;

    assert_eq!(printed(&[("Main.php", source)])?, expected);

    Ok(())
}

#[test]
fn a_class_a_value_names_takes_spread_and_named_arguments() -> Result<(), Box<dyn std::error::Error>> {
    let source = r#"<?php
interface Shown
{
    public function show(): string;
}
final class Point implements Shown
{
    public function __construct(public int $x = 1, public string $y = 'n', int ...$rest)
    {
        $this->y .= count($rest);
    }

    public function show(): string
    {
        return $this->x . $this->y;
    }
}
final class Main
{
    private static function make(string $class, array $arguments): Shown
    {
        return new $class(...$arguments);
    }

    public static function run(): int
    {
        $point = self::make(Point::class, [3, 'q', 5, 6]);
        echo $point->show(), ' ', self::make(Point::class, ['y' => 'z'])->show(), ' ';
        echo (new $point(...['x' => 9], y: 'k'))->show(), ' ', (new $point(y: 'w'))->show(), "\n";
        $count = function (string $start, Shown ...$items): string {
            return $start . count($items);
        };
        echo $count('a', $point, $point), $count('b'), ' ', (fn (int ...$many) => array_sum($many))(1, '2'), "\n";
        try {
            $count('c', $point, 4);
        } catch (TypeError $error) {
            echo preg_replace('/.*(Argument.*?given).*/', '$1', $error->getMessage()), "\n";
        }

        return 0;
    }
}
"#;
    let expected = "3q2 1z0 9k0 1w0
a2b0 3
Argument #3 must be of type Shown, int given
";

    assert_eq!(printed(&[("Main.php", source)])?, expected);

    Ok(())
}

#[test]
fn a_class_has_the_methods_its_traits_ask_for() -> Result<(), Box<dyn std::error::Error>> {
    let source = r#"<?php
trait Asks
{
    abstract public function name(): string;

    public function greet(): string
    {
        return 'hi ' . $this->name();
    }
}
trait Gives
{
    public function name(): string
    {
        return 'given';
    }
}
class First
{
    use Asks, Gives;
}
class Second
{
    use Gives;
    use Asks;
}
class Base
{
    public function name(): string
    {
        return 'base';
    }
}
class Third extends Base
{
    use Asks;
}
class Fourth extends Base
{
    use Asks;

    public function name(): string
    {
        return 'own ' . parent::name();
    }
}
final class Main
{
    public static function run(): int
    {
        foreach ([new First(), new Second(), new Third(), new Fourth()] as $one) {
            echo $one->greet(), ', ';
        }
        echo (new First())->name(), (new Third())->name(), "\n";

        return 0;
    }
}
"#;

    assert_eq!(printed(&[("Main.php", source)])?, "hi given, hi given, hi base, hi own base, givenbase\n");

    Ok(())
}

#[test]
fn a_pipe_passes_its_left_side_to_the_callable() -> Result<(), Box<dyn std::error::Error>> {
    let source = r#"<?php
final class Maker
{
    public function __construct(private readonly string $end)
    {
    }

    public static function twice(int $number): int
    {
        echo 'twice ';

        return $number * 2;
    }

    private function ended(string $text): string
    {
        return $text . $this->end;
    }

    private function made(): callable
    {
        echo 'made ';

        return strrev(...);
    }

    public function run(): string
    {
        return 65 |> self::twice(...) |> (fn (int $number) => $number + 1) |> strval(...) |> $this->made()
            |> $this->ended(...);
    }
}
final class Main
{
    public static function run(): int
    {
        echo (new Maker('!'))->run(), "\n";
        $name = 'ucfirst';
        echo ' two words ' |> trim(...) |> $name |> (static fn (string $text) => explode(' ', $text)) |> count(...), "\n";
        (void) ('a b' |> ucwords(...));

        return 0;
    }
}
"#;

    assert_eq!(
        printed(&[("Main.php", source)])?,
        "twice made 131!
2\n"
    );

    Ok(())
}

#[test]
fn a_polyfill_declares_an_enum_an_interface_and_a_trait_in_an_if() -> Result<(), Box<dyn std::error::Error>> {
    let source = r#"<?php
final class Step implements Told
{
    use Loud;

    public function __construct(private readonly Way|string $way)
    {
    }

    public function told(): string
    {
        return $this->way instanceof Way ? $this->way->turned()->name : Way::from($this->way)->name;
    }
}
final class Main
{
    public static function run(): int
    {
        foreach ([new Step(Way::Up), new Step('u')] as $step) {
            echo $step->told(), $step->loud(), $step instanceof Told ? 'yes' : 'no', ' ';
        }
        echo count(Way::cases()), enum_exists('Lost') ? 'lost' : 'none', "\n";

        return 0;
    }
}
"#;

    let polyfill = r#"<?php
if (\PHP_VERSION_ID < 99900 && \PHP_VERSION_ID >= 80100) {
    enum Way: string
    {
        case Up = 'u';
        case Down = 'd';

        public function turned(): self
        {
            return $this === self::Up ? self::Down : self::Up;
        }
    }
}
if (\PHP_VERSION_ID < 70000) {
    enum Lost
    {
        case None;
    }
}
if (!interface_exists(Told::class)) {
    interface Told
    {
        public const MARK = '*';

        public function told(): string;
    }
}
if (!trait_exists(Loud::class)) {
    trait Loud
    {
        public function loud(): string
        {
            return strtoupper($this->told()) . self::MARK;
        }
    }
}
"#;
    assert_eq!(printed(&[("Main.php", source), ("polyfill.php", polyfill)])?, "DownDOWN*yes UpUP*yes 2none\n");

    Ok(())
}

#[test]
fn a_readonly_property_keeps_its_first_value() -> Result<(), Box<dyn std::error::Error>> {
    let source = r#"<?php
class Shop
{
    public readonly string $name;
    public readonly array $staff;
    public private(set) int $sales = 1;
    public protected(set) ?string $owner = null;

    public function __construct(string $name)
    {
        $this->rename($name);
    }

    public function rename(string $name): void
    {
        $this->name = $name;
        $this->staff = [$name];
    }

    public function sell(): static
    {
        $this->sales++;
        $this->owner = 'seller';

        return $this;
    }

    public function told(): string
    {
        return $this->name . count($this->staff) . $this->sales . $this->owner;
    }
}
final class Branch extends Shop
{
    public function open(): void
    {
        $this->owner = 'branch';
        $this->sales = 4;
    }
}
final class Price
{
    public readonly int $amount;

    public function __construct(public readonly int $cents)
    {
    }

    public function amount(): int
    {
        if (!isset($this->amount)) {
            $this->amount = $this->cents * 2;
        }

        return $this->amount;
    }

    public function change(): void
    {
        $this->amount = 1;
    }

    public function copied(): self
    {
        $copy = clone $this;
        $copy->cents = 9;

        return $copy;
    }
}
final class Main
{
    public static function run(): int
    {
        $shop = new Shop('a');
        $price = new Price(3);
        echo $shop->sell()->told(), ' ', $price->amount(), $price->amount(), "\n";
        $tries = [
            fn () => $shop->rename('b'),
            function () use ($shop) {
                $shop->name = 'c';
            },
            function () use ($shop) {
                $shop->sales = 2;
            },
            function () use ($shop) {
                $shop->owner = 'me';
            },
            fn () => (new Branch('z'))->open(),
            fn () => $price->change(),
            fn () => $price->copied(),
        ];
        foreach ($tries as $try) {
            try {
                $try();
                echo "written\n";
            } catch (Error $error) {
                echo $error->getMessage(), "\n";
            }
        }
        echo $shop->told(), "\n";

        return 0;
    }
}
"#;
    let expected = "a12seller 66
Cannot modify readonly property Shop::$name
Cannot modify readonly property Shop::$name
Cannot modify private(set) property Shop::$sales from scope Main
Cannot modify protected(set) property Shop::$owner from scope Main
Cannot modify private(set) property Shop::$sales from scope Branch
Cannot modify readonly property Price::$amount
Cannot modify readonly property Price::$cents
a12seller
";

    assert_eq!(printed(&[("Main.php", source)])?, expected);

    Ok(())
}

#[test]
fn an_object_is_called_through_its_own_invoke_alone() -> Result<(), Box<dyn std::error::Error>> {
    let source = r#"<?php
final class Magic
{
    public function __call(string $name, array $arguments): string
    {
        return $name . count($arguments);
    }
}
final class Called
{
    public int $left = 1;

    public function __invoke(int $number = 1): int
    {
        return $number + 1;
    }
}
final class Main
{
    public static function run(): int
    {
        $magic = new Magic();
        echo $magic->any(1, 2), is_callable($magic) ? 'yes' : 'no', is_callable([$magic, 'x']) ? 'yes' : 'no';
        echo is_callable(new Called()) ? 'yes' : 'no', is_callable(fn () => 1) ? 'yes' : 'no', "\n";
        foreach ([$magic, new Called(), 5] as $value) {
            try {
                echo $value(3), "\n";
            } catch (Error $error) {
                echo $error->getMessage(), "\n";
            }
        }
        $list = new ArrayObject([7, 8]);
        $pair = ['a' => 1, 2];
        $called = new Called();
        settype($pair, 'object');
        settype($called, 'array');
        echo json_encode((array) $list), json_encode($pair), json_encode($called), "\n";

        return 0;
    }
}
"#;
    let expected = r#"any2noyesyesyes
Object of type Magic is not callable
4
Value of type int is not callable
[7,8]{"a":1,"0":2}{"left":1}
"#;

    assert_eq!(printed(&[("Main.php", source)])?, expected);

    Ok(())
}

#[test]
fn classes_php_has_are_written_as_php_code() -> Result<(), Box<dyn std::error::Error>> {
    let source = r#"<?php
final class Lines extends SplFileInfo
{
    public function __construct(string $path, private readonly string $tag)
    {
        parent::__construct($path);
    }

    public function told(): string
    {
        return $this->tag . $this->getFilename() . ' ' . $this->getBasename('.txt') . ' ' . $this->getExtension();
    }
}
final class Main
{
    private static function files(): void
    {
        $path = tempnam(sys_get_temp_dir(), 'sharp') . '.txt';
        file_put_contents($path, "one\ntwo\n\nthree,\"x y\",4\nlast");
        $info = new Lines($path, '#');
        echo $info->told() === '#' . basename($path) . ' ' . basename($path, '.txt') . ' txt' ? 'same ' : 'other ';
        echo $info->getSize(), $info->isFile() ? 'file' : 'none', $info instanceof SplFileInfo ? ' info' : ' other', "\n";
        foreach ([0, 1, 7, 15] as $flags) {
            $file = new SplFileObject($path);
            $file->setFlags($flags);
            foreach ($file as $number => $line) {
                echo $number, json_encode($line), ' ';
            }
            echo "\n";
        }
        $file = new SplFileObject($path);
        $file->seek(3);
        echo $file->key(), json_encode($file->current());
        $file->rewind();
        echo json_encode($file->fgets()), $file->fread(3), $file->ftell(), $file->eof() ? 'end' : 'more', "\n";
        unlink($path);
        try {
            (new SplFileInfo($path))->getSize();
        } catch (RuntimeException $error) {
            echo str_replace($path, 'the file', $error->getMessage()), "\n";
        }
    }

    private static function iterators(): void
    {
        foreach (new RegexIterator(new ArrayIterator(['apple', 'bob', 'avocado']), '/^a(.)/') as $key => $value) {
            echo $key, $value, ' ';
        }
        $words = new ArrayIterator(['a1b2', 'zz']);
        foreach (new RegexIterator($words, '/\d/', RegexIterator::GET_MATCH) as $key => $value) {
            echo $key, json_encode($value), ' ';
        }
        $pairs = new MultipleIterator(MultipleIterator::MIT_KEYS_ASSOC);
        $pairs->attachIterator(new ArrayIterator([1, 2, 3]), 'x');
        $pairs->attachIterator(new ArrayIterator([4, 5]), 'y');
        foreach ($pairs as $pair) {
            echo json_encode($pair);
        }
        echo $pairs->countIterators(), "\n";
    }

    public static function run(): int
    {
        self::files();
        self::iterators();
        $random = new Random\Randomizer();
        $picked = $random->pickArrayKeys(['a' => 1, 'b' => 2, 'c' => 3], 2);
        echo in_array($random->getInt(3, 5), [3, 4, 5], true) ? 'in' : 'out', strlen($random->getBytes(7)), count($picked);
        echo array_sum($random->shuffleArray([1, 2, 3])), strlen($random->getBytesFromString('abc', 9)), "\n";
        echo round(2.5, 0, RoundingMode::HalfEven), round(-2.5, mode: RoundingMode::HalfTowardsZero);
        echo round(1.21, 1, RoundingMode::AwayFromZero), round(-1.5, 0, RoundingMode::PositiveInfinity), "\n";
        $modifiers = (new ReflectionMethod(self::class, 'files'))->getModifiers();
        echo implode(' ', Reflection::getModifierNames($modifiers)), PropertyHookType::from('get')->name, "\n";

        return 0;
    }
}
"#;
    let expected = r#"same 27file info
0"one\n" 1"two\n" 2"\n" 3"three,\"x y\",4\n" 4"last" 
0"one" 1"two" 2"" 3"three,\"x y\",4" 4"last" 
0"one" 1"two" 2"three,\"x y\",4" 3"last" 
0["one"] 1["two"] 3["three","x y","4"] 4["last"] 
3"three,\"x y\",4\n""one\n"two7more
SplFileInfo::getSize(): stat failed for the file
0apple 2avocado 0["1"] {"x":1,"y":4}{"x":2,"y":5}{"x":3,"y":null}2
in7269
2-21.3-1
private staticGet
"#;

    assert_eq!(printed(&[("Main.php", source)])?, expected);

    Ok(())
}

#[test]
fn clone_gives_a_copy_new_properties() -> Result<(), Box<dyn std::error::Error>> {
    let source = r#"<?php
class Point
{
    public int $copies = 0;

    public function __construct(
        public readonly int $x = 0,
        protected string $name = 'point',
        private array $tags = [],
    ) {
    }

    public function __clone()
    {
        $this->copies++;
    }

    public function with(int $x): static
    {
        return clone($this, ['x' => $x, 'tags' => ['moved']]);
    }

    public function told(): string
    {
        return $this->x . $this->name . implode(',', $this->tags) . $this->copies;
    }
}
final class Named extends Point
{
    public function named(string $name): static
    {
        return clone($this, withProperties: ['name' => $name]);
    }
}
final class Main
{
    public static function run(): int
    {
        $point = new Named(1);
        echo $point->told(), ' ', $point->with(5)->told(), ' ', $point->named('n')->told(), ' ';
        echo (clone($point))->told(), ' ', array_map('clone', [$point])[0]->told(), ' ', $point->told(), "\n";
        $tries = [
            fn () => clone($point, ['x' => 2]),
            fn () => clone($point, ['name' => 'x']),
            fn () => clone($point, ['copies' => 7]),
        ];
        foreach ($tries as $try) {
            try {
                echo $try()->told(), "\n";
            } catch (Error $error) {
                echo $error::class, ': ', $error->getMessage(), "\n";
            }
        }

        return 0;
    }
}
"#;
    let expected = "1point0 5pointmoved1 1n1 1point1 1point1 1point0
Error: Cannot modify protected(set) readonly property Point::$x from scope Main
Error: Cannot access protected property Named::$name
1point7
";

    assert_eq!(printed(&[("Main.php", source)])?, expected);

    Ok(())
}

#[test]
fn a_call_lists_the_methods_of_a_class() -> Result<(), Box<dyn std::error::Error>> {
    let source = r#"<?php
abstract class Shape
{
    public function area(): float
    {
        return 0.0;
    }

    protected function scale(): void {}

    private function hidden(): void {}

    /** @return list<string> */
    public static function methods(): array
    {
        return get_class_methods(static::class);
    }
}

class Square extends Shape
{
    public function side(): int
    {
        return 2;
    }

    public function area(): float
    {
        return 4.0;
    }

    private function inner(): void {}
}

enum Level: int
{
    case Low = 1;

    public function shown(): string
    {
        return $this->name;
    }
}

interface Drawn
{
    public function draw(): void;
}

final class Main
{
    public static function run(): int
    {
        $square = new Square();
        foreach ([$square, 'Shape', Level::class, Drawn::class] as $named) {
            echo implode(' ', get_class_methods($named)), "\n";
        }
        foreach (get_class_methods($square) as $name) {
            if ($name === 'side') {
                echo $square->$name(), "\n";
            }
        }
        echo in_array('offsetGet', get_class_methods(new ArrayObject()), true) ? 'listed' : 'missing', "\n";
        try {
            get_class_methods('Nowhere');
        } catch (TypeError $error) {
            echo $error->getMessage(), "\n";
        }

        return 0;
    }
}
"#;
    let expected = r#"side area methods
area methods
shown cases from tryFrom
draw
2
listed
get_class_methods(): Argument #1 ($object_or_class) must be an object or a valid class name, "Nowhere" given
"#;

    assert_eq!(printed(&[("Main.php", source)])?, expected);

    Ok(())
}

#[test]
fn an_enum_answers_what_every_enum_has_by_name() -> Result<(), Box<dyn std::error::Error>> {
    let source = r#"<?php
enum Suit: string
{
    case Hearts = 'h';
    case Spades = 's';

    public function shown(): string
    {
        return ucfirst(strtolower($this->name));
    }
}

enum Level: int
{
    case Low = 1;
    case High = 2;
}

enum Plain
{
    case One;
    case Two;
}

final class Main
{
    public static function run(): int
    {
        $find = Suit::tryFrom(...);
        foreach (['h', 's', 'x'] as $value) {
            echo $find($value)?->name ?? 'none', ' ';
        }
        $suit = Suit::class;
        echo count($suit::cases()), $suit::from('h')->shown(), $suit::tryFrom('q')?->name ?? 'none', "\n";
        echo implode(',', array_map(fn (?Level $level): string => $level?->name ?? 'none', array_map([Level::class, 'tryFrom'], [1, 5]))), "\n";
        echo implode(',', array_column(call_user_func('Plain::cases'), 'name')), ' ';
        echo json_encode(array_column(Level::cases(), 'value', 'name')), "\n";
        try {
            $suit::from('zz');
        } catch (ValueError $error) {
            echo $error->getMessage(), "\n";
        }
        $plain = [Plain::class, 'from'];
        echo is_callable([Plain::class, 'cases']) ? 'callable' : 'not callable', ' ', is_callable($plain) ? 'callable' : 'not callable', "\n";
        echo json_encode(class_uses(Suit::Hearts)), "\n";

        return 0;
    }
}
"#;
    let expected = r#"Hearts Spades none 2Heartsnone
Low,none
One,Two {"Low":1,"High":2}
"zz" is not a valid backing value for enum Suit
callable not callable
[]
"#;

    assert_eq!(printed(&[("Main.php", source)])?, expected);

    Ok(())
}

#[test]
fn code_reads_a_class_constant_by_a_name_it_makes() -> Result<(), Box<dyn std::error::Error>> {
    let source = r#"<?php
abstract class Table
{
    /** @return array<int, int> */
    public function symbols(): array
    {
        $found = [];
        foreach ($this->names as $name) {
            if ($name[0] === 'T') {
                $found[] = constant(static::class . '::' . $name);
            }
        }

        return $found;
    }

    public static function read(string $name): mixed
    {
        return constant(static::class . '::' . $name);
    }

    /** @var list<string> */
    protected array $names;
}

final class Symbols extends Table
{
    public const T_ECHO = 300;
    public const T_CLASS = 333;
    private const HIDDEN = 7;
    protected const KEPT = 8;

    protected array $names = ['EOF', 'T_ECHO', 'T_CLASS'];

    public static function hidden(string $name): mixed
    {
        return constant("self::$name");
    }
}

final class Main
{
    public static function run(): int
    {
        echo implode(',', (new Symbols())->symbols()), "\n";
        echo Symbols::read('KEPT'), ' ', defined('Symbols::T_ECHO') ? 'defined' : 'missing', ' ';
        echo defined('Symbols::T_NONE') ? 'defined' : 'missing', ' ', defined('Symbols::KEPT') ? 'defined' : 'missing', "\n";
        $whole = 'Symbols::T_CLASS';
        echo constant($whole), "\n";
        foreach (['HIDDEN', 'NONE'] as $name) {
            try {
                echo Symbols::read($name), "\n";
            } catch (Error $error) {
                echo $error->getMessage(), "\n";
            }
        }

        return 0;
    }
}
"#;
    let expected = "300,333
8 defined missing missing
333
Cannot access private constant Symbols::HIDDEN
Undefined constant Symbols::NONE
";

    assert_eq!(printed(&[("Main.php", source)])?, expected);

    Ok(())
}

#[test]
fn a_class_declares_its_parents_property_again() -> Result<(), Box<dyn std::error::Error>> {
    let source = r#"<?php
class Counted
{
    public function __construct(protected int $count, protected ?array $held = null) {}

    public function shown(): string
    {
        return $this->count . ' ' . json_encode($this->held);
    }
}

final class Fixed extends Counted
{
    protected int $count = 4;
    protected ?array $held = [1];

    public function __construct() {}
}

class Late extends Counted
{
    protected float|int $wide = 1;
    protected int $count;

    public function __construct()
    {
        $this->look();
        parent::__construct(3);
    }

    private function look(): void
    {
        echo isset($this->count) ? 'set' : 'unset', "\n";
    }
}

abstract class Reader
{
    protected array $table;
    protected int $wrong;

    public function read(int $at): string
    {
        $found = $this->table[$at];

        return $found === $this->wrong ? 'wrong' : "found $found";
    }
}

final class Numbers extends Reader
{
    protected array $table = [5, 9, 7];
    protected int $wrong = 9;
}

final class Main
{
    public static function run(): int
    {
        echo (new Fixed())->shown(), "\n", (new Counted(2, [3]))->shown(), "\n", (new Late())->shown(), "\n";
        $numbers = new Numbers();
        echo $numbers->read(0), ', ', $numbers->read(1), "\n";

        return 0;
    }
}
"#;
    let expected = "4 [1]
2 [3]
unset
3 null
found 5, wrong
";

    assert_eq!(printed(&[("Main.php", source)])?, expected);

    Ok(())
}

#[test]
fn a_copy_of_an_object_keeps_what_its_built_in_parent_holds() -> Result<(), Box<dyn std::error::Error>> {
    let source = r#"<?php
class Day extends DateTime
{
    public array $tags = [];

    public function __clone(): void
    {
        $this->tags[] = 'copied';
    }
}

class FixedDay extends DateTimeImmutable {}

class Bag extends ArrayObject
{
    public int $copies = 0;

    public function __clone(): void
    {
        $this->copies++;
    }
}

final class Main
{
    private static function copyOf(object $object): object
    {
        return clone $object;
    }

    public static function run(): int
    {
        $day = new Day('2025-01-31 10:00:00', new DateTimeZone('UTC'));
        $next = clone $day;
        $next->modify('+1 day');
        $third = self::copyOf($day);
        $third->modify('+2 days');
        echo $day->format('m-d'), ' ', $next->format('m-d'), ' ', $third->format('m-d'), ' ', count($day->tags), count($third->tags), "\n";

        $bag = new Bag([1]);
        $more = clone $bag;
        $more[] = 2;
        echo count($bag), count($more), $more->copies, "\n";

        $storage = new SplObjectStorage();
        $storage[$bag] = 1;
        $wider = clone $storage;
        $wider[$more] = 2;
        $stack = new SplStack();
        $stack->push(1);
        $taller = clone $stack;
        $taller->push(2);
        $heap = new SplMinHeap();
        $heap->insert(3);
        $lower = clone $heap;
        $lower->insert(1);
        echo count($storage), count($wider), count($stack), count($taller), count($heap), $lower->extract(), "\n";

        $week = (new FixedDay('2024-12-30', new DateTimeZone('UTC')))->setISODate(2020, 53)->setMicrosecond(7);
        echo $week->format('Y-m-d u'), ' ', $week::class, "\n";
        echo FixedDay::createFromTimestamp(86401)->format('c'), ' ', DateTime::createFromTimestamp(1.25)->format('U.u'), "\n";

        return 0;
    }
}
"#;
    let expected = "01-31 02-01 02-02 01
121
121211
2020-12-28 000007 FixedDay
1970-01-02T00:00:01+00:00 1.250000
";

    assert_eq!(printed(&[("Main.php", source)])?, expected);

    Ok(())
}

#[test]
fn a_write_reaches_what_an_object_or_a_call_gives() -> Result<(), Box<dyn std::error::Error>> {
    let source = r#"<?php
final class State
{
    public int $count = 0;
    /** @var list<int> */
    public array $seen = [];
}

final class Holder
{
    public static ArrayObject $shared;

    private State $state;
    private ArrayObject $box;

    public function __construct()
    {
        $this->state = new State();
        $this->box = new ArrayObject();
    }

    public function state(): State
    {
        return $this->state;
    }

    public function box(): ArrayObject
    {
        return $this->box;
    }

    public function fill(): void
    {
        $this->box['a'] = 1;
        $this->box['gone'] = 1;
        unset($this->box['gone']);
    }
}

final class Main
{
    public static function run(): int
    {
        $holder = new Holder();
        $holder->fill();
        $holder->box()['b'] = 2;
        $holder->box()[] = 3;
        $holder->state()->count += 2;
        $holder->state()->count++;
        $holder->state()->seen[] = 9;
        Holder::$shared = new ArrayObject();
        Holder::$shared['k'] = 'v';
        echo json_encode($holder->box()->getArrayCopy()), ' ', $holder->state()->count, ' ';
        echo json_encode($holder->state()->seen), ' ', json_encode(Holder::$shared->getArrayCopy()), "\n";

        return 0;
    }
}
"#;
    let expected = r#"{"a":1,"b":2,"0":3} 3 [9] {"k":"v"}
"#;

    assert_eq!(printed(&[("Main.php", source)])?, expected);

    Ok(())
}

#[test]
fn a_closure_the_call_writes_is_bound_to_an_object() -> Result<(), Box<dyn std::error::Error>> {
    let source = r#"<?php
class Vault
{
    private int $secret = 7;
    /** @var list<int> */
    protected array $seen = [];

    public function shown(): string
    {
        return $this->secret . json_encode($this->seen);
    }
}

final class Named extends Vault
{
    public string $name = 'deep';
}

final class Main
{
    private int $own = 1;

    private function read(Vault $vault): string
    {
        $plus = Closure::bind(fn (int $more): int => $this->secret + $more, $vault, Vault::class);
        $grow = (function (int $seen): int {
            $this->seen[] = $seen;
            $this->secret++;

            return $this->secret;
        })->bindTo($vault, Vault::class);
        $called = (function (string $end): string {
            return $this->secret . $end;
        })->call($vault, 'z');

        return implode(',', [$plus(3), $grow(4), $called, $this->own]);
    }

    private static function secret(mixed $held): mixed
    {
        return (fn (): int => $this->secret)->bindTo($held, Vault::class)();
    }

    public static function run(): int
    {
        $vault = new Vault();
        echo (new self())->read($vault), ' ', $vault->shown(), "\n";
        $named = new Named();
        Closure::bind(function (): void {
            $this->name .= 'er';
        }, $named, $named)();
        echo $named->name, ' ', self::secret($named), "\n";

        return 0;
    }
}
"#;

    assert_eq!(
        printed(&[("Main.php", source)])?,
        "10,8,7z,1 8[4]
deeper 7\n"
    );

    Ok(())
}

#[test]
fn a_loop_by_reference_writes_an_objects_properties() -> Result<(), Box<dyn std::error::Error>> {
    let source = r#"<?php
final class Main
{
    /** @return list<int> */
    private static function made(): array
    {
        return [1, 2];
    }

    public static function run(): int
    {
        $held = json_decode('{"a": 1, "b": {"c": 2}, "d": [1]}');
        foreach ($held as $name => &$part) {
            if (is_object($part)) {
                foreach ($part as &$inner) {
                    $inner *= 10;
                }
                unset($inner);
            } elseif ($name === 'a') {
                $part = 5;
            } else {
                $part[] = 2;
            }
        }
        unset($part);
        echo json_encode($held), "\n";
        foreach (self::made() as &$one) {
            $one++;
            echo $one, ' ';
        }
        echo "\n";

        return 0;
    }
}
"#;
    let expected = r#"{"a":5,"b":{"c":20},"d":[1,2]}
2 3 
"#;

    assert_eq!(printed(&[("Main.php", source)])?, expected);

    Ok(())
}
