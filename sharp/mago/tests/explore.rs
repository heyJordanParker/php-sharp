//! `sharp read`, `sharp search`, `sharp graph` and `sharp trace`: several whole files, matches, a class's surroundings and
//! the code a call runs, at once.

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
        "app/Commands.sharp:11: await this.checkout.pay();\n\
         app/Shop/Payments.sharp:5: void charge(int amount);\n\
         app/Shop/StripePayments.sharp:5: public void charge(int amount) {}\n"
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
fn trace_prints_what_a_call_runs_through_the_bound_class_and_the_listeners_and_nothing_else() {
    let project = shop();
    write(
        project.path(),
        "app/Shop/StripePayments.sharp",
        "namespace App.Shop;\n\npublic class StripePayments : Payments\n{\n    private int cents = 100;\n\n    public void charge(int amount) => this.send(amount * this.cents);\n\n    public void refund(int amount) {}\n\n    private void send(int cents) {}\n}\n",
    );
    write(
        project.path(),
        "app/Shop/FreePayments.sharp",
        "namespace App.Shop;\n\npublic class FreePayments : Payments\n{\n    public void charge(int amount) {}\n}\n",
    );
    compile(project.path());

    let output = sharp(project.path(), &["trace", "Checkout.pay"]);

    assert!(output.status.success(), "{}", printed(&output));
    assert_eq!(
        stdout(&output),
        "# App.Shop.Checkout.pay, called by Commands.main (app/Commands.sharp:11)\n\
         === app/Shop/Checkout.sharp ===\n\
         3\tpublic class Checkout\n\
         4\t{\n\
         5\t    public Checkout(private Payments payments) {}\n\
         7\t    public async void pay()\n\
         8\t    {\n\
         9\t        this.payments.charge(3);\n\
         10\t        await emit new OrderPaid(3);\n\
         11\t    }\n\
         12\t}\n\
         === app/Shop/OrderPaid.sharp ===\n\
         3\tinternal event OrderPaid(int orderId);\n\
         === app/Shop/Payments.sharp ===\n\
         3\tpublic interface Payments\n\
         4\t{\n\
         5\t    void charge(int amount);\n\
         6\t}\n\
         === app/Shop/StripePayments.sharp ===\n\
         3\tpublic class StripePayments : Payments\n\
         4\t{\n\
         5\t    private int cents = 100;\n\
         7\t    public void charge(int amount) => this.send(amount * this.cents);\n\
         11\t    private void send(int cents) {}\n\
         \x20 not run: refund\n\
         12\t}\n\
         === app/Shop/Receipts.sharp ===\n\
         3\tinternal class Receipts\n\
         4\t{\n\
         5\t    private void send(OrderPaid paid) on OrderPaid {}\n\
         6\t}\n\
         === app/Module.sharp ===\n\
         8\t    singleton Payments = StripePayments;\n\
         ===\n\
         Complete: every method of the project the code above calls is printed.\n"
    );
}

#[test]
fn trace_names_what_runs_past_the_limit() {
    let project = shop();

    let shown = stdout(&sharp(project.path(), &["trace", "Checkout.pay", "--limit", "450"]));

    assert!(shown.contains("10\t        await emit new OrderPaid(3);\n"), "{shown}");
    assert!(!shown.contains("=== app/Shop/StripePayments.sharp"), "{shown}");
    assert!(shown.contains("Called too, on the next pages: OrderPaid, Payments.charge"), "{shown}");
    assert!(!shown.contains("Complete:"), "{shown}");
}

