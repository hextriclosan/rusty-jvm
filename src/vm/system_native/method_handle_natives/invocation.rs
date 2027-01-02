use crate::vm::error::{Error, Result};
use crate::vm::exception::pending_helpers::{
    set_pending_null_pointer_exception_of_no_instruction,
    set_pending_null_pointer_exception_with_message, set_pending_wrong_method_type_exception,
};
use crate::vm::execution_engine::common::last_frame_mut;
use crate::vm::execution_engine::executor::Executor;
use crate::vm::execution_engine::invoker::{invoke, Arguments, SignatureOrigin};
use crate::vm::execution_engine::static_init::StaticInit;
use crate::vm::gc;
use crate::vm::heap::heap::HEAP;
use crate::vm::heap::java_instance::{ClassKey, HeapValue, JavaInstance};
use crate::vm::heap::layout::{Kind as FieldKind, WORD_BYTES};
use crate::vm::helper::{i32toi64, klass, vec_to_i64};
use crate::vm::jni::java_thread::JavaThread;
use crate::vm::method_area::java_class::JavaClass;
use crate::vm::method_area::java_method::JavaMethod;
use crate::vm::method_area::known_field::KnownField;
use crate::vm::method_area::loaded_classes::CLASSES;
use crate::vm::method_area::lookup;
use crate::vm::method_area::method_area::with_method_area;
use crate::vm::method_area::method_refs::MethodRef;
use crate::vm::stack::slot::Slot;
use crate::vm::system_native::method_handle_natives::member_name::MemberName;
use crate::vm::system_native::method_handle_natives::method_type::MethodType;
use crate::vm::system_native::method_handle_natives::types::ReferenceKind;
use crate::vm::system_native::method_handle_natives::types::ReferenceKind::*;
use crate::vm::system_native::method_handle_natives::var_handle::display_method_type;
use once_cell::sync::Lazy;
use std::env;
use std::sync::Arc;

const METHOD_HANDLE: &str = "java/lang/invoke/MethodHandle";
const DIRECT_METHOD_HANDLE: &str = "java/lang/invoke/DirectMethodHandle";
const BOUND_METHOD_HANDLE: &str = "java/lang/invoke/BoundMethodHandle";
const OF_ONE_OBJECT: &str = "java/lang/invoke/BoundMethodHandle$Species_L";
const CALL_SITE: &str = "java/lang/invoke/CallSite";
const MUTABLE_CALL_SITE: &str = "java/lang/invoke/MutableCallSite";

/// What a call through a method handle reads of the handle each time: found once, each of them.
static INSTANCE_CLASS: KnownField = KnownField::new(
    "java/lang/invoke/DirectMethodHandle$Constructor",
    "instanceClass",
);
static MEMBER: KnownField = KnownField::new(DIRECT_METHOD_HANDLE, "member");
static CLASS_OF_THE_MEMBER: KnownField = KnownField::new("java/lang/invoke/MemberName", "clazz");
/// Where the field of a handle is: in an instance, or among the static fields of its class.
static FIELD_OFFSET: KnownField = KnownField::new(
    "java/lang/invoke/DirectMethodHandle$Accessor",
    "fieldOffset",
);
static STATIC_OFFSET: KnownField = KnownField::new(
    "java/lang/invoke/DirectMethodHandle$StaticAccessor",
    "staticOffset",
);
/// What a handle returns that returns the same object each time: a handle with a form, with that
/// object bound to it.
static BOUND: KnownField = KnownField::new(OF_ONE_OBJECT, "argL0");
static TYPE: KnownField = KnownField::new(METHOD_HANDLE, "type");
static FORM: KnownField = KnownField::new(METHOD_HANDLE, "form");
static VMENTRY: KnownField = KnownField::new("java/lang/invoke/LambdaForm", "vmentry");

static DEBUG_SPECIES_PRINTING: Lazy<bool> =
    Lazy::new(|| env::var("DEBUG_SPECIES_PRINTING").is_ok());

/// How a handle is called, which the class of the handle tells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// A handle of a member of a class: called by what its member is.
    Direct,
    /// A handle with a form: called by the method that its form was compiled to.
    WithForm,
    /// A call site that is asked for its target, which is called in its place.
    MutableCallSite,
    /// No handle that the VM calls.
    Other,
}

/// How far below `java.lang.Object` a class is that extends `MethodHandle`, or `CallSite`.
const BELOW_METHOD_HANDLE: usize = 2;

