//! `-Xlog:jit`: a line on the standard output for the machine that the compiler generates
//! code for, as the VM starts, and then one for each method the compiler has to do with.
//!
//! ```text
//! [jit] compiles for aarch64-apple-darwin
//! [jit] samples.jit.HotMethodsExample.withALongLoop(I)J: 4 blocks, 2 ways in, 11 in machine code, 0 by a function, 8 by the handler, 852 bytes, 0.3 ms
//! [jit] samples.jit.OldCode.subroutine()V: not compiled: a subroutine at 12
//! ```
//!
//! A method is named as a stack trace names it, with its descriptor after it: a class can
//! have more than one method of a name.

use crate::vm::stack::stack_frame::FrameMethod;
use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// Whether the log is written.
static ENABLED: AtomicBool = AtomicBool::new(false);

/// Turns the log on if `jvm_options` ask for it.
pub(super) fn init(jvm_options: &[String]) {
    ENABLED.store(asked_for(jvm_options), Ordering::Relaxed);
}

/// Whether one of `jvm_options` selects the `jit` tag for the log: `-Xlog:jit`. Nothing else
/// of what `-Xlog` takes on HotSpot is read, as for `-Xlog:gc`.
fn asked_for(jvm_options: &[String]) -> bool {
    jvm_options.iter().any(|option| option == "-Xlog:jit")
}

/// Logs the machine that the compiler generates code for, as Cranelift names it.
pub(super) fn machine(machine: &str) {
    if !ENABLED.load(Ordering::Relaxed) {
        return;
    }
    // a standard output that is gone is no reason to end the program
    let _ = writeln!(std::io::stdout(), "{}", machine_line(machine));
}

fn machine_line(machine: &str) -> String {
    format!("[jit] compiles for {machine}")
}

/// What the compiler made of a method: how many of its instructions are done each way, and
/// how many bytes of machine code the method is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Made {
    /// Instructions that are machine code, and call nothing.
    pub(super) in_machine_code: usize,
    /// Instructions that call a small function of the VM, with what the interpreter found.
    pub(super) by_a_function: usize,
    /// Instructions that the handler of the interpreter does.
    pub(super) by_the_handler: usize,
    /// The bytes of machine code of the method.
    pub(super) bytes: usize,
}

/// Logs what became of `method`, which was compiled: how many blocks its code is cut into, how
/// many ways in it has, what the compiler made of it, and how long it took to compile. If
/// `again` is set, the method had code before, and the line starts with `again`.
pub(super) fn compiled(
    method: &FrameMethod,
    again: bool,
    (blocks, ways_in): (usize, usize),
    made: Made,
    took: Duration,
) {
    if !ENABLED.load(Ordering::Relaxed) {
        return;
    }
    // a standard output that is gone is no reason to end the program
    let _ = writeln!(
        std::io::stdout(),
        "{}",
        compiled_line(
            (method.class_name(), method.method_name(), again),
            blocks,
            ways_in,
            made,
            took
        )
    );
}

/// Logs that `method`, which got hot, is not compiled, and why.
pub(super) fn not_compiled(method: &FrameMethod, reason: &str) {
    if !ENABLED.load(Ordering::Relaxed) {
        return;
    }
    let _ = writeln!(
        std::io::stdout(),
        "{}",
        not_compiled_line(method.class_name(), method.method_name(), reason)
    );
}

fn compiled_line(
    (class_name, method_name, again): (&str, &str, bool),
    blocks: usize,
    ways_in: usize,
    made: Made,
    took: Duration,
) -> String {
    format!(
        "[jit] {}{}: {blocks} {}, {ways_in} {} in, {} in machine code, {} by a function, \
         {} by the handler, {} bytes, {:.1} ms",
        if again { "again " } else { "" },
        name_of(class_name, method_name),
        if blocks == 1 { "block" } else { "blocks" },
        if ways_in == 1 { "way" } else { "ways" },
        made.in_machine_code,
        made.by_a_function,
        made.by_the_handler,
        made.bytes,
        took.as_secs_f64() * 1000.0,
    )
}