#[test]
fn trace_prints_each_part_of_the_code_on_one_page_and_the_last_says_it_is_complete() {
    let project = shop();
    let page =
        |page: &str| stdout(&sharp(project.path(), &["trace", "Checkout.pay", "--limit", "450", "--page", page]));
    let whole = stdout(&sharp(project.path(), &["trace", "Checkout.pay"]));

    let first = page("1");
    let count: usize = first
        .split_once("\nPage 1 of ")
        .and_then(|(_, rest)| rest.split_once(','))
        .and_then(|(count, _)| count.parse().ok())
        .expect("the first page says how many there are");
    let pages: Vec<String> = (1..=count).map(|number| page(&number.to_string())).collect();
    let past = sharp(project.path(), &["trace", "Checkout.pay", "--limit", "450", "--page", "99"]);

    let code = |text: &str| {
        let mut lines: Vec<String> = text
            .lines()
            .filter(|line| line.starts_with(|first: char| first.is_ascii_digit()))
            .map(str::to_owned)
            .collect();
        lines.sort();
        lines
    };
    assert!(count > 1, "{first}");
    assert!(
        first.contains("To read on, run `sharp trace Checkout.pay --limit 450 --page 2`")
            && first.contains(&format!("--page {count}`")),
        "{first}"
    );
    assert_eq!(code(&pages.concat()), code(&whole));
    assert!(pages[1].starts_with(&format!("# Page 2 of {count}\n")), "{}", pages[1]);
    assert!(
        pages[count - 1].contains(&format!("Complete: every method of the project the code on these {count} pages"))
    );
    assert!(!past.status.success());
    assert!(String::from_utf8_lossy(&past.stderr).contains(&format!("the code takes {count} pages")));
}

#[test]
fn trace_of_an_unknown_name_fails() {
    let project = shop();

    let output = sharp(project.path(), &["trace", "Checkout.refund"]);

    assert_eq!(output.status.code(), Some(1), "{}", printed(&output));
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("nothing is named `Checkout.refund`"),
        "{}",
        printed(&output)
    );
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("The project starts at App.Commands.main.\n"),
        "{}",
        printed(&output)
    );
    assert_eq!(stdout(&output), "");
}

#[test]
fn trace_follows_a_computed_property_and_names_a_call_of_a_held_function() {
    let project = shop();
    write(
        project.path(),
        "app/Shop/Till.sharp",
        "namespace App.Shop;\n\npublic class Till\n{\n    public Till(private Basket basket, private Function<int(int)> round) {}\n\n    public int due() => this.round(this.basket.total);\n}\n",
    );
    write(
        project.path(),
        "app/Shop/Basket.sharp",
        "namespace App.Shop;\n\npublic class Basket\n{\n    public int total => this.sum();\n\n    private int sum() => 3;\n\n    public void clear() {}\n}\n",
    );

    let output = sharp(project.path(), &["trace", "Till.due"]);
    let shown = stdout(&output);

    assert!(shown.contains("7\t    private int sum() => 3;\n  not printed: clear\n"), "{}", printed(&output));
    assert!(
        shown.contains("Not followed, because a property holds the function: round (app/Shop/Till.sharp:7)\n"),
        "{shown}"
    );
    assert!(!shown.contains("Complete:"), "{shown}");
}

#[test]
fn trace_of_a_method_on_the_wrong_class_prints_the_methods_of_that_name() {
    let project = shop();

    let output = sharp(project.path(), &["trace", "Basket.pay"]);

    assert!(output.status.success(), "{}", printed(&output));
    assert!(String::from_utf8_lossy(&output.stderr).contains("nothing is named `Basket.pay`."), "{}", printed(&output));
    assert!(stdout(&output).starts_with("# App.Shop.Checkout.pay, called by "), "{}", printed(&output));
}

#[test]
fn trace_names_a_helper_the_whole_project_calls_and_prints_it_when_asked() {
    let project = shop();
    write(
        project.path(),
        "app/Cents.sharp",
        "namespace App;\n\npublic static class Cents\n{\n    public static int of(int euros) => euros * 100;\n}\n",
    );
    for number in 0..13 {
        write(
            project.path(),
            &format!("app/Price{number}.sharp"),
            &format!(
                "namespace App;\n\npublic class Price{number}\n{{\n    public int cents() => Cents.of({number});\n}}\n"
            ),
        );
    }

    let price = stdout(&sharp(project.path(), &["trace", "Price3.cents"]));
    let cents = stdout(&sharp(project.path(), &["trace", "Cents.of"]));

    assert!(price.contains("Called too, and helpers of the whole project: Cents.of\n"), "{price}");
    assert!(!price.contains("=== app/Cents.sharp"), "{price}");
    assert!(cents.contains("5\t    public static int of(int euros) => euros * 100;\n"), "{cents}");
}

