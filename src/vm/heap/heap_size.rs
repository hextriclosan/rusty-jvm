//! How much the Java heap may hold, in the bytes its objects are measured in
//! ([`object_size`](crate::vm::heap::object_size)).
//!
//! The most it may ever hold is what `-Xmx` sets or, without one, what HotSpot would pick;
//! `Runtime.maxMemory()` reports it. It starts with room for less, what `-Xms` sets or 8 MB, and
//! the collector lets it grow as the program turns out to need more, and shrink again, though
//! never below what it started with (`gc`).

use crate::vm::commons::memory_size::parse_memory_size;
use crate::vm::error::{Error, Result};
use std::sync::{LazyLock, OnceLock};
use sysinfo::{MemoryRefreshKind, RefreshKind, System};
use tracing::warn;

/// The smallest maximum heap HotSpot starts with, refusing a smaller `-Xmx`.
const MIN_MAX_HEAP_SIZE: u64 = 2 * 1024 * 1024;

/// The smallest heap HotSpot starts with, refusing a smaller `-Xms`.
const MIN_INITIAL_HEAP_SIZE: u64 = 1024 * 1024;

/// How much the heap may hold before its first collection without an `-Xms`, unless the maximum
/// is less. HotSpot starts with 1/64 of the physical memory. A small object takes several times
/// its size of the memory of this VM, though (`docs/object_layout.md`), and 8 MB of them some
/// 50 MB: it does not let as much garbage pile up before it looks.
const INITIAL_HEAP_SIZE: u64 = 8 * 1024 * 1024;

/// What the options set the sizes of the heap to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct Sizes {
    /// What `-Xms` set the initial heap size to, `None` without one that says a size.
    xms: Option<u64>,
    /// What `-Xmx` set the maximum heap size to, `None` without one.
    xmx: Option<u64>,
}

impl Sizes {
    /// The most the heap may ever hold: `-Xmx`'s, or `default`, which is only asked for without
    /// one, and raised to what an `-Xms` asks the heap to start with if that is more.
    fn maximum(&self, default: impl FnOnce() -> u64) -> u64 {
        match self.xmx {
            Some(maximum) => maximum,
            None => default().max(self.xms.unwrap_or(0)),
        }
    }

    /// What a heap that may hold `maximum` starts with: `-Xms`'s, or the default without one.
    fn initial(&self, maximum: u64) -> u64 {
        self.xms.unwrap_or(INITIAL_HEAP_SIZE.min(maximum))
    }
}

static SIZES: OnceLock<Sizes> = OnceLock::new();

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

/// Sets the sizes of the heap from the last `-Xms` and the last `-Xmx` among `jvm_options`, or
/// leaves them to the defaults, as HotSpot reads the options: a number of bytes, spelt as
/// [`parse_memory_size`] takes it. HotSpot then rounds the sizes up to a multiple of its heap's
/// alignment, which goes by the collector and the page size; the heap here has none, and keeps
/// the sizes as they are given.
///
/// - Every `-Xmx` has to be a size above zero; the one that counts, at least the smallest
///   maximum heap HotSpot starts with.
/// - Every `-Xms` has to be a size; the one that counts, at least the smallest heap HotSpot
///   starts with, and no more than the maximum an `-Xmx` sets. A size of zero leaves it to the
///   default, as if there were no `-Xms`.
pub(crate) fn init_heap_sizes(jvm_options: &[String]) -> Result<()> {
    SIZES
        .set(sizes(jvm_options)?)
        .map_err(|_| Error::new_execution("Heap sizes already set"))
}

/// The maximum heap size in bytes: `-Xmx`'s, or the default without one, which is not below what
/// an `-Xms` asks the heap to start with.
pub(crate) fn max_heap_size() -> u64 {
    let sizes = SIZES.get().copied().unwrap_or_default();
    sizes.maximum(|| *DEFAULT_MAX_HEAP_SIZE)
}

