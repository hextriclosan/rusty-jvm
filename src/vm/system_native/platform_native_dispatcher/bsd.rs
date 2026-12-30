//! The natives of `sun.nio.fs.BsdNativeDispatcher`, which do what `BsdNativeDispatcher.c` of the
//! JDK does.

use super::mount_entry::MountEntry;
use super::unix::{cstring_from_i64, restarted, throw_if_failed, value_or_throw};
use super::unix_attributes::timespec_of;
use crate::vm::error::Result;
use crate::vm::exception::pending_helpers_unix::set_pending_unix_exception;
use crate::vm::heap::heap::HEAP;
use nix::libc::{
    attrlist, c_char, c_int, c_void, clonefile, getfsstat as c_getfsstat, statfs, timespec,
    ATTR_BIT_MAP_COUNT, ATTR_CMN_ACCTIME, ATTR_CMN_CRTIME, ATTR_CMN_MODTIME, MNT_NOWAIT,
    MNT_RDONLY,
};
use std::mem::MaybeUninit;
use std::ptr::null_mut;

/// The file systems that are mounted, of which `fsstatEntry` takes one after the other.
struct FileSystems {
    entries: Vec<statfs>,
    position: usize,
}

impl FileSystems {
    /// The file systems that are mounted now, or `None` if the system failed: then `errno` tells
    /// the reason.
    fn mounted() -> Option<Self> {
        // SAFETY: without a buffer the call only counts the file systems.
        let mut count = unsafe { c_getfsstat(null_mut(), 0, MNT_NOWAIT) };
        loop {
            if count <= 0 {
                return None;
            }
            // one more than there are: a full buffer means that one was mounted since
            let capacity = count as usize + 1;
            let mut entries = Vec::<statfs>::with_capacity(capacity);
            let size = (capacity * size_of::<statfs>()) as c_int;
            // SAFETY: the buffer has the size that the call gets.
            count = unsafe { c_getfsstat(entries.as_mut_ptr(), size, MNT_WAIT) };
            if count > 0 && (count as usize) < capacity {
                // SAFETY: the call wrote so many entries.
                unsafe { entries.set_len(count as usize) };
                return Some(Self {
                    entries,
                    position: 0,
                });
            }
        }
    }

    fn next_entry(&mut self) -> Option<MountEntry> {
        let entry = self.entries.get(self.position)?;
        self.position += 1;
        let read_only = entry.f_flags & MNT_RDONLY as u32 != 0;
        // SAFETY: `fsid_t` is two numbers of 32 bits, which `libc` does not let one read.
        let [low, high] = unsafe { std::mem::transmute::<_, [i32; 2]>(entry.f_fsid) };
        Some(MountEntry {
            name: bytes_of(&entry.f_mntfromname),
            dir: bytes_of(&entry.f_mntonname),
            fstype: bytes_of(&entry.f_fstypename),
            options: if read_only { b"ro".to_vec() } else { vec![] },
            dev: Some(((high as i64) << 32) | low as i64),
        })
    }
}

/// `MNT_WAIT` of `sys/mount.h`: the system asks each file system for its numbers.
const MNT_WAIT: c_int = 1;

/// The bytes of a string that ends with a zero, in an array of the system.
fn bytes_of(text: &[c_char]) -> Vec<u8> {
    text.iter()
        .take_while(|&&c| c != 0)
        .map(|&c| c as u8)
        .collect()
}

/// `sun.nio.fs.BsdNativeDispatcher.initIDs()V`
pub(crate) fn init_ids() -> Result<()> {
    Ok(())
}

/// `sun.nio.fs.BsdNativeDispatcher.getfsstat()J`
pub(crate) fn getfsstat() -> Result<i64> {
    match FileSystems::mounted() {
        Some(file_systems) => Ok(Box::into_raw(Box::new(file_systems)) as usize as i64),
        None => {
            set_pending_unix_exception()?;
            Ok(0)
        }
    }
}

