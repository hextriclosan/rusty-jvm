use crate::vm::commons::tables::HashMap;
use crate::vm::error::{Error, Result};
use crate::vm::exception::pending_helpers::{
    set_pending_class_cast_exception, set_pending_null_pointer_exception,
    set_pending_wrong_method_type_exception,
};
use crate::vm::execution_engine::executor::Executor;
use crate::vm::execution_engine::invoker::{invoke, SignatureOrigin};
use crate::vm::heap::heap::HEAP;
use crate::vm::heap::java_instance::{Element, HeapValue};
use crate::vm::helper::{i32toi64, i64_to_vec, vec_to_i64};
use crate::vm::jni::java_thread::{JavaThread, TempRootsGuard};
use crate::vm::method_area::boxes::{self, Primitive};
use crate::vm::method_area::instance_checker::InstanceChecker;
use crate::vm::method_area::java_method::JavaMethod;
use crate::vm::method_area::known_field::KnownField;
use crate::vm::method_area::method_refs::MethodRef;
use crate::vm::stack::slot::Slot;
use crate::vm::stack::stack_value::StackValueKind;
use crate::vm::system_native::method_handle_natives::invocation::type_of_the_call;
use crate::vm::system_native::method_handle_natives::member_name::MemberName;
use crate::vm::system_native::method_handle_natives::method_type::MethodType;
use jdescriptor::{MethodDescriptor, TypeDescriptor};
use std::sync::{Arc, LazyLock};

const VAR_HANDLE: &str = "java/lang/invoke/VarHandle";
const VAR_FORM: &str = "java/lang/invoke/VarForm";
const LAZY_INITIALIZING_VAR_HANDLE: &str = "java/lang/invoke/LazyInitializingVarHandle";
const OBJECT: &str = "java/lang/Object";

/// The form of a handle, which names what implements each of its access modes.
static FORM: KnownField = KnownField::new(VAR_HANDLE, "vform");
/// Whether a handle has exact behavior.
static EXACT: KnownField = KnownField::new(VAR_HANDLE, "exact");
/// The table of a handle: for each type of access, the types it takes, once asked for.
static METHOD_TYPES: KnownField = KnownField::new(VAR_HANDLE, "methodTypeTable");
/// The table of a form: for each access mode, the member that implements it, once resolved.
static MEMBER_NAMES: KnownField = KnownField::new(VAR_FORM, "memberName_table");

/// `VarHandle.AccessType`, by ordinal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AccessType {
    Get,
    Set,
    CompareAndSet,
    CompareAndExchange,
    GetAndUpdate,
}

/// `VarHandle.AccessMode`: the method name of each mode, in the order of the enum, which gives the
/// ordinals `VarForm` indexes its tables by, and the type of access it is.
const ACCESS_MODES: [(&str, AccessType); 31] = [
    ("get", AccessType::Get),
    ("set", AccessType::Set),
    ("getVolatile", AccessType::Get),
    ("setVolatile", AccessType::Set),
    ("getAcquire", AccessType::Get),
    ("setRelease", AccessType::Set),
    ("getOpaque", AccessType::Get),
    ("setOpaque", AccessType::Set),
    ("compareAndSet", AccessType::CompareAndSet),
    ("compareAndExchange", AccessType::CompareAndExchange),
    ("compareAndExchangeAcquire", AccessType::CompareAndExchange),
    ("compareAndExchangeRelease", AccessType::CompareAndExchange),
    ("weakCompareAndSetPlain", AccessType::CompareAndSet),
    ("weakCompareAndSet", AccessType::CompareAndSet),
    ("weakCompareAndSetAcquire", AccessType::CompareAndSet),
    ("weakCompareAndSetRelease", AccessType::CompareAndSet),
    ("getAndSet", AccessType::GetAndUpdate),
    ("getAndSetAcquire", AccessType::GetAndUpdate),
    ("getAndSetRelease", AccessType::GetAndUpdate),
    ("getAndAdd", AccessType::GetAndUpdate),
    ("getAndAddAcquire", AccessType::GetAndUpdate),
    ("getAndAddRelease", AccessType::GetAndUpdate),
    ("getAndBitwiseOr", AccessType::GetAndUpdate),
    ("getAndBitwiseOrRelease", AccessType::GetAndUpdate),
    ("getAndBitwiseOrAcquire", AccessType::GetAndUpdate),
    ("getAndBitwiseAnd", AccessType::GetAndUpdate),
    ("getAndBitwiseAndRelease", AccessType::GetAndUpdate),
    ("getAndBitwiseAndAcquire", AccessType::GetAndUpdate),
    ("getAndBitwiseXor", AccessType::GetAndUpdate),
    ("getAndBitwiseXorRelease", AccessType::GetAndUpdate),
    ("getAndBitwiseXorAcquire", AccessType::GetAndUpdate),
];

