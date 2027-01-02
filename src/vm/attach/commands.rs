//! What a tool can ask for. There are the commands of the protocol, which `jstack`, `jmap` and
//! `jinfo` send, and the ones of `jcmd`, which come in the argument of one of them. A program and
//! JConsole have the same ones by the bean `DiagnosticCommand`.

use super::thread_dump;
use crate::vm::error::{Error, ErrorKind, Result};
use crate::vm::execution_engine::executor::Executor;
use crate::vm::execution_engine::string_pool_helper::StringPoolHelper;
use crate::vm::gc::heap_dump;
use crate::vm::heap::heap::HEAP;
use crate::vm::heap::heap_size::max_heap_size;
use crate::vm::system_native::management;
use crate::vm::system_native::properties_provider::properties::jdk_version;
use crate::vm::system_native::runtime;
use crate::vm::system_native::stack_trace_element::module_and_version_of;
use crate::vm::system_native::string::get_utf8_string_by_ref;
use std::fmt::Write;
use std::path::Path;
use std::time::Instant;

const AGENT: &str = "jdk/internal/agent/Agent";

/// A command of `jcmd`.
pub(crate) struct Command {
    pub(crate) name: &'static str,
    /// What `help` says of it.
    pub(crate) description: &'static str,
    /// How much the program notices of it.
    pub(crate) impact: &'static str,
    pub(crate) arguments: &'static [Argument],
    /// Does it with what was given, and returns what the tool prints.
    run: fn(&Given<'_>) -> Result<String>,
}

impl Command {
    /// Whether the bean `DiagnosticCommand` has the command. HotSpot leaves out those that the bean
    /// has in other ways: the dump of the heap is in `HotSpotDiagnosticMXBean`, and who asks the bean
    /// has an agent or needs none.
    pub(crate) fn is_for_the_bean(&self) -> bool {
        self.name != "GC.heap_dump" && !self.name.starts_with("ManagementAgent.")
    }
}

/// Something that can be given to a command: an option as `-all`, or a name without a dash.
pub(crate) struct Argument {
    pub(crate) name: &'static str,
    pub(crate) description: &'static str,
    /// The type, by the name that HotSpot has for it.
    pub(crate) of: &'static str,
    /// The value without it, if there is one.
    pub(crate) default: Option<&'static str>,
    pub(crate) is_mandatory: bool,
}

impl Argument {
    pub(crate) fn is_option(&self) -> bool {
        self.name.starts_with('-')
    }

    /// An option that is on or off.
    const fn option(name: &'static str, description: &'static str) -> Self {
        Self {
            name,
            description,
            of: "BOOLEAN",
            default: Some("false"),
            is_mandatory: false,
        }
    }
}

/// What was given to a command.
struct Given<'a> {
    /// The options that are on.
    options: Vec<&'a str>,
    /// The one without a dash.
    value: Option<&'a str>,
    /// All of it, as it came.
    line: &'a str,
}

impl Given<'_> {
    fn has(&self, option: &str) -> bool {
        self.options.contains(&option)
    }
}

const LOW: &str = "Low";
const BY_THE_THREADS: &str = "Medium: Depends on the number of threads.";
const BY_THE_HEAP: &str = "High: Depends on Java heap size and content.";

