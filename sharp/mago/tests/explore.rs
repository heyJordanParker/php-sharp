//! `sharp read`, `sharp search` and `sharp graph`: several whole files, matches and a class's surroundings at once.

use std::process::Output;

use mago_database::process;

use crate::common::compiling::command;
use crate::common::compiling::compile;
use crate::common::compiling::printed;
use crate::common::compiling::write;
use crate::show::sharp;

const CHECKOUT: &str = "namespace App.Shop;

public class Checkout
{
    public Checkout(private Payments payments) {}

    public async void pay()
    {
        this.payments.charge(3);
        await emit new OrderPaid(3);
    }
}
";

fn shop() -> tempfile::TempDir {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    write(root, "sharp.toml", "[workspace]\nname = \"app/shop\"\nversion = \"0.1.0\"\nnamespace = \"App\"\n");
    write(root, ".gitignore", "/.sharp/\n/notes/\n");
    write(root, "notes/todo.txt", "charge twice\n");
    write(
        root,
        "app/Commands.sharp",
        "namespace App;

import App.Shop.Checkout;

public class Commands
{
    public Commands(private Checkout checkout) {}

    public async void main()
    {
        await this.checkout.pay();
    }
}
",
    );
    write(
        root,
        "app/Module.sharp",
        "namespace App;

import App.Shop.Payments;
import App.Shop.StripePayments;

module
{
    singleton Payments = StripePayments;
}
",
    );
    write(root, "app/Shop/Checkout.sharp", CHECKOUT);
    write(
        root,
        "app/Shop/Payments.sharp",
        "namespace App.Shop;

public interface Payments
{
    void charge(int amount);
}
",
    );
    write(
        root,
        "app/Shop/StripePayments.sharp",
        "namespace App.Shop;

public class StripePayments : Payments
{
    public void charge(int amount) {}
}
",
    );
    write(
        root,
        "app/Shop/OrderPaid.sharp",
        "namespace App.Shop;

internal event OrderPaid(int orderId);
",
    );
    write(
        root,
        "app/Shop/Receipts.sharp",
        "namespace App.Shop;

internal class Receipts
{
    private void send(OrderPaid paid) on OrderPaid {}
}
",
    );
    write(
        root,
        "tests/Shop/CheckoutTests.sharp",
        "namespace App.Tests.Shop;

import App.Shop.Checkout;
import Sharp.Testing.Test;

public class CheckoutTests
{
    [Test]
    public async void pays(Checkout checkout)
    {
        await checkout.pay();
    }
}
",
    );

    directory
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn numbered(name: &str, contents: &str) -> String {
    let lines: Vec<String> = (1..).zip(contents.lines()).map(|(number, line)| format!("{number}\t{line}\n")).collect();

    format!("=== {name} ({} lines) ===\n{}", lines.len(), lines.concat())
}

#[test]
fn read_prints_each_target_whole_and_once() {
    let project = shop();
    compile(project.path());

    let output = sharp(project.path(), &["read", "Checkout", "app/Shop/Checkout.sharp", "App.Shop.Payments"]);

    assert!(output.status.success(), "{}", printed(&output));
    let payments = std::fs::read_to_string(project.path().join("app/Shop/Payments.sharp")).unwrap();
    assert_eq!(
        stdout(&output),
        numbered("app/Shop/Checkout.sharp", CHECKOUT) + &numbered("app/Shop/Payments.sharp", &payments)
    );
}

#[test]
fn read_prints_the_paths_alone_when_asked() {
    let project = shop();

    let output = sharp(project.path(), &["read", "Checkout", "app/Shop/Checkout.sharp", "Payments", "--paths"]);

    assert!(output.status.success(), "{}", printed(&output));
    assert_eq!(stdout(&output), "app/Shop/Checkout.sharp\napp/Shop/Payments.sharp\n");
}

#[test]
fn read_names_every_declaration_an_ambiguous_name_ends_and_reads_the_rest() {
    let project = shop();
    write(project.path(), "app/Other/Checkout.sharp", "namespace App.Other;\n\npublic class Checkout\n{\n}\n");

    let output = sharp(project.path(), &["read", "Checkout", "Payments"]);

    assert_eq!(output.status.code(), Some(1), "{}", printed(&output));
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("2 declarations end in `Checkout`: App.Other.Checkout and App.Shop.Checkout."),
        "{}",
        printed(&output)
    );
    assert!(stdout(&output).starts_with("=== app/Shop/Payments.sharp (6 lines) ===\n"), "{}", printed(&output));
}