/// The ordinal of each access mode and the type of access it is, by its name.
static BY_NAME: LazyLock<HashMap<&str, (usize, AccessType)>> = LazyLock::new(|| {
    let modes = ACCESS_MODES.iter().enumerate();
    modes
        .map(|(ordinal, (name, access_type))| (*name, (ordinal, *access_type)))
        .collect()
});

/// Backs every signature-polymorphic access mode of `VarHandle`: `get`, `setVolatile`,
/// `compareAndSet`, `getAndAdd` and the rest.
///
/// The access runs the static method that implements the mode for the handle, which takes the
/// handle and then the arguments of the call, such as
/// `VarHandleLongs.Array.compareAndSet(VarHandle, Object, int, long, long)`. The handle's `VarForm`
/// names it, as it does for the JDK; see [`implementation`]. A static field's handle wraps a direct
/// one, which the access runs on; see [`direct_handle`].
///
/// `call_site` is the constant the call was compiled with, when the caller has it. A call that is
/// written with the types of the handle needs nothing adapted: the method gets a frame above that
/// of the caller, and hands its result over by its return, so nothing is returned here. That is so
/// for most calls, and one look tells it, as the JDK has one `MethodType` object for a type.
///
/// For any other call, the method runs to its end here. The arguments and the result are adapted between its types and the implementation's as `asType` adapts them,
/// and a call site of types that cannot be, or any other than the handle's own for a handle with
/// exact behavior, raises `WrongMethodTypeException`. A call used as a statement has a call site
/// that returns `void`, and its result is dropped.
///
/// An exception the access raises is left pending, and nothing is returned.
pub(crate) fn var_handle_access(
    access_mode: &str,
    call_site: Option<&MethodRef>,
    args: &[i32],
) -> Result<Vec<i32>> {
    let (&handle_ref, coordinates_and_values) = args.split_first().ok_or_else(|| {
        Error::new_execution(&format!("VarHandle.{access_mode}: no VarHandle to access"))
    })?;
    let (ordinal, access_type) = *BY_NAME.get(access_mode).ok_or_else(|| {
        Error::new_native(&format!(
            "Unknown polymorphic-signature native method: {VAR_HANDLE}:{access_mode}"
        ))
    })?;

    if let Some(call_site) = call_site {
        let of_the_call = type_of_the_call(call_site)?;
        if of_the_call == Some(type_of_an_access(handle_ref, access_type)?) {
            let direct_ref = direct_handle(handle_ref)?;
            let implementation = implementation(direct_ref, ordinal)?;
            return run_in_a_frame(implementation, direct_ref, args).map(|()| vec![]);
        }
    }
    let call_site = call_site.map(MethodRef::types_of_the_call).transpose()?;

    // The type of a call to a handle with exact behavior is checked first, before the access
    // initializes a class or finds its mode unsupported, as `checkAccessModeThenIsDirect` does.
    if let Some(call_site) = call_site {
        if is_exact(handle_ref)? && !has_exact_type(handle_ref, access_type, call_site)? {
            return Ok(vec![]);
        }
    }

    let handle_ref = direct_handle(handle_ref)?;
    let implementation = implementation(handle_ref, ordinal)?;
    let taken = implementation.get_method_descriptor();

    let Some(call_site) = call_site else {
        // No descriptor that describes this call: the arguments go over as they are.
        let args = std::iter::once(handle_ref)
            .chain(coordinates_and_values.iter().copied())
            .map(StackValueKind::from)
            .collect::<Vec<_>>();
        return Executor::invoke_method(implementation, &args);
    };

    let taken_parameters = taken.parameter_types().get(1..).unwrap_or_default();
    let convertible = taken_parameters.len() == call_site.parameter_types().len()
        && call_site
            .parameter_types()
            .iter()
            .zip(taken_parameters)
            .all(|(passed, taken)| can_convert(passed, taken))
        && can_convert(taken.return_type(), call_site.return_type());
    if !convertible {
        // The words are those of `MethodHandle.asType`, which the JDK converts a call by: the
        // types of the handle for this access and those of the call, each after the handle.
        let of_the_handle = access_mode_type(handle_ref, access_type)?;
        set_pending_wrong_method_type_exception(&format!(
            "cannot convert MethodHandle{} to {}",
            display_after_the_handle(&of_the_handle),
            display_after_the_handle(call_site)
        ))?;
        return Ok(vec![]);
    }

    // Boxing allocates, and runs Java code, before the implementation's frame holds the boxes.
    let mut boxes = JavaThread::hold_temp_roots(vec![]);
    let mut args = vec![StackValueKind::from(handle_ref)];
    let mut chunks = coordinates_and_values;
    for (passed, taken) in call_site.parameter_types().iter().zip(taken_parameters) {
        let (value, rest) = Value::take_argument(passed, chunks)?;
        chunks = rest;
        let Some(value) = convert(value, passed, taken, &mut boxes)? else {
            return Ok(vec![]);
        };
        args.push(value.into_argument());
    }

    let result = Executor::invoke_method(implementation, &args)?;

    let result_type = call_site.return_type();
    if *result_type == TypeDescriptor::Void {
        return Ok(vec![]);
    }
    let value = Value::from_result(taken.return_type(), &result);
    Ok(
        convert(value, taken.return_type(), result_type, &mut boxes)?
            .map(Value::into_result)
            .unwrap_or_default(),
    )
}

