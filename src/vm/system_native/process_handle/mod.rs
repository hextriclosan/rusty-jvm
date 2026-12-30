//! The natives of `java.lang.ProcessHandleImpl`, which tell of the processes of the machine, wait
//! for one and end one.
//!
//! What a system knows of a process is in a module for each: [`system`]. On Windows, only the
//! natives for the process of the VM itself are there.

use crate::vm::error::Result;

#[cfg(target_os = "linux")]
#[path = "linux.rs"]
mod system;
#[cfg(target_os = "macos")]
#[path = "macos.rs"]
mod system;
#[cfg(windows)]
#[path = "windows.rs"]
mod system;

#[cfg(unix)]
pub(crate) mod unix;

/// `java.lang.ProcessHandleImpl.initNative()V` and `java.lang.ProcessHandleImpl$Info.initIDs()V`
pub(crate) fn init() -> Result<()> {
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
/// of a process that ended to another one.
pub(crate) fn is_alive0(id: i64) -> Result<i64> {
    let process = i32::try_from(id).ok().and_then(system::process);
    Ok(process.map_or(-1, |process| process.started))
}

/// What the system tells of a process.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Process {
    /// When it started, in milliseconds since 1970.
    started: i64,
    #[cfg(unix)]
    parent: i32,
    /// The user it runs as.
    #[cfg(unix)]
    user: u32,
    /// The time it had a processor, in nanoseconds, if the system tells.
    #[cfg(unix)]
    cpu_time: Option<i64>,
}

/// The command that a process runs, as far as the system tells.
#[cfg(unix)]
#[derive(Debug, Clone, PartialEq, Eq, Default)]
struct Command {
    /// The file of the program.
    program: Option<String>,
    /// What came after the name of the program.
    arguments: Option<Vec<String>>,
    /// Both in one, where the system does not tell them apart.
    line: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn should_tell_when_a_process_started() {
        let started = is_alive0(get_current_pid0().unwrap()).unwrap();
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
        let now = now.as_millis() as i64;
        const DAY: i64 = 24 * 60 * 60 * 1000;
        assert!((now - DAY..=now + 1000).contains(&started), "{started}");
        // no system gives such an id
        assert_eq!(is_alive0(i64::from(u32::MAX) + 1).unwrap(), -1);
        assert_eq!(is_alive0(-5).unwrap(), -1);
    }
}
