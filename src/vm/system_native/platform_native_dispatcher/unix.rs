use crate::vm::error::{Error, Result};
use crate::vm::exception::pending_helpers_unix::{
    set_pending_unix_exception, set_pending_unix_exception_with_errno,
};
use crate::vm::heap::heap::HEAP;
use crate::vm::helper::i64_to_vec;
use nix::errno::Errno;
use nix::fcntl::{open, OFlag};
use nix::libc::{c_char, fstatat, mode_t, rmdir, strerror_r};
use nix::sys::stat::{lstat, stat, FileStat, Mode};
use nix::unistd::{access, getcwd, mkdir, unlink, AccessFlags};
use realpath_ext::{realpath, RealpathFlags};
use std::ffi::{CStr, CString, OsString};
use std::mem::MaybeUninit;
use std::os::fd::IntoRawFd;
use std::os::unix::prelude::OsStringExt;
use std::path::Path;

/// `sun.nio.fs.UnixNativeDispatcher.getcwd()[B`
pub(crate) fn get_cwd() -> Result<i32> {
    let path = match getcwd() {
        Ok(path) => path,
        Err(errno) => {
            set_pending_unix_exception_with_errno(errno as i32)?;
            return Ok(0);
        }
    };

    let cwd = path
        .to_string_lossy()
        .chars()
        .map(|c| c as i32)
        .collect::<Vec<_>>();

    // Allocate the byte array in the heap and return its reference
    let array_ref = HEAP.create_array_with_values("[B", &cwd);

    Ok(array_ref)
}

/// `sun.nio.fs.UnixNativeDispatcher.init()I`
pub(crate) fn init() -> Result<i32> {
    Ok(0) // todo: return real capability flags
}

/// `sun.nio.fs.UnixNativeDispatcher.open0(JII)I`
pub(crate) fn open0(path_address: i64, flags: i32, mode: i32) -> Result<i32> {
    let path = unsafe { CStr::from_ptr(path_address as *const c_char) };
    let path = match path.to_str() {
        Ok(path) => path,
        Err(e) => {
            return Err(Error::new_native(&format!(
                "Failed to convert path to string: {}",
                e
            )))
        }
    };

    let fd = match open(
        path,
        OFlag::from_bits_truncate(flags),
        Mode::from_bits_truncate(mode as mode_t),
    ) {
        Ok(fd) => fd,
        Err(errno) => {
            set_pending_unix_exception_with_errno(errno as i32)?;
            return Ok(0);
        }
    };

    Ok(fd.into_raw_fd() as i32)
}

/// `sun.nio.fs.UnixNativeDispatcher.getlinelen(J)I`
///
/// Reads the next line of the stream `stream`, and gives its length, or -1 after the last one.
pub(crate) fn getlinelen(stream: i64) -> Result<i32> {
    let stream = stream as usize as *mut nix::libc::FILE;
    let (mut line, mut size) = (std::ptr::null_mut(), 0);
    // SAFETY: the JDK gives a stream that is open. The call makes the buffer for the line, which
    // is this function's to free.
    let (length, at_end) = unsafe {
        let length = Errno::result(nix::libc::getline(&mut line, &mut size, stream));
        nix::libc::free(line.cast());
        (length, nix::libc::feof(stream) != 0)
    };
    match length.and_then(|length| i32::try_from(length).map_err(|_| Errno::EOVERFLOW)) {
        Ok(length) => Ok(length),
        Err(_) if at_end => Ok(-1),
        Err(errno) => {
            set_pending_unix_exception_with_errno(errno as i32)?;
            Ok(-1)
        }
    }
}

/// `sun.nio.fs.UnixNativeDispatcher.access0(JI)I`
pub(crate) fn access0(path_ptr: i64, mode: i32) -> Result<i32> {
    let path = cstring_from_i64(path_ptr)?;

    let flags =
        AccessFlags::from_bits(mode).ok_or_else(|| Error::new_native("Invalid access mode"))?;

    match access(path.as_c_str(), flags) {
        Ok(_) => Ok(0),
        Err(e) => Ok(e as i32),
    }
}