/// In the order of their names.
const COMMANDS: [Command; 15] = [
    Command {
        name: "GC.class_histogram",
        description: "Provide statistics about the Java heap usage.",
        impact: BY_THE_HEAP,
        arguments: &[Argument::option(
            "-all",
            "Inspect all objects, including unreachable objects",
        )],
        run: |given| class_histogram(!given.has("-all")),
    },
    Command {
        name: "GC.heap_dump",
        description: "Generate a HPROF format dump of the Java heap.",
        impact:
            "High: Depends on Java heap size and content. Request a full GC unless the '-all' \
                 option is specified.",
        arguments: &[
            Argument {
                name: "filename",
                description: "Name of the dump file",
                of: "FILE",
                default: None,
                is_mandatory: true,
            },
            Argument::option("-all", "Dump all objects, including unreachable objects"),
            Argument::option(
                "-overwrite",
                "If specified, the dump file will be overwritten if it exists",
            ),
        ],
        run: |given| {
            let path = given.value.unwrap_or_default();
            Ok(heap_dump(path, !given.has("-all"), given.has("-overwrite")))
        },
    },
    Command {
        name: "GC.heap_info",
        description: "Provide generic Java heap information.",
        impact: "Medium",
        arguments: &[],
        run: |_| Ok(heap_info()),
    },
    Command {
        name: "GC.run",
        description: "Call java.lang.System.gc().",
        impact: "Medium: Depends on Java heap size and content.",
        arguments: &[],
        run: |_| runtime::gc(0).map(|()| done()),
    },
    Command {
        name: "ManagementAgent.start",
        description: "Start remote management agent.",
        impact: "Low: No impact",
        // any of its properties, which the agent looks at
        arguments: &[Argument {
            name: "properties",
            description:
                "The properties of the agent without com.sun.management, as jmxremote.port=9010",
            of: "STRING",
            default: None,
            is_mandatory: false,
        }],
        run: |given| start_the_remote_agent(given.line),
    },
    Command {
        name: "ManagementAgent.start_local",
        description: "Start local management agent.",
        impact: "Low: No impact",
        arguments: &[],
        run: |_| call_the_agent("startLocalManagementAgent:()V"),
    },
    Command {
        name: "ManagementAgent.status",
        description: "Print the management agent status.",
        impact: "Low: No impact",
        arguments: &[],
        run: |_| {
            let status = "getManagementAgentStatus:()Ljava/lang/String;";
            let status = Executor::invoke_static_method(AGENT, status, &[])?;
            Ok(format!("{}\n", get_utf8_string_by_ref(only(&status)?)?))
        },
    },
    Command {
        name: "ManagementAgent.stop",
        description: "Stop remote management agent.",
        impact: "Low: No impact",
        arguments: &[],
        run: |_| call_the_agent("stopRemoteManagementAgent:()V"),
    },
    Command {
        name: "Thread.print",
        description: "Print all threads with stack traces.",
        impact: BY_THE_THREADS,
        // the dump has both of them anyway
        arguments: &[
            Argument::option("-l", "print java.util.concurrent locks"),
            Argument::option("-e", "print extended thread information"),
        ],
        run: |_| Ok(thread_dump::thread_dump()),
    },
    Command {
        name: "VM.command_line",
        description: "Print the command line used to start this VM instance.",
        impact: LOW,
        arguments: &[],
        run: |_| Ok(management::runtime::command_line()),
    },
    Command {
        name: "VM.flags",
        description: "Print VM flag options and their current values.",
        impact: LOW,
        arguments: &[],
        run: |_| Ok(management::options::all_as_given()),
    },
    Command {
        name: "VM.system_properties",
        description: "Print system properties.",
        impact: LOW,
        arguments: &[],
        run: |_| properties("serializePropertiesToByteArray:()[B"),
    },
    Command {
        name: "VM.uptime",
        description: "Print VM uptime.",
        impact: LOW,
        arguments: &[],
        run: |_| {
            let millis = management::runtime::get_uptime0(0)?;
            Ok(format!("{:.3} s\n", millis as f64 / 1000.0))
        },
    },
    Command {
        name: "VM.version",
        description: "Print JVM version information.",
        impact: LOW,
        arguments: &[],
        run: |_| {
            let (name, version) = (env!("CARGO_PKG_NAME"), env!("CARGO_PKG_VERSION"));
            let jdk = jdk_version().unwrap_or_default();
            Ok(format!("{name} version {version}\nJDK {jdk}\n"))
        },
    },
    Command {
        name: "help",
        description:
            "For more information about a specific command use 'help <command>'. With no \
                      argument this will show a list of available commands.",
        impact: LOW,
        arguments: &[Argument {
            name: "command name",
            description: "The name of the command for which we want help",
            of: "STRING",
            default: None,
            is_mandatory: false,
        }],
        run: |given| Ok(help(given.value)),
    },
];

/// The commands that there are.
pub(crate) fn all() -> &'static [Command] {
    const { &COMMANDS }
}

