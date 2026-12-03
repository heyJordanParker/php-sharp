//! The macOS watcher: notify 8.2's FSEvents watcher, whose CoreServices and CoreFoundation functions load with `dlopen`
//! when a watcher is made, so mago links no framework and a start of mago loads none (#832). Its streams, its run loop
//! thread and the events it reports are notify's.

use std::ffi::CStr;
use std::ffi::CString;
use std::ffi::c_char;
use std::ffi::c_void;
use std::path::Path;
use std::path::PathBuf;
use std::ptr;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::OnceLock;
use std::sync::mpsc;
use std::thread;

use mago_hash::HashMap;
use mago_hash::HashMapExt;
use notify::Config;
use notify::Error;
use notify::Event;
use notify::EventHandler;
use notify::EventKind;
use notify::PathsMut;
use notify::RecursiveMode;
use notify::Watcher;
use notify::WatcherKind;
use notify::event::CreateKind;
use notify::event::DataChange;
use notify::event::Flag;
use notify::event::MetadataKind;
use notify::event::ModifyKind;
use notify::event::RemoveKind;
use notify::event::RenameMode;

type CFRef = *mut c_void;
type CFIndex = isize;
type Boolean = u8;
type EventId = u64;

const CORE_FOUNDATION: &str = "/System/Library/Frameworks/CoreFoundation.framework/CoreFoundation";
const CORE_SERVICES: &str = "/System/Library/Frameworks/CoreServices.framework/CoreServices";

const SINCE_NOW: EventId = 0xFFFF_FFFF_FFFF_FFFF;
const CREATE_NO_DEFER: u32 = 0x0000_0002;
const CREATE_FILE_EVENTS: u32 = 0x0000_0010;
const COMPARE_CASE_INSENSITIVE: usize = 1;
const COMPARE_EQUAL_TO: CFIndex = 0;
const POSIX_PATH_STYLE: CFIndex = 0;

const MUST_SCAN_SUBDIRS: u32 = 0x0000_0001;
const USER_DROPPED: u32 = 0x0000_0002;
const KERNEL_DROPPED: u32 = 0x0000_0004;
const HISTORY_DONE: u32 = 0x0000_0010;
const ROOT_CHANGED: u32 = 0x0000_0020;
const MOUNT: u32 = 0x0000_0040;
const UNMOUNT: u32 = 0x0000_0080;
const ITEM_CREATED: u32 = 0x0000_0100;
const ITEM_REMOVED: u32 = 0x0000_0200;
const INODE_META_MOD: u32 = 0x0000_0400;
const ITEM_RENAMED: u32 = 0x0000_0800;
const ITEM_MODIFIED: u32 = 0x0000_1000;
const FINDER_INFO_MOD: u32 = 0x0000_2000;
const ITEM_CHANGE_OWNER: u32 = 0x0000_4000;
const ITEM_XATTR_MOD: u32 = 0x0000_8000;
const IS_FILE: u32 = 0x0001_0000;
const IS_DIR: u32 = 0x0002_0000;
const IS_SYMLINK: u32 = 0x0004_0000;
const OWN_EVENT: u32 = 0x0008_0000;
const IS_HARDLINK: u32 = 0x0010_0000;
const ITEM_CLONED: u32 = 0x0040_0000;

type StreamCallback = extern "C" fn(CFRef, *mut c_void, usize, *mut c_void, *const u32, *const EventId);

/// The `FSEventStreamContext` a stream is made with.
#[repr(C)]
struct StreamContext {
    version: CFIndex,
    info: *mut c_void,
    retain: Option<extern "C" fn(*const c_void) -> *const c_void>,
    release: Option<extern "C" fn(*const c_void)>,
    copy_description: Option<extern "C" fn(*const c_void) -> CFRef>,
}

