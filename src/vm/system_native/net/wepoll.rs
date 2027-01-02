//! The natives of `sun.nio.ch.WEPoll`, of which a `java.nio.channels.Selector` is made on Windows.
//!
//! They call `wepoll`, a small library that gives the functions of `epoll` of Linux by what the
//! driver of the sockets of Windows can do. The JDK has it too.

use super::ios;
use crate::vm::error::Result;
use crate::vm::exception::pending_helpers::set_pending_io_exception;
use crate::vm::safepoint;
use crate::vm::system_native::platform_native_dispatcher::windows_helpers::message_of_the_system;
use std::mem::{offset_of, size_of};
use wepoll_ffi::{
    epoll_close, epoll_create1, epoll_ctl, epoll_data_t, epoll_event, epoll_wait, HANDLE, SOCKET,
};
use winapi::um::errhandlingapi::GetLastError;

/// `sun.nio.ch.WEPoll.eventSize()I`
pub(crate) fn event_size() -> Result<i32> {
    Ok(size_of::<epoll_event>() as i32)
}

/// `sun.nio.ch.WEPoll.eventsOffset()I`
pub(crate) fn events_offset() -> Result<i32> {
    Ok(offset_of!(epoll_event, events) as i32)
}

/// `sun.nio.ch.WEPoll.dataOffset()I`
pub(crate) fn data_offset() -> Result<i32> {
    Ok(offset_of!(epoll_event, data) as i32)
}

/// `sun.nio.ch.WEPoll.create()J`
pub(crate) fn create() -> Result<i64> {
    // the library asks the driver by the sockets of the process
    super::windows::init_ids()?;
    // SAFETY: the call takes a number.
    let handle = unsafe { epoll_create1(0) };
    if handle.is_null() {
        throw(last_error(), "epoll_create1 failed")?;
    }
    Ok(handle as i64)
}

/// `sun.nio.ch.WEPoll.ctl(JIJI)I`
///
/// Adds, changes or takes away what is waited for of the socket `socket`. Returns 0, or the number
/// of the error.
pub(crate) fn ctl(handle: i64, opcode: i32, socket: i64, events: i32) -> Result<i32> {
    let socket = socket as SOCKET;
    let mut event = epoll_event {
        events: events as u32,
        data: epoll_data_t { sock: socket },
    };
    // SAFETY: the handle is one of `create` that is not closed, and the event is read.
    match unsafe { epoll_ctl(handle as HANDLE, opcode, socket, &mut event) } {
        0 => Ok(0),
        _ => Ok((last_error() as i32).max(1)),
    }
}

/// `sun.nio.ch.WEPoll.wait(JJII)I`
///
/// Waits until something of what was asked for happens, for `timeout` milliseconds at the most, or
/// with no end if that is negative. Writes `max_events` events at the most to the memory at
/// `address`, and returns how many.
pub(crate) fn wait(handle: i64, address: i64, max_events: i32, timeout: i32) -> Result<i32> {
    let (count, error) = safepoint::blocking(|| {
        let events = address as usize as *mut epoll_event;
        // SAFETY: the JDK gives memory of its own for that many events.
        let count = unsafe { epoll_wait(handle as HANDLE, events, max_events, timeout) };
        (count, last_error())
    });
    match count {
        0.. => Ok(count),
        _ => {
            throw(error, "epoll_wait failed")?;
            Ok(ios::THROWN)
        }
    }
}

/// `sun.nio.ch.WEPoll.close(J)V`
pub(crate) fn close(handle: i64) -> Result<()> {
    // SAFETY: the handle is one of `create`, which the JDK closes once.
    unsafe { epoll_close(handle as HANDLE) };
    Ok(())
}

fn last_error() -> u32 {
    // SAFETY: the call takes nothing.
    unsafe { GetLastError() }
}

fn throw(error: u32, what: &str) -> Result<()> {
    let message = message_of_the_system(error);
    set_pending_io_exception(&message.unwrap_or_else(|| what.to_string()))
}
