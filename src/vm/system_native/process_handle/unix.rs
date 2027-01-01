//! The natives of `java.lang.ProcessHandleImpl` for the other processes, on Linux and macOS.

use super::{is_alive0, system};
use crate::vm::error::Result;
use crate::vm::exception::pending_helpers::set_pending_illegal_argument_exception;
use crate::vm::execution_engine::string_pool_helper::StringPoolHelper;
use crate::vm::heap::heap::HEAP;
use crate::vm::helper::i64_to_vec;
use crate::vm::safepoint;
use nix::errno::Errno;
use nix::libc;
use nix::unistd::{Uid, User};
use std::os::unix::process::parent_id;

const INFO: &str = "java/lang/ProcessHandleImpl$Info";

/// `ProcessHandleImpl.NOT_A_CHILD`
const NOT_A_CHILD: i32 = -2;

/// `java.lang.ProcessHandleImpl.waitForProcessExit0(JZ)I`
///
/// Waits until the child process `id` ends, and returns its exit code, or 128 and the number of
/// the signal that ended it. With `reap`, the system forgets the process then.
pub(crate) fn wait_for_process_exit0(id: i64, reap: bool) -> Result<i32> {
    let mut info = std::mem::MaybeUninit::<libc::siginfo_t>::zeroed();
    let options = libc::WEXITED | if reap { 0 } else { libc::WNOWAIT };
    let waited = safepoint::blocking(|| loop {
        // SAFETY: there is room for what the call writes.
        let waited =
            unsafe { libc::waitid(libc::P_PID, id as libc::id_t, info.as_mut_ptr(), options) };
        match Errno::result(waited) {
            Err(Errno::EINTR) => continue,
            waited => break waited,
        }
    });
    match waited {
        Err(Errno::ECHILD) => return Ok(NOT_A_CHILD),
        Err(_) => return Ok(-1),
        Ok(_) => {}
    }
    // SAFETY: the call wrote it, and it tells of the end of a child.
    let (status, code) = unsafe {
        let info = info.assume_init();
        (info.si_status(), info.si_code)
    };
    Ok(match code {
        libc::CLD_KILLED | libc::CLD_DUMPED => 0x80 + status,
        _ => status & 0xFF,
    })
}

/// `java.lang.ProcessHandleImpl.parent0(JJ)J`
///
/// The parent of the process `id`, or -1 if that one is not there or did not start at `started`.
pub(crate) fn parent0(id: i64, started: i64) -> Result<i64> {
    if id == i64::from(std::process::id()) {
        return Ok(i64::from(parent_id()));
    }
    let process = system::process(id as i32);
    let process = process.filter(|process| is_same_start(process.started, started));
    Ok(process.map_or(-1, |process| i64::from(process.parent)))
}

/// Whether the two are the start of one process. 0 is a start that is not known.
fn is_same_start(one: i64, other: i64) -> bool {
    one == other || one == 0 || other == 0
}

/// `java.lang.ProcessHandleImpl.destroy0(JJZ)Z`
///
/// Asks the process `id` to end, or ends it with `force`, if it is the one that started at
/// `started`. Tells whether the system took it.
pub(crate) fn destroy0(id: i64, started: i64, force: bool) -> Result<bool> {
    let signal = if force { libc::SIGKILL } else { libc::SIGTERM };
    if !is_same_start(is_alive0(id)?, started) {
        return Ok(false);
    }
    // SAFETY: the call takes numbers only.
    Ok(unsafe { libc::kill(id as libc::pid_t, signal) } == 0)
}

/// `java.lang.ProcessHandleImpl.getProcessPids0(J[J[J[J)I`
///
/// Puts the ids of the children of the process `id`, or of all processes for 0, in `ids_ref`, and
/// their parents and starts in the other two if they are not null. Those for which there is no
/// room are left out, and the number that there are is returned.
pub(crate) fn get_process_pids0(
    id: i64,
    ids_ref: i32,
    parents_ref: i32,
    starts_ref: i32,
) -> Result<i32> {
    let room = HEAP.get_array_len(ids_ref)?;
    for other_ref in [parents_ref, starts_ref] {
        if other_ref != 0 && HEAP.get_array_len(other_ref)? != room {
            set_pending_illegal_argument_exception("array sizes not equal")?;
            return Ok(0);
        }
    }
    let of = system::all().into_iter();
    let of = of.filter(|(_, process)| id == 0 || i64::from(process.parent) == id);
    let mut count = 0;
    for (child, process) in of {
        if count < room {
            for (array_ref, value) in [
                (ids_ref, i64::from(child)),
                (parents_ref, i64::from(process.parent)),
                (starts_ref, process.started),
            ] {
                if array_ref != 0 {
                    HEAP.set_array_value(array_ref, count, i64_to_vec(value))?;
                }
            }
        }
        count += 1;
    }
    Ok(count)
}

