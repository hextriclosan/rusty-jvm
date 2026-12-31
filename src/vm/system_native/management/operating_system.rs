//! The natives of `com.sun.management.internal.OperatingSystemImpl`, and the load of the machine.
//!
//! `sysinfo` tells most of it the same way on every system.

use crate::vm::error::{Error, Result};
use parking_lot::{MappedMutexGuard, Mutex, MutexGuard};
use sysinfo::{Pid, Process, ProcessRefreshKind, ProcessesToUpdate, System};
#[cfg(unix)]
use {crate::vm::heap::heap::HEAP, crate::vm::helper::i64_to_vec};

/// What was last known of the machine. A load is how busy it was since the time before, so what
/// was known then is kept.
static SYSTEM: Mutex<Option<System>> = Mutex::new(None);

/// The [`SYSTEM`], made when somebody first asks. Nothing runs Java or blocks with it in hand.
fn system() -> Result<MappedMutexGuard<'static, System>> {
    let mut system = SYSTEM.lock();
    if system.is_none() {
        let made = System::new();
        let made = made.map_err(|e| Error::new_native(&format!("no data of the machine: {e}")))?;
        *system = Some(made);
    }
    Ok(MutexGuard::map(system, |system| {
        system
            .as_mut()
            .expect("the data of the machine was just made")
    }))
}

/// What `tell` tells of the memory of the machine, as it is now.
fn of_the_memory(tell: impl FnOnce(&System) -> u64) -> Result<i64> {
    let mut system = system()?;
    system.refresh_memory();
    Ok(tell(&system) as i64)
}

/// What `tell` tells of this process, as it is now, and `None` if the system does not say.
fn of_this_process<T>(tell: impl FnOnce(&Process) -> T) -> Result<Option<T>> {
    let mut system = system()?;
    let id = Pid::from_u32(std::process::id());
    let what = ProcessRefreshKind::nothing().with_cpu().with_memory();
    system.refresh_processes_specifics(
        ProcessesToUpdate::Some(&[id]),
        false,
        what.without_tasks(),
    );
    Ok(system.process(id).map(tell))
}

/// A part of the whole, from `percent`: from 0 to 1.
fn part(percent: f32) -> f64 {
    (f64::from(percent) / 100.0).clamp(0.0, 1.0)
}

/// `com.sun.management.internal.OperatingSystemImpl.initialize0()V`
pub(crate) fn initialize0() -> Result<()> {
    Ok(())
}

/// `com.sun.management.internal.OperatingSystemImpl.getTotalMemorySize0()J`
pub(crate) fn get_total_memory_size0(_this: i32) -> Result<i64> {
    of_the_memory(System::total_memory)
}

/// `com.sun.management.internal.OperatingSystemImpl.getFreeMemorySize0()J`
pub(crate) fn get_free_memory_size0(_this: i32) -> Result<i64> {
    of_the_memory(System::free_memory)
}

/// `com.sun.management.internal.OperatingSystemImpl.getTotalSwapSpaceSize0()J`
pub(crate) fn get_total_swap_space_size0(_this: i32) -> Result<i64> {
    of_the_memory(System::total_swap)
}

/// `com.sun.management.internal.OperatingSystemImpl.getFreeSwapSpaceSize0()J`
pub(crate) fn get_free_swap_space_size0(_this: i32) -> Result<i64> {
    of_the_memory(System::free_swap)
}

/// `com.sun.management.internal.OperatingSystemImpl.getCommittedVirtualMemorySize0()J`
pub(crate) fn get_committed_virtual_memory_size0(_this: i32) -> Result<i64> {
    let size = of_this_process(|process| process.virtual_memory() as i64)?;
    Ok(size.unwrap_or(-1))
}

/// `com.sun.management.internal.OperatingSystemImpl.getProcessCpuTime0()J`
///
/// In nanoseconds.
pub(crate) fn get_process_cpu_time0(_this: i32) -> Result<i64> {
    #[cfg(unix)]
    {
        use nix::libc::{clock_gettime, timespec, CLOCK_PROCESS_CPUTIME_ID};
        let mut time = timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        // SAFETY: the call writes the time to where there is room for it.
        let failed = unsafe { clock_gettime(CLOCK_PROCESS_CPUTIME_ID, &mut time) } != 0;
        Ok(match failed {
            true => -1,
            false => time.tv_sec as i64 * 1_000_000_000 + time.tv_nsec as i64,
        })
    }
    #[cfg(not(unix))]
    {
        let millis = of_this_process(|process| process.accumulated_cpu_time() as i64)?;
        Ok(millis.map_or(-1, |millis| millis * 1_000_000))
    }
}

