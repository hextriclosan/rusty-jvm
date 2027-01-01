//! The link of a dynamic constant (JVMS §5.4.3.6): the value of the constant is what the
//! bootstrap method that it names returns.
//!
//! The JDK calls the method and converts what it returns to the type of the constant
//! (`java.lang.invoke.ConstantBootstraps.makeConstant`). The VM gives it the class, the handle
//! of the bootstrap method, the name and the type of the constant, and the static arguments.

use crate::vm::error::{Error, Result};
use crate::vm::execution_engine::executor::Executor;
use crate::vm::execution_engine::ldc_resolution_manager::{resolve_method_handle, LdcConstant};
use crate::vm::execution_engine::string_pool_helper::StringPoolHelper;
use crate::vm::execution_engine::thread_stack::{native_stack_exhausted, stack_overflow_error};
use crate::vm::heap::heap::HEAP;
use crate::vm::helper::{clazz_ref, i64_to_vec};
use crate::vm::jni::java_thread::{JavaThread, TempRootsGuard};
use crate::vm::method_area::boxes::{self, Primitive};
use crate::vm::method_area::java_class::JavaClass;
use crate::vm::method_area::method_area::with_method_area;
use crate::vm::method_area::primitives_helper::name_of_type;
use crate::vm::method_area::raw_attributes::DynamicConstant;
use crate::vm::stack::slot::Slot;
use crate::vm::stack::stack_value::StackValueKind;
use crate::vm::system_native::method_handle_natives::types::ReferenceKind;
use jclassmodel::constant_pool::ConstantPoolLookup;

/// Runs the bootstrap method of `constant`, which is at `index` of the constant pool of
/// `java_class`. Returns the value of the constant as `ldc` or `ldc2_w` pushes it.
pub(super) fn link(
    java_class: &JavaClass,
    index: u16,
    constant: &DynamicConstant,
) -> Result<Vec<LdcConstant>> {
    // A constant can have itself among its static arguments, and no Java runs on that way.
    if native_stack_exhausted() {
        return Err(stack_overflow_error());
    }
    let class_name = java_class.this_class_name();
    let (name, descriptor) = java_class
        .dynamic_constant_name(index)
        .ok_or_else(|| no_constant(class_name, index))?;
    let (kind, of_class, method_name, method_descriptor) = java_class
        .constant_pool()
        .get_method_handle(constant.bootstrap_method)
        .ok_or_else(|| no_constant(class_name, constant.bootstrap_method))?;

    let bootstrap_method_ref = resolve_method_handle(
        class_name,
        ReferenceKind::try_from(kind)?,
        &of_class,
        &method_name,
        &method_descriptor,
    )?;
    // What only a Rust local has so far, for as long as Java runs before it takes it.
    let mut roots = JavaThread::hold_temp_roots(vec![Slot::Ref(bootstrap_method_ref)]);
    let caller_ref = clazz_ref(class_name)?;
    let name_ref = StringPoolHelper::get_string(&name)?;
    roots.add_root(Slot::Ref(name_ref));
    let type_ref = clazz_ref(name_of_type(&descriptor))?;
    let (arguments_ref, _arguments) = static_arguments(class_name, &constant.arguments)?;

    let value_ref = Executor::invoke_static_method(
        "java/lang/invoke/MethodHandleNatives",
        "linkDynamicConstant:(Ljava/lang/Object;Ljava/lang/Object;Ljava/lang/Object;Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;",
        &[
            caller_ref.into(),
            bootstrap_method_ref.into(),
            name_ref.into(),
            type_ref.into(),
            arguments_ref.into(),
        ],
    )?[0];

    match Primitive::of(&descriptor.parse()?) {
        None => Ok(vec![LdcConstant::Reference(value_ref)]),
        Some(primitive) => boxes::unboxed(value_ref, primitive)?
            .map(loaded)
            .ok_or_else(|| no_constant(class_name, index)),
    }
}

/// The static arguments of a bootstrap method, which are the constants at `indexes` of the class
/// `class_name`: an `Object[]`, and what keeps it for the caller until the method has taken it.
pub(super) fn static_arguments(
    class_name: &str,
    indexes: &[u16],
) -> Result<(i32, TempRootsGuard)> {
    let arguments_ref = HEAP.create_array("[Ljava/lang/Object;", indexes.len() as i32);
    // The next argument can run Java. So the array is held, and with it the boxes that are in it.
    let roots = JavaThread::hold_temp_roots(vec![Slot::Ref(arguments_ref)]);
    for (position, index) in indexes.iter().enumerate() {
        let argument = with_method_area(|area| area.resolve_static_argument(class_name, *index))?;
        HEAP.set_array_value(arguments_ref, position as i32, vec![argument])?;
    }
    Ok((arguments_ref, roots))
}

/// A value of a primitive type as an instruction loads it: a `long` and a `double` are their two
/// halves.
fn loaded(value: StackValueKind) -> Vec<LdcConstant> {
    let halves = |bits: i64| i64_to_vec(bits).into_iter().map(LdcConstant::Int).collect();
    match value {
        StackValueKind::I32(value) => vec![LdcConstant::Int(value)],
        StackValueKind::F32(value) => vec![LdcConstant::Float(value)],
        StackValueKind::I64(value) => halves(value),
        StackValueKind::F64(value) => halves(value.to_bits() as i64),
    }
}

fn no_constant(class_name: &str, index: u16) -> Error {
    Error::new_constant_pool(&format!(
        "The constant {index} of {class_name} is not what a dynamic constant needs"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vm::helper::vec_to_i64;

    #[test]
    fn should_load_a_value_of_each_size() {
        assert_eq!(vec![LdcConstant::Int(-7)], loaded(StackValueKind::I32(-7)));
        assert_eq!(
            vec![LdcConstant::Float(1.5)],
            loaded(StackValueKind::F32(1.5))
        );
        for (value, bits) in [
            (StackValueKind::I64(-6_400_000_000_000), -6_400_000_000_000),
            (StackValueKind::F64(-2.25), (-2.25_f64).to_bits() as i64),
        ] {
            let halves: Vec<_> = loaded(value).iter().map(LdcConstant::raw).collect();
            assert_eq!(2, halves.len());
            assert_eq!(bits, vec_to_i64(&halves));
        }
    }
}
