//! Performance tests: what one round of a work takes, on this VM and on the reference JVM.
//!
//! A work is a loop around one thing a program does: an addition, a field, a call
//! (`tests/test_data/PerformanceWorks.java`). Each work is run every way of [`WAYS`], and the
//! time of one round of it goes in one table.
//!
//! | | |
//! |---|---|
//! | the time of a round | a run of some rounds, less a run of none, by the rounds. Starting the VM is not in it. |
//! | the rounds | as many for each way as make the run a second longer than a run of none: a fast way does more of them |
//! | the clock | wall time. Machine instructions as well on macOS, where `/usr/bin/time -l` counts them. |
//! | `start` | the whole run of a program that does nothing |
//!
//! The measuring test asserts one thing: this VM does no work slower compiled than interpreted
//! ([`slower_compiled`]). What the reference JVM takes is printed, and nothing is asserted of it.
//!
//! The measuring test is ignored in an ordinary run of the tests: it takes some minutes, and
//! wants a machine that does nothing else. It starts one process at a time. By hand:
//!
//! ```shell
//! cargo test --release --test performance -- --ignored --nocapture
//! ```
//!
//! The tests that are not ignored make sure of what the measuring stands on: that the works come
//! to the same on both VMs, and that the arithmetic and the table are right.

mod utils;

use assert_cmd::cargo_bin;
use std::env;
use std::fmt::Write as _;
use std::fs::OpenOptions;
use std::io::Write as _;
use std::process::Command;
use std::time::{Duration, Instant};
use utils::ExecutionResult::Success;
use utils::TEST_PATH;

/// The class of the works.
const WORKS_CLASS: &str = "samples.performance.PerformanceWorks";

/// A work, and the rounds of it the measuring starts from: few enough for the slowest way to be
/// done with them in a moment.
struct Work {
    name: &'static str,
    rounds: u64,
}

const WORKS: [Work; 11] = [
    Work::new("loop", 1_000_000),
    Work::new("field", 500_000),
    Work::new("static", 500_000),
    Work::new("array", 500_000),
    Work::new("call", 500_000),
    Work::new("virtual", 500_000),
    Work::new("new", 200_000),
    Work::new("fib", 500),
    Work::new("sort", 250),
    Work::new("map", 25_000),
    Work::new("string", 25_000),
];

impl Work {
    const fn new(name: &'static str, rounds: u64) -> Self {
        Self { name, rounds }
    }
}

/// The work that does nothing: its time is that of the whole run.
const START: &str = "start";

/// The VM a way runs a work on.
#[derive(Clone, Copy)]
enum Vm {
    /// This one.
    UnderTest,
    /// The `java` of `JAVA_HOME`.
    Reference,
}

/// A way to run a work: a VM, and the options it gets.
struct Way {
    name: &'static str,
    vm: Vm,
    options: &'static [&'static str],
}

/// The ways, the one the others are compared with first.
const WAYS: [Way; 4] = [
    Way {
        name: "rusty-jvm, interpreted",
        vm: Vm::UnderTest,
        options: &["-Xint"],
    },
    Way {
        name: "rusty-jvm, compiled",
        vm: Vm::UnderTest,
        options: &["-Xjit"],
    },
    Way {
        name: "OpenJDK, interpreted",
        vm: Vm::Reference,
        options: &["-Xint"],
    },
    Way {
        name: "OpenJDK, compiled",
        vm: Vm::Reference,
        options: &[],
    },
];

/// Where the two ways of this VM are in [`WAYS`].
const INTERPRETED: usize = 0;
const COMPILED: usize = 1;

/// How many times what a round takes interpreted it may take compiled, by the machine
/// instructions, before the work counts as slower compiled. The instructions of a run are the
/// same to a hundredth from one run to the next, so the margin is small. It is there for a work
/// whose round is all calls and instructions of the heap, which the compiler still does by the
/// handlers of the interpreter: such a work takes the same both ways, a hundredth more or less.
const MOST_INSTRUCTIONS_COMPILED: f64 = 1.05;

