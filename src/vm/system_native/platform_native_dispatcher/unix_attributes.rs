//! The natives of `sun.nio.fs.UnixNativeDispatcher` that read and change what the system knows
//! about a file: its attributes, its owner, its times and its extended attributes. They do what
//! `UnixNativeDispatcher.c` of the JDK does.

use super::unix::{cstring_from_i64, restarted, throw_if_failed, value_or_throw};
use crate::vm::error::Result;
use crate::vm::exception::pending_helpers_unix::set_pending_unix_exception_with_errno;
use crate::vm::heap::heap::HEAP;
use crate::vm::helper::i64_to_vec;
use nix::errno::Errno;
use nix::libc::{self, c_char, c_int, c_void, gid_t, mode_t, size_t, timespec, uid_t};
use std::ffi::CStr;
use std::mem::MaybeUninit;

/// A time as the system has it: seconds, and the nanoseconds after them.
type Time = (i64, i64);

/// What the system knows about a file.
#[derive(Debug, PartialEq)]
struct FileAttributes {
    mode: i32,
    ino: i64,
    dev: i64,
    rdev: i64,
    nlink: i32,
    uid: i32,
    gid: i32,
    size: i64,
    access: Time,
    modification: Time,
    change: Time,
    /// When the file was made, if the file system keeps that.
    birth: Option<Time>,
}

impl FileAttributes {
    /// The attributes of the file at `path`, which is relative to the open directory `dfd`.
    fn of_path(dfd: c_int, path: &CStr, flags: c_int) -> nix::Result<Self> {
        #[cfg(target_os = "linux")]
        return Self::by_statx(dfd, path, flags);
        #[cfg(not(target_os = "linux"))]
        {
            let mut stat = MaybeUninit::<libc::stat>::uninit();
            // SAFETY: the path ends with a zero, and `stat` has the size that the call writes.
            restarted(|| unsafe { libc::fstatat(dfd, path.as_ptr(), stat.as_mut_ptr(), flags) })?;
            // SAFETY: the call succeeded, so it wrote the whole of `stat`.
            Ok(Self::from(unsafe { stat.assume_init() }))
        }
    }

    /// The attributes of the open file `fd`.
    fn of_descriptor(fd: c_int) -> nix::Result<Self> {
        #[cfg(target_os = "linux")]
        return Self::by_statx(fd, c"", libc::AT_EMPTY_PATH);
        #[cfg(not(target_os = "linux"))]
        {
            let mut stat = MaybeUninit::<libc::stat>::uninit();
            // SAFETY: `stat` has the size that the call writes.
            restarted(|| unsafe { libc::fstat(fd, stat.as_mut_ptr()) })?;
            // SAFETY: the call succeeded, so it wrote the whole of `stat`.
            Ok(Self::from(unsafe { stat.assume_init() }))
        }
    }

    /// On Linux only `statx` tells when a file was made.
    #[cfg(target_os = "linux")]
    fn by_statx(dfd: c_int, path: &CStr, flags: c_int) -> nix::Result<Self> {
        let flags = flags | libc::AT_STATX_SYNC_AS_STAT;
        let mask = libc::STATX_BASIC_STATS | libc::STATX_BTIME;
        let mut stat = MaybeUninit::<libc::statx>::uninit();
        // SAFETY: the path ends with a zero, and `stat` has the size that the call writes.
        restarted(|| unsafe { libc::statx(dfd, path.as_ptr(), flags, mask, stat.as_mut_ptr()) })?;
        // SAFETY: the call succeeded, so it wrote the whole of `stat`.
        let stat = unsafe { stat.assume_init() };
        let time = |time: libc::statx_timestamp| (time.tv_sec, time.tv_nsec as i64);
        Ok(Self {
            mode: stat.stx_mode as i32,
            ino: stat.stx_ino as i64,
            dev: libc::makedev(stat.stx_dev_major, stat.stx_dev_minor) as i64,
            rdev: libc::makedev(stat.stx_rdev_major, stat.stx_rdev_minor) as i64,
            nlink: stat.stx_nlink as i32,
            uid: stat.stx_uid as i32,
            gid: stat.stx_gid as i32,
            size: stat.stx_size as i64,
            access: time(stat.stx_atime),
            modification: time(stat.stx_mtime),
            change: time(stat.stx_ctime),
            birth: (stat.stx_mask & libc::STATX_BTIME != 0).then(|| time(stat.stx_btime)),
        })
    }

