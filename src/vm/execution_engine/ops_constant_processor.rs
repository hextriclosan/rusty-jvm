use crate::vm::error::{Error, Result};
use crate::vm::execution_engine::common::last_frame_mut;
use crate::vm::execution_engine::opcode::*;
use crate::vm::method_area::constant_refs::Loaded;
use crate::vm::method_area::method_area::with_method_area;
use crate::vm::stack::slot::Slot;
use crate::vm::stack::stack_frame::{StackFrame, StackFrames};
use crate::vm::stack::stack_value::StackValue;
use std::fmt::Display;
use tracing::trace;

// Made part of the interpreter's loop, as the handlers it calls are: see `Engine::interpret`.
#[cfg_attr(optimized, inline(always))]
pub(crate) fn process(code: u8, stack_frames: &mut StackFrames) -> Result<()> {
    let stack_frame = last_frame_mut(stack_frames)?;
    match code {
        NOP => {
            stack_frame.incr_pc();
            trace!("NOP");
            Ok(())
        }
        ACONST_NULL => push_constant(stack_frame, Slot::Ref(0), "ACONST_NULL"),
        ICONST_M1 => push_constant(stack_frame, -1i32, "ICONST_M1"),
        ICONST_0 => push_constant(stack_frame, 0i32, "ICONST_0"),
        ICONST_1 => push_constant(stack_frame, 1i32, "ICONST_1"),
        ICONST_2 => push_constant(stack_frame, 2i32, "ICONST_2"),
        ICONST_3 => push_constant(stack_frame, 3i32, "ICONST_3"),
        ICONST_4 => push_constant(stack_frame, 4i32, "ICONST_4"),
        ICONST_5 => push_constant(stack_frame, 5i32, "ICONST_5"),
        LCONST_0 => push_constant(stack_frame, 0i64, "LCONST_0"),
        LCONST_1 => push_constant(stack_frame, 1i64, "LCONST_1"),
        FCONST_0 => push_constant(stack_frame, 0.0f32, "FCONST_0"),
        FCONST_1 => push_constant(stack_frame, 1.0f32, "FCONST_1"),
        FCONST_2 => push_constant(stack_frame, 2.0f32, "FCONST_2"),
        DCONST_0 => push_constant(stack_frame, 0.0f64, "DCONST_0"),
        DCONST_1 => push_constant(stack_frame, 1.0f64, "DCONST_1"),
        BIPUSH => handle_push(
            stack_frame,
            |stack_frame| stack_frame.extract_one_byte() as i8 as i32,
            "BIPUSH",
        ),
        SIPUSH => handle_push(
            stack_frame,
            |stack_frame| stack_frame.extract_two_bytes() as i32,
            "SIPUSH",
        ),
        LDC | LDC_W | LDC2_W => load_constant(stack_frame, code),
        _ => Err(Error::new_execution(&format!(
            "Unknown constant opcode: {}",
            code
        ))),
    }
}

#[cfg_attr(optimized, inline(always))]
fn push_constant<T: StackValue>(stack_frame: &mut StackFrame, value: T, name: &str) -> Result<()> {
    stack_frame.push(value)?;
    stack_frame.incr_pc();
    trace!("{name}");
    Ok(())
}

#[cfg_attr(optimized, inline(always))]
fn handle_push<T: StackValue + Display + Copy>(
    stack_frame: &mut StackFrame,
    extractor: impl FnOnce(&mut StackFrame) -> T,
    name: &str,
) -> Result<()> {
    let value = extractor(stack_frame);
    stack_frame.push(value)?;
    stack_frame.incr_pc();
    trace!("{name} -> value={value}");
    Ok(())
}

/// `ldc`, `ldc_w` and `ldc2_w`: pushes the constant that the instruction names by an index
/// into the constant pool of its class.
///
/// What a constant loads is found the first time, and kept for every later run of any
/// instruction of the class that loads it ([`ConstantRefs`]).
///
/// It is kept out of the interpreter loop. It is a kilobyte of code, and with it in the loop
/// every instruction of a program costs two machine instructions more: a round of an empty
/// loop takes 432 where it takes 420. Whether the compiler puts it there by itself changes
/// with what else the crate has.
///
/// [`ConstantRefs`]: crate::vm::method_area::constant_refs::ConstantRefs
#[inline(never)]
fn load_constant(stack_frame: &mut StackFrame, code: u8) -> Result<()> {
    let cpoolindex = match code {
        LDC => stack_frame.extract_one_byte() as u16,
        _ => stack_frame.extract_two_bytes() as u16,
    };
    let wide = code == LDC2_W;

    let kept = stack_frame.constant_refs();
    let loaded = match kept.and_then(|kept| kept.get(cpoolindex)) {
        // `ldc2_w` loads a constant of two chunks and the others one of one chunk: an
        // instruction that names a constant of the other size is told so where it is found
        Some(loaded) if is_wide(loaded) == wide => loaded,
        _ => {
            let found = find_constant(stack_frame.current_class_name(), cpoolindex, wide)?;
            match kept {
                Some(kept) => kept.keep(cpoolindex, found),
                None => found,
            }
        }
    };

    match loaded {
        Loaded::Value(value) => stack_frame.push(value)?,
        Loaded::Reference(reference) => stack_frame.push(Slot::Ref(reference))?,
        Loaded::Wide(value) => stack_frame.push(value)?,
    }
    stack_frame.incr_pc();
    trace!("LDC -> cpoolindex={cpoolindex}, loaded={loaded:?}");
    Ok(())
}

/// Whether `loaded` is what `ldc2_w` loads: a `long` or a `double`.
fn is_wide(loaded: Loaded) -> bool {
    matches!(loaded, Loaded::Wide(_))
}

/// What the constant at `cpoolindex` of the class `class_name` loads, by the tables of the
/// VM: for `ldc2_w` if `wide`, and for `ldc` and `ldc_w` if not.
fn find_constant(class_name: &str, cpoolindex: u16, wide: bool) -> Result<Loaded> {
    with_method_area(|method_area| {
        if wide {
            let value = method_area.resolve_ldc2_w(class_name, cpoolindex)?;
            return Ok(Loaded::Wide(value));
        }
        Ok(match method_area.resolve_ldc(class_name, cpoolindex)? {
            Slot::Value(value) => Loaded::Value(value),
            Slot::Ref(reference) => Loaded::Reference(reference),
        })
    })
}
