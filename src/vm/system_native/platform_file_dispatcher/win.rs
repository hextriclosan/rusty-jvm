use crate::vm::error::Result;
use crate::vm::exception::pending_helpers::set_pending_io_exception;
use crate::vm::heap::heap::HEAP;
use crate::vm::helper::get_handle;
use crate::vm::safepoint;
use crate::vm::system_native::platform_native_dispatcher::windows_helpers::{
    error_message, get_last_error, message_of_the_system,
};
use std::mem::zeroed;
use std::ptr::null_mut;
use winapi::shared::minwindef::{DWORD, FALSE, LPCVOID, LPVOID};
use winapi::shared::winerror::{
    ERROR_ACCESS_DENIED, ERROR_BROKEN_PIPE, ERROR_HANDLE_EOF, ERROR_LOCK_VIOLATION,
    ERROR_NOT_LOCKED, ERROR_NO_DATA,
};
use winapi::um::errhandlingapi::GetLastError;
use winapi::um::fileapi::{
    FlushFileBuffers, GetFileInformationByHandle, GetFileSizeEx, GetFileType, LockFileEx,
    ReadFile, SetFileInformationByHandle, SetFilePointerEx, UnlockFileEx, WriteFile,
    BY_HANDLE_FILE_INFORMATION, FILE_END_OF_FILE_INFO,
};
use winapi::um::handleapi::{DuplicateHandle, INVALID_HANDLE_VALUE};
use winapi::um::minwinbase::{
    FileEndOfFileInfo, LOCKFILE_EXCLUSIVE_LOCK, LOCKFILE_FAIL_IMMEDIATELY, OVERLAPPED,
};
use winapi::um::processthreadsapi::GetCurrentProcess;
use winapi::um::winbase::{FILE_BEGIN, FILE_CURRENT, FILE_TYPE_DISK};
use winapi::um::winnt::{DUPLICATE_SAME_ACCESS, HANDLE, LARGE_INTEGER};

const IOS_EOF: i32 = -1; // End of file
const IOS_UNAVAILABLE: i32 = -2; // Nothing available (non-blocking)
const IOS_THROWN: i32 = -5; // The native threw

/// `sun.nio.ch.FileDispatcherImpl.maxDirectTransferSize0()I`
pub(crate) fn max_direct_transfer_size0() -> Result<i32> {
    Ok(i32::MAX - 1) // Integer.MAX_VALUE - 1 is the maximum transfer size for TransmitFile()
}

/// `sun.nio.ch.FileDispatcherImpl.write0(Ljava/io/FileDescriptor;JIZ)I`
pub(crate) fn write0(fd_ref: i32, address: i64, len: i32, append: bool) -> Result<i32> {
    let handle = get_handle(fd_ref)?;
    let handle = handle as usize as HANDLE;
    if handle == INVALID_HANDLE_VALUE {
        set_pending_io_exception("Invalid handle")?;
        return Ok(0);
    }

    let mut ov: OVERLAPPED = unsafe { zeroed() };
    let mut written = 0 as DWORD;
    let lp_ov = if append {
        unsafe { ov.u.s_mut().Offset = 0xFFFFFFFF };
        unsafe { ov.u.s_mut().OffsetHigh = 0xFFFFFFFF };
        &mut ov
    } else {
        null_mut()
    };
    // The write may block, into a pipe nobody reads from: the thread is safe meanwhile. What
    // went wrong is asked for right after it, before anything else the thread does changes it.
    let (result, error_code) = safepoint::blocking(|| unsafe {
        let result = WriteFile(
            handle,             /* File handle to write */
            address as LPCVOID, /* pointer to the buffer */
            len as DWORD,       /* number of bytes to write */
            &mut written,       /* receives number of bytes written */
            lp_ov,              /* overlapped struct */
        );
        (result, if result == 0 { GetLastError() } else { 0 })
    });

    if result == 0 {
        let error_msg = error_message(error_code)?;
        set_pending_io_exception(&format!("Write failed: {}", error_msg))?;
        return Ok(0);
    }

    Ok(written as i32)
}

