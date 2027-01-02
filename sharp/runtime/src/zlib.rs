//! ext/zlib's `gzcompress` and `gzuncompress`, as PHP's ext/zlib calls zlib.
//!
//! `gzcompress` calls zlib itself, whose bytes are PHP's. Every inflate gives the same bytes, so `gzuncompress` calls
//! zlib-ng's, which is faster.

use std::alloc::Layout;
use std::ffi::CStr;
use std::ffi::c_char;
use std::ffi::c_int;
use std::mem::MaybeUninit;
use std::mem::size_of;
use std::ptr;

use libz_ng_sys as ng;
use libz_sys as z;

/// The `windowBits` of each of PHP's `ZLIB_ENCODING_*`.
pub const ENCODING_RAW: i64 = -0xf;
pub const ENCODING_GZIP: i64 = 0x1f;
pub const ENCODING_DEFLATE: i64 = 0x0f;

/// zlib's `MAX_MEM_LEVEL`.
const MEM_LEVEL: i32 = 9;

unsafe extern "C" {
    /// libz-sys declares no `zError`.
    safe fn zError(status: c_int) -> *const c_char;
}

fn stream_size() -> i32 {
    i32::try_from(size_of::<z::z_stream>()).unwrap_or_default()
}

/// The bytes before each piece zlib asks for, which hold its layout's size and keep it aligned as `malloc`'s is.
const HEAD: usize = 16;

/// `php_zlib_alloc`: zlib's memory comes from the program's own heap, which keeps what a call freed for the next one.
unsafe extern "C" fn allocate(_: z::voidpf, items: z::uInt, size: z::uInt) -> z::voidpf {
    let Some(size) = (items as usize).checked_mul(size as usize).and_then(|bytes| bytes.checked_add(HEAD)) else {
        return ptr::null_mut();
    };
    let Ok(layout) = Layout::from_size_align(size, HEAD) else {
        return ptr::null_mut();
    };
    // SAFETY: the layout holds the head, so it is not empty.
    let start = unsafe { std::alloc::alloc(layout) };
    if start.is_null() {
        return ptr::null_mut();
    }
    // SAFETY: the piece starts with `HEAD` bytes.
    unsafe { start.cast::<usize>().write_unaligned(size) };

    // SAFETY: the head is within the piece.
    unsafe { start.add(HEAD).cast() }
}

/// `php_zlib_free`, of a piece `allocate` gave.
unsafe extern "C" fn release(_: z::voidpf, address: z::voidpf) {
    // SAFETY: zlib gives back what `allocate` returned, which is `HEAD` bytes past its piece's start.
    let start = unsafe { address.cast::<u8>().sub(HEAD) };
    // SAFETY: `allocate` wrote the size there.
    let size = unsafe { start.cast::<usize>().read_unaligned() };
    // SAFETY: the size and alignment are the ones `allocate` made the layout of.
    let layout = unsafe { Layout::from_size_align_unchecked(size, HEAD) };
    // SAFETY: the piece is of this layout, and zlib uses it no more.
    unsafe { std::alloc::dealloc(start, layout) };
}

/// A stream of zlib's or of zlib-ng's that is zeroed but for its allocator, as their `init` takes one.
macro_rules! unmade {
    ($stream:ty) => {{
        let mut held = MaybeUninit::<$stream>::zeroed();
        let stream = held.as_mut_ptr();
        // SAFETY: the field is within the stream.
        let zalloc = unsafe { &raw mut (*stream).zalloc };
        // SAFETY: as above.
        let zfree = unsafe { &raw mut (*stream).zfree };
        // SAFETY: the field is the stream's.
        unsafe { zalloc.write(allocate) };
        // SAFETY: as above.
        unsafe { zfree.write(release) };

        held
    }};
}

/// zlib's text of a status, `zError`, which PHP warns with.
fn said(status: i32) -> String {
    // SAFETY: `zError` gives a static text for each status zlib returns.
    unsafe { CStr::from_ptr(zError(status)) }.to_string_lossy().into_owned()
}

