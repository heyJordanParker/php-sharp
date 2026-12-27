//! The terminal the person is at, which `Console` reads keys from and draws on, and the input the program reads.

use std::borrow::Cow;
use std::io::Write;
use std::mem::ManuallyDrop;
use std::os::fd::RawFd;
use std::sync::Mutex;
use std::sync::Once;
use std::sync::OnceLock;
use std::sync::PoisonError;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::AtomicI32;
use std::sync::atomic::AtomicU32;
use std::sync::atomic::Ordering;

use crate::console;
use crate::value::Text;
use crate::waits::want;

/// What standard input gave that no call has taken.
struct Input {
    held: Vec<u8>,
    ended: bool,
}

static INPUT: Mutex<Input> = Mutex::new(Input { held: Vec::new(), ended: false });

/// The terminal's state as the program found it.
static FIRST: OnceLock<libc::termios> = OnceLock::new();
/// How many open `Screen`s and running questions hold the terminal raw.
static RAW: AtomicU32 = AtomicU32::new(0);
static SCREENS: AtomicU32 = AtomicU32::new(0);
static RESIZED: AtomicBool = AtomicBool::new(false);
/// The pipe a change of the window's size writes to, which ends a wait for a key.
static WINDOW_READ: AtomicI32 = AtomicI32::new(-1);
static WINDOW_WRITE: AtomicI32 = AtomicI32::new(-1);

const ENTER_SCREEN: &[u8] = b"\x1b[?1049h\x1b[H\x1b[2J";
const LEAVE_SCREEN: &[u8] = b"\x1b[?1049l\x1b[?25h";

/// Reads what standard input holds into `input` without waiting, and tells whether that gave more or ended it.
fn fill(input: &mut Input) -> bool {
    if input.ended {
        return false;
    }
    let mut polled = libc::pollfd { fd: 0, events: libc::POLLIN, revents: 0 };
    // SAFETY: the call reads and writes one `pollfd` that lives through it.
    if unsafe { libc::poll(&raw mut polled, 1, 0) } <= 0 {
        return false;
    }
    let mut piece = [0u8; 4096];
    // SAFETY: the call writes at most as many bytes as `piece` holds.
    let read = unsafe { libc::read(0, piece.as_mut_ptr().cast(), piece.len()) };
    match usize::try_from(read) {
        Ok(read) if read > 0 => input.held.extend_from_slice(piece.get(..read).unwrap_or_default()),
        _ if std::io::Error::last_os_error().kind() == std::io::ErrorKind::WouldBlock => return false,
        _ => input.ended = true,
    }

    true
}

fn input() -> std::sync::MutexGuard<'static, Input> {
    INPUT.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whether what a read awaits is there: a line (0), any bytes (1), or a key or a new window size (2). The end of the
/// input answers each. Otherwise the next sleep ends once there is more.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_console_ready(awaited: i64) -> bool {
    let mut input = input();
    loop {
        let there = match awaited {
            0 => input.held.contains(&b'\n'),
            1 => !input.held.is_empty(),
            _ => RESIZED.load(Ordering::Relaxed) || key_length(&input.held).is_some(),
        };
        if there || input.ended {
            return true;
        }
        if !fill(&mut input) {
            break;
        }
    }
    want(0);
    let window = WINDOW_READ.load(Ordering::Relaxed);
    if awaited == 2 && window >= 0 {
        want(window);
    }

    false
}

/// The next line of standard input, or none once it ended: `Console.readLine`.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_console_read_line() -> Option<Text> {
    let mut input = input();
    let mut left = input.held.as_slice();
    let line = console::read_line(&mut left);
    let taken = input.held.len() - left.len();
    input.held.drain(..taken);

    line.map(Text::new)
}

/// The bytes standard input gave, or none once it ended: `Console.readChunk`.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_console_read_chunk() -> Option<Text> {
    let held = std::mem::take(&mut input().held);

    (!held.is_empty()).then(|| Text::new(held))
}