/// `sun.nio.ch.FileDispatcherImpl.read0(Ljava/io/FileDescriptor;JI)I`
pub(crate) fn read0(fd_ref: i32, address: i64, len: i32) -> Result<i32> {
    let handle = get_handle(fd_ref)? as usize as HANDLE;
    if handle == INVALID_HANDLE_VALUE {
        set_pending_io_exception("Invalid handle")?;
        return Ok(0);
    }

    let mut read: DWORD = 0;
    // The read may block, on a pipe nobody writes to: the thread is safe meanwhile. What went
    // wrong is asked for right after it, before anything else the thread does changes it.
    let (result, error_code) = safepoint::blocking(|| unsafe {
        let result = ReadFile(
            handle,
            address as LPVOID,
            len as DWORD,
            &mut read,
            0 as *mut OVERLAPPED,
        );
        (result, if result == 0 { GetLastError() } else { 0 })
    });
    if result == 0 {
        if error_code == ERROR_BROKEN_PIPE {
            return Ok(IOS_EOF);
        }
        if error_code == ERROR_NO_DATA {
            return Ok(IOS_UNAVAILABLE);
        }
        let error_msg = error_message(error_code)?;
        set_pending_io_exception(&format!("Read failed: {}", error_msg))?;
        return Ok(0);
    }

    Ok(if read == 0 { IOS_EOF } else { read as i32 })
}

/// A piece of memory, as `sun.nio.ch.IOVecWrapper` lays it out for a machine of 64 bits.
#[repr(C)]
struct IoVec {
    base: i64,
    len: i64,
}

/// Calls `transfer` with the address and the length of each of the `len` pieces of memory at
/// `address`, until one is not done whole: what it returns is how much was done. Gives the sum.
fn for_each_piece(
    address: i64,
    len: i32,
    mut transfer: impl FnMut(i64, i32) -> Result<i32>,
) -> Result<i64> {
    // SAFETY: the JDK gives `len` of them, and keeps them until the native returns.
    let pieces =
        unsafe { std::slice::from_raw_parts(address as usize as *const IoVec, len as usize) };
    let mut sum = 0;
    for piece in pieces {
        let done = transfer(piece.base, piece.len as i32)?;
        if done < 0 {
            // nothing more is there: that counts only if nothing was done before
            return Ok(if sum == 0 { i64::from(done) } else { sum });
        }
        sum += i64::from(done);
        if i64::from(done) < piece.len {
            break;
        }
    }
    Ok(sum)
}

/// `sun.nio.ch.FileDispatcherImpl.readv0(Ljava/io/FileDescriptor;JI)J`
pub(crate) fn readv0(fd_ref: i32, address: i64, len: i32) -> Result<i64> {
    for_each_piece(address, len, |base, len| read0(fd_ref, base, len))
}

/// `sun.nio.ch.FileDispatcherImpl.writev0(Ljava/io/FileDescriptor;JIZ)J`
pub(crate) fn writev0(fd_ref: i32, address: i64, len: i32, append: bool) -> Result<i64> {
    for_each_piece(address, len, |base, len| write0(fd_ref, base, len, append))
}

/// `sun.nio.ch.FileDispatcherImpl.pread0(Ljava/io/FileDescriptor;JIJ)I`
pub(crate) fn pread0(fd_ref: i32, address: i64, len: i32, offset: i64) -> Result<i32> {
    let handle = get_handle(fd_ref)? as usize as HANDLE;
    if handle == INVALID_HANDLE_VALUE {
        set_pending_io_exception("Invalid handle")?;
        return Ok(0);
    }

    let mut curr_pos: LARGE_INTEGER = unsafe { zeroed() };
    let mut ov: OVERLAPPED = unsafe { zeroed() };

    let ret = unsafe { SetFilePointerEx(handle, curr_pos, &mut curr_pos, FILE_CURRENT) };
    if ret == 0 {
        let error_msg = get_last_error()?;
        set_pending_io_exception(&format!("Seek failed: {}", error_msg))?;
        return Ok(0);
    }

    unsafe {
        ov.u.s_mut().Offset = offset as DWORD;
        ov.u.s_mut().OffsetHigh = (offset >> 32) as DWORD;
    }

    let mut read: DWORD = 0;
    // as in `read0`
    let (ret, error_code) = safepoint::blocking(|| unsafe {
        let ret = ReadFile(handle, address as LPVOID, len as DWORD, &mut read, &mut ov);
        (ret, if ret == 0 { GetLastError() } else { 0 })
    });

    if ret == 0 {
        // a read at a place that it is told fails at the end of the file, where `read0` reads
        // no bytes
        if error_code == ERROR_BROKEN_PIPE || error_code == ERROR_HANDLE_EOF {
            return Ok(IOS_EOF);
        }
        if error_code == ERROR_NO_DATA {
            return Ok(IOS_UNAVAILABLE);
        }
        let error_msg = error_message(error_code)?;
        set_pending_io_exception(&format!("Read failed: {}", error_msg))?;
        return Ok(0);
    }

    let ret = unsafe { SetFilePointerEx(handle, curr_pos, null_mut(), FILE_BEGIN) };
    if ret == 0 {
        let error_msg = get_last_error()?;
        set_pending_io_exception(&format!("Seek failed: {}", error_msg))?;
        return Ok(0);
    }

    Ok(if read == 0 { IOS_EOF } else { read as i32 })
}

