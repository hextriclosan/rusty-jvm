use crate::vm::commons::tables::HashMap;
use crate::vm::error::{Error, Result};
use crate::vm::method_area::lookup::lookup_method;
use crate::vm::system_native as sn;
use crate::vm::system_native::dispatcher::builtin_call::{finish, Arguments, BuiltinNative};
use crate::vm::system_native::dispatcher::invoke::Returned;
use std::sync::LazyLock;

// ---------------------------------------------------------------------------
// Type tokens
//
// Every built-in native parameter/return type is described by a single token
// (e.g. `int`, `object`, `string`). All knowledge about a token lives in ONE
// place: the `native_types!` table below, which gives its VM-side Rust type and
// its descriptor fragment. From that table we generate two mapping macros:
//
//   * rust_ty!(tok)   -> the type the impl takes or returns: a reference is an `i32`
//   * desc_frag!(tok) -> the JVM descriptor fragment
//
// How a value of a Rust type is read out of the arguments of a call, and how it
// is returned, is in `builtin_call.rs`.
// ---------------------------------------------------------------------------

/// Generates the mapping macros from a single type table.
macro_rules! native_types {
    ($($token:ident : $rust:ty | $desc:literal);* $(;)?) => {
        /// Maps a type token to the type that the impl of a native has for it.
        macro_rules! rust_ty {
            $( ($token) => { $rust }; )*
        }
        /// Maps a type token to its JVM descriptor fragment.
        macro_rules! desc_frag {
            $( ($token) => { $desc }; )*
        }
    };
}

// Single source of truth: `token : vm-rust-type | descriptor`.
native_types! {
    // primitives
    boolean                   : bool | "Z";
    byte                      : i8   | "B";
    char                      : u16  | "C";
    double                    : f64  | "D";
    float                     : f32  | "F";
    int                       : i32  | "I";
    long                      : i64  | "J";
    short                     : i16  | "S";
    void                      : ()   | "V";

    // objects
    assertion_directives      : i32  | "Ljava/lang/AssertionStatusDirectives;";
    class                     : i32  | "Ljava/lang/Class;";
    class_loader              : i32  | "Ljava/lang/ClassLoader;";
    module                    : i32  | "Ljava/lang/Module;";
    object                    : i32  | "Ljava/lang/Object;";
    string                    : i32  | "Ljava/lang/String;";
    stack_frame_info          : i32  | "Ljava/lang/StackFrameInfo;";
    stack_trace_element       : i32  | "Ljava/lang/StackTraceElement;";
    thread                    : i32  | "Ljava/lang/Thread;";
    continuation              : i32  | "Ljdk/internal/vm/Continuation;";
    continuation_scope        : i32  | "Ljdk/internal/vm/ContinuationScope;";
    reference                 : i32  | "Ljava/lang/ref/Reference;";
    throwable                 : i32  | "Ljava/lang/Throwable;";
    method_handle             : i32  | "Ljava/lang/invoke/MethodHandle;";
    call_site                 : i32  | "Ljava/lang/invoke/CallSite;";
    member_name               : i32  | "Ljava/lang/invoke/MemberName;";
    constructor               : i32  | "Ljava/lang/reflect/Constructor;";
    field                     : i32  | "Ljava/lang/reflect/Field;";
    method                    : i32  | "Ljava/lang/reflect/Method;";
    input_stream              : i32  | "Ljava/io/InputStream;";
    file                      : i32  | "Ljava/io/File;";
    file_descriptor           : i32  | "Ljava/io/FileDescriptor;";
    inet_address              : i32  | "Ljava/net/InetAddress;";
    inet_address_array        : i32  | "[Ljava/net/InetAddress;";
    inet_socket_address_array : i32  | "[Ljava/net/InetSocketAddress;";
    network_interface         : i32  | "Ljava/net/NetworkInterface;";
    print_stream              : i32  | "Ljava/io/PrintStream;";
    byte_buffer               : i32  | "Ljava/nio/ByteBuffer;";
    protection_domain         : i32  | "Ljava/security/ProtectionDomain;";
    native_library_impl       : i32  | "Ljdk/internal/loader/NativeLibraries$NativeLibraryImpl;";
    constant_pool             : i32  | "Ljdk/internal/reflect/ConstantPool;";
    unix_file_attrs           : i32  | "Lsun/nio/fs/UnixFileAttributes;";
    unix_file_store_attrs     : i32  | "Lsun/nio/fs/UnixFileStoreAttributes;";
    unix_mount_entry          : i32  | "Lsun/nio/fs/UnixMountEntry;";
    first_file                : i32  | "Lsun/nio/fs/WindowsNativeDispatcher$FirstFile;";
    volume_info               : i32  | "Lsun/nio/fs/WindowsNativeDispatcher$VolumeInformation;";
    disk_free_space           : i32  | "Lsun/nio/fs/WindowsNativeDispatcher$DiskFreeSpace;";
    properties                : i32  | "Ljava/util/Properties;";
    memory_usage              : i32  | "Ljava/lang/management/MemoryUsage;";
    garbage_collector         : i32  | "Ljava/lang/management/GarbageCollectorMXBean;";
    garbage_collector_ext     : i32  | "Lcom/sun/management/GarbageCollectorMXBean;";
    gc_info                   : i32  | "Lcom/sun/management/GcInfo;";

    // arrays
    byte_array                : i32  | "[B";
    char_array                : i32  | "[C";
    double_array              : i32  | "[D";
    byte_array_array          : i32  | "[[B";
    int_array                 : i32  | "[I";
    long_array                : i32  | "[J";
    class_object_array        : i32  | "[Ljava/lang/Class;";
    object_array              : i32  | "[Ljava/lang/Object;";
    stack_trace_element_array : i32  | "[Ljava/lang/StackTraceElement;";
    string_array              : i32  | "[Ljava/lang/String;";
    constructor_object_array  : i32  | "[Ljava/lang/reflect/Constructor;";
    field_object_array        : i32  | "[Ljava/lang/reflect/Field;";
    method_object_array       : i32  | "[Ljava/lang/reflect/Method;";
    parameter_object_array    : i32  | "[Ljava/lang/reflect/Parameter;";
    record_component_array    : i32  | "[Ljava/lang/reflect/RecordComponent;";
    memory_manager_array      : i32  | "[Ljava/lang/management/MemoryManagerMXBean;";
    memory_pool_array         : i32  | "[Ljava/lang/management/MemoryPoolMXBean;";
    thread_array              : i32  | "[Ljava/lang/Thread;";
    diagnostic_command_info_array : i32 | "[Lcom/sun/management/internal/DiagnosticCommandInfo;";
    stack_trace_elements_array : i32 | "[[Ljava/lang/StackTraceElement;";
    thread_info_array         : i32  | "[Ljava/lang/management/ThreadInfo;";
    flag_array                : i32  | "[Lcom/sun/management/internal/Flag;";
    memory_usage_array        : i32  | "[Ljava/lang/management/MemoryUsage;";
    network_interface_array   : i32  | "[Ljava/net/NetworkInterface;";
}

/// Whether an entry of the table is of a static method.
macro_rules! is_static {
    (static) => {
        true
    };
    (instance) => {
        false
    };
}

/// Generates the [`BuiltinNative`] of a single impl.
///
/// The types of its arguments and of its result are derived entirely from the same type tokens
/// used to build the JVM descriptor, so the descriptor and the Rust signature can never drift
/// apart, and the call to `$inner` is type-checked against those tokens.
macro_rules! builtin_wrapper {
    (static $name:ident ( $($pname:ident : $pty:ident),* ) -> $ret:ident => $inner:path) => {
        builtin_wrapper!(@of $name ( $($pname : $pty),* ) -> $ret => $inner);
    };
    // Instance native: the receiver is the first argument of the impl.
    (instance $name:ident ( $($pname:ident : $pty:ident),* ) -> $ret:ident => $inner:path) => {
        builtin_wrapper!(@of $name ( this : object $(, $pname : $pty)* ) -> $ret => $inner);
    };
    (@of $name:ident ( $($pname:ident : $pty:ident),* ) -> $ret:ident => $inner:path) => {
        #[allow(non_snake_case, unused_mut, unused_variables)]
        fn $name(arguments: &[i32]) -> Returned {
            let mut arguments = Arguments::of(arguments);
            $(let $pname: rust_ty!($pty) = arguments.next();)*
            finish::<rust_ty!($ret)>($inner($($pname),*))
        }
    };
}

