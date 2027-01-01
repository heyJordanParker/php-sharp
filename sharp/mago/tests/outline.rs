use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::process::Output;

use mago_database::process;
use serde_json::Value;
use serde_json::json;

use crate::common::compiling::compile;
use crate::common::compiling::compile_succeeds;
use crate::common::compiling::lawful_project;
use crate::common::compiling::printed;
use crate::common::compiling::write;

fn repository_file(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(path)
}

/// Runs `sharp debug outline --json --stdin-input <label> < <file>`, as a shell runs it, in an empty folder with no `mago.toml`, so a
/// run that read a project's configuration fails.
fn outline_stdin(label: &str, file: &Path) -> Output {
    let folder = tempfile::tempdir().unwrap();
    process::output(
        Command::new("sh")
            .args([
                "-c",
                r#"exec "$0" debug outline --json --stdin-input "$1" < "$2""#,
                env!("CARGO_BIN_EXE_sharp"),
                label,
            ])
            .arg(file)
            .current_dir(folder.path()),
    )
    .unwrap()
}

fn outline_of_source(label: &str, source: &str) -> (Output, Value) {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("source");
    std::fs::write(&file, source).unwrap();
    let output = outline_stdin(label, &file);
    let outline = serde_json::from_slice(&output.stdout).unwrap();

    (output, outline)
}

/// `sharp debug outline --json <path>` in the project at `root`, with the cache its compile used, so it reads that compile's
/// analysis.
fn outline_in(root: &Path, path: &str) -> Value {
    let output = process::output(
        Command::new(env!("CARGO_BIN_EXE_sharp"))
            .args(["debug", "outline", "--json", path])
            .env("XDG_CACHE_HOME", Path::new(env!("CARGO_TARGET_TMPDIR")).join("cache"))
            .current_dir(root),
    )
    .unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));

    serde_json::from_slice(&output.stdout).unwrap()
}

/// A library's `composer.json` that maps each namespace of `roots` to its folder, as `(namespace, folder)`, and
/// `App\` to `app/`.
fn mapping(roots: &[(&str, &str)]) -> (&'static str, String) {
    let roots: Vec<String> = std::iter::once(("App", "app/"))
        .chain(roots.iter().copied())
        .map(|(namespace, folder)| format!("\"{namespace}\\\\\": \"{folder}\""))
        .collect();

    ("composer.json", format!("{{\"type\": \"library\", \"autoload\": {{\"psr-4\": {{{}}}}}}}\n", roots.join(", ")))
}

/// Each call of `outline`, as its name, the type it names its callee on, and the declaration it runs.
fn calls(outline: &Value) -> Vec<(&str, &Value, &Value)> {
    outline["references"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|reference| reference["kind"] == "call")
        .map(|reference| (reference["name"].as_str().unwrap(), &reference["receiverType"], &reference["target"]))
        .collect()
}

/// A range as the Language Server Protocol writes it: 0-based lines, and characters in UTF-16 code units.
fn range(start_line: u32, start_character: u32, end_line: u32, end_character: u32) -> Value {
    json!({
        "start": {"line": start_line, "character": start_character},
        "end": {"line": end_line, "character": end_character}
    })
}

/// A member of a class, as the Language Server Protocol's `DocumentSymbol` and the outline's fields write it: `fields`
/// holds the ones a kind adds, as a method's `complexity` and `returnType`.
fn member(
    name: &str,
    kind: &str,
    detail: &str,
    range: Value,
    selection: Value,
    visibility: &str,
    fields: Value,
) -> Value {
    let mut member = json!({
        "name": name, "kind": kind, "detail": detail, "range": range, "selectionRange": selection,
        "visibility": visibility, "supertypes": [], "attributes": [], "children": []
    });
    member.as_object_mut().unwrap().extend(fields.as_object().unwrap().clone());

    member
}

