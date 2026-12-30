//! The natives that `Files.copy` copies the bytes of a file with. They do what
//! `UnixFileSystem.c`, `BsdFileSystem.c` and `LinuxNativeDispatcher.c` of the JDK do.
//!
//! The JDK gives the address of a number that another thread sets when the copy is to end early,
//! or 0 for a copy that nobody can end.

use super::unix::{restarted, throw_if_failed};
#[cfg(any(target_os = "linux", target_os = "macos"))]
use crate::vm::exception::pending_helpers_unix::set_pending_unix_exception_with_errno;
#[cfg(any(target_os = "linux", target_os = "macos"))]
use crate::vm::system_native::net::ios;
use crate::vm::{error::Result, safepoint};
use nix::errno::Errno;
use nix::libc::{self, c_int, c_void};

/// Whether another thread wants the copy to end.
fn is_cancelled(cancel: i64) -> bool {
    let cancel = cancel as usize as *const c_int;
    // SAFETY: the JDK gives the address of a number that is there until the copy ends.
    !cancel.is_null() && unsafe { cancel.read_volatile() } != 0
}

/// `sun.nio.fs.UnixFileSystem.bufferedCopy0(IIJIJ)V`
///
/// Copies the bytes from the open file `src` to `dst`, by the `size` bytes at `address`.
pub(crate) fn buffered_copy0(
    dst: i32,
    src: i32,
    address: i64,
    size: i32,
    cancel: i64,
) -> Result<()> {
    throw_if_failed(safepoint::blocking(|| {
        buffered_copy(dst, src, address, size as usize, cancel)
    }))
}

fn buffered_copy(
    dst: c_int,
    src: c_int,
    address: i64,
    size: usize,
    cancel: i64,
) -> nix::Result<()> {
    let buffer = address as usize as *mut u8;
    loop {
        // SAFETY: the JDK gives a buffer of this size.
        let read = restarted(|| unsafe { libc::read(src, buffer as *mut c_void, size) })? as usize;
        if read == 0 {
            return Ok(());
        }
        if is_cancelled(cancel) {
            return Err(Errno::ECANCELED);
        }
        let mut written = 0;
        while written < read {
            // SAFETY: the bytes from `written` to `read` are in the buffer.
            written += restarted(|| unsafe {
                libc::write(dst, buffer.add(written) as *const c_void, read - written)
            })? as usize;
        }
    }
}

/// `sun.nio.fs.BsdFileSystem.directCopy0(IIJ)I`
///
/// Has the system copy the bytes from the open file `src` to `dst`.
#[cfg(target_os = "macos")]
pub(crate) fn direct_copy0(dst: i32, src: i32, cancel: i64) -> Result<i32> {
    match safepoint::blocking(|| direct_copy(dst, src, cancel)) {
        Ok(()) => Ok(0),
        Err(errno) => {
            set_pending_unix_exception_with_errno(errno as i32)?;
            Ok(ios::THROWN)
        }
    }
}

#[cfg(target_os = "macos")]
fn direct_copy(dst: c_int, src: c_int, cancel: i64) -> nix::Result<()> {
    use nix::libc::{copyfile_callback_t, copyfile_state_t};

    if cancel == 0 {
        // SAFETY: the call takes a null pointer for a copy that nobody watches.
        let done = unsafe { libc::fcopyfile(src, dst, std::ptr::null_mut(), libc::COPYFILE_DATA) };
        return Errno::result(done).map(drop);
    }
    // SAFETY: the callback is a function of the type that the state takes, and the state is there
    // until the copy has ended.
    unsafe {
        let state: copyfile_state_t = libc::copyfile_state_alloc();
        if state.is_null() {
            return Err(Errno::last());
        }
        let callback: copyfile_callback_t = Some(continue_unless_cancelled);
        let callback = callback.map_or(std::ptr::null(), |callback| callback as *const c_void);
        libc::copyfile_state_set(state, libc::COPYFILE_STATE_STATUS_CB as u32, callback);
        let cancel = cancel as usize as *const c_void;
        libc::copyfile_state_set(state, libc::COPYFILE_STATE_STATUS_CTX as u32, cancel);
        let done = Errno::result(libc::fcopyfile(src, dst, state, libc::COPYFILE_DATA));
        libc::copyfile_state_free(state);
        done.map(drop)
    }
}

/// The system calls it while it copies, with the address of the number that ends the copy.
#[cfg(target_os = "macos")]
extern "C" fn continue_unless_cancelled(
    what: c_int,
    stage: c_int,
    _state: libc::copyfile_state_t,
    _src: *const libc::c_char,
    _dst: *const libc::c_char,
    cancel: *mut c_void,
) -> c_int {
    let ends = what == libc::COPYFILE_COPY_DATA
        && (stage == libc::COPYFILE_ERR
            || stage == libc::COPYFILE_PROGRESS && is_cancelled(cancel as usize as i64));
    if ends {
        libc::COPYFILE_QUIT
    } else {
        libc::COPYFILE_CONTINUE
    }
}

