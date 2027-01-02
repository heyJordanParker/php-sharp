//! Runs `mago` on a project that mixes PHP# and PHP files.

use std::path::Path;
use std::process::Command;
use std::process::Output;

use mago_database::process;

#[path = "support/effect_classes.rs"]
mod effect_classes;

use effect_classes::EFFECT_CLASSES;

use crate::common::compiling::generation_file;
use crate::common::compiling::generation_file_with_code;
use crate::common::compiling::newest_generation;
use crate::common::compiling::release_library;
use crate::common::compiling::write_psr_interfaces;

const REPORT: &str = include_str!("fixtures/sharp/Report.sharp");

/// A PHP class whose property read on a possibly `null` value gets the analyzer's `?->` fix.
const BOX: &str = "<?php\n\ndeclare(strict_types=1);\n\nnamespace Lib;\n\nfinal class Box\n{\n    public int $value = 0;\n\n    public static function maybe(): ?self\n    {\n        return null;\n    }\n}\n";

/// A PHP file the linter reports for its missing `declare(strict_types=1);` and the formatter rewrites.
const MESSY: &str = "<?php\n\nnamespace Lib;\n\nfunction  one( ): int {return 1;}\n";

fn valid_report() -> String {
    REPORT.replace("let label = \"one\";", "let label = 1;")
}

fn workspace(report: &str) -> tempfile::TempDir {
    let directory = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(directory.path().join("src/Demo")).unwrap();
    std::fs::create_dir_all(directory.path().join("src/Lib")).unwrap();
    std::fs::write(
        directory.path().join("composer.json"),
        "{\"type\": \"library\", \"require\": {\"php\": \"^8.4\"}, \"autoload\": {\"classmap\": [\"src/\"]}}\n",
    )
    .unwrap();
    std::fs::write(directory.path().join("src/Lib/Calc.php"), include_str!("fixtures/sharp/Calc.php")).unwrap();
    std::fs::write(directory.path().join("src/Demo/Report.sharp"), report).unwrap();
    directory
}

fn run(workspace: &Path, command: &str, arguments: &[&str]) -> Output {
    process::output(
        Command::new(env!("CARGO_BIN_EXE_sharp"))
            .args(["--no-version-check", "--colors", "never"])
            .args(command.split(' '))
            .args(arguments)
            .env("MAGO_LOG", "info")
            .current_dir(workspace),
    )
    .unwrap()
}

fn report(workspace: &Path) -> String {
    std::fs::read_to_string(workspace.join("src/Demo/Report.sharp")).unwrap()
}

#[test]
fn analyze_reports_only_the_scope_error_for_a_local_used_after_its_block_closes() {
    let directory = workspace(
        "namespace Demo;\n\nclass Report\n{\n    public static int total()\n    {\n        {\n            let inner = 1;\n        }\n        return inner;\n    }\n}\n",
    );

    let output = run(directory.path(), "build", &["--reporting-format", "emacs"]);
    let stdout = String::from_utf8_lossy(&output.stdout);

    let errors: Vec<&str> = stdout.lines().filter(|line| line.starts_with("src/Demo/Report.sharp:")).collect();
    assert_eq!(errors.len(), 1, "{stdout}");
    assert!(errors[0].starts_with("src/Demo/Report.sharp:10:16:error"), "{stdout}");
}

/// A parse error stops a PHP# file from running, as a semantic error does, so an analyzer issue on its line adds
/// nothing: a constructor that writes `: base(row)` or `: parent(row)` gets the parser's rule, and not a missing
/// `: super(…)` too.
#[test]
fn analyze_reports_only_the_parse_error_on_its_line() {
    let directory =
        workspace("namespace Demo;\n\nclass Report : Base\n{\n    public Report(int row) : base(row) { }\n}\n");
    write(
        directory.path(),
        "src/Demo/Base.sharp",
        "namespace Demo;\n\nclass Base\n{\n    public Base(int row) { }\n}\n",
    );
    write(
        directory.path(),
        "src/Demo/Total.sharp",
        "namespace Demo;\n\nclass Total : Base\n{\n    public Total(int row) : parent(row) { }\n}\n",
    );

    let output = run(directory.path(), "build", &["--reporting-format", "emacs"]);
    let stdout = String::from_utf8_lossy(&output.stdout);

    assert_eq!(
        [issues_in(&stdout, "src/Demo/Report.sharp"), issues_in(&stdout, "src/Demo/Total.sharp")],
        [["5:28 parse"], ["5:27 parse"]],
        "{stdout}"
    );
}

/// The issues `sharp build --reporting-format emacs` printed for `file`, as `line:column code`.
fn issues_in(stdout: &str, file: &str) -> Vec<String> {
    stdout
        .lines()
        .filter_map(|line| line.strip_prefix(file)?.strip_prefix(':'))
        .map(|line| {
            let mut parts = line.splitn(3, ':');
            let (row, column, rest) = (parts.next().unwrap(), parts.next().unwrap(), parts.next().unwrap());
            let code = rest.split_once(" - ").map_or("", |(_, rest)| rest.split(':').next().unwrap());

            format!("{row}:{column} {code}")
        })
        .collect()
}

/// Spec section 5: too wide is a compile error in an application, on a `public` member of a PHP# class that nothing
/// outside its namespace and the namespaces below it uses, across every file of the project: one its own class, a class
/// of its namespace or of one below it uses, and one nothing uses. A member used from another namespace, an interface
/// member and its implementation, the members of an `internal` class, and plain PHP get none. The check runs only in a
/// project, a package whose `composer.json` does not say `"type": "library"`, because a library's uses are in the
/// projects that install it.
#[test]
fn analyze_refuses_a_public_member_nothing_outside_its_namespace_uses() {
    let directory = workspace(&valid_report());
    write(
        directory.path(),
        "composer.json",
        r#"{"name": "acme/shop", "type": "project", "autoload": {"classmap": ["src/", "app/"]}}"#,
    );
    std::fs::create_dir_all(directory.path().join("app/Demo")).unwrap();
    std::fs::rename(directory.path().join("src/Demo/Report.sharp"), directory.path().join("app/Demo/Report.sharp"))
        .unwrap();
    let cart = "namespace App.Shop;\n\npublic class Cart : Priced\n{\n    public const int LIMIT = 3;\n\n    public const int FLOOR = 0;\n\n    public int items => 0;\n\n    public int total() => this.count();\n\n    public int count() => 1;\n\n    public int size() => 2;\n\n    public int spare() => 3;\n\n    public int price() => this.size();\n\n    public int tax() => 4;\n}\n";
    write(directory.path(), "app/Shop/Cart.sharp", cart);
    write(
        directory.path(),
        "app/Shop/Priced.sharp",
        "namespace App.Shop;\n\ninternal interface Priced\n{\n    int price();\n}\n",
    );
    write(
        directory.path(),
        "app/Shop/Till.sharp",
        "namespace App.Shop;\n\nclass Till\n{\n    public int charge(Cart cart) => cart.tax();\n}\n",
    );
    write(
        directory.path(),
        "app/Shop/Orders/Line.sharp",
        "namespace App.Shop.Orders;\n\nimport App.Shop.Cart;\n\nclass Line\n{\n    public int price(Cart cart) => cart.size() + cart.price();\n}\n",
    );
    write(
        directory.path(),
        "app/Web/Page.sharp",
        "namespace App.Web;\n\nimport App.Shop.Cart;\n\nclass Page\n{\n    public int show(Cart cart) => cart.total() + Cart.LIMIT;\n}\n",
    );
    write(
        directory.path(),
        "app/Shop/Basket.php",
        "<?php\n\nnamespace App\\Shop;\n\nfinal class Basket\n{\n    public function total(): int\n    {\n        return $this->count();\n    }\n\n    public function count(): int\n    {\n        return 1;\n    }\n}\n",
    );

    let output = run(directory.path(), "build", &["--reporting-format", "emacs"]);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let too_wide = |file: &str| -> Vec<String> {
        let mut issues: Vec<String> =
            issues_in(&stdout, file).into_iter().filter(|issue| issue.ends_with(" too-wide-member")).collect();
        issues.sort();
        issues
    };

    assert_eq!(
        too_wide("app/Shop/Cart.sharp"),
        [
            "13:16 too-wide-member",
            "15:16 too-wide-member",
            "17:16 too-wide-member",
            "21:16 too-wide-member",
            "7:22 too-wide-member",
            "9:16 too-wide-member",
        ],
        "{stdout}"
    );
    assert!(
        stdout.contains("app/Shop/Cart.sharp:13:16:error - too-wide-member: `Cart.count` is public, and nothing outside `Cart` uses it."),
        "{stdout}"
    );
    for file in [
        "app/Shop/Priced.sharp",
        "app/Shop/Till.sharp",
        "app/Shop/Orders/Line.sharp",
        "app/Web/Page.sharp",
        "app/Shop/Basket.php",
        "app/Demo/Report.sharp",
    ] {
        assert_eq!(too_wide(file), Vec::<String>::new(), "{file}: {stdout}");
    }

    write(directory.path(), "composer.json", "{\n    \"name\": \"acme/shop\",\n    \"type\": \"library\"\n}\n");
    let library = run(directory.path(), "build", &["--reporting-format", "emacs"]);
    let library = String::from_utf8_lossy(&library.stdout);
    assert!(!library.contains("too-wide-member"), "{library}");
}

/// Spec sections 10, 12 and 18: a member the compiler gives a type, such as a backed struct's `value` and `parse`, is
/// nobody's to narrow, so a project that uses the type and none of those members builds.
#[test]
fn a_build_asks_nothing_of_the_members_the_compiler_gives_a_type() {
    let directory = tempfile::tempdir().expect("temporary workspace");
    let mut new = Command::new(env!("CARGO_BIN_EXE_sharp"));
    new.args(["--no-version-check", "new", "web", "shop"]).current_dir(directory.path());
    assert!(process::status(&mut new).expect("sharp runs").success());
    let root = directory.path().join("shop");
    let cents = "public struct Cents : int\n{\n    public int twice() => this.value * 2;\n}\n";
    let label = "public struct Label : string\n{\n    public string text() => this.value;\n}\n";
    let ratio = "public struct Ratio : float\n{\n    public float half() => this.value / 2.0;\n}\n";
    let flag = "public struct Flag : bool\n{\n    public bool negated() => !this.value;\n}\n";
    let size = "public enum Size\n{\n    case Small;\n    case Large;\n}\n";
    let bag = "public class Bag : Iterable<int>\n{\n    public Iterable<int> elements() => [1, 2];\n}\n";
    let types = [("Cents", cents), ("Label", label), ("Ratio", ratio), ("Flag", flag), ("Size", size), ("Bag", bag)];
    for (name, declaration) in types {
        write(&root, &format!("app/Shop/{name}.sharp"), &format!("namespace App.Shop;\n\n{declaration}"));
    }
    let imports: String = types.iter().map(|(name, _)| format!("import App.Shop.{name};\n")).collect();
    let title = "static class Report\n{\n    internal static string title(Size size)\n    {\n        let sum = new Cents(7).twice();\n        for (const n of new Bag().elements()) { sum += n; }\n        if (sum > 3 || size == Size.Large || new Flag(true).negated() || new Ratio(1.5).half() > 1.0) {\n            return \"shop\";\n        }\n\n        return new Label(\"shop\").text();\n    }\n}\n";
    write(&root, "app/Home/Report.sharp", &format!("namespace App.Home;\n\n{imports}\n{title}"));
    let routes = std::fs::read_to_string(root.join("app/Home/HomeRoutes.sharp")).expect("the routes");
    let routes = routes
        .replace("title: \"shop\"", "title: Report.title(Size.Small)")
        .replace("import Sharp.Net.HttpContext;", "import App.Shop.Size;\nimport Sharp.Net.HttpContext;");
    write(&root, "app/Home/HomeRoutes.sharp", &routes);

    let output = run(&root, "build", &["--reporting-format", "emacs"]);

    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{stdout}{}", String::from_utf8_lossy(&output.stderr));
}

/// Spec sections 2, 12, 18 and 19: a loop, a lazy operation, a `using` local, a template and a collection call members
/// of a type that the code writes no call of, so the type builds, and `sharp show` lists each line that calls one.
#[test]
fn a_call_the_language_makes_is_a_use_of_the_member_it_runs() {
    let directory = tempfile::tempdir().expect("temporary workspace");
    let mut new = Command::new(env!("CARGO_BIN_EXE_sharp"));
    new.args(["--no-version-check", "new", "web", "shop"]).current_dir(directory.path());
    assert!(process::status(&mut new).expect("sharp runs").success());
    let root = directory.path().join("shop");
    let numbers = " : Iterable<int>\n{\n    public Iterable<int> elements() => [1, 2];\n}\n";
    let lease = "public class Lease : Disposable\n{\n    public void dispose() { }\n}\n";
    let sku = "public class Sku\n{\n    public string toString() => \"sku\";\n}\n";
    let price = "public class Price\n{\n    public static bool operator ==(Price a, Price b) => true;\n    public static int operator <=>(Price a, Price b) => 0;\n    public int hash() => 1;\n}\n";
    for (name, declaration) in [
        ("Bag", format!("public class Bag{numbers}")),
        ("Crate", format!("public class Crate{numbers}")),
        ("Shelf", format!("public class Shelf{numbers}")),
        ("Lease", lease.to_owned()),
        ("Sku", sku.to_owned()),
        ("Price", price.to_owned()),
    ] {
        write(&root, &format!("app/Shop/{name}.sharp"), &format!("namespace App.Shop;\n\n{declaration}"));
    }
    let imports: String = ["Bag", "Crate", "Lease", "Price", "Shelf", "Sku"]
        .iter()
        .map(|name| format!("import App.Shop.{name};\n"))
        .collect();
    let report = "static class Report\n{\n    private static int count(Iterable<int> numbers) => numbers.toList().count();\n\n    internal static string title()\n    {\n        let sum = Report.count(new Shelf());\n        for (const n of new Bag()) { sum += n; }\n        sum += new Crate().toList().count();\n        using lease = new Lease();\n        const prices = [new Price()];\n        const stock = new Map<Price, int>();\n        stock[new Price()] = sum;\n        if (prices.contains(new Price()) && prices.sortedBy(p => p).count() > stock.count()) {\n            return `${new Sku()}`;\n        }\n\n        return \"shop\";\n    }\n}\n";
    write(&root, "app/Home/Report.sharp", &format!("namespace App.Home;\n\n{imports}\n{report}"));
    let routes = std::fs::read_to_string(root.join("app/Home/HomeRoutes.sharp")).expect("the routes");
    write(&root, "app/Home/HomeRoutes.sharp", &routes.replace("title: \"shop\"", "title: Report.title()"));

    let output = run(&root, "build", &["--reporting-format", "emacs"]);

    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{stdout}{}", String::from_utf8_lossy(&output.stderr));
    for (member, line) in [
        ("Bag.elements", "for (const n of new Bag()) { sum += n; }"),
        ("Crate.elements", "sum += new Crate().toList().count();"),
        ("Lease.dispose", "using lease = new Lease();"),
        ("Sku.toString", "return `${new Sku()}`;"),
    ] {
        let shown = run(&root, "show", &[member]);
        let shown = String::from_utf8_lossy(&shown.stdout);
        assert!(shown.contains("1 use") && shown.contains(line), "{member}: {shown}");
    }
}