/// `data` compressed at `level` in the form of `encoding`.
///
/// # Errors
///
/// zlib's text of why it did not.
pub fn encode(data: &[u8], level: i32, encoding: i32) -> Result<Vec<u8>, String> {
    let available = u32::try_from(data.len()).map_err(|_| said(z::Z_MEM_ERROR))?;
    let mut held = unmade!(z::z_stream);
    // SAFETY: zlib's version is a static text.
    let version = unsafe { z::zlibVersion() };
    // SAFETY: the stream holds its allocator, and the version and size are of the zlib linked.
    let status = unsafe {
        z::deflateInit2_(
            held.as_mut_ptr(),
            level,
            z::Z_DEFLATED,
            encoding,
            MEM_LEVEL,
            z::Z_DEFAULT_STRATEGY,
            version,
            stream_size(),
        )
    };
    if status != z::Z_OK {
        return Err(said(status));
    }
    // SAFETY: zlib initialized the stream.
    let stream = unsafe { held.assume_init_mut() };
    // PHP_ZLIB_BUFFER_SIZE_GUESS.
    let mut out = vec![0; data.len() + data.len() * 15 / 1000 + 10 + 8 + 4 + 1];
    stream.next_in = data.as_ptr().cast_mut();
    stream.avail_in = available;
    stream.next_out = out.as_mut_ptr();
    stream.avail_out = u32::try_from(out.len()).unwrap_or(u32::MAX);
    // SAFETY: the stream reads `data` and writes `out` within the lengths it is given.
    let status = unsafe { z::deflate(stream, z::Z_FINISH) };
    let written = stream.total_out;
    // SAFETY: the stream is initialized.
    unsafe { z::deflateEnd(stream) };
    if status != z::Z_STREAM_END {
        return Err(said(status));
    }
    out.truncate(usize::try_from(written).unwrap_or(usize::MAX));

    Ok(out)
}

/// `data` uncompressed from the form of `encoding`, to at most `most` bytes, where 0 is no limit.
///
/// # Errors
///
/// zlib's text of why it did not.
pub fn decode(data: &[u8], encoding: i32, most: usize) -> Result<Vec<u8>, String> {
    if data.is_empty() {
        return Err(said(ng::Z_DATA_ERROR));
    }
    // PHP's strings end in a NUL, and it hands zlib that too.
    let mut read = data.to_vec();
    read.push(0);
    let available = u32::try_from(read.len()).map_err(|_| said(ng::Z_MEM_ERROR))?;
    let mut held = unmade!(ng::z_stream);
    // SAFETY: the stream holds its allocator.
    let status = unsafe { ng::zng_inflateInit2(held.as_mut_ptr(), encoding) };
    if status != ng::Z_OK {
        return Err(said(status));
    }
    // SAFETY: zlib initialized the stream.
    let stream = unsafe { held.assume_init_mut() };
    stream.next_in = read.as_mut_ptr();
    stream.avail_in = available;
    // SAFETY: the stream reads `read`, which stays until it ends, within its length.
    let answer = unsafe { inflated(stream, most) };
    // SAFETY: the stream is initialized.
    unsafe { ng::inflateEnd(stream) };

    answer.map_err(said)
}

/// `php_zlib_inflate_rounds`: the output grows by an eighth each round, for at most 100 rounds. With no limit, only what
/// the last round holds shows, so the rounds after the first run several at a time, until the output is four times what
/// is written.
///
/// # Safety
///
/// `stream` is an initialized inflate stream whose input is still there.
unsafe fn inflated(stream: &mut ng::z_stream, most: usize) -> Result<Vec<u8>, i32> {
    let available = stream.avail_in as usize;
    let mut size = if most > 0 && most < available { most } else { available };
    let mut out: Vec<u8> = Vec::new();
    let mut used = 0usize;
    let mut status = ng::Z_OK;
    let mut round = 0;
    while round < 100 {
        round += 1;
        while most == 0 && round < 100 && size < used.saturating_mul(4) {
            size += (size >> 3) + 1;
            round += 1;
        }
        if most > 0 && most <= used {
            return Err(ng::Z_MEM_ERROR);
        }
        if out.try_reserve_exact(size.saturating_sub(out.len())).is_err() {
            return Err(ng::Z_MEM_ERROR);
        }
        out.resize(size, 0);
        let free = u32::try_from(size - used).map_err(|_| ng::Z_MEM_ERROR)?;
        stream.avail_out = free;
        // SAFETY: `out` holds `size` bytes, of which `used` is no more.
        stream.next_out = unsafe { out.as_mut_ptr().add(used) };
        // SAFETY: the stream writes at most `free` bytes past the `used` ones `out` holds, and reads its input.
        status = unsafe { ng::inflate(stream, ng::Z_NO_FLUSH) };
        used += (free - stream.avail_out) as usize;
        size += (size >> 3) + 1;
        let more = status == ng::Z_BUF_ERROR || (status == ng::Z_OK && stream.avail_in > 0);
        if !more {
            break;
        }
    }
    match status {
        ng::Z_STREAM_END => {
            out.truncate(used);
            Ok(out)
        }
        // Data too short to hold a stream.
        ng::Z_OK => Err(ng::Z_DATA_ERROR),
        status => Err(status),
    }
}