#[test]
fn search_prints_the_lines_that_hold_a_pattern_outside_ignored_files_and_tests() {
    let project = shop();

    let output = sharp(project.path(), &["search", "charge\\(int", "\\.pay\\(\\);"]);

    assert!(output.status.success(), "{}", printed(&output));
    assert_eq!(
        stdout(&output),
        "app/Commands.sharp:11 in Commands.main: await this.checkout.pay();\n\
         app/Shop/Payments.sharp:5 in Payments.charge: void charge(int amount);\n\
         app/Shop/StripePayments.sharp:5 in StripePayments.charge: public void charge(int amount) {}\n"
    );
}

#[test]
fn search_reads_each_file_it_found_whole_and_the_tests_when_asked() {
    let project = shop();

    let output = sharp(project.path(), &["search", "\\.pay\\(", "--include-tests", "--files-only", "--read"]);

    assert!(output.status.success(), "{}", printed(&output));
    let shown = stdout(&output);
    assert!(
        shown.starts_with("app/Commands.sharp\ntests/Shop/CheckoutTests.sharp\n\n=== app/Commands.sharp"),
        "{shown}"
    );
    assert!(shown.contains("=== tests/Shop/CheckoutTests.sharp (13 lines) ===\n"), "{shown}");
}

#[test]
fn graph_shows_the_callers_what_is_reached_the_listeners_the_tests_and_the_file() {
    let project = shop();
    compile(project.path());

    let output = sharp(project.path(), &["graph", "Checkout"]);

    assert!(output.status.success(), "{}", printed(&output));
    assert_eq!(
        stdout(&output),
        "# Graph: App.Shop.Checkout (depth=1)\n\
         Incoming: <- app/Commands.sharp\n\
         Downstream: Payments (app/Shop/Payments.sharp), OrderPaid (app/Shop/OrderPaid.sharp), \
         StripePayments (app/Shop/StripePayments.sharp), Receipts (app/Shop/Receipts.sharp)\n\
         Events: OrderPaid -> Receipts.send\n\
         Related tests: tests/Shop/CheckoutTests.sharp\n\
         Nearest test: tests/Shop/CheckoutTests.sharp\n\
         \x20 [Test]\n\
         \x20 public async void pays(Checkout checkout)\n"
            .to_owned()
            + &numbered("app/Shop/Checkout.sharp", CHECKOUT)
    );
}

#[test]
fn graph_leaves_out_what_it_is_told_to() {
    let project = shop();

    let output = sharp(project.path(), &["graph", "Checkout", "--depth", "0", "--no-entry", "--no-tests"]);

    assert!(output.status.success(), "{}", printed(&output));
    assert_eq!(stdout(&output), "# Graph: App.Shop.Checkout (depth=0)\nIncoming: <- app/Commands.sharp\n");
}

#[test]
fn graph_follows_what_a_module_binds_and_no_other_class_of_a_reached_parent() {
    let project = shop();
    write(project.path(), "app/Shop/Gateway.sharp", "namespace App.Shop;\n\ninternal abstract class Gateway\n{\n}\n");
    write(
        project.path(),
        "app/Shop/StripePayments.sharp",
        "namespace App.Shop;\n\npublic class StripePayments : Gateway, Payments\n{\n    public void charge(int amount) {}\n}\n",
    );
    write(
        project.path(),
        "app/Shop/Refunds.sharp",
        "namespace App.Shop;\n\ninternal class Refunds : Gateway, Payments\n{\n    public void charge(int amount) {}\n}\n",
    );

    let near = stdout(&sharp(project.path(), &["graph", "Checkout", "--no-entry"]));
    let far = stdout(&sharp(project.path(), &["graph", "Checkout", "--no-entry", "--depth", "2"]));

    assert!(near.contains("Receipts (app/Shop/Receipts.sharp)\n"), "{near}");
    assert!(!near.contains("Refunds") && !far.contains("Refunds"), "{far}");
    assert!(far.contains("Receipts (app/Shop/Receipts.sharp), Gateway (app/Shop/Gateway.sharp)\n"), "{far}");
}

#[test]
fn graph_lists_the_listen_methods_of_a_reached_event() {
    let project = shop();
    write(
        project.path(),
        "app/Shop/Listen.sharp",
        "namespace App.Shop;\n\nimport Attribute;\n\n[Attribute]\npublic class Listen\n{\n}\n",
    );
    write(
        project.path(),
        "app/Shop/Shipping.sharp",
        "namespace App.Shop;\n\ninternal class Shipping\n{\n    [Listen]\n    public void ship(OrderPaid paid) {}\n}\n",
    );

    let shown = stdout(&sharp(project.path(), &["graph", "Checkout", "--no-entry"]));

    assert!(shown.contains("Events: OrderPaid -> Receipts.send, Shipping.ship\n"), "{shown}");
    assert!(shown.contains("Receipts (app/Shop/Receipts.sharp), Shipping (app/Shop/Shipping.sharp)\n"), "{shown}");
}

