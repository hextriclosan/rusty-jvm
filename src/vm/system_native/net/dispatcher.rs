//! The natives of `sun.nio.ch.SocketDispatcher` and of `sun.nio.ch.UnixDispatcher`: what
//! reads, writes and closes a socket on a Unix.

use super::ios;
use super::unix::{counted, message_of};
use crate::vm::error::Result;
use crate::vm::exception::pending_helpers::{
    set_pending_exception_with_message, set_pending_io_exception,
};
use crate::vm::helper::get_handle;
use crate::vm::safepoint;
use nix::errno::Errno;
use nix::libc;
use std::sync::atomic::{AtomicI32, Ordering};

/// The file descriptor that a socket is made a copy of before it is closed (`preClose0`):
/// one end of a pair of sockets whose other end is closed, so a read of it gives the end of
/// the stream and a write fails. -1 until [`init`] made it.
static PRE_CLOSE_FD: AtomicI32 = AtomicI32::new(-1);

/// `sun.nio.ch.SocketDispatcher.read0(Ljava/io/FileDescriptor;JI)I`
///
/// Reads up to `len` bytes of the socket into the memory at `address`. A connection that its
/// peer reset is a `ConnectionResetException`, which the JDK tells from any other error.
pub(crate) fn read0(fd_ref: i32, address: i64, len: i32) -> Result<i32> {
    let fd = get_handle(fd_ref)?;
    // What went wrong is asked for right after the call, before anything else the thread
    // does changes it.
    let (count, errno) = safepoint::blocking(|| {
        // SAFETY: the JDK gives memory of its own of that length.
        let count = unsafe { libc::read(fd, address as usize as *mut libc::c_void, len as usize) };
        (count, Errno::last_raw())
    });
    Ok(read_or_reset(count, errno)? as i32)
}

/// `sun.nio.ch.SocketDispatcher.readv0(Ljava/io/FileDescriptor;JI)J`
///
/// [`read0`] into the `len` pieces of memory that the `iovec`s at `address` name.
pub(crate) fn readv0(fd_ref: i32, address: i64, len: i32) -> Result<i64> {
    let fd = get_handle(fd_ref)?;
    let (count, errno) = safepoint::blocking(|| {
        // SAFETY: the JDK gives `len` `iovec`s of its own, each with memory of its own.
        let count = unsafe { libc::readv(fd, address as usize as *const libc::iovec, len) };
        (count, Errno::last_raw())
    });
    read_or_reset(count, errno)
}

/// `sun.nio.ch.SocketDispatcher.write0(Ljava/io/FileDescriptor;JI)I`
pub(crate) fn write0(fd_ref: i32, address: i64, len: i32) -> Result<i32> {
    let fd = get_handle(fd_ref)?;
    let (count, errno) = safepoint::blocking(|| {
        // SAFETY: the JDK gives memory of its own of that length.
        let count =
            unsafe { libc::write(fd, address as usize as *const libc::c_void, len as usize) };
        (count, Errno::last_raw())
    });
    Ok(counted(count, errno, false)? as i32)
}

/// `sun.nio.ch.SocketDispatcher.writev0(Ljava/io/FileDescriptor;JI)J`
pub(crate) fn writev0(fd_ref: i32, address: i64, len: i32) -> Result<i64> {
    let fd = get_handle(fd_ref)?;
    let (count, errno) = safepoint::blocking(|| {
        // SAFETY: the JDK gives `len` `iovec`s of its own, each with memory of its own.
        let count = unsafe { libc::writev(fd, address as usize as *const libc::iovec, len) };
        (count, Errno::last_raw())
    });
    counted(count, errno, false)
}

/// What a read of a socket gives the JDK: [`counted`], but for a connection that was reset.
fn read_or_reset(count: isize, errno: i32) -> Result<i64> {
    if count == -1 && (errno == libc::ECONNRESET || errno == libc::EPIPE) {
        set_pending_exception_with_message(
            "sun/net/ConnectionResetException",
            "Connection reset",
        )?;
        return Ok(i64::from(ios::THROWN));
    }
    counted(count, errno, true)
}