/// The CoreFoundation and CoreServices functions the watcher calls, each found by `dlsym` in its framework.
struct Frameworks {
    release: unsafe extern "C" fn(CFRef),
    array_create_mutable: unsafe extern "C" fn(CFRef, CFIndex, *const c_void) -> CFRef,
    array_append_value: unsafe extern "C" fn(CFRef, CFRef),
    array_get_count: unsafe extern "C" fn(CFRef) -> CFIndex,
    array_get_value_at_index: unsafe extern "C" fn(CFRef, CFIndex) -> CFRef,
    array_insert_value_at_index: unsafe extern "C" fn(CFRef, CFIndex, CFRef),
    array_remove_value_at_index: unsafe extern "C" fn(CFRef, CFIndex),
    string_compare: unsafe extern "C" fn(CFRef, CFRef, usize) -> CFIndex,
    run_loop_get_current: unsafe extern "C" fn() -> CFRef,
    run_loop_run: unsafe extern "C" fn(),
    run_loop_stop: unsafe extern "C" fn(CFRef),
    run_loop_is_waiting: unsafe extern "C" fn(CFRef) -> Boolean,
    url_create_from_file_system_representation: unsafe extern "C" fn(CFRef, *const u8, CFIndex, Boolean) -> CFRef,
    url_copy_absolute_url: unsafe extern "C" fn(CFRef) -> CFRef,
    url_resource_is_reachable: unsafe extern "C" fn(CFRef, *mut CFRef) -> Boolean,
    url_copy_last_path_component: unsafe extern "C" fn(CFRef) -> CFRef,
    url_create_copy_deleting_last_path_component: unsafe extern "C" fn(CFRef, CFRef) -> CFRef,
    url_create_file_reference_url: unsafe extern "C" fn(CFRef, CFRef, *mut CFRef) -> CFRef,
    url_create_file_path_url: unsafe extern "C" fn(CFRef, CFRef, *mut CFRef) -> CFRef,
    url_create_copy_appending_path_component: unsafe extern "C" fn(CFRef, CFRef, CFRef, Boolean) -> CFRef,
    url_copy_file_system_path: unsafe extern "C" fn(CFRef, CFIndex) -> CFRef,
    type_array_callbacks: *const c_void,
    run_loop_default_mode: CFRef,
    stream_create: unsafe extern "C" fn(CFRef, StreamCallback, *const StreamContext, CFRef, EventId, f64, u32) -> CFRef,
    stream_schedule_with_run_loop: unsafe extern "C" fn(CFRef, CFRef, CFRef),
    stream_start: unsafe extern "C" fn(CFRef) -> Boolean,
    stream_stop: unsafe extern "C" fn(CFRef),
    stream_invalidate: unsafe extern "C" fn(CFRef),
    stream_release: unsafe extern "C" fn(CFRef),
    stream_get_device_being_watched: unsafe extern "C" fn(CFRef) -> i32,
    get_current_event_id: unsafe extern "C" fn() -> EventId,
    purge_events_for_device_up_to_event_id: unsafe extern "C" fn(i32, EventId) -> Boolean,
}

// SAFETY: every field is a function or a constant of a framework, which any thread may call or read.
unsafe impl Send for Frameworks {}
// SAFETY: as for `Send`: nothing in the table changes once it is loaded.
unsafe impl Sync for Frameworks {}

/// The address of `name` in the framework `library` opened, or the error that names both.
fn symbol(library: *mut c_void, framework: &str, name: &str) -> Result<*mut c_void, String> {
    let c_name = CString::new(name).map_err(|error| error.to_string())?;
    // SAFETY: `library` is a handle `dlopen` returned, and `c_name` is a C string.
    let address = unsafe { libc::dlsym(library, c_name.as_ptr()) };
    if address.is_null() { Err(format!("{framework} has no {name}")) } else { Ok(address) }
}

/// The function at `address` as the function pointer type `F`.
///
/// # Safety
///
/// `address` is a function whose C signature `F` declares.
unsafe fn function<F>(address: *mut c_void) -> F
where
    F: Copy,
{
    const { assert!(size_of::<F>() == size_of::<*mut c_void>(), "a function pointer is the size of an address") };
    // SAFETY: `F` is a function pointer of the address's own signature, as the caller states, and is the size of the
    // address, so its bits are the address.
    unsafe { std::mem::transmute_copy::<*mut c_void, F>(&address) }
}

