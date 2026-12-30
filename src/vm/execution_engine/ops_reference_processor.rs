use crate::vm::error::{Error, Result};
use crate::vm::exception::class_cast::throw_class_cast_exception;
use crate::vm::exception::common::throw_exception_with_ref;
use crate::vm::exception::helpers::{
    throw_illegal_monitor_state_exception, throw_negative_array_size_exception,
    throw_null_pointer_exception,
};
use crate::vm::execution_engine::common::{last_frame_mut, store_ex_pc};
use crate::vm::execution_engine::invoker::{invoke, SignatureOrigin};
use crate::vm::execution_engine::opcode::*;
use crate::vm::execution_engine::static_init::StaticInit;
use crate::vm::gc;
use crate::vm::heap::heap::HEAP;
use crate::vm::heap::java_instance::{ArrayType, JavaInstance};
use crate::vm::heap::layout::{Field, Kind};
use crate::vm::helper::argument_length;
use crate::vm::method_area::class_refs::ClassRef;
use crate::vm::method_area::field::FieldValue;
use crate::vm::method_area::instance_checker::InstanceChecker;
use crate::vm::method_area::java_method::JavaMethod;
use crate::vm::method_area::loaded_classes::CLASSES;
use crate::vm::method_area::lookup;
use crate::vm::method_area::method_refs::{Implementation, MethodRef, Target};
use crate::vm::monitor;
use crate::vm::stack::slot::Slot;
use crate::vm::stack::stack_frame::{StackFrame, StackFrames};
use jclassmodel::constant_pool::{ConstantPool, ConstantPoolLookup, ConstantTag};
use jdescriptor::MethodDescriptor;
use std::fmt::{Debug, Formatter};
use std::ops::Deref;
use std::sync::Arc;
use tracing::trace;

