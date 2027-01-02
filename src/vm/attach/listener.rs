//! The signal by which a tool asks for the listener, and the listener: a thread that answers the
//! commands of the tools, one after the other, on a socket of the file system.

use super::commands;
use super::thread_dump;
use crate::vm::execution_engine::executor::Executor;
use crate::vm::execution_engine::string_pool_helper::StringPoolHelper;
use crate::vm::execution_engine::thread_stack;
use crate::vm::jni::java_thread::JavaThread;
use crate::vm::method_area::method_area::with_method_area;
use crate::vm::perf_data;
use crate::vm::system_native::properties_provider::properties::tmp_dir;
use crate::vm::{safepoint, threads};
use nix::libc;
use std::fs;
use std::io::{self, Read, Write};
use std::os::fd::IntoRawFd;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::time::Duration;
use tracing::{debug, warn};

/// The version of what a tool sends first. HotSpot has a second one since JDK 24, and its tools
/// go on with this one if a VM does not know the command that asks for it.
const VERSION: &str = "1";

/// How many arguments each command of that version has. Those that it does not need are empty.
const ARGUMENTS: usize = 3;

/// The longest version, command or argument.
const LONGEST: usize = 16 * 1024;

/// What a tool knows for "another version of the protocol".
const BAD_VERSION: i32 = 101;

/// For how long a tool may keep the others waiting before it has sent its command.
const PATIENCE: Duration = Duration::from_secs(10);

/// The end of the pipe that the handler of the signal writes to. -1 before there is one.
static SIGNALLED: AtomicI32 = AtomicI32::new(-1);

/// Whether the socket is there.
static LISTENS: AtomicBool = AtomicBool::new(false);

/// The handler of SIGQUIT: only what a handler may do. It wakes the dispatcher.
extern "C" fn on_signal(_signal: libc::c_int) {
    let byte = 1u8;
    // SAFETY: `write` may be called in a handler of a signal, and the pipe is never closed. What
    // the interrupted code sees of `errno` is as it was.
    unsafe {
        let errno = errno();
        let before = *errno;
        libc::write(
            SIGNALLED.load(Ordering::Relaxed),
            std::ptr::from_ref(&byte).cast(),
            1,
        );
        *errno = before;
    }
}

/// Where the `errno` of the calling thread is.
unsafe fn errno() -> *mut libc::c_int {
    #[cfg(target_os = "macos")]
    return libc::__error();
    #[cfg(not(target_os = "macos"))]
    return libc::__errno_location();
}

/// Catches SIGQUIT from here on, and tells the tools whether they can attach.
pub(super) fn start(can_attach: bool) -> io::Result<()> {
    // of a process that had this number before, and was killed
    let _ = fs::remove_file(socket_path());

    let (signals, signalled) = io::pipe()?;
    SIGNALLED.store(signalled.into_raw_fd(), Ordering::Relaxed);
    thread_stack::spawn(thread_stack::stack_size(), move || {
        dispatch(signals, can_attach)
    })?;

    // SAFETY: the handler is a function of the type that the system calls, and the rest of the
    // structure is valid as zeros: no signal is blocked meanwhile but this one.
    unsafe {
        let mut action: libc::sigaction = std::mem::zeroed();
        action.sa_sigaction = on_signal as extern "C" fn(libc::c_int) as usize;
        action.sa_flags = libc::SA_RESTART;
        libc::sigemptyset(&mut action.sa_mask);
        if libc::sigaction(libc::SIGQUIT, &action, std::ptr::null_mut()) != 0 {
            return Err(io::Error::last_os_error());
        }
    }
    perf_data::tell_that_tools_can_attach(can_attach);
    Ok(())
}

/// Has the calling thread take SIGQUIT, or leave it to others.
pub(super) fn take_the_signal(takes: bool) {
    let how = match takes {
        true => libc::SIG_UNBLOCK,
        false => libc::SIG_BLOCK,
    };
    // SAFETY: the set is made by `sigemptyset` before it is read.
    unsafe {
        let mut signals = std::mem::MaybeUninit::<libc::sigset_t>::uninit();
        libc::sigemptyset(signals.as_mut_ptr());
        libc::sigaddset(signals.as_mut_ptr(), libc::SIGQUIT);
        libc::pthread_sigmask(how, signals.as_ptr(), std::ptr::null_mut());
    }
}