/// The same by the time, where the instructions are not counted: a shared runner of CI gives
/// two runs of one program times that differ by more than a tenth.
const MOST_TIME_COMPILED: f64 = 1.25;

/// How much longer than a run of no rounds a run has to be for the time of a round to be told
/// by it.
///
/// The compiling of the methods of a work is in that time, and a second makes it a small part.
/// It was a third of a second: of the work with the map, which has 19 methods compiled, a round
/// compiled then took 1.24 times what it takes interpreted on a runner of CI, where the
/// compiler is slow for what the interpreter is, and 0.98 times over ten times the rounds.
const LONG_ENOUGH: Duration = Duration::from_millis(1_000);

/// A run shorter than this tells nothing of how many rounds a longer one needs.
const TOO_SHORT_TO_TELL: Duration = Duration::from_millis(10);

/// The most rounds a run is given: what the `int` of the works holds.
const MOST_ROUNDS: u64 = i32::MAX as u64;

/// What a run took.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Run {
    time: Duration,
    /// The machine instructions of the process, where the system counts them.
    instructions: Option<u64>,
}

impl Run {
    /// The less of two runs of the same thing, by each measure: what the machine did besides
    /// only ever adds.
    fn quicker(self, other: Run) -> Run {
        Run {
            time: self.time.min(other.time),
            instructions: match (self.instructions, other.instructions) {
                (Some(one), Some(another)) => Some(one.min(another)),
                (one, another) => one.or(another),
            },
        }
    }
}

/// What a round of a work takes one way.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Round {
    /// Zero where the rounds took no time that could be told.
    nanos: f64,
    instructions: Option<f64>,
}

impl Round {
    /// Of a work whose rounds a VM does in no time, however many they are: it has found that
    /// it can do without them.
    const TOO_QUICK_TO_TELL: Round = Round {
        nanos: 0.0,
        instructions: None,
    };
}

/// Whether a run tells what a round takes.
#[derive(Debug, PartialEq)]
enum Told {
    /// It was long enough.
    Yes,
    /// It was too short: a run of more rounds is to be tried.
    NotYet,
    /// It was too short, with the most rounds there are.
    Never,
}

/// A work, and what it takes each way of [`WAYS`], in their order.
struct Row {
    work: &'static str,
    ways: Vec<Round>,
}

#[test]
fn should_do_every_work_as_the_reference_jvm_does() {
    // With no arguments the class does a hundred rounds of every work and prints what each comes
    // to. A work that came to something else here would be timed for nothing.
    utils::assert_same_as_reference_jvm(&[], WORKS_CLASS, Success);
}

#[test]
fn should_do_every_work_the_same_when_it_is_compiled() {
    // With every method compiled before it runs, each work comes to what it comes to on the
    // reference JVM: a work that the compiled code did wrong would be timed for nothing. A
    // build without the compiler interprets them here, and tells so on its standard error.
    let compiled = utils::get_output_with_raw_args(&["-Xjit", "-Xcomp", WORKS_CLASS]);
    let reference = utils::run_reference_jvm(&[], WORKS_CLASS);
    assert_eq!(compiled, reference.stdout);
}

#[test]
fn should_do_as_many_rounds_of_a_work_as_it_is_asked_for() {
    // what the measuring runs: a work and its rounds, after one round that is not counted
    utils::assert_success_with_args(WORKS_CLASS, &["loop", "10"], "loop 10: 45\n");
    utils::assert_success_with_args(WORKS_CLASS, &["fib", "2"], "fib 2: 1220\n");
    utils::assert_success_with_args(WORKS_CLASS, &["start", "0"], "start 0: 0\n");
}

#[test]
fn should_take_the_time_of_a_round_from_two_runs() {
    let with_rounds = Duration::from_millis(1_300);
    let with_none = Duration::from_millis(300);
    assert_eq!(per_round_nanos(with_rounds, with_none, 1_000_000), 1_000.0);
    assert_eq!(per_round_nanos(with_rounds, with_none, 4_000_000_000), 0.25);
    // a run of rounds that was the quicker one, by what else the machine did: no time, not less
    assert_eq!(per_round_nanos(with_none, with_rounds, 1_000_000), 0.0);
    assert_eq!(per_round_nanos(with_rounds, with_none, 0), 0.0);
}

