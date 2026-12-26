#![allow(clippy::unwrap_used)]

use std::collections::BTreeMap;

use mago_database::loader::Status;
use mago_orchestrator::service::incremental_analysis::index::Index;
use mago_orchestrator::service::incremental_analysis::index::Layer;
use mago_orchestrator::service::incremental_analysis::index::Stamp;
use mago_orchestrator::service::incremental_analysis::index::Uses;

/// A layer of `rows`, each a key with its value, or with none where the layer removes the key.
fn layer(rows: &[(&str, Option<&str>)]) -> Layer {
    let rows: BTreeMap<&[u8], Option<&[u8]>> =
        rows.iter().map(|(key, value)| (key.as_bytes(), value.map(str::as_bytes))).collect();

    Layer::of(&rows)
}

#[test]
fn a_row_is_the_newest_one_a_layer_holds() {
    let index = Index::new(vec![
        layer(&[("App\\A", Some("a.sharp")), ("App\\B", Some("b.sharp")), ("App\\C", Some("c.sharp"))]),
        layer(&[("App\\B", Some("moved.sharp")), ("App\\C", None), ("App\\D", Some("d.sharp"))]),
    ]);

    let row = |key: &str| index.get(key.as_bytes());
    assert_eq!(row("App\\A"), Some(&b"a.sharp"[..]));
    assert_eq!(row("App\\B"), Some(&b"moved.sharp"[..]));
    assert_eq!(row("App\\C"), None);
    assert_eq!(row("App\\D"), Some(&b"d.sharp"[..]));
    assert_eq!(row("App\\E"), None);
}

#[test]
fn a_build_joins_the_layers_past_the_fiftieth_into_one_with_the_same_rows() {
    let keys: Vec<String> = (0..60).map(|at| format!("App\\C{at:02}")).collect();
    let mut index = Index::new(vec![layer(&[("App\\Gone", Some("gone.sharp"))])]);
    index.push(layer(&[("App\\Gone", None)]));
    for key in &keys {
        index.push(layer(&[(key.as_str(), Some("held.sharp"))]));
    }

    assert!(index.layers().len() <= 50, "{} layers", index.layers().len());
    for key in &keys {
        assert_eq!(index.get(key.as_bytes()), Some(&b"held.sharp"[..]), "{key}");
    }
    assert_eq!(index.get(b"App\\Gone"), None);
}

#[test]
fn a_stored_layer_reads_back_and_a_damaged_one_reads_as_none() {
    let stored = layer(&[("App\\A", Some("a.sharp")), ("App\\B", None)]).bytes().to_vec();

    let read = Index::new(vec![Layer::read(stored.clone()).unwrap()]);
    assert_eq!(read.get(b"App\\A"), Some(&b"a.sharp"[..]));
    // Cut short anywhere, the layer is no layer, so a build makes the index again from the objects.
    for length in 0..stored.len() {
        assert!(Layer::read(stored[..length].to_vec()).is_none(), "cut to {length} bytes");
    }
}

#[test]
fn the_files_and_folders_a_save_compares_the_disk_with_are_the_newest_rows_of_each() {
    let stamp = |size: u8| Stamp {
        status: Status(size.into(), 1_800_000_000_000_000_007, 42, 3),
        hash: [size; 16],
        real: (size == 3).then_some(&b"/packages/money/A.sharp"[..]),
    };
    let [app, a, b] = [b"app".as_slice(), b"app/A.sharp", b"app/B.sharp"].map(Stamp::key);
    let [first, second, third] = [stamp(1), stamp(2), stamp(3)].map(|stamp| stamp.value());
    let uses = Uses::key(b"App\\A");
    let row = Uses { file: b"app/A.sharp", users: vec![] }.value();
    let index = Index::new(vec![
        Layer::of(&BTreeMap::from([
            (app.as_slice(), Some(first.as_slice())),
            (&a, Some(&second)),
            (&b, Some(&second)),
            (&uses, Some(&row)),
        ])),
        Layer::of(&BTreeMap::from([(a.as_slice(), Some(third.as_slice())), (&b, None)])),
    ]);

    assert_eq!(index.stamps(), BTreeMap::from([(b"app".as_slice(), stamp(1)), (b"app/A.sharp".as_slice(), stamp(3))]));
}

#[test]
fn a_declaration_names_its_file_and_who_uses_it_in_any_case() {
    let key = Uses::key(b"App\\Money");
    let held = Uses { file: b"app/Money.sharp", users: vec![b"app/Till.sharp", b"app/Bank.sharp"] };
    let value = held.value();
    let index = Index::new(vec![Layer::of(&BTreeMap::from([(key.as_slice(), Some(value.as_slice()))]))]);

    assert_eq!(index.uses(b"app\\MONEY"), Some(held));
    assert_eq!(index.uses(b"App\\Till"), None);
}

#[test]
fn a_store_reads_the_layers_that_were_written_whole() {
    let first = layer(&[("App\\A", Some("a.sharp"))]);
    let second = layer(&[("App\\B", Some("b.sharp"))]);
    let stored = [first.frame(), second.frame()].concat();

    let (read, length) = Index::read(&stored);
    assert_eq!((read.get(b"App\\B"), length), (Some(&b"b.sharp"[..]), stored.len()));
    // A build that stopped while it added the second layer leaves the first one.
    let (read, length) = Index::read(&stored[..stored.len() - 1]);
    assert_eq!((read.get(b"App\\A"), read.get(b"App\\B"), length), (Some(&b"a.sharp"[..]), None, first.frame().len()));
}
