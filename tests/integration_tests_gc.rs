mod utils;

use rstest::rstest;
use std::collections::HashMap;
use utils::ExecutionResult::Success;

#[ctor::ctor(unsafe)]
fn before_tests() {
    utils::ensure_jni_test_lib_is_built();
}

#[rstest]
#[case::when_asked(&[])]
#[case::at_every_poll(&["-XX:+GCStressAtSafepoints"])]
fn should_keep_what_a_program_can_reach_through_collections(#[case] jvm_options: &[&str]) {
    // A collection takes off the heap what nothing can get to anymore, and nothing else: lists,
    // arrays of arrays, rings, maps and strings stay, whether a static field, a frame thirty
    // calls down, a lambda, a thread local, a thread blocked in wait or one of four threads that
    // make garbage and collect at the same time holds them, and so do an exception in flight and
    // what a class initialized afterwards makes. The garbage made in between goes. With
    // -XX:+GCStressAtSafepoints the collector runs at every poll of the interpreter, not only in
    // System.gc(). Output matches the reference JVM.
    utils::assert_with_all_args(
        jvm_options,
        "samples.gc.GcRootsExample",
        &[],
        r#"after dropping 200 lists: still running
static fields: 500500 3 nested 5 GREEN
frames, thirty deep: 4960
arrays of arrays, and a ring: 23 0 1
collections and strings: [3, 8, 13, 18] built 5 built 5! true
a lambda, a method, a thread local: captured 6, hello, method, thread local
a blocked thread's locals: 5050
threads at once: [1004000, 1010020, 1016060, 1022120]
an exception in flight: thrown before the collection, at main
a class first used now: [late, but, here] 2
"#,
        "",
        Success,
        0,
        HashMap::default(),
    );
}

/// What the VM says of `GcStressExample` loading a native library, as HotSpot does.
const LOAD_LIBRARY_WARNINGS: &str = r#"WARNING: A restricted method in java.lang.System has been called
WARNING: java.lang.System::loadLibrary has been called by samples.gc.GcStressExample in an unnamed module
WARNING: Use --enable-native-access=ALL-UNNAMED to avoid a warning for callers in this module
WARNING: Restricted methods will be blocked in a future release unless native access is enabled

"#;

/// Runs `GcStressExample` with `jvm_options`, and expects it to find its object `fate`.
fn assert_fate_of_what_nothing_holds(jvm_options: &[&str], fate: &str) {
    let lib_dir_path = format!("-Djava.library.path={}", env!("JNI_TEST_LIB_PATH"));
    utils::assert_with_all_args(
        &[&[lib_dir_path.as_str()], jvm_options].concat(),
        "samples.gc.GcStressExample",
        &[],
        &format!("counted to 49995000, and the object nothing holds is {fate}\n"),
        LOAD_LIBRARY_WARNINGS,
        Success,
        0,
        HashMap::default(),
    );
}

#[rstest]
#[case::not_without_the_option(&["-XX:-GCStressAtSafepoints"], "still there")]
#[case::with_the_option(&["-XX:+GCStressAtSafepoints"], "gone")]
fn should_collect_without_being_asked_only_under_stress(
    #[case] jvm_options: &[&str],
    #[case] fate: &str,
) {
    // Nothing collects by itself yet: an object only a weak global JNI reference refers to is
    // still there after ten thousand turns of a loop, as it is on the reference JVM, which has
    // no reason to collect that early. With -XX:+GCStressAtSafepoints the interpreter collects at
    // its polls, and the object is gone without System.gc() ever being called. The option is
    // given both ways, since the suite itself may run with it: see the next test.
    assert_fate_of_what_nothing_holds(jvm_options, fate);
}

#[test]
fn should_give_every_vm_the_options_the_suite_runs_with() {
    // The options in RUSTY_JVM_TEST_VM_OPTIONS go to every VM the tests start. With
    // -XX:+GCStressAtSafepoints among them the whole suite runs with a collection at every poll,
    // as the scheduled CI job does, and this VM, which is given no option of its own, collects
    // without being asked. Without, it does not. So a run under stress that does not get the
    // option through to the VM fails here, and does not pass for having tested nothing.
    let under_stress = utils::extra_vm_options()
        .iter()
        .any(|option| option == "-XX:+GCStressAtSafepoints");
    assert_fate_of_what_nothing_holds(&[], if under_stress { "gone" } else { "still there" });
}
