//! Links a program's object with sharp/runtime into one executable, with lld.

use std::ffi::CString;
use std::ffi::c_char;
use std::ffi::c_int;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::PoisonError;

use object::Object;
use object::ObjectSymbol;

mod order;
mod trimmed;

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

/// Whether the program of the object hands the runtime the table its traces are read with.
fn shows_traces(object: &[u8]) -> bool {
    let Ok(object) = object::File::parse(object) else {
        return true;
    };

    object.symbols().any(|symbol| symbol.name() == Ok("sharp_trace_table"))
}

/// Links `object` with the `runtime` archive and each of `libraries` into `executable`, for the processor type this
/// build runs on.
///
/// Only a `named` executable holds the names of its functions, for a profiler.
///
/// # Errors
///
/// Returns a message when a path holds a zero byte or lld refuses the link, whose own messages go to standard error.
pub fn link(
    object: &Path,
    runtime: &Path,
    libraries: &[Library],
    system: &System,
    executable: &Path,
    named: bool,
) -> Result<(), String> {
    let text = |path: &Path| path.to_string_lossy().into_owned();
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
    let [ordered, trimmed, unwinder] =
        ["order", "runtime.a", "unwind.a"].map(|extension| executable.with_extension(extension));
    // What says how to go back over a frame is only read by a trace, a panic a caller catches, C++, and a profiler.
    let mut walks = true;
    if let System::Musl { libraries: musl } = system {
        let read = |path: &Path| std::fs::read(path).map_err(|why| format!("{} can't be read: {why}.", path.display()));
        let write = |path: &Path, bytes: &[u8]| {
            std::fs::write(path, bytes).map_err(|why| format!("{} can't be written: {why}.", path.display()))
        };
        let libc = musl.join("libc.a");
        let (held, system) = (read(runtime)?, read(&libc)?);
        walks = named || !libraries.is_empty() || !trimmed::ends_on_a_panic(&held) || shows_traces(&read(object)?);
        let held = trimmed::of(held, walks);
        write(&ordered, order::of(&[(runtime, &held), (&libc, &system)])?.as_bytes())?;
        write(&trimmed, &held)?;
        write(&unwinder, &trimmed::of(read(&musl.join("libunwind.a"))?, walks))?;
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
        System::Musl { libraries: musl } => ["ld.lld", "-static", "--gc-sections"]
            .into_iter()
            .chain(walks.then_some("--eh-frame-hdr"))
            .chain(["-o"])
            .map(str::to_owned)
            .chain([text(executable), text(&musl.join("crt1.o")), text(&musl.join("crti.o"))])
            // A function the program runs without is in the order too.
            .chain(["--no-warn-symbol-ordering".to_owned(), format!("--symbol-ordering-file={}", text(&ordered))])
            .chain([text(object)])
            .chain(tables)
            .chain([text(&trimmed), "--start-group".to_owned()])
            .chain(called)
            .chain([text(&musl.join("libc.a")), text(&unwinder), "--end-group".to_owned()])
            .chain([text(&musl.join("crtn.o"))])
            .chain((!named).then(|| "--strip-all".to_owned()))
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
    if matches!(system, System::Musl { .. }) {
        for written in [&ordered, &trimmed, &unwinder] {
            let _ = std::fs::remove_file(written);
        }
    }
    if code == 0 { Ok(()) } else { Err(format!("lld could not link {}.", executable.display())) }
}