/// `sun.nio.ch.FileDispatcherImpl.pwrite0(Ljava/io/FileDescriptor;JIJ)I`
///
/// Writes at the place `offset` of the file, and leaves the place that the channel is at.
pub(crate) fn pwrite0(fd_ref: i32, address: i64, len: i32, offset: i64) -> Result<i32> {
    let Some(handle) = valid_handle(fd_ref)? else {
        return Ok(IOS_THROWN);
    };
    let Some(place) = place_of(handle) else {
        return throw("Seek failed");
    };
    let mut at = overlapped_at(offset);
    let mut written: DWORD = 0;
    // What went wrong is asked for right after the call, before anything else the thread does
    // changes it.
    let error = safepoint::blocking(|| {
        // SAFETY: the JDK gives memory of its own of that length, and the rest lives until the
        // call returns.
        let result = unsafe {
            WriteFile(
                handle,
                address as usize as LPCVOID,
                len as DWORD,
                &mut written,
                &mut at,
            )
        };
        (result == 0).then(last_error)
    });
    // the write moved the place of the file, which one that is told where to write must not
    if !set_place(handle, place) && error.is_none() {
        return throw("Seek failed");
    }
    match error {
        Some(error) => throw_for(error, "Write failed"),
        None => Ok(written as i32),
    }
}

/// `sun.nio.ch.FileDispatcherImpl.force0(Ljava/io/FileDescriptor;Z)I`
///
/// Has the system write the file to the device. A file that is open only to be read has nothing to
/// write.
pub(crate) fn force0(fd_ref: i32, _metadata: bool) -> Result<i32> {
    let Some(handle) = valid_handle(fd_ref)? else {
        return Ok(IOS_THROWN);
    };
    let error = safepoint::blocking(|| {
        // SAFETY: the call takes a handle.
        (unsafe { FlushFileBuffers(handle) } == 0).then(last_error)
    });
    match error {
        None | Some(ERROR_ACCESS_DENIED) => Ok(0),
        Some(error) => throw_for(error, "Force failed"),
    }
}

/// `sun.nio.ch.FileDispatcherImpl.available0(Ljava/io/FileDescriptor;)I`
///
/// How much of a file is left after the place it is at, and 0 for what is no file.
pub(crate) fn available0(fd_ref: i32) -> Result<i32> {
    let handle = get_handle(fd_ref)? as usize as HANDLE;
    // SAFETY: the call takes a handle.
    if unsafe { GetFileType(handle) } != FILE_TYPE_DISK {
        return Ok(0);
    }
    // SAFETY: the call writes one number, of which zero is a value.
    let (size, has_size) = unsafe {
        let mut size: LARGE_INTEGER = zeroed();
        let has_size = GetFileSizeEx(handle, &mut size) != 0;
        (*size.QuadPart(), has_size)
    };
    match place_of(handle) {
        Some(place) if has_size => Ok((size - place).clamp(0, i32::MAX.into()) as i32),
        _ => throw("Available failed"),
    }
}

/// `sun.nio.ch.FileDispatcher.LOCKED` and `NO_LOCK`.
const LOCKED: i32 = 0;
const NO_LOCK: i32 = -1;

