//! The natives of `sun.nio.ch.EPoll` and of `sun.nio.ch.EventFD`, which a
//! `java.nio.channels.Selector` is made of on Linux.

use super::ios;
use super::unix::{counted, throw_io_exception};
use crate::vm::error::Result;
use crate::vm::safepoint;
use nix::errno::Errno;
use nix::libc;
use std::mem::{offset_of, size_of};

/// `sun.nio.ch.EPoll.eventSize()I`
///
/// The JDK reads the events out of memory of its own, so it asks for the size of an
/// `epoll_event` and for the places of its fields.
pub(crate) fn event_size() -> Result<i32> {
    Ok(size_of::<libc::epoll_event>() as i32)
}

/// `sun.nio.ch.EPoll.eventsOffset()I`
pub(crate) fn events_offset() -> Result<i32> {
    Ok(offset_of!(libc::epoll_event, events) as i32)
}

/// `sun.nio.ch.EPoll.dataOffset()I`
pub(crate) fn data_offset() -> Result<i32> {
    Ok(offset_of!(libc::epoll_event, u64) as i32)
}

/// `sun.nio.ch.EPoll.create()I`
pub(crate) fn create() -> Result<i32> {
    // SAFETY: the call takes a number.
    let epoll = unsafe { libc::epoll_create1(libc::EPOLL_CLOEXEC) };
    if epoll < 0 {
        throw_io_exception(Errno::last_raw(), "epoll_create1 failed")?;
    }
    Ok(epoll)
}

/// `sun.nio.ch.EPoll.ctl(IIII)I`
///
/// Changes what `epoll` tells of the file descriptor `fd`. Returns the error of the system,
/// or 0.
pub(crate) fn ctl(epoll: i32, opcode: i32, fd: i32, events: i32) -> Result<i32> {
    let mut event = libc::epoll_event {
        events: events as u32,
        u64: data_of(fd),
    };
    // SAFETY: the system reads one event.
    match unsafe { libc::epoll_ctl(epoll, opcode, fd, &mut event) } {
        0 => Ok(0),
        _ => Ok(Errno::last_raw()),
    }
}

/// The data of an event for the file descriptor `fd`. In C it is a `union`, whose `int` is in
/// its first four bytes on a machine of any byte order. The JDK reads it there.
fn data_of(fd: i32) -> u64 {
    let mut data = [0; 8];
    data[..4].copy_from_slice(&fd.to_ne_bytes());
    u64::from_ne_bytes(data)
}

/// `sun.nio.ch.EPoll.wait(IJII)I`
///
/// Waits for up to `timeout` milliseconds, or with no limit for -1, and writes up to
/// `max_events` events to the memory at `address`. Returns how many it wrote.
pub(crate) fn wait(epoll: i32, address: i64, max_events: i32, timeout: i32) -> Result<i32> {
    let (count, errno) = safepoint::blocking(|| {
        // SAFETY: the JDK gives memory of its own for that many events.
        let count = unsafe {
            libc::epoll_wait(
                epoll,
                address as usize as *mut libc::epoll_event,
                max_events,
                timeout,
            )
        };
        (count, Errno::last_raw())
    });
    match count {
        count if count >= 0 => Ok(count),
        _ if errno == libc::EINTR => Ok(ios::INTERRUPTED),
        _ => {
            throw_io_exception(errno, "epoll_wait failed")?;
            Ok(ios::THROWN)
        }
    }
}

/// `sun.nio.ch.EventFD.eventfd0()I`: makes the file descriptor that a selector is woken by.
pub(crate) fn eventfd0() -> Result<i32> {
    // SAFETY: the call takes numbers.
    let fd = unsafe { libc::eventfd(0, 0) };
    if fd == -1 {
        throw_io_exception(Errno::last_raw(), "eventfd failed")?;
        return Ok(ios::THROWN);
    }
    Ok(fd)
}

/// `sun.nio.ch.EventFD.set0(I)I`: has the file descriptor of [`eventfd0`] ready to be read.
pub(crate) fn set0(fd: i32) -> Result<i32> {
    let one = 1u64;
    // SAFETY: the system reads the eight bytes of `one`.
    let count = unsafe { libc::write(fd, (&raw const one).cast(), size_of::<u64>()) };
    Ok(counted(count, Errno::last_raw(), false)? as i32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_tell_of_a_file_descriptor_that_was_set() {
        let epoll = create().unwrap();
        let fd = eventfd0().unwrap();
        assert_eq!(
            ctl(epoll, libc::EPOLL_CTL_ADD, fd, libc::EPOLLIN).unwrap(),
            0
        );

        // the memory of the JDK, read as the JDK reads it: by the places of the fields
        let mut events = vec![0u8; 2 * size_of::<libc::epoll_event>()];
        let address = events.as_mut_ptr() as usize as i64;
        assert_eq!(wait(epoll, address, 2, 0).unwrap(), 0);
        assert_eq!(wait(epoll, address, 2, 5).unwrap(), 0);
        assert_eq!(set0(fd).unwrap(), 8);
        assert_eq!(wait(epoll, address, 2, -1).unwrap(), 1);
        let int_at = |offset: i32| {
            let at = offset as usize;
            i32::from_ne_bytes(events[at..at + 4].try_into().unwrap())
        };
        assert_eq!(int_at(events_offset().unwrap()), libc::EPOLLIN);
        assert_eq!(int_at(data_offset().unwrap()), fd);

        // one that is there already is no error to throw, but one to tell
        assert_eq!(
            ctl(epoll, libc::EPOLL_CTL_ADD, fd, libc::EPOLLIN).unwrap(),
            libc::EEXIST
        );
        // SAFETY: what this test made.
        unsafe {
            libc::close(fd);
            libc::close(epoll);
        }
    }
}
