#![allow(clippy::expect_used)]
#![cfg(feature = "serde")]

use mago_names::kind::NameKind;

use mago_names::scope::*;

fn encoded(names: &[&str]) -> Vec<u8> {
    let mut scope = NamespaceScope::for_namespace("App");
    for name in names {
        scope.add(NameKind::Default, name, &None::<&str>);
    }

    bincode::serde::encode_to_vec(&scope, bincode::config::standard()).expect("a scope encodes")
}

#[test]
fn a_scope_encodes_its_aliases_in_key_order() {
    assert_eq!(encoded(&["Lib\\Zeta", "Lib\\Alpha", "Lib\\Mid"]), encoded(&["Lib\\Mid", "Lib\\Zeta", "Lib\\Alpha"]));
}