/// Removes the socket, if there is one.
pub(super) fn end() {
    if LISTENS.swap(false, Ordering::Relaxed) {
        let _ = fs::remove_file(socket_path());
    }
}

/// What the thread does that waits for the signal: it starts the listener for a tool that asks for
/// it, and writes the dump of the threads for anyone else.
fn dispatch(mut signals: impl Read, can_attach: bool) {
    take_the_signal(true);
    let mut byte = [0];
    while signals.read_exact(&mut byte).is_ok() {
        if can_attach && is_asked_to_listen() {
            if let Err(error) = listen() {
                warn!("no tool can attach to this VM: {error}");
            }
        } else {
            let attached = safepoint::attach(None);
            let dump = thread_dump::thread_dump();
            drop(attached);
            // a standard output that is gone is no reason to end the program
            let mut stdout = io::stdout().lock();
            let _ = stdout.write_all(dump.as_bytes());
            let _ = stdout.flush();
        }
    }
}

/// The socket that the tools look for.
fn socket_path() -> PathBuf {
    Path::new(tmp_dir()).join(format!(".java_pid{}", std::process::id()))
}

/// Whether a tool of the user of this process left the file by which it asks for the listener. It
/// is in the working directory of the process or in the directory for temporary files.
fn is_asked_to_listen() -> bool {
    let name = format!(".attach_pid{}", std::process::id());
    [Path::new("."), Path::new(tmp_dir())]
        .iter()
        .any(|directory| is_mine(&directory.join(&name)))
}

/// Whether the file is there and belongs to the user of this process.
fn is_mine(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|file| file.uid() == nix::unistd::geteuid().as_raw())
}

/// Starts the listener, unless it listens and its socket is there.
fn listen() -> io::Result<()> {
    let path = socket_path();
    if LISTENS.load(Ordering::Relaxed) && path.exists() {
        return Ok(());
    }
    // the tools take the socket for ready as soon as it has its name
    let not_ready = path.with_extension("tmp");
    let _ = fs::remove_file(&not_ready);
    let socket = UnixListener::bind(&not_ready)?;
    fs::set_permissions(&not_ready, fs::Permissions::from_mode(0o600))?;
    fs::rename(&not_ready, &path)?;
    LISTENS.store(true, Ordering::Relaxed);
    thread_stack::spawn(thread_stack::stack_size(), move || answer_all(&socket))?;
    Ok(())
}

/// What the listener does: it is a thread of Java, `Attach Listener`, as the commands run Java.
fn answer_all(socket: &UnixListener) {
    let _attached = safepoint::attach(None);
    let is_up = with_method_area(|area| area.system_thread_group_id()).and_then(|group_ref| {
        let name_ref = StringPoolHelper::get_string("Attach Listener")?;
        let thread_ref = Executor::attach_current_thread(group_ref, name_ref)?;
        threads::make_daemon(thread_ref)
    });
    if let Err(error) = is_up {
        warn!("no tool can attach to this VM: {error}");
        return;
    }
    let in_flight = JavaThread::in_flight();
    loop {
        let request = safepoint::blocking(|| {
            let (mut tool, _) = socket.accept()?;
            let request = match is_allowed(&tool)? {
                true => read_request(&mut tool)?,
                false => return Ok(None),
            };
            io::Result::Ok(Some((tool, request)))
        });
        match request {
            Ok(Some((mut tool, request))) => {
                let (status, text) = match request {
                    Some(request) => answer(&request),
                    None => (BAD_VERSION, String::new()),
                };
                in_flight.release();
                // a tool that is gone does not want the answer
                let _ = safepoint::blocking(|| {
                    tool.write_all(format!("{status}\n").as_bytes())?;
                    tool.write_all(text.as_bytes())
                });
            }
            Ok(None) => debug!("a process of another user asked this VM"),
            // the next tool is another matter
            Err(error) => {
                debug!("a tool asked nothing: {error}");
                safepoint::blocking(|| std::thread::sleep(Duration::from_millis(10)));
            }
        }
    }
}

