//! `java.lang.ProcessImpl` on Linux and macOS: starts another program.
//!
//! The JDK has three ways to do that, of which the default starts a helper program that then
//! becomes the other one. Here it is always a fork, whichever way the program picked: the child
//! process, a copy of this one with a single thread, puts its files in place and becomes the
//! program. Another thread may have held any lock when the process was copied, the one of the
//! allocator among them, so the child does nothing but calls of the system on what the parent
//! made ready for it ([`Program`]).

use crate::vm::error::Result;
use crate::vm::exception::pending_helpers::set_pending_exception_with_message;
use crate::vm::heap::heap::HEAP;
use crate::vm::safepoint;
use crate::vm::system_native::net::unix::message_of;
use crate::vm::system_native::properties_provider::properties::jdk_feature_version;
use nix::errno::Errno;
use nix::libc::{self, c_char, c_int};
use std::cell::Cell;
use std::ffi::CString;
use std::ptr::null;

/// Where a child tells its parent that it could not become the program.
const REPORT: c_int = 3;

/// What the child has to do, made ready before it is there.
struct Program {
    /// The files to try, in this order.
    candidates: Vec<CString>,
    arguments: Vec<CString>,
    /// `None` for the environment of this process.
    environment: Option<Vec<CString>>,
    directory: Option<CString>,
}

/// The two ends of a pipe: to read from, and to write to.
struct Pipe {
    read: c_int,
    write: c_int,
}

/// What went wrong in the child.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Failure {
    errno: c_int,
    /// Whether it was the directory that the program is to run in.
    of_the_directory: bool,
}

/// `java.lang.ProcessImpl.forkAndExec(I[B[B[BI[BI[B[IZ)I`
///
/// Starts the program `program_ref` and returns its id. `files_ref`, an `int[]`, has the files the
/// program gets for its input, its output and its errors, with -1 for each that is to be a pipe,
/// and gets the end of each pipe that is for this process. Each name and each argument is a string
/// of bytes that ends with a zero, and so are those of the two blocks.
#[allow(clippy::too_many_arguments)]
pub(crate) fn fork_and_exec(
    _this: i32,
    _mode: i32,
    _helper_ref: i32,
    program_ref: i32,
    arguments_ref: i32,
    _argument_count: i32,
    environment_ref: i32,
    _variable_count: i32,
    directory_ref: i32,
    files_ref: i32,
    errors_to_output: bool,
) -> Result<i32> {
    let strings = |block_ref: i32| -> Result<Vec<CString>> {
        Ok(strings_of(&HEAP.get_entire_array_bytes(block_ref)?))
    };
    let optional = |block_ref: i32| match block_ref {
        0 => Ok(None),
        block_ref => strings(block_ref).map(Some),
    };
    let name = strings(program_ref)?.into_iter().next().unwrap_or_default();
    let path = std::env::var_os("PATH").map(std::os::unix::ffi::OsStringExt::into_vec);
    let program = Program {
        candidates: candidates(&name, path.as_deref()),
        arguments: [name].into_iter().chain(strings(arguments_ref)?).collect(),
        environment: optional(environment_ref)?,
        directory: optional(directory_ref)?.and_then(|names| names.into_iter().next()),
    };
    let mut files = [-1; 3];
    for (index, file) in files.iter_mut().enumerate() {
        *file = HEAP.get_array_value(files_ref, index as i32)?[0];
    }

    let started = safepoint::blocking(|| start(&program, &mut files, errors_to_output));
    for (index, file) in files.into_iter().enumerate() {
        HEAP.set_array_value(files_ref, index as i32, vec![file])?;
    }
    match started {
        Ok(id) => Ok(id),
        Err((what, errno)) => {
            // the message of the JDK ends with a space
            let reason = message_of(errno).unwrap_or_else(|| "unknown".to_string());
            let message = format!("{what}, error: {errno} ({reason}) ");
            set_pending_exception_with_message("java/io/IOException", &message)?;
            Ok(-1)
        }
    }
}

