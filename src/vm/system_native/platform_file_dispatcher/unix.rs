use crate::vm::error::Result;
use crate::vm::exception::pending_helpers::set_pending_io_exception;
use crate::vm::heap::heap::HEAP;
use crate::vm::helper::get_handle;
use crate::vm::safepoint;
use crate::vm::system_native::platform_file::PlatformFile;
use nix::errno::Errno;
use nix::fcntl::{fcntl, FcntlArg};
use nix::libc;
use nix::sys::stat::fstat;
use nix::sys::uio::{pread, pwrite};
use nix::unistd::{fsync, ftruncate, read, write};
use std::os::fd::BorrowedFd;
use std::slice::{from_raw_parts, from_raw_parts_mut};

const IOS_EOF: i32 = -1;
const IOS_UNAVAILABLE: i32 = -2;
const IOS_INTERRUPTED: i32 = -3;

/// `sun.nio.ch.UnixFileDispatcherImpl.write0(Ljava/io/FileDescriptor;JI)I`
pub(crate) fn write0(fd_ref: i32, address: i64, len: i32) -> Result<i32> {
    let address = address as usize as *const u8;
    let buf = unsafe { from_raw_parts(address, len as usize) };

    let fd = get_handle(fd_ref)?;
    let fd = unsafe { BorrowedFd::borrow_raw(fd) };
    let result = match safepoint::blocking(|| write(fd, buf)) {
        Ok(written) => written as i32,
        Err(errno) => match errno {
            nix::errno::Errno::EAGAIN => IOS_UNAVAILABLE,
            nix::errno::Errno::EINTR => IOS_INTERRUPTED,
            _ => {
                set_pending_io_exception(&format!("Write failed: {}", errno))?;
                return Ok(0);
            }
        },
    };

    Ok(result)
}

/// `sun.nio.ch.UnixFileDispatcherImpl.read0(Ljava/io/FileDescriptor;JI)I`
pub(crate) fn read0(fd_ref: i32, address: i64, len: i32) -> Result<i32> {
    let address = address as usize as *mut u8;
    let buf = unsafe { from_raw_parts_mut(address, len as usize) };

    let fd = (get_handle(fd_ref))?;
    let fd = unsafe { BorrowedFd::borrow_raw(fd) };
    let result = match safepoint::blocking(|| read(fd, buf)) {
        Ok(read) => {
            if read == 0 {
                IOS_EOF // EOF is -1 in javaland
            } else {
                read as i32
            }
        }
        Err(errno) => match errno {
            nix::errno::Errno::EAGAIN => IOS_UNAVAILABLE,
            nix::errno::Errno::EINTR => IOS_INTERRUPTED,
            _ => {
                set_pending_io_exception(&format!("Read failed: {}", errno))?;
                return Ok(0);
            }
        },
    };

    Ok(result)
}

/// `sun.nio.ch.UnixFileDispatcherImpl.readv0(Ljava/io/FileDescriptor;JI)J`
///
/// [`read0`] into the `len` pieces of memory that the `iovec`s at `address` name.
pub(crate) fn readv0(fd_ref: i32, address: i64, len: i32) -> Result<i64> {
    let fd = get_handle(fd_ref)?;
    let (count, errno) = safepoint::blocking(|| {
        // SAFETY: the JDK gives `len` `iovec`s of its own, each with memory of its own.
        let count = unsafe { libc::readv(fd, address as usize as *const libc::iovec, len) };
        (count, Errno::last())
    });
    match (count, errno) {
        (0, _) => Ok(i64::from(IOS_EOF)),
        (-1, Errno::EAGAIN) => Ok(i64::from(IOS_UNAVAILABLE)),
        (-1, Errno::EINTR) => Ok(i64::from(IOS_INTERRUPTED)),
        (-1, errno) => {
            set_pending_io_exception(&format!("Read failed: {errno}"))?;
            Ok(0)
        }
        (count, _) => Ok(count as i64),
    }
}

