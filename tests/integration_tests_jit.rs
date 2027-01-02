mod utils;

use rstest::rstest;
use std::collections::HashMap;

const HOT_METHODS_EXAMPLE: &str = "samples.jit.HotMethodsExample";

/// What `HotMethodsExample` writes, on the reference JVM as well.
const HOT_METHODS_OUTPUT: [&str; 4] = [
    "called often: 29994",
    "with a long loop: 5208020837500",
    "called and looping: 2666666000",
    "called seldom: 594",
];

/// Runs the VM with `args` and returns the lines of its `-Xlog:jit`, without the tag they start
/// with, and the lines the program wrote itself.
///
/// A VM that is still running after a time that is many times what a test takes is killed, and
/// the test fails: compiled code that never asks whether its thread has to stop would keep the
/// VM running for good.
fn run_with_log(args: &[&str]) -> (Vec<String>, Vec<String>) {
    let output = utils::get_output_with_idle_stdin(args, utils::patience());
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

/// What a line of the log tells of a method that was compiled: how many blocks its code is cut
/// into, how many ways in it has, and how many of its instructions are done each way.
#[cfg(feature = "jit")]
#[derive(Debug, Clone, Copy, PartialEq)]
struct Compiled {
    blocks: usize,
    ways_in: usize,
    in_machine_code: usize,
    by_a_function: usize,
    by_the_handler: usize,
}

/// Reads a line of the log about a method: the method, as the log names it, and what became of
/// it, or the reason that it is not compiled. A line is
/// `Sum.sum(I)J: 5 blocks, 2 ways in, 0 in machine code, 0 by a function, 16 by the handler,
/// 212 bytes, 0.3 ms`, or `Sum.old()V: not compiled: a subroutine at 12`.
#[cfg(feature = "jit")]
fn of_method(line: &str) -> (&str, Result<Compiled, &str>) {
    let (method, told) = line
        .split_once(": ")
        .unwrap_or_else(|| panic!("not a line of a method: {line}"));
    if let Some(reason) = told.strip_prefix("not compiled: ") {
        return (method, Err(reason));
    }
    let number_before = |part: &str, name: &[&str]| -> usize {
        let (number, named) = part
            .split_once(' ')
            .unwrap_or_else(|| panic!("no number in `{part}` of: {line}"));
        assert!(
            name.contains(&named),
            "`{part}` is no `{name:?}` in: {line}"
        );
        number
            .parse()
            .unwrap_or_else(|_| panic!("no number in `{part}` of: {line}"))
    };
    let parts: Vec<&str> = told.split(", ").collect();
    assert_eq!(parts.len(), 7, "not what became of a method: {line}");
    let compiled = Compiled {
        blocks: number_before(parts[0], &["block", "blocks"]),
        ways_in: number_before(parts[1], &["way in", "ways in"]),
        in_machine_code: number_before(parts[2], &["in machine code"]),
        by_a_function: number_before(parts[3], &["by a function"]),
        by_the_handler: number_before(parts[4], &["by the handler"]),
    };
    // its machine code takes room, and took time to make
    assert!(number_before(parts[5], &["bytes"]) > 0, "{line}");
    let took = parts[6]
        .strip_suffix(" ms")
        .and_then(|milliseconds| milliseconds.parse::<f64>().ok())
        .unwrap_or_else(|| panic!("no time in: {line}"));
    assert!(took >= 0.0, "{line}");
    (method, Ok(compiled))
}

/// The methods of `logged` that are of the class `class` or of a class inside it, with what
/// became of each, in the order of the log. A method is named without the class: `sum(I)J`,
/// and `$Inner.sum(I)J` for one of a class inside. A method that is not compiled fails the
/// test.
#[cfg(feature = "jit")]
fn compiled_of_the_class<'a>(logged: &'a [String], class: &str) -> Vec<(&'a str, Compiled)> {
    of_the_class(of_methods(logged).iter().map(String::as_str), class)
}

/// [`compiled_of_the_class`] for the methods that were compiled again, with what became of
/// each then: the line of such a method starts with `again`.
#[cfg(feature = "jit")]
fn compiled_again_of_the_class<'a>(logged: &'a [String], class: &str) -> Vec<(&'a str, Compiled)> {
    let again = of_methods(logged)
        .iter()
        .filter_map(|line| line.strip_prefix("again "));
    of_the_class(again, class)
}

/// The methods of `lines` that are of the class `class` or of a class inside it, with what
/// became of each: a line starts with the name of its method.
#[cfg(feature = "jit")]
fn of_the_class<'a>(
    lines: impl Iterator<Item = &'a str>,
    class: &str,
) -> Vec<(&'a str, Compiled)> {
    lines
        .filter_map(|line| {
            let line = line.strip_prefix(class)?;
            // not another class whose name starts as this one
            let line = line
                .strip_prefix('.')
                .or(line.starts_with('$').then_some(line))?;
            let (method, compiled) = of_method(line);
            let compiled = compiled.unwrap_or_else(|reason| panic!("{method}: {reason}"));
            Some((method, compiled))
        })
        .collect()
}

/// The methods of `HotMethodsExample` that `logged` has a line for, which the compiler writes
/// when it has compiled a method that got hot: by their names and descriptors, in the order
/// of the alphabet. A method with two lines is there twice.
#[cfg(feature = "jit")]
fn hot_methods_of_the_example(logged: &[String]) -> Vec<String> {
    hot_methods_of(logged, HOT_METHODS_EXAMPLE)
}

/// [`hot_methods_of_the_example`] for the class `class`.
#[cfg(feature = "jit")]
fn hot_methods_of(logged: &[String], class: &str) -> Vec<String> {
    let mut methods: Vec<String> = compiled_of_the_class(logged, class)
        .iter()
        .map(|(method, _)| method.to_string())
        .collect();
    methods.sort();
    methods
}

/// Whether the options that every VM of the tests gets turn the compiler off.
#[cfg(feature = "jit")]
fn compiler_is_off_for_every_test() -> bool {
    utils::extra_vm_options()
        .iter()
        .any(|option| option == "-Xint")
}

/// Whether the options that every VM of the tests gets say when a method is compiled, as they do
/// in the runs of the suite with the compiler on (`docs/jit.md` §11). A test that tells what a
/// threshold does has nothing to tell then: `-Xcomp` there is stronger than its own threshold.
#[cfg(feature = "jit")]
fn every_test_is_told_when_to_compile() -> bool {
    utils::extra_vm_options()
        .iter()
        .any(|option| option == "-Xcomp" || option.starts_with("-XX:CompileThreshold="))
}

/// Whether the options that every VM of the tests gets have every method compiled before it
/// has run: one of the runs of the suite with the compiler on (`docs/jit.md` §11). `-Xcomp`
/// there is stronger than the threshold of a test, and the interpreter has found nothing
/// of a method when its code is made.
#[cfg(feature = "jit")]
fn every_method_is_compiled_before_it_runs() -> bool {
    utils::extra_vm_options()
        .iter()
        .any(|option| option == "-Xcomp")
}

#[test]
#[cfg(feature = "jit")]
fn should_tell_the_machine_that_it_generates_code_for() {
    // With -Xjit the VM makes its code generator ready and has it try itself: it generates a
    // small function and runs it. -Xlog:jit then tells, before anything else, the machine that
    // the code is for, as Cranelift names it: the one that the VM was built for.
    let (logged, written) =
        run_with_log(&["-Xjit", "-XX:-Inline", "-Xlog:jit", HOT_METHODS_EXAMPLE]);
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
    for jvm_options in [&["-Xlog:jit"][..], &["-Xint", "-Xlog:jit"], &["-Xcomp"]] {
        utils::assert_with_all_args(
            jvm_options,
            HOT_METHODS_EXAMPLE,
            &[],
            &output,
            "",
            utils::ExecutionResult::Success,
            0,
            HashMap::default(),
        );
    }
}

#[test]
#[cfg(feature = "jit")]
fn should_compile_the_hot_methods_of_a_program_that_is_run_with_no_option() {
    // The compiler is on unless -Xint turns it off: -Xlog:jit, which tells of it and turns
    // nothing on, names the machine and the methods of the fixture that get hot.
    if every_test_is_told_when_to_compile() || compiler_is_off_for_every_test() {
        return;
    }
    let (logged, written) = run_with_log(&["-Xlog:jit", HOT_METHODS_EXAMPLE]);
    assert_eq!(written, HOT_METHODS_OUTPUT);
    assert!(logged[0].starts_with("compiles for "), "{logged:?}");
    let hot = hot_methods_of_the_example(&logged);
    assert!(hot.contains(&"withALongLoop(I)J".to_string()), "{hot:?}");
}

#[test]
#[cfg(feature = "jit")]
fn should_name_a_method_as_hot_once_when_its_count_gets_to_the_threshold() {
    // With -Xjit the VM counts the calls of a method and the rounds of its loops, compiles a
    // method when its count gets to the threshold of 5,000, and -Xlog:jit names it. One
    // method of the fixture gets there by its calls, one by the rounds of its loop, one by
    // both, where neither is enough alone, and main by the rounds of its own loops. A method
    // with ten calls and a hundred rounds is not named. Each method is named once, those of
    // the JDK as well, and none is refused. The program writes what it writes on the
    // reference JVM.
    if every_test_is_told_when_to_compile() {
        return;
    }
    let (logged, written) =
        run_with_log(&["-Xjit", "-XX:-Inline", "-Xlog:jit", HOT_METHODS_EXAMPLE]);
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

    let mut named: Vec<&str> = of_methods(&logged)
        .iter()
        .map(|line| {
            let (method, compiled) = of_method(line);
            assert!(compiled.is_ok(), "{line}");
            method
        })
        .collect();
    let methods = named.len();
    named.sort();
    named.dedup();
    assert_eq!(named.len(), methods, "a method is named twice: {logged:?}");
}

#[test]
#[cfg(feature = "jit")]
fn should_cut_the_code_of_each_method_into_blocks_with_its_ways_in() {
    // When a method gets hot, the compiler cuts its code into blocks: where a branch goes to,
    // after an instruction that goes elsewhere, where a handler starts and after a call. The
    // interpreter can enter the code at the first instruction, at the head of a loop, after a
    // call and at a handler, and at none of them if the instruction is a return or an
    // `athrow`: the code would only leave there. The fixture has a method of each shape:
    // straight code, a branch, an expression whose two ways meet with a value on the operand
    // stack, loops, switches, calls, handlers, a monitor, values of two slots, a method that
    // does nothing and one that returns what its last call gave. -Xcomp has each method
    // compiled at its first call, and -Xlog:jit tells what was found of it.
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
            "a call that is handed on: 12",
        ]
    );
    let of_the_example: Vec<(&str, usize, usize)> =
        compiled_of_the_class(&logged, "samples.jit.BlocksExample")
            .iter()
            .map(|(method, compiled)| (*method, compiled.blocks, compiled.ways_in))
            .collect();
    assert_eq!(
        of_the_example,
        [
            // every call of `main` is followed by more, but the last: a return comes after it
            ("main([Ljava/lang/String;)V", 56, 55),
            ("straight(II)I", 1, 1),
            ("branch(I)I", 3, 1),
            ("twoWays(II)I", 4, 1),
            ("loop(I)J", 4, 2),
            ("loopInLoop(I)I", 7, 3),
            ("testAtTheEnd(I)I", 3, 2),
            ("tableSwitch(I)Ljava/lang/String;", 5, 1),
            ("lookupSwitch(I)Ljava/lang/String;", 4, 1),
            // the last call of each of these two is followed by its return
            ("calls(I)I", 6, 5),
            ("handler(I)Ljava/lang/String;", 3, 2),
            ("finallyBlock(I)Ljava/lang/String;", 4, 4),
            ("monitor(Ljava/lang/Object;I)I", 2, 2),
            ("wide(JD)D", 4, 1),
            ("arrays(I)I", 4, 2),
            // its start and the instruction after its first call: the second is handed on
            ("handsOn(I)I", 3, 2),
            // a return and nothing else: the interpreter does it, and does not enter the code
            ("nothing()V", 1, 0),
        ]
    );

    // The compiler follows the code of every method that ran, those of the JDK as well: there
    // are some two thousand of them, and it refuses none.
    let of_methods = of_methods(&logged);
    assert!(of_methods.len() > 1_000, "{} methods", of_methods.len());
    let refused: Vec<&String> = of_methods
        .iter()
        .filter(|line| of_method(line).1.is_err())
        .collect();
    assert!(refused.is_empty(), "{refused:?}");
}

/// Runs the fixture `entry` the three ways of `docs/jit.md` §11: interpreted, with every method
/// compiled before it has run, and with a method compiled when it has run once. Each way has to
/// write `expected`, which is what the reference JVM writes, and the compiler has to refuse no
/// method, of the fixture or of the JDK. Returns the logs of the two ways with the compiler:
/// that of `-Xjit -Xcomp`, and that of `-Xjit` with a threshold of 2.
#[cfg(feature = "jit")]
fn run_three_ways(entry: &str, expected: &[&str]) -> (Vec<String>, Vec<String>) {
    run_three_ways_with(&[], entry, expected)
}

/// [`run_three_ways`] with `options` given to the VM each way, as a limit of its heap.
#[cfg(feature = "jit")]
fn run_three_ways_with(
    options: &[&str],
    entry: &str,
    expected: &[&str],
) -> (Vec<String>, Vec<String>) {
    let with = |way: &[&'static str]| -> Vec<&str> {
        let log_and_class = ["-Xlog:jit", entry];
        [way, options, &log_and_class].concat()
    };
    let (logged, written) = run_with_log(&with(&["-Xint"]));
    assert_eq!(written, expected, "-Xint");
    assert_eq!(logged, Vec::<String>::new(), "-Xint");

    let (before_it_ran, written) = run_with_log(&with(&["-Xjit", "-Xcomp"]));
    assert_eq!(written, expected, "-Xjit -Xcomp");
    let (after_it_ran, written) = run_with_log(&with(&["-Xjit", "-XX:CompileThreshold=2"]));
    assert_eq!(written, expected, "-Xjit -XX:CompileThreshold=2");

    for logged in [&before_it_ran, &after_it_ran] {
        let of_methods = of_methods(logged);
        assert!(of_methods.len() > 500, "{} methods", of_methods.len());
        let refused: Vec<&String> = of_methods
            .iter()
            .filter(|line| of_method(line).1.is_err())
            .collect();
        assert!(refused.is_empty(), "{refused:?}");
    }
    (before_it_ran, after_it_ran)
}

/// Asserts what holds of each method of `compiled`, whatever the compiler makes of its
/// instructions: it has an instruction for each of its blocks at the least, and no more ways
/// in than blocks.
#[cfg(feature = "jit")]
fn assert_in_machine_code_or_by_the_handler(compiled: &[(&str, Compiled)]) {
    for (method, compiled) in compiled {
        // a block has an instruction at the least
        let instructions =
            compiled.in_machine_code + compiled.by_a_function + compiled.by_the_handler;
        assert!(instructions >= compiled.blocks, "{method}");
        // a way in starts a block, and a method that only returns has none
        assert!(compiled.ways_in <= compiled.blocks, "{method}");
    }
}

/// The names of the methods of `compiled`, in the order of the alphabet.
#[cfg(feature = "jit")]
fn names_of<'a>(compiled: &[(&'a str, Compiled)]) -> Vec<&'a str> {
    let mut names: Vec<&str> = compiled.iter().map(|(method, _)| *method).collect();
    names.sort();
    names
}

/// What the log tells of the method `method` among `compiled`: its blocks, its ways in, and
/// its instructions.
#[cfg(feature = "jit")]
fn told_of(compiled: &[(&str, Compiled)], method: &str) -> (usize, usize, usize) {
    let (_, compiled) = compiled
        .iter()
        .find(|(name, _)| *name == method)
        .unwrap_or_else(|| panic!("{method} is not compiled"));
    let instructions = compiled.in_machine_code + compiled.by_a_function + compiled.by_the_handler;
    (compiled.blocks, compiled.ways_in, instructions)
}

