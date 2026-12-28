use crate::vm::error::{Error, Result};
use crate::vm::exception::helpers::throw_negative_array_size_exception;
use crate::vm::execution_engine::common::last_frame_mut;
use crate::vm::execution_engine::opcode::*;
use crate::vm::execution_engine::ops_comparison_processor::branch1arg;
use crate::vm::execution_engine::ops_load_processor::handle_load;
use crate::vm::execution_engine::ops_math_processor::increment;
use crate::vm::execution_engine::ops_reference_processor::named_class;
use crate::vm::execution_engine::ops_store_processor::handle_store;
use crate::vm::gc;
use crate::vm::heap::heap::HEAP;
use crate::vm::heap::java_instance::ArrayType;
use crate::vm::stack::slot::Slot;
use crate::vm::stack::stack_frame::{StackFrame, StackFrames};
use crate::vm::stack::stack_value::StackValue;
use std::fmt::Display;
use tracing::trace;

pub(crate) fn process(code: u8, stack_frames: &mut StackFrames) -> Result<()> {
    let stack_frame = last_frame_mut(stack_frames)?;
    match code {
        WIDE => {
            let opcode = stack_frame.extract_one_byte();
            match opcode {
                ILOAD => handle_pos_and_load::<i32>(stack_frame, "WIDE ILOAD ")?,
                LLOAD => handle_pos_and_load::<i64>(stack_frame, "WIDE LLOAD ")?,
                FLOAD => handle_pos_and_load::<f32>(stack_frame, "WIDE FLOAD ")?,
                DLOAD => handle_pos_and_load::<f64>(stack_frame, "WIDE DLOAD ")?,
                ALOAD => handle_pos_and_load::<Slot>(stack_frame, "WIDE ALOAD ")?,
                ISTORE => handle_pos_and_store::<i32>(stack_frame, "WIDE ISTORE "),
                LSTORE => handle_pos_and_store::<i64>(stack_frame, "WIDE LSTORE "),
                FSTORE => handle_pos_and_store::<f32>(stack_frame, "WIDE FSTORE "),
                DSTORE => handle_pos_and_store::<f64>(stack_frame, "WIDE DSTORE "),
                ASTORE => handle_pos_and_store::<Slot>(stack_frame, "WIDE ASTORE "),
                IINC => increment(
                    stack_frame,
                    |sf| sf.extract_two_bytes() as usize,
                    |sf| sf.extract_two_bytes(),
                    "WIDE IINC",
                ),
                _ => {
                    return Err(Error::new_execution(&format!(
                        "Error executing WIDE opcode {opcode}"
                    )))
                }
            }
        }
        MULTIANEWARRAY => {
            let class_index = stack_frame.extract_two_bytes() as u16;
            let dimension_number = stack_frame.extract_one_byte();

            // the constant names the type of the outermost array: it is found by the name
            // once, and kept with the constant
            let named = named_class(stack_frame, class_index)?;
            let of = named.as_array().ok_or_else(|| {
                Error::new_execution(&format!("{} is no class of arrays", named.name()))
            })?;

            // the lengths are on the stack from the outermost array to the innermost
            let mut dimentions: Vec<i32> =
                (0..dimension_number).map(|_| stack_frame.pop()).collect();
            dimentions.reverse();
            // every length has to be one an array can have, those of the arrays that a length
            // of zero above them leaves unmade as well
            if let Some(&length) = dimentions.iter().find(|length| **length < 0) {
                trace!(
                    "MULTIANEWARRAY -> type={}, length={length} throws NegativeArraySizeException",
                    of.name()
                );
                return throw_negative_array_size_exception(length, stack_frames);
            }

            // for all the arrays at once: either all of them are made, or none
            gc::make_room_for_arrays(of, &dimentions)?;
            let root_array_ref = create_n_array(of, &dimentions)?;
            stack_frame.push(Slot::Ref(root_array_ref))?;

            stack_frame.incr_pc();
            trace!(
                "MULTIANEWARRAY -> type={}, dimension_number={dimension_number}, root_array_ref={root_array_ref}",
                of.name()
            );
        }
        IFNULL => branch1arg(|a| a == 0, stack_frame, "IFNULL"),
        IFNONNULL => branch1arg(|a| a != 0, stack_frame, "IFNONNULL"),
        GOTO_W => {
            let stack_frame = last_frame_mut(stack_frames)?;
            let offset = stack_frame.get_four_bytes_ahead();
            stack_frame.advance_pc_wide(offset);
            trace!("GOTO_W -> offset={offset}");
        }
        _ => {
            return Err(Error::new_execution(&format!(
                "Unknown extended opcode: {}",
                code
            )));
        }
    }

    Ok(())
}

fn handle_pos_and_load<T: StackValue + Display + Copy>(
    stack_frame: &mut StackFrame,
    name_starts: &str,
) -> Result<()> {
    let pos = stack_frame.extract_two_bytes();
    handle_load::<T, _>(stack_frame, pos as usize, name_starts)
}

fn handle_pos_and_store<T: StackValue + Display + Copy>(
    stack_frame: &mut StackFrame,
    name_starts: &str,
) {
    let pos = stack_frame.extract_two_bytes();
    handle_store::<T, _>(stack_frame, pos as usize, name_starts);
}

/// Makes an array of the type `of` with `dimensions[0]` elements, and the arrays its elements
/// refer to down to as many levels as there are `dimensions`, each as long as the length of
/// its level says. There is room for all of them on the heap, and no length is negative.
fn create_n_array(of: &'static ArrayType, dimensions: &[i32]) -> Result<i32> {
    let (&length, below) = dimensions
        .split_first()
        .ok_or_else(|| Error::new_execution("An array of no dimensions"))?;
    let arrayref = HEAP.create_array_of(of, length);

    if !below.is_empty() && length > 0 {
        let of_elements = of.of_elements().ok_or_else(|| {
            Error::new_execution(&format!("The elements of {} are no arrays", of.name()))
        })?;
        for index in 0..length {
            let element = create_n_array(of_elements, below)?;
            HEAP.set_array_element(arrayref, index, element.to_word())?;
        }
    }

    Ok(arrayref)
}