/// `sun.nio.ch.UnixFileDispatcherImpl.writev0(Ljava/io/FileDescriptor;JI)J`
///
/// [`write0`] of the `len` pieces of memory that the `iovec`s at `address` name.
pub(crate) fn writev0(fd_ref: i32, address: i64, len: i32) -> Result<i64> {
    let fd = get_handle(fd_ref)?;
    let (count, errno) = safepoint::blocking(|| {
        // SAFETY: the JDK gives `len` `iovec`s of its own, each with memory of its own.
        let count = unsafe { libc::writev(fd, address as usize as *const libc::iovec, len) };
        (count, Errno::last())
    });
    match (count, errno) {
        (-1, Errno::EAGAIN) => Ok(i64::from(IOS_UNAVAILABLE)),
        (-1, Errno::EINTR) => Ok(i64::from(IOS_INTERRUPTED)),
        (-1, errno) => {
            set_pending_io_exception(&format!("Write failed: {errno}"))?;
            Ok(0)
        }
        (count, _) => Ok(count as i64),
    }
}

/// `sun.nio.ch.UnixFileDispatcherImpl.pread0(Ljava/io/FileDescriptor;JIJ)I`
pub(crate) fn pread0(fd_ref: i32, address: i64, len: i32, position: i64) -> Result<i32> {
    let address = address as usize as *mut u8;
    let buf = unsafe { from_raw_parts_mut(address, len as usize) };

    let fd = (get_handle(fd_ref))?;
    let fd = unsafe { BorrowedFd::borrow_raw(fd) };
    let result = match safepoint::blocking(|| pread(fd, buf, position)) {
        Ok(read) => {
            if read == 0 {
                IOS_EOF // EOF is -1 in javaland
            } else {
                read as i32
            }
        }
        Err(errno) => match errno {
            nix::errno::Errno::EAGAIN => IOS_UNAVAILABLE,
            nix::errno::Errno::EINTR => IOS_INTERRUPTED,
            _ => {
                set_pending_io_exception(&format!("Read failed: {}", errno))?;
                return Ok(0);
            }
        },
    };

    Ok(result)
}

/// `sun.nio.ch.UnixFileDispatcherImpl.size0(Ljava/io/FileDescriptor;)J`
pub(crate) fn size0(fd_ref: i32) -> Result<i64> {
    let fd = (get_handle(fd_ref))?;
    let fd = unsafe { BorrowedFd::borrow_raw(fd) };
    let result = match fstat(fd) {
        Ok(stat) => stat.st_size,
        Err(errno) if matches!(errno, nix::errno::Errno::EINTR) => IOS_INTERRUPTED as i64,
        Err(errno) => {
            set_pending_io_exception(&format!("Size failed: {}", errno))?;
            return Ok(0);
        }
    };

    Ok(result)
}

/// `sun.nio.ch.UnixFileDispatcherImpl.truncate0(Ljava/io/FileDescriptor;J)I`
pub(crate) fn truncate0(fd_ref: i32, size: i64) -> Result<i32> {
    let Some(file) = PlatformFile::get_by_fd(fd_ref)? else {
        return Ok(0);
    };

    let ret = match ftruncate(&*file, size) {
        Ok(_) => 0,
        Err(errno) if matches!(errno, nix::errno::Errno::EINTR) => IOS_INTERRUPTED,
        Err(errno) => {
            set_pending_io_exception(&format!("Truncate failed: {}", errno))?;
            return Ok(0);
        }
    };

    Ok(ret)
}

/// `sun.nio.ch.UnixFileDispatcherImpl.available0(Ljava/io/FileDescriptor;)I`
///
/// How many bytes of the file can be read from where the file is at: for a file with a size,
/// what is between that place and its end, the largest `int` at the most. Zero where the
/// system does not tell, as the reference JVM gives.
pub(crate) fn available0(fd_ref: i32) -> Result<i32> {
    let fd = get_handle(fd_ref)?;
    let fd = unsafe { BorrowedFd::borrow_raw(fd) };
    let size = fstat(fd).map_or(-1, |stat| stat.st_size);
    let Ok(position) = nix::unistd::lseek(fd, 0, nix::unistd::Whence::SeekCur) else {
        return Ok(0);
    };
    Ok(available_between(position, size))
}

/// What can be read between the place `position` of a file and its end at `size`.
fn available_between(position: i64, size: i64) -> i32 {
    (size - position).clamp(0, i64::from(i32::MAX)) as i32
}

