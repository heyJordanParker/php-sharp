//! `sharp rename <name> <new name>`: one command renames a declaration and every use of it.

use std::fs;
use std::path::Path;
use std::process::Output;

use crate::common::compiling::compile;
use crate::common::compiling::printed;
use crate::common::compiling::write;
use crate::show::sharp;
use crate::show::shop;

fn read(root: &Path, path: &str) -> String {
    fs::read_to_string(root.join(path)).unwrap()
}

/// What the command says of a refusal, after the line every command in a `composer.json` project may log.
fn refusal(output: &Output) -> String {
    let errors = String::from_utf8_lossy(&output.stderr);

    errors.split_inclusive('\n').filter(|line| !line.starts_with(" INFO") && !line.starts_with(" WARN")).collect()
}

#[test]
fn a_method_and_its_own_uses_take_the_new_name_and_the_build_passes() {
    let project = shop();
    let root = project.path();
    let built = compile(root);
    assert!(built.status.success(), "{}", printed(&built));
    let refund = read(root, "app/Shop/Refund.sharp");

    let output = sharp(root, &["rename", "Order.total", "grandTotal"]);

    assert!(output.status.success(), "{}", printed(&output));
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "Renamed App.Shop.Order.total to grandTotal: 1 use in 1 file.\n"
    );
    assert!(read(root, "app/Shop/Order.sharp").contains("public string grandTotal(string currency)"));
    let invoice = read(root, "app/Shop/Invoice.sharp");
    assert!(invoice.contains("order.grandTotal(\"EUR\");"), "{invoice}");
    assert!(invoice.contains("refund.total(\"EUR\");"), "{invoice}");
    assert_eq!(read(root, "app/Shop/Refund.sharp"), refund);
    let built = compile(root);
    assert!(built.status.success(), "{}", printed(&built));
}

#[test]
fn a_name_the_class_declares_already_changes_no_file() {
    let project = shop();
    let root = project.path();
    let order = read(root, "app/Shop/Order.sharp")
        .replace("public class Order\n{", "public class Order\n{\n    public int sum = 0;\n");
    write(root, "app/Shop/Order.sharp", &order);
    let invoice = read(root, "app/Shop/Invoice.sharp");

    let output = sharp(root, &["rename", "Order.total", "sum"]);

    assert!(!output.status.success(), "{}", printed(&output));
    assert_eq!(
        refusal(&output),
        "app/Shop/Order.sharp:5:16: error: `Order` already declares `sum`.\nNo file changed.\n"
    );
    assert_eq!(read(root, "app/Shop/Order.sharp"), order);
    assert_eq!(read(root, "app/Shop/Invoice.sharp"), invoice);
}

#[test]
fn a_use_an_unknown_type_may_hide_changes_no_file() {
    let project = shop();
    let root = project.path();
    let cart = "namespace App.Shop;\n\npublic class Cart\n{\n    public string add(Basket order)\n    {\n        \
                return order.total(\"EUR\");\n    }\n}\n";
    write(root, "app/Shop/Cart.sharp", cart);
    let order = read(root, "app/Shop/Order.sharp");

    let output = sharp(root, &["rename", "Order.total", "grandTotal"]);

    assert!(!output.status.success(), "{}", printed(&output));
    assert_eq!(
        refusal(&output),
        "app/Shop/Cart.sharp:7:22: error: This may use `Order.total`: the type of `order` is unknown.\n\
         Fix the error there first. No file changed.\n"
    );
    assert_eq!(read(root, "app/Shop/Order.sharp"), order);
    assert_eq!(read(root, "app/Shop/Cart.sharp"), cart);
}

#[test]
fn a_method_that_implements_an_interface_is_refused_by_the_interfaces_name() {
    let project = shop();
    let root = project.path();
    write(
        root,
        "app/Shop/Priced.sharp",
        "namespace App.Shop;\n\npublic interface Priced\n{\n    string total(string currency);\n}\n",
    );
    let order = read(root, "app/Shop/Order.sharp").replace("public class Order", "public class Order : Priced");
    write(root, "app/Shop/Order.sharp", &order);

    let output = sharp(root, &["rename", "Order.total", "grandTotal"]);

    assert!(!output.status.success(), "{}", printed(&output));
    assert_eq!(
        refusal(&output),
        "error: `App.Shop.Order.total` is `App.Shop.Priced.total`. Rename that one, which renames every \
         implementation.\nNo file changed.\n"
    );
    assert_eq!(read(root, "app/Shop/Order.sharp"), order);

    let output = sharp(root, &["rename", "Priced.total", "grandTotal"]);

    assert!(output.status.success(), "{}", printed(&output));
    assert!(read(root, "app/Shop/Order.sharp").contains("public string grandTotal(string currency)"));
    assert!(read(root, "app/Shop/Priced.sharp").contains("string grandTotal(string currency);"));
}