#[test]
fn a_sharp_file_prints_its_symbols_imports_and_references() {
    let item = member(
        "TItem",
        "typeParameter",
        "TItem : DatabaseEntity",
        range(10, 30, 10, 52),
        range(10, 30, 10, 35),
        "public",
        json!({}),
    );
    let t = member("T", "typeParameter", "T", range(20, 19, 20, 20), range(20, 19, 20, 20), "public", json!({}));
    let shareable = member(
        "TItem",
        "typeParameter",
        "TItem : DatabaseEntity & Shareable",
        range(22, 24, 22, 58),
        range(22, 24, 22, 29),
        "public",
        json!({}),
    );
    let children = [
        member(
            "saved",
            "field",
            "private Map<string, DatabaseEntity> saved",
            range(6, 4, 6, 52),
            range(6, 40, 6, 45),
            "private",
            json!({"type": null}),
        ),
        member(
            "kinds",
            "field",
            "private Map<string, Class<DatabaseEntity>> kinds",
            range(8, 4, 8, 80),
            range(8, 47, 8, 52),
            "private",
            json!({"type": null}),
        ),
        member(
            "pick",
            "method",
            "public static TItem? pick<TItem : DatabaseEntity>(List<TItem> items, int id)",
            range(10, 4, 18, 5),
            range(10, 25, 10, 29),
            "public",
            json!({"complexity": 3, "returnType": "TItem", "children": [item]}),
        ),
        member(
            "first",
            "method",
            "public T first<T>(List<T> items)",
            range(20, 4, 20, 49),
            range(20, 13, 20, 18),
            "public",
            json!({"complexity": 1, "returnType": "T", "children": [t]}),
        ),
        member(
            "share",
            "method",
            "public string share<TItem : DatabaseEntity & Shareable>(TItem item)",
            range(22, 4, 22, 87),
            range(22, 18, 22, 23),
            "public",
            json!({"complexity": 1, "returnType": null, "children": [shareable]}),
        ),
        member(
            "save",
            "method",
            "public void save(Class<DatabaseEntity> type, DatabaseEntity entity)",
            range(24, 4, 25, 74),
            range(24, 16, 24, 20),
            "public",
            json!({"complexity": 1, "returnType": null}),
        ),
        member(
            "load",
            "method",
            "public DatabaseEntity? load(Class<DatabaseEntity> type, int id)",
            range(27, 4, 28, 66),
            range(27, 27, 27, 31),
            "public",
            json!({"complexity": 2, "returnType": "Paging.DatabaseEntity"}),
        ),
        member(
            "kind",
            "method",
            "public Class<DatabaseEntity> kind(string name)",
            range(30, 4, 30, 88),
            range(30, 33, 30, 37),
            "public",
            json!({"complexity": 2, "returnType": null}),
        ),
    ];
    let mut store =
        member("Store", "class", "public class Store", range(4, 0, 31, 1), range(4, 13, 4, 18), "public", json!({}));
    let references = json!([
        {"name": "Order", "kind": "type", "range": range(8, 72, 8, 77), "receiverType": null, "target": "Paging.Order"},
        {"name": "link", "kind": "call", "range": range(22, 80, 22, 84), "receiverType": "Paging.Shareable", "target": "Paging.Shareable.link", "receiverCall": null},
        {"name": "named", "kind": "call", "range": range(25, 25, 25, 30), "receiverType": "Lib.Probe", "target": "Lib.Probe.named", "receiverCall": null},
        {"name": "named", "kind": "call", "range": range(28, 25, 28, 30), "receiverType": "Lib.Probe", "target": "Lib.Probe.named", "receiverCall": null},
        {"name": "Order", "kind": "type", "range": range(30, 81, 30, 86), "receiverType": null, "target": "Paging.Order"}
    ]);
    store["children"] = json!(children);

    let store_source =
        std::fs::read_to_string(repository_file("sharp/mago/tests/fixtures/outline/Store.sharp")).unwrap();
    let composer = mapping(&[("Paging", "app/Paging/"), ("Lib", "app/Lib/")]);
    let project = lawful_project(&[
        (composer.0, &composer.1),
        ("app/Paging/Store.sharp", &store_source),
        ("app/Lib/Entity.sharp", "namespace Lib;\n\npublic interface Entity\n{\n}\n"),
        (
            "app/Lib/Probe.sharp",
            "namespace Lib;\n\npublic static class Probe\n{\n    public static string named(Class<Entity> type) => \"probe\";\n}\n",
        ),
        (
            "app/Paging/DatabaseEntity.sharp",
            "namespace Paging;\n\nimport Lib.Entity;\n\npublic interface DatabaseEntity : Entity\n{\n    int id { get; }\n}\n",
        ),
        ("app/Paging/Shareable.sharp", "namespace Paging;\n\npublic interface Shareable\n{\n    string link();\n}\n"),
        (
            "app/Paging/Order.sharp",
            "namespace Paging;\n\npublic class Order : DatabaseEntity\n{\n    public Order(public int id { get; }) { }\n}\n",
        ),
    ]);
    compile_succeeds(project.path());

    assert_eq!(
        outline_in(project.path(), "app/Paging/Store.sharp"),
        json!({
            "version": 1,
            "language": "sharp",
            "path": "app/Paging/Store.sharp",
            "namespace": "Paging",
            "errors": [],
            "symbols": [store],
            "imports": [{"path": "Lib.Probe", "alias": null, "range": range(2, 7, 2, 16)}],
            "references": references
        })
    );
}