/// `java.lang.ProcessHandleImpl$Info.info0(J)V`
///
/// Sets the fields of `info_ref` to what the system tells of the process `id`, and leaves those
/// alone of which it tells nothing.
pub(crate) fn info0(info_ref: i32, id: i64) -> Result<()> {
    let Some(process) = system::process(id as i32) else {
        return Ok(());
    };
    let set =
        |field: &str, value: Vec<i32>| HEAP.set_object_field_value(info_ref, INFO, field, value);
    set("totalTime", i64_to_vec(process.cpu_time.unwrap_or(-1)))?;
    set("startTime", i64_to_vec(process.started))?;
    if let Ok(Some(user)) = User::from_uid(Uid::from_raw(process.user)) {
        set("user", vec![StringPoolHelper::create_string(&user.name)?])?;
    }
    let command = system::command(id as i32);
    if let Some(program) = command.program {
        set("command", vec![StringPoolHelper::create_string(&program)?])?;
    }
    if let Some(line) = command.line {
        set("commandLine", vec![StringPoolHelper::create_string(&line)?])?;
    }
    if let Some(arguments) = command.arguments {
        let of = HEAP.create_array("[Ljava/lang/String;", arguments.len() as i32);
        for (index, argument) in arguments.iter().enumerate() {
            let argument_ref = StringPoolHelper::create_string(argument)?;
            HEAP.set_array_value(of, index as i32, vec![argument_ref])?;
        }
        set("arguments", vec![of])?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_tell_of_this_process() {
        let id = std::process::id() as i32;
        let process = system::process(id).unwrap();
        assert_eq!(process.parent, parent_id() as i32);
        assert_eq!(process.user, Uid::current().as_raw());
        // Linux counts the time by its ticks, and this process may be younger than one of them.
        // On s390x, whose CI runs under QEMU, the time of this process is always 0: QEMU writes
        // `/proc/self/stat` itself, with zeros for most of the numbers.
        let start = std::time::Instant::now();
        while cfg!(not(target_arch = "s390x"))
            && system::process(id).unwrap().cpu_time.unwrap() == 0
        {
            assert!(start.elapsed().as_secs() < 60, "the time stands still");
        }

        let all = system::all();
        let (_, of_all) = all.iter().find(|(each, _)| *each == id).unwrap();
        assert_eq!(
            (of_all.started, of_all.parent),
            (process.started, process.parent)
        );

        let command = system::command(id);
        let expected = std::env::current_exe().unwrap().canonicalize().unwrap();
        let program = std::path::Path::new(command.program.as_ref().unwrap());
        assert_eq!(program.canonicalize().unwrap(), expected);
        let arguments: Vec<String> = std::env::args().skip(1).collect();
        assert_eq!(command.arguments, Some(arguments));
    }

    #[test]
    fn should_wait_for_a_child_and_end_one() {
        // the standard library waits for a child only if asked to
        let child = |command: &str| {
            let mut shell = std::process::Command::new("/bin/sh");
            i64::from(shell.args(["-c", command]).spawn().unwrap().id())
        };
        let ends = child("exit 7");
        assert_eq!(wait_for_process_exit0(ends, false).unwrap(), 7);
        assert_eq!(wait_for_process_exit0(ends, true).unwrap(), 7);
        assert_eq!(wait_for_process_exit0(ends, true).unwrap(), NOT_A_CHILD);

        let waits = child("exec sleep 600");
        let started = is_alive0(waits).unwrap();
        let this = i64::from(std::process::id());
        assert_eq!(parent0(waits, started).unwrap(), this);
        assert_eq!(parent0(waits, started + 5_000).unwrap(), -1);
        // the process of that start is not there
        assert!(!destroy0(waits, started + 5_000, true).unwrap());
        assert!(destroy0(waits, started, true).unwrap());
        assert_eq!(
            wait_for_process_exit0(waits, true).unwrap(),
            0x80 + libc::SIGKILL
        );
    }
}
