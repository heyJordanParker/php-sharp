//! `sharp show <name>`: what a declaration is, by its name, and every use of it.

use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::process::Output;

use mago_database::process;

use crate::common::compiling::compile;
use crate::common::compiling::printed;
use crate::common::compiling::write;

const COMPOSER: &str = "{\"type\": \"library\", \"autoload\": {\"psr-4\": {\"App\\\\\": \"app/\"}}}\n";

const ORDER: &str = r#"namespace App.Shop;

public class Order
{
    // The price of every line, with tax.
    public string total(string currency)
    {
        return currency;
    }
}
"#;

const REFUND: &str = r#"namespace App.Shop;

public class Refund
{
    public string total(string currency)
    {
        return currency;
    }
}
"#;

const INVOICE: &str = r#"namespace App.Shop;

public class Invoice
{
    public string print(Order order, Refund refund)
    {
        const sum = order.total("EUR");
        return sum + refund.total("EUR");
    }
}
"#;

pub(crate) fn shop() -> tempfile::TempDir {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    write(root, "composer.json", COMPOSER);
    write(root, "composer.lock", "{}\n");
    write(root, "app/Shop/Order.sharp", ORDER);
    write(root, "app/Shop/Refund.sharp", REFUND);
    write(root, "app/Shop/Invoice.sharp", INVOICE);

    directory
}

fn show(root: &Path, name: &str) -> Output {
    sharp(root, &["show", name])
}

pub(crate) fn sharp(root: &Path, arguments: &[&str]) -> Output {
    let cache: PathBuf = Path::new(env!("CARGO_TARGET_TMPDIR")).join("cache");

    process::output(
        Command::new(env!("CARGO_BIN_EXE_sharp"))
            .args(["--no-version-check", "--colors", "never"])
            .args(arguments)
            .env("XDG_CACHE_HOME", cache)
            .current_dir(root),
    )
    .unwrap()
}

#[test]
fn a_method_prints_its_declaration_and_its_own_uses_alone() {
    let project = shop();
    let built = compile(project.path());
    assert!(built.status.success(), "{}", printed(&built));

    let output = show(project.path(), "Order.total");

    assert!(output.status.success(), "{}", printed(&output));
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "app/Shop/Order.sharp:6\n\
         // The price of every line, with tax.\n\
         public string total(string currency)\n\
         \n\
         1 use\n\
         app/Shop/Invoice.sharp:7  in Invoice.print  const sum = order.total(\"EUR\");\n\
         \n\
         Like it:\n  100%  App.Shop.Refund.total   app/Shop/Refund.sharp:5\n"
    );
}

/// A call on a type the compiler doesn't know may be a use, so it is listed apart from the uses, and the answer has
/// the edited files' lines with no build. A property's reads and writes are its uses.
#[test]
fn a_call_on_an_unknown_type_is_listed_apart_and_a_property_lists_its_reads_and_writes() {
    let project = shop();
    write(
        project.path(),
        "app/Shop/Cart.sharp",
        "namespace App.Shop;\n\npublic class Cart\n{\n    public int count;\n\n    public int add(Basket order)\n    \
         {\n        const sum = order.total(\"EUR\");\n        this.count = this.count + 1;\n        \
         return this.count;\n    }\n}\n",
    );

    let total = show(project.path(), "Order.total");
    let count = show(project.path(), "Cart.count");

    let total = String::from_utf8_lossy(&total.stdout).into_owned();
    assert!(
        total.contains(
            "1 more place may use it, because its type is unknown:\n\
             app/Shop/Cart.sharp:9  in Cart.add  const sum = order.total(\"EUR\");\n"
        ),
        "{total}"
    );
    assert_eq!(
        String::from_utf8_lossy(&count.stdout),
        "app/Shop/Cart.sharp:5\n\
         public int count\n\
         \n\
         3 uses\n\
         app/Shop/Cart.sharp:10  in Cart.add  this.count = this.count + 1;\n\
         app/Shop/Cart.sharp:10  in Cart.add  this.count = this.count + 1;\n\
         app/Shop/Cart.sharp:11  in Cart.add  return this.count;\n",
        "{}",
        printed(&count)
    );
}