#[test]
fn should_take_the_instructions_of_a_round_from_two_runs() {
    assert_eq!(per_round(5_000_000, 1_000_000, 1_000), 4_000.0);
    assert_eq!(per_round(1_000_000, 5_000_000, 1_000), 0.0);
}

#[test]
fn should_try_more_rounds_until_a_run_is_long_enough() {
    // too short to tell by: sixteen times as many
    assert_eq!(more_rounds(1_000, Duration::from_millis(2)), 16_000);
    // a tenth of what is wanted: as many as make it a quarter over
    assert_eq!(more_rounds(1_000, LONG_ENOUGH / 10), 12_500);
    // nearly there: twice as many all the same, so that the next run is over for sure
    assert_eq!(more_rounds(1_000, LONG_ENOUGH * 29 / 30), 2_000);
    // never more than the works can count
    assert_eq!(
        more_rounds(MOST_ROUNDS / 2, Duration::from_millis(1)),
        MOST_ROUNDS
    );
}

#[test]
fn should_tell_when_a_run_is_long_enough_to_go_by() {
    assert_eq!(told(LONG_ENOUGH, 1_000), Told::Yes);
    assert_eq!(told(LONG_ENOUGH * 29 / 30, 1_000), Told::NotYet);
    assert_eq!(told(Duration::ZERO, 1_000), Told::NotYet);
    // no more rounds to try: a run that took some time is gone by, short as it is
    assert_eq!(told(Duration::from_millis(40), MOST_ROUNDS), Told::Yes);
    // and one that took none tells nothing: the VM does not do the rounds at all
    assert_eq!(told(Duration::from_millis(3), MOST_ROUNDS), Told::Never);
}

#[test]
fn should_read_the_instructions_a_process_retired() {
    let of_time = "        0.37 real         0.33 user         0.02 sys\n\
                   \x20           77594624  maximum resident set size\n\
                   \x20         3774251283  instructions retired\n\
                   \x20          708822102  cycles elapsed\n";
    assert_eq!(instructions_retired(of_time), Some(3_774_251_283));
    assert_eq!(instructions_retired("        0.37 real\n"), None);
    assert_eq!(instructions_retired(""), None);
}

#[test]
fn should_keep_the_quicker_of_two_runs_by_each_measure() {
    let one = Run {
        time: Duration::from_millis(300),
        instructions: Some(900),
    };
    let another = Run {
        time: Duration::from_millis(200),
        instructions: Some(1_000),
    };
    let quicker = Run {
        time: Duration::from_millis(200),
        instructions: Some(900),
    };
    assert_eq!(one.quicker(another), quicker);

    let uncounted = Run {
        time: Duration::from_millis(100),
        instructions: None,
    };
    assert_eq!(uncounted.quicker(uncounted), uncounted);
}

#[test]
fn should_show_a_time_in_three_figures_and_its_unit() {
    assert_eq!(show_time(0.3417), "0.342 ns");
    assert_eq!(show_time(4.83), "4.83 ns");
    assert_eq!(show_time(44.12), "44.1 ns");
    assert_eq!(show_time(441.4), "441 ns");
    assert_eq!(show_time(15_670.0), "15.7 µs");
    assert_eq!(show_time(1_330_000.0), "1.33 ms");
    assert_eq!(show_time(152_000_000.0), "152 ms");
    assert_eq!(show_time(2_500_000_000.0), "2.50 s");
    // three figures where a fourth would come of rounding, and the next unit where it fits
    assert_eq!(show_time(9.996), "10.0 ns");
    assert_eq!(show_time(99.96), "100 ns");
    assert_eq!(show_time(999.7), "1.00 µs");
    assert_eq!(
        show_time(Round::TOO_QUICK_TO_TELL.nanos),
        "too quick to tell"
    );
}

