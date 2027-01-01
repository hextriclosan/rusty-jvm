# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## The project

`rusty-jvm` is a Java Virtual Machine written in Rust from scratch. It runs Java bytecode with
the class library of an installed JDK, 25 or newer, which it reads from `JAVA_HOME`. It has no
code of another JVM. crates.io has it as a binary and as a library (`rusty_jvm::run`).

## Objectives

1. **Run a Minecraft server with better performance than OpenJDK gives.** This is the target
   of the project. Measure a decision about features or speed against it.
2. **Suggest improvements of performance that OpenJDK does not have.** OpenJDK does not have
   them for some reason: its history, its compatibility, or its design. When you see such an
   improvement, tell the user. Give the idea, the reason OpenJDK does not have it if you
   know the reason, and the gain you expect. The improvement must not change the result of
   a program.
3. **Behave as the reference JVM does.** The reference JVM is the `java` of `JAVA_HOME`. A
   program must give the same result here: the same output, exception messages, stack trace
   lines and exit code.
4. **Run on every platform of CI.** These are Linux, macOS, Windows and a big-endian machine
   (s390x), with JDK 25, 26 and 27.
5. **Become fast.** This is the current work on the way to objective 1. First the interpreter
   must pay less for each bytecode. Then comes a just-in-time compiler on Cranelift.
   `docs/jit.md` is the plan and the record of this work: its §10 has the phases, the pull
   requests and their status.
6. **Keep the design plain.** One mechanism does one job and is in one place.
   `docs/design-decisions.md` gives the decisions and their reasons.

## Commands

Every `cargo` command needs `JAVA_HOME`: the build script compiles the Java fixtures with its
`javac`, and the VM reads its classes.

```sh
export JAVA_HOME=$(/usr/libexec/java_home)    # macOS

cargo build                                    # the VM, and the classes of the fixtures
cargo test --lib <filter>                      # unit tests of the VM
cargo test -p jclassfile                       # tests of a sub-crate
cargo nextest run <test_name>                  # one integration test
cargo nextest run --release <test_name>        # the same on a release build, as CI runs it
cargo test --lib --no-default-features jit::   # the VM without the just-in-time compiler
cargo fmt --all                                # the tree is clean: keep it clean

# one integration test with a collection at every safepoint poll
RUSTY_JVM_TEST_VM_OPTIONS=-XX:+GCStressAtSafepoints cargo nextest run --release <test_name>

# one integration test with every method compiled before its first call
RUSTY_JVM_TEST_VM_OPTIONS=-Xcomp cargo nextest run --release <test_name>
```

rustfmt on a stable toolchain warns about two options of `rustfmt.toml`. Ignore the warnings.

The commands below take every core for minutes. Run them only when the user asks.

```sh
cargo nextest run --workspace --release                               # the whole suite
RUSTY_JVM_TEST_VM_OPTIONS=-XX:+GCStressAtSafepoints \
  cargo nextest run --workspace --release --profile gc-stress         # the suite under GC stress
cargo test --release --test performance -- --ignored --nocapture      # the performance tables
```

To run a fixture by hand, go to the directory of its classes:

```sh
cd target/java_classes_for_tests
../debug/rusty-jvm samples.gc.GcRootsExample        # this VM
"$JAVA_HOME/bin/java" samples.gc.GcRootsExample     # the reference JVM
```

`-Xlog:gc` logs each collection. `RUST_LOG=<level>` sets the level of the log of the VM.
The level `trace`, which traces each instruction, is only in a build with debug assertions:
a debug build, or a release build of CI. A plain release build has no events of that level.

## Rules

### Git and pull requests

- One change is one commit on its own branch from the current `main`, and one pull request.
  Name the branch `<area>/<what-it-does>`, for example `heap/array-in-one-block`.
- Rebase the branch on the current `origin/main` before each push. GitHub blocks a pull
  request that is behind `main`. Pull requests go in by a rebase merge.
- Do not amend a commit of an open pull request. Put a fix in a new commit on top. A rebase on
  a new `main` needs `--force-with-lease`: tell the user about it.
- Never merge a pull request unless the user tells you to.
- Add no attribution to Claude: no `Co-Authored-By` trailer in a commit, no "Generated with
  Claude Code" line in a pull request. A `Co-authored-by` trailer for a human contributor is
  correct when the commit has their work.
- A release is the user's step. Do not change the version, make a tag or publish.

### Commit messages and pull request descriptions

- The title is one imperative sentence that tells what the VM does now:
  `Keep an array in one block of memory`, `Find the method of an invoke instruction once`.
- The body tells what the VM did before, what it does now, and why.
- A change for speed or memory gives its numbers, before and now.
- The body names the tests that cover the change.
- The body tells what you ran locally and what you did not run. Do not claim a result that
  you did not see.