/// How many instructions of the method `method` among `compiled` are done by a function of
/// the VM that is no handler, as the log tells.
#[cfg(feature = "jit")]
fn by_a_function_of(compiled: &[(&str, Compiled)], method: &str) -> usize {
    let (_, compiled) = compiled
        .iter()
        .find(|(name, _)| *name == method)
        .unwrap_or_else(|| panic!("{method} is not compiled"));
    compiled.by_a_function
}

/// Asserts that each method of `methods` is among `compiled`.
#[cfg(feature = "jit")]
fn assert_compiled(compiled: &[(&str, Compiled)], methods: &[&str]) {
    let names = names_of(compiled);
    for method in methods {
        assert!(names.contains(method), "{method} is not among {names:?}");
    }
}

#[test]
#[cfg(feature = "jit")]
fn should_run_constants_locals_and_the_stack_in_machine_code() {
    // The compiler has machine code for the constants that an instruction has in itself, for
    // the loads and the stores of a local, and for the instructions that move what is on the
    // operand stack: they read and write the slots of the frame where they lie, and call
    // nothing. The fixture has every such constant, a load and a store of each type in the
    // first four locals and beyond, a value stored twice (`dup`, `dup2`), a value stored in a
    // field or in an array and used (`dup_x1`, `dup_x2`, `dup2_x1`, `dup2_x2`), and results
    // that nobody takes (`pop`, `pop2`). The three ways write what the reference JVM writes,
    // and the log tells of each method how many of its instructions are in machine code: all
    // of these groups, and none of them by the handler.
    const CLASS: &str = "samples.jit.ConstantsLocalsAndStackExample";
    let (before_it_ran, after_it_ran) = run_three_ways(
        CLASS,
        &[
            "constants: 17",
            "constants of a push: 1098",
            "constants of two slots: 0 1 0.0 1.0",
            "loads and stores: 3 1099511627776 2.5 -0.125 an object, not 0 0 0.0 0.0 null",
            "many locals: 4 3 2 1 6 5 7.0 8.0 nine",
            "a value stored twice: 7 7 1 1",
            "a value stored and used: 5 1 5 1",
            "an element stored and used: 4 1 4 1",
            "results that nobody takes: 3 after 3 calls",
            "a null: null",
        ],
    );

    // Of each method: the instructions of the four groups, which are machine code, and the
    // others, which are done by the handler, as `javap -c` shows them.
    let methods = [
        ("main([Ljava/lang/String;)V", 10, 55),
        ("constants()I", 30, 11),
        ("pushed()I", 18, 6),
        ("twoSlots()Ljava/lang/String;", 12, 2),
        ("moved(IJFDLjava/lang/Object;)Ljava/lang/String;", 30, 4),
        (
            "manyLocals(IIIIJJDFLjava/lang/String;)Ljava/lang/String;",
            27,
            2,
        ),
        ("storedTwice()Ljava/lang/String;", 12, 2),
        ("storedAndUsed()Ljava/lang/String;", 10, 4),
        ("elementStoredAndUsed()Ljava/lang/String;", 20, 8),
        ("counted()I", 2, 4),
        ("countedWide()J", 2, 5),
        ("dropped()I", 3, 5),
        ("aNull()Ljava/lang/String;", 5, 3),
    ];
    let compiled = compiled_of_the_class(&before_it_ran, CLASS);
    assert_in_machine_code_or_by_the_handler(&compiled);
    assert_made(&compiled, &methods);
    // and the constructor of the fixture, which no line above is of
    assert_eq!(
        compiled.len(),
        methods.len() + 1,
        "{:?}",
        names_of(&compiled)
    );

    // with a threshold of 2 the two methods that are called twice are compiled the same
    let compiled = compiled_of_the_class(&after_it_ran, CLASS);
    assert_in_machine_code_or_by_the_handler(&compiled);
    assert_compiled(&compiled, &["counted()I"]);
}

/// Asserts what `compiled` has of each method of `methods`. A method is told with two numbers,
/// as `javap -c` shows them: its instructions of the groups that the test is about, and its
/// other instructions. The first are all in machine code. Of the others some may be as well: a
/// step of the compiler that came later has machine code for more groups. So the method has
/// that many instructions in machine code at the least, and that many instructions in all.
#[cfg(feature = "jit")]
fn assert_made(compiled: &[(&str, Compiled)], methods: &[(&str, usize, usize)]) {
    for (method, of_the_groups, others) in methods {
        let (_, made) = compiled
            .iter()
            .find(|(name, _)| name == method)
            .unwrap_or_else(|| panic!("{method} is not compiled"));
        assert!(
            made.in_machine_code >= *of_the_groups,
            "{method}: {} in machine code, and {of_the_groups} of its groups",
            made.in_machine_code
        );
        assert_eq!(
            made.in_machine_code + made.by_a_function + made.by_the_handler,
            of_the_groups + others,
            "{method}"
        );
    }
}

#[test]
#[cfg(feature = "jit")]
fn should_do_the_arithmetic_of_int_and_long_in_machine_code() {
    // The compiler has machine code for the arithmetic of `int` and `long`. The fixture has
    // sums, differences and products that wrap, quotients and remainders of the least number
    // by -1, shifts by more than the bits of the number, the instructions of bits, and a sum
    // in a loop. A division by zero is thrown by the interpreter: the code leaves at the
    // instruction with the frame as it was before, so the exception has its message, the
    // frame its locals, and the stack trace the line of the division. The three ways write
    // what the reference JVM writes, and the log tells of each method how many of its
    // instructions are in machine code.
    const CLASS: &str = "samples.jit.IntAndLongArithmeticExample";
    let (before_it_ran, after_it_ran) = run_three_ways(
        CLASS,
        &[
            "sums: -2147483648 -2147483646 9223372036854775807 9223372036854775807",
            "products: -2147479015 -9223372036709301616",
            "quotients: -2147483648 0 -9223372036854775808 0; -3 -1 -3 1",
            "shifts: 2 0 0 2 0 0; -64 -4 1073741820 -64 -4 4611686018427387900",
            "bits: 3120 16380 13260 1080880403494997760 -67555025218437361 -1148435428713435121",
            "signs: -2147483648 -9223372036854775808; -5 6",
            "a sum of squares in a loop: 333833500",
            "a division by zero: / by zero, and by five: quotient 2",
            "a remainder of a long by zero: / by zero with 10 and 0, and by three: remainder 1",
            "where a division by zero is thrown: divide at line 82, called by whereItIsThrown at line 107",
        ],
    );

    // Of each method: the instructions that are machine code, which are its constants, its
    // loads and stores, and all of its arithmetic, and the others, as `javap -c` shows them.
    let methods = [
        ("main([Ljava/lang/String;)V", 20, 65),
        ("sums(IIJJ)Ljava/lang/String;", 20, 2),
        ("products(IJ)Ljava/lang/String;", 10, 2),
        ("quotients(IIJJ)Ljava/lang/String;", 20, 2),
        ("shifts(IIJI)Ljava/lang/String;", 30, 2),
        ("bits(IIJJ)Ljava/lang/String;", 30, 2),
        ("signs(IJ)Ljava/lang/String;", 8, 2),
        ("sumOfSquares(I)J", 13, 6),
        ("divide(II)I", 5, 1),
        ("byZero(II)Ljava/lang/String;", 4, 5),
        ("longRemainderByZero(JJ)Ljava/lang/String;", 11, 5),
        ("whereItIsThrown()Ljava/lang/String;", 13, 13),
    ];
    let compiled = compiled_of_the_class(&before_it_ran, CLASS);
    assert_in_machine_code_or_by_the_handler(&compiled);
    assert_made(&compiled, &methods);
    assert_eq!(compiled.len(), methods.len(), "{:?}", names_of(&compiled));

    // With a threshold of 2 the methods that are called twice are compiled the same. The
    // method that divides has run interpreted before it is compiled.
    let compiled = compiled_of_the_class(&after_it_ran, CLASS);
    assert_in_machine_code_or_by_the_handler(&compiled);
    assert_made(
        &compiled,
        &[
            ("quotients(IIJJ)Ljava/lang/String;", 20, 2),
            ("divide(II)I", 5, 1),
            ("sumOfSquares(I)J", 13, 6),
        ],
    );
}

#[test]
#[cfg(feature = "jit")]
fn should_branch_in_machine_code_and_poll_at_a_branch_backward() {
    // The compiler has machine code for the comparisons and the branches. The fixture has every
    // branch on one `int` and on two, on two references, and after a comparison of `long`s, of
    // `float`s and of `double`s, with NaN among them, and loops of each shape. A loop of
    // machine code calls nothing of the VM, so a branch backward asks whether the thread has
    // to stop. The fixture has a thread in a loop with no call, no field and no end: the main
    // thread collects six times and reads the stack trace of that thread meanwhile, which it
    // could not if the loop never asked. The three ways write what the reference JVM writes,
    // and the log tells of each method how many of its instructions are in machine code: the
    // loop with no end is machine code and nothing else.
    const CLASS: &str = "samples.jit.BranchesAndThePollExample";
    let (before_it_ran, after_it_ran) = run_three_ways(
        CLASS,
        &[
            "two ints: 1705 2470 1690 2470 2665",
            "two references: 1 2 1 2",
            "two longs: 1 4 2",
            "two floats: 25 25 32 42",
            "two doubles: 25 0 20",
            "loops: 4950 4950 4950 2500",
            "collected five times with a thread in a loop that calls nothing",
            "that thread is in: forever",
            "and it is alive: true",
        ],
    );

    // Of each method: its constants, its loads and stores, its arithmetic, and all of its
    // comparisons and branches, which are machine code, and the others, as `javap -c` shows
    // them.
    let methods = [
        ("ints(II)I", 81, 1),
        ("references(Ljava/lang/Object;Ljava/lang/Object;)I", 17, 1),
        ("longs(JJ)I", 27, 1),
        ("floats(FF)I", 51, 1),
        ("doubles(DD)I", 43, 1),
        ("whileLoop(I)I", 17, 1),
        ("doWhileLoop(I)I", 16, 1),
        ("forLoop(I)J", 18, 2),
        ("leftAndGoneOn(I)I", 27, 1),
        ("forever()J", 7, 0),
    ];
    let compiled = compiled_of_the_class(&before_it_ran, CLASS);
    assert_in_machine_code_or_by_the_handler(&compiled);
    assert_made(&compiled, &methods);
    // the loop with no end has no instruction that calls the VM
    let (_, forever) = compiled
        .iter()
        .find(|(name, _)| *name == "forever()J")
        .expect("the loop with no end is compiled");
    assert_eq!((forever.in_machine_code, forever.by_the_handler), (7, 0));

    // With a threshold of 2 the loop with no end is compiled at its first round, by the thread
    // that is in it, which goes on in the code at the head of the loop.
    let compiled = compiled_of_the_class(&after_it_ran, CLASS);
    assert_in_machine_code_or_by_the_handler(&compiled);
    assert_made(
        &compiled,
        &[
            ("forever()J", 7, 0),
            ("ints(II)I", 81, 1),
            ("whileLoop(I)I", 17, 1),
        ],
    );
}

#[test]
#[cfg(feature = "jit")]
fn should_switch_count_and_take_a_far_local_in_machine_code() {
    // The compiler has machine code for the switches, for `iinc`, for the forms of an
    // instruction that take a local by two bytes, and for the branches on `null`. The fixture
    // has a switch by a table and one by pairs, with keys below zero and the least and the
    // largest number among them, a switch on a string, a switch in a loop, counts by one and
    // by more than a byte holds, a method with more than 255 locals, and branches on `null`.
    // The three ways write what the reference JVM writes, and the log tells of each method
    // how many of its instructions are in machine code.
    const CLASS: &str = "samples.jit.SwitchesAndWideFormsExample";
    let (before_it_ran, after_it_ran) = run_three_ways(
        CLASS,
        &[
            "by a table: other zero one two more more other",
            "by pairs: 1 2 3 0 4 5 6 0",
            "on a string: 1 2 -1",
            "in a loop: 100706",
            "counts: 70100",
            "many locals: 1008 2.5 1.5 124 wide 1500",
            "null or not: nothing/nothing something/something",
        ],
    );

    // Of each method: the instructions of the groups that are machine code, which have all
    // of its switches, its `iinc`s and its wide forms among them, and the others, as
    // `javap -c` shows them.
    let methods = [
        ("main([Ljava/lang/String;)V", 60, 65),
        ("byATable(I)Ljava/lang/String;", 2, 10),
        ("byPairs(I)I", 9, 7),
        ("onAString(Ljava/lang/String;)I", 20, 8),
        ("inALoop(I)I", 34, 1),
        ("counts(I)I", 21, 1),
        (
            "manyLocals(IFDLjava/lang/String;)Ljava/lang/String;",
            207,
            125,
        ),
        ("nullOrNot(Ljava/lang/Object;)Ljava/lang/String;", 10, 6),
    ];
    let compiled = compiled_of_the_class(&before_it_ran, CLASS);
    assert_in_machine_code_or_by_the_handler(&compiled);
    assert_made(&compiled, &methods);
    assert_eq!(compiled.len(), methods.len(), "{:?}", names_of(&compiled));

    // with a threshold of 2: the methods that are called twice, and those with a loop
    let compiled = compiled_of_the_class(&after_it_ran, CLASS);
    assert_in_machine_code_or_by_the_handler(&compiled);
    assert_made(
        &compiled,
        &[
            ("byATable(I)Ljava/lang/String;", 2, 10),
            ("byPairs(I)I", 9, 7),
            ("inALoop(I)I", 34, 1),
            ("counts(I)I", 21, 1),
        ],
    );
}

