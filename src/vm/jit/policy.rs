//! When a method is compiled: the options that turn the compiler on and set its threshold, and
//! the counter of a method.

use super::runtime::Compiled;
use crate::vm::error::{Error, Result};
use crate::vm::stack::stack_frame::FrameMethod;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::OnceLock;

/// How many calls and loop rounds make a method hot, unless `-XX:CompileThreshold` says.
///
/// To compile a method takes a fifth of a millisecond, which is four to five million machine
/// instructions, and a round of a loop in machine code saves some hundreds: a method has to
/// run some thousands of rounds more for its code to give back what it took. A program that
/// does nothing but start takes the least with a threshold of 5,000, and then what it takes
/// interpreted. With 1,000 it compiles 37 methods for 5 and takes 5.5% more, and with 20,000
/// it interprets what it would gain by (`docs/jit.md` §10, step 1.9).
const DEFAULT_THRESHOLD: u32 = 5_000;

/// The largest threshold that `-XX:CompileThreshold` takes: HotSpot's.
const MAX_THRESHOLD: i64 = 1_073_741_823;

/// What the options ask of the compiler.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Policy {
    /// Whether the compiler is on.
    on: bool,
    /// How many calls and loop rounds make a method hot. It is 1 at the least.
    threshold: u32,
}

impl Policy {
    /// What `jvm_options` and `advanced_jvm_options` ask for. The last of a kind counts, as on
    /// HotSpot.
    ///
    /// - `-Xjit` turns the compiler on and `-Xint` turns it off: the later of the two counts.
    /// - `-Xcomp` makes a method hot at its first call. It does not turn the compiler on.
    /// - `-XX:CompileThreshold=<n>` sets how many calls and loop rounds make a method hot. A
    ///   threshold of 0 is one of 1: a method cannot be hot before it is called. It does not
    ///   turn the compiler on, and `-Xcomp` goes before it.
    fn read(jvm_options: &[String], advanced_jvm_options: &[String]) -> Result<Self> {
        let (mut on, mut every_method) = (false, false);
        for option in jvm_options {
            match option.as_str() {
                "-Xjit" => on = true,
                "-Xint" => on = false,
                "-Xcomp" => every_method = true,
                _ => {}
            }
        }
        let mut threshold = DEFAULT_THRESHOLD;
        for option in advanced_jvm_options {
            if let Some(option) = option.strip_prefix("-XX:") {
                if let Some(value) = option.strip_prefix("CompileThreshold=") {
                    threshold = threshold_of(option, value)?;
                }
            }
        }
        if every_method {
            threshold = 1;
        }
        Ok(Self {
            on,
            threshold: threshold.max(1),
        })
    }
}

/// The threshold that `value` is, the text after `CompileThreshold=` in `option`. What is
/// wrong with it is told in HotSpot's words.
fn threshold_of(option: &str, value: &str) -> Result<u32> {
    let threshold: i64 = value.parse().map_err(|_| {
        Error::new_execution(&format!("Improperly specified VM option '{option}'"))
    })?;
    if !(0..=MAX_THRESHOLD).contains(&threshold) {
        return Err(Error::new_execution(&format!(
            "CompileThreshold ({threshold}) must be between 0 and {MAX_THRESHOLD}"
        )));
    }
    Ok(threshold as u32)
}

/// Whether the compiler is on. The interpreter asks at each call and at each backward branch,
/// so the answer is a flag of its own, apart from the rest of the policy.
static ON: AtomicBool = AtomicBool::new(false);

/// The policy of this run of the VM, once [`init`] has read it.
static POLICY: OnceLock<Policy> = OnceLock::new();

/// Reads the policy from the options of the VM.
pub(super) fn init(jvm_options: &[String], advanced_jvm_options: &[String]) -> Result<()> {
    let policy = Policy::read(jvm_options, advanced_jvm_options)?;
    POLICY
        .set(policy)
        .map_err(|_| Error::new_execution("The options of the compiler are already set"))?;
    ON.store(policy.on, Ordering::Relaxed);
    Ok(())
}

/// Turns the compiler off, as the VM starts: for a VM that has none to turn on.
pub(super) fn turn_off() {
    ON.store(false, Ordering::Relaxed);
}

/// Whether the compiler is on.
#[inline(always)]
pub(super) fn on() -> bool {
    #[cfg(test)]
    if ON_FOR_THIS_TEST.with(std::cell::Cell::get) {
        return true;
    }
    ON.load(Ordering::Relaxed)
}