/// The class a static call, `Self.` or `super.` names is known, so none of them may use another class's method.
#[test]
fn a_member_of_a_class_named_in_the_code_is_no_use_of_the_same_name_elsewhere() {
    let project = shop();
    write(
        project.path(),
        "app/Shop/Base.sharp",
        "namespace App.Shop;\n\npublic abstract class Base\n{\n    public virtual string total(string currency) => currency;\n}\n",
    );
    write(
        project.path(),
        "app/Shop/Fee.sharp",
        "namespace App.Shop;\n\npublic class Fee : Base\n{\n    public static string total = \"EUR\";\n\n    \
         public static string of(string currency) => currency;\n\n    public static string own() => Fee.of(Fee.total);\n\n    \
         public static string self() => Self.of(Self.total);\n\n    \
         public override string total(string currency) => super.total(currency);\n}\n",
    );

    let output = show(project.path(), "Order.total");

    let shown = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(
        shown.contains(
            "1 use\napp/Shop/Invoice.sharp:7  in Invoice.print  const sum = order.total(\"EUR\");\n\nLike it:\n"
        ),
        "{}",
        printed(&output)
    );
}

#[test]
fn a_name_two_declarations_end_in_prints_both_full_names() {
    let project = shop();

    let output = show(project.path(), "total");

    assert_eq!(output.status.code(), Some(1), "{}", printed(&output));
    // The standard library declares a `total` too.
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(
        error.contains("error: 3 declarations end in `total`: App.Shop.Order.total, App.Shop.Refund.total and "),
        "{error}"
    );
}

#[test]
fn a_class_prints_its_members_and_every_place_that_names_it() {
    let project = shop();

    let output = show(project.path(), "Shop.Refund");

    assert!(output.status.success(), "{}", printed(&output));
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "app/Shop/Refund.sharp:3\n\
         public class Refund\n    \
         public string total(string currency)\n\
         \n\
         1 use\n\
         app/Shop/Invoice.sharp:5  in Invoice.print  public string print(Order order, Refund refund)\n"
    );
}

#[test]
fn a_namespace_prints_its_types_and_an_unknown_name_prints_the_nearest() {
    let project = shop();

    let namespace = show(project.path(), "App.Shop");
    let misspelled = show(project.path(), "Invoise");

    assert_eq!(
        String::from_utf8_lossy(&namespace.stdout),
        "namespace App.Shop\n    \
         App.Shop.Invoice  app/Shop/Invoice.sharp:3\n    \
         App.Shop.Order  app/Shop/Order.sharp:3\n    \
         App.Shop.Refund  app/Shop/Refund.sharp:3\n",
        "{}",
        printed(&namespace)
    );
    assert_eq!(misspelled.status.code(), Some(1), "{}", printed(&misspelled));
    let error = String::from_utf8_lossy(&misspelled.stderr);
    assert!(error.contains("error: nothing is named `Invoise`. The nearest names are App.Shop.Invoice"), "{error}");
}

#[test]
fn a_file_that_does_not_parse_is_listed_apart() {
    let project = shop();
    write(
        project.path(),
        "app/Shop/Broken.sharp",
        "namespace App.Shop;\n\npublic class Broken\n{\n    public string run(Ordre order) => order.total(\"EUR\"\n}\n",
    );

    let output = show(project.path(), "Order.total");

    let shown = String::from_utf8_lossy(&output.stdout);
    assert!(shown.contains("\n1 use\napp/Shop/Invoice.sharp:7"), "{}", printed(&output));
    assert!(
        shown.contains("may use it, because its file doesn't parse:\napp/Shop/Broken.sharp:5"),
        "{}",
        printed(&output)
    );
    // The `parse` PHP# adds to a class holds no code, so it names no line.
    assert!(!shown.contains("Broken.parse"), "{}", printed(&output));
    // The parse error is why the type there is unknown, so the place is listed once.
    assert!(!shown.contains("its type is unknown"), "{}", printed(&output));
    assert!(shown.contains("app/Shop/Broken.sharp:5  public string run("), "{}", printed(&output));
}