#[test]
#[cfg(feature = "jit")]
fn should_do_the_arithmetic_of_float_and_double_in_machine_code() {
    // The compiler has machine code for the arithmetic of `float` and `double`. The fixture
    // writes each result as its bits, so that a zero tells its sign and an infinity is told
    // from NaN: sums, differences, products and quotients of the two zeros, the infinities,
    // NaN, the largest and the smallest numbers, remainders, the sign of a number, and sums
    // in a loop. The machine has no instruction for a remainder: the code calls the function
    // of the VM that the interpreter goes by, and the log counts it as done by a function.
    // The three ways write what the reference JVM writes.
    const CLASS: &str = "samples.jit.FloatAndDoubleArithmeticExample";
    let (before_it_ran, after_it_ran) = run_three_ways(
        CLASS,
        &[
            "floats 0.0 and -0.0: 0 0 80000000 7fc00000; 0 0 0 7fc00000",
            "floats -0.0 and 1.5: 3fc00000 bfc00000 80000000 80000000; 80000000 0 0 7fc00000",
            "floats 1.5 and -2.75: bfa00000 40880000 c0840000 bf0ba2e9; 40400000 0 40100000 3f800000",
            "floats -2.75 and 3.4028235E38: 7f7fffff ff7fffff ff800000 80580000; c0b00000 0 40f20000 3f800000",
            "floats 3.4028235E38 and 1.4E-45: 7f7fffff 7f7fffff 34ffffff 7f800000; 7f800000 0 7f800000 3f800000",
            "floats 1.4E-45 and Infinity: 7f800000 ff800000 7f800000 0; 2 0 0 3f800000",
            "floats Infinity and -Infinity: 7fc00000 7f800000 ff800000 7fc00000; 7f800000 7fc00000 7f800000 7fc00000",
            "floats -Infinity and NaN: 7fc00000 7fc00000 7fc00000 7fc00000; ff800000 7fc00000 7f800000 7fc00000",
            "floats NaN and 0.0: 7fc00000 7fc00000 7fc00000 7fc00000; 7fc00000 7fc00000 7fc00000 7fc00000",
            "doubles 0.0 and -0.0: 0 0 8000000000000000 7ff8000000000000; 0 0 0 7ff8000000000000",
            "doubles -0.0 and 1.5: 3ff8000000000000 bff8000000000000 8000000000000000 8000000000000000; 8000000000000000 0 0 7ff8000000000000",
            "doubles 1.5 and -2.75: bff4000000000000 4011000000000000 c010800000000000 bfe1745d1745d174; 4008000000000000 0 4002000000000000 3ff0000000000000",
            "doubles -2.75 and 1.7976931348623157E308: 7fefffffffffffff ffefffffffffffff fff0000000000000 800b000000000000; c016000000000000 0 401e400000000000 3ff0000000000000",
            "doubles 1.7976931348623157E308 and 4.9E-324: 7fefffffffffffff 7fefffffffffffff 3ccfffffffffffff 7ff0000000000000; 7ff0000000000000 0 7ff0000000000000 3ff0000000000000",
            "doubles 4.9E-324 and Infinity: 7ff0000000000000 fff0000000000000 7ff0000000000000 0; 2 0 0 3ff0000000000000",
            "doubles Infinity and -Infinity: 7ff8000000000000 7ff0000000000000 fff0000000000000 7ff8000000000000; 7ff0000000000000 7ff8000000000000 7ff0000000000000 7ff8000000000000",
            "doubles -Infinity and NaN: 7ff8000000000000 7ff8000000000000 7ff8000000000000 7ff8000000000000; fff0000000000000 7ff8000000000000 7ff0000000000000 7ff8000000000000",
            "doubles NaN and 0.0: 7ff8000000000000 7ff8000000000000 7ff8000000000000 7ff8000000000000; 7ff8000000000000 7ff8000000000000 7ff8000000000000 7ff8000000000000",
            "remainders: 3fc00000 bff8000000000000; 80000000 7ff8000000000000; 7fc00000 4016000000000000",
            "signs: 80000000 0; 7fc00000 7ff0000000000000",
            "a sum in a loop: 500.0 333.3317",
        ],
    );

    // Of each method: the instructions that are machine code, all of its arithmetic but the
    // remainders among them, and the others, as `javap -c` shows them.
    let methods = [
        ("main([Ljava/lang/String;)V", 94, 83),
        ("bits(F)Ljava/lang/String;", 1, 3),
        ("bits(D)Ljava/lang/String;", 1, 3),
        ("ofFloats(FF)Ljava/lang/String;", 20, 6),
        ("ofDoubles(DD)Ljava/lang/String;", 20, 6),
        ("remainders(FFDD)Ljava/lang/String;", 8, 6),
        ("signs(FD)Ljava/lang/String;", 8, 4),
        ("sumOfHalves(I)D", 15, 2),
        ("sumOfThirds(I)F", 19, 2),
    ];
    for logged in [&before_it_ran, &after_it_ran] {
        let compiled = compiled_of_the_class(logged, CLASS);
        assert_in_machine_code_or_by_the_handler(&compiled);
        // every method of the fixture is called twice, or has a loop
        assert_made(&compiled, &methods);
        // The two remainders call a function of the VM that is no handler. A call of a
        // static method that the interpreter has found goes by a function as well.
        assert!(by_a_function_of(&compiled, "remainders(FFDD)Ljava/lang/String;") >= 2);
    }
}

#[test]
#[cfg(feature = "jit")]
fn should_convert_numbers_in_machine_code() {
    // The compiler has machine code for the fifteen conversions of one type of number to
    // another. The fixture converts numbers that the type they go to has no room for, NaN
    // and the infinities: a `float` or a `double` that is too large becomes the largest
    // number of the type, NaN becomes zero, and a whole number that a `float` has no room
    // for becomes the nearest one it has. The three ways write what the reference JVM
    // writes, and the log tells of each method how many of its instructions are in machine
    // code: all of its conversions.
    const CLASS: &str = "samples.jit.ConversionsExample";
    let (before_it_ran, after_it_ran) = run_three_ways(
        CLASS,
        &[
            "int 0: 0 0.0 0.0 0 0 0",
            "int -1: -1 -1.0 -1.0 -1 65535 -1",
            "int 127: 127 127.0 127.0 127 127 127",
            "int 128: 128 128.0 128.0 -128 128 128",
            "int -129: -129 -129.0 -129.0 127 65407 -129",
            "int 65535: 65535 65535.0 65535.0 -1 65535 -1",
            "int 65536: 65536 65536.0 65536.0 0 0 0",
            "int 16777217: 16777217 1.6777216E7 1.6777217E7 1 1 1",
            "int 2147483647: 2147483647 2.1474836E9 2.147483647E9 -1 65535 -1",
            "int -2147483648: -2147483648 -2.1474836E9 -2.147483648E9 0 0 0",
            "long -1: -1 -1.0 -1.0",
            "long 2147483648: -2147483648 2.1474836E9 2.147483648E9",
            "long -2147483649: 2147483647 -2.1474836E9 -2.147483649E9",
            "long 9007199254740993: 1 9.007199E15 9.007199254740992E15",
            "long 9223372036854775807: -1 9.223372E18 9.223372036854776E18",
            "long -9223372036854775808: 0 -9.223372E18 -9.223372036854776E18",
            "float -0.0: 0 0 -0.0",
            "float 1.9: 1 1 1.899999976158142",
            "float -1.9: -1 -1 -1.899999976158142",
            "float 2.1474836E9: 2147483647 2147483648 2.147483648E9",
            "float -1.0E19: -2147483648 -9223372036854775808 -9.999999980506448E18",
            "float 3.4028235E38: 2147483647 9223372036854775807 3.4028234663852886E38",
            "float Infinity: 2147483647 9223372036854775807 Infinity",
            "float -Infinity: -2147483648 -9223372036854775808 -Infinity",
            "float NaN: 0 0 NaN",
            "double -0.0: 0 0 -0.0",
            "double 1.9: 1 1 1.9",
            "double -1.9: -1 -1 -1.9",
            "double 2.1474836475E9: 2147483647 2147483647 2.1474836E9",
            "double -9.3E18: -2147483648 -9223372036854775808 -9.3E18",
            "double 1.0E300: 2147483647 9223372036854775807 Infinity",
            "double 1.0E-300: 0 0 0.0",
            "double Infinity: 2147483647 9223372036854775807 Infinity",
            "double -Infinity: -2147483648 -9223372036854775808 -Infinity",
            "double NaN: 0 0 NaN",
            "a sum of halves in a loop: 499500",
        ],
    );

    let methods = [
        ("main([Ljava/lang/String;)V", 148, 98),
        ("ofAnInt(I)Ljava/lang/String;", 24, 2),
        ("ofALong(J)Ljava/lang/String;", 12, 2),
        ("ofAFloat(F)Ljava/lang/String;", 12, 2),
        ("ofADouble(D)Ljava/lang/String;", 12, 2),
        ("halves(I)J", 22, 2),
    ];
    // every method of the fixture is called twice, or has a loop
    for logged in [&before_it_ran, &after_it_ran] {
        let compiled = compiled_of_the_class(logged, CLASS);
        assert_in_machine_code_or_by_the_handler(&compiled);
        assert_made(&compiled, &methods);
    }
}

#[test]
#[cfg(feature = "jit")]
fn should_not_trace_an_instruction_that_is_machine_code() {
    // An instruction is traced by its handler, so the trace is of the interpreter: an
    // instruction that the compiler made machine code of is not in it. The fixture has one
    // conversion, on a line of its own. With its method compiled before it runs and the
    // conversions traced, the program writes its number, and the log has nothing of that
    // conversion. Interpreted, the same program has it traced: the tests of the trace in
    // the other suite, which turn the compiler off for that.
    //
    // A build without debug assertions has no trace events at all: there the program
    // writes its number and nothing else, compiled or not.
    let envs = HashMap::from([(
        "RUST_LOG".to_string(),
        "rusty_jvm::vm::execution_engine::ops_conversion_processor=trace".to_string(),
    )]);
    let output = utils::get_output_with_raw_args_and_envs(
        &["-Xjit", "-Xcomp", "samples.tracing.InstructionTraceExample"],
        envs,
    );
    let lines: Vec<&str> = output.lines().collect();

    assert!(lines.contains(&"7"), "the program did not print its number");
    let of_the_conversion: Vec<&&str> = lines
        .iter()
        .filter(|line| line.contains("I2L -> 7->7"))
        .collect();
    assert!(of_the_conversion.is_empty(), "{of_the_conversion:?}");
}

#[test]
#[cfg(feature = "jit")]
fn should_hand_over_between_the_interpreter_and_compiled_code() {
    // With the threshold that the compiler has by itself, a program has methods that are
    // compiled and methods that are not, and they call each other. The loop of the run
    // interprets from one place where it can enter code to the next, and enters there. The
    // fixture has a loop that gets hot in the middle of its rounds, a method that the loop
    // calls often, which gets hot by its calls, and one that it calls seldom, which stays
    // interpreted and calls the hot one itself. The interpreted method throws what the
    // compiled loop catches, and the compiled method throws what the interpreted one
    // catches. The program writes what it writes on the reference JVM, each of the three
    // ways and with the threshold of the compiler.
    const CLASS: &str = "samples.jit.InterpretedAndCompiledExample";
    let expected = [
        "a loop that gets hot: 110916",
        "caught by the loop: 25",
        "caught by the method that is called seldom: 475",
    ];
    run_three_ways(CLASS, &expected);

    // A run that gives every VM a threshold has nothing to tell of the one the compiler
    // has by itself.
    if every_test_is_told_when_to_compile() {
        return;
    }
    let (logged, written) = run_with_log(&["-Xjit", "-Xlog:jit", CLASS]);
    assert_eq!(written, expected);
    // `seldom`, with its 500 calls and 1,425 rounds, and `main` are not compiled
    assert_eq!(hot_methods_of(&logged, CLASS), ["hotLoop(I)J", "often(I)I"]);
}

#[test]
#[cfg(feature = "jit")]
fn should_read_and_write_the_fields_of_an_instance_in_place() {
    // For `getfield` and `putfield` of a field that the interpreter has found, the code goes
    // from the reference to the word of the field by itself, and reads or writes the word
    // where it is: it calls nothing. The fixture reads and writes a field of each type, with
    // the least and the largest numbers, fields that a class above declares and fields of
    // another object, and reads and writes through a reference that is null: the code leaves
    // there, and the interpreter throws the exception with its message. The three ways write
    // what the reference JVM writes.
    const CLASS: &str = "samples.jit.FieldsOfAnInstanceExample";
    const VALUES: &str = "Lsamples/jit/FieldsOfAnInstanceExample$Values;";
    let (before_it_ran, after_it_ran) = run_three_ways(
        CLASS,
        &[
            "round 1: true -2 b -1000 100000 1.5 10000000000 0.3333333333333333 text 1 1 -1 -5000000000 null",
            "the ends: -128 0 -32768 -2147483648 1 -9223372036854775808 -9223372036854775808",
            "a field of another object: 9223372035781033983",
            "a sum of fields in a loop: 166665500",
            "read of null: Cannot read field \"number\" because \"<parameter1>\" is null, read 999",
            "write to null: Cannot assign field \"wide\" because \"<parameter1>\" is null, written",
            "round 2: false -1 c -2000 200000 3.0 20000000000 0.6666666666666666 text 2 2 -2 -10000000000 null",
            "the ends: 127 65535 32767 2147483647 2143289344 9223372036854775807 -4503599627370496",
            "a field of another object: -9223372035781033988",
            "a sum of fields in a loop: 166663500",
            "read of null: Cannot read field \"number\" because \"<parameter1>\" is null, read 999",
            "write to null: Cannot assign field \"wide\" because \"<parameter1>\" is null, written",
        ],
    );

    // Of each method: its instructions that are machine code whatever the interpreter has
    // found, its other instructions, and how many of those read or write a field, as
    // `javap -c` shows them.
    let methods = [
        ("main([Ljava/lang/String;)V".to_string(), 31, 34, 1),
        (format!("write({VALUES}I)V"), 49, 20, 12),
        (format!("read({VALUES})Ljava/lang/String;"), 13, 17, 13),
        (format!("writeTheEnds({VALUES}Z)V"), 33, 17, 7),
        (format!("readNumbers({VALUES})Ljava/lang/String;"), 7, 11, 7),
        (format!("ofTheNext({VALUES}I)J"), 18, 17, 16),
        (format!("sum({VALUES}I)J"), 24, 7, 6),
        (format!("readOfNull({VALUES})Ljava/lang/String;"), 3, 5, 1),
        (format!("writeToNull({VALUES})Ljava/lang/String;"), 3, 6, 1),
    ];
    let made: Vec<(&str, usize, usize)> = methods
        .iter()
        .map(|(method, in_machine_code, others, _)| (method.as_str(), *in_machine_code, *others))
        .collect();
    let in_machine_code = |compiled: &[(&str, Compiled)], method: &str| {
        let (_, made) = compiled.iter().find(|(name, _)| *name == method).unwrap();
        made.in_machine_code
    };

    // With a threshold of 2 a method is compiled when it is called the second time, or in
    // the rounds of its loop: the interpreter has found each of its fields by then, and each
    // is machine code. A run that has every VM compile a method before it runs has nothing
    // to tell of that.
    let compiled = compiled_of_the_class(&after_it_ran, CLASS);
    assert_in_machine_code_or_by_the_handler(&compiled);
    if !every_method_is_compiled_before_it_runs() {
        // but `ofTheNext`, which is inside the method that calls it
        let names = names_of(&compiled);
        let has_code = |method: &str| names.contains(&method);
        assert!(!has_code(&methods[5].0));
        let made: Vec<_> = made
            .iter()
            .filter(|(name, ..)| has_code(name))
            .copied()
            .collect();
        assert_eq!(made.len(), methods.len() - 1);
        assert_made(&compiled, &made);
        for (method, others_in_machine_code, _, fields) in &methods {
            if !has_code(method) {
                continue;
            }
            let least = others_in_machine_code + fields;
            assert!(in_machine_code(&compiled, method) >= least, "{method}");
        }
    }

    // With every method compiled before it has run, a field is machine code only where a
    // method that ran before has found it: the fields are kept for the class, by the constant
    // that names each. The first two methods have none found, and their fields go by the
    // handler for good.
    let compiled = compiled_of_the_class(&before_it_ran, CLASS);
    assert_in_machine_code_or_by_the_handler(&compiled);
    assert_made(&compiled, &made);
    for (method, others_in_machine_code, _, fields) in &methods[..2] {
        let with_the_fields = others_in_machine_code + fields;
        assert!(
            in_machine_code(&compiled, method) < with_the_fields,
            "{method}"
        );
    }
    // and `ofTheNext`, which runs after all the fields were read and written, has them all
    let (of_the_next, others_in_machine_code, _, fields) = &methods[5];
    assert!(in_machine_code(&compiled, of_the_next) >= others_in_machine_code + fields);
}