/// How many bytes the heap may hold as it starts, and at the least ever after: `-Xms`'s, or the
/// default without one. It is the capacity `Runtime.totalMemory()` reports until the first
/// collection.
pub(crate) fn initial_heap_size() -> u64 {
    let sizes = SIZES.get().copied().unwrap_or_default();
    sizes.initial(max_heap_size())
}

/// The sizes the last `-Xms` and the last `-Xmx` among `jvm_options` ask for. What is wrong with
/// them is told in HotSpot's words and order: an option that is no size first, whichever comes
/// first; then the two sizes against each other; then each against the least it may be.
fn sizes(jvm_options: &[String]) -> Result<Sizes> {
    let mut sizes = Sizes::default();
    for option in jvm_options {
        if let Some(value) = option.strip_prefix("-Xmx") {
            sizes.xmx = parse_memory_size(value).filter(|size| *size > 0);
            if sizes.xmx.is_none() {
                return Err(Error::new_execution(&format!(
                    "Invalid maximum heap size: {option}"
                )));
            }
        } else if let Some(value) = option.strip_prefix("-Xms") {
            let Some(size) = parse_memory_size(value) else {
                return Err(Error::new_execution(&format!(
                    "Invalid initial heap size: {option}"
                )));
            };
            sizes.xms = (size > 0).then_some(size);
        }
    }
    if let (Some(initial), Some(maximum)) = (sizes.xms, sizes.xmx) {
        if initial > maximum {
            return Err(Error::new_execution(
                "Initial heap size set to a larger value than the maximum heap size",
            ));
        }
    }
    if sizes.xmx.is_some_and(|size| size < MIN_MAX_HEAP_SIZE) {
        return Err(Error::new_execution("Too small maximum heap"));
    }
    if sizes.xms.is_some_and(|size| size < MIN_INITIAL_HEAP_SIZE) {
        return Err(Error::new_execution("Too small initial heap"));
    }
    Ok(sizes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sizes_of(jvm_options: &[&str]) -> std::result::Result<Sizes, String> {
        let jvm_options: Vec<String> = jvm_options.iter().map(|o| o.to_string()).collect();
        sizes(&jvm_options).map_err(|error| error.to_string())
    }

    fn xmx_of(jvm_options: &[&str]) -> std::result::Result<Option<u64>, String> {
        sizes_of(jvm_options).map(|sizes| sizes.xmx)
    }

    fn xms_of(jvm_options: &[&str]) -> std::result::Result<Option<u64>, String> {
        sizes_of(jvm_options).map(|sizes| sizes.xms)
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

    #[test]
    fn should_take_the_size_of_the_last_xms() {
        assert_eq!(xms_of(&[]), Ok(None));
        assert_eq!(xms_of(&["-Xss1m", "-Xmx1g", "-Xmixed"]), Ok(None));
        assert_eq!(xms_of(&["-Xms64m"]), Ok(Some(64 << 20)));
        assert_eq!(xms_of(&["-Xms0x4000000"]), Ok(Some(64 << 20)));
        assert_eq!(xms_of(&["-Xms1m"]), Ok(Some(1 << 20)));
        assert_eq!(
            xms_of(&["-Xmx32m", "-Xms64m", "-Xms16m"]),
            Ok(Some(16 << 20))
        );
        // as much as the maximum is not more than it
        assert_eq!(
            sizes_of(&["-Xms64m", "-Xmx64m"]),
            Ok(Sizes {
                xms: Some(64 << 20),
                xmx: Some(64 << 20)
            })
        );
    }

    #[test]
    fn should_take_an_xms_of_zero_for_none() {
        assert_eq!(xms_of(&["-Xms0"]), Ok(None));
        assert_eq!(xms_of(&["-Xms64m", "-Xms0"]), Ok(None));
        assert_eq!(xms_of(&["-Xms0", "-Xms64m"]), Ok(Some(64 << 20)));
    }

    #[test]
    fn should_size_the_heap_by_the_options_or_the_defaults() {
        const M: u64 = 1024 * 1024;
        let sizes = |xms: Option<u64>, xmx: Option<u64>| Sizes { xms, xmx };
        let unasked = || -> u64 { panic!("the default is not asked for with an -Xmx") };

        // the maximum: -Xmx's, or the default, which makes way for a larger -Xms
        assert_eq!(sizes(None, Some(64 * M)).maximum(unasked), 64 * M);
        assert_eq!(sizes(Some(16 * M), Some(64 * M)).maximum(unasked), 64 * M);
        assert_eq!(sizes(None, None).maximum(|| 4096 * M), 4096 * M);
        assert_eq!(sizes(Some(16 * M), None).maximum(|| 4096 * M), 4096 * M);
        assert_eq!(sizes(Some(8192 * M), None).maximum(|| 4096 * M), 8192 * M);

        // what it starts with: -Xms's, or 8 MB, or the maximum if that is less
        assert_eq!(sizes(Some(64 * M), None).initial(4096 * M), 64 * M);
        assert_eq!(sizes(Some(M), Some(64 * M)).initial(64 * M), M);
        assert_eq!(sizes(None, None).initial(4096 * M), 8 * M);
        assert_eq!(sizes(None, Some(2 * M)).initial(2 * M), 2 * M);
    }

    #[test]
    fn should_reject_an_xms_that_is_not_a_size() {
        for option in ["-Xms", "-Xmsabc", "-Xms1x", "-Xms99999999999999999k"] {
            assert_eq!(
                xms_of(&[option]),
                Err(format!(
                    "Execution Error: Invalid initial heap size: {option}"
                ))
            );
        }
        // every one of them has to be a size, not only the one that counts
        assert_eq!(
            xms_of(&["-Xms1x", "-Xms64m"]),
            Err("Execution Error: Invalid initial heap size: -Xms1x".to_string())
        );
        // and the first option that is none is the one named
        assert_eq!(
            sizes_of(&["-Xmx1x", "-Xms1x"]),
            Err("Execution Error: Invalid maximum heap size: -Xmx1x".to_string())
        );
        assert_eq!(
            sizes_of(&["-Xms1x", "-Xmx1x"]),
            Err("Execution Error: Invalid initial heap size: -Xms1x".to_string())
        );
    }

    #[test]
    fn should_reject_an_initial_heap_below_the_smallest() {
        for option in ["-Xms1", "-Xms512k", "-Xms1048575"] {
            assert_eq!(
                xms_of(&[option]),
                Err("Execution Error: Too small initial heap".to_string()),
                "{option}"
            );
        }
        // only the one that counts has to be big enough
        assert_eq!(xms_of(&["-Xms512k", "-Xms64m"]), Ok(Some(64 << 20)));
        assert_eq!(
            xms_of(&["-Xms64m", "-Xms512k"]),
            Err("Execution Error: Too small initial heap".to_string())
        );
    }

    #[test]
    fn should_reject_an_initial_heap_above_the_maximum() {
        let above = "Execution Error: Initial heap size set to a larger value than the maximum \
                     heap size";
        assert_eq!(sizes_of(&["-Xms64m", "-Xmx32m"]), Err(above.to_string()));
        assert_eq!(sizes_of(&["-Xmx32m", "-Xms64m"]), Err(above.to_string()));
        // told before either of them is found too small
        assert_eq!(sizes_of(&["-Xms3m", "-Xmx1m"]), Err(above.to_string()));
        assert_eq!(sizes_of(&["-Xms512k", "-Xmx256k"]), Err(above.to_string()));
        // and of the two that are, the maximum is told
        assert_eq!(
            sizes_of(&["-Xms512k", "-Xmx1m"]),
            Err("Execution Error: Too small maximum heap".to_string())
        );
        // the last of each is what counts
        assert!(sizes_of(&["-Xms2m", "-Xmx1m", "-Xmx64m"]).is_ok());
        assert!(sizes_of(&["-Xmx32m", "-Xms64m", "-Xms16m"]).is_ok());
    }
}
