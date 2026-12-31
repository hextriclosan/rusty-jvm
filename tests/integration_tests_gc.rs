mod utils;

use regex::Regex;
use rstest::rstest;
use std::collections::HashMap;
use utils::ExecutionResult::{Failure, Success};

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

#[rstest]
#[case::when_asked(&[])]
#[case::at_every_poll(&["-XX:+GCStressAtSafepoints"])]
fn should_clear_references_to_what_a_program_dropped(#[case] jvm_options: &[&str]) {
    // A weak reference does not keep its object: once the program has dropped it, a collection
    // clears the reference and the Reference Handler puts it on its queue, if it has one. A
    // reference to an object the program keeps is left alone, and so is one the program cleared
    // itself. A phantom reference gets to its queue the same way; a WeakHashMap loses the
    // entries whose keys are gone, and a Cleaner runs the actions of the objects that are. It
    // works for two thousand references at once, and for four threads that each collect for
    // themselves. A soft reference keeps its megabyte through a collection, and loses it before
    // the OutOfMemoryError of a heap filled to its 32 megabytes; one to an object the program
    // keeps is not cleared even then. Output matches the reference JVM.
    utils::assert_with_all_args(
        &[&["-Xmx32m"], jvm_options].concat(),
        "samples.gc.GcReferencesExample",
        &[],
        r#"a weak reference: to what is kept true, to what was dropped null true
weak references with a queue: the one to what was dropped is on its queue true, and no other true
a phantom reference: never gives its object true, is on its queue once that is gone true true
a referent of a referent: true true
a weak map: 1 entry left of 101, kept
a cleaner: cleans up after what was dropped true, after what is kept only when told to 1 0
by hand: cleared true, enqueued true true, and nothing more of either true false
two thousand of them, cleared, on the queue, more, kept: [1000, 1000, 0, 1000]
threads at once: [[100, 100, 0, 100], [110, 110, 0, 110], [120, 120, 0, 120], [130, 130, 0, 130]]
soft references: still there after a collection true, cleared before Java heap space true true, but for the one to what is kept true
"#,
        "",
        Success,
        0,
        HashMap::default(),
    );
}

/// The option that tells `GcFinalizationExample` for how long to wait for the Finalizer thread
/// each time before it gives it up: as long as a test waits for a VM, which is longer where the
/// VM runs under an emulator.
fn finalizer_patience() -> String {
    format!("-Dpatience={}", utils::patience().as_secs())
}

#[rstest]
#[case::when_asked(&[])]
#[case::at_every_poll(&["-XX:+GCStressAtSafepoints"])]
fn should_finalize_an_object_before_it_is_collected(#[case] jvm_options: &[&str]) {
    // An object of a class that overrides finalize() is not collected when nothing refers to it
    // anymore: the Finalizer thread calls its finalize() first, once. By then the weak references
    // to it are cleared, and those to what only it refers to; a phantom reference is not, and the
    // object still has all it refers to. A reference object only it holds is kept with it,
    // referent and all, by the collection that finds them; a later one may clear it, and what the
    // finalizer gets from it is the referent or nothing, never an object that is gone. The object
    // goes at a collection after its finalizer ran, unless the finalizer has saved it; then it
    // goes when it is dropped again, and is not finalized a second time.
    //
    // Which objects: those whose class has a finalize() with anything in it, inherited or not,
    // from the moment the constructor of Object has returned for them. So a class that overrides
    // an inherited one with nothing has none, an object whose constructor throws is finalized,
    // and one whose constructor was never called is not. A clone is finalized like the object it
    // is a copy of. A finalizer that throws does not stop the others.
    //
    // Output matches the reference JVM.
    let patience = finalizer_patience();
    let jvm_options = [jvm_options, &[patience.as_str()]].concat();
    utils::assert_with_all_args(
        &jvm_options,
        "samples.gc.GcFinalizationExample",
        &[],
        r#"a dropped object is finalized: true
so is one of a subclass: true
its finalizer finds the weak references cleared, the phantom one not, and what it holds: true
it is gone at a collection after that: true
a weak reference that only the object itself holds is whole or cleared: true
an object its finalizer saves is finalized: true
and stays: true, true
dropped again it is gone: true, finalized no second time: true
one whose finalize() is overridden with nothing is gone at the first collection: true, finalized: false
a constructor that throws: in the constructor, and its object is finalized: true
a finalizer that throws is run: true
an object and its clone are finalized: true
two that refer to each other are finalized: true
two hundred dropped objects are finalized: true
no constructor called: before the constructor, and the object is finalized: false
nothing was finalized twice: true
"#,
        "",
        Success,
        0,
        HashMap::default(),
    );
}

