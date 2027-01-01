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

/// Links `objects` as [`link()`] does, onto an image of the runtime where this platform has one, which takes a fraction
/// of the time. The folder `images` keeps the image for the next link, under a name that says what it was made of and by
/// which `compiler`. The executable holds no lines of the runtime's own code.
///
/// # Errors
///
/// As [`link()`].
pub fn link_onto_image(
    objects: &[PathBuf],
    runtime: &Path,
    libraries: &[Library],
    system: &System,
    executable: &Path,
    (images, compiler): (&Path, &[u8]),
) -> Result<(), String> {
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    {
        let image = |asked: &_| image_of(asked, runtime, libraries, system, (images, compiler));
        match crate::image::link(objects, image, executable) {
            Ok(()) => return Ok(()),
            Err(why) => tracing::debug!("Links with lld, since {why}."),
        }
    }
    #[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
    let _ = (images, compiler);

    link(objects, runtime, libraries, system, executable)
}

/// The path of the image of the runtime that holds each symbol of `asked`. One that lacks a symbol is linked again with
/// it and all it held, so the programs of a machine soon share one that holds what they all ask.
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn image_of(
    asked: &std::collections::BTreeSet<Vec<u8>>,
    runtime: &Path,
    libraries: &[Library],
    system: &System,
    (images, compiler): (&Path, &[u8]),
) -> Result<PathBuf, String> {
    use std::os::unix::fs::MetadataExt;

    let told = |error: std::io::Error| error.to_string();
    let held = std::fs::metadata(runtime).map_err(told)?;
    let made_of =
        format!("{compiler:?}{}{}{}{}{libraries:?}", runtime.display(), held.size(), held.mtime(), held.mtime_nsec());
    let name = format!("{:032x}", xxhash_rust::xxh3::xxh3_128(made_of.as_bytes()));
    // The names an image holds stand in a file beside it, one on each line, and say by their hash which image it is.
    let names = images.join(&name);
    let image = |names: &[u8]| images.join(format!("{name}-{:016x}.elf", xxhash_rust::xxh3::xxh3_64(names)));
    let before = std::fs::read(&names).unwrap_or_default();
    let mut roots: std::collections::BTreeSet<&[u8]> =
        before.split(|byte| *byte == b'\n').filter(|name| !name.is_empty()).collect();
    let path = image(&before);
    if asked.iter().all(|name| roots.contains(name.as_slice())) && path.is_file() {
        return Ok(path);
    }
    roots.extend(asked.iter().map(Vec::as_slice));
    let now = roots.iter().copied().collect::<Vec<_>>().join(&b'\n');
    let path = image(&now);

    std::fs::create_dir_all(images).map_err(told)?;
    let process = std::process::id();
    let (start, partial) = (images.join(format!("{name}.{process}.o")), images.join(format!("{name}.{process}.elf")));
    std::fs::write(&start, crate::llvm::units::start_object(crate::image::SLOT)?).map_err(told)?;
    let options = roots
        .iter()
        .map(|name| format!("--undefined={}", String::from_utf8_lossy(name)))
        .chain(["--strip-debug".to_owned()])
        .collect();
    let linked = run_lld(std::slice::from_ref(&start), runtime, libraries, system, &partial, options);
    let _ = std::fs::remove_file(&start);
    linked?;
    std::fs::rename(&partial, &path).map_err(told)?;
    let listed = images.join(format!("{name}.{process}.names"));
    std::fs::write(&listed, &now).and_then(|()| std::fs::rename(&listed, &names)).map_err(told)?;
    // Each image an earlier one or an install that is gone left is of no use once it is old.
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(24 * 60 * 60);
    for entry in std::fs::read_dir(images).map_err(told)?.flatten() {
        let is_old = entry.metadata().and_then(|held| held.modified()).is_ok_and(|made| made < old);
        if is_old && ![&path, &names].contains(&&entry.path()) {
            let _ = std::fs::remove_file(entry.path());
        }
    }

    Ok(path)
}

/// Links `objects` with the `runtime` archive and each of `libraries` into `executable`, for the processor type this
/// build runs on.
///
/// # Errors
///
/// Returns a message when a path holds a zero byte or lld refuses the link, whose own messages go to standard error.
pub fn link(
    objects: &[PathBuf],
    runtime: &Path,
    libraries: &[Library],
    system: &System,
    executable: &Path,
) -> Result<(), String> {
    run_lld(objects, runtime, libraries, system, executable, Vec::new())
}

/// [`link()`] with `options` of lld's own before the rest.
fn run_lld(
    objects: &[PathBuf],
    runtime: &Path,
    libraries: &[Library],
    system: &System,
    executable: &Path,
    options: Vec<String>,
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
    let arguments: Vec<String> = match system {
        System::MacOs { sdk } => {
            let _ = options;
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
                .chain(["-o".to_owned(), text(executable)])
                .chain(objects.iter().map(|object| text(object)))
                .chain([text(runtime)])
                .chain(["-lSystem".to_owned(), "-liconv".to_owned()])
                .collect()
        }
        System::Musl { libraries: musl } => ["ld.lld", "-static", "--gc-sections", "--eh-frame-hdr"]
            .into_iter()
            .map(str::to_owned)
            .chain(options)
            .chain(["-o".to_owned()])
            .chain([text(executable), text(&musl.join("crt1.o")), text(&musl.join("crti.o"))])
            .chain(objects.iter().map(|object| text(object)))
            .chain(tables)
            .chain([text(runtime), "--start-group".to_owned()])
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