/// How many bytes the first key of `held` takes, or none where it holds no whole key.
fn key_length(held: &[u8]) -> Option<usize> {
    let first = *held.first()?;
    if first != 0x1b {
        let length = match first {
            0xc0..=0xdf => 2,
            0xe0..=0xef => 3,
            0xf0..=0xf7 => 4,
            _ => 1,
        };

        return (held.len() >= length).then_some(length);
    }
    match held.get(1) {
        None => Some(1),
        // A control sequence ends at its first byte from `@` to `~`.
        Some(b'[') if held.len() > 2 => {
            held.iter().skip(2).position(|byte| (0x40..=0x7e).contains(byte)).map(|end| end + 3)
        }
        Some(b'O') if held.len() > 2 => Some(3),
        // What a terminal answers as a string ends at `BEL` or at `ESC \`.
        Some(b']' | b'P') if held.len() > 2 => (2..held.len()).find_map(|at| match held.get(at..) {
            Some([0x07, ..]) => Some(at + 1),
            Some([0x1b, b'\\', ..]) => Some(at + 2),
            _ => None,
        }),
        Some(&next) => key_length(&[next]).and_then(|_| key_length(held.get(1..)?)).map(|length| length + 1),
    }
}

/// The bytes of the next key, or none where no whole one is there.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_console_take_key() -> Option<Text> {
    let mut input = input();
    let length = key_length(&input.held)?;

    Some(Text::new(input.held.drain(..length).collect()))
}

/// The name of the key the terminal sent as `bytes`, as `a`, `up` or `ctrl+c`, or none for one it has no name for.
fn name(bytes: &[u8]) -> Option<Cow<'static, str>> {
    let named = match bytes {
        b"\r" | b"\n" => "enter",
        b"\t" => "tab",
        b" " => "space",
        b"\x7f" | b"\x08" => "backspace",
        b"\x1b" => "esc",
        [control @ 1..=26] => return Some(format!("ctrl+{}", char::from(b'a' + control - 1)).into()),
        [b'\x1b', b'[', sequence @ ..] => return sequence_name(sequence),
        [b'\x1b', b'O', last] => return last_name(*last).map(Cow::Borrowed),
        [b'\x1b', rest @ ..] => return name(rest).map(|key| format!("alt+{key}").into()),
        _ => {
            let text = std::str::from_utf8(bytes).ok()?;
            let mut characters = text.chars();
            let character = characters.next().filter(|character| !character.is_control())?;

            return characters.next().is_none().then(|| character.to_string().into());
        }
    };

    Some(named.into())
}

/// The key the last byte of a sequence names.
fn last_name(last: u8) -> Option<&'static str> {
    Some(match last {
        b'A' => "up",
        b'B' => "down",
        b'C' => "right",
        b'D' => "left",
        b'H' => "home",
        b'F' => "end",
        b'P' => "f1",
        b'Q' => "f2",
        b'R' => "f3",
        b'S' => "f4",
        _ => return None,
    })
}

/// The name of the key sent as `ESC [` and `sequence`, with the keys held beside it.
fn sequence_name(sequence: &[u8]) -> Option<Cow<'static, str>> {
    let (&last, parameters) = sequence.split_last()?;
    let mut numbers = parameters.split(|byte| *byte == b';').map(|part| {
        // The extended keys give the event's kind behind a `:`.
        let part = part.split(|byte| *byte == b':').next()?;

        std::str::from_utf8(part).ok()?.parse::<u32>().ok()
    });
    let first = numbers.next().flatten();
    let held = numbers.next().flatten().unwrap_or(1).saturating_sub(1);
    let key: Cow<'static, str> = match last {
        b'Z' => return Some("shift+tab".into()),
        b'~' => match first? {
            1 | 7 => "home",
            2 => "insert",
            3 => "delete",
            4 | 8 => "end",
            5 => "pageup",
            6 => "pagedown",
            15 => "f5",
            17 => "f6",
            18 => "f7",
            19 => "f8",
            20 => "f9",
            21 => "f10",
            23 => "f11",
            24 => "f12",
            _ => return None,
        }
        .into(),
        b'u' => match first? {
            13 => "enter".into(),
            9 => "tab".into(),
            27 => "esc".into(),
            32 => "space".into(),
            127 => "backspace".into(),
            code => char::from_u32(code).filter(|character| !character.is_control())?.to_string().into(),
        },
        _ => last_name(last)?.into(),
    };
    let modifiers: String = [(4, "ctrl+"), (2, "alt+"), (1, "shift+")]
        .into_iter()
        .filter(|(bit, _)| held & bit != 0)
        .map(|(_, modifier)| modifier)
        .collect();

    Some(if modifiers.is_empty() { key } else { format!("{modifiers}{key}").into() })
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_console_key_name(bytes: ManuallyDrop<Text>) -> Option<Text> {
    name(&bytes).map(|name| Text::new(name.as_bytes().to_vec()))
}

