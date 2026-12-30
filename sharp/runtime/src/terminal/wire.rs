//! What an app and its keeper say to each other on a local socket: frames of a kind, a length and the bytes, with an
//! open file beside one where it goes along.

use std::io;
use std::io::Error;
use std::os::fd::AsRawFd;
use std::os::fd::FromRawFd;
use std::os::fd::OwnedFd;
use std::os::fd::RawFd;

use super::keeper::CHUNK;
use super::pty::close_on_exec;

/// An app's first frame to a keeper it spawned: where to listen, and the program to start.
pub(crate) const START: u8 = 1;
/// An app's first frame to a keeper it spawned for a program that lost its keeper.
pub(crate) const ADOPT: u8 = 2;
/// An app's first frame to a keeper that listens: the path of the app's executable.
pub(crate) const HELLO: u8 = 3;
pub(crate) const INPUT: u8 = 4;
pub(crate) const RESIZE: u8 = 5;
pub(crate) const SIGNAL: u8 = 6;
pub(crate) const KILL: u8 = 7;
/// The offset the app has read the output to, or [`u64::MAX`] once it has the exit status.
pub(crate) const READ: u8 = 8;
/// The keeper's first frame: the program's id, with the terminal beside it.
pub(crate) const READY: u8 = 9;
/// The offset behind the bytes, and the bytes.
pub(crate) const OUTPUT: u8 = 10;
/// The wait status the program ended with, or nothing where the system told it to a keeper that is gone.
pub(crate) const EXIT: u8 = 11;
/// A newer attach took the program over.
pub(crate) const REPLACED: u8 = 12;
pub(crate) const FAILED: u8 = 13;

/// The length of a frame's kind and its payload's length.
const HEAD: usize = 5;

/// Adds the frame to the bytes that wait to be sent.
pub(crate) fn frame(waiting: &mut Vec<u8>, kind: u8, parts: &[&[u8]]) {
    let length: usize = parts.iter().map(|part| part.len()).sum();
    waiting.push(kind);
    waiting.extend_from_slice(&(length as u32).to_le_bytes());
    for part in parts {
        waiting.extend_from_slice(part);
    }
}

/// The bytes a socket gave that no frame was taken from yet, and the files that came with them.
#[derive(Debug, Default)]
pub(crate) struct Inbox {
    pub(crate) bytes: Vec<u8>,
    pub(crate) files: Vec<OwnedFd>,
}

impl Inbox {
    /// The next whole frame, or none until more bytes arrive.
    pub(crate) fn next(&mut self) -> Option<(u8, Vec<u8>)> {
        let kind = *self.bytes.first()?;
        let length = u32::from_le_bytes(self.bytes.get(1..HEAD)?.try_into().ok()?) as usize;
        let payload = self.bytes.get(HEAD..HEAD + length)?.to_vec();
        self.bytes.drain(..HEAD + length);

        Some((kind, payload))
    }

    /// Reads what the socket has, waiting where it blocks, and answers how many bytes came: 0 once the other end is
    /// closed.
    pub(crate) fn fill(&mut self, socket: RawFd) -> io::Result<usize> {
        let mut bytes = [0u8; CHUNK];
        let mut part = libc::iovec { iov_base: bytes.as_mut_ptr().cast(), iov_len: bytes.len() };
        // `u64`s, so the room is aligned as a `cmsghdr` is.
        let mut control = [0u64; 8];
        // SAFETY: a zeroed `msghdr` is valid.
        let mut message: libc::msghdr = unsafe { std::mem::zeroed() };
        message.msg_iov = &raw mut part;
        message.msg_iovlen = 1;
        message.msg_control = control.as_mut_ptr().cast();
        message.msg_controllen = control_length(std::mem::size_of_val(&control));
        // SAFETY: the message names room that lives through the call.
        let read = unsafe { libc::recvmsg(socket, &raw mut message, RECEIVE) };
        let read = usize::try_from(read).map_err(|_| Error::last_os_error())?;
        // SAFETY: the system wrote the control messages this walks.
        let mut header = unsafe { libc::CMSG_FIRSTHDR(&raw const message) };
        while !header.is_null() {
            // SAFETY: the pointer is to a control message the system wrote.
            let held = unsafe { &*header };
            if held.cmsg_level == libc::SOL_SOCKET && held.cmsg_type == libc::SCM_RIGHTS {
                // SAFETY: a message of this type holds descriptors, of which one is sent.
                let data = unsafe { libc::CMSG_DATA(header) };
                // SAFETY: as above, at whatever alignment it has.
                let descriptor = unsafe { data.cast::<RawFd>().read_unaligned() };
                close_on_exec(descriptor, true)?;
                // SAFETY: the system gave this process a new descriptor, which nothing else holds.
                self.files.push(unsafe { OwnedFd::from_raw_fd(descriptor) });
            }
            // SAFETY: the header came from the walk of this message.
            header = unsafe { libc::CMSG_NXTHDR(&raw const message, header) };
        }
        self.bytes.extend_from_slice(bytes.get(..read).unwrap_or_default());

        Ok(read)
    }
}

