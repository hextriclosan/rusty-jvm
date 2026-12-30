//! The natives of `java.lang.ProcessHandleImpl` that tell of the processes of the machine.

use crate::vm::error::Result;
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

/// `java.lang.ProcessHandleImpl.initNative()V`
pub(crate) fn init_native() -> Result<()> {
    Ok(())
}

/// `java.lang.ProcessHandleImpl.getCurrentPid0()J`
pub(crate) fn get_current_pid0() -> Result<i64> {
    Ok(i64::from(std::process::id()))
}

/// `java.lang.ProcessHandleImpl.isAlive0(J)J`
///
/// When the process `id` started, in milliseconds since 1970, or -1 if there is no such process.
/// The JDK tells by it whether a process is the one it knew by that id: the system gives the id
/// of a process that ended to another one. The time is that of a whole second.
pub(crate) fn is_alive0(id: i64) -> Result<i64> {
    let (Ok(id), Ok(mut system)) = (u32::try_from(id), System::new()) else {
        return Ok(-1);
    };
    let id = Pid::from_u32(id);
    let what = ProcessRefreshKind::nothing().without_tasks();
    system.refresh_processes_specifics(ProcessesToUpdate::Some(&[id]), false, what);
    let process = system.process(id);
    Ok(process.map_or(-1, |process| process.start_time() as i64 * 1000))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn should_tell_when_a_process_started() {
        let started = is_alive0(get_current_pid0().unwrap()).unwrap();
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
        assert!(
            started > 0 && started <= now.as_millis() as i64,
            "{started}"
        );
        // no system gives such an id
        assert_eq!(is_alive0(i64::from(u32::MAX) + 1).unwrap(), -1);
        assert_eq!(is_alive0(-5).unwrap(), -1);
    }
}