#[test]
fn should_show_how_many_times_one_way_is_ahead_of_another() {
    assert_eq!(show_times(44.1, 4.83), "9.13×");
    assert_eq!(show_times(44.1, 0.342), "129×");
    assert_eq!(show_times(4.0, 8.0), "0.500×");
    assert_eq!(show_times(7_960.0, 0.051), "156 078×");
    // no time to compare with: a round too quick to tell, not a way that is ahead without end
    assert_eq!(show_times(44.1, 0.0), "");
    assert_eq!(show_times(0.0, 44.1), "");
}

#[test]
fn should_lay_the_rounds_out_in_a_table() {
    let round = |nanos: f64| Round {
        nanos,
        instructions: None,
    };
    let rows = [
        Row {
            work: "loop",
            ways: vec![round(44.1), round(5.2), round(4.83), round(0.342)],
        },
        Row {
            work: "fib",
            ways: vec![
                round(146_000.0),
                round(137_000.0),
                round(22_900.0),
                round(810.0),
            ],
        },
    ];

    assert_eq!(
        table(&WAYS, &rows, |round| Some(show_time(round.nanos)), |round| round.nanos),
        "\
| Work | rusty-jvm, interpreted | rusty-jvm, compiled | OpenJDK, interpreted | OpenJDK, compiled | rusty-jvm, compiled is ahead by | OpenJDK, interpreted is ahead by | OpenJDK, compiled is ahead by |
|---|---:|---:|---:|---:|---:|---:|---:|
| `loop` | 44.1 ns | 5.20 ns | 4.83 ns | 0.342 ns | 8.48× | 9.13× | 129× |
| `fib` | 146 µs | 137 µs | 22.9 µs | 810 ns | 1.07× | 6.38× | 180× |
"
    );
}

#[test]
fn should_leave_a_cell_empty_where_nothing_was_counted() {
    let rows = [Row {
        work: "loop",
        ways: vec![
            Round {
                nanos: 44.1,
                instructions: Some(1_434.0),
            },
            Round {
                nanos: 4.83,
                instructions: None,
            },
        ],
    }];

    assert_eq!(
        table(
            &WAYS[..2],
            &rows,
            |round| round.instructions.map(show_count),
            |round| round.instructions.unwrap_or(0.0)
        ),
        "\
| Work | rusty-jvm, interpreted | rusty-jvm, compiled | rusty-jvm, compiled is ahead by |
|---|---:|---:|---:|
| `loop` | 1 434 | | |
"
    );
}

#[test]
fn should_show_a_count_in_three_figures() {
    assert_eq!(show_count(3_527_128.2), "3 527 128");
    assert_eq!(show_count(1_433.6), "1 434");
    assert_eq!(show_count(999.6), "1 000");
    assert_eq!(show_count(104.3), "104");
    assert_eq!(show_count(41.37), "41.4");
    assert_eq!(show_count(4.139), "4.14");
    assert_eq!(show_count(0.9996), "1.00");
    assert_eq!(show_count(0.0512), "0.051");
    assert_eq!(show_count(0.0), "0");
}

#[test]
fn should_find_the_works_that_are_slower_compiled_than_interpreted() {
    // a work, by what a round of it takes interpreted and compiled: the time and the count
    let row = |work, interpreted: (f64, Option<f64>), compiled: (f64, Option<f64>)| Row {
        work,
        ways: [interpreted, compiled]
            .iter()
            .map(|(nanos, instructions)| Round {
                nanos: *nanos,
                instructions: *instructions,
            })
            .collect(),
    };
    let rows = [
        // by the instructions, where both ways have them: a twentieth more is let by
        row("faster", (100.0, Some(1_000.0)), (40.0, Some(300.0))),
        row("the same", (100.0, Some(1_000.0)), (100.0, Some(1_050.0))),
        row("slower", (100.0, Some(1_000.0)), (100.0, Some(1_060.0))),
        // and not by the time then, whatever it says
        row("a slow run", (100.0, Some(1_000.0)), (190.0, Some(990.0))),
        row("a quick run", (100.0, Some(1_000.0)), (50.0, Some(1_500.0))),
        // by the time, where one way has no count: a quarter more is let by
        row("timed", (100.0, None), (125.0, None)),
        row("timed, slower", (100.0, None), (126.0, Some(10.0))),
        // a round too quick to tell is compared with nothing
        row("no time", (0.0, None), (5.0, None)),
        row("no time compiled", (5.0, None), (0.0, None)),
    ];

    assert_eq!(
        slower_compiled(&rows),
        [
            ("slower", 1.06),
            ("a quick run", 1.5),
            ("timed, slower", 1.26)
        ]
    );
    assert_eq!(
        told_of_the_slower(&[("slower", 1.06), ("timed, slower", 1.26)]),
        "`slower` takes 1.06 times what it takes interpreted, `timed, slower` 1.26 times"
    );
}