#[test]
#[cfg(feature = "jit")]
fn should_read_and_write_a_static_field_in_machine_code() {
    // The code reads and writes a static field where it is, once the interpreter keeps the
    // field for the class of the method, which it does when the class that declares the field
    // is initialized. The fixture reads and writes a static field of each type, with the least
    // and the largest numbers, a volatile one, and fields of other classes whose initializers
    // write a line: one class is first used when the method that uses it has its code, and a
    // read of a field that the class above declares initializes that class alone. Each class
    // is initialized where it is when the program is interpreted: the three ways write what
    // the reference JVM writes.
    const CLASS: &str = "samples.jit.StaticFieldsOfAClassExample";
    let (before_it_ran, after_it_ran) = run_three_ways_with(
        &["-XX:-Inline"],
        CLASS,
        &[
            "round 1: true -2 b -1000 100000 1.5 10000000000 0.3333333333333333 text 1 1 -1",
            "the ends: -128 0 -32768 -2147483648 1 -9223372036854775808 -9223372036854775808",
            "Counter is initialized",
            "of another class: 303000000101",
            "a sum in a loop: 166665500",
            "a class that is used late: -1",
            "Above is initialized",
            "a field of the class above: 1",
            "round 2: false -1 c -2000 200000 3.0 20000000000 0.6666666666666666 text 2 2 -2",
            "the ends: 127 65535 32767 2147483647 2143289344 9223372036854775807 -4503599627370496",
            "of another class: 612000000103",
            "a sum in a loop: 166663500",
            "a class that is used late: -1",
            "Below is initialized",
            "a field of the class above: 3",
            "round 3: false 0 d -3000 300000 4.5 30000000000 1.0 text 3 3 -3",
            "the ends: 127 65535 32767 2147483647 2143289344 9223372036854775807 -4503599627370496",
            "of another class: 930000000106",
            "a sum in a loop: 166662500",
            "Late is initialized",
            "a class that is used late: 10",
            "a field of the class above: 3",
        ],
    );

    // Of each method: its instructions of the groups that are machine code whatever is kept,
    // its other instructions, and how many of those read or write a static field that is kept
    // when the method is compiled at its second call, as `javap -c` shows them.
    let methods = [
        ("main([Ljava/lang/String;)V", 19, 27, 6),
        ("write(I)V", 34, 18, 11),
        ("read()Ljava/lang/String;", 0, 14, 11),
        ("writeTheEnds(Z)V", 26, 17, 7),
        ("readNumbers()Ljava/lang/String;", 0, 11, 7),
        ("count(I)J", 7, 9, 7),
        ("sum(I)J", 17, 7, 6),
        // the class of its field is not initialized when it is compiled: by the handler,
        // which initializes the class at the third call
        ("late(I)I", 6, 3, 0),
        // one of its two fields is of a class that is initialized after it is compiled
        ("inherited(I)I", 8, 3, 1),
        ("told(Ljava/lang/String;I)I", 2, 3, 1),
    ];
    let made: Vec<(&str, usize, usize)> = methods
        .iter()
        .map(|(method, of_the_groups, others, _)| (*method, *of_the_groups, *others))
        .collect();
    let in_machine_code = |compiled: &[(&str, Compiled)], method: &str| {
        let (_, made) = compiled.iter().find(|(name, _)| *name == method).unwrap();
        made.in_machine_code
    };

    // With a threshold of 2 a method is compiled when it is called the second time, or in
    // the rounds of its loop: the fields that it read and wrote before are kept, and are
    // machine code. A run that has every VM compile a method before it runs has nothing to
    // tell of that.
    let compiled = compiled_of_the_class(&after_it_ran, CLASS);
    assert_in_machine_code_or_by_the_handler(&compiled);
    assert_made(&compiled, &made);
    if !every_method_is_compiled_before_it_runs() {
        for (method, of_the_groups, _, kept) in &methods {
            // at the least: a later step of the compiler has more in machine code
            let made = in_machine_code(&compiled, method);
            assert!(made >= of_the_groups + kept, "{method}");
        }
    }

    // With every method compiled before it has run, the first two have no field kept: their
    // static fields go by the handler for good.
    let compiled = compiled_of_the_class(&before_it_ran, CLASS);
    assert_in_machine_code_or_by_the_handler(&compiled);
    assert_made(&compiled, &made);
    for (method, of_the_groups, _, _) in &methods[..2] {
        assert_eq!(
            in_machine_code(&compiled, method),
            *of_the_groups,
            "{method}"
        );
    }
}

#[test]
#[cfg(feature = "jit")]
fn should_load_and_store_the_elements_of_an_array_in_place() {
    // For the array loads, the array stores but `aastore`, and `arraylength`, the code goes
    // from the reference to the array by itself, and reads or writes the element where it
    // is: it has the null check and the check of the index, and calls nothing. The fixture
    // loads and stores an element of each type, with the least and the largest numbers and
    // with numbers that are too large for the element, elements of arrays of references and
    // of arrays of arrays, and asks for an element that the array does not have and for an
    // element and the length of no array: the code leaves there, and the interpreter throws
    // the exception with its message. The three ways write what the reference JVM writes.
    const CLASS: &str = "samples.jit.ArrayElementsByAFunctionExample";
    let (before_it_ran, after_it_ran) = run_three_ways(
        CLASS,
        &[
            "round 1: true -2 b -1000 100000 1.5 10000000000 0.3333333333333333 false00000.000.0",
            "the ends: -128 0 -32768 -2147483648 1 -9223372036854775808 -9223372036854775808",
            "too large for the element: -25 64281 -15336",
            "references: c null a round 1 3",
            "an array of arrays: 26",
            "a sum in a loop: 4950",
            "no such element: ArrayIndexOutOfBoundsException: Index -1 out of bounds for length 3; ArrayIndexOutOfBoundsException: Index 3 out of bounds for length 3; loaded 3; ArrayIndexOutOfBoundsException: Index -1 out of bounds for length 3; ArrayIndexOutOfBoundsException: Index 3 out of bounds for length 3; stored",
            "no array: NullPointerException: Cannot load from int array because \"<parameter1>\" is null; NullPointerException: Cannot store to int array because \"<parameter1>\" is null; Cannot read the array length because \"<parameter1>\" is null; length 3",
            "round 2: false -1 c -2000 200000 3.0 20000000000 0.6666666666666666 false00000.000.0",
            "the ends: 127 65535 32767 2147483647 2143289344 9223372036854775807 -4503599627370496",
            "too large for the element: -49 63281 24664",
            "references: c null a round 2 3",
            "an array of arrays: 34",
            "a sum in a loop: 9900",
            "no such element: ArrayIndexOutOfBoundsException: Index -1 out of bounds for length 3; ArrayIndexOutOfBoundsException: Index 3 out of bounds for length 3; loaded 3; ArrayIndexOutOfBoundsException: Index -1 out of bounds for length 3; ArrayIndexOutOfBoundsException: Index 3 out of bounds for length 3; stored",
            "no array: NullPointerException: Cannot load from int array because \"<parameter1>\" is null; NullPointerException: Cannot store to int array because \"<parameter1>\" is null; Cannot read the array length because \"<parameter1>\" is null; length 3",
        ],
    );

    // Of each method: its instructions that are machine code whatever the interpreter has
    // found, its other instructions, and how many of those load or store an element, but a
    // reference that is stored, or ask for a length, as `javap -c` shows them.
    let methods = [
        ("main([Ljava/lang/String;)V", 62, 52, 3),
        ("ofEachType(I)Ljava/lang/String;", 93, 38, 24),
        ("theEnds(Z)Ljava/lang/String;", 68, 34, 14),
        ("narrowed(I)Ljava/lang/String;", 27, 11, 6),
        (
            "references([Ljava/lang/String;I)Ljava/lang/String;",
            29,
            18,
            9,
        ),
        ("grid(II)I", 53, 12, 10),
        ("sum([II)J", 28, 5, 4),
        ("loadAt([II)Ljava/lang/String;", 5, 8, 1),
        ("storeAt([II)Ljava/lang/String;", 6, 8, 1),
        ("lengthOf([I)Ljava/lang/String;", 3, 5, 1),
    ];
    let made: Vec<(&str, usize, usize)> = methods
        .iter()
        .map(|(method, of_the_groups, others, _)| (*method, *of_the_groups, *others))
        .collect();
    // The instructions name no constant, so nothing has to be found for them: they are
    // machine code when a method is compiled before it has run as well.
    for logged in [&before_it_ran, &after_it_ran] {
        let compiled = compiled_of_the_class(logged, CLASS);
        assert_in_machine_code_or_by_the_handler(&compiled);
        assert_made(&compiled, &made);
        for (method, of_the_groups, _, of_arrays) in &methods {
            let (_, made) = compiled.iter().find(|(name, _)| name == method).unwrap();
            assert!(
                made.in_machine_code >= of_the_groups + of_arrays,
                "{method}"
            );
        }
    }
}

#[test]
#[cfg(feature = "jit")]
fn should_make_an_object_by_a_function() {
    // For `new` of a class that is initialized, the code calls a function of the VM that
    // makes room on the heap, makes the instance and puts the reference to it on the operand
    // stack. The fixture runs with a heap of eight megabytes. It makes many times that in
    // objects that are garbage at once, so the heap is collected while a loop is in its code,
    // with an object that only a local of the frame holds. Then it keeps every object until
    // there is no room: the code leaves, and the interpreter throws the `OutOfMemoryError`.
    // A class whose initializer writes a line is first made an instance of when the loop has
    // its code: the handler initializes it there. The three ways write what the reference
    // JVM writes with the same heap.
    const CLASS: &str = "samples.jit.ObjectsMadeByCompiledCodeExample";
    const NODE: &str = "Lsamples/jit/ObjectsMadeByCompiledCodeExample$Node;";
    let (before_it_ran, after_it_ran) = run_three_ways_with(
        &["-Xmx8m"],
        CLASS,
        &[
            "garbage: 179999700000",
            "held in the frame alone: 300083",
            "kept until there is no room: java.lang.OutOfMemoryError: Java heap space, after more than a thousand objects: true",
            "room again: 4999950000",
            "Late is initialized",
            "a class that is first used late: 0 21000",
        ],
    );
    let by_a_function = by_a_function_of;

    // With a threshold of 2 a loop gets its code when its class of objects is initialized:
    // the `new` goes by the function. The constructor is inside the loop, with those above it.
    // Its own code calls no function. `late` gets its code before its class is initialized: its `new`,
    // the call of its constructor and the field that it reads go by the handler.
    let compiled = compiled_of_the_class(&after_it_ran, CLASS);
    assert_in_machine_code_or_by_the_handler(&compiled);
    if !every_method_is_compiled_before_it_runs() {
        assert!(by_a_function(&compiled, "garbage(I)J") >= 1);
        assert_eq!(
            by_a_function(&compiled, &format!("$Node.<init>(J{NODE})V")),
            0
        );
        assert_eq!(by_a_function(&compiled, "late(I)I"), 0);
    }
    // With every method compiled before it has run, the first loop has nothing kept: its
    // `new` goes by the handler for good. The loop after it has the class kept.
    let compiled = compiled_of_the_class(&before_it_ran, CLASS);
    assert_in_machine_code_or_by_the_handler(&compiled);
    assert_eq!(by_a_function(&compiled, "garbage(I)J"), 0);
    assert!(by_a_function(&compiled, "heldInTheFrame(I)J") >= 2);
}

#[test]
#[cfg(feature = "jit")]
fn should_collect_a_full_heap_from_compiled_code_as_seldom_as_the_interpreter_does() {
    // A heap that is over its capacity with nothing to free is overfull again with each
    // object that the VM makes for itself, as it makes them while it raises an
    // `OutOfMemoryError`. The interpreter looks at that at every 4,096th instruction. A loop
    // of machine code looks at each of its rounds, and counts each look that finds the heap
    // overfull as the interpreter counts an instruction: it collected at each such round
    // before, seven times more than the interpreter for this fixture. The fixture keeps
    // objects until there is no room. With the compiler on it has the two collections more
    // of the function that makes an object, which tries before the code leaves and the
    // interpreter throws, and one where the count of the interpreter falls otherwise: three
    // more, and four are let by.
    //
    // A run that collects at every poll has nothing to tell of how often the heap is
    // collected.
    if utils::extra_vm_options()
        .iter()
        .any(|option| option.contains("GCStressAtSafepoints"))
    {
        return;
    }
    let collections = |way: &[&'static str]| {
        let rest = [
            "-Xmx8m",
            "-Xlog:gc",
            "samples.jit.ObjectsMadeByCompiledCodeExample",
        ];
        let output = utils::get_output_with_idle_stdin(&[way, &rest].concat(), utils::patience());
        assert!(output.contains("java.lang.OutOfMemoryError: Java heap space"));
        output
            .lines()
            .filter(|line| line.contains("[gc] GC("))
            .count()
    };
    let interpreted = collections(&["-Xint"]);
    assert!(interpreted >= 5, "{interpreted} collections interpreted");
    for way in [
        &["-Xjit", "-XX:CompileThreshold=2"][..],
        &["-Xjit", "-Xcomp"],
    ] {
        let compiled = collections(way);
        assert!(
            compiled <= interpreted + 4,
            "{way:?}: {compiled} collections, and {interpreted} interpreted"
        );
    }
}

#[test]
#[cfg(feature = "jit")]
fn should_tell_and_cast_the_class_of_an_object_by_a_function() {
    // For `instanceof` and `checkcast` the code calls a function of the VM that looks up
    // the answer which the interpreter keeps for the class of the object. The fixture asks
    // of objects of the class itself, of a class below it, of classes with an interface, of
    // arrays, of more classes than an instruction keeps at hand, and of null. The second
    // and the third time a method is called, its objects are of classes that its
    // instructions did not meet before: the code leaves there, and the interpreter finds
    // the answer. A cast that fails is thrown by the interpreter, with the message that
    // tells the two classes. The three ways write what the reference JVM writes.
    const CLASS: &str = "samples.jit.CastsByAFunctionExample";
    let (before_it_ran, after_it_ran) = run_three_ways(
        CLASS,
        &[
            "instances: S------ SQ----- ------O ------- ",
            "corners of the shapes: 4",
            "casts: class samples.jit.CastsByAFunctionExample$Circle cannot be cast to class samples.jit.CastsByAFunctionExample$Square (samples.jit.CastsByAFunctionExample$Circle and samples.jit.CastsByAFunctionExample$Square are in unnamed module of loader 'app'); a square of 4; class java.lang.String cannot be cast to class samples.jit.CastsByAFunctionExample$Square (java.lang.String is in module java.base of loader 'bootstrap'; samples.jit.CastsByAFunctionExample$Square is in unnamed module of loader 'app'); null; ",
            "instances: SQC---- ------- ------- ---AH-- S------ ",
            "corners of the shapes: 8",
            "casts: a square of 8; class samples.jit.CastsByAFunctionExample$Stone cannot be cast to class samples.jit.CastsByAFunctionExample$Square (samples.jit.CastsByAFunctionExample$Stone and samples.jit.CastsByAFunctionExample$Square are in unnamed module of loader 'app'); class [I cannot be cast to class samples.jit.CastsByAFunctionExample$Square ([I is in module java.base of loader 'bootstrap'; samples.jit.CastsByAFunctionExample$Square is in unnamed module of loader 'app'); class [Lsamples.jit.CastsByAFunctionExample$Shape; cannot be cast to class samples.jit.CastsByAFunctionExample$Square ([Lsamples.jit.CastsByAFunctionExample$Shape; and samples.jit.CastsByAFunctionExample$Square are in unnamed module of loader 'app'); class samples.jit.CastsByAFunctionExample$Circle cannot be cast to class samples.jit.CastsByAFunctionExample$Square (samples.jit.CastsByAFunctionExample$Circle and samples.jit.CastsByAFunctionExample$Square are in unnamed module of loader 'app'); ",
            "instances: ------O -----L- ---AH-- ------- SQC---- ------- ",
            "corners of the shapes: 8",
            "casts: class java.lang.Integer cannot be cast to class samples.jit.CastsByAFunctionExample$Square (java.lang.Integer is in module java.base of loader 'bootstrap'; samples.jit.CastsByAFunctionExample$Square is in unnamed module of loader 'app'); class java.util.ArrayList cannot be cast to class samples.jit.CastsByAFunctionExample$Square (java.util.ArrayList is in module java.base of loader 'bootstrap'; samples.jit.CastsByAFunctionExample$Square is in unnamed module of loader 'app'); class [Lsamples.jit.CastsByAFunctionExample$Square; cannot be cast to class samples.jit.CastsByAFunctionExample$Square ([Lsamples.jit.CastsByAFunctionExample$Square; and samples.jit.CastsByAFunctionExample$Square are in unnamed module of loader 'app'); class java.lang.Object cannot be cast to class samples.jit.CastsByAFunctionExample$Square (java.lang.Object is in module java.base of loader 'bootstrap'; samples.jit.CastsByAFunctionExample$Square is in unnamed module of loader 'app'); a square of 8; null; ",
            "a sum in a loop: 4000",
        ],
    );

    // Of each method: its instructions that are machine code whatever the interpreter has
    // found, its other instructions, and how many of those are an `instanceof` or a
    // `checkcast`, as `javap -c` shows them.
    let methods = [
        ("main([Ljava/lang/String;)V", 85, 74, 0),
        (
            "instances([Ljava/lang/Object;)Ljava/lang/String;",
            69,
            21,
            7,
        ),
        ("corners([Ljava/lang/Object;)I", 25, 6, 2),
        ("casts([Ljava/lang/Object;)Ljava/lang/String;", 30, 17, 1),
        ("sum([Ljava/lang/Object;I)J", 29, 9, 4),
    ];
    let made: Vec<(&str, usize, usize)> = methods
        .iter()
        .map(|(method, of_the_groups, others, _)| (*method, *of_the_groups, *others))
        .collect();
    for logged in [&before_it_ran, &after_it_ran] {
        let compiled = compiled_of_the_class(logged, CLASS);
        assert_in_machine_code_or_by_the_handler(&compiled);
        assert_made(&compiled, &made);
    }
    // With a threshold of 2 a method gets its code in the second round of its loop, when
    // the interpreter has read the constants of its casts: each cast goes by the function.
    // A run that has every VM compile a method before it runs has nothing to tell of that.
    if !every_method_is_compiled_before_it_runs() {
        let compiled = compiled_of_the_class(&after_it_ran, CLASS);
        for (method, _, _, casts) in &methods[1..] {
            let (_, made) = compiled.iter().find(|(name, _)| name == method).unwrap();
            assert!(made.by_a_function >= *casts, "{method}");
        }
    }
}