#[cfg(test)]
thread_local! {
    /// Whether the compiler is on for the unit test that this thread runs. The VM of the unit
    /// tests is started with no option, and a test that turned its compiler on would turn it
    /// on for the tests of the other threads.
    static ON_FOR_THIS_TEST: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Turns the compiler on for the unit test that this thread runs: a branch backward then
/// leaves its note on the frame. Nothing is compiled by it, as the VM of the unit tests has
/// no threshold.
#[cfg(test)]
pub(crate) fn turn_on_for_this_test() {
    ON_FOR_THIS_TEST.with(|on| on.set(true));
}

/// Counts a call or a loop round of `method`, with the compiler on, and has the method compiled
/// when that makes it hot. It is out of line: until the compiler is the default, a program that
/// gets here asked for it.
#[cold]
pub(super) fn count(method: &FrameMethod) {
    let Some(policy) = POLICY.get() else {
        return;
    };
    if method.jit().count(policy.threshold) {
        super::compile(method);
    }
}

/// What the compiler keeps for a method: how many of its calls and loop rounds were counted,
/// and its code, once it has any.
pub(crate) struct OfMethod {
    count: AtomicU32,
    /// The machine code of the method. A method is compiled once, by the thread whose count
    /// made it hot, and the code is there for as long as the VM runs.
    code: OnceLock<Compiled>,
}

impl std::fmt::Debug for OfMethod {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OfMethod")
            .field("count", &self.count)
            .field("compiled", &self.code.get().is_some())
            .finish()
    }
}

/// The count of a method that is never hot. No threshold is that large.
const NEVER: u32 = u32::MAX;

impl OfMethod {
    /// Of a method that no call and no loop round was counted of yet.
    pub(crate) const fn new() -> Self {
        Self {
            count: AtomicU32::new(0),
            code: OnceLock::new(),
        }
    }

    /// Of a method that is never hot: a native one, which has no code to compile.
    pub(crate) const fn never() -> Self {
        Self {
            count: AtomicU32::new(NEVER),
            code: OnceLock::new(),
        }
    }

    /// The code of the method, if it was compiled.
    pub(crate) fn compiled(&self) -> Option<&Compiled> {
        self.code.get()
    }

    /// Keeps `compiled` as the code of the method. A method has its first code for good.
    pub(super) fn keep(&self, compiled: Compiled) {
        let _ = self.code.set(compiled);
    }

    /// Adds one to the count, and tells whether that made the method hot: the count got to
    /// `threshold` by it. It tells so once, however many threads count at the same time, and a
    /// method that is hot is counted no more.
    fn count(&self, threshold: u32) -> bool {
        if self.count.load(Ordering::Relaxed) >= threshold {
            return false;
        }
        // Each thread that got here adds its one, so the count can pass the threshold by as many
        // as there are threads. Only one of them makes it the threshold.
        self.count.fetch_add(1, Ordering::Relaxed) + 1 == threshold
    }