impl Kind {
    /// Of the handle `handle_ref`. A class has the classes above it for good, each at its
    /// place below `Object`: the classes that an instance has at the first places tell, with
    /// no name copied or looked up ([`Layout::class_at`](crate::vm::heap::layout::Layout::class_at)).
    fn of(handle_ref: i32) -> Self {
        let kind = HEAP.inspect(handle_ref, |object| match object {
            HeapValue::Object(handle) => Self::of_classes(|depth| handle.class_at(depth)),
            HeapValue::Arr(_) => Kind::Other,
        });
        kind.unwrap_or(Kind::Other)
    }

    /// Of a handle of a class that has the class `class_at(depth)` at `depth` classes below
    /// `java.lang.Object`.
    fn of_classes<'a>(class_at: impl Fn(usize) -> Option<&'a str>) -> Self {
        match (
            class_at(BELOW_METHOD_HANDLE - 1),
            class_at(BELOW_METHOD_HANDLE),
        ) {
            // the handle of a member itself, and its kinds for a constructor, a field and the
            // others
            (Some(METHOD_HANDLE), Some(DIRECT_METHOD_HANDLE)) => Kind::Direct,
            // every other handle has a form: a bound handle of any species, a simple one, one
            // that collects its last arguments, one that stands for another
            (Some(METHOD_HANDLE), _) => Kind::WithForm,
            // the class itself: a class below it has a target of its own kind
            (Some(CALL_SITE), Some(MUTABLE_CALL_SITE))
                if class_at(BELOW_METHOD_HANDLE + 1).is_none() =>
            {
                Kind::MutableCallSite
            }
            _ => Kind::Other,
        }
    }
}

/// `MethodHandle.invoke`: calls the handle `handle_ref` on `method_args`, from the place in
/// the code that `call_site` is the constant of.
///
/// A call that is written with the types of the handle goes as `invokeExact` does. The JDK
/// has one `MethodType` object for a type, so the handle is of the types of the call if its
/// type is the object that the place has for its own: that look is all that most calls pay.
///
/// Any other call goes by the handle that `MethodHandle.asType` makes of this one for the
/// types of the call, which is Java code of the JDK. That handle boxes, unboxes, widens and
/// casts the arguments and the result, and collects the last arguments for a method with a
/// variable number of them. For a call that cannot be converted `asType` throws a
/// `WrongMethodTypeException`. The JDK keeps the last handle that `asType` made with the
/// handle it made it of.
pub(crate) fn invoke_generic(
    handle_ref: i32,
    call_site: &MethodRef,
    method_args: &[i32],
) -> Result<()> {
    let Some(type_of_the_call) = type_of_the_call(call_site)? else {
        return invoke_exact(handle_ref, method_args);
    };
    if TYPE.reference(handle_ref)? == type_of_the_call {
        return invoke_exact(handle_ref, method_args);
    }

    // The handle that is called in the place of this one is held for the thread until the
    // instruction is done, as everything is that Java returns to the VM.
    let converted = Executor::invoke_non_static_method(
        METHOD_HANDLE,
        "asType:(Ljava/lang/invoke/MethodType;)Ljava/lang/invoke/MethodHandle;",
        handle_ref,
        &[type_of_the_call.into()],
    )?[0];
    invoke_exact(converted, method_args)
}

/// `MethodHandle.invokeExact`: calls the handle `handle_ref` on `method_args`, from the place
/// in the code that `call_site` is the constant of.
///
/// The place has to be written with the types of the handle. A call with other types is
/// refused with a `WrongMethodTypeException` that tells both, as the reference JVM refuses it:
/// its arguments are not what the method of the handle takes.
pub(crate) fn invoke_exactly(
    handle_ref: i32,
    call_site: &MethodRef,
    method_args: &[i32],
) -> Result<()> {
    if let Some(type_of_the_call) = type_of_the_call(call_site)? {
        let type_of_the_handle = TYPE.reference(handle_ref)?;
        if type_of_the_handle != type_of_the_call {
            let of_the_handle = MethodType::new(type_of_the_handle)?;
            let of_the_handle = format!(
                "{}{}",
                of_the_handle.ptype_names(),
                of_the_handle.rtype_name()
            );
            return set_pending_wrong_method_type_exception(&format!(
                "handle's method type {} but found {}",
                display_method_type(&of_the_handle.parse()?),
                display_method_type(call_site.types_of_the_call()?),
            ));
        }
    }
    invoke_exact(handle_ref, method_args)
}