    /// Writes the attributes into the `sun.nio.fs.UnixFileAttributes` that `attr_ref` refers to.
    fn copy_to(&self, attr_ref: i32) -> Result<()> {
        let name = "sun/nio/fs/UnixFileAttributes";
        let (birth_sec, birth_nsec) = self.birth.unwrap_or_default();
        for (field, value) in [
            ("st_mode", self.mode),
            ("st_nlink", self.nlink),
            ("st_uid", self.uid),
            ("st_gid", self.gid),
            ("birthtime_available", self.birth.is_some() as i32),
        ] {
            HEAP.set_object_field_value(attr_ref, name, field, vec![value])?;
        }
        for (field, value) in [
            ("st_ino", self.ino),
            ("st_dev", self.dev),
            ("st_rdev", self.rdev),
            ("st_size", self.size),
            ("st_atime_sec", self.access.0),
            ("st_atime_nsec", self.access.1),
            ("st_mtime_sec", self.modification.0),
            ("st_mtime_nsec", self.modification.1),
            ("st_ctime_sec", self.change.0),
            ("st_ctime_nsec", self.change.1),
            ("st_birthtime_sec", birth_sec),
            ("st_birthtime_nsec", birth_nsec),
        ] {
            HEAP.set_object_field_value(attr_ref, name, field, i64_to_vec(value))?;
        }
        Ok(())
    }
}

#[cfg(not(target_os = "linux"))]
impl From<libc::stat> for FileAttributes {
    fn from(stat: libc::stat) -> Self {
        Self {
            mode: stat.st_mode as i32,
            ino: stat.st_ino as i64,
            dev: stat.st_dev as i64,
            rdev: stat.st_rdev as i64,
            nlink: stat.st_nlink as i32,
            uid: stat.st_uid as i32,
            gid: stat.st_gid as i32,
            size: stat.st_size,
            access: (stat.st_atime, stat.st_atime_nsec),
            modification: (stat.st_mtime, stat.st_mtime_nsec),
            change: (stat.st_ctime, stat.st_ctime_nsec),
            // the JDK takes the seconds only
            birth: Some((stat.st_birthtime, 0)),
        }
    }
}

/// `sun.nio.fs.UnixNativeDispatcher.stat0(JLsun/nio/fs/UnixFileAttributes;)I`
pub(crate) fn stat0(path_ptr: i64, attr_ref: i32) -> Result<i32> {
    fstatat0(libc::AT_FDCWD, path_ptr, 0, attr_ref)
}

/// `sun.nio.fs.UnixNativeDispatcher.lstat0(JLsun/nio/fs/UnixFileAttributes;)V`
pub(crate) fn lstat0(path_ptr: i64, attr_ref: i32) -> Result<()> {
    fstatat0_throwing(
        libc::AT_FDCWD,
        path_ptr,
        libc::AT_SYMLINK_NOFOLLOW,
        attr_ref,
    )
}

/// `sun.nio.fs.UnixNativeDispatcher.fstat0(ILsun/nio/fs/UnixFileAttributes;)V`
pub(crate) fn fstat0(fd: i32, attr_ref: i32) -> Result<()> {
    match FileAttributes::of_descriptor(fd) {
        Ok(attributes) => attributes.copy_to(attr_ref),
        Err(errno) => set_pending_unix_exception_with_errno(errno as i32),
    }
}

