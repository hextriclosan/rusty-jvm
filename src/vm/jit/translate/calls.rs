//! Calls, from code to code: `invokestatic`, `invokespecial`, `invokevirtual` and
//! `invokeinterface`, by a constant that the interpreter has read. Their handlers are in
//! `execution_engine/ops_reference_processor.rs`.
//!
//! By the handler, a call makes the code leave: the frame of the method is on top, the loop
//! runs it, and enters the code of the caller again when the method has returned. Here the
//! code makes the frame by itself and calls the code of the method on the machine stack
//! (`frames.rs`). Where something is in the way, and for a class of object that the instruction
//! had not met first, it calls a function of the VM (`runtime::call_static` and the three beside
//! it), which makes the frame as the handler makes it and calls the code of the method, if it has
//! any. When the method has returned, the code goes on after the call. The machine stack is only a
//! faster way through the frames: whenever the code of the method leaves for another reason than
//! its return, the code that called it leaves as well, and the loop goes on from the frames, which
//! are right (`docs/jit.md` §4.4).
//!
//! - **`invokestatic` and `invokespecial`** call one method whatever they are run on: the one
//!   that the interpreter keeps for the constant of the instruction when the method that
//!   calls is compiled. `invokestatic` keeps it once its class is initialized, so there is
//!   nothing left to do before the call. A native method and a `synchronized` one go by the
//!   handler.
//! - **`invokevirtual` and `invokeinterface`** call what the class of the object has for the
//!   constant, and the interpreter keeps that by the class. The function of the VM looks it
//!   up at each call. Where the object is null, where the instruction has not met an object
//!   of its class yet, and where the method is a native one or a `synchronized` one, the
//!   function has the handler make the call: the handler throws, or finds the method and
//!   keeps it.
//!
//! - **A static method of the JDK that the compiler knows** is no call (`known.rs`).
//!
//! A call by a constant that no instruction has read when the method is compiled goes by the
//! handler.

use super::{frames, inside, known, Call, Code};
use crate::vm::execution_engine::opcode::*;
use crate::vm::jit::runtime::{constant_of_a_call_on_an_object, is_get_class, method_of_a_call};
use crate::vm::method_area::java_class::Refs;
use crate::vm::method_area::method_refs::MethodRef;

/// Writes the machine code of the instruction `op` at `pc` with the operands `operands`, which
/// the method runs with an operand stack of `depth` slots, if it is one of these, with a
/// constant that the interpreter has read and a method that the code can call. Returns
/// whether it did.
pub(super) fn translate(
    code: &mut Code<'_, '_>,
    op: u8,
    operands: &[u8],
    pc: usize,
    depth: usize,
) -> bool {
    if op == INVOKESTATIC {
        let index = u16::from_be_bytes([operands[0], operands[1]]);
        if let Some(known) = known::known(code.refs, index) {
            known::translate(code, known, depth);
            return true;
        }
    }
    let Some((call, called)) = call_by(code.refs, op, operands) else {
        return false;
    };
    if call == Call::Virtual && is_get_class(called) {
        known::get_class(code, pc, depth);
        return true;
    }
    // a small method that the VM never looks into is no call: the code has its instructions
    let has_it_inside = inside::translate(code, call, called, pc, depth);
    if has_it_inside
        || frames::call(code, call, called, pc, depth)
        || frames::call_on_an_object(code, call, called, pc, depth)
    {
        return true;
    }
    code.call(call, called, pc, depth);
    true
}

/// The call that the instruction `op` with the operands `operands` is, and the constant that it
/// calls by, if it is one of the four, with a constant that the interpreter has read and a method
/// that the code can call. `refs` is what the interpreter has found of the class of the method.
pub(super) fn call_by(
    refs: Option<&'static Refs>,
    op: u8,
    operands: &[u8],
) -> Option<(Call, &'static MethodRef)> {
    let call = call_of(op)?;
    let index = u16::from_be_bytes([operands[0], operands[1]]);
    let called = refs.and_then(|refs| match call {
        Call::Static => method_of_a_call(refs, index, false),
        Call::Special => method_of_a_call(refs, index, true),
        Call::Virtual => constant_of_a_call_on_an_object(refs, index, None),
        // the chunks of the call and a zero come after the index
        Call::Interface => {
            constant_of_a_call_on_an_object(refs, index, Some([operands[2], operands[3]]))
        }
    });
    Some((call, called?))
}

/// Which call the instruction `op` is, if it is one of the four.
fn call_of(op: u8) -> Option<Call> {
    Some(match op {
        INVOKESTATIC => Call::Static,
        INVOKESPECIAL => Call::Special,
        INVOKEVIRTUAL => Call::Virtual,
        INVOKEINTERFACE => Call::Interface,
        _ => return None,
    })
}

/// [`call_by`] for a method inside, also where the handler has to make the call.
pub(super) fn call_read_by(
    refs: Option<&'static Refs>,
    op: u8,
    operands: &[u8],
) -> Option<(Call, &'static MethodRef)> {
    let call = call_of(op)?;
    let index = u16::from_be_bytes([operands[0], operands[1]]);
    Some((call, refs?.methods().kept(index)?))
}