/// `sun.nio.ch.FileDispatcherImpl.lock0(Ljava/io/FileDescriptor;ZJJZ)I`
///
/// Locks `size` bytes of the file from `pos` on. Waits for whoever has them if `blocking` is set,
/// and returns [`NO_LOCK`] otherwise.
pub(crate) fn lock0(
    fd_ref: i32,
    blocking: bool,
    pos: i64,
    size: i64,
    shared: bool,
) -> Result<i32> {
    let handle = get_handle(fd_ref)? as usize as HANDLE;
    let mut flags = 0;
    if !blocking {
        flags |= LOCKFILE_FAIL_IMMEDIATELY;
    }
    if !shared {
        flags |= LOCKFILE_EXCLUSIVE_LOCK;
    }
    let mut at = overlapped_at(pos);
    let error = safepoint::blocking(|| {
        // SAFETY: the structure lives until the call returns. The file is not open for calls that
        // go on after they returned.
        let result = unsafe {
            LockFileEx(
                handle,
                flags,
                0,
                size as DWORD,
                (size >> 32) as DWORD,
                &mut at,
            )
        };
        (result == 0).then(last_error)
    });
    match error {
        None => Ok(LOCKED),
        Some(ERROR_LOCK_VIOLATION) if !blocking => Ok(NO_LOCK),
        Some(error) => {
            throw_for(error, "Lock failed")?;
            Ok(NO_LOCK)
        }
    }
}

/// `sun.nio.ch.FileDispatcherImpl.release0(Ljava/io/FileDescriptor;JJ)V`
pub(crate) fn release0(fd_ref: i32, pos: i64, size: i64) -> Result<()> {
    let handle = get_handle(fd_ref)? as usize as HANDLE;
    let mut at = overlapped_at(pos);
    // SAFETY: as in `lock0`.
    let result = unsafe { UnlockFileEx(handle, 0, size as DWORD, (size >> 32) as DWORD, &mut at) };
    if result == 0 {
        let error = last_error();
        if error != ERROR_NOT_LOCKED {
            throw_for(error, "Release failed")?;
        }
    }
    Ok(())
}

/// What a native returns whose file cannot do it: the JDK does it another way.
const IOS_UNSUPPORTED_CASE: i32 = -6;

/// `sun.nio.ch.FileDispatcherImpl.transferTo0(Ljava/io/FileDescriptor;JJLjava/io/FileDescriptor;Z)J`
///
/// The VM does not have the system send a file to a socket: the JDK reads and writes then.
pub(crate) fn transfer_to0(
    _from_ref: i32,
    _position: i64,
    _count: i64,
    _to_ref: i32,
    _append: bool,
) -> Result<i64> {
    Ok(IOS_UNSUPPORTED_CASE.into())
}

/// `sun.nio.ch.FileKey.init(Ljava/io/FileDescriptor;[I)V`
///
/// Writes the three numbers that tell a file from every other one to `info_ref`: two channels of one
/// file share its locks.
pub(crate) fn init_file_key(fd_ref: i32, info_ref: i32) -> Result<()> {
    let handle = get_handle(fd_ref)? as usize as HANDLE;
    // SAFETY: the call writes one structure of numbers, of which zero is a value of each.
    let (info, is_known) = unsafe {
        let mut info: BY_HANDLE_FILE_INFORMATION = zeroed();
        let is_known = GetFileInformationByHandle(handle, &mut info) != 0;
        (info, is_known)
    };
    if !is_known {
        throw("GetFileInformationByHandle failed")?;
        return Ok(());
    }
    let numbers = [
        info.dwVolumeSerialNumber,
        info.nFileIndexHigh,
        info.nFileIndexLow,
    ];
    for (index, number) in numbers.into_iter().enumerate() {
        HEAP.set_array_value(info_ref, index as i32, vec![number as i32])?;
    }
    Ok(())
}

/// The handle of the `java.io.FileDescriptor` `fd_ref`, or none with an exception.
fn valid_handle(fd_ref: i32) -> Result<Option<HANDLE>> {
    let handle = get_handle(fd_ref)? as usize as HANDLE;
    if handle == INVALID_HANDLE_VALUE {
        set_pending_io_exception("Invalid handle")?;
        return Ok(None);
    }
    Ok(Some(handle))
}