/// `sun.nio.ch.FileKey.init(Ljava/io/FileDescriptor;[J)V`
///
/// What tells the file that is open as `fd_ref` from every other file of the system, for the
/// table of the locks of the process: the device it is on, and its number there. They go into
/// the two longs of `file_info_ref`.
pub(crate) fn init_file_key(fd_ref: i32, file_info_ref: i32) -> Result<()> {
    let fd = get_handle(fd_ref)?;
    let fd = unsafe { BorrowedFd::borrow_raw(fd) };
    match fstat(fd) {
        Ok(stat) => {
            HEAP.set_array_element(file_info_ref, 0, stat.st_dev as u64)?;
            HEAP.set_array_element(file_info_ref, 1, stat.st_ino as u64)?;
        }
        Err(errno) => set_pending_io_exception(&format!("fstat failed: {}", errno))?,
    }
    Ok(())
}

/// What `lock0` returns, as `sun.nio.ch.FileDispatcher` has it: another holder has the lock,
/// the lock is taken, and the thread was interrupted while it waited.
const NO_LOCK: i32 = -1;
const LOCKED: i32 = 0;
const INTERRUPTED: i32 = 2;

/// `sun.nio.ch.UnixFileDispatcherImpl.pwrite0(Ljava/io/FileDescriptor;JIJ)I`
pub(crate) fn pwrite0(fd_ref: i32, address: i64, len: i32, position: i64) -> Result<i32> {
    let address = address as usize as *const u8;
    let buf = unsafe { from_raw_parts(address, len as usize) };

    let fd = get_handle(fd_ref)?;
    let fd = unsafe { BorrowedFd::borrow_raw(fd) };
    let result = match safepoint::blocking(|| pwrite(fd, buf, position)) {
        Ok(written) => written as i32,
        Err(errno) => match errno {
            nix::errno::Errno::EAGAIN => IOS_UNAVAILABLE,
            nix::errno::Errno::EINTR => IOS_INTERRUPTED,
            _ => {
                set_pending_io_exception(&format!("Write failed: {}", errno))?;
                return Ok(0);
            }
        },
    };

    Ok(result)
}

/// `sun.nio.ch.UnixFileDispatcherImpl.force0(Ljava/io/FileDescriptor;Z)I`, and the same of
/// `sun.nio.ch.FileDispatcherImpl` where a system has one of its own
///
/// Has the system write what it holds of the file to the device: the content of the file,
/// and with `metadata` what the system knows of the file as well.
pub(crate) fn force0(fd_ref: i32, metadata: bool) -> Result<i32> {
    let fd = get_handle(fd_ref)?;
    let fd = unsafe { BorrowedFd::borrow_raw(fd) };
    match safepoint::blocking(|| force(fd, metadata)) {
        Ok(()) => Ok(0),
        Err(nix::errno::Errno::EINTR) => Ok(IOS_INTERRUPTED),
        Err(errno) => {
            set_pending_io_exception(&format!("Force failed: {}", errno))?;
            Ok(0)
        }
    }
}

/// Without the metadata a Linux writes the content alone. Any other Unix writes both.
#[cfg(target_os = "linux")]
fn force(fd: BorrowedFd<'_>, metadata: bool) -> nix::Result<()> {
    match metadata {
        true => fsync(fd),
        false => nix::unistd::fdatasync(fd),
    }
}

