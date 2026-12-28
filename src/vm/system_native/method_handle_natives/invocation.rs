use crate::vm::error::{Error, Result};
use crate::vm::execution_engine::common::{last_frame_mut, push_typed};
use crate::vm::execution_engine::executor::Executor;
use crate::vm::execution_engine::invoker::{invoke, SignatureOrigin};
use crate::vm::execution_engine::static_init::StaticInit;
use crate::vm::gc;
use crate::vm::heap::heap::HEAP;
use crate::vm::helper::{klass, vec_to_i64};
use crate::vm::jni::java_thread::JavaThread;
use crate::vm::method_area::field::FieldValue;
use crate::vm::method_area::java_class::JavaClass;
use crate::vm::method_area::java_method::JavaMethod;
use crate::vm::method_area::known_field::KnownField;
use crate::vm::method_area::loaded_classes::CLASSES;
use crate::vm::method_area::lookup;
use crate::vm::method_area::method_area::with_method_area;
use crate::vm::stack::slot::Slot;
use crate::vm::system_native::method_handle_natives::member_name::MemberName;
use crate::vm::system_native::method_handle_natives::method_type::MethodType;
use crate::vm::system_native::method_handle_natives::offsets::{
    get_field_offset, get_static_field_offset,
};
use crate::vm::system_native::method_handle_natives::types::ReferenceKind;
use crate::vm::system_native::method_handle_natives::types::ReferenceKind::*;
use jdescriptor::TypeDescriptor;
use once_cell::sync::Lazy;
use std::env;
use std::sync::Arc;

const DIRECT_METHOD_HANDLE: &str = "java/lang/invoke/DirectMethodHandle";
const BOUND_METHOD_HANDLE: &str = "java/lang/invoke/BoundMethodHandle";
const MUTABLE_CALL_SITE: &str = "java/lang/invoke/MutableCallSite";
const AS_VARARGS_COLLECTOR: &str = "java/lang/invoke/MethodHandleImpl$AsVarargsCollector";
const COUNTING_WRAPPER: &str = "java/lang/invoke/MethodHandleImpl$CountingWrapper";
const SIMPLE_METHOD_HANDLE: &str = "java/lang/invoke/SimpleMethodHandle";

/// What a call through a method handle reads of the handle each time: found once, each of them.
static MEMBER: KnownField = KnownField::new(DIRECT_METHOD_HANDLE, "member");
static FORM: KnownField = KnownField::new("java/lang/invoke/MethodHandle", "form");
static VMENTRY: KnownField = KnownField::new("java/lang/invoke/LambdaForm", "vmentry");

static DEBUG_SPECIES_PRINTING: Lazy<bool> =
    Lazy::new(|| env::var("DEBUG_SPECIES_PRINTING").is_ok());

pub fn invoke_exact(handle_ref: i32, method_args: &[i32]) -> Result<()> {
    let handle_name = HEAP.get_instance_name(handle_ref)?;
    if handle_name.starts_with(DIRECT_METHOD_HANDLE) {
        return direct_method_handle_invocation(handle_ref, method_args);
    } else if handle_name.starts_with(BOUND_METHOD_HANDLE)
        || handle_name == AS_VARARGS_COLLECTOR
        || handle_name == SIMPLE_METHOD_HANDLE
        || handle_name == COUNTING_WRAPPER
    {
        return bound_method_handle_invocation(handle_ref, method_args);
    } else if handle_name == MUTABLE_CALL_SITE {
        // todo: ends with CallSite?
        return mutable_call_site_invocation(handle_ref, method_args, &handle_name);
    }

    unimplemented!("invoke_exact: handle: {} is not supported", handle_name)
}

fn direct_method_handle_invocation(handle_ref: i32, method_args: &[i32]) -> Result<()> {
    let member_name_ref = MEMBER.reference(handle_ref)?;
    // A handle of a method is called by what its member was resolved to, which is read off the
    // member by where it is: the member is not read as a whole, with its names, for each call.
    let reference_kind = MemberName::reference_kind_of(member_name_ref)?;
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
                    StaticInit::initialize_java_class(&class)?;
                }
                return invoke_resolved_method(reference_kind, &class, &method, None, method_args);
            }
        }
    }

    let member_name = MemberName::new(member_name_ref)?;

    match reference_kind {
        REF_invokeStatic | REF_newInvokeSpecial | REF_getStatic | REF_putStatic => {
            StaticInit::initialize(member_name.class_name())?
        }
        _ => {}
    }

    match reference_kind {
        REF_invokeVirtual | REF_invokeInterface | REF_invokeStatic | REF_invokeSpecial
        | REF_newInvokeSpecial => invoke_exact_method(&member_name, method_args),
        REF_getField => invoke_exact_get_field(&member_name, method_args),
        REF_putField => invoke_exact_put_field(&member_name, method_args),
        REF_getStatic => invoke_exact_get_static_field(&member_name, method_args),
        REF_putStatic => invoke_exact_put_static_field(&member_name, method_args),
    }
}