/// The framework at `path`, opened with `dlopen`, or the error that names it.
fn open(path: &str) -> Result<*mut c_void, String> {
    let c_path = CString::new(path).map_err(|error| error.to_string())?;
    // SAFETY: `c_path` is a C string, and the framework stays open for the life of the process.
    let library = unsafe { libc::dlopen(c_path.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL) };
    if library.is_null() { Err(format!("mago could not load {path}")) } else { Ok(library) }
}

impl Frameworks {
    /// Opens CoreFoundation and CoreServices and finds each function the watcher calls.
    fn load() -> Result<Self, String> {
        let foundation = open(CORE_FOUNDATION)?;
        let services = open(CORE_SERVICES)?;
        let cf = |name: &str| symbol(foundation, CORE_FOUNDATION, name);
        let fs = |name: &str| symbol(services, CORE_SERVICES, name);
        let mode = cf("kCFRunLoopDefaultMode")?.cast::<CFRef>();

        macro_rules! function {
            ($address:expr) => {
                // SAFETY: the symbol is the framework's function of the field's C signature, as Apple's headers
                // declare it.
                unsafe { function($address?) }
            };
        }

        Ok(Self {
            release: function!(cf("CFRelease")),
            array_create_mutable: function!(cf("CFArrayCreateMutable")),
            array_append_value: function!(cf("CFArrayAppendValue")),
            array_get_count: function!(cf("CFArrayGetCount")),
            array_get_value_at_index: function!(cf("CFArrayGetValueAtIndex")),
            array_insert_value_at_index: function!(cf("CFArrayInsertValueAtIndex")),
            array_remove_value_at_index: function!(cf("CFArrayRemoveValueAtIndex")),
            string_compare: function!(cf("CFStringCompare")),
            run_loop_get_current: function!(cf("CFRunLoopGetCurrent")),
            run_loop_run: function!(cf("CFRunLoopRun")),
            run_loop_stop: function!(cf("CFRunLoopStop")),
            run_loop_is_waiting: function!(cf("CFRunLoopIsWaiting")),
            url_create_from_file_system_representation: function!(cf("CFURLCreateFromFileSystemRepresentation")),
            url_copy_absolute_url: function!(cf("CFURLCopyAbsoluteURL")),
            url_resource_is_reachable: function!(cf("CFURLResourceIsReachable")),
            url_copy_last_path_component: function!(cf("CFURLCopyLastPathComponent")),
            url_create_copy_deleting_last_path_component: function!(cf("CFURLCreateCopyDeletingLastPathComponent")),
            url_create_file_reference_url: function!(cf("CFURLCreateFileReferenceURL")),
            url_create_file_path_url: function!(cf("CFURLCreateFilePathURL")),
            url_create_copy_appending_path_component: function!(cf("CFURLCreateCopyAppendingPathComponent")),
            url_copy_file_system_path: function!(cf("CFURLCopyFileSystemPath")),
            type_array_callbacks: cf("kCFTypeArrayCallBacks")?.cast_const(),
            // SAFETY: `kCFRunLoopDefaultMode` is a `CFStringRef` variable CoreFoundation sets before it returns from
            // `dlopen`, and `mode` is its address.
            run_loop_default_mode: unsafe { mode.read() },
            stream_create: function!(fs("FSEventStreamCreate")),
            stream_schedule_with_run_loop: function!(fs("FSEventStreamScheduleWithRunLoop")),
            stream_start: function!(fs("FSEventStreamStart")),
            stream_stop: function!(fs("FSEventStreamStop")),
            stream_invalidate: function!(fs("FSEventStreamInvalidate")),
            stream_release: function!(fs("FSEventStreamRelease")),
            stream_get_device_being_watched: function!(fs("FSEventStreamGetDeviceBeingWatched")),
            get_current_event_id: function!(fs("FSEventsGetCurrentEventId")),
            purge_events_for_device_up_to_event_id: function!(fs("FSEventsPurgeEventsForDeviceUpToEventId")),
        })
    }