pub(crate) fn process(code: u8, stack_frames: &mut StackFrames) -> Result<()> {
    // Most of these instructions name what they work on by a constant of the class whose code
    // the frame runs, and go on to change the frames: the name is the method's, and there
    // whatever becomes of the frame.
    let current_class_name = last_frame_mut(stack_frames)?.current_class_name();
    match code {
        GETSTATIC => {
            let stack_frame = last_frame_mut(stack_frames)?;
            let field = static_field(stack_frame, current_class_name)?;
            let value = field.word();
            match field.kind() {
                Kind::Reference => stack_frame.push(Slot::Ref(value as u32 as i32))?,
                Kind::Narrow => stack_frame.push(value as u32 as i32)?,
                Kind::Wide => stack_frame.push(value as i64)?,
            }

            stack_frame.incr_pc();
            trace!("GETSTATIC -> field={:?}, value={value}", *field);
        }
        PUTSTATIC => {
            let stack_frame = last_frame_mut(stack_frames)?;
            let field = static_field(stack_frame, current_class_name)?;
            let value = match field.kind() {
                Kind::Wide => stack_frame.pop::<i64>() as u64,
                Kind::Narrow | Kind::Reference => stack_frame.pop::<i32>() as u32 as u64,
            };
            field.set_word(value);

            stack_frame.incr_pc();
            trace!("PUTSTATIC -> field={:?}, value={value}", *field);
        }
        GETFIELD => {
            let (field, objectref) = {
                let stack_frame = last_frame_mut(stack_frames)?;
                let field = instance_field(stack_frame)?;
                let objectref: i32 = stack_frame.pop();
                (field, objectref)
            };
            if objectref == 0 {
                throw_null_pointer_exception(stack_frames)?;
                return Ok(());
            }
            let value = HEAP.get_object_field_word(objectref, field.word)?;

            let stack_frame = last_frame_mut(stack_frames)?;
            match field.kind {
                Kind::Reference => stack_frame.push(Slot::Ref(value as u32 as i32))?,
                Kind::Narrow => stack_frame.push(value as u32 as i32)?,
                Kind::Wide => stack_frame.push(value as i64)?,
            }

            stack_frame.incr_pc();
            trace!("GETFIELD -> objectref={objectref}, field={field:?}, value={value}");
        }
        PUTFIELD => {
            let (field, value, objectref) = {
                let stack_frame = last_frame_mut(stack_frames)?;
                let field = instance_field(stack_frame)?;
                let value = match field.kind {
                    Kind::Wide => stack_frame.pop::<i64>() as u64,
                    Kind::Narrow | Kind::Reference => stack_frame.pop::<i32>() as u32 as u64,
                };
                let objectref: i32 = stack_frame.pop();
                (field, value, objectref)
            };
            if objectref == 0 {
                throw_null_pointer_exception(stack_frames)?;
                return Ok(());
            }
            HEAP.set_object_field_word(objectref, field.word, value)?;

            trace!("PUTFIELD -> objectref={objectref}, field={field:?}, value={value}");
            last_frame_mut(stack_frames)?.incr_pc();
        }
        INVOKEVIRTUAL => {
            store_ex_pc(stack_frames)?;
            let stack_frame = last_frame_mut(stack_frames)?;
            let index = stack_frame.extract_two_bytes() as u16;
            stack_frame.incr_pc();

            let called = called_method(stack_frame, index, ConstantPool::get_full_method_info)?;
            let method_args = get_args(stack_frames, called.argument_chunks() + 1)?;
            let reference = *method_args
                .first()
                .ok_or_else(|| Error::new_execution("Error getting reference from method_args"))?;

            if reference == 0 {
                throw_null_pointer_exception(stack_frames)?;
                return Ok(());
            }

            let exact_implementation = implementation(&called, reference, "virtual_method")?;
            let class_name = exact_implementation.class_name();
            let full_signature = called.signature();
            invoke(
                stack_frames,
                full_signature,
                SignatureOrigin::CallSite(&called),
                &method_args,
                &exact_implementation,
                class_name,
            )?;
            trace!(
                "INVOKEVIRTUAL -> invoked {class_name}.{full_signature}({method_args:?}) via {}.{full_signature}",
                called.class_name()
            );
        }
        INVOKESPECIAL => {
            store_ex_pc(stack_frames)?;
            let stack_frame = last_frame_mut(stack_frames)?;
            let index = stack_frame.extract_two_bytes() as u16;
            stack_frame.incr_pc();

            let called = called_method(stack_frame, index, ConstantPool::get_full_method_info)?;
            let target = match called.of_special() {
                Some(target) => target,
                None => {
                    let (class_name, full_signature) = (called.class_name(), called.signature());
                    let java_method = lookup::lookup_instance_method(class_name, full_signature)?
                        .ok_or_else(|| Error::new_constant_pool(&format!("Error getting instance type JavaMethod by class name {class_name} and full signature {full_signature} calling invokespecial")))?;
                    called.keep_of_special(Target::new(java_method)?)
                }
            };
            let java_method = target.method();
            let method_args = get_args(stack_frames, target.argument_chunks() + 1)?;
            let class_name = java_method.class_name();
            invoke(
                stack_frames,
                called.signature(),
                SignatureOrigin::CallSite(&called),
                &method_args,
                java_method,
                class_name,
            )?;
            trace!(
                "INVOKESPECIAL -> {class_name}.{}({method_args:?})",
                called.signature()
            );
        }
        INVOKESTATIC => {
            store_ex_pc(stack_frames)?;
            let stack_frame = last_frame_mut(stack_frames)?;
            let index = stack_frame.extract_two_bytes() as u16;
            stack_frame.incr_pc();

            let called = called_method(stack_frame, index, ConstantPool::get_full_method_info)?;
            let class_name = called.class_name();
            let found;
            let target = match called.of_static() {
                // kept, and so of a class that is initialized
                Some(target) => target,
                None => {
                    let full_signature = called.signature();
                    let klass = CLASSES.get(class_name)?;
                    StaticInit::initialize_java_class(&klass)?;
                    let java_method = lookup::lookup_static_method(class_name, full_signature)?
                        .ok_or_else(|| Error::new_constant_pool(&format!("Error getting static type JavaMethod by class name {class_name} and full signature {full_signature} calling invokestatic")))?;
                    let target = Target::new(java_method)?;
                    // The initializer of the class may be what makes this call, and another
                    // thread that comes by the method meanwhile has to wait for it to end: the
                    // method is kept only when there is nothing more to wait for.
                    if StaticInit::is_initialized(&klass) {
                        called.keep_of_static(target)
                    } else {
                        found = target;
                        &found
                    }
                }
            };
            let method_args = get_args(stack_frames, target.argument_chunks())?;
            invoke(
                stack_frames,
                called.signature(),
                SignatureOrigin::CallSite(&called),
                &method_args,
                target.method(),
                class_name,
            )?;
            trace!(
                "INVOKESTATIC -> {class_name}.{}({method_args:?})",
                called.signature()
            );
        }
        INVOKEINTERFACE => {
            store_ex_pc(stack_frames)?;
            let index = last_frame_mut(stack_frames)?.extract_two_bytes() as u16;
            let arg_num = last_frame_mut(stack_frames)?.extract_one_byte() as usize;
            let method_args = get_args(stack_frames, arg_num)?;

            let stack_frame = last_frame_mut(stack_frames)?;
            let zero = stack_frame.extract_one_byte();
            stack_frame.incr_pc();
            if zero != 0 {
                return Err(Error::new_execution(&format!(
                    "Error calling interface method by index {index}"
                )));
            }

            let called = called_method(
                stack_frame,
                index,
                ConstantPool::get_full_interfacemethodref_info,
            )?;
            if !called.is_of_interface() {
                return Err(no_method_info(index, stack_frame.current_class_name()));
            }
            let reference = *method_args
                .first()
                .ok_or_else(|| Error::new_execution("Error getting reference from method_args"))?;

            if reference == 0 {
                throw_null_pointer_exception(stack_frames)?;
                return Ok(());
            }

            let java_method = implementation(&called, reference, "interface implementation")?;
            let exact_class_name = java_method.class_name();
            let full_signature = called.signature();
            invoke(
                stack_frames,
                full_signature,
                SignatureOrigin::CallSite(&called),
                &method_args,
                &java_method,
                exact_class_name,
            )?;
            trace!(
                "INVOKEINTERFACE -> {exact_class_name}.{full_signature}({method_args:?}) on instance {}",
                HEAP.get_instance_name(reference).unwrap_or_default()
            );
        }
        INVOKEDYNAMIC => {
            store_ex_pc(stack_frames)?;
            let stack_frame = last_frame_mut(stack_frames)?;
            let invokedynamic_index = stack_frame.extract_two_bytes() as u16;
            stack_frame.incr_pc();

            let klass = CLASSES.get(current_class_name)?;
            let invoke_dynamic_runner = klass.invoke_dynamic_runner();
            invoke_dynamic_runner
                .run(stack_frames, current_class_name, invokedynamic_index)
                .map_err(|e| {
                    // a Java exception, or an allocation the heap had no room for, which is
                    // one in the making: for the engine to throw here
                    if e.is_uncaught_exception() || e.out_of_memory_message().is_some() {
                        return e;
                    }
                    Error::new_execution(&format!(
                        "Error running invokedynamic for class {current_class_name} on index {invokedynamic_index}: {e}"
                    ))
                })?;

            trace!("INVOKEDYNAMIC -> {current_class_name} on index {invokedynamic_index}");
        }
        NEW => {
            let stack_frame = last_frame_mut(stack_frames)?;
            let class_constpool_index = stack_frame.extract_two_bytes() as u16;

            let named = named_class(stack_frame, class_constpool_index)?;
            let layout = match named.of_new() {
                // kept, and so of a class that is initialized
                Some(layout) => layout,
                None => {
                    let klass = CLASSES.get(named.name())?;
                    StaticInit::initialize_java_class(&klass)?;
                    let layout = klass.layout()?;
                    // The initializer of the class may be what makes this instance, and another
                    // thread that comes by the class meanwhile has to wait for it to end: the
                    // layout is kept only when there is nothing more to wait for.
                    if StaticInit::is_initialized(&klass) {
                        named.keep_of_new(layout);
                    }
                    layout
                }
            };
            let instance_with_default_fields = JavaInstance::new(layout);

            gc::make_room(instance_with_default_fields.size())?;
            let instanceref = HEAP.create_instance(instance_with_default_fields);
            stack_frame.push(Slot::Ref(instanceref))?;

            trace!("NEW -> class={}, reference={instanceref}", named.name());
            stack_frame.incr_pc();
        }
        NEWARRAY => {
            let stack_frame = last_frame_mut(stack_frames)?;
            let atype = stack_frame.extract_one_byte();
            let of = ArrayType::of_atype(atype).ok_or_else(|| {
                Error::new_execution(&format!("Error creating array of type {atype}"))
            })?;

            let length = stack_frame.pop();
            if length < 0 {
                trace!(
                    "NEWARRAY -> atype={atype}, length={length} throws NegativeArraySizeException"
                );
                return throw_negative_array_size_exception(length, stack_frames);
            }

            gc::make_room_for_array(of, length)?;
            let arrayref = HEAP.create_array_of(of, length);
            stack_frame.push(Slot::Ref(arrayref))?;

            stack_frame.incr_pc();
            trace!("NEWARRAY -> atype={atype}, length={length}, arrayref={arrayref}");
        }
        ANEWARRAY => {
            let stack_frame = last_frame_mut(stack_frames)?;
            let length = stack_frame.pop();

            let class_constpool_index = stack_frame.extract_two_bytes() as u16;
            // the type is that of the arrays of the class the constant names: it is found by
            // the name once, and kept with the constant
            let of = named_class(stack_frame, class_constpool_index)?.of_arrays();
            if length < 0 {
                trace!(
                    "ANEWARRAY -> class_of_array={}, length={length} throws NegativeArraySizeException",
                    of.name()
                );
                return throw_negative_array_size_exception(length, stack_frames);
            }

            gc::make_room_for_array(of, length)?;
            let arrayref = HEAP.create_array_of(of, length);
            stack_frame.push(Slot::Ref(arrayref))?;

            stack_frame.incr_pc();
            trace!(
                "ANEWARRAY -> class_of_array={}, length={length}, arrayref={arrayref}",
                of.name()
            );
        }
        ARRAYLENGTH => {
            let arrayref = {
                let stack_frame = last_frame_mut(stack_frames)?;
                stack_frame.pop()
            };

            let Some(len) = HEAP.get_array_len_throwing(arrayref, stack_frames)? else {
                return Ok(());
            };

            let stack_frame = last_frame_mut(stack_frames)?;
            stack_frame.push(len)?;
            stack_frame.incr_pc();
            trace!("ARRAYLENGTH -> arrayref={arrayref}, len={len}");
        }
        ATHROW => {
            store_ex_pc(stack_frames)?;
            let throwable_ref = {
                let stack_frame = last_frame_mut(stack_frames)?;
                let throwable_ref: i32 = stack_frame.pop();
                throwable_ref
            };

            if throwable_ref == 0 {
                throw_null_pointer_exception(stack_frames)?;
                return Ok(());
            }

            let found_exception_handler = throw_exception_with_ref(throwable_ref, stack_frames)?;
            trace!("ATHROW -> throwable_ref={throwable_ref}, found_exception_handler={found_exception_handler}");
        }
        CHECKCAST => {
            let (objectref, class_constpool_index) = {
                let stack_frame = last_frame_mut(stack_frames)?;
                let class_constpool_index = stack_frame.extract_two_bytes() as u16;
                let objectref = stack_frame.pop();
                (objectref, class_constpool_index)
            };

            if objectref != 0 {
                let named = named_class(last_frame_mut(stack_frames)?, class_constpool_index)?;
                if !is_instance(objectref, &named)? {
                    // Thrown before moving past the instruction, so its own handler range applies
                    let instance_class_name = HEAP.get_instance_name(objectref)?;
                    throw_class_cast_exception(&instance_class_name, named.name(), stack_frames)?;
                    return Ok(());
                }
            }

            let stack_frame = last_frame_mut(stack_frames)?;
            stack_frame.push(Slot::Ref(objectref))?;
            stack_frame.incr_pc();

            trace!("CHECKCAST -> class_constpool_index={class_constpool_index}, objectref={objectref}");
        }
        INSTANCEOF => {
            let stack_frame = last_frame_mut(stack_frames)?;
            // todo: merge me with CHECKCAST
            let class_constpool_index = stack_frame.extract_two_bytes() as u16;
            stack_frame.incr_pc();
            let objectref: i32 = stack_frame.pop();

            // Unlike CHECKCAST, this consumes the reference and yields a boolean, so the result is
            // pushed untagged however the operand was tagged.
            let instance_of = if objectref != 0 {
                let named = named_class(stack_frame, class_constpool_index)?;
                i32::from(is_instance(objectref, &named)?)
            } else {
                0
            };

            stack_frame.push(instance_of)?;

            trace!("INSTANCEOF -> class_constpool_index={class_constpool_index}, objectref={objectref}, instance_of={instance_of}");
        }
        MONITORENTER => {
            let stack_frame = last_frame_mut(stack_frames)?;
            let objectref: i32 = stack_frame.pop();
            if objectref == 0 {
                throw_null_pointer_exception(stack_frames)?;
                return Ok(());
            }

            stack_frame.incr_pc();
            // Acquire after advancing pc; enter() may block this OS thread until the monitor is free.
            monitor::enter(objectref);
            stack_frame.note_monitor_entered(objectref);
            trace!("MONITORENTER -> objectref={objectref}");
        }
        MONITOREXIT => {
            let stack_frame = last_frame_mut(stack_frames)?;
            let objectref: i32 = stack_frame.pop();
            if objectref == 0 {
                throw_null_pointer_exception(stack_frames)?;
                return Ok(());
            }
            if !stack_frame.forget_monitor_entered(objectref) {
                // Never entered by this frame: JVMS §6.5's IllegalMonitorStateException, thrown at
                // this instruction. Only hand-made bytecode gets here; javac's synchronized blocks
                // always exit what they entered.
                throw_illegal_monitor_state_exception(stack_frames)?;
                return Ok(());
            }
            // Entered by this frame, but possibly given up since by its body, through JNI
            // `MonitorExit` say: HotSpot lets such an exit pass, and so does this VM. An exception
            // here would land in the catch-all handler javac wraps around a synchronized block,
            // whose own `monitorexit` would raise it again, forever.
            if !monitor::exit_if_owned(objectref) {
                trace!("MONITOREXIT -> objectref={objectref} is no longer owned by this thread; nothing to release");
            }
            stack_frame.incr_pc();
            trace!("MONITOREXIT -> objectref={objectref}");
        }
        _ => {
            return Err(Error::new_execution(&format!(
                "Unknown reference opcode: {}",
                code
            )));
        }
    }

    Ok(())
}