/// A method that implements another lists the uses of both, each with the type it was called through, and more than 50
/// uses print as their number until `--uses` lists them.
#[test]
fn an_implementation_lists_the_uses_of_both_and_many_uses_print_as_their_number() {
    let project = shop();
    write(
        project.path(),
        "app/Shop/Priced.sharp",
        "namespace App.Shop;\n\npublic interface Priced\n{\n    int price();\n}\n",
    );
    write(
        project.path(),
        "app/Shop/Book.sharp",
        "namespace App.Shop;\n\npublic class Book : Priced\n{\n    public int price() => 1;\n}\n",
    );
    let calls = "        sum = sum + book.price();\n".repeat(50);
    write(
        project.path(),
        "app/Shop/Till.sharp",
        &format!(
            "namespace App.Shop;\n\npublic class Till\n{{\n    public int add(Priced item, Book book)\n    \
             {{\n        int sum = item.price();\n{calls}        return sum;\n    }}\n}}\n"
        ),
    );

    let few = show(project.path(), "Book.price");
    let all = sharp(project.path(), &["show", "Book.price", "--uses"]);

    let few = String::from_utf8_lossy(&few.stdout).into_owned();
    assert!(few.ends_with("\n51 uses in 1 file. List them with `sharp show Book.price --uses`.\n"), "{few}");
    let all = String::from_utf8_lossy(&all.stdout).into_owned();
    assert!(all.contains("\n51 uses\napp/Shop/Till.sharp:7"), "{all}");
    assert!(all.contains("in Till.add through Priced  int sum = item.price();"), "{all}");
    assert!(all.contains("in Till.add through Book    sum = sum + book.price();"), "{all}");
}

/// A call that runs a sibling's own method is a use of neither this method nor the one it overrides.
#[test]
fn a_call_that_runs_a_sibling_override_is_no_use_of_this_one() {
    let project = shop();
    write(
        project.path(),
        "app/Shop/Shape.sharp",
        "namespace App.Shop;\n\npublic abstract class Shape\n{\n    public static virtual string kind() => \"shape\";\n}\n",
    );
    for name in ["Circle", "Square"] {
        write(
            project.path(),
            &format!("app/Shop/{name}.sharp"),
            &format!(
                "namespace App.Shop;\n\npublic class {name} : Shape\n{{\n    \
                 public static override string kind() => \"{name}\";\n}}\n"
            ),
        );
    }
    write(
        project.path(),
        "app/Shop/Draw.sharp",
        "namespace App.Shop;\n\npublic class Draw\n{\n    public void all()\n    {\n        const a = Circle.kind();\n        \
         const b = Square.kind();\n        const c = Shape.kind();\n    }\n}\n",
    );

    let output = show(project.path(), "Circle.kind");

    let shown = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(
        shown.ends_with(
            "2 uses\n\
             app/Shop/Draw.sharp:7  in Draw.all through Circle  const a = Circle.kind();\n\
             app/Shop/Draw.sharp:9  in Draw.all through Shape   const c = Shape.kind();\n"
        ),
        "{}",
        printed(&output)
    );
}

#[test]
fn a_constructor_a_case_an_event_and_a_library_method_each_print_their_declaration() {
    let project = shop();
    write(project.path(), "app/Shop/Status.sharp", "namespace App.Shop;\n\npublic enum Status\n{\n    case Paid;\n}\n");
    write(project.path(), "app/Shop/Closed.sharp", "namespace App.Shop;\n\npublic event Closed(int total);\n");
    write(
        project.path(),
        "app/Shop/Till.sharp",
        "namespace App.Shop;\n\nimport Sharp.Encoding.Json;\n\npublic class Till\n{\n    public Till(int start)\n    {\n    }\n\n    public string close()\n    {\n        const till = new Till(1);\n        \
         const status = Status.Paid;\n        const closed = new Closed(1);\n        return Json.encode(status);\n    }\n}\n",
    );

    for (name, declaration, used) in [
        ("Till.Till", "public Till(int start)", "const till = new Till(1);"),
        ("Status.Paid", "case Paid", "const status = Status.Paid;"),
        ("Shop.Closed", "public event Closed(int total)", "const closed = new Closed(1);"),
        ("Json.encode", "encode", "return Json.encode(status);"),
    ] {
        let output = show(project.path(), name);
        let shown = String::from_utf8_lossy(&output.stdout);
        assert!(shown.contains(declaration) && shown.contains(used), "{name}: {}", printed(&output));
        // A field written on the line of its event is a member of its own, without the text before it.
        assert!(!shown.contains("\n    public event"), "{name}: {}", printed(&output));
        assert!(name != "Shop.Closed" || shown.contains("\n    int total\n"), "{name}: {}", printed(&output));
    }
}

const BASKET: &str = r#"namespace App.Shop;

public class Basket
{
    public Basket(int size)
    {
    }

    public List<string> names(List<string> raw, Map<string, int> prices, string label)
    {
        const price = prices.get(label.trim());
        return raw.map((name) => name);
    }
}
"#;