#[test]
#[cfg(feature = "jit")]
fn should_call_the_code_of_a_method_from_the_code_that_calls_it() {
    // For an `invokestatic` and an `invokespecial` of a method that the interpreter has
    // found, the code calls a function of the VM that makes the frame of the method and
    // calls its code. The fixture has calls with arguments and results of every type, a
    // constructor that calls the one of its superclass, a method that calls itself, an
    // exception thrown three calls down and caught at the top, whose stack trace has the
    // lines that it has interpreted, and a recursion with no end, which gets its
    // `StackOverflowError` three times, after which the program goes on. It also has what the
    // compiler leaves to the handler: a `synchronized` method, a native one, and a method of
    // a class that is not initialized when its caller is compiled, whose initializer runs
    // at the call. The three ways write what the reference JVM writes.
    const CLASS: &str = "samples.jit.CallsFromCodeToCodeExample";
    let (before_it_ran, after_it_ran) = run_three_ways_with(
        &["-XX:-Inline"],
        CLASS,
        &[
            "Late is initialized",
            "the sum of the rounds: 60000034727",
            "the calls of the locked method: 12",
            "a shape with 1 corners: 4",
            "a square with 4 corners and an area of 4.0: 16",
            "a shape with 3 corners: 12",
            "a square with 4 corners and an area of 16.0: 16",
            "caught: thrown in round 0",
            "    at third:159",
            "    at second:155",
            "    at first:151",
            "    at main:90",
            "caught: thrown in round 1",
            "    at third:159",
            "    at second:155",
            "    at first:151",
            "    at main:90",
            "caught: thrown in round 2",
            "    at third:159",
            "    at second:155",
            "    at first:151",
            "    at main:90",
            "caught: thrown in round 3",
            "    at third:159",
            "    at second:155",
            "    at first:151",
            "    at main:90",
            "a recursion with no end was stopped 3 times",
            "and the program goes on: 610 500500",
            "a method that throws at every second call: 1100",
        ],
    );

    for logged in [&before_it_ran, &after_it_ran] {
        let compiled = compiled_of_the_class(logged, CLASS);
        assert_in_machine_code_or_by_the_handler(&compiled);
        // A method that calls itself has found itself when it is compiled, at the first
        // call or after it: each of its calls goes from its code to its code.
        assert!(by_a_function_of(&compiled, "fib(I)I") >= 2);
        assert!(by_a_function_of(&compiled, "sumTo(I)J") >= 1);
        assert!(by_a_function_of(&compiled, "noEnd(I)I") >= 1);
    }
    // With a threshold of 2 a method has run once when it is compiled, and the interpreter
    // has found what it calls: the calls of static methods, of constructors and of the
    // method of a superclass are made by the function, or are no calls, as the code has a
    // small method in itself (`docs/jit.md` §4.4). The call of the `synchronized` method,
    // of the native one and of the class that was not initialized are neither. A run that
    // has every VM compile a method before it runs has nothing to tell of that.
    if !every_method_is_compiled_before_it_runs() {
        let compiled = compiled_of_the_class(&after_it_ran, CLASS);
        for (method, by_a_function) in [
            // the static methods of its first loop that are no small ones: it has run a round
            ("main([Ljava/lang/String;)V", 6),
            ("first(I)V", 1),
            ("second(I)V", 1),
            // `new`, and the constructor of the exception
            ("third(I)V", 2),
            // the constructor of the superclass
            ("$Square.<init>(D)V", 1),
            // the method of the superclass: the static method that it calls is inside it
            ("$Square.describe()Ljava/lang/String;", 1),
        ] {
            // at the least: a later step of the compiler has more go by a function
            assert!(
                by_a_function_of(&compiled, method) >= by_a_function,
                "{method}"
            );
        }
        // the `synchronized` method reads and writes a static field, and calls nothing
        assert_eq!(by_a_function_of(&compiled, "locked(I)I"), 0);
    }
}

#[test]
#[cfg(feature = "jit")]
fn should_call_the_code_of_the_method_of_an_object_from_the_code_that_calls_it() {
    // For an `invokevirtual` and an `invokeinterface` by a constant that the interpreter has
    // read, the code calls a function of the VM that takes the method which the interpreter
    // keeps for the class of the object, makes its frame and calls its code. The fixture
    // calls on objects of one class, of two, and of five at one instruction, a method that a
    // class has from the class above it, a default method of an interface, a private method,
    // a lambda, and a method that calls itself on the next object of a list. It also has
    // what the function leaves to the handler: a call on null, with the message that names
    // the method and the local, a `synchronized` method, a native one, and a method of an
    // array. The three ways write what the reference JVM writes.
    const CLASS: &str = "samples.jit.CallsOnAnObjectExample";
    let (before_it_ran, after_it_ran) = run_three_ways(
        CLASS,
        &[
            "corners of 1 classes: 0",
            "corners of 2 classes: 45",
            "corners of 3 classes: 70",
            "corners of 4 classes: 108",
            "corners of 5 classes: 150",
            "a circle with 0 corners",
            "a triangle with 3 corners",
            "exactly a square with 4 corners",
            "exactly a cube with 8 corners",
            "a star with 10 corners",
            "the sum of a list: 820",
            "weighed: 4100000000000, visits: 900",
            "by lambdas: 141 773943",
            "hashes that are the same again: true",
            "texts: text 42 samples.jit.CallsOnAnObjectExample$Circle 1.5 c [I samples.jit.CallsOnAnObjectExample$Node ",
            "classes: String Integer Circle Double Character int[] Node ",
            "round 0: 8",
            "round 1: 40",
            "round 2: Cannot invoke \"samples.jit.CallsOnAnObjectExample$Shape.corners()\" because \"<parameter1>\" is null",
            "round 3: 86",
            "round 4: 106",
            "round 5: Cannot invoke \"samples.jit.CallsOnAnObjectExample$Shape.corners()\" because \"<parameter1>\" is null",
            "a copy of an array: 7 3 3",
        ],
    );

    for logged in [&before_it_ran, &after_it_ran] {
        let compiled = compiled_of_the_class(logged, CLASS);
        assert_in_machine_code_or_by_the_handler(&compiled);
    }
    // With a threshold of 2 a method has run once when it is compiled, and the interpreter
    // has read the constants that its instructions call by. A run that has every VM compile
    // a method before it runs has nothing to tell of that.
    if !every_method_is_compiled_before_it_runs() {
        let compiled = compiled_of_the_class(&after_it_ran, CLASS);
        for (method, by_a_function) in [
            // the call by the interface
            ("corners([Lsamples/jit/CallsOnAnObjectExample$Shape;II)I", 1),
            // two calls by the interface, and the length of the text
            ("cornersOf(Lsamples/jit/CallsOnAnObjectExample$Shape;)I", 3),
            // the two calls of the default method, by the interface
            ("$Shape.describe()Ljava/lang/String;", 2),
            // the private method
            ("$Star.corners()I", 1),
            // the call of itself, on the next object of the list
            ("$Node.sum()J", 1),
            // the call by the interface of the lambda
            ("applied(Ljava/util/function/IntUnaryOperator;I)I", 1),
        ] {
            // at the least: a later step of the compiler has more go by a function
            assert!(
                by_a_function_of(&compiled, method) >= by_a_function,
                "{method}"
            );
        }
    }
}

#[test]
#[cfg(feature = "jit")]
fn should_return_from_compiled_code_by_the_handler_of_the_returns() {
    // A return of compiled code calls a function of the VM that has the handler of the
    // returns pop the frame. The fixture returns a value of every type, to code that called
    // and to the interpreter, from the middle of a loop, from a `try` with a `finally`, out
    // of a constructor, and out of `synchronized` methods, whose monitor another thread
    // then takes. The three ways write what the reference JVM writes.
    const CLASS: &str = "samples.jit.ReturnsFromCompiledCodeExample";
    let (before_it_ran, after_it_ran) = run_three_ways_with(
        &["-XX:-Inline"],
        CLASS,
        &[
            "the sum: 385705080923",
            "of float and double: 45.5",
            "the text: s11s22null3s40s51null2s73s80null1s102s113null0",
            "finally ran 12 times, and the counter is at 20",
            "after two threads the counter is at 221",
        ],
    );

    // The log counts a return with the instructions that go by the handler: each method
    // has one at the least, and the method with a return in each arm of its `try` three.
    for logged in [&before_it_ran, &after_it_ran] {
        let compiled = compiled_of_the_class(logged, CLASS);
        assert_in_machine_code_or_by_the_handler(&compiled);
        for (method, made) in &compiled {
            assert!(made.by_the_handler >= 1, "{method}");
        }
        let (_, with_finally) = compiled
            .iter()
            .find(|(method, _)| *method == "withFinally(I)I")
            .expect("withFinally is compiled");
        assert!(with_finally.by_the_handler >= 3);
    }
}

#[test]
#[cfg(feature = "jit")]
fn should_compile_a_method_again_with_what_the_interpreter_found_since() {
    // A method is compiled with what the interpreter has found of its constants by then, and
    // again when its code has waited long for what was not found: 256 times for each byte of
    // the method. The loops of the fixture get their code in three rounds of arithmetic, and
    // only then get to their fields, their `new`, their casts and their calls, for some
    // thousands of rounds: one loop calls, and the other only reads and writes fields, so
    // that its frame leaves the first code by the count alone. A third
    // method names a class that it never gets to. The three ways write what the reference
    // JVM writes.
    const CLASS: &str = "samples.jit.CompiledAgainExample";
    let (before_it_ran, after_it_ran) = run_three_ways(
        CLASS,
        &[
            "late: 21357345989",
            "late once more: 45564",
            "late fields: 1638368",
            "the circle: 5 30616235",
            "never: 12497500",
            "the rounds: 4044, the total: 35729111275",
        ],
    );

    for logged in [&before_it_ran, &after_it_ran] {
        let first = compiled_of_the_class(logged, CLASS);
        let again = compiled_again_of_the_class(logged, CLASS);
        assert_in_machine_code_or_by_the_handler(&first);
        assert_in_machine_code_or_by_the_handler(&again);
        for late in [
            "late(I)J",
            "lateFields(Lsamples/jit/CompiledAgainExample$Circle;I)J",
        ] {
            let of = |compiled: &[(&str, Compiled)]| -> Vec<Compiled> {
                let of_the_method = compiled.iter().filter(|(method, _)| *method == late);
                of_the_method.map(|(_, compiled)| *compiled).collect()
            };
            let (first, again) = (of(&first), of(&again));
            // the method has its first code once, and is compiled again once at the least
            assert_eq!(first.len(), 1, "{late}");
            assert!(!again.is_empty(), "{late}");
            // Each code has fewer instructions that go by the handler than the one before
            // it, and as many instructions in all, cut into the same blocks.
            let mut before = first[0];
            for now in again {
                assert!(now.by_the_handler < before.by_the_handler, "{late}");
                let instructions = |made: Compiled| {
                    made.in_machine_code + made.by_a_function + made.by_the_handler
                };
                assert_eq!(instructions(now), instructions(before), "{late}");
                assert_eq!((now.blocks, now.ways_in), (before.blocks, before.ways_in));
                before = now;
            }
        }
        // the method that waits for a class it never gets to is left as it is
        assert!(first.iter().any(|(method, _)| *method == "never(I)J"));
        assert!(again.iter().all(|(method, _)| *method != "never(I)J"));
    }
}

#[test]
#[cfg(feature = "jit")]
fn should_have_the_operand_stack_in_the_frame_where_the_vm_looks() {
    // Compiled code has what is on the operand stack in registers, inside a block, and
    // writes it to the frame where the VM can look and where the block ends. The fixture
    // has values on the operand stack at such places: a conditional expression and a `switch`
    // in the middle of a sum, of one slot and of two, references and null over the ends of
    // blocks, an object that is only on the operand stack of its method while another is
    // made and the heap is collected, and instructions that throw with values below their
    // operands, of which the message of a `NullPointerException` tells the frame. The three
    // ways write what the reference JVM writes. The runs with a collection at every poll
    // (`docs/jit.md` §11) are what finds a reference that was not written.
    const CLASS: &str = "samples.jit.OperandStackInRegistersExample";
    let (before_it_ran, after_it_ran) = run_three_ways(
        CLASS,
        &[
            "conditionals: 257488",
            "longs and doubles: 110030963068154 72536.8750000298",
            "a switch: 4379976",
            "references: 0none,40even;80even,120even;160even,200even;240even,280even;320even,360none; 45",
            "boxes through collections: 105390",
            "thrown: 224924 | / by zero | Index 9 out of bounds for length 8 | Cannot read field \"value\"",
            "collections asked for: 24",
        ],
    );

    for logged in [&before_it_ran, &after_it_ran] {
        let compiled = compiled_of_the_class(logged, CLASS);
        assert_in_machine_code_or_by_the_handler(&compiled);
        // the conditionals and the switches are machine code, but for the return
        for method in ["conditionals(I)J", "switches(I)J"] {
            let (_, made) = compiled
                .iter()
                .find(|(compiled, _)| *compiled == method)
                .unwrap_or_else(|| panic!("{method} is compiled"));
            assert!(made.in_machine_code >= 40, "{method}");
        }
    }
}

#[test]
#[cfg(feature = "jit")]
fn should_have_the_constants_that_were_loaded_in_the_code() {
    // `ldc`, `ldc_w` and `ldc2_w` put what the interpreter keeps for their constant on the
    // operand stack, by machine code that has the number or the reference in itself. The
    // loops of the fixture load an `int`, two `long`s, a `float` and two `double`s that no
    // instruction has in itself, strings and classes, and ask whether the string of a
    // constant is one object whichever code loads it. The three ways write what the
    // reference JVM writes.
    const CLASS: &str = "samples.jit.LoadedConstantsExample";
    let (before_it_ran, after_it_ran) = run_three_ways(
        CLASS,
        &[
            "mixed: -2087402786609576711",
            "parts: 6.161124919083855E11",
            "objects: 61000",
            "a string is one object: 6000",
        ],
    );
    let numbers = ["mixed(I)J", "parts(I)D"];
    let of = |compiled: &[(&str, Compiled)], method: &str| -> Vec<Compiled> {
        let of_the_method = compiled.iter().filter(|(compiled, _)| *compiled == method);
        of_the_method.map(|(_, compiled)| *compiled).collect()
    };

    // A method that is compiled when it has run a round has loaded the constants of its
    // loop: all of it is machine code, but for its return.
    let compiled = compiled_of_the_class(&after_it_ran, CLASS);
    assert_in_machine_code_or_by_the_handler(&compiled);
    if !every_method_is_compiled_before_it_runs() {
        for method in numbers {
            let [made] = of(&compiled, method)[..] else {
                panic!("{method} is compiled once");
            };
            assert_eq!(made.by_the_handler, 1, "{method}");
        }
    }

    // A method that is compiled before it has run has loaded none: its loads go by the
    // handler, which loads the constants and keeps them, and the method is compiled again
    // with them when its code has waited long (`docs/jit.md` §3).
    let first = compiled_of_the_class(&before_it_ran, CLASS);
    let again = compiled_again_of_the_class(&before_it_ran, CLASS);
    for method in numbers {
        let [first] = of(&first, method)[..] else {
            panic!("{method} is compiled once at first");
        };
        // the four loads of its loop, and its return
        assert_eq!(first.by_the_handler, 5, "{method}");
        let last = *of(&again, method).last().expect("it is compiled again");
        assert_eq!(last.by_the_handler, 1, "{method}");
        assert_eq!(last.in_machine_code, first.in_machine_code + 4, "{method}");
    }
}