/// `sun.nio.fs.UnixNativeDispatcher.stat0(JLsun/nio/fs/UnixFileAttributes;)I`
pub(crate) fn stat0(path_ptr: i64, attr_ref: i32) -> Result<i32> {
    let path = cstring_from_i64(path_ptr)?;

    match stat(path.as_c_str()) {
        Ok(stat) => {
            copy_stat_attributes(attr_ref, stat)?;
            Ok(0)
        }
        Err(e) => Ok(e as i32),
    }
}

/// `sun.nio.fs.UnixNativeDispatcher.lstat0(JLsun/nio/fs/UnixFileAttributes;)V`
pub(crate) fn lstat0(path_ptr: i64, attr_ref: i32) -> Result<()> {
    let path = cstring_from_i64(path_ptr)?;

    match lstat(path.as_c_str()) {
        Ok(stat) => {
            copy_stat_attributes(attr_ref, stat)?;
        }
        Err(errno) => {
            set_pending_unix_exception_with_errno(errno as i32)?;
            return Ok(());
        }
    }
    Ok(())
}

/// `sun.nio.fs.UnixNativeDispatcher.fstatat0(IJILsun/nio/fs/UnixFileAttributes;)I` (JDK 26+)
pub(crate) fn fstatat0(dfd: i32, path_ptr: i64, flag: i32, attr_ref: i32) -> Result<i32> {
    let path = cstring_from_i64(path_ptr)?;

    let mut stat = MaybeUninit::<FileStat>::uninit();
    // Safety: `path` is a valid NUL-terminated string and `stat` is a writable `struct stat`.
    if unsafe { fstatat(dfd, path.as_ptr(), stat.as_mut_ptr(), flag) } != 0 {
        return Ok(Errno::last_raw());
    }
    // Safety: `fstatat` succeeded, so it has fully initialized `stat`.
    copy_stat_attributes(attr_ref, unsafe { stat.assume_init() })?;
    Ok(0)
}

/// `sun.nio.fs.UnixNativeDispatcher.fstatat0(IJILsun/nio/fs/UnixFileAttributes;)V` (JDK 25)
pub(crate) fn fstatat0_throwing(dfd: i32, path_ptr: i64, flag: i32, attr_ref: i32) -> Result<()> {
    match fstatat0(dfd, path_ptr, flag, attr_ref)? {
        0 => Ok(()),
        errno => set_pending_unix_exception_with_errno(errno),
    }
}

/// `sun.nio.fs.UnixNativeDispatcher.mkdir0(JI)V`
pub(crate) fn mkdir0(path_ptr: i64, mode: i32) -> Result<()> {
    let path = cstring_from_i64(path_ptr)?;

    let mode = Mode::from_bits_truncate(mode as mode_t);
    match mkdir(path.as_c_str(), mode) {
        Ok(()) => (),
        Err(errno) => {
            set_pending_unix_exception_with_errno(errno as i32)?;
            return Ok(());
        }
    };
    Ok(())
}

/// `sun.nio.fs.UnixNativeDispatcher.unlink0(J)V`
pub(crate) fn unlink0(path_ptr: i64) -> Result<()> {
    let path = cstring_from_i64(path_ptr)?;

    match unlink(path.as_c_str()) {
        Ok(()) => (),
        Err(errno) => {
            set_pending_unix_exception_with_errno(errno as i32)?;
            return Ok(());
        }
    }
    Ok(())
}

/// `sun.nio.fs.UnixNativeDispatcher.rmdir0(J)V`
pub(crate) fn rmdir0(path_ptr: i64) -> Result<()> {
    let path = cstring_from_i64(path_ptr)?;
    let result = unsafe { rmdir(path.as_ptr()) };
    if result == -1 {
        set_pending_unix_exception()?;
    }

    Ok(())
}