#[test]
#[ignore = "takes some minutes and wants a quiet machine: see the top of the file"]
fn should_tell_what_a_round_of_every_work_takes_every_way() {
    let rows: Vec<Row> = WORKS
        .iter()
        .map(|work| Row {
            work: work.name,
            ways: WAYS.iter().map(|way| measure(way, work)).collect(),
        })
        .collect();
    let start = Row {
        work: START,
        ways: WAYS.iter().map(measure_start).collect(),
    };

    let mut report = String::from("### The time of one round\n\n");
    report += &table(
        &WAYS,
        &rows,
        |round| Some(show_time(round.nanos)),
        |round| round.nanos,
    );
    report += "\n### The time of a whole run that does nothing\n\n";
    report += &table(
        &WAYS,
        std::slice::from_ref(&start),
        |round| Some(show_time(round.nanos)),
        |round| round.nanos,
    );
    if rows.iter().any(|row| row.ways[0].instructions.is_some()) {
        report += "\n### The machine instructions of one round\n\n";
        report += &table(
            &WAYS,
            &rows,
            |round| round.instructions.map(show_count),
            |round| round.instructions.unwrap_or(0.0),
        );
    }

    println!("\n{report}");
    // where a job of GitHub Actions shows what it has to tell
    if let Some(summary) = env::var_os("GITHUB_STEP_SUMMARY") {
        let mut summary = OpenOptions::new()
            .create(true)
            .append(true)
            .open(summary)
            .expect("Failed to open the summary of the job");
        writeln!(summary, "{report}").expect("Failed to write the summary of the job");
    }

    // the tables are written first: they tell more of a work that fails here than its name
    let slower = slower_compiled(&rows);
    assert!(
        slower.is_empty(),
        "slower compiled than interpreted: {}",
        told_of_the_slower(&slower)
    );
}

/// The works of `rows` that this VM does slower compiled than interpreted, each with how many
/// times what a round takes interpreted it takes compiled.
///
/// A work is compared by its machine instructions where both ways have them counted, and by
/// its time elsewhere: [`MOST_INSTRUCTIONS_COMPILED`] and [`MOST_TIME_COMPILED`] tell how much
/// more is let by. A work whose rounds one of the two ways does in no time is not compared.
fn slower_compiled(rows: &[Row]) -> Vec<(&'static str, f64)> {
    rows.iter()
        .filter_map(|row| {
            let (interpreted, compiled) = (&row.ways[INTERPRETED], &row.ways[COMPILED]);
            let (times, most) = match (interpreted.instructions, compiled.instructions) {
                (Some(interpreted), Some(compiled)) if interpreted > 0.0 => {
                    (compiled / interpreted, MOST_INSTRUCTIONS_COMPILED)
                }
                _ if interpreted.nanos > 0.0 && compiled.nanos > 0.0 => {
                    (compiled.nanos / interpreted.nanos, MOST_TIME_COMPILED)
                }
                _ => return None,
            };
            (times > most).then_some((row.work, times))
        })
        .collect()
}

/// `slower`, as [`slower_compiled`] gives it, in words for the one who reads why the test
/// failed.
fn told_of_the_slower(slower: &[(&str, f64)]) -> String {
    let mut told = String::new();
    for (index, (work, times)) in slower.iter().enumerate() {
        match index {
            0 => write!(
                told,
                "`{work}` takes {times:.2} times what it takes interpreted"
            ),
            _ => write!(told, ", `{work}` {times:.2} times"),
        }
        .unwrap();
    }
    told
}