#[test]
fn trace_runs_the_class_a_symbol_names_where_several_could() {
    let project = shop();
    write(project.path(), "app/Module.sharp", "namespace App;\n\nmodule\n{\n}\n");
    write(
        project.path(),
        "app/Shop/FreePayments.sharp",
        "namespace App.Shop;\n\npublic class FreePayments : Payments\n{\n    public void charge(int amount) {}\n}\n",
    );
    write(
        project.path(),
        "app/Shop/Till.sharp",
        "namespace App.Shop;\n\npublic abstract class Till\n{\n    public void ring() => this.open();\n\n    protected abstract void open();\n}\n",
    );
    for (name, line) in [("FrontTill", "1"), ("BackTill", "2")] {
        write(
            project.path(),
            &format!("app/Shop/{name}.sharp"),
            &format!(
                "namespace App.Shop;\n\npublic class {name} : Till\n{{\n    private int number = {line};\n\n    protected override void open() {{}}\n}}\n"
            ),
        );
    }

    let every = stdout(&sharp(project.path(), &["trace", "Checkout.pay"]));
    let one = stdout(&sharp(project.path(), &["trace", "Checkout.pay", "FreePayments.pay"]));
    let inherited = stdout(&sharp(project.path(), &["trace", "FrontTill.ring"]));

    assert!(every.contains("=== app/Shop/StripePayments.sharp ===") && every.contains("FreePayments.sharp"), "{every}");
    assert_eq!(one.matches("# App.Shop.Checkout.pay").count(), 1, "{one}");
    assert!(one.contains("=== app/Shop/FreePayments.sharp ===") && !one.contains("StripePayments.sharp"), "{one}");
    assert!(inherited.starts_with("# App.Shop.Till.ring\n"), "{inherited}");
    assert!(inherited.contains("=== app/Shop/FrontTill.sharp ===") && !inherited.contains("BackTill"), "{inherited}");
}

#[test]
fn trace_follows_a_method_the_code_reads_as_a_value() {
    let project = shop();
    write(
        project.path(),
        "app/Shop/Desk.sharp",
        "namespace App.Shop;\n\npublic class Desk\n{\n    public Desk(private Till till) {}\n\n    public int serve() => Desk.twice(this.open) + Desk.twice(this.till.ring) + Desk.twice(Till.idle);\n\n    public string label() => nameof(this.close);\n\n    private int open() => 1;\n\n    private int close() => 2;\n\n    private static int twice(Function<int()> step) => step() + step();\n}\n",
    );
    write(
        project.path(),
        "app/Shop/Till.sharp",
        "namespace App.Shop;\n\npublic class Till\n{\n    public int ring() => 3;\n\n    public static int idle() => 4;\n}\n",
    );

    let serve = stdout(&sharp(project.path(), &["trace", "Desk.serve"]));
    let label = stdout(&sharp(project.path(), &["trace", "Desk.label"]));

    assert!(serve.contains("11\t    private int open() => 1;\n"), "{serve}");
    assert!(serve.contains("5\t    public int ring() => 3;\n"), "{serve}");
    assert!(serve.contains("7\t    public static int idle() => 4;\n"), "{serve}");
    assert!(!label.contains("private int close()"), "{label}");
}

#[test]
fn trace_follows_plain_php_and_says_what_it_cannot_see_there() {
    let project = shop();
    write(
        project.path(),
        "app/Shop/Legacy.php",
        "<?php\n\nnamespace App\\Shop;\n\nclass Legacy\n{\n    public function pay(): int\n    {\n        return $this->cents();\n    }\n\n    /**\n     * The price.\n     */\n    private function cents(): int\n    {\n        return 3;\n    }\n}\n",
    );

    let shown = stdout(&sharp(project.path(), &["trace", "Legacy.pay"]));

    assert!(
        shown.contains(
            "Plain PHP, where a call by a name in a string is not followed: Legacy.pay (app/Shop/Legacy.php:7), Legacy.cents (app/Shop/Legacy.php:15)\n"
        ),
        "{shown}"
    );
    assert!(shown.contains("12\t    /**\n13\t     * The price.\n"), "{shown}");
    assert!(shown.contains("17\t        return 3;\n"), "{shown}");
    assert!(!shown.contains("Complete:"), "{shown}");
}

