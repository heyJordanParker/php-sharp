//! Hands a visitor's line from the process that listens to the one that serves it.

use std::io;
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::net::UnixStream;

/// Room for one file in a message, in whole words as the system wants it.
type Room = [u64; 4];

fn message(byte: &mut libc::iovec, room: &mut Room) -> libc::msghdr {
    // SAFETY: a header of zeros names nothing.
    let mut message: libc::msghdr = unsafe { std::mem::zeroed() };
    message.msg_iov = byte;
    message.msg_iovlen = 1;
    message.msg_control = room.as_mut_ptr().cast();
    message.msg_controllen = size_of::<Room>() as _;
    message
}

pub fn give(line: &UnixStream, visitor: &UnixStream) -> io::Result<()> {
    let mut byte = 1_u8;
    let mut data = libc::iovec { iov_base: (&raw mut byte).cast(), iov_len: 1 };
    let mut room: Room = [0; 4];
    let mut message = message(&mut data, &mut room);
    let size = size_of::<libc::c_int>() as libc::c_uint;
    // SAFETY: the header points at the byte and the room above, which outlive the call, and the room holds one file.
    let sent = unsafe {
        message.msg_controllen = libc::CMSG_SPACE(size) as _;
        let header = libc::CMSG_FIRSTHDR(&raw const message);
        (*header).cmsg_level = libc::SOL_SOCKET;
        (*header).cmsg_type = libc::SCM_RIGHTS;
        (*header).cmsg_len = libc::CMSG_LEN(size) as _;
        libc::CMSG_DATA(header).cast::<libc::c_int>().write_unaligned(visitor.as_raw_fd());
        libc::sendmsg(line.as_raw_fd(), &raw const message, 0)
    };
    if sent < 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
}

/// Waits for the next visitor, and gives `None` once the process that listens is gone.
pub fn take(line: &UnixStream) -> io::Result<Option<UnixStream>> {
    let mut byte = 0_u8;
    let mut data = libc::iovec { iov_base: (&raw mut byte).cast(), iov_len: 1 };
    let mut room: Room = [0; 4];
    let mut message = message(&mut data, &mut room);
    // SAFETY: as in `give`. The file in the message belongs to this process alone.
    unsafe {
        let read = libc::recvmsg(line.as_raw_fd(), &raw mut message, 0);
        if read < 0 {
            return Err(io::Error::last_os_error());
        }
        let header = libc::CMSG_FIRSTHDR(&raw const message);
        if read == 0 || header.is_null() {
            return Ok(None);
        }
        Ok(Some(UnixStream::from_raw_fd(libc::CMSG_DATA(header).cast::<libc::c_int>().read_unaligned())))
    }
}
