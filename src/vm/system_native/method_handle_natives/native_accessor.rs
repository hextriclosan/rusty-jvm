use crate::vm::error::{Error, Result};
use crate::vm::execution_engine::executor::Executor;
use crate::vm::execution_engine::static_init::StaticInit;
use crate::vm::gc;
use crate::vm::heap::heap::HEAP;
use crate::vm::heap::java_instance::Array;
use crate::vm::helper::{clazz_ref, klass};
use crate::vm::method_area::java_method::JavaMethod;
use crate::vm::method_area::loaded_classes::CLASSES;
use crate::vm::stack::stack_value::{StackValue, StackValueKind};
use jdescriptor::TypeDescriptor;
use std::sync::Arc;

/// `jdk.internal.reflect.DirectMethodHandleAccessor$NativeAccessor.invoke0(Ljava/lang/reflect/Method;Ljava/lang/Object;[Ljava/lang/Object;)Ljava/lang/Object;`
pub(crate) fn invoke0(method_ref: i32, obj_ref: i32, args_ref: i32) -> Result<i32> {
    let (method, args) = resolve_method_and_args(method_ref, args_ref)?;

    let ret = if obj_ref == 0 {
        Executor::invoke_static_method(method.class_name(), method.name_signature(), &args)?
    } else {
        Executor::invoke_non_static_method(
            method.class_name(),
            method.name_signature(),
            obj_ref,
            &args,
        )?
    };

    box_return_value(&method, &ret)
}

/// Turns the raw result slots of a reflective call into the `Object` that `Method.invoke` returns:
/// the wrapper of a primitive, `null` for `void`, or the reference itself.
fn box_return_value(method: &JavaMethod, ret: &[i32]) -> Result<i32> {
    let return_type = method.get_method_descriptor().return_type();
    let value = match return_type {
        TypeDescriptor::Void => return Ok(0),
        TypeDescriptor::Object(_) | TypeDescriptor::Array(..) => return Ok(ret[0]),
        TypeDescriptor::Float => StackValueKind::F32(f32::from_vec(ret)),
        TypeDescriptor::Long => StackValueKind::I64(i64::from_vec(ret)),
        TypeDescriptor::Double => StackValueKind::F64(f64::from_vec(ret)),
        _ => StackValueKind::I32(ret[0]),
    };

    box_primitive(return_type, value)
}

/// The class that boxes a value of the primitive type `type_descriptor`.
pub(super) fn wrapper_class(type_descriptor: &TypeDescriptor) -> Option<&'static str> {
    Some(match type_descriptor {
        TypeDescriptor::Boolean => "java/lang/Boolean",
        TypeDescriptor::Byte => "java/lang/Byte",
        TypeDescriptor::Char => "java/lang/Character",
        TypeDescriptor::Short => "java/lang/Short",
        TypeDescriptor::Integer => "java/lang/Integer",
        TypeDescriptor::Long => "java/lang/Long",
        TypeDescriptor::Float => "java/lang/Float",
        TypeDescriptor::Double => "java/lang/Double",
        _ => return None,
    })
}

/// A box of `value`, of the primitive type `type_descriptor`, from its wrapper's `valueOf`.
pub(super) fn box_primitive(
    type_descriptor: &TypeDescriptor,
    value: StackValueKind,
) -> Result<i32> {
    let wrapper = wrapper_class(type_descriptor)
        .ok_or_else(|| Error::new_execution(&format!("{type_descriptor} has no wrapper")))?;
    StaticInit::initialize(wrapper)?;
    let boxed = Executor::invoke_static_method(
        wrapper,
        &format!("valueOf:({type_descriptor})L{wrapper};"),
        &[value],
    )?;
    boxed
        .first()
        .copied()
        .ok_or_else(|| Error::new_execution(&format!("{wrapper}.valueOf returned nothing")))
}

/// `jdk.internal.reflect.DirectConstructorHandleAccessor$NativeAccessor.newInstance0(Ljava/lang/reflect/Constructor;[Ljava/lang/Object;)Ljava/lang/Object;`
///
/// The object is one Java asks for, and held to the limit of the heap like what `new` makes.
/// Making room may collect: the frame of the native method holds the constructor and its
/// arguments meanwhile.
pub(crate) fn new_instance0(constructor_ref: i32, args_ref: i32) -> Result<i32> {
    let (method, args) = resolve_method_and_args(constructor_ref, args_ref)?;
    gc::make_room(CLASSES.get(method.class_name())?.instance_size()?)?;

    Executor::invoke_args_constructor(
        method.class_name(),
        method.name_signature(),
        &args,
        Some("Native Accessor newInstance0"),
    )
}