#[test]
fn a_declaration_of_the_library_is_refused() {
    let project = shop();

    let output = sharp(project.path(), &["rename", "Exception.getMessage", "message"]);

    assert!(!output.status.success(), "{}", printed(&output));
    assert_eq!(refusal(&output), "error: `Exception.getMessage` is not declared by this project.\nNo file changed.\n");
}

#[test]
fn a_structs_field_says_how_to_keep_its_json_key_and_a_string_with_the_name_is_left_alone() {
    let project = shop();
    let root = project.path();
    write(
        root,
        "app/Shop/Money.sharp",
        "namespace App.Shop;\n\npublic struct Money\n{\n    public int cents { get; init; }\n}\n",
    );
    let label = "namespace App.Shop;\n\npublic class Label\n{\n    public string of(Money money) => `cents ${money.cents}`;\n\n    \
                 public string name() => \"cents\";\n}\n";
    write(root, "app/Shop/Label.sharp", label);

    let output = sharp(root, &["rename", "Money.cents", "pennies"]);

    assert!(output.status.success(), "{}", printed(&output));
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "Renamed App.Shop.Money.cents to pennies: 1 use in 1 file.\n\
         `cents` is also a key of the JSON of `Money`. Add `[Key(\"cents\")]` to keep it.\n\
         app/Shop/Label.sharp:5:39: a string names `cents`, which is now `pennies`. Check it by hand.\n\
         app/Shop/Label.sharp:7:30: a string names `cents`, which is now `pennies`. Check it by hand.\n"
    );
    assert!(read(root, "app/Shop/Money.sharp").contains("public int pennies { get; init; }"));
    assert!(read(root, "app/Shop/Label.sharp").contains("`cents ${money.pennies}`"));
}

fn shop_order() -> String {
    let project = shop();

    read(project.path(), "app/Shop/Order.sharp")
}

fn renamed(root: &Path, arguments: [&str; 2]) -> String {
    let output = sharp(root, &["rename", arguments[0], arguments[1]]);
    assert!(output.status.success(), "{}", printed(&output));
    let built = compile(root);
    assert!(built.status.success(), "{}", printed(&built));

    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn refused(root: &Path, arguments: [&str; 2]) -> String {
    let output = sharp(root, &["rename", arguments[0], arguments[1]]);
    assert!(!output.status.success(), "{}", printed(&output));

    refusal(&output)
}

#[test]
fn a_name_a_subclass_declares_changes_no_file() {
    let project = shop();
    let root = project.path();
    let rush = "namespace App.Shop;\n\npublic class Rush : Order\n{\n    public int sum = 0;\n}\n";
    write(root, "app/Shop/Rush.sharp", rush);
    let order = read(root, "app/Shop/Order.sharp");

    assert_eq!(
        refused(root, ["Order.total", "sum"]),
        "app/Shop/Rush.sharp:5:16: error: `Rush` already declares `sum`.\nNo file changed.\n"
    );
    assert_eq!(read(root, "app/Shop/Order.sharp"), order);
}

#[test]
fn plain_php_of_an_unknown_type_is_printed_as_left_alone() {
    let project = shop();
    let root = project.path();
    let report = "<?php\nfunction report($order) { return $order->total('EUR'); }\n";
    write(root, "app/report.php", report);

    let output = sharp(root, &["rename", "Order.total", "grandTotal"]);

    assert!(output.status.success(), "{}", printed(&output));
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "Renamed App.Shop.Order.total to grandTotal: 1 use in 1 file.\n\
         app/report.php:2:42: this may use `Order.total`, and was left alone.\n"
    );
    assert_eq!(read(root, "app/report.php"), report);
}