/// How a copy by the system ended.
#[cfg(target_os = "linux")]
#[derive(Debug, PartialEq)]
enum DirectCopy {
    Done,
    /// The system would have to wait.
    Unavailable,
    /// The system does not copy between these two files.
    Unsupported,
    /// `copy_file_range` failed, for which the JDK throws an `IOException`.
    RangeFailed(Errno),
    /// The copy was cancelled, or `sendfile` failed.
    Failed(Errno),
}

/// `sun.nio.fs.LinuxNativeDispatcher.directCopy0(IIJ)I`
///
/// Has the system copy the bytes from the open file `src` to `dst`.
#[cfg(target_os = "linux")]
pub(crate) fn direct_copy0(dst: i32, src: i32, cancel: i64) -> Result<i32> {
    match safepoint::blocking(|| direct_copy(dst, src, cancel)) {
        DirectCopy::Done => return Ok(0),
        DirectCopy::Unavailable => return Ok(ios::UNAVAILABLE),
        DirectCopy::Unsupported => return Ok(ios::UNSUPPORTED_CASE),
        DirectCopy::RangeFailed(errno) => {
            crate::vm::system_native::net::unix::throw_io_exception(errno as i32, "Copy failed")?
        }
        DirectCopy::Failed(errno) => set_pending_unix_exception_with_errno(errno as i32)?,
    }
    Ok(ios::THROWN)
}

#[cfg(target_os = "linux")]
fn direct_copy(dst: c_int, src: c_int, cancel: i64) -> DirectCopy {
    use std::ptr::null_mut;

    // small parts let the copy end soon
    let count = if cancel != 0 { 1 << 20 } else { 0x7fff_f000 };
    loop {
        // SAFETY: with null pointers the call uses the positions of the two files.
        match restarted(|| unsafe {
            libc::copy_file_range(src, null_mut(), dst, null_mut(), count, 0)
        }) {
            Ok(0) => return DirectCopy::Done,
            Ok(_) if is_cancelled(cancel) => return DirectCopy::Failed(Errno::ECANCELED),
            Ok(_) => {}
            Err(Errno::EINVAL | Errno::ENOSYS | Errno::EXDEV) => break,
            Err(errno) => return DirectCopy::RangeFailed(errno),
        }
    }
    loop {
        // SAFETY: with a null pointer the call uses the position of the file.
        match restarted(|| unsafe { libc::sendfile(dst, src, null_mut(), count) }) {
            Ok(0) => return DirectCopy::Done,
            Ok(_) if is_cancelled(cancel) => return DirectCopy::Failed(Errno::ECANCELED),
            Ok(_) => {}
            Err(Errno::EAGAIN) => return DirectCopy::Unavailable,
            Err(Errno::EINVAL | Errno::ENOSYS) => return DirectCopy::Unsupported,
            Err(errno) => return DirectCopy::Failed(errno),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::File;
    use std::os::fd::AsRawFd;

    /// A file with bytes, its copy that has none yet, and the path of the copy.
    fn files(directory: &tempfile::TempDir, content: &[u8]) -> (File, File, std::path::PathBuf) {
        let (from, to) = (directory.path().join("from"), directory.path().join("to"));
        std::fs::write(&from, content).unwrap();
        (File::open(from).unwrap(), File::create(&to).unwrap(), to)
    }

    fn content() -> Vec<u8> {
        (0..100_000).map(|i| (i % 251) as u8).collect()
    }

    #[test]
    fn should_copy_the_bytes_of_a_file_by_a_buffer() {
        let directory = tempfile::tempdir().unwrap();
        let (from, to, path) = files(&directory, &content());
        let mut buffer = vec![0u8; 4096];
        let address = buffer.as_mut_ptr() as usize as i64;
        let (dst, src) = (to.as_raw_fd(), from.as_raw_fd());
        assert_eq!(buffered_copy(dst, src, address, 4096, 0), Ok(()));
        assert_eq!(std::fs::read(path).unwrap(), content());

        // the file that is copied to is not open to read
        let failed = buffered_copy(src, dst, address, 4096, 0);
        assert_eq!(failed, Err(Errno::EBADF));
    }

    #[test]
    fn should_end_a_copy_that_was_cancelled() {
        let directory = tempfile::tempdir().unwrap();
        let (from, to, _) = files(&directory, &content());
        let mut buffer = vec![0u8; 4096];
        let address = buffer.as_mut_ptr() as usize as i64;
        let cancel: c_int = 1;
        let cancel = &raw const cancel as usize as i64;
        let ended = buffered_copy(to.as_raw_fd(), from.as_raw_fd(), address, 4096, cancel);
        assert_eq!(ended, Err(Errno::ECANCELED));
    }

    #[test]
    fn should_have_the_system_copy_the_bytes_of_a_file() {
        let directory = tempfile::tempdir().unwrap();
        let go_on: c_int = 0;
        for cancel in [0, &raw const go_on as usize as i64] {
            let (from, to, path) = files(&directory, &content());
            let copied = direct_copy(to.as_raw_fd(), from.as_raw_fd(), cancel);
            #[cfg(target_os = "macos")]
            assert_eq!(copied, Ok(()));
            #[cfg(target_os = "linux")]
            assert_eq!(copied, DirectCopy::Done);
            assert_eq!(std::fs::read(path).unwrap(), content());
        }
    }
}
