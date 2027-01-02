//! What lets a tool of the JDK that runs beside this VM ask it: `jcmd`, `jstack` and `jinfo`, and
//! the list of the local processes of JConsole.
//!
//! ```text
//!  a tool                                            this VM
//!  ──────                                            ───────
//!  finds the VM by hsperfdata_<user>/<pid>,
//!  which says that it can be attached to
//!  makes .attach_pid<pid>, sends SIGQUIT  ────────►  the dispatcher of the signal finds the file,
//!                                                    and starts the listener
//!  waits for the socket .java_pid<pid>    ◄────────  the listener makes the socket
//!  sends a command                        ────────►  the listener does it: `commands`
//!  reads the answer                       ◄────────
//! ```
//!
//! It is the way of HotSpot, step by step, so that its tools work with this VM. A SIGQUIT with no
//! such file asks for a dump of the threads on the standard output: `kill -3 <pid>`.
//!
//! On Windows the tools attach by code that they start inside of the process, which calls a
//! function of the library of HotSpot. This VM has no such library, and cannot be attached to.

// A tool asks for the commands by the listener alone, which Windows does not have.
#[cfg_attr(windows, allow(dead_code))]
mod commands;
#[cfg(unix)]
mod listener;
#[cfg_attr(windows, allow(dead_code))]
mod thread_dump;

use crate::Arguments;

/// Whether `options` have the option `asked`.
#[cfg(unix)]
fn has(options: &[String], asked: &str) -> bool {
    options.iter().any(|option| option == asked)
}

/// Keeps the signal that the tools send from the calling thread and from those that it starts: it
/// would interrupt what they wait for. The dispatcher of the signal alone gets it.
#[cfg(unix)]
pub(crate) fn keep_the_signal_off(arguments: &Arguments) {
    if !has(arguments.jvm_options(), "-Xrs") {
        listener::take_the_signal(false);
    }
}

#[cfg(windows)]
pub(crate) fn keep_the_signal_off(_arguments: &Arguments) {}

/// Lets the tools attach from here on, unless `arguments` say that no signal is to be caught
/// (`-Xrs`) or that nobody attaches (`-XX:+DisableAttachMechanism`). A VM that cannot have it runs
/// its program all the same.
#[cfg(unix)]
pub(crate) fn init(arguments: &Arguments) {
    if has(arguments.jvm_options(), "-Xrs") {
        return;
    }
    let can_attach = !has(
        arguments.advanced_jvm_options(),
        "-XX:+DisableAttachMechanism",
    );
    if let Err(error) = listener::start(can_attach) {
        tracing::warn!("no tool can attach to this VM: {error}");
    }
}

#[cfg(windows)]
pub(crate) fn init(_arguments: &Arguments) {}

/// Takes away what the tools find this VM by: the process ends.
pub(crate) fn end() {
    #[cfg(unix)]
    listener::end();
}