/// Puts a frame of `implementation` above that of the caller, on `args`, the arguments of the call,
/// with the handle `direct_ref` in the place of the first of them. The interpreter runs it next.
fn run_in_a_frame(implementation: &JavaMethod, direct_ref: i32, args: &[i32]) -> Result<()> {
    /// The most chunks that the arguments of most accesses take: the handle, an object, an index
    /// and two values.
    const FEW: usize = 7;
    let mut few = [0; FEW];
    let mut many = Vec::new();
    let taken = match few.get_mut(..args.len()) {
        Some(few) => few,
        None => {
            many.resize(args.len(), 0);
            &mut many[..]
        }
    };
    taken.copy_from_slice(args);
    taken[0] = direct_ref;
    // the borrow lasts for the push of the frame only
    JavaThread::with_top_frames_mut(|stack_frames| {
        invoke(
            stack_frames,
            implementation.name_signature(),
            SignatureOrigin::ResolvedMethod,
            taken,
            implementation,
            implementation.class_name(),
        )
    })?
}

/// The handle an access runs on: `handle_ref` itself, or the direct handle a
/// `LazyInitializingVarHandle` wraps. That is the handle of a static field, and the wrapper is there
/// so that the field's first access initializes its class (JLS §12.4.1), which getting the wrapped
/// handle through its `target()` does.
fn direct_handle(handle_ref: i32) -> Result<i32> {
    let wraps_another = HEAP.inspect(handle_ref, |object| match object {
        HeapValue::Object(handle) => handle.is_instance_of(LAZY_INITIALIZING_VAR_HANDLE),
        HeapValue::Arr(_) => false,
    });
    if wraps_another != Some(true) {
        return Ok(handle_ref);
    }
    let target = Executor::invoke_non_static_method(
        LAZY_INITIALIZING_VAR_HANDLE,
        "target:()Ljava/lang/invoke/VarHandle;",
        handle_ref,
        &[],
    )?;
    target
        .first()
        .copied()
        .ok_or_else(|| Error::new_execution("LazyInitializingVarHandle.target() returned nothing"))
}

