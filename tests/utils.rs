#![allow(dead_code)]
use assert_cmd::{cargo_bin, cargo_bin_cmd, Command};
use once_cell::sync::Lazy;
use std::collections::HashMap;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};
use std::{env, fs, iter};
use tempfile::TempDir;

#[derive(PartialEq)]
pub enum ExecutionResult {
    Success,
    Failure,
}

pub(crate) static REPO_PATH: Lazy<PathBuf> =
    Lazy::new(|| env::current_dir().expect("Failed to get current directory"));
pub(crate) static TEST_PATH: Lazy<PathBuf> = Lazy::new(|| {
    let out_dir = PathBuf::from(env::var("CARGO_TARGET_DIR").unwrap_or_else(|_| "target".into()))
        .join("java_classes_for_tests");

    out_dir
});

/// JVM arguments that make the default locale en_US, for programs that format numbers or show
/// names of the default locale, which otherwise follow the host locale.
pub const US_LOCALE: [&str; 2] = ["-Duser.language=en", "-Duser.country=US"];

/// JVM arguments that make the standard output and error streams UTF-8, for programs that print
/// characters outside ASCII, which otherwise come out in the encoding of the host locale or code
/// page.
pub const UTF8_OUTPUT: [&str; 2] = ["-Dstdout.encoding=UTF-8", "-Dstderr.encoding=UTF-8"];

static EXTRA_VM_OPTIONS: Lazy<Vec<String>> = Lazy::new(|| {
    env::var("RUSTY_JVM_TEST_VM_OPTIONS")
        .map(|options| options.split_whitespace().map(str::to_owned).collect())
        .unwrap_or_default()
});

/// JVM arguments every VM the tests start gets, whatever the test: those in the
/// `RUSTY_JVM_TEST_VM_OPTIONS` environment variable, separated by whitespace, and none unless it
/// is set. That is how the whole suite runs with a garbage collection at every safepoint poll,
/// with `-XX:+GCStressAtSafepoints` in it: see `docs/garbage_collection.md`. They go before the
/// arguments of the test, so that a test can still turn off what they turn on. The reference JVM
/// never gets them.
pub fn extra_vm_options() -> &'static [String] {
    &EXTRA_VM_OPTIONS
}

pub fn is_bigendian() -> bool {
    cfg!(target_endian = "big")
}

pub fn line_ending() -> &'static str {
    if cfg!(windows) {
        "\r\n"
    } else {
        "\n"
    }
}

pub fn get_file_separator() -> &'static str {
    if cfg!(windows) {
        "\\"
    } else {
        "/"
    }
}

pub fn get_path_separator() -> &'static str {
    if cfg!(windows) {
        ";"
    } else {
        ":"
    }
}

pub fn map_library_name(name: &str) -> String {
    if cfg!(target_os = "windows") {
        format!("{name}.dll")
    } else if cfg!(target_os = "macos") {
        format!("lib{name}.dylib")
    } else if cfg!(target_os = "linux") {
        format!("lib{name}.so")
    } else {
        unreachable!("Unsupported OS")
    }
}

pub fn get_os_name() -> &'static str {
    if cfg!(windows) {
        "windows"
    } else if cfg!(target_os = "macos") {
        "mac"
    } else if cfg!(target_os = "linux") {
        "linux"
    } else {
        unreachable!("Unsupported OS")
    }
}

pub fn assert_success(entry: &str, expected_stdout: &str) {
    assert_success_with_args(entry, &vec![], expected_stdout)
}

/// [`assert_success`] for a program that prints characters outside ASCII.
pub fn assert_success_with_utf8_output(entry: &str, expected_stdout: &str) {
    assert_with_all_args(
        &UTF8_OUTPUT,
        entry,
        &[],
        expected_stdout,
        "",
        ExecutionResult::Success,
        0,
        HashMap::default(),
    )
}

pub fn assert_success_with_stderr(entry: &str, expected_stdout: &str, expected_stderr: &str) {
    assert_success_with_args_with_stderr(entry, &vec![], expected_stdout, expected_stderr)
}

