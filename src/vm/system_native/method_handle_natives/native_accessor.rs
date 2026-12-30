//! The natives that call a method and a constructor for reflection.
//!
//! The JDK calls by them until `java.lang.invoke` is in use: from then on it calls by method
//! handles, and its own Java code checks the object and the arguments of a call
//! (`DirectMethodHandleAccessor`). Here the natives check them: the same checks, in the same
//! order, refused with the same exception and the same words. One case has no words here, as
//! it has none in the native of HotSpot: null where a primitive value is asked for.

use crate::vm::error::{Error, Result};
use crate::vm::exception::pending_helpers::{
    set_pending_illegal_argument_exception,
    set_pending_illegal_argument_exception_without_message, set_pending_null_pointer_exception,
};
use crate::vm::execution_engine::executor::Executor;
use crate::vm::execution_engine::static_init::StaticInit;
use crate::vm::gc;
use crate::vm::heap::heap::HEAP;
use crate::vm::heap::java_instance::{Element, JavaInstance};
use crate::vm::helper::klass;
use crate::vm::method_area::boxes::{self, Primitive};
use crate::vm::method_area::instance_checker::InstanceChecker;
use crate::vm::method_area::java_class::JavaClass;
use crate::vm::method_area::java_method::JavaMethod;
use crate::vm::method_area::known_field::KnownField;
use crate::vm::method_area::lookup;
use crate::vm::stack::stack_value::{StackValue, StackValueKind};
use jdescriptor::TypeDescriptor;
use std::borrow::Cow;
use std::sync::Arc;

/// The fields of an object of reflection that tell which method it is of: the class that
/// declares the method, and the number of the method in that class.
struct Reflected {
    class: &'static str,
    clazz: KnownField,
    slot: KnownField,
}

static METHOD: Reflected = Reflected::of("java/lang/reflect/Method");
static CONSTRUCTOR: Reflected = Reflected::of("java/lang/reflect/Constructor");

impl Reflected {
    const fn of(class: &'static str) -> Self {
        Self {
            class,
            clazz: KnownField::new(class, "clazz"),
            slot: KnownField::new(class, "slot"),
        }
    }

    /// The method that the object `reflected_ref` refers to is of, and the class that
    /// declares it.
    fn method_of(&self, reflected_ref: i32) -> Result<(Arc<JavaClass>, Arc<JavaMethod>)> {
        let declaring = klass(self.clazz.reference(reflected_ref)?)?;
        let slot = self.slot.int(reflected_ref)?;
        let method = declaring.get_method_by_index(slot as i64)?;
        Ok((declaring, method))
    }
}

/// The method that a `Method` or a `Constructor` is of.
pub(crate) fn reflected_method(executable_ref: i32) -> Result<Arc<JavaMethod>> {
    let is_method = HEAP.get_instance_name(executable_ref)? == METHOD.class;
    let reflected = if is_method { &METHOD } else { &CONSTRUCTOR };
    let (_, method) = reflected.method_of(executable_ref)?;
    Ok(method)
}

/// `jdk.internal.reflect.DirectMethodHandleAccessor$NativeAccessor.invoke0(Ljava/lang/reflect/Method;Ljava/lang/Object;[Ljava/lang/Object;)Ljava/lang/Object;`
///
/// A static method is called as it is, whatever object comes with the call. Any other method
/// is called on the object as `invokevirtual` and `invokeinterface` call it: what runs is what
/// the class of the object has for the method.
///
/// The class that declares the method is initialized first (JVMS §5.5), before the call is
/// checked, and what its initializer throws is thrown as it is. What the method throws is the
/// cause of an `InvocationTargetException`.
///
/// The frame of the native method holds the object and the array of the arguments while the
/// method runs and while a box is made.
pub(crate) fn invoke0(method_ref: i32, obj_ref: i32, args_ref: i32) -> Result<i32> {
    let (declaring, method) = METHOD.method_of(method_ref)?;
    StaticInit::initialize_java_class(&declaring)?;

    // an exception is pending where there is nothing to call or nothing to call it with
    let Some(selected) = selected_for(&method, obj_ref)? else {
        return Ok(0);
    };
    let Some(args) = arguments(&method, args_ref)? else {
        return Ok(0);
    };
    let args = with_receiver(method.is_static(), obj_ref, args);
    let ret = Executor::invoke_method(&selected, &args).or_else(thrown_by_the_method)?;

    box_return_value(&method, &ret)
}