/// The static method implementing the access mode of `ordinal` for the direct handle `handle_ref`.
///
/// It is what the handle's `VarForm` resolves the mode to, by its name and its type on the form's
/// implementation class and its superclasses, and keeps in its `memberName_table`. A mode not
/// resolved yet is resolved by `VarForm.getMemberName`, which raises
/// `UnsupportedOperationException` with the mode's name for a mode the handle leaves out, as one
/// for a `final` field leaves out every mode that writes.
fn implementation(handle_ref: i32, ordinal: usize) -> Result<&'static Arc<JavaMethod>> {
    let vform_ref = FORM.reference(handle_ref)?;
    let table_ref = MEMBER_NAMES.reference(vform_ref)?;
    if table_ref == 0 {
        return Err(Error::new_execution(&format!(
            "VarHandle.{}: {} is not a direct VarHandle, the only kind supported",
            ACCESS_MODES[ordinal].0,
            HEAP.get_instance_name(handle_ref)?
        )));
    }

    let mut member_name_ref = match HEAP.get_array_element(table_ref, ordinal as i32)? {
        Some(Element::Narrow(member_name_ref)) => member_name_ref,
        _ => {
            return Err(Error::new_execution(&format!(
                "VarHandle.{}: no place for it in the table of its form",
                ACCESS_MODES[ordinal].0
            )))
        }
    };
    if member_name_ref == 0 {
        member_name_ref = Executor::invoke_non_static_method(
            VAR_FORM,
            "getMemberName:(I)Ljava/lang/invoke/MemberName;",
            vform_ref,
            &[(ordinal as i32).into()],
        )?
        .first()
        .copied()
        .ok_or_else(|| Error::new_execution("VarForm.getMemberName returned nothing"))?;
    }

    match MemberName::resolved_method_of(member_name_ref)? {
        Some((_, method)) => Ok(method),
        None => Err(Error::new_execution(&format!(
            "VarHandle.{}: the member name of it has no method",
            ACCESS_MODES[ordinal].0
        ))),
    }
}

/// Whether the handle has exact behavior (`VarHandle.withInvokeExactBehavior`).
fn is_exact(handle_ref: i32) -> Result<bool> {
    Ok(EXACT.int(handle_ref)? != 0)
}

/// Whether a call of the types `call_site` has the handle's type for an access of
/// `access_type`, `VarHandle.accessModeType`, as a call to a handle with exact behavior must.
/// If not, `WrongMethodTypeException` is left pending.
fn has_exact_type(
    handle_ref: i32,
    access_type: AccessType,
    call_site: &MethodDescriptor,
) -> Result<bool> {
    let handle_types = access_mode_type(handle_ref, access_type)?;
    if handle_types == *call_site {
        return Ok(true);
    }

    set_pending_wrong_method_type_exception(&format!(
        "handle's method type {} but found {}",
        display_method_type(&handle_types),
        display_method_type(call_site)
    ))?;
    Ok(false)
}

/// The `MethodType` object of the handle for an access of `access_type`. The handle keeps it in its
/// table from the first time that `VarHandle.accessModeType` made it.
fn type_of_an_access(handle_ref: i32, access_type: AccessType) -> Result<i32> {
    let table_ref = METHOD_TYPES.reference(handle_ref)?;
    if table_ref != 0 {
        let kept = HEAP.get_array_element(table_ref, access_type as i32)?;
        if let Some(Element::Narrow(type_ref @ 1..)) = kept {
            return Ok(type_ref);
        }
    }
    let made = Executor::invoke_non_static_method(
        VAR_HANDLE,
        "accessModeType:(I)Ljava/lang/invoke/MethodType;",
        handle_ref,
        &[(access_type as i32).into()],
    )?;
    let made = made.first().copied();
    made.ok_or_else(|| Error::new_execution("VarHandle.accessModeType returned nothing"))
}