/// A test file of `shop` in `folder`, whose one test takes `class`.
fn test_of(project: &std::path::Path, folder: &str, name: &str, class: &str) {
    write(
        project,
        &format!("tests/{folder}/{name}.sharp"),
        &format!(
            "namespace App.Tests.{folder};\n\nimport App.Shop.{class};\nimport Sharp.Testing.Test;\n\npublic class {name}\n{{\n    [Test]\n    public void holds({class} subject) {{}}\n}}\n"
        ),
    );
}

#[test]
fn graph_names_the_tests_of_the_declaration_and_its_events_and_none_of_what_else_it_reaches() {
    let project = shop();
    test_of(project.path(), "Shop", "StripePaymentsTests", "StripePayments");
    test_of(project.path(), "Shop", "OrderPaidTests", "OrderPaid");
    test_of(project.path(), "Shop", "ReceiptsTests", "Receipts");

    let shown = stdout(&sharp(project.path(), &["graph", "Checkout", "--no-entry"]));

    assert!(
        shown.contains(
            "Related tests: tests/Shop/CheckoutTests.sharp, tests/Shop/OrderPaidTests.sharp, \
             tests/Shop/ReceiptsTests.sharp\n"
        ),
        "{shown}"
    );
}

#[test]
fn graph_names_the_test_nearest_to_the_declarations_folder() {
    let project = shop();
    test_of(project.path(), "Alpha", "AlphaTests", "Payments");
    test_of(project.path(), "Shop", "BasketTests", "Payments");
    write(project.path(), "tests/Shop/Aids.sharp", "namespace App.Tests.Shop;\n\npublic class Aids\n{\n}\n");

    let shown = stdout(&sharp(project.path(), &["graph", "Checkout", "--no-entry"]));

    assert!(shown.contains("\nNearest test: tests/Shop/BasketTests.sharp\n"), "{shown}");
}

#[test]
fn graph_prints_the_nearest_tests_module_and_first_test() {
    let project = shop();
    write(
        project.path(),
        "tests/Shop/AaaTests.sharp",
        "namespace App.Tests.Shop;\n\nimport App.Shop.Payments;\nimport App.Shop.StripePayments;\nimport Sharp.Testing.Test;\n\nmodule : App.Shop\n{\n    singleton Payments = StripePayments;\n}\n\npublic class AaaTests\n{\n    public void helps() {}\n\n    [Test]\n    public void first(Payments payments)\n    {\n    }\n\n    [Test]\n    public void second() {}\n}\n",
    );

    let shown = stdout(&sharp(project.path(), &["graph", "Checkout", "--no-entry"]));

    assert!(
        shown.ends_with(
            "Nearest test: tests/Shop/AaaTests.sharp\n\
             \x20 module : App.Shop\n\
             \x20 {\n\
             \x20     singleton Payments = StripePayments;\n\
             \x20 }\n\
             \x20 [Test]\n\
             \x20 public void first(Payments payments)\n"
        ),
        "{shown}"
    );
}

#[test]
fn a_build_error_carries_what_the_fix_needs_from_the_other_file() {
    let project = shop();
    write(
        project.path(),
        "app/Shop/Till.sharp",
        "namespace App.Shop;\n\npublic class Till\n{\n    public void ring(Checkout checkout, Payments payments)\n    {\n        checkout.refund();\n        payments.charge();\n        payments.charge(1, 2);\n        payments.charge(\"three\");\n    }\n}\n",
    );

    let output = process::output(command(project.path(), "never").env("MAGO_REPORTING_FORMAT", "rich")).unwrap();
    let shown = printed(&output);

    assert!(shown.contains("`Checkout` has `parse` and `pay`."), "{shown}");
    assert_eq!(shown.matches("void charge(int amount);").count(), 3, "{shown}");
    assert_eq!(shown.matches("app/Shop/Payments.sharp:5").count(), 3, "{shown}");
}

#[test]
fn search_appends_only_the_sharp_files_and_lists_every_match() {
    let project = shop();
    write(project.path(), "docs/payments.md", "Call `.pay(` once.\n");

    let shown = stdout(&sharp(project.path(), &["search", "\\.pay\\(", "--read"]));

    assert!(shown.contains("docs/payments.md:1: Call `.pay(` once.\n"), "{shown}");
    assert!(shown.contains("=== app/Commands.sharp ("), "{shown}");
    assert!(!shown.contains("=== docs/"), "{shown}");
}

