//! Links a program's object with sharp/runtime into one executable, with lld.

use std::ffi::CString;
use std::ffi::c_char;
use std::ffi::c_int;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::PoisonError;

use crate::llvm::Object;
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
use mago_hash::HashSet;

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

/// Links `objects` as [`link()`] does, onto an image of the runtime where this platform has one.
///
/// That takes a fraction of the time. The folder `images` keeps the image for the next link, under a name that says what
/// it was made of and by which `compiler`. The executable holds no lines of the runtime's own code.
///
/// # Errors
///
/// As [`link()`].
pub fn link_onto_image(
    objects: &[Object],
    runtime: &Path,
    libraries: &[Library],
    system: &System,
    executable: &Path,
    (images, compiler): (&Path, &[u8]),
    ready: Option<Ready>,
) -> Result<(), String> {
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    {
        let linked = image_of(runtime, libraries, system, (images, compiler)).and_then(|image| {
            let ready = ready.filter(|ready| ready.path == image && ready.executable == executable);
            let ready = ready.map_or_else(|| crate::image::Ready::read(&image, executable), |ready| Ok(ready.image))?;

            crate::image::link(objects, ready, executable)
        });
        match linked {
            Ok(()) => return Ok(()),
            Err(why) => tracing::debug!("Links with lld, since {why}."),
        }
    }
    #[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
    let _ = (images, compiler, ready);
    let paths: Vec<PathBuf> = objects.iter().map(|object| object.path.clone()).collect();

    link(&paths, runtime, libraries, system, executable)
}

/// An image that [`link_onto_image`] may link onto, read before the program it is for is compiled.
#[derive(Debug)]
pub struct Ready {
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    path: PathBuf,
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    executable: PathBuf,
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    image: crate::image::Ready,
}

impl Ready {
    /// The image of the `runtime` and the `libraries`, for a link into `executable`. None when the folder `images` holds
    /// no such image.
    #[must_use]
    pub fn read(
        runtime: &Path,
        libraries: &[Library],
        executable: &Path,
        (images, compiler): (&Path, &[u8]),
    ) -> Option<Self> {
        #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
        {
            let path = image_path(runtime, libraries, (images, compiler)).ok().filter(|path| path.is_file())?;
            let image = crate::image::Ready::read(&path, executable).ok()?;

            Some(Self { path, executable: executable.to_path_buf(), image })
        }
        #[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
        {
            let _ = (runtime, libraries, executable, images, compiler);

            None
        }
    }
}

/// The path of the image of the runtime and the `libraries` in the folder `images`.
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn image_path(runtime: &Path, libraries: &[Library], (images, compiler): (&Path, &[u8])) -> Result<PathBuf, String> {
    use std::os::unix::fs::MetadataExt;

    let held = std::fs::metadata(runtime).map_err(|error| error.to_string())?;
    let made_of =
        format!("{compiler:?}{}{}{}{}{libraries:?}", runtime.display(), held.size(), held.mtime(), held.mtime_nsec());

    Ok(images.join(format!("{:032x}.elf", xxhash_rust::xxh3::xxh3_128(made_of.as_bytes()))))
}

/// The path of the image of the runtime, with all of it that links, which is linked when the folder `images` holds none.
/// It is the same for every program, so a program is the same whatever this machine linked before it.
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn image_of(
    runtime: &Path,
    libraries: &[Library],
    system: &System,
    (images, compiler): (&Path, &[u8]),
) -> Result<PathBuf, String> {
    let told = |error: std::io::Error| error.to_string();
    let path = image_path(runtime, libraries, (images, compiler))?;
    if path.is_file() {
        return Ok(path);
    }
    let System::Musl { libraries: musl } = system else {
        return Err("only a program for Linux links onto an image".to_owned());
    };
    let beside = libraries.iter().flat_map(|library| {
        let (table, called) = library.archives();
        let folder = library.folder(runtime);

        std::iter::once(table).chain(called.iter().copied()).map(move |name| folder.join(name)).collect::<Vec<_>>()
    });
    let archives: Vec<Vec<u8>> = std::iter::once(runtime.to_path_buf())
        .chain(beside)
        .chain(["libc.a", "libunwind.a"].map(|name| musl.join(name)))
        .map(std::fs::read)
        .collect::<Result<_, _>>()
        .map_err(told)?;
    let called = crate::image::CALLED.iter().map(|name| name.as_bytes().to_vec());
    let names: HashSet<Vec<u8>> = crate::roots::linkable(&archives, b"sharp_")?.into_iter().chain(called).collect();
    let mut ordered: Vec<&Vec<u8>> = names.iter().collect();
    ordered.sort_unstable();
    let asked = ordered.into_iter().map(|name| format!("--undefined={}", String::from_utf8_lossy(name)));
    let options = std::iter::once("--strip-debug".to_owned()).chain(asked).collect();

    std::fs::create_dir_all(images).map_err(told)?;
    let process = std::process::id();
    let beside = |ending: &str| path.with_extension(format!("{process}{ending}"));
    let (start, partial) = (beside(".o"), beside(""));
    std::fs::write(&start, crate::llvm::units::start_object(crate::image::SLOT)?).map_err(told)?;
    let linked = run_lld(std::slice::from_ref(&start), runtime, libraries, system, &partial, options);
    let _ = std::fs::remove_file(&start);
    linked?;
    // The image takes its name last, as a link that finds it reads its symbols beside it.
    let exported = beside(".symbols");
    std::fs::write(&exported, crate::image::export(&partial, &names)?).map_err(told)?;
    crate::image::settle(&partial)?;
    std::fs::rename(&exported, crate::image::exports(&path)).map_err(told)?;
    std::fs::rename(&partial, &path).map_err(told)?;
    // The image of an install that is gone has no other owner.
    let old = std::time::SystemTime::now() - std::time::Duration::from_hours(7 * 24);
    for entry in std::fs::read_dir(images).map_err(told)?.flatten() {
        let is_old = entry.metadata().and_then(|held| held.modified()).is_ok_and(|made| made < old);
        if is_old && ![path.clone(), crate::image::exports(&path)].contains(&entry.path()) {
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