/// `com.sun.management.internal.OperatingSystemImpl.getProcessCpuLoad0()D`
///
/// How much of all processors this process had since the last call: 0 at the first one.
pub(crate) fn get_process_cpu_load0(_this: i32) -> Result<f64> {
    let processors = std::thread::available_parallelism()?.get() as f32;
    let load = of_this_process(|process| part(process.cpu_usage() / processors))?;
    Ok(load.unwrap_or(-1.0))
}

/// `com.sun.management.internal.OperatingSystemImpl.getCpuLoad0()D`
///
/// How busy all processors were since the last call.
pub(crate) fn get_cpu_load0(_this: i32) -> Result<f64> {
    let mut system = system()?;
    system.refresh_cpu_usage();
    Ok(part(system.global_cpu_usage()))
}

/// `com.sun.management.internal.OperatingSystemImpl.getOpenFileDescriptorCount0()J`
#[cfg(unix)]
pub(crate) fn get_open_file_descriptor_count0(_this: i32) -> Result<i64> {
    let count = of_this_process(Process::open_files)?.flatten();
    Ok(count.map_or(-1, |count| count as i64))
}

/// `com.sun.management.internal.OperatingSystemImpl.getMaxFileDescriptorCount0()J`
#[cfg(unix)]
pub(crate) fn get_max_file_descriptor_count0(_this: i32) -> Result<i64> {
    let mut limit = nix::libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // SAFETY: the call writes the limit to where there is room for it.
    let failed = unsafe { nix::libc::getrlimit(nix::libc::RLIMIT_NOFILE, &mut limit) } != 0;
    Ok(if failed { -1 } else { limit.rlim_cur as i64 })
}

/// `jdk.internal.platform.CgroupMetrics.isUseContainerSupport()Z`
///
/// Whether the JDK is to look at the limits of the container the VM is in: it is not.
#[cfg(target_os = "linux")]
pub(crate) fn is_use_container_support() -> Result<bool> {
    Ok(false)
}

/// `jdk.internal.misc.Unsafe.getLoadAverage0([DI)I`
///
/// Gives how many threads of the machine ran or waited for a processor in the last minute, the
/// last five and the last fifteen, up to `count` of the three, and how many of them it gave: -1
/// on a system that does not tell, as Windows.
pub(crate) fn get_load_average0(_this: i32, averages_ref: i32, count: i32) -> Result<i32> {
    #[cfg(unix)]
    {
        let mut averages = [0_f64; 3];
        // SAFETY: the call writes three values at most, and there is room for three.
        let given = unsafe { nix::libc::getloadavg(averages.as_mut_ptr(), count.clamp(0, 3)) };
        for (index, average) in averages.iter().take(given.max(0) as usize).enumerate() {
            let value = i64_to_vec(average.to_bits() as i64);
            HEAP.set_array_value(averages_ref, index as i32, value)?;
        }
        Ok(given)
    }
    #[cfg(not(unix))]
    {
        let _ = (averages_ref, count);
        Ok(-1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_tell_of_the_machine_and_of_this_process() {
        let total = get_total_memory_size0(0).unwrap();
        let free = get_free_memory_size0(0).unwrap();
        assert!(0 < free && free <= total, "{free} of {total}");
        assert!(get_committed_virtual_memory_size0(0).unwrap() > 0);
        // Windows counts the time by its ticks, and this process may be younger than one of them
        let start = std::time::Instant::now();
        while get_process_cpu_time0(0).unwrap() == 0 {
            assert!(start.elapsed().as_secs() < 60, "the time stands still");
        }
        for load in [get_process_cpu_load0(0), get_cpu_load0(0)] {
            assert!((0.0..=1.0).contains(&load.unwrap()));
        }
    }

    #[cfg(unix)]
    #[test]
    fn should_count_a_file_that_is_open() {
        let before = get_open_file_descriptor_count0(0).unwrap();
        let _files: Vec<_> = (0..20).map(|_| tempfile::tempfile().unwrap()).collect();
        // the other tests open and close files too
        assert!(get_open_file_descriptor_count0(0).unwrap() > before);
        assert!(get_max_file_descriptor_count0(0).unwrap() > before);
    }

    #[test]
    fn should_give_a_part_of_the_whole() {
        assert_eq!([part(0.0), part(50.0), part(101.5)], [0.0, 0.5, 1.0]);
    }
}