fn not_compiled_line(class_name: &str, method_name: &str, reason: &str) -> String {
    format!(
        "[jit] {}: not compiled: {reason}",
        name_of(class_name, method_name)
    )
}

/// The method `method_name`, a name and a descriptor with a colon between them, of the class
/// `class_name`, as the log names it: `java.lang.String.indexOf(II)I`.
fn name_of(class_name: &str, method_name: &str) -> String {
    let (name, descriptor) = method_name.split_once(':').unwrap_or((method_name, ""));
    format!("{}.{name}{descriptor}", class_name.replace('/', "."))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked_for(jvm_options: &[&str]) -> bool {
        let jvm_options: Vec<String> = jvm_options.iter().map(|o| o.to_string()).collect();
        super::asked_for(&jvm_options)
    }

    #[test]
    fn should_write_the_log_only_when_its_tag_is_asked_for() {
        assert!(asked_for(&["-Xlog:jit"]));
        assert!(asked_for(&["-Xjit", "-Xlog:gc", "-Xlog:jit"]));
        assert!(!asked_for(&[]));
        assert!(!asked_for(&["-Xjit"]));
        assert!(!asked_for(&["-Xlog"]));
        assert!(!asked_for(&["-Xlog:gc"]));
        assert!(!asked_for(&["-Xlog:jit=debug"]));
        assert!(!asked_for(&["-Xlog:jit+code"]));
    }

    #[test]
    fn should_tell_what_became_of_a_method_that_was_compiled() {
        let made = Made {
            in_machine_code: 14,
            by_a_function: 0,
            by_the_handler: 2,
            bytes: 212,
        };
        assert_eq!(
            compiled_line(
                ("samples/jit/HotMethodsExample", "withALongLoop:(I)J", false),
                4,
                2,
                made,
                Duration::from_micros(340)
            ),
            "[jit] samples.jit.HotMethodsExample.withALongLoop(I)J: 4 blocks, 2 ways in, \
             14 in machine code, 0 by a function, 2 by the handler, 212 bytes, 0.3 ms"
        );
        let made = Made {
            in_machine_code: 0,
            by_a_function: 3,
            by_the_handler: 7,
            bytes: 96,
        };
        assert_eq!(
            compiled_line(
                ("java/lang/String", "<init>:([BB)V", false),
                1,
                1,
                made,
                Duration::from_millis(12)
            ),
            "[jit] java.lang.String.<init>([BB)V: 1 block, 1 way in, 0 in machine code, \
             3 by a function, 7 by the handler, 96 bytes, 12.0 ms"
        );
        // a method that is compiled again says so first
        assert_eq!(
            compiled_line(
                ("java/lang/String", "<init>:([BB)V", true),
                1,
                1,
                made,
                Duration::from_millis(12)
            ),
            "[jit] again java.lang.String.<init>([BB)V: 1 block, 1 way in, 0 in machine code, \
             3 by a function, 7 by the handler, 96 bytes, 12.0 ms"
        );
    }

    #[test]
    fn should_tell_why_a_method_is_not_compiled() {
        assert_eq!(
            not_compiled_line(
                "samples/jit/OldCode",
                "subroutine:()V",
                "a subroutine at 12"
            ),
            "[jit] samples.jit.OldCode.subroutine()V: not compiled: a subroutine at 12"
        );
    }

    #[test]
    fn should_tell_the_machine_that_code_is_generated_for() {
        assert_eq!(
            machine_line("aarch64-apple-darwin"),
            "[jit] compiles for aarch64-apple-darwin"
        );
        assert_eq!(
            machine_line("s390x-unknown-linux-gnu"),
            "[jit] compiles for s390x-unknown-linux-gnu"
        );
    }

    #[test]
    fn should_name_a_method_that_has_no_descriptor_by_its_name() {
        assert_eq!(name_of("Sum", "sum"), "Sum.sum");
    }
}
