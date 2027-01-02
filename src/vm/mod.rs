mod assertions;
mod attach;
mod commons;
mod contention;
mod error;
mod exception;
mod execution_engine;
mod gc;
mod heap;
mod helper;
mod jit;
mod jni;
mod launcher;
mod method_area;
mod monitor;
mod os_thread;
mod perf_data;
mod properties;
mod safepoint;
mod stack;
mod system_native;
mod threads;
mod validation;

use crate::vm::assertions::init_java_assertions;
use crate::vm::error::{Error, Result};
use crate::vm::execution_engine::executor::Executor;
use crate::vm::execution_engine::static_init::StaticInit;
use crate::vm::execution_engine::string_pool_helper::StringPoolHelper;
use crate::vm::execution_engine::thread_stack;
use crate::vm::heap::heap::HEAP;
use crate::vm::heap::heap_size;
use crate::vm::jni::java_thread::JavaThread;
use crate::vm::launcher::resolve_and_execute_main_method;
use crate::vm::launcher::LaunchMode::{LmClass, LmJar};
use crate::vm::method_area::java_class::JavaClass;
use crate::vm::method_area::loaded_classes::CLASSES;
use crate::vm::method_area::method_area::{with_method_area, MethodArea};
use crate::vm::perf_data::init_perf_file;
use crate::vm::properties::resolve_classpath;
use crate::vm::properties::system_properties::init_system_properties;
use crate::vm::system_native::constant_pool::CONSTANT_POOL_OOP;
use crate::vm::system_native::management;
use crate::vm::system_native::properties_provider::properties::is_bigendian;
use crate::vm::system_native::system::start_nano_time;
use crate::vm::system_native::thread;
use crate::vm::validation::validate_class_name;
use crate::Arguments;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::{fmt, EnvFilter};

pub(crate) static PLATFORM_CLASSLOADER_REF: OnceLock<i32> = OnceLock::new();
pub(crate) static SYSTEM_CLASSLOADER_REF: OnceLock<i32> = OnceLock::new();

/// Launches the Rusty Java Virtual Machine with the given arguments.
///
/// This function initializes the JVM, loads the specified main class, and invokes its `main` method.
///
/// # Arguments
///
/// * `arguments` - The arguments for the Java program.
/// * `java_home` - The path to the Java home directory.
pub fn run(arguments: &Arguments, java_home: &Path) -> Result<()> {
    JAVA_HOME
        .set(java_home.to_path_buf())
        .map_err(|e| Error::new_execution(&format!("JAVA_HOME already set: {e:?}")))?;
    // the time `System.nanoTime()` counts from
    start_nano_time();
    let entry_point = arguments.entry_point();
    validate_class_name(entry_point)?;

    resolve_classpath(arguments)?;

    init_java_assertions(arguments.java_standard_options())?;

    init_perf_file(arguments)?;
    thread_stack::init_stack_size(arguments.jvm_options())?;
    heap_size::init_heap_sizes(arguments.jvm_options())?;
    gc::init(arguments.jvm_options(), arguments.advanced_jvm_options())?;
    jit::init(arguments.jvm_options(), arguments.advanced_jvm_options())?;
    init_system_properties(arguments)?;
    management::runtime::init(arguments);
    gc::finalization::init(arguments.java_launcher_options())?;

    // Java's main thread runs on an OS thread of its own, as HotSpot's launcher has it, so that
    // its OS stack is sized after its Java stack like every other Java thread's.
    std::thread::scope(|scope| {
        thread_stack::spawn_scoped(scope, "main", thread_stack::stack_size(), || {
            run_main(arguments)
        })
        .map_err(|e| Error::new_execution(&format!("failed to spawn the main thread: {e}")))?
        .join()
        .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
    })
}

/// Runs the program on Java's main thread, from starting the VM up to shutting it down.
fn run_main(arguments: &Arguments) -> Result<()> {
    // first of all: the threads that this one starts take it over
    attach::keep_the_signal_off(arguments);
    // it runs Java from here on, and can be stopped with the rest of the world
    let _attached = safepoint::attach(None);
    if let Err(e) = prelude() {
        dispatch_if_uncaught(&e);
        return Err(e);
    }
    let main_thread = JavaThread::current_thread()
        .ok_or_else(|| Error::new_execution("the main thread has no java.lang.Thread"))?;

    attach::init(arguments);
    if let Err(e) = management::runtime::start_the_agent(arguments) {
        dispatch_if_uncaught(&e);
        return Err(e);
    }

    let launch_mode = if *arguments.jar_mode() {
        LmJar
    } else {
        LmClass
    };
    let result = resolve_and_execute_main_method(
        arguments.entry_point(),
        launch_mode,
        arguments.program_args(),
    );
    // The main thread ends with `main`, however long the other threads go on.
    thread::end_current_thread(main_thread, &result);

    if let Err(e) = shut_down() {
        tracing::error!("Failed to shut the VM down: {e}");
    }
    take_the_files_away();
    result
}