    /// The frameworks, loaded on the first call, or the error that names the one that failed to load.
    fn get() -> notify::Result<&'static Self> {
        static FRAMEWORKS: OnceLock<Result<Frameworks, String>> = OnceLock::new();

        FRAMEWORKS.get_or_init(Self::load).as_ref().map_err(|error| Error::generic(error))
    }

    /// The `CFStringRef` of `path`'s real path, made as fsevent-sys 4.1's `str_path_to_cfstring_ref` makes it: the
    /// parts of the path that don't exist yet are appended to the real path of the part that does. A null pointer
    /// when CoreFoundation can't make it.
    fn path_string(&self, path: &str) -> CFRef {
        let Ok(c_path) = CString::new(path) else {
            return ptr::null_mut();
        };
        let length = c_path.as_bytes().len() as CFIndex;
        // SAFETY: `c_path` holds `length` bytes.
        let mut url = unsafe {
            (self.url_create_from_file_system_representation)(ptr::null_mut(), c_path.as_ptr().cast(), length, 0)
        };
        if url.is_null() {
            return ptr::null_mut();
        }
        // SAFETY: `url` is a URL CoreFoundation made.
        let mut placeholder = unsafe { (self.url_copy_absolute_url)(url) };
        // SAFETY: the copy holds no reference to `url`, which is released once.
        unsafe { (self.release)(url) };
        if placeholder.is_null() {
            return ptr::null_mut();
        }

        let mut imaginary: CFRef = ptr::null_mut();
        // SAFETY: `placeholder` is a URL, and a null error pointer asks for no error.
        while unsafe { (self.url_resource_is_reachable)(placeholder, ptr::null_mut()) } == 0 {
            if imaginary.is_null() {
                // SAFETY: the array's callbacks are CoreFoundation's own for CF types.
                imaginary = unsafe { (self.array_create_mutable)(ptr::null_mut(), 0, self.type_array_callbacks) };
                if imaginary.is_null() {
                    // SAFETY: `placeholder` is released once.
                    unsafe { (self.release)(placeholder) };
                    return ptr::null_mut();
                }
            }
            // SAFETY: `placeholder` is a URL.
            let child = unsafe { (self.url_copy_last_path_component)(placeholder) };
            // SAFETY: the array retains `child`.
            unsafe { (self.array_insert_value_at_index)(imaginary, 0, child) };
            // SAFETY: the array holds its own reference, so this one is released.
            unsafe { (self.release)(child) };
            // SAFETY: `placeholder` is a URL.
            url = unsafe { (self.url_create_copy_deleting_last_path_component)(ptr::null_mut(), placeholder) };
            // SAFETY: the copy holds no reference to `placeholder`, which is released once.
            unsafe { (self.release)(placeholder) };
            placeholder = url;
        }

        let mut error: CFRef = ptr::null_mut();
        // SAFETY: `placeholder` is a reachable URL, and `error` takes any error CoreFoundation makes.
        url = unsafe { (self.url_create_file_reference_url)(ptr::null_mut(), placeholder, &raw mut error) };
        // SAFETY: `placeholder` is released once.
        unsafe { (self.release)(placeholder) };
        if url.is_null() {
            self.release_both(imaginary, error);
            return ptr::null_mut();
        }
        // SAFETY: `url` is a file reference URL.
        placeholder = unsafe { (self.url_create_file_path_url)(ptr::null_mut(), url, &raw mut error) };
        // SAFETY: `url` is released once.
        unsafe { (self.release)(url) };
        if placeholder.is_null() {
            self.release_both(imaginary, error);
            return ptr::null_mut();
        }

        if !imaginary.is_null() {
            // SAFETY: `imaginary` is an array.
            let count = unsafe { (self.array_get_count)(imaginary) };
            for index in 0..count {
                // SAFETY: `index` is below the array's count.
                let component = unsafe { (self.array_get_value_at_index)(imaginary, index) };
                // SAFETY: `placeholder` is a URL and `component` a path component.
                url = unsafe {
                    (self.url_create_copy_appending_path_component)(ptr::null_mut(), placeholder, component, 0)
                };
                // SAFETY: `placeholder` is released once.
                unsafe { (self.release)(placeholder) };
                if url.is_null() {
                    // SAFETY: `imaginary` is released once.
                    unsafe { (self.release)(imaginary) };
                    return ptr::null_mut();
                }
                placeholder = url;
            }
            // SAFETY: `imaginary` is released once.
            unsafe { (self.release)(imaginary) };
        }

        // SAFETY: `placeholder` is a file path URL.
        let path = unsafe { (self.url_copy_file_system_path)(placeholder, POSIX_PATH_STYLE) };
        // SAFETY: `placeholder` is released once.
        unsafe { (self.release)(placeholder) };

        path
    }

    /// Releases each of `first` and `second` that isn't null.
    fn release_both(&self, first: CFRef, second: CFRef) {
        for object in [first, second] {
            if !object.is_null() {
                // SAFETY: `object` is a CoreFoundation object this watcher holds the one reference to.
                unsafe { (self.release)(object) };
            }
        }
    }
}

