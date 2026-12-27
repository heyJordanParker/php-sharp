//! ext/zlib's `gzcompress` and `gzuncompress`, on zlib itself, as `php_zlib_encode` and `php_zlib_decode` call it.

use std::ffi::CStr;
use std::mem::MaybeUninit;
use std::mem::size_of;

use libz_sys as z;

/// The `windowBits` of each of PHP's `ZLIB_ENCODING_*`.
pub const ENCODING_RAW: i64 = -0xf;
pub const ENCODING_GZIP: i64 = 0x1f;
pub const ENCODING_DEFLATE: i64 = 0x0f;

/// zlib's `MAX_MEM_LEVEL`.
const MEM_LEVEL: i32 = 9;

fn stream_size() -> i32 {
    i32::try_from(size_of::<z::z_stream>()).unwrap_or_default()
}

/// zlib's text of a status, `zError`, which PHP warns with.
fn said(status: i32) -> String {
    // SAFETY: `zError` gives a static text for each status zlib returns.
    unsafe { CStr::from_ptr(z::zError(status)) }.to_string_lossy().into_owned()
}

/// `data` compressed at `level` in the form of `encoding`.
///
/// # Errors
///
/// zlib's text of why it did not.
pub fn encode(data: &[u8], level: i32, encoding: i32) -> Result<Vec<u8>, String> {
    let available = u32::try_from(data.len()).map_err(|_| said(z::Z_MEM_ERROR))?;
    let mut stream = MaybeUninit::<z::z_stream>::zeroed();
    let held = stream.as_mut_ptr();
    // SAFETY: a zeroed stream asks zlib for its own allocator, and the version and size are of the zlib linked.
    let status = unsafe {
        z::deflateInit2_(
            held,
            level,
            z::Z_DEFLATED,
            encoding,
            MEM_LEVEL,
            z::Z_DEFAULT_STRATEGY,
            z::zlibVersion(),
            stream_size(),
        )
    };
    if status != z::Z_OK {
        return Err(said(status));
    }
    // PHP_ZLIB_BUFFER_SIZE_GUESS.
    let mut out = vec![0; (data.len() as f64 * 1.015) as usize + 10 + 8 + 4 + 1];
    // SAFETY: the stream is initialized, and reads `data` and writes `out` within the lengths it is given.
    let (status, written) = unsafe {
        (*held).next_in = data.as_ptr().cast_mut();
        (*held).avail_in = available;
        (*held).next_out = out.as_mut_ptr();
        (*held).avail_out = u32::try_from(out.len()).unwrap_or(u32::MAX);
        let status = z::deflate(held, z::Z_FINISH);
        let written = (*held).total_out;
        z::deflateEnd(held);
        (status, written)
    };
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
    let mut stream = MaybeUninit::<z::z_stream>::zeroed();
    let held = stream.as_mut_ptr();
    // SAFETY: a zeroed stream asks zlib for its own allocator, and the version and size are of the zlib linked.
    let status = unsafe { z::inflateInit2_(held, encoding, z::zlibVersion(), stream_size()) };
    if status != z::Z_OK {
        return Err(said(status));
    }
    // SAFETY: the stream is initialized, and reads `read` within its length.
    unsafe {
        (*held).next_in = read.as_mut_ptr();
        (*held).avail_in = available;
    }
    // SAFETY: the stream is initialized with its input.
    let answer = unsafe { inflated(held, most) };
    // SAFETY: the stream is initialized.
    unsafe { z::inflateEnd(held) };

    answer.map_err(said)
}

/// `php_zlib_inflate_rounds`: the output grows by an eighth each round, for at most 100 rounds.
///
/// # Safety
///
/// `held` is an initialized inflate stream with its input set.
unsafe fn inflated(held: *mut z::z_stream, most: usize) -> Result<Vec<u8>, i32> {
    // SAFETY: the caller's contract.
    let available = unsafe { (*held).avail_in } as usize;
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
        // SAFETY: the stream writes at most `free` bytes past the `used` ones `out` holds.
        let left = unsafe {
            (*held).avail_out = free;
            (*held).next_out = out.as_mut_ptr().add(used);
            status = z::inflate(held, z::Z_NO_FLUSH);
            (*held).avail_out
        };
        used += (free - left) as usize;
        size += (size >> 3) + 1;
        // SAFETY: the caller's contract.
        let more = status == z::Z_BUF_ERROR || (status == z::Z_OK && unsafe { (*held).avail_in } > 0);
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