/// `sun.nio.fs.UnixNativeDispatcher.fstatat0(IJILsun/nio/fs/UnixFileAttributes;)I` (JDK 26+)
pub(crate) fn fstatat0(dfd: i32, path_ptr: i64, flag: i32, attr_ref: i32) -> Result<i32> {
    let path = cstring_from_i64(path_ptr)?;
    match FileAttributes::of_path(dfd, &path, flag) {
        Ok(attributes) => attributes.copy_to(attr_ref).map(|()| 0),
        Err(errno) => Ok(errno as i32),
    }
}

/// `sun.nio.fs.UnixNativeDispatcher.fstatat0(IJILsun/nio/fs/UnixFileAttributes;)V` (JDK 25)
pub(crate) fn fstatat0_throwing(dfd: i32, path_ptr: i64, flag: i32, attr_ref: i32) -> Result<()> {
    match fstatat0(dfd, path_ptr, flag, attr_ref)? {
        0 => Ok(()),
        errno => set_pending_unix_exception_with_errno(errno),
    }
}

/// `sun.nio.fs.UnixNativeDispatcher.chown0(JII)V`
pub(crate) fn chown0(path_ptr: i64, uid: i32, gid: i32) -> Result<()> {
    let path = cstring_from_i64(path_ptr)?;
    // SAFETY: the path is a string that ends with a zero.
    throw_if_failed(restarted(|| unsafe {
        libc::chown(path.as_ptr(), uid as uid_t, gid as gid_t)
    }))
}

/// `sun.nio.fs.UnixNativeDispatcher.lchown0(JII)V`
pub(crate) fn lchown0(path_ptr: i64, uid: i32, gid: i32) -> Result<()> {
    let path = cstring_from_i64(path_ptr)?;
    // SAFETY: the path is a string that ends with a zero.
    throw_if_failed(restarted(|| unsafe {
        libc::lchown(path.as_ptr(), uid as uid_t, gid as gid_t)
    }))
}

/// `sun.nio.fs.UnixNativeDispatcher.fchown0(III)V`
pub(crate) fn fchown0(fd: i32, uid: i32, gid: i32) -> Result<()> {
    // SAFETY: the call takes numbers only.
    throw_if_failed(restarted(|| unsafe {
        libc::fchown(fd, uid as uid_t, gid as gid_t)
    }))
}

/// `sun.nio.fs.UnixNativeDispatcher.chmod0(JI)V`
pub(crate) fn chmod0(path_ptr: i64, mode: i32) -> Result<()> {
    let path = cstring_from_i64(path_ptr)?;
    // SAFETY: the path is a string that ends with a zero.
    throw_if_failed(restarted(|| unsafe {
        libc::chmod(path.as_ptr(), mode as mode_t)
    }))
}

/// `sun.nio.fs.UnixNativeDispatcher.fchmod0(II)V`
pub(crate) fn fchmod0(fd: i32, mode: i32) -> Result<()> {
    // SAFETY: the call takes numbers only.
    throw_if_failed(restarted(|| unsafe { libc::fchmod(fd, mode as mode_t) }))
}

/// `sun.nio.fs.UnixNativeDispatcher.fchmodat0(IJII)V`
pub(crate) fn fchmodat0(dfd: i32, path_ptr: i64, mode: i32, flag: i32) -> Result<()> {
    let path = cstring_from_i64(path_ptr)?;
    // SAFETY: the path is a string that ends with a zero.
    throw_if_failed(restarted(|| unsafe {
        libc::fchmodat(dfd, path.as_ptr(), mode as mode_t, flag)
    }))
}

/// `sun.nio.fs.UnixNativeDispatcher.fchmodatNoFollowSupported0()Z` (JDK 25-26)
///
/// Whether `fchmodat` can change the mode of a symbolic link itself. Linux refuses that.
pub(crate) fn fchmodat_no_follow_supported0() -> Result<bool> {
    Ok(!cfg!(target_os = "linux"))
}