/// The events FSEvents' flags give, as notify 8.2 gives them.
fn translate_flags(flags: u32) -> Vec<Event> {
    let has = |flag: u32| flags & flag != 0;
    let mut events = Vec::new();
    if has(HISTORY_DONE) {
        return events;
    }
    if has(MUST_SCAN_SUBDIRS) {
        let event = Event::new(EventKind::Other).set_flag(Flag::Rescan);
        events.push(if has(USER_DROPPED) {
            event.set_info("rescan: user dropped")
        } else if has(KERNEL_DROPPED) {
            event.set_info("rescan: kernel dropped")
        } else {
            event
        });
    }
    if has(ROOT_CHANGED) {
        events.push(Event::new(EventKind::Modify(ModifyKind::Name(RenameMode::From))).set_info("root changed"));
    }
    if has(MOUNT) {
        events.push(Event::new(EventKind::Create(CreateKind::Other)).set_info("mount"));
    }
    if has(UNMOUNT) {
        events.push(Event::new(EventKind::Remove(RemoveKind::Other)).set_info("mount"));
    }
    let link = |event: Event, any: Event| {
        if has(IS_SYMLINK) {
            event.set_info("is: symlink")
        } else if has(IS_HARDLINK) {
            event.set_info("is: hardlink")
        } else if has(ITEM_CLONED) {
            event.set_info("is: clone")
        } else {
            any
        }
    };
    if has(ITEM_CREATED) {
        events.push(if has(IS_DIR) {
            Event::new(EventKind::Create(CreateKind::Folder))
        } else if has(IS_FILE) {
            Event::new(EventKind::Create(CreateKind::File))
        } else {
            link(Event::new(EventKind::Create(CreateKind::Other)), Event::new(EventKind::Create(CreateKind::Any)))
        });
    }
    if has(ITEM_REMOVED) {
        events.push(if has(IS_DIR) {
            Event::new(EventKind::Remove(RemoveKind::Folder))
        } else if has(IS_FILE) {
            Event::new(EventKind::Remove(RemoveKind::File))
        } else {
            link(Event::new(EventKind::Remove(RemoveKind::Other)), Event::new(EventKind::Remove(RemoveKind::Any)))
        });
    }
    if has(ITEM_RENAMED) {
        events.push(Event::new(EventKind::Modify(ModifyKind::Name(RenameMode::Any))));
    }
    if has(INODE_META_MOD) {
        events.push(Event::new(EventKind::Modify(ModifyKind::Metadata(MetadataKind::Any))));
    }
    if has(FINDER_INFO_MOD) {
        events.push(
            Event::new(EventKind::Modify(ModifyKind::Metadata(MetadataKind::Other))).set_info("meta: finder info"),
        );
    }
    if has(ITEM_CHANGE_OWNER) {
        events.push(Event::new(EventKind::Modify(ModifyKind::Metadata(MetadataKind::Ownership))));
    }
    if has(ITEM_XATTR_MOD) {
        events.push(Event::new(EventKind::Modify(ModifyKind::Metadata(MetadataKind::Extended))));
    }
    if has(ITEM_MODIFIED) {
        events.push(Event::new(EventKind::Modify(ModifyKind::Data(DataChange::Content))));
    }
    if has(OWN_EVENT) {
        events = events.into_iter().map(|event| event.set_process_id(std::process::id())).collect();
    }

    events
}