/// Spec section 5: a plain PHP attribute class a Composer package installs, marked `#[\Sharp\DynamicallyAccessed]`,
/// says its framework reaches the member it marks, as one in the project does, so its `[Listen]` method counts as used.
#[test]
fn analyze_skips_a_member_whose_vendored_attribute_is_dynamically_accessed() {
    let hooks = "namespace App.Payments;\n\nimport Acme.Events.Listen;\n\npublic class Hooks\n{\n    [Listen]\n    public void paid() { }\n\n    public void settled() { }\n}\n";
    let directory = compiled_library_workspace("namespace App;\n\nclass Page\n{\n}\n");
    write(directory.path(), "composer.json", "{\n    \"name\": \"acme/shop\",\n    \"type\": \"project\"\n}\n");
    std::fs::create_dir_all(directory.path().join("app/App")).unwrap();
    std::fs::rename(directory.path().join("src/App/Page.sharp"), directory.path().join("app/App/Page.sharp")).unwrap();
    write(
        directory.path(),
        "composer.json",
        r#"{"name": "acme/shop", "type": "project", "autoload": {"classmap": ["src/", "app/"]}}"#,
    );
    write(
        &directory.path().join("vendor/heyjordanparker/php-sharp-composer"),
        "library/Sharp/DynamicallyAccessed.sharp",
        include_str!("../../composer/library/Sharp/DynamicallyAccessed.sharp"),
    );
    write(directory.path(), "vendor/acme/events/composer.json", "{\n    \"name\": \"acme/events\"\n}\n");
    write(
        directory.path(),
        "vendor/acme/events/src/Listen.php",
        "<?php\n\nnamespace Acme\\Events;\n\n#[\\Attribute(\\Attribute::TARGET_METHOD)]\n#[\\Sharp\\DynamicallyAccessed]\nfinal class Listen\n{\n}\n",
    );
    write(directory.path(), "app/Payments/Hooks.sharp", hooks);

    let output = run(directory.path(), "build", &["--reporting-format", "emacs"]);
    let stdout = String::from_utf8_lossy(&output.stdout);

    assert_eq!(issues_in(&stdout, "app/Payments/Hooks.sharp"), ["10:17 too-wide-member"], "{stdout}");
}

/// A semantic error stops a PHP# file from running, so the analyzer issues its refused code causes add nothing:
/// each refused line shows its refusal alone, and a PHP file keeps every issue.
#[test]
fn analyze_reports_only_the_refusal_on_each_refused_line() {
    let directory = workspace(
        "namespace Demo;\n\nclass Report\n{\n    public const int LIMIT = __Foo__.y;\n\n    public void host()\n    {\n        const host = _SERVER[\"HTTP_HOST\"];\n    }\n\n    public void count()\n    {\n        _GET[\"n\"]++;\n    }\n\n    public void fallback(string host = _SERVER[\"x\"])\n    {\n    }\n\n    public void code()\n    {\n        Report.stop(_SERVER[\"code\"]);\n    }\n\n    public void file()\n    {\n        Report.stop(__FILE__);\n    }\n\n    public void call()\n    {\n        _SERVER.read();\n    }\n\n    public void rows(int row)\n    {\n        const data = (array)row;\n    }\n\n    public void names()\n    {\n        const all = GLOBALS;\n        const env = _ENV;\n        const magic = __Something__;\n        const dollar = $_SERVER[\"HTTP_HOST\"];\n        const member = _SERVER.x;\n        __Foo__.bar();\n    }\n\n    public void wrapped()\n    {\n        Report.stop(\n            _SERVER[\"code\"]\n        );\n    }\n\n    public static void stop(Any? code)\n    {\n    }\n}\n",
    );
    std::fs::write(
        directory.path().join("src/Demo/Twin.php"),
        "<?php\n\nnamespace Demo;\n\nclass Twin\n{\n    public const int LIMIT = __Foo__::y;\n\n    public function read(): void\n    {\n        $host = _SERVER[\"HTTP_HOST\"];\n        $all = GLOBALS;\n        $env = _ENV;\n        $magic = __Something__;\n        $dollar = $_SERVER[\"HTTP_HOST\"];\n        $member = _SERVER::x;\n        _SERVER::read();\n        __Foo__::bar();\n    }\n\n    public function reason(string $reason): void\n    {\n        exit($reason);\n    }\n}\n",
    )
    .unwrap();

    let output = run(directory.path(), "build", &["--reporting-format", "emacs"]);
    let stdout = String::from_utf8_lossy(&output.stdout);

    assert_eq!(
        issues_in(&stdout, "src/Demo/Report.sharp"),
        [
            "5:30 parse",
            "9:22 parse",
            "14:9 parse",
            "17:40 parse",
            "23:21 parse",
            "28:21 parse",
            "33:9 parse",
            "38:22 parse",
            "43:21 parse",
            "44:21 parse",
            "45:23 parse",
            "46:24 parse",
            "47:24 parse",
            "48:9 parse",
            "54:13 parse",
        ],
        "{stdout}"
    );
    assert_eq!(
        issues_in(&stdout, "src/Demo/Twin.php"),
        [
            "7:30 non-existent-class-like",
            "11:17 non-existent-constant",
            "11:9 mixed-assignment",
            "12:16 non-existent-constant",
            "12:9 mixed-assignment",
            "13:16 non-existent-constant",
            "13:9 mixed-assignment",
            "14:18 non-existent-constant",
            "14:9 mixed-assignment",
            "16:19 non-existent-class-like",
            "16:9 impossible-assignment",
            "17:18 non-existent-method",
            "18:18 non-existent-method",
        ],
        "{stdout}"
    );
}

/// A bare call never reaches a member, so the analyzer names the member to write when no function of that name exists.
/// On a line that holds a refusal, the refusal shows alone.
#[test]
fn analyze_names_the_member_a_bare_call_meant_on_a_line_without_a_refusal() {
    let directory = workspace(
        "namespace Demo;\n\nclass Report\n{\n    public static int total() => 1;\n\n    public static int run() => total();\n\n    public static int line() => total(__LINE__);\n}\n",
    );

    let output = run(directory.path(), "build", &["--reporting-format", "emacs"]);
    let stdout = String::from_utf8_lossy(&output.stdout);

    assert_eq!(issues_in(&stdout, "src/Demo/Report.sharp"), ["9:39 parse", "7:32 non-existent-function"], "{stdout}");
    assert!(
        stdout.contains(
            "Write `Report.total()`: a static method reaches the members of its class through the class name."
        ),
        "{stdout}"
    );
}

/// A PHP sum and call chain 1,000 levels deep overflowed the stack of a debug `sharp build`, and a PHP# sum 100,000
/// levels deep overflowed any build. Now the PHP file analyzes, and the PHP# file gets its nesting error.
#[test]
fn analyze_finishes_on_deeply_nested_files() {
    let directory = workspace(REPORT);
    let sum = |terms: usize| vec!["value"; terms];
    std::fs::write(
        directory.path().join("src/Lib/Deep.php"),
        format!(
            "<?php\n\nnamespace Lib;\n\nfinal class Deep\n{{\n    public function sum(int $value): int\n    {{\n        return ${};\n    }}\n\n    public function chain(): self\n    {{\n        return $this{};\n    }}\n}}\n",
            sum(1_000).join(" + $"),
            "->chain()".repeat(1_000)
        ),
    )
    .unwrap();
    std::fs::write(
        directory.path().join("src/Demo/Deep.sharp"),
        format!(
            "namespace Demo;\n\nclass Deep\n{{\n    public int sum(int value)\n    {{\n        return {};\n    }}\n}}\n",
            sum(100_000).join(" + ")
        ),
    )
    .unwrap();

    let output = run(directory.path(), "build", &["--reporting-format", "emacs"]);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);

    assert_eq!(output.status.code(), Some(1), "{stdout}{stderr}");
    assert!(stdout.lines().any(|line| line.starts_with("src/Demo/Deep.sharp:7:16:error - parse:")), "{stdout}{stderr}");
    assert!(!stdout.lines().any(|line| line.starts_with("src/Lib/Deep.php:")), "{stdout}{stderr}");
}

#[test]
fn format_fixes_php_files_beside_a_valid_sharp_file() {
    let directory = workspace(&valid_report());
    let reader = "<?php\n\ndeclare(strict_types=1);\n\nnamespace Lib;\n\nfunction read(): ?int\n{\n    $box = Box::maybe();\n    return $box->value;\n}\n";
    std::fs::write(directory.path().join("src/Lib/Box.php"), BOX).unwrap();
    std::fs::write(directory.path().join("src/Lib/read.php"), reader).unwrap();

    let output = run(directory.path(), "format", &[]);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);

    assert!(!stderr.contains("does not support PHP# files yet"), "{stdout}{stderr}");
    assert_eq!(
        std::fs::read_to_string(directory.path().join("src/Lib/read.php")).unwrap(),
        reader.replace("$box->value", "$box?->value"),
        "{stdout}{stderr}"
    );
}

/// The parts of psr/log a logger's call reaches: `NullLogger`, whose `info` its parent takes from `LoggerTrait`.
const PSR_LOG: [(&str, &str); 6] = [
    ("vendor/psr/log/composer.json", "{\n    \"name\": \"psr/log\"\n}\n"),
    (
        "vendor/psr/log/src/LogLevel.php",
        "<?php\n\nnamespace Psr\\Log;\n\nclass LogLevel\n{\n    const INFO = 'info';\n}\n",
    ),
    (
        "vendor/psr/log/src/LoggerInterface.php",
        "<?php\n\nnamespace Psr\\Log;\n\ninterface LoggerInterface\n{\n    public function info(string|\\Stringable $message, array $context = []): void;\n\n    public function log($level, string|\\Stringable $message, array $context = []): void;\n}\n",
    ),
    (
        "vendor/psr/log/src/LoggerTrait.php",
        "<?php\n\nnamespace Psr\\Log;\n\ntrait LoggerTrait\n{\n    public function info(string|\\Stringable $message, array $context = []): void\n    {\n        $this->log(LogLevel::INFO, $message, $context);\n    }\n\n    abstract public function log($level, string|\\Stringable $message, array $context = []): void;\n}\n",
    ),
    (
        "vendor/psr/log/src/AbstractLogger.php",
        "<?php\n\nnamespace Psr\\Log;\n\nabstract class AbstractLogger implements LoggerInterface\n{\n    use LoggerTrait;\n}\n",
    ),
    (
        "vendor/psr/log/src/NullLogger.php",
        "<?php\n\nnamespace Psr\\Log;\n\nclass NullLogger extends AbstractLogger\n{\n    public function log($level, string|\\Stringable $message, array $context = []): void\n    {\n    }\n}\n",
    ),
];

/// A library whose `App\` PSR-4 folder is `app/`, holding a PHP# class that logs through psr/log's `NullLogger`, which
/// no `extern` line declares.
fn logging_workspace() -> tempfile::TempDir {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    write(
        root,
        "composer.json",
        "{\n    \"type\": \"library\",\n    \"autoload\": {\n        \"psr-4\": {\n            \"App\\\\\": \"app/\"\n        }\n    }\n}\n",
    );
    write(
        root,
        "app/Shop/Audit.sharp",
        "namespace App.Shop;\n\nimport Psr.Log.NullLogger;\n\npublic class Audit\n{\n    public static void record()\n    {\n        const logger = new NullLogger();\n        logger.info(\"recorded\");\n    }\n}\n",
    );
    for (name, contents) in PSR_LOG {
        write(root, name, contents);
    }
    directory
}

/// What `output` printed, standard output then standard error.
fn printed(output: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr))
}

/// What `sharp format` did to [`logging_workspace`] with `declarations` as its `app/Stubs/Externs.sharp`, or with no such
/// file.
struct FixedDeclarations {
    /// The declarations file's text after the fix.
    text: String,
    /// Whether `sharp format` succeeded.
    fixed: bool,
    /// Whether `sharp build` then succeeded.
    compiles: bool,
    /// What the two commands printed.
    printed: String,
}

/// Runs `sharp format` on [`logging_workspace`] with `declarations` as its declarations file, then
/// `sharp build`.
fn fix_declarations(declarations: Option<&str>) -> FixedDeclarations {
    let directory = logging_workspace();
    let root = directory.path();
    if let Some(declarations) = declarations {
        write(root, "app/Stubs/Externs.sharp", declarations);
    }

    let fixed = run(root, "format", &[]);
    let compiled = run(root, "build", &[]);

    FixedDeclarations {
        text: std::fs::read_to_string(root.join("app/Stubs/Externs.sharp")).unwrap_or_default(),
        fixed: fixed.status.success(),
        compiles: compiled.status.success(),
        printed: printed(&fixed) + &printed(&compiled),
    }
}

/// `sharp format` writes the `extern` line of each class a `missing-extern` refusal names, with its import, into the
/// first PSR-4 folder's declarations file, which it creates, and the project then compiles.
#[test]
fn fix_writes_the_missing_extern_lines_into_a_new_declarations_file() {
    let FixedDeclarations { text, fixed, compiles, printed } = fix_declarations(None);

    assert_eq!(
        text,
        "namespace App.Stubs;\n\nimport Psr.Log.LoggerTrait;\nimport Psr.Log.NullLogger;\n\nextern LoggerTrait uses any;\nextern NullLogger uses any;\n",
        "{printed}"
    );
    assert!(fixed, "{printed}");
    assert!(compiles, "{printed}");
}

/// `sharp format` adds the missing `extern` lines to a declarations file that exists, among the lines it holds, which stay.
#[test]
fn fix_adds_the_missing_extern_lines_to_the_declarations_file() {
    let FixedDeclarations { text, compiles, printed, .. } =
        fix_declarations(Some("namespace App.Stubs;\n\nimport Psr.Log.LogLevel;\n\nextern LogLevel uses none;\n"));

    assert_eq!(
        text,
        "namespace App.Stubs;\n\nimport Psr.Log.LogLevel;\nimport Psr.Log.LoggerTrait;\nimport Psr.Log.NullLogger;\n\nextern LogLevel uses none;\nextern LoggerTrait uses any;\nextern NullLogger uses any;\n",
        "{printed}"
    );
    assert!(compiles, "{printed}");
}

/// The `composer.json` of the standard library's package.
const LIBRARY_PACKAGE: &str = "{\"name\": \"heyjordanparker/php-sharp-composer\", \"autoload\": {\"psr-4\": {\"Sharp\\\\\": \"library/Sharp/\"}}}\n";

/// The `composer.json` of a workspace whose test is about something other than spec section 5's strict rules, which run
/// on every package that does not say it is a library.
const LIBRARY: &str = "{\"type\": \"library\"}\n";

fn write(root: &Path, name: &str, contents: &str) {
    let path = root.join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, contents).unwrap();
}

