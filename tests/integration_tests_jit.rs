mod utils;

use rstest::rstest;
use std::collections::HashMap;

const HOT_METHODS_EXAMPLE: &str = "samples.jit.HotMethodsExample";

/// What `HotMethodsExample` writes, on the reference JVM as well.
const HOT_METHODS_OUTPUT: [&str; 4] = [
    "called often: 5995",
    "with a long loop: 41654167500",
    "called and looping: 21333200",
    "called seldom: 594",
];

/// Runs the VM with `args` and returns the lines of its `-Xlog:jit`, without the tag they start
/// with, and the lines the program wrote itself.
fn run_with_log(args: &[&str]) -> (Vec<String>, Vec<String>) {
    let output = utils::get_output_with_raw_args(args);
    let (mut logged, mut written) = (Vec::new(), Vec::new());
    for line in output.lines() {
        match line.strip_prefix("[jit] ") {
            Some(line) => logged.push(line.to_string()),
            None => written.push(line.to_string()),
        }
    }
    (logged, written)
}

/// What a VM tells on its standard error when it is asked for a compiler that its build does
/// not have.
#[cfg(not(feature = "jit"))]
const NO_COMPILER: &str =
    "rusty-jvm warning: -Xjit: this build has no just-in-time compiler. The program is interpreted.\n";

/// The lines of `logged` about methods: all but the one about the machine, which is the first
/// if the compiler is on.
#[cfg(feature = "jit")]
fn of_methods(logged: &[String]) -> &[String] {
    match logged.first() {
        Some(first) if first.starts_with("compiles for ") => &logged[1..],
        _ => logged,
    }
}

/// The methods of `HotMethodsExample` that `logged` has a line for, which the compiler writes
/// when a method gets hot: by their names and descriptors, in the order of the alphabet. A
/// method with two lines is there twice.
#[cfg(feature = "jit")]
fn hot_methods_of_the_example(logged: &[String]) -> Vec<String> {
    let mut methods: Vec<String> = logged
        .iter()
        .filter_map(|line| line.strip_prefix("samples.jit.HotMethodsExample."))
        .map(|line| {
            let (method, found) = line
                .split_once(": ")
                .unwrap_or_else(|| panic!("not a line of a method: {line}"));
            assert!(found.ends_with(" in"), "not the blocks of a method: {line}");
            method.to_string()
        })
        .collect();
    methods.sort();
    methods
}

/// Whether the options that every VM of the tests gets turn the compiler on.
fn compiler_is_on_for_every_test() -> bool {
    utils::extra_vm_options()
        .iter()
        .any(|option| option == "-Xjit")
}

#[test]
#[cfg(feature = "jit")]
fn should_tell_the_machine_that_it_generates_code_for() {
    // With -Xjit the VM makes its code generator ready and has it try itself: it generates a
    // small function and runs it. -Xlog:jit then tells, before anything else, the machine that
    // the code is for, as Cranelift names it: the one that the VM was built for.
    let (logged, written) = run_with_log(&["-Xjit", "-Xlog:jit", HOT_METHODS_EXAMPLE]);
    assert_eq!(written, HOT_METHODS_OUTPUT);
    let machine = logged
        .first()
        .and_then(|line| line.strip_prefix("compiles for "))
        .unwrap_or_else(|| panic!("no line of the machine first: {logged:?}"));
    assert!(
        machine.starts_with(std::env::consts::ARCH),
        "{machine} on {}",
        std::env::consts::ARCH
    );
    // and tells it once
    let machines = logged
        .iter()
        .filter(|line| line.starts_with("compiles for "))
        .count();
    assert_eq!(machines, 1, "{logged:?}");
}

#[test]
#[cfg(not(feature = "jit"))]
fn should_run_the_program_interpreted_in_a_build_without_the_compiler() {
    // A build without the feature `jit` has no compiler. Asked for one, the VM tells so on its
    // standard error, counts nothing and logs nothing, and runs the program.
    let output = format!("{}\n", HOT_METHODS_OUTPUT.join("\n"));
    for jvm_options in [
        &["-Xjit", "-Xlog:jit"][..],
        &["-Xjit"],
        &["-Xjit", "-Xcomp", "-XX:CompileThreshold=2", "-Xlog:jit"],
    ] {
        utils::assert_with_all_args(
            jvm_options,
            HOT_METHODS_EXAMPLE,
            &[],
            &output,
            NO_COMPILER,
            utils::ExecutionResult::Success,
            0,
            HashMap::default(),
        );
    }
    // and says nothing when it is not asked for one
    utils::assert_with_all_args(
        &["-Xint", "-Xlog:jit"],
        HOT_METHODS_EXAMPLE,
        &[],
        &output,
        "",
        utils::ExecutionResult::Success,
        0,
        HashMap::default(),
    );
}

