//! The tools of the JDK attach to a program on this VM as they do to one on the reference JVM.
#![cfg(all(unix, not(target_arch = "s390x")))]
// not on the big-endian machine of CI: the tools ask the system which signals a process catches,
// and it is an emulator that catches them there

mod utils;

use assert_cmd::cargo::cargo_bin;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, Stdio};

const TARGET: &str = "samples.javacore.attach.AttachTargetExample";
const TOOL: &str = "samples.javacore.attach.AttachToolExample";

/// A program that runs until it is told to end.
struct Target {
    process: Child,
    output: BufReader<ChildStdout>,
}

impl Target {
    fn start(java: &Path, options: &[String]) -> Self {
        let mut process = Command::new(java)
            .current_dir(utils::TEST_PATH.as_path())
            .args(options)
            .args(["-Dsample.property=a value", TARGET, "an argument"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("failed to start the program");
        let output = process.stdout.take().expect("the output is piped");
        let mut target = Self {
            process,
            output: BufReader::new(output),
        };
        assert_eq!(target.line(), "ready");
        target
    }

    fn on_this_vm() -> Self {
        Self::start(&cargo_bin!("rusty-jvm"), utils::extra_vm_options())
    }

    fn on_the_reference_jvm() -> Self {
        Self::start(&utils::reference_java(), &[])
    }

    fn line(&mut self) -> String {
        let mut line = String::new();
        self.output.read_line(&mut line).expect("no line");
        line.trim_end().to_string()
    }

    fn id(&self) -> String {
        self.process.id().to_string()
    }

    /// Lets the program end, and returns what it wrote since it was ready.
    fn end(mut self) -> String {
        drop(self.process.stdin.take());
        let mut rest = String::new();
        self.output.read_to_string(&mut rest).expect("no output");
        assert!(self.process.wait().expect("no exit code").success());
        rest
    }
}

/// Runs the tool `name` of the JDK, and returns its exit code and what it wrote.
fn run(name: &str, arguments: &[&str]) -> (i32, String) {
    let output = Command::new(tool(name))
        .current_dir(utils::TEST_PATH.as_path())
        .args(arguments)
        .output()
        .expect("failed to run the tool");
    let text = [output.stdout, output.stderr].concat();
    let text = String::from_utf8(text).expect("the tool writes UTF-8");
    (output.status.code().expect("no exit code"), text)
}

fn tool(name: &str) -> PathBuf {
    utils::reference_java().with_file_name(name)
}

/// What a dump of the threads says of each of the threads of the program: its name, its state, and
/// its stack without the numbers of the objects, and without the frames of the JDK, which differ.
fn threads_of(dump: &str) -> Vec<String> {
    let mut threads = Vec::new();
    for name in ["one", "two", "parked", "locked out"] {
        let start = format!("\"{name}\" #");
        let thread = dump.split("\n\n").find(|part| part.starts_with(&start));
        let thread = thread.unwrap_or_else(|| panic!("no thread {name} in\n{dump}"));
        let lines = thread.lines().skip(1).filter_map(|line| {
            let line = line.trim();
            if line.starts_with("- ") {
                // `- locked <0x000000000000333e> (a java.lang.Object)`
                let (what, rest) = line.split_once('<')?;
                let (_, class) = rest.split_once('>')?;
                return Some(format!("{}{class}", what.trim_end()));
            }
            let is_of_the_program = line.contains("samples.javacore");
            (is_of_the_program && !line.contains("Lambda")
                || line.starts_with("java.lang.Thread."))
            .then(|| line.to_string())
        });
        threads.push(format!("{name}: {}", lines.collect::<Vec<_>>().join("; ")));
    }
    threads
}

#[test]
fn should_be_found_and_attached_to_by_a_tool_as_jconsole() {
    // A tool on the reference JVM finds the process in the list of the local ones, attaches, reads
    // its properties, starts the agent and asks the beans. It writes of a program on this VM what
    // it writes of the same one on the reference JVM.
    let ask = |target: Target| {
        let id = target.id();
        let told = utils::run_reference_jvm_with_all_args(&[], TOOL, &[&id], &Default::default());
        assert_eq!(target.end(), "done\n");
        (told.stdout, told.stderr, told.exit_code)
    };
    let of_the_reference = ask(Target::on_the_reference_jvm());
    assert_eq!(of_the_reference.2, 0, "{}", of_the_reference.1);
    assert_eq!(ask(Target::on_this_vm()), of_the_reference);
}

#[test]
fn should_give_jstack_the_threads_their_locks_and_a_deadlock() {
    let ask = |target: Target| {
        let (code, dump) = run("jstack", &[&target.id()]);
        assert_eq!(code, 0, "{dump}");
        target.end();
        assert!(dump.contains("Found one Java-level deadlock:\n"), "{dump}");
        assert!(dump.contains("\nFound 1 deadlock.\n"), "{dump}");
        threads_of(&dump)
    };
    assert_eq!(
        ask(Target::on_this_vm()),
        ask(Target::on_the_reference_jvm())
    );
}

#[test]
fn should_do_the_commands_of_jcmd() {
    let target = Target::on_this_vm();
    let id = target.id();
    let ask = |command: &[&str]| {
        let (code, text) = run("jcmd", &[&[id.as_str()], command].concat());
        // the first line is the number of the process
        let (_, text) = text.split_once('\n').expect("no answer");
        (code, text.to_string())
    };
    let (_, version) = ask(&["VM.version"]);
    assert!(version.starts_with("rusty-jvm version "), "{version}");
    let done = (0, "Command executed successfully\n".to_string());
    assert_eq!(ask(&["GC.run"]), done);
    let (_, line) = ask(&["VM.command_line"]);
    assert!(
        line.contains(&format!("java_command: {TARGET} an argument\n")),
        "{line}"
    );
    let (_, properties) = ask(&["VM.system_properties"]);
    assert!(properties.contains("\nsample.property=a value\n"));
    let (_, commands) = ask(&["help"]);
    assert!(commands.contains("\nThread.print\n"), "{commands}");

    let (code, refused) = ask(&["No.such"]);
    assert_eq!(code, 1);
    assert!(refused.contains("Unknown diagnostic command"), "{refused}");
    // and the VM goes on
    let (_, line) = run("jps", &["-l"]);
    assert!(line.contains(&format!("{id} {TARGET}\n")), "{line}");
    assert_eq!(target.end(), "done\n");
}

#[test]
fn should_give_jmap_a_dump_and_a_histogram() {
    // and `jcmd`, which takes no file that is there unless it is told to
    let target = Target::on_this_vm();
    let id = target.id();
    let directory = tempfile::tempdir().expect("no directory");
    let path = directory.path().canonicalize().expect("no directory");
    let path = path.join("dump.hprof");
    let path = path.to_str().expect("a path in UTF-8");

    let (code, text) = run("jmap", &[&format!("-dump:live,file={path}"), &id]);
    assert_eq!(code, 0, "{text}");
    assert!(text.contains("\nHeap dump file created ["), "{text}");
    let dump = std::fs::read(path).expect("no dump");
    assert!(dump.starts_with(b"JAVA PROFILE 1.0.2\0"));

    let (_, text) = run("jcmd", &[&id, "GC.heap_dump", path]);
    let refused = format!("\nUnable to create {path}: File exists\n");
    assert!(text.ends_with(&refused), "{text}");
    let (_, text) = run("jcmd", &[&id, "GC.heap_dump", "-overwrite", path]);
    assert!(text.contains("\nHeap dump file created ["), "{text}");

    let (_, text) = run("jmap", &["-histo", &id]);
    let of_strings = |line: &str| line.contains("  java.lang.String (java.base@");
    assert!(text.lines().any(of_strings), "{text}");
    assert_eq!(target.end(), "done\n");
}

#[test]
fn should_write_the_threads_for_a_signal() {
    // `kill -3`, and the program goes on. With `-Xrs` the signal is not caught, and ends it
    let quit = |target: &Target| {
        let kill = Command::new("kill").args(["-QUIT", &target.id()]).status();
        assert!(kill.expect("failed to send the signal").success());
    };
    let mut target = Target::on_this_vm();
    quit(&target);
    let mut dump = String::new();
    while !dump.contains("Found 1 deadlock.") {
        dump.push_str(&target.line());
        dump.push('\n');
    }
    assert!(dump.contains("\nFull thread dump rusty-jvm ("), "{dump}");
    assert_eq!(threads_of(&dump).len(), 4);
    assert_eq!(target.end(), "\ndone\n");

    let options = [utils::extra_vm_options(), &["-Xrs".to_string()]].concat();
    let mut target = Target::start(&cargo_bin!("rusty-jvm"), &options);
    quit(&target);
    assert!(!target.process.wait().expect("no exit").success());
}