#[test]
#[cfg(feature = "jit")]
fn should_have_a_small_method_inside_the_code_that_calls_it() {
    // Where compiled code calls a small method that the VM never looks into, by
    // `invokestatic` or by `invokespecial`, it has the instructions of the method in itself,
    // and makes no frame. The fixture has such methods with arguments and results of each
    // type, one that writes a static field and one that writes a field of an object, the
    // constructor of `Object` below another, and the method of a superclass. Three of them
    // throw, once each: the code leaves at the call, the interpreter makes the call, and the
    // exception has the frame of the small method on top of its stack trace, with its
    // line. The three ways write what the reference JVM writes.
    const CLASS: &str = "samples.jit.SmallMethodsInsideExample";
    let (before_it_ran, after_it_ran) = run_three_ways(
        CLASS,
        &[
            "numbers: 2332196075",
            "objects: 171000",
            "fields: 4498500 3000",
            "thrown: 340739 798 | / by zero in divide:78 from thrown:130 | Index 8 out of bounds for length 8 in at:74 from thrown:135 | Cannot read field \"uses\" because \"<parameter1>\" is null in use:70 from thrown:140",
        ],
    );
    for logged in [&before_it_ran, &after_it_ran] {
        assert_in_machine_code_or_by_the_handler(&compiled_of_the_class(logged, CLASS));
    }
    if every_method_is_compiled_before_it_runs() {
        return;
    }

    // With a threshold of 2 a loop gets its code when it has run a round, and has found the
    // methods that it calls. The small ones are inside it from then on.
    let compiled = compiled_of_the_class(&after_it_ran, CLASS);
    // the loop of numbers calls nothing
    assert_eq!(by_a_function_of(&compiled, "numbers(I)J"), 0);
    // the methods that only a loop with code calls are never called again: no code of
    // their own
    for inside in [
        "twice(I)I",
        "mix(IJI)J",
        "half(DF)D",
        "nothing()V",
        "count(I)V",
        // the one with a branch
        "isSmall(I)Z",
    ] {
        assert!(!names_of(&compiled).contains(&inside), "{inside}");
    }
    // a constructor has the one of `Object` in itself
    assert_eq!(by_a_function_of(&compiled, "$Shape.<init>(I)V"), 0);
    // A method that calls the one of its superclass is inside the loop that calls it, with
    // that one inside it: it has no code of its own.
    let calls_the_superclass = "$Square.twiceTheCorners()I";
    assert!(!names_of(&compiled).contains(&calls_the_superclass));
    // The method of the loop of fields makes an object. The constructor, which has that of
    // `Object` inside and writes a field last, is inside it, and so are the two methods
    // that write.
    assert_eq!(by_a_function_of(&compiled, "fields(I)J"), 1);
}

#[test]
#[cfg(feature = "jit")]
fn should_have_the_small_method_of_a_class_inside_a_call_on_an_object() {
    // A call on an object runs the method of the class of the object. Where the call has met
    // objects of one class or of two, compiled code asks the object for its class, and has
    // the instructions of the small method of that class in itself. For any other object it
    // makes the call. The fixture has calls by an interface and by a class, on objects of
    // one class, of two by turns, of three, and of a class that comes when the code is made;
    // methods that read and write the fields of their object and return a value of each
    // kind; a call on null, which throws with no frame of the method; and a method that
    // throws from inside, with its frame and its line. The three ways write what the
    // reference JVM writes.
    const CLASS: &str = "samples.jit.SmallMethodsOfObjectsInsideExample";
    let (before_it_ran, after_it_ran) = run_three_ways(
        CLASS,
        &[
            "one class: 4510500",
            "two classes: 116762",
            "three classes: 7493505",
            "a class that comes late: 68250",
            "fields: 6748500 4500 -8533519100157989412 3374250.0 2249504.5 a counter",
            "thrown: 1596 | Cannot invoke \"samples.jit.SmallMethodsOfObjectsInsideExample$Shape.corners()\" in thrown:185 from main:117 | Index 9 out of bounds for length 8 in at:106 from thrown:191",
        ],
    );
    for logged in [&before_it_ran, &after_it_ran] {
        assert_in_machine_code_or_by_the_handler(&compiled_of_the_class(logged, CLASS));
    }
    if every_method_is_compiled_before_it_runs() {
        return;
    }

    // With a threshold of 2 a loop gets its code when it has run a round. The methods that
    // only such a loop calls, on objects of the classes that its call has met by then, are
    // never called again, and have no code of their own.
    let compiled = compiled_of_the_class(&after_it_ran, CLASS);
    let names = names_of(&compiled);
    for inside in [
        "$Line.area(I)J",
        "$Square.late()I",
        "$Counter.count()I",
        "$Counter.add(I)V",
        "$Counter.keep(J)V",
        "$Counter.half()D",
        "$Counter.third()F",
        "$Counter.label()Ljava/lang/String;",
    ] {
        assert!(!names.contains(&inside), "{inside}");
    }
    // the methods of the classes that a call met when its loop had its code are called
    assert_compiled(&compiled, &["$Line.late()I", "$Dot.late()I"]);
    // Of a call that has met three classes, each with a method of its own, two methods are inside
    // the code, and the third is called.
    let of_three = ["$Line.sides()I", "$Dot.sides()I", "$Square.sides()I"];
    assert!(of_three.iter().any(|method| names.contains(method)));
}

#[test]
#[cfg(feature = "jit")]
fn should_have_small_methods_inside_one_another_in_the_code_that_calls_them() {
    // A small method that calls a small method, by `invokestatic` or by `invokespecial`, is
    // inside the code of a caller with the method that it calls, up to four of them inside
    // one another. The fixture has static methods three calls deep; a constructor with
    // those of its superclasses, down to that of `Object`, and a field written last; four
    // lambdas, whose classes have a method that calls the method with the body; six methods
    // that call each other, which is deeper than the code takes; and a division by zero and
    // a read of a field of null, each three calls deep: the exception has the frames of the
    // three methods, with their lines. The three ways write what the reference JVM writes.
    const CLASS: &str = "samples.jit.SmallMethodsInsideOneAnotherExample";
    let (before_it_ran, after_it_ran) = run_three_ways(
        CLASS,
        &[
            "statics: 22501500",
            "constructors: 13495500 Empty",
            "lambdas: 27048000",
            "deep: 4516500",
            "thrown: 58354 | / by zero in divided:71 from dividedAndOne:75 from dividedTwice:79 from thrown:159 | Cannot read field \"id\" because \"<parameter1>\" is null in idOf:83 from idOfAndOne:87 from idOfTwice:91 from thrown:164",
        ],
    );
    for logged in [&before_it_ran, &after_it_ran] {
        assert_in_machine_code_or_by_the_handler(&compiled_of_the_class(logged, CLASS));
    }
    if every_method_is_compiled_before_it_runs() {
        return;
    }

    // With a threshold of 2 a loop gets its code when it has run a round. The methods that
    // only such a loop calls, and those that they call, are never called again: they have
    // no code of their own. Among them are the methods of the classes of the lambdas, and
    // the methods with the bodies of the lambdas.
    let compiled = compiled_of_the_class(&after_it_ran, CLASS);
    let names = names_of(&compiled);
    for inside in [
        "scaled(IJ)J",
        "twiceAndOne(I)I",
        "$Named.<init>(I)V",
        "$Named.idTwice()I",
        "$Empty.<init>()V",
    ] {
        assert!(!names.contains(&inside), "{inside}");
    }
    let of_a_lambda = names
        .iter()
        .find(|name| name.contains("Lambda") || name.contains("lambda$"));
    assert_eq!(of_a_lambda, None);
    // the loop of static methods calls nothing
    assert_eq!(by_a_function_of(&compiled, "statics(I)J"), 0);

    // the six methods that call each other are all inside the loop
    assert_eq!(by_a_function_of(&compiled, "deep(I)J"), 0);
    for inside in [
        "six(I)I",
        "five(I)I",
        "four(I)I",
        "three(I)I",
        "two(I)I",
        "one(I)I",
    ] {
        assert!(!names.contains(&inside), "{inside}");
    }
}

#[test]
#[cfg(feature = "jit")]
fn should_have_methods_with_branches_inside_the_code_that_calls_them() {
    // A method with branches, casts and calls on objects is inside the code of its caller, but for
    // the ways through it that are rare: those that throw, and those that never ran. There the
    // code makes the call from its start, as it does where a check fails. The fixture has
    // choices of numbers, a switch, a local that is a number on one way and a string on the
    // other, constructors, setters that return their object, a field that is made the first
    // time, and calls on objects of two classes that then meet two more. Then it takes each rare
    // way once: a wrong argument, an index out of bounds, null, a wrong cast, a division by
    // zero, each with the frames of its methods and their lines. A counter tells that nothing
    // was written twice. The three ways write what the reference JVM writes.
    const CLASS: &str = "samples.jit.MethodsWithBranchesInsideExample";
    let (before_it_ran, after_it_ran) = run_three_ways(
        CLASS,
        &[
            "40305356 7254553165781741772 24037270 26672",
            "40305356 7254553165781741772 24037270 26672",
            "40305356 7254553165781741772 24037270 26672",
            "9004x3null[I",
            "sum: 1697012 3000",
            "IllegalArgumentException: below zero: -1 | checked:194 | oneOf:247 | thrown:221 | main:97",
            "IllegalArgumentException: below zero: -1 | checked:194 | oneOf:247 | thrown:221 | main:97",
            "ArrayIndexOutOfBoundsException: Index 4 out of bounds for length 4 | checked:196 | oneOf:248 | thrown:221 | main:97",
            "ArrayIndexOutOfBoundsException: Index 4 out of bounds for length 4 | checked:196 | oneOf:248 | thrown:221 | main:97",
            "NullPointerException: Cannot load from int array | checked:196 | oneOf:249 | thrown:221 | main:97",
            "NullPointerException: Cannot load from int array | checked:196 | oneOf:249 | thrown:221 | main:97",
            "ClassCastException: class java.lang.String cannot be cast to class samples.jit.MethodsWithBranchesInsideExample$Point | nameLength:202 | oneOf:250 | thrown:221 | main:97",
            "ClassCastException: class java.lang.String cannot be cast to class samples.jit.MethodsWithBranchesInsideExample$Point | nameLength:202 | oneOf:250 | thrown:221 | main:97",
            "NullPointerException: Cannot read field \"name\" | nameLength:203 | oneOf:251 | thrown:221 | main:97",
            "NullPointerException: Cannot read field \"name\" | nameLength:203 | oneOf:251 | thrown:221 | main:97",
            "NullPointerException: Cannot invoke \"String.length()\" | nameLength:203 | oneOf:252 | thrown:221 | main:97",
            "NullPointerException: Cannot invoke \"String.length()\" | nameLength:203 | oneOf:252 | thrown:221 | main:97",
            "ArithmeticException: / by zero | share:207 | oneOf:253 | thrown:221 | main:97",
            "ArithmeticException: / by zero | share:207 | oneOf:253 | thrown:221 | main:97",
            "1697012 4794",
            "late: 21991 500",
            "written: 5294",
        ],
    );
    for logged in [&before_it_ran, &after_it_ran] {
        assert_in_machine_code_or_by_the_handler(&compiled_of_the_class(logged, CLASS));
    }
    if every_method_is_compiled_before_it_runs() {
        return;
    }
    // the methods of the loop of numbers are inside it
    let compiled = compiled_of_the_class(&after_it_ran, CLASS);
    let names = names_of(&compiled);
    for inside in ["clamp(JJJ)J", "larger(DD)D", "days(I)I"] {
        assert!(!names.contains(&inside), "{inside}");
    }
    assert_eq!(by_a_function_of(&compiled, "numbers(I)J"), 0);
}

#[test]
#[cfg(feature = "jit")]
fn should_make_the_frames_of_the_methods_inside_only_where_one_is_needed() {
    // A method inside its caller has no frame. It gets one where it needs it after it has written
    // something: a check fails, or the method makes an object that the heap has to be collected for, an
    // array, a store of a reference to an array, or a call of a method that is not inside. The
    // fixture does each in hot loops: objects that only the registers of a method refer to while the
    // next is made, calls with values of each type below them, calls on objects of a class that
    // came late, an exception that the method catches itself. Then each of nine methods fails after
    // it wrote, and the trace has its frame, with its line, and a counter tells that it wrote
    // once. A method asks for the stack, and two call each other until it overflows. The
    // three ways write what the reference JVM writes, with a small heap too.
    const CLASS: &str = "samples.jit.FramesMadeInsideExample";
    let expected = [
        "-7269429722520888084 4557479015434843756 -4075060618651063776 1004 3205417498138632549",
        "-7269429722520888084 4557479015434843756 -4075060618651063776 1004 3205417498138632549",
        "-7269429722520888084 4557479015434843756 -4075060618651063776 1004 3205417498138632549",
        "1995208592747034224",
        "-4270197127660635368",
        "ArithmeticException | divides:204 | dividesToo:209 | one:243 | thrown:236 | main:71 | written 300",
        "NullPointerException | numberOf:214 | numberOfNext:219 | one:244 | thrown:236 | main:71 | written 600",
        "ClassCastException | cast:224 | one:245 | thrown:236 | main:71 | written 300",
        "NegativeArraySizeException | array:229 | one:246 | thrown:236 | main:71 | written 300",
        "ArrayStoreException | put:161 | one:247 | thrown:236 | main:71 | written 300",
        "ArrayIndexOutOfBoundsException | put:160 | one:248 | thrown:236 | main:71 | written 300",
        "NullPointerException | twoSteps:147 | one:249 | thrown:236 | main:71 | written 899",
        "IllegalStateException | checked:178 | checkedInside:264 | one:250 | thrown:236 | main:71 | written 300",
        "IllegalArgumentException | writesAndThrows:270 | one:251 | thrown:236 | main:71 | written 300",
        "200names:278 namesInside:284 namesInsideTwo:289 stack:295 main:73",
        "deep: true",
        "written: 445017",
    ];
    for options in [&[][..], &["-Xmx8m"]] {
        let (before_it_ran, after_it_ran) = run_three_ways_with(options, CLASS, &expected);
        for logged in [&before_it_ran, &after_it_ran] {
            assert_in_machine_code_or_by_the_handler(&compiled_of_the_class(logged, CLASS));
        }
        if every_method_is_compiled_before_it_runs() {
            continue;
        }
        // these are inside what calls them, though each writes and then calls, or can fail
        let compiled = compiled_of_the_class(&after_it_ran, CLASS);
        let names = names_of(&compiled);
        for inside in [
            "writesAndSums(II)I",
            "writesAndSumsWide(JILjava/lang/Object;D)J",
            "put([Ljava/lang/Object;ILjava/lang/Object;)Ljava/lang/Object;",
            "checkedOrLess(I)I",
            "dividesToo(II)I",
            "namesInsideTwo(I)Ljava/lang/String;",
        ] {
            assert!(!names.contains(&inside), "{inside}");
        }
    }
}

