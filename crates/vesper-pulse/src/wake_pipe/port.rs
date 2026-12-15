//! The wake pipe with its system calls made from Vesper
//! (`vesper/src-linux/lib.ves`): Vesper opens the pipe and writes the byte,
//! and Rust owns the descriptors as `File`s.
#![allow(unsafe_code)]
use crate::port::epoll as port;
use std::{
    fs::File,
    io,
    os::fd::{AsRawFd, FromRawFd},
};

/// A pipe as its (read end, write end) files.
pub(crate) fn open() -> io::Result<(File, File)> {
    let packed = port::pool_wake_pipe_open();
    if packed & port::pool_wake_pipe_failed() != 0 {
        let errno = packed & u64::from(u32::MAX);
        return Err(io::Error::from_raw_os_error(errno as i32));
    }
    let read_fd = (packed >> port::pool_wake_pipe_fd_bits()) as i32;
    let write_fd = packed as u32 as i32;
    // SAFETY: Vesper just created both descriptors and nothing else holds
    // them, so each `File` is their only owner.
    Ok(unsafe { (File::from_raw_fd(read_fd), File::from_raw_fd(write_fd)) })
}

/// Write the wake-up byte to the write end.
pub(crate) fn signal(writer: &mut File) -> io::Result<()> {
    match port::pool_wake_pipe_write(writer.as_raw_fd()) {
        0 => Ok(()),
        errno => Err(io::Error::from_raw_os_error(errno as i32)),
    }
}