/// The columns and rows of the window, or none where no window is.
fn window() -> Option<(u16, u16)> {
    [1, 2, 0].into_iter().find_map(|descriptor: RawFd| {
        let mut size = libc::winsize { ws_row: 0, ws_col: 0, ws_xpixel: 0, ws_ypixel: 0 };
        // SAFETY: the call writes a `winsize` that lives through it.
        let asked = unsafe { libc::ioctl(descriptor, libc::TIOCGWINSZ, &raw mut size) };

        (asked == 0 && size.ws_col > 0).then_some((size.ws_col, size.ws_row))
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_console_columns() -> i64 {
    window().map_or(-1, |(columns, _)| i64::from(columns))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_console_rows() -> i64 {
    window().map_or(-1, |(_, rows)| i64::from(rows))
}

/// Whether the window's size changed since this was asked.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_console_resized() -> bool {
    let resized = RESIZED.swap(false, Ordering::Relaxed);
    let window = WINDOW_READ.load(Ordering::Relaxed);
    let mut drained = [0u8; 64];
    // SAFETY: the pipe is nonblocking, and the call writes at most as many bytes as `drained` holds.
    while window >= 0 && unsafe { libc::read(window, drained.as_mut_ptr().cast(), drained.len()) } > 0 {}

    resized
}

extern "C" fn window_changed(_signal: libc::c_int) {
    RESIZED.store(true, Ordering::Relaxed);
    // SAFETY: `write` may run in a signal handler, and the pipe is nonblocking.
    unsafe { libc::write(WINDOW_WRITE.load(Ordering::Relaxed), [0u8].as_ptr().cast(), 1) };
}

fn set(state: &libc::termios) {
    // SAFETY: the call reads a `termios` that lives through it.
    unsafe { libc::tcsetattr(0, libc::TCSADRAIN, state) };
}

fn raw(first: libc::termios) {
    let mut raw = first;
    // SAFETY: the call changes a `termios` that lives through it.
    unsafe { libc::cfmakeraw(&raw mut raw) };
    set(&raw);
}

/// Writes past every buffer, as a signal handler may.
fn send(bytes: &[u8]) {
    // SAFETY: the call reads the bytes of a live slice.
    unsafe { libc::write(1, bytes.as_ptr().cast(), bytes.len()) };
}

/// Gives the terminal back as the program found it, whatever still holds it.
pub(crate) fn give_back() {
    if SCREENS.load(Ordering::Relaxed) > 0 {
        send(LEAVE_SCREEN);
    }
    if RAW.load(Ordering::Relaxed) > 0
        && let Some(first) = FIRST.get()
    {
        set(first);
    }
}

/// Takes the terminal again for what still holds it, after [`give_back`].
pub(crate) fn take_back() {
    if RAW.load(Ordering::Relaxed) > 0
        && let Some(first) = FIRST.get()
    {
        raw(*first);
    }
    if SCREENS.load(Ordering::Relaxed) > 0 {
        send(ENTER_SCREEN);
    }
}

extern "C" fn at_exit() {
    give_back();
}

extern "C" fn killed(signal: libc::c_int) {
    give_back();
    handle(signal, libc::SIG_DFL);
    // SAFETY: `raise` may run in a signal handler, and the signal ends the program as it would have.
    unsafe { libc::raise(signal) };
}

/// Has `signal` call `handler`, and gives what it did before.
fn handle(signal: libc::c_int, handler: libc::sighandler_t) -> libc::sighandler_t {
    // SAFETY: each handler here calls only what a signal handler may.
    unsafe { libc::signal(signal, handler) }
}

/// Sets up, once, what gives the terminal back however the program ends, and what wakes a read on a new size.
fn watch() {
    static WATCHED: Once = Once::new();
    WATCHED.call_once(|| {
        let mut pipe = [-1; 2];
        // SAFETY: `pipe` holds the two descriptors the call writes.
        if unsafe { libc::pipe(pipe.as_mut_ptr()) } == 0 {
            for descriptor in pipe {
                // SAFETY: the call sets a flag of a descriptor this function opened.
                unsafe { libc::fcntl(descriptor, libc::F_SETFL, libc::O_NONBLOCK) };
                // SAFETY: as above.
                unsafe { libc::fcntl(descriptor, libc::F_SETFD, libc::FD_CLOEXEC) };
            }
            WINDOW_READ.store(pipe[0], Ordering::Relaxed);
            WINDOW_WRITE.store(pipe[1], Ordering::Relaxed);
        }
        let changed: extern "C" fn(libc::c_int) = window_changed;
        let ended: extern "C" fn(libc::c_int) = killed;
        handle(libc::SIGWINCH, changed as *const () as libc::sighandler_t);
        for signal in [libc::SIGINT, libc::SIGQUIT, libc::SIGTERM, libc::SIGHUP] {
            // A signal the program ignores or catches stays as it is.
            let before = handle(signal, ended as *const () as libc::sighandler_t);
            if before != libc::SIG_DFL {
                handle(signal, before);
            }
        }
        // SAFETY: `at_exit` is a function of no arguments.
        unsafe { libc::atexit(at_exit) };
    });
}

/// Holds the terminal raw, or lets it go, and tells whether there is one.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_console_raw(on: bool) -> bool {
    if !on {
        if RAW.fetch_sub(1, Ordering::Relaxed) == 1
            && let Some(first) = FIRST.get()
        {
            set(first);
        }

        return true;
    }
    // SAFETY: a zeroed `termios` is a value of the type, and the call writes it.
    let mut found: libc::termios = unsafe { std::mem::zeroed() };
    // SAFETY: as above.
    if unsafe { libc::tcgetattr(0, &raw mut found) } != 0 {
        return false;
    }
    watch();
    let first = *FIRST.get_or_init(|| found);
    if RAW.fetch_add(1, Ordering::Relaxed) == 0 {
        console::flush();
        raw(first);
    }

    true
}

/// Opens the full screen, or closes it, and tells whether there is a terminal to open it on.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_console_screen(open: bool) -> bool {
    if open {
        // SAFETY: the call only reads the descriptor.
        if unsafe { libc::isatty(1) } == 0 || !sharp_console_raw(true) {
            return false;
        }
        console::flush();
        if SCREENS.fetch_add(1, Ordering::Relaxed) == 0 {
            send(ENTER_SCREEN);
        }
    } else {
        console::flush();
        if SCREENS.fetch_sub(1, Ordering::Relaxed) == 1 {
            send(LEAVE_SCREEN);
        }
        sharp_console_raw(false);
    }

    true
}

/// Shows `frame` as the whole screen: `Screen.draw`.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_console_draw(frame: ManuallyDrop<Text>) -> bool {
    let mut drawn = b"\x1b[H".to_vec();
    for &byte in frame.iter() {
        // Each line also clears what the last frame left behind it.
        if byte == b'\n' {
            drawn.extend_from_slice(b"\x1b[K\r");
        }
        drawn.push(byte);
    }
    drawn.extend_from_slice(b"\x1b[K\x1b[J");
    let mut output = std::io::stdout().lock();

    output.write_all(&drawn).and_then(|()| output.flush()).is_ok()
}

