//! Links a program's object with sharp/runtime into one executable, with lld.

use std::ffi::CString;
use std::ffi::c_char;
use std::ffi::c_int;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::PoisonError;

unsafe extern "C" {
    fn sharp_lld(arguments: *const *const c_char, count: usize) -> c_int;
}

/// lld keeps its state in globals, so one link runs at a time.
static LINKING: Mutex<()> = Mutex::new(());

/// The oldest macOS an executable runs on, the one `sharp` itself targets.
pub const MACOS: &str = "12.0";

/// What a platform's executable links beside the program and the runtime.
#[derive(Debug, Clone)]
pub enum System {
    /// The system libraries of the macOS SDK at this folder.
    MacOs { sdk: PathBuf },
    /// musl, linked in whole, from the folder that holds its `libc.a` and start files.
    Musl { libraries: PathBuf },
}

/// Links `object` with the `runtime` archive into `executable`, for the processor type this build runs on.
///
/// A program that calls a function ICU answers links the archives of the folder `intl` too, which only a musl program
/// does.
///
/// # Errors
///
/// Returns a message when a path holds a zero byte or lld refuses the link, whose own messages go to standard error.
pub fn link(
    object: &Path,
    runtime: &Path,
    intl: Option<&Path>,
    system: &System,
    executable: &Path,
) -> Result<(), String> {
    let text = |path: &Path| path.to_string_lossy().into_owned();
    let held = |names: &[&str]| -> Vec<String> {
        intl.map_or_else(Vec::new, |folder| names.iter().map(|name| text(&folder.join(name))).collect())
    };
    // Whole, so its `sharp_icu` takes the place of the runtime's, which says there is none.
    let mut table = held(&["libsharp_intl.a"]);
    if !table.is_empty() {
        table.insert(0, "--whole-archive".to_owned());
        table.push("--no-whole-archive".to_owned());
    }
    let arguments: Vec<String> = match system {
        System::MacOs { sdk } => {
            let architecture = if cfg!(target_arch = "aarch64") { "arm64" } else { "x86_64" };

            ["ld64.lld", "-arch", architecture, "-platform_version", "macos", MACOS, MACOS]
                .into_iter()
                .map(str::to_owned)
                .chain(["-syslibroot".to_owned(), text(sdk), "-dead_strip".to_owned()])
                .chain(["-o".to_owned(), text(executable), text(object), text(runtime)])
                .chain(["-lSystem".to_owned(), "-liconv".to_owned()])
                .collect()
        }
        System::Musl { libraries } => ["ld.lld", "-static", "--gc-sections", "--eh-frame-hdr", "-o"]
            .into_iter()
            .map(str::to_owned)
            .chain([text(executable), text(&libraries.join("crt1.o")), text(&libraries.join("crti.o"))])
            .chain([text(object)])
            .chain(table)
            .chain([text(runtime), "--start-group".to_owned()])
            .chain(held(&["libicui18n.a", "libicuuc.a", "libstdc++.a", "libgcc.a"]))
            .chain([text(&libraries.join("libc.a")), text(&libraries.join("libunwind.a")), "--end-group".to_owned()])
            .chain([text(&libraries.join("crtn.o"))])
            .collect(),
    };
    let arguments = arguments
        .into_iter()
        .map(|argument| CString::new(argument).map_err(|_| "A path holds a zero byte.".to_owned()))
        .collect::<Result<Vec<_>, _>>()?;
    let pointers: Vec<*const c_char> = arguments.iter().map(|argument| argument.as_ptr()).collect();
    let _linking = LINKING.lock().unwrap_or_else(PoisonError::into_inner);
    // SAFETY: `pointers` holds `pointers.len()` strings that end in zero, which outlive the call.
    let code = unsafe { sharp_lld(pointers.as_ptr(), pointers.len()) };
    if code == 0 { Ok(()) } else { Err(format!("lld could not link {}.", executable.display())) }
}