/// The types of the handle for an access of `access_type`: what `VarHandle.accessModeType`
/// gives, which is the coordinates of the variable, the values of the access and its result.
fn access_mode_type(handle_ref: i32, access_type: AccessType) -> Result<MethodDescriptor> {
    let type_ref = type_of_an_access(handle_ref, access_type)?;
    let handle_type = MethodType::new(type_ref)?;
    let descriptor = format!("{}{}", handle_type.ptype_names(), handle_type.rtype_name());
    Ok(descriptor.parse()?)
}

/// `method` as `MethodType.toString` shows the type of the method handle of an access, which
/// takes the var handle before the arguments of the access: `(VarHandle,Probe,int)long`.
fn display_after_the_handle(method: &MethodDescriptor) -> String {
    let parameters = std::iter::once("VarHandle".to_string())
        .chain(method.parameter_types().iter().map(display_type))
        .collect::<Vec<_>>()
        .join(",");
    format!("({parameters}){}", display_type(method.return_type()))
}

/// `method` as `MethodType.toString` shows it, such as `(Probe,int)long`.
pub(crate) fn display_method_type(method: &MethodDescriptor) -> String {
    let parameters = method
        .parameter_types()
        .iter()
        .map(display_type)
        .collect::<Vec<_>>()
        .join(",");
    format!("({parameters}){}", display_type(method.return_type()))
}

/// `type_descriptor` as `Class.getSimpleName` gives it.
fn display_type(type_descriptor: &TypeDescriptor) -> String {
    match type_descriptor {
        TypeDescriptor::Boolean => "boolean".to_string(),
        TypeDescriptor::Byte => "byte".to_string(),
        TypeDescriptor::Char => "char".to_string(),
        TypeDescriptor::Short => "short".to_string(),
        TypeDescriptor::Integer => "int".to_string(),
        TypeDescriptor::Long => "long".to_string(),
        TypeDescriptor::Float => "float".to_string(),
        TypeDescriptor::Double => "double".to_string(),
        TypeDescriptor::Void => "void".to_string(),
        TypeDescriptor::Object(class_name) => class_name
            .rsplit(['/', '$'])
            .next()
            .unwrap_or(class_name)
            .to_string(),
        TypeDescriptor::Array(element, dimensions) => {
            format!(
                "{}{}",
                display_type(element),
                "[]".repeat(*dimensions as usize)
            )
        }
    }
}

/// A value passed to or returned by an access.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Value {
    /// A `boolean`, `byte`, `char`, `short` or `int`, extended to an `int`.
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
    Ref(i32),
    /// What a method that returns `void` returns.
    Void,
}

