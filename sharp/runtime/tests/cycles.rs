use sharp_runtime::cycles::gc_collect_cycles;
use sharp_runtime::cycles::gc_disable;
use sharp_runtime::cycles::gc_enable;
use sharp_runtime::cycles::gc_enabled;
use sharp_runtime::cycles::gc_status;
use sharp_runtime::mixed::Mixed;
use sharp_runtime::value::Key;
use sharp_runtime::value::Text;

#[test]
fn the_collector_tells_what_it_did() {
    gc_disable();
    assert!(!gc_enabled());
    gc_enable();
    assert!(gc_enabled());
    assert_eq!(gc_collect_cycles(), 0);
    let status = gc_status();
    assert_eq!(status.len(), 12);
    let runs = status.get(&Key::Text(Text::new(b"runs".to_vec())));
    assert!(matches!(runs, Some(Mixed::Int(0))));
}
