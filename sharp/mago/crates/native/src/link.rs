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

/// A library only the programs that call its functions link, from its folder beside the runtime. Only a musl program
/// links one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Library {
    /// ICU, which sharp/bin/intl-libraries puts in `intl`.
    Intl,
    /// libcurl, which sharp/bin/curl-libraries puts in `curl`.
    Curl,
}

impl Library {
    /// Every library.
    pub const ALL: [Self; 2] = [Self::Intl, Self::Curl];

    /// Its folder beside the `runtime` archive.
    #[must_use]
    pub fn folder(self, runtime: &Path) -> PathBuf {
        runtime.with_file_name(match self {
            Self::Intl => "intl",
            Self::Curl => "curl",
        })
    }

    /// The functions of PHP it answers, one on each line.
    #[must_use]
    pub fn functions(self) -> &'static str {
        match self {
            Self::Intl => include_str!("../../../../runtime/intl/names.txt"),
            Self::Curl => include_str!("../../../../runtime/curl/names.txt"),
        }
    }

    /// The archive of its table of functions, and the archives that table calls.
    fn archives(self) -> (&'static str, &'static [&'static str]) {
        match self {
            Self::Intl => ("libsharp_intl.a", &["libicui18n.a", "libicuuc.a", "libstdc++.a", "libgcc.a"]),
            Self::Curl => ("libsharp_curl.a", &["libcurl.a", "libssl.a", "libcrypto.a", "libz.a"]),
        }
    }
}

/// The names a program's library exports, which the process that loads it calls: the program's `main`, and the function
/// that gives the program a function of that process.
const EXPORTS: [&str; 2] = ["main", "sharp_declare_host"];

/// Links `object` with the `runtime` archive into `library`, which a process loads with `dlopen` and whose `main` runs
/// the program. The library holds the runtime's own copy of everything it needs, so the process needs none, and
/// exports `EXPORTS` alone.
///
/// # Errors
///
/// Returns a message when a path holds a zero byte or lld refuses the link, whose own messages go to standard error.
pub fn link_library(object: &Path, runtime: &Path, sdk: &Path, library: &Path) -> Result<(), String> {
    let text = |path: &Path| path.to_string_lossy().into_owned();
    let arguments: Vec<String> = if cfg!(target_os = "macos") {
        let architecture = if cfg!(target_arch = "aarch64") { "arm64" } else { "x86_64" };
        let exports = EXPORTS.iter().flat_map(|name| ["-exported_symbol".to_owned(), format!("_{name}")]);

        ["ld64.lld", "-arch", architecture, "-platform_version", "macos", MACOS, MACOS]
            .into_iter()
            .map(str::to_owned)
            .chain(["-syslibroot".to_owned(), text(sdk), "-dead_strip".to_owned(), "-dylib".to_owned()])
            .chain(exports)
            .chain(["-o".to_owned(), text(library), text(object), text(runtime)])
            .chain(["-lSystem".to_owned(), "-liconv".to_owned()])
            .collect()
    } else {
        let exports = library.with_extension("exports");
        let names: String = EXPORTS.iter().map(|name| format!("{name};")).collect();
        std::fs::write(&exports, format!("{{ global: {names} local: *; }};"))
            .map_err(|error| format!("{} could not be written: {error}.", exports.display()))?;
        // An archive gives a member only for a name something asked for, so each export is asked for.
        let asked = EXPORTS.iter().map(|name| format!("--undefined={name}"));

        ["ld.lld", "-shared", "--gc-sections", "--strip-all", "--eh-frame-hdr", "--version-script"]
            .into_iter()
            .map(str::to_owned)
            .chain([text(&exports)])
            .chain(asked)
            .chain(["-o".to_owned(), text(library), text(object), text(runtime)])
            .collect()
    };
    let arguments = arguments
        .into_iter()
        .map(|argument| CString::new(argument).map_err(|_| "A path holds a zero byte.".to_owned()))
        .collect::<Result<Vec<_>, _>>()?;
    let pointers: Vec<*const c_char> = arguments.iter().map(|argument| argument.as_ptr()).collect();
    let _linking = LINKING.lock().unwrap_or_else(PoisonError::into_inner);
    // SAFETY: `pointers` holds `pointers.len()` strings that end in zero, which outlive the call.
    let code = unsafe { sharp_lld(pointers.as_ptr(), pointers.len()) };

    if code == 0 { Ok(()) } else { Err(format!("lld could not link {}.", library.display())) }
}

/// Links `object` with the `runtime` archive and each of `libraries` into `executable`, for the processor type this
/// build runs on.
///
/// A program that is `ending`, as `write_object` says, links the runtime a panic ends the program in where it stands,
/// which holds nothing of what a function does as a panic goes through it.
///
/// # Errors
///
/// Returns a message when a path holds a zero byte or lld refuses the link, whose own messages go to standard error.
pub fn link(
    object: &Path,
    runtime: &Path,
    ending: bool,
    libraries: &[Library],
    system: &System,
    executable: &Path,
    strip: bool,
) -> Result<(), String> {
    let text = |path: &Path| path.to_string_lossy().into_owned();
    let shorter = runtime.with_extension("ending.a");
    let archive = if ending && shorter.exists() { &shorter } else { runtime };
    let mut tables = Vec::new();
    let mut called = Vec::new();
    for library in libraries {
        let folder = library.folder(runtime);
        let (table, archives) = library.archives();
        tables.push(text(&folder.join(table)));
        called.extend(archives.iter().map(|archive| text(&folder.join(archive))));
    }
    // Whole, so each table's function takes the place of the runtime's, which says there is none.
    if !tables.is_empty() {
        tables.insert(0, "--whole-archive".to_owned());
        tables.push("--no-whole-archive".to_owned());
    }
    let arguments: Vec<String> = match system {
        System::MacOs { sdk } => {
            let architecture = if cfg!(target_arch = "aarch64") { "arm64" } else { "x86_64" };

            ["ld64.lld", "-arch", architecture, "-platform_version", "macos", MACOS, MACOS]
                .into_iter()
                .map(str::to_owned)
                .chain([
                    "-syslibroot".to_owned(),
                    text(sdk),
                    "-dead_strip".to_owned(),
                    "-no_exported_symbols".to_owned(),
                ])
                .chain(strip.then_some(["-x".to_owned(), "-S".to_owned()]).into_iter().flatten())
                .chain(["-o".to_owned(), text(executable), text(object), text(archive)])
                .chain(["-lSystem".to_owned(), "-liconv".to_owned()])
                .collect()
        }
        // The program names its own functions in a trace, so the executable needs no names beside its code.
        System::Musl { libraries: musl } => ["ld.lld", "-static", "--gc-sections", "--eh-frame-hdr"]
            .into_iter()
            .chain(strip.then_some("--strip-all"))
            .chain(["-o"])
            .map(str::to_owned)
            .chain([text(executable), text(&musl.join("crt1.o")), text(&musl.join("crti.o"))])
            .chain([text(object)])
            .chain(tables)
            .chain([text(archive), "--start-group".to_owned()])
            .chain(called)
            .chain([text(&musl.join("libc.a")), text(&musl.join("libunwind.a")), "--end-group".to_owned()])
            .chain([text(&musl.join("crtn.o"))])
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