#[test]
fn should_finalize_nothing_when_finalization_is_disabled() {
    // --finalization=disabled, as on HotSpot: no object is registered for finalization, the
    // Finalizer thread is not started, and an object with a finalizer is collected like any
    // other, at the first collection that finds nothing referring to it. The last of the options
    // is the one that counts. Output matches the reference JVM.
    let patience = finalizer_patience();
    utils::assert_with_all_args(
        &[
            "--finalization=enabled",
            "--finalization=disabled",
            patience.as_str(),
        ],
        "samples.gc.GcFinalizationExample",
        &["disabled"],
        "with finalization disabled, a dropped object is gone at the first collection: true, finalized: false\n",
        "",
        Success,
        0,
        HashMap::default(),
    );
}

#[test]
fn should_reject_a_finalization_option_that_says_neither() {
    // HotSpot's message
    utils::assert_with_all_args(
        &["--finalization=maybe"],
        "samples.gc.GcFinalizationExample",
        &[],
        "",
        "VM execution failed: Execution Error: Invalid finalization value 'maybe', must be \
         'disabled' or 'enabled'.\n",
        Failure,
        1,
        HashMap::default(),
    );
}

#[rstest]
#[case::when_asked(&[])]
#[case::at_every_poll(&["-XX:+GCStressAtSafepoints"])]
fn should_not_hold_what_a_local_variable_left_behind(#[case] jvm_options: &[&str]) {
    // A frame holds what its local variables refer to only where the method has them set on
    // every way there, as HotSpot's interpreter has it. A variable declared in a loop, a branch,
    // a case of a switch or a try block is set on one way past it and not on another: the object
    // it leaves behind in its slot is collected, in the frame of a caller and of a thread that
    // waits as much as in the one that runs. In the next round of a loop it is collected before
    // the variable is set again.
    //
    // It is not when a variable is last used. In scope and never used again, it holds its object;
    // so does one whose block there is but one way through, a parameter, and a variable that is
    // set before anything in its try block may throw, in the handler. Two variables in one slot
    // are one to the frame: past a try statement, the slot its variable shares with the
    // handler's exception holds whichever of the two was stored last.
    //
    // Output matches the reference JVM, on which the lines are the same with -Xint.
    utils::assert_with_all_args(
        jvm_options,
        "samples.gc.GcDeadLocalsExample",
        &[],
        r#"declared in a loop, after the loop: true
declared in a loop, in the next round before it is set: true
the variable of a for-each loop, after the loop: true
declared in a branch, after it: true
declared in a case of a switch, after it: true
declared in a block there is one way through, after it: false
its place taken by an int: true
in scope and never used again: false
in scope and used later: false
set to null: true
declared in a try block, in its handler: true
set in a try block before anything there may throw, in its handler: false
declared before a try block and set in it, in its handler: false
declared in a try block, after the statement: true
declared in a try block, after the statement that threw: true
its place the handler's exception takes as well, after the statement: false
its place the handler's exception takes as well, after the statement that threw: true
a parameter never used again: false
a parameter set anew on the way: true
a parameter left as it was on the way: false
the caller's, declared in a loop that is over: true
of a thread that waits, declared in a loop that is over: true
"#,
        "",
        Success,
        0,
        HashMap::default(),
    );
}