#[test]
fn each_function_like_names_the_type_a_call_on_its_result_resolves_against() {
    let (output, outline) = outline_of_source(
        "app/Shop/Orders.sharp",
        "namespace Shop;\n\nimport App.Http.Response;\n\npublic class Orders\n{\n    public Orders() { }\n    public Response respond() => new Response();\n    public Response? find() => null;\n    public PaginatedList<Order> page() => new PaginatedList<Order>();\n    public T first<T>(List<T> items) => items.getOrNull(0) ?? throw new Exception(\"empty\");\n    public int|string key() => 1;\n    public Countable & Traversable both() => this;\n    public void clear() { }\n    law keepsItself(int a) => a == a;\n    public string label() => \"\";\n    public List<Order> all() => [];\n}\n",
    );
    let return_types: Vec<(&str, &Value)> = outline["symbols"][0]["children"]
        .as_array()
        .unwrap()
        .iter()
        .map(|child| (child["name"].as_str().unwrap(), &child["returnType"]))
        .collect();

    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert_eq!(
        return_types,
        [
            ("Orders", &json!("Shop.Orders")),
            ("respond", &json!("App.Http.Response")),
            ("find", &json!("App.Http.Response")),
            ("page", &json!("Shop.PaginatedList")),
            ("first", &json!("T")),
            ("key", &Value::Null),
            ("both", &Value::Null),
            ("clear", &Value::Null),
            ("keepsItself", &Value::Null),
            ("label", &Value::Null),
            ("all", &Value::Null),
        ]
    );

    let (output, outline) =
        outline_of_source("Report.sharp", "public class Report\n{\n    public Report copy() => this;\n}\n");

    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert_eq!(outline["errors"], json!([]), "{outline}");
    assert_eq!(outline["symbols"][0]["children"][0]["returnType"], "Report");
}

#[test]
fn each_call_in_a_chain_names_the_call_it_is_made_on() {
    let (output, outline) = outline_of_source(
        "app/Shop/Checkout.sharp",
        "namespace Shop;\n\nimport App.Http.Client;\n\npublic class Checkout\n{\n    public void pay() => Client.make().post().json();\n}\n",
    );
    let calls: Vec<(&str, &Value)> = outline["references"]
        .as_array()
        .unwrap()
        .iter()
        .map(|reference| (reference["name"].as_str().unwrap(), &reference["receiverCall"]))
        .collect();

    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert_eq!(calls, [("make", &Value::Null), ("post", &json!(0)), ("json", &json!(1))]);
}

#[test]
fn a_call_on_super_of_an_interface_targets_that_interfaces_method() {
    let composer = mapping(&[("Shop", "app/Shop/")]);
    let project = lawful_project(&[
        (composer.0, &composer.1),
        (
            "app/Shop/HasLabel.sharp",
            "namespace Shop;\n\npublic interface HasLabel\n{\n    string label() => \"label\";\n}\n",
        ),
        (
            "app/Shop/Thumbnail.sharp",
            "namespace Shop;\n\npublic class Thumbnail : HasLabel\n{\n    public string caption() => super<HasLabel>.label();\n}\n",
        ),
    ]);
    compile_succeeds(project.path());
    let outline = outline_in(project.path(), "app/Shop/Thumbnail.sharp");

    assert_eq!(
        outline["references"],
        json!([
            {"name": "label", "kind": "call", "range": range(4, 47, 4, 52), "receiverType": "Shop.HasLabel", "target": "Shop.HasLabel.label", "receiverCall": null}
        ])
    );
}

#[test]
fn a_call_on_super_targets_the_base_class_method() {
    let composer = mapping(&[("Shop", "app/Shop/")]);
    let project = lawful_project(&[
        (composer.0, &composer.1),
        (
            "app/Shop/Shape.sharp",
            "namespace Shop;\n\npublic abstract class Shape\n{\n    public virtual string name() => \"shape\";\n}\n",
        ),
        ("app/Shop/Named.sharp", "namespace Shop;\n\npublic interface Named\n{\n    string name();\n}\n"),
        (
            "app/Shop/Circle.sharp",
            "namespace Shop;\n\npublic class Circle : Shape, Named\n{\n    public override string name() => super.name() + \" circle\";\n}\n",
        ),
    ]);
    compile_succeeds(project.path());
    let outline = outline_in(project.path(), "app/Shop/Circle.sharp");

    assert_eq!(
        outline["references"],
        json!([
            {"name": "name", "kind": "call", "range": range(4, 43, 4, 47), "receiverType": "Shop.Shape", "target": "Shop.Shape.name", "receiverCall": null}
        ])
    );
}

