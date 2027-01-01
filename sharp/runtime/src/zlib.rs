//! ext/zlib's `gzcompress` and `gzuncompress`, on zlib itself, as `php_zlib_encode` and `php_zlib_decode` call it.

use std::ffi::CStr;
use std::ffi::c_char;
use std::ffi::c_int;
use std::mem::MaybeUninit;
use std::mem::size_of;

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
    let mut held = MaybeUninit::<z::z_stream>::zeroed();
    // SAFETY: zlib's version is a static text.
    let version = unsafe { z::zlibVersion() };
    // SAFETY: a zeroed stream asks zlib for its own allocator, and the version and size are of the zlib linked.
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
        return Err(said(z::Z_DATA_ERROR));
    }
    // PHP's strings end in a NUL, and it hands zlib that too.
    let mut read = data.to_vec();
    read.push(0);
    let available = u32::try_from(read.len()).map_err(|_| said(z::Z_MEM_ERROR))?;
    let mut held = MaybeUninit::<z::z_stream>::zeroed();
    // SAFETY: zlib's version is a static text.
    let version = unsafe { z::zlibVersion() };
    // SAFETY: a zeroed stream asks zlib for its own allocator, and the version and size are of the zlib linked.
    let status = unsafe { z::inflateInit2_(held.as_mut_ptr(), encoding, version, stream_size()) };
    if status != z::Z_OK {
        return Err(said(status));
    }
    // SAFETY: zlib initialized the stream.
    let stream = unsafe { held.assume_init_mut() };
    stream.next_in = read.as_mut_ptr();
    stream.avail_in = available;
    // SAFETY: the stream reads `read`, which stays until it ends, within its length.
    let answer = unsafe { inflated(stream, most) };
    // SAFETY: the stream is initialized.
    unsafe { z::inflateEnd(stream) };

    answer.map_err(said)
}

/// `php_zlib_inflate_rounds`: the output grows by an eighth each round, for at most 100 rounds.
///
/// # Safety
///
/// `stream` is an initialized inflate stream whose input is still there.
unsafe fn inflated(stream: &mut z::z_stream, most: usize) -> Result<Vec<u8>, i32> {
    let available = stream.avail_in as usize;
    let mut size = if most > 0 && most < available { most } else { available };
    let mut out: Vec<u8> = Vec::new();
    let mut used = 0;
    let mut status = z::Z_OK;
    for _ in 0..100 {
        if most > 0 && most <= used {
            return Err(z::Z_MEM_ERROR);
        }
        if out.try_reserve_exact(size.saturating_sub(out.len())).is_err() {
            return Err(z::Z_MEM_ERROR);
        }
        out.resize(size, 0);
        let free = u32::try_from(size - used).map_err(|_| z::Z_MEM_ERROR)?;
        stream.avail_out = free;
        // SAFETY: `out` holds `size` bytes, of which `used` is no more.
        stream.next_out = unsafe { out.as_mut_ptr().add(used) };
        // SAFETY: the stream writes at most `free` bytes past the `used` ones `out` holds, and reads its input.
        status = unsafe { z::inflate(stream, z::Z_NO_FLUSH) };
        used += (free - stream.avail_out) as usize;
        size += (size >> 3) + 1;
        let more = status == z::Z_BUF_ERROR || (status == z::Z_OK && stream.avail_in > 0);
        if !more {
            break;
        }
    }
    match status {
        z::Z_STREAM_END => {
            out.truncate(used);
            Ok(out)
        }
        // Data too short to hold a stream.
        z::Z_OK => Err(z::Z_DATA_ERROR),
        status => Err(status),
    }
}