pub fn prepare_invoke_context(
    stack_frames: &mut StackFrames,
    method_descriptor: &MethodDescriptor,
    use_self_ref: bool,
) -> Result<Vec<i32>> {
    let arg_num = argument_length(method_descriptor.parameter_types())?;
    let arg_num = arg_num + if use_self_ref { 1 } else { 0 };

    Ok(get_args(stack_frames, arg_num as usize)?.to_vec())
}

/// How many arguments a call has at most to keep them where they are taken, and off the heap.
const FEW_ARGUMENTS: usize = 8;

/// The arguments of a call as its instruction took them off the frame, the receiver first.
enum Arguments {
    Few([i32; FEW_ARGUMENTS], usize),
    Many(Vec<i32>),
}

impl Deref for Arguments {
    type Target = [i32];

    fn deref(&self) -> &[i32] {
        match self {
            Arguments::Few(few, number) => &few[..*number],
            Arguments::Many(many) => many,
        }
    }
}

impl Debug for Arguments {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        Debug::fmt(&**self, f)
    }
}

fn get_args(stack_frames: &mut StackFrames, arg_num: usize) -> Result<Arguments> {
    let stack_frame = last_frame_mut(stack_frames)?;
    let mut few = [0; FEW_ARGUMENTS];
    let mut many = Vec::new();
    let arguments = match few.get_mut(..arg_num) {
        Some(few) => few,
        None => {
            many.resize(arg_num, 0);
            &mut many[..]
        }
    };
    // the last of them is on top
    for argument in arguments.iter_mut().rev() {
        *argument = stack_frame.pop();
    }

    Ok(if arg_num <= FEW_ARGUMENTS {
        Arguments::Few(few, arg_num)
    } else {
        Arguments::Many(many)
    })
}