#[test]
fn a_file_with_a_missing_brace_prints_the_symbols_before_it_and_its_error() {
    let (output, outline) = outline_of_source(
        "app/Shop/Cart.sharp",
        "namespace Shop;\n\npublic class Cart\n{\n    public int total() => 1;\n}\n\npublic class Order\n{\n    public void clear()\n    {\n        this.total();\n}\n",
    );
    let symbols = outline["symbols"].as_array().unwrap();

    assert_eq!(output.status.code(), Some(0), "{}", String::from_utf8_lossy(&output.stderr));
    assert_eq!(symbols.len(), 1, "{outline}");
    assert_eq!(symbols[0]["name"], "Cart");
    assert_eq!(symbols[0]["children"][0]["name"], "total");
    assert_eq!(
        outline["errors"],
        json!([{"range": range(12, 1, 12, 1), "message": "Unexpected end of file"}]),
        "{outline}"
    );
}

#[test]
fn a_character_counts_its_utf_16_code_units() {
    let (output, outline) =
        outline_of_source("app/Shop/Cart.sharp", "namespace Shop;\n\n/* é 😀 */ public class Cart\n{\n}\n");

    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert_eq!(outline["symbols"][0]["range"], range(2, 11, 4, 1));
    assert_eq!(outline["symbols"][0]["selectionRange"], range(2, 24, 2, 28));
}

#[test]
fn a_batch_prints_each_file_in_the_order_given() {
    let paths = [
        "sharp/mago/tests/fixtures/outline/Store.sharp",
        "sharp/mago/tests/fixtures/outline/Date.sharp",
        "Zend/tests/sharp/Generics/Catalog.sharp",
    ];

    let project = tempfile::tempdir().unwrap();
    std::fs::write(project.path().join("sharp.toml"), "[workspace]\nname = \"app/outline\"\nnamespace = \"App\"\n")
        .unwrap();
    for path in paths {
        std::fs::create_dir_all(project.path().join(path).parent().unwrap()).unwrap();
        std::fs::copy(repository_file(path), project.path().join(path)).unwrap();
    }

    for threads in ["1", "4"] {
        let output = process::output(
            Command::new(env!("CARGO_BIN_EXE_sharp"))
                .args(["--threads", threads, "debug", "outline", "--json"])
                .args(paths)
                .current_dir(project.path()),
        )
        .unwrap();
        let printed: Vec<String> = String::from_utf8_lossy(&output.stdout)
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap()["path"].as_str().unwrap().to_owned())
            .collect();

        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        assert_eq!(printed, paths, "--threads {threads}");
    }
}

const ORDER: &str =
    "namespace App.Billing;\n\npublic class Order\n{\n    public Order(public int number { get; }) { }\n}\n";

const ORDER_LABELS: &str = "namespace App.Billing;\n\npublic static class OrderLabels\n{\n    extension(Order order)\n    {\n        public string caption() => \"order\";\n    }\n}\n";

const CAPTIONS: &str = "namespace App.Checkout;\n\nimport App.Billing.Order;\nimport App.Billing.OrderLabels;\n\npublic static class Captions\n{\n    public static string captioned(Order order) => order.caption();\n}\n";

/// A library whose `Captions` calls `caption` on an `Order`, a member the extension class `OrderLabels` declares.
fn captions_project() -> tempfile::TempDir {
    lawful_project(&[
        ("app/Billing/Order.sharp", ORDER),
        ("app/Billing/OrderLabels.sharp", ORDER_LABELS),
        ("app/Checkout/Captions.sharp", CAPTIONS),
    ])
}

#[test]
fn outline_names_the_extension_member_a_call_reaches() {
    let project = captions_project();
    compile_succeeds(project.path());

    assert_eq!(
        calls(&outline_in(project.path(), "app/Checkout/Captions.sharp")),
        [("caption", &json!("App.Billing.OrderLabels"), &json!("App.Billing.OrderLabels.caption"))]
    );
}

