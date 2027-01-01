//! What a program asks of the system it runs on: its folders, its host's name, its processors and its resolver.

use std::ffi::CStr;
use std::ffi::OsStr;
use std::mem::ManuallyDrop;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::ffi::OsStringExt;
use std::path::Path;

use super::started_with;
use crate::file;
use crate::mixed::Mixed;
use crate::process;
use crate::value::Key;
use crate::value::Keyed;
use crate::value::List;
use crate::value::Text;

/// PHP's `PHP_BINARY`: the path the program was started by when that is the name `php`, so a program it starts takes the
/// same name, and else the program's own file.
pub(crate) fn binary() -> Vec<u8> {
    let program = started_with().first().map(|path| Path::new(OsStr::from_bytes(path)));
    let named = program.filter(|path| path.file_name().is_some_and(|name| name == "php"));
    let found = named.and_then(|path| {
        if path.components().count() > 1 {
            return std::path::absolute(path).ok();
        }
        let folders = std::env::var_os("PATH")?;

        std::env::split_paths(&folders).map(|folder| folder.join(path)).find(|candidate| candidate.is_file())
    });

    found.or_else(|| std::env::current_exe().ok()).map_or_else(Vec::new, |path| path.into_os_string().into_vec())
}

/// The entries of a folder by their names, each true for a folder that is not a link, or null where it can't be read.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_directory_entries(directory: ManuallyDrop<Text>) -> Option<Keyed> {
    let found = file::directory_entries(&directory)?;
    let mut entries = Keyed::new(false);
    for (name, folder) in found {
        entries.put(Key::Text(Text::new(name)), Mixed::Bool(folder).into_slot());
    }

    Some(entries)
}

/// PHP's `putenv` of `NAME=value`, whose name the caller checks.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_putenv(assignment: ManuallyDrop<Text>) -> bool {
    process::putenv(&assignment).unwrap_or(false)
}

/// PHP's `getcwd`, or null where it gives `false`.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_current_directory() -> Option<Text> {
    file::getcwd().map(Text::new)
}

/// PHP's `chdir`.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_chdir(path: ManuallyDrop<Text>) -> bool {
    file::chdir(&path)
}

/// PHP's `gethostname`, or null where it gives `false`.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_gethostname() -> Option<Text> {
    process::gethostname().map(Text::new)
}

/// `Internal.processorCount`: the processors online, and 1 where the system cannot say.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_processor_count() -> i64 {
    // SAFETY: the call reads only the name it is given.
    let online = unsafe { libc::sysconf(libc::_SC_NPROCESSORS_ONLN) };

    online.max(1)
}

thread_local! {
    /// Why the last `sharp_resolve` of the thread found no address.
    static RESOLVE_FAILURE: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

/// `Internal.resolve`: each address the system resolver gives for the host, as text and once, in the order it gives
/// them. A host it can't find gives none, and `sharp_resolve_failed` says why.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_resolve(host: ManuallyDrop<Text>) -> List<Text> {
    RESOLVE_FAILURE.with_borrow_mut(|failure| *failure = None);
    let fail = |why: String| {
        RESOLVE_FAILURE.with_borrow_mut(|failure| *failure = Some(why));

        List::new(Vec::new())
    };
    let name = String::from_utf8_lossy(&host).into_owned();
    let Ok(c_name) = std::ffi::CString::new(host.to_vec()) else {
        return fail(format!("Dns.addresses: \"{name}\" cannot be resolved: the name holds a null byte"));
    };
    // SAFETY: an all-zero `addrinfo` is the empty set of hints.
    let mut hints: libc::addrinfo = unsafe { std::mem::zeroed() };
    hints.ai_family = libc::AF_UNSPEC;
    hints.ai_socktype = libc::SOCK_STREAM;
    let mut found: *mut libc::addrinfo = std::ptr::null_mut();
    // SAFETY: the name is a C string, and `found` is a place for the list the call allocates.
    let status = unsafe { libc::getaddrinfo(c_name.as_ptr(), std::ptr::null(), &raw const hints, &raw mut found) };
    if status != 0 {
        // SAFETY: the call takes any status.
        let message = unsafe { libc::gai_strerror(status) };
        // SAFETY: `gai_strerror` gives a C string of the system.
        let why = unsafe { CStr::from_ptr(message) }.to_string_lossy().into_owned();

        return fail(format!("Dns.addresses: \"{name}\" cannot be resolved: {why}"));
    }
    let mut addresses: Vec<std::net::IpAddr> = Vec::new();
    let mut entry = found;
    while !entry.is_null() {
        // SAFETY: each entry of the list the call gave is valid until it is freed.
        let held = unsafe { &*entry };
        let address = match held.ai_family {
            // SAFETY: an `AF_INET` entry holds a `sockaddr_in`.
            libc::AF_INET => Some(std::net::IpAddr::V4(std::net::Ipv4Addr::from(u32::from_be(unsafe {
                (*held.ai_addr.cast::<libc::sockaddr_in>()).sin_addr.s_addr
            })))),
            // SAFETY: an `AF_INET6` entry holds a `sockaddr_in6`.
            libc::AF_INET6 => Some(std::net::IpAddr::V6(std::net::Ipv6Addr::from(unsafe {
                (*held.ai_addr.cast::<libc::sockaddr_in6>()).sin6_addr.s6_addr
            }))),
            _ => None,
        };
        if let Some(address) = address
            && !addresses.contains(&address)
        {
            addresses.push(address);
        }
        entry = held.ai_next;
    }
    // SAFETY: the list is the one the call gave, freed once.
    unsafe { libc::freeaddrinfo(found) };

    List::new(addresses.into_iter().map(|address| Text::new(address.to_string().into_bytes())).collect())
}

/// Whether the thread's last `sharp_resolve` found no address.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_resolve_failed() -> bool {
    RESOLVE_FAILURE.with_borrow(Option::is_some)
}

/// Why the thread's last `sharp_resolve` found no address.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_resolve_error() -> Text {
    Text::new(RESOLVE_FAILURE.with_borrow(Clone::clone).unwrap_or_default().into_bytes())
}