/// What a stream's callback reads: the handler, and each watched path with whether its folders below are watched too.
struct StreamContextInfo {
    event_handler: Arc<Mutex<dyn EventHandler>>,
    recursive_info: HashMap<PathBuf, bool>,
}

/// Frees the context when the stream `FSEventStreamCreate` made is released.
extern "C" fn release_context(info: *const c_void) {
    // SAFETY: `info` is the `StreamContextInfo` `run` boxed for the stream, and FSEvents calls `release` once, when it
    // deallocates the stream.
    drop(unsafe { Box::from_raw(info.cast::<StreamContextInfo>().cast_mut()) });
}

/// A run loop or a stream, sent to or from the run loop's thread, as Apple's thread-safety summary lets a `CFRef` move
/// between threads.
struct SendRef(CFRef);

// SAFETY: a CoreFoundation reference may move between threads.
unsafe impl Send for SendRef {}

/// The FSEvents watcher, as notify 8.2's `FsEventWatcher`.
pub(super) struct FsEventWatcher {
    frameworks: &'static Frameworks,
    paths: CFRef,
    event_handler: Arc<Mutex<dyn EventHandler>>,
    runloop: Option<(SendRef, thread::JoinHandle<()>)>,
    recursive_info: HashMap<PathBuf, bool>,
}

// SAFETY: `paths` is used only through `&mut self`, so on one thread at a time.
unsafe impl Send for FsEventWatcher {}
// SAFETY: every method that changes the watcher takes `&mut self`.
unsafe impl Sync for FsEventWatcher {}

impl FsEventWatcher {
    fn stop(&mut self) {
        if let Some((runloop, thread_handle)) = self.runloop.take() {
            // SAFETY: `runloop` is the run loop of the thread `run` started, which runs until it is stopped.
            while unsafe { (self.frameworks.run_loop_is_waiting)(runloop.0) } == 0 {
                thread::yield_now();
            }
            // SAFETY: as above.
            unsafe { (self.frameworks.run_loop_stop)(runloop.0) };
            if thread_handle.join().is_err() {
                tracing::warn!("The FSEvents run loop's thread panicked.");
            }
        }
    }

    fn remove_path(&mut self, path: &Path) -> notify::Result<()> {
        let frameworks = self.frameworks;
        let cf_path = frameworks.path_string(&path.to_string_lossy());
        if cf_path.is_null() {
            return Err(Error::watch_not_found().add_path(path.into()));
        }
        // SAFETY: `paths` is the watcher's array.
        let count = unsafe { (frameworks.array_get_count)(self.paths) };
        let mut to_remove = Vec::new();
        for index in 0..count {
            // SAFETY: `index` is below the array's count.
            let item = unsafe { (frameworks.array_get_value_at_index)(self.paths, index) };
            // SAFETY: `item` and `cf_path` are strings.
            if unsafe { (frameworks.string_compare)(item, cf_path, COMPARE_CASE_INSENSITIVE) } == COMPARE_EQUAL_TO {
                to_remove.push(index);
            }
        }
        // SAFETY: `cf_path` is released once.
        unsafe { (frameworks.release)(cf_path) };
        for index in to_remove.into_iter().rev() {
            // SAFETY: each index is below the count, and removing from the end keeps the rest in place.
            unsafe { (frameworks.array_remove_value_at_index)(self.paths, index) };
        }
        let canonical = path.canonicalize().unwrap_or_else(|_| path.to_owned());

        self.recursive_info.remove(&canonical).map(|_| ()).ok_or_else(Error::watch_not_found)
    }