/// The strings of `block`, each of which ends with a zero.
fn strings_of(block: &[u8]) -> Vec<CString> {
    let strings = block.split_inclusive(|byte| *byte == 0);
    let strings = strings.map(|string| string.strip_suffix(&[0]).unwrap_or(string));
    strings
        .map(|string| CString::new(string).expect("the block was cut at each zero"))
        .collect()
}

/// The files that `name` can mean: itself if it has a slash, and the files of that name in the
/// directories of `path`, the `PATH` of this process, if it has none.
fn candidates(name: &CString, path: Option<&[u8]>) -> Vec<CString> {
    let name = name.as_bytes();
    if name.is_empty() {
        return Vec::new();
    }
    if name.contains(&b'/') {
        return vec![CString::new(name).expect("a name has no zero")];
    }
    let directories = path.unwrap_or(b"/usr/bin:/bin").split(|byte| *byte == b':');
    let files = directories.map(|directory| match directory {
        // the directory of the process
        b"" => [b"./", name].concat(),
        directory if directory.ends_with(b"/") => [directory, name].concat(),
        directory => [directory, b"/", name].concat(),
    });
    let files = files.filter_map(|file| CString::new(file).ok());
    files.collect()
}

/// Starts `program`. On success, the ends of the pipes that are for this process are in `files`.
/// On a failure, all pipes are closed, and what failed and the error of the system are returned.
fn start(
    program: &Program,
    files: &mut [c_int; 3],
    errors_to_output: bool,
) -> std::result::Result<c_int, (&'static str, c_int)> {
    let mut pipes = [const { None }; 3];
    let close_all = |pipes: &[Option<Pipe>; 3]| {
        pipes.iter().flatten().for_each(|pipe| {
            close(pipe.read);
            close(pipe.write);
        })
    };
    for (pipe, _) in pipes.iter_mut().zip(*files).filter(|(_, file)| *file == -1) {
        match new_pipe() {
            Ok(made) => *pipe = Some(made),
            Err(errno) => {
                close_all(&pipes);
                return Err(("Bad file descriptor", errno as c_int));
            }
        }
    }
    let report = match new_pipe() {
        Ok(report) => report,
        Err(errno) => {
            close_all(&pipes);
            return Err(("Bad file descriptor", errno as c_int));
        }
    };

    // the end of the child: it reads its input, and writes the other two
    let mut of_the_child = *files;
    for (index, pipe) in pipes.iter().enumerate() {
        if let Some(pipe) = pipe {
            of_the_child[index] = if index == 0 { pipe.read } else { pipe.write };
        }
    }
    let pointers = Pointers::of(program);
    let last_file = last_open_file();
    // SAFETY: the child does only what a process with one thread may do after a fork, and never
    // gets back here.
    let id = unsafe { libc::fork() };
    if id == 0 {
        // SAFETY: this is the child, with the memory of its parent as it was.
        unsafe {
            become_program(
                &pointers,
                of_the_child,
                errors_to_output,
                report.write,
                last_file,
            )
        }
    }
    let fork_error = Errno::last_raw();
    close(report.write);
    if id < 0 {
        close(report.read);
        close_all(&pipes);
        return Err(("fork failed", fork_error));
    }

    let failure = read_failure(report.read);
    close(report.read);
    if let Some(failure) = failure {
        // SAFETY: the child is this process's, and ends by itself.
        while unsafe { libc::waitpid(id, std::ptr::null_mut(), 0) } < 0
            && Errno::last() == Errno::EINTR
        {}
        close_all(&pipes);
        // the later releases tell the two apart
        let of_the_directory =
            failure.of_the_directory && jdk_feature_version().is_none_or(|version| version > 25);
        return Err(match of_the_directory {
            true => ("Failed to access working directory", failure.errno),
            false => ("Exec failed", failure.errno),
        });
    }
    for (index, pipe) in pipes.iter().enumerate() {
        files[index] = match pipe {
            None => -1,
            Some(pipe) if index == 0 => {
                close(pipe.read);
                pipe.write
            }
            Some(pipe) => {
                close(pipe.write);
                pipe.read
            }
        };
    }
    Ok(id)
}