/// Declaratively defines the built-in native registry from a single source of
/// truth. For every entry it generates a type-safe [`BuiltinNative`] and
/// registers it under the full method signature (see [`add_to_table`]).
///
/// The entries are organized into one or more **braced groups**. A group may
/// carry outer attributes (e.g. `#[cfg(windows)]`) that apply to *every* entry
/// inside it, so platform-specific natives can be gated once instead of per line:
///
/// ```ignore
/// builtin_natives! {
///     {
///         // common, always-compiled entries
///         "java/lang/System": static fn nanoTime() -> long => nano_time;
///     }
///
///     #[cfg(windows)]
///     {
///         "java/io/WinNTFileSystem": instance fn getLength0(file: file) -> long => get_length0;
///     }
/// }
/// ```
///
/// Individual entries may still carry their own attributes.
///
/// Entry grammar: `"<class>": <static|instance> fn <method>(<name>: <type>, ...) -> <type> => <impl>`
macro_rules! builtin_natives {
    (
        $(
            $(#[$gmeta:meta])*
            {
                $(
                    $(#[$imeta:meta])*
                    $class:literal : $recv:ident fn $method:ident ( $($pname:ident : $pty:ident),* $(,)? ) -> $ret:ident => $inner:path
                );* $(;)?
            }
        )*
    ) => {
        static BUILTIN_NATIVE_TABLE: LazyLock<HashMap<String, BuiltinNative>> = LazyLock::new(|| {
            let mut table = HashMap::default();
            $(
                // Group-level attributes (e.g. `#[cfg(windows)]`) gate the whole block.
                $(#[$gmeta])*
                {
                    $(
                        // Per-entry attributes gate a single native.
                        $(#[$imeta])*
                        {
                            // Generate the wrapper in its own scope so that identical method
                            // names across different classes (e.g. `registerNatives`) don't
                            // collide at module level.
                            builtin_wrapper!($recv $method ( $($pname : $pty),* ) -> $ret => $inner);
                            // This name must be the name of no native: a wrapper hides it.
                            add_to_table(
                                &mut table,
                                $class,
                                stringify!($method),
                                &build_descriptor(&[$(desc_frag!($pty)),*], desc_frag!($ret)),
                                $method,
                            );
                        }
                    )*
                }
            )*
            table
        });

        /// The declared `(class, method, descriptor, is static)` of every built-in native, used
        /// by [`validate_builtin_natives`] to check each declaration against the real
        /// JDK method contract. This is the only thing that can catch a self-consistent
        /// but wrong descriptor (e.g. co-editing the tokens and the impl together),
        /// which no Rust compile-time check can detect since the contract lives in
        /// JDK bytecode.
        static BUILTIN_SPECS: LazyLock<Vec<(&'static str, &'static str, String, bool)>> =
            LazyLock::new(|| {
                let mut specs: Vec<(&'static str, &'static str, String, bool)> = Vec::new();
                $(
                    // Apply the same cfg gating as the native table so that
                    // platform-specific specs (e.g. `WinNTFileSystem` vs
                    // `UnixFileSystem`) are only validated on their platform.
                    $(#[$gmeta])*
                    {
                        $(
                            $(#[$imeta])*
                            specs.push((
                                $class,
                                stringify!($method),
                                build_descriptor(&[$(desc_frag!($pty)),*], desc_frag!($ret)),
                                is_static!($recv),
                            ));
                        )*
                    }
                )*
                specs
            });
    };
}

// Registry of built-in native methods implemented in Rust, keyed by their full
// method signature.
builtin_natives! {
    {
    "java/lang/Class": instance fn getSuperclass() -> class => sn::class::get_superclass;
    "java/lang/Class": static fn getPrimitiveClass(content: string) -> class => sn::class::get_primitive_class;
    "java/lang/Class": static fn desiredAssertionStatus0(clazz: class) -> boolean => sn::class::desired_assertion_status0;
    "java/lang/Class": static fn forName0(name: string, initialize: boolean, loader: class_loader, caller: class) -> class => sn::class::for_name0_with_caller; // JDK 25
    "java/lang/Class": static fn forName0(name: string, initialize: boolean, loader: class_loader) -> class => sn::class::for_name0; // JDK 26+
    "java/lang/Class": static fn registerNatives() -> void => sn::class::register_natives; // todo: implement me
    "java/lang/Class": instance fn initClassName() -> string => sn::class::init_class_name;
    "java/lang/Class": instance fn getInterfaces0() -> class_object_array => sn::class::get_interfaces0;
    "java/lang/Class": instance fn getPermittedSubclasses0() -> class_object_array => sn::class::get_permitted_subclasses0;
    "java/lang/Class": instance fn getDeclaringClass0() -> class => sn::class::get_declaring_class0;
    "java/lang/Class": instance fn getDeclaredFields0(flag: boolean) -> field_object_array => sn::class::get_declared_fields0;
    "java/lang/Class": instance fn getDeclaredMethods0(flag: boolean) -> method_object_array => sn::class::get_declared_methods0;
    "java/lang/Class": instance fn getDeclaredConstructors0(flag: boolean) -> constructor_object_array => sn::class::get_declared_constructors0;
    "java/lang/Class": instance fn getRawAnnotations() -> byte_array => sn::class::get_raw_annotations;
    "java/lang/Class": instance fn getEnclosingMethod0() -> object_array => sn::class::get_enclosing_method0;
    "java/lang/Class": instance fn getGenericSignature0() -> string => sn::class::get_generic_signature0;
    "java/lang/Class": instance fn getSimpleBinaryName0() -> string => sn::class::get_simple_binary_name0;
    "java/lang/Class": instance fn isAssignableFrom(clazz: class) -> boolean => sn::class::is_assignable_from;
    "java/lang/Class": instance fn isHidden() -> boolean => sn::class::is_hidden;
    "java/lang/Class": instance fn isInstance(obj: object) -> boolean => sn::class::class_is_instance;
    "java/lang/Class": instance fn getConstantPool() -> constant_pool => sn::class::get_constant_pool;
    "java/lang/Class": instance fn getClassAccessFlagsRaw0() -> int => sn::reflecton::get_class_access_flags; // JDK 25
    "java/lang/Class": instance fn getClassFileVersion0() -> int => sn::class::get_class_file_version0;
    "java/lang/Class": instance fn getNestHost0() -> class => sn::class::get_nest_host0;
    "java/lang/Class": instance fn getNestMembers0() -> class_object_array => sn::class::get_nest_members0;
    "java/lang/Class": instance fn getRecordComponents0() -> record_component_array => sn::class::get_record_components0;
    "java/lang/Class": instance fn isRecord0() -> boolean => sn::class::is_record0;

    "java/lang/ClassLoader": static fn registerNatives() -> void => sn::class_loader::register_natives; // todo: implement me
    "java/lang/ClassLoader": static fn defineClass0(cl: class_loader, lookup: class, name: string, buf: byte_array, off: int, len: int, pd: protection_domain, init: boolean, flags: int, class_data: object) -> class => sn::class_loader::define_class0;
    "java/lang/ClassLoader": static fn defineClass1(cl: class_loader, name: string, buf: byte_array, off: int, len: int, pd: protection_domain, source: string) -> class => sn::class_loader::define_class1;
    "java/lang/ClassLoader": static fn defineClass2(cl: class_loader, name: string, buf: byte_buffer, off: int, len: int, pd: protection_domain, source: string) -> class => sn::class_loader::define_class2;
    "java/lang/ClassLoader": static fn findBootstrapClass(name: string) -> class => sn::class_loader::find_bootstrap_class;
    "java/lang/ClassLoader": static fn retrieveDirectives() -> assertion_directives => sn::class_loader::retrieve_directives;
    "java/lang/ClassLoader": instance fn findLoadedClass0(name: string) -> class => sn::class_loader::find_loaded_class0;

    "java/lang/Double": static fn doubleToRawLongBits(d: double) -> long => sn::double::double_to_raw_long_bits;
    "java/lang/Double": static fn longBitsToDouble(l: long) -> double => sn::double::long_bits_to_double;

    "java/lang/Float": static fn floatToRawIntBits(f: float) -> int => sn::float::float_to_raw_int_bits;
    "java/lang/Float": static fn intBitsToFloat(i: int) -> float => sn::float::int_bits_to_float;

    "java/lang/Module": static fn addReads0(from: module, to: module) -> void => sn::module::add_reads0; // todo: implement me?
    "java/lang/Module": static fn defineModule0(module: module, is_open: boolean, version: string, location: string, pns: object_array) -> void => sn::module::define_module0;
    "java/lang/Module": static fn addExportsToAll0(from: module, pn: string) -> void => sn::module::add_exports_to_all0; // todo: implement me?
    "java/lang/Module": static fn addExports0(from: module, pn: string, to: module) -> void => sn::module::add_exports0; // todo: implement me?

    "java/lang/NullPointerException": instance fn getExtendedNPEMessage() -> string => sn::null_pointer_exception::get_extended_npe_message;

    "java/lang/Object": instance fn hashCode() -> int => sn::object::identity_hashcode;
    "java/lang/Object": instance fn getClass() -> class => sn::object::get_class;
    "java/lang/Object": instance fn clone() -> object => sn::object::clone;
    "java/lang/Object": instance fn notify() -> void => sn::object::notify;
    "java/lang/Object": instance fn notifyAll() -> void => sn::object::notify_all;
    "java/lang/Object": instance fn wait0(timeout_millis: long) -> void => sn::object::wait0;

    "java/lang/ProcessHandleImpl": static fn initNative() -> void => sn::process_handle::init;
    "java/lang/ProcessHandleImpl": static fn getCurrentPid0() -> long => sn::process_handle::get_current_pid0;
    "java/lang/ProcessHandleImpl": static fn isAlive0(id: long) -> long => sn::process_handle::is_alive0;
    "jdk/internal/vm/VMSupport": static fn initAgentProperties(properties: properties) -> properties => sn::management::runtime::init_agent_properties;
    "java/io/ObjectStreamClass": static fn initNative() -> void => sn::serialization::init_native;
    "java/io/ObjectStreamClass": static fn hasStaticInitializer(of: class) -> boolean => sn::serialization::has_static_initializer;
    "jdk/internal/misc/VM": static fn latestUserDefinedLoader0() -> class_loader => sn::serialization::latest_user_defined_loader0;
    "sun/rmi/transport/GC": static fn maxObjectInspectionAge() -> long => sn::serialization::max_object_inspection_age;
    "java/lang/Runtime": instance fn gc() -> void => sn::runtime::gc;
    "java/lang/Runtime": instance fn maxMemory() -> long => sn::runtime::max_memory;
    "java/lang/Runtime": instance fn availableProcessors() -> int => sn::runtime::available_processors;
    "java/lang/Runtime": instance fn totalMemory() -> long => sn::runtime::total_memory; // todo: implement me with GC
    "java/lang/Runtime": instance fn freeMemory() -> long => sn::runtime::free_memory; // todo: implement me with GC

    "java/lang/Shutdown": static fn beforeHalt() -> void => sn::shutdown::before_halt; // todo: implement me
    "java/lang/Shutdown": static fn halt0(status: int) -> void => sn::shutdown::halt0; // fixme: by doing this we skip destructors and other shutdown hooks, later it might be an issue

    "java/lang/StackTraceElement": static fn initStackTraceElements(elements: stack_trace_element_array, x: object, depth: int) -> void => sn::stack_trace_element::init_stack_trace_elements;
    "java/lang/StackTraceElement": static fn initStackTraceElement(element: stack_trace_element, stack_frame_info: stack_frame_info) -> void => sn::stack_trace_element::init_stack_trace_element;

    "java/lang/StackFrameInfo": instance fn expandStackFrameInfo() -> void => sn::stack_walker::expand_stack_frame_info;

    "java/lang/StackStreamFactory": static fn checkStackWalkModes() -> boolean => sn::stack_walker::check_stack_walk_modes;
    "java/lang/StackStreamFactory$AbstractStackWalker": instance fn callStackWalk(mode: int, skip_frames: int, scope: continuation_scope, continuation: continuation, buffer_size: int, start_index: int, frames: object_array) -> object => sn::stack_walker::call_stack_walk;
    "java/lang/StackStreamFactory$AbstractStackWalker": instance fn fetchStackFrames(mode: int, anchor: long, last_batch_frame_count: int, buffer_size: int, start_index: int, frames: object_array) -> int => sn::stack_walker::fetch_stack_frames;
    "java/lang/StackStreamFactory$AbstractStackWalker": instance fn setContinuation(anchor: long, frames: object_array, continuation: continuation) -> void => sn::stack_walker::set_continuation;

    "java/lang/String": instance fn intern() -> string => sn::string::intern;

    "java/lang/System": static fn currentTimeMillis() -> long => sn::system::current_time_millis;
    "java/lang/System": static fn nanoTime() -> long => sn::system::nano_time;
    "java/lang/System": static fn arraycopy(src: object, src_pos: int, dest: object, dest_pos: int, length: int) -> void => sn::system::arraycopy;
    "java/lang/System": static fn setIn0(input_stream: input_stream) -> void => sn::system::set_in0; // todo: implement me
    "java/lang/System": static fn setOut0(print_stream: print_stream) -> void => sn::system::set_out0;
    "java/lang/System": static fn setErr0(print_stream: print_stream) -> void => sn::system::set_err0;
    "java/lang/System": static fn identityHashCode(obj: object) -> int => sn::object::identity_hashcode;
    "java/lang/System": static fn mapLibraryName(lib: string) -> string => sn::system::map_library_name;
    "java/lang/System": static fn registerNatives() -> void => sn::system::register_natives; // todo: implement me

    "java/lang/Thread": static fn registerNatives() -> void => sn::thread::register_natives;
    "java/lang/Thread": static fn currentThread() -> thread => sn::thread::current_thread;
    "java/lang/Thread": static fn currentCarrierThread() -> thread => sn::thread::current_carrier_thread;  //todo: use current carrier thread here (no matter what it is)
    "java/lang/Thread": static fn scopedValueCache() -> object_array => sn::thread::scoped_value_cache;
    "java/lang/Thread": static fn setScopedValueCache(cache: object_array) -> void => sn::thread::set_scoped_value_cache;
    "java/lang/Thread": static fn findScopedValueBindings() -> object => sn::thread::find_scoped_value_bindings;
    "java/lang/Thread": static fn holdsLock(o: object) -> boolean => sn::thread::holds_lock; // todo: implement me
    "java/lang/Thread": static fn getNextThreadIdOffset() -> long => sn::thread::get_next_threadid_offset; // todo: `NEXT_TID_OFFSET` should have volatile semantics
    "java/lang/Thread": instance fn setNativeName(name: string) -> void => sn::thread::set_native_name;
    "java/lang/Thread": instance fn setPriority0(p: int) -> void => sn::thread::set_priority0;
    "java/lang/Thread": static fn ensureMaterializedForStackWalk(o: object) -> void => sn::thread::ensure_materialized_for_stack_walk;
    "java/lang/Thread": static fn sleepNanos0(nanos: long) -> void => sn::thread::sleep_nanos0;
    "java/lang/Thread": static fn yield0() -> void => sn::thread::yield0;
    "java/lang/Thread": instance fn interrupt0() -> void => sn::thread::interrupt0;
    "java/lang/Thread": instance fn getStackTrace0() -> object => sn::thread::get_stack_trace0; // JDK 25-26
    "java/lang/Thread": instance fn getStackTrace0() -> stack_trace_element_array => sn::thread::get_stack_trace0; // JDK 27+
    "java/lang/Thread": static fn getThreads() -> thread_array => sn::management::threads::get_threads;
    "java/lang/Thread": static fn dumpThreads(threads: thread_array) -> stack_trace_elements_array => sn::thread::dump_threads;
    "java/lang/Thread": static fn clearInterruptEvent() -> void => sn::thread::clear_interrupt_event;
    "java/lang/Thread": instance fn start0() -> void => sn::thread::start0;

    "java/lang/Throwable": instance fn fillInStackTrace(dummy: int) -> throwable => sn::throwable::fill_in_stack_trace;

    "java/lang/invoke/MethodHandleNatives": static fn registerNatives() -> void => sn::method_handle_natives::register_natives; // todo: implement me
    "java/lang/invoke/MethodHandleNatives": static fn init(mn: member_name, obj_ref: object) -> void => sn::method_handle_natives::init;
    "java/lang/invoke/MethodHandleNatives": static fn resolve(mn: member_name, caller: class, lookup_mode: int, speculative_resolve: boolean) -> member_name => sn::method_handle_natives::resolve;
    "java/lang/invoke/MethodHandleNatives": static fn objectFieldOffset(mn: member_name) -> long => sn::method_handle_natives::object_field_offset;
    "java/lang/invoke/MethodHandleNatives": static fn staticFieldOffset(mn: member_name) -> long => sn::method_handle_natives::static_field_offset;
    "java/lang/invoke/MethodHandleNatives": static fn staticFieldBase(mn: member_name) -> object => sn::method_handle_natives::static_field_base;
    "java/lang/invoke/MethodHandleNatives": static fn getNamedCon(which: int, name: object_array) -> int => sn::method_handle_natives::get_named_con; // todo: implement me
    "java/lang/invoke/MethodHandleNatives": static fn getMemberVMInfo(mn: member_name) -> object => sn::method_handle_natives::get_member_vm_info;
    "java/lang/invoke/MethodHandleNatives": static fn setCallSiteTargetNormal(site: call_site, target: method_handle) -> void => sn::method_handle_natives::set_call_site_target_normal;

    "java/lang/ref/Finalizer": static fn isFinalizationEnabled() -> boolean => sn::finalizer::is_finalization_enabled;
    "java/lang/ref/Finalizer": static fn reportComplete(finalizee: object) -> void => sn::finalizer::report_complete;

    "java/lang/ref/PhantomReference": instance fn clear0() -> void => sn::reference::clear0;
    "java/lang/ref/PhantomReference": instance fn refersTo0(o: object) -> boolean => sn::reference::refers_to0;

    "java/lang/ref/Reference": instance fn get0() -> object => sn::reference::get0; // JDK 26+
    "java/lang/ref/Reference": instance fn clear0() -> void => sn::reference::clear0;
    "java/lang/ref/Reference": instance fn refersTo0(o: object) -> boolean => sn::reference::refers_to0;
    "java/lang/ref/Reference": static fn getAndClearReferencePendingList() -> reference => sn::reference::get_and_clear_reference_pending_list;
    "java/lang/ref/Reference": static fn hasReferencePendingList() -> boolean => sn::reference::has_reference_pending_list;
    "java/lang/ref/Reference": static fn waitForReferencePendingList() -> void => sn::reference::wait_for_reference_pending_list;

    "java/lang/reflect/Array": static fn newArray(component_type: class, length: int) -> object => sn::reflect_array::new_array;
    "java/lang/reflect/Array": static fn multiNewArray(component_type: class, dimensions: int_array) -> object => sn::reflect_array::multi_new_array;
    "java/lang/reflect/Array": static fn getLength(array: object) -> int => sn::reflect_array::get_length;

    "java/lang/reflect/Executable": instance fn getParameters0() -> parameter_object_array => sn::executable::get_parameters0;

    "java/io/FileCleanable": static fn cleanupClose0(fd: int, handle: long) -> void => sn::file_descriptor::cleanup_close0;

    "java/io/FileDescriptor": static fn initIDs() -> void => sn::file_descriptor::init_ids; // todo: implement me
    "java/io/FileDescriptor": static fn getHandle(fd: int) -> long => sn::file_descriptor::get_handle;
    "java/io/FileDescriptor": static fn getAppend(fd: int) -> boolean => sn::file_descriptor::get_append;
    "java/io/FileDescriptor": instance fn close0() -> void => sn::file_descriptor::close0;
    "java/io/FileDescriptor": instance fn sync0() -> void => sn::file_descriptor::sync0;

    "java/io/FileInputStream": static fn initIDs() -> void => sn::file_input_stream::init_ids;
    "java/io/FileInputStream": instance fn open0(name: string) -> void => sn::file_input_stream::open0;
    "java/io/FileInputStream": instance fn length0() -> long => sn::file_input_stream::length0;
    "java/io/FileInputStream": instance fn position0() -> long => sn::file_input_stream::position0;
    "java/io/FileInputStream": instance fn available0() -> int => sn::file_input_stream::available0;
    "java/io/FileInputStream": instance fn readBytes(b: byte_array, off: int, len: int) -> int => sn::file_input_stream::read_bytes;
    "java/io/FileInputStream": instance fn read0() -> int => sn::file_input_stream::read0;
    "java/io/FileInputStream": instance fn isRegularFile0(fd: file_descriptor) -> boolean => sn::file_input_stream::is_regular_file0;

    "java/io/FileOutputStream": static fn initIDs() -> void => sn::file_output_stream::init_ids;
    "java/io/FileOutputStream": instance fn open0(name: string, append: boolean) -> void => sn::file_output_stream::open0;
    "java/io/FileOutputStream": instance fn write(byte: int, append: boolean) -> void => sn::file_output_stream::write;
    "java/io/FileOutputStream": instance fn writeBytes(b: byte_array, off: int, len: int, append: boolean) -> void => sn::file_output_stream::write_bytes;

    "java/io/RandomAccessFile": static fn initIDs() -> void => sn::random_access_file::init_ids;
    "java/io/RandomAccessFile": instance fn open0(name: string, mode: int) -> void => sn::random_access_file::open0;
    "java/io/RandomAccessFile": instance fn seek0(offset: long) -> void => sn::random_access_file::seek0;
    "java/io/RandomAccessFile": instance fn write0(byte: int) -> void => sn::random_access_file::write0;
    "java/io/RandomAccessFile": instance fn read0() -> int => sn::random_access_file::read0;
    "java/io/RandomAccessFile": instance fn getFilePointer() -> long => sn::random_access_file::get_file_pointer;
    "java/io/RandomAccessFile": instance fn writeBytes0(b: byte_array, off: int, len: int) -> void => sn::random_access_file::write_bytes0;
    "java/io/RandomAccessFile": instance fn readBytes0(b: byte_array, off: int, len: int) -> int => sn::random_access_file::read_bytes0;
    "java/io/RandomAccessFile": instance fn length0() -> long => sn::random_access_file::length0;
    "java/io/RandomAccessFile": instance fn setLength0(new_length: long) -> void => sn::random_access_file::set_length0;

    "java/net/InetAddress": static fn init() -> void => sn::inet_address::init;
    "java/net/InetAddress": static fn isIPv4Available() -> boolean => sn::inet_address::is_ipv4_available;
    "java/net/InetAddress": static fn isIPv6Supported() -> boolean => sn::inet_address::is_ipv6_supported;
    "java/net/Inet4Address": static fn init() -> void => sn::inet_address::init;
    "java/net/Inet4AddressImpl": instance fn getLocalHostName() -> string => sn::inet_address_impl::get_local_host_name;
    "java/net/Inet4AddressImpl": instance fn lookupAllHostAddr(host: string) -> inet_address_array => sn::inet_address_impl::lookup_all_host_addr_of_ipv4;
    "java/net/Inet6Address": static fn init() -> void => sn::inet_address::init;
    "java/net/Inet6AddressImpl": instance fn getLocalHostName() -> string => sn::inet_address_impl::get_local_host_name;
    "java/net/Inet6AddressImpl": instance fn lookupAllHostAddr(host: string, characteristics: int) -> inet_address_array => sn::inet_address_impl::lookup_all_host_addr;

    "java/net/NetworkInterface": static fn init() -> void => sn::network_interface::init;
    "java/net/NetworkInterface": static fn getAll() -> network_interface_array => sn::network_interface::get_all;
    "java/net/NetworkInterface": static fn getByName0(name: string) -> network_interface => sn::network_interface::get_by_name0;
    "java/net/NetworkInterface": static fn getByIndex0(index: int) -> network_interface => sn::network_interface::get_by_index0;
    "java/net/NetworkInterface": static fn getByInetAddress0(address: inet_address) -> network_interface => sn::network_interface::get_by_inet_address0;
    "java/net/NetworkInterface": static fn boundInetAddress0(address: inet_address) -> boolean => sn::network_interface::bound_inet_address0;
    "java/net/NetworkInterface": static fn isUp0(name: string, index: int) -> boolean => sn::network_interface::is_up0;
    "java/net/NetworkInterface": static fn isLoopback0(name: string, index: int) -> boolean => sn::network_interface::is_loopback0;
    "java/net/NetworkInterface": static fn isP2P0(name: string, index: int) -> boolean => sn::network_interface::is_p2p0;
    "java/net/NetworkInterface": static fn supportsMulticast0(name: string, index: int) -> boolean => sn::network_interface::supports_multicast0;
    "java/net/NetworkInterface": static fn getMacAddr0(address: byte_array, name: string, index: int) -> byte_array => sn::network_interface::get_mac_addr0;
    "java/net/NetworkInterface": static fn getMTU0(name: string, index: int) -> int => sn::network_interface::get_mtu0;

    "java/nio/MappedMemoryUtils": static fn registerNatives() -> void => sn::mapped_memory_utils::register_natives; // todo: implement me
    "java/nio/MappedMemoryUtils": static fn force0(fd: file_descriptor, addr: long, len: long) -> void => sn::mapped_memory_utils::force0;

    "java/util/TimeZone": static fn getSystemTimeZoneID(java_home: string) -> string => sn::time_zone::get_system_time_zone_id;

    "java/util/zip/Adler32": static fn update(adler: int, b: int) -> int => sn::zip::adler32::update;
    "java/util/zip/Adler32": static fn updateBytes(adler: int, b: byte_array, off: int, len: int) -> int => sn::zip::adler32::update_bytes;
    "java/util/zip/Adler32": static fn updateByteBuffer(adler: int, addr: long, off: int, len: int) -> int => sn::zip::adler32::update_byte_buffer;

    "java/util/zip/CRC32": static fn update(crc: int, b: int) -> int => sn::zip::crc32::update;
    "java/util/zip/CRC32": static fn updateByteBuffer0(crc: int, addr: long, off: int, len: int) -> int => sn::zip::crc32::update_byte_buffer0;
    "java/util/zip/CRC32": static fn updateBytes0(crc: int, b: byte_array, off: int, len: int) -> int => sn::zip::crc32::updatebytes0;

    "java/util/zip/Deflater": static fn init(level: int, strategy: int, nowrap: boolean) -> long => sn::zip::deflater::init;
    "java/util/zip/Deflater": instance fn deflateBytesBytes(addr: long, inpt: byte_array, ioff: int, ilen: int, outpt: byte_array, ooff: int, olen: int, flush: int, params: int) -> long => sn::zip::deflater::deflate_bytes_bytes;
    "java/util/zip/Deflater": static fn setDictionary(addr: long, b: byte_array, off: int, len: int) -> void => sn::zip::deflater::set_dictionary;
    "java/util/zip/Deflater": static fn setDictionaryBuffer(addr: long, buffer: long, len: int) -> void => sn::zip::deflater::set_dictionary_buffer;
    "java/util/zip/Deflater": instance fn deflateBytesBuffer(addr: long, inpt: byte_array, ioff: int, ilen: int, outpt: long, olen: int, flush: int, params: int) -> long => sn::zip::deflater::deflate_bytes_buffer;
    "java/util/zip/Deflater": instance fn deflateBufferBytes(addr: long, inpt: long, ilen: int, outpt: byte_array, ooff: int, olen: int, flush: int, params: int) -> long => sn::zip::deflater::deflate_buffer_bytes;
    "java/util/zip/Deflater": instance fn deflateBufferBuffer(addr: long, inpt: long, ilen: int, outpt: long, olen: int, flush: int, params: int) -> long => sn::zip::deflater::deflate_buffer_buffer;
    "java/util/zip/Deflater": static fn getAdler(addr: long) -> int => sn::zip::deflater::get_adler;
    "java/util/zip/Deflater": static fn reset(addr: long) -> void => sn::zip::deflater::reset;
    "java/util/zip/Deflater": static fn end(addr: long) -> void => sn::zip::deflater::end;

    "java/util/zip/Inflater": static fn initIDs() -> void => sn::zip::inflater::init_ids;
    "java/util/zip/Inflater": static fn init(nowrap: boolean) -> long => sn::zip::inflater::init;
    "java/util/zip/Inflater": instance fn inflateBytesBytes(addr: long, inpt: byte_array, ioff: int, ilen: int, outpt: byte_array, ooff: int, olen: int) -> long => sn::zip::inflater::inflate_bytes_bytes;
    "java/util/zip/Inflater": static fn setDictionary(addr: long, b: byte_array, off: int, len: int) -> void => sn::zip::inflater::set_dictionary;
    "java/util/zip/Inflater": static fn setDictionaryBuffer(addr: long, buffer: long, len: int) -> void => sn::zip::inflater::set_dictionary_buffer;
    "java/util/zip/Inflater": instance fn inflateBytesBuffer(addr: long, inpt: byte_array, ioff: int, ilen: int, outpt: long, olen: int) -> long => sn::zip::inflater::inflate_bytes_buffer;
    "java/util/zip/Inflater": instance fn inflateBufferBytes(addr: long, inpt: long, ilen: int, outpt: byte_array, ooff: int, olen: int) -> long => sn::zip::inflater::inflate_buffer_bytes;
    "java/util/zip/Inflater": instance fn inflateBufferBuffer(addr: long, inpt: long, ilen: int, outpt: long, olen: int) -> long => sn::zip::inflater::inflate_buffer_buffer;
    "java/util/zip/Inflater": static fn getAdler(addr: long) -> int => sn::zip::inflater::get_adler;
    "java/util/zip/Inflater": static fn end(addr: long) -> void => sn::zip::inflater::end;
    "java/util/zip/Inflater": static fn reset(addr: long) -> void => sn::zip::inflater::reset;

    "jdk/internal/jimage/NativeImageBuffer": static fn getNativeMap(name: string) -> byte_buffer => sn::native_image_buffer::get_native_map;

    "jdk/internal/loader/BootLoader": static fn setBootLoaderUnnamedModule0(m: module) -> void => sn::bootloader::set_bootloader_unnamed_module0;

    "jdk/internal/loader/NativeLibraries": static fn findBuiltinLib(name: string) -> string => sn::native_libraries::find_builtin_lib;
    "jdk/internal/loader/NativeLibraries": static fn load(imp: native_library_impl, name: string, builtin: boolean, throw: boolean) -> boolean => sn::native_libraries::load;
    "jdk/internal/loader/NativeLibrary": static fn findEntry0(handle: long, name: string) -> long => sn::native_libraries::find_entry0;

    "jdk/internal/misc/CDS": static fn initializeFromArchive(clazz: class) -> void => sn::cds::initialize_from_archive; // todo: implement me
    "jdk/internal/misc/CDS": static fn getRandomSeedForDumping() -> long => sn::cds::get_random_seed_for_dumping; // Should return a predictable "random" seed derived from the VM's build ID and version, we return constant value for now
    "jdk/internal/misc/CDS": static fn getCDSConfigStatus() -> int => sn::cds::get_cds_config_status;  // Class Data Sharing (CDS) is disabled

    "jdk/internal/misc/PreviewFeatures": static fn isPreviewEnabled() -> boolean => sn::preview_features::is_preview_enabled;  // todo: implement me

    "jdk/internal/misc/ScopedMemoryAccess": static fn registerNatives() -> void => sn::scoped_memory_access::register_natives; // todo: implement me

    "jdk/internal/misc/Signal": static fn findSignal0(sig_name: string) -> int => sn::signal::find_signal0; // todo: implement me
    "jdk/internal/misc/Signal": static fn handle0(sig: int, native_h: long) -> long => sn::signal::handle0; // todo: implement me

    "jdk/internal/misc/Unsafe": static fn registerNatives() -> void => sn::unsafe_::register_natives; // todo: implement me
    "jdk/internal/misc/Unsafe": instance fn arrayBaseOffset0(array_class: class) -> int => sn::unsafe_::array_base_offset0;
    "jdk/internal/misc/Unsafe": instance fn objectFieldOffset0(f: field) -> long => sn::unsafe_::object_field_offset0;
    "jdk/internal/misc/Unsafe": instance fn objectFieldOffset1(clazz: class, name: string) -> long => sn::unsafe_::object_field_offset1; // JDK 25
    "jdk/internal/misc/Unsafe": instance fn knownObjectFieldOffset0(clazz: class, name: string) -> long => sn::unsafe_::known_object_field_offset0; // JDK 26+
    "jdk/internal/misc/Unsafe": instance fn staticFieldOffset0(f: field) -> long => sn::unsafe_::static_field_offset0;
    "jdk/internal/misc/Unsafe": instance fn staticFieldBase0(f: field) -> object => sn::unsafe_::static_field_base0;
    "jdk/internal/misc/Unsafe": instance fn compareAndSetInt(obj: object, offset: long, expected: int, x: int) -> boolean => sn::unsafe_::compare_and_set_int;
    "jdk/internal/misc/Unsafe": instance fn compareAndSetReference(obj: object, offset: long, expected: object, x: object) -> boolean => sn::unsafe_::compare_and_set_reference;
    "jdk/internal/misc/Unsafe": instance fn compareAndSetLong(obj: object, offset: long, expected: long, x: long) -> boolean => sn::unsafe_::compare_and_set_long;
    "jdk/internal/misc/Unsafe": instance fn compareAndExchangeLong(obj: object, offset: long, expected: long, x: long) -> long => sn::unsafe_::compare_and_exchange_long;
    "jdk/internal/misc/Unsafe": instance fn compareAndExchangeInt(obj: object, offset: long, expected: int, x: int) -> int => sn::unsafe_::compare_and_exchange_int;
    "jdk/internal/misc/Unsafe": instance fn compareAndExchangeReference(obj: object, offset: long, expected: object, x: object) -> object => sn::unsafe_::compare_and_exchange_reference;
    "jdk/internal/misc/Unsafe": instance fn getReferenceVolatile(obj: object, offset: long) -> object => sn::unsafe_::get_reference_volatile;
    "jdk/internal/misc/Unsafe": instance fn getByte(obj: object, offset: long) -> byte => sn::unsafe_::get_byte;
    "jdk/internal/misc/Unsafe": instance fn getShort(obj: object, offset: long) -> short => sn::unsafe_::get_short;
    "jdk/internal/misc/Unsafe": instance fn getChar(obj: object, offset: long) -> char => sn::unsafe_::get_char;
    "jdk/internal/misc/Unsafe": instance fn getInt(obj: object, offset: long) -> int => sn::unsafe_::get_int;
    "jdk/internal/misc/Unsafe": instance fn getIntVolatile(obj: object, offset: long) -> int => sn::unsafe_::get_int_volatile;
    "jdk/internal/misc/Unsafe": instance fn getBoolean(obj: object, offset: long) -> boolean => sn::unsafe_::get_boolean;
    "jdk/internal/misc/Unsafe": instance fn getBooleanVolatile(obj: object, offset: long) -> boolean => sn::unsafe_::get_boolean_volatile;
    "jdk/internal/misc/Unsafe": instance fn getByteVolatile(obj: object, offset: long) -> byte => sn::unsafe_::get_byte_volatile;
    "jdk/internal/misc/Unsafe": instance fn getShortVolatile(obj: object, offset: long) -> short => sn::unsafe_::get_short_volatile;
    "jdk/internal/misc/Unsafe": instance fn getCharVolatile(obj: object, offset: long) -> char => sn::unsafe_::get_char_volatile;
    "jdk/internal/misc/Unsafe": instance fn getFloat(obj: object, offset: long) -> float => sn::unsafe_::get_float;
    "jdk/internal/misc/Unsafe": instance fn getFloatVolatile(obj: object, offset: long) -> float => sn::unsafe_::get_float_volatile;
    "jdk/internal/misc/Unsafe": instance fn getDouble(obj: object, offset: long) -> double => sn::unsafe_::get_double;
    "jdk/internal/misc/Unsafe": instance fn getDoubleVolatile(obj: object, offset: long) -> double => sn::unsafe_::get_double_volatile;
    "jdk/internal/misc/Unsafe": instance fn getLong(obj: object, offset: long) -> long => sn::unsafe_::get_long;
    "jdk/internal/misc/Unsafe": instance fn getLongVolatile(obj: object, offset: long) -> long => sn::unsafe_::get_long_volatile;
    "jdk/internal/misc/Unsafe": instance fn arrayIndexScale0(clazz: class) -> int => sn::unsafe_::array_index_scale0;
    "jdk/internal/misc/Unsafe": instance fn fullFence() -> void => sn::unsafe_::full_fence;
    "jdk/internal/misc/Unsafe": instance fn park(is_absolute: boolean, time: long) -> void => sn::unsafe_::park; // LockSupport.park
    "jdk/internal/misc/Unsafe": instance fn unpark(thread: object) -> void => sn::unsafe_::unpark; // LockSupport.unpark
    "jdk/internal/misc/Unsafe": instance fn getReference(obj: object, offset: long) -> object => sn::unsafe_::get_reference;
    "jdk/internal/misc/Unsafe": instance fn putReference(obj: object, offset: long, x: object) -> void => sn::unsafe_::put_reference;
    "jdk/internal/misc/Unsafe": instance fn putReferenceVolatile(obj: object, offset: long, x: object) -> void => sn::unsafe_::put_reference_volatile;
    "jdk/internal/misc/Unsafe": instance fn putChar(obj: object, offset: long, x: char) -> void => sn::unsafe_::put_char;
    "jdk/internal/misc/Unsafe": instance fn putByte(obj: object, offset: long, x: byte) -> void => sn::unsafe_::put_byte;
    "jdk/internal/misc/Unsafe": instance fn putShort(obj: object, offset: long, x: short) -> void => sn::unsafe_::put_short;
    "jdk/internal/misc/Unsafe": instance fn putInt(obj: object, offset: long, x: int) -> void => sn::unsafe_::put_int;
    "jdk/internal/misc/Unsafe": instance fn putIntVolatile(obj: object, offset: long, x: int) -> void => sn::unsafe_::put_int_volatile;
    "jdk/internal/misc/Unsafe": instance fn putLong(obj: object, offset: long, x: long) -> void => sn::unsafe_::put_long;
    "jdk/internal/misc/Unsafe": instance fn putLongVolatile(obj: object, offset: long, x: long) -> void => sn::unsafe_::put_long_volatile;
    "jdk/internal/misc/Unsafe": instance fn putBoolean(obj: object, offset: long, x: boolean) -> void => sn::unsafe_::put_boolean;
    "jdk/internal/misc/Unsafe": instance fn putBooleanVolatile(obj: object, offset: long, x: boolean) -> void => sn::unsafe_::put_boolean_volatile;
    "jdk/internal/misc/Unsafe": instance fn putByteVolatile(obj: object, offset: long, x: byte) -> void => sn::unsafe_::put_byte_volatile;
    "jdk/internal/misc/Unsafe": instance fn putShortVolatile(obj: object, offset: long, x: short) -> void => sn::unsafe_::put_short_volatile;
    "jdk/internal/misc/Unsafe": instance fn putCharVolatile(obj: object, offset: long, x: char) -> void => sn::unsafe_::put_char_volatile;
    "jdk/internal/misc/Unsafe": instance fn putFloat(obj: object, offset: long, x: float) -> void => sn::unsafe_::put_float;
    "jdk/internal/misc/Unsafe": instance fn putFloatVolatile(obj: object, offset: long, x: float) -> void => sn::unsafe_::put_float_volatile;
    "jdk/internal/misc/Unsafe": instance fn putDouble(obj: object, offset: long, x: double) -> void => sn::unsafe_::put_double;
    "jdk/internal/misc/Unsafe": instance fn putDoubleVolatile(obj: object, offset: long, x: double) -> void => sn::unsafe_::put_double_volatile;
    "jdk/internal/misc/Unsafe": instance fn compareAndExchangeByte(obj: object, offset: long, expected: byte, x: byte) -> byte => sn::unsafe_::compare_and_exchange_byte;
    "jdk/internal/misc/Unsafe": instance fn compareAndExchangeShort(obj: object, offset: long, expected: short, x: short) -> short => sn::unsafe_::compare_and_exchange_short;
    "jdk/internal/misc/Unsafe": instance fn ensureClassInitialized0(clazz: class) -> void => sn::unsafe_::ensure_class_initialized0;
    "jdk/internal/misc/Unsafe": instance fn shouldBeInitialized0(clazz: class) -> boolean => sn::unsafe_::should_be_initialized0;
    "jdk/internal/misc/Unsafe": instance fn copyMemory0(src: object, srcOffset: long, dest: object, destOffset: long, bytes: long) -> void => sn::unsafe_::copy_memory0;
    "jdk/internal/misc/Unsafe": instance fn copySwapMemory0(src: object, srcOffset: long, dest: object, destOffset: long, bytes: long, swap: long) -> void => sn::unsafe_::copy_swap_memory0;
    "jdk/internal/misc/Unsafe": instance fn setMemory0(obj: object, offset: long, bytes: long, value: byte) -> void => sn::unsafe_::set_memory0;
    "jdk/internal/misc/Unsafe": instance fn allocateMemory0(bytes: long) -> long => sn::unsafe_::allocate_memory0;
    "jdk/internal/misc/Unsafe": instance fn freeMemory0(address: long) -> void => sn::unsafe_::free_memory0;

    "jdk/internal/misc/VM": static fn initialize() -> void => sn::vm::initialize; // todo: implement me
    "jdk/internal/misc/VM": static fn getNanoTimeAdjustment(offset_in_seconds: long) -> long => sn::vm::get_nano_time_adjustment;

    "jdk/internal/perf/Perf": static fn registerNatives() -> void => sn::perf::register_natives; // todo: implement me
    "jdk/internal/perf/Perf": instance fn createLong(name: string, var: int, units: int, value: long) -> byte_buffer => sn::perf::create_long;
    "jdk/internal/perf/Perf": instance fn createByteArray(name: string, var: int, units: int, value: byte_array, mlen: int) -> byte_buffer => sn::perf::create_byte_array;

    "jdk/internal/reflect/ConstantPool": instance fn getUTF8At0(cp: object, index: int) -> string => sn::constant_pool::get_utf8_at0_with_oop; // JDK 25
    "jdk/internal/reflect/ConstantPool": instance fn getSize0(cp: object) -> int => sn::constant_pool::get_size0_with_oop; // JDK 25
    "jdk/internal/reflect/ConstantPool": instance fn getTagAt0(cp: object, index: int) -> byte => sn::constant_pool::get_tag_at0_with_oop; // JDK 25
    "jdk/internal/reflect/ConstantPool": instance fn getIntAt0(cp: object, index: int) -> int => sn::constant_pool::get_int_at0_with_oop; // JDK 25
    "jdk/internal/reflect/ConstantPool": instance fn getLongAt0(cp: object, index: int) -> long => sn::constant_pool::get_long_at0_with_oop; // JDK 25
    "jdk/internal/reflect/ConstantPool": instance fn getFloatAt0(cp: object, index: int) -> float => sn::constant_pool::get_float_at0_with_oop; // JDK 25
    "jdk/internal/reflect/ConstantPool": instance fn getDoubleAt0(cp: object, index: int) -> double => sn::constant_pool::get_double_at0_with_oop; // JDK 25
    "jdk/internal/reflect/ConstantPool": instance fn getUTF8At0(index: int) -> string => sn::constant_pool::get_utf8_at0; // JDK 26+
    "jdk/internal/reflect/ConstantPool": instance fn getSize0() -> int => sn::constant_pool::get_size0; // JDK 26+
    "jdk/internal/reflect/ConstantPool": instance fn getTagAt0(index: int) -> byte => sn::constant_pool::get_tag_at0; // JDK 26+
    "jdk/internal/reflect/ConstantPool": instance fn getIntAt0(index: int) -> int => sn::constant_pool::get_int_at0; // JDK 26+
    "jdk/internal/reflect/ConstantPool": instance fn getLongAt0(index: int) -> long => sn::constant_pool::get_long_at0; // JDK 26+
    "jdk/internal/reflect/ConstantPool": instance fn getFloatAt0(index: int) -> float => sn::constant_pool::get_float_at0; // JDK 26+
    "jdk/internal/reflect/ConstantPool": instance fn getDoubleAt0(index: int) -> double => sn::constant_pool::get_double_at0; // JDK 26+

    "jdk/internal/reflect/DirectConstructorHandleAccessor$NativeAccessor": static fn newInstance0(c: constructor, args: object_array) -> object => sn::method_handle_natives::native_accessor::new_instance0;
    "jdk/internal/reflect/DirectMethodHandleAccessor$NativeAccessor": static fn invoke0(m: method, obj: object, args: object_array) -> object => sn::method_handle_natives::native_accessor::invoke0;

    "jdk/internal/reflect/Reflection": static fn getCallerClass() -> class => sn::reflecton::get_caller_class;
    "jdk/internal/reflect/Reflection": static fn getClassAccessFlags(c: class) -> int => sn::reflecton::get_class_access_flags; // JDK 25
    "jdk/internal/reflect/Reflection": static fn areNestMates(current: class, member: class) -> boolean => sn::reflecton::are_nest_mates;

    "jdk/internal/util/SystemProps$Raw": static fn platformProperties() -> string_array => sn::system_props_raw::platform_properties;
    "jdk/internal/util/SystemProps$Raw": static fn vmProperties() -> string_array => sn::system_props_raw::vm_properties;

    "jdk/internal/vm/ContinuationSupport": static fn isSupported0() -> boolean => sn::continuation_support::is_supported0; // We do not support Loom continuations (yet)

    "sun/nio/ch/IOUtil": static fn initIDs() -> void => sn::io_util::init_ids; // todo: implement me
    "sun/nio/ch/IOUtil": static fn iovMax() -> int => sn::io_util::iov_max;
    "sun/nio/ch/IOUtil": static fn writevMax() -> long => sn::io_util::writev_max;
    "sun/nio/ch/UnixDomainSockets": static fn init() -> boolean => sn::net::unix_domain_sockets_supported;
    }

    #[cfg(unix)]
    {
    "java/io/UnixFileSystem": static fn initIDs() -> void => sn::file_system::init_ids; // this method is for caching `path` field from java/io/File for faster access in other native methods
    "java/io/UnixFileSystem": instance fn canonicalize0(name: string) -> string => sn::file_system::canonicalize0;
    "java/io/UnixFileSystem": instance fn createFileExclusively0(name: string) -> boolean => sn::file_system::create_file_exclusively0;
    "java/io/UnixFileSystem": instance fn getBooleanAttributes0(file: file) -> int => sn::file_system::get_boolean_attributes0;
    "java/io/UnixFileSystem": instance fn checkAccess0(file: file, mode: int) -> boolean => sn::file_system::check_access0;
    "java/io/UnixFileSystem": instance fn setPermission0(file: file, access: int, enable: boolean, owner_only: boolean) -> boolean => sn::file_system::unix::set_permission0;
    "java/io/UnixFileSystem": instance fn delete0(file: file) -> boolean => sn::file_system::delete0;
    "java/io/UnixFileSystem": instance fn list0(file: file) -> string_array => sn::file_system::list0;
    "java/io/UnixFileSystem": instance fn createDirectory0(file: file) -> boolean => sn::file_system::create_directory0;
    "java/io/UnixFileSystem": instance fn rename0(from: file, to: file) -> boolean => sn::file_system::unix::rename0;
    "java/io/UnixFileSystem": instance fn getNameMax0(name: string) -> long => sn::file_system::unix::get_name_max0;
    "java/io/UnixFileSystem": instance fn getLength0(file: file) -> long => sn::file_system::get_length0;
    "java/io/UnixFileSystem": instance fn getLastModifiedTime0(file: file) -> long => sn::file_system::get_last_modified_time0;
    "java/io/UnixFileSystem": instance fn setLastModifiedTime0(file: file, time: long) -> boolean => sn::file_system::unix::set_last_modified_time0;
    "java/io/UnixFileSystem": instance fn setReadOnly0(file: file) -> boolean => sn::file_system::unix::set_read_only0;
    "java/io/UnixFileSystem": instance fn getSpace0(file: file, space_type: int) -> long => sn::file_system::unix::get_space0;

    "java/lang/ProcessEnvironment": static fn environ() -> byte_array_array => sn::process_environment::environ;
    "jdk/internal/agent/FileSystemImpl": static fn isAccessUserOnly0(path: string) -> boolean => sn::management::runtime::is_access_user_only0;
    "java/lang/ProcessImpl": static fn init() -> void => sn::process_environment::init_process_impl;
    "java/lang/ProcessImpl": instance fn forkAndExec(mode: int, helper: byte_array, program: byte_array, arguments: byte_array, argument_count: int, environment: byte_array, variable_count: int, directory: byte_array, files: int_array, errors_to_output: boolean) -> int => sn::process_impl::fork_and_exec;
    "java/lang/ProcessHandleImpl": static fn waitForProcessExit0(id: long, reap: boolean) -> int => sn::process_handle::unix::wait_for_process_exit0;
    "java/lang/ProcessHandleImpl": static fn parent0(id: long, started: long) -> long => sn::process_handle::unix::parent0;
    "java/lang/ProcessHandleImpl": static fn destroy0(id: long, started: long, force: boolean) -> boolean => sn::process_handle::unix::destroy0;
    "java/lang/ProcessHandleImpl": static fn getProcessPids0(id: long, ids: long_array, parents: long_array, starts: long_array) -> int => sn::process_handle::unix::get_process_pids0;
    "java/lang/ProcessHandleImpl$Info": static fn initIDs() -> void => sn::process_handle::init;
    "java/lang/ProcessHandleImpl$Info": instance fn info0(id: long) -> void => sn::process_handle::unix::info0;
    }

    #[cfg(windows)]
    {
    "java/lang/ProcessEnvironment": static fn environmentBlock() -> string => sn::process_environment::environment_block;
    }

    #[cfg(windows)]
    {
    "java/io/WinNTFileSystem": static fn initIDs() -> void => sn::file_system::init_ids; // this method is for caching `path` field from java/io/File for faster access in other native methods
    "java/io/WinNTFileSystem": instance fn canonicalize0(name: string) -> string => sn::file_system::canonicalize0;
    "java/io/WinNTFileSystem": instance fn createFileExclusively0(name: string) -> boolean => sn::file_system::create_file_exclusively0;
    "java/io/WinNTFileSystem": instance fn getBooleanAttributes0(file: file) -> int => sn::file_system::get_boolean_attributes0;
    "java/io/WinNTFileSystem": instance fn checkAccess0(file: file, mode: int) -> boolean => sn::file_system::check_access0;
    "java/io/WinNTFileSystem": instance fn setPermission0(file: file, access: int, enable: boolean, owner_only: boolean) -> boolean => sn::file_system::winnt::set_permission0;
    "java/io/WinNTFileSystem": instance fn getFinalPath0(name: string) -> string => sn::file_system::winnt::get_final_path0; // JDK 25
    "java/io/WinNTFileSystem": instance fn delete0(file: file, allow_delete_readonly: boolean) -> boolean => sn::file_system::winnt::delete0;
    "java/io/WinNTFileSystem": instance fn list0(file: file) -> string_array => sn::file_system::list0;
    "java/io/WinNTFileSystem": instance fn createDirectory0(file: file) -> boolean => sn::file_system::create_directory0;
    "java/io/WinNTFileSystem": instance fn rename0(from: file, to: file) -> boolean => sn::file_system::winnt::rename0;
    "java/io/WinNTFileSystem": instance fn getNameMax0(name: string) -> int => sn::file_system::winnt::get_name_max0;
    "java/io/WinNTFileSystem": instance fn getLength0(file: file) -> long => sn::file_system::get_length0;
    "java/io/WinNTFileSystem": instance fn getLastModifiedTime0(file: file) -> long => sn::file_system::get_last_modified_time0;
    "java/io/WinNTFileSystem": instance fn setLastModifiedTime0(file: file, time: long) -> boolean => sn::file_system::winnt::set_last_modified_time0;
    "java/io/WinNTFileSystem": instance fn setReadOnly0(file: file) -> boolean => sn::file_system::winnt::set_read_only0;
    "java/io/WinNTFileSystem": instance fn getSpace0(file: file, space_type: int) -> long => sn::file_system::winnt::get_space0;
    }

    #[cfg(unix)]
    {
    "sun/nio/ch/UnixFileDispatcherImpl": static fn write0(fd: file_descriptor, address: long, len: int) -> int => sn::platform_file_dispatcher::unix::write0;
    "sun/nio/ch/UnixFileDispatcherImpl": static fn read0(fd: file_descriptor, address: long, len: int) -> int => sn::platform_file_dispatcher::unix::read0;
    "sun/nio/ch/UnixFileDispatcherImpl": static fn readv0(fd: file_descriptor, address: long, len: int) -> long => sn::platform_file_dispatcher::unix::readv0;
    "sun/nio/ch/UnixFileDispatcherImpl": static fn writev0(fd: file_descriptor, address: long, len: int) -> long => sn::platform_file_dispatcher::unix::writev0;
    "sun/nio/ch/UnixFileDispatcherImpl": static fn pread0(fd: file_descriptor, address: long, len: int, pos: long) -> int => sn::platform_file_dispatcher::unix::pread0;
    "sun/nio/ch/UnixFileDispatcherImpl": static fn size0(fd: file_descriptor) -> long => sn::platform_file_dispatcher::unix::size0;
    "sun/nio/ch/UnixFileDispatcherImpl": static fn allocationGranularity0() -> long => sn::platform_file_dispatcher::allocation_granularity0;
    "sun/nio/ch/UnixFileDispatcherImpl": static fn truncate0(fd: file_descriptor, size: long) -> int => sn::platform_file_dispatcher::unix::truncate0;
    "sun/nio/ch/UnixFileDispatcherImpl": static fn map0(fd: file_descriptor, prot: int, pos: long, len: long, is_sync: boolean) -> long => sn::platform_file_dispatcher::map0;
    "sun/nio/ch/UnixFileDispatcherImpl": static fn unmap0(address: long, length: long) -> int => sn::platform_file_dispatcher::unmap0;
    "sun/nio/ch/UnixFileDispatcherImpl": static fn isOther0(fd: file_descriptor) -> boolean => sn::platform_file_dispatcher::is_other0;
    "sun/nio/ch/UnixFileDispatcherImpl": static fn seek0(fd: file_descriptor, off: long) -> long => sn::platform_file_dispatcher::seek0;
    "sun/nio/ch/FileKey": static fn init(fd: file_descriptor, file_info: long_array) -> void => sn::platform_file_dispatcher::unix::init_file_key;
    "sun/nio/ch/UnixFileDispatcherImpl": static fn available0(fd: file_descriptor) -> int => sn::platform_file_dispatcher::unix::available0;
    "sun/nio/ch/UnixFileDispatcherImpl": static fn pwrite0(fd: file_descriptor, address: long, len: int, pos: long) -> int => sn::platform_file_dispatcher::unix::pwrite0;
    "sun/nio/ch/UnixFileDispatcherImpl": static fn force0(fd: file_descriptor, metadata: boolean) -> int => sn::platform_file_dispatcher::unix::force0;
    "sun/nio/ch/UnixFileDispatcherImpl": static fn lock0(fd: file_descriptor, blocking: boolean, pos: long, size: long, shared: boolean) -> int => sn::platform_file_dispatcher::unix::lock0;
    "sun/nio/ch/UnixFileDispatcherImpl": static fn release0(fd: file_descriptor, pos: long, size: long) -> void => sn::platform_file_dispatcher::unix::release0;
    "sun/nio/ch/UnixFileDispatcherImpl": static fn closeIntFD(fd: int) -> void => sn::net::dispatcher::close_int_fd;
    }

    #[cfg(windows)]
    {
    "sun/nio/ch/FileDispatcherImpl": static fn allocationGranularity0() -> long => sn::platform_file_dispatcher::allocation_granularity0;
    "sun/nio/ch/FileDispatcherImpl": static fn maxDirectTransferSize0() -> int => sn::platform_file_dispatcher::win::max_direct_transfer_size0; // Integer.MAX_VALUE - 1 is the maximum transfer size for TransmitFile()
    "sun/nio/ch/FileDispatcherImpl": static fn write0(fd: file_descriptor, address: long, len: int, append: boolean) -> int => sn::platform_file_dispatcher::win::write0;
    "sun/nio/ch/FileDispatcherImpl": static fn read0(fd: file_descriptor, address: long, len: int) -> int => sn::platform_file_dispatcher::win::read0;
    "sun/nio/ch/FileDispatcherImpl": static fn readv0(fd: file_descriptor, address: long, len: int) -> long => sn::platform_file_dispatcher::win::readv0;
    "sun/nio/ch/FileDispatcherImpl": static fn writev0(fd: file_descriptor, address: long, len: int, append: boolean) -> long => sn::platform_file_dispatcher::win::writev0;
    "sun/nio/ch/FileDispatcherImpl": static fn pread0(fd: file_descriptor, address: long, len: int, offset: long) -> int => sn::platform_file_dispatcher::win::pread0;
    "sun/nio/ch/FileDispatcherImpl": static fn size0(fd: file_descriptor) -> long => sn::platform_file_dispatcher::win::size0;
    "sun/nio/ch/FileDispatcherImpl": static fn truncate0(fd: file_descriptor, size: long) -> int => sn::platform_file_dispatcher::win::truncate0;
    "sun/nio/ch/FileDispatcherImpl": static fn map0(fd: file_descriptor, prot: int, pos: long, len: long, is_sync: boolean) -> long => sn::platform_file_dispatcher::map0;
    "sun/nio/ch/FileDispatcherImpl": static fn unmap0(address: long, length: long) -> int => sn::platform_file_dispatcher::unmap0;
    "sun/nio/ch/FileDispatcherImpl": static fn isOther0(fd: file_descriptor) -> boolean => sn::platform_file_dispatcher::is_other0;
    "sun/nio/ch/FileDispatcherImpl": static fn seek0(fd: file_descriptor, off: long) -> long => sn::platform_file_dispatcher::seek0;
    "sun/nio/ch/FileDispatcherImpl": static fn pwrite0(fd: file_descriptor, address: long, len: int, offset: long) -> int => sn::platform_file_dispatcher::win::pwrite0;
    "sun/nio/ch/FileDispatcherImpl": static fn force0(fd: file_descriptor, metadata: boolean) -> int => sn::platform_file_dispatcher::win::force0;
    "sun/nio/ch/FileDispatcherImpl": static fn available0(fd: file_descriptor) -> int => sn::platform_file_dispatcher::win::available0;
    "sun/nio/ch/FileDispatcherImpl": static fn lock0(fd: file_descriptor, blocking: boolean, pos: long, size: long, shared: boolean) -> int => sn::platform_file_dispatcher::win::lock0;
    "sun/nio/ch/FileDispatcherImpl": static fn release0(fd: file_descriptor, pos: long, size: long) -> void => sn::platform_file_dispatcher::win::release0;
    "sun/nio/ch/FileDispatcherImpl": static fn transferTo0(from: file_descriptor, position: long, count: long, to: file_descriptor, append: boolean) -> long => sn::platform_file_dispatcher::win::transfer_to0;
    "sun/nio/ch/FileKey": static fn init(fd: file_descriptor, info: int_array) -> void => sn::platform_file_dispatcher::win::init_file_key;
    "sun/nio/ch/FileDispatcherImpl": static fn duplicateHandle(handle: long) -> long => sn::platform_file_dispatcher::win::duplicate_handle;
    }

    #[cfg(unix)]
    {
    "sun/nio/fs/UnixNativeDispatcher": static fn getcwd() -> byte_array => sn::platform_native_dispatcher::unix::get_cwd;
    "sun/nio/fs/UnixNativeDispatcher": static fn rename0(from_ptr: long, to_ptr: long) -> void => sn::platform_native_dispatcher::unix::rename0;
    "sun/nio/fs/UnixNativeDispatcher": static fn link0(existing_ptr: long, new_ptr: long) -> void => sn::platform_native_dispatcher::unix::link0;
    "sun/nio/fs/UnixNativeDispatcher": static fn symlink0(target_ptr: long, link_ptr: long) -> void => sn::platform_native_dispatcher::unix::symlink0;
    "sun/nio/fs/UnixNativeDispatcher": static fn readlink0(path_ptr: long) -> byte_array => sn::platform_native_dispatcher::unix::readlink0;
    "sun/nio/fs/UnixNativeDispatcher": static fn opendir0(path_ptr: long) -> long => sn::platform_native_dispatcher::unix::opendir0;
    "sun/nio/fs/UnixNativeDispatcher": static fn fdopendir(dfd: int) -> long => sn::platform_native_dispatcher::unix::fdopendir;
    "sun/nio/fs/UnixNativeDispatcher": static fn readdir0(directory: long) -> byte_array => sn::platform_native_dispatcher::unix::readdir0;
    "sun/nio/fs/UnixNativeDispatcher": static fn closedir(directory: long) -> void => sn::platform_native_dispatcher::unix::closedir;
    "sun/nio/fs/UnixNativeDispatcher": static fn rewind(stream: long) -> void => sn::platform_native_dispatcher::unix::rewind;
    "sun/nio/fs/UnixNativeDispatcher": static fn init() -> int => sn::platform_native_dispatcher::unix::init;
    "sun/nio/fs/UnixNativeDispatcher": static fn open0(path_ptr: long, flags: int, mode: int) -> int => sn::platform_native_dispatcher::unix::open0;
    "sun/nio/fs/UnixNativeDispatcher": static fn access0(path_ptr: long, mode: int) -> int => sn::platform_native_dispatcher::unix::access0;
    "sun/nio/fs/UnixNativeDispatcher": static fn stat0(path_ptr: long, attrs: unix_file_attrs) -> int => sn::platform_native_dispatcher::unix_attributes::stat0;
    "sun/nio/fs/UnixNativeDispatcher": static fn lstat0(path_ptr: long, attrs: unix_file_attrs) -> void => sn::platform_native_dispatcher::unix_attributes::lstat0;
    "sun/nio/fs/UnixNativeDispatcher": static fn fstatat0(dfd: int, path_ptr: long, flag: int, attrs: unix_file_attrs) -> void => sn::platform_native_dispatcher::unix_attributes::fstatat0_throwing; // JDK 25
    "sun/nio/fs/UnixNativeDispatcher": static fn fstatat0(dfd: int, path_ptr: long, flag: int, attrs: unix_file_attrs) -> int => sn::platform_native_dispatcher::unix_attributes::fstatat0; // JDK 26+
    "sun/nio/fs/UnixNativeDispatcher": static fn mkdir0(path_ptr: long, mode: int) -> void => sn::platform_native_dispatcher::unix::mkdir0;
    "sun/nio/fs/UnixNativeDispatcher": static fn unlink0(path_ptr: long) -> void => sn::platform_native_dispatcher::unix::unlink0;
    "sun/nio/fs/UnixNativeDispatcher": static fn rmdir0(path_ptr: long) -> void => sn::platform_native_dispatcher::unix::rmdir0;
    "sun/nio/fs/UnixNativeDispatcher": static fn realpath0(path_ptr: long) -> byte_array => sn::platform_native_dispatcher::unix::realpath0;
    "sun/nio/fs/UnixNativeDispatcher": static fn strerror(errnum: int) -> byte_array => sn::platform_native_dispatcher::unix::strerror;
    "sun/nio/fs/UnixNativeDispatcher": static fn statvfs0(path_ptr: long, attrs: unix_file_store_attrs) -> void => sn::platform_native_dispatcher::unix::statvfs0;
    "sun/nio/fs/UnixNativeDispatcher": static fn openat0(dfd: int, path_ptr: long, flags: int, mode: int) -> int => sn::platform_native_dispatcher::unix::openat0;
    "sun/nio/fs/UnixNativeDispatcher": static fn dup(fd: int) -> int => sn::platform_native_dispatcher::unix::dup;
    "sun/nio/fs/UnixNativeDispatcher": static fn close0(fd: int) -> void => sn::platform_native_dispatcher::unix::close0;
    "sun/nio/fs/UnixNativeDispatcher": static fn read0(fd: int, address: long, count: int) -> int => sn::platform_native_dispatcher::unix::read0;
    "sun/nio/fs/UnixNativeDispatcher": static fn write0(fd: int, address: long, count: int) -> int => sn::platform_native_dispatcher::unix::write0;
    "sun/nio/fs/UnixNativeDispatcher": static fn getlinelen(stream: long) -> int => sn::platform_native_dispatcher::unix::getlinelen;
    "sun/nio/fs/UnixNativeDispatcher": static fn renameat0(from_dfd: int, from_ptr: long, to_dfd: int, to_ptr: long) -> void => sn::platform_native_dispatcher::unix::renameat0;
    "sun/nio/fs/UnixNativeDispatcher": static fn unlinkat0(dfd: int, path_ptr: long, flag: int) -> void => sn::platform_native_dispatcher::unix::unlinkat0;
    "sun/nio/fs/UnixNativeDispatcher": static fn mknod0(path_ptr: long, mode: int, dev: long) -> void => sn::platform_native_dispatcher::unix::mknod0;
    "sun/nio/fs/UnixNativeDispatcher": static fn fstat0(fd: int, attrs: unix_file_attrs) -> void => sn::platform_native_dispatcher::unix_attributes::fstat0;
    "sun/nio/fs/UnixNativeDispatcher": static fn chown0(path_ptr: long, uid: int, gid: int) -> void => sn::platform_native_dispatcher::unix_attributes::chown0;
    "sun/nio/fs/UnixNativeDispatcher": static fn lchown0(path_ptr: long, uid: int, gid: int) -> void => sn::platform_native_dispatcher::unix_attributes::lchown0;
    "sun/nio/fs/UnixNativeDispatcher": static fn fchown0(fd: int, uid: int, gid: int) -> void => sn::platform_native_dispatcher::unix_attributes::fchown0;
    "sun/nio/fs/UnixNativeDispatcher": static fn chmod0(path_ptr: long, mode: int) -> void => sn::platform_native_dispatcher::unix_attributes::chmod0;
    "sun/nio/fs/UnixNativeDispatcher": static fn fchmod0(fd: int, mode: int) -> void => sn::platform_native_dispatcher::unix_attributes::fchmod0;
    "sun/nio/fs/UnixNativeDispatcher": static fn fchmodat0(dfd: int, path_ptr: long, mode: int, flag: int) -> void => sn::platform_native_dispatcher::unix_attributes::fchmodat0;
    "sun/nio/fs/UnixNativeDispatcher": static fn fchmodatNoFollowSupported0() -> boolean => sn::platform_native_dispatcher::unix_attributes::fchmodat_no_follow_supported0; // JDK 25-26
    "sun/nio/fs/UnixNativeDispatcher": static fn futimens0(fd: int, access: long, modification: long) -> void => sn::platform_native_dispatcher::unix_attributes::futimens0;
    "sun/nio/fs/UnixNativeDispatcher": static fn utimensat0(dfd: int, path_ptr: long, access: long, modification: long, flags: int) -> void => sn::platform_native_dispatcher::unix_attributes::utimensat0;
    "sun/nio/fs/UnixNativeDispatcher": static fn getpwuid(uid: int) -> byte_array => sn::platform_native_dispatcher::unix_attributes::getpwuid;
    "sun/nio/fs/UnixNativeDispatcher": static fn getgrgid(gid: int) -> byte_array => sn::platform_native_dispatcher::unix_attributes::getgrgid;
    "sun/nio/fs/UnixNativeDispatcher": static fn getpwnam0(name_ptr: long) -> int => sn::platform_native_dispatcher::unix_attributes::getpwnam0;
    "sun/nio/fs/UnixNativeDispatcher": static fn getgrnam0(name_ptr: long) -> int => sn::platform_native_dispatcher::unix_attributes::getgrnam0;
    "sun/nio/fs/UnixNativeDispatcher": static fn fgetxattr0(fd: int, name_ptr: long, value: long, size: int) -> int => sn::platform_native_dispatcher::unix_attributes::fgetxattr0;
    "sun/nio/fs/UnixNativeDispatcher": static fn fsetxattr0(fd: int, name_ptr: long, value: long, size: int) -> void => sn::platform_native_dispatcher::unix_attributes::fsetxattr0;
    "sun/nio/fs/UnixNativeDispatcher": static fn fremovexattr0(fd: int, name_ptr: long) -> void => sn::platform_native_dispatcher::unix_attributes::fremovexattr0;
    "sun/nio/fs/UnixNativeDispatcher": static fn flistxattr(fd: int, list: long, size: int) -> int => sn::platform_native_dispatcher::unix_attributes::flistxattr;
    "sun/nio/fs/UnixFileSystem": static fn bufferedCopy0(dst: int, src: int, address: long, size: int, cancel: long) -> void => sn::platform_native_dispatcher::file_copy::buffered_copy0;
    }

    #[cfg(target_os = "macos")]
    {
    "sun/nio/fs/BsdNativeDispatcher": static fn initIDs() -> void => sn::platform_native_dispatcher::bsd::init_ids;
    "sun/nio/fs/BsdNativeDispatcher": static fn getfsstat() -> long => sn::platform_native_dispatcher::bsd::getfsstat;
    "sun/nio/fs/BsdNativeDispatcher": static fn fsstatEntry(iterator: long, entry: unix_mount_entry) -> int => sn::platform_native_dispatcher::bsd::fsstat_entry;
    "sun/nio/fs/BsdNativeDispatcher": static fn endfsstat(iterator: long) -> void => sn::platform_native_dispatcher::bsd::endfsstat;
    "sun/nio/fs/BsdNativeDispatcher": static fn getmntonname0(path_ptr: long) -> byte_array => sn::platform_native_dispatcher::bsd::getmntonname0;
    "sun/nio/fs/BsdNativeDispatcher": static fn clonefile0(src_ptr: long, dst_ptr: long, flags: int) -> int => sn::platform_native_dispatcher::bsd::clonefile0;
    "sun/nio/fs/BsdNativeDispatcher": static fn setattrlist0(path_ptr: long, attributes: int, modification: long, access: long, creation: long, options: long) -> void => sn::platform_native_dispatcher::bsd::setattrlist0;
    "sun/nio/fs/BsdNativeDispatcher": static fn fsetattrlist0(fd: int, attributes: int, modification: long, access: long, creation: long, options: long) -> void => sn::platform_native_dispatcher::bsd::fsetattrlist0;
    "sun/nio/fs/BsdFileSystem": static fn directCopy0(dst: int, src: int, cancel: long) -> int => sn::platform_native_dispatcher::file_copy::direct_copy0;
    "sun/nio/fs/MacOSXNativeDispatcher": static fn normalizepath(path: char_array, form: int) -> char_array => sn::platform_native_dispatcher::core_foundation::normalizepath; // JDK 25
    "sun/nio/fs/UTIFileTypeDetector": instance fn probe0(extension: string) -> string => sn::platform_native_dispatcher::core_foundation::probe0;
    }

    #[cfg(target_os = "linux")]
    {
    "sun/nio/fs/LinuxNativeDispatcher": static fn init() -> void => sn::platform_native_dispatcher::linux::init;
    "sun/nio/fs/LinuxNativeDispatcher": static fn setmntent0(path_ptr: long, mode_ptr: long) -> long => sn::platform_native_dispatcher::linux::setmntent0;
    "sun/nio/fs/LinuxNativeDispatcher": static fn getmntent0(stream: long, entry: unix_mount_entry, buffer: long, length: int) -> int => sn::platform_native_dispatcher::linux::getmntent0;
    "sun/nio/fs/LinuxNativeDispatcher": static fn endmntent(stream: long) -> void => sn::platform_native_dispatcher::linux::endmntent;
    "sun/nio/fs/LinuxNativeDispatcher": static fn posix_fadvise(fd: int, offset: long, length: long, advice: int) -> int => sn::platform_native_dispatcher::linux::posix_fadvise;
    "sun/nio/fs/LinuxNativeDispatcher": static fn directCopy0(dst: int, src: int, cancel: long) -> int => sn::platform_native_dispatcher::file_copy::direct_copy0;
    }

    #[cfg(windows)]
    {
    "sun/nio/fs/WindowsNativeDispatcher": static fn initIDs() -> void => sn::platform_native_dispatcher::win::init_ids; // JDK 25-26
    "sun/nio/fs/WindowsNativeDispatcher": static fn init() -> int => sn::platform_native_dispatcher::win::init; // JDK 27+
    "sun/nio/fs/WindowsNativeDispatcher": static fn CreateDirectory0(path_ptr: long, sd_ptr: long) -> void => sn::platform_native_dispatcher::win::create_directory0;
    "sun/nio/fs/WindowsNativeDispatcher": static fn GetFileAttributesEx0(name_ptr: long, output_ptr: long) -> void => sn::platform_native_dispatcher::win::get_file_attributes_ex0;
    "sun/nio/fs/WindowsNativeDispatcher": static fn GetFileInformationByHandle0(handle: long, output_ptr: long) -> void => sn::platform_native_dispatcher::win::get_file_information_by_handle0;
    "sun/nio/fs/WindowsNativeDispatcher": static fn MoveFileEx0(from_ptr: long, to_ptr: long, flags: int) -> void => sn::platform_native_dispatcher::win::move_file_ex0;
    "sun/nio/fs/WindowsNativeDispatcher": static fn CopyFileEx0(from_ptr: long, to_ptr: long, flags: int, cancel_ptr: long) -> void => sn::platform_native_dispatcher::win::copy_file_ex0;
    "sun/nio/fs/WindowsNativeDispatcher": static fn DeleteFile0(name_ptr: long) -> void => sn::platform_native_dispatcher::win::delete_file0;
    "sun/nio/fs/WindowsNativeDispatcher": static fn RemoveDirectory0(name_ptr: long) -> void => sn::platform_native_dispatcher::win::remove_directory0;
    "sun/nio/fs/WindowsNativeDispatcher": static fn CreateFile0(name_ptr: long, access: int, share: int, sd_ptr: long, creation_dsp: int, flags: int) -> long => sn::platform_native_dispatcher::win::create_file0;
    "sun/nio/fs/WindowsNativeDispatcher": static fn SetEndOfFile(handle_ptr: long) -> void => sn::platform_native_dispatcher::win::set_end_of_file;
    "sun/nio/fs/WindowsNativeDispatcher": static fn GetFileSecurity0(name_ptr: long, req_info: int, descr_ptr: long, length: int) -> int => sn::platform_native_dispatcher::win::get_file_security0;
    "sun/nio/fs/WindowsNativeDispatcher": static fn GetCurrentProcess() -> long => sn::platform_native_dispatcher::win::get_current_process;
    "sun/nio/fs/WindowsNativeDispatcher": static fn OpenProcessToken(proc_handle: long, access: int) -> long => sn::platform_native_dispatcher::win::open_process_token;
    "sun/nio/fs/WindowsNativeDispatcher": static fn GetCurrentThread() -> long => sn::platform_native_dispatcher::win::get_current_thread;
    "sun/nio/fs/WindowsNativeDispatcher": static fn OpenThreadToken(thread_handle: long, access: int, open_as_self: boolean) -> long => sn::platform_native_dispatcher::win::open_thread_token;
    "sun/nio/fs/WindowsNativeDispatcher": static fn DuplicateTokenEx(token_handle: long, access: int) -> long => sn::platform_native_dispatcher::win::duplicate_token_ex;
    "sun/nio/fs/WindowsNativeDispatcher": static fn AccessCheck(token: long, sd_ptr: long, mask: int, read: int, write: int, exec: int, all: int) -> boolean => sn::platform_native_dispatcher::win::access_check;
    "sun/nio/fs/WindowsNativeDispatcher": static fn CloseHandle(handle: long) -> void => sn::platform_native_dispatcher::win::close_handle;
    "sun/nio/fs/WindowsNativeDispatcher": static fn GetVolumePathName0(address_ptr: long) -> string => sn::platform_native_dispatcher::win::get_volume_path_name0;
    "sun/nio/fs/WindowsNativeDispatcher": static fn GetVolumeInformation0(address_ptr: long, info_ref: volume_info) -> void => sn::platform_native_dispatcher::win::get_volume_information0;
    "sun/nio/fs/WindowsNativeDispatcher": static fn GetLogicalDrives() -> int => sn::platform_native_dispatcher::win::get_logical_drives;
    "sun/nio/fs/WindowsNativeDispatcher": static fn GetDiskFreeSpaceEx0(address_ptr: long, space_ref: disk_free_space) -> void => sn::platform_native_dispatcher::win::get_disk_free_space_ex0;
    "sun/nio/fs/WindowsNativeDispatcher": static fn GetDiskFreeSpace0(address_ptr: long, space_ref: disk_free_space) -> void => sn::platform_native_dispatcher::win::get_disk_free_space0;
    "sun/nio/fs/WindowsNativeDispatcher": static fn GetDriveType0(address_handle: long) -> int => sn::platform_native_dispatcher::win::get_drive_type0;
    "sun/nio/fs/WindowsNativeDispatcher": static fn FormatMessage(error_code: int) -> string => sn::platform_native_dispatcher::win::format_message;
    "sun/nio/fs/WindowsNativeDispatcher": static fn GetFullPathName0(address_ptr: long) -> string => sn::platform_native_dispatcher::win::get_full_path_name0;
    "sun/nio/fs/WindowsNativeDispatcher": static fn FindFirstFile0(name_ptr: long, first_file: first_file) -> void => sn::platform_native_dispatcher::win::find_first_file0;
    "sun/nio/fs/WindowsNativeDispatcher": static fn FindNextFile0(handle: long, addr: long) -> string => sn::platform_native_dispatcher::win::find_next_file0;
    "sun/nio/fs/WindowsNativeDispatcher": static fn FindClose(handle: long) -> void => sn::platform_native_dispatcher::win::find_close;
    }

    #[cfg(unix)]
    {
    "sun/nio/ch/NativeThread": static fn current0() -> long => sn::native_thread::current0; // todo: implement this (by 0 we say that the platform can not signal native threads)
    "sun/nio/ch/NativeThread": static fn init() -> void => sn::native_thread::init;  // todo: implement me
    "sun/nio/ch/NativeThread": static fn supportPendingSignals0() -> boolean => sn::native_thread::support_pending_signals0;

    "sun/nio/ch/IOUtil": static fn fdVal(fd: file_descriptor) -> int => sn::io_util::unix::fd_val;
    "sun/nio/ch/IOUtil": static fn setfdVal(fd: file_descriptor, value: int) -> void => sn::io_util::unix::setfd_val;
    "sun/nio/ch/IOUtil": static fn configureBlocking(fd: file_descriptor, blocking: boolean) -> void => sn::io_util::unix::configure_blocking;
    "sun/nio/ch/IOUtil": static fn configureBlocking(fd: int, blocking: boolean) -> void => sn::io_util::unix::configure_blocking_by_number;
    "sun/nio/ch/IOUtil": static fn makePipe(blocking: boolean) -> long => sn::io_util::unix::make_pipe;
    "sun/nio/ch/IOUtil": static fn write1(fd: int, b: byte) -> int => sn::io_util::unix::write1;
    "sun/nio/ch/IOUtil": static fn drain(fd: int) -> boolean => sn::io_util::unix::drain;
    "sun/nio/ch/IOUtil": static fn drain1(fd: int) -> int => sn::io_util::unix::drain1;
    "sun/nio/ch/IOUtil": static fn fdLimit() -> int => sn::io_util::unix::fd_limit;

    "sun/nio/ch/Net": static fn initIDs() -> void => sn::net::unix::init_ids;
    "sun/nio/ch/Net": static fn isIPv6Available0() -> boolean => sn::net::unix::is_ipv6_available0;
    "sun/nio/ch/Net": static fn isReusePortAvailable0() -> boolean => sn::net::unix::is_reuse_port_available0;
    "sun/nio/ch/Net": static fn isExclusiveBindAvailable() -> int => sn::net::unix::is_exclusive_bind_available;
    "sun/nio/ch/Net": static fn shouldShutdownWriteBeforeClose0() -> boolean => sn::net::unix::should_shutdown_write_before_close0;
    "sun/nio/ch/Net": static fn shouldSetBothIPv4AndIPv6Options0() -> boolean => sn::net::unix::should_set_both_ipv4_and_ipv6_options0;
    "sun/nio/ch/Net": static fn canIPv6SocketJoinIPv4Group0() -> boolean => sn::net::unix::can_ipv6_socket_join_ipv4_group0;
    "sun/nio/ch/Net": static fn canJoin6WithIPv4Group0() -> boolean => sn::net::unix::can_join6_with_ipv4_group0;
    "sun/nio/ch/Net": static fn canUseIPv6OptionsWithIPv4LocalAddress0() -> boolean => sn::net::unix::can_use_ipv6_options_with_ipv4_local_address0;
    "sun/nio/ch/Net": static fn pollinValue() -> short => sn::net::unix::pollin_value;
    "sun/nio/ch/Net": static fn polloutValue() -> short => sn::net::unix::pollout_value;
    "sun/nio/ch/Net": static fn pollerrValue() -> short => sn::net::unix::pollerr_value;
    "sun/nio/ch/Net": static fn pollhupValue() -> short => sn::net::unix::pollhup_value;
    "sun/nio/ch/Net": static fn pollnvalValue() -> short => sn::net::unix::pollnval_value;
    "sun/nio/ch/Net": static fn pollconnValue() -> short => sn::net::unix::pollconn_value;
    "sun/nio/ch/Net": static fn socket0(prefer_ipv6: boolean, stream: boolean, reuse: boolean, fast_loopback: boolean) -> int => sn::net::unix::socket0;
    "sun/nio/ch/Net": static fn bind0(fd: file_descriptor, prefer_ipv6: boolean, use_exclusive_bind: boolean, address: inet_address, port: int) -> void => sn::net::unix::bind0;
    "sun/nio/ch/Net": static fn listen(fd: file_descriptor, backlog: int) -> void => sn::net::unix::listen;
    "sun/nio/ch/Net": static fn connect0(prefer_ipv6: boolean, fd: file_descriptor, address: inet_address, port: int) -> int => sn::net::unix::connect0;
    "sun/nio/ch/Net": static fn accept(fd: file_descriptor, new_fd: file_descriptor, addresses: inet_socket_address_array) -> int => sn::net::unix::accept;
    "sun/nio/ch/Net": static fn shutdown(fd: file_descriptor, how: int) -> void => sn::net::unix::shutdown;
    "sun/nio/ch/Net": static fn localPort(fd: file_descriptor) -> int => sn::net::unix::local_port;
    "sun/nio/ch/Net": static fn localInetAddress(fd: file_descriptor) -> inet_address => sn::net::unix::local_inet_address;
    "sun/nio/ch/Net": static fn remotePort(fd: file_descriptor) -> int => sn::net::unix::remote_port;
    "sun/nio/ch/Net": static fn remoteInetAddress(fd: file_descriptor) -> inet_address => sn::net::unix::remote_inet_address;
    "sun/nio/ch/Net": static fn getIntOption0(fd: file_descriptor, may_need_conversion: boolean, level: int, option: int) -> int => sn::net::unix::get_int_option0;
    "sun/nio/ch/Net": static fn setIntOption0(fd: file_descriptor, may_need_conversion: boolean, level: int, option: int, value: int, is_ipv6: boolean) -> void => sn::net::unix::set_int_option0;
    "sun/nio/ch/Net": static fn poll(fd: file_descriptor, events: int, timeout: long) -> int => sn::net::unix::poll;
    "sun/nio/ch/Net": static fn pollConnect(fd: file_descriptor, timeout: long) -> boolean => sn::net::unix::poll_connect;
    "sun/nio/ch/Net": static fn available(fd: file_descriptor) -> int => sn::net::unix::available;

    "sun/nio/ch/SocketDispatcher": static fn read0(fd: file_descriptor, address: long, len: int) -> int => sn::net::dispatcher::read0;
    "sun/nio/ch/SocketDispatcher": static fn readv0(fd: file_descriptor, address: long, len: int) -> long => sn::net::dispatcher::readv0;
    "sun/nio/ch/SocketDispatcher": static fn write0(fd: file_descriptor, address: long, len: int) -> int => sn::net::dispatcher::write0;
    "sun/nio/ch/SocketDispatcher": static fn writev0(fd: file_descriptor, address: long, len: int) -> long => sn::net::dispatcher::writev0;
    "sun/nio/ch/UnixDispatcher": static fn init() -> void => sn::net::dispatcher::init;
    "sun/nio/ch/UnixDispatcher": static fn close0(fd: file_descriptor) -> void => sn::net::dispatcher::close0;
    "sun/nio/ch/UnixDispatcher": static fn preClose0(fd: file_descriptor) -> void => sn::net::dispatcher::pre_close0;
    }

    #[cfg(target_os = "linux")]
    {
    "sun/nio/ch/FileDispatcherImpl": static fn init0() -> void => sn::platform_file_dispatcher::linux::init0;
    "jdk/net/LinuxSocketOptions": static fn keepAliveOptionsSupported0() -> boolean => sn::net::extended_option_supported0;
    "jdk/net/LinuxSocketOptions": static fn quickAckSupported0() -> boolean => sn::net::extended_option_supported0;
    "jdk/net/LinuxSocketOptions": static fn incomingNapiIdSupported0() -> boolean => sn::net::extended_option_supported0;
    "sun/nio/ch/EPoll": static fn eventSize() -> int => sn::net::epoll::event_size;
    "sun/nio/ch/EPoll": static fn eventsOffset() -> int => sn::net::epoll::events_offset;
    "sun/nio/ch/EPoll": static fn dataOffset() -> int => sn::net::epoll::data_offset;
    "sun/nio/ch/EPoll": static fn create() -> int => sn::net::epoll::create;
    "sun/nio/ch/EPoll": static fn ctl(epoll: int, opcode: int, fd: int, events: int) -> int => sn::net::epoll::ctl;
    "sun/nio/ch/EPoll": static fn wait(epoll: int, address: long, max_events: int, timeout: int) -> int => sn::net::epoll::wait;
    "sun/nio/ch/EventFD": static fn eventfd0() -> int => sn::net::epoll::eventfd0;
    "sun/nio/ch/EventFD": static fn set0(fd: int) -> int => sn::net::epoll::set0;
    }

    #[cfg(target_os = "macos")]
    {
    "sun/nio/ch/FileDispatcherImpl": static fn force0(fd: file_descriptor, metadata: boolean) -> int => sn::platform_file_dispatcher::unix::force0;
    "jdk/net/MacOSXSocketOptions": static fn keepAliveOptionsSupported0() -> boolean => sn::net::extended_option_supported0;
    "jdk/net/MacOSXSocketOptions": static fn ipDontFragmentSupported0() -> boolean => sn::net::extended_option_supported0;
    "sun/nio/ch/KQueue": static fn keventSize() -> int => sn::net::kqueue::kevent_size;
    "sun/nio/ch/KQueue": static fn identOffset() -> int => sn::net::kqueue::ident_offset;
    "sun/nio/ch/KQueue": static fn filterOffset() -> int => sn::net::kqueue::filter_offset;
    "sun/nio/ch/KQueue": static fn flagsOffset() -> int => sn::net::kqueue::flags_offset;
    "sun/nio/ch/KQueue": static fn create() -> int => sn::net::kqueue::create;
    "sun/nio/ch/KQueue": static fn register(queue: int, fd: int, filter: int, flags: int) -> int => sn::net::kqueue::register;
    "sun/nio/ch/KQueue": static fn poll(queue: int, address: long, max_events: int, timeout: long) -> int => sn::net::kqueue::poll;
    }

    {
    "sun/management/VMManagementImpl": static fn getVersion0() -> string => sn::management::runtime::get_version0;
    "sun/management/VMManagementImpl": static fn initOptionalSupportFields() -> void => sn::management::runtime::init_optional_support_fields;
    "sun/management/VMManagementImpl": instance fn isThreadContentionMonitoringEnabled() -> boolean => sn::management::threads::is_thread_contention_monitoring_enabled;
    "sun/management/VMManagementImpl": instance fn isThreadCpuTimeEnabled() -> boolean => sn::management::threads::is_thread_cpu_time_enabled;
    "sun/management/VMManagementImpl": instance fn isThreadAllocatedMemoryEnabled() -> boolean => sn::management::runtime::never_on;
    "sun/management/VMManagementImpl": instance fn endAOTRecording() -> boolean => sn::management::runtime::never_on;
    "sun/management/VMManagementImpl": instance fn getTotalClassCount() -> long => sn::management::runtime::get_total_class_count;
    "sun/management/VMManagementImpl": instance fn getUnloadedClassCount() -> long => sn::management::runtime::get_unloaded_class_count;
    "sun/management/VMManagementImpl": instance fn getVerboseClass() -> boolean => sn::management::runtime::get_verbose_class;
    "sun/management/VMManagementImpl": instance fn getVerboseGC() -> boolean => sn::management::runtime::get_verbose_gc;
    "sun/management/VMManagementImpl": instance fn getTotalGcCpuTime() -> long => sn::management::runtime::get_total_gc_cpu_time;
    "sun/management/VMManagementImpl": instance fn getTotalCompileTime() -> long => sn::management::runtime::get_total_compile_time;
    "sun/management/VMManagementImpl": instance fn getProcessId() -> int => sn::management::runtime::get_process_id;
    "sun/management/VMManagementImpl": instance fn getVmArguments0() -> string_array => sn::management::runtime::get_vm_arguments0;
    "sun/management/VMManagementImpl": instance fn getStartupTime() -> long => sn::management::runtime::get_startup_time;
    "sun/management/VMManagementImpl": instance fn getUptime0() -> long => sn::management::runtime::get_uptime0;
    "sun/management/VMManagementImpl": instance fn getAvailableProcessors() -> int => sn::runtime::available_processors;
    "sun/management/VMManagementImpl": instance fn getTotalThreadCount() -> long => sn::management::threads::get_total_thread_count;
    "sun/management/VMManagementImpl": instance fn getLiveThreadCount() -> int => sn::management::threads::get_live_thread_count;
    "sun/management/VMManagementImpl": instance fn getPeakThreadCount() -> int => sn::management::threads::get_peak_thread_count;
    "sun/management/VMManagementImpl": instance fn getDaemonThreadCount() -> int => sn::management::threads::get_daemon_thread_count;
    "sun/management/ThreadImpl": static fn getThreads() -> thread_array => sn::management::threads::get_threads;
    "sun/management/ThreadImpl": static fn getThreadInfo1(ids: long_array, max_depth: int, infos: thread_info_array) -> void => sn::management::threads::get_thread_info1;
    "sun/management/ThreadImpl": static fn dumpThreads0(ids: long_array, monitors: boolean, synchronizers: boolean, max_depth: int) -> thread_info_array => sn::management::threads::dump_threads0;
    "sun/management/ThreadImpl": static fn getThreadTotalCpuTime0(id: long) -> long => sn::management::threads::get_thread_total_cpu_time0;
    "sun/management/ThreadImpl": static fn getThreadTotalCpuTime1(ids: long_array, times: long_array) -> void => sn::management::threads::get_thread_total_cpu_time1;
    "sun/management/ThreadImpl": static fn getThreadUserCpuTime0(id: long) -> long => sn::management::threads::get_thread_user_cpu_time0;
    "sun/management/ThreadImpl": static fn getThreadUserCpuTime1(ids: long_array, times: long_array) -> void => sn::management::threads::get_thread_user_cpu_time1;
    "sun/management/ThreadImpl": static fn setThreadCpuTimeEnabled0(enabled: boolean) -> void => sn::management::threads::set_thread_cpu_time_enabled0;
    "sun/management/ThreadImpl": static fn setThreadContentionMonitoringEnabled0(enabled: boolean) -> void => sn::management::threads::set_thread_contention_monitoring_enabled0;
    "sun/management/ThreadImpl": static fn resetContentionTimes0(id: long) -> void => sn::management::threads::reset_contention_times0;
    "sun/management/ThreadImpl": static fn resetPeakThreadCount0() -> void => sn::management::threads::reset_peak_thread_count0;
    "sun/management/ThreadImpl": static fn findMonitorDeadlockedThreads0() -> thread_array => sn::management::threads::find_monitor_deadlocked_threads0;
    "sun/management/ThreadImpl": static fn findDeadlockedThreads0() -> thread_array => sn::management::threads::find_deadlocked_threads0;
    "com/sun/management/internal/HotSpotDiagnostic": instance fn dumpHeap0(path: string, live: boolean) -> void => sn::management::diagnostics::dump_heap0;
    "com/sun/management/internal/DiagnosticCommandImpl": instance fn setNotificationEnabled(enabled: boolean) -> void => sn::management::diagnostics::set_notification_enabled;
    "com/sun/management/internal/DiagnosticCommandImpl": instance fn getDiagnosticCommands() -> string_array => sn::management::diagnostics::get_diagnostic_commands;
    "com/sun/management/internal/DiagnosticCommandImpl": instance fn getDiagnosticCommandInfo(commands: string_array) -> diagnostic_command_info_array => sn::management::diagnostics::get_diagnostic_command_info;
    "com/sun/management/internal/DiagnosticCommandImpl": instance fn executeDiagnosticCommand(command: string) -> string => sn::management::diagnostics::execute_diagnostic_command;
    "com/sun/management/internal/Flag": static fn initialize() -> void => sn::management::options::initialize;
    "com/sun/management/internal/Flag": static fn getInternalFlagCount() -> int => sn::management::options::get_internal_flag_count;
    "com/sun/management/internal/Flag": static fn getAllFlagNames() -> string_array => sn::management::options::get_all_flag_names;
    "com/sun/management/internal/Flag": static fn getFlags(names: string_array, flags: flag_array, count: int) -> int => sn::management::options::get_flags;
    "sun/management/ClassLoadingImpl": static fn setVerboseClass(verbose: boolean) -> void => sn::management::runtime::set_verbose_class;
    "sun/management/MemoryImpl": static fn getMemoryPools0() -> memory_pool_array => sn::management::memory::get_memory_pools0;
    "sun/management/MemoryImpl": static fn getMemoryManagers0() -> memory_manager_array => sn::management::memory::get_memory_managers0;
    "sun/management/MemoryImpl": instance fn getMemoryUsage0(heap: boolean) -> memory_usage => sn::management::memory::get_memory_usage0;
    "sun/management/MemoryImpl": instance fn setVerboseGC(verbose: boolean) -> void => sn::management::memory::set_verbose_gc;
    "sun/management/MemoryManagerImpl": instance fn getMemoryPools0() -> memory_pool_array => sn::management::memory::pools_of_a_manager;
    "sun/management/MemoryPoolImpl": instance fn getMemoryManagers0() -> memory_manager_array => sn::management::memory::managers_of_a_pool;
    "sun/management/MemoryPoolImpl": instance fn getUsage0() -> memory_usage => sn::management::memory::get_usage0;
    "sun/management/MemoryPoolImpl": instance fn getPeakUsage0() -> memory_usage => sn::management::memory::get_peak_usage0;
    "sun/management/MemoryPoolImpl": instance fn getCollectionUsage0() -> memory_usage => sn::management::memory::get_collection_usage0;
    "sun/management/MemoryPoolImpl": instance fn resetPeakUsage0() -> void => sn::management::memory::reset_peak_usage0;
    "sun/management/GarbageCollectorImpl": instance fn getCollectionCount() -> long => sn::management::memory::get_collection_count;
    "sun/management/GarbageCollectorImpl": instance fn getCollectionTime() -> long => sn::management::memory::get_collection_time;
    "com/sun/management/internal/GarbageCollectorExtImpl": instance fn setNotificationEnabled(collector: garbage_collector_ext, enabled: boolean) -> void => sn::management::memory::set_notification_enabled;
    "com/sun/management/internal/GcInfoBuilder": instance fn getNumGcExtAttributes(collector: garbage_collector) -> int => sn::management::memory::get_num_gc_ext_attributes;
    "com/sun/management/internal/GcInfoBuilder": instance fn fillGcAttributeInfo(collector: garbage_collector, count: int, names: string_array, types: char_array, descriptions: string_array) -> void => sn::management::memory::fill_gc_attribute_info;
    "com/sun/management/internal/GcInfoBuilder": instance fn getLastGcInfo0(collector: garbage_collector, count: int, attributes: object_array, types: char_array, before: memory_usage_array, after: memory_usage_array) -> gc_info => sn::management::memory::get_last_gc_info0;
    "com/sun/management/internal/OperatingSystemImpl": static fn initialize0() -> void => sn::management::operating_system::initialize0;
    "com/sun/management/internal/OperatingSystemImpl": instance fn getTotalMemorySize0() -> long => sn::management::operating_system::get_total_memory_size0;
    "com/sun/management/internal/OperatingSystemImpl": instance fn getFreeMemorySize0() -> long => sn::management::operating_system::get_free_memory_size0;
    "com/sun/management/internal/OperatingSystemImpl": instance fn getTotalSwapSpaceSize0() -> long => sn::management::operating_system::get_total_swap_space_size0;
    "com/sun/management/internal/OperatingSystemImpl": instance fn getFreeSwapSpaceSize0() -> long => sn::management::operating_system::get_free_swap_space_size0;
    "com/sun/management/internal/OperatingSystemImpl": instance fn getCommittedVirtualMemorySize0() -> long => sn::management::operating_system::get_committed_virtual_memory_size0;
    "com/sun/management/internal/OperatingSystemImpl": instance fn getProcessCpuTime0() -> long => sn::management::operating_system::get_process_cpu_time0;
    "com/sun/management/internal/OperatingSystemImpl": instance fn getProcessCpuLoad0() -> double => sn::management::operating_system::get_process_cpu_load0;
    "com/sun/management/internal/OperatingSystemImpl": instance fn getCpuLoad0() -> double => sn::management::operating_system::get_cpu_load0;
    "jdk/internal/misc/Unsafe": instance fn getLoadAverage0(averages: double_array, count: int) -> int => sn::management::operating_system::get_load_average0;
    }

    #[cfg(unix)]
    {
    "com/sun/management/internal/OperatingSystemImpl": instance fn getOpenFileDescriptorCount0() -> long => sn::management::operating_system::get_open_file_descriptor_count0;
    "com/sun/management/internal/OperatingSystemImpl": instance fn getMaxFileDescriptorCount0() -> long => sn::management::operating_system::get_max_file_descriptor_count0;
    }

    #[cfg(target_os = "linux")]
    {
    "jdk/internal/platform/CgroupMetrics": static fn isUseContainerSupport() -> boolean => sn::management::operating_system::is_use_container_support;
    }

    #[cfg(windows)]
    {
    "sun/nio/ch/Net": static fn initIDs() -> void => sn::net::windows::init_ids;
    "sun/nio/ch/Net": static fn isIPv6Available0() -> boolean => sn::net::windows::is_ipv6_available0;
    "sun/nio/ch/Net": static fn isReusePortAvailable0() -> boolean => sn::net::windows::is_reuse_port_available0;
    "sun/nio/ch/Net": static fn isExclusiveBindAvailable() -> int => sn::net::windows::is_exclusive_bind_available;
    "sun/nio/ch/Net": static fn shouldShutdownWriteBeforeClose0() -> boolean => sn::net::windows::should_shutdown_write_before_close0;
    "sun/nio/ch/Net": static fn shouldSetBothIPv4AndIPv6Options0() -> boolean => sn::net::windows::should_set_both_ipv4_and_ipv6_options0;
    "sun/nio/ch/Net": static fn canIPv6SocketJoinIPv4Group0() -> boolean => sn::net::windows::can_ipv6_socket_join_ipv4_group0;
    "sun/nio/ch/Net": static fn canJoin6WithIPv4Group0() -> boolean => sn::net::windows::can_join6_with_ipv4_group0;
    "sun/nio/ch/Net": static fn canUseIPv6OptionsWithIPv4LocalAddress0() -> boolean => sn::net::windows::can_use_ipv6_options_with_ipv4_local_address0;
    "sun/nio/ch/Net": static fn pollinValue() -> short => sn::net::windows::pollin_value;
    "sun/nio/ch/Net": static fn polloutValue() -> short => sn::net::windows::pollout_value;
    "sun/nio/ch/Net": static fn pollerrValue() -> short => sn::net::windows::pollerr_value;
    "sun/nio/ch/Net": static fn pollhupValue() -> short => sn::net::windows::pollhup_value;
    "sun/nio/ch/Net": static fn pollnvalValue() -> short => sn::net::windows::pollnval_value;
    "sun/nio/ch/Net": static fn pollconnValue() -> short => sn::net::windows::pollconn_value;
    "sun/nio/ch/Net": static fn socket0(prefer_ipv6: boolean, stream: boolean, reuse: boolean, fast_loopback: boolean) -> int => sn::net::windows::socket0;
    "sun/nio/ch/Net": static fn bind0(fd: file_descriptor, prefer_ipv6: boolean, use_exclusive_bind: boolean, address: inet_address, port: int) -> void => sn::net::windows::bind0;
    "sun/nio/ch/Net": static fn listen(fd: file_descriptor, backlog: int) -> void => sn::net::windows::listen;
    "sun/nio/ch/Net": static fn connect0(prefer_ipv6: boolean, fd: file_descriptor, address: inet_address, port: int) -> int => sn::net::windows::connect0;
    "sun/nio/ch/Net": static fn accept(fd: file_descriptor, new_fd: file_descriptor, addresses: inet_socket_address_array) -> int => sn::net::windows::accept;
    "sun/nio/ch/Net": static fn shutdown(fd: file_descriptor, how: int) -> void => sn::net::windows::shutdown;
    "sun/nio/ch/Net": static fn localPort(fd: file_descriptor) -> int => sn::net::windows::local_port;
    "sun/nio/ch/Net": static fn localInetAddress(fd: file_descriptor) -> inet_address => sn::net::windows::local_inet_address;
    "sun/nio/ch/Net": static fn remotePort(fd: file_descriptor) -> int => sn::net::windows::remote_port;
    "sun/nio/ch/Net": static fn remoteInetAddress(fd: file_descriptor) -> inet_address => sn::net::windows::remote_inet_address;
    "sun/nio/ch/Net": static fn getIntOption0(fd: file_descriptor, may_need_conversion: boolean, level: int, option: int) -> int => sn::net::windows::get_int_option0;
    "sun/nio/ch/Net": static fn setIntOption0(fd: file_descriptor, may_need_conversion: boolean, level: int, option: int, value: int, is_ipv6: boolean) -> void => sn::net::windows::set_int_option0;
    "sun/nio/ch/Net": static fn poll(fd: file_descriptor, events: int, timeout: long) -> int => sn::net::windows::poll;
    "sun/nio/ch/Net": static fn pollConnect(fd: file_descriptor, timeout: long) -> boolean => sn::net::windows::poll_connect;
    "sun/nio/ch/Net": static fn available(fd: file_descriptor) -> int => sn::net::windows::available;
    "sun/nio/ch/Net": static fn sendOOB(fd: file_descriptor, data: byte) -> int => sn::net::windows::send_oob;
    "sun/nio/ch/Net": static fn discardOOB(fd: file_descriptor) -> boolean => sn::net::windows::discard_oob;

    "sun/nio/ch/IOUtil": static fn fdVal(fd: file_descriptor) -> int => sn::net::windows::fd_val;
    "sun/nio/ch/IOUtil": static fn setfdVal(fd: file_descriptor, value: int) -> void => sn::net::windows::setfd_val;
    "sun/nio/ch/IOUtil": static fn configureBlocking(fd: file_descriptor, blocking: boolean) -> void => sn::net::windows::configure_blocking;
    "sun/nio/ch/IOUtil": static fn configureBlocking(fd: int, blocking: boolean) -> void => sn::net::windows::configure_blocking_by_number;
    "sun/nio/ch/IOUtil": static fn write1(fd: int, b: byte) -> int => sn::net::windows::write1;
    "sun/nio/ch/IOUtil": static fn drain(fd: int) -> boolean => sn::net::windows::drain;

    "sun/nio/ch/SocketDispatcher": static fn read0(fd: file_descriptor, address: long, len: int) -> int => sn::net::windows::read0;
    "sun/nio/ch/SocketDispatcher": static fn readv0(fd: file_descriptor, address: long, len: int) -> long => sn::net::windows::readv0;
    "sun/nio/ch/SocketDispatcher": static fn write0(fd: file_descriptor, address: long, len: int) -> int => sn::net::windows::write0;
    "sun/nio/ch/SocketDispatcher": static fn writev0(fd: file_descriptor, address: long, len: int) -> long => sn::net::windows::writev0;
    "sun/nio/ch/SocketDispatcher": static fn close0(fd: int) -> void => sn::net::windows::close0;

    "sun/nio/ch/WEPoll": static fn eventSize() -> int => sn::net::wepoll::event_size;
    "sun/nio/ch/WEPoll": static fn eventsOffset() -> int => sn::net::wepoll::events_offset;
    "sun/nio/ch/WEPoll": static fn dataOffset() -> int => sn::net::wepoll::data_offset;
    "sun/nio/ch/WEPoll": static fn create() -> long => sn::net::wepoll::create;
    "sun/nio/ch/WEPoll": static fn ctl(epoll: long, opcode: int, socket: long, events: int) -> int => sn::net::wepoll::ctl;
    "sun/nio/ch/WEPoll": static fn wait(epoll: long, address: long, max_events: int, timeout: int) -> int => sn::net::wepoll::wait;
    "sun/nio/ch/WEPoll": static fn close(epoll: long) -> void => sn::net::wepoll::close;
    "jdk/net/WindowsSocketOptions": static fn keepAliveOptionsSupported0() -> boolean => sn::net::extended_option_supported0;
    "sun/io/Win32ErrorMode": static fn setErrorMode(mode: long) -> long => sn::win32_error_mode::set_error_mode;
    "sun/security/provider/NativeSeedGenerator": static fn nativeGenerateSeed(bytes: byte_array) -> boolean => sn::native_seed_generator::native_generate_seed;
    }
}

fn build_descriptor(params: &[&str], ret: &str) -> String {
    format!("({}){}", params.concat(), ret)
}

/// Keys by `class:method:descriptor` rather than the JNI long C-name: the latter omits the return
/// type, so it can't tell apart overloads that differ only in it (e.g. `fstatat0` returning `void`
/// in JDK 25 but `int` in JDK 26).
fn add_to_table(
    table: &mut HashMap<String, BuiltinNative>,
    class_name: &str,
    method_name: &str,
    descriptor: &str,
    native: BuiltinNative,
) {
    let key = format!("{class_name}:{method_name}:{descriptor}");
    let previous = table.insert(key, native);
    assert!(
        previous.is_none(),
        "built-in native {class_name}.{method_name}:{descriptor} is registered twice"
    );
}

/// Looks up a built-in native by its `class:method:descriptor` signature.
pub(super) fn find_builtin_native(method_signature: &str) -> Option<BuiltinNative> {
    BUILTIN_NATIVE_TABLE.get(method_signature).copied()
}

/// Built-in natives that only some of the supported JDK releases declare (added, removed, turned
/// into plain Java, or with a changed signature). Every variant is registered, so whichever one the
/// running JDK declares resolves; the others are simply never looked up.
const RELEASE_SPECIFIC_NATIVES: &[(&str, &str)] = &[
    ("java/io/WinNTFileSystem", "getFinalPath0"),
    ("java/lang/Class", "forName0"),
    ("java/lang/Class", "getClassAccessFlagsRaw0"),
    ("java/lang/Thread", "getStackTrace0"),
    ("java/lang/ref/Reference", "get0"),
    ("jdk/internal/misc/Unsafe", "objectFieldOffset1"),
    ("jdk/internal/misc/Unsafe", "knownObjectFieldOffset0"),
    ("jdk/internal/reflect/ConstantPool", "getUTF8At0"),
    ("jdk/internal/reflect/ConstantPool", "getSize0"),
    ("jdk/internal/reflect/ConstantPool", "getTagAt0"),
    ("jdk/internal/reflect/ConstantPool", "getIntAt0"),
    ("jdk/internal/reflect/ConstantPool", "getLongAt0"),
    ("jdk/internal/reflect/ConstantPool", "getFloatAt0"),
    ("jdk/internal/reflect/ConstantPool", "getDoubleAt0"),
    ("jdk/internal/reflect/Reflection", "getClassAccessFlags"),
    ("sun/management/VMManagementImpl", "endAOTRecording"),
    ("sun/management/VMManagementImpl", "getTotalGcCpuTime"),
    ("sun/nio/ch/IOUtil", "configureBlocking"),
    ("sun/nio/fs/MacOSXNativeDispatcher", "normalizepath"),
    (
        "sun/nio/fs/UnixNativeDispatcher",
        "fchmodatNoFollowSupported0",
    ),
    ("sun/nio/fs/UnixNativeDispatcher", "fstatat0"),
    ("sun/nio/fs/WindowsNativeDispatcher", "initIDs"),
    ("sun/nio/fs/WindowsNativeDispatcher", "init"),
];

/// JDK methods written in Java that the VM runs as built-in natives instead, as HotSpot runs an
/// intrinsic, because their Java code assumes a memory layout this VM does not have. A class loads
/// them as `native`, so a call dispatches to the built-in native of the same signature.
const INTRINSICS: &[(&str, &str)] = &[
    (
        "jdk/internal/misc/Unsafe",
        "compareAndExchangeByte:(Ljava/lang/Object;JBB)B",
    ),
    (
        "jdk/internal/misc/Unsafe",
        "compareAndExchangeShort:(Ljava/lang/Object;JSS)S",
    ),
];

/// Whether the method `name_signature` of `class_name` is one of the [`INTRINSICS`].
pub(crate) fn is_intrinsic(class_name: &str, name_signature: &str) -> bool {
    INTRINSICS.contains(&(class_name, name_signature))
}

/// Verifies that every built-in native declared in [`builtin_natives!`] matches a
/// real, `native` method of its JDK class, with the exact declared descriptor, static or not as
/// it is declared, and that the class is the one that declares the method, by which a call finds it.
///
/// The `builtin_natives!` macro only guarantees the *descriptor tokens* and the
/// Rust *impl* signature agree with each other; it cannot know the real Java
/// method contract, which lives in JDK bytecode. So editing the tokens and the
/// impl together (e.g. `len: int`/`i32` -> `len: float`/`f32`) stays
/// self-consistent and compiles, yet no longer matches `CRC32.updateBytes0`.
///
/// This runs against loaded JDK classes and turns such a mistake into a clear,
/// deterministic error instead of a silent resolution failure at first use.
///
/// Natives listed in [`RELEASE_SPECIFIC_NATIVES`] may be absent, or not native, in the running JDK.
pub(crate) fn validate_builtin_natives() -> Result<()> {
    for (class_name, method_name, descriptor, is_static) in BUILTIN_SPECS.iter() {
        let signature = format!("{method_name}:{descriptor}");
        let release_specific = RELEASE_SPECIFIC_NATIVES.contains(&(*class_name, *method_name));
        let method = match lookup_method(class_name, &signature) {
            // the running JDK may not have the class at all
            Err(_) if release_specific => continue,
            method => method?,
        };
        match method {
            // A call finds a native by the class that declares the method, whatever class the
            // call names: one listed under a class below that would never be found.
            Some(method) if method.is_native() && method.class_name() != *class_name => {
                return Err(Error::new_native(&format!(
                    "Built-in native '{class_name}.{signature}' is a method of the JDK class \
                     '{}', and is to be listed under that",
                    method.class_name()
                )));
            }
            // The receiver of an instance method is the first of the arguments, and a static
            // method has none: a wrong word here would shift them all.
            Some(method) if method.is_native() && method.is_static() != *is_static => {
                let kind = if *is_static { "static" } else { "instance" };
                return Err(Error::new_native(&format!(
                    "Built-in native '{class_name}.{signature}' is no {kind} method of its JDK \
                     class, as it is declared to be"
                )));
            }
            Some(method) if method.is_native() => {}
            _ if release_specific => {}
            Some(_) => {
                return Err(Error::new_native(&format!(
                    "Built-in native '{class_name}.{signature}' resolves to a non-native JDK \
                     method; the declared descriptor likely does not match the real method"
                )));
            }
            None => {
                return Err(Error::new_native(&format!(
                    "Built-in native '{class_name}.{signature}' does not match any method of the \
                     JDK class '{class_name}'; the declared descriptor is wrong"
                )));
            }
        }
    }
    Ok(())
}