/// The `MethodType` object of the types that a call by `call_site` is written with. The Java
/// code of the JDK makes it the first time, from the descriptor of the constant. The VM keeps
/// it from then on, and the constant has its reference.
///
/// `None` where the JDK could not make it: it finds the classes of the descriptor by their
/// names, with the class loader of the program, which does not find every class that a place
/// in the code can name. The call then goes on with no type to compare with, as it is.
pub(super) fn type_of_the_call(call_site: &MethodRef) -> Result<Option<i32>> {
    if let Some(kept) = call_site.type_of_the_call() {
        return Ok(kept);
    }
    let (_, descriptor) = call_site.signature().split_once(':').ok_or_else(|| {
        Error::new_execution(&format!(
            "no descriptor in the signature {}",
            call_site.signature()
        ))
    })?;
    let made = match with_method_area(|area| area.method_types().of(descriptor)) {
        Ok(method_type_ref) => Some(method_type_ref),
        Err(error) if error.throwable_ref().is_some() => None,
        Err(error) => return Err(error),
    };
    call_site.keep_type_of_the_call(made);
    Ok(made)
}

pub fn invoke_exact(handle_ref: i32, method_args: &[i32]) -> Result<()> {
    match Kind::of(handle_ref) {
        Kind::Direct => direct_method_handle_invocation(handle_ref, method_args),
        Kind::WithForm => bound_method_handle_invocation(handle_ref, method_args),
        Kind::MutableCallSite => mutable_call_site_invocation(handle_ref, method_args),
        Kind::Other => unimplemented!(
            "invoke_exact: handle: {} is not supported",
            HEAP.get_instance_name(handle_ref)?
        ),
    }
}

/// The object that is bound to the handle `handle_ref`, if it is one with an object and nothing
/// else. A handle that `MethodHandles.constant` made returns that object.
pub(crate) fn constant_of(handle_ref: i32) -> Result<Option<i32>> {
    if HEAP.get_instance_name(handle_ref)? != OF_ONE_OBJECT {
        return Ok(None);
    }
    BOUND.reference(handle_ref).map(Some)
}

/// The constructor that the handle `handle_ref` calls on a new object, with the class of the object,
/// if it is a handle of a constructor of that class.
pub(crate) fn constructor_called_by(
    handle_ref: i32,
) -> Result<Option<(Arc<JavaClass>, Arc<JavaMethod>)>> {
    if Kind::of(handle_ref) != Kind::Direct {
        return Ok(None);
    }
    let member_name_ref = MEMBER.reference(handle_ref)?;
    if MemberName::reference_kind_of(member_name_ref)? != REF_newInvokeSpecial {
        return Ok(None);
    }
    let class = klass(INSTANCE_CLASS.reference(handle_ref)?)?;
    let resolved = MemberName::resolved_method_of(member_name_ref)?;
    Ok(resolved
        .filter(|(declared_by, _)| Arc::ptr_eq(declared_by, &class))
        .map(|(_, constructor)| (class, Arc::clone(constructor))))
}

fn direct_method_handle_invocation(handle_ref: i32, method_args: &[i32]) -> Result<()> {
    let member_name_ref = MEMBER.reference(handle_ref)?;
    // A handle of a method is called by what its member was resolved to, which is read off the
    // member by where it is: the member is not read as a whole, with its names, for each call.
    let reference_kind = MemberName::reference_kind_of(member_name_ref)?;
    // A member of an object is called on one. The JDK checks the receiver of a handle in Java
    // code that the VM does not run, so the VM throws what that code throws.
    let on_an_object = matches!(
        reference_kind,
        REF_invokeVirtual | REF_invokeInterface | REF_invokeSpecial | REF_getField | REF_putField
    );
    if on_an_object && method_args.first() == Some(&0) {
        return no_receiver(reference_kind, member_name_ref);
    }
    // Deserialization makes an object of a class by a constructor of a superclass of it: the handle
    // has the class, and its member the constructor.
    let of_the_object = match reference_kind {
        REF_newInvokeSpecial => {
            let class = klass(INSTANCE_CLASS.reference(handle_ref)?)?;
            StaticInit::initialize_java_class(&class)?;
            Some(class)
        }
        _ => None,
    };
    let of_the_object = of_the_object.as_deref();
    if matches!(
        reference_kind,
        REF_invokeVirtual
            | REF_invokeInterface
            | REF_invokeStatic
            | REF_invokeSpecial
            | REF_newInvokeSpecial
    ) {
        if let Some((class, method)) = MemberName::resolved_method_of(member_name_ref)? {
            // A virtual call of a method of a polymorphic signature looks for what the member
            // names, which is not what the method is declared as: by the names, below.
            if reference_kind != REF_invokeVirtual || !method.is_polymorphic_signature() {
                if matches!(reference_kind, REF_invokeStatic | REF_newInvokeSpecial) {
                    StaticInit::initialize_java_class(class)?;
                }
                return invoke_resolved_method(
                    reference_kind,
                    of_the_object,
                    method,
                    None,
                    method_args,
                );
            }
        }
    }

    if matches!(reference_kind, REF_getStatic | REF_putStatic) {
        let class = klass(CLASS_OF_THE_MEMBER.reference(member_name_ref)?)?;
        StaticInit::initialize_java_class(&class)?;
    }
    if matches!(
        reference_kind,
        REF_getField | REF_putField | REF_getStatic | REF_putStatic
    ) {
        return access_a_field(reference_kind, handle_ref, method_args);
    }

    let member_name = MemberName::new(member_name_ref)?;
    if matches!(reference_kind, REF_invokeStatic | REF_newInvokeSpecial) {
        StaticInit::initialize(member_name.class_name())?;
    }
    invoke_exact_method(&member_name, of_the_object, method_args)
}

