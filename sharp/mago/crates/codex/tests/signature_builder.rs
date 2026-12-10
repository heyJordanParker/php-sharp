#![allow(clippy::expect_used)]

use std::borrow::Cow;

use mago_allocator::LocalArena;
use mago_database::file::File;
use mago_names::resolver::NameResolver;
use mago_syntax::parser::parse_file;

use mago_codex::signature::DefSignatureNode;
use mago_codex::signature_builder::build_file_signature;

const PROGRAM: &str = "namespace Shop;

module
{
singleton Clock = Clock;
}

public class Order
{
public int total() => 1;

extension(string value)
{
    public bool isBlank() => value == \"\";
}
}

public interface Priced
{
public int price();
}

public trait Named
{
public string name() => \"\";
}

public enum Status
{
case Open;
}

public struct Money
{
public int cents() => 1;
}
";

fn top_level_nodes() -> Vec<DefSignatureNode> {
    let file = File::ephemeral(Cow::Borrowed(b"src/Shop.sharp"), Cow::Borrowed(PROGRAM.as_bytes()));
    let arena = LocalArena::new();
    let program = parse_file(&arena, &file);
    assert!(!program.has_errors(), "parse failed: {:?}", program.errors);
    let resolved_names = NameResolver::new(&arena).resolve(program);

    build_file_signature(program, &resolved_names).ast_nodes
}

fn name(node: &DefSignatureNode) -> String {
    String::from_utf8_lossy(node.name.as_bytes()).into_owned()
}

fn member_names(nodes: &[DefSignatureNode], declaration: &str) -> Vec<String> {
    let node =
        nodes.iter().find(|node| name(node) == declaration).unwrap_or_else(|| panic!("no node for `{declaration}`"));

    node.children.iter().map(name).collect()
}

#[test]
fn every_class_like_kind_has_a_signature_node() {
    let nodes = top_level_nodes();
    let names: Vec<String> = nodes.iter().map(name).collect();

    assert!(names.iter().any(|name| name.ends_with("Module")), "no node for the module: {names:?}");
    assert_eq!(member_names(&nodes, "Shop\\Order"), ["total", "isBlank"]);
    assert_eq!(member_names(&nodes, "Shop\\Priced"), ["price"]);
    assert_eq!(member_names(&nodes, "Shop\\Named"), ["name"]);
    assert_eq!(member_names(&nodes, "Shop\\Status"), ["Open"]);
    assert_eq!(member_names(&nodes, "Shop\\Money"), ["cents"]);
}
