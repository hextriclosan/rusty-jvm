//! `-Xlog:jit`: a line on the standard output for each method the compiler has to do with.
//!
//! ```text
//! [jit] samples.jit.HotMethodsExample.withALongLoop(I)J: hot
//! ```
//!
//! The method is named as a stack trace names it, with its descriptor after it: a class can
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
    fn should_name_a_method_that_has_no_descriptor_by_its_name() {
        assert_eq!(name_of("Sum", "sum"), "Sum.sum");
    }
}