pub fn assert_failure_with_stderr(entry: &str, expected_stdout: &str, expected_stderr: &str) {
    assert_failure_with_args_with_stderr(entry, &vec![], expected_stdout, expected_stderr)
}

fn assert_success_with_args_with_stderr(
    entry: &str,
    arguments: &[&str],
    expected_stdout: &str,
    expected_stderr: &str,
) {
    assert_with_all_args(
        &[],
        entry,
        arguments,
        expected_stdout,
        expected_stderr,
        ExecutionResult::Success,
        0,
        HashMap::default(),
    )
}

fn assert_failure_with_args_with_stderr(
    entry: &str,
    arguments: &[&str],
    expected_stdout: &str,
    expected_stderr: &str,
) {
    assert_with_all_args(
        &[],
        entry,
        arguments,
        expected_stdout,
        expected_stderr,
        ExecutionResult::Failure,
        1,
        HashMap::default(),
    )
}

pub fn assert_with_all_args(
    program_args: &[&str],
    entry: &str,
    arguments: &[&str],
    expected_stdout: &str,
    expected_stderr: &str,
    expected_result: ExecutionResult,
    expected_exit_code: i32,
    envs: HashMap<String, String>,
) {
    let args = program_args
        .iter()
        .copied()
        .chain(iter::once(entry))
        .chain(arguments.iter().copied())
        .collect::<Vec<_>>();
    let assert = get_command(&args, envs).assert();
    let assert = if expected_result == ExecutionResult::Success {
        assert.try_success()
    } else {
        assert.try_failure()
    };

    let assert = match assert {
        Ok(output) => output,
        Err(e) => panic!("Failed to get output: {:?}", e),
    };
    let output = assert.get_output();
    let actual_exit_code = output
        .status
        .code()
        .expect("Process exit code is None: the process may have been terminated by a signal");
    let actual_stdout = String::from_utf8(output.stdout.clone())
        .expect("Failed to convert stdout to string")
        .replace("\r\n", "\n"); // normalize line endings for windows
    let actual_stderr = String::from_utf8(output.stderr.clone())
        .expect("Failed to convert stderr to string")
        .replace("\r\n", "\n"); // normalize line endings for windows

    let actual_stdout = normalize_lambda(&actual_stdout);

    assert_eq!(actual_stdout, expected_stdout);
    assert_eq!(actual_stderr, expected_stderr);
    assert_eq!(actual_exit_code, expected_exit_code);
}

/// Output of a JVM running `entry`, with normalized line endings.
pub struct JvmOutput {
    pub stdout: String,
    pub stderr: String,
    pub exit_code: i32,
}

/// Runs `entry` on the reference `java` of `JAVA_HOME`, from the same directory as the VM under test.
/// `jvm_args` go to the reference JVM only, e.g. `--add-exports`, whose module encapsulation the VM
/// under test doesn't enforce.
pub fn run_reference_jvm(jvm_args: &[&str], entry: &str) -> JvmOutput {
    run_reference_jvm_with_envs(jvm_args, entry, &HashMap::default())
}

/// [`run_reference_jvm`] with extra environment variables.
pub fn run_reference_jvm_with_envs(
    jvm_args: &[&str],
    entry: &str,
    envs: &HashMap<String, String>,
) -> JvmOutput {
    run_reference_jvm_with_all_args(jvm_args, entry, &[], envs)
}

/// [`run_reference_jvm`] with arguments for the program and extra environment variables.
pub fn run_reference_jvm_with_all_args(
    jvm_args: &[&str],
    entry: &str,
    program_args: &[&str],
    envs: &HashMap<String, String>,
) -> JvmOutput {
    run_jvm(
        &reference_java(),
        jvm_args,
        entry,
        program_args,
        envs,
        Stdio::piped(),
    )
}

/// The reference JVM: the `java` of `JAVA_HOME`.
pub fn reference_java() -> PathBuf {
    let java_home = env::var("JAVA_HOME").expect("JAVA_HOME is not set");
    let mut java = PathBuf::from(java_home).join("bin").join("java");
    if cfg!(windows) {
        java.set_extension("exe");
    }
    java
}

