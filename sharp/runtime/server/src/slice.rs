//! How long the kernel lets a worker run before it looks at the other threads that want its processor.

/// Asks the kernel for short slices for this thread and those it starts. Each then has its turn sooner: on a processor
/// it shares with other programs, a worker that waits its turn holds up every request it has. It gets no more of the
/// processor by it. A kernel before 6.12 and a policy an operator chose keep what they have.
pub(crate) fn shorten() {
    #[cfg(target_os = "linux")]
    {
        /// A tenth of a millisecond, the shortest slice Linux takes. Most requests take less.
        const SLICE: u64 = 100_000;
        const SIZE: libc::c_uint = size_of::<libc::sched_attr>() as libc::c_uint;
        // SAFETY: each of its fields is a number.
        let mut held: libc::sched_attr = unsafe { std::mem::zeroed() };
        // SAFETY: the kernel writes at most `SIZE` bytes to this frame's own value.
        let read = unsafe { libc::syscall(libc::SYS_sched_getattr, 0, &raw mut held, SIZE, 0) };
        let is_shared = held.sched_policy == libc::SCHED_OTHER.cast_unsigned();
        if read != 0 || !is_shared || (1..=SLICE).contains(&held.sched_runtime) {
            return;
        }
        held.size = SIZE;
        held.sched_runtime = SLICE;
        // SAFETY: the kernel reads the value, and a thread that may not change its slice keeps it.
        unsafe { libc::syscall(libc::SYS_sched_setattr, 0, &raw const held, 0) };
    }
}