/// Does the command `name` of the protocol. Fails with the reason that the tool tells.
#[cfg(unix)]
pub(super) fn attach_command(
    name: &str,
    arguments: &[String],
) -> std::result::Result<String, String> {
    let first = arguments.first().map_or("", String::as_str);
    let done = match name {
        "properties" => properties("serializePropertiesToByteArray:()[B"),
        "agentProperties" => properties("serializeAgentPropertiesToByteArray:()[B"),
        "threaddump" => Ok(thread_dump::thread_dump()),
        "datadump" => {
            print!("{}", thread_dump::thread_dump());
            Ok(String::new())
        }
        "printflag" => {
            let option = management::options::as_given(first);
            return option.ok_or_else(|| format!("no such flag '{first}'"));
        }
        "dumpheap" => {
            let (path, live) = (first, arguments.get(1).is_none_or(|which| which != "-all"));
            return Ok(heap_dump(path, live, false));
        }
        "inspectheap" => class_histogram(first != "-all"),
        "jcmd" => return diagnostic_command(first),
        // the reason goes after a status of success: the tools look for the code of the agent there
        "load" => return Ok("this VM loads no agents".to_string()),
        _ => return Err(format!("Operation {name} not recognized!")),
    };
    done.map_err(told)
}

/// Does `line`, a command of `jcmd` and what is given to it. Fails with the exception that HotSpot
/// has for it, as text.
#[cfg(unix)]
fn diagnostic_command(line: &str) -> std::result::Result<String, String> {
    let illegal = |reason| format!("java.lang.IllegalArgumentException: {reason}\n");
    run(line, |_| true).map_err(illegal)?.map_err(told)
}

/// Does `line`, one of the commands that `has` says are there. Fails with the reason that it is no
/// command, and returns what became of it if it is.
pub(crate) fn run(
    line: &str,
    has: fn(&Command) -> bool,
) -> std::result::Result<Result<String>, String> {
    let (name, rest) = split(line);
    if name.is_empty() {
        // what a file of `jcmd` has between its commands
        return Ok(Ok(String::new()));
    }
    let command = all().iter().find(|command| command.name == name);
    let command = command
        .filter(|command| has(command))
        .ok_or("Unknown diagnostic command")?;
    Ok((command.run)(&given_to(command, rest)?))
}

/// What of `line` is which of the arguments of `command`.
fn given_to<'a>(command: &Command, line: &'a str) -> std::result::Result<Given<'a>, String> {
    let mut given = Given {
        options: Vec::new(),
        value: None,
        line,
    };
    let takes_all = command.name == "ManagementAgent.start";
    if command.arguments.is_empty() && !line.is_empty() {
        return Err("The argument list of this diagnostic command should be empty.".to_string());
    }
    let (options, values): (Vec<_>, Vec<_>) = command
        .arguments
        .iter()
        .partition(|argument| argument.is_option());
    let mut rest = line;
    while !rest.is_empty() && !takes_all {
        let (word, after) = split_a_word(rest);
        rest = after;
        let (name, value) = word.split_once('=').unwrap_or((word, "true"));
        if options.iter().any(|option| option.name == name) {
            if value == "true" {
                given.options.push(name);
            }
        } else if given.value.is_none() && !values.is_empty() {
            given.value = Some(word);
        } else {
            return Err(format!("Unknown argument '{word}' in diagnostic command."));
        }
    }
    let missing = values.iter().find(|argument| argument.is_mandatory);
    match missing {
        Some(missing) if given.value.is_none() => {
            Err(format!("The argument '{}' is mandatory.", missing.name))
        }
        _ => Ok(given),
    }
}

/// The first word of `line`, which can be in quotes, and the rest.
fn split_a_word(line: &str) -> (&str, &str) {
    for quote in ['"', '\''] {
        let quoted = line.strip_prefix(quote);
        if let Some((word, rest)) = quoted.and_then(|line| line.split_once(quote)) {
            return (word, rest.trim_start());
        }
    }
    split(line)
}

