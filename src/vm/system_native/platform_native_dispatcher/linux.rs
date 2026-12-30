//! The natives of `sun.nio.fs.LinuxNativeDispatcher`, which do what `LinuxNativeDispatcher.c` of
//! the JDK does.

use super::mount_entry::MountEntry;
use crate::vm::error::Result;
use crate::vm::exception::pending_helpers_unix::set_pending_unix_exception;
use nix::errno::Errno;
use nix::libc::{c_char, c_int, mntent, FILE};
use std::ffi::CStr;
use std::mem::MaybeUninit;

extern "C" {
    /// `libc` has it only for some of the C libraries of Linux.
    fn getmntent_r(
        stream: *mut FILE,
        entry: *mut mntent,
        buffer: *mut c_char,
        length: c_int,
    ) -> *mut mntent;
}

/// `sun.nio.fs.LinuxNativeDispatcher.init()V`
pub(crate) fn init() -> Result<()> {
    Ok(())
}

/// `sun.nio.fs.LinuxNativeDispatcher.setmntent0(JJ)J`
///
/// Opens a table of the file systems that are mounted, as `/proc/self/mounts`.
pub(crate) fn setmntent0(path_ptr: i64, mode_ptr: i64) -> Result<i64> {
    let path = path_ptr as usize as *const c_char;
    let mode = mode_ptr as usize as *const c_char;
    loop {
        // SAFETY: the JDK gives the addresses of two strings that end with a zero.
        let stream = unsafe { nix::libc::setmntent(path, mode) };
        if !stream.is_null() {
            return Ok(stream as usize as i64);
        }
        if Errno::last() != Errno::EINTR {
            set_pending_unix_exception()?;
            return Ok(0);
        }
    }
}

/// `sun.nio.fs.LinuxNativeDispatcher.getmntent0(JLsun/nio/fs/UnixMountEntry;JI)I`
pub(crate) fn getmntent0(stream: i64, entry_ref: i32, buffer: i64, length: i32) -> Result<i32> {
    match next_entry(stream, buffer, length) {
        Some(entry) => entry.copy_to(entry_ref).map(|()| 0),
        None => Ok(-1),
    }
}

/// The next entry of the table, or `None` after the last one. The strings of the entry go through
/// the buffer.
fn next_entry(stream: i64, buffer: i64, length: i32) -> Option<MountEntry> {
    let mut entry = MaybeUninit::<mntent>::uninit();
    // SAFETY: `setmntent` opened the stream, and the buffer has the length that the call gets.
    let entry = unsafe {
        getmntent_r(
            stream as usize as *mut FILE,
            entry.as_mut_ptr(),
            buffer as usize as *mut c_char,
            length,
        )
        .as_ref()
    }?;
    // SAFETY: the strings of the entry are in the buffer, and end with a zero.
    let bytes_of = |text: *mut c_char| unsafe { CStr::from_ptr(text) }.to_bytes().to_vec();
    Some(MountEntry {
        name: bytes_of(entry.mnt_fsname),
        dir: bytes_of(entry.mnt_dir),
        fstype: bytes_of(entry.mnt_type),
        options: bytes_of(entry.mnt_opts),
        dev: None,
    })
}

/// `sun.nio.fs.LinuxNativeDispatcher.endmntent(J)V`
pub(crate) fn endmntent(stream: i64) -> Result<()> {
    // SAFETY: `setmntent` opened the stream, and the JDK ends it once.
    unsafe { nix::libc::endmntent(stream as usize as *mut FILE) };
    Ok(())
}

/// `sun.nio.fs.LinuxNativeDispatcher.posix_fadvise(IJJI)I`
///
/// Tells the system how the program will read a part of a file, and gives the number of the error.
pub(crate) fn posix_fadvise(fd: i32, offset: i64, length: i64, advice: i32) -> Result<i32> {
    // SAFETY: the call takes numbers only.
    Ok(unsafe { nix::libc::posix_fadvise(fd, offset, length, advice) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;

    #[test]
    fn should_give_the_entries_of_a_table_of_mounts_one_by_one() {
        let directory = tempfile::tempdir().unwrap();
        let table = directory.path().join("mounts");
        std::fs::write(
            &table,
            "/dev/sda1 / ext4 rw,relatime 0 0\n/dev/sr0 /media/a\\040disk iso9660 ro 0 0\n",
        )
        .unwrap();
        let path = CString::new(table.as_os_str().as_bytes()).unwrap();
        let address_of = |text: &CStr| text.as_ptr() as usize as i64;
        let stream = setmntent0(address_of(&path), address_of(c"r")).unwrap();
        assert_ne!(stream, 0);

        let mut buffer = [0 as c_char; 1024];
        let address = buffer.as_mut_ptr() as usize as i64;
        let next = || next_entry(stream, address, buffer.len() as i32);
        let entry = |name: &str, dir: &str, fstype: &str, options: &str| MountEntry {
            name: name.into(),
            dir: dir.into(),
            fstype: fstype.into(),
            options: options.into(),
            dev: None,
        };
        assert_eq!(next(), Some(entry("/dev/sda1", "/", "ext4", "rw,relatime")));
        // the table writes a space in a name as `\040`
        let disk = entry("/dev/sr0", "/media/a disk", "iso9660", "ro");
        assert_eq!(next(), Some(disk));
        assert_eq!(next(), None);
        endmntent(stream).unwrap();
    }
}
