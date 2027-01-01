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
 bound at app/Module.sharp:8: singleton Payments = StripePayments;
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
fn trace_within_a_namespace_names_what_runs_in_others_by_its_signature() {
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

    let near = stdout(&sharp(project.path(), &["trace", "--within", "App.Shop", "Refund.pay"]));
    let both = stdout(&sharp(project.path(), &["trace", "--within", "App.Shop", "Refund.pay", "Mailer.send"]));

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
    assert_eq!(both, stdout(&sharp(project.path(), &["trace", "Refund.pay", "Mailer.send"])));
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
    let tested = stdout(&sharp(project.path(), &["trace", "Checkout.pay"]));
    assert!(
        tested.starts_with(
            "App.Shop.Checkout.pay is called by Commands.main\nApp.Shop.Checkout.pay is tested by CheckoutTests\n"
        ),
        "{tested}"
    );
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
    write(
        project.path(),
        "app/Shop/Cart.sharp",
        "namespace App.Shop;\n\npublic class Cart\n{\n    public int count() => 1;\n}\n",
    );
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

#[test]
fn a_namespace_names_each_of_its_classes_and_a_graph_of_no_symbol_every_namespace() {
    let project = shop();
    compile(project.path());

    let map = stdout(&sharp(project.path(), &["graph"]));
    let graph = stdout(&sharp(project.path(), &["graph", "App.Shop"]));
    let paths = stdout(&sharp(project.path(), &["read", "--paths", "App.Shop"]));
    let trace = stdout(&sharp(project.path(), &["trace", "App.Shop"]));

    assert_eq!(
        map,
        "App app -> App.Shop
 Commands, Module
App.Shop app/Shop
 Checkout, OrderPaid, Payments, Receipts, StripePayments
"
    );
    assert_eq!(
        graph,
        "# Graph: App.Shop
Incoming: <- App

=== app/Shop/Checkout.sharp
public class Checkout
5 public Checkout(private Payments payments)
7 public async void pay()

=== app/Shop/OrderPaid.sharp
internal event OrderPaid(int orderId)

=== app/Shop/Payments.sharp
public interface Payments
5 void charge(int amount)

=== app/Shop/Receipts.sharp
internal class Receipts

=== app/Shop/StripePayments.sharp
public class StripePayments : Payments
5 public void charge(int amount)
"
    );
    assert_eq!(
        paths,
        "app/Shop/Checkout.sharp
app/Shop/OrderPaid.sharp
app/Shop/Payments.sharp
app/Shop/Receipts.sharp
app/Shop/StripePayments.sharp
"
    );
    assert!(trace.contains("7 public async void pay()\n{\n"), "{trace}");
    assert!(trace.contains("5 private void send(OrderPaid paid) on OrderPaid {}\n"), "{trace}");
}

/// The shop with a parent of two classes that each give it a method.
fn shop_with_gateways() -> tempfile::TempDir {
    let project = shop();
    write(
        project.path(),
        "app/Shop/Gateway.sharp",
        "namespace App.Shop;

public abstract class Gateway
{
    public void refund()
    {
        this.reach();
    }

    protected abstract void reach();
}
",
    );
    for name in ["Card", "Cash"] {
        write(
            project.path(),
            &format!("app/Shop/{name}Gateway.sharp"),
            &format!(
                "namespace App.Shop;

public class {name}Gateway : Gateway
{{
    protected override void reach() {{}}
}}
"
            ),
        );
    }
    compile(project.path());

    project
}

#[test]
fn trace_takes_a_method_through_the_class_that_inherits_it_and_runs_that_classs_own() {
    let project = shop_with_gateways();

    let shown = stdout(&sharp(project.path(), &["trace", "CashGateway.refund"]));

    assert!(shown.contains("5 public void refund()\n"), "{shown}");
    assert!(shown.contains(" -> CardGateway, CashGateway\n"), "{shown}");
    assert!(shown.contains("=== app/Shop/CashGateway.sharp\n"), "{shown}");
    assert!(!shown.contains("=== app/Shop/CardGateway.sharp\n"), "{shown}");
}

#[test]
fn a_member_a_class_does_not_have_is_answered_with_the_ones_it_has() {
    let project = shop_with_gateways();

    let output = sharp(project.path(), &["trace", "CashGateway.cancel"]);

    assert_eq!(output.status.code(), Some(1), "{}", printed(&output));
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("`App.Shop.CashGateway` has no `cancel`. Its members are reach and refund.\n"),
        "{}",
        printed(&output)
    );
}