/// The first word of `line`, and the rest.
fn split(line: &str) -> (&str, &str) {
    let line = line.trim();
    let (name, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
    (name, rest.trim_start())
}

/// What a tool prints for `error`: the exception that Java code threw, as it tells itself.
#[cfg(unix)]
fn told(error: Error) -> String {
    let Some(throwable_ref) = error.throwable_ref() else {
        return format!("{error}\n");
    };
    let told =
        Executor::invoke_virtual_method("toString:()Ljava/lang/String;", throwable_ref, &[]);
    let told = told.and_then(|told| get_utf8_string_by_ref(only(&told)?));
    format!("{}\n", told.unwrap_or_else(|_| error.to_string()))
}

/// What a command says that has nothing to tell: `jcmd` tells by itself that it was done.
fn done() -> String {
    String::new()
}

/// The reference that a method returned.
fn only(returned: &[i32]) -> Result<i32> {
    let reference = returned.first().copied();
    reference.ok_or_else(|| Error::new_native("a method returned nothing"))
}

/// Properties as the method `of` of `VMSupport` writes them, which has only ASCII in it.
fn properties(of: &str) -> Result<String> {
    let bytes = Executor::invoke_static_method("jdk/internal/vm/VMSupport", of, &[])?;
    let bytes = HEAP.get_entire_array_bytes(only(&bytes)?)?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// Calls a method of the management agent that takes and returns nothing.
fn call_the_agent(method: &str) -> Result<String> {
    Executor::invoke_static_method(AGENT, method, &[])?;
    Ok(done())
}

/// Starts the agent for tools on other machines, with the options `given` in the form
/// `jmxremote.port=9010 jmxremote.ssl=false`.
fn start_the_remote_agent(given: &str) -> Result<String> {
    Executor::invoke_static_method(
        AGENT,
        "startRemoteManagementAgent:(Ljava/lang/String;)V",
        &[StringPoolHelper::create_string(&for_the_agent(given))?.into()],
    )?;
    Ok(done())
}

/// The options as the agent takes them: with the whole name of each property, and commas between.
fn for_the_agent(given: &str) -> String {
    let options = given.split_whitespace();
    let options = options.map(|option| format!("com.sun.management.{option}"));
    options.collect::<Vec<_>>().join(",")
}

fn heap_info() -> String {
    let in_k = |bytes: u64| bytes / 1024;
    let (used, committed) = (HEAP.used(), HEAP.capacity().max(HEAP.used()));
    format!(
        "mark and sweep heap   max {}K, committed {}K, used {}K\n",
        in_k(max_heap_size()),
        in_k(committed),
        in_k(used)
    )
}

/// Writes the heap to the file `path`, and returns what the tool prints of it, which is also how it
/// tells that there is no such file.
fn heap_dump(path: &str, live: bool, overwrite: bool) -> String {
    let started = Instant::now();
    let became = match heap_dump::dump(Path::new(path), live, overwrite) {
        Ok(bytes) => format!(
            "Heap dump file created [{bytes} bytes in {:.3} secs]",
            started.elapsed().as_secs_f64()
        ),
        Err(error) => format!("Unable to create {path}: {}", reason_of(&error)),
    };
    format!("Dumping heap to {path} ...\n{became}\n")
}

/// The reason of `error` in the words of the system alone: `File exists`.
pub(crate) fn reason_of(error: &Error) -> String {
    let told = error.to_string();
    let reason = match error.kind() {
        ErrorKind::Io(error) => error.to_string(),
        _ => told,
    };
    match reason.split_once(" (os error") {
        Some((reason, _)) => reason.to_string(),
        None => reason,
    }
}

/// How many objects of each class there are, as a table.
fn class_histogram(live: bool) -> Result<String> {
    let all = heap_dump::histogram(live)?;
    let mut text = String::from(
        " num     #instances         #bytes  class name (module)\n\
         -------------------------------------------------------\n",
    );
    for (index, class) in all.iter().enumerate() {
        let number = index + 1;
        let (count, bytes) = (class.count, class.bytes);
        let name = class.name.replace('/', ".");
        let _ = write!(text, "{number:>4}: {count:>13} {bytes:>14}  {name}");
        match module_and_version_of(&class.name) {
            Ok(Some((module, Some(version)))) => {
                let _ = writeln!(text, " ({module}@{version})");
            }
            Ok(Some((module, None))) => {
                let _ = writeln!(text, " ({module})");
            }
            _ => text.push('\n'),
        }
    }
    let count: u64 = all.iter().map(|class| class.count).sum();
    let bytes: u64 = all.iter().map(|class| class.bytes).sum();
    let _ = writeln!(text, "Total {count:>13} {bytes:>14}");
    Ok(text)
}

/// The names of the commands, or what the command `about` does.
fn help(about: Option<&str>) -> String {
    let mut text = String::new();
    let Some(about) = about else {
        text.push_str("The following commands are available:\n");
        for command in all() {
            let _ = writeln!(text, "{}", command.name);
        }
        text.push_str("\nFor more information about a specific command use 'help <command>'.\n");
        return text;
    };
    let Some(command) = all().iter().find(|command| command.name == about) else {
        return format!("Help unavailable : '{about}' : No such command\n");
    };
    let (name, description, impact) = (command.name, command.description, command.impact);
    let _ = writeln!(text, "{name}\n{description}\n\nImpact: {impact}\n");
    if command.arguments.is_empty() {
        let _ = writeln!(text, "Syntax: {name}");
        return text;
    }
    let (options, values): (Vec<_>, Vec<_>) = command
        .arguments
        .iter()
        .partition(|argument| argument.is_option());
    let _ = write!(text, "Syntax : {name}");
    if !options.is_empty() {
        text.push_str(" [options]");
    }
    for value in &values {
        let _ = match value.is_mandatory {
            true => write!(text, " <{}>", value.name),
            false => write!(text, " [<{}>]", value.name),
        };
    }
    text.push('\n');
    let mut describe = |title: &str, arguments: &[&Argument]| {
        if arguments.is_empty() {
            return;
        }
        let _ = writeln!(text, "\n{title}");
        for argument in arguments {
            let _ = writeln!(
                text,
                "\t{} : {}{} ({}, {})",
                argument.name,
                if argument.is_mandatory {
                    ""
                } else {
                    "[optional] "
                },
                argument.description,
                argument.of,
                argument.default.unwrap_or("no default value")
            );
        }
    };
    describe("Arguments:", &values);
    describe(
        "Options: (options must be specified using the <key> or <key>=<value> syntax)",
        &options,
    );
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_cut_a_line_into_the_command_and_the_rest() {
        assert_eq!(split("VM.version"), ("VM.version", ""));
        assert_eq!(split("  help   Thread.print "), ("help", "Thread.print"));
        assert_eq!(split(""), ("", ""));
    }

    #[test]
    fn should_give_the_agent_the_whole_names_of_its_properties() {
        assert_eq!(for_the_agent(""), "");
        assert_eq!(
            for_the_agent("jmxremote.port=9010  jmxremote.ssl=false"),
            "com.sun.management.jmxremote.port=9010,com.sun.management.jmxremote.ssl=false"
        );
    }

    #[test]
    fn should_tell_of_each_command() {
        let names = help(None);
        assert!(names.contains("\nThread.print\n"));
        assert_eq!(
            help(Some("GC.run")),
            "GC.run\nCall java.lang.System.gc().\n\n\
             Impact: Medium: Depends on Java heap size and content.\n\nSyntax: GC.run\n"
        );
        let dump = help(Some("GC.heap_dump"));
        assert!(dump.contains("\nSyntax : GC.heap_dump [options] <filename>\n"));
        assert!(dump.contains("\n\tfilename : Name of the dump file (FILE, no default value)\n"));
        assert!(help(Some("No.such")).contains("No such command"));
        for command in all() {
            assert!(names.contains(&format!("\n{}\n", command.name)));
        }
    }

    #[test]
    fn should_tell_apart_what_is_given() {
        let command = |name| all().iter().find(|command| command.name == name).unwrap();
        let dump = command("GC.heap_dump");
        let given = given_to(dump, "-all 'a file.hprof' -overwrite=false").unwrap();
        assert_eq!(given.value, Some("a file.hprof"));
        assert!(given.has("-all"));
        assert!(!given.has("-overwrite"));
        let refused = |command, line| given_to(command, line).err().unwrap();
        assert_eq!(
            refused(dump, "-all"),
            "The argument 'filename' is mandatory."
        );
        assert_eq!(
            refused(dump, "one two"),
            "Unknown argument 'two' in diagnostic command."
        );
        assert_eq!(
            refused(command("GC.run"), "now"),
            "The argument list of this diagnostic command should be empty."
        );
    }

    #[test]
    fn should_refuse_what_it_does_not_know() {
        let unknown = |line, has| run(line, has).err().unwrap();
        assert_eq!(unknown("No.such", |_| true), "Unknown diagnostic command");
        assert_eq!(
            unknown("ManagementAgent.stop", Command::is_for_the_bean),
            "Unknown diagnostic command"
        );
        assert_eq!(run("", |_| true).unwrap().unwrap(), "");
    }

    #[test]
    #[cfg(unix)]
    fn should_refuse_an_unknown_command_of_the_protocol() {
        let unknown = attach_command("setflag", &[]).unwrap_err();
        assert_eq!(unknown, "Operation setflag not recognized!");
    }
}
