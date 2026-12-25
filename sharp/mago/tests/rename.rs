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

    errors.trim_start_matches(" INFO Silencing project version drift warning.\n").to_owned()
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