/// A call for the code of the just-in-time compiler, which has the method at hand
/// (`jit::runtime`): of `java_method`, which is what the constant `called` means for the
/// instruction, or for the object that the instruction is run on. The frame on top is past
/// the instruction, with the `chunks` chunks of the call on its operand stack: the arguments,
/// and below them the object, if the method is called on one. `class_name` is the class that
/// the handler of the instruction names for the call.
///
/// It is what the handlers of the four instructions do once they have found the method, and
/// is kept the same as they are. The handlers do not call it: made a part of them, it
/// changed the code of the handlers, and a call by the interpreter took 14 machine
/// instructions more.
#[cfg_attr(optimized, inline(always))]
pub(super) fn call_found(
    stack_frames: &mut StackFrames,
    called: &MethodRef,
    java_method: &JavaMethod,
    chunks: usize,
    class_name: &str,
) -> Result<()> {
    let method_args = get_args(stack_frames, chunks)?;
    invoke(
        stack_frames,
        called.signature(),
        SignatureOrigin::CallSite(called),
        &method_args,
        java_method,
        class_name,
    )
}

/// The method an `invoke` instruction means: kept with its class, or read for this one call.
enum Called {
    Kept(&'static MethodRef),
    Read(MethodRef),
}

impl Deref for Called {
    type Target = MethodRef;