/// The time that is `nanoseconds` after the start of 1970, rounded towards it as the JDK does.
pub(super) fn timespec_of(nanoseconds: i64) -> timespec {
    timespec {
        tv_sec: nanoseconds / 1_000_000_000,
        tv_nsec: nanoseconds % 1_000_000_000,
    }
}

/// `sun.nio.fs.UnixNativeDispatcher.futimens0(IJJ)V`
///
/// Sets the times of the last access and of the last change of an open file, in nanoseconds.
pub(crate) fn futimens0(fd: i32, access: i64, modification: i64) -> Result<()> {
    let times = [timespec_of(access), timespec_of(modification)];
    // SAFETY: the call reads two times.
    throw_if_failed(restarted(|| unsafe { libc::futimens(fd, times.as_ptr()) }))
}

/// `sun.nio.fs.UnixNativeDispatcher.utimensat0(IJJJI)V`
///
/// [`futimens0`] for a file at a path, which is relative to the open directory `dfd`.
pub(crate) fn utimensat0(
    dfd: i32,
    path_ptr: i64,
    access: i64,
    modification: i64,
    flags: i32,
) -> Result<()> {
    let path = cstring_from_i64(path_ptr)?;
    let times = [timespec_of(access), timespec_of(modification)];
    // SAFETY: the path is a string that ends with a zero, and the call reads two times.
    throw_if_failed(restarted(|| unsafe {
        libc::utimensat(dfd, path.as_ptr(), times.as_ptr(), flags)
    }))
}

/// Finds an entry in the table of users or of groups. `look_up` makes one call of the system for
/// it with a buffer, and gives the number of its error and what to keep of the entry, if there is
/// one. The buffer gets larger until the entry has room in it.
fn entry_of_table<T>(
    size_name: c_int,
    mut look_up: impl FnMut(&mut [c_char]) -> (c_int, Option<T>),
) -> (c_int, Option<T>) {
    // SAFETY: the call takes a number only.
    let size = unsafe { libc::sysconf(size_name) };
    let mut buffer = vec![0 as c_char; if size > 0 { size as usize } else { 1024 }];
    loop {
        match look_up(&mut buffer) {
            (libc::EINTR, _) => continue,
            (libc::ERANGE, _) => buffer = vec![0; buffer.len() * 2],
            found => return found,
        }
    }
}

/// The name of a user or of a group as a `byte[]`, or the exception for one that is not there or
/// has no name.
fn name_or_throw((errno, name): (c_int, Option<Vec<u8>>)) -> Result<i32> {
    match name {
        Some(name) if !name.is_empty() => Ok(HEAP.create_byte_array(&name)),
        _ => {
            let errno = if errno == 0 { libc::ENOENT } else { errno };
            set_pending_unix_exception_with_errno(errno)?;
            Ok(0)
        }
    }
}

/// The number of a user or of a group, or -1 for one that is not there.
fn id_or_throw((errno, id): (c_int, Option<i32>)) -> Result<i32> {
    match (errno, id) {
        (0, Some(id)) => return Ok(id),
        // the systems do not agree about the error for a name that is not there
        (0 | libc::ENOENT | libc::ESRCH | libc::EBADF | libc::EPERM, _) => {}
        _ => set_pending_unix_exception_with_errno(errno)?,
    }
    Ok(-1)
}

/// The bytes of the name of an entry.
fn bytes_of(name: *const c_char) -> Vec<u8> {
    if name.is_null() {
        return vec![];
    }
    // SAFETY: the name is a string that ends with a zero, in the buffer of the call.
    unsafe { CStr::from_ptr(name) }.to_bytes().to_vec()
}

