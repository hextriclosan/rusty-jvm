use crate::vm::error::Result;
use crate::vm::execution_engine::executor::Executor;
use crate::vm::execution_engine::string_pool_helper::StringPoolHelper;
use crate::vm::heap::heap::HEAP;
use crate::vm::system_native::method_handle_natives::native_accessor;

/// `java.lang.reflect.Executable.getParameters0()[Ljava/lang/reflect/Parameter;`
///
/// The parameters that the class file names, which it does if it was compiled by
/// `javac -parameters`. For any other method the result is null, and the JDK makes the
/// parameters from the descriptor, with the names `arg0`, `arg1` and so on.
pub(crate) fn get_parameters0(this: i32) -> Result<i32> {
    let method = native_accessor::reflected_method(this)?;
    if method.parameters().is_empty() {
        return Ok(0);
    }

    let parameter_refs = method
        .parameters()
        .iter()
        .enumerate()
        .map(|(index, parameter)| {
            let name_ref = match &parameter.name {
                Some(name) => StringPoolHelper::get_string(name)?,
                None => 0,
            };
            Executor::invoke_args_constructor(
                "java/lang/reflect/Parameter",
                "<init>:(Ljava/lang/String;ILjava/lang/reflect/Executable;I)V",
                &[
                    name_ref.into(),
                    i32::from(parameter.modifiers.bits()).into(),
                    this.into(),
                    (index as i32).into(),
                ],
                None,
            )
        })
        .collect::<Result<Vec<_>>>()?;

    Ok(HEAP.create_array_with_values("[Ljava/lang/reflect/Parameter;", &parameter_refs))
}