fn resolve_method_and_args(
    method_or_constructor_ref: i32,
    args_ref: i32,
) -> Result<(Arc<JavaMethod>, Vec<StackValueKind>)> {
    let method_name = HEAP.get_instance_name(method_or_constructor_ref)?;
    let clazz_ref =
        HEAP.get_object_field_value(method_or_constructor_ref, method_name.as_str(), "clazz")?[0];
    let slot =
        HEAP.get_object_field_value(method_or_constructor_ref, method_name.as_str(), "slot")?[0];
    let parameter_types_ref = HEAP.get_object_field_value(
        method_or_constructor_ref,
        method_name.as_str(),
        "parameterTypes",
    )?[0];

    let entire_array_args = if args_ref != 0 {
        HEAP.get_entire_array(args_ref)?
    } else {
        Array::new("[Ljava/lang/Object;", 0)
    };
    let parameter_types = HEAP.get_entire_array(parameter_types_ref)?;

    let klass = klass(clazz_ref)?;
    let method = klass.get_method_by_index(slot as i64)?;
    let entire_value = entire_array_args.get_entire_value();
    let args = entire_value
        .iter()
        .enumerate()
        .map(|(index, value)| {
            let clazz_ref = parameter_types.get_value(index as i32)?[0];
            unbox_if_needed(value[0], clazz_ref)
        })
        .collect::<Result<Vec<StackValueKind>>>()?;
    Ok((method, args))
}

fn unbox_if_needed(obj_ref: i32, clazz_ref_: i32) -> Result<StackValueKind> {
    let primitive =
        Executor::invoke_non_static_method("java/lang/Class", "isPrimitive:()Z", clazz_ref_, &[])?
            [0]
            != 0;

    if !primitive {
        return Ok(StackValueKind::I32(obj_ref)); // Return as object if not primitive
    }

    let res = if clazz_ref_ == clazz_ref("B")? {
        let raw =
            Executor::invoke_non_static_method("java/lang/Byte", "byteValue:()B", obj_ref, &[])?;
        StackValueKind::I32(i32::from_vec(&raw))
    } else if clazz_ref_ == clazz_ref("Z")? {
        let raw = Executor::invoke_non_static_method(
            "java/lang/Boolean",
            "booleanValue:()Z",
            obj_ref,
            &[],
        )?;
        StackValueKind::I32(i32::from_vec(&raw))
    } else if clazz_ref_ == clazz_ref("S")? {
        let raw =
            Executor::invoke_non_static_method("java/lang/Short", "shortValue:()S", obj_ref, &[])?;
        StackValueKind::I32(i32::from_vec(&raw))
    } else if clazz_ref_ == clazz_ref("C")? {
        let raw = Executor::invoke_non_static_method(
            "java/lang/Character",
            "charValue:()C",
            obj_ref,
            &[],
        )?;
        StackValueKind::I32(i32::from_vec(&raw))
    } else if clazz_ref_ == clazz_ref("I")? {
        let raw =
            Executor::invoke_non_static_method("java/lang/Integer", "intValue:()I", obj_ref, &[])?;
        StackValueKind::I32(i32::from_vec(&raw))
    } else if clazz_ref_ == clazz_ref("F")? {
        let raw =
            Executor::invoke_non_static_method("java/lang/Float", "floatValue:()F", obj_ref, &[])?;
        StackValueKind::F32(f32::from_vec(&raw))
    } else if clazz_ref_ == clazz_ref("J")? {
        let raw =
            Executor::invoke_non_static_method("java/lang/Long", "longValue:()J", obj_ref, &[])?;
        StackValueKind::I64(i64::from_vec(&raw))
    } else if clazz_ref_ == clazz_ref("D")? {
        let raw = Executor::invoke_non_static_method(
            "java/lang/Double",
            "doubleValue:()D",
            obj_ref,
            &[],
        )?;
        StackValueKind::F64(f64::from_vec(&raw))
    } else {
        return Err(Error::new_execution(&format!(
            "Unrecognized primitive type with clazz_ref {clazz_ref_}"
        )));
    };

    Ok(res)
}
