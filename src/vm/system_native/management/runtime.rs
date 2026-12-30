//! The natives of `sun.management.VMManagementImpl`, which tell of the VM as a whole.

use crate::vm::error::Result;
use crate::vm::execution_engine::string_pool_helper::StringPoolHelper;
use crate::vm::gc;
use crate::vm::helper::create_array_of_strings;
use crate::vm::method_area::loaded_classes::CLASSES;
use crate::vm::method_area::lookup::lookup_for_static_field;
use crate::vm::system_native::properties_provider::properties::jdk_feature_version;
use crate::Arguments;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

/// What is known of the VM from its start.
struct Start {
    at: Instant,
    /// The same by the clock of the machine, in milliseconds since 1970.
    millis: i64,
    /// The options the VM was started with.
    options: Vec<String>,
}

static START: OnceLock<Start> = OnceLock::new();

/// Whether the program asked for a log of the classes that are loaded. The VM has no such log.
static VERBOSE_CLASS: AtomicBool = AtomicBool::new(false);

/// Keeps when the VM started, and with what `arguments`.
pub(crate) fn init(arguments: &Arguments) {
    let since_1970 = SystemTime::now().duration_since(UNIX_EPOCH);
    START.get_or_init(|| Start {
        at: Instant::now(),
        millis: since_1970.unwrap_or_default().as_millis() as i64,
        options: options_of(arguments),
    });
}

/// The options among `arguments` that are for the VM and not for the launcher: no class path, no
/// main class. They are in the order of their kinds.
fn options_of(arguments: &Arguments) -> Vec<String> {
    let is_for_the_vm = |option: &&String| {
        const PREFIXES: [&str; 14] = [
            "-ea",
            "-da",
            "-esa",
            "-dsa",
            "-enable",
            "-disable",
            "-verbose",
            "-agent",
            "-javaagent",
            "--add-",
            "--enable-",
            "--illegal-",
            "--limit-modules",
            "--finalization=",
        ];
        PREFIXES.iter().any(|prefix| option.starts_with(prefix))
    };
    let properties = arguments.system_properties().iter();
    let properties = properties.map(|(name, value)| match value.as_str() {
        "" => format!("-D{name}"),
        value => format!("-D{name}={value}"),
    });
    let mut options = arguments.jvm_options().clone();
    options.extend_from_slice(arguments.advanced_jvm_options());
    options.extend(properties);
    let of_the_launcher = arguments.java_launcher_options().iter();
    let others = arguments
        .java_standard_options()
        .iter()
        .chain(of_the_launcher);
    options.extend(others.filter(is_for_the_vm).cloned());
    options
}

/// Whether the VM was started with an option that starts with `prefix`.
pub(super) fn has_option(prefix: &str) -> bool {
    let start = START.get();
    start.is_some_and(|start| {
        start
            .options
            .iter()
            .any(|option| option.starts_with(prefix))
    })
}

/// How many milliseconds after the start of the VM `time` is.
pub(super) fn millis_since_start(time: Instant) -> i64 {
    let start = START.get().map_or(time, |start| start.at);
    time.saturating_duration_since(start).as_millis() as i64
}

/// `sun.management.VMManagementImpl.getVersion0()Ljava/lang/String;`
///
/// The version of the interface between the JDK and its VM, which goes with the release.
pub(crate) fn get_version0() -> Result<i32> {
    let version = match jdk_feature_version() {
        Some(..26) => "4.0",
        _ => "5.0",
    };
    StringPoolHelper::get_string(version)
}

/// `sun.management.VMManagementImpl.initOptionalSupportFields()V`
///
/// Sets a static field for each optional part that the VM has. The others are `false` already: the
/// VM does not count what each thread allocates, and has no diagnostic commands.
pub(crate) fn init_optional_support_fields() -> Result<()> {
    for field in [
        "threadContentionMonitoringSupport",
        "currentThreadCpuTimeSupport",
        "otherThreadCpuTimeSupport",
        "objectMonitorUsageSupport",
        "synchronizerUsageSupport",
    ] {
        if let Some((_, value)) =
            lookup_for_static_field("sun/management/VMManagementImpl", field)?
        {
            value.set_raw_value(vec![1])?;
        }
    }
    Ok(())
}