/// Spec section 20.2: `sharp debug machine` prints a machine's graph as a Mermaid state diagram, each arrow named by the entry
/// point or the move that makes it, and each `final` case leading to the end. A name no machine has fails.
#[test]
fn machine_prints_a_machine_s_graph_as_a_mermaid_state_diagram() {
    let directory = tempfile::tempdir().unwrap();
    write(directory.path(), "composer.json", r#"{"type": "library", "autoload": {"classmap": ["src/"]}}"#);
    write(
        directory.path(),
        "src/Shop/OrderStatus.sharp",
        "namespace Shop;\n\npublic machine OrderStatus\n{\n    case Draft\n    {\n        public OrderStatus.Paid pay(int cents) => OrderStatus.Paid(cents);\n        public OrderStatus.Cancelled cancel() => OrderStatus.Cancelled;\n    }\n    case Paid(int cents)\n    {\n        public OrderStatus.Shipped ship() => OrderStatus.Shipped;\n    }\n    final case Shipped;\n    final case Cancelled;\n\n    public static OrderStatus.Draft open() => OrderStatus.Draft;\n}\n",
    );

    let output = run(directory.path(), "debug machine", &["Shop.OrderStatus"]);
    let missing = run(directory.path(), "debug machine", &["Shop.Order"]);

    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "stateDiagram-v2\n    [*] --> Draft: open()\n    Draft --> Paid: pay(cents)\n    Draft --> Cancelled: cancel()\n    Paid --> Shipped: ship()\n    Shipped --> [*]\n    Cancelled --> [*]\n"
    );
    assert!(!missing.status.success());
    assert!(
        String::from_utf8_lossy(&missing.stderr).contains("The project declares no machine named `Shop.Order`."),
        "{}",
        String::from_utf8_lossy(&missing.stderr)
    );
}

/// A project whose `app/Stubs/Libraries.sharp` declares four plain PHP methods, `Formatter.format` and `Ticker.tick`
/// `uses any`, `Reader.read` `uses Files` and `Validator.check` `uses none`, with the standard library's package in
/// `vendor/`, and `report` as `effects.json`, the report a test run wrote under `sharp.effect_report`.
fn effects_workspace(report: &str) -> tempfile::TempDir {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    write(root, "composer.json", LIBRARY);
    write(
        root,
        "app/Stubs/Libraries.sharp",
        "namespace App.Stubs;\n\nimport Acme.Formatter;\nimport Acme.Reader;\nimport Acme.Ticker;\nimport Acme.Validator;\n\nextern Formatter.format uses any;\nextern Reader.read uses Files;\nextern Ticker.tick uses any;\nextern Validator.check uses none;\n",
    );
    for (class, method) in [("Formatter", "format"), ("Reader", "read"), ("Ticker", "tick"), ("Validator", "check")] {
        write(
            root,
            &format!("app/Lib/{class}.php"),
            &format!(
                "<?php\n\nnamespace Acme;\n\nclass {class}\n{{\n    public function {method}(): void\n    {{\n    }}\n}}\n"
            ),
        );
    }
    write(root, "effects.json", report);
    directory
}

/// `sharp debug effects` reads the report of a test run, summed over the requests that wrote it, and checks each `extern`
/// line's `uses` against the built-ins its calls ran, each built-in's effect as the standard library's line gives
/// it: a line whose calls ran an effect it doesn't list fails, naming the line, the built-in and the effect, and a
/// `uses any` line gets the `uses` its calls needed.
#[test]
fn effects_refuses_a_line_whose_calls_ran_an_effect_it_does_not_list_and_suggests_the_uses_a_uses_any_line_needs() {
    let directory = effects_workspace(concat!(
        "{\"Acme\\\\Formatter::format\": {\"calls\": 10, \"ran\": {\"strlen\": 10}}, \"Acme\\\\Validator::check\": {\"calls\": 2, \"ran\": {\"PDO::query\": 1, \"strlen\": 4}}}\n",
        "{\"Acme\\\\Formatter::format\": {\"calls\": 4, \"ran\": {}}, \"Acme\\\\Reader::read\": {\"calls\": 1, \"ran\": {\"file_get_contents\": 1}}, \"Acme\\\\Ticker::tick\": {\"calls\": 3, \"ran\": {\"time\": 3}}}\n",
    ));

    let output = run(directory.path(), "debug effects", &["effects.json"]);

    assert_eq!(output.status.code(), Some(1), "{}", String::from_utf8_lossy(&output.stderr));
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        concat!(
            "help: `Formatter.format` is declared `uses any`, and used nothing in 14 calls: declare it `uses none`.\n",
            "help: `Ticker.tick` is declared `uses any`, and used Clock in 3 calls: declare it `uses Clock`.\n",
            "error: `Validator.check` is declared `uses none` (app/Stubs/Libraries.sharp:11), but it ran PDO::query, which has the effect Database.\n",
        )
    );
}

/// A report whose calls ran only what their lines list passes with nothing to say, and a report that can't be read
/// fails, naming it.
#[test]
fn effects_passes_a_report_whose_lines_list_every_effect_their_calls_ran() {
    let directory = effects_workspace(
        "{\"Acme\\\\Reader::read\": {\"calls\": 2, \"ran\": {\"file_get_contents\": 2, \"strlen\": 1}}}\n",
    );

    let output = run(directory.path(), "debug effects", &["effects.json"]);
    let missing = run(directory.path(), "debug effects", &["missing.json"]);

    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert_eq!(String::from_utf8_lossy(&output.stdout), "");
    assert!(!missing.status.success());
    assert!(
        String::from_utf8_lossy(&missing.stderr).contains("Can't read the effect report `missing.json`:"),
        "{}",
        String::from_utf8_lossy(&missing.stderr)
    );
}

/// Installs the standard library [`write_library`] writes in `vendor/` of the project at `root`, compiled in its package
/// as PHP# compiles the library at its release, so the project's compile reads its compiled files and codex.
fn install_library(root: &Path) {
    let package = root.join("vendor/heyjordanparker/php-sharp-composer");
    write_library(&package);
    write_psr_interfaces(&package);
    let output = run(&package, "build", &[]);
    assert!(
        output.status.success(),
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

/// The standard library's package under `root`: its `composer.json` and every `.sharp` file of its library.
fn write_library(root: &Path) {
    write(root, "composer.json", LIBRARY_PACKAGE);
    for (path, source) in EFFECT_CLASSES.iter() {
        write(root, path.strip_prefix("vendor/heyjordanparker/php-sharp-composer/").unwrap(), source);
    }
}

/// A library of `src/App/Page.sharp`.
fn library_workspace(page: &str) -> tempfile::TempDir {
    workspace_with_library(page, |_| {})
}

/// [`library_workspace`], with the package [`install_library`] compiles in place, for a test of the package's own
/// compile.
fn compiled_library_workspace(page: &str) -> tempfile::TempDir {
    workspace_with_library(page, install_library)
}

/// A library whose `vendor/` holds the standard library's package as `install` puts it there, beside its
/// `src/App/Page.sharp`.
fn workspace_with_library(page: &str, install: fn(&Path)) -> tempfile::TempDir {
    let directory = tempfile::tempdir().unwrap();
    write(
        directory.path(),
        "composer.json",
        r#"{"name": "acme/app", "type": "library", "autoload": {"classmap": ["src/"]}}"#,
    );
    install(directory.path());
    write(directory.path(), "src/App/Page.sharp", page);
    directory
}

/// Every line `sharp build` reports in the project's `src/App/Page.sharp`.
fn page_errors(page: &str) -> Vec<String> {
    let directory = library_workspace(page);
    let output = run(directory.path(), "build", &["--reporting-format", "emacs"]);

    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter(|line| line.starts_with("src/App/Page.sharp:"))
        .map(str::to_owned)
        .collect()
}

/// Every line `sharp build` reports in the `.sharphtml` file `view` of a project that holds `Order.sharp`, the
/// `OrderRow.sharphtml` view of one order, and `view` beside them in `src/App/`.
fn view_errors(name: &str, view: &str) -> Vec<String> {
    view_errors_beside(&[], name, view)
}

/// [`view_errors`], with each view of `others`, its file's name and its text, beside them.
fn view_errors_beside(others: &[(&str, &str)], name: &str, view: &str) -> Vec<String> {
    let directory = library_workspace("namespace App;\n\npublic class Page\n{\n}\n");
    write(
        directory.path(),
        "src/App/Order.sharp",
        "namespace App;\n\npublic final class Order\n{\n    public Order(public string number { get; }) {}\n}\n",
    );
    write(
        directory.path(),
        "src/App/OrderRow.sharphtml",
        "@import App.Order;\n<tr><td>@this.order.number</td></tr>\n\n@code {\n    [Parameter] public Order order { get; init; }\n}\n",
    );
    for (name, view) in others.iter().chain([&(name, view)]) {
        write(directory.path(), &format!("src/App/{name}"), view);
    }
    let output = run(directory.path(), "build", &["--reporting-format", "emacs"]);

    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter(|line| line.starts_with(&format!("src/App/{name}:")))
        .map(str::to_owned)
        .collect()
}

/// A project that holds three views: `OrderRow.sharphtml`, which names `Order` of its own namespace bare;
/// `Badge.sharphtml`, which `Shelf.sharp` beside it names bare; and `OrderPage.sharphtml`, which imports `Order` and
/// `OrderRow` from their namespace, as `Receipt.sharp` does.
fn view_workspace() -> tempfile::TempDir {
    let directory = library_workspace("namespace App;\n\npublic class Page\n{\n}\n");
    // A view takes its namespace from its PSR-4 folder, which `move` also moves it between.
    for (path, code) in [
        ("composer.json", r#"{"name": "acme/app", "type": "library", "autoload": {"psr-4": {"App\\": "src/App/"}}}"#),
        (
            "src/App/Shop/Order.sharp",
            "namespace App.Shop;\n\npublic final class Order\n{\n    public Order(public string number { get; }) {}\n}\n",
        ),
        (
            "src/App/Shop/OrderRow.sharphtml",
            "<tr><td>@this.order.number</td></tr>\n\n@code {\n    [Parameter] public Order order { get; init; }\n}\n",
        ),
        ("src/App/Shop/Badge.sharphtml", "<b>New</b>\n"),
        (
            "src/App/Shop/Shelf.sharp",
            "namespace App.Shop;\n\npublic class Shelf\n{\n    public Badge badge() => new Badge();\n}\n",
        ),
        (
            "src/App/Sales/Receipt.sharp",
            "namespace App.Sales;\n\nimport App.Shop.Order;\nimport App.Shop.OrderRow;\n\npublic class Receipt\n{\n    public OrderRow row(Order order) => new OrderRow(order);\n}\n",
        ),
        (
            "src/App/Sales/OrderPage.sharphtml",
            "@import App.Shop.Order;\n@import App.Shop.OrderRow;\n<table><OrderRow order=@this.order /></table>\n\n@code {\n    [Parameter] public Order order { get; init; }\n}\n",
        ),
    ] {
        write(directory.path(), path, code);
    }
    analyzes_clean(directory.path());

    directory
}

/// Runs `sharp move name target` in a fresh [`view_workspace`], which builds after it, and gives that project.
#[test]
fn rename_takes_the_new_name_where_a_view_writes_the_old_one() {
    let project = view_workspace();
    let output = run(project.path(), "rename", &["Order.number", "code"]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));

    let row = std::fs::read_to_string(project.path().join("src/App/Shop/OrderRow.sharphtml")).unwrap();
    assert!(row.contains("@this.order.code"), "{row}");
    analyzes_clean(project.path());
}

fn moved_view_workspace(name: &str, target: &str) -> tempfile::TempDir {
    let directory = view_workspace();
    let output = run(directory.path(), "move", &[name, target]);
    assert!(
        output.status.success(),
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    analyzes_clean(directory.path());

    directory
}

#[test]
fn move_moves_a_view_alone_and_imports_what_it_names_where_it_was() {
    let project = moved_view_workspace("App.Shop.OrderRow", "App.Shared");
    let read = |path: &str| std::fs::read_to_string(project.path().join(path)).unwrap();

    assert_eq!(
        read("src/App/Shared/OrderRow.sharphtml"),
        "@import App.Shop.Order;\n<tr><td>@this.order.number</td></tr>\n\n@code {\n    [Parameter] public Order order { get; init; }\n}\n"
    );
    assert!(read("src/App/Sales/Receipt.sharp").contains("\nimport App.Shared.OrderRow;\n"));
    assert!(
        read("src/App/Sales/OrderPage.sharphtml")
            .starts_with("@import App.Shop.Order;\n@import App.Shared.OrderRow;\n<table>")
    );
}

#[test]
fn move_imports_a_moved_view_into_a_class_that_stays() {
    let project = moved_view_workspace("App.Shop.Badge", "App.Shared");

    let shelf = std::fs::read_to_string(project.path().join("src/App/Shop/Shelf.sharp")).unwrap();
    assert!(shelf.contains("\nimport App.Shared.Badge;\n"), "{shelf}");
}

#[test]
fn move_moves_a_namespace_that_holds_a_view_and_a_class() {
    let project = moved_view_workspace("App.Shop", "App.Store");

    assert!(project.path().join("src/App/Store/OrderRow.sharphtml").exists());
    assert!(!project.path().join("src/App/Shop").exists());
    let page = std::fs::read_to_string(project.path().join("src/App/Sales/OrderPage.sharphtml")).unwrap();
    assert!(page.starts_with("@import App.Store.Order;\n@import App.Store.OrderRow;\n<table>"), "{page}");
}

#[test]
fn move_imports_a_moved_class_into_a_view_that_stays() {
    let project = moved_view_workspace("App.Shop.Order", "App.Billing");
    let read = |path: &str| std::fs::read_to_string(project.path().join(path)).unwrap();

    assert!(read("src/App/Shop/OrderRow.sharphtml").starts_with("@import App.Billing.Order;\n<tr>"));
    assert!(
        read("src/App/Sales/OrderPage.sharphtml")
            .starts_with("@import App.Billing.Order;\n@import App.Shop.OrderRow;\n<table>")
    );
}

/// Spec section 33: each mistake in a view is an error at the line and column of the `.sharphtml` file, naming what to
/// write.
#[test]
fn a_view_refuses_a_component_written_without_a_parameter_it_requires() {
    let errors = view_errors("Missing.sharphtml", "<table><OrderRow /></table>\n");

    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].starts_with("src/App/Missing.sharphtml:1:"), "{errors:?}");
    assert!(errors[0].contains("Too few arguments") && errors[0].contains("OrderRow"), "{errors:?}");
}

#[test]
fn a_view_refuses_a_parameter_given_a_value_of_another_type() {
    let errors = view_errors(
        "Wrong.sharphtml",
        "<table><OrderRow order=@this.title /></table>\n\n@code {\n    public string title => \"x\";\n}\n",
    );

    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].starts_with("src/App/Wrong.sharphtml:1:"), "{errors:?}");
    assert!(errors[0].contains("expected `Order`, but found `string`"), "{errors:?}");
}