    fn deref(&self) -> &MethodRef {
        match self {
            Called::Kept(kept) => kept,
            Called::Read(read) => read,
        }
    }
}

/// The method the constant at `index` names, for an `invoke` instruction of the frame
/// `stack_frame`. `cpool_getter` reads the kind of constant the instruction may call by.
///
/// The constant is read the first time, and kept with what is then found for it for every later
/// run of any instruction of the class that means it ([`MethodRefs`]).
///
/// [`MethodRefs`]: crate::vm::method_area::method_refs::MethodRefs
/// The class the constant at `index` names for an instruction of `stack_frame`, with what was
/// found for it so far: as the class of the frame keeps it, or read anew for a frame whose
/// class keeps nothing.
pub(super) fn named_class(stack_frame: &StackFrame, index: u16) -> Result<Named> {
    let read = || read_class_ref(stack_frame.current_class_name(), index);
    match stack_frame.class_refs() {
        Some(kept) => kept.get_or_read(index, read).map(Named::Kept),
        None => read().map(Named::Read),
    }
}

/// Reads the constant at `index` of the class `current_class_name`, which names a class, out
/// of the pool.
fn read_class_ref(current_class_name: &str, index: u16) -> Result<ClassRef> {
    let klass = CLASSES.get(current_class_name)?;
    let name = klass.constant_pool().get_class_name(index).ok_or_else(|| {
        Error::new_constant_pool(&format!("Error getting class name by index {index}"))
    })?;
    Ok(ClassRef::new(name))
}

/// Whether the object `objectref`, which is not null, is one of the class `named`, as
/// `checkcast` and `instanceof` ask (JVMS §6.5). The class of the object tells: what it tells
/// is found by the names of the two classes once, and kept with the constant.
fn is_instance(objectref: i32, named: &ClassRef) -> Result<bool> {
    let of_object = HEAP
        .class_key(objectref)
        .ok_or_else(|| Error::new_execution(&format!("no object with reference {objectref}")))?;
    if let Some(is) = named.is_instance(of_object) {
        return Ok(is);
    }
    let instance_class_name = HEAP.get_instance_name(objectref)?;
    let is = InstanceChecker::checkcast(&instance_class_name, named.name())?;
    named.keep_is_instance(of_object, is);
    Ok(is)
}

/// The class a constant names, with what was found for it.
pub(super) enum Named {
    /// As the class of the frame keeps it.
    Kept(&'static ClassRef),
    /// Read for this one instruction.
    Read(ClassRef),
}

impl Deref for Named {
    type Target = ClassRef;

