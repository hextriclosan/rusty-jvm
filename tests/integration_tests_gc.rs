mod utils;

use rstest::rstest;
use std::collections::HashMap;
use utils::ExecutionResult::Success;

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