#[test]
fn a_view_refuses_a_member_the_view_does_not_have() {
    let errors = view_errors("Total.sharphtml", "<p>@this.totl</p>\n\n@code {\n    public int total => 1;\n}\n");

    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].starts_with("src/App/Total.sharphtml:1:"), "{errors:?}");
    assert!(errors[0].contains("totl"), "{errors:?}");
}

#[test]
fn a_view_quotes_a_call_that_misses_await_as_the_author_wrote_it() {
    let errors = view_errors(
        "Paused.sharphtml",
        "<p>x</p>\n\n@code {\n    public void go()\n    {\n        this.pause();\n    }\n\n    public async void pause() {}\n}\n",
    );

    assert!(errors.iter().any(|error| error.contains("`this.pause()`")), "{errors:?}");
}

#[test]
fn a_view_refuses_to_print_a_value_that_is_not_text_and_says_to_format_it() {
    let errors = view_errors(
        "Created.sharphtml",
        "@import Sharp.Time.Date;\n<p>@this.createdAt</p>\n\n@code {\n    [Parameter] public Date createdAt { get; init; }\n}\n",
    );

    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].starts_with("src/App/Created.sharphtml:2:"), "{errors:?}");
    assert!(errors[0].contains("A view prints `string`, `int`, `float` or `Html`"), "{errors:?}");
}

#[test]
fn a_view_refuses_a_link_that_is_a_string_and_names_url_parse() {
    let errors =
        view_errors("Link.sharphtml", "<a href=@this.link>x</a>\n\n@code {\n    public string link => \"/x\";\n}\n");

    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].starts_with("src/App/Link.sharphtml:1:"), "{errors:?}");
    assert!(errors[0].contains("takes a `Url`"), "{errors:?}");
}

#[test]
fn a_view_refuses_a_link_whose_scheme_runs_script() {
    let errors = view_errors("Script.sharphtml", "<p>\n<a href=\"javascript:x()\">x</a>\n</p>\n");

    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].starts_with("src/App/Script.sharphtml:2:"), "{errors:?}");
    assert!(errors[0].contains("javascript:"), "{errors:?}");
}

#[test]
fn a_view_refuses_an_attribute_the_element_does_not_have() {
    let errors = view_errors("Colour.sharphtml", "<div colour=\"red\">x</div>\n");

    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].starts_with("src/App/Colour.sharphtml:1:"), "{errors:?}");
    assert!(errors[0].contains("no attribute `colour`"), "{errors:?}");
}

#[test]
fn a_view_refuses_raw_html_of_a_value_that_is_not_a_literal() {
    let errors = view_errors(
        "Raw.sharphtml",
        "<p>@Html.raw(this.comment)</p>\n\n@code {\n    public string comment => \"x\";\n}\n",
    );

    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].starts_with("src/App/Raw.sharphtml:1:"), "{errors:?}");
    assert!(errors[0].contains("takes a string literal"), "{errors:?}");
}

#[test]
fn a_view_refuses_an_element_closed_before_the_element_inside_it() {
    let errors = view_errors("List.sharphtml", "<ul><li>one</ul>\n");

    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].starts_with("src/App/List.sharphtml:1:"), "{errors:?}");
    assert!(errors[0].contains("`<li>` is not closed"), "{errors:?}");
}

/// Spec section 33: a handler runs in the browser, so it reaches what a browser has and nothing of the server's.
#[test]
fn a_view_takes_an_event_handler_that_changes_its_state() {
    let errors = view_errors(
        "Counter.sharphtml",
        "<button @onclick=@this.up>@this.count.value</button>\n<input @bind=@this.name />\n\n@code {\n    private State<int> count = State.of(0);\n    private State<string> name = State.of(\"\");\n\n    private void up() => this.count.update(n => n + 1);\n}\n",
    );

    assert_eq!(errors, Vec::<String>::new());
}

#[test]
fn a_view_refuses_an_event_handler_that_reaches_the_database() {
    let errors = view_errors(
        "Button.sharphtml",
        "@import Sharp.Data.Database;\n<button @onclick=@this.more>x</button>\n\n@code {\n    [Parameter] internal Database database { get; init; }\n\n    private async void more()\n    {\n        await this.database.execute(\"delete from orders\", []);\n    }\n}\n",
    );

    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].starts_with("src/App/Button.sharphtml:2:"), "{errors:?}");
    assert!(errors[0].contains("has the effect `Database`"), "{errors:?}");
}

#[test]
fn a_view_refuses_a_directive_it_does_not_have() {
    let errors = view_errors("Button.sharphtml", "<button @click=@this.more>x</button>\n");

    assert!(errors[0].starts_with("src/App/Button.sharphtml:1:"), "{errors:?}");
    assert!(errors[0].contains("`@click` is no directive: write `@on` and an event, as `@onclick`"), "{errors:?}");
}

#[test]
fn a_view_with_no_client_code_refuses_a_handler() {
    let errors = view_errors(
        "Button.sharphtml",
        "<button @onclick=@this.more>x</button>\n\n@code {\n    public const bool csr = false;\n\n    private void more() {}\n}\n",
    );

    assert!(errors[0].starts_with("src/App/Button.sharphtml:1:"), "{errors:?}");
    assert!(errors[0].contains("`csr = false` sends this page with no code, so `@onclick` never runs"), "{errors:?}");
}

#[test]
fn a_page_that_is_written_once_takes_no_parameter() {
    let view =
        |parameter: &str| format!("<p>x</p>\n\n@code {{\n    public const bool prerender = true;\n{parameter}}}\n");
    let errors = view_errors("Terms.sharphtml", &view("    [Parameter] public int year { get; init; }\n"));

    assert!(errors[0].starts_with("src/App/Terms.sharphtml:5:28:"), "{errors:?}");
    assert!(errors[0].contains("has `sharp build` write this page once, so nothing gives it `year`"), "{errors:?}");
    assert_eq!(view_errors("Terms.sharphtml", &view("")), Vec::<String>::new());
}

#[test]
fn a_view_refuses_an_await_with_no_catch() {
    let errors = view_errors(
        "Size.sharphtml",
        "@await (const size = this.load()) { @size } loading { ... }\n\n@code {\n    private async int load() => 4;\n}\n",
    );

    assert!(errors[0].starts_with("src/App/Size.sharphtml:1:"), "{errors:?}");
    assert!(errors[0].contains("what stands there when the call throws"), "{errors:?}");
}

/// Spec section 33: a page with `ssr = false` never renders on the server, so its markup may read the browser.
#[test]
fn only_a_page_the_server_never_renders_reads_the_browser_in_its_markup() {
    let view = |flag: &str| {
        format!(
            "<p>@dom.address()</p>\n@await (const size = this.size(dom)) {{ @size }} loading {{ ... }} catch (Throwable e) {{ x }}\n\n@code {{\n{flag}    private async int size(Dom page) => page.title().length();\n}}\n"
        )
    };
    let errors = view_errors("Address.sharphtml", &view(""));

    assert!(!errors.is_empty() && errors[0].contains("`dom`"), "{errors:?}");
    assert_eq!(view_errors("Address.sharphtml", &view("    public const bool ssr = false;\n\n")), Vec::<String>::new());
}

/// A component whose element takes `@attributes` hands it each attribute it was called with and has no parameter for,
/// checked by the table of that element.
#[test]
fn a_component_passes_on_the_attributes_its_element_takes() {
    let button = [(
        "Button.sharphtml",
        "<button @attributes>@this.content</button>\n\n@code {\n    [Parameter] public Html content { get; init; }\n}\n",
    )];
    let errors = |view: &str| view_errors_beside(&button, "Form.sharphtml", view);

    assert_eq!(
        errors("<Button type=\"submit\" disabled=@true aria-label=\"Save\" @onclick=@(() => {})>Save</Button>\n"),
        Vec::<String>::new()
    );
    let colour = errors("<Button colour=\"red\">Save</Button>\n");
    assert!(colour.iter().any(|error| error.contains("colour")), "{colour:?}");
    let disabled = errors("<Button disabled=@(\"yes\")>Save</Button>\n");
    assert!(disabled.iter().any(|error| error.contains("expected `bool?`, but found `string`")), "{disabled:?}");
}

/// Every component of the registry builds as `sharp ui add` writes it, on a page that draws each of them. A component
/// the page doesn't draw fails the test, so a new one comes with its place on the page. `tests/GalleryTests.sharp` of
/// that project uses them in a browser.
#[test]
fn every_component_of_the_registry_builds_on_one_page() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let page = include_str!("ui/app/Components/Gallery.sharphtml");
    let mut names = Vec::new();
    for folder in std::fs::read_dir(root.join("templates/ui")).unwrap() {
        let folder = folder.unwrap().path();
        if !folder.is_dir() {
            continue;
        }
        names.push(folder.file_name().unwrap().to_string_lossy().into_owned());
        for file in std::fs::read_dir(&folder).unwrap() {
            let file = file.unwrap().path();
            if file.extension().is_some_and(|extension| extension == "sharphtml") {
                let component = file.file_stem().unwrap().to_string_lossy().into_owned();
                let drawn = [" ", ">"].iter().any(|after| page.contains(&format!("<{component}{after}")));
                assert!(drawn, "tests/ui/app/Components/Gallery.sharphtml doesn't draw <{component}>.");
            }
        }
    }

    let project = tempfile::tempdir().unwrap();
    for file in [
        "sharp.toml",
        "app/Web.sharp",
        "app/GalleryRoute.sharp",
        "app/GalleryPage.sharphtml",
        "app/AddressPage.sharphtml",
        "app/Components/Gallery.sharphtml",
    ] {
        write(project.path(), file, &std::fs::read_to_string(root.join("tests/ui").join(file)).unwrap());
    }
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let added = run(project.path(), "ui add", &names);
    assert!(added.status.success(), "{}", String::from_utf8_lossy(&added.stderr));
    let output = run(project.path(), "build", &["--reporting-format", "emacs"]);
    let said = String::from_utf8_lossy(&output.stdout);

    assert_eq!(said.lines().filter(|line| line.starts_with("app/")).collect::<Vec<_>>(), Vec::<&str>::new());
}

#[test]
fn a_view_refuses_a_parameter_a_caller_can_set_after_it_built_the_view() {
    let errors =
        view_errors("Title.sharphtml", "<p>x</p>\n\n@code {\n    [Parameter] public string title { get; set; }\n}\n");

    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].starts_with("src/App/Title.sharphtml:4:"), "{errors:?}");
    assert!(errors[0].contains("{ get; init; }"), "{errors:?}");
}

/// Spec section 33: no code builds markup from a `string` a user typed, so `Html.raw` of a parameter is refused where it
/// is called, in a `.sharp` file as in a view.
#[test]
fn html_raw_of_a_string_parameter_is_refused_at_its_call() {
    let errors = page_errors(
        "namespace App;\n\nimport Sharp.Text.Html;\n\npublic class Page\n{\n    public Html render(string comment) => Html.raw(comment);\n}\n",
    );

    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].starts_with("src/App/Page.sharp:7:"), "{errors:?}");
    assert!(errors[0].contains("takes a string literal"), "{errors:?}");
}

/// A project file runs the vendored library's one-call method as its body, from the inline form the library's codex
/// holds: `name.capitalized()` compiles to `mb_ucfirst($name, "UTF-8")`.
#[test]
fn compile_inlines_a_vendored_library_form_into_a_project_caller() {
    let directory = library_workspace(
        "namespace App;\n\npublic class Page\n{\n    public string title(string name) => name.capitalized();\n}\n",
    );

    let output = run(directory.path(), "build", &[]);
    let printed = format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));

    assert!(output.status.success(), "{printed}");
    let page = generation_file_with_code(&newest_generation(directory.path()).join("src/App/Page.sharpc")).unwrap();
    assert!(page.windows(b"mb_ucfirst".len()).any(|window| window == b"mb_ucfirst"), "the form is inlined");
}

/// Without a `composer.json` that names the package, `library/Sharp/` is project code: its namespace of the standard
/// library is refused.
#[test]
fn compile_refuses_extern_under_library_sharp_without_the_composer_json_of_the_library() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    write(
        root,
        "app/library/Sharp/Text/StringMembers.sharp",
        include_str!("../../composer/library/Sharp/Text/StringMembers.sharp"),
    );

    let output = run(root, "build", &[]);
    let printed = format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));

    assert_eq!(output.status.code(), Some(1), "{printed}");
    assert!(
        generation_file(&newest_generation(root).join("app/library/Sharp/Text/StringMembers.sharpc")).is_none(),
        "{printed}"
    );
    assert!(printed.contains("reserved-name-outside-library"), "{printed}");
}

#[test]
fn analyze_reports_new_on_a_static_class() {
    assert_eq!(
        page_errors("namespace App;\n\npublic class Page\n{\n    public Math make() => new Math();\n}\n"),
        [
            "src/App/Page.sharp:5:31:error - abstract-instantiation: `Math` is a static class, so it has no instances: call its members on the class."
        ]
    );
}

#[test]
fn analyze_reports_a_class_that_extends_a_static_class() {
    assert_eq!(
        page_errors("namespace App;\n\npublic class Page : Math\n{\n}\n"),
        ["src/App/Page.sharp:3:21:error - extend-final-class: `Math` is a static class, so no class can extend it."]
    );
}

/// The error the analyzer gives a project file that declares the namespace `namespace` of the standard library.
fn library_namespace_error(namespace: &str) -> String {
    format!(
        "src/App/Page.sharp:1:11:error - reserved-name-outside-library: `{namespace}` is a namespace of the standard library, and only the standard library declares code in it."
    )
}

/// Only the standard library declares native bodies, so a project file declares no `extern` method, whatever its
/// namespace.
#[test]
fn analyze_reports_an_extern_method_in_a_project_file() {
    let native = "src/App/Page.sharp:5:33:error - native-body-outside-library: Only the standard library declares native bodies: give `slug` a body.";
    for (namespace, errors) in [
        ("App", vec![native.to_string()]),
        ("Sharp.Mine", vec![library_namespace_error("Sharp.Mine"), native.to_string()]),
    ] {
        let page = format!(
            "namespace {namespace};\n\npublic static class Page\n{{\n    public static extern string slug(string title);\n}}\n"
        );

        assert_eq!(page_errors(&page), errors, "{namespace}");
    }
}