/// A macOS is asked to write through to the device itself, as the reference JVM asks it,
/// and for what `fsync` does where the file system has no such thing.
#[cfg(target_os = "macos")]
fn force(fd: BorrowedFd<'_>, _metadata: bool) -> nix::Result<()> {
    match fcntl(fd, FcntlArg::F_FULLFSYNC) {
        Ok(_) => Ok(()),
        Err(nix::errno::Errno::ENOTSUP) => fsync(fd),
        Err(errno) => Err(errno),
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn force(fd: BorrowedFd<'_>, _metadata: bool) -> nix::Result<()> {
    fsync(fd)
}

/// `sun.nio.ch.UnixFileDispatcherImpl.lock0(Ljava/io/FileDescriptor;ZJJZ)I`
///
/// Takes a lock of the system on `size` bytes of the file from `pos` on, for the process: one
/// that others can share if `shared` is set, and one of its own otherwise. With `blocking` it
/// waits for a lock that another holder has. Returns [`LOCKED`], [`NO_LOCK`] where it does not
/// wait and another holder has the lock, or [`INTERRUPTED`].
pub(crate) fn lock0(
    fd_ref: i32,
    blocking: bool,
    pos: i64,
    size: i64,
    shared: bool,
) -> Result<i32> {
    let fd = get_handle(fd_ref)?;
    let fd = unsafe { BorrowedFd::borrow_raw(fd) };
    let kind = match shared {
        true => nix::libc::F_RDLCK,
        false => nix::libc::F_WRLCK,
    };
    let lock = region(kind, pos, size);
    let taken = safepoint::blocking(|| match blocking {
        true => fcntl(fd, FcntlArg::F_SETLKW(&lock)),
        false => fcntl(fd, FcntlArg::F_SETLK(&lock)),
    });
    match taken {
        Ok(_) => Ok(LOCKED),
        Err(nix::errno::Errno::EAGAIN | nix::errno::Errno::EACCES) if !blocking => Ok(NO_LOCK),
        Err(nix::errno::Errno::EINTR) => Ok(INTERRUPTED),
        Err(errno) => {
            set_pending_io_exception(&format!("Lock failed: {}", errno))?;
            Ok(0)
        }
    }
}

/// `sun.nio.ch.UnixFileDispatcherImpl.release0(Ljava/io/FileDescriptor;JJ)V`
///
/// Gives back the lock on `size` bytes of the file from `pos` on.
pub(crate) fn release0(fd_ref: i32, pos: i64, size: i64) -> Result<()> {
    let fd = get_handle(fd_ref)?;
    let fd = unsafe { BorrowedFd::borrow_raw(fd) };
    let lock = region(nix::libc::F_UNLCK, pos, size);
    if let Err(errno) = fcntl(fd, FcntlArg::F_SETLK(&lock)) {
        set_pending_io_exception(&format!("Release failed: {}", errno))?;
    }
    Ok(())
}

/// A lock of the kind `kind` on `size` bytes of a file from `pos` on, as `fcntl` takes it. The
/// JDK asks for the whole file from a place on by the largest `long`, and the system by
/// zero.
///
/// The kinds are numbers of one type on one system and of another on the next.
fn region(kind: impl Into<i32>, pos: i64, size: i64) -> nix::libc::flock {
    // SAFETY: a struct of numbers, of which zero is a value of each.
    let mut lock: nix::libc::flock = unsafe { std::mem::zeroed() };
    lock.l_type = kind.into() as _;
    lock.l_whence = nix::libc::SEEK_SET as _;
    lock.l_start = pos as _;
    lock.l_len = match size {
        i64::MAX => 0,
        _ => size as _,
    };
    lock
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_tell_what_can_be_read_of_a_file() {
        assert_eq!(available_between(0, 100), 100);
        assert_eq!(available_between(40, 100), 60);
        assert_eq!(available_between(100, 100), 0);
        // past the end, and a file whose size the system does not tell
        assert_eq!(available_between(150, 100), 0);
        assert_eq!(available_between(0, -1), 0);
        // no more than an int has
        assert_eq!(available_between(0, 5_000_000_000), i32::MAX);
    }

    #[test]
    fn should_ask_the_system_for_the_region_of_a_lock_as_it_takes_it() {
        let kind = |kind: i32| kind;
        let lock = region(nix::libc::F_WRLCK, 100, 50);
        assert_eq!(i32::from(lock.l_type), kind(nix::libc::F_WRLCK.into()));
        assert_eq!(i32::from(lock.l_whence), nix::libc::SEEK_SET);
        assert_eq!((lock.l_start, lock.l_len), (100, 50));
        // the whole file from a place on: the largest long for the JDK, zero for the system
        let to_the_end = region(nix::libc::F_RDLCK, 7, i64::MAX);
        assert_eq!((to_the_end.l_start, to_the_end.l_len), (7, 0));
        assert_eq!(
            i32::from(to_the_end.l_type),
            kind(nix::libc::F_RDLCK.into())
        );
    }
}