### Tests

- Each change of behavior has unit tests in the module it changes, and a Java fixture that an
  integration test runs.
- The expected output of a fixture is the output of the reference JVM. Run the fixture on
  `java` first. If the output changes with the JDK release, use
  `assert_same_as_reference_jvm` (`tests/utils.rs`).
- A fixture is `tests/test_data/<Name>.java`. The directory is flat: the package
  (`samples.<area>.<topic>`) is only in the source. Before you write a new fixture, make sure
  that no file has its name. Old classes in `target/java_classes_for_tests` hide such a
  mistake locally.
- A fixture that needs options of `javac` is in the lists of `build.rs`.
- The name of a test starts with `should_`. A comment at its top tells what the fixture shows.
- Do not run the whole suite or a stress run on the user's machine without user's confirmation. Run the unit tests of the
  modules you changed and the fixtures of the change. Then push, and let CI run
  the suite.
- If a change touches the heap, the collector or a reference that VM code holds, run its
  fixture with `-XX:+GCStressAtSafepoints` too.
- A claim about speed or memory needs a measurement. Compare the old binary and the new
  binary one after the other on the same machine. Count machine instructions
  (`/usr/bin/time -l` on macOS): wall time changes with the power state of the machine.

### CI

- A pull request runs only the job `build-and-test`: the suite on Ubuntu, Windows and macOS
  with JDK 25. It uses a release build that keeps debug assertions and overflow checks. On
  Ubuntu it also builds the VM without the feature `jit`, and runs the tests of the compiler
  on that build.
- The other jobs run each night, and when someone starts the workflow by hand: JDK 26 and 27,
  s390x in an emulator, GC stress, the suite with the just-in-time compiler told when to compile
  and with it off (`docs/jit.md` §11), performance, and coverage on an unoptimized build.
- Do not start the whole workflow by habit: it takes hours of runners. For most changes the
  checks of the pull request and the run of the night are enough. A change of the heap, of
  the roots of the collector or of the interpreter loop gets its fixtures run with
  `-XX:+GCStressAtSafepoints` on your machine.
- Start the whole workflow with `gh workflow run rust.yml --ref <branch>` only when the
  checks of the pull request cannot show the risk of the change: a change of the build or of
  the workflow itself, or code that depends on byte order. Start it once for a pull request.
  Tell the user why you started it, and to wait for that run before a merge.
- A change of the just-in-time compiler, or of what it shares with the interpreter (the
  function for one instruction, a frame), gets the four runs with the compiler on before a
  merge: `gh workflow run rust.yml --ref <branch> -f only=compiler`. That starts the checks
  of a pull request and those four jobs, and no other job of the night.
- A change that the performance tests have to show on a runner, as one of what they measure
  or assert, gets `gh workflow run rust.yml --ref <branch> -f only=performance`: the checks
  of a pull request and the performance job, and no other job of the night.
- CI uses `--locked`. If `Cargo.toml` changes, `Cargo.lock` must change with it.
- The big-endian job builds in an image that has the Rust that was stable when the image was
  built (`.github/docker/s390x/Dockerfile`). When `rust-version` of `Cargo.toml` goes up, set
  `RUST_AT_LEAST` in that file to it: the image is then built again when the change is on
  `main`. A pull request that needs the newer Rust before that fails in the big-endian job
  until the image is built by hand: `gh workflow run s390x-image.yml -f no_cache=true`.

### Documents

- A file in `docs/` tells what the code does now, in the present tense, with diagrams
  (Mermaid) and tables. It has no proposals, no history, no comparison with an earlier
  version and no list of future steps. `docs/jit.md` is the one exception: see below.
- History, measurements and reasons go in the commit message and the pull request.
- Known gaps go in a short last section, "What is not there yet".
- A change corrects, in the same pull request, each document and each README section that it
  makes wrong.
- A change that a user can see adds a line below `# Unreleased` at the top of `CHANGELOG.md`.
  The changelog names a contributor only on the feature that the contributor made.
- Use plain words and short sentences, as the documents do.

### The plan: `docs/jit.md`

- `docs/jit.md` is where the development is planned and tracked. Read its §10 before you
  start a task. It tells what is done, what is in work and what is next.
- Keep it current. When a task starts, when its pull request is open and when it is merged,
  write that in its status, with the number of the pull request.
- When a measurement or a decision changes the plan, change the plan in the document.
- When a phase is done, mark it. Do not delete its steps.
- Do not polish the document now. The last step of the plan makes it a description of the
  architecture, as the other documents are.
- It is a tracked file. A change of the plan or of a status goes in the pull request of the
  work that it tells about, or in the next one.

### Code

- **A reference is an `i32`**, the number of a slot in the table of the heap. `0` is `null`.
  Only the sweep frees an object, and only while the world is stopped.