/// Leaves the `NullPointerException` of a handle that was called on no object for the caller
/// to throw. It has no message, but for a method of an interface, where the JDK tells the
/// member: `Cannot invoke Shape.name()String/invokeInterface with null receiver`.
fn no_receiver(reference_kind: ReferenceKind, member_name_ref: i32) -> Result<()> {
    if reference_kind != REF_invokeInterface {
        return set_pending_null_pointer_exception_of_no_instruction();
    }

    let member_name = MemberName::new(member_name_ref)?;
    let method_type = MethodType::new(member_name.type_obj_ref())?;
    let descriptor = format!("{}{}", method_type.ptype_names(), method_type.rtype_name());
    set_pending_null_pointer_exception_with_message(&format!(
        "Cannot invoke {}.{}{}/invokeInterface with null receiver",
        member_name.class_name().replace('/', "."),
        member_name.name(),
        display_method_type(&descriptor.parse()?),
    ))
}

fn bound_method_handle_invocation(handle_ref: i32, method_args: &[i32]) -> Result<()> {
    if *DEBUG_SPECIES_PRINTING {
        print_species(handle_ref, 0)?;
    }

    // What the form of the handle is compiled to is the method its entry was resolved to,
    // which is read off the entry by where it is. An entry that was not resolved is looked for
    // by its names.
    let vmentry_ref = VMENTRY.reference(FORM.reference(handle_ref)?)?;
    let by_its_names;
    let method_to_invoke: &JavaMethod = match MemberName::resolved_method_of(vmentry_ref)? {
        Some((_class, method)) => method,
        None => {
            by_its_names = entry_by_its_names(vmentry_ref)?;
            &by_its_names
        }
    };

    let new_args = Arguments::with(handle_ref, method_args);

    // Re-enter the interpreter on the current top segment. The borrow is released as soon as
    // `invoke` pushes the target's frame (for a Java target it does not resume the loop), so it
    // never nests with another top-segment borrow.
    JavaThread::with_top_frames_mut(|stack_frames| {
        invoke(
            stack_frames,
            method_to_invoke.name_signature(),
            SignatureOrigin::ResolvedMethod,
            &new_args,
            method_to_invoke,
            method_to_invoke.class_name(),
        )
    })?
}

/// The method the entry of a form names, by the name and the type the `MemberName` that
/// `vmentry_ref` refers to has: one of the methods its class declares.
fn entry_by_its_names(vmentry_ref: i32) -> Result<Arc<JavaMethod>> {
    let member_name = MemberName::new(vmentry_ref)?;
    let class_name_to_load = member_name.class_name();

    // todo: hide this block into MemberName struct
    let type_obj_ref = member_name.type_obj_ref();
    let method_type = MethodType::new(type_obj_ref)?;
    let method_name = member_name.name();
    let ptype_names = method_type.ptype_names();
    let rtype_name = method_type.rtype_name();
    let full_method_signature = format!("{method_name}:{ptype_names}{rtype_name}");

    let klass = CLASSES.get(class_name_to_load)?;
    let found = klass
        .get_methods()
        .find_map(|(_, m)| (m.name_signature() == full_method_signature).then(|| Arc::clone(m)));
    found.ok_or_else(|| {
        Error::new_execution(&format!(
            "bound_method_handle_invocation: {full_method_signature} not found"
        ))
    })
}

