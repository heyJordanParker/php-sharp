use crate::reaper;

#[unsafe(no_mangle)]
pub extern "C" fn sharp_native_System_SystemProcess_bind(group: i64) {
    reaper::bind(group);
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_native_System_SystemProcess_release(group: i64) {
    reaper::release(group);
}
