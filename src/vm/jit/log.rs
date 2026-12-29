//! `-Xlog:jit`: a line on the standard output for the machine that the compiler generates
//! code for, as the VM starts, and then one for each method the compiler has to do with.
//!
//! ```text
//! [jit] compiles for aarch64-apple-darwin
//! [jit] samples.jit.HotMethodsExample.withALongLoop(I)J: hot
//! ```
//!
//! A method is named as a stack trace names it, with its descriptor after it: a class can
//! have more than one method of a name.

use crate::vm::stack::stack_frame::FrameMethod;
use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};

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

/// Logs that `method` is hot: its count got to the threshold.
pub(super) fn hot(method: &FrameMethod) {
    if !ENABLED.load(Ordering::Relaxed) {
        return;
    }
    // a standard output that is gone is no reason to end the program
    let _ = writeln!(
        std::io::stdout(),
        "{}",
        hot_line(method.class_name(), method.method_name())
    );
}

fn hot_line(class_name: &str, method_name: &str) -> String {
    format!("[jit] {}: hot", name_of(class_name, method_name))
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
    fn should_name_a_hot_method_with_its_class_and_its_descriptor() {
        assert_eq!(
            hot_line("samples/jit/HotMethodsExample", "withALongLoop:(I)J"),
            "[jit] samples.jit.HotMethodsExample.withALongLoop(I)J: hot"
        );
        assert_eq!(
            hot_line("java/lang/String", "<init>:([BB)V"),
            "[jit] java.lang.String.<init>([BB)V: hot"
        );
        assert_eq!(hot_line("Sum", "sum:(I)J"), "[jit] Sum.sum(I)J: hot");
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