impl Value {
    /// The value of `type_descriptor` at the head of `chunks`, the arguments of a call in the order
    /// the caller collected them, and the chunks after it.
    fn take_argument<'a>(
        type_descriptor: &TypeDescriptor,
        chunks: &'a [i32],
    ) -> Result<(Self, &'a [i32])> {
        let width = match type_descriptor {
            TypeDescriptor::Long | TypeDescriptor::Double => 2,
            _ => 1,
        };
        if chunks.len() < width {
            return Err(Error::new_execution(&format!(
                "missing argument of type {type_descriptor}"
            )));
        }
        let (value, rest) = chunks.split_at(width);
        let value = match type_descriptor {
            // A category-2 argument comes low half first, as it lies in the callee's locals.
            TypeDescriptor::Long => Value::Long(i32toi64(value[1], value[0])),
            TypeDescriptor::Double => {
                Value::Double(f64::from_bits(i32toi64(value[1], value[0]) as u64))
            }
            TypeDescriptor::Float => Value::Float(f32::from_bits(value[0] as u32)),
            TypeDescriptor::Object(_) | TypeDescriptor::Array(_, _) => Value::Ref(value[0]),
            _ => Value::Int(value[0]),
        };
        Ok((value, rest))
    }

    /// The value of `type_descriptor` a method returned as `chunks`.
    fn from_result(type_descriptor: &TypeDescriptor, chunks: &[i32]) -> Self {
        match (type_descriptor, chunks) {
            (TypeDescriptor::Void, _) | (_, []) => Value::Void,
            (TypeDescriptor::Long, _) => Value::Long(vec_to_i64(chunks)),
            (TypeDescriptor::Double, _) => {
                Value::Double(f64::from_bits(vec_to_i64(chunks) as u64))
            }
            (TypeDescriptor::Float, _) => Value::Float(f32::from_bits(chunks[0] as u32)),
            (TypeDescriptor::Object(_) | TypeDescriptor::Array(_, _), _) => Value::Ref(chunks[0]),
            _ => Value::Int(chunks[0]),
        }
    }

    /// The zero of `type_descriptor`, or `null`, which `asType` makes of a `void` result.
    fn zero(type_descriptor: &TypeDescriptor) -> Self {
        match type_descriptor {
            TypeDescriptor::Long => Value::Long(0),
            TypeDescriptor::Float => Value::Float(0.0),
            TypeDescriptor::Double => Value::Double(0.0),
            TypeDescriptor::Object(_) | TypeDescriptor::Array(_, _) => Value::Ref(0),
            TypeDescriptor::Void => Value::Void,
            _ => Value::Int(0),
        }
    }

    /// A primitive value as a frame holds it, which is not a reference.
    fn of_primitive(value: StackValueKind) -> Self {
        match value {
            StackValueKind::I32(value) => Value::Int(value),
            StackValueKind::I64(value) => Value::Long(value),
            StackValueKind::F32(value) => Value::Float(value),
            StackValueKind::F64(value) => Value::Double(value),
        }
    }

    fn into_argument(self) -> StackValueKind {
        match self {
            Value::Int(value) | Value::Ref(value) => StackValueKind::I32(value),
            Value::Long(value) => StackValueKind::I64(value),
            Value::Float(value) => StackValueKind::F32(value),
            Value::Double(value) => StackValueKind::F64(value),
            Value::Void => StackValueKind::I32(0),
        }
    }

    /// The chunks a method returning this value returns.
    fn into_result(self) -> Vec<i32> {
        match self {
            Value::Int(value) | Value::Ref(value) => vec![value],
            Value::Long(value) => i64_to_vec(value),
            Value::Float(value) => vec![value.to_bits() as i32],
            Value::Double(value) => i64_to_vec(value.to_bits() as i64),
            Value::Void => vec![],
        }
    }
}

/// Whether a value of the primitive type `from` converts to the primitive type `to` (JLS §5.1.1,
/// §5.1.2): the same type, or a widening primitive conversion.
fn widens(from: &TypeDescriptor, to: &TypeDescriptor) -> bool {
    match (Primitive::of(from), Primitive::of(to)) {
        (Some(from), Some(to)) => from.widens_to(to),
        _ => from == to,
    }
}

/// The class that boxes a value of the primitive type `type_descriptor`.
fn wrapper_class(type_descriptor: &TypeDescriptor) -> Option<&'static str> {
    Primitive::of(type_descriptor).map(Primitive::wrapper_class)
}

fn is_primitive(type_descriptor: &TypeDescriptor) -> bool {
    !matches!(
        type_descriptor,
        TypeDescriptor::Object(_) | TypeDescriptor::Array(_, _) | TypeDescriptor::Void
    )
}

/// The primitive type the class `class_name` boxes, if it is a wrapper.
fn unwrapped(class_name: &str) -> Option<TypeDescriptor> {
    Primitive::boxed_by(class_name).map(Primitive::descriptor)
}

fn class_name(type_descriptor: &TypeDescriptor) -> String {
    match type_descriptor {
        TypeDescriptor::Object(class_name) => class_name.clone(),
        other => other.to_string(),
    }
}

/// Whether the class named `to` is the class `from` or one of its supertypes.
fn assignable(from: &str, to: &str) -> bool {
    to == OBJECT || InstanceChecker::checkcast(from, to).unwrap_or(false)
}