#[rstest]
#[case::as_the_heap_is_collected(&["-XX:-GCStressAtSafepoints"], true)]
#[case::never_under_stress(&["-XX:+GCStressAtSafepoints"], false)]
fn should_give_the_number_of_a_collected_object_to_a_new_one(
    #[case] jvm_options: &[&str],
    #[case] again: bool,
) {
    // The VM knows an object by a number, and the number of a collected object goes to one made
    // later. A program sees nothing of that. Through ten rounds of objects made and dropped,
    // with a collection after each, what it kept is what it was, by its fields, its hash code
    // and its place in an IdentityHashMap, and the weak references to what it dropped find
    // nothing while the numbers go round. The monitor of a new object is free whatever became
    // of the object that had its number before, and a new thread is unparked by its own object.
    //
    // The one thing that shows is the identity hash code, which is made of the number: after a
    // collection, new objects have the hash codes of the collected ones. Not under
    // -XX:+GCStressAtSafepoints, where no number is given out twice, so that a reference the VM
    // holds past its object finds nothing rather than another object. The option is given both
    // ways, since the suite itself may run with it. Output matches the reference JVM but for
    // that last line, which is false there: its hash codes are random numbers.
    utils::assert_with_all_args(
        jvm_options,
        "samples.gc.GcReferenceNumbersExample",
        &[],
        &format!(
            r#"kept through 10 rounds: 720 objects, each what it was: true, with the hash code it had: true, and no two of them one: true
dropped with a weak reference: 720, and none of them was found again: true
monitors of new objects entered: 400, each free before: true
threads that parked and went on when told to: 30
most new objects have the hash code of one that was collected: {again}
"#
        ),
        "",
        Success,
        0,
        HashMap::default(),
    );
}

#[test]
fn should_let_a_thread_that_was_held_back_go_on_before_the_next_collection() {
    // A thread that comes back to run Java while the heap is being collected is held back until
    // the collection is over. Another thread collects all the time here, and asks for its next
    // collection at once, before a thread that it held back has woken up. The VM lets that
    // thread go on first, and gives a thread that waits to collect its turn before one that asks
    // later. The fixture sleeps twenty times and waits on a monitor twenty times meanwhile, and
    // is done in a second. A VM that let the collecting thread go first each time took 25 s for
    // ten naps on a fast machine, and minutes under a collection at every poll: it is stopped
    // here when it takes that long. Output matches the reference JVM, which takes from nine
    // seconds to minutes for it.
    let output = utils::get_output_with_idle_stdin(
        &["samples.gc.GcHeldBackThreadsExample"],
        utils::patience(),
    );
    assert_eq!(
        output,
        "naps while another thread collects: 20 came to 190\n\
         waits on a monitor: 20 came to 190\n\
         the thread that collected is done\n"
    );
}

#[test]
fn should_collect_while_a_thread_is_in_native_code() {
    // A thread that is in the native code of a library is not waited for: it counts as stopped
    // where it is, with what it was handed on file. One thread stays in native code until it is
    // told to return, and meanwhile the heap is collected five times when asked and many more
    // as twice its 32 megabytes are allocated. A VM that waited for that thread would never
    // finish. Then native code calls back into the VM two hundred times over, making arrays it
    // holds by local references alone, running Java and reading the arrays back, while another
    // thread collects all the time: a call that comes while the heap is being collected waits
    // for that to be over, and finds the arrays as they were. The same goes for an array native
    // code holds through a nap. What native code drops is garbage at once, not only when it
    // returns: it makes twice the heap in arrays it deletes its references to, and no collection
    // in between finds more than a few megabytes in use. Output matches the reference JVM.
    let lib_dir_path = format!("-Djava.library.path={}", env!("JNI_TEST_LIB_PATH"));
    let output = utils::get_output_with_idle_stdin(
        &[
            lib_dir_path.as_str(),
            "-Xmx32m",
            "samples.gc.GcNativeCodeExample",
        ],
        utils::patience(),
    );
    assert_eq!(
        output,
        "collected with a thread in native code: five times when asked, and as 64 megabytes were \
         allocated, with it still there true\n\
         native code that calls back while another thread collects: 200 rounds came to 98310, \
         and what it held through a nap to 506500\n\
         64 megabytes that native code made and dropped, with never more than 8 in use: true\n"
    );
}