/// The members of `List`, `Map` and `string` are the standard library's extension members, so each is named as a
/// developer calls it, and no PHP declaration of the type stands in an answer.
#[test]
fn a_list_a_map_and_a_string_answer_with_the_members_a_developer_calls() {
    let project = shop();
    write(project.path(), "app/Shop/Basket.sharp", BASKET);
    let built = compile(project.path());
    assert!(built.status.success(), "{}", printed(&built));

    for (name, signature, used) in [
        ("List.map", "public List<TResult> map<TResult>(Function<TResult(T)> transform)", "return raw.map("),
        ("Map.get", "public TValue? get(", "const price = prices.get(label.trim());"),
        ("string.trim", " trim(", "const price = prices.get(label.trim());"),
        ("Sharp.List.map", "public List<TResult> map<TResult>(", "return raw.map("),
    ] {
        let output = show(project.path(), name);
        let shown = String::from_utf8_lossy(&output.stdout);
        assert!(shown.contains(signature) && shown.contains(used), "{name}: {}", printed(&output));
    }

    let output = show(project.path(), "List");
    let shown = String::from_utf8_lossy(&output.stdout);
    assert!(shown.starts_with("List\n    "), "{}", printed(&output));
    for member in [" map<TResult>(", " filter(", "public static List<T> wrap<T>("] {
        assert!(shown.contains(member), "{member}: {}", printed(&output));
    }
    assert!(!shown.contains("function ") && !shown.contains("$value"), "{}", printed(&output));
}

/// A type such as `List<string>` names no class, and writing it is a use of the type all the same.
#[test]
fn a_built_in_type_lists_the_places_that_write_it() {
    let project = shop();
    write(project.path(), "app/Shop/Basket.sharp", BASKET);

    let output = show(project.path(), "List");

    let shown = String::from_utf8_lossy(&output.stdout);
    assert!(
        shown.contains("app/Shop/Basket.sharp:9  in Basket.names  public List<string> names(List<string> raw,"),
        "{}",
        printed(&output)
    );
}

#[test]
fn a_caller_in_a_constructor_is_named_after_its_class() {
    let project = shop();
    write(
        project.path(),
        "app/Shop/Till.sharp",
        "namespace App.Shop;\n\npublic class Till\n{\n    public Till(Order order)\n    {\n        \
         order.total(\"EUR\");\n    }\n}\n",
    );

    let output = show(project.path(), "Order.total");

    let shown = String::from_utf8_lossy(&output.stdout);
    assert!(shown.contains("in Till  "), "{}", printed(&output));
    assert!(!shown.contains("__construct"), "{}", printed(&output));
}

#[test]
fn a_class_and_its_constructor_are_one_answer() {
    let project = shop();
    write(project.path(), "app/Shop/Basket.sharp", BASKET);

    let output = show(project.path(), "Basket");

    let shown = String::from_utf8_lossy(&output.stdout);
    assert!(shown.starts_with("app/Shop/Basket.sharp:3\npublic class Basket\n"), "{}", printed(&output));
    assert!(shown.contains("    public Basket(int size)\n"), "{}", printed(&output));
}

/// A view's declarations and uses stand at their lines in the view's own text, though the parser reads the class it
/// compiles to.
#[test]
fn a_view_prints_its_file_its_members_and_its_uses_at_their_lines_in_the_view() {
    let project = shop();
    write(
        project.path(),
        "app/Shop/Card.sharphtml",
        "<h1>@this.title</h1>\n\n@code {\n    [Parameter] public string title { get; init; }\n}\n",
    );
    write(project.path(), "app/Shop/Board.sharphtml", "<div>\n    <Card title=@(\"Sale\") />\n</div>\n");

    let class = show(project.path(), "Card");
    let property = show(project.path(), "Card.title");

    let class_shown = String::from_utf8_lossy(&class.stdout).into_owned();
    let property_shown = String::from_utf8_lossy(&property.stdout).into_owned();
    assert!(class.status.success(), "{}", String::from_utf8_lossy(&class.stderr));
    assert!(property.status.success(), "{}", String::from_utf8_lossy(&property.stderr));
    assert!(class_shown.starts_with("app/Shop/Card.sharphtml:1\n"), "{class_shown}");
    assert!(class_shown.contains("string title"), "{class_shown}");
    assert!(class_shown.contains("app/Shop/Board.sharphtml:2"), "{class_shown}");
    assert!(property_shown.starts_with("app/Shop/Card.sharphtml:4\n"), "{property_shown}");
    assert!(property_shown.contains("app/Shop/Card.sharphtml:1"), "{property_shown}");
}