/// Spec section 30: a local without a written type takes its value's general type, and a tuple a `Map` or a `List`
/// holds stays that tuple there, so `get` and `getOrNull` on the local give the tuple, and it unpacks into locals of
/// its element types.
#[test]
fn a_tuple_a_collection_local_holds_unpacks_into_its_element_types() {
    assert_eq!(
        page_errors(
            "namespace App;\nimport BadMethodCallException;\npublic class Page\n{\n    public string label(string key)\n    {\n        const held = Page.held();\n        const [tag, attribute] = held.get(key) ?? throw new BadMethodCallException(\"none\");\n        [string tag, string? attribute] one = held.get(key) ?? throw new BadMethodCallException(\"none\");\n        const rows = Page.rows();\n        const [name, count] = rows.getOrNull(0) ?? throw new BadMethodCallException(\"none\");\n        int wrongTag = tag;\n        int wrongAttribute = attribute;\n        string wrongCount = count;\n        return `${tag}${attribute ?? \"\"}${one.tag}${name}${count}`;\n    }\n\n    private static Map<string, [string tag, string? attribute]> held() => [\"k\": [\"x\", null]];\n\n    private static List<[string, int]> rows() => [[\"a\", 1]];\n}\n"
        ),
        [
            "src/App/Page.sharp:12:24:error - invalid-local-assignment-value: Invalid assignment to `wrongTag`: it is declared as `int`.",
            "src/App/Page.sharp:13:30:error - invalid-local-assignment-value: Invalid assignment to `wrongAttribute`: it is declared as `int`.",
            "src/App/Page.sharp:14:29:error - invalid-local-assignment-value: Invalid assignment to `wrongCount`: it is declared as `string`.",
        ]
    );
}

/// A test that returns a count compared with `0` narrows the value it counts, as the standard library's `isEmpty()` and
/// `isNotEmpty()` and a plain PHP `return count($items) > 0;` do: where it holds, or past an early return where it
/// fails, a `List` passes where a plain PHP parameter requires a `non-empty-list`. Without a test it is still refused.
#[test]
fn a_tested_list_passes_where_a_non_empty_list_is_required() {
    let directory = library_workspace(
        "namespace App;\n\nimport Lib.CheckedType;\nimport Lib.Lists;\n\npublic class Page\n{\n    public string tested(List<string> members)\n    {\n        if (members.isNotEmpty()) {\n            return CheckedType.union(members);\n        }\n        return \"\";\n    }\n\n    public string returned(List<string> members)\n    {\n        if (members.isEmpty()) {\n            return \"\";\n        }\n        return CheckedType.union(members);\n    }\n\n    public string counted(List<string> members)\n    {\n        if (Lists.filled(members)) {\n            return CheckedType.union(members);\n        }\n        return \"\";\n    }\n\n    public string untested(List<string> members) => CheckedType.union(members);\n}\n",
    );
    write(
        directory.path(),
        "src/Lib/CheckedType.php",
        "<?php\n\nnamespace Lib;\n\nfinal class CheckedType\n{\n    /**\n     * @param non-empty-list<string> $members\n     */\n    public static function union(array $members): string\n    {\n        return implode('|', $members);\n    }\n}\n",
    );
    write(
        directory.path(),
        "src/Lib/Lists.php",
        "<?php\n\nnamespace Lib;\n\nfinal class Lists\n{\n    public static function filled(array $items): bool\n    {\n        return count($items) > 0;\n    }\n}\n",
    );
    write(
        directory.path(),
        "src/App/Stubs.sharp",
        "namespace App;\n\nimport Lib.CheckedType;\nimport Lib.Lists;\n\nextern CheckedType uses none;\nextern Lists uses none;\n",
    );

    let output = run(directory.path(), "build", &["--reporting-format", "emacs"]);
    let stdout = String::from_utf8_lossy(&output.stdout);

    assert_eq!(
        stdout.lines().filter(|line| line.starts_with("src/")).collect::<Vec<_>>(),
        [
            "src/App/Page.sharp:32:71:error - possibly-invalid-argument: Argument #1 of method `CheckedType.union` takes a non-empty `List<string>`, and `members` may be empty."
        ]
    );
}

/// Spec section 24: the check of a string fixed at compile time reads declared types, so a member read through a value
/// from data, as an enum's `limit.value`, is a `string`, and `==`, `equals`, `contains` and a `Map` key compare it as
/// data. A literal, a constant and a member of a case named in the code, as `Feature.Reports.value`, are still fixed.
#[test]
fn a_member_read_through_data_is_no_string_fixed_at_compile_time() {
    let directory = library_workspace(
        "namespace App;\n\npublic class Page\n{\n    public bool shared(Limit limit, Feature feature) => limit.value == feature.value;\n\n    public bool equal(Limit limit, Feature feature) => limit.value.equals(feature.value);\n\n    public bool listed(List<string> names, Feature feature) => names.contains(feature.value);\n\n    public int keyed(Map<string, int> counts, Feature feature) => counts[feature.value] ?? 0;\n\n    public bool status(Order order) => order.status == \"paid\";\n\n    public bool written(Feature feature) => feature.value == \"reports\";\n\n    public bool cased(string status) => status == Feature.Reports.value;\n}\n",
    );
    write(
        directory.path(),
        "app/App/Feature.sharp",
        "namespace App;\n\npublic enum Feature : string\n{\n    case Reports = \"reports\";\n    case Exports = \"exports\";\n}\n",
    );
    write(
        directory.path(),
        "app/App/Limit.sharp",
        "namespace App;\n\npublic enum Limit : string\n{\n    case Seats = \"seats\";\n}\n",
    );
    write(directory.path(), "composer.json", "{\n    \"name\": \"acme/app\",\n    \"type\": \"project\"\n}\n");
    std::fs::create_dir_all(directory.path().join("app/App")).unwrap();
    std::fs::rename(directory.path().join("src/App/Page.sharp"), directory.path().join("app/App/Page.sharp")).unwrap();
    write(
        directory.path(),
        "app/App/Order.sharp",
        "namespace App;\n\npublic class Order\n{\n    public Order(public string status { get; }) { }\n}\n",
    );

    let output = run(directory.path(), "build", &["--reporting-format", "emacs"]);
    let stdout = String::from_utf8_lossy(&output.stdout);

    assert_eq!(
        stdout
            .lines()
            .filter(|line| line.contains(" - invalid-operand: ") || line.contains(" - invalid-array-index: "))
            .collect::<Vec<_>>(),
        [
            "app/App/Page.sharp:13:40:error - invalid-operand: `==` compares `order.status` with `\"paid\"`, a string fixed at compile time, so it selects one of a closed set of values.",
            "app/App/Page.sharp:15:45:error - invalid-operand: `==` compares `feature.value` with `\"reports\"`, a string fixed at compile time, so it selects one of a closed set of values.",
            "app/App/Page.sharp:17:41:error - invalid-operand: `==` compares `status` with `Feature.Reports.value`, a string fixed at compile time, so it selects one of a closed set of values.",
        ]
    );
}

/// The semantic checks let a file under the namespace `Sharp` declare the standard library's reserved type names,
/// and the analyzer refuses the namespace in a project file, once. The library's `Bool` keeps the name, so another file
/// calls the member only it declares.
#[test]
fn analyze_reports_a_type_class_of_the_standard_library_in_a_project_file() {
    let directory = library_workspace(
        "namespace App;\n\npublic class Page\n{\n    public bool? yes() => Bool.parse(\"yes\").ok();\n}\n",
    );
    write(
        directory.path(),
        "src/App/Bool.sharp",
        "namespace Sharp;\n\npublic static class Bool\n{\n    public static bool truthy() => true;\n}\n",
    );
    let output = run(directory.path(), "build", &["--reporting-format", "emacs"]);
    let errors = |file: &str| -> Vec<String> {
        String::from_utf8_lossy(&output.stdout)
            .lines()
            .filter(|line| line.starts_with(file))
            .map(str::to_owned)
            .collect()
    };

    assert_eq!(errors("src/App/Bool.sharp:"), [library_namespace_error("Sharp").replace("Page.sharp", "Bool.sharp")]);
    assert_eq!(errors("src/App/Page.sharp:"), Vec::<String>::new());
}

/// The standard library runs only on the PHP# engine, so it is checked against the engine's PHP 8.5 in a repository
/// that targets PHP 8.4: `List.last` calls PHP 8.5's `array_last`. Another package's plain PHP in the repository is
/// still checked against the version it targets, so its call of `array_last` is refused.
#[test]
fn only_the_standard_library_is_checked_against_the_engine_s_php_version() {
    let directory = tempfile::tempdir().unwrap();
    write_library(directory.path());
    write(
        directory.path(),
        "composer.json",
        r#"{"name": "heyjordanparker/php-sharp-composer", "require": {"php": "^8.4"}, "autoload": {"psr-4": {"Sharp\\": "library/Sharp/"}, "classmap": ["example/"]}}"#,
    );
    write(directory.path(), "example/composer.json", "{\n    \"name\": \"acme/example\"\n}\n");
    write(
        directory.path(),
        "example/last.php",
        "<?php\n\nfunction last_of(array $items): mixed\n{\n    return array_last($items);\n}\n",
    );

    let output = run(directory.path(), "build", &["--reporting-format", "emacs"]);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let unavailable: Vec<&str> = stdout.lines().filter(|line| line.contains("unavailable-function")).collect();

    assert_eq!(unavailable.len(), 1, "{stdout}");
    assert!(unavailable[0].starts_with("example/last.php:5:12:"), "{stdout}");
}

/// Spec section 23's example: the renamed import leaves the bare `Key` to name the standard attribute.
#[test]
fn compile_accepts_a_struct_that_renames_an_import_to_keep_the_short_name_free() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    write(root, "composer.json", r#"{"type": "library", "autoload": {"classmap": ["src/"]}}"#);
    write(root, "src/Cache/Key.php", "<?php\n\nnamespace Cache;\n\nfinal class Key\n{\n}\n");

    write(
        root,
        "src/App/Entry.sharp",
        "namespace App;\n\nimport Cache.Key as CacheKey;\n\npublic struct Entry\n{\n    public Entry(\n        [Key(\"cache_key\")] public CacheKey key { get; },\n    ) { }\n}\n",
    );

    let output = run(root, "build", &[]);
    let printed = format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));

    assert!(output.status.success(), "{printed}");
    assert!(generation_file(&newest_generation(root).join("src/App/Entry.sharpc")).is_some(), "{printed}");
}

