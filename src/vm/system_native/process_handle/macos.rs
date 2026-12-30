//! The processes of macOS, as `sysctl` tells them.

use super::{Command, Process};
use nix::errno::Errno;
use nix::libc::{self, c_int};
use std::ptr::null_mut;

/// The size of a `struct kinfo_proc` of `sys/sysctl.h`, which the crate `libc` does not have, and
/// where in it the fields are that are read here. They are the same on both kinds of processors.
const SIZE: usize = 648;
const STARTED_SECONDS: usize = 0;
const STARTED_MICROSECONDS: usize = 8;
const ID: usize = 40;
const USER: usize = 420;
const PARENT: usize = 560;

/// What `sysctl` has under `name`.
fn sysctl(name: &mut [c_int]) -> nix::Result<Vec<u8>> {
    loop {
        let mut size = 0;
        let length = name.len() as libc::c_uint;
        // SAFETY: the name is as long as told, and with no buffer only the size is written.
        Errno::result(unsafe {
            libc::sysctl(
                name.as_mut_ptr(),
                length,
                null_mut(),
                &mut size,
                null_mut(),
                0,
            )
        })?;
        // room for processes that start meanwhile
        let mut told = vec![0; size + 4 * SIZE];
        size = told.len();
        // SAFETY: the same, and the buffer is as long as told.
        let read = Errno::result(unsafe {
            let buffer = told.as_mut_ptr().cast();
            libc::sysctl(name.as_mut_ptr(), length, buffer, &mut size, null_mut(), 0)
        });
        match read {
            Err(Errno::ENOMEM) => continue,
            read => read?,
        };
        told.truncate(size);
        return Ok(told);
    }
}

/// The process that `record`, a `struct kinfo_proc`, tells of, and its id.
fn process_of(record: &[u8]) -> (i32, Process) {
    let int = |at: usize| i32::from_ne_bytes(record[at..at + 4].try_into().expect("four bytes"));
    let seconds = record[STARTED_SECONDS..STARTED_SECONDS + 8].try_into();
    let seconds = i64::from_ne_bytes(seconds.expect("eight bytes"));
    let id = int(ID);
    let process = Process {
        started: seconds * 1000 + i64::from(int(STARTED_MICROSECONDS)) / 1000,
        parent: int(PARENT),
        user: int(USER) as u32,
        cpu_time: (id == std::process::id() as i32).then(own_cpu_time),
    };
    (id, process)
}

/// The time this process had a processor: the system does not tell that of another one.
fn own_cpu_time() -> i64 {
    let mut usage = std::mem::MaybeUninit::<libc::rusage>::zeroed();
    // SAFETY: there is room for what the call writes, and all zeros is a value of the type.
    let usage = unsafe {
        libc::getrusage(libc::RUSAGE_SELF, usage.as_mut_ptr());
        usage.assume_init()
    };
    let nanos = |time: libc::timeval| time.tv_sec * 1_000_000_000 + i64::from(time.tv_usec) * 1000;
    nanos(usage.ru_utime) + nanos(usage.ru_stime)
}

/// The process `id`, if there is one.
pub(super) fn process(id: i32) -> Option<Process> {
    let mut name = [libc::CTL_KERN, libc::KERN_PROC, libc::KERN_PROC_PID, id];
    let told = sysctl(&mut name).ok()?;
    let (told_id, process) = process_of(told.get(..SIZE)?);
    (told_id == id).then_some(process)
}

/// Every process with its id.
pub(super) fn all() -> Vec<(i32, Process)> {
    let mut name = [libc::CTL_KERN, libc::KERN_PROC, libc::KERN_PROC_ALL, 0];
    let told = sysctl(&mut name).unwrap_or_default();
    told.chunks_exact(SIZE).map(process_of).collect()
}

/// The command that the process `id` runs. The system tells that only of the processes of the
/// same user.
pub(super) fn command(id: i32) -> Command {
    let told = sysctl(&mut [libc::CTL_KERN, libc::KERN_PROCARGS2, id]);
    told.map_or_else(|_| Command::default(), |told| command_of(&told))
}

/// The command that `told` tells of: how many arguments there are, the file of the program, zeros,
/// and then the arguments, from the name of the program on, each with a zero after it.
fn command_of(told: &[u8]) -> Command {
    let Some((count, strings)) = told.split_first_chunk::<4>() else {
        return Command::default();
    };
    let count = usize::try_from(i32::from_ne_bytes(*count)).unwrap_or(0);
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    let program_end = strings.iter().position(|byte| *byte == 0);
    let (program, rest) = strings.split_at(program_end.unwrap_or(strings.len()));
    let zeros = rest.iter().take_while(|byte| **byte == 0).count();
    let arguments = rest[zeros..].split(|byte| *byte == 0).take(count).skip(1);
    let arguments: Vec<&[u8]> = arguments.collect();
    // the JDK gives none if one of them is empty, which it takes for the end
    let is_whole = arguments.len() + 1 == count && arguments.iter().all(|a| !a.is_empty());
    Command {
        program: Some(text(program)),
        arguments: is_whole.then(|| arguments.into_iter().map(text).collect()),
        line: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_take_the_command_apart() {
        let told = |count: i32, strings: &[u8]| [&count.to_ne_bytes(), strings].concat();
        let command = command_of(&told(3, b"/bin/ls\0\0\0\0ls\0-l\0/tmp\0HOME=/\0"));
        assert_eq!(command.program.as_deref(), Some("/bin/ls"));
        assert_eq!(command.arguments, Some(vec!["-l".into(), "/tmp".into()]));
        assert_eq!(command_of(&told(2, b"/bin/ls\0ls\0\0")).arguments, None);
        assert_eq!(
            command_of(&told(1, b"/bin/ls\0ls\0")).arguments,
            Some(vec![])
        );
        assert_eq!(command_of(b""), Command::default());
    }
}