/// `sun.nio.fs.UnixNativeDispatcher.opendir0(J)J`
///
/// Opens the directory at the path `path_ptr` to read its entries, and gives what the system
/// knows it by: the `DIR*` of `opendir`, as a number.
pub(crate) fn opendir0(path_ptr: i64) -> Result<i64> {
    let path = cstring_from_i64(path_ptr)?;
    // SAFETY: the path is a string that ends with a zero.
    let directory = unsafe { nix::libc::opendir(path.as_ptr()) };
    if directory.is_null() {
        set_pending_unix_exception()?;
    }
    Ok(directory as usize as i64)
}

/// `sun.nio.fs.UnixNativeDispatcher.fdopendir(I)J`
///
/// [`opendir0`] for a directory that is open already, as the file descriptor `dfd`.
pub(crate) fn fdopendir(dfd: i32) -> Result<i64> {
    // SAFETY: the system refuses a number that is no directory of the process.
    let directory = unsafe { nix::libc::fdopendir(dfd) };
    if directory.is_null() {
        set_pending_unix_exception()?;
    }
    Ok(directory as usize as i64)
}

/// `sun.nio.fs.UnixNativeDispatcher.readdir0(J)[B`
///
/// The name of the next entry of the directory `directory`, as the bytes the system has it
/// in, or null after the last one. The entries `.` and `..` are among them: the JDK leaves
/// them out.
pub(crate) fn readdir0(directory: i64) -> Result<i32> {
    match next_entry(directory as usize as *mut nix::libc::DIR) {
        Ok(Some(name)) => Ok(HEAP.create_byte_array(&name)),
        Ok(None) => Ok(0),
        Err(errno) => {
            set_pending_unix_exception_with_errno(errno)?;
            Ok(0)
        }
    }
}

/// The name of the next entry of `directory`, `None` after the last one, or the number of
/// the error of the system.
fn next_entry(directory: *mut nix::libc::DIR) -> std::result::Result<Option<Vec<u8>>, i32> {
    // the end of the directory and an error both give no entry: the error has a number
    Errno::clear();
    // SAFETY: a directory that `opendir0` gave and `closedir` has not taken yet.
    let entry = unsafe { nix::libc::readdir(directory) };
    if entry.is_null() {
        return match Errno::last_raw() {
            0 => Ok(None),
            errno => Err(errno),
        };
    }
    // SAFETY: the name of an entry is a string that ends with a zero, there until the next
    // call for the directory.
    let name = unsafe { CStr::from_ptr((*entry).d_name.as_ptr()) };
    Ok(Some(name.to_bytes().to_vec()))
}

/// `sun.nio.fs.UnixNativeDispatcher.closedir(J)V`
pub(crate) fn closedir(directory: i64) -> Result<()> {
    // SAFETY: as for `readdir0`. The JDK closes a directory once.
    let closed = unsafe { nix::libc::closedir(directory as usize as *mut nix::libc::DIR) };
    if closed == -1 && Errno::last() != Errno::EINTR {
        set_pending_unix_exception()?;
    }
    Ok(())
}

/// `sun.nio.fs.UnixNativeDispatcher.rewind(J)V`
///
/// Has the stream `stream`, a `FILE` and not a directory, give its lines from the first one again.
pub(crate) fn rewind(stream: i64) -> Result<()> {
    let stream = stream as usize as *mut nix::libc::FILE;
    // SAFETY: the JDK gives a stream that is open.
    let failed = unsafe {
        nix::libc::rewind(stream);
        nix::libc::ferror(stream) != 0
    };
    if failed {
        set_pending_unix_exception()?;
    }
    Ok(())
}

/// `sun.nio.fs.UnixNativeDispatcher.rename0(JJ)V`
///
/// Gives the file at the path `from_ptr` the path `to_ptr`, in place of a file that is there.
pub(crate) fn rename0(from_ptr: i64, to_ptr: i64) -> Result<()> {
    let (from, to) = (cstring_from_i64(from_ptr)?, cstring_from_i64(to_ptr)?);
    // SAFETY: the two paths are strings that end with a zero.
    throw_unless_done(unsafe { nix::libc::rename(from.as_ptr(), to.as_ptr()) })
}