/// What a round of `work` takes `way`: from a run of no rounds and a run of as many as make it
/// [`LONG_ENOUGH`] longer, each the quicker of two.
fn measure(way: &Way, work: &Work) -> Round {
    let none = run(way, work.name, 0).quicker(run(way, work.name, 0));
    let mut rounds = work.rounds;
    loop {
        let some = run(way, work.name, rounds);
        let took = some.time.saturating_sub(none.time);
        match told(took, rounds) {
            Told::Yes => {
                let some = some.quicker(run(way, work.name, rounds));
                return Round {
                    nanos: per_round_nanos(some.time, none.time, rounds),
                    instructions: some
                        .instructions
                        .zip(none.instructions)
                        .map(|(some, none)| per_round(some, none, rounds)),
                };
            }
            Told::NotYet => rounds = more_rounds(rounds, took),
            Told::Never => return Round::TOO_QUICK_TO_TELL,
        }
    }
}

/// Whether a run of `rounds` that took `took` longer than a run of none tells what a round
/// takes.
fn told(took: Duration, rounds: u64) -> Told {
    if took >= LONG_ENOUGH {
        Told::Yes
    } else if rounds < MOST_ROUNDS {
        Told::NotYet
    } else if took >= TOO_SHORT_TO_TELL {
        // not as long as wanted, and long enough to go by
        Told::Yes
    } else {
        Told::Never
    }
}

/// What a whole run that does nothing takes `way`: the quickest of three.
fn measure_start(way: &Way) -> Round {
    let run = run(way, START, 0)
        .quicker(run(way, START, 0))
        .quicker(run(way, START, 0));
    Round {
        nanos: run.time.as_secs_f64() * 1e9,
        instructions: run.instructions.map(|instructions| instructions as f64),
    }
}

/// Runs `rounds` rounds of `work` the `way`, and tells what the run took.
fn run(way: &Way, work: &str, rounds: u64) -> Run {
    let vm = match way.vm {
        Vm::UnderTest => cargo_bin!("rusty-jvm").to_path_buf(),
        Vm::Reference => utils::reference_java(),
    };
    // macOS counts the instructions of a process, and its `time` tells them
    let mut command = if cfg!(target_os = "macos") {
        let mut time = Command::new("/usr/bin/time");
        time.arg("-l").arg(&vm);
        time
    } else {
        Command::new(&vm)
    };
    command
        .current_dir(TEST_PATH.as_path())
        // options that would change what is measured
        .env_remove("JAVA_TOOL_OPTIONS")
        .env_remove("_JAVA_OPTIONS")
        .env_remove("JDK_JAVA_OPTIONS")
        .args(way.options)
        .arg(WORKS_CLASS)
        .arg(work)
        .arg(rounds.to_string());

    let started = Instant::now();
    let output = command
        .output()
        .unwrap_or_else(|e| panic!("Failed to run {}: {e}", vm.display()));
    let time = started.elapsed();

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success() && stdout.starts_with(&format!("{work} {rounds}: ")),
        "{}: {rounds} rounds of {work} failed: {stdout}{stderr}",
        way.name
    );
    Run {
        time,
        instructions: instructions_retired(&stderr),
    }
}

/// The instructions a process retired, as `/usr/bin/time -l` of macOS tells them.
fn instructions_retired(of_time: &str) -> Option<u64> {
    of_time
        .lines()
        .find_map(|line| line.trim().strip_suffix("instructions retired"))
        .and_then(|count| count.trim().parse().ok())
}

/// How many rounds to try next, when a run of `rounds` took `took` longer than a run of none,
/// which was not [`LONG_ENOUGH`]: as many as make it a quarter over, by what a round took, and
/// at least twice and at most sixteen times as many.
fn more_rounds(rounds: u64, took: Duration) -> u64 {
    let times = if took < TOO_SHORT_TO_TELL {
        16.0
    } else {
        (LONG_ENOUGH.as_secs_f64() * 1.25 / took.as_secs_f64()).clamp(2.0, 16.0)
    };
    ((rounds as f64 * times).round() as u64).min(MOST_ROUNDS)
}