/// Ends the program as `ctrl+c` does, which a raw terminal sends as a key.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_console_interrupt() -> bool {
    give_back();
    // SAFETY: `raise` only sends this process the signal.
    unsafe { libc::raise(libc::SIGINT) };
    take_back();

    true
}

#[cfg(test)]
mod tests {
    use super::key_length;
    use super::name;

    #[test]
    fn names_each_key() {
        let named = |bytes: &[u8]| name(bytes).map(|name| name.into_owned());

        assert_eq!(Some("a".into()), named(b"a"));
        assert_eq!(Some("é".into()), named("é".as_bytes()));
        assert_eq!(Some("ctrl+c".into()), named(b"\x03"));
        assert_eq!(Some("up".into()), named(b"\x1b[A"));
        assert_eq!(Some("up".into()), named(b"\x1bOA"));
        assert_eq!(Some("ctrl+right".into()), named(b"\x1b[1;5C"));
        assert_eq!(Some("delete".into()), named(b"\x1b[3~"));
        assert_eq!(Some("alt+x".into()), named(b"\x1bx"));
        assert_eq!(Some("shift+enter".into()), named(b"\x1b[13;2u"));
        assert_eq!(None, named(b"\x1b]11;rgb:0/0/0\x07"));
    }

    #[test]
    fn takes_one_whole_key_at_a_time() {
        assert_eq!(Some(1), key_length(b"ab"));
        assert_eq!(Some(2), key_length("é!".as_bytes()));
        assert_eq!(Some(3), key_length(b"\x1b[Ax"));
        assert_eq!(None, key_length(b"\x1b[1;"));
        assert_eq!(Some(1), key_length(b"\x1b"));
        assert_eq!(Some(15), key_length(b"\x1b]11;rgb:0/0/0\x07z"));
        assert_eq!(None, key_length(&"é".as_bytes()[..1]));
    }
}