/// `sun.nio.fs.UnixNativeDispatcher.link0(JJ)V`
///
/// Gives the file at the path `existing_ptr` one more name, the path `new_ptr`.
pub(crate) fn link0(existing_ptr: i64, new_ptr: i64) -> Result<()> {
    let (existing, new) = (cstring_from_i64(existing_ptr)?, cstring_from_i64(new_ptr)?);
    // SAFETY: the two paths are strings that end with a zero.
    throw_unless_done(unsafe { nix::libc::link(existing.as_ptr(), new.as_ptr()) })
}

/// `sun.nio.fs.UnixNativeDispatcher.symlink0(JJ)V`
///
/// Makes a symbolic link at the path `link_ptr` that names `target_ptr`.
pub(crate) fn symlink0(target_ptr: i64, link_ptr: i64) -> Result<()> {
    let (target, link) = (cstring_from_i64(target_ptr)?, cstring_from_i64(link_ptr)?);
    // SAFETY: the two paths are strings that end with a zero.
    throw_unless_done(unsafe { nix::libc::symlink(target.as_ptr(), link.as_ptr()) })
}

/// `sun.nio.fs.UnixNativeDispatcher.readlink0(J)[B`
///
/// What the symbolic link at the path `path_ptr` names, as the bytes the system has it in.
pub(crate) fn readlink0(path_ptr: i64) -> Result<i32> {
    let path = cstring_from_i64(path_ptr)?;
    match nix::fcntl::readlink(path.as_c_str()) {
        Ok(target) => Ok(HEAP.create_byte_array(&target.into_vec())),
        Err(errno) => {
            set_pending_unix_exception_with_errno(errno as i32)?;
            Ok(0)
        }
    }
}

/// Throws the `UnixException` of the last error of the system if a call of it returned -1.
fn throw_unless_done(returned: nix::libc::c_int) -> Result<()> {
    if returned == -1 {
        set_pending_unix_exception()?;
    }
    Ok(())
}

fn cstring_from_i64(ptr_value: i64) -> Result<CString> {
    let c_str_ptr = ptr_value as *const c_char;
    if c_str_ptr.is_null() {
        return Err(Error::new_native("Null pointer"));
    }
    unsafe { Ok(CStr::from_ptr(c_str_ptr).to_owned()) }
}

fn copy_stat_attributes(attr_ref: i32, stat: FileStat) -> Result<()> {
    let name = "sun/nio/fs/UnixFileAttributes";
    HEAP.set_object_field_value(attr_ref, name, "st_mode", vec![stat.st_mode as i32])?;
    HEAP.set_object_field_value(attr_ref, name, "st_ino", i64_to_vec(stat.st_ino as i64))?;
    HEAP.set_object_field_value(attr_ref, name, "st_dev", i64_to_vec(stat.st_dev as i64))?;
    HEAP.set_object_field_value(attr_ref, name, "st_rdev", i64_to_vec(stat.st_rdev as i64))?;
    HEAP.set_object_field_value(attr_ref, name, "st_nlink", vec![stat.st_nlink as i32])?;
    HEAP.set_object_field_value(attr_ref, name, "st_uid", vec![stat.st_uid as i32])?;
    HEAP.set_object_field_value(attr_ref, name, "st_gid", vec![stat.st_gid as i32])?;
    HEAP.set_object_field_value(attr_ref, name, "st_size", i64_to_vec(stat.st_size))?;
    HEAP.set_object_field_value(attr_ref, name, "st_atime_sec", i64_to_vec(stat.st_atime))?;
    HEAP.set_object_field_value(attr_ref, name, "st_mtime_sec", i64_to_vec(stat.st_mtime))?;
    HEAP.set_object_field_value(attr_ref, name, "st_ctime_sec", i64_to_vec(stat.st_ctime))?;
    HEAP.set_object_field_value(
        attr_ref,
        name,
        "st_atime_nsec",
        i64_to_vec(stat.st_atime_nsec),
    )?;
    HEAP.set_object_field_value(
        attr_ref,
        name,
        "st_mtime_nsec",
        i64_to_vec(stat.st_mtime_nsec),
    )?;
    HEAP.set_object_field_value(
        attr_ref,
        name,
        "st_ctime_nsec",
        i64_to_vec(stat.st_ctime_nsec),
    )
}