#[test]
#[cfg(feature = "jit")]
fn should_have_constructors_inside_when_a_class_with_a_finalizer_is_loaded() {
    // The constructor of `Object` notes an object of a class with a finalizer. Compiled code has
    // that constructor inside, asks the class of the object once a class with a finalizer was
    // loaded, and makes the call for an object that is to be finalized. The fixture makes objects
    // in hot loops before and after: of a class with a finalizer, of one that inherits it, of one
    // that takes it back, and of one that has none. Each that has one is finalized once. The
    // three ways write what the reference JVM writes.
    const CLASS: &str = "samples.jit.FinalizersInHotLoopsExample";
    let (_, after_it_ran) = run_three_ways(
        CLASS,
        &[
            "plain: 199990000",
            "mixed: 2024000",
            "plain: 199990000",
            "finalized: 2002000",
        ],
    );
    if every_method_is_compiled_before_it_runs() {
        return;
    }
    // the constructor of the plain class, and that of `Object`, are inside the loop
    let compiled = compiled_of_the_class(&after_it_ran, CLASS);
    assert_eq!(by_a_function_of(&compiled, "plain(I)J"), 1);
}

#[test]
#[cfg(feature = "jit")]
fn should_call_on_objects_of_many_classes_from_the_code() {
    // A call that has met objects of more than two classes finds the method in a table by the
    // class, and goes on with it: inside the code, or called by it. The fixture calls a method that nothing overrides, one that some classes override, one
    // that each has its own of and one that is too large to be inside, on five classes, and on
    // one that comes when the code is made; `Enum.ordinal` and `name` on four enums; and a method
    // of an interface on 600 classes, which take the places of the table from each other. A call
    // on null and a division by what a method inside returns throw in the right method. The
    // three ways write what the reference JVM writes.
    const CLASS: &str = "samples.jit.CallsOnManyClassesExample";
    let (before_it_ran, after_it_ran) = run_three_ways(
        CLASS,
        &[
            "3552000 4352546978768148216 21000 6000 6016500",
            "3552000 4352546978768148216 21000 12000 6016500",
            "2085000 -6410741260950154360 20000 18000 5392020",
            "null: all",
            "/ by zero: perLeg",
            "enums: 276000",
            "hundreds: -3089651024382574680",
        ],
    );
    for logged in [&before_it_ran, &after_it_ran] {
        assert_in_machine_code_or_by_the_handler(&compiled_of_the_class(logged, CLASS));
    }
}

#[test]
#[cfg(feature = "jit")]
fn should_call_any_method_that_it_finds_by_the_class_of_the_object() {
    // One call on objects of eleven classes, each with a method of its own, which the code knows
    // nothing of but where it is: with no local beside the arguments and with many, with a loop, one
    // that throws, one that is `synchronized`, one that makes objects, and two that make the same
    // call again, one of them until the stack is full. Also the native `hashCode` among others, calls
    // after collections, streams of eight lambdas, and a call that meets new classes long after it
    // was compiled. The three ways write what the reference JVM writes.
    const CLASS: &str = "samples.jit.CallsOfAnyMethodExample";
    let (before_it_ran, after_it_ran) = run_three_ways(
        CLASS,
        &[
            "Plain 42903490293598",
            "One 42906412195064",
            "Many 128727624158709",
            "Loop 2649816330722680388",
            "Throws 309",
            "Locked 44619174",
            "Makes 41086346",
            "Nested 42892052434770",
            "Nested 3289",
            "Nested 128693304668518",
            "null 0",
            "thrown 1033, nulls 2727",
            "the stack was full 3 times",
            "and is not now: 9",
            "hash codes 30000 10677003000",
            "after collections 10137469648685",
            "streams 2226442294326652623",
            "classes that came late 151479505228410",
        ],
    );
    for logged in [&before_it_ran, &after_it_ran] {
        assert_in_machine_code_or_by_the_handler(&compiled_of_the_class(logged, CLASS));
    }
}

#[test]
#[cfg(feature = "jit")]
fn should_compile_a_method_again_for_the_classes_that_its_calls_met_later() {
    // The code of a method calls the methods of the classes that its calls have met when it is
    // made, and has the VM call those of the others. When the VM has done so for long, the
    // method is compiled again. The calls of the fixture, one by a class and one by an interface,
    // meet objects of one class for thousands of rounds, and then those of the next, four
    // times. A loop that is entered once meets them while it runs. The class that comes last
    // throws, two frames deep, and a call on null throws. The three ways write what the
    // reference JVM writes.
    const CLASS: &str = "samples.jit.LaterClassesExample";
    let (before_it_ran, after_it_ran) = run_three_ways(
        CLASS,
        &[
            "a call by a class: 21332533380000",
            "a call by a class: 800020000",
            "a call by a class: 40332",
            "a call by a class: 800020000",
            "asked: 40000 40000",
            "a call by an interface: 800020000",
            "a call by an interface: 5599860000",
            "a call by an interface: 799980000",
            "a call by an interface: -799980000",
            "one loop: 2765698501800869014",
            "asked: 30000 160000 30000",
            "/ by zero: area from once from rounds",
            "null: once",
        ],
    );
    for logged in [&before_it_ran, &after_it_ran] {
        let again = compiled_again_of_the_class(logged, CLASS);
        assert_in_machine_code_or_by_the_handler(&again);
        for method in [
            "once(Lsamples/jit/LaterClassesExample$Shape;I)I",
            "apply(Ljava/util/function/IntUnaryOperator;JI)J",
            "oneLoop([Lsamples/jit/LaterClassesExample$Shape;I)J",
        ] {
            let times = again.iter().filter(|(again, _)| *again == method).count();
            // each code stays for as long as the VM runs, so there is an end to it
            assert!((1..=2).contains(&times), "{method}: {times}");
        }
    }
}

#[test]
#[cfg(feature = "jit")]
fn should_find_an_object_once_and_read_its_fields_as_they_are_now() {
    // The code finds an object once, and keeps where it is for the next field, and it keeps a
    // local that it has read in a register. The fixture reads fields of `this` over a loop with
    // a call that writes them, a local that is another object before the second read, a method
    // inside that writes its argument on one way, slots that have a half of a `long`, an `int`
    // and a reference one after the other, a method of `Object` that is called on an array, and
    // objects that a local alone holds while others are made and collected. A null in the
    // middle of a chain throws. The three ways write what the reference JVM writes.
    const CLASS: &str = "samples.jit.ObjectsFoundOnceExample";
    let (before_it_ran, after_it_ran) = run_three_ways(
        CLASS,
        &[
            "walked: 1816368992",
            "slots: -1663460624557276126",
            "same: 20000",
            "sum: 3742792497788451288 89703 4013371408179832534",
            "kept: 40995030001",
            "thrown: thrown thrown no: 119",
        ],
    );
    for logged in [&before_it_ran, &after_it_ran] {
        assert_in_machine_code_or_by_the_handler(&compiled_of_the_class(logged, CLASS));
    }
}

#[test]
#[cfg(feature = "jit")]
fn should_cast_objects_of_many_classes_in_the_code() {
    // Compiled code finds the answer to a cast in a table, by the class of the object, and asks the
    // VM for a class that has no place in it. The fixture asks objects of eleven kinds, arrays and
    // null among them, by a class, by interfaces and by types of arrays, and objects of 160 classes,
    // which are more than the table has places. A cast that is wrong throws in the method that
    // has it, with the message of the reference JVM. The three ways write what the reference JVM
    // writes.
    const CLASS: &str = "samples.jit.CastsOfManyClassesExample";
    let (before_it_ran, after_it_ran) = run_three_ways(
        CLASS,
        &[
            "kinds: -800301251519333248",
            "casts: -8401569226805889544",
            "many: 6609053942227711168",
            "wrong: value value no: 5",
            "class samples.jit.CastsOfManyClassesExample$Other cannot be cast to class samples.jit.CastsOfManyClassesExample$Plain (samples.jit.CastsOfManyClassesExample$Other and samples.jit.CastsOfManyClassesExample$Plain are in unnamed module of loader 'app')",
        ],
    );
    for logged in [&before_it_ran, &after_it_ran] {
        assert_in_machine_code_or_by_the_handler(&compiled_of_the_class(logged, CLASS));
    }
}

#[test]
#[cfg(feature = "jit")]
fn should_have_the_class_of_an_object_with_no_call() {
    // What describes an object keeps the `Class` object of its class, and `getClass` in compiled
    // code reads it there. The fixture asks objects of thirteen kinds, arrays, a lambda, a constant
    // of an enum with a body and a `Class` among them, has `getClass` twice in an `equals` that is
    // inside its caller, and in the methods of `EnumMap`, and asks null, which throws in the right
    // method. The three ways write what the reference JVM writes.
    const CLASS: &str = "samples.jit.GetClassInHotLoopsExample";
    let (before_it_ran, after_it_ran) = run_three_ways(
        CLASS,
        &[
            "classes: 2448221130832160725",
            "equal: 1200",
            "enum maps: 36461",
            "names: Object[] null in name Below",
        ],
    );
    for logged in [&before_it_ran, &after_it_ran] {
        assert_in_machine_code_or_by_the_handler(&compiled_of_the_class(logged, CLASS));
    }
}

#[test]
#[cfg(feature = "jit")]
fn should_run_loops_calls_and_recursion_as_compiled_code() {
    // The first compiler makes machine code of a method that does every instruction by the
    // handler of the interpreter. The interpreter loop enters the code at the start of a
    // method, at the head of a loop and after a call, and the code leaves at each call and at
    // each return. The fixture has loops, calls of each kind with arguments of each kind, and
    // recursion: of one method, of two, and 3,000 frames deep. Interpreted, compiled before a
    // method has run, and compiled when it has run once, it writes what the reference JVM
    // writes. With a threshold of 2 a method that is called once gets its code in the middle
    // of its loop, and goes on in the code at the next round.
    const CLASS: &str = "samples.jit.CompiledCallsExample";
    let (before_it_ran, after_it_ran) = run_three_ways(
        CLASS,
        &[
            "a loop: 500500",
            "a loop in a loop: 820",
            "a call in a loop: 338350",
            "arguments of each kind: 1099511627786 3.75 seven3",
            "a call on an object: 12",
            "a call by an interface: 42 -21",
            "a method that overrides: a counter at 1 A COUNTER AT 2",
            "recursion: 1307674368000 6765",
            "recursion of two methods: true false",
            "deep recursion: 3000",
            "a loop that is left from its middle: 105",
        ],
    );

    // every method of the fixture is compiled before its first call, and each once
    let compiled = compiled_of_the_class(&before_it_ran, CLASS);
    assert_in_machine_code_or_by_the_handler(&compiled);
    let mut methods = [
        "main([Ljava/lang/String;)V",
        "sumTo(I)J",
        "triangle(I)I",
        "square(I)I",
        "sumOfSquares(I)J",
        "mix(IJFDLjava/lang/String;[I)Ljava/lang/String;",
        "$Counter.<init>(I)V",
        "$Counter.add(I)Lsamples/jit/CompiledCallsExample$Counter;",
        "$Counter.value()I",
        "$Counter.name()Ljava/lang/String;",
        "$Loud.<init>(I)V",
        "$Loud.name()Ljava/lang/String;",
        "describe(Lsamples/jit/CompiledCallsExample$Counter;)Ljava/lang/String;",
        "$Twice.<init>()V",
        "$Twice.of(I)I",
        "$Negated.<init>()V",
        "$Negated.of(I)I",
        "apply(Lsamples/jit/CompiledCallsExample$Change;I)I",
        "factorial(I)J",
        "fibonacci(I)I",
        "isEven(I)Z",
        "isOdd(I)Z",
        "depth(I)I",
        "firstMultiple(II)I",
    ];
    methods.sort();
    assert_eq!(names_of(&compiled), methods);
    // straight code: one block, and the start is its one way in
    assert_eq!(told_of(&compiled, "square(I)I"), (1, 1, 4));
    // a loop: its head is a way in as well
    assert_eq!(told_of(&compiled, "sumTo(I)J"), (4, 2, 16));
    // a call: the instruction after it is a way in as well
    assert_eq!(told_of(&compiled, "depth(I)I"), (5, 2, 11));

    // With a threshold of 2: the methods that are called twice, and those with a loop.
    // `square` is not among them: it is one multiplication, and `sumOfSquares`, which gets
    // its code at its second round, has that in itself from then on, and calls nothing.
    let compiled = compiled_of_the_class(&after_it_ran, CLASS);
    assert_in_machine_code_or_by_the_handler(&compiled);
    if !every_method_is_compiled_before_it_runs() {
        assert!(!names_of(&compiled).contains(&"square(I)I"));
        assert_eq!(by_a_function_of(&compiled, "sumOfSquares(I)J"), 0);
    }
    assert_compiled(
        &compiled,
        &[
            "sumTo(I)J",
            "triangle(I)I",
            "sumOfSquares(I)J",
            "apply(Lsamples/jit/CompiledCallsExample$Change;I)I",
            "factorial(I)J",
            "fibonacci(I)I",
            "isEven(I)Z",
            "isOdd(I)Z",
            "depth(I)I",
            "firstMultiple(II)I",
        ],
    );
}

#[test]
#[cfg(feature = "jit")]
fn should_throw_and_catch_exceptions_in_compiled_code() {
    // An exception that a frame catches by itself leaves the frame in its code: the code goes
    // on at the handler. One that another frame catches makes the code leave, and the
    // interpreter loop enters the code of the frame that catches it, at its handler. The
    // fixture catches an exception where it is thrown, two frames up with a frame between
    // that has a value on its operand stack, and through two blocks of `finally`. It has
    // exceptions that the VM throws, one that is thrown again with its cause, a hundred in a
    // loop, the frames of a stack trace with their lines, and a recursion with no end. The
    // three ways write what the reference JVM writes.
    const CLASS: &str = "samples.jit.CompiledExceptionsExample";
    let (before_it_ran, after_it_ran) = run_three_ways(
        CLASS,
        &[
            "caught where it is thrown: quotient 25 caught / by zero",
            "caught two frames up: passed 11 caught below zero: -1",
            "through a finally: caught below zero: -1, which ran 2",
            "thrown by the VM: Index 5 out of bounds for length 3, a NullPointerException, a ClassCastException",
            "thrown again: again, because of below zero: -7",
            "in a loop: 100",
            "the frames of a trace:",
            "  bottom at line 50",
            "  middle at line 45",
            "  trace at line 131",
            "  main at line 21",
            "recursion with no end: a StackOverflowError",
        ],
    );

    let compiled = compiled_of_the_class(&before_it_ran, CLASS);
    assert_in_machine_code_or_by_the_handler(&compiled);
    let mut methods = [
        "main([Ljava/lang/String;)V",
        "caughtHere(I)Ljava/lang/String;",
        "twoFramesUp(I)Ljava/lang/String;",
        "middle(I)I",
        "bottom(I)I",
        "throughFinally(I)Ljava/lang/String;",
        "withFinally(I)I",
        "withFinallyBelow(I)I",
        "ofTheVm(I)Ljava/lang/String;",
        "lengthOf(Ljava/lang/String;)I",
        "thrownAgain()Ljava/lang/String;",
        "inALoop(I)I",
        "trace()[Ljava/lang/String;",
        "noEnd()Ljava/lang/String;",
        "deeper(I)I",
    ];
    methods.sort();
    assert_eq!(names_of(&compiled), methods);
    // the frame between the throw and the catch: a call, and the way in after it
    assert_eq!(told_of(&compiled, "middle(I)I"), (2, 2, 5));
    // a handler is a way in: the start, after the call, and the two handlers
    let (_, ways_in, _) = told_of(&compiled, "caughtHere(I)Ljava/lang/String;");
    assert!(ways_in >= 3, "{ways_in} ways in");

    let compiled = compiled_of_the_class(&after_it_ran, CLASS);
    assert_in_machine_code_or_by_the_handler(&compiled);
    assert_compiled(
        &compiled,
        &[
            "caughtHere(I)Ljava/lang/String;",
            "twoFramesUp(I)Ljava/lang/String;",
            "middle(I)I",
            "bottom(I)I",
            "ofTheVm(I)Ljava/lang/String;",
            "inALoop(I)I",
            "deeper(I)I",
        ],
    );
}