fn name_of_user(uid: i32) -> (c_int, Option<Vec<u8>>) {
    entry_of_table(libc::_SC_GETPW_R_SIZE_MAX, |buffer| {
        let mut entry = MaybeUninit::<libc::passwd>::uninit();
        let mut found = std::ptr::null_mut();
        // SAFETY: the buffer has the length that the call gets.
        let errno = unsafe {
            libc::getpwuid_r(
                uid as uid_t,
                entry.as_mut_ptr(),
                buffer.as_mut_ptr(),
                buffer.len(),
                &mut found,
            )
        };
        // SAFETY: what was found is `entry`, which the call filled in.
        let name = unsafe { found.as_ref() }.map(|entry| bytes_of(entry.pw_name));
        (errno, name)
    })
}

fn name_of_group(gid: i32) -> (c_int, Option<Vec<u8>>) {
    entry_of_table(libc::_SC_GETGR_R_SIZE_MAX, |buffer| {
        let mut entry = MaybeUninit::<libc::group>::uninit();
        let mut found = std::ptr::null_mut();
        // SAFETY: the buffer has the length that the call gets.
        let errno = unsafe {
            libc::getgrgid_r(
                gid as gid_t,
                entry.as_mut_ptr(),
                buffer.as_mut_ptr(),
                buffer.len(),
                &mut found,
            )
        };
        // SAFETY: what was found is `entry`, which the call filled in.
        let name = unsafe { found.as_ref() }.map(|entry| bytes_of(entry.gr_name));
        (errno, name)
    })
}

fn id_of_user(name: &CStr) -> (c_int, Option<i32>) {
    entry_of_table(libc::_SC_GETPW_R_SIZE_MAX, |buffer| {
        let mut entry = MaybeUninit::<libc::passwd>::uninit();
        let mut found = std::ptr::null_mut();
        // SAFETY: the name ends with a zero, and the buffer has the length that the call gets.
        let errno = unsafe {
            libc::getpwnam_r(
                name.as_ptr(),
                entry.as_mut_ptr(),
                buffer.as_mut_ptr(),
                buffer.len(),
                &mut found,
            )
        };
        // SAFETY: what was found is `entry`, which the call filled in.
        (
            errno,
            unsafe { found.as_ref() }.map(|entry| entry.pw_uid as i32),
        )
    })
}

fn id_of_group(name: &CStr) -> (c_int, Option<i32>) {
    entry_of_table(libc::_SC_GETGR_R_SIZE_MAX, |buffer| {
        let mut entry = MaybeUninit::<libc::group>::uninit();
        let mut found = std::ptr::null_mut();
        // SAFETY: the name ends with a zero, and the buffer has the length that the call gets.
        let errno = unsafe {
            libc::getgrnam_r(
                name.as_ptr(),
                entry.as_mut_ptr(),
                buffer.as_mut_ptr(),
                buffer.len(),
                &mut found,
            )
        };
        // SAFETY: what was found is `entry`, which the call filled in.
        (
            errno,
            unsafe { found.as_ref() }.map(|entry| entry.gr_gid as i32),
        )
    })
}

/// `sun.nio.fs.UnixNativeDispatcher.getpwuid(I)[B`
pub(crate) fn getpwuid(uid: i32) -> Result<i32> {
    name_or_throw(name_of_user(uid))
}

/// `sun.nio.fs.UnixNativeDispatcher.getgrgid(I)[B`
pub(crate) fn getgrgid(gid: i32) -> Result<i32> {
    name_or_throw(name_of_group(gid))
}

/// `sun.nio.fs.UnixNativeDispatcher.getpwnam0(J)I`
pub(crate) fn getpwnam0(name_ptr: i64) -> Result<i32> {
    id_or_throw(id_of_user(&cstring_from_i64(name_ptr)?))
}

/// `sun.nio.fs.UnixNativeDispatcher.getgrnam0(J)I`
pub(crate) fn getgrnam0(name_ptr: i64) -> Result<i32> {
    id_or_throw(id_of_group(&cstring_from_i64(name_ptr)?))
}