fn print_species(handle_ref: i32, indent: usize) -> Result<()> {
    let ind = " ".repeat(indent * 2);
    let handle_name = HEAP.get_instance_name(handle_ref)?;
    eprint!("{ind}{handle_name} ");
    if handle_name.starts_with(DIRECT_METHOD_HANDLE) {
        let member_name_ref = HEAP.get_object_field_value(handle_ref, &handle_name, "member")?[0];
        let member_name = MemberName::new(member_name_ref)?;
        eprintln!("{}.{}", member_name.class_name(), member_name.name());
    } else if handle_name.starts_with(BOUND_METHOD_HANDLE) {
        let string = handle_name.replace("java/lang/invoke/BoundMethodHandle$Species_", "");
        let args_name = string
            .chars()
            .enumerate()
            .map(|(i, c)| (format!("arg{c}{i}"), c))
            .collect::<Vec<_>>();

        eprintln!();
        for (c, type_) in args_name {
            match type_ {
                'L' => {
                    let arg_ref = HEAP.get_object_field_value(handle_ref, &handle_name, &c)?[0];
                    print_species(arg_ref, indent + 1)?;
                }
                'J' => {
                    let raw = HEAP.get_object_field_value(handle_ref, &handle_name, &c)?;
                    let long = vec_to_i64(&raw);
                    eprintln!("{ind}  long={long}")
                }
                _ => todo!("print_species: handle_name: {handle_name} type: {type_} is not implemented yet"),
            }
        }
    } else if handle_name == "java/lang/invoke/MethodType" {
        let type_obj_ref = handle_ref;
        let method_type = MethodType::new(type_obj_ref)?;

        eprintln!(
            "{ind}  MethodType: ptype_names={}, rtype_name={}",
            method_type.ptype_names(),
            method_type.rtype_name()
        );
    } else if handle_name == MUTABLE_CALL_SITE {
        let target_ref =
            Executor::invoke_non_static_method(&handle_name, "getTarget", handle_ref, &[])?[0];
        print_species(target_ref, indent + 1)?;
    } else {
        unimplemented!(
            "print_species: handle_name: {} is not supported",
            handle_name
        );
    }

    Ok(())
}

fn mutable_call_site_invocation(mutable_call_site_ref: i32, method_args: &[i32]) -> Result<()> {
    let target_ref = Executor::invoke_non_static_method(
        MUTABLE_CALL_SITE,
        "getTarget",
        mutable_call_site_ref,
        &[],
    )?[0];
    invoke_exact(target_ref, method_args)
}

/// Calls the method of `member_name`, read as a whole, with its names: what a virtual call
/// looks for is the name and the type the member has.
fn invoke_exact_method(
    member_name: &MemberName,
    of_the_object: Option<&JavaClass>,
    method_args: &[i32],
) -> Result<()> {
    let (_, resolved_method_to_invoke) = extract_resolved(member_name)?;

    let reference_kind = member_name.reference_kind();
    let named = if matches!(reference_kind, REF_invokeVirtual | REF_invokeInterface) {
        let type_obj_ref = member_name.type_obj_ref();
        let method_type = MethodType::new(type_obj_ref)?;
        let method_name = member_name.name();
        let ptype_names = method_type.ptype_names();
        let rtype_name = method_type.rtype_name();
        Some(format!("{method_name}:{ptype_names}{rtype_name}"))
    } else {
        None
    };
    invoke_resolved_method(
        reference_kind,
        of_the_object,
        &resolved_method_to_invoke,
        named.as_deref(),
        method_args,
    )
}

