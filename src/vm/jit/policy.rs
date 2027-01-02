//! When a method is compiled: the options that turn the compiler on and set its threshold, and
//! the counter of a method.

use super::runtime::Compiled;
use crate::vm::error::{Error, Result};
use crate::vm::stack::stack_frame::FrameMethod;
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, Ordering};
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
    /// Whether an option asked for it. Without one it is on where there is one.
    asked: bool,
    /// How many calls and loop rounds make a method hot. It is 1 at the least.
    threshold: u32,
    /// Whether the code of a method has the small methods inside that it calls.
    inline: bool,
}

impl Policy {
    /// What `jvm_options` and `advanced_jvm_options` ask for. The last of a kind counts, as on
    /// HotSpot.
    ///
    /// - The compiler is on with no option. `-Xint` turns it off and `-Xjit` turns it on: the
    ///   later of the two counts.
    /// - `-Xcomp` makes a method hot at its first call. It does not turn the compiler on.
    /// - `-XX:CompileThreshold=<n>` sets how many calls and loop rounds make a method hot. A
    ///   threshold of 0 is one of 1: a method cannot be hot before it is called. It does not
    ///   turn the compiler on, and `-Xcomp` goes before it.
    /// - `-XX:-Inline` has every call made, and `-XX:+Inline` has small methods inside the code
    ///   of their callers, as it is with neither.
    fn read(jvm_options: &[String], advanced_jvm_options: &[String]) -> Result<Self> {
        let (mut on, mut asked, mut every_method) = (true, false, false);
        for option in jvm_options {
            match option.as_str() {
                "-Xjit" => (on, asked) = (true, true),
                "-Xint" => (on, asked) = (false, false),
                "-Xcomp" => every_method = true,
                _ => {}
            }
        }
        let mut threshold = DEFAULT_THRESHOLD;
        let mut inline = true;
        for option in advanced_jvm_options {
            if let Some(option) = option.strip_prefix("-XX:") {
                if let Some(value) = option.strip_prefix("CompileThreshold=") {
                    threshold = threshold_of(option, value)?;
                }
                match option {
                    "+Inline" => inline = true,
                    "-Inline" => inline = false,
                    _ => {}
                }
            }
        }
        if every_method {
            threshold = 1;
        }
        Ok(Self {
            on,
            asked,
            threshold: threshold.max(1),
            inline,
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
    // the unit tests count on a VM that compiles nothing by itself
    ON.store(policy.on && !cfg!(test), Ordering::Relaxed);
    Ok(())
}

/// Whether an option asked for the compiler, and none after it turned it off.
pub(super) fn was_asked_for() -> bool {
    POLICY.get().is_some_and(|policy| policy.asked)
}

/// Whether the code of a method has the small methods inside that it calls. The VM of the unit tests
/// has no policy, and does as with no option.
pub(super) fn inlines() -> bool {
    POLICY.get().is_none_or(|policy| policy.inline)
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
    /// Whether the compiler is on for the unit test that this thread runs. It is off in the VM of
    /// the unit tests, and a test that turned its compiler on would turn it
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
/// when that makes it hot. It is out of line: the code of a hot method counts nothing, so what
/// gets here is what the interpreter runs.
#[cold]
pub(super) fn count(method: &FrameMethod) {
    let Some(policy) = POLICY.get() else {
        return;
    };
    if method.jit().count(policy.threshold) {
        super::compile(method);
    }
}

/// Counts an instruction that the code of `method` did by the handler for want of what the
/// interpreter had not found when the code was made, and has the method looked at again
/// when its code has done enough of them ([`waits_before_a_look`]).
///
/// A method is compiled with what the interpreter has found of its constants by then. What
/// the interpreter finds later, that code never has: the instruction of a field, a class or a
/// method that was not used before stays with the handler, which costs some hundreds of
/// machine instructions each time. So a method whose code goes that way often is worth
/// compiling once more.
///
/// Returns whether the frame that waited is to leave the code: the count got to where the
/// method is looked at again. The frame is then in the newest code of the method from its
/// next way in on, also if it was in code that the method had before.
pub(super) fn count_a_wait(method: &FrameMethod) -> bool {
    let Some(policy) = POLICY.get() else {
        return false;
    };
    let waits = waits_before_a_look(method.code().len(), policy.threshold);
    if !method.jit().count_a_wait(waits) {
        return false;
    }
    super::compile_again(method);
    true
}

/// How many instructions the code of a method does by the handler for want of what the
/// interpreter had not found, for each byte of the code of the method, before the method is
/// looked at again.
///
/// To compile a method takes 6 microseconds for each of its instructions, which is 100,000
/// machine instructions, or some 57,000 for a byte of its code. An instruction that waits
/// takes about 260 machine instructions more than it takes in code that has what it names.
/// So the waits of a method have taken what new code takes to make when there are 220 of
/// them for each byte of the method: before that the VM cannot know that new code gives
/// back what it takes, and long after that it has lost more by waiting than new code takes.
/// The method is looked at when its waits have taken about that.
///
/// A count that does not ask for the size of the method compiles the large ones too early.
/// With 1,000 waits for any method, the sort of the performance tests took 23% more machine
/// instructions under `-Xcomp` over its first thousand rounds, for two methods of 400
/// instructions that were compiled again, each to take a few calls out of the handler.
const WAITS_FOR_A_BYTE: u32 = 256;

/// How many waits of a method with `bytes` bytes of code make the VM look at the method
/// again: [`WAITS_FOR_A_BYTE`] for each byte, and as many as make a method hot at the least,
/// which is `threshold`.
fn waits_before_a_look(bytes: usize, threshold: u32) -> u32 {
    // the code of a method is shorter than 65,536 bytes, so this is far from the count that
    // says that the waits are not counted
    let by_its_size = u32::try_from(bytes)
        .unwrap_or(u32::MAX)
        .saturating_mul(WAITS_FOR_A_BYTE)
        .min(NO_MORE_WAITS - 1);
    by_its_size.max(threshold)
}

/// How many times a method is compiled again at the most. Each code of a method stays for as
/// long as the VM runs, so a method takes no more room than for this many and its first.
const MOST_AGAIN: u32 = 2;

/// The count of the waits of a method whose waits are not counted: the method is looked at
/// again right now, or it was compiled again as often as a method is.
const NO_MORE_WAITS: u32 = u32::MAX;

/// What the compiler keeps for a method: how many of its calls and loop rounds were counted,
/// and its code, once it has any.
pub(crate) struct OfMethod {
    count: AtomicU32,
    /// The newest machine code of the method, null until it has any. A method is compiled
    /// by the thread whose count made it hot, and again when its code has waited long for
    /// what the interpreter had not found ([`count_a_wait`]). Each code of a method is there
    /// for as long as the VM runs: a frame can be in the code that was made first when the
    /// next is made, and goes on in it.
    code: AtomicPtr<Compiled>,
    /// Where the newest machine code starts, null until there is any: for compiled code, which calls
    /// the method by it with one load.
    entry: AtomicPtr<()>,
    /// How many instructions the code of the method did by the handler for want of what the
    /// interpreter had not found, since the newest code was made or the method was looked
    /// at again.
    waited: AtomicU32,
    /// How many times the method was compiled again.
    again: AtomicU32,
}

impl std::fmt::Debug for OfMethod {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OfMethod")
            .field("count", &self.count)
            .field("compiled", &self.compiled().is_some())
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
            code: AtomicPtr::new(std::ptr::null_mut()),
            entry: AtomicPtr::new(std::ptr::null_mut()),
            waited: AtomicU32::new(0),
            again: AtomicU32::new(0),
        }
    }

    /// Of a method that is never hot: a native one, which has no code to compile.
    pub(crate) const fn never() -> Self {
        Self {
            count: AtomicU32::new(NEVER),
            code: AtomicPtr::new(std::ptr::null_mut()),
            entry: AtomicPtr::new(std::ptr::null_mut()),
            waited: AtomicU32::new(0),
            again: AtomicU32::new(0),
        }
    }

    /// The newest code of the method, if it was compiled.
    #[inline]
    pub(crate) fn compiled(&self) -> Option<&Compiled> {
        // SAFETY: the pointer is null, or that of a `Compiled` which `keep` put there for as
        // long as the VM runs.
        unsafe { self.code.load(Ordering::Acquire).as_ref() }
    }

    /// Where it is told where the newest code of the method starts, in bytes from the start of this.
    pub(crate) const ENTRY_AT: usize = std::mem::offset_of!(OfMethod, entry);

    /// Keeps `compiled` as the newest code of the method, and starts the count of its waits
    /// anew. The code that the method had before stays where it is, with what tells of it:
    /// a frame can be in it, and goes on in it until it leaves.
    pub(super) fn keep(&self, compiled: Compiled) {
        let entry = compiled.entry as *mut ();
        let newest = Box::into_raw(Box::new(compiled));
        // what was there before is left where it is, for good
        let before = self.code.swap(newest, Ordering::AcqRel);
        self.entry.store(entry, Ordering::Release);
        if !before.is_null() {
            self.again.fetch_add(1, Ordering::Relaxed);
        }
        self.count_the_waits_anew();
    }

    /// Whether the method can be compiled again: it was not, as often as a method is.
    pub(super) fn can_be_compiled_again(&self) -> bool {
        self.again.load(Ordering::Relaxed) < MOST_AGAIN
    }

    /// Starts the count of the waits anew: the method has new code, or it was looked at
    /// again and is left as it is.
    pub(super) fn count_the_waits_anew(&self) {
        self.waited.store(0, Ordering::Relaxed);
    }

    /// Counts an instruction that the code of the method did by the handler for want of what
    /// the interpreter had not found, and tells whether the method is to be looked at again
    /// by it: the count got to `waits`. It tells so once, however many threads count at the
    /// same time, and the waits are counted no more until the count is started anew.
    fn count_a_wait(&self, waits: u32) -> bool {
        let waited = self.waited.load(Ordering::Relaxed);
        if waited == NO_MORE_WAITS {
            return false;
        }
        let is_the_last = waited + 1 >= waits;
        let now = match is_the_last {
            true => NO_MORE_WAITS,
            false => waited + 1,
        };
        // A count that the count of another thread takes the place of is lost: the count
        // need not be exact. Only one thread makes it the last.
        let counted = self
            .waited
            .compare_exchange(waited, now, Ordering::Relaxed, Ordering::Relaxed)
            .is_ok();
        counted && is_the_last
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
    #[case::no_option(&[], true)]
    #[case::jit(&["-Xjit"], true)]
    #[case::int(&["-Xint"], false)]
    #[case::int_after_jit(&["-Xjit", "-Xint"], false)]
    #[case::jit_after_int(&["-Xint", "-Xjit"], true)]
    #[case::the_last_of_many(&["-Xjit", "-Xint", "-Xmx64m", "-Xjit", "-Xlog:jit"], true)]
    #[case::comp_alone(&["-Xcomp"], true)]
    #[case::comp_with_jit(&["-Xcomp", "-Xjit"], true)]
    #[case::comp_after_int(&["-Xjit", "-Xint", "-Xcomp"], false)]
    #[case::the_log_alone(&["-Xlog:jit"], true)]
    #[case::other_options(&["-Xmx64m", "-Xss1m", "-Xjitter", "-Xinterpreted"], true)]
    fn should_turn_the_compiler_on_and_off_by_its_options(
        #[case] jvm_options: &[&str],
        #[case] on: bool,
    ) {
        assert_eq!(policy_of(jvm_options, &[]).unwrap().on, on);
    }

    #[rstest]
    #[case::no_option(&[], false)]
    #[case::jit(&["-Xjit"], true)]
    #[case::int_after_jit(&["-Xjit", "-Xint"], false)]
    #[case::jit_after_int(&["-Xint", "-Xjit"], true)]
    #[case::only_told_how_to_work(&["-Xcomp", "-Xlog:jit"], false)]
    fn should_tell_whether_an_option_asked_for_the_compiler(
        #[case] jvm_options: &[&str],
        #[case] asked: bool,
    ) {
        assert_eq!(policy_of(jvm_options, &[]).unwrap().asked, asked);
    }

    #[rstest]
    #[case::no_option(&[], &[], 5_000)]
    #[case::jit_alone(&["-Xjit"], &[], 5_000)]
    #[case::set(&["-Xjit"], &["-XX:CompileThreshold=2"], 2)]
    #[case::set_with_the_compiler_off(&["-Xint"], &["-XX:CompileThreshold=2"], 2)]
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
    #[case::no_option(&[], true)]
    #[case::off(&["-XX:-Inline"], false)]
    #[case::the_last_of_two(&["-XX:-Inline", "-XX:+Inline"], true)]
    #[case::another_option_that_starts_alike(&["-XX:-InlineSynchronizedMethods"], true)]
    fn should_have_methods_inside_their_callers_by_the_option(
        #[case] advanced_jvm_options: &[&str],
        #[case] inline: bool,
    ) {
        let policy = policy_of(&["-Xjit"], advanced_jvm_options).unwrap();
        assert_eq!(policy.inline, inline);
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
        for jvm_options in [&["-Xint"][..], &[]] {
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
    fn should_tell_once_that_the_code_of_a_method_has_waited_long() {
        const WAITS: u32 = 40;
        let of_method = OfMethod::new();
        for waited in 1..WAITS {
            assert!(!of_method.count_a_wait(WAITS), "at {waited}");
        }
        // the method is to be looked at again at this wait, and at none after it
        assert!(of_method.count_a_wait(WAITS));
        for _ in 0..100 {
            assert!(!of_method.count_a_wait(WAITS));
        }
        // until the count is started anew
        of_method.count_the_waits_anew();
        for waited in 1..WAITS {
            assert!(!of_method.count_a_wait(WAITS), "at {waited}");
        }
        assert!(of_method.count_a_wait(WAITS));
        assert!(!of_method.count_a_wait(WAITS));
    }

    #[rstest]
    // a method of the size that most are: by its size
    #[case(100, 5_000, 25_600)]
    #[case(100, 1, 25_600)]
    // a small one: as many waits as make a method hot
    #[case(5, 5_000, 5_000)]
    #[case(0, 1, 1)]
    // the largest method there can be, and the largest threshold
    #[case(65_535, 5_000, 16_776_960)]
    #[case(65_535, MAX_THRESHOLD as u32, MAX_THRESHOLD as u32)]
    fn should_look_at_a_method_again_after_waits_by_its_size(
        #[case] bytes: usize,
        #[case] threshold: u32,
        #[case] waits: u32,
    ) {
        assert_eq!(waits_before_a_look(bytes, threshold), waits);
        // never the count that says that the waits are not counted
        assert!(waits_before_a_look(usize::MAX, threshold) < NO_MORE_WAITS);
    }

    #[test]
    fn should_tell_once_that_a_code_has_waited_long_when_many_threads_count() {
        const THREADS: u32 = 8;
        const WAITS: u32 = 1_000;
        for _ in 0..50 {
            let of_method = OfMethod::new();
            // Each thread counts as many waits as tell by themselves: a count that is lost to
            // another thread does not keep the method from being told of.
            let told: u32 = std::thread::scope(|scope| {
                let counters: Vec<_> = (0..THREADS)
                    .map(|_| {
                        scope.spawn(|| {
                            (0..WAITS).filter(|_| of_method.count_a_wait(WAITS)).count() as u32
                        })
                    })
                    .collect();
                counters.into_iter().map(|c| c.join().unwrap()).sum()
            });
            assert_eq!(told, 1);
        }
    }

    #[test]
    fn should_have_no_code_until_it_is_kept() {
        assert!(OfMethod::new().compiled().is_none());
        assert!(OfMethod::never().compiled().is_none());
        // and a method with no code was not compiled again
        assert!(OfMethod::new().can_be_compiled_again());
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