/// A pipe both of whose ends are closed in a program that this process becomes, and are none of
/// the first files, which the child overwrites as it puts its own in place.
fn new_pipe() -> nix::Result<Pipe> {
    let mut ends = [-1; 2];
    // SAFETY: there is room for the two ends.
    Errno::result(unsafe { libc::pipe(ends.as_mut_ptr()) })?;
    for end in &mut ends {
        // SAFETY: the call takes numbers, and the end is this function's.
        let moved = unsafe { libc::fcntl(*end, libc::F_DUPFD_CLOEXEC, REPORT + 1) };
        close(*end);
        *end = moved;
    }
    let [read, write] = ends;
    if read < 0 || write < 0 {
        let errno = Errno::last();
        ends.into_iter().filter(|end| *end >= 0).for_each(close);
        return Err(errno);
    }
    Ok(Pipe { read, write })
}

fn close(file: c_int) {
    // SAFETY: whoever calls this has the file open, and does not use it anymore.
    unsafe { libc::close(file) };
}

/// The largest number of a file that is open, or that may soon be: other threads open some.
fn last_open_file() -> c_int {
    const SOON: c_int = 256;
    let open = std::fs::read_dir("/dev/fd").ok();
    let numbers = open.into_iter().flatten().flatten();
    let numbers = numbers.filter_map(|file| file.file_name().to_str()?.parse::<c_int>().ok());
    match numbers.max() {
        Some(last) => last + SOON,
        // SAFETY: the call takes nothing.
        None => unsafe { libc::getdtablesize() },
    }
}

/// What the child tells before it ends, or `None` if it became the program, which closes the pipe.
fn read_failure(report: c_int) -> Option<Failure> {
    let mut told = [0 as c_int; 2];
    loop {
        // a pipe gives the few bytes that were written at once at once
        // SAFETY: there is room for the two numbers.
        let read = unsafe { libc::read(report, told.as_mut_ptr().cast(), size_of_val(&told)) };
        if read >= 0 || Errno::last() != Errno::EINTR {
            let failure = Failure {
                errno: told[0],
                of_the_directory: told[1] != 0,
            };
            return (read > 0).then_some(failure);
        }
    }
}

/// What a [`Program`] is for the calls of the system: pointers to its strings, with a null after
/// the last one.
struct Pointers<'a> {
    program: &'a Program,
    candidates: Vec<*const c_char>,
    arguments: Vec<*const c_char>,
    /// The arguments for the shell that runs a candidate which is no program of the system but a
    /// text: `/bin/sh`, the candidate, and the arguments. The child sets the second one.
    for_the_shell: Vec<Cell<*const c_char>>,
    environment: Option<Vec<*const c_char>>,
}

impl<'a> Pointers<'a> {
    fn of(program: &'a Program) -> Self {
        let pointers = |strings: &[CString]| -> Vec<*const c_char> {
            let pointers = strings.iter().map(|string| string.as_ptr());
            pointers.chain([null()]).collect()
        };
        let shell = [c"/bin/sh".as_ptr()].into_iter();
        let for_the_shell = shell.chain(pointers(&program.arguments)).map(Cell::new);
        Self {
            candidates: pointers(&program.candidates),
            arguments: pointers(&program.arguments),
            for_the_shell: for_the_shell.collect(),
            environment: program.environment.as_deref().map(pointers),
            program,
        }
    }
}

