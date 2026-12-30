//! The natives of `sun.nio.ch.KQueue`, which a `java.nio.channels.Selector` is made of on
//! macOS.

use super::ios;
use super::unix::throw_io_exception;
use crate::vm::error::Result;
use crate::vm::safepoint;
use nix::errno::Errno;
use nix::libc;
use std::mem::{offset_of, size_of};
use std::ptr::{null, null_mut};

/// `sun.nio.ch.KQueue.keventSize()I`
///
/// The JDK reads the events out of memory of its own, so it asks for the size of a `kevent`
/// and for the places of its fields.
pub(crate) fn kevent_size() -> Result<i32> {
    Ok(size_of::<libc::kevent>() as i32)
}

/// `sun.nio.ch.KQueue.identOffset()I`
pub(crate) fn ident_offset() -> Result<i32> {
    Ok(offset_of!(libc::kevent, ident) as i32)
}

/// `sun.nio.ch.KQueue.filterOffset()I`
pub(crate) fn filter_offset() -> Result<i32> {
    Ok(offset_of!(libc::kevent, filter) as i32)
}

/// `sun.nio.ch.KQueue.flagsOffset()I`
pub(crate) fn flags_offset() -> Result<i32> {
    Ok(offset_of!(libc::kevent, flags) as i32)
}

/// `sun.nio.ch.KQueue.create()I`
pub(crate) fn create() -> Result<i32> {
    // SAFETY: the call takes nothing.
    let queue = unsafe { libc::kqueue() };
    if queue < 0 {
        throw_io_exception(Errno::last_raw(), "kqueue failed")?;
        return Ok(ios::THROWN);
    }
    Ok(queue)
}

/// `sun.nio.ch.KQueue.register(IIII)I`
///
/// Changes what the queue tells of the file descriptor `fd`. Returns the error of the system,
/// or 0.
pub(crate) fn register(queue: i32, fd: i32, filter: i32, flags: i32) -> Result<i32> {
    let change = libc::kevent {
        ident: fd as libc::uintptr_t,
        filter: filter as i16,
        flags: flags as u16,
        fflags: 0,
        data: 0,
        udata: null_mut(),
    };
    loop {
        // SAFETY: the system reads one change, and writes no event.
        if unsafe { libc::kevent(queue, &change, 1, null_mut(), 0, null()) } != -1 {
            return Ok(0);
        }
        match Errno::last_raw() {
            libc::EINTR => {}
            errno => return Ok(errno),
        }
    }
}

/// `sun.nio.ch.KQueue.poll(IJIJ)I`
///
/// Waits for up to `timeout` milliseconds, or with no limit for a negative number, and writes
/// up to `max_events` events to the memory at `address`. Returns how many it wrote.
pub(crate) fn poll(queue: i32, address: i64, max_events: i32, timeout: i64) -> Result<i32> {
    let limit = (timeout >= 0).then(|| libc::timespec {
        tv_sec: timeout / 1000,
        tv_nsec: (timeout % 1000) * 1_000_000,
    });
    let limit = limit.as_ref().map_or(null(), |limit| &raw const *limit);
    let (count, errno) = safepoint::blocking(|| {
        // SAFETY: the JDK gives memory of its own for that many events.
        let count = unsafe {
            libc::kevent(
                queue,
                null(),
                0,
                address as usize as *mut libc::kevent,
                max_events,
                limit,
            )
        };
        (count, Errno::last_raw())
    });
    match count {
        count if count >= 0 => Ok(count),
        _ if errno == libc::EINTR => Ok(ios::INTERRUPTED),
        _ => {
            throw_io_exception(errno, "kqueue failed")?;
            Ok(ios::THROWN)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vm::system_native::io_util::unix::{make_pipe, write1};

    #[test]
    fn should_tell_of_a_pipe_that_has_something_to_read() {
        let queue = create().unwrap();
        let ends = make_pipe(false).unwrap();
        let (to_read, to_write) = ((ends >> 32) as i32, ends as i32);
        let (filter, flags) = (i32::from(libc::EVFILT_READ), i32::from(libc::EV_ADD));
        assert_eq!(register(queue, to_read, filter, flags).unwrap(), 0);

        // the memory of the JDK, read as the JDK reads it: by the places of the fields
        let mut events = vec![0u64; 2 * size_of::<libc::kevent>() / size_of::<u64>()];
        let address = events.as_mut_ptr() as usize as i64;
        assert_eq!(poll(queue, address, 2, 0).unwrap(), 0);
        assert_eq!(poll(queue, address, 2, 5).unwrap(), 0);
        write1(to_write, 1).unwrap();
        assert_eq!(poll(queue, address, 2, -1).unwrap(), 1);
        let at = |offset: i32| address as usize + offset as usize;
        // SAFETY: the event that the system wrote.
        unsafe {
            let ident = *(at(ident_offset().unwrap()) as *const u64);
            let filter_of_event = *(at(filter_offset().unwrap()) as *const i16);
            assert_eq!(ident, to_read as u64);
            assert_eq!(filter_of_event, libc::EVFILT_READ);
        }

        // SAFETY: what this test made.
        unsafe {
            for fd in [to_read, to_write, queue] {
                libc::close(fd);
            }
        }
        // a file descriptor that is closed is no error to throw, but one to tell
        assert_eq!(register(-1, to_read, filter, flags).unwrap(), libc::EBADF);
    }
}
