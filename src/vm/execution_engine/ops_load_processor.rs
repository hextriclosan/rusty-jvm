use crate::vm::error::{Error, Result};
use crate::vm::exception::helpers::{
    throw_array_index_out_of_bounds, throw_null_pointer_exception,
};
use crate::vm::execution_engine::common::last_frame_mut;
use crate::vm::execution_engine::opcode::*;
use crate::vm::heap::heap::HEAP;
use crate::vm::heap::java_instance::Element;
use crate::vm::stack::slot::Slot;
use crate::vm::stack::stack_frame::{StackFrame, StackFrames};
use crate::vm::stack::stack_value::StackValue;
use std::fmt::Display;
use tracing::trace;

// Made part of the interpreter's loop, as the handlers it calls are: see `Engine::interpret`.
#[cfg_attr(optimized, inline(always))]
pub(crate) fn process(code: u8, stack_frames: &mut StackFrames) -> Result<()> {
    match code {
        ILOAD => handle_pos_and_load::<i32>(last_frame_mut(stack_frames)?, "ILOAD "),
        LLOAD => handle_pos_and_load::<i64>(last_frame_mut(stack_frames)?, "LLOAD "),
        FLOAD => handle_pos_and_load::<f32>(last_frame_mut(stack_frames)?, "FLOAD "),
        DLOAD => handle_pos_and_load::<f64>(last_frame_mut(stack_frames)?, "DLOAD "),
        ALOAD => handle_pos_and_load::<Slot>(last_frame_mut(stack_frames)?, "ALOAD "),
        ILOAD_0 | ILOAD_1 | ILOAD_2 | ILOAD_3 => {
            handle_load::<i32, _>(last_frame_mut(stack_frames)?, code - ILOAD_0, "ILOAD_")
        }
        LLOAD_0 | LLOAD_1 | LLOAD_2 | LLOAD_3 => {
            handle_load::<i64, _>(last_frame_mut(stack_frames)?, code - LLOAD_0, "LLOAD_")
        }
        FLOAD_0 | FLOAD_1 | FLOAD_2 | FLOAD_3 => {
            handle_load::<f32, _>(last_frame_mut(stack_frames)?, code - FLOAD_0, "FLOAD_")
        }
        DLOAD_0 | DLOAD_1 | DLOAD_2 | DLOAD_3 => {
            handle_load::<f64, _>(last_frame_mut(stack_frames)?, code - DLOAD_0, "DLOAD_")
        }
        ALOAD_0 | ALOAD_1 | ALOAD_2 | ALOAD_3 => {
            handle_load::<Slot, _>(last_frame_mut(stack_frames)?, code - ALOAD_0, "ALOAD_")
        }
        IALOAD => handle_array_load::<i32>(stack_frames, "IALOAD"),
        LALOAD => handle_array_load::<i64>(stack_frames, "LALOAD"),
        FALOAD => handle_array_load::<f32>(stack_frames, "FALOAD"),
        DALOAD => handle_array_load::<f64>(stack_frames, "DALOAD"),
        AALOAD => handle_ref_array_load(stack_frames),
        BALOAD => handle_array_load::<i32>(stack_frames, "BALOAD"),
        CALOAD => handle_array_load::<i32>(stack_frames, "CALOAD"),
        SALOAD => handle_array_load::<i32>(stack_frames, "SALOAD"),
        _ => Err(Error::new_execution(&format!(
            "Unknown load opcode: {code}"
        ))),
    }
}

#[cfg_attr(optimized, inline(always))]
fn handle_pos_and_load<T: StackValue + Display + Copy>(
    stack_frame: &mut StackFrame,
    name_starts: &str,
) -> Result<()> {
    let pos = stack_frame.extract_one_byte();
    handle_load::<T, _>(stack_frame, pos, name_starts)
}

#[cfg_attr(optimized, inline(always))]
pub(crate) fn handle_load<T: StackValue + Display + Copy, POS: Display + Copy>(
    stack_frame: &mut StackFrame,
    pos: POS,
    name_starts: &str,
) -> Result<()>
where
    usize: From<POS>,
{
    let value: T = stack_frame.get_local(pos.into());
    stack_frame.push(value)?;

    stack_frame.incr_pc();
    trace!("{name_starts}{pos} -> value={value}");
    Ok(())
}

/// `aaload`: loads a reference out of an object array.
///
/// Deliberately not sharing [`handle_array_load`] with the primitive array loads. The heap hands
/// back untagged `i32` chunks, and only the opcode knows they are a reference — so the tagged slot
/// is built here, where that is evident, rather than inferred inside a `StackValue` impl that
/// cannot see the context.
fn handle_ref_array_load(stack_frames: &mut StackFrames) -> Result<()> {
    let (arrayref, index) = {
        let stack_frame = last_frame_mut(stack_frames)?;
        let index = stack_frame.pop();
        let arrayref = stack_frame.pop();
        (arrayref, index)
    };
    let Some(element) = element(arrayref, index, stack_frames)? else {
        return Ok(());
    };
    let Element::Narrow(reference) = element else {
        return Err(Error::new_execution(&format!(
            "AALOAD -> no reference at index {index} of array {arrayref}"
        )));
    };
    let value = Slot::Ref(reference);

    let stack_frame = last_frame_mut(stack_frames)?;
    stack_frame.push(value)?;
    stack_frame.incr_pc();
    trace!("AALOAD -> arrayref={arrayref}, index={index}, value={value}");

    Ok(())
}

fn handle_array_load<T: StackValue + Display + Copy>(
    stack_frames: &mut StackFrames,
    name_starts: &str,
) -> Result<()> {
    let (arrayref, index) = {
        let stack_frame = last_frame_mut(stack_frames)?;
        let index = stack_frame.pop();
        let arrayref = stack_frame.pop();
        (arrayref, index)
    };
    let Some(element) = element(arrayref, index, stack_frames)? else {
        return Ok(());
    };
    let value: T = match element {
        Element::Narrow(chunk) => T::from_vec(&[chunk]),
        Element::Wide(chunks) => T::from_vec(&[(chunks >> 32) as i32, chunks as i32]),
    };
    let stack_frame = last_frame_mut(stack_frames)?;
    stack_frame.push(value)?;
    stack_frame.incr_pc();
    trace!("{name_starts} -> arrayref={arrayref}, index={index}, value={value}");

    Ok(())
}

/// The element at `index` of the array `arrayref`, with one look at the array. `None` if there
/// is none, and then the exception for it is thrown: a `NullPointerException` for no array, an
/// `ArrayIndexOutOfBoundsException` for an array that has no such element.
fn element(arrayref: i32, index: i32, stack_frames: &mut StackFrames) -> Result<Option<Element>> {
    if arrayref == 0 {
        throw_null_pointer_exception(stack_frames)?;
        return Ok(None);
    }
    let element = HEAP.get_array_element(arrayref, index)?;
    if element.is_none() {
        let length = HEAP.get_array_len(arrayref)?;
        throw_array_index_out_of_bounds(index, length, stack_frames)?;
    }
    Ok(element)
}