/// `sun.nio.fs.UnixNativeDispatcher.fgetxattr0(IJJI)I`
///
/// Reads the extended attribute with the name at `name_ptr` into the `size` bytes at `value`.
/// With no bytes it only tells the size of the attribute.
pub(crate) fn fgetxattr0(fd: i32, name_ptr: i64, value: i64, size: i32) -> Result<i32> {
    let name = cstring_from_i64(name_ptr)?;
    let (value, size) = (value as usize as *mut c_void, size as size_t);
    // SAFETY: the name ends with a zero, and the JDK gives a buffer of this size.
    #[cfg(target_os = "macos")]
    let read = unsafe { libc::fgetxattr(fd, name.as_ptr(), value, size, 0, 0) };
    // SAFETY: as above.
    #[cfg(not(target_os = "macos"))]
    let read = unsafe { libc::fgetxattr(fd, name.as_ptr(), value, size) };
    value_or_throw(Errno::result(read).map(|read| read as i32), -1)
}

/// `sun.nio.fs.UnixNativeDispatcher.fsetxattr0(IJJI)V`
pub(crate) fn fsetxattr0(fd: i32, name_ptr: i64, value: i64, size: i32) -> Result<()> {
    let name = cstring_from_i64(name_ptr)?;
    let (value, size) = (value as usize as *const c_void, size as size_t);
    // SAFETY: the name ends with a zero, and the JDK gives a buffer of this size.
    #[cfg(target_os = "macos")]
    let done = unsafe { libc::fsetxattr(fd, name.as_ptr(), value, size, 0, 0) };
    // SAFETY: as above.
    #[cfg(not(target_os = "macos"))]
    let done = unsafe { libc::fsetxattr(fd, name.as_ptr(), value, size, 0) };
    throw_if_failed(Errno::result(done))
}

/// `sun.nio.fs.UnixNativeDispatcher.fremovexattr0(IJ)V`
pub(crate) fn fremovexattr0(fd: i32, name_ptr: i64) -> Result<()> {
    let name = cstring_from_i64(name_ptr)?;
    // SAFETY: the name is a string that ends with a zero.
    #[cfg(target_os = "macos")]
    let done = unsafe { libc::fremovexattr(fd, name.as_ptr(), 0) };
    // SAFETY: as above.
    #[cfg(not(target_os = "macos"))]
    let done = unsafe { libc::fremovexattr(fd, name.as_ptr()) };
    throw_if_failed(Errno::result(done))
}