/// Removes the files by which tools find this VM: the process is about to end.
pub(crate) fn take_the_files_away() {
    attach::end();
    perf_data::end();
}

/// Ends the VM, after the main thread did. As with HotSpot, a thread of the name `DestroyJavaVM`
/// does it, on the OS thread that the main thread was on: the hooks start in it, and it waits for
/// them.
fn shut_down() -> Result<()> {
    let group_ref = with_method_area(|area| area.main_thread_group_id())?;
    let name_ref = StringPoolHelper::get_string("DestroyJavaVM")?;
    Executor::attach_current_thread(group_ref, name_ref)?;

    // The VM stays alive until the last non-daemon thread dies (JVMS), so wait for every
    // spawned non-daemon thread before shutting down — regardless of how `main` itself finished.
    threads::join_all_non_daemon();

    invoke_shutdown_hooks()
}

/// Dispatches the exception that `error` is, if it is one that no Java code of the calling thread
/// caught.
pub(crate) fn dispatch_if_uncaught(error: &Error) {
    if !error.is_uncaught_exception() {
        return;
    }
    if let Some(throwable_ref) = error.throwable_ref() {
        if let Err(e) = invoke_uncaught_exception_handler(throwable_ref) {
            tracing::error!("failed to dispatch an uncaught exception: {e}");
        }
    }
}

fn invoke_uncaught_exception_handler(throwable_ref: i32) -> Result<()> {
    // Dispatch exactly as HotSpot does for an uncaught exception: hand it to the *offending* thread's
    // own `dispatchUncaughtException`, which routes to `getUncaughtExceptionHandler()` (defaulting to
    // the thread's group) and prints `Exception in thread "<name>" ...` using that thread's name.
    // Works for both the main thread and spawned threads via the per-thread identity.
    let thread_ref = JavaThread::current_thread().ok_or_else(|| {
        Error::new_execution("the exception is of a thread that has no java.lang.Thread yet")
    })?;
    Executor::invoke_non_static_method(
        "java/lang/Thread",
        "dispatchUncaughtException:(Ljava/lang/Throwable;)V",
        thread_ref,
        &[throwable_ref.into()],
    )?;
    Ok(())
}

fn invoke_shutdown_hooks() -> Result<()> {
    Executor::invoke_static_method("java/lang/Shutdown", "shutdown:()V", &[])?;
    Ok(())
}

fn prelude() -> Result<()> {
    init_logger()?;

    MethodArea::init()?;

    // preload essential classes including breaking circular dependencies
    CLASSES.pre_construct()?;
    CLASSES.post_construct()?;

    for java_class in MethodArea::generate_synthetic_classes() {
        CLASSES.insert_klass(Arc::clone(&java_class), None)?;
    }

    init()?;

    Ok(())
}

fn init_logger() -> Result<()> {
    let fmt_layer = fmt::layer()
        .with_target(false)
        .without_time()
        .with_ansi(false);
    // `RUST_LOG` sets what is logged, and without it that is what is of the level `info`. The
    // just-in-time compiler has crates that log what they generate at that level: they are
    // kept to their warnings, unless `RUST_LOG` names one of them itself.
    let asked_for = std::env::var(EnvFilter::DEFAULT_ENV).unwrap_or_else(|_| "info".to_string());
    let with = |asked_for: &str| match jit::quiet_in_the_log() {
        Some(quiet) => format!("{quiet},{asked_for}"),
        None => asked_for.to_string(),
    };
    let filter_layer = EnvFilter::try_new(with(&asked_for))
        .or_else(|_| EnvFilter::try_new(with("info")))
        .map_err(|e| Error::new_execution(&format!("Error creating EnvFilter: {e}")))?;
    tracing_subscriber::registry()
        .with(filter_layer)
        .with(fmt_layer)
        .init();

    Ok(())
}