    fn append_path(&mut self, path: &Path, recursive_mode: RecursiveMode) -> notify::Result<()> {
        if !path.exists() {
            return Err(Error::path_not_found().add_path(path.into()));
        }
        let canonical_path = path.canonicalize()?;
        let cf_path = self.frameworks.path_string(&path.to_string_lossy());
        if cf_path.is_null() {
            return Err(Error::path_not_found().add_path(path.into()));
        }
        // SAFETY: the array retains `cf_path`.
        unsafe { (self.frameworks.array_append_value)(self.paths, cf_path) };
        // SAFETY: the array holds its own reference, so this one is released.
        unsafe { (self.frameworks.release)(cf_path) };
        self.recursive_info.insert(canonical_path, matches!(recursive_mode, RecursiveMode::Recursive));

        Ok(())
    }

    fn run(&mut self) -> notify::Result<()> {
        // SAFETY: `paths` is the watcher's array.
        let count = unsafe { (self.frameworks.array_get_count)(self.paths) };
        if count == 0 {
            return Ok(());
        }
        let context = Box::into_raw(Box::new(StreamContextInfo {
            event_handler: Arc::clone(&self.event_handler),
            recursive_info: self.recursive_info.clone(),
        }));
        let stream_context = StreamContext {
            version: 0,
            info: context.cast(),
            retain: None,
            release: Some(release_context),
            copy_description: None,
        };
        // SAFETY: the stream copies the context and the paths, and owns the boxed info, which `release_context` frees.
        let created = unsafe {
            (self.frameworks.stream_create)(
                ptr::null_mut(),
                callback,
                &raw const stream_context,
                self.paths,
                SINCE_NOW,
                0.0,
                CREATE_FILE_EVENTS | CREATE_NO_DEFER,
            )
        };
        if created.is_null() {
            // SAFETY: no stream took the boxed info, so it is freed here, once.
            drop(unsafe { Box::from_raw(context) });
            return Err(Error::generic("FSEvents could not create the stream"));
        }
        let stream = SendRef(created);
        let frameworks = self.frameworks;
        let (sender, receiver) = mpsc::channel();
        let thread_handle = thread::Builder::new().name("mago fsevents loop".to_owned()).spawn(move || {
            let stream = stream;
            // SAFETY: this thread's run loop runs here until `stop` stops it.
            let runloop = unsafe { (frameworks.run_loop_get_current)() };
            // SAFETY: the stream is scheduled on this thread's run loop, in its default mode.
            unsafe { (frameworks.stream_schedule_with_run_loop)(stream.0, runloop, frameworks.run_loop_default_mode) };
            // SAFETY: the stream is scheduled.
            let started = unsafe { (frameworks.stream_start)(stream.0) } != 0;
            if sender.send(started.then_some(SendRef(runloop))).is_err() {
                tracing::warn!("The FSEvents watcher stopped waiting for its run loop.");
            }
            if started {
                // SAFETY: `stop` ends this with `CFRunLoopStop`.
                unsafe { (frameworks.run_loop_run)() };
                // SAFETY: the stream was started on this thread.
                unsafe { (frameworks.stream_stop)(stream.0) };
                // SAFETY: as notify does, the events still pending are purged so the callback isn't called after the
                // stream stopped.
                let event_id = unsafe { (frameworks.get_current_event_id)() };
                // SAFETY: the stream is valid until it is released below.
                let device = unsafe { (frameworks.stream_get_device_being_watched)(stream.0) };
                // SAFETY: `device` and `event_id` are FSEvents' own.
                unsafe { (frameworks.purge_events_for_device_up_to_event_id)(device, event_id) };
            }
            // SAFETY: the stream is stopped, or never started.
            unsafe { (frameworks.stream_invalidate)(stream.0) };
            // SAFETY: the stream is invalidated, and released once.
            unsafe { (frameworks.stream_release)(stream.0) };
        })?;
        let runloop =
            receiver.recv().map_err(|_| Error::generic("the FSEvents run loop's thread ended at its start"))?;
        let Some(runloop) = runloop else {
            return Err(Error::generic("FSEvents could not start the stream"));
        };
        self.runloop = Some((runloop, thread_handle));
        tracing::debug!("The FSEvents stream started on {count} paths.");

        Ok(())
    }
}

