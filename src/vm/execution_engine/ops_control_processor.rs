use crate::vm::error::{Error, Result};
use crate::vm::execution_engine::common::last_frame_mut;
use crate::vm::execution_engine::opcode::*;
use crate::vm::gc::finalization;
use crate::vm::stack::slot::Slot;
use crate::vm::stack::stack_frame::{StackFrame, StackFrames};
use crate::vm::stack::stack_value::StackValue;
use std::fmt::Display;
use tracing::trace;

// Made part of the interpreter's loop, as the handlers it calls are: see `Engine::interpret`.
#[cfg_attr(optimized, inline(always))]
pub(crate) fn process(code: u8, stack_frames: &mut StackFrames) -> Result<Vec<i32>> {
    let mut last_value = vec![];
    match code {
        GOTO => {
            let stack_frame = last_frame_mut(stack_frames)?;
            let offset = stack_frame.get_two_bytes_ahead();
            stack_frame.advance_pc(offset);
            trace!("GOTO -> offset={offset}");
        }
        LOOKUPSWITCH => {
            let stack_frame = last_frame_mut(stack_frames)?;
            let key: i32 = stack_frame.pop();
            let instruction_pc = stack_frame.pc() as i16;
            stack_frame.adjust_pc_to_4();

            let default_offset = stack_frame.extract_four_bytes() as i16;
            let npairs = stack_frame.extract_four_bytes();

            let mut matched_offset = None;
            for _ in 0..npairs {
                let case_key = stack_frame.extract_four_bytes();
                let offset = stack_frame.extract_four_bytes() as i16;

                if key == case_key {
                    //todo: add me to cache
                    matched_offset = Some(offset);
                    break;
                }
            }

            let offset = matched_offset.unwrap_or(default_offset);
            let current_pc = stack_frame.pc() as i16;
            stack_frame.advance_pc(offset + instruction_pc - current_pc);

            trace!("LOOKUPSWITCH -> offset={offset}, npairs={npairs}");
        }
        TABLESWITCH => {
            let stack_frame = last_frame_mut(stack_frames)?;
            let key_index: i32 = stack_frame.pop();
            let instruction_pc = stack_frame.pc() as i16;
            stack_frame.adjust_pc_to_4();

            let default_offset = stack_frame.extract_four_bytes();
            let from = stack_frame.extract_four_bytes();
            let to = stack_frame.extract_four_bytes();

            let offset_table = (from..=to)
                .map(|_| stack_frame.extract_four_bytes())
                .collect::<Vec<_>>(); //todo: add me to cache

            let offset = offset_table
                .get((key_index - from) as usize)
                .copied()
                .unwrap_or(default_offset);
            let current_pc = stack_frame.pc() as i16;
            stack_frame.advance_pc(offset as i16 + instruction_pc - current_pc);

            trace!("TABLESWITCH -> offset={offset}, from={from}, to={to}");
        }
        IRETURN => last_value = perform_return::<i32>(stack_frames, "IRETURN")?,
        LRETURN => last_value = perform_return::<i64>(stack_frames, "LRETURN")?,
        FRETURN => last_value = perform_return::<f32>(stack_frames, "FRETURN")?,
        DRETURN => last_value = perform_return::<f64>(stack_frames, "DRETURN")?,
        ARETURN => last_value = perform_return::<Slot>(stack_frames, "ARETURN")?,
        RETURN => {
            // Where the constructor of `Object` returns, an object of a class with a finalizer is
            // registered for it, as on HotSpot: not before, and whatever its own constructors
            // then do. The frame holds the object while the class library notes it.
            if let Some(object) = stack_frames.last().and_then(StackFrame::constructed_object) {
                finalization::register(object)?;
            }
            last_value = vec![];
            stack_frames.exit_frame();
            trace!("RETURN");
        }
        _ => {
            return Err(Error::new_execution(&format!(
                "Unknown control opcode: {}",
                code
            )));
        }
    }

    Ok(last_value)
}

fn perform_return<T: StackValue + Copy + Display>(
    stack_frames: &mut StackFrames,
    name: &str,
) -> Result<Vec<i32>> {
    let stack_frame = last_frame_mut(stack_frames)?;
    let result: T = stack_frame.pop();

    stack_frames.exit_frame();
    let returned = match stack_frames.last_mut() {
        // the value goes to the frame that made the call, and nowhere else
        Some(next_frame) => {
            next_frame.push(result)?;
            Vec::new()
        }
        // the first frame of a run returns to whoever started the run
        None => result.to_vec(),
    };

    trace!("{name} -> {result}");
    Ok(returned)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frames_returning<T: StackValue>(value: T, callers: usize) -> StackFrames {
        let mut frames: Vec<_> = (0..callers).map(|_| StackFrame::for_test(0, 2)).collect();
        let mut returning = StackFrame::for_test(0, 2);
        returning.push(value).unwrap();
        frames.push(returning);
        StackFrames::new(frames)
    }

    /// A value a method returns goes to the frame that called it, as what it is.
    #[test]
    fn should_return_a_value_to_the_frame_that_made_the_call() {
        let mut stack_frames = frames_returning(Slot::Ref(7), 1);
        let returned = perform_return::<Slot>(&mut stack_frames, "ARETURN").unwrap();
        assert!(returned.is_empty());
        let caller = last_frame_mut(&mut stack_frames).unwrap();
        assert_eq!(caller.ref_slots().collect::<Vec<_>>(), vec![7]);

        let mut stack_frames = frames_returning(i64::MIN + 5, 1);
        let returned = perform_return::<i64>(&mut stack_frames, "LRETURN").unwrap();
        assert!(returned.is_empty());
        let caller = last_frame_mut(&mut stack_frames).unwrap();
        assert_eq!(caller.pop::<i64>(), i64::MIN + 5);
    }

    /// The first frame of a run returns to whoever started the run, which is where its value
    /// goes.
    #[test]
    fn should_return_the_value_of_the_first_frame_to_whoever_started_the_run() {
        let mut stack_frames = frames_returning(42i32, 0);
        let returned = perform_return::<i32>(&mut stack_frames, "IRETURN").unwrap();
        assert_eq!(returned, vec![42]);
        assert!(stack_frames.is_empty());

        let mut stack_frames = frames_returning(1.5f64, 0);
        let returned = perform_return::<f64>(&mut stack_frames, "DRETURN").unwrap();
        assert_eq!(f64::from_vec(&returned), 1.5);
    }
}
