use sharp_runtime::console::ob_get_clean;
use sharp_runtime::console::ob_start;
use sharp_runtime::mixed::Array;
use sharp_runtime::mixed::Mixed;
use sharp_runtime::resource::Resource;
use sharp_runtime::resource::is_resource;
use sharp_runtime::stream::fopen;
use sharp_runtime::var::serialize;
use sharp_runtime::var::var_dump;
use sharp_runtime::var::var_export;

fn open() -> Resource {
    let Some(stream) = fopen(b"Cargo.toml", b"r", &mut |_| {}) else {
        panic!("the crate's own file opens");
    };

    Resource::new(stream)
}

#[test]
fn a_resource_answers_as_phps_does_open_and_closed() {
    let (first, second) = (open(), open());
    assert_eq!((first.id(), second.id()), (5, 6));
    let value = Mixed::Resource(first.clone());
    assert!(is_resource(&value));
    assert!(!is_resource(&Mixed::Int(5)));
    assert_eq!(value.gettype(), b"resource");
    assert!(value.equals(&Mixed::Int(5)) && value.equals(&Mixed::text(b"5")) && !value.identical(&Mixed::Int(5)));
    assert!(!value.equals(&Mixed::text(b"Resource id #5")));
    assert!(value.compare(&Mixed::Resource(second)).is_lt());

    let held = Mixed::Array(Array::list([value.clone()]));
    assert_eq!(serialize(&held), b"a:1:{i:0;i:0;}");
    assert_eq!(var_export(&held, true), Some(b"array (\n  0 => NULL,\n)".to_vec()));

    assert!(first.close());
    assert!(!first.close());
    assert!(!is_resource(&value));
    assert_eq!(value.gettype(), b"resource (closed)");
    ob_start();
    var_dump(&value);
    assert_eq!(ob_get_clean(), Some(b"resource(5) of type (Unknown)\n".to_vec()));
}

#[test]
fn the_standard_streams_are_the_resources_1_to_3() {
    let ids: Vec<Option<i64>> = (1..=4).map(|id| Resource::standard(id).map(|held| held.id())).collect();
    assert_eq!(ids, [Some(1), Some(2), Some(3), None]);

    assert!(Resource::standard(1).is_some_and(|held| held.close()));
    assert!(Resource::standard(1).is_some_and(|held| !held.is_open()));
}
