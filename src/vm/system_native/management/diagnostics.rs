//! The natives of `com.sun.management.internal.HotSpotDiagnostic`, which dumps the heap, and of
//! `DiagnosticCommandImpl`, which does the commands of `jcmd` for a program and for JConsole.

use crate::vm::attach::commands::{self, Argument, Command};
use crate::vm::error::Result;
use crate::vm::exception::pending_helpers::{
    set_pending_illegal_argument_exception, set_pending_io_exception,
    set_pending_null_pointer_exception,
};
use crate::vm::execution_engine::executor::Executor;
use crate::vm::execution_engine::string_pool_helper::StringPoolHelper;
use crate::vm::gc::heap_dump;
use crate::vm::heap::heap::HEAP;
use crate::vm::helper::create_array_of_strings;
use crate::vm::system_native::string::get_utf8_string_by_ref;
use std::path::Path;

const COMMAND_INFO: &str = "com/sun/management/internal/DiagnosticCommandInfo";
const ARGUMENT_INFO: &str = "com/sun/management/internal/DiagnosticCommandArgumentInfo";

/// `com.sun.management.internal.HotSpotDiagnostic.dumpHeap0(Ljava/lang/String;Z)V`
pub(crate) fn dump_heap0(_this: i32, path_ref: i32, live: bool) -> Result<()> {
    if path_ref == 0 {
        return set_pending_null_pointer_exception();
    }
    let path = get_utf8_string_by_ref(path_ref)?;
    match heap_dump::dump(Path::new(&path), live, false) {
        Ok(_) => Ok(()),
        Err(error) => set_pending_io_exception(&commands::reason_of(&error)),
    }
}

/// `com.sun.management.internal.DiagnosticCommandImpl.setNotificationEnabled(Z)V`
///
/// It would tell of commands that come later: there are none.
pub(crate) fn set_notification_enabled(_this: i32, _enabled: bool) -> Result<()> {
    Ok(())
}

/// `com.sun.management.internal.DiagnosticCommandImpl.getDiagnosticCommands()[Ljava/lang/String;`
pub(crate) fn get_diagnostic_commands(_this: i32) -> Result<i32> {
    let names = commands::all()
        .iter()
        .filter(|command| command.is_for_the_bean());
    create_array_of_strings(
        &names
            .map(|command| command.name.to_string())
            .collect::<Vec<_>>(),
    )
}

/// `com.sun.management.internal.DiagnosticCommandImpl.getDiagnosticCommandInfo([Ljava/lang/String;)[Lcom/sun/management/internal/DiagnosticCommandInfo;`
pub(crate) fn get_diagnostic_command_info(_this: i32, names_ref: i32) -> Result<i32> {
    if names_ref == 0 {
        set_pending_null_pointer_exception()?;
        return Ok(0);
    }
    let count = HEAP.get_array_len(names_ref)?;
    let infos_ref = HEAP.create_array(&format!("[L{COMMAND_INFO};"), count);
    for index in 0..count {
        let name = get_utf8_string_by_ref(HEAP.get_array_value(names_ref, index)?[0])?;
        let command = commands::all().iter().find(|command| command.name == name);
        let Some(command) = command else {
            set_pending_illegal_argument_exception("Unknown diagnostic command")?;
            return Ok(0);
        };
        HEAP.set_array_value(infos_ref, index, vec![info_of(command)?])?;
    }
    Ok(infos_ref)
}

/// Makes the `DiagnosticCommandInfo` of `command`.
fn info_of(command: &Command) -> Result<i32> {
    let count = command.arguments.len() as i32;
    let arguments_ref = HEAP.create_array(&format!("[L{ARGUMENT_INFO};"), count);
    for (index, argument) in command.arguments.iter().enumerate() {
        let argument_ref = info_of_an_argument(argument)?;
        HEAP.set_array_value(arguments_ref, index as i32, vec![argument_ref])?;
    }
    let arguments = Executor::invoke_static_method(
        "java/util/Arrays",
        "asList:([Ljava/lang/Object;)Ljava/util/List;",
        &[arguments_ref.into()],
    )?;
    let enabled = 1;
    Executor::invoke_args_constructor(
        COMMAND_INFO,
        "<init>:(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;ZLjava/util/List;)V",
        &[
            StringPoolHelper::get_string(command.name)?.into(),
            StringPoolHelper::get_string(command.description)?.into(),
            StringPoolHelper::get_string(command.impact)?.into(),
            enabled.into(),
            arguments[0].into(),
        ],
        None,
    )
}

/// Makes the `DiagnosticCommandArgumentInfo` of `argument`.
fn info_of_an_argument(argument: &Argument) -> Result<i32> {
    let default_ref = match argument.default {
        Some(default) => StringPoolHelper::get_string(default)?,
        None => 0,
    };
    let (multiple, position) = (0, if argument.is_option() { -1 } else { 0 });
    Executor::invoke_args_constructor(
        ARGUMENT_INFO,
        "<init>:(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;ZZZI)V",
        &[
            StringPoolHelper::get_string(argument.name)?.into(),
            StringPoolHelper::get_string(argument.description)?.into(),
            StringPoolHelper::get_string(argument.of)?.into(),
            default_ref.into(),
            i32::from(argument.is_mandatory).into(),
            i32::from(argument.is_option()).into(),
            multiple.into(),
            position.into(),
        ],
        None,
    )
}

/// `com.sun.management.internal.DiagnosticCommandImpl.executeDiagnosticCommand(Ljava/lang/String;)Ljava/lang/String;`
pub(crate) fn execute_diagnostic_command(_this: i32, command_ref: i32) -> Result<i32> {
    if command_ref == 0 {
        set_pending_null_pointer_exception()?;
        return Ok(0);
    }
    match commands::run(
        &get_utf8_string_by_ref(command_ref)?,
        Command::is_for_the_bean,
    ) {
        Ok(text) => StringPoolHelper::create_string(&text?),
        Err(reason) => {
            set_pending_illegal_argument_exception(&reason)?;
            Ok(0)
        }
    }
}