fn init() -> Result<()> {
    put_synthetic_instance_field("java/lang/invoke/ResolvedMethodName", "vmtarget", "J", 0)?;
    // JDK 26+ no longer declares the holder field of `ConstantPool`; like HotSpot, inject it.
    if CLASSES
        .get("jdk/internal/reflect/ConstantPool")?
        .instance_field_descriptor(CONSTANT_POOL_OOP)
        .is_none()
    {
        put_synthetic_instance_field(
            "jdk/internal/reflect/ConstantPool",
            CONSTANT_POOL_OOP,
            "Ljava/lang/Object;",
            0,
        )?;
    }
    StaticInit::initialize("jdk/internal/misc/UnsafeConstants")?;

    let lc = CLASSES.get("jdk/internal/misc/UnsafeConstants")?;
    let big_endian = lc.static_field("BIG_ENDIAN").unwrap();
    big_endian.set_raw_value(vec![if is_bigendian() { 1 } else { 0 }])?;

    let address_size0 = lc.static_field("ADDRESS_SIZE0").unwrap();
    address_size0.set_raw_value(vec![8])?;

    let page_size = lc.static_field("PAGE_SIZE").unwrap();
    page_size.set_raw_value(vec![page_size::get() as i32])?;

    // Create the thread-group hierarchy and the main thread, mirroring OpenJDK: a root "system"
    // group, a "main" group as its child, and the main thread named "main" in that group.
    // The thread's name is what surfaces as `Exception in thread "main"` on an uncaught exception.
    let system_tg_ref = Executor::invoke_default_constructor("java/lang/ThreadGroup")?;
    with_method_area(|area| area.set_system_thread_group_id(system_tg_ref))?;
    let main_name_ref = StringPoolHelper::get_string("main")?; // refactor candidate B: introduce and use here common string creator, not string pool one
    let main_tg_ref = Executor::invoke_args_constructor(
        "java/lang/ThreadGroup",
        "<init>:(Ljava/lang/ThreadGroup;Ljava/lang/String;)V",
        &[system_tg_ref.into(), main_name_ref.into()],
        Some("main thread group creation"),
    )?;
    with_method_area(|area| area.set_main_thread_group_id(main_tg_ref))?;
    Executor::attach_current_thread(main_tg_ref, main_name_ref)?;

    StaticInit::initialize("java/lang/reflect/Method")?;
    // as HotSpot does: it initializes Reference, whose initializer installs the JavaLangRefAccess
    // that initPhase1 needs, and nothing else is sure to initialize Reference before then
    StaticInit::initialize("java/lang/ref/Finalizer")?;
    Executor::invoke_static_method("java/lang/System", "initPhase1:()V", &[])?;
    let init_phase2_result = Executor::invoke_static_method(
        "java/lang/System",
        "initPhase2:(ZZ)I",
        &[1.into(), 1.into()],
    )?[0];
    if init_phase2_result != 0 {
        return Err(Error::new_execution(&format!(
            "System.initPhase2 returned error code {init_phase2_result}"
        )));
    }
    Executor::invoke_static_method("java/lang/System", "initPhase3:()V", &[])?;

    PLATFORM_CLASSLOADER_REF
        .set(
            Executor::invoke_static_method(
                "java/lang/ClassLoader",
                "getPlatformClassLoader:()Ljava/lang/ClassLoader;",
                &[],
            )?[0],
        )
        .map_err(|_e| Error::new_execution("value already set"))?;
    SYSTEM_CLASSLOADER_REF
        .set(
            Executor::invoke_static_method(
                "java/lang/ClassLoader",
                "getSystemClassLoader:()Ljava/lang/ClassLoader;",
                &[],
            )?[0],
        )
        .map_err(|_e| Error::new_execution("value already set"))?;

    let system_classloader_ref = SYSTEM_CLASSLOADER_REF
        .get()
        .copied()
        .ok_or_else(|| Error::new_execution("SYSTEM_CLASSLOADER_REF not set"))?;
    let module_ref = HEAP.get_object_field_value(
        system_classloader_ref,
        "java/lang/ClassLoader",
        "unnamedModule",
    )?[0];
    UNNAMED_MODULE_REF
        .set(module_ref)
        .map_err(|e| Error::new_execution(&format!("MODULE_REF already set: {e:?}")))?;

    Ok(())
}

pub(crate) static UNNAMED_MODULE_REF: OnceLock<i32> = OnceLock::new();

fn put_synthetic_instance_field(
    class_name: &str,
    field_name: &str,
    type_descriptor: &str,
    flags: u16,
) -> Result<()> {
    let lc = CLASSES.get(class_name)?;
    let raw_java_class = Arc::into_raw(lc) as *mut JavaClass;
    let result = unsafe {
        (*raw_java_class).put_instance_field_descriptor(
            field_name.to_string(),
            str::parse(type_descriptor)?,
            flags,
            class_name,
        )?
    };
    match result {
        Some(field_property) => Err(Error::new_execution(&format!(
            "field {field_name}:{} already exists in {class_name}",
            field_property.type_descriptor()
        ))),
        None => Ok(()),
    }
}

static JAVA_HOME: OnceLock<PathBuf> = OnceLock::new();

#[cfg(test)]
mod tests {
    use tracing::level_filters::{LevelFilter, STATIC_MAX_LEVEL};

    /// Every handler of the interpreter has an event of the level `trace`. Whether one is wanted
    /// is asked at each instruction, and that cost a sixth of a simple instruction with the log
    /// off. So a build without debug assertions has no such event at all (`Cargo.toml`), and
    /// one with them has every level.
    #[test]
    fn should_leave_the_trace_events_out_of_a_build_without_debug_assertions() {
        let most = if cfg!(debug_assertions) {
            LevelFilter::TRACE
        } else {
            LevelFilter::DEBUG
        };
        assert_eq!(STATIC_MAX_LEVEL, most);
    }
}