#[test]
fn a_call_in_a_file_that_does_not_parse_changes_no_file() {
    let project = shop();
    let root = project.path();
    let cart =
        "namespace App.Shop;\n\npublic class Cart\n{\n    public string add(Order order) => order.total(\"EUR\";\n}\n";
    write(root, "app/Shop/Cart.sharp", cart);

    assert_eq!(
        refused(root, ["Order.total", "grandTotal"]),
        "app/Shop/Cart.sharp:5:45: error: This may use `Order.total`: its file doesn't parse.\n\
         Fix the error there first. No file changed.\n"
    );
    assert_eq!(read(root, "app/Shop/Order.sharp"), shop_order());
}

#[test]
fn a_class_takes_its_new_name_in_each_file_and_its_file_is_renamed_with_it() {
    let project = shop();
    let root = project.path();

    let said = renamed(root, ["Order", "Purchase"]);

    assert!(said.starts_with("Renamed App.Shop.Order to Purchase: "), "{said}");
    assert!(!root.join("app/Shop/Order.sharp").exists());
    assert!(read(root, "app/Shop/Purchase.sharp").contains("public class Purchase\n"));
    assert!(read(root, "app/Shop/Invoice.sharp").contains("print(Purchase order, Refund refund)"));
}

#[test]
fn a_parameter_takes_its_new_name_in_its_method_and_where_a_call_names_it() {
    let project = shop();
    let root = project.path();
    let invoice =
        read(root, "app/Shop/Invoice.sharp").replace("order.total(\"EUR\")", "order.total(currency: \"EUR\")");
    write(root, "app/Shop/Invoice.sharp", &invoice);

    let said = renamed(root, ["Order.total(currency)", "code"]);

    assert_eq!(said, "Renamed App.Shop.Order.total(currency) to code: 2 uses in 2 files.\n");
    let order = read(root, "app/Shop/Order.sharp");
    assert!(order.contains("total(string code)") && order.contains("return code;"), "{order}");
    let invoice = read(root, "app/Shop/Invoice.sharp");
    assert!(invoice.contains("order.total(code: \"EUR\")"), "{invoice}");
    assert!(invoice.contains("refund.total(\"EUR\")"), "{invoice}");
}

#[test]
fn a_move_the_build_would_refuse_changes_no_file() {
    let project = shop();
    let root = project.path();
    write(root, "app/Shop/Line.sharp", "namespace App.Shop;\n\npublic class Line {}\n");
    let cart = "namespace App.Shop;\n\npublic class Cart\n{\n    public Line first() => new Line();\n}\n";
    write(root, "app/Shop/Cart.sharp", cart);
    let tax = "namespace App.Billing;\n\nimport App.Shop.Cart;\n\npublic class Tax\n{\n    public Cart cart() => new Cart();\n}\n";
    write(root, "app/Billing/Tax.sharp", tax);
    let built = compile(root);
    assert!(built.status.success(), "{}", printed(&built));

    let output = sharp(root, &["move", "App.Shop.Line", "App.Billing"]);

    assert!(!output.status.success(), "{}", printed(&output));
    assert!(refusal(&output).ends_with("\nNo file changed.\n"), "{}", printed(&output));
    assert_eq!(read(root, "app/Shop/Cart.sharp"), cart);
    assert!(!root.join("app/Billing/Line.sharp").exists());
}

#[test]
fn a_call_the_uses_do_not_hold_changes_no_file_and_says_the_error_it_would_bring() {
    let project = shop();
    let root = project.path();
    let total = "<?php\nnamespace Lib;\nfunction total_of(int $a): int { return $a; }\n";
    write(root, "app/total.php", total);
    write(
        root,
        "app/report.php",
        "<?php\nnamespace App;\nuse function Lib\\total_of;\nfunction report(): int { return total_of(1); }\n",
    );

    let refusal = refused(root, ["total_of", "sum_of"]);

    assert!(
        refusal.contains("app/report.php:4:33: error: Could not find definition for function `Lib\\total_of`"),
        "{refusal}"
    );
    assert!(refusal.ends_with("\nNo file changed.\n"), "{refusal}");
    assert_eq!(read(root, "app/total.php"), total);
}

