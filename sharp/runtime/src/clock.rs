//! `time` and `hrtime`.

use crate::mixed::Array;
use crate::mixed::Mixed;
use crate::value::Key;
use crate::value::Text;
use std::time::Duration;
use std::time::SystemTime;
use std::time::UNIX_EPOCH;

/// How long it is since 1970 began, and nothing before it.
#[must_use]
pub fn since_1970() -> Duration {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default()
}

/// Waits so long.
pub fn sleep(longest: Duration) {
    std::thread::sleep(longest);
}

/// PHP's `time`: the seconds since 1970.
#[must_use]
pub fn time() -> i64 {
    match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(since) => since.as_secs() as i64,
        Err(before) => -(before.duration().as_secs() as i64),
    }
}

/// The clock Zend/zend_hrtime.h reads.
#[cfg(target_vendor = "apple")]
const MONOTONIC: libc::clockid_t = libc::CLOCK_UPTIME_RAW;
#[cfg(not(target_vendor = "apple"))]
const MONOTONIC: libc::clockid_t = libc::CLOCK_MONOTONIC;

/// PHP's `hrtime(true)`: the nanoseconds of a clock that never goes back.
#[must_use]
pub fn hrtime() -> i64 {
    let mut now = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: the call writes only `now`.
    if unsafe { libc::clock_gettime(MONOTONIC, &raw mut now) } != 0 {
        return 0;
    }

    now.tv_sec.saturating_mul(1_000_000_000).saturating_add(now.tv_nsec)
}

thread_local! {
    static RUSAGE_KEYS: [Text; 17] = [
        "ru_oublock",
        "ru_inblock",
        "ru_msgsnd",
        "ru_msgrcv",
        "ru_maxrss",
        "ru_ixrss",
        "ru_idrss",
        "ru_minflt",
        "ru_majflt",
        "ru_nsignals",
        "ru_nvcsw",
        "ru_nivcsw",
        "ru_nswap",
        "ru_utime.tv_usec",
        "ru_utime.tv_sec",
        "ru_stime.tv_usec",
        "ru_stime.tv_sec",
    ]
    .map(|name| Text::new(name.as_bytes().to_vec()));
}

/// PHP's `getrusage`, of the process's children when `who` is 1. `None` where it returns false.
#[must_use]
pub fn getrusage(who: i64) -> Option<Array> {
    let who = if who == 1 { libc::RUSAGE_CHILDREN } else { libc::RUSAGE_SELF };
    let mut used = std::mem::MaybeUninit::<libc::rusage>::zeroed();
    // SAFETY: getrusage writes one rusage at the pointer.
    if unsafe { libc::getrusage(who, used.as_mut_ptr()) } != 0 {
        return None;
    }
    // SAFETY: a zeroed rusage is one, and getrusage filled it.
    let used = unsafe { used.assume_init() };
    #[cfg_attr(target_os = "linux", expect(clippy::useless_conversion, reason = "tv_usec is an i64 only on Linux"))]
    let values = [
        used.ru_oublock,
        used.ru_inblock,
        used.ru_msgsnd,
        used.ru_msgrcv,
        used.ru_maxrss,
        used.ru_ixrss,
        used.ru_idrss,
        used.ru_minflt,
        used.ru_majflt,
        used.ru_nsignals,
        used.ru_nvcsw,
        used.ru_nivcsw,
        used.ru_nswap,
        i64::from(used.ru_utime.tv_usec),
        used.ru_utime.tv_sec,
        i64::from(used.ru_stime.tv_usec),
        used.ru_stime.tv_sec,
    ];
    let mut answer = Array::new();
    RUSAGE_KEYS.with(|keys| {
        for (key, value) in keys.iter().zip(values) {
            answer.insert(Key::Text(key.clone()), Mixed::Int(value));
        }
    });

    Some(answer)
}