/// Makes the process the program of `pointers`, with `files` as its first three files, or its
/// output for its errors too, and no other file. If that fails, tells why through `report` and
/// ends the process.
///
/// # Safety
///
/// The process is one that was just forked. Nothing here allocates, locks or panics.
unsafe fn become_program(
    pointers: &Pointers<'_>,
    files: [c_int; 3],
    errors_to_output: bool,
    report: c_int,
    last_file: c_int,
) -> ! {
    let mut report = report;
    let failure = 'failed: {
        let failed = |of_the_directory| Failure {
            errno: Errno::last_raw(),
            of_the_directory,
        };
        // A file for one of the three places may itself be in a place that is overwritten first,
        // so all of them go above those places before.
        let mut moved = [-1; 3];
        for (moved, file) in moved.iter_mut().zip(files) {
            *moved = libc::fcntl(file, libc::F_DUPFD, REPORT + 1);
            if *moved < 0 {
                break 'failed failed(false);
            }
        }
        if errors_to_output {
            moved[2] = moved[1];
        }
        for (place, file) in moved.into_iter().enumerate() {
            if libc::dup2(file, place as c_int) < 0 {
                break 'failed failed(false);
            }
        }
        if libc::dup2(report, REPORT) < 0 {
            break 'failed failed(false);
        }
        report = REPORT;
        libc::fcntl(REPORT, libc::F_SETFD, libc::FD_CLOEXEC);
        for file in REPORT + 1..=last_file.max(REPORT) {
            libc::close(file);
        }

        if let Some(directory) = &pointers.program.directory {
            if libc::chdir(directory.as_ptr()) < 0 {
                break 'failed failed(true);
            }
        }
        // The program starts with no signal blocked, and with none ignored: this process ignores
        // the one for a pipe that nobody reads, and a program would inherit that.
        let mut none = std::mem::MaybeUninit::<libc::sigset_t>::uninit();
        libc::sigemptyset(none.as_mut_ptr());
        libc::sigprocmask(libc::SIG_SETMASK, none.as_ptr(), std::ptr::null_mut());
        libc::signal(libc::SIGPIPE, libc::SIG_DFL);

        Failure {
            errno: execute(pointers),
            of_the_directory: false,
        }
    };
    let told = [failure.errno, c_int::from(failure.of_the_directory)];
    libc::write(report, told.as_ptr().cast(), size_of_val(&told));
    libc::_exit(-1)
}