#[test]
fn a_type_with_a_constructor_takes_its_new_name_there_too() {
    let project = shop();
    let root = project.path();
    write(root, "app/Shop/Money.sharp", "namespace App.Shop;\n\npublic struct Money\n{\n    public Money() {}\n}\n");
    write(
        root,
        "app/Shop/Till.sharp",
        "namespace App.Shop;\n\npublic class Till\n{\n    public Money empty() => new Money();\n}\n",
    );

    renamed(root, ["Money", "Price"]);

    assert!(read(root, "app/Shop/Price.sharp").contains("public struct Price\n{\n    public Price() {}"));
    assert!(read(root, "app/Shop/Till.sharp").contains("public Price empty() => new Price();"));
}

#[test]
fn a_call_with_type_arguments_and_a_nameof_take_the_new_name() {
    let project = shop();
    let root = project.path();
    write(
        root,
        "app/Shop/Shelf.sharp",
        "namespace App.Shop;\n\npublic static class Shelf\n{\n    public static List<T> pair<T>(T a) => [a, a];\n\n    \
         public static List<string> pairs() => Shelf.pair<string>(\"a\");\n\n    \
         public static string named() => nameof(Shelf.pair);\n}\n",
    );

    renamed(root, ["Shelf.pair", "twice"]);

    let shelf = read(root, "app/Shop/Shelf.sharp");
    assert!(shelf.contains("public static List<T> twice<T>(T a)"), "{shelf}");
    assert!(shelf.contains("Shelf.twice<string>(\"a\")"), "{shelf}");
    assert!(shelf.contains("nameof(Shelf.twice)"), "{shelf}");
}

#[test]
fn a_nameof_of_a_property_takes_the_new_name() {
    let project = shop();
    let root = project.path();
    write(
        root,
        "app/Shop/Till.sharp",
        "namespace App.Shop;\n\npublic class Till\n{\n    public int drawer { get; set; } = 0;\n\n    \
         public string label() => `${nameof(Till.drawer)} ${this.drawer}`;\n}\n",
    );

    renamed(root, ["Till.drawer", "cash"]);

    assert!(read(root, "app/Shop/Till.sharp").contains("`${nameof(Till.cash)} ${this.cash}`"));
}

const TESTED: &str = "namespace Tests;\n\nimport App.Shop.Order;\n\npublic class OrderTotals\n{\n    public string of(Order order) => order.total(\"EUR\");\n}\n";

#[test]
fn a_test_folders_use_takes_the_new_name() {
    let project = shop();
    let root = project.path();
    let manifest = "{\"type\": \"library\", \"autoload\": {\"psr-4\": {\"App\\\\\": \"app/\"}}, \
                    \"autoload-dev\": {\"psr-4\": {\"Tests\\\\\": \"tests/\"}}}\n";
    write(root, "composer.json", manifest);
    write(root, "tests/OrderTotals.sharp", TESTED);
    let beside = "namespace App.Shop;\n\npublic class OrderBeside\n{\n    public string of(Order order) => order.total(\"EUR\");\n}\n";
    write(root, "tests/OrderBeside.sharp", beside);

    let summary = renamed(root, ["Order.total", "grandTotal"]);

    assert_eq!(summary, "Renamed App.Shop.Order.total to grandTotal: 3 uses in 3 files.\n");
    let tested = read(root, "tests/OrderTotals.sharp");
    assert!(tested.contains("order.grandTotal(\"EUR\")"), "{tested}");
    let beside = read(root, "tests/OrderBeside.sharp");
    assert!(beside.contains("order.grandTotal(\"EUR\")"), "{beside}");
}

#[test]
fn a_move_rewrites_a_tests_import() {
    let project = shop();
    let root = project.path();
    let manifest = "{\"type\": \"library\", \"autoload\": {\"psr-4\": {\"App\\\\\": \"app/\"}}, \
                    \"autoload-dev\": {\"psr-4\": {\"Tests\\\\\": \"tests/\"}}}\n";
    write(root, "composer.json", manifest);
    write(root, "tests/OrderTotals.sharp", TESTED);

    let output = sharp(root, &["move", "App.Shop.Order", "App.Sales"]);

    assert!(output.status.success(), "{}", printed(&output));
    let tested = read(root, "tests/OrderTotals.sharp");
    assert!(tested.contains("import App.Sales.Order;"), "{tested}");
}

