//! What the system tells of the thread that a Java thread runs on: the time it had a processor.

use std::time::Duration;

/// A thread of the system by the number the system has for it. Asking for one that has ended
/// gives nothing, or what a later thread of the same number has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct OsThread(Id);

#[cfg(target_os = "macos")]
type Id = nix::libc::mach_port_t;
#[cfg(target_os = "linux")]
type Id = nix::libc::pid_t;
#[cfg(windows)]
type Id = u32;

impl OsThread {
    /// The number that the system has for the thread.
    pub(crate) fn id(self) -> i64 {
        i64::from(self.0)
    }
}

/// For how long a thread had a processor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CpuTime {
    /// In the program and in the system.
    pub(crate) total: Duration,
    /// In the program alone.
    pub(crate) user: Duration,
}

#[cfg(target_os = "macos")]
impl OsThread {
    /// The calling thread.
    pub(crate) fn current() -> Self {
        // SAFETY: the two calls take no memory of the caller.
        Self(unsafe { nix::libc::pthread_mach_thread_np(nix::libc::pthread_self()) })
    }

    /// The time it had a processor, `None` if the system does not say.
    pub(crate) fn cpu_time(self) -> Option<CpuTime> {
        use nix::libc::{
            integer_t, mach_msg_type_number_t, thread_basic_info, thread_info, time_value_t,
            KERN_SUCCESS, THREAD_BASIC_INFO,
        };
        let mut info = std::mem::MaybeUninit::<thread_basic_info>::zeroed();
        let mut count =
            (size_of::<thread_basic_info>() / size_of::<integer_t>()) as mach_msg_type_number_t;
        // SAFETY: the call writes `count` integers at most, for which there is room, and all
        // zeros is a value of the type.
        let info = unsafe {
            let what = THREAD_BASIC_INFO as u32;
            if thread_info(self.0, what, info.as_mut_ptr().cast(), &mut count) != KERN_SUCCESS {
                return None;
            }
            info.assume_init()
        };
        let time = |time: time_value_t| {
            Duration::from_secs(time.seconds as u64)
                + Duration::from_micros(time.microseconds as u64)
        };
        let (user, system) = (time(info.user_time), time(info.system_time));
        Some(CpuTime {
            total: user + system,
            user,
        })
    }
}

#[cfg(target_os = "linux")]
impl OsThread {
    /// The calling thread.
    pub(crate) fn current() -> Self {
        // SAFETY: the call takes nothing.
        Self(unsafe { nix::libc::gettid() })
    }

    /// The time it had a processor, `None` if the system does not say.
    pub(crate) fn cpu_time(self) -> Option<CpuTime> {
        // the clock of the thread, as `pthread_getcpuclockid` makes it of the number
        let clock = (!self.0 << 3) | 6;
        let mut time = nix::libc::timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        // SAFETY: the call writes the time to where there is room for it.
        if unsafe { nix::libc::clock_gettime(clock as nix::libc::clockid_t, &mut time) } != 0 {
            return None;
        }
        let stat = std::fs::read_to_string(format!("/proc/self/task/{}/stat", self.0)).ok()?;
        // SAFETY: the call takes a number only.
        let ticks_of_a_second = unsafe { nix::libc::sysconf(nix::libc::_SC_CLK_TCK) };
        let ticks = user_ticks(&stat)?;
        let user = Duration::from_millis(ticks * 1000 / u64::try_from(ticks_of_a_second).ok()?);
        Some(CpuTime {
            total: Duration::new(time.tv_sec as u64, time.tv_nsec as u32),
            user,
        })
    }
}

/// The time in the program, in ticks, as the file `stat` of a thread has it: the 14th field. The
/// second one is the name of the thread in parentheses, which can have spaces and parentheses.
#[cfg(any(target_os = "linux", test))]
fn user_ticks(stat: &str) -> Option<u64> {
    let (_, after_the_name) = stat.rsplit_once(')')?;
    after_the_name.split_whitespace().nth(11)?.parse().ok()
}