    fn deref(&self) -> &ClassRef {
        match self {
            Named::Kept(kept) => kept,
            Named::Read(read) => read,
        }
    }
}

fn called_method<F>(stack_frame: &StackFrame, index: u16, cpool_getter: F) -> Result<Called>
where
    F: Fn(&ConstantPool, u16) -> Option<(String, String, String)>,
{
    let read = || read_method_ref(stack_frame.current_class_name(), index, cpool_getter);
    match stack_frame.method_refs() {
        Some(kept) => kept.get_or_read(index, read).map(Called::Kept),
        None => read().map(Called::Read),
    }
}

/// What the constant at `index` of the class `current_class_name` says of the method it names.
fn read_method_ref<F>(current_class_name: &str, index: u16, cpool_getter: F) -> Result<MethodRef>
where
    F: Fn(&ConstantPool, u16) -> Option<(String, String, String)>,
{
    let klass = CLASSES.get(current_class_name)?;
    let constant_pool = klass.constant_pool();
    let (class_name, method_name, method_descriptor) = cpool_getter(constant_pool, index)
        .ok_or_else(|| no_method_info(index, current_class_name))?;
    let of_interface =
        constant_pool.tag_at(usize::from(index)) == Some(ConstantTag::InterfaceMethodref);
    MethodRef::new(class_name, &method_name, &method_descriptor, of_interface)
}

fn no_method_info(index: u16, current_class_name: &str) -> Error {
    Error::new_constant_pool(&format!(
        "Error getting full method info by index {index} in {current_class_name}"
    ))
}

/// What the class of the object at `reference` has for the method `called`: what
/// `invokevirtual` and `invokeinterface` call on the object. `sought` is what an error calls a
/// method that was not found.
///
/// The method is found by the name of the class the first time the instruction comes by an
/// object of it, and is kept with the class for the times after.
fn implementation<'a>(
    called: &'a MethodRef,
    reference: i32,
    sought: &str,
) -> Result<Implementation<'a>> {
    let class = HEAP.class_key(reference);
    if let Some(kept) = class.and_then(|class| called.of_class(class)) {
        return Ok(kept);
    }