#[test]
#[cfg(feature = "jit")]
fn should_name_a_method_as_hot_once_when_its_count_gets_to_the_threshold() {
    // With -Xjit the VM counts the calls of a method and the rounds of its loops, and
    // -Xlog:jit names a method when its count gets to the threshold of 1,000. One method of
    // the fixture gets there by its calls, one by the rounds of its loop, one by both, where
    // neither is enough alone, and main by the rounds of its own loops. A method with ten
    // calls and a hundred rounds is not named. Each method is named once, those of the JDK
    // as well. The program writes what it writes on the reference JVM.
    let (logged, written) = run_with_log(&["-Xjit", "-Xlog:jit", HOT_METHODS_EXAMPLE]);
    assert_eq!(written, HOT_METHODS_OUTPUT);
    assert_eq!(
        hot_methods_of_the_example(&logged),
        [
            "calledAndLooping(I)J",
            "calledOften(I)I",
            "main([Ljava/lang/String;)V",
            "withALongLoop(I)J",
        ]
    );

    let of_methods = of_methods(&logged);
    let mut named = of_methods.to_vec();
    named.sort();
    named.dedup();
    assert_eq!(
        named.len(),
        of_methods.len(),
        "a method is named twice: {logged:?}"
    );
    for line in of_methods {
        assert!(
            line.ends_with(" in"),
            "not the blocks of a hot method: {line}"
        );
    }
}

#[test]
#[cfg(feature = "jit")]
fn should_cut_the_code_of_each_method_into_blocks_with_its_ways_in() {
    // When a method gets hot, the compiler cuts its code into blocks: where a branch goes to,
    // after an instruction that goes elsewhere, where a handler starts and after a call. The
    // interpreter can enter the code at the first instruction, at the head of a loop, after a
    // call and at a handler. The fixture has a method of each shape: straight code, a branch,
    // an expression whose two ways meet with a value on the operand stack, loops, switches,
    // calls, handlers, a monitor, and values of two slots. -Xcomp has each method compiled at
    // its first call, and -Xlog:jit tells what was found of it.
    let (logged, written) =
        run_with_log(&["-Xjit", "-Xcomp", "-Xlog:jit", "samples.jit.BlocksExample"]);
    assert_eq!(
        written,
        [
            "straight: 15",
            "a branch: 5 5",
            "an expression with two ways: 21 28",
            "a loop: 45",
            "a loop in a loop: 10",
            "a loop with its test at the end: 3",
            "a table switch: one two three many",
            "a lookup switch: ten thousand other",
            "calls: 24",
            "a handler: caught quotient 5",
            "two handlers and a finally: stored out of bounds 2",
            "a monitor: 3",
            "longs and doubles: 33.0",
            "an array of arrays: 6",
        ]
    );
    let of_the_example: Vec<&str> = logged
        .iter()
        .filter_map(|line| line.strip_prefix("samples.jit.BlocksExample."))
        .collect();
    assert_eq!(
        of_the_example,
        [
            "main([Ljava/lang/String;)V: 53 blocks, 53 ways in",
            "straight(II)I: 1 block, 1 way in",
            "branch(I)I: 3 blocks, 1 way in",
            "twoWays(II)I: 4 blocks, 1 way in",
            "loop(I)J: 4 blocks, 2 ways in",
            "loopInLoop(I)I: 7 blocks, 3 ways in",
            "testAtTheEnd(I)I: 3 blocks, 2 ways in",
            "tableSwitch(I)Ljava/lang/String;: 5 blocks, 1 way in",
            "lookupSwitch(I)Ljava/lang/String;: 4 blocks, 1 way in",
            "calls(I)I: 6 blocks, 6 ways in",
            "handler(I)Ljava/lang/String;: 3 blocks, 3 ways in",
            "finallyBlock(I)Ljava/lang/String;: 4 blocks, 4 ways in",
            "monitor(Ljava/lang/Object;I)I: 2 blocks, 2 ways in",
            "wide(JD)D: 4 blocks, 1 way in",
            "arrays(I)I: 4 blocks, 2 ways in",
        ]
    );

    // The compiler follows the code of every method that ran, those of the JDK as well: there
    // are some two thousand of them, and it refuses none.
    let of_methods = of_methods(&logged);
    assert!(of_methods.len() > 1_000, "{} methods", of_methods.len());
    let refused: Vec<&String> = of_methods
        .iter()
        .filter(|line| !line.ends_with(" in"))
        .collect();
    assert!(refused.is_empty(), "{refused:?}");
}