/// Runs `entry` on the JVM at `java`, from the directory of the test classes. Nothing is written
/// to its standard input.
fn run_jvm(
    java: &Path,
    jvm_args: &[&str],
    entry: &str,
    program_args: &[&str],
    envs: &HashMap<String, String>,
    stdin: Stdio,
) -> JvmOutput {
    let output = std::process::Command::new(java)
        .current_dir(TEST_PATH.as_path())
        // options the VM under test doesn't read, which would also make the launcher print
        // "Picked up ..." notices to stderr
        .env_remove("JAVA_TOOL_OPTIONS")
        .env_remove("_JAVA_OPTIONS")
        .env_remove("JDK_JAVA_OPTIONS")
        .envs(envs)
        .args(jvm_args)
        .arg(entry)
        .args(program_args)
        .stdin(stdin)
        .output()
        .unwrap_or_else(|e| panic!("Failed to run {}: {e}", java.display()));
    let to_string = |bytes: Vec<u8>| {
        String::from_utf8(bytes)
            .expect("Failed to convert output to string")
            .replace("\r\n", "\n")
    };
    JvmOutput {
        stdout: to_string(output.stdout),
        stderr: to_string(output.stderr),
        exit_code: output
            .status
            .code()
            .expect("JVM exit code is None: it may have been terminated by a signal"),
    }
}

/// Asserts that the VM runs `entry` exactly like the reference `java` of `JAVA_HOME`: same stdout,
/// stderr and exit code. Meant for programs whose output is data of the JDK release itself (the
/// module graph, ...), or whose behavior differs between JDK releases, which would otherwise need a
/// separate expectation for every supported JDK. `reference_jvm_args` are as in [`run_reference_jvm`].
pub fn assert_same_as_reference_jvm(
    reference_jvm_args: &[&str],
    entry: &str,
    expected_result: ExecutionResult,
) {
    assert_same_as_reference_jvm_with_envs(
        reference_jvm_args,
        entry,
        expected_result,
        HashMap::default(),
    );
}

/// [`assert_same_as_reference_jvm`] with extra environment variables for both JVMs.
pub fn assert_same_as_reference_jvm_with_envs(
    reference_jvm_args: &[&str],
    entry: &str,
    expected_result: ExecutionResult,
    envs: HashMap<String, String>,
) {
    let reference = run_reference_jvm_with_envs(reference_jvm_args, entry, &envs);
    assert_with_all_args(
        &[],
        entry,
        &[],
        &reference.stdout,
        &reference.stderr,
        expected_result,
        reference.exit_code,
        envs,
    );
}

/// [`assert_same_as_reference_jvm_with_envs`] with the standard input of both JVMs, which is a pipe
/// otherwise.
pub fn assert_same_as_reference_jvm_with_stdin(
    entry: &str,
    envs: &HashMap<String, String>,
    stdin: fn() -> Stdio,
) {
    let reference = run_jvm(&reference_java(), &[], entry, &[], envs, stdin());
    let vm_options = extra_vm_options()
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>();
    let actual = run_jvm(
        cargo_bin!("rusty-jvm"),
        &vm_options,
        entry,
        &[],
        envs,
        stdin(),
    );
    assert_eq!(actual.stdout, reference.stdout);
    assert_eq!(actual.stderr, reference.stderr);
    assert_eq!(actual.exit_code, reference.exit_code);
}

/// [`assert_same_as_reference_jvm`] for a program that changes files. Its only argument is a new
/// directory, a different one for each JVM, which `setup` prepares first.
pub fn assert_same_as_reference_jvm_in_new_dir(entry: &str, setup: impl Fn(&Path)) {
    let new_dir = || {
        let dir = TempDir::new().expect("Failed to create a temporary directory");
        setup(dir.path());
        dir
    };

    let reference_dir = new_dir();
    let dir = new_dir();
    assert_same_as_reference_jvm_with_the_args(
        entry,
        &[reference_dir.path().to_str().unwrap()],
        &[dir.path().to_str().unwrap()],
    );
}

/// [`assert_same_as_reference_jvm`] for a program that takes arguments, whatever its exit code.
pub fn assert_same_as_reference_jvm_with_args(entry: &str, arguments: &[&str]) {
    assert_same_as_reference_jvm_with_the_args(entry, arguments, arguments);
}