/// Calls `resolved`, the method a member of the kind `reference_kind` was resolved to, with
/// `method_args`, on a new object of the class `of_the_object` if it is a constructor: the method itself, or for a call of a virtual method
/// or of a method of an interface what the class of the receiver has for it. Such a call
/// looks for `named`, the name and the type the member has, or else for what the method is
/// declared as.
fn invoke_resolved_method(
    reference_kind: ReferenceKind,
    of_the_object: Option<&JavaClass>,
    resolved: &Arc<JavaMethod>,
    named: Option<&str>,
    method_args: &[i32],
) -> Result<()> {
    // todo: merge me with opcodes logic including proper exception handling
    // todo: cover functionality below with test within MethodHandleExample
    // What is called is the method as it is, with the arguments as they came, for every kind
    // but two: neither is copied for a call.
    let of_the_receiver;
    let with_the_instance;
    let (method_to_invoke, method_args): (&JavaMethod, &[i32]) = match reference_kind {
        // nothing overrides a private method, a final one or a constructor: the class of the
        // receiver is not asked, which may have a method of its own by that name
        REF_invokeVirtual | REF_invokeInterface if resolved.is_never_overridden() => {
            (resolved, method_args)
        }
        REF_invokeVirtual | REF_invokeInterface => {
            let receiver = *method_args
                .first()
                .ok_or_else(|| Error::new_execution("Error getting reference from method_args"))?;
            let full_method_signature = named.unwrap_or_else(|| resolved.name_signature());
            of_the_receiver = method_of_the_receiver(receiver, full_method_signature)?;
            (&of_the_receiver, method_args)
        }
        REF_invokeSpecial | REF_invokeStatic => (resolved, method_args),
        REF_newInvokeSpecial => {
            let class = of_the_object
                .ok_or_else(|| Error::new_execution("a constructor is called for no class"))?;
            with_the_instance = mimic_new(class, method_args)?;
            (resolved, &with_the_instance)
        }
        REF_getField | REF_putField | REF_getStatic | REF_putStatic => {
            unreachable!(
                "Reference kind `{:?}` is not supposed to be used with invoke_exact_method",
                reference_kind
            );
        }
    };

    // Re-enter the interpreter on the current top segment; the borrow lasts only for the frame
    // push (see `bound_method_handle_invocation`).
    JavaThread::with_top_frames_mut(|stack_frames| {
        invoke(
            stack_frames,
            method_to_invoke.name_signature(),
            SignatureOrigin::ResolvedMethod,
            method_args,
            method_to_invoke,
            method_to_invoke.class_name(),
        )
    })?
}

/// What the class of the object `receiver` has for the method of the name and the type
/// `full_method_signature`, as a virtual call asks.
///
/// The class of an instance is at the place of its id, with its table of methods: no name of
/// a class is copied or looked up. A method that the table has not, and the method of an
/// array, is looked for by the name of the class.
fn method_of_the_receiver(receiver: i32, full_method_signature: &str) -> Result<Arc<JavaMethod>> {
    if let Some(ClassKey::Instance(klass_id)) = HEAP.class_key(receiver) {
        if let Some(method) = CLASSES
            .by_id(klass_id)?
            .vtable()?
            .get(full_method_signature)
        {
            return Ok(Arc::clone(method));
        }
    }

    let instance_type_class_name = HEAP.get_instance_name(receiver)?;
    lookup::lookup_instance_method(&instance_type_class_name, full_method_signature)?.ok_or_else(
        || {
            Error::new_constant_pool(&format!(
                "invoke_exact_method: Error getting instance type JavaMethod by class name {instance_type_class_name} and full signature {full_method_signature} getting virtual_method"
            ))
        },
    )
}

/// Extracts the resolved method name and its class from the `MemberName`.
/// Returns a tuple containing the class and an `Arc` to the `JavaMethod`.
///
/// Depending on reference_kind returned values will be used in different ways:
/// - REF_invokeVirtual: exact implementation of the method will be invoked by the instance type (which is got from the first argument of the method)
/// - REF_invokeSpecial: exact implementation of the method will be invoked by the class that declares the method (or its superclass(es))
/// - REF_invokeStatic: exact implementation of the method will be invoked by the class that declares the method
/// - REF_invokeInterface: exact implementation of the method will be invoked by the class that implements the interface
/// - REF_newInvokeSpecial: the method will be invoked by the class that declares the method, but the first argument will be an instance of the class that declares the method
fn extract_resolved(member_name: &MemberName) -> Result<(Arc<JavaClass>, Arc<JavaMethod>)> {
    let resolved_method_name = member_name.method().ok_or_else(|| {
        Error::new_execution(&format!("field `method` not found in {member_name:?}"))
    })?;

    let vmholder_class_ref = resolved_method_name.vmholder();
    let klass = klass(vmholder_class_ref)?;

    let method_index = resolved_method_name.vmtarget();
    let method_to_invoke = klass.get_method_by_index(method_index)?;
    Ok((klass, method_to_invoke))
}