/// A file that arrives is closed in every program started from here on, from the moment it is here.
#[cfg(not(target_vendor = "apple"))]
const RECEIVE: libc::c_int = libc::MSG_CMSG_CLOEXEC;
// macOS has no such flag, and each program it starts is given only what is named.
#[cfg(target_vendor = "apple")]
const RECEIVE: libc::c_int = 0;

/// A length of control messages, whose type differs between the systems' libraries.
fn control_length<L>(length: usize) -> L
where
    L: TryFrom<usize> + Default,
{
    L::try_from(length).unwrap_or_default()
}

/// Writes what the socket takes of the bytes, with the file beside the first of them, and answers how many it took.
pub(crate) fn send(socket: RawFd, bytes: &[u8], file: Option<&OwnedFd>) -> io::Result<usize> {
    let mut part = libc::iovec { iov_base: bytes.as_ptr().cast_mut().cast(), iov_len: bytes.len() };
    let mut control = [0u64; 8];
    // SAFETY: a zeroed `msghdr` is valid.
    let mut message: libc::msghdr = unsafe { std::mem::zeroed() };
    message.msg_iov = &raw mut part;
    message.msg_iovlen = 1;
    if let Some(file) = file {
        let size = std::mem::size_of::<RawFd>() as libc::c_uint;
        message.msg_control = control.as_mut_ptr().cast();
        // SAFETY: the call computes a length from a length.
        message.msg_controllen = control_length(unsafe { libc::CMSG_SPACE(size) } as usize);
        // SAFETY: the control room holds one header with one descriptor.
        let header = unsafe { libc::CMSG_FIRSTHDR(&raw const message) };
        // SAFETY: as above, so the header is not null and is ours to write.
        let held = unsafe { &mut *header };
        held.cmsg_level = libc::SOL_SOCKET;
        held.cmsg_type = libc::SCM_RIGHTS;
        // SAFETY: the call computes a length from a length.
        held.cmsg_len = control_length(unsafe { libc::CMSG_LEN(size) } as usize);
        // SAFETY: the header's data has room for one descriptor.
        let data = unsafe { libc::CMSG_DATA(header) };
        // SAFETY: as above, at whatever alignment it has.
        unsafe { data.cast::<RawFd>().write_unaligned(file.as_raw_fd()) };
    }
    // SAFETY: the message names bytes that live through the call. A closed socket answers an error: `SIGPIPE` is
    // ignored wherever this runs.
    let sent = unsafe { libc::sendmsg(socket, &raw const message, 0) };

    usize::try_from(sent).map_err(|_| Error::last_os_error())
}

/// Sends the whole of a frame on a socket that blocks, with the file beside it.
pub(crate) fn send_frame(socket: RawFd, kind: u8, parts: &[&[u8]], file: Option<&OwnedFd>) -> io::Result<()> {
    let mut waiting = Vec::new();
    frame(&mut waiting, kind, parts);
    let mut sent = 0;
    while let Some(rest) = waiting.get(sent..).filter(|rest| !rest.is_empty()) {
        match send(socket, rest, file.filter(|_| sent == 0)) {
            Ok(count) => sent += count,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }

    Ok(())
}

/// Adds a list of texts to a payload.
pub(crate) fn list(payload: &mut Vec<u8>, texts: &[Vec<u8>]) {
    payload.extend_from_slice(&(texts.len() as u32).to_le_bytes());
    for text in texts {
        text_of(payload, text);
    }
}

/// Adds a text to a payload, behind its length.
pub(crate) fn text_of(payload: &mut Vec<u8>, text: &[u8]) {
    payload.extend_from_slice(&(text.len() as u32).to_le_bytes());
    payload.extend_from_slice(text);
}

/// What a payload holds, read in the order it was written.
pub(crate) struct Reader<'payload>(pub(crate) &'payload [u8]);

impl<'payload> Reader<'payload> {
    fn take(&mut self, length: usize) -> io::Result<&'payload [u8]> {
        let (taken, rest) = self.0.split_at_checked(length).ok_or_else(|| Error::from(io::ErrorKind::UnexpectedEof))?;
        self.0 = rest;

        Ok(taken)
    }

    pub(crate) fn number(&mut self) -> io::Result<u64> {
        let mut bytes = [0; 8];
        bytes.copy_from_slice(self.take(8)?);

        Ok(u64::from_le_bytes(bytes))
    }

    fn length(&mut self) -> io::Result<usize> {
        let mut bytes = [0; 4];
        bytes.copy_from_slice(self.take(4)?);

        Ok(u32::from_le_bytes(bytes) as usize)
    }

    pub(crate) fn text(&mut self) -> io::Result<Vec<u8>> {
        let length = self.length()?;

        Ok(self.take(length)?.to_vec())
    }

    pub(crate) fn list(&mut self) -> io::Result<Vec<Vec<u8>>> {
        let count = self.length()?;
        let mut texts = Vec::new();
        for _ in 0..count {
            texts.push(self.text()?);
        }

        Ok(texts)
    }
}