#[cfg(windows)]
impl OsThread {
    /// The calling thread.
    pub(crate) fn current() -> Self {
        // SAFETY: the call takes nothing.
        Self(unsafe { winapi::um::processthreadsapi::GetCurrentThreadId() })
    }

    /// The time it had a processor, `None` if the system does not say.
    pub(crate) fn cpu_time(self) -> Option<CpuTime> {
        use winapi::shared::minwindef::FILETIME;
        use winapi::um::handleapi::CloseHandle;
        use winapi::um::processthreadsapi::{GetThreadTimes, OpenThread};
        use winapi::um::winnt::THREAD_QUERY_INFORMATION;
        let none = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        let (mut created, mut ended, mut kernel, mut user) = (none, none, none, none);
        // SAFETY: the handle is this function's, which closes it, and there is room for the times.
        let told = unsafe {
            let thread = OpenThread(THREAD_QUERY_INFORMATION, 0, self.0);
            if thread.is_null() {
                return None;
            }
            let told = GetThreadTimes(thread, &mut created, &mut ended, &mut kernel, &mut user);
            CloseHandle(thread);
            told != 0
        };
        // in units of 100 nanoseconds
        let time = |time: FILETIME| {
            let units = u64::from(time.dwHighDateTime) << 32 | u64::from(time.dwLowDateTime);
            Duration::from_nanos(units * 100)
        };
        told.then(|| CpuTime {
            total: time(kernel) + time(user),
            user: time(user),
        })
    }
}

/// Names the calling thread `name` in the system, as much of it as the system takes.
#[cfg(unix)]
pub(crate) fn name_current(name: &str) {
    /// The bytes of a name, without the zero after it.
    const MOST: usize = if cfg!(target_os = "linux") { 15 } else { 63 };
    let name = name.replace('\0', "");
    let name = &name[..name.floor_char_boundary(MOST)];
    let name = std::ffi::CString::new(name).expect("the zeros were taken out");
    // SAFETY: the name ends with a zero, and has a length that the system takes. If it does not
    // take it for another reason, the thread keeps the name it has.
    unsafe {
        #[cfg(target_os = "linux")]
        nix::libc::pthread_setname_np(nix::libc::pthread_self(), name.as_ptr());
        #[cfg(target_os = "macos")]
        nix::libc::pthread_setname_np(name.as_ptr());
    }
}

/// Threads of Windows get no name.
#[cfg(windows)]
pub(crate) fn name_current(_name: &str) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn should_name_a_thread_with_what_the_system_takes() {
        let name = || {
            let mut name = [0; 128];
            // SAFETY: there is room for a name of the length that is told.
            unsafe {
                let this = nix::libc::pthread_self();
                nix::libc::pthread_getname_np(this, name.as_mut_ptr(), name.len());
                std::ffi::CStr::from_ptr(name.as_ptr())
                    .to_str()
                    .unwrap()
                    .to_owned()
            }
        };
        std::thread::spawn(move || {
            name_current("a reader");
            assert_eq!(name(), "a reader");
            let long = "a name that is long for each of the systems ".repeat(3);
            name_current(&long);
            assert!(name().len() >= 15 && long.starts_with(&name()));
        })
        .join()
        .unwrap();
    }
    use std::time::Instant;

    #[test]
    fn should_tell_for_how_long_a_thread_had_a_processor() {
        let thread = OsThread::current();
        let before = thread.cpu_time().unwrap();
        let start = Instant::now();
        while thread.cpu_time().unwrap().total < before.total + Duration::from_millis(30) {
            assert!(
                start.elapsed() < Duration::from_secs(60),
                "the time stands still"
            );
        }
        // another thread asks for the time of this one
        let of_this = std::thread::spawn(move || thread.cpu_time().unwrap()).join();
        assert!(of_this.unwrap().total > before.total);
    }

    #[test]
    fn should_find_the_time_after_any_name_of_a_thread() {
        let stat = "77 (a (b) c) S 1 2 3 4 5 6 7 8 9 10 250 30 0 0";
        assert_eq!(user_ticks(stat), Some(250));
        assert_eq!(user_ticks("77 (short) S 1"), None);
    }
}