#[test]
fn trace_prints_the_data_the_code_names_and_lists_no_helper_of_a_library() {
    let project = shop();
    write(
        project.path(),
        "app/Shop/Places.sharp",
        "namespace App.Shop;\n\npublic static class Places\n{\n    public static string home { get; } = \"/home\";\n}\n",
    );
    for number in 0..14 {
        write(
            project.path(),
            &format!("app/Shop/Stop{number}.sharp"),
            &format!(
                "namespace App.Shop;\n\npublic class Stop{number}\n{{\n    public int at() => [Places.home].count();\n}}\n"
            ),
        );
    }

    let shown = stdout(&sharp(project.path(), &["trace", "Stop3.at"]));

    assert!(shown.contains("5\t    public static string home { get; } = \"/home\";\n"), "{shown}");
    assert!(shown.contains("Complete:"), "{shown}");
}

#[test]
fn trace_of_no_name_prints_the_code_from_the_projects_main() {
    let project = shop();

    let shown = stdout(&sharp(project.path(), &["trace"]));

    assert!(shown.starts_with("# App.Commands.main\n"), "{shown}");
    assert!(shown.contains("=== app/Shop/StripePayments.sharp ===\n"), "{shown}");
    assert!(shown.contains("Complete:"), "{shown}");
}

#[test]
fn trace_takes_a_name_two_classes_have_from_the_namespace_of_the_other_names() {
    let project = shop();
    for space in ["Shop", "Depot"] {
        write(
            project.path(),
            &format!("app/{space}/Shelf.sharp"),
            &format!("namespace App.{space};\n\npublic class Shelf\n{{\n    public int count() => 1;\n}}\n"),
        );
    }

    let beside = sharp(project.path(), &["trace", "Shelf.count", "Checkout.pay"]);
    let alone = sharp(project.path(), &["trace", "Shelf.count"]);
    write(
        project.path(),
        "app/Depot/Crate.sharp",
        "namespace App.Depot;\n\npublic class Crate\n{\n    public int count() => 2;\n}\n",
    );
    write(
        project.path(),
        "app/Yard/Crate.sharp",
        "namespace App.Yard;\n\npublic class Crate\n{\n    public int count() => 3;\n}\n",
    );
    let both = sharp(project.path(), &["trace", "Shelf", "Crate"]);

    assert!(beside.status.success(), "{}", printed(&beside));
    assert!(stdout(&beside).contains("=== app/Shop/Shelf.sharp ===\n"), "{}", printed(&beside));
    assert!(!stdout(&beside).contains("=== app/Depot/Shelf.sharp ===\n"), "{}", printed(&beside));
    assert!(String::from_utf8_lossy(&alone.stderr).contains("2 declarations end in"), "{}", printed(&alone));
    assert!(!String::from_utf8_lossy(&alone.stderr).contains("The project starts at"), "{}", printed(&alone));
    assert!(stdout(&both).contains("=== app/Depot/Shelf.sharp ===\n"), "{}", printed(&both));
    assert!(stdout(&both).contains("=== app/Depot/Crate.sharp ===\n"), "{}", printed(&both));
}

#[test]
fn trace_prints_the_dispose_the_container_runs_on_a_service_it_keeps() {
    let project = shop();
    for (name, body) in [("Visit", "1"), ("Ticket", "2"), ("Receipt", "3")] {
        write(
            project.path(),
            &format!("app/Desk/{name}.sharp"),
            &format!(
                "namespace App.Desk;\n\nimport Sharp.Disposable;\n\npublic class {name} : Disposable\n{{\n    public void dispose()\n    {{\n        {name}.end();\n    }}\n\n    private static int end() => {body};\n}}\n"
            ),
        );
    }
    write(
        project.path(),
        "app/Desk/Desk.sharp",
        "namespace App.Desk;\n\nimport Sharp.Disposable;\n\npublic class Desk : Disposable\n{\n    public Desk(private Visit visit, private Ticket ticket) {}\n\n    public int serve() => 4;\n\n    public void dispose()\n    {\n        this.ticket.dispose();\n    }\n}\n",
    );
    write(
        project.path(),
        "app/Desk/Module.sharp",
        "namespace App.Desk;\n\nmodule\n{\n    scoped Visit = Visit;\n    transient Ticket = Ticket;\n    scoped Receipt = Receipt;\n}\n",
    );

    let shown = stdout(&sharp(project.path(), &["trace", "Desk.serve"]));

    assert!(shown.contains("12\t    private static int end() => 1;\n"), "{shown}");
    assert!(shown.contains("5\t    scoped Visit = Visit;\n"), "{shown}");
    assert!(!shown.contains("private static int end() => 2;"), "{shown}");
    assert!(!shown.contains("private static int end() => 3;"), "{shown}");
    assert!(shown.contains("Complete:"), "{shown}");
}