#[test]
#[cfg(feature = "jit")]
fn should_run_synchronized_and_native_methods_from_compiled_code() {
    // A synchronized method takes its monitor when its frame starts and gives it back when the
    // frame ends, by a return or by an exception, whichever way the method runs. A native
    // method has no code to compile: compiled code calls it as the interpreter does. In the
    // fixture two threads call a synchronized method of the class and one of an object 2,000
    // times each, a synchronized method throws and another thread then takes its monitor, one
    // calls itself, and a thread waits on a monitor for another. It calls natives of the JDK,
    // one of them in a loop. The three ways write what the reference JVM writes.
    const CLASS: &str = "samples.jit.CompiledMonitorsAndNativesExample";
    let (before_it_ran, after_it_ran) = run_three_ways(
        CLASS,
        &[
            "a synchronized method of the class: 4000",
            "a synchronized method of an object: 8000",
            "a synchronized block: 2000",
            "a synchronized method that throws: refused -1, held false, then taken for 9",
            "a synchronized method that calls itself: 50",
            "a monitor that is waited for: given",
            "a native method: tive main",
            "natives of numbers: 3ff8000000000000 c0000000 1.4142135623730951",
            "natives of objects: true java.lang.String 6",
            "a native method in a loop: 4604930618986332160",
            "a clock that never goes back: true",
        ],
    );

    // Two threads run the methods of the fixture, and either can be the one that compiles a
    // method: the log has them in no order that the test could tell.
    let compiled = compiled_of_the_class(&before_it_ran, CLASS);
    assert_in_machine_code_or_by_the_handler(&compiled);
    let mut methods = [
        "main([Ljava/lang/String;)V",
        "<init>()V",
        "$Adder.<init>(Lsamples/jit/CompiledMonitorsAndNativesExample;)V",
        "$Adder.run()V",
        "addShared(I)V",
        "addOwn(I)V",
        "inABlock(I)I",
        "throwsAndGivesBack()Ljava/lang/String;",
        "refuses(I)I",
        "$1.<init>([I)V",
        "$1.run()V",
        "countDown(I)I",
        "handedOver()Ljava/lang/String;",
        "$2.<init>(Ljava/lang/Object;[Ljava/lang/String;)V",
        "$2.run()V",
        "copied()Ljava/lang/String;",
        "sameHash(Ljava/lang/Object;)Z",
        "bitsOfDoubles(I)J",
        "clockGoesOn(I)Z",
    ];
    methods.sort();
    assert_eq!(names_of(&compiled), methods);
    // a synchronized method is compiled as any other: its monitor is the business of its frame
    assert_eq!(told_of(&compiled, "addShared(I)V"), (1, 1, 5));
    assert_eq!(told_of(&compiled, "countDown(I)I"), (5, 2, 11));

    // A Java method of the JDK is compiled as those of the fixture are. A native method never
    // is: the log has no line of the natives that the fixture calls.
    let of_the_jdk = of_methods(&before_it_ran);
    let has_a_line = |method: &str| of_the_jdk.iter().any(|line| line.starts_with(method));
    assert!(has_a_line(
        "java.lang.Long.toHexString(J)Ljava/lang/String;: "
    ));
    for native in [
        "java.lang.System.arraycopy(",
        "java.lang.System.nanoTime(",
        "java.lang.System.identityHashCode(",
        "java.lang.Double.doubleToRawLongBits(",
        "java.lang.Float.floatToRawIntBits(",
        "java.lang.Thread.holdsLock(",
        "java.lang.Thread.currentThread(",
        "java.lang.Object.hashCode(",
        "java.lang.Object.getClass(",
        "java.lang.Object.clone(",
    ] {
        assert!(!has_a_line(native), "a line of the native {native}");
    }

    let compiled = compiled_of_the_class(&after_it_ran, CLASS);
    assert_in_machine_code_or_by_the_handler(&compiled);
    assert_compiled(
        &compiled,
        &[
            "$Adder.run()V",
            "addShared(I)V",
            "addOwn(I)V",
            "inABlock(I)I",
            "refuses(I)I",
            "countDown(I)I",
            "bitsOfDoubles(I)J",
            "clockGoesOn(I)Z",
        ],
    );
}

#[rstest]
#[case::every_method_at_its_count(110, &["calledAndLooping(I)J", "calledOften(I)I", "calledSeldom(I)I", "main([Ljava/lang/String;)V", "withALongLoop(I)J"])]
#[case::one_more_than_ten_calls_of_ten_rounds(111, &["calledAndLooping(I)J", "calledOften(I)I", "main([Ljava/lang/String;)V", "withALongLoop(I)J"])]
#[case::calls_and_rounds_together(6_000, &["calledAndLooping(I)J", "calledOften(I)I", "main([Ljava/lang/String;)V", "withALongLoop(I)J"])]
#[case::one_more_than_calls_and_rounds_together(6_001, &["calledOften(I)I", "main([Ljava/lang/String;)V", "withALongLoop(I)J"])]
#[case::the_calls(7_500, &["calledOften(I)I", "main([Ljava/lang/String;)V", "withALongLoop(I)J"])]
#[case::one_more_than_the_calls(7_501, &["main([Ljava/lang/String;)V", "withALongLoop(I)J"])]
#[case::the_rounds_of_main_and_its_one_call(9_511, &["main([Ljava/lang/String;)V", "withALongLoop(I)J"])]
#[case::one_more_than_the_rounds_of_main_and_its_one_call(9_512, &["withALongLoop(I)J"])]
#[case::the_rounds_and_the_one_call(25_001, &["withALongLoop(I)J"])]
#[case::one_more_than_the_rounds_and_the_one_call(25_002, &[])]
#[cfg(feature = "jit")]
fn should_count_each_call_and_each_loop_round_up_to_the_threshold_of_the_option(
    #[case] threshold: u32,
    #[case] hot: &[&str],
) {
    // -XX:CompileThreshold sets how many calls and loop rounds make a method hot. The fixture
    // tells how many each of its methods has: 110, 6,000, 7,500, 9,511 and 25,001. A method is
    // hot with a threshold of just its count, and is not with one more: every call and every
    // round is counted, and nothing else is.
    if every_test_is_told_when_to_compile() {
        return;
    }
    let threshold = format!("-XX:CompileThreshold={threshold}");
    let (logged, written) = run_with_log(&[
        "-Xjit",
        &threshold,
        "-XX:-Inline",
        "-Xlog:jit",
        HOT_METHODS_EXAMPLE,
    ]);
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
        "-XX:CompileThreshold=100000",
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
#[case::turned_off(&["-Xint", "-Xlog:jit"])]
#[case::turned_on_and_then_off(&["-Xjit", "-Xint", "-Xlog:jit"])]
#[case::only_told_how_to_work(&["-Xint", "-Xcomp", "-XX:CompileThreshold=2", "-Xlog:jit"])]
fn should_log_nothing_while_the_compiler_is_off(#[case] jvm_options: &[&str]) {
    // With -Xint, and no -Xjit after it, the VM counts nothing: the log is empty, and the
    // program writes what it writes. -Xcomp and a threshold tell the compiler how to work. They
    // do not turn it on.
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
    // The compiler counts and compiles, and writes nothing of it.
    let (logged, written) = run_with_log(&[HOT_METHODS_EXAMPLE]);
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
    for jvm_options in [&["-Xint", option][..], &[option]] {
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

#[test]
#[cfg(feature = "jit")]
fn should_answer_natives_and_store_references_in_compiled_code() {
    // Compiled code has the thread that runs at hand, makes the identity hash code of an object by
    // itself, and has an object stored in an array that is known to take its class. The fixture
    // asks five threads for themselves, takes the hash codes of objects with a method of their own
    // for it and without one, and of null, looks into maps by both, and stores in arrays what they
    // take and what they refuse. The three ways write what the reference JVM writes.
    const CLASS: &str = "samples.jit.NativesInHotLoopsExample";
    let (before_it_ran, after_it_ran) = run_three_ways(
        CLASS,
        &[
            "threads: 15000, not the main one: true",
            "hash codes: 51000, above zero: 24000, thrown: 3000",
            "own: 3556653, -7, by the super class: true, plain: true",
            "maps: 500, 500, 3340",
            "stores: 63578",
            "stored: 936, refused: 778 java.lang.String, outside: 686, no array: 600",
        ],
    );
    for logged in [&before_it_ran, &after_it_ran] {
        assert_in_machine_code_or_by_the_handler(&compiled_of_the_class(logged, CLASS));
    }
}

#[test]
#[cfg(feature = "jit")]
fn should_have_the_known_methods_of_the_jdk_in_machine_code() {
    // The methods that give the bits of a number as another type are no code at all, and
    // `sqrt`, `floor`, `ceil` and `rint` are one machine instruction each. The fixture runs
    // them on both zeros, the smallest and the largest numbers, halves, infinities and every
    // kind of NaN, in loops, in small methods that are inside their callers, and with other
    // values below on the operand stack. The three ways write what the reference JVM writes.
    const CLASS: &str = "samples.jit.KnownMethodsExample";
    let (_, after_it_ran) = run_three_ways_with(
        &["-XX:-Inline"],
        CLASS,
        &[
            "0.0: 0.0 0.0 0.0 0.0 0.0",
            "-0.0: -0.0 -0.0 -0.0 -0.0 0.0",
            "4.9E-324: 2.2227587494850775E-162 0.0 1.0 0.0 4.9E-324",
            "-4.9E-324: NaN -1.0 -0.0 -0.0 4.9E-324",
            "0.5: 0.7071067811865476 0.0 1.0 0.0 0.5",
            "-0.5: NaN -1.0 -0.0 -0.0 0.5",
            "1.5: 1.224744871391589 1.0 2.0 2.0 1.5",
            "-1.5: NaN -2.0 -1.0 -2.0 1.5",
            "2.5: 1.5811388300841898 2.0 3.0 2.0 2.5",
            "-2.5: NaN -3.0 -2.0 -2.0 2.5",
            "3.5: 1.8708286933869707 3.0 4.0 4.0 3.5",
            "0.49999999999999994: 0.7071067811865475 0.0 1.0 0.0 0.49999999999999994",
            "4.503599627370496E15: 6.7108864E7 4.503599627370496E15 4.503599627370496E15 4.503599627370496E15 4.503599627370496E15",
            "4.5035996273704955E15: 6.710886399999999E7 4.503599627370495E15 4.503599627370496E15 4.503599627370496E15 4.5035996273704955E15",
            "-4.5035996273704955E15: NaN -4.503599627370496E15 -4.503599627370495E15 -4.503599627370496E15 4.5035996273704955E15",
            "2.0: 1.4142135623730951 2.0 2.0 2.0 2.0",
            "2.2250738585072014E-308: 1.4916681462400413E-154 0.0 1.0 0.0 2.2250738585072014E-308",
            "2.225073858507201E-308: 1.4916681462400412E-154 0.0 1.0 0.0 2.225073858507201E-308",
            "1.7976931348623157E308: 1.3407807929942596E154 1.7976931348623157E308 1.7976931348623157E308 1.7976931348623157E308 1.7976931348623157E308",
            "-1.7976931348623157E308: NaN -1.7976931348623157E308 -1.7976931348623157E308 -1.7976931348623157E308 1.7976931348623157E308",
            "Infinity: Infinity Infinity Infinity Infinity Infinity",
            "-Infinity: NaN -Infinity -Infinity -Infinity Infinity",
            "NaN: NaN NaN NaN NaN NaN",
            "NaN: NaN NaN NaN NaN NaN",
            "NaN: NaN NaN NaN NaN NaN",
            "2.147483647E9: 46340.950001051984 2.147483647E9 2.147483647E9 2.147483647E9 2.147483647E9",
            "0.1: 0.31622776601683794 0.0 1.0 0.0 0.1",
            "12345.0: 111.1080555135405 12345.0 12345.0 12345.0 12345.0",
            "bits: 4dc8613f856c2369",
            "roots: 93268853c2346fdf",
            "integers: 3328673061edf741",
            "inside: 610da73389ff0e5f",
            "nothing else: 7.25",
            "on the stack: 10.0 1086849027 6.25",
        ],
    );
    if every_method_is_compiled_before_it_runs() {
        return;
    }
    // the interpreter found the methods first: every instruction of this one is machine code
    // but its return
    let compiled = compiled_of_the_class(&after_it_ran, CLASS);
    let method = "nothingElse(DD)D";
    assert_eq!(by_a_function_of(&compiled, method), 0);
    assert_made(&compiled, &[(method, 31, 1)]);
}

#[test]
#[cfg(feature = "jit")]
fn should_return_from_calls_of_compiled_code_to_a_frame_that_tells_where_it_is() {
    // The code of a method leaves what it returns where its arguments were, and tells its caller by a
    // number that the frame is gone. The fixture has methods that return each kind of value with
    // others below it on the operand stack, exceptions at instructions after a call that returned,
    // whose line and handler are not those of the call, methods that get a monitor and hand it
    // back, and objects that only the frames of a recursion hold. The three ways write what the
    // reference JVM writes.
    const CLASS: &str = "samples.jit.ReturnsToCompiledCodeExample";
    run_three_ways_with(
        &["-XX:-Inline"],
        CLASS,
        &[
            "values: 5298507053966885116 8.889777777777778E7 10000 399980000",
            "references: 168890 20000",
            "thrown after a call: 3 116000",
            "caught between calls: 40 80 409823040",
            "monitors: 800120200 false false",
            "made while calls are there: 20951040",
            "down: 63000",
            "at samples.jit.ReturnsToCompiledCodeExample.down(ReturnsToCompiledCodeExample.java:208)",
            "at samples.jit.ReturnsToCompiledCodeExample.down(ReturnsToCompiledCodeExample.java:211)",
            "at samples.jit.ReturnsToCompiledCodeExample.down(ReturnsToCompiledCodeExample.java:211)",
            "at samples.jit.ReturnsToCompiledCodeExample.down(ReturnsToCompiledCodeExample.java:211)",
            "at samples.jit.ReturnsToCompiledCodeExample.trace(ReturnsToCompiledCodeExample.java:223)",
            "at samples.jit.ReturnsToCompiledCodeExample.main(ReturnsToCompiledCodeExample.java:22)",
        ],
    );
}

#[test]
#[cfg(feature = "jit")]
fn should_go_as_deep_as_the_stack_allows_by_calls_of_compiled_code() {
    // A call of compiled code compares one number with one limit, for the Java stack, the machine
    // stack, and a thread that is asked to stop. The fixture goes past the end of the stack of
    // threads of three sizes and goes on after it, uses most of a stack, and has a thread that only
    // calls, with no loop, while another thread collects all the time and has to stop it. The three
    // ways write what the reference JVM writes.
    const CLASS: &str = "samples.jit.RecursionInCompiledCodeExample";
    run_three_ways(
        CLASS,
        &[
            "warm: 333000",
            "past the end: true, after it: 500500",
            "past the end: true, after it: 500500",
            "past the end: true, after it: 500500",
            "deep: 800020000 177888895",
            "small: true 5050",
            "while others collect: 196418",
            "trees: 245730",
        ],
    );
}

#[test]
#[cfg(feature = "jit")]
fn should_tell_a_program_of_the_compiler_and_of_its_machine_code() {
    // `CompilationMXBean` names the compiler and tells how long it worked, and the pool `CodeCache`
    // how much machine code there is. With `-Xint` there is no such bean, and the pool stays. What
    // the fixture writes is what the reference JVM writes with the same option.
    const CLASS: &str = "samples.javacore.management.CompilationBeansExample";
    for (option, of_the_reference) in [("-Xjit", "-Xmixed"), ("-Xint", "-Xint")] {
        let reference = utils::run_reference_jvm(&[of_the_reference], CLASS);
        utils::assert_with_all_args(
            &[option],
            CLASS,
            &[],
            &reference.stdout,
            &reference.stderr,
            utils::ExecutionResult::Success,
            0,
            HashMap::new(),
        );
    }
}