/// What a reflective call ends in when the method it ran ended in `error`.
///
/// An exception of the method, whatever its class, becomes the cause of a new
/// `InvocationTargetException`, which is thrown in its place: so a program tells what the
/// method threw from what refused the call. A failure of the VM itself goes on as it is, and
/// so does a call that found no room on the stack, which is not an exception yet.
///
/// The run of the method holds the exception it ended in for the instruction that the VM is
/// at, so it is held while the constructor of the new exception runs.
fn thrown_by_the_method<T>(error: Error) -> Result<T> {
    let Some(thrown_ref) = error.throwable_ref() else {
        return Err(error);
    };
    let wrapped_ref = Executor::invoke_args_constructor(
        "java/lang/reflect/InvocationTargetException",
        "<init>:(Ljava/lang/Throwable;)V",
        &[thrown_ref.into()],
        Some("wrapping what a method called by reflection threw"),
    )?;
    Err(Error::uncaught_exception(wrapped_ref))
}

/// The method that a call of `method` on the object `obj_ref` refers to runs: `method` itself
/// if it is static or nothing can override it, and otherwise what the class of the object has
/// for it, which a subclass may have overridden and an interface only declares.
///
/// `None` if the method needs an object and `obj_ref` is not one of its class. Then the
/// exception that the reference JVM throws is pending: a `NullPointerException` for no
/// object, an `IllegalArgumentException` for an object of another class.
fn selected_for(method: &Arc<JavaMethod>, obj_ref: i32) -> Result<Option<Arc<JavaMethod>>> {
    if method.is_static() {
        return Ok(Some(Arc::clone(method)));
    }
    if obj_ref == 0 {
        set_pending_null_pointer_exception()?;
        return Ok(None);
    }
    let class_of_the_object = HEAP.get_instance_name(obj_ref)?;
    if !InstanceChecker::checkcast(&class_of_the_object, method.class_name())? {
        let told = not_an_instance(&class_of_the_object, method.class_name());
        set_pending_illegal_argument_exception(&told)?;
        return Ok(None);
    }

    if method.is_never_overridden() {
        return Ok(Some(Arc::clone(method)));
    }
    let signature = method.name_signature();
    let selected = lookup::lookup_instance_method(&class_of_the_object, signature)?;
    selected.map(Some).ok_or_else(|| {
        Error::new_execution(&format!(
            "the class {class_of_the_object} has no method {signature} to call by reflection"
        ))
    })
}

/// What a call is told when its object is of the class `class_of_the_object`, which is not
/// the class `declaring` of the method nor one below it. The classes are named as
/// `Class.getName` names them.
fn not_an_instance(class_of_the_object: &str, declaring: &str) -> String {
    format!(
        "object of type {} is not an instance of {}",
        class_of_the_object.replace('/', "."),
        declaring.replace('/', ".")
    )
}

/// What a call is told when it has `given` arguments for a method that takes `expected`.
fn wrong_number_of_arguments(given: usize, expected: usize) -> String {
    format!("wrong number of arguments: {given} expected: {expected}")
}

/// What a call is told when an argument is not of the type of its parameter.
const ARGUMENT_TYPE_MISMATCH: &str = "argument type mismatch";

/// The arguments of a reflective call as the method takes them: those given, after the object
/// the method is called on. A static method is called on none, and the object that comes with
/// such a call is left out.
fn with_receiver(is_static: bool, obj_ref: i32, args: Vec<StackValueKind>) -> Vec<StackValueKind> {
    if is_static {
        return args;
    }
    let mut with_receiver = Vec::with_capacity(args.len() + 1);
    with_receiver.push(StackValueKind::I32(obj_ref));
    with_receiver.extend(args);
    with_receiver
}