/// `sun.nio.ch.UnixDispatcher.init()V`
///
/// Makes the file descriptor of [`PRE_CLOSE_FD`].
pub(crate) fn init() -> Result<()> {
    let mut pair = [0; 2];
    // SAFETY: the system writes two file descriptors.
    if unsafe { libc::socketpair(libc::PF_UNIX, libc::SOCK_STREAM, 0, pair.as_mut_ptr()) } < 0 {
        return throw_io_exception("socketpair failed");
    }
    // SAFETY: the end that nothing else has.
    unsafe { libc::close(pair[1]) };
    PRE_CLOSE_FD.store(pair[0], Ordering::Relaxed);
    Ok(())
}

/// `sun.nio.ch.UnixDispatcher.close0(Ljava/io/FileDescriptor;)V`
pub(crate) fn close0(fd_ref: i32) -> Result<()> {
    let fd = get_handle(fd_ref)?;
    // SAFETY: the call takes a number. The JDK closes a file descriptor once.
    if fd != -1 && unsafe { libc::close(fd) } < 0 {
        return throw_io_exception("Close failed");
    }
    Ok(())
}

/// `sun.nio.ch.UnixDispatcher.preClose0(Ljava/io/FileDescriptor;)V`
///
/// Makes the file descriptor one of [`PRE_CLOSE_FD`], which ends its connection, and keeps
/// its number taken: a thread that still reads or writes it gets the end of the stream or an
/// error, and no file that is opened meanwhile. The JDK closes it after that thread is out.
pub(crate) fn pre_close0(fd_ref: i32) -> Result<()> {
    let fd = get_handle(fd_ref)?;
    let pre_close_fd = PRE_CLOSE_FD.load(Ordering::Relaxed);
    // SAFETY: the call takes numbers.
    if pre_close_fd >= 0 && unsafe { libc::dup2(pre_close_fd, fd) } < 0 {
        return throw_io_exception("dup2 failed");
    }
    Ok(())
}

/// Throws an `IOException` with the message of the last error of the system, or with `what`
/// where the system has none.
fn throw_io_exception(what: &str) -> Result<()> {
    let message = message_of(Errno::last_raw()).unwrap_or_else(|| what.to_string());
    set_pending_io_exception(&message)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_give_the_end_of_the_stream_after_a_socket_was_made_ready_to_close() {
        // what `init` makes, and what `preClose0` does with it, by the calls of the system
        let (mut pair, mut ends) = ([0; 2], [0; 2]);
        // SAFETY: sockets that this test makes and closes, and a byte of its own.
        unsafe {
            assert_eq!(
                libc::socketpair(libc::PF_UNIX, libc::SOCK_STREAM, 0, pair.as_mut_ptr()),
                0
            );
            libc::close(pair[1]);
            assert_eq!(
                libc::socketpair(libc::PF_UNIX, libc::SOCK_STREAM, 0, ends.as_mut_ptr()),
                0
            );
            assert_eq!(libc::write(ends[1], c"x".as_ptr().cast(), 1), 1);
            // the socket has a byte to read: after the copy it has the end of the stream
            assert!(libc::dup2(pair[0], ends[0]) >= 0);
            let mut byte = 0u8;
            let count = libc::read(ends[0], (&raw mut byte).cast(), 1);
            assert_eq!(
                read_or_reset(count, Errno::last_raw()).unwrap(),
                i64::from(ios::EOF)
            );
            for fd in [pair[0], ends[0], ends[1]] {
                libc::close(fd);
            }
        }
    }

    #[test]
    fn should_tell_the_jdk_what_a_read_or_a_write_did() {
        assert_eq!(counted(12, 0, true).unwrap(), 12);
        assert_eq!(counted(0, 0, true).unwrap(), i64::from(ios::EOF));
        // a write of nothing is no end of anything
        assert_eq!(counted(0, 0, false).unwrap(), 0);
        assert_eq!(
            counted(-1, libc::EAGAIN, true).unwrap(),
            i64::from(ios::UNAVAILABLE)
        );
        assert_eq!(
            counted(-1, libc::EINTR, false).unwrap(),
            i64::from(ios::INTERRUPTED)
        );
    }
}