/// A PHP# attribute class keeps the targets its `[Attribute(Attribute.TARGET_METHOD)]` reads, so the attribute on a
/// class is refused as PHP refuses it.
#[test]
fn analyze_reports_a_sharp_attribute_on_a_target_its_flags_leave_out() {
    let directory = tempfile::tempdir().unwrap();
    write(directory.path(), "composer.json", r#"{"type": "library", "autoload": {"classmap": ["src/"]}}"#);
    write(
        directory.path(),
        "src/App/Wraps.sharp",
        "namespace App;\n\nimport Attribute;\n\n[Attribute(Attribute.TARGET_METHOD)]\npublic class Wraps\n{\n}\n",
    );
    write(
        directory.path(),
        "src/App/Clock.sharp",
        "namespace App;\n\n[Wraps]\npublic class Clock\n{\n    [Wraps]\n    public string year() => \"2026\";\n}\n",
    );

    let output = run(directory.path(), "build", &["--reporting-format", "emacs"]);
    let stdout = String::from_utf8_lossy(&output.stdout);

    assert_eq!(issues_in(&stdout, "src/App/Clock.sharp"), ["3:2 invalid-attribute-target"], "{stdout}");
}

/// PHP's attribute classes keep the targets and the repeat flag `Attribute::TARGET_METHOD` gives them.
#[test]
fn analyze_reports_a_php_attribute_on_a_target_or_a_repeat_its_flags_leave_out() {
    let directory = tempfile::tempdir().unwrap();
    write(directory.path(), "composer.json", r#"{"autoload": {"classmap": ["src/"]}}"#);
    write(
        directory.path(),
        "src/App/Clock.php",
        "<?php\n\ndeclare(strict_types=1);\n\nnamespace App;\n\nuse Attribute;\n\n#[Attribute(Attribute::TARGET_METHOD)]\nfinal class Wraps\n{\n}\n\n#[Wraps]\nfinal class Clock\n{\n    #[Wraps]\n    #[Wraps]\n    public function year(): string\n    {\n        return '2026';\n    }\n}\n",
    );

    let output = run(directory.path(), "build", &["--reporting-format", "emacs"]);
    let stdout = String::from_utf8_lossy(&output.stdout);

    assert_eq!(
        issues_in(&stdout, "src/App/Clock.php"),
        ["14:3 invalid-attribute-target", "18:7 attribute-not-repeatable"],
        "{stdout}"
    );
}

/// Plain PHP keeps every PHP function: only a `.sharp` file's bare call of one names no function, as a misspelled name
/// does.
#[test]
fn analyze_reports_a_bare_call_of_a_php_function_in_a_sharp_file_and_not_in_a_php_file() {
    let directory =
        library_workspace("namespace App;\n\npublic class Page\n{\n    internal Any? year() => date(\"Y\");\n}\n");
    write(
        directory.path(),
        "src/App/Clock.php",
        "<?php\n\ndeclare(strict_types=1);\n\nnamespace App;\n\nfinal class Clock\n{\n    public static function year(): string\n    {\n        return date('Y');\n    }\n}\n",
    );

    let output = run(directory.path(), "build", &["--reporting-format", "emacs"]);
    let stdout = String::from_utf8_lossy(&output.stdout);

    assert_eq!(issues_in(&stdout, "src/App/Page.sharp"), ["5:29 non-existent-function"], "{stdout}");
    assert_eq!(issues_in(&stdout, "src/App/Clock.php"), Vec::<String>::new(), "{stdout}");
}

/// The PHP# forms that replace PHP functions, each as a method of `Page` beside the functions it replaces: `is`
/// tests a type (spec section 21), `(string)` converts a number and `/` divides two ints (section 24), a spread joins
/// two collections (section 12), and `for … of` reads one (section 17).
const SYNTAX_FORMS: [(&str, &str); 9] = [
    ("is_string", "internal bool run(Any? value) => value is string;"),
    ("is_int", "internal bool run(Any? value) => value is int;"),
    ("is_float", "internal bool run(Any? value) => value is float;"),
    ("is_bool", "internal bool run(Any? value) => value is bool;"),
    ("strval", "public string run(int number) => (string)number;"),
    ("intdiv", "public int run(int total, int count) => total / count;"),
    ("array_merge", "public List<int> run(List<int> first, List<int> second) => [...first, ...second];"),
    (
        "array_replace",
        "public Map<string, int> run(Map<string, int> first, Map<string, int> second) => [...first, ...second];",
    ),
    (
        "array_walk_recursive",
        "public int run(List<int> numbers)\n    {\n        let total = 0;\n        for (const number of numbers) {\n            total += number;\n        }\n        return total;\n    }",
    ),
];

/// Each form that replaces a PHP function is accepted today: the checker finds no error, and the file compiles. Each
/// form is a class of its own in one project, which one compile checks, as a compiler's suite compiles its cases in one
/// batch and checks each case by name (#1233).
#[test]
fn compile_accepts_each_form_that_replaces_a_php_function() {
    let directory = library_workspace("namespace App;\n\npublic class Page\n{\n}\n");
    let root = directory.path();
    let class =
        |function: &str| -> String { function.split('_').map(|word| word[..1].to_uppercase() + &word[1..]).collect() };
    for (function, form) in SYNTAX_FORMS {
        let class = class(function);
        write(
            root,
            &format!("src/App/{class}.sharp"),
            &format!("namespace App;\n\npublic class {class}\n{{\n    {form}\n}}\n"),
        );
    }

    let output = run(root, "build", &[]);
    let printed = format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
    let refused: Vec<String> = SYNTAX_FORMS
        .into_iter()
        .filter(|(function, _)| {
            generation_file(&newest_generation(root).join(format!("src/App/{}.sharpc", class(function)))).is_none()
        })
        .map(|(function, form)| format!("{function}: {form}"))
        .collect();

    assert!(output.status.success() && refused.is_empty(), "{}\n{printed}", refused.join("\n"));
}

/// A `.php` file keeps Mago's default: code after a `throw` is reported unreachable and not analyzed, so its error is
/// not reported.
#[test]
fn analyze_skips_the_code_after_a_throw_in_a_php_file() {
    let directory = library_workspace("namespace App;\n\npublic class Page\n{\n}\n");
    write(
        directory.path(),
        "src/App/Clock.php",
        "<?php\n\ndeclare(strict_types=1);\n\nnamespace App;\n\nfinal class Clock\n{\n    public static function never(): int\n    {\n        throw new \\LogicException('never');\n        return 'text';\n    }\n}\n",
    );

    let output = run(directory.path(), "build", &["--reporting-format", "emacs"]);
    let stdout = String::from_utf8_lossy(&output.stdout);

    assert_eq!(issues_in(&stdout, "src/App/Clock.php"), ["12:9 unevaluated-code"], "{stdout}");
}

/// `is`, `as` and `match` test a scalar type with a PHP function, which no source the user wrote calls, so they compile,
/// and a bare call the user writes as the value an `is` tests names no function, as a misspelled name does.
#[test]
fn analyze_reports_a_written_call_and_not_the_type_tests_of_is_as_and_match() {
    assert_eq!(
        page_errors(
            "namespace App;\n\npublic class Page\n{\n    internal int? whole(Any? value) => value as int;\n    internal string kind(Any? value) => match (value) {\n        string text => text,\n        default => \"\",\n    };\n    internal bool both(Any? value) => is_string(value) is true;\n}\n"
        ),
        ["src/App/Page.sharp:10:39:error - non-existent-function: Function `is_string` does not exist."]
    );
}

fn messy_workspace() -> tempfile::TempDir {
    let directory = workspace(&valid_report());
    std::fs::write(directory.path().join("src/Lib/messy.php"), MESSY).unwrap();
    directory
}

/// Runs `sharp` on a workspace holding `Report.sharp` and `messy.php`, checks that the PHP# file is unchanged,
/// and returns the output with the contents of `messy.php` afterwards.
fn run_beside_messy_php(command: &str, arguments: &[&str]) -> (Output, String) {
    run_in_messy_workspace(&messy_workspace(), command, arguments)
}

fn run_in_messy_workspace(directory: &tempfile::TempDir, command: &str, arguments: &[&str]) -> (Output, String) {
    let output = run(directory.path(), command, arguments);
    let stderr = String::from_utf8_lossy(&output.stderr);

    assert!(!stderr.contains("panicked"), "{command} {arguments:?}: {stderr}");
    assert_eq!(report(directory.path()), valid_report(), "{command} {arguments:?} changed the PHP# file");

    (output, std::fs::read_to_string(directory.path().join("src/Lib/messy.php")).unwrap())
}

#[test]
fn format_formats_the_php_file_and_skips_the_sharp_file() {
    let (output, messy) = run_beside_messy_php("format", &[]);

    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert!(messy.contains("function one(): int"), "{messy}");
}

/// A git that refuses to re-stage a formatted file, as one whose index another git holds the lock of, fails `sharp
/// format --staged` with the command and git's reason, and never says the file was re-staged.
#[test]
fn format_staged_fails_with_git_s_reason_when_git_refuses_to_re_stage() {
    let directory = messy_workspace();
    for arguments in [&["init", "--quiet"][..], &["add", "src"][..]] {
        assert!(process::status(Command::new("git").args(arguments).current_dir(directory.path())).unwrap().success());
    }
    std::fs::write(directory.path().join(".git/index.lock"), "").unwrap();

    let (output, _) = run_in_messy_workspace(&directory, "format", &["--staged"]);
    let stderr = String::from_utf8_lossy(&output.stderr);

    assert!(!output.status.success(), "{stderr}");
    assert!(!stderr.contains("re-staged"), "{stderr}");
    assert!(
        stderr.contains("`git update-index` failed (exit status: 128): fatal: Unable to create")
            && stderr.contains("index.lock"),
        "{stderr}"
    );
}

/// A PHP# class whose members sit at 6 spaces, which the one style of `sharp format` puts at 4.
const MISLAID: &str = "namespace Demo;\n\npublic class Report\n{\n      public int total() => 1;\n}\n";

/// [`MISLAID`] in the one style.
const LAID: &str = "namespace Demo;\n\npublic class Report\n{\n    public int total() => 1;\n}\n";

#[test]
fn format_writes_a_named_sharp_file_in_the_one_style_and_build_compiles_it() {
    let directory = workspace(MISLAID);

    let output = run(directory.path(), "format", &["src/Demo/Report.sharp"]);
    let stderr = String::from_utf8_lossy(&output.stderr);

    assert!(output.status.success(), "format: {stderr}");
    assert_eq!(report(directory.path()), LAID);

    let output = run(directory.path(), "build", &[]);
    let printed = format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));

    assert!(output.status.success(), "{printed}");
    assert!(printed.contains("Compiled 1 PHP# file into .sharp/."), "{printed}");
    assert_eq!(report(directory.path()), LAID, "build changed the file");
}

#[test]
fn format_check_fails_on_a_sharp_file_not_in_the_one_style_and_passes_on_one_in_it() {
    let directory = workspace(MISLAID);

    let output = run(directory.path(), "format", &["--verify-no-changes"]);

    assert!(!output.status.success(), "fmt --check passed: {}", String::from_utf8_lossy(&output.stderr));
    assert_eq!(report(directory.path()), MISLAID, "fmt --check changed the file");

    let directory = workspace(LAID);
    let output = run(directory.path(), "format", &["--verify-no-changes"]);

    assert!(output.status.success(), "fmt --check failed: {}", String::from_utf8_lossy(&output.stderr));
}

/// A PHP# class whose method returns a string where it declares `int`, with `comment` on the line before.
fn broken_sharp(comment: &str) -> String {
    format!(
        "namespace Demo;\n\npublic class Broken\n{{\n    public int total()\n    {{\n        {comment}\n        return \"one\";\n    }}\n}}\n"
    )
}

/// The PHP twin of [`broken_sharp`].
fn broken_php(comment: &str) -> String {
    format!(
        "<?php\n\nnamespace Demo;\n\nfinal class Broken\n{{\n    public function total(): int\n    {{\n        {comment}\n        return 'one';\n    }}\n}}\n"
    )
}

/// A PHP# class whose condition is always true, an error, with `comment` on the line before.
fn sure_sharp(comment: &str) -> String {
    format!(
        "namespace Demo;\n\npublic class Sure\n{{\n    public int one()\n    {{\n        {comment}\n        if (true) {{\n            return 1;\n        }}\n        return 2;\n    }}\n}}\n"
    )
}

/// A workspace with `src/Demo/{name}`.
fn suppressed_workspace(name: &str, contents: &str) -> tempfile::TempDir {
    let directory = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(directory.path().join("src/Demo")).unwrap();
    std::fs::write(
        directory.path().join("composer.json"),
        "{\"type\": \"library\", \"require\": {\"php\": \"^8.4\"}, \"autoload\": {\"classmap\": [\"src/\"]}}\n",
    )
    .unwrap();
    std::fs::write(directory.path().join("src/Demo").join(name), contents).unwrap();
    directory
}

/// Spec section 27: a comment is text in every file Mago reads, so an `@mago-ignore` or `@mago-expect` comment hides
/// no issue: the error of a `.php` file, and each error of a `.sharp` file it names, a redundant condition among them, all
/// stay reported, and nothing else is reported about the comment.
#[test]
fn a_mago_ignore_or_mago_expect_comment_hides_nothing_in_a_php_or_a_sharp_file() {
    for pragma in ["@mago-ignore", "@mago-expect"] {
        let error = format!("// {pragma} analysis:invalid-return-statement");
        let redundant = format!("// {pragma} analysis:redundant-condition");
        let php = suppressed_workspace("Broken.php", &broken_php(&error));
        let sharp = suppressed_workspace("Broken.sharp", &broken_sharp(&error));
        let sure = suppressed_workspace("Sure.sharp", &sure_sharp(&redundant));

        for (directory, reported) in [
            (&php, "src/Demo/Broken.php:10:16:error - invalid-return-statement:"),
            (&sharp, "src/Demo/Broken.sharp:8:16:error - invalid-return-statement:"),
            (&sure, "src/Demo/Sure.sharp:8:13:error - redundant-condition:"),
        ] {
            let output = run(directory.path(), "build", &["--reporting-format", "emacs"]);
            let stdout = String::from_utf8_lossy(&output.stdout);
            let reports: Vec<&str> = stdout.lines().filter(|line| line.starts_with("src/Demo/")).collect();

            assert_eq!(reports.len(), 1, "{pragma}: {stdout}");
            assert!(reports[0].starts_with(reported), "{pragma}: {stdout}");
        }
    }
}

/// Section 29's `app/Stubs/Stripe.sharp`, with `extra` after its declaration.
fn stripe_stub(extra: &str) -> String {
    format!("namespace App.Stubs;\n\nimport Stripe.StripeClient;\n\nextern StripeClient uses Http;\n{extra}")
}

/// A project with section 29's `extern` declaration file, a file with each other `extern` form, the plain PHP they
/// declare, and the standard library's package in `vendor/`.
fn extern_workspace(stripe: &str) -> tempfile::TempDir {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    write(root, "composer.json", "{\n    \"name\": \"acme/app\"\n}\n");
    write(root, "app/Stubs/Stripe.sharp", stripe);
    write(
        root,
        "app/Stubs/Clock.sharp",
        "namespace App.Stubs;\n\nimport Acme.Chrono;\nimport Carbon.Carbon;\nimport Brick.Math.BigDecimal;\n\nextern namespace Acme.Chrono for now;\nextern Carbon.now uses Clock;\nextern Chrono.now uses Clock;\nextern BigDecimal uses none;\n",
    );
    write(root, "app/Lib/StripeClient.php", "<?php\n\nnamespace Stripe;\n\nclass StripeClient\n{\n}\n");
    write(
        root,
        "app/Lib/Carbon.php",
        "<?php\n\nnamespace Carbon;\n\nclass Carbon\n{\n    public static function now(): self\n    {\n        return new self();\n    }\n}\n",
    );
    write(root, "app/Lib/BigDecimal.php", "<?php\n\nnamespace Brick\\Math;\n\nclass BigDecimal\n{\n}\n");
    write(root, "app/Lib/Chrono/now.php", "<?php\n\nfunction now(): int\n{\n    return time();\n}\n");
    write(root, "app/Lib/Chrono/Stopwatch.php", "<?php\n\nnamespace Acme\\Chrono;\n\nclass Stopwatch\n{\n}\n");
    directory
}

#[test]
fn analyze_reports_only_the_second_extern_of_a_class() {
    let directory = extern_workspace(&stripe_stub("extern StripeClient uses none;\n"));

    let output = run(directory.path(), "build", &["--reporting-format", "emacs"]);
    let stdout = String::from_utf8_lossy(&output.stdout);

    assert!(!output.status.success(), "{stdout}");
    assert_eq!(
        stdout.lines().filter(|line| line.contains(" - ")).collect::<Vec<_>>(),
        ["app/Stubs/Stripe.sharp:6:1:error - duplicate-extern: `StripeClient` already has an `extern` declaration."],
        "{stdout}"
    );
}

/// Spec sections 7 and 23: `callable` is only the type of an `extern` line's parameter, which takes a method value and
/// refuses a string, and a call may leave out a parameter the line gives a default. Section 7's example, in a library
/// as the spec's examples are, is refused at its two refused lines alone, and compiles without them.
#[test]
fn compile_takes_a_function_value_for_an_extern_callable_parameter_and_refuses_callable_anywhere_else() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    write(root, "composer.json", "{\n    \"name\": \"acme/hooks\",\n    \"type\": \"library\"\n}\n");
    write(
        root,
        "app/Lib/Hooks/functions.php",
        "<?php\n\nnamespace Vendor\\Hooks;\n\nfunction add_action(string $hook_name, callable $callback, int $priority = 10, int $accepted_args = 1): bool\n{\n    return true;\n}\n",
    );
    write(
        root,
        "app/Stubs/Hooks.sharp",
        "namespace App.Stubs;\n\nimport Vendor.Hooks;\n\nextern bool Hooks.add_action(string hookName, callable callback, int priority = 10, int acceptedArgs = 1) uses none;\n",
    );
    let refused = "        Hooks.add_action(\"init\", \"my_function\");\n        callable later = this.saved;\n";
    let saving = format!(
        "namespace App.Posts;\n\nimport Vendor.Hooks;\n\npublic class Saving\n{{\n    public void register()\n    {{\n        Hooks.add_action(\"save_post\", this.saved, 10, 3);\n        Hooks.add_action(\"deleted_post\", this.deleted);\n{refused}    }}\n\n    public void saved(int id, string title, bool update) {{ }}\n\n    public void deleted(int id) {{ }}\n}}\n"
    );
    write(root, "app/Posts/Saving.sharp", &saving);

    let output = run(root, "build", &["--reporting-format", "emacs"]);
    let stdout = String::from_utf8_lossy(&output.stdout);

    assert_eq!(
        stdout.lines().filter(|line| line.contains(":error - ")).collect::<Vec<_>>(),
        [
            "app/Posts/Saving.sharp:12:9:error - semantics: `callable` is only the type of an extern line's parameter.",
            "app/Posts/Saving.sharp:11:34:error - invalid-argument: Argument #2 of function `Hooks.add_action` is a string, and a string is never a function value.",
        ],
        "{stdout}"
    );

    write(root, "app/Posts/Saving.sharp", &saving.replace(refused, ""));
    let output = run(root, "build", &[]);
    let printed = format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));

    assert!(output.status.success(), "{printed}");
    assert!(generation_file(&newest_generation(root).join("app/Posts/Saving.sharpc")).is_some(), "{printed}");
}

/// The members of `App\Shop\Stop` its tests call: `halt`, which never returns, and `say` and `size`, which do. The file
/// imports `BadMethodCallException`.
const STOP_MEMBERS: &str = "\n    public static never halt(int code)\n    {\n        throw new BadMethodCallException(\"halt\");\n    }\n\n    public static void say(string text)\n    {\n    }\n\n    public static int size(string text) => 1;\n";