/// Makes an instance of `class`, which is initialized, puts it on the operand stack of the caller, and
/// returns the arguments of its constructor: the instance, and then `method_args`.
fn mimic_new(class: &JavaClass, method_args: &[i32]) -> Result<Arguments> {
    // bellow we mimic the behavior of the NEW opcode
    let instance_with_default_fields = JavaInstance::new(class.layout()?);

    // Like `new`, with room made on the heap first, which may collect: the arguments of the
    // call are held by whoever called the handle, in a frame or a temporary root scope.
    gc::make_room(instance_with_default_fields.size())?;
    let instanceref = HEAP.create_instance(instance_with_default_fields);

    JavaThread::with_top_frames_mut(|stack_frames| {
        last_frame_mut(stack_frames)?.push(Slot::Ref(instanceref))
    })??; // NEW opcode, including the reference tag it pushes

    Ok(Arguments::with(instanceref, method_args))
}

/// Reads the field of the handle `handle_ref`, or writes it, by what the handle has of the field:
/// where it is. The member is not read, with its names.
///
/// The arguments are the object, for a field of an instance, and then the value to write, as a
/// call of a method has them. A value that is read goes onto the operand stack of the caller, as
/// `getfield` and `getstatic` have it there.
fn access_a_field(
    reference_kind: ReferenceKind,
    handle_ref: i32,
    method_args: &[i32],
) -> Result<()> {
    match reference_kind {
        REF_getField | REF_putField => {
            let (instance_ref, value) = method_args
                .split_first()
                .ok_or_else(|| Error::new_execution("a field is accessed of no object"))?;
            let word = i64::from(FIELD_OFFSET.int(handle_ref)?) / WORD_BYTES;
            access_a_field_of(*instance_ref, word as usize, reference_kind, value)
        }
        _ => {
            // the class of the field, which is initialized, and not a class below it
            let holder = klass(CLASS_OF_THE_MEMBER.reference(MEMBER.reference(handle_ref)?)?)?;
            let field = holder.get_static_field_by_offset(STATIC_OFFSET.long(handle_ref)?)?;
            match reference_kind {
                REF_getStatic => push_word(field.kind(), field.word()),
                _ => {
                    field.set_word(word_of_an_argument(field.kind(), method_args));
                    Ok(())
                }
            }
        }
    }
}

/// Reads the word `word` of the instance `instance_ref` for a handle of the kind `REF_getField`, and
/// writes `value` to it for any other. The layout of the instance tells what the word holds.
fn access_a_field_of(
    instance_ref: i32,
    word: usize,
    reference_kind: ReferenceKind,
    value: &[i32],
) -> Result<()> {
    let accessed = HEAP.inspect(instance_ref, |object| {
        let HeapValue::Object(instance) = object else {
            return None;
        };
        let kind = instance.kind_of_word(word)?;
        let held = match reference_kind {
            REF_getField => instance.load(word)?,
            _ => {
                let new = word_of_an_argument(kind, value);
                instance.store(word, new)?;
                new
            }
        };
        Some((kind, held))
    });
    let (kind, held) = accessed.flatten().ok_or_else(|| {
        Error::new_execution(&format!(
            "a method handle is of the field in word {word}, which the object {instance_ref} has not"
        ))
    })?;
    match reference_kind {
        REF_getField => push_word(kind, held),
        _ => Ok(()),
    }
}

/// Pushes what the word of a field holds, which is of the kind `kind`, onto the operand stack of the
/// caller, as `getfield` does: a reference with its tag, and the lower half of a `long` or a
/// `double` first.
fn push_word(kind: FieldKind, word: u64) -> Result<()> {
    let (lower, upper) = (word as i32, (word >> 32) as i32);
    JavaThread::with_top_frames_mut(|stack_frames| {
        let stack_frame = last_frame_mut(stack_frames)?;
        match kind {
            FieldKind::Reference => stack_frame.push(Slot::Ref(lower)),
            FieldKind::Narrow => stack_frame.push(lower),
            FieldKind::Wide => {
                stack_frame.push(lower)?;
                stack_frame.push(upper)
            }
        }
    })?
}