    let full_signature = called.signature();
    let instance_name = HEAP.get_instance_name(reference)?;
    let found = lookup::lookup_instance_method(&instance_name, full_signature)?.ok_or_else(|| {
        Error::new_constant_pool(&format!(
            "Error getting instance type JavaMethod by class name {instance_name} and full signature {full_signature} getting {sought}"
        ))
    })?;
    if let Some(class) = class {
        called.keep_of_class(class, &found);
    }
    Ok(Implementation::Shared(found))
}

/// The field the `getfield` or `putfield` that `stack_frame` is at means: its word in an
/// instance, and what that word holds. It reads the index of the instruction's constant, and
/// leaves the frame at the last byte of the instruction.
///
/// The field is found by the names in the constant the first time, and kept for every later run
/// of any instruction of the class that means it ([`FieldRefs`]).
///
/// [`FieldRefs`]: crate::vm::method_area::field_refs::FieldRefs
fn instance_field(stack_frame: &mut StackFrame) -> Result<Field> {
    let fieldref_constpool_index = stack_frame.extract_two_bytes() as u16;
    let field_refs = stack_frame.field_refs();
    if let Some(field) = field_refs.and_then(|found| found.get(fieldref_constpool_index)) {
        return Ok(field);
    }

    let field = find_instance_field(stack_frame.current_class_name(), fieldref_constpool_index)?;
    if let Some(found) = field_refs {
        found.note(fieldref_constpool_index, field);
    }
    Ok(field)
}