/// The native of a part that is not there, and so is never on: the memory of the threads, and a
/// recording for an AOT cache.
pub(crate) fn never_on(_this: i32) -> Result<bool> {
    Ok(false)
}

/// `sun.management.VMManagementImpl.getTotalClassCount()J`
pub(crate) fn get_total_class_count(_this: i32) -> Result<i64> {
    Ok(CLASSES.all().len() as i64)
}

/// `sun.management.VMManagementImpl.getUnloadedClassCount()J`
///
/// No class is ever unloaded.
pub(crate) fn get_unloaded_class_count(_this: i32) -> Result<i64> {
    Ok(0)
}

/// `sun.management.VMManagementImpl.getVerboseClass()Z`
pub(crate) fn get_verbose_class(_this: i32) -> Result<bool> {
    Ok(VERBOSE_CLASS.load(Ordering::Relaxed))
}

/// `sun.management.ClassLoadingImpl.setVerboseClass(Z)V`
pub(crate) fn set_verbose_class(verbose: bool) -> Result<()> {
    VERBOSE_CLASS.store(verbose, Ordering::Relaxed);
    Ok(())
}

/// `sun.management.VMManagementImpl.getVerboseGC()Z`
pub(crate) fn get_verbose_gc(_this: i32) -> Result<bool> {
    Ok(gc::is_logged())
}

/// `sun.management.VMManagementImpl.getTotalGcCpuTime()J`
///
/// In nanoseconds. One thread collects, and does nothing else meanwhile.
pub(crate) fn get_total_gc_cpu_time(_this: i32) -> Result<i64> {
    Ok(gc::history().time.as_nanos() as i64)
}

/// `sun.management.VMManagementImpl.getProcessId()I`
pub(crate) fn get_process_id(_this: i32) -> Result<i32> {
    Ok(std::process::id() as i32)
}

/// `sun.management.VMManagementImpl.getVmArguments0()[Ljava/lang/String;`
pub(crate) fn get_vm_arguments0(_this: i32) -> Result<i32> {
    match START.get() {
        Some(start) if !start.options.is_empty() => create_array_of_strings(&start.options),
        _ => Ok(0),
    }
}

/// `sun.management.VMManagementImpl.getStartupTime()J`
pub(crate) fn get_startup_time(_this: i32) -> Result<i64> {
    Ok(START.get().map_or(0, |start| start.millis))
}

/// `sun.management.VMManagementImpl.getUptime0()J`
pub(crate) fn get_uptime0(_this: i32) -> Result<i64> {
    Ok(millis_since_start(Instant::now()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use indexmap::IndexMap;

    #[test]
    fn should_give_the_options_for_the_vm_and_not_those_for_the_launcher() {
        let strings = |options: &[&str]| options.iter().map(|o| o.to_string()).collect();
        let arguments = Arguments::new(
            "Main".to_string(),
            strings(&["-Xnot-an-option"]),
            strings(&["-ea:pkg...", "-version"]),
            strings(&["--add-opens=java.base/java.lang=ALL-UNNAMED", "--dry-run"]),
            IndexMap::from([
                ("name".to_string(), "value".to_string()),
                ("flag".to_string(), String::new()),
            ]),
            strings(&["-Xmx64m"]),
            strings(&["-XX:+UseG1GC"]),
            Some("classes".to_string()),
            false,
        );
        let expected = [
            "-Xmx64m",
            "-XX:+UseG1GC",
            "-Dname=value",
            "-Dflag",
            "-ea:pkg...",
            "--add-opens=java.base/java.lang=ALL-UNNAMED",
        ];
        assert_eq!(options_of(&arguments), expected);
    }
}