#[test]
fn trace_follows_a_method_read_as_a_value_and_names_what_it_does_not_follow() {
    let project = shop();
    write(
        project.path(),
        "app/Shop/Steps.sharp",
        "namespace App.Shop;

public class Steps
{
    private Function<void()> last;

    public Steps()
    {
        this.last = this.close;
    }

    public void run()
    {
        const first = this.open;
        first();
        this.last();
    }

    private void open() {}

    private void close() {}

    public string name() => nameof(this.skipped);

    private void skipped() {}
}
",
    );
    compile(project.path());

    let run = stdout(&sharp(project.path(), &["trace", "Steps.run"]));
    let name = stdout(&sharp(project.path(), &["trace", "Steps.name"]));

    assert!(run.contains("19 private void open() {}\n"), "{run}");
    assert!(run.ends_with("\n=== Not followed\napp/Shop/Steps.sharp:16 the function `last` holds\n"), "{run}");
    assert!(!name.contains("private void skipped"), "{name}");
}

#[test]
fn a_name_php_sharp_code_has_is_no_class_of_a_php_extension() {
    let project = shop();
    write(
        project.path(),
        "app/Shop/ObjectId.sharp",
        "namespace App.Shop;\n\npublic class ObjectId\n{\n    public void fit() {}\n}\n",
    );
    compile(project.path());

    let output = sharp(project.path(), &["trace", "ObjectId.fit", "ObjectIdd.fit"]);
    let shown = sharp(project.path(), &["show", "ObjectId"]);

    assert!(stdout(&output).contains("5 public void fit() {}\n"), "{}", printed(&output));
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("The nearest names are App.Shop.ObjectId.fit.\n"),
        "{}",
        printed(&output)
    );
    assert!(shown.status.success(), "{}", printed(&shown));
}

#[test]
fn trace_of_the_standard_library_prints_its_code_and_of_a_php_function_fails() {
    let project = shop();
    compile(project.path());

    let library = sharp(project.path(), &["trace", "Jobs.enqueue"]);
    let function = sharp(project.path(), &["trace", "preg_match"]);

    assert!(stdout(&library).contains(" public async JobId enqueue("), "{}", printed(&library));
    assert_eq!(function.status.code(), Some(1), "{}", printed(&function));
    assert!(
        String::from_utf8_lossy(&function.stderr).contains("has no PHP# code to trace.\n"),
        "{}",
        printed(&function)
    );
}

#[test]
fn trace_follows_the_code_a_binding_builds_a_service_with() {
    let project = shop();
    write(
        project.path(),
        "app/Shop/StripePayments.sharp",
        "namespace App.Shop;

public class StripePayments : Payments
{
    public static StripePayments opened() => new StripePayments();

    public void charge(int amount) {}
}
",
    );
    let module = std::fs::read_to_string(project.path().join("app/Module.sharp")).unwrap();
    write(project.path(), "app/Module.sharp", &module.replace("= StripePayments;", "= StripePayments.opened();"));
    compile(project.path());

    let shown = stdout(&sharp(project.path(), &["trace", "Checkout.pay"]));

    assert!(shown.contains("5 public static StripePayments opened() => new StripePayments();\n"), "{shown}");
}

#[test]
fn trace_names_the_class_that_runs_an_interfaces_method_outside_the_namespace() {
    let project = shop();
    write(
        project.path(),
        "app/Mail/Fees.sharp",
        "namespace App.Mail;

import App.Shop.Payments;

public class Fees
{
    public Fees(private Payments payments) {}

    public void take()
    {
        this.payments.charge(1);
    }
}
",
    );
    compile(project.path());

    let shown = stdout(&sharp(project.path(), &["trace", "--within", "App.Mail", "Fees.take"]));

    assert!(
        shown.ends_with("App.Shop.Payments app/Shop/Payments.sharp\n void charge(int amount) -> StripePayments\n"),
        "{shown}"
    );
}

#[test]
fn trace_prints_the_data_the_code_names_with_the_cases_of_an_enum() {
    let project = shop();
    write(
        project.path(),
        "app/Shop/Desk.sharp",
        "namespace App.Shop;

public class Desk
{
    public string serve(Order order, State state) => `${order.total} ${state.name}`;
}
",
    );
    write(
        project.path(),
        "app/Shop/Order.sharp",
        "namespace App.Shop;

public struct Order
{
    public Order(public int total { get; }, public string note { get; }) {}
}
",
    );
    write(
        project.path(),
        "app/Shop/State.sharp",
        "namespace App.Shop;

public enum State
{
    case Open;
    case Paid;

    public bool isOpen() => this == State.Open;
}
",
    );
    compile(project.path());

    let shown = stdout(&sharp(project.path(), &["trace", "Desk.serve"]));

    assert!(shown.contains("5 public Order(public int total { get; }, public string note { get; }) {}\n"), "{shown}");
    assert!(shown.ends_with("public enum State\n5 case Open;\n6 case Paid;\n"), "{shown}");
}