/// The word of a field of the kind `kind` that holds `value`, the chunks of an argument: the lower
/// half of a `long` or a `double` comes first.
fn word_of_an_argument(kind: FieldKind, value: &[i32]) -> u64 {
    match (kind, value) {
        (FieldKind::Wide, [lower, upper, ..]) => i32toi64(*upper, *lower) as u64,
        (_, [value, ..]) => u64::from(*value as u32),
        (_, []) => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_have_an_argument_as_the_word_of_a_field() {
        // the lower half of a wide value comes first
        assert_eq!(
            word_of_an_argument(FieldKind::Wide, &[0x89AB_CDEF_u32 as i32, 0x0123_4567]),
            0x0123_4567_89AB_CDEF
        );
        assert_eq!(word_of_an_argument(FieldKind::Wide, &[-1, -1]), u64::MAX);
        // any other takes the lower half of the word, and leaves nothing in the upper one
        for kind in [FieldKind::Narrow, FieldKind::Reference] {
            assert_eq!(word_of_an_argument(kind, &[7]), 7);
            assert_eq!(word_of_an_argument(kind, &[-1]), 0xFFFF_FFFF);
        }
    }

    /// The kind of a handle of a class that has `classes` above it and itself, from
    /// `java.lang.Object` down.
    fn kind_of(classes: &[&str]) -> Kind {
        Kind::of_classes(|depth| classes.get(depth).copied())
    }

    const OBJECT: &str = "java/lang/Object";

    #[test]
    fn should_tell_a_handle_of_a_member_by_the_class_above_it() {
        assert_eq!(
            kind_of(&[OBJECT, METHOD_HANDLE, DIRECT_METHOD_HANDLE]),
            Kind::Direct
        );
        // its kinds for a field, a constructor and the others are classes below it
        for below in [
            "Accessor",
            "StaticAccessor",
            "Constructor",
            "Special",
            "Interface",
        ] {
            let class = format!("{DIRECT_METHOD_HANDLE}${below}");
            assert_eq!(
                kind_of(&[OBJECT, METHOD_HANDLE, DIRECT_METHOD_HANDLE, &class]),
                Kind::Direct,
                "{class}"
            );
        }
    }

    #[test]
    fn should_call_every_other_handle_by_its_form() {
        let species = "java/lang/invoke/BoundMethodHandle$Species_LL";
        let delegating = "java/lang/invoke/DelegatingMethodHandle";
        for classes in [
            vec![OBJECT, METHOD_HANDLE, BOUND_METHOD_HANDLE],
            vec![OBJECT, METHOD_HANDLE, BOUND_METHOD_HANDLE, species],
            vec![
                OBJECT,
                METHOD_HANDLE,
                BOUND_METHOD_HANDLE,
                "java/lang/invoke/SimpleMethodHandle",
            ],
            vec![
                OBJECT,
                METHOD_HANDLE,
                delegating,
                "java/lang/invoke/MethodHandleImpl$AsVarargsCollector",
            ],
            vec![
                OBJECT,
                METHOD_HANDLE,
                delegating,
                "java/lang/invoke/MethodHandleImpl$CountingWrapper",
            ],
            vec![
                OBJECT,
                METHOD_HANDLE,
                delegating,
                "java/lang/invoke/MethodHandleImpl$IntrinsicMethodHandle",
            ],
            vec![
                OBJECT,
                METHOD_HANDLE,
                delegating,
                "java/lang/invoke/MethodHandleImpl$WrappedMember",
            ],
        ] {
            assert_eq!(kind_of(&classes), Kind::WithForm, "{classes:?}");
        }
    }

    #[test]
    fn should_tell_a_call_site_that_changes_its_target() {
        assert_eq!(
            kind_of(&[OBJECT, CALL_SITE, MUTABLE_CALL_SITE]),
            Kind::MutableCallSite
        );
        // a class below it, and the other kinds of call sites, are not asked in this way
        for classes in [
            vec![OBJECT, CALL_SITE, MUTABLE_CALL_SITE, "samples/OwnCallSite"],
            vec![OBJECT, CALL_SITE, "java/lang/invoke/ConstantCallSite"],
            vec![OBJECT, CALL_SITE, "java/lang/invoke/VolatileCallSite"],
            vec![OBJECT, CALL_SITE],
        ] {
            assert_eq!(kind_of(&classes), Kind::Other, "{classes:?}");
        }
    }

    #[test]
    fn should_call_nothing_that_is_no_handle() {
        for classes in [
            vec![OBJECT],
            vec![OBJECT, "java/lang/String"],
            vec![OBJECT, "java/lang/Number", "java/lang/Integer"],
            // a class with the name of a handle at another place than a handle has it
            vec![OBJECT, "samples/Base", METHOD_HANDLE],
            vec![OBJECT, "samples/Base", DIRECT_METHOD_HANDLE],
            vec![OBJECT, DIRECT_METHOD_HANDLE],
            vec![OBJECT, "samples/Base", MUTABLE_CALL_SITE],
            vec![],
        ] {
            assert_eq!(kind_of(&classes), Kind::Other, "{classes:?}");
        }
        // `MethodHandle` itself is abstract: an object of it alone would be called by its form
        assert_eq!(kind_of(&[OBJECT, METHOD_HANDLE]), Kind::WithForm);
    }
}