#[test]
fn trace_prints_a_static_constructor_with_its_class() {
    let project = shop();
    write(
        project.path(),
        "app/Shop/Rates.sharp",
        "namespace App.Shop;\n\npublic class Rates\n{\n    public static int base { get; } = 1;\n\n    static Rates()\n    {\n        Rates.base = Rates.read();\n    }\n\n    public static int of(int cents) => cents * Rates.base;\n\n    private static int read() => 2;\n}\n",
    );

    let shown = stdout(&sharp(project.path(), &["trace", "Rates.of"]));

    assert!(shown.contains("7\t    static Rates()\n"), "{shown}");
    assert!(shown.contains("14\t    private static int read() => 2;\n"), "{shown}");
    assert!(!shown.contains("not run:"), "{shown}");
}

#[test]
fn trace_past_the_limit_names_the_methods_to_ask_for_and_not_their_whole_class() {
    let project = shop();
    write(
        project.path(),
        "app/Shop/Desk.sharp",
        "namespace App.Shop;\n\npublic class Desk\n{\n    public Desk(private Till till) {}\n\n    public int serve() => this.till.ring();\n}\n",
    );
    write(
        project.path(),
        "app/Shop/Till.sharp",
        "namespace App.Shop;\n\npublic class Till\n{\n    private int drawer = 3;\n\n    public int ring() => this.count();\n\n    public int refund() => 4;\n\n    private int count() => this.drawer;\n}\n",
    );

    let shown = stdout(&sharp(project.path(), &["trace", "Desk.serve", "--limit", "330"]));

    assert!(shown.contains("7\t    public int serve() => this.till.ring();\n"), "{shown}");
    assert!(shown.contains("Called too, on the next pages: Till.count\n"), "{shown}");
}

#[test]
fn trace_prints_the_hash_a_map_keys_by_and_the_full_name_of_a_class_two_namespaces_have() {
    let project = shop();
    write(
        project.path(),
        "app/Shop/Spot.sharp",
        "namespace App.Shop;\n\npublic class Spot\n{\n    public Spot(public int row) {}\n\n    public static bool operator ==(Spot a, Spot b) => a.row == b.row;\n\n    public int hash() => this.row;\n}\n",
    );
    write(
        project.path(),
        "app/Shop/Board.sharp",
        "namespace App.Shop;\n\npublic class Board\n{\n    public Map<Spot, int> first() => [new Spot(1): 1];\n}\n",
    );
    for space in ["Shop", "Depot"] {
        write(
            project.path(),
            &format!("app/{space}/Shelf.sharp"),
            &format!("namespace App.{space};\n\npublic class Shelf\n{{\n    public int count() => 1;\n}}\n"),
        );
    }
    write(
        project.path(),
        "app/Shop/Desk.sharp",
        "namespace App.Shop;\n\npublic class Desk\n{\n    public Desk(private Shelf shelf) {}\n\n    public int serve() => this.shelf.count();\n}\n",
    );

    let board = stdout(&sharp(project.path(), &["trace", "Board.first"]));
    let desk = stdout(&sharp(project.path(), &["trace", "Desk.serve", "--limit", "210"]));

    assert!(board.contains("9\t    public int hash() => this.row;\n"), "{board}");
    assert!(board.contains("Complete:"), "{board}");
    assert!(desk.contains("Called too, on the next pages: App.Shop.Shelf.count\n"), "{desk}");
}