/// The stream's callback, which hands each event under a watched path to the handler, as notify 8.2's does.
extern "C" fn callback(
    _stream: CFRef,
    info: *mut c_void,
    num_events: usize,
    event_paths: *mut c_void,
    event_flags: *const u32,
    _event_ids: *const EventId,
) {
    let event_paths = event_paths.cast::<*const c_char>();
    // SAFETY: `info` is the `StreamContextInfo` the stream was made with, which lives until the stream is released.
    let info = unsafe { &*info.cast::<StreamContextInfo>() };
    for index in 0..num_events {
        // SAFETY: FSEvents gives `num_events` paths, so `index` is within them.
        let path_slot = unsafe { event_paths.add(index) };
        // SAFETY: as above.
        let c_path = unsafe { *path_slot };
        // SAFETY: each path FSEvents gives is a C string that lives through the callback.
        let path = PathBuf::from(unsafe { CStr::from_ptr(c_path) }.to_string_lossy().into_owned());
        // SAFETY: FSEvents gives `num_events` flags, so `index` is within them.
        let flags_slot = unsafe { event_flags.add(index) };
        // SAFETY: as above.
        let flags = unsafe { *flags_slot };
        let under_a_watch = info.recursive_info.iter().any(|(watched, recursive)| {
            path.starts_with(watched) && (*recursive || &path == watched || path.parent() == Some(watched.as_path()))
        });
        if !under_a_watch {
            continue;
        }
        tracing::trace!("FSEvent: path = `{}`, flags = {flags:#x}", path.display());
        for event in translate_flags(flags) {
            let event = event.add_path(path.clone());
            match info.event_handler.lock() {
                Ok(mut handler) => handler.handle_event(Ok(event)),
                Err(poisoned) => poisoned.into_inner().handle_event(Ok(event)),
            }
        }
    }
}

impl Watcher for FsEventWatcher {
    fn new<F>(event_handler: F, _config: Config) -> notify::Result<Self>
    where
        F: EventHandler,
    {
        let frameworks = Frameworks::get()?;
        // SAFETY: the array's callbacks are CoreFoundation's own for CF types.
        let paths = unsafe { (frameworks.array_create_mutable)(ptr::null_mut(), 0, frameworks.type_array_callbacks) };

        Ok(Self {
            frameworks,
            paths,
            event_handler: Arc::new(Mutex::new(event_handler)),
            runloop: None,
            recursive_info: HashMap::new(),
        })
    }

    fn watch(&mut self, path: &Path, recursive_mode: RecursiveMode) -> notify::Result<()> {
        self.stop();
        let appended = self.append_path(path, recursive_mode);
        let ran = self.run();
        appended.and(ran)
    }

    fn unwatch(&mut self, path: &Path) -> notify::Result<()> {
        self.stop();
        let removed = self.remove_path(path);
        let ran = self.run();
        removed.and(ran)
    }

    fn paths_mut<'me>(&'me mut self) -> Box<dyn PathsMut + 'me> {
        Box::new(FsEventPathsMut::new(self))
    }

    fn kind() -> WatcherKind {
        WatcherKind::Fsevent
    }
}

struct FsEventPathsMut<'watcher>(&'watcher mut FsEventWatcher);

impl<'watcher> FsEventPathsMut<'watcher> {
    fn new(watcher: &'watcher mut FsEventWatcher) -> Self {
        watcher.stop();
        Self(watcher)
    }
}

impl PathsMut for FsEventPathsMut<'_> {
    fn add(&mut self, path: &Path, recursive_mode: RecursiveMode) -> notify::Result<()> {
        self.0.append_path(path, recursive_mode)
    }

    fn remove(&mut self, path: &Path) -> notify::Result<()> {
        self.0.remove_path(path)
    }

    fn commit(self: Box<Self>) -> notify::Result<()> {
        self.0.run()
    }
}

impl Drop for FsEventWatcher {
    fn drop(&mut self) {
        self.stop();
        // SAFETY: `paths` is the watcher's array, released once.
        unsafe { (self.frameworks.release)(self.paths) };
    }
}