#[test]
fn should_hold_what_native_code_and_reflection_allocate_to_the_limit() {
    // What is allocated for Java by other means than an instruction is held to the limit of the
    // heap as well. Native code that makes and drops twice the heap in arrays, with no Java in
    // between, has the heap collected under it. An array or a string there is no room for, or an
    // array longer than one may be, is an OutOfMemoryError for native code too, as a negative
    // length is a NegativeArraySizeException.
    //
    // Then the heap is filled up. Into the last quarter of a megabyte native code has the VM
    // make ten thousand `Field`s, which it does by itself and refuses to nobody: the heap is
    // collected under that as well, since a call native code makes into the VM is a poll for the
    // collector. And with a megabyte of room, objects of half a kilobyte are made and kept until
    // there is room for no more, by AllocObject, by NewObjectA, by Constructor.newInstance() and
    // by a method handle of the constructor: each ends in the OutOfMemoryError, after some
    // objects, and with the objects dropped there is room again.
    //
    // Output matches the reference JVM's when it runs with its serial collector. With G1 a heap
    // this full has no room for the report itself, and the parallel collector has room for the
    // `Field`s without collecting.
    let lib_dir_path = format!("-Djava.library.path={}", env!("JNI_TEST_LIB_PATH"));
    utils::assert_with_all_args(
        &[lib_dir_path.as_str(), "-Xmx32m"],
        "samples.gc.GcNativeAllocationExample",
        &[],
        r#"native code made and dropped megabytes with no word to Java: 64, and the heap was collected under it: true
more bytes than there is room for: OutOfMemoryError: Java heap space
a string there is no room for: OutOfMemoryError: Java heap space
more ints than an array may have: OutOfMemoryError: Requested array size exceeds VM limit
more references than an array may have: OutOfMemoryError: Requested array size exceeds VM limit
an array of less than none: NegativeArraySizeException: -1
the heap filled up to: OutOfMemoryError: Java heap space
and collected under native code when the VM made more for it: true
objects native code allocated until: OutOfMemoryError: Java heap space, after some true
objects native code constructed until: OutOfMemoryError: Java heap space, after some true
objects made by reflection until: OutOfMemoryError: Java heap space, after some true
objects made by a method handle until: OutOfMemoryError: Java heap space, after some true
and with the objects dropped, there is room again: true
"#,
        &LOAD_LIBRARY_WARNINGS.replace("GcStressExample", "GcNativeAllocationExample"),
        Success,
        0,
        HashMap::default(),
    );
}

#[test]
fn should_give_back_what_collected_objects_held_outside_the_heap() {
    // The cleaners of the class library run once the collector has cleared their phantom
    // references. A program opens a file as a stream, a RandomAccessFile and a channel, maps
    // it, and takes a direct buffer, an inflater and a deflater, five times over, and closes or
    // frees none of them. Once those objects are collected, the files are closed again, by the
    // count of the descriptors the process has open, where the system tells it, and the file
    // can be deleted, which a file that is still mapped cannot be on Windows. Nothing is
    // written to the standard error: a cleaner that failed would say so there. Output matches
    // the reference JVM.
    utils::assert_success(
        "samples.gc.GcResourcesExample",
        r#"read through what was left open: 1330
files left open: true, and closed once the streams were collected: true
the file is as it was written: 21 bytes, deleted true
"#,
    );
}

#[rstest]
#[case::as_the_heap_fills(&[])]
#[case::at_every_poll(&["-XX:+GCStressAtSafepoints"])]
fn should_hold_the_heap_to_its_limit(#[case] jvm_options: &[&str]) {
    // With -Xmx32m a program allocates ten times that in arrays it drops, and three times what
    // the heap starts with in plain objects, without ever asking for a collection: the heap is
    // collected when it is full. What the program keeps past the limit ends in an
    // OutOfMemoryError it catches and goes on from, whether `new` asked for the object, or
    // multianewarray for all its arrays at once, or Object.clone() or Array.newInstance(), with
    // nothing else allocating around them. Runtime reports the limit as maxMemory(), a capacity
    // as totalMemory() that grows with what is kept and shrinks again, and what is free of it;
    // an object takes of the heap what it does on HotSpot: 16 bytes more than its bytes for a
    // byte array, 552 for an object of 64 longs and a reference with a small one it refers to.
    // Four threads that fill the heap at the same time make room for each other. The messages
    // are the reference JVM's.
    utils::assert_with_all_args(
        &[&["-Xmx32m"], jvm_options].concat(),
        "samples.gc.HeapLimitExample",
        &[],
        r#"arrays of ten times the limit, dropped: 335544320 bytes, the last four of them intact: true
objects of three times what the heap starts with, dropped: 4794950
kept until full: Java heap space, with between 28 and 31 megabytes kept: true
an array past the limit: Java heap space
arrays of arrays past the limit: Java heap space
and smaller ones after that: allocated
allocated by native methods: 14680061, then clones kept until: Java heap space, and new arrays until: Java heap space
runtime: max is the limit: true, two megabytes take 2097168, a thousand objects 552000, total grows with what is kept: true, used follows: true, total shrinks again: true, free within total: true
threads at once: [1023276, 1025300, 1027324, 1029348]
and still running
"#,
        "",
        Success,
        0,
        HashMap::default(),
    );
}