#[test]
fn a_method_a_map_keys_by_prints_with_the_uses_its_code_writes() {
    let project = shop();
    write(
        project.path(),
        "app/Shop/Key.sharp",
        "namespace App.Shop;\n\npublic class Key\n{\n    public static bool operator ==(Key a, Key b) => true;\n    public int hash() => 1;\n}\n",
    );
    write(
        project.path(),
        "app/Shop/Stock.sharp",
        "namespace App.Shop;\n\nclass Stock\n{\n    public int count(Key key)\n    {\n        const stock = new Map<Key, int>();\n        stock[key] = key.hash();\n\n        return stock.count();\n    }\n}\n",
    );

    let output = show(project.path(), "Key.hash");
    let class = show(project.path(), "App.Shop.Key");

    assert!(class.status.success(), "{}", printed(&class));
    let class_shown = String::from_utf8_lossy(&class.stdout);
    assert!(!class_shown.contains("app/Shop/Key.sharp:8"), "{class_shown}");
    let shown = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{}", printed(&output));
    assert!(shown.starts_with("app/Shop/Key.sharp:6\npublic int hash()\n"), "{shown}");
    assert!(shown.contains("app/Shop/Stock.sharp:8"), "{shown}");
    assert!(shown.contains("1 use"), "{shown}");
}

const PRICE: &str = r#"namespace App.Shop;

public class Price
{
    public string cell(string? value, bool flag)
    {
        if (value == null) {
            return "none";
        }
        if (flag) {
            return value.trim();
        }

        return value.uppercase();
    }
}
"#;

const LABEL: &str = r#"namespace App.Shop;

public class Label
{
    public string text(string? raw, bool short)
    {
        if (raw == null) {
            return "none";
        }
        if (short) {
            return raw.trim();
        }

        return raw.lowercase();
    }

    public int count(List<int> sales)
    {
        let sum = 0;
        for (const sale of sales) {
            sum = sum + sale;
        }

        return sum;
    }
}
"#;

#[test]
fn a_method_lists_the_methods_like_it_and_no_other() {
    let project = shop();
    write(project.path(), "app/Shop/Price.sharp", PRICE);
    write(project.path(), "app/Shop/Label.sharp", LABEL);
    let built = compile(project.path());
    assert!(built.status.success(), "{}", printed(&built));

    let output = show(project.path(), "Price.cell");

    let shown = String::from_utf8_lossy(&output.stdout);
    let (_, like) = shown.split_once("\nLike it:\n").unwrap_or_else(|| panic!("{}", printed(&output)));
    let rows = like.lines().collect::<Vec<_>>();
    assert_eq!(rows.len(), 1, "{shown}");
    assert!(rows[0].ends_with("%  App.Shop.Label.text   app/Shop/Label.sharp:5"), "{shown}");

    let alone = show(project.path(), "Label.count");
    assert!(!String::from_utf8_lossy(&alone.stdout).contains("Like it:"), "{}", printed(&alone));
}

const ORDER_TESTS: &str = r#"namespace Tests;

import App.Shop.Order;
import Sharp.Testing.Expect;
import Sharp.Testing.Test;

public class OrderTests
{
    [Test]
    public void totalsInEuros()
    {
        const order = new Order();
        Expect.that(order.total("EUR") == "EUR");
        Expect.that(order.total("USD") == "USD");
    }

    public string of(Order order) => order.total("CHF");
}
"#;

fn tested_shop(tests: &str) -> tempfile::TempDir {
    let project = shop();
    let manifest = "{\"type\": \"library\", \"autoload\": {\"psr-4\": {\"App\\\\\": \"app/\"}}, \
                    \"autoload-dev\": {\"psr-4\": {\"Tests\\\\\": \"tests/\"}}}\n";
    write(project.path(), "composer.json", manifest);
    write(project.path(), "tests/OrderTests.sharp", tests);

    project
}

#[test]
fn the_tests_that_call_a_method_stand_under_its_signature_and_apart_from_its_uses() {
    let project = tested_shop(ORDER_TESTS);

    let output = show(project.path(), "Order.total");

    assert!(output.status.success(), "{}", printed(&output));
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "app/Shop/Order.sharp:6\n\
         // The price of every line, with tax.\n\
         public string total(string currency)\n\
         \n\
         Its tests:\n  totalsInEuros   tests/OrderTests.sharp:10\n\
         \n\
         2 uses\n\
         app/Shop/Invoice.sharp:7   in Invoice.print  const sum = order.total(\"EUR\");\n\
         tests/OrderTests.sharp:17  in OrderTests.of  public string of(Order order) => order.total(\"CHF\");\n\
         \n\
         Like it:\n  100%  App.Shop.Refund.total   app/Shop/Refund.sharp:5\n"
    );
}