#[rstest]
#[case::every_method_at_its_count(110, &["calledAndLooping(I)J", "calledOften(I)I", "calledSeldom(I)I", "main([Ljava/lang/String;)V", "withALongLoop(I)J"])]
#[case::one_more_than_ten_calls_of_ten_rounds(111, &["calledAndLooping(I)J", "calledOften(I)I", "main([Ljava/lang/String;)V", "withALongLoop(I)J"])]
#[case::calls_and_rounds_together(1_200, &["calledAndLooping(I)J", "calledOften(I)I", "main([Ljava/lang/String;)V", "withALongLoop(I)J"])]
#[case::one_more_than_calls_and_rounds_together(1_201, &["calledOften(I)I", "main([Ljava/lang/String;)V", "withALongLoop(I)J"])]
#[case::the_calls(1_500, &["calledOften(I)I", "main([Ljava/lang/String;)V", "withALongLoop(I)J"])]
#[case::one_more_than_the_calls(1_501, &["main([Ljava/lang/String;)V", "withALongLoop(I)J"])]
#[case::the_rounds_and_the_one_call(5_001, &["withALongLoop(I)J"])]
#[case::one_more_than_the_rounds_and_the_one_call(5_002, &[])]
#[cfg(feature = "jit")]
fn should_count_each_call_and_each_loop_round_up_to_the_threshold_of_the_option(
    #[case] threshold: u32,
    #[case] hot: &[&str],
) {
    // -XX:CompileThreshold sets how many calls and loop rounds make a method hot. The fixture
    // tells how many each of its methods has: 110, 1,200, 1,500, 1,911 and 5,001. A method is
    // hot with a threshold of just its count, and is not with one more: every call and every
    // round is counted, and nothing else is.
    let threshold = format!("-XX:CompileThreshold={threshold}");
    let (logged, written) = run_with_log(&["-Xjit", &threshold, "-Xlog:jit", HOT_METHODS_EXAMPLE]);
    assert_eq!(written, HOT_METHODS_OUTPUT);
    assert_eq!(hot_methods_of_the_example(&logged), hot);
}

#[test]
#[cfg(feature = "jit")]
fn should_make_every_method_hot_at_its_first_call_when_asked() {
    // -Xcomp makes a method hot before it has run, whatever the threshold says: the five
    // methods of the fixture are named, each once, the one that is called ten times as well.
    let (logged, written) = run_with_log(&[
        "-Xjit",
        "-Xcomp",
        "-XX:CompileThreshold=5000",
        "-Xlog:jit",
        HOT_METHODS_EXAMPLE,
    ]);
    assert_eq!(written, HOT_METHODS_OUTPUT);
    assert_eq!(
        hot_methods_of_the_example(&logged),
        [
            "calledAndLooping(I)J",
            "calledOften(I)I",
            "calledSeldom(I)I",
            "main([Ljava/lang/String;)V",
            "withALongLoop(I)J",
        ]
    );
}

#[rstest]
#[case::no_option_for_it(&["-Xlog:jit"])]
#[case::turned_off(&["-Xint", "-Xlog:jit"])]
#[case::turned_on_and_then_off(&["-Xjit", "-Xint", "-Xlog:jit"])]
#[case::only_told_how_to_work(&["-Xint", "-Xcomp", "-XX:CompileThreshold=2", "-Xlog:jit"])]
fn should_log_nothing_while_the_compiler_is_off(#[case] jvm_options: &[&str]) {
    // Without -Xjit, or with an -Xint after it, the VM counts nothing: the log is empty, and
    // the program writes what it writes. -Xcomp and a threshold tell the compiler how to work.
    // They do not turn it on.
    if !jvm_options.contains(&"-Xint") && compiler_is_on_for_every_test() {
        return;
    }
    let args: Vec<&str> = jvm_options
        .iter()
        .copied()
        .chain([HOT_METHODS_EXAMPLE])
        .collect();
    let (logged, written) = run_with_log(&args);
    assert_eq!(written, HOT_METHODS_OUTPUT);
    assert_eq!(logged, Vec::<String>::new());
}

#[test]
#[cfg(feature = "jit")]
fn should_write_no_log_that_nobody_asked_for() {
    // -Xjit alone counts, and writes nothing of it.
    let (logged, written) = run_with_log(&["-Xjit", HOT_METHODS_EXAMPLE]);
    assert_eq!(written, HOT_METHODS_OUTPUT);
    assert_eq!(logged, Vec::<String>::new());
}

#[rstest]
#[case::no_number(
    "-XX:CompileThreshold=many",
    "Improperly specified VM option 'CompileThreshold=many'"
)]
#[case::below_zero(
    "-XX:CompileThreshold=-1",
    "CompileThreshold (-1) must be between 0 and 1073741823"
)]
#[case::too_large(
    "-XX:CompileThreshold=1073741824",
    "CompileThreshold (1073741824) must be between 0 and 1073741823"
)]
fn should_refuse_a_threshold_that_is_no_number_or_out_of_range(
    #[case] option: &str,
    #[case] message: &str,
) {
    // HotSpot's messages. The VM does not start, with the compiler on or off.
    for jvm_options in [&["-Xjit", option][..], &[option]] {
        utils::assert_with_all_args(
            jvm_options,
            HOT_METHODS_EXAMPLE,
            &[],
            "",
            &format!("VM execution failed: Execution Error: {message}\n"),
            utils::ExecutionResult::Failure,
            1,
            HashMap::default(),
        );
    }
}
