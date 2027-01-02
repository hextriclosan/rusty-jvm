//! The natives of `com.sun.management.internal.Flag`, by which `HotSpotDiagnosticMXBean` tells
//! the options of the VM: those of HotSpot that this VM has.

use super::runtime::has_option;
use crate::vm::error::Result;
use crate::vm::execution_engine::executor::Executor;
use crate::vm::execution_engine::string_pool_helper::StringPoolHelper;
use crate::vm::execution_engine::thread_stack;
use crate::vm::heap::heap::HEAP;
use crate::vm::heap::heap_size::{initial_heap_size, max_heap_size};
use crate::vm::helper::create_array_of_strings;
use crate::vm::system_native::string::get_utf8_string_by_ref;

/// An option by the name that HotSpot has for it. Its value is a number.
struct VmOption {
    name: &'static str,
    /// What the option starts with on the command line.
    given_as: &'static str,
    /// Whether the VM picks a value by the machine if none is given.
    depends_on_the_machine: bool,
    value: fn() -> u64,
}

const OPTIONS: [VmOption; 3] = [
    VmOption {
        name: "InitialHeapSize",
        given_as: "-Xms",
        depends_on_the_machine: false,
        value: initial_heap_size,
    },
    VmOption {
        name: "MaxHeapSize",
        given_as: "-Xmx",
        depends_on_the_machine: true,
        value: max_heap_size,
    },
    // in kilobytes
    VmOption {
        name: "ThreadStackSize",
        given_as: "-Xss",
        depends_on_the_machine: false,
        value: || (thread_stack::stack_size() / 1024) as u64,
    },
];

impl VmOption {
    /// The name of the `VMOption.Origin` that tells where the value came from.
    fn origin(&self) -> &'static str {
        match (has_option(self.given_as), self.depends_on_the_machine) {
            (true, _) => "VM_CREATION",
            (false, true) => "ERGONOMIC",
            (false, false) => "DEFAULT",
        }
    }

    /// Makes the `Flag`, which no program can change.
    fn to_java(&self) -> Result<i32> {
        let value = i64::try_from((self.value)()).unwrap_or(i64::MAX);
        let value_ref = Executor::invoke_static_method(
            "java/lang/Long",
            "valueOf:(J)Ljava/lang/Long;",
            &[value.into()],
        )?[0];
        let origin_ref = Executor::invoke_static_method(
            "com/sun/management/VMOption$Origin",
            "valueOf:(Ljava/lang/String;)Lcom/sun/management/VMOption$Origin;",
            &[StringPoolHelper::get_string(self.origin())?.into()],
        )?[0];
        let (writeable, external) = (0, 1);
        Executor::invoke_args_constructor(
            "com/sun/management/internal/Flag",
            "<init>:(Ljava/lang/String;Ljava/lang/Object;ZZLcom/sun/management/VMOption$Origin;)V",
            &[
                StringPoolHelper::get_string(self.name)?.into(),
                value_ref.into(),
                writeable.into(),
                external.into(),
                origin_ref.into(),
            ],
            None,
        )
    }
}

/// Each option with its value, as `-XX:MaxHeapSize=4294967296`.
pub(crate) fn all_as_given() -> String {
    let options = OPTIONS.map(|option| format!("-XX:{}={}", option.name, (option.value)()));
    format!("{}\n", options.join(" "))
}

/// The option of the name `name` with its value.
#[cfg(unix)]
pub(crate) fn as_given(name: &str) -> Option<String> {
    let option = OPTIONS.iter().find(|option| option.name == name)?;
    Some(format!("-XX:{}={}\n", option.name, (option.value)()))
}

/// `com.sun.management.internal.Flag.initialize()V`
pub(crate) fn initialize() -> Result<()> {
    Ok(())
}

/// `com.sun.management.internal.Flag.getInternalFlagCount()I`
pub(crate) fn get_internal_flag_count() -> Result<i32> {
    Ok(OPTIONS.len() as i32)
}

/// `com.sun.management.internal.Flag.getAllFlagNames()[Ljava/lang/String;`
pub(crate) fn get_all_flag_names() -> Result<i32> {
    create_array_of_strings(&OPTIONS.map(|option| option.name.to_string()))
}

/// `com.sun.management.internal.Flag.getFlags([Ljava/lang/String;[Lcom/sun/management/internal/Flag;I)I`
///
/// Puts the option of each name of `names_ref`, or every option for null, in `flags_ref`, which
/// has room for `count`, and returns how many there were. A name of no option leaves its place
/// null.
pub(crate) fn get_flags(names_ref: i32, flags_ref: i32, count: i32) -> Result<i32> {
    let mut found = 0;
    for index in 0..count {
        let option = match names_ref {
            0 => OPTIONS.get(index as usize),
            names_ref => {
                let name_ref = HEAP.get_array_value(names_ref, index)?[0];
                let name = get_utf8_string_by_ref(name_ref)?;
                OPTIONS.iter().find(|option| option.name == name)
            }
        };
        if let Some(option) = option {
            HEAP.set_array_value(flags_ref, index, vec![option.to_java()?])?;
            found += 1;
        }
    }
    Ok(found)
}
