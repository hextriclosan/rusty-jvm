//! `sun.nio.fs.UnixMountEntry`: one file system that is mounted.

use crate::vm::error::Result;
use crate::vm::heap::heap::HEAP;
use crate::vm::helper::i64_to_vec;

/// What the system tells about one file system that is mounted.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct MountEntry {
    /// The device, or whatever the file system is on.
    pub(super) name: Vec<u8>,
    /// The directory where it is mounted.
    pub(super) dir: Vec<u8>,
    /// The type of the file system, as `apfs` or `ext4`.
    pub(super) fstype: Vec<u8>,
    /// The options of the mount: the JDK looks for `ro` among them.
    pub(super) options: Vec<u8>,
    /// The number of the device, where the system tells it with the entry.
    pub(super) dev: Option<i64>,
}

impl MountEntry {
    /// Writes the entry into a `sun.nio.fs.UnixMountEntry`.
    pub(super) fn copy_to(&self, entry_ref: i32) -> Result<()> {
        let class = "sun/nio/fs/UnixMountEntry";
        for (field, bytes) in [
            ("name", &self.name),
            ("dir", &self.dir),
            ("fstype", &self.fstype),
            ("opts", &self.options),
        ] {
            let bytes = bytes.iter().map(|&b| b as i8 as i32).collect::<Vec<_>>();
            let array_ref = HEAP.create_array_with_values("[B", &bytes);
            HEAP.set_object_field_value(entry_ref, class, field, vec![array_ref])?;
        }
        if let Some(dev) = self.dev {
            HEAP.set_object_field_value(entry_ref, class, "dev", i64_to_vec(dev))?;
        }
        Ok(())
    }
}