#[test]
fn trace_prints_a_static_constructor_and_the_dispose_of_a_kept_service() {
    let project = shop();
    write(
        project.path(),
        "app/Shop/StripePayments.sharp",
        "namespace App.Shop;

import Sharp.Disposable;

public class StripePayments : Payments, Disposable
{
    private static int rate { get; set; } = 1;

    static StripePayments()
    {
        StripePayments.rate = StripePayments.read();
    }

    public void charge(int amount) {}

    public void dispose()
    {
        StripePayments.close();
    }

    private static int read() => 2;

    private static void close() {}
}
",
    );
    compile(project.path());

    let shown = stdout(&sharp(project.path(), &["trace", "Checkout.pay"]));

    assert!(shown.contains("9 static StripePayments()\n"), "{shown}");
    assert!(shown.contains("21 private static int read() => 2;\n"), "{shown}");
    assert!(shown.contains("23 private static void close() {}\n"), "{shown}");
}

#[test]
fn trace_follows_each_class_the_code_makes_and_what_the_library_calls_of_it() {
    let project = shop();
    write(
        project.path(),
        "app/Shop/Areas.sharp",
        "namespace App.Shop;

public class Areas
{
    public int sum()
    {
        List<Shape> shapes = [new Square(2), new Strip(3)];
        int sum = 0;
        for (const shape of shapes) {
            sum += shape.area() + shape.sides;
        }

        return sum;
    }
}
",
    );
    write(
        project.path(),
        "app/Shop/Shape.sharp",
        "namespace App.Shop;

public abstract class Shape
{
    public virtual int sides => 4;

    public abstract int area();
}
",
    );
    for (name, sides) in [("Square", "1"), ("Strip", "2"), ("Disc", "3")] {
        write(
            project.path(),
            &format!("app/Shop/{name}.sharp"),
            &format!(
                "namespace App.Shop;

public class {name} : Shape
{{
    public {name}(private int side) {{}}

    public override int sides => {sides};

    public override int area() => this.side * {sides};

    public int hash() => {sides};
}}
"
            ),
        );
    }
    compile(project.path());

    let shown = stdout(&sharp(project.path(), &["trace", "Areas.sum"]));

    assert!(shown.contains(" -> Disc, Square, Strip\n"), "{shown}");
    for sides in ["1", "2"] {
        assert!(shown.contains(&format!("public override int sides => {sides};\n")), "{shown}");
        assert!(shown.contains(&format!("public override int area() => this.side * {sides};\n")), "{shown}");
        assert!(shown.contains(&format!("public int hash() => {sides};\n")), "{shown}");
    }
    assert!(!shown.contains("=== app/Shop/Disc.sharp"), "{shown}");
}

#[test]
fn trace_of_a_test_runs_the_classes_its_own_module_binds() {
    let project = shop();
    write(
        project.path(),
        "tests/Shop/FakeTests.sharp",
        "namespace App.Tests.Shop;

import App.Shop.Checkout;
import App.Shop.Payments;
import Sharp.Testing.Test;

module : App.Shop
{
    singleton Payments = FakePayments;
}

public class FakePayments : Payments
{
    public void charge(int amount) {}
}

public class FakeTests
{
    [Test]
    public async void pays(Checkout checkout)
    {
        await checkout.pay();
    }
}
",
    );
    compile(project.path());

    let test = stdout(&sharp(project.path(), &["trace", "FakeTests.pays"]));
    let app = stdout(&sharp(project.path(), &["trace", "Commands.main"]));

    assert!(test.contains(" bound at tests/Shop/FakeTests.sharp:9: singleton Payments = FakePayments;\n"), "{test}");
    assert!(test.contains("14 public void charge(int amount) {}\n"), "{test}");
    assert!(!test.contains("=== app/Shop/StripePayments.sharp"), "{test}");
    assert!(app.contains("=== app/Shop/StripePayments.sharp"), "{app}");
    assert!(!app.contains("FakeTests.sharp"), "{app}");
}

#[test]
fn trace_follows_plain_php_and_says_what_it_cannot_see_there() {
    let project = shop();
    write(
        project.path(),
        "app/Shop/Legacy.php",
        "<?php

namespace App\\Shop;

class Legacy
{
    public function pay(): int
    {
        return $this->CENTS() * 2;
    }

    private function cents(): int
    {
        return 3;
    }
}
",
    );
    compile(project.path());

    let shown = stdout(&sharp(project.path(), &["trace", "Legacy.pay"]));

    assert!(shown.contains("12 private function cents(): int\n"), "{shown}");
    assert!(
        shown
            .contains("app/Shop/Legacy.php:7 `pay` is plain PHP, where a call by a name in a string is not followed\n"),
        "{shown}"
    );
}