    /// How many calls and loop rounds were counted.
    #[cfg(test)]
    pub(crate) fn counted(&self) -> u32 {
        self.count.load(Ordering::Relaxed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rstest::rstest;

    fn policy_of(jvm_options: &[&str], advanced_jvm_options: &[&str]) -> Result<Policy> {
        let owned = |options: &[&str]| options.iter().map(|o| o.to_string()).collect::<Vec<_>>();
        Policy::read(&owned(jvm_options), &owned(advanced_jvm_options))
    }

    #[rstest]
    #[case::no_option(&[], false)]
    #[case::jit(&["-Xjit"], true)]
    #[case::int(&["-Xint"], false)]
    #[case::int_after_jit(&["-Xjit", "-Xint"], false)]
    #[case::jit_after_int(&["-Xint", "-Xjit"], true)]
    #[case::the_last_of_many(&["-Xjit", "-Xint", "-Xmx64m", "-Xjit", "-Xlog:jit"], true)]
    #[case::comp_alone(&["-Xcomp"], false)]
    #[case::comp_with_jit(&["-Xcomp", "-Xjit"], true)]
    #[case::comp_after_int(&["-Xjit", "-Xint", "-Xcomp"], false)]
    #[case::the_log_alone(&["-Xlog:jit"], false)]
    #[case::other_options(&["-Xmx64m", "-Xss1m", "-Xjitter", "-Xinterpreted"], false)]
    fn should_turn_the_compiler_on_and_off_by_its_options(
        #[case] jvm_options: &[&str],
        #[case] on: bool,
    ) {
        assert_eq!(policy_of(jvm_options, &[]).unwrap().on, on);
    }

    #[rstest]
    #[case::no_option(&[], &[], 5_000)]
    #[case::jit_alone(&["-Xjit"], &[], 5_000)]
    #[case::set(&["-Xjit"], &["-XX:CompileThreshold=2"], 2)]
    #[case::set_with_the_compiler_off(&[], &["-XX:CompileThreshold=2"], 2)]
    #[case::the_last_of_two(&["-Xjit"], &["-XX:CompileThreshold=2", "-XX:CompileThreshold=70"], 70)]
    #[case::among_others(&["-Xjit"], &["-XX:+GCStressAtSafepoints", "-XX:CompileThreshold=5", "-XX:-UseG1GC"], 5)]
    #[case::the_largest(&["-Xjit"], &["-XX:CompileThreshold=1073741823"], 1_073_741_823)]
    #[case::zero_is_one(&["-Xjit"], &["-XX:CompileThreshold=0"], 1)]
    #[case::every_method(&["-Xjit", "-Xcomp"], &[], 1)]
    #[case::every_method_whatever_the_threshold(&["-Xcomp", "-Xjit"], &["-XX:CompileThreshold=500"], 1)]
    #[case::another_option_that_starts_alike(&["-Xjit"], &["-XX:CompileThresholdScaling=2"], 5_000)]
    fn should_take_the_threshold_from_its_options(
        #[case] jvm_options: &[&str],
        #[case] advanced_jvm_options: &[&str],
        #[case] threshold: u32,
    ) {
        let policy = policy_of(jvm_options, advanced_jvm_options).unwrap();
        assert_eq!(policy.threshold, threshold);
    }

    #[rstest]
    #[case::no_number(
        "-XX:CompileThreshold=abc",
        "Improperly specified VM option 'CompileThreshold=abc'"
    )]
    #[case::nothing(
        "-XX:CompileThreshold=",
        "Improperly specified VM option 'CompileThreshold='"
    )]
    #[case::a_fraction(
        "-XX:CompileThreshold=1.5",
        "Improperly specified VM option 'CompileThreshold=1.5'"
    )]
    #[case::too_long_for_a_number(
        "-XX:CompileThreshold=99999999999999999999",
        "Improperly specified VM option 'CompileThreshold=99999999999999999999'"
    )]
    #[case::below_zero(
        "-XX:CompileThreshold=-1",
        "CompileThreshold (-1) must be between 0 and 1073741823"
    )]
    #[case::too_large(
        "-XX:CompileThreshold=1073741824",
        "CompileThreshold (1073741824) must be between 0 and 1073741823"
    )]
    fn should_refuse_a_threshold_in_the_words_of_hotspot(
        #[case] option: &str,
        #[case] message: &str,
    ) {
        // also with the compiler off, and when a right one comes after it: HotSpot reads every
        // option
        for jvm_options in [&["-Xjit"][..], &[]] {
            let error = policy_of(jvm_options, &[option, "-XX:CompileThreshold=5"]).unwrap_err();
            assert!(error.to_string().contains(message), "{error}");
        }
    }

    #[rstest]
    #[case::of_one(1)]
    #[case::of_two(2)]
    #[case::of_a_thousand(1_000)]
    fn should_tell_once_that_a_method_got_to_the_threshold(#[case] threshold: u32) {
        let of_method = OfMethod::new();
        for counted in 1..threshold {
            assert!(!of_method.count(threshold), "at {counted}");
            assert_eq!(of_method.counted(), counted);
        }
        assert!(of_method.count(threshold));

        // a method that is hot is counted no more
        for _ in 0..10 {
            assert!(!of_method.count(threshold));
        }
        assert_eq!(of_method.counted(), threshold);
    }

    #[test]
    fn should_tell_once_when_many_threads_count_at_the_same_time() {
        const THREADS: u32 = 8;
        for _ in 0..50 {
            let of_method = OfMethod::new();
            let hot: u32 = std::thread::scope(|scope| {
                let counters: Vec<_> = (0..THREADS)
                    .map(|_| {
                        scope
                            .spawn(|| (0..1_000).filter(|_| of_method.count(2_000)).count() as u32)
                    })
                    .collect();
                counters.into_iter().map(|c| c.join().unwrap()).sum()
            });
            assert_eq!(hot, 1);
            // it passes the threshold by no more than one for each of the other threads
            assert!((2_000..2_000 + THREADS).contains(&of_method.counted()));
        }
    }

    #[test]
    fn should_never_count_a_method_that_has_no_code() {
        let of_method = OfMethod::never();
        for threshold in [1, 2, 1_000, MAX_THRESHOLD as u32] {
            assert!(!of_method.count(threshold));
        }
        assert_eq!(of_method.counted(), NEVER);
    }
}