#[test]
fn outline_names_the_standard_library_member_a_call_on_a_built_in_receiver_reaches() {
    let project = lawful_project(&[(
        "app/Checkout/Calls.sharp",
        "namespace App.Checkout;\n\npublic static class Calls\n{\n    public static int? find(int id)\n    {\n        Map<int, int> stores = [1: 2];\n        return stores.get(id);\n    }\n\n    public static List<int> doubled(List<int> sizes) => sizes.map(size => size * 2);\n\n    public static string trimmed()\n    {\n        string title = \" Spring Sale \";\n        return title.trim();\n    }\n\n    public static int absolute(int amount) => amount.abs();\n}\n",
    )]);
    compile_succeeds(project.path());

    assert_eq!(
        calls(&outline_in(project.path(), "app/Checkout/Calls.sharp")),
        [
            ("get", &json!("Sharp.MapMembers"), &json!("Sharp.MapMembers.get")),
            ("map", &json!("Sharp.ListMembers"), &json!("Sharp.ListMembers.map")),
            ("trim", &json!("Sharp.Text.StringMembers"), &json!("Sharp.Text.StringMembers.trim")),
            ("abs", &json!("Sharp.Int"), &json!("Sharp.Int.abs")),
        ]
    );
}

#[test]
fn outline_of_a_file_changed_since_the_last_compile_gives_no_targets() {
    let project = captions_project();
    compile_succeeds(project.path());
    write(
        project.path(),
        "app/Checkout/Captions.sharp",
        &CAPTIONS.replace("=> order.caption();", "=> order.caption() + order.caption();"),
    );

    assert_eq!(
        calls(&outline_in(project.path(), "app/Checkout/Captions.sharp")),
        [("caption", &Value::Null, &Value::Null), ("caption", &Value::Null, &Value::Null)]
    );
}

#[test]
fn outline_gives_a_union_call_no_target_and_a_magic_call_its_magic_method() {
    let project = lawful_project(&[
        (
            "app/Shapes/Square.sharp",
            "namespace App.Shapes;\n\npublic class Square\n{\n    public string name() => \"square\";\n}\n",
        ),
        (
            "app/Shapes/Disc.sharp",
            "namespace App.Shapes;\n\npublic class Disc\n{\n    public string name() => \"disc\";\n}\n",
        ),
        (
            "app/Legacy/Magic.php",
            "<?php\n\nnamespace App\\Legacy;\n\nfinal class Magic\n{\n    public function __call(string $name, array $arguments): string\n    {\n        return $name;\n    }\n}\n",
        ),
        (
            "app/Shapes/Externs.sharp",
            "namespace App.Shapes;\n\nimport App.Legacy.Magic;\n\nextern Magic.__call uses none;\n",
        ),
        (
            "app/Shapes/Names.sharp",
            "namespace App.Shapes;\n\nimport App.Legacy.Magic;\n\npublic static class Names\n{\n    public static string named(Square|Disc shape) => shape.name();\n\n    public static string greeted(Magic magic) => magic.hello();\n}\n",
        ),
    ]);
    // A call only `__call` answers is a missing method, spec section 23, so the compile refuses the file and keeps
    // its analysis.
    let output = compile(project.path());
    assert!(printed(&output).contains("Method `Magic.hello` does not exist."), "{}", printed(&output));

    assert_eq!(
        calls(&outline_in(project.path(), "app/Shapes/Names.sharp")),
        [("name", &Value::Null, &Value::Null), ("hello", &Value::Null, &json!("App.Legacy.Magic.__call"))]
    );
}

/// A view's outline gives each position in the view's own text, though the parser reads the class it compiles to.
#[test]
fn outline_of_a_view_places_its_class_and_members_in_the_view() {
    let project = lawful_project(&[(
        "app/Home/HomePage.sharphtml",
        "<!doctype html>\n<html>\n<head><title>@this.title</title></head>\n<body><h1>@this.title</h1></body>\n</html>\n\n@code {\n    [Parameter] public string title { get; init; }\n}\n",
    )]);

    let outline = outline_in(project.path(), "app/Home/HomePage.sharphtml");
    let class = &outline["symbols"][0];
    let title = class["children"].as_array().unwrap().iter().find(|child| child["name"] == "title").unwrap();
    let line = |symbol: &Value| symbol["selectionRange"]["start"]["line"].as_u64();

    assert_eq!((class["name"].as_str(), line(class)), (Some("HomePage"), Some(0)), "{outline:#}");
    assert_eq!(line(title), Some(7), "{outline:#}");
}