/// What one round took, in nanoseconds, when a run of `rounds` took `with_rounds` and a run of
/// none `with_none`.
fn per_round_nanos(with_rounds: Duration, with_none: Duration, rounds: u64) -> f64 {
    per_round(
        with_rounds.as_nanos() as u64,
        with_none.as_nanos() as u64,
        rounds,
    )
}

/// What one round took of something a run of `rounds` took `with_rounds` of and a run of none
/// `with_none`. Nothing, where the run of none took more: the machine did something else then.
fn per_round(with_rounds: u64, with_none: u64, rounds: u64) -> f64 {
    if rounds == 0 {
        return 0.0;
    }
    with_rounds.saturating_sub(with_none) as f64 / rounds as f64
}

/// `rows` as a Markdown table, which reads as well where it is not rendered: a column for each
/// of `ways` with what `show` makes of a round, and a column for each way but the first with
/// how many times it is ahead of the first, by what `measure` gives for a round.
fn table(
    ways: &[Way],
    rows: &[Row],
    show: impl Fn(&Round) -> Option<String>,
    measure: impl Fn(&Round) -> f64,
) -> String {
    let mut table = String::from("| Work |");
    for way in ways {
        write!(table, " {} |", way.name).unwrap();
    }
    for way in &ways[1..] {
        write!(table, " {} is ahead by |", way.name).unwrap();
    }
    table += "\n|---|";
    table += &"---:|".repeat(ways.len() * 2 - 1);
    table += "\n";

    for row in rows {
        write!(table, "| `{}` |", row.work).unwrap();
        for round in &row.ways {
            table += &cell(show(round).unwrap_or_default());
        }
        let first = &row.ways[0];
        for round in &row.ways[1..] {
            let both_shown = show(first).is_some() && show(round).is_some();
            let ahead = if both_shown {
                show_times(measure(first), measure(round))
            } else {
                String::new()
            };
            table += &cell(ahead);
        }
        table += "\n";
    }
    table
}

/// A cell of a table with `text` in it, or an empty one.
fn cell(text: String) -> String {
    if text.is_empty() {
        " |".to_string()
    } else {
        format!(" {text} |")
    }
}

/// A time of `nanos` nanoseconds in three figures, in the unit that fits it.
fn show_time(nanos: f64) -> String {
    if nanos == 0.0 {
        return "too quick to tell".to_string();
    }
    // a unit is left where its three figures would round up to a thousand
    let (value, unit) = if nanos < 999.5 {
        (nanos, "ns")
    } else if nanos < 999.5e3 {
        (nanos / 1e3, "µs")
    } else if nanos < 999.5e6 {
        (nanos / 1e6, "ms")
    } else {
        (nanos / 1e9, "s")
    };
    format!("{} {unit}", three_figures(value))
}

/// A count in three figures, or all of them if it has more before the point.
fn show_count(count: f64) -> String {
    three_figures(count)
}

/// How many times `one` is `another`, which is how far ahead the way that took `another` is of
/// the way that took `one`. Nothing where either is nothing: a round too quick to tell.
fn show_times(one: f64, another: f64) -> String {
    if one <= 0.0 || another <= 0.0 {
        return String::new();
    }
    format!("{}×", three_figures(one / another))
}

/// `value` with three figures that tell something: `0.342`, `4.83`, `44.1`, `441`. A larger
/// one has all its figures before the point, in threes: `1 434`, `3 527 128`.
fn three_figures(value: f64) -> String {
    // each bound is where the figures of the form before it would round up to one figure more
    if value == 0.0 {
        "0".to_string()
    } else if value < 0.9995 {
        format!("{value:.3}")
    } else if value < 9.995 {
        format!("{value:.2}")
    } else if value < 99.95 {
        format!("{value:.1}")
    } else {
        in_threes(value.round() as u64)
    }
}

/// `number` with a space between every three of its figures.
fn in_threes(number: u64) -> String {
    let figures = number.to_string();
    let mut in_threes = String::new();
    for (index, figure) in figures.chars().enumerate() {
        if index > 0 && (figures.len() - index) % 3 == 0 {
            in_threes.push(' ');
        }
        in_threes.push(figure);
    }
    in_threes
}