/// `sun.nio.fs.BsdNativeDispatcher.fsstatEntry(JLsun/nio/fs/UnixMountEntry;)I`
pub(crate) fn fsstat_entry(iterator: i64, entry_ref: i32) -> Result<i32> {
    let file_systems = iterator as usize as *mut FileSystems;
    // SAFETY: `getfsstat` made it, and one thread uses it until `endfsstat`.
    let Some(file_systems) = (unsafe { file_systems.as_mut() }) else {
        return Ok(-1);
    };
    match file_systems.next_entry() {
        Some(entry) => entry.copy_to(entry_ref).map(|()| 0),
        None => Ok(-1),
    }
}

/// `sun.nio.fs.BsdNativeDispatcher.endfsstat(J)V`
pub(crate) fn endfsstat(iterator: i64) -> Result<()> {
    if iterator != 0 {
        // SAFETY: `getfsstat` made it, and the JDK ends it once.
        drop(unsafe { Box::from_raw(iterator as usize as *mut FileSystems) });
    }
    Ok(())
}

/// `sun.nio.fs.BsdNativeDispatcher.getmntonname0(J)[B`
///
/// The directory where the file system of a file is mounted.
pub(crate) fn getmntonname0(path_ptr: i64) -> Result<i32> {
    let mut stat = MaybeUninit::<statfs>::uninit();
    // SAFETY: the JDK gives the address of a string that ends with a zero.
    if unsafe { nix::libc::statfs(path_ptr as usize as *const c_char, stat.as_mut_ptr()) } != 0 {
        set_pending_unix_exception()?;
        return Ok(0);
    }
    // SAFETY: the call succeeded, so it wrote the whole of `stat`.
    let dir = bytes_of(&unsafe { stat.assume_init() }.f_mntonname);
    let dir = dir.iter().map(|&b| b as i8 as i32).collect::<Vec<_>>();
    Ok(HEAP.create_array_with_values("[B", &dir))
}

/// `sun.nio.fs.BsdNativeDispatcher.clonefile0(JJI)I`
///
/// Makes a file that has the blocks of another one until either changes. Not each file system can.
pub(crate) fn clonefile0(src_ptr: i64, dst_ptr: i64, flags: i32) -> Result<i32> {
    let (src, dst) = (cstring_from_i64(src_ptr)?, cstring_from_i64(dst_ptr)?);
    // SAFETY: the two paths are strings that end with a zero.
    let cloned = restarted(|| unsafe { clonefile(src.as_ptr(), dst.as_ptr(), flags as u32) });
    value_or_throw(cloned, -1)
}

/// The times that a call sets, in the order in which the system reads them.
fn times_of(attributes: u32, modification: i64, access: i64, creation: i64) -> Vec<timespec> {
    [
        (ATTR_CMN_CRTIME, creation),
        (ATTR_CMN_MODTIME, modification),
        (ATTR_CMN_ACCTIME, access),
    ]
    .into_iter()
    .filter(|(attribute, _)| attributes & attribute != 0)
    .map(|(_, time)| timespec_of(time))
    .collect()
}

/// Sets the times that `attributes` names by `set`, which gets the list of the attributes, the
/// times and their size in bytes.
fn set_times(
    attributes: i32,
    [modification, access, creation]: [i64; 3],
    set: impl Fn(*mut c_void, *mut c_void, usize) -> c_int,
) -> Result<()> {
    let mut times = times_of(attributes as u32, modification, access, creation);
    // SAFETY: a list of numbers, for which zero is a value.
    let mut list = unsafe { std::mem::zeroed::<attrlist>() };
    list.bitmapcount = ATTR_BIT_MAP_COUNT;
    list.commonattr = attributes as u32;
    let list = &raw mut list as *mut c_void;
    let size = size_of_val(times.as_slice());
    let times = times.as_mut_ptr() as *mut c_void;
    throw_if_failed(restarted(|| set(list, times, size)))
}

