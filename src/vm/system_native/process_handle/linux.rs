//! The processes of Linux, as `/proc` tells them.

use super::{Command, Process};
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::sync::LazyLock;

/// When the machine started, in milliseconds since 1970.
static BOOTED: LazyLock<i64> = LazyLock::new(|| {
    let stat = fs::read_to_string("/proc/stat").unwrap_or_default();
    let seconds = stat.lines().find_map(|line| line.strip_prefix("btime "));
    seconds
        .and_then(|seconds| seconds.trim().parse::<i64>().ok())
        .unwrap_or(0)
        * 1000
});

/// How many ticks a second has, in which `/proc` tells times.
static TICKS: LazyLock<i64> = LazyLock::new(|| {
    // SAFETY: the call takes a number only.
    let ticks = unsafe { nix::libc::sysconf(nix::libc::_SC_CLK_TCK) };
    i64::from(ticks).max(1)
});

/// The process `id`, if there is one.
pub(super) fn process(id: i32) -> Option<Process> {
    let user = fs::metadata(format!("/proc/{id}")).ok()?.uid();
    let stat = fs::read(format!("/proc/{id}/stat")).ok()?;
    process_of(&String::from_utf8_lossy(&stat), user, *BOOTED, *TICKS)
}

/// The process that `stat`, its file of that name, tells of. After the id comes the name of the
/// program in parentheses, which can have spaces and parentheses itself.
fn process_of(stat: &str, user: u32, booted: i64, ticks: i64) -> Option<Process> {
    let (_, after_the_name) = stat.rsplit_once(')')?;
    let fields: Vec<&str> = after_the_name.split_whitespace().collect();
    // the first of them is the third field of the file
    let field = |number: usize| fields.get(number - 3)?.parse::<i64>().ok();
    let (in_the_program, in_the_system) = (field(14)?, field(15)?);
    Some(Process {
        started: booted + field(22)? * 1000 / ticks,
        parent: field(4)? as i32,
        user,
        cpu_time: Some((in_the_program + in_the_system) * (1_000_000_000 / ticks)),
    })
}

/// Every process with its id.
pub(super) fn all() -> Vec<(i32, Process)> {
    let entries = fs::read_dir("/proc").into_iter().flatten().flatten();
    let ids = entries.filter_map(|entry| entry.file_name().to_str()?.parse::<i32>().ok());
    ids.filter_map(|id| Some((id, process(id)?))).collect()
}

/// The command that the process `id` runs. The system tells the file of the program only of the
/// processes of the same user.
pub(super) fn command(id: i32) -> Command {
    let Ok(line) = fs::read(format!("/proc/{id}/cmdline")) else {
        return Command::default();
    };
    let program = fs::read_link(format!("/proc/{id}/exe")).ok();
    command_of(
        &line,
        program.map(|file| file.to_string_lossy().into_owned()),
    )
}

/// The command with the arguments of `line`, from the name of the program on, each with a zero
/// after it.
fn command_of(line: &[u8], program: Option<String>) -> Command {
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    let line = line.strip_suffix(&[0]).unwrap_or(line);
    let arguments = line.split(|byte| *byte == 0).skip(1);
    let arguments: Vec<&[u8]> = arguments.collect();
    // the JDK gives none if one of them is empty, which it takes for the end
    let is_whole = !line.is_empty() && arguments.iter().all(|argument| !argument.is_empty());
    let whole_line = line
        .iter()
        .map(|byte| if *byte == 0 { b' ' } else { *byte });
    let whole_line: Vec<u8> = whole_line.collect();
    Command {
        arguments: is_whole.then(|| arguments.into_iter().map(text).collect()),
        line: (program.is_none() && !line.is_empty()).then(|| text(&whole_line)),
        program,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_read_the_file_of_a_process() {
        let stat = "77 (a (b) c) S 12 3 4 5 6 7 8 9 10 11 250 30 14 15 16 17 18 19 500 21";
        let expected = Process {
            started: 1_000_000 + 5_000,
            parent: 12,
            user: 501,
            cpu_time: Some(2_800_000_000),
        };
        assert_eq!(process_of(stat, 501, 1_000_000, 100), Some(expected));
        assert_eq!(process_of("77 (a) S 12", 501, 0, 100), None);
    }

    #[test]
    fn should_take_the_command_apart() {
        let command = command_of(b"ls\0-l\0/tmp\0", Some("/bin/ls".into()));
        assert_eq!(command.arguments, Some(vec!["-l".into(), "/tmp".into()]));
        assert_eq!(
            (command.program, command.line),
            (Some("/bin/ls".into()), None)
        );
        let of_another_user = command_of(b"ls\0-l\0", None);
        assert_eq!(of_another_user.line.as_deref(), Some("ls -l"));
        assert_eq!(command_of(b"", None), Command::default());
    }
}
