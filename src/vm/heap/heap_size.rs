//! How much the Java heap may hold, in the bytes its objects are measured in
//! ([`object_size`](crate::vm::heap::object_size)).
//!
//! The most it may ever hold is what `-Xmx` sets or, without one, what HotSpot would pick;
//! `Runtime.maxMemory()` reports it. It starts with room for less, and the collector lets it grow
//! as the program turns out to need more (`gc`).

use crate::vm::commons::memory_size::parse_memory_size;
use crate::vm::error::{Error, Result};
use std::sync::{LazyLock, OnceLock};
use sysinfo::{MemoryRefreshKind, RefreshKind, System};
use tracing::warn;

/// The smallest maximum heap HotSpot starts with, refusing a smaller `-Xmx`.
const MIN_MAX_HEAP_SIZE: u64 = 2 * 1024 * 1024;

/// How much the heap may hold before its first collection, unless the maximum is less. HotSpot
/// starts with 1/64 of the physical memory. A small object takes some thirty times its size of
/// the memory of this VM, though, and 8 MB of them a quarter of a gigabyte: it does not let as
/// much garbage pile up before it looks.
const INITIAL_HEAP_SIZE: u64 = 8 * 1024 * 1024;

/// What `-Xmx` set the maximum heap size to, `None` without one.
static XMX: OnceLock<Option<u64>> = OnceLock::new();

/// The upper heap bound HotSpot picks by default (`-XX:MaxRAMPercentage=25`): a quarter of the
/// physical memory, or of the cgroup memory limit on Linux if that is lower. No limit at all if
/// there is no telling how much memory there is. Worked out when first asked for, which a run
/// with `-Xmx` never does.
static DEFAULT_MAX_HEAP_SIZE: LazyLock<u64> = LazyLock::new(|| {
    let refresh_kind = RefreshKind::nothing().with_memory(MemoryRefreshKind::nothing().with_ram());
    let system = match System::new_with_specifics(refresh_kind) {
        Ok(system) => system,
        Err(e) => {
            warn!("Failed to get the physical memory size: {e}");
            return u64::MAX;
        }
    };
    let physical_memory = match system.cgroup_limits() {
        Some(limits) => system.total_memory().min(limits.total_memory),
        None => system.total_memory(),
    };
    physical_memory / 4
});

/// Sets the maximum heap size from the last `-Xmx` among `jvm_options`, or leaves it to the
/// default without one, as HotSpot reads it: a number of bytes, spelt as [`parse_memory_size`]
/// takes it. Every `-Xmx` has to be a size above zero; the one that counts, at least the smallest
/// heap HotSpot starts with. HotSpot then rounds the size up to a multiple of its heap's
/// alignment, which goes by the collector and the page size; the heap here has none, and keeps the
/// size as it is given.
pub(crate) fn init_max_heap_size(jvm_options: &[String]) -> Result<()> {
    XMX.set(xmx(jvm_options)?)
        .map_err(|_| Error::new_execution("Maximum heap size already set"))
}

/// The maximum heap size in bytes: `-Xmx`'s, or the default without one.
pub(crate) fn max_heap_size() -> u64 {
    match XMX.get() {
        Some(Some(size)) => *size,
        _ => *DEFAULT_MAX_HEAP_SIZE,
    }
}

/// How many bytes the heap may hold as it starts: the capacity `Runtime.totalMemory()` reports
/// until the first collection.
pub(crate) fn initial_heap_size() -> u64 {
    INITIAL_HEAP_SIZE.min(max_heap_size())
}

/// The size the last `-Xmx` among `jvm_options` asks for, `None` without one.
fn xmx(jvm_options: &[String]) -> Result<Option<u64>> {
    let mut size = None;
    for option in jvm_options {
        if let Some(value) = option.strip_prefix("-Xmx") {
            size = parse_memory_size(value).filter(|size| *size > 0);
            if size.is_none() {
                return Err(Error::new_execution(&format!(
                    "Invalid maximum heap size: {option}"
                )));
            }
        }
    }
    if size.is_some_and(|size| size < MIN_MAX_HEAP_SIZE) {
        return Err(Error::new_execution("Too small maximum heap"));
    }
    Ok(size)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn xmx_of(jvm_options: &[&str]) -> std::result::Result<Option<u64>, String> {
        let jvm_options: Vec<String> = jvm_options.iter().map(|o| o.to_string()).collect();
        xmx(&jvm_options).map_err(|error| error.to_string())
    }

    #[test]
    fn should_take_the_size_of_the_last_xmx() {
        assert_eq!(xmx_of(&[]), Ok(None));
        assert_eq!(xmx_of(&["-Xss1m", "-Xms1g", "-Xmixed"]), Ok(None));
        assert_eq!(xmx_of(&["-Xmx64m"]), Ok(Some(64 << 20)));
        assert_eq!(xmx_of(&["-Xmx0x4000000"]), Ok(Some(64 << 20)));
        assert_eq!(xmx_of(&["-Xmx2048k"]), Ok(Some(2 << 20)));
        assert_eq!(xmx_of(&["-Xmx1T"]), Ok(Some(1 << 40)));
        assert_eq!(
            xmx_of(&["-Xmx32m", "-Xss1m", "-Xmx64m"]),
            Ok(Some(64 << 20))
        );
        assert_eq!(
            xmx_of(&["-Xmx18446744073709551615"]),
            Ok(Some(u64::MAX)),
            "a limit, not a reservation: any size will do"
        );
    }

    #[test]
    fn should_reject_an_xmx_that_is_not_a_size_above_zero() {
        for option in [
            "-Xmx",
            "-Xmx0",
            "-Xmxabc",
            "-Xmx1x",
            "-Xmx99999999999999999k",
        ] {
            assert_eq!(
                xmx_of(&[option]),
                Err(format!(
                    "Execution Error: Invalid maximum heap size: {option}"
                ))
            );
        }
        // every one of them has to be a size, not only the one that counts
        assert_eq!(
            xmx_of(&["-Xmxabc", "-Xmx64m"]),
            Err("Execution Error: Invalid maximum heap size: -Xmxabc".to_string())
        );
    }

    #[test]
    fn should_reject_a_maximum_heap_below_the_smallest() {
        for option in ["-Xmx1", "-Xmx1m", "-Xmx2047k"] {
            assert_eq!(
                xmx_of(&[option]),
                Err("Execution Error: Too small maximum heap".to_string()),
                "{option}"
            );
        }
        assert_eq!(
            xmx_of(&["-Xmx64m", "-Xmx1m"]),
            Err("Execution Error: Too small maximum heap".to_string())
        );
        // only the one that counts has to be big enough
        assert_eq!(xmx_of(&["-Xmx1m", "-Xmx64m"]), Ok(Some(64 << 20)));
    }
}