#[test]
fn trace_prints_everything_a_method_runs_once_under_its_class() {
    let project = shop();
    compile(project.path());

    let output = sharp(project.path(), &["trace", "Commands.main"]);

    assert!(output.status.success(), "{}", printed(&output));
    assert_eq!(
        stdout(&output),
        "
=== app/Commands.sharp
public class Commands
7 public Commands(private Checkout checkout) {}
9 public async void main()
{
 await this.checkout.pay();
}

=== app/Shop/Checkout.sharp
public class Checkout
5 public Checkout(private Payments payments) {}
7 public async void pay()
{
 this.payments.charge(3);
 await emit new OrderPaid(3);
}

=== app/Shop/Payments.sharp
public interface Payments
5 void charge(int amount);
 -> StripePayments

=== app/Shop/StripePayments.sharp
public class StripePayments : Payments
5 public void charge(int amount) {}

=== app/Shop/OrderPaid.sharp
internal event OrderPaid(int orderId)

=== app/Shop/Receipts.sharp
internal class Receipts
5 private void send(OrderPaid paid) on OrderPaid {}
"
    );
}

#[test]
fn trace_names_what_runs_outside_the_methods_namespace_by_its_signature() {
    let project = shop();
    write(
        project.path(),
        "app/Mail/Mailer.sharp",
        "namespace App.Mail;

public class Mailer
{
    public void send(string to)
    {
        this.deliver(to);
    }

    private void deliver(string to) {}
}
",
    );
    write(
        project.path(),
        "app/Shop/Refund.sharp",
        "namespace App.Shop;

import App.Mail.Mailer;

public class Refund
{
    public Refund(private Mailer mailer) {}

    public void pay()
    {
        this.mailer.send(`a@b.c

        and more`);
    }
}
",
    );
    compile(project.path());

    let near = stdout(&sharp(project.path(), &["trace", "Refund.pay"]));
    let both = stdout(&sharp(project.path(), &["trace", "Refund.pay", "Mailer.send"]));

    assert!(
        near.ends_with(
            "
=== Outside
App.Mail.Mailer app/Mail/Mailer.sharp
 public void send(string to)
"
        ),
        "{near}"
    );
    assert!(near.contains(" this.mailer.send(`a@b.c\n\n        and more`);\n}\n"), "{near}");
    assert!(!both.contains("=== Outside"), "{both}");
    assert!(both.contains("10 private void deliver(string to) {}\n"), "{both}");
}

#[test]
fn trace_names_each_class_that_writes_a_method_and_follows_the_one_the_app_binds() {
    let project = shop();
    write(
        project.path(),
        "app/Shop/PaperPayments.sharp",
        "namespace App.Shop;

public class PaperPayments : Payments
{
    public void charge(int amount) {}
}
",
    );
    compile(project.path());

    let shown = stdout(&sharp(project.path(), &["trace", "Payments.charge"]));

    assert!(shown.starts_with("App.Shop.Payments.charge is called by Checkout.pay\n"), "{shown}");
    assert!(shown.contains("5 void charge(int amount);\n -> PaperPayments, StripePayments\n"), "{shown}");
    assert!(shown.contains("=== app/Shop/StripePayments.sharp\n"), "{shown}");
    assert!(!shown.contains("=== app/Shop/PaperPayments.sharp\n"), "{shown}");
}

#[test]
fn trace_prints_every_member_of_a_class_and_the_nearest_names_of_an_unknown_one() {
    let project = shop();
    write(
        project.path(),
        "app/Shop/State.sharp",
        "namespace App.Shop;

public enum State
{
    case Open;
    case Paid;
}
",
    );
    compile(project.path());

    let output = sharp(project.path(), &["trace", "State", "Checkuot.pay"]);

    assert_eq!(output.status.code(), Some(1), "{}", printed(&output));
    assert_eq!(stdout(&output), "\n=== app/Shop/State.sharp\npublic enum State\n5 case Open;\n6 case Paid;\n");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("The nearest names are App.Shop.Checkout.pay.\n"),
        "{}",
        printed(&output)
    );
}

#[test]
fn trace_prints_a_view_as_it_is_written_and_names_the_classes_the_code_mentions() {
    let project = shop();
    write(project.path(), "app/Shop/Cart.sharp", "namespace App.Shop;\n\npublic class Cart {}\n");
    write(
        project.path(),
        "app/Pages/CartPage.sharphtml",
        "<h1>@this.title</h1>

@code {
    [Parameter] public string title { get; init; }
}
",
    );
    write(
        project.path(),
        "app/Pages/Pages.sharp",
        "namespace App.Pages;

import App.Shop.Cart;
import Sharp.Net.HttpResponse;

public class Pages
{
    public HttpResponse cart(Cart? cart) =>
        HttpResponse.html(new CartPage(title: cart is null ? \"Empty\" : \"Cart\"));
}
",
    );
    compile(project.path());

    let shown = stdout(&sharp(project.path(), &["trace", "Pages.cart"]));

    assert!(
        shown.ends_with(
            "
=== app/Pages/CartPage.sharphtml
1 <h1>@this.title</h1>
3 @code {
4     [Parameter] public string title { get; init; }
5 }

=== Outside
App.Shop.Cart app/Shop/Cart.sharp
"
        ),
        "{shown}"
    );
}