/// The arguments in the array `args_ref` as `method` takes them, each as a value of the type
/// of its parameter. No array is no arguments.
///
/// `None` if they are not what the method takes: not as many as its parameters, or one of
/// them not of the type of its parameter. Then an `IllegalArgumentException` is pending.
fn arguments(method: &JavaMethod, args_ref: i32) -> Result<Option<Vec<StackValueKind>>> {
    let parameters = method.get_method_descriptor().parameter_types();
    let given = match args_ref {
        0 => 0,
        _ => HEAP.get_array_len(args_ref)? as usize,
    };
    if given != parameters.len() {
        let told = wrong_number_of_arguments(given, parameters.len());
        set_pending_illegal_argument_exception(&told)?;
        return Ok(None);
    }

    let mut arguments = Vec::with_capacity(parameters.len());
    for (index, parameter) in parameters.iter().enumerate() {
        let Some(Element::Narrow(given)) = HEAP.get_array_element(args_ref, index as i32)? else {
            return Err(Error::new_execution(&format!(
                "no argument {index} of a reflective call of {}",
                method.name_signature()
            )));
        };
        let Some(argument) = as_parameter(given, parameter)? else {
            return Ok(None);
        };
        arguments.push(argument);
    }
    Ok(Some(arguments))
}

/// The object `given` refers to as a value of the type `parameter`.
///
/// For a primitive type, that is the value in the box, which can be of a narrower type
/// (JLS §5.1.2): a `Short` goes for an `int`. For a class, an interface or an array, it is
/// the object itself, which must be of that type, or null.
///
/// `None` if the object does not go as that type. Then an `IllegalArgumentException` is
/// pending.
fn as_parameter(given: i32, parameter: &TypeDescriptor) -> Result<Option<StackValueKind>> {
    let argument = match Primitive::of(parameter) {
        Some(_) if given == 0 => {
            set_pending_illegal_argument_exception_without_message()?;
            return Ok(None);
        }
        Some(primitive) => boxes::unboxed(given, primitive)?,
        None if is_of(given, parameter)? => Some(StackValueKind::I32(given)),
        None => None,
    };
    if argument.is_none() {
        set_pending_illegal_argument_exception(ARGUMENT_TYPE_MISMATCH)?;
    }
    Ok(argument)
}

/// Whether the object `reference` refers to goes where the reference type `asked` is asked
/// for: null does, and an object of that type.
fn is_of(reference: i32, asked: &TypeDescriptor) -> Result<bool> {
    if reference == 0 {
        return Ok(true);
    }
    let Some(asked) = class_asked_for(asked) else {
        return Ok(true);
    };
    InstanceChecker::checkcast(&HEAP.get_instance_name(reference)?, &asked)
}

/// The class that an object must be of to go where the reference type `asked` is asked for,
/// by the name the VM has for it. `None` where any object goes.
fn class_asked_for(asked: &TypeDescriptor) -> Option<Cow<'_, str>> {
    match asked {
        TypeDescriptor::Object(class) if class == "java/lang/Object" => None,
        TypeDescriptor::Object(class) => Some(Cow::Borrowed(class)),
        array => Some(Cow::Owned(array.to_string())),
    }
}

/// Turns the raw result slots of a reflective call into the `Object` that `Method.invoke` returns:
/// the wrapper of a primitive, `null` for `void`, or the reference itself.
fn box_return_value(method: &JavaMethod, ret: &[i32]) -> Result<i32> {
    let return_type = method.get_method_descriptor().return_type();
    let Some(primitive) = Primitive::of(return_type) else {
        return Ok(match return_type {
            TypeDescriptor::Void => 0,
            _ => ret[0],
        });
    };
    let value = match primitive {
        Primitive::Float => StackValueKind::F32(f32::from_vec(ret)),
        Primitive::Long => StackValueKind::I64(i64::from_vec(ret)),
        Primitive::Double => StackValueKind::F64(f64::from_vec(ret)),
        _ => StackValueKind::I32(ret[0]),
    };

    boxes::boxed(primitive, value)
}