/// Spec section 7 refuses a statement that never runs. The analysis never reads one, so `sharp build` refuses its file
/// before the bridge, which lowers only what the analysis read.
#[test]
fn compile_refuses_a_file_with_a_statement_that_never_runs() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    write(
        root,
        "app/Shop/Stop.sharp",
        &format!(
            "namespace App.Shop;\n\nimport BadMethodCallException;\n\npublic class Stop\n{{\n    public static int run()\n    {{\n        Stop.halt(1);\n        return Stop.size(\"never\");\n    }}\n{STOP_MEMBERS}}}\n"
        ),
    );

    let output = run(root, "build", &[]);
    let printed = format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));

    assert_eq!(output.status.code(), Some(1), "{printed}");
    assert!(printed.contains("This statement never runs, because line 9 ends the block."), "{printed}");
    assert!(generation_file(&newest_generation(root).join("app/Shop/Stop.sharpc")).is_none());
}

/// A condition that never finishes is refused with the code to write in place of its `if` or `for … of`, and the file
/// compiles once that code is written. An `else if` is an `else` that holds an `if`.
#[test]
fn compile_accepts_the_code_the_help_for_a_condition_that_never_finishes_names() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    write(root, "composer.json", LIBRARY);
    write(
        root,
        "app/Shop/Stop.sharp",
        &format!(
            "namespace App.Shop;\n\nimport BadMethodCallException;\n\npublic class Stop\n{{\n    public static void first()\n    {{\n        if (Stop.halt(1)) {{\n            Stop.say(\"never\");\n        }} else {{\n            Stop.say(\"never either\");\n        }}\n    }}\n\n    public static void second(bool up)\n    {{\n        if (up) {{\n            Stop.say(\"up\");\n        }} else if (Stop.halt(1)) {{\n            Stop.say(\"never\");\n        }} else {{\n            Stop.say(\"never either\");\n        }}\n    }}\n\n    public static void third()\n    {{\n        for (const item of Stop.halt(1)) {{\n            Stop.say(\"never\");\n        }}\n    }}\n{STOP_MEMBERS}}}\n"
        ),
    );

    let output = run(root, "build", &[]);
    let printed = format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));

    assert_eq!(output.status.code(), Some(1), "{printed}");
    assert_eq!(printed.matches("This condition never finishes, so its block never runs.").count(), 3, "{printed}");
    assert_eq!(
        printed.matches("Write `Stop.halt(1);` as its own statement, and delete the `if`.").count(),
        2,
        "{printed}"
    );
    assert!(printed.contains("Write `Stop.halt(1);` as its own statement, and delete the `for`."), "{printed}");

    write(
        root,
        "app/Shop/Stop.sharp",
        &format!(
            "namespace App.Shop;\n\nimport BadMethodCallException;\n\npublic class Stop\n{{\n    public static void first()\n    {{\n        Stop.halt(1);\n    }}\n\n    public static void second(bool up)\n    {{\n        if (up) {{\n            Stop.say(\"up\");\n        }} else Stop.halt(1);\n    }}\n\n    public static void third()\n    {{\n        Stop.halt(1);\n    }}\n{STOP_MEMBERS}}}\n"
        ),
    );

    // In an `else`, the statement the help names takes the braces PHP# writes around every body, as their help says.
    let output = run(root, "build", &[]);
    let printed = format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));

    assert_eq!(output.status.code(), Some(1), "{printed}");
    assert!(printed.contains("Write `{ Stop.halt(1); }`."), "{printed}");

    write(
        root,
        "app/Shop/Stop.sharp",
        &format!(
            "namespace App.Shop;\n\nimport BadMethodCallException;\n\npublic class Stop\n{{\n    public static void first()\n    {{\n        Stop.halt(1);\n    }}\n\n    public static void second(bool up)\n    {{\n        if (up) {{\n            Stop.say(\"up\");\n        }} else {{ Stop.halt(1); }}\n    }}\n\n    public static void third()\n    {{\n        Stop.halt(1);\n    }}\n{STOP_MEMBERS}}}\n"
        ),
    );

    let output = run(root, "build", &[]);
    let printed = format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));

    assert_eq!(output.status.code(), Some(0), "{printed}");
    assert!(generation_file(&newest_generation(root).join("app/Shop/Stop.sharpc")).is_some());
}

/// Spec section 23 reads a plain PHP constant through its namespace, so `sharp build` writes a file that reads the
/// constants a library declares in PHP's root namespace, in the folder `extern namespace Vendor.Pdf for measure;`
/// gives that namespace, `Pdf.PDF_EOL` and `Pdf.PDF_ERRORS`, and a
/// constant of the library's namespace. A function read without a call is the function's value, spec section 14.3,
/// which compiles. A read that reaches neither is refused with status 1, never a panic: a constant the namespace does
/// not hold, a name that is no class and no namespace, and `global`, which names neither in PHP# code.
#[test]
fn compile_writes_a_read_of_a_plain_php_constant_and_refuses_a_read_that_reaches_none() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    write(root, "composer.json", r#"{"type": "library", "autoload": {"classmap": ["app/", "lib/"]}}"#);
    write(
        root,
        "lib/Pdf.php",
        "<?php\n\nnamespace Vendor\\Pdf;\n\nconst DEFAULT_DPI = 300;\n\nfunction render(string $html): string\n{\n    return $html;\n}\n\nfinal class Document\n{\n}\n",
    );
    write(
        root,
        "lib/helpers.php",
        "<?php\n\nconst PDF_EOL = \"\\n\";\n\ndefine('PDF_ERRORS', STDERR);\n\nfunction measure(string $text): int\n{\n    return strlen($text);\n}\n",
    );
    write(root, "app/Stubs/Pdf.sharp", "namespace App.Stubs;\n\nextern namespace Vendor.Pdf for measure;\n");
    write(
        root,
        "app/Shop/Reads.sharp",
        "namespace App.Shop;\n\nimport Vendor.Pdf;\n\npublic class Reads\n{\n    public static string line(string text) => text + Pdf.PDF_EOL;\n\n    internal static Any? errors() => Pdf.PDF_ERRORS;\n\n    public static int dpi() => Pdf.DEFAULT_DPI;\n}\n",
    );

    let output = run(root, "build", &[]);
    let printed = format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));

    assert_eq!(output.status.code(), Some(0), "{printed}");
    assert!(generation_file(&newest_generation(root).join("app/Shop/Reads.sharpc")).is_some());

    for (read, status) in [
        ("Pdf.measure", 0),
        ("Pdf.render", 0),
        ("Pdf.NOPE", 1),
        ("Nope.render", 1),
        ("global.PHP_EOL", 1),
        ("global.strlen", 1),
    ] {
        write(
            root,
            "app/Shop/Reads.sharp",
            &format!(
                "namespace App.Shop;\n\nimport Vendor.Pdf;\n\npublic class Reads\n{{\n    internal static Any? read() => {read};\n}}\n"
            ),
        );

        let output = run(root, "build", &[]);
        let printed = format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));

        assert_eq!(output.status.code(), Some(status), "{read}: {printed}");
    }
}

/// Spec section 20: Lean models a case that carries data as a constructor of its fields, and a law reads a field of a
/// value of the case as the constructor's field.
#[test]
fn compile_proves_a_law_that_reads_a_field_of_a_case() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    write(root, "composer.json", LIBRARY);
    write(
        root,
        "app/Shared/Payment.sharp",
        "namespace App.Shared;\n\npublic enum Payment\n{\n    case Paid(int cents);\n    case Pending;\n\n    law paidKeepsCents(int cents) => Payment.Paid(cents).cents == cents;\n}\n",
    );

    let output = run(root, "build", &[]);
    let printed = format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));

    assert_eq!(output.status.code(), Some(0), "{printed}");
}

/// A `set` that empties its `List` with `field = []` and adds to it again, as php-sharp's `Accessors.sharp` does,
/// compiles: the add is the `List` member the checker checked, from the standard library the project installs.
#[test]
fn compile_writes_a_list_property_whose_set_empties_and_refills_it() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    write(root, "composer.json", LIBRARY);
    write(
        root,
        "app/Store/Product.sharp",
        "namespace Store;\n\nclass Product\n{\n    public List<string> tags\n    {\n        get => field;\n        set\n        {\n            field = [];\n            for (const tag of value) {\n                field.add(tag);\n            }\n        }\n    } = [];\n}\n",
    );

    let output = run(root, "build", &[]);
    let printed = format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));

    assert_eq!(output.status.code(), Some(0), "{printed}");
    assert!(generation_file(&newest_generation(root).join("app/Store/Product.sharpc")).is_some(), "{printed}");
}

#[test]
fn build_prints_json_under_mago_reporting_format_in_github_actions() {
    let directory = suppressed_workspace("Broken.sharp", &broken_sharp(""));

    let output = process::output(
        Command::new(env!("CARGO_BIN_EXE_sharp"))
            .args(["--no-version-check", "--colors", "never", "build"])
            .env("GITHUB_ACTIONS", "true")
            .env("MAGO_REPORTING_FORMAT", "json")
            .current_dir(directory.path()),
    )
    .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let report: serde_json::Value = serde_json::from_str(&stdout).unwrap_or_else(|error| panic!("{error}: {stdout}"));

    assert_eq!(report["issues"][0]["code"], "invalid-return-statement", "{stdout}");
    assert_eq!(report["issues"][0]["annotations"][0]["span"]["file_id"]["name"], "src/Demo/Broken.sharp", "{stdout}");
}

#[test]
fn build_stops_on_a_mago_reporting_format_that_names_no_format() {
    let directory = suppressed_workspace("Broken.sharp", &broken_sharp(""));

    let output = process::output(
        Command::new(env!("CARGO_BIN_EXE_sharp"))
            .args(["--no-version-check", "--colors", "never", "build"])
            .env("MAGO_REPORTING_FORMAT", "jsno")
            .current_dir(directory.path()),
    )
    .unwrap();
    let printed = format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));

    assert!(!output.status.success(), "{printed}");
    assert!(printed.contains("Invalid value for environment variable `MAGO_REPORTING_FORMAT`"), "{printed}");
    assert!(!directory.path().join(".sharp").exists());
}

/// The project `sharp move` runs on: `App.Shop.Order`, which `Customer` reaches through its own namespace, two PHP#
/// files of `App.Sales` import, and a plain PHP file names through `use`, a fully qualified name, a PHPDoc type and a
/// string, and `App.Shop`'s module.
const MOVED_PROJECT: [(&str, &str); 7] = [
    (
        "src/App/Shop/Order.sharp",
        "namespace App.Shop;\n\npublic class Order\n{\n    public string label() => \"App.Shop.Order\";\n}\n",
    ),
    (
        "src/App/Shop/Customer.sharp",
        "namespace App.Shop;\n\npublic class Customer\n{\n    public Order first() => new Order();\n}\n",
    ),
    (
        "src/App/Sales/Report.sharp",
        "namespace App.Sales;\n\nimport App.Shop.Order;\n\npublic class Report\n{\n    public string title(Order order) => order.label();\n}\n",
    ),
    (
        "src/App/Sales/Invoice.sharp",
        "namespace App.Sales;\n\nimport App.Shop.Order;\n\npublic class Invoice\n{\n    public Order order() => new Order();\n}\n",
    ),
    (
        "src/Legacy/Exporter.php",
        r"<?php

namespace Legacy;

use App\Shop\Order;

class Exporter
{
    /**
     * @param \App\Shop\Order $order
     */
    public function export(Order $order): string
    {
        $class = 'App\Shop\Order';

        return $class . \App\Shop\Order::class . $order->label();
    }
}
",
    ),
    (
        "composer.json",
        r#"{"type": "library", "autoload": {"psr-4": {"App\\": "src/App/", "Legacy\\": "src/Legacy/"}}}"#,
    ),
    ("src/App/Shop/Module.sharp", "namespace App.Shop;\n\nmodule\n{\n    transient Customer = Customer;\n}\n"),
];

fn write_moved_project(root: &Path) {
    for (path, code) in MOVED_PROJECT {
        std::fs::create_dir_all(root.join(path).parent().unwrap()).unwrap();
        std::fs::write(root.join(path), code).unwrap();
    }
    analyzes_clean(root);
}

fn analyzes_clean(workspace: &Path) {
    let output = run(workspace, "build", &[]);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);

    assert!(output.status.success(), "{stdout}{stderr}");
    assert!(stderr.contains("No issues found."), "{stdout}{stderr}");
}

#[test]
fn move_puts_a_class_in_its_new_namespace_and_rewrites_every_file_that_names_it() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    write_moved_project(root);

    let output = run(root, "move", &["App.Shop.Order", "App.Billing"]);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let read = |path: &str| std::fs::read_to_string(root.join(path)).unwrap();

    assert!(output.status.success(), "{stdout}{}", String::from_utf8_lossy(&output.stderr));
    assert!(!root.join("src/App/Shop/Order.sharp").exists());
    assert_eq!(
        read("src/App/Billing/Order.sharp"),
        MOVED_PROJECT[0].1.replace("namespace App.Shop;", "namespace App.Billing;")
    );
    assert_eq!(
        read("src/App/Shop/Customer.sharp"),
        MOVED_PROJECT[1].1.replace("App.Shop;\n", "App.Shop;\n\nimport App.Billing.Order;\n")
    );
    assert_eq!(read("src/App/Sales/Report.sharp"), MOVED_PROJECT[2].1.replace("App.Shop.Order", "App.Billing.Order"));
    assert_eq!(read("src/App/Sales/Invoice.sharp"), MOVED_PROJECT[3].1.replace("App.Shop.Order", "App.Billing.Order"));
    assert_eq!(
        read("src/Legacy/Exporter.php"),
        MOVED_PROJECT[4]
            .1
            .replace(r"App\Shop\Order;", r"App\Billing\Order;")
            .replace(r"\App\Shop\Order ", r"\App\Billing\Order ")
            .replace(r"\App\Shop\Order::", r"\App\Billing\Order::"),
        "the string keeps the old name"
    );
    for printed in [
        "moved src/App/Shop/Order.sharp to src/App/Billing/Order.sharp",
        "rewrote src/App/Shop/Customer.sharp",
        "rewrote src/App/Sales/Report.sharp",
        "rewrote src/App/Sales/Invoice.sharp",
        "rewrote src/Legacy/Exporter.php",
        "src/App/Billing/Order.sharp:5:31: a string names `App.Shop.Order`, which is now `App.Billing.Order`. Check it by hand.",
        r"src/Legacy/Exporter.php:14:19: a string names `App\Shop\Order`, which is now `App.Billing.Order`. Check it by hand.",
    ] {
        assert!(stdout.lines().any(|line| line == printed), "{printed}\n{stdout}");
    }
    assert_eq!(stdout.lines().count(), 7, "{stdout}");
    analyzes_clean(root);

    let back = run(root, "move", &["App.Billing", "App.Shop"]);

    assert!(back.status.success(), "{}", String::from_utf8_lossy(&back.stderr));
    for (path, code) in MOVED_PROJECT {
        assert_eq!(read(path), code, "{path}");
    }
    assert!(!root.join("src/App/Billing").exists());
    assert!(String::from_utf8_lossy(&back.stdout).lines().any(|line| line == "removed src/App/Billing"));
    analyzes_clean(root);

    let missing = run(root, "move", &["App.Shop.Refund", "App.Billing"]);

    assert!(!missing.status.success());
    assert!(
        String::from_utf8_lossy(&missing.stderr)
            .contains("No PHP# class or namespace of the project is named `App.Shop.Refund`."),
        "{}",
        String::from_utf8_lossy(&missing.stderr)
    );
}