fn assert_same_as_reference_jvm_with_the_args(
    entry: &str,
    reference_arguments: &[&str],
    arguments: &[&str],
) {
    let reference =
        run_reference_jvm_with_all_args(&[], entry, reference_arguments, &HashMap::default());
    let expected_result = if reference.exit_code == 0 {
        ExecutionResult::Success
    } else {
        ExecutionResult::Failure
    };
    assert_with_all_args(
        &[],
        entry,
        arguments,
        &reference.stdout,
        &reference.stderr,
        expected_result,
        reference.exit_code,
        HashMap::default(),
    );
}

pub fn assert_success_with_args(entry: &str, arguments: &[&str], expected_stdout: &str) {
    assert_success_with_args_with_stderr(entry, arguments, expected_stdout, "")
}

pub fn assert_failure(entry: &str, expected: &str) {
    assert_failure_with_args(entry, &vec![], expected)
}

fn assert_failure_with_args(entry: &str, arguments: &[&str], expected: &str) {
    assert_with_all_args(
        &[],
        entry,
        arguments,
        "",
        expected,
        ExecutionResult::Failure,
        1,
        HashMap::default(),
    )
}

pub fn get_output(entry: &str) -> String {
    get_output_with_args(entry, &vec![])
}

pub fn get_output_with_args(entry: &str, arguments: &[&str]) -> String {
    let args = iter::once(entry)
        .chain(arguments.iter().copied())
        .collect::<Vec<_>>();

    get_output_with_raw_args(&args)
}

/// What a VM that is started with `args`, its options and then its class, writes to its
/// standard output with the environment variables `envs` set.
pub fn get_output_with_raw_args_and_envs(args: &[&str], envs: HashMap<String, String>) -> String {
    let output = get_command(args, envs)
        .output()
        .expect("Failed to execute process");

    String::from_utf8(output.stdout)
        .expect("Failed to convert output to string")
        .replace("\r\n", "\n") // normalize line endings for windows
}

pub fn get_output_with_raw_args(args: &[&str]) -> String {
    let output = get_command(&args, HashMap::default())
        .output()
        .expect("Failed to execute process");

    String::from_utf8(output.stdout)
        .expect("Failed to convert output to string")
        .replace("\r\n", "\n") // normalize line endings for windows
}

pub fn assert_file_with_args(
    entry: &str,
    arguments: &[&str],
    file_path: &str,
    expected_file_content: &str,
    expected_stdout: &str,
) {
    assert_success_with_args(entry, arguments, expected_stdout);

    assert!(fs::metadata(file_path).is_ok(), "File does not exist");
    let content = fs::read_to_string(file_path)
        .expect("Failed to read file")
        .replace("\r\n", "\n"); // normalize line endings for windows
    assert_eq!(
        content, expected_file_content,
        "File content does not match"
    );
}

/// How long a test gives a VM that a bug would leave running for good before it kills it and
/// fails: five minutes, which is many times what such a test takes. Half an hour in a build that is
/// not optimized, as the one that measures the coverage: with every method compiled before it runs,
/// the longest take five minutes there. An hour where the VM runs under an emulator, as the
/// big-endian one does in CI, and takes minutes to as much as start.
pub fn patience() -> Duration {
    Duration::from_secs(if cfg!(target_arch = "s390x") {
        3600
    } else if cfg!(optimized) {
        300
    } else {
        1800
    })
}