/// A shop that registers a method for each path, as a web app does for its routes.
fn desk() -> tempfile::TempDir {
    let project = shop();
    write(
        project.path(),
        "app/Shop/Paths.sharp",
        "namespace App.Shop;\n\npublic static class Paths\n{\n    public static string order { get; } = \"/orders/{id}\";\n\n    public static string refund { get; } = \"/refunds\";\n}\n",
    );
    write(
        project.path(),
        "app/Shop/Table.sharp",
        "namespace App.Shop;\n\npublic class Table\n{\n    public Table on(string path, Function<int()> handler)\n    {\n        if (path == \"\") {\n            throw new Exception(\"Table.on: the path is empty\");\n        }\n\n        return this;\n    }\n\n    public Table group(Function<int()> guard, Function<Table(Table)> routes) => routes(this);\n}\n",
    );
    write(
        project.path(),
        "app/Shop/Desk.sharp",
        "namespace App.Shop;\n\npublic class Desk\n{\n    public Table map() =>\n        new Table()\n            .group(this.guard, (Table guarded) => guarded.on(Paths.order, this.order))\n            .on(Paths.refund, this.refund)\n            .on(\"/health\", () => this.healthy());\n\n    private int guard() => 1;\n\n    private int order() => 2;\n\n    private int refund() => 3;\n\n    private int healthy() => 4;\n}\n",
    );

    project
}

#[test]
fn trace_of_a_routes_path_prints_the_method_it_runs_with_the_one_that_guards_it() {
    let project = desk();

    let order = stdout(&sharp(project.path(), &["trace", "/orders/{id}"]));
    let refund = stdout(&sharp(project.path(), &["trace", "/refunds"]));
    let health = stdout(&sharp(project.path(), &["trace", "/health"]));
    let seventh = stdout(&sharp(project.path(), &["trace", "/orders/7?page=2"]));

    assert!(
        order.starts_with("# \"/orders/{id}\" (app/Shop/Paths.sharp:5), used in Desk.map (app/Shop/Desk.sharp:7)\n"),
        "{order}"
    );
    assert!(order.contains("guarded.on(Paths.order, this.order)"), "{order}");
    assert!(order.contains("11\t    private int guard() => 1;\n"), "{order}");
    assert!(order.contains("13\t    private int order() => 2;\n"), "{order}");
    assert!(!order.contains("private int refund()"), "{order}");
    assert!(refund.contains("15\t    private int refund() => 3;\n"), "{refund}");
    assert!(!refund.contains("private int guard()"), "{refund}");
    assert!(health.contains(".on(\"/health\", () => this.healthy())"), "{health}");
    assert!(health.contains("private int healthy() => 4;\n"), "{health}");
    assert!(!health.contains("private int refund()"), "{health}");
    assert!(health.contains("  not run: guard, order, refund\n"), "{health}");
    assert!(seventh.contains("13\t    private int order() => 2;\n"), "{seventh}");
    assert!(!seventh.contains("private int refund()"), "{seventh}");
}

#[test]
fn trace_of_an_errors_message_prints_the_method_that_throws_it_and_who_calls_it() {
    let project = desk();

    let thrown = stdout(&sharp(project.path(), &["trace", "the path is empty"]));
    let nowhere = sharp(project.path(), &["trace", "no such text"]);
    write(
        project.path(),
        "app/Shop/Rows.sharp",
        "namespace App.Shop;\n\npublic class Rows\n{\n    public string all() => \"SELECT id FROM rows\";\n}\n",
    );
    let selected = stdout(&sharp(project.path(), &["trace", "SELECT"]));

    assert!(thrown.starts_with("# App.Shop.Table.on, called by Desk.map (app/Shop/Desk.sharp:7), "), "{thrown}");
    assert!(thrown.contains("7\t        if (path == \"\") {\n"), "{thrown}");
    assert!(selected.starts_with("# App.Shop.Rows.all\n"), "{selected}");
    assert!(!nowhere.status.success(), "{}", printed(&nowhere));
    assert!(String::from_utf8_lossy(&nowhere.stderr).contains("no such text"), "{}", printed(&nowhere));
}