/// `sun.nio.fs.UnixNativeDispatcher.statvfs0(JLsun/nio/fs/UnixFileStoreAttributes;)V`
///
/// The size of a block of a file system, and how many blocks it has: all of them, the free ones
/// and those that a program can use. Like the JDK, it uses `statfs` on macOS, where `statvfs` has
/// 32-bit block counts.
pub(crate) fn statvfs0(path_ptr: i64, attr_ref: i32) -> Result<()> {
    let path = cstring_from_i64(path_ptr)?;
    let numbers = loop {
        #[cfg(target_os = "macos")]
        let numbers = nix::sys::statfs::statfs(path.as_c_str()).map(|stat| {
            [
                stat.block_size() as i64,
                stat.blocks() as i64,
                stat.blocks_free() as i64,
                stat.blocks_available() as i64,
            ]
        });
        #[cfg(not(target_os = "macos"))]
        let numbers = nix::sys::statvfs::statvfs(path.as_c_str()).map(|stat| {
            [
                stat.fragment_size() as i64,
                stat.blocks() as i64,
                stat.blocks_free() as i64,
                stat.blocks_available() as i64,
            ]
        });
        match numbers {
            Ok(numbers) => break numbers,
            Err(Errno::EINTR) => continue,
            Err(errno) => return set_pending_unix_exception_with_errno(errno as i32),
        }
    };
    let name = "sun/nio/fs/UnixFileStoreAttributes";
    for (field, number) in ["f_frsize", "f_blocks", "f_bfree", "f_bavail"]
        .into_iter()
        .zip(numbers)
    {
        HEAP.set_object_field_value(attr_ref, name, field, i64_to_vec(number))?;
    }
    Ok(())
}

/// `sun.nio.fs.UnixNativeDispatcher.realpath0(J)[B`
pub(crate) fn realpath0(path_ptr: i64) -> Result<i32> {
    let path = cstring_from_i64(path_ptr)?;
    let path = OsString::from_vec(path.into_bytes());
    let result_path = realpath(Path::new(&path), RealpathFlags::empty());
    let result_path = match result_path {
        Ok(p) => p,
        Err(errno) => {
            let errno = errno
                .raw_os_error()
                .ok_or_else(|| Error::new_native("Failed to get errno from realpath error"))?;
            set_pending_unix_exception_with_errno(errno)?;
            return Ok(0);
        }
    };

    let path_bytes = result_path
        .to_string_lossy()
        .chars()
        .map(|c| c as i32)
        .collect::<Vec<_>>();

    // Allocate the byte array in the heap and return its reference
    let array_ref = HEAP.create_array_with_values("[B", &path_bytes);

    Ok(array_ref)
}

/// `sun.nio.fs.UnixNativeDispatcher.strerror(I)[B`
///
/// The message `UnixException` reports for `errnum`, e.g. `Not a directory`.
pub(crate) fn strerror(errnum: i32) -> Result<i32> {
    let mut buf = [0 as c_char; 1024];
    // Safety: `buf` is writable for its whole length, which is passed along.
    if unsafe { strerror_r(errnum, buf.as_mut_ptr(), buf.len()) } != 0 {
        return Err(Error::new_native(&format!(
            "strerror_r failed for errno {errnum}"
        )));
    }
    // Safety: on success `strerror_r` has written a NUL-terminated string into `buf`.
    let message = unsafe { CStr::from_ptr(buf.as_ptr()) };
    let bytes = message
        .to_bytes()
        .iter()
        .map(|&b| b as i8 as i32)
        .collect::<Vec<_>>();

    Ok(HEAP.create_array_with_values("[B", &bytes))
}