/// Makes the process the first candidate of `pointers` that is a program. Returns the error if
/// there is none: a file that may not be run counts for more than those that are not there.
///
/// # Safety
///
/// As for [`become_program`].
unsafe fn execute(pointers: &Pointers<'_>) -> c_int {
    extern "C" {
        static environ: *const *const c_char;
    }
    let environment = match &pointers.environment {
        Some(environment) => environment.as_ptr(),
        None => environ,
    };
    let mut not_allowed = false;
    let mut errno = Errno::ENOENT as c_int;
    let mut candidate = pointers.candidates.as_ptr();
    while !(*candidate).is_null() {
        libc::execve(*candidate, pointers.arguments.as_ptr(), environment);
        errno = Errno::last_raw();
        if errno == Errno::ENOEXEC as c_int {
            let arguments = pointers.for_the_shell.as_ptr();
            (*arguments.add(1)).set(*candidate);
            libc::execve(c"/bin/sh".as_ptr(), arguments.cast(), environment);
            errno = Errno::last_raw();
        }
        const NOT_HERE: [Errno; 6] = [
            Errno::ENOENT,
            Errno::ENOTDIR,
            Errno::ELOOP,
            Errno::ESTALE,
            Errno::ENODEV,
            Errno::ETIMEDOUT,
        ];
        if errno == Errno::EACCES as c_int {
            not_allowed = true;
        } else if !NOT_HERE.iter().any(|not_here| *not_here as c_int == errno) {
            return errno;
        }
        candidate = candidate.add(1);
    }
    match not_allowed {
        true => Errno::EACCES as c_int,
        false => errno,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;
    use std::os::fd::FromRawFd;

    fn strings(strings: &[&str]) -> Vec<CString> {
        let strings = strings.iter();
        strings
            .map(|string| CString::new(*string).unwrap())
            .collect()
    }

    fn program(name: &str, arguments: &[&str]) -> Program {
        let name = CString::new(name).unwrap();
        Program {
            candidates: candidates(&name, Some(b"/nowhere:/usr/bin:/bin")),
            arguments: [name].into_iter().chain(strings(arguments)).collect(),
            environment: None,
            directory: None,
        }
    }

    /// What the program writes, to its output and its errors, and its exit code.
    fn output_of(program: &Program) -> (String, String, i32) {
        let mut files = [-1; 3];
        let id = start(program, &mut files, false).unwrap();
        close(files[0]);
        let read = |file| {
            let mut text = String::new();
            // SAFETY: the file is the end of a pipe that is for this process.
            let mut file = unsafe { std::fs::File::from_raw_fd(file) };
            file.read_to_string(&mut text).unwrap();
            text
        };
        let (output, errors) = (read(files[1]), read(files[2]));
        let mut status = 0;
        // SAFETY: the child is this process's, and there is room for its status.
        unsafe { libc::waitpid(id, &mut status, 0) };
        (output, errors, libc::WEXITSTATUS(status))
    }

    #[test]
    fn should_run_a_program_with_its_arguments_environment_and_directory() {
        let mut shell = program(
            "sh",
            &["-c", "echo $1 $NAME $PWD; echo no >&2; exit 7", "sh", "a b"],
        );
        shell.environment = Some(strings(&["NAME=value"]));
        shell.directory = Some(c"/".to_owned());
        let expected = ("a b value /\n".to_string(), "no\n".to_string(), 7);
        assert_eq!(output_of(&shell), expected);
    }

    #[test]
    fn should_run_a_text_with_the_shell() {
        use std::os::unix::fs::PermissionsExt;
        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join("script");
        std::fs::write(&file, "echo $1").unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
        let script = program(file.to_str().unwrap(), &["told"]);
        assert_eq!(output_of(&script).0, "told\n");
    }

    #[test]
    fn should_tell_why_a_program_does_not_start() {
        let failure = |program: &Program| start(program, &mut [-1; 3], false).unwrap_err();
        let (not_there, not_allowed) = (Errno::ENOENT as c_int, Errno::EACCES as c_int);
        assert_eq!(failure(&program("no-such-program", &[])).1, not_there);
        assert_eq!(failure(&program("", &[])).1, not_there);
        assert_eq!(failure(&program("/etc", &[])).1, not_allowed);
        let mut in_no_directory = program("sh", &[]);
        in_no_directory.directory = Some(c"/no/such/directory".to_owned());
        assert_eq!(failure(&in_no_directory).1, not_there);
    }

    #[test]
    fn should_give_no_other_file_to_the_program() {
        const OPEN: c_int = 200;
        // SAFETY: the call takes numbers only. The file is not one that a program closes.
        assert_eq!(unsafe { libc::dup2(1, OPEN) }, OPEN);
        let (files, _, _) = output_of(&program("sh", &["-c", "ls /dev/fd"]));
        close(OPEN);
        assert!(files.lines().any(|file| file == "0"), "{files}");
        assert!(files.lines().all(|file| file != "200"), "{files}");
    }

    #[test]
    fn should_look_for_a_name_without_a_slash_in_the_path() {
        let of = |name: &str, path| candidates(&CString::new(name).unwrap(), path);
        let path = Some(&b"/bin::/opt/"[..]);
        assert_eq!(of("ls", path), strings(&["/bin/ls", "./ls", "/opt/ls"]));
        assert_eq!(of("ls", None), strings(&["/usr/bin/ls", "/bin/ls"]));
        assert_eq!(of("./ls", path), strings(&["./ls"]));
        assert!(of("", path).is_empty());
    }

    #[test]
    fn should_cut_a_block_into_its_strings() {
        assert_eq!(strings_of(b"a\0\0b c\0"), strings(&["a", "", "b c"]));
        assert!(strings_of(b"").is_empty());
    }
}