#[test]
fn trace_prints_a_static_field_where_the_code_reads_it_and_names_the_others() {
    let project = desk();

    let refund = stdout(&sharp(project.path(), &["trace", "/refunds"]));
    let paths = stdout(&sharp(project.path(), &["trace", "Paths"]));

    assert!(refund.contains("7\t    public static string refund { get; } = \"/refunds\";\n"), "{refund}");
    assert!(refund.contains("  not read: order\n8\t}\n"), "{refund}");
    assert!(!refund.contains("public static string order"), "{refund}");
    assert!(paths.contains("5\t    public static string order"), "{paths}");
    assert!(paths.contains("7\t    public static string refund"), "{paths}");
}

#[test]
fn trace_prints_a_static_field_that_runs_code_of_the_project_when_its_class_is_first_used() {
    let project = shop();
    write(
        project.path(),
        "app/Shop/Registry.sharp",
        "namespace App.Shop;\n\npublic class Registry\n{\n    private static Registry made = new Registry();\n\n    private static int most = 7;\n\n    // What a shop sells.\n    private static List<string> kinds = [\n        \"lamp\",\n        \"desk\",\n    ];\n\n    // How many were made.\n    public static int count() => 1;\n}\n",
    );

    let count = stdout(&sharp(project.path(), &["trace", "Registry.count"]));

    assert!(count.contains("5\t    private static Registry made = new Registry();\n"), "{count}");
    assert!(count.contains("  not read: most, kinds\n"), "{count}");
    assert!(!count.contains("lamp") && !count.contains("What a shop sells."), "{count}");
    assert!(count.contains("    // How many were made.\n"), "{count}");
}

#[test]
fn trace_of_a_file_and_a_line_prints_the_method_there() {
    let project = desk();
    let absolute = project.path().join("app/Shop/Desk.sharp:15").display().to_string();

    let guard = stdout(&sharp(project.path(), &["trace", "app/Shop/Desk.sharp:11"]));
    let refund = stdout(&sharp(project.path(), &["trace", &absolute]));
    let nowhere = sharp(project.path(), &["trace", "app/Shop/Desk.sharp:900"]);

    assert!(guard.starts_with("# App.Shop.Desk.guard, called by "), "{guard}");
    assert!(refund.starts_with("# App.Shop.Desk.refund, called by "), "{refund}");
    assert!(!nowhere.status.success(), "{}", printed(&nowhere));
}

#[test]
fn trace_says_what_runs_a_parse_the_code_does_not_call() {
    let project = shop();
    write(
        project.path(),
        "app/Shop/Coin.sharp",
        "namespace App.Shop;\n\npublic struct Coin\n{\n    public Coin(public int cents { get; }) {}\n\n    public int twice() => this.cents * 2;\n\n    public int half() => 1;\n\n    public static Result<Coin, ParseError> parse(Any? value) => Result.Ok(new Coin(1));\n}\n",
    );

    let twice = stdout(&sharp(project.path(), &["trace", "Coin.twice"]));

    assert!(twice.contains("  run only where data is read into it: parse\n"), "{twice}");
    assert!(twice.contains("  not run: half\n"), "{twice}");
}

#[test]
fn trace_puts_a_class_that_holds_data_alone_on_the_next_page_when_it_does_not_fit() {
    let project = shop();
    write(
        project.path(),
        "app/Shop/Receipt.sharp",
        "namespace App.Shop;\n\npublic class Receipt\n{\n    public Receipt(public int number { get; }, public string buyer { get; }, public string street { get; }) {}\n}\n",
    );
    write(
        project.path(),
        "app/Shop/Printer.sharp",
        "namespace App.Shop;\n\npublic class Printer\n{\n    public int print(Receipt receipt) => receipt.number;\n}\n",
    );

    let first = stdout(&sharp(project.path(), &["trace", "Printer.print", "--limit", "300"]));
    let second = stdout(&sharp(project.path(), &["trace", "Printer.print", "--limit", "300", "--page", "2"]));

    assert!(!first.contains("=== app/Shop/Receipt.sharp"), "{first}");
    assert!(first.contains("Called too, on the next pages: Receipt\n"), "{first}");
    assert!(second.contains("=== app/Shop/Receipt.sharp ===\n"), "{second}");
}
