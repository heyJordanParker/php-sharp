use sharp_runtime::memory::memory_get_peak_usage;
use sharp_runtime::memory::memory_get_usage;
use sharp_runtime::memory::memory_reset_peak_usage;

#[test]
fn memory_is_what_the_allocator_holds() {
    let kept = vec![1u8; 1 << 24];
    assert!(memory_get_usage() > 0);
    let used = memory_get_usage();
    assert!(memory_get_peak_usage() >= used);
    memory_reset_peak_usage();
    assert!(memory_get_peak_usage() > 0);
    drop(kept);
}