/// Whether `asType` converts a value of type `from` to type `to`, as `MethodType.canConvert`
/// decides.
fn can_convert(from: &TypeDescriptor, to: &TypeDescriptor) -> bool {
    match (from, to) {
        (_, TypeDescriptor::Void) | (TypeDescriptor::Void, _) => true,
        _ if from == to => true,
        _ if is_primitive(from) && is_primitive(to) => widens(from, to),
        // Boxing, to the wrapper or a supertype of it.
        _ if is_primitive(from) => {
            wrapper_class(from).is_some_and(|boxed| assignable(boxed, &class_name(to)))
        }
        // Unboxing, of a type the wrapper of `to` can be cast to, or of a wrapper whose value widens
        // to `to`.
        _ if is_primitive(to) => {
            let from = class_name(from);
            wrapper_class(to).is_some_and(|boxed| assignable(boxed, &from))
                || unwrapped(&from).is_some_and(|primitive| widens(&primitive, to))
        }
        // Any reference converts to any other: it is cast at run time.
        _ => true,
    }
}

/// Converts `value` from type `from` to type `to`, as `asType` does once [`can_convert`] has said
/// it can. A conversion that fails at run time, unboxing `null` or casting a reference to a class it
/// is not, leaves its exception pending and gives `None`. A box made is held by `boxes` until it
/// drops.
fn convert(
    value: Value,
    from: &TypeDescriptor,
    to: &TypeDescriptor,
    boxes: &mut TempRootsGuard,
) -> Result<Option<Value>> {
    if *to == TypeDescriptor::Void {
        return Ok(Some(Value::Void));
    }
    if *from == TypeDescriptor::Void {
        return Ok(Some(Value::zero(to)));
    }
    match (is_primitive(from), is_primitive(to)) {
        (true, true) => Ok(Some(widen(value, from, to))),
        (true, false) => {
            let primitive = Primitive::of(from)
                .ok_or_else(|| Error::new_execution(&format!("{from} has no wrapper")))?;
            let boxed = boxes::boxed(primitive, value.into_argument())?;
            boxes.add_root(Slot::Ref(boxed));
            Ok(Some(Value::Ref(boxed)))
        }
        (false, true) => unbox(value, to),
        (false, false) => {
            let Value::Ref(reference) = value else {
                return Ok(Some(value));
            };
            let target = class_name(to);
            if reference == 0 || target == OBJECT {
                return Ok(Some(value));
            }
            let actual = HEAP.get_instance_name(reference)?;
            if InstanceChecker::checkcast(&actual, &target)? {
                Ok(Some(value))
            } else {
                set_pending_class_cast_exception(&format!(
                    "Cannot cast {} to {}",
                    actual.replace('/', "."),
                    target.replace('/', ".")
                ))?;
                Ok(None)
            }
        }
    }
}

/// `value`, of the primitive type `from`, widened to the primitive type `to`.
fn widen(value: Value, from: &TypeDescriptor, to: &TypeDescriptor) -> Value {
    let widened = match (value, Primitive::of(to)) {
        (Value::Ref(_) | Value::Void, _) | (_, None) => value,
        (value, Some(to)) => Value::of_primitive(boxes::widened(value.into_argument(), to)),
    };
    // What comes out as it went in is of the same type, or of an integral type on its way to
    // a wider one up to `int`, which an `int` holds already extended.
    debug_assert!(
        widened != value || widens(from, to),
        "{from} does not widen to {to}"
    );
    widened
}