- **Do not hold an object across a safepoint.** The functions of the heap return copies.
  `Heap::inspect` lends an object to a closure, which must not run Java or block.
- **Root a reference that VM code only took over**, such as one it popped off an operand
  stack, before Java runs or the thread blocks: `JavaThread::hold_temp_roots`. The VM holds
  by itself what the code makes and what Java returns to it.
- **Hold no lock of a VM table across Java code or a block.** This includes a `DashMap` entry
  and a `OnceCell` initializer. Make the value first, then put it in the table.
- **A new table that holds references is a new root.** Add it to `vm/gc/roots.rs`.
- **Code that can block goes in `safepoint::blocking`.** A lock whose holder can run Java is
  taken with `safepoint::lock`. A function that native code can call starts with
  `safepoint::in_vm`.
- **A native method of the JDK is a Rust function in the `builtin_natives!` table**, below the
  class that declares the method. Add natives as programs need them. A build with debug
  assertions checks the table against the classes of the JDK when the VM starts.
- **An instruction finds what its constant names once**, and keeps it by the index of the
  constant (`MethodRefs`, `FieldRefs`, `ClassRefs`). No class is ever unloaded, so the result
  stays correct.
- **Force a function inline into the interpreter loop only with
  `#[cfg_attr(optimized, inline(always))]`.** In an unoptimized build each such function
  makes the frame of `Engine::interpret` larger, and deep recursion fails. Only the coverage
  job runs that build.
- **Write code that is correct on a big-endian machine and on Windows.** Windows-only code
  does not compile on macOS. Tell the user that you did not compile it.

`docs/garbage_collection.md` §5 and §6 and `docs/threading.md` §12 give these rules in full.

## Architecture

`src/main.rs` and `src/cli` read the command line and call `rusty_jvm::run` (`src/vm/mod.rs`),
which starts the main Java thread. The state of the VM is global: `CLASSES`, `METHOD_AREA`
and `HEAP`. The state of a thread is a `thread_local!` `JavaThread`.

| Part | In `src/vm/` | What it does |
|---|---|---|
| Classes | `method_area/` | Loads a class at its first use and never unloads it. JDK classes come from the jimage of `JAVA_HOME`, user classes from the classpath. `jclassmodel` parses the bytes. |
| Interpreter | `execution_engine/` | `Engine::interpret` is one loop over the frames of a run. Each family of opcodes has an `ops_*_processor.rs`. |
| Frames | `stack/` | A frame has its locals and its operand stack in one piece of memory, with a tag that tells which slots hold a reference. |
| Heap | `heap/` | A table of slots. Each slot points at one block: an instance with the `Layout` of its class, or an array with its `ArrayType`. Fields and elements are atomics, with no lock. |
| Collector | `gc/`, `safepoint.rs` | A precise mark and sweep that does not move objects. Threads stop at safepoint polls, and each thread gives its own roots. |
| Natives | `system_native/`, `jni/` | A built-in native is a Rust function that the VM calls directly. A library native goes through `libffi`. `jni/` is the function table of `JNIEnv`. A small C file reads `va_list`. |
| Threads | `threads.rs`, `monitor.rs` | One OS thread for each Java thread. Monitors are in a table by reference. |
| Compiler | `jit/` | The just-in-time compiler, which is on unless `-Xint` turns it off: `docs/jit.md`. It is the feature `jit` of the crate, on by default. The rest of the VM calls only the functions of `jit/mod.rs`, and only `jit/code.rs` and `jit/translate/` name Cranelift. |

The sub-crates `jclassfile`, `jclassmodel`, `jdescriptor`, `jimage-rs` and `jniname` are in
this workspace. The VM uses their published versions from crates.io, not these sources. A
change in a sub-crate gets to the VM only after a release of that crate.

The tests start the VM as a process. `build.rs` compiles `tests/test_data/*.java` into
`target/java_classes_for_tests` with the `javac` of `JAVA_HOME`. A test runs the `rusty-jvm`
binary in that directory and compares stdout, stderr and the exit code. The JNI tests load a
library that the tests build themselves from `tests/jni_test_lib`.

| To learn about | Read |
|---|---|
| modules, class loading, dispatch, frames, the JNI bridge | `docs/architecture.md` |
| why the design is as it is | `docs/design-decisions.md` |
| objects, fields, arrays and the table of the heap | `docs/object_layout.md` |
| the collector, roots, the heap limit, GC stress | `docs/garbage_collection.md` |
| threads, monitors, safepoints | `docs/threading.md` |
| class initialization | `docs/class_static_initialization.md` |
| the just-in-time compiler | `docs/jit.md` |
| a run on a big-endian machine | `docs/bigendian.md` |