#[test]
fn move_moves_a_class_that_declares_an_equality_operator() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    write_moved_project(root);
    let price = "namespace App.Shop;\n\npublic final class Price\n{\n    public static bool operator ==(Price a, Price b) => true;\n\n    public int hash() => 0;\n}\n";
    std::fs::write(root.join("src/App/Shop/Price.sharp"), price).unwrap();
    analyzes_clean(root);

    let output = run(root, "move", &["App.Shop.Price", "App.Billing"]);

    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let moved = std::fs::read_to_string(root.join("src/App/Billing/Price.sharp")).unwrap();
    assert_eq!(moved, price.replace("App.Shop;", "App.Billing;"));
    analyzes_clean(root);
}

#[test]
fn move_takes_a_namespace_with_its_module_and_deletes_the_folder_it_empties() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    write_moved_project(root);
    let sales_module = "namespace App.Sales;\n\nmodule\n{\n    imports App.Shop;\n}\n";
    std::fs::write(root.join("src/App/Sales/Module.sharp"), sales_module).unwrap();
    analyzes_clean(root);

    let output = run(root, "move", &["App.Shop", "App.Store"]);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let read = |path: &str| std::fs::read_to_string(root.join(path)).unwrap();

    assert!(output.status.success(), "{stdout}{}", String::from_utf8_lossy(&output.stderr));
    assert!(!root.join("src/App/Shop").exists(), "{stdout}");
    assert!(stdout.lines().any(|line| line == "removed src/App/Shop"), "{stdout}");
    for (moved, code) in [MOVED_PROJECT[0], MOVED_PROJECT[1], MOVED_PROJECT[6]] {
        assert_eq!(
            read(&moved.replace("/Shop/", "/Store/")),
            code.replace("namespace App.Shop;", "namespace App.Store;"),
            "{moved}"
        );
    }
    assert_eq!(read("src/App/Sales/Module.sharp"), sales_module.replace("App.Shop", "App.Store"));
    assert_eq!(read("src/App/Sales/Report.sharp"), MOVED_PROJECT[2].1.replace("App.Shop.Order", "App.Store.Order"));
    assert_eq!(
        read("src/Legacy/Exporter.php"),
        MOVED_PROJECT[4].1.replace(r"\App\Shop\Order", r"\App\Store\Order").replace(r"use App\Shop", r"use App\Store")
    );
    analyzes_clean(root);
}

/// A project whose `composer.json` maps `Database\Migrations\` and `Database\Migrations\Platform\` to folders spelled
/// unlike their namespaces, and `App\` to `app/`, with 3 classes of `Database.Migrations.Platform` and a class of
/// `Database.Migrations` that names one of them.
fn write_psr4_project(root: &Path) {
    write(
        root,
        "composer.json",
        r#"{"type": "library", "autoload": {"psr-4": {"Database\\Migrations\\": "database/migrations/", "Database\\Migrations\\Platform\\": "database/migrations/platform/", "App\\": "app/"}}}"#,
    );
    write(root, "app/Kernel.sharp", "namespace App;\n\npublic class Kernel\n{\n}\n");
    write(
        root,
        "database/migrations/platform/Seed.sharp",
        "namespace Database.Migrations.Platform;\n\npublic class Seed\n{\n    public int rows() => 3;\n}\n",
    );
    write(
        root,
        "database/migrations/platform/Table.sharp",
        "namespace Database.Migrations.Platform;\n\npublic class Table\n{\n    public Seed seed() => new Seed();\n}\n",
    );
    write(
        root,
        "database/migrations/platform/Index.sharp",
        "namespace Database.Migrations.Platform;\n\npublic class Index\n{\n    public Table table() => new Table();\n}\n",
    );
    write(
        root,
        "database/migrations/Runner.sharp",
        "namespace Database.Migrations;\n\nimport Database.Migrations.Platform.Index;\n\npublic class Runner\n{\n    public Index index() => new Index();\n}\n",
    );
    analyzes_clean(root);
}

/// `sharp move` finds a namespace's folder through `composer.json`'s PSR-4 map, longest prefix first, as Composer does,
/// so it moves classes whose folders aren't spelled like their namespaces.
#[test]
fn move_finds_a_namespaces_folder_through_the_psr4_map() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    write_psr4_project(root);

    let output = run(root, "move", &["Database.Migrations.Platform", "App.Database.Migrations.Platform"]);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let read = |path: &str| std::fs::read_to_string(root.join(path)).unwrap();

    assert!(output.status.success(), "{stdout}{}", String::from_utf8_lossy(&output.stderr));
    assert!(!root.join("database/migrations/platform").exists(), "{stdout}");
    for class in ["Seed", "Table", "Index"] {
        assert!(
            read(&format!("app/Database/Migrations/Platform/{class}.sharp"))
                .starts_with("namespace App.Database.Migrations.Platform;\n"),
            "{class}"
        );
    }
    assert_eq!(
        read("database/migrations/Runner.sharp"),
        "namespace Database.Migrations;\n\nimport App.Database.Migrations.Platform.Index;\n\npublic class Runner\n{\n    public Index index() => new Index();\n}\n"
    );
    analyzes_clean(root);
    compiles_clean(root);
}

/// A target namespace no PSR-4 folder holds is refused, and the refusal names the `composer.json` to add it to.
#[test]
fn move_refuses_a_target_no_psr4_folder_holds_and_names_the_composer_json() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    write_psr4_project(root);

    let output = run(root, "move", &["Database.Migrations.Platform", "Elsewhere.Platform"]);
    let stderr = String::from_utf8_lossy(&output.stderr);

    assert!(!output.status.success(), "{stderr}");
    assert!(stderr.contains("composer.json"), "{stderr}");
    assert!(root.join("database/migrations/platform/Seed.sharp").exists());
}

/// `Y : X` names `Z`, all three of `App.Parts`, and two moves take `X` and `Y` into `App` in either order. Whichever
/// moves second turns an import the first move gave `Y` into one of `Y`'s own namespace, which goes with its whole
/// line, while `Y` keeps importing `Z`, so the file parses and the project compiles.
#[test]
fn two_moves_leave_each_import_line_whole_in_either_order() {
    for order in [["App.Parts.X", "App.Parts.Y"], ["App.Parts.Y", "App.Parts.X"]] {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        write(root, "composer.json", r#"{"type": "library", "autoload": {"psr-4": {"App\\": "src/App/"}}}"#);
        write(root, "src/App/Parts/X.sharp", "namespace App.Parts;\n\npublic class X\n{\n}\n");
        write(root, "src/App/Parts/Z.sharp", "namespace App.Parts;\n\npublic class Z\n{\n}\n");
        write(
            root,
            "src/App/Parts/Y.sharp",
            "namespace App.Parts;\n\npublic class Y : X\n{\n    public Z? zone() => null;\n}\n",
        );
        analyzes_clean(root);

        for class in order {
            let output = run(root, "move", &[class, "App"]);

            assert!(output.status.success(), "{order:?}: {}", String::from_utf8_lossy(&output.stderr));
        }
        let compiled = run(root, "build", &[]);

        assert_eq!(
            std::fs::read_to_string(root.join("src/App/Y.sharp")).unwrap(),
            "namespace App;\n\nimport App.Parts.Z;\n\npublic class Y : X\n{\n    public Z? zone() => null;\n}\n",
            "{order:?}"
        );
        assert!(
            compiled.status.success(),
            "{order:?}: {}{}",
            String::from_utf8_lossy(&compiled.stdout),
            String::from_utf8_lossy(&compiled.stderr)
        );
    }
}

/// `App.Shop.Behavior`, a class named like the standard library's `Behavior`, which `Order` of its namespace names
/// bare, with the standard library's `Behavior` in its package, and `extra`, more files of the project.
fn write_behavior_project(root: &Path, extra: &[(&str, &str)]) {
    write(
        root,
        "composer.json",
        r#"{"type": "library", "autoload": {"psr-4": {"App\\": "src/App/"}, "classmap": ["src/Legacy/"]}}"#,
    );
    write(root, "vendor/heyjordanparker/php-sharp-composer/composer.json", LIBRARY_PACKAGE);
    write(
        root,
        "vendor/heyjordanparker/php-sharp-composer/library/Sharp/Behavior.sharp",
        include_str!("../../composer/library/Sharp/Behavior.sharp"),
    );
    release_library(&root.join("vendor/heyjordanparker/php-sharp-composer"));
    write(root, "src/App/Shop/Behavior.sharp", BEHAVIOR_CLASS);
    write(root, "src/App/Shop/Order.sharp", BEHAVIOR_ORDER);
    for (path, code) in extra {
        write(root, path, code);
    }
    analyzes_clean(root);
}

const BEHAVIOR_CLASS: &str =
    "namespace App.Shop;\n\npublic class Behavior\n{\n    public string name() => \"shop\";\n}\n";

const BEHAVIOR_ORDER: &str =
    "namespace App.Shop;\n\npublic class Order\n{\n    public string label(Behavior behavior) => behavior.name();\n}\n";

fn compiles_clean(root: &Path) {
    let compiled = run(root, "build", &[]);

    assert!(
        compiled.status.success(),
        "{}{}",
        String::from_utf8_lossy(&compiled.stdout),
        String::from_utf8_lossy(&compiled.stderr)
    );
}

/// A bare `Behavior` in `App.Shop` names the class of its namespace over the standard library's `Behavior`, spec
/// section 23, so moving the class out of `App.Shop` gives `Order` the import that keeps it naming the class.
#[test]
fn move_imports_a_class_a_bare_name_reached_through_its_namespace_over_a_standard_class() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    write_behavior_project(root, &[]);

    let output = run(root, "move", &["App.Shop.Behavior", "App.Shop.Behaviors"]);

    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert_eq!(
        std::fs::read_to_string(root.join("src/App/Shop/Order.sharp")).unwrap(),
        BEHAVIOR_ORDER.replace("App.Shop;\n", "App.Shop;\n\nimport App.Shop.Behaviors.Behavior;\n")
    );
    compiles_clean(root);
}

/// A bare `Behavior` in `App.Shop.Behaviors` names the standard library's `Behavior` until the move puts a class of
/// that name in its namespace, so the move gives `Counter` the import that keeps it naming the standard one.
#[test]
fn move_imports_the_standard_class_a_bare_name_named_before_a_class_of_its_name_joins_its_namespace() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let counter = "namespace App.Shop.Behaviors;\n\npublic class Counter : Behavior<int>\n{\n    public int get(int value) => value;\n\n    public int set(int value) => value;\n}\n";
    write_behavior_project(root, &[("src/App/Shop/Behaviors/Counter.sharp", counter)]);

    let output = run(root, "move", &["App.Shop.Behavior", "App.Shop.Behaviors"]);

    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert_eq!(
        std::fs::read_to_string(root.join("src/App/Shop/Behaviors/Counter.sharp")).unwrap(),
        counter.replace("App.Shop.Behaviors;\n", "App.Shop.Behaviors;\n\nimport Sharp.Behavior;\n")
    );
    compiles_clean(root);
}

const ALIASED_ACCOUNT: &str = "namespace App.Data;\n\nimport App.Auth.Attributes.Access;\nimport App.Data.Access as AccessRow;\n\npublic final class Account\n{\n    public Account(public AccessRow row { get; }) { }\n}\n";

fn write_aliased_project(root: &Path) {
    write(root, "composer.json", r#"{"type": "library", "autoload": {"psr-4": {"App\\": "src/App/"}}}"#);
    let auth = "namespace App.Auth.Attributes;\n\npublic final class Access { }\n";
    write(root, "src/App/Auth/Attributes/Access.sharp", auth);
    write(root, "src/App/Data/Access.sharp", "namespace App.Data;\n\npublic final class Access { }\n");
    write(root, "src/App/Data/Account.sharp", ALIASED_ACCOUNT);
    write(root, "src/App/Old/Thing.sharp", "namespace App.Old;\n\npublic final class Thing { }\n");
}

/// A file that imports two classes named `Access`, one of its own namespace under an alias, names nothing a move of
/// `App.Old` changes, so the move leaves it as it was.
#[test]
fn move_leaves_alone_a_file_that_imports_a_class_of_its_own_namespace_under_an_alias() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    write_aliased_project(root);

    let output = run(root, "move", &["App.Old", "App.New"]);

    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert!(root.join("src/App/New/Thing.sharp").exists());
    assert_eq!(std::fs::read_to_string(root.join("src/App/Data/Account.sharp")).unwrap(), ALIASED_ACCOUNT);
}

/// Moving `App.Data` renames the aliased import's class and keeps its alias.
#[test]
fn move_keeps_the_alias_of_an_import_it_renames() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    write_aliased_project(root);

    let output = run(root, "move", &["App.Data", "App.Rows"]);

    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert_eq!(
        std::fs::read_to_string(root.join("src/App/Rows/Account.sharp")).unwrap(),
        ALIASED_ACCOUNT
            .replace("namespace App.Data;", "namespace App.Rows;")
            .replace("import App.Data.Access as AccessRow;", "import App.Rows.Access as AccessRow;")
    );
}

/// A plain PHP file whose `App\Shop` block names `Behavior` bare and whose `Lib` block declares a `Behavior` can't
/// take the `use` that would keep the bare name naming the moved class, as PHP refuses a `use` of a name the file
/// declares, so the move refuses, naming the file, the line and the name, and changes no file.
#[test]
fn move_refuses_an_import_a_file_takes_by_a_name_it_declares_and_changes_no_file() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let rules = "<?php\n\nnamespace App\\Shop {\n    final class Rule\n    {\n        public function name(Behavior $behavior): string\n        {\n            return $behavior->name();\n        }\n    }\n}\n\nnamespace Lib {\n    final class Behavior\n    {\n    }\n}\n";
    write_behavior_project(root, &[("src/Legacy/Rules.php", rules)]);

    let output = run(root, "move", &["App.Shop.Behavior", "App.Shop.Behaviors"]);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let read = |path: &str| std::fs::read_to_string(root.join(path)).unwrap();

    assert!(!output.status.success(), "{stderr}");
    assert!(
        stderr.contains("Can't move `App.Shop.Behavior` into `App.Shop.Behaviors`, so no file changed:"),
        "{stderr}"
    );
    assert!(
        stderr.contains(
            r"src/Legacy/Rules.php:6: `Behavior` names `App.Shop.Behaviors.Behavior`, and keeping it needs `use App\Shop\Behaviors\Behavior;`, but the file declares a class `Behavior`."
        ),
        "{stderr}"
    );
    assert_eq!(read("src/App/Shop/Behavior.sharp"), BEHAVIOR_CLASS);
    assert_eq!(read("src/App/Shop/Order.sharp"), BEHAVIOR_ORDER);
    assert_eq!(read("src/Legacy/Rules.php"), rules);
    assert!(!root.join("src/App/Shop/Behaviors").exists());
}
