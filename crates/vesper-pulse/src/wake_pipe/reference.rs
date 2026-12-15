//! The wake pipe over `std::io::pipe`.
use std::{
    fs::File,
    io::{self, Write},
    os::fd::OwnedFd,
};

/// The one byte a wake-up writes.
const WAKE_BYTE: u8 = 1;

/// A pipe as its (read end, write end) files.
pub(crate) fn open() -> io::Result<(File, File)> {
    let (r, w) = io::pipe()?;
    Ok((File::from(OwnedFd::from(r)), File::from(OwnedFd::from(w))))
}

/// Write the wake-up byte to the write end.
pub(crate) fn signal(writer: &mut File) -> io::Result<()> {
    writer.write(&[WAKE_BYTE]).map(|_| ())
}