#[test]
fn a_rename_in_a_library_reaches_the_other_project_of_its_workspace() {
    let project = tempfile::tempdir().unwrap();
    let root = project.path();
    write(root, "sharp.toml", "[workspace]\nname = \"acme/all\"\nmembers = [\"money\", \"shop\"]\n");
    let money = "[workspace]\nname = \"acme/money\"\nnamespace = \"Money\"\nroot = \"..\"\nlibrary = true\n";
    write(root, "money/sharp.toml", money);
    write(
        root,
        "money/app/Cents.sharp",
        "namespace Money;\n\npublic static class Cents\n{\n    public static int of(int a) => a * 100;\n}\n",
    );
    let shop = "[workspace]\nname = \"acme/shop\"\nnamespace = \"Shop\"\nroot = \"..\"\n\n\
                [dependencies]\n\"acme/money\" = { path = \"../money\" }\n";
    write(root, "shop/sharp.toml", shop);
    write(
        root,
        "shop/app/Till.sharp",
        "namespace Shop;\n\nimport Money.Cents;\n\npublic static class Till\n{\n    public static int one() => Cents.of(1);\n}\n",
    );

    let output = sharp(&root.join("money"), &["rename", "Cents.of", "from"]);

    assert!(output.status.success(), "{}", printed(&output));
    assert_eq!(String::from_utf8_lossy(&output.stdout), "Renamed Money.Cents.of to from: 1 use in 1 file.\n");
    let till = read(root, "shop/app/Till.sharp");
    assert!(till.contains("Cents.from(1)"), "{till}");
}

#[test]
fn a_namespaces_move_leaves_a_test_of_that_namespace_in_the_test_folder() {
    let project = tempfile::tempdir().unwrap();
    let root = project.path();
    write(root, "sharp.toml", "[workspace]\nname = \"acme/shop\"\nnamespace = \"App\"\n");
    write(
        root,
        "app/Shop/Order.sharp",
        "namespace App.Shop;\n\npublic class Order\n{\n    public int total() => 1;\n}\n",
    );
    write(
        root,
        "tests/Shop/OrderTest.sharp",
        "namespace App.Shop;\n\npublic class OrderTest\n{\n    public int of(Order order) => order.total();\n}\n",
    );

    let output = sharp(root, &["move", "App.Shop", "App.Sales"]);

    assert!(output.status.success(), "{}", printed(&output));
    assert!(read(root, "app/Sales/Order.sharp").starts_with("namespace App.Sales;"));
    let tested = read(root, "tests/Shop/OrderTest.sharp");
    assert!(tested.starts_with("namespace App.Sales;"), "{tested}");
}

#[test]
fn a_method_read_as_a_value_is_a_use_that_takes_the_new_name() {
    let project = shop();
    let root = project.path();
    let till = "namespace App.Shop;\n\npublic class Till\n{\n    public Function<string(string)> by(Order order) => \
                order.total;\n\n    public Function<int(int)> twice() => Till.double;\n\n    \
                private static int double(int cents) => cents * 2;\n}\n";
    write(root, "app/Shop/Till.sharp", till);

    let shown = sharp(root, &["show", "Till.double"]);
    let output = sharp(root, &["rename", "Order.total", "grandTotal"]);

    assert!(String::from_utf8_lossy(&shown.stdout).contains("1 use\n"), "{}", printed(&shown));
    assert!(output.status.success(), "{}", printed(&output));
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "Renamed App.Shop.Order.total to grandTotal: 2 uses in 2 files.\n"
    );
    assert!(
        read(root, "app/Shop/Till.sharp").contains("=> order.grandTotal;"),
        "{}",
        read(root, "app/Shop/Till.sharp")
    );
}

#[test]
fn a_call_in_the_projects_plain_php_takes_the_new_name() {
    let project = shop();
    let root = project.path();
    write(
        root,
        "app/report.php",
        "<?php\nfunction report(\\App\\Shop\\Order $order): string { return $order->total('EUR'); }\n",
    );

    let said = renamed(root, ["Order.total", "grandTotal"]);

    assert_eq!(said, "Renamed App.Shop.Order.total to grandTotal: 2 uses in 2 files.\n");
    assert!(read(root, "app/report.php").contains("$order->grandTotal('EUR')"), "{}", read(root, "app/report.php"));
}