/// The standard output of the VM running with `args` and a standard input that stays open and
/// never has anything to read, like a terminal nobody types at. A VM still running after `timeout`
/// is killed, and the test fails.
pub fn get_output_with_idle_stdin(args: &[&str], timeout: Duration) -> String {
    let mut child = std::process::Command::new(cargo_bin!("rusty-jvm"))
        .current_dir(TEST_PATH.as_path())
        .args(extra_vm_options())
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("Failed to execute process");
    // kept open, and never written to, until the VM is gone
    let _stdin = child.stdin.take();
    let mut stdout = child.stdout.take().expect("the standard output is piped");
    let reader = std::thread::spawn(move || {
        let mut output = String::new();
        stdout
            .read_to_string(&mut output)
            .expect("Failed to read the standard output");
        output
    });

    let start = Instant::now();
    while child.try_wait().expect("Failed to wait").is_none() {
        if start.elapsed() > timeout {
            child.kill().expect("Failed to kill the VM");
            child.wait().expect("Failed to wait");
            let output = reader.join().expect("the reader does not panic");
            panic!("the VM was still running after {timeout:?}, having printed:\n{output}");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    reader
        .join()
        .expect("the reader does not panic")
        .replace("\r\n", "\n") // normalize line endings for windows
}

/// Builds the library of native methods the JNI tests load, for the profile the tests are built
/// for themselves, which is where `JNI_TEST_LIB_PATH` points. A test binary with such tests calls
/// it before they run.
///
/// Under nextest that is once for every test, each in a process of its own, and the library is
/// built once for a run: the first process to come here builds it and notes the run beside it,
/// and the others find the note. They are not to build it again, though there would be nothing
/// to compile: on macOS a cargo older than 1.102 still puts the library in its place anew, and
/// the VM of another test does not find it if it looks in that moment.
pub fn ensure_jni_test_lib_is_built() {
    // `cargo test` runs a test binary once, and so builds once
    let Ok(run) = env::var("NEXTEST_RUN_ID") else {
        return build_jni_test_lib();
    };
    let directory = Path::new(env!("JNI_TEST_LIB_PATH"));
    let built_for = directory.join(".jni_test_lib.run");
    let is_built = || fs::read_to_string(&built_for).is_ok_and(|of| of == run);
    if is_built() {
        return;
    }

    // The library has its place before it is built there. The tests themselves are built
    // elsewhere when cargo is given their place on the command line, as `cargo llvm-cov` gives
    // it, and then the build of the library is the first to come by this one.
    fs::create_dir_all(directory).expect("failed to make the place jni_test_lib is built in");
    // the processes a run starts with all come here before the library is built: one builds it,
    // and the others wait and find it built. Windows locks a file that is open for writing, and
    // not one that is open only for appending
    let lock = File::options()
        .create(true)
        .write(true)
        .truncate(false)
        .open(directory.join(".jni_test_lib.lock"))
        .expect("failed to open the lock of the build of jni_test_lib");
    // `File::lock` is newer than the Rust the crate asks for, which holds for what it publishes:
    // the tests are not published, and their dependencies ask for a newer Rust as well
    #[allow(clippy::incompatible_msrv)]
    lock.lock()
        .expect("failed to lock the build of jni_test_lib");
    if !is_built() {
        build_jni_test_lib();
        fs::write(&built_for, &run).expect("failed to note the run jni_test_lib is built for");
    }
}

fn build_jni_test_lib() {
    let mut build = std::process::Command::new("cargo");
    build.args(["build", "-p", "jni_test_lib"]);
    if env!("JNI_TEST_LIB_PROFILE") == "release" {
        build.arg("--release");
    }
    let status = build.status().expect("failed to run cargo build");

    assert!(status.success(), "failed to build jni_test_lib");
}

fn get_command(arguments: &[&str], envs: HashMap<String, String>) -> Command {
    let mut cmd = cargo_bin_cmd!("rusty-jvm");
    cmd.current_dir(TEST_PATH.as_path())
        .args(extra_vm_options())
        .args(arguments)
        .envs(&envs);
    cmd
}

/// `com.example.Example$$Lambda/0x000001f9ca001850` -> `com.example.Example$$Lambda/0x0000`
fn normalize_lambda(to_strip: &str) -> String {
    let re = regex::Regex::new(r"(\$\$Lambda/0x0000)[0-9a-fA-F]+").unwrap();
    re.replace_all(to_strip, "$1").to_string()
}

pub fn tmp_file(file_name: &str) -> (String, TempDir) {
    let tmp_dir = TempDir::new().expect("Failed to create temp dir");
    let file_path = tmp_dir.path().join(file_name);
    let file_path = file_path
        .to_str()
        .expect("Conversion of file failed")
        .to_owned();
    (file_path, tmp_dir)
}