fn bound_method_handle_invocation(handle_ref: i32, method_args: &[i32]) -> Result<()> {
    if *DEBUG_SPECIES_PRINTING {
        print_species(handle_ref, 0)?;
    }

    // What the form of the handle is compiled to is the method its entry was resolved to,
    // which is read off the entry by where it is. An entry that was not resolved is looked for
    // by its names.
    let vmentry_ref = VMENTRY.reference(FORM.reference(handle_ref)?)?;
    let method_to_invoke = match MemberName::resolved_method_of(vmentry_ref)? {
        Some((_class, method)) => method,
        None => entry_by_its_names(vmentry_ref)?,
    };

    let mut new_args = Vec::with_capacity(1 + method_args.len());
    new_args.push(handle_ref);
    new_args.extend_from_slice(method_args);

    // Re-enter the interpreter on the current top segment. The borrow is released as soon as
    // `invoke` pushes the target's frame (for a Java target it does not resume the loop), so it
    // never nests with another top-segment borrow.
    JavaThread::with_top_frames_mut(|stack_frames| {
        invoke(
            stack_frames,
            method_to_invoke.name_signature(),
            SignatureOrigin::ResolvedMethod,
            &new_args,
            &method_to_invoke,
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

fn mutable_call_site_invocation(
    mutable_call_site_ref: i32,
    method_args: &[i32],
    handle_name: &str,
) -> Result<()> {
    let target_ref =
        Executor::invoke_non_static_method(handle_name, "getTarget", mutable_call_site_ref, &[])?
            [0];
    invoke_exact(target_ref, method_args)
}

/// Calls the method of `member_name`, read as a whole, with its names: what a virtual call
/// looks for is the name and the type the member has.
fn invoke_exact_method(member_name: &MemberName, method_args: &[i32]) -> Result<()> {
    let (resolved_class, resolved_method_to_invoke) = extract_resolved(member_name)?;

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
        &resolved_class,
        &resolved_method_to_invoke,
        named.as_deref(),
        method_args,
    )
}

/// Calls `resolved`, the method a member of the kind `reference_kind` was resolved to in
/// `resolved_class`, with `method_args`: the method itself, or for a call of a virtual method
/// or of a method of an interface what the class of the receiver has for it. Such a call
/// looks for `named`, the name and the type the member has, or else for what the method is
/// declared as.
fn invoke_resolved_method(
    reference_kind: ReferenceKind,
    resolved_class: &JavaClass,
    resolved: &Arc<JavaMethod>,
    named: Option<&str>,
    method_args: &[i32],
) -> Result<()> {
    // todo: merge me with opcodes logic including proper exception handling
    // todo: cover functionality below with test within MethodHandleExample
    let (method_to_invoke, method_args) = match reference_kind {
        // nothing overrides a private method, a final one or a constructor: the class of the
        // receiver is not asked, which may have a method of its own by that name
        REF_invokeVirtual | REF_invokeInterface if resolved.is_never_overridden() => {
            (Arc::clone(resolved), method_args.to_owned())
        }
        REF_invokeVirtual | REF_invokeInterface => {
            let reference = method_args
                .first()
                .ok_or_else(|| Error::new_execution("Error getting reference from method_args"))?;
            let instance_type_class_name = HEAP.get_instance_name(*reference)?;
            let full_method_signature = named.unwrap_or_else(|| resolved.name_signature());

            let java_method =
                lookup::lookup_instance_method(&instance_type_class_name, full_method_signature)?
                    .ok_or_else(|| {
                        Error::new_constant_pool(&format!(
                    "invoke_exact_method: Error getting instance type JavaMethod by class name {instance_type_class_name} and full signature {full_method_signature} getting virtual_method"
                ))
                    })?;

            (Arc::clone(&java_method), method_args.to_owned())
        }
        REF_invokeSpecial => (Arc::clone(resolved), method_args.to_owned()),
        REF_invokeStatic => (Arc::clone(resolved), method_args.to_owned()),
        REF_newInvokeSpecial => (
            Arc::clone(resolved),
            mimic_new(resolved_class.this_class_name(), method_args)?,
        ),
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
            method_args.as_slice(),
            &method_to_invoke,
            method_to_invoke.class_name(),
        )
    })?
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

fn mimic_new(class_name: &str, method_args: &[i32]) -> Result<Vec<i32>> {
    // bellow we mimic the behavior of the NEW opcode
    let instance_with_default_fields = with_method_area(|method_area| {
        method_area.create_instance_with_default_fields(class_name)
    })?;

    // Like `new`, with room made on the heap first, which may collect: the arguments of the
    // call are held by whoever called the handle, in a frame or a temporary root scope.
    gc::make_room(instance_with_default_fields.size())?;
    let instanceref = HEAP.create_instance(instance_with_default_fields);

    JavaThread::with_top_frames_mut(|stack_frames| {
        last_frame_mut(stack_frames)?.push(Slot::Ref(instanceref))
    })??; // NEW opcode, including the reference tag it pushes

    let method_args = std::iter::once(instanceref)
        .chain(method_args.iter().cloned())
        .collect::<Vec<_>>();

    Ok(method_args)
}

fn invoke_exact_get_field(member_name: &MemberName, method_args: &[i32]) -> Result<()> {
    let (instance_ref, class_name, field_name, _) = prepare_field(member_name, method_args)?;

    let value = HEAP.get_object_field_value(instance_ref, &class_name, &field_name)?;

    let type_descriptor = lookup::lookup_for_field_descriptor(&class_name, &field_name)
        .ok_or_else(|| {
            Error::new_execution(&format!(
                "Error getting type descriptor for {class_name}.{field_name}"
            ))
        })?;

    push_field_value(&type_descriptor, &value)
}

/// Pushes a field's value onto the caller's operand stack, exactly as the `getfield`/`getstatic`
/// opcodes do.
///
/// Sharing [`push_typed`] is what keeps the two spellings of the same operation in step. They were
/// out of step before: this path pushed the heap's chunks in storage order while the opcodes
/// reversed them, so a `long` or `double` field read through a `MethodHandle` came back with its
/// two halves swapped.
fn push_field_value(type_descriptor: &TypeDescriptor, raw: &[i32]) -> Result<()> {
    JavaThread::with_top_frames_mut(|stack_frames| {
        push_typed(last_frame_mut(stack_frames)?, type_descriptor, raw)
    })?
}

/// Reorders a value's chunks from the order the arguments arrived in to the order the heap stores.
///
/// The mirror of what [`push_typed`] does on the way out, and needed for the same reason. The
/// `putfield`/`putstatic` opcodes never need it: popping the operand stack top-down yields storage
/// order directly, whereas these paths receive the chunks already collected into argument order.
/// A category-2 value is therefore reversed; anything narrower is a single chunk and unaffected.
fn stored_order(args: &[i32]) -> Vec<i32> {
    args.iter().rev().copied().collect()
}

/// The MethodHandle spelling of `putfield`.
fn invoke_exact_put_field(member_name: &MemberName, method_args: &[i32]) -> Result<()> {
    let (instance_ref, class_name, field_name, args) = prepare_field(member_name, method_args)?;

    HEAP.set_object_field_value(instance_ref, &class_name, &field_name, stored_order(&args))
}

/// The MethodHandle spelling of `getstatic`; a `findStaticGetter` on an object-typed field returns
/// a live reference, so it is tagged exactly as [`invoke_exact_get_field`] tags an instance field.
fn invoke_exact_get_static_field(member_name: &MemberName, method_args: &[i32]) -> Result<()> {
    let (field, type_descriptor, _args) = prepare_static_field(member_name, method_args)?;
    let value = field.raw_value()?;

    push_field_value(&type_descriptor, &value)
}

/// The MethodHandle spelling of `putstatic`.
fn invoke_exact_put_static_field(member_name: &MemberName, method_args: &[i32]) -> Result<()> {
    let (field, _type_descriptor, args) = prepare_static_field(member_name, method_args)?;
    field.set_raw_value(stored_order(&args))
}

fn prepare_field(
    member_name: &MemberName,
    method_args: &[i32],
) -> Result<(i32, String, String, Vec<i32>)> {
    let instance_ref = method_args[0];
    let args = method_args[1..].to_vec();
    let class_name = HEAP.get_instance_name(instance_ref)?;

    let klass = CLASSES.get(class_name.as_str())?;
    let member_name_ref = member_name.member_name_ref();
    let offset = get_field_offset(member_name_ref)?;
    let (class_name, field_name) = klass.get_field_name_by_offset(offset)?;
    Ok((instance_ref, class_name, field_name, args))
}

/// Resolves the static field a `MemberName` points at, along with its declared type — the only
/// thing that can say whether the raw chunks it holds are a reference.
fn prepare_static_field(
    member_name: &MemberName,
    method_args: &[i32],
) -> Result<(Arc<FieldValue>, TypeDescriptor, Vec<i32>)> {
    let args = method_args.to_vec();
    let class_name = member_name.class_name();

    let klass = CLASSES.get(class_name.as_str())?;
    let member_name_ref = member_name.member_name_ref();
    let offset = get_static_field_offset(member_name_ref)?;
    let field = klass.get_static_field_by_offset(offset)?;
    let type_descriptor = klass.get_static_field_descriptor_by_offset(offset)?.clone();

    Ok((field, type_descriptor, args))
}