#[test]
fn should_end_a_program_that_keeps_more_than_the_heap_holds() {
    // An OutOfMemoryError nothing catches ends the program like any other exception, with the
    // trace of the allocation that found no room, as on the reference JVM.
    utils::assert_with_all_args(
        &["-Xmx32m"],
        "samples.gc.HeapLimitExample",
        &["without end"],
        "",
        r#"Exception in thread "main" java.lang.OutOfMemoryError: Java heap space
	at samples.gc.HeapLimitExample.keptWithoutEnd(HeapLimitExample.java:221)
	at samples.gc.HeapLimitExample.main(HeapLimitExample.java:227)
"#,
        Failure,
        1,
        HashMap::default(),
    );
}

/// A collection as `-Xlog:gc` writes it, with its sizes in megabytes.
struct Logged {
    cause: String,
    before: u64,
    after: u64,
    capacity: u64,
}

/// Runs the VM with `args` and returns the collections its `-Xlog:gc` logged, each a line in
/// the form HotSpot's unified logging gives a full collection and numbered from 0 on, and the
/// lines the program wrote itself.
fn run_with_log(args: &[&str]) -> (Vec<Logged>, Vec<String>) {
    let output = utils::get_output_with_raw_args(args);
    let line = Regex::new(
        r"^\[\d+\.\d{3}s\]\[info\]\[gc\] GC\((\d+)\) Pause Full \((.+)\) (\d+)M->(\d+)M\((\d+)M\) \d+\.\d{3}ms$",
    )
    .unwrap();
    let megabytes = |number: &str| number.parse::<u64>().unwrap();
    let (mut logged, mut written) = (Vec::new(), Vec::new());
    for output_line in output.lines() {
        if !output_line.starts_with('[') {
            written.push(output_line.to_string());
            continue;
        }
        let collection = line
            .captures(output_line)
            .unwrap_or_else(|| panic!("not a line of the log: {output_line}"));
        assert_eq!(collection[1], logged.len().to_string(), "{output}");
        logged.push(Logged {
            cause: collection[2].to_string(),
            before: megabytes(&collection[3]),
            after: megabytes(&collection[4]),
            capacity: megabytes(&collection[5]),
        });
    }
    (logged, written)
}

/// How many of `logged` ran for `cause`.
fn count_of(logged: &[Logged], cause: &str) -> usize {
    logged
        .iter()
        .filter(|collection| collection.cause == cause)
        .count()
}

#[rstest]
#[case::the_tag("-Xlog:gc")]
#[case::the_tag_and_those_under_it("-Xlog:gc*")]
fn should_log_every_collection_when_asked(#[case] option: &str) {
    // -Xlog:gc writes a line for every collection the way HotSpot's unified logging does for a
    // full one: the time since the VM started, the number of the collection, why it ran, what
    // was on the heap before and after it with the capacity of the heap, and how long it took.
    // A program that allocates three times its heap of 8 megabytes in arrays it drops is
    // collected at least twice for want of room, each time down to less than there was, and once
    // more when it asks. Under -XX:+GCStressAtSafepoints, which the suite may run with, there
    // are the collections at the polls in between.
    let (logged, written) = run_with_log(&["-Xmx8m", option, "samples.gc.GcLogExample"]);
    assert_eq!(written, ["allocated 25165824 bytes"]);

    for collection in &logged {
        assert!(collection.after <= collection.before);
        assert_eq!(collection.capacity, 8);
        match collection.cause.as_str() {
            "Allocation Failure" => assert!(collection.after < collection.before),
            "System.gc()" | "GCStressAtSafepoints" => {}
            cause => panic!("a collection for an unknown cause: {cause}"),
        }
    }
    if !under_stress() {
        assert!(count_of(&logged, "Allocation Failure") >= 2);
        assert_eq!(count_of(&logged, "GCStressAtSafepoints"), 0);
    }
    assert_eq!(count_of(&logged, "System.gc()"), 1);
}