#[cfg(test)]
mod directory_tests {
    use super::*;

    #[test]
    fn should_give_the_entries_of_a_directory_one_by_one() {
        let directory = tempfile::tempdir().unwrap();
        for name in ["first.txt", "second", "third.dat"] {
            std::fs::write(directory.path().join(name), b"x").unwrap();
        }
        let path = CString::new(directory.path().as_os_str().as_encoded_bytes()).unwrap();
        // SAFETY: the path is a string that ends with a zero.
        let opened = unsafe { nix::libc::opendir(path.as_ptr()) };
        assert!(!opened.is_null());

        let entries = |opened| {
            let mut names = Vec::new();
            while let Some(name) = next_entry(opened).unwrap() {
                names.push(String::from_utf8(name).unwrap());
            }
            names.sort();
            names
        };
        // the directory itself and the one above it are among the entries
        let expected = [".", "..", "first.txt", "second", "third.dat"];
        assert_eq!(entries(opened), expected);
        // after the last entry there is none, and no error
        assert_eq!(next_entry(opened), Ok(None));
        // SAFETY: the directory that was opened above, closed once.
        assert_eq!(unsafe { nix::libc::closedir(opened) }, 0);
    }
}

#[cfg(test)]
mod move_and_link_tests {
    use super::*;
    use std::os::unix::ffi::OsStrExt;

    /// The path as a native gets it: the address of a string that ends with a zero.
    fn address_of(path: &CString) -> i64 {
        path.as_ptr() as usize as i64
    }

    #[test]
    fn should_give_a_file_another_name_one_more_name_and_a_symbolic_link() {
        let directory = tempfile::tempdir().unwrap();
        let at = |name: &str| directory.path().join(name);
        let c_path = |name: &str| CString::new(at(name).as_os_str().as_bytes()).unwrap();
        std::fs::write(at("first.txt"), b"content").unwrap();

        // another name: the file is at the new path, and at the old one no more
        let (first, moved) = (c_path("first.txt"), c_path("moved.txt"));
        rename0(address_of(&first), address_of(&moved)).unwrap();
        assert!(!at("first.txt").exists());
        assert_eq!(std::fs::read(at("moved.txt")).unwrap(), b"content");

        // one more name: both paths are the one file
        let twin = c_path("twin.txt");
        link0(address_of(&moved), address_of(&twin)).unwrap();
        std::fs::write(at("moved.txt"), b"changed").unwrap();
        assert_eq!(std::fs::read(at("twin.txt")).unwrap(), b"changed");

        // a symbolic link, which names what it was given, as it was given
        let (target, pointer) = (CString::new("twin.txt").unwrap(), c_path("pointer"));
        symlink0(address_of(&target), address_of(&pointer)).unwrap();
        assert!(at("pointer").is_symlink());
        assert_eq!(
            std::fs::read_link(at("pointer")).unwrap(),
            Path::new("twin.txt")
        );
        assert_eq!(std::fs::read(at("pointer")).unwrap(), b"changed");
    }

    #[test]
    fn should_give_the_length_of_each_line_of_a_stream() {
        let mut file = tempfile::NamedTempFile::new().unwrap();
        std::io::Write::write_all(&mut file, b"one\n\nlast").unwrap();
        let path = CString::new(file.path().as_os_str().as_bytes()).unwrap();
        // SAFETY: the two strings end with a zero.
        let stream = unsafe { nix::libc::fopen(path.as_ptr(), c"r".as_ptr()) };
        assert!(!stream.is_null());
        let next = || getlinelen(stream as usize as i64).unwrap();
        assert_eq!([next(), next(), next(), next()], [4, 1, 4, -1]);
        // from the first one again
        rewind(stream as usize as i64).unwrap();
        assert_eq!([next(), next(), next(), next()], [4, 1, 4, -1]);
        // SAFETY: the stream that was opened above, closed once.
        unsafe { nix::libc::fclose(stream) };
    }
}
