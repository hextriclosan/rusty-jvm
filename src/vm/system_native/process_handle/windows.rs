//! The processes of Windows.

use super::Process;
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

/// The process `id`, if there is one. Its start is that of a whole second.
pub(super) fn process(id: i32) -> Option<Process> {
    let id = Pid::from_u32(u32::try_from(id).ok()?);
    let mut system = System::new().ok()?;
    let what = ProcessRefreshKind::nothing().without_tasks();
    system.refresh_processes_specifics(ProcessesToUpdate::Some(&[id]), false, what);
    let started = system.process(id)?.start_time() as i64 * 1000;
    Some(Process { started })
}