#[test]
fn should_collect_at_a_poll_what_the_vm_fills_the_heap_with() {
    // What the VM allocates for itself goes on the heap whatever room there is, and is collected
    // at the next poll of the interpreter once it has taken the heap past its capacity. The
    // stack trace of an exception is such an allocation: filled in eight thousand times it comes
    // to some 7 megabytes, on a heap that may hold 2, with no instruction allocating anything
    // meanwhile. The log tells that the polls kept up with it: the heap was collected several
    // times for want of room, and never with as much as 3 megabytes on it. Left to the next
    // instruction that allocates, it would have been collected once, with all of them on it.
    let (logged, written) =
        run_with_log(&["-Xmx2m", "-Xlog:gc", "samples.gc.GcVmAllocationExample"]);
    assert_eq!(written, ["stack traces filled in: 8000"]);

    for collection in &logged {
        assert!(collection.before <= 2, "{} megabytes", collection.before);
    }
    if !under_stress() {
        assert!(count_of(&logged, "Allocation Failure") >= 3);
    }
}

#[test]
fn should_not_log_collections_unless_asked() {
    utils::assert_with_all_args(
        &["-Xmx8m"],
        "samples.gc.GcLogExample",
        &[],
        "allocated 25165824 bytes\n",
        "",
        Success,
        0,
        HashMap::default(),
    );
}

/// Whether the suite runs with a collection at every poll (see
/// `should_give_every_vm_the_options_the_suite_runs_with`).
fn under_stress() -> bool {
    utils::extra_vm_options()
        .iter()
        .any(|option| option == "-XX:+GCStressAtSafepoints")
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
fn should_collect_with_room_on_the_heap_only_under_stress(
    #[case] jvm_options: &[&str],
    #[case] fate: &str,
) {
    // Nothing collects a heap that has room: an object only a weak global JNI reference refers
    // to is still there after ten thousand turns of a loop that allocates nothing, as it is on
    // the reference JVM, which has no reason to collect that early either. With
    // -XX:+GCStressAtSafepoints the interpreter collects at its polls, and the object is gone
    // without System.gc() ever being called. The option is given both ways, since the suite
    // itself may run with it: see the next test.
    assert_fate_of_what_nothing_holds(jvm_options, fate);
}

#[test]
fn should_keep_more_objects_than_the_table_has_room_for_at_first() {
    // The table of the objects gets memory for a million more each time their references get
    // there. Four threads of the fixture make 400,000 objects each at the same time, which are
    // all read again, and 400,000 more take the places of those that were collected. With a
    // collection at every poll it would trace a million objects a million times.
    if under_stress() {
        return;
    }
    utils::assert_success(
        "samples.gc.MillionsOfObjectsExample",
        "a list: 8679913600000
a list: 26039913600000
a list: 43399913600000
a list: 60759913600000
after a collection: 8679913600000 8680217400000 43399913600000
",
    );
}

#[rstest]
#[case::as_many_as_the_vm_takes(&[])]
#[case::one(&["-XX:ParallelGCThreads=1"])]
#[case::three(&["-XX:ParallelGCThreads=3"])]
#[case::more_than_the_machine_has_processors(&["-XX:ParallelGCThreads=20"])]
fn should_collect_a_large_heap_with_any_number_of_threads(#[case] jvm_options: &[&str]) {
    // Some threads mark and sweep a heap with many objects together. The fixture keeps 160,000
    // nodes of trees, lists in a map and an array with 100,000 elements, drops some of it and makes
    // it again before each of three collections, and reads all of it after each. Of its weak,
    // soft and phantom references those are cleared that are to be, whatever thread finds them,
    // and they get to their queue. With a collection at every poll it would never end.
    if under_stress() {
        return;
    }
    utils::assert_with_all_args(
        jvm_options,
        "samples.gc.LargeHeapCollectionsExample",
        &[],
        "as before: true
as before: true
as before: true
weak references cleared: 1500, wrong: 0
queued: 7500 of 7500
kept: 3000 3000
",
        "",
        Success,
        0,
        HashMap::new(),
    );
}

#[test]
fn should_give_every_vm_the_options_the_suite_runs_with() {
    // The options in RUSTY_JVM_TEST_VM_OPTIONS go to every VM the tests start. With
    // -XX:+GCStressAtSafepoints among them the whole suite runs with a collection at every poll,
    // as the scheduled CI job does, and this VM, which is given no option of its own, collects
    // with room on its heap. Without, it does not. So a run under stress that does not get the
    // option through to the VM fails here, and does not pass for having tested nothing.
    let fate = if under_stress() {
        "gone"
    } else {
        "still there"
    };
    assert_fate_of_what_nothing_holds(&[], fate);
}