#[test]
fn a_test_that_creates_a_class_is_listed_under_the_class() {
    let project = tested_shop(ORDER_TESTS);

    let output = show(project.path(), "App.Shop.Order");

    let shown = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(shown.contains("\nIts tests:\n  totalsInEuros   tests/OrderTests.sharp:10\n"), "{shown}");
    assert!(!shown.contains("new Order()"), "{shown}");
    assert!(shown.contains("public string of(Order order)"), "{shown}");
}

#[test]
fn more_than_ten_tests_print_the_first_ten_and_their_number() {
    let methods: String = (10..21)
        .map(|number| {
            format!(
                "    [Test]\n    public void t{number}() {{ Expect.that(new Order().total(\"EUR\") == \"EUR\"); }}\n"
            )
        })
        .collect();
    let tests = format!(
        "namespace Tests;\n\nimport App.Shop.Order;\nimport Sharp.Testing.Expect;\nimport Sharp.Testing.Test;\n\n\
         public class OrderTests\n{{\n{methods}}}\n"
    );
    let project = tested_shop(&tests);

    let output = show(project.path(), "Order.total");

    let shown = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(shown.contains("  t19   tests/OrderTests.sharp:28\n  11 tests in all.\n"), "{shown}");
    assert!(!shown.contains("t20 "), "{shown}");
}

const RANKS_TESTS: &str = r#"namespace Tests;

import Sharp.Collections.SortedSet;
import Sharp.Testing.Expect;
import Sharp.Testing.Test;

public class RanksTests
{
    [Test]
    public void lastIsTheGreatest()
    {
        const ranks = new SortedSet<int>();
        ranks.add(2);
        Expect.that(ranks.last() == 2);
    }
}
"#;

#[test]
fn a_library_method_names_its_library_tests_in_a_project_without_tests() {
    let project = shop();

    let shown = printed(&show(project.path(), "SortedSet.last"));

    assert!(shown.contains("\nIts tests:\n  theFirstAndTheLastOfAnEmptySortedSetThrow"), "{shown}");
    assert!(shown.contains("Sharp.Tests.Collections, SortedCollectionTests.sharp:"), "{shown}");
}

#[test]
fn the_projects_own_tests_of_a_library_method_stand_first() {
    let project = tested_shop(RANKS_TESTS);

    let shown = printed(&show(project.path(), "SortedSet.last"));

    let own = shown.find("lastIsTheGreatest").expect("the project's test is listed");
    let library = shown.find("theFirstAndTheLastOfAnEmptySortedSetThrow").expect("the library's test is listed");
    assert!(own < library, "{shown}");
}

#[test]
fn a_call_in_the_projects_plain_php_is_a_use() {
    let project = shop();
    write(
        project.path(),
        "app/Shop/Legacy.php",
        "<?php\n\nnamespace App\\Shop;\n\nfinal class Legacy\n{\n    public function total(Order $order): string\n    {\n        return $order->total('EUR');\n    }\n\n    public function again(Order $order): string\n    {\n        $each = array_map($this->TOTAL(...), [$order]);\n\n        return $this->total($order) . Legacy::empty() . array_map(Legacy::empty(...), $each)[0];\n    }\n\n    public static function empty(): string\n    {\n        return '';\n    }\n}\n",
    );

    let order = String::from_utf8_lossy(&show(project.path(), "Order.total").stdout).into_owned();
    let legacy = String::from_utf8_lossy(&show(project.path(), "Legacy.total").stdout).into_owned();
    let empty = String::from_utf8_lossy(&show(project.path(), "Legacy.empty").stdout).into_owned();

    assert!(order.contains("\n2 uses\n"), "{order}");
    assert!(order.contains("app/Shop/Legacy.php:9 "), "{order}");
    assert!(order.contains("in Legacy.total"), "{order}");
    assert!(legacy.contains("\n2 uses\napp/Shop/Legacy.php:14 "), "{legacy}");
    assert!(legacy.contains("\napp/Shop/Legacy.php:16 "), "{legacy}");
    assert!(empty.contains("\n2 uses\napp/Shop/Legacy.php:16 "), "{empty}");
}