/// `sun.nio.fs.UnixNativeDispatcher.flistxattr(IJI)I`
///
/// Writes the names of the extended attributes, each with a zero after it, into the `size` bytes
/// at `list`, and gives the number of bytes.
pub(crate) fn flistxattr(fd: i32, list: i64, size: i32) -> Result<i32> {
    let (list, size) = (list as usize as *mut c_char, size as size_t);
    // SAFETY: the JDK gives a buffer of this size.
    #[cfg(target_os = "macos")]
    let read = unsafe { libc::flistxattr(fd, list, size, 0) };
    // SAFETY: as above.
    #[cfg(not(target_os = "macos"))]
    let read = unsafe { libc::flistxattr(fd, list, size) };
    value_or_throw(Errno::result(read).map(|read| read as i32), -1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::CString;
    use std::os::fd::AsRawFd;
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::MetadataExt;
    use std::path::Path;

    fn c_path(path: &Path) -> CString {
        CString::new(path.as_os_str().as_bytes()).unwrap()
    }

    fn address_of(text: &CStr) -> i64 {
        text.as_ptr() as usize as i64
    }

    #[test]
    fn should_give_the_attributes_of_a_file_of_its_link_and_of_its_descriptor() {
        let directory = tempfile::tempdir().unwrap();
        let (file, link) = (directory.path().join("file"), directory.path().join("link"));
        std::fs::write(&file, b"content").unwrap();
        std::os::unix::fs::symlink("file", &link).unwrap();
        let of =
            |path: &Path, flags| FileAttributes::of_path(libc::AT_FDCWD, &c_path(path), flags);

        let attributes = of(&file, 0).unwrap();
        let metadata = std::fs::metadata(&file).unwrap();
        assert_eq!(attributes.size, 7);
        assert_eq!(attributes.mode, metadata.mode() as i32);
        assert_eq!(attributes.ino, metadata.ino() as i64);
        assert_eq!(attributes.dev, metadata.dev() as i64);
        assert_eq!(attributes.uid, metadata.uid() as i32);
        assert_eq!(attributes.modification.0, metadata.mtime());
        assert_eq!(attributes.modification.1, metadata.mtime_nsec());

        assert_eq!(of(&link, 0).unwrap(), attributes);
        let of_link = of(&link, libc::AT_SYMLINK_NOFOLLOW).unwrap();
        assert_eq!(
            of_link.mode & libc::S_IFMT as i32,
            libc::S_IFLNK as i32,
            "the link itself"
        );

        let opened = std::fs::File::open(&file).unwrap();
        let of_descriptor = FileAttributes::of_descriptor(opened.as_raw_fd()).unwrap();
        assert_eq!(of_descriptor, attributes);

        let missing = of(&directory.path().join("missing"), 0);
        assert_eq!(missing, Err(Errno::ENOENT));
    }

    #[test]
    fn should_set_the_times_and_the_mode_of_a_file() {
        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join("file");
        std::fs::write(&file, b"").unwrap();
        let path = c_path(&file);
        let times = || {
            let found = FileAttributes::of_path(libc::AT_FDCWD, &path, 0).unwrap();
            (found.access, found.modification)
        };

        let (access, modification) = (1_000_000_001_002_003_004, 1_100_000_000_000_005_000);
        utimensat0(libc::AT_FDCWD, address_of(&path), access, modification, 0).unwrap();
        assert_eq!(
            times(),
            ((1_000_000_001, 2_003_004), (1_100_000_000, 5_000))
        );

        let opened = std::fs::File::open(&file).unwrap();
        futimens0(opened.as_raw_fd(), 1_000, 2_000_000_000).unwrap();
        assert_eq!(times(), ((0, 1_000), (2, 0)));

        chmod0(address_of(&path), 0o640).unwrap();
        assert_eq!(std::fs::metadata(&file).unwrap().mode() & 0o7777, 0o640);
        fchmod0(opened.as_raw_fd(), 0o600).unwrap();
        assert_eq!(std::fs::metadata(&file).unwrap().mode() & 0o7777, 0o600);
    }

    #[test]
    fn should_find_users_and_groups_by_number_and_by_name() {
        assert_eq!(name_of_user(0), (0, Some(b"root".to_vec())));
        assert_eq!(id_of_user(c"root"), (0, Some(0)));
        let (errno, group) = name_of_group(0);
        assert_eq!(errno, 0);
        let group = CString::new(group.unwrap()).unwrap();
        assert_eq!(id_of_group(&group), (0, Some(0)));

        assert_eq!(id_of_user(c"nobody of this name").1, None);
        assert_eq!(id_of_group(c"nobody of this name").1, None);
    }

    #[test]
    fn should_make_the_buffer_larger_until_the_entry_has_room() {
        let mut sizes = vec![];
        let found = entry_of_table(libc::_SC_GETGR_R_SIZE_MAX, |buffer| {
            sizes.push(buffer.len());
            match sizes.len() {
                1 => (libc::EINTR, None),
                2 | 3 => (libc::ERANGE, None),
                _ => (0, Some("entry")),
            }
        });
        assert_eq!(found, (0, Some("entry")));
        let first = sizes[0];
        assert_eq!(sizes, [first, first, first * 2, first * 4]);
    }
}