/// The value of the box `value` as the primitive type `to`: the value of a wrapper whose primitive
/// widens to `to`, as `ValueConversions` unboxes it for `asType`, whatever the reference type the
/// box was passed as. Anything else is cast to the wrapper of `to`, which fails.
fn unbox(value: Value, to: &TypeDescriptor) -> Result<Option<Value>> {
    let Value::Ref(reference) = value else {
        return Ok(Some(value));
    };
    if reference == 0 {
        set_pending_null_pointer_exception()?;
        return Ok(None);
    }
    let unboxed = match Primitive::of(to) {
        Some(to) => boxes::unboxed(reference, to)?,
        None => None,
    };
    match unboxed {
        Some(unboxed) => Ok(Some(Value::of_primitive(unboxed))),
        None => {
            let actual = HEAP.get_instance_name(reference)?;
            set_pending_class_cast_exception(&format!(
                "Cannot cast {} to {}",
                actual.replace('/', "."),
                wrapper_class(to).unwrap_or(OBJECT).replace('/', ".")
            ))?;
            Ok(None)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_widen_only_to_wider_primitives() {
        use TypeDescriptor::*;
        assert!(widens(&Byte, &Short));
        assert!(widens(&Byte, &Double));
        assert!(widens(&Char, &Integer));
        assert!(widens(&Integer, &Long));
        assert!(widens(&Long, &Float));
        assert!(widens(&Boolean, &Boolean));
        assert!(!widens(&Integer, &Byte));
        assert!(!widens(&Byte, &Char));
        assert!(!widens(&Char, &Short));
        assert!(!widens(&Short, &Char));
        assert!(!widens(&Boolean, &Integer));
        assert!(!widens(&Integer, &Boolean));
        assert!(!widens(&Double, &Float));
    }

    #[test]
    fn should_widen_values() {
        use TypeDescriptor::*;
        assert_eq!(widen(Value::Int(-5), &Integer, &Long), Value::Long(-5));
        assert_eq!(widen(Value::Int(3), &Integer, &Double), Value::Double(3.0));
        assert_eq!(
            widen(Value::Long(1 << 40), &Long, &Float),
            Value::Float((1u64 << 40) as f32)
        );
        assert_eq!(widen(Value::Int(-1), &Byte, &Integer), Value::Int(-1));
    }

    #[test]
    fn should_take_a_long_argument_low_half_first() {
        let value = 0x1234_5678_9ABC_DEF0_i64;
        let chunks = [value as i32, (value >> 32) as i32, 7];
        let (taken, rest) = Value::take_argument(&TypeDescriptor::Long, &chunks).unwrap();
        assert_eq!(taken, Value::Long(value));
        assert_eq!(rest, &[7]);
    }

    #[test]
    fn should_return_a_long_high_half_first() {
        let value = 0x1234_5678_9ABC_DEF0_i64;
        assert_eq!(Value::Long(value).into_result(), i64_to_vec(value));
        assert_eq!(
            Value::from_result(&TypeDescriptor::Long, &i64_to_vec(value)),
            Value::Long(value)
        );
    }

    #[test]
    fn should_show_types_as_method_type_does() {
        let descriptor: MethodDescriptor =
            "(Lp/Outer$Probe;[[JI)Ljava/lang/Object;".parse().unwrap();
        assert_eq!(
            display_method_type(&descriptor),
            "(Probe,long[][],int)Object"
        );
    }

    #[test]
    fn should_show_the_types_of_an_access_after_the_handle() {
        // as the method handle of an access has them, which takes the var handle first
        let set: MethodDescriptor = "(Lp/Outer$Cell;I)V".parse().unwrap();
        assert_eq!(display_after_the_handle(&set), "(VarHandle,Cell,int)void");
        let get: MethodDescriptor = "()Ljava/lang/String;".parse().unwrap();
        assert_eq!(display_after_the_handle(&get), "(VarHandle)String");
        let of_an_array: MethodDescriptor = "([JIJJ)Z".parse().unwrap();
        assert_eq!(
            display_after_the_handle(&of_an_array),
            "(VarHandle,long[],int,long,long)boolean"
        );
    }

    #[test]
    fn should_make_a_zero_of_void_for_any_type() {
        use TypeDescriptor::*;
        assert_eq!(Value::zero(&Boolean), Value::Int(0));
        assert_eq!(Value::zero(&Char), Value::Int(0));
        assert_eq!(Value::zero(&Long), Value::Long(0));
        assert_eq!(Value::zero(&Double), Value::Double(0.0));
        assert_eq!(
            Value::zero(&Object("java/lang/Object".to_string())),
            Value::Ref(0)
        );
    }

    #[test]
    fn should_number_access_modes_as_the_jdk() {
        assert_eq!(ACCESS_MODES.len(), 31);
        assert_eq!(ACCESS_MODES[0].0, "get");
        assert_eq!(ACCESS_MODES[8].0, "compareAndSet");
        assert_eq!(ACCESS_MODES[19].0, "getAndAdd");
        assert_eq!(ACCESS_MODES[30].0, "getAndBitwiseXorAcquire");
        assert_eq!(AccessType::GetAndUpdate as i32, 4);
    }
}
