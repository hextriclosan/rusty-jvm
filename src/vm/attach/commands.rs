//! What a tool can ask for. There are the commands of the protocol, which `jstack` and `jinfo`
//! send, and the ones of `jcmd`, which come in the argument of one of them.

use super::thread_dump;
use crate::vm::error::{Error, Result};
use crate::vm::execution_engine::executor::Executor;
use crate::vm::execution_engine::string_pool_helper::StringPoolHelper;
use crate::vm::heap::heap::HEAP;
use crate::vm::heap::heap_size::max_heap_size;
use crate::vm::system_native::management;
use crate::vm::system_native::properties_provider::properties::jdk_version;
use crate::vm::system_native::runtime;
use crate::vm::system_native::string::get_utf8_string_by_ref;
use std::fmt::Write;

const AGENT: &str = "jdk/internal/agent/Agent";

/// A command of `jcmd`.
struct Command {
    name: &'static str,
    /// What `help` says of it.
    description: &'static str,
    /// Does it with the rest of the line, and returns what the tool prints.
    run: fn(&str) -> Result<String>,
}

/// In the order of their names.
const COMMANDS: [Command; 14] = [
    Command {
        name: "GC.heap_info",
        description: "Provide generic Java heap information.",
        run: |_| Ok(heap_info()),
    },
    Command {
        name: "GC.run",
        description: "Call java.lang.System.gc().",
        run: |_| runtime::gc(0).map(|()| done()),
    },
    Command {
        name: "ManagementAgent.start",
        description: "Start remote management agent.",
        run: start_the_remote_agent,
    },
    Command {
        name: "ManagementAgent.start_local",
        description: "Start local management agent.",
        run: |_| call_the_agent("startLocalManagementAgent:()V"),
    },
    Command {
        name: "ManagementAgent.status",
        description: "Print the management agent status.",
        run: |_| {
            let status = "getManagementAgentStatus:()Ljava/lang/String;";
            let status = Executor::invoke_static_method(AGENT, status, &[])?;
            Ok(format!("{}\n", get_utf8_string_by_ref(only(&status)?)?))
        },
    },
    Command {
        name: "ManagementAgent.stop",
        description: "Stop remote management agent.",
        run: |_| call_the_agent("stopRemoteManagementAgent:()V"),
    },
    Command {
        name: "Thread.print",
        description: "Print all threads with stacktraces.",
        run: |_| Ok(thread_dump::thread_dump()),
    },
    Command {
        name: "VM.command_line",
        description: "Print the command line used to start this VM instance.",
        run: |_| Ok(management::runtime::command_line()),
    },
    Command {
        name: "VM.flags",
        description: "Print VM flag options and their current values.",
        run: |_| Ok(management::options::all_as_given()),
    },
    Command {
        name: "VM.system_properties",
        description: "Print system properties.",
        run: |_| properties("serializePropertiesToByteArray:()[B"),
    },
    Command {
        name: "VM.uptime",
        description: "Print VM uptime.",
        run: |_| {
            let millis = management::runtime::get_uptime0(0)?;
            Ok(format!("{:.3} s\n", millis as f64 / 1000.0))
        },
    },
    Command {
        name: "VM.version",
        description: "Print JVM version information.",
        run: |_| {
            let (name, version) = (env!("CARGO_PKG_NAME"), env!("CARGO_PKG_VERSION"));
            let jdk = jdk_version().unwrap_or_default();
            Ok(format!("{name} version {version}\nJDK {jdk}\n"))
        },
    },
    Command {
        name: "help",
        description: "For more information about a specific command use 'help <command>'.",
        run: help,
    },
    // what a file of `jcmd` has between its commands
    Command {
        name: "",
        description: "",
        run: |_| Ok(String::new()),
    },
];

/// Does the command `name` of the protocol. Fails with the reason that the tool tells.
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
        "jcmd" => return diagnostic_command(first),
        // the reason goes after a status of success: the tools look for the code of the agent there
        "load" => return Ok("this VM loads no agents".to_string()),
        _ => return Err(format!("Operation {name} not recognized!")),
    };
    done.map_err(told)
}

/// Does `line`, a command of `jcmd` and what is given to it.
fn diagnostic_command(line: &str) -> std::result::Result<String, String> {
    let (name, rest) = split(line);
    let command = COMMANDS.iter().find(|command| command.name == name);
    let Some(command) = command else {
        return Err(
            "java.lang.IllegalArgumentException: Unknown diagnostic command\n".to_string(),
        );
    };
    (command.run)(rest).map_err(told)
}

/// The first word of `line`, and the rest.
fn split(line: &str) -> (&str, &str) {
    let line = line.trim();
    let (name, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
    (name, rest.trim_start())
}

/// What a tool prints for `error`: the exception that Java code threw, as it tells itself.
fn told(error: Error) -> String {
    let Some(throwable_ref) = error.throwable_ref() else {
        return format!("{error}\n");
    };
    let told =
        Executor::invoke_virtual_method("toString:()Ljava/lang/String;", throwable_ref, &[]);
    let told = told.and_then(|told| get_utf8_string_by_ref(only(&told)?));
    format!("{}\n", told.unwrap_or_else(|_| error.to_string()))
}

/// What a command that has nothing to tell says on HotSpot.
fn done() -> String {
    "Command executed successfully\n".to_string()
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

/// The names of the commands, or what the command `about` does.
fn help(about: &str) -> Result<String> {
    let named = || COMMANDS.iter().filter(|command| !command.name.is_empty());
    let mut text = String::new();
    if about.is_empty() {
        text.push_str("The following commands are available:\n");
        for command in named() {
            let _ = writeln!(text, "{}", command.name);
        }
        text.push_str("\nFor more information about a specific command use 'help <command>'.\n");
    } else if let Some(command) = named().find(|command| command.name == about) {
        let _ = writeln!(text, "{}\n{}", command.name, command.description);
    } else {
        let _ = writeln!(text, "Help unavailable : '{about}' : No such command");
    }
    Ok(text)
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
        let all = help("").unwrap();
        assert!(all.contains("\nThread.print\n"));
        assert!(all
            .lines()
            .all(|line| !line.ends_with(':') || line.starts_with("The ")));
        assert_eq!(
            help("GC.run").unwrap(),
            "GC.run\nCall java.lang.System.gc().\n"
        );
        assert!(help("No.such").unwrap().contains("No such command"));
    }

    #[test]
    fn should_refuse_what_it_does_not_know() {
        let unknown = diagnostic_command("No.such").unwrap_err();
        assert!(unknown.contains("Unknown diagnostic command"));
        let unknown = attach_command("setflag", &[]).unwrap_err();
        assert_eq!(unknown, "Operation setflag not recognized!");
    }
}