/// The place that the file is at.
fn place_of(handle: HANDLE) -> Option<i64> {
    // SAFETY: the call reads and writes one number each.
    unsafe {
        let mut place: LARGE_INTEGER = zeroed();
        let result = SetFilePointerEx(handle, zeroed(), &mut place, FILE_CURRENT);
        (result != 0).then(|| *place.QuadPart())
    }
}

/// Moves the file to `place`. Returns whether the system did it.
fn set_place(handle: HANDLE, place: i64) -> bool {
    // SAFETY: the call reads one number.
    unsafe {
        let mut to: LARGE_INTEGER = zeroed();
        *to.QuadPart_mut() = place;
        SetFilePointerEx(handle, to, null_mut(), FILE_BEGIN) != 0
    }
}

/// What tells a call the place in a file that it is for.
fn overlapped_at(offset: i64) -> OVERLAPPED {
    // SAFETY: a structure of numbers and of a handle, of which zero is a value of each, and a
    // union whose two halves are written.
    unsafe {
        let mut at: OVERLAPPED = zeroed();
        at.u.s_mut().Offset = offset as DWORD;
        at.u.s_mut().OffsetHigh = (offset >> 32) as DWORD;
        at
    }
}

fn last_error() -> DWORD {
    // SAFETY: the call takes nothing.
    unsafe { GetLastError() }
}

/// Throws an `IOException` for what went wrong last. Returns [`IOS_THROWN`].
fn throw(what: &str) -> Result<i32> {
    throw_for(last_error(), what)
}

/// Throws an `IOException` with the words of the system for `error`, or with `what` if it has none.
/// Returns [`IOS_THROWN`].
fn throw_for(error: DWORD, what: &str) -> Result<i32> {
    let message = message_of_the_system(error);
    set_pending_io_exception(&message.unwrap_or_else(|| what.to_string()))?;
    Ok(IOS_THROWN)
}

/// `sun.nio.ch.FileDispatcherImpl.size0(Ljava/io/FileDescriptor;)J`
pub(crate) fn size0(fd_ref: i32) -> Result<i64> {
    let handle = get_handle(fd_ref)? as usize as HANDLE;
    let mut size: LARGE_INTEGER = unsafe { zeroed() };

    let result = unsafe { GetFileSizeEx(handle, &mut size) };
    if result == 0 {
        let error_msg = get_last_error()?;
        set_pending_io_exception(&format!("GetFileSizeEx failed: {}", error_msg))?;
        return Ok(0);
    }
    let size = unsafe { *size.QuadPart() };
    Ok(size)
}

/// `sun.nio.ch.FileDispatcherImpl.truncate0(Ljava/io/FileDescriptor;J)I`
pub(crate) fn truncate0(fd_ref: i32, size: i64) -> Result<i32> {
    let handle = (get_handle(fd_ref))? as usize as HANDLE;
    let mut eof_info: FILE_END_OF_FILE_INFO = unsafe { zeroed() };
    unsafe {
        *eof_info.EndOfFile.QuadPart_mut() = size;
    }

    let result = unsafe {
        SetFileInformationByHandle(
            handle,
            FileEndOfFileInfo,
            &mut eof_info as *mut _ as LPVOID,
            size_of::<FILE_END_OF_FILE_INFO>() as DWORD,
        )
    };
    if result == 0 {
        let error_msg = get_last_error()?;
        set_pending_io_exception(&format!("Truncation failed: {}", error_msg))?;
        return Ok(0);
    }

    Ok(0)
}

/// `sun.nio.ch.FileDispatcherImpl.duplicateHandle0(J)J`
pub(crate) fn duplicate_handle(fd: i64) -> Result<i64> {
    let handle = fd as usize as HANDLE;
    if handle == INVALID_HANDLE_VALUE {
        set_pending_io_exception("Invalid handle")?;
        return Ok(0);
    }

    let h_process = unsafe { GetCurrentProcess() };
    let mut h_result: HANDLE = null_mut();
    let ret = unsafe {
        DuplicateHandle(
            h_process,
            handle,
            h_process,
            &mut h_result,
            0,
            FALSE,
            DUPLICATE_SAME_ACCESS,
        )
    };
    if ret == 0 {
        let error_msg = get_last_error()?;
        set_pending_io_exception(&format!("DuplicateHandle failed: {}", error_msg))?;
        return Ok(0);
    }

    Ok(h_result as usize as i64)
}