/// Whether the process at the other end is one of the user of this process, or of `root`.
fn is_allowed(tool: &UnixStream) -> io::Result<bool> {
    let user = user_of(tool)?;
    Ok(user == 0 || user == nix::unistd::geteuid().as_raw())
}

#[cfg(target_os = "macos")]
fn user_of(tool: &UnixStream) -> io::Result<u32> {
    use std::os::fd::AsRawFd;
    let (mut user, mut group) = (0, 0);
    // SAFETY: the call writes the two numbers.
    match unsafe { libc::getpeereid(tool.as_raw_fd(), &mut user, &mut group) } {
        0 => Ok(user),
        _ => Err(io::Error::last_os_error()),
    }
}

#[cfg(not(target_os = "macos"))]
fn user_of(tool: &UnixStream) -> io::Result<u32> {
    use std::os::fd::AsRawFd;
    let mut peer = libc::ucred {
        pid: 0,
        uid: 0,
        gid: 0,
    };
    let mut size = size_of::<libc::ucred>() as libc::socklen_t;
    // SAFETY: the call writes `size` bytes at most, which is what `peer` has room for.
    let result = unsafe {
        libc::getsockopt(
            tool.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            std::ptr::from_mut(&mut peer).cast(),
            &mut size,
        )
    };
    match result {
        0 => Ok(peer.uid),
        _ => Err(io::Error::last_os_error()),
    }
}

/// A command and its arguments.
#[derive(Debug, PartialEq, Eq)]
struct Request {
    command: String,
    arguments: Vec<String>,
}

/// Reads what a tool sends. `None` if it is of another version of the protocol.
fn read_request(tool: &mut UnixStream) -> io::Result<Option<Request>> {
    tool.set_read_timeout(Some(PATIENCE))?;
    request_from(&mut io::BufReader::new(tool))
}

fn request_from(from: &mut impl io::BufRead) -> io::Result<Option<Request>> {
    if string_from(from)? != VERSION {
        return Ok(None);
    }
    let command = string_from(from)?;
    let arguments = (0..ARGUMENTS).map(|_| string_from(from));
    Ok(Some(Request {
        command,
        arguments: arguments.collect::<io::Result<_>>()?,
    }))
}

/// A string that ends with a zero.
fn string_from(from: &mut impl io::BufRead) -> io::Result<String> {
    let mut bytes = Vec::new();
    io::BufRead::read_until(&mut from.take(LONGEST as u64), 0, &mut bytes)?;
    match bytes.pop() {
        Some(0) => Ok(String::from_utf8_lossy(&bytes).into_owned()),
        _ => Err(io::ErrorKind::InvalidData.into()),
    }
}

/// Does what `request` asks for. Returns the status that the tool gets, 0 for a command that was
/// done, and the text that goes with it.
fn answer(request: &Request) -> (i32, String) {
    match commands::attach_command(&request.command, &request.arguments) {
        Ok(text) => (0, text),
        Err(reason) => (-1, reason),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(bytes: &[u8]) -> io::Result<Option<Request>> {
        request_from(&mut &bytes[..])
    }

    #[test]
    fn should_read_a_command_with_its_arguments() {
        let request = read(b"1\0jcmd\0VM.version\0\0\0").unwrap().unwrap();
        assert_eq!(request.command, "jcmd");
        assert_eq!(request.arguments, ["VM.version", "", ""]);
    }

    #[test]
    fn should_refuse_another_version_and_what_is_cut_off() {
        assert_eq!(read(b"2\0100\0jcmd\0").unwrap(), None);
        assert!(read(b"1\0jcmd\0VM.version\0").is_err());
        assert!(read(b"").is_err());
        let endless = [vec![b'1', 0], vec![b'x'; 2 * LONGEST]].concat();
        assert!(read(&endless).is_err());
    }

    #[test]
    fn should_know_a_process_of_its_own_user() {
        let (one, _other) = UnixStream::pair().unwrap();
        assert!(is_allowed(&one).unwrap());
    }

    #[test]
    fn should_take_a_file_of_its_own_user_only() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("file");
        assert!(!is_mine(&path));
        fs::write(&path, "").unwrap();
        assert!(is_mine(&path));
    }
}