/// The instance field the constant at `fieldref_constpool_index` of the class
/// `current_class_name` names: the one the class it names declares, or else the nearest class
/// above that (JVMS §5.4.3.2). Its word is the same in the instances of every class below.
fn find_instance_field(current_class_name: &str, fieldref_constpool_index: u16) -> Result<Field> {
    let klass = CLASSES.get(current_class_name)?;
    let (class_name, field_name, _) = klass
        .constant_pool()
        .get_full_field_info(fieldref_constpool_index)
        .ok_or_else(|| {
            Error::new_constant_pool(&format!(
                "Error getting full field info by index {fieldref_constpool_index}"
            ))
        })?;
    CLASSES
        .get(&class_name)?
        .layout()?
        .field(&class_name, &field_name)
        .ok_or_else(|| {
            Error::new_execution(&format!(
                "instance field {class_name}.{field_name} not found"
            ))
        })
}

/// The static field a `getstatic` or a `putstatic` means: kept with the class of the
/// instruction, or found for this one run of it.
enum StaticField {
    Kept(&'static FieldValue),
    Found(Arc<FieldValue>),
}

impl Deref for StaticField {
    type Target = FieldValue;

    fn deref(&self) -> &FieldValue {
        match self {
            StaticField::Kept(kept) => kept,
            StaticField::Found(found) => found,
        }
    }
}

/// The static field the instruction `stack_frame` is at means, by the constant its two bytes
/// name, with the class that declares the field initialized (JVMS §5.5).
///
/// The field is found the first time and kept with the class of the instruction, by the index
/// of the constant ([`FieldRefs`]), but only once its class is initialized: a thread that comes
/// by the field while another runs the initializer has to wait for that to end, and an
/// instruction that finds the field kept waits for nothing. The thread that runs the initializer
/// finds it anew each time meanwhile.
///
/// [`FieldRefs`]: crate::vm::method_area::field_refs::FieldRefs
fn static_field(stack_frame: &mut StackFrame, current_class_name: &str) -> Result<StaticField> {
    let fieldref_constpool_index = stack_frame.extract_two_bytes() as u16;
    let field_refs = stack_frame.field_refs();
    if let Some(kept) = field_refs.and_then(|found| found.static_at(fieldref_constpool_index)) {
        return Ok(StaticField::Kept(kept));
    }

    let (class_name, field_name, _) = CLASSES
        .get(current_class_name)?
        .constant_pool()
        .get_full_field_info(fieldref_constpool_index)
        .ok_or_else(|| {
            Error::new_constant_pool(&format!(
                "Error getting full field info by index {fieldref_constpool_index}"
            ))
        })?;
    let (fields_class_name, field) = lookup::lookup_for_static_field(&class_name, &field_name)?
        .ok_or_else(|| {
            Error::new_constant_pool(&format!("Static field {class_name}.{field_name} not found"))
        })?;
    let klass = CLASSES.get(&fields_class_name)?;
    StaticInit::initialize_java_class(&klass)?;
    if StaticInit::is_initialized(&klass) {
        if let Some(found) = field_refs {
            found.keep_static(fieldref_constpool_index, &field);
        }
    }
    Ok(StaticField::Found(field))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frames_with(values: &[i32]) -> StackFrames {
        let mut frame = StackFrame::for_test(0, values.len());
        for &value in values {
            frame.push(Slot::Ref(value)).unwrap();
        }
        StackFrames::new(vec![frame])
    }

    #[test]
    fn should_take_the_arguments_of_a_call_in_the_order_they_were_pushed() {
        let mut stack_frames = frames_with(&[1, 2, 3, 4]);

        let arguments = get_args(&mut stack_frames, 3).unwrap();

        assert_eq!(&*arguments, &[2, 3, 4]);
        assert_eq!(format!("{arguments:?}"), "[2, 3, 4]");
        // what the call does not take stays
        let left: i32 = last_frame_mut(&mut stack_frames).unwrap().pop();
        assert_eq!(left, 1);
    }

    #[test]
    fn should_take_more_arguments_than_it_keeps_off_the_heap() {
        for number in [0, 1, FEW_ARGUMENTS, FEW_ARGUMENTS + 1, 255] {
            let pushed: Vec<i32> = (1..=number as i32).collect();
            let mut stack_frames = frames_with(&pushed);

            let arguments = get_args(&mut stack_frames, number).unwrap();

            assert_eq!(&*arguments, &pushed[..], "{number} arguments");
        }
    }
}