/// `jdk.internal.reflect.DirectConstructorHandleAccessor$NativeAccessor.newInstance0(Ljava/lang/reflect/Constructor;[Ljava/lang/Object;)Ljava/lang/Object;`
///
/// The class is initialized first, and what the constructor throws is the cause of an
/// `InvocationTargetException`, as for [`invoke0`].
///
/// The object is one Java asks for, and held to the limit of the heap like what `new` makes.
/// Making room may collect: the frame of the native method holds the constructor and its
/// arguments meanwhile.
pub(crate) fn new_instance0(constructor_ref: i32, args_ref: i32) -> Result<i32> {
    let (declaring, constructor) = CONSTRUCTOR.method_of(constructor_ref)?;
    StaticInit::initialize_java_class(&declaring)?;
    let Some(args) = arguments(&constructor, args_ref)? else {
        return Ok(0);
    };
    gc::make_room(declaring.instance_size()?)?;

    // the frame of the constructor holds the new object, as the object it is called on
    let instance_ref = HEAP.create_instance(JavaInstance::new(declaring.layout()?));
    let args = with_receiver(false, instance_ref, args);
    Executor::invoke_method(&constructor, &args).or_else(thrown_by_the_method)?;
    Ok(instance_ref)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn told(args: &[StackValueKind]) -> String {
        format!("{args:?}")
    }

    #[test]
    fn should_put_the_object_before_the_arguments_of_an_instance_method() {
        let args = vec![StackValueKind::I32(5), StackValueKind::I64(1 << 40)];
        let taken = with_receiver(false, 77, args);
        assert_eq!(told(&taken), "[I32(77), I32(5), I64(1099511627776)]");

        assert_eq!(told(&with_receiver(false, 77, Vec::new())), "[I32(77)]");
    }

    #[test]
    fn should_leave_the_object_out_of_a_call_of_a_static_method() {
        // with no object, and with one that comes with the call all the same
        let args = vec![StackValueKind::F64(2.5)];
        assert_eq!(told(&with_receiver(true, 0, args.clone())), "[F64(2.5)]");
        assert_eq!(told(&with_receiver(true, 77, args)), "[F64(2.5)]");
        assert_eq!(told(&with_receiver(true, 77, Vec::new())), "[]");
    }

    #[test]
    fn should_pass_on_a_failure_that_is_not_an_exception_of_the_method() {
        // a failure of the VM itself, and a call that found no room on the stack: nothing of
        // the method to wrap, and no Java code is run for them
        let failed: Result<i32> = thrown_by_the_method(Error::new_execution("no such slot"));
        let failure = failed.unwrap_err();
        assert!(!failure.is_uncaught_exception());
        assert_eq!(failure.to_string(), "Execution Error: no such slot");

        let overflow: Result<i32> = thrown_by_the_method(Error::stack_overflow());
        assert!(overflow.unwrap_err().is_stack_overflow());
    }

    #[test]
    fn should_tell_a_call_what_is_wrong_in_the_words_of_the_jdk() {
        assert_eq!(
            wrong_number_of_arguments(0, 1),
            "wrong number of arguments: 0 expected: 1"
        );
        assert_eq!(
            wrong_number_of_arguments(3, 2),
            "wrong number of arguments: 3 expected: 2"
        );

        // the classes by the names that Class.getName gives them
        assert_eq!(
            not_an_instance("java/lang/String", "samples/reflection/Shape$Inner"),
            "object of type java.lang.String is not an instance of samples.reflection.Shape$Inner"
        );
        assert_eq!(
            not_an_instance("[Ljava/lang/String;", "java/util/List"),
            "object of type [Ljava.lang.String; is not an instance of java.util.List"
        );
        assert_eq!(
            not_an_instance("[I", "Top"),
            "object of type [I is not an instance of Top"
        );
    }

    #[test]
    fn should_name_the_class_that_a_parameter_asks_for() {
        let asked = |descriptor: &str| {
            let parameter: TypeDescriptor = descriptor.parse().unwrap();
            class_asked_for(&parameter).map(Cow::into_owned)
        };

        // any object goes for an Object
        assert_eq!(asked("Ljava/lang/Object;"), None);
        assert_eq!(
            asked("Ljava/lang/String;").as_deref(),
            Some("java/lang/String")
        );
        assert_eq!(
            asked("Ljava/lang/Runnable;").as_deref(),
            Some("java/lang/Runnable")
        );

        // an array by its descriptor, and an array of objects is not any object
        assert_eq!(asked("[I").as_deref(), Some("[I"));
        assert_eq!(
            asked("[[Ljava/lang/String;").as_deref(),
            Some("[[Ljava/lang/String;")
        );
        assert_eq!(
            asked("[Ljava/lang/Object;").as_deref(),
            Some("[Ljava/lang/Object;")
        );
    }
}