/// `sun.nio.fs.BsdNativeDispatcher.setattrlist0(JIJJJJ)V`
///
/// Sets the times of the file at a path that `attributes` names, with the one when it was made.
pub(crate) fn setattrlist0(
    path_ptr: i64,
    attributes: i32,
    modification: i64,
    access: i64,
    creation: i64,
    options: i64,
) -> Result<()> {
    let path = cstring_from_i64(path_ptr)?;
    let times = [modification, access, creation];
    // SAFETY: the path ends with a zero, and the times have the size that the call gets.
    set_times(attributes, times, |list, times, size| unsafe {
        nix::libc::setattrlist(path.as_ptr(), list, times, size, options as u32)
    })
}

/// `sun.nio.fs.BsdNativeDispatcher.fsetattrlist0(IIJJJJ)V`
///
/// [`setattrlist0`] for the open file `fd`.
pub(crate) fn fsetattrlist0(
    fd: i32,
    attributes: i32,
    modification: i64,
    access: i64,
    creation: i64,
    options: i64,
) -> Result<()> {
    let times = [modification, access, creation];
    // SAFETY: the times have the size that the call gets.
    set_times(attributes, times, |list, times, size| unsafe {
        nix::libc::fsetattrlist(fd, list, times, size, options as u32)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_give_the_file_systems_that_are_mounted_one_by_one() {
        let mut file_systems = FileSystems::mounted().unwrap();
        let count = file_systems.entries.len();
        let entries =
            std::iter::from_fn(|| file_systems.next_entry()).collect::<Vec<MountEntry>>();
        assert_eq!(entries.len(), count);
        assert_eq!(file_systems.next_entry(), None);

        // the one of the system is among them
        let root = entries.iter().find(|entry| entry.dir == b"/").unwrap();
        assert_eq!(root.fstype, b"apfs");
        assert!(root.name.starts_with(b"/dev/"));
        assert!(root.dev.is_some());
    }
    #[test]
    fn should_clone_a_file_and_set_the_time_when_it_was_made() {
        use std::os::fd::AsRawFd;
        use std::os::unix::ffi::OsStrExt;
        use std::time::{Duration, UNIX_EPOCH};

        let directory = tempfile::tempdir().unwrap();
        let (first, clone) = (directory.path().join("a"), directory.path().join("b"));
        std::fs::write(&first, b"content").unwrap();
        let c_path =
            |path: &std::path::Path| std::ffi::CString::new(path.as_os_str().as_bytes()).unwrap();
        let (from, to) = (c_path(&first), c_path(&clone));
        let address_of = |path: &std::ffi::CStr| path.as_ptr() as usize as i64;
        assert_eq!(
            clonefile0(address_of(&from), address_of(&to), 0).unwrap(),
            0
        );
        assert_eq!(std::fs::read(&clone).unwrap(), b"content");

        let created = |path| std::fs::metadata(path).unwrap().created().unwrap();
        let second = 1_000_000_000;
        let creation = ATTR_CMN_CRTIME as i32;
        let options = 0;
        setattrlist0(address_of(&to), creation, 0, 0, 5 * second, options).unwrap();
        assert_eq!(created(&clone), UNIX_EPOCH + Duration::from_secs(5));

        // more than one time, which the system reads in its own order
        let opened = std::fs::File::open(&clone).unwrap();
        let all = creation | (ATTR_CMN_MODTIME | ATTR_CMN_ACCTIME) as i32;
        let (modification, access) = (9 * second, 8 * second);
        let fd = opened.as_raw_fd();
        fsetattrlist0(fd, all, modification, access, 7 * second, options).unwrap();
        let metadata = std::fs::metadata(&clone).unwrap();
        let at = |seconds| UNIX_EPOCH + Duration::from_secs(seconds);
        assert_eq!(metadata.modified().unwrap(), at(9));
        assert_eq!(metadata.accessed().unwrap(), at(8));
        assert_eq!(created(&clone), at(7));
    }
}
