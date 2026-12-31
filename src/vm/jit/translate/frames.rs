//! The frame of a call, made and taken away by machine code: a call of a method that is known when
//! the code is made, and the returns (`docs/jit.md` §4.4).
//!
//! The code does to the frames what `StackFrames::new_frame_of_a_call` and `exit_frame` do. It
//! looks first whether anything is in the way that only the VM can do, and goes the way of the VM
//! then, by the function that a call and a return go by otherwise: nothing is done by that time.
//!
//! | In the way of a call | In the way of a return |
//! |---|---|
//! | the thread is asked to stop, or the heap is overfull | the frame holds a monitor |
//! | no room for the frame, on the Java stack or on the machine stack | it is the first frame of a run |
//! | the slots of the caller are not in the memory of the thread | the slots of the frame are not |
//! | the method has no code yet | |
//! | the object of the call is null | |

use super::{frame, Call, Code, Held};
use crate::vm::execution_engine::opcode::*;
use crate::vm::execution_engine::thread_stack::frame_bytes;
use crate::vm::jit::runtime::{
    back_from_a_call, method_to_have_inside, methods_of_objects, overfull_flag, words_of_this,
    ToldBy, LEFT, RETURNED, WAY_TO_THE_FRAMES as WAY,
};
use crate::vm::method_area::method_refs::MethodRef;
use crate::vm::stack::slot::Slot;
use crate::vm::stack::stack_frame::FrameMethod;
use cranelift_codegen::ir::condcodes::IntCC;
use cranelift_codegen::ir::{types, Block, InstBuilder, Value};

/// The most locals beside its arguments that a method has for its frame to be made here: each is
/// cleared by an instruction of its own.
const MOST_TO_CLEAR: usize = 16;

/// How many methods of a call on an object the code calls by itself at the most.
const MOST_METHODS: usize = 3;

/// How many bytes an `invokestatic` is, and an `invokespecial`.
const BYTES_OF_A_CALL: usize = 3;

/// How many bytes an `invokeinterface` is.
const BYTES_OF_A_CALL_BY_AN_INTERFACE: usize = 5;

/// What a return has to know of the method of the code.
#[derive(Clone, Copy, Debug)]
pub(in crate::vm::jit) struct OfTheMethod {
    /// What a frame of it is charged on the Java stack.
    pub(in crate::vm::jit) stack_bytes: usize,
    /// Whether its frames are left to the VM: a test stops the code at a return, and the
    /// constructor of `Object` notes an object with a finalizer.
    pub(in crate::vm::jit) by_the_vm: bool,
    /// How many words the object has at the least that the method is called on
    /// (`runtime::words_of_this`).
    pub(in crate::vm::jit) words_of_this: Option<usize>,
}

impl OfTheMethod {
    pub(in crate::vm::jit) fn of(method: &FrameMethod) -> Self {
        Self {
            stack_bytes: frame_bytes(method.locals(), method.operand_stack_slots()),
            by_the_vm: method.is_the_object_constructor(),
            words_of_this: words_of_this(method),
        }
    }

    /// Of a method whose frames are left to the VM: a test stops the code at a return.
    #[cfg(test)]
    pub(in crate::vm::jit) const BY_THE_VM: OfTheMethod = OfTheMethod {
        stack_bytes: 0,
        by_the_vm: true,
        words_of_this: None,
    };
}

impl Code<'_, '_> {
    fn load(&mut self, of: types::Type, at: Value, offset: i32) -> Value {
        self.builder.ins().load(of, Self::flags(), at, offset)
    }

    fn store(&mut self, value: Value, at: Value, offset: i32) {
        self.builder.ins().store(Self::flags(), value, at, offset);
    }

    fn number(&mut self, of: types::Type, number: usize) -> Value {
        self.builder.ins().iconst(of, number as i64)
    }

    /// Where the frames of the run are told (`StackFrames`), and where the next frame goes: right
    /// after the frame of the code.
    fn frames_and_the_next(&mut self) -> (Value, Value) {
        let frames = self.load(types::I64, self.context, WAY.frames_at);
        let next = self.load(types::I64, frames, WAY.next_at);
        (frames, next)
    }
}

/// Writes the return `op`, which the method runs with an operand stack of `depth` slots: the frame
/// goes, and what is returned gets on the operand stack of the caller. Where something is in the
/// way, the code goes on with what is written next, with the frame as it was.
pub(super) fn return_(code: &mut Code<'_, '_>, op: u8, depth: usize) {
    if code.of_the_method.by_the_vm {
        return;
    }
    let slots = match op {
        RETURN => 0,
        LRETURN | DRETURN => 2,
        _ => 1,
    };
    let Some(first) = depth.checked_sub(slots) else {
        return;
    };
    let (frames, next) = code.frames_and_the_next();
    let own = code
        .builder
        .ins()
        .iadd_imm_s(next, -i64::from(WAY.bytes_of_a_frame));
    let caller = code
        .builder
        .ins()
        .iadd_imm_s(own, -i64::from(WAY.bytes_of_a_frame));
    let oldest = code.load(types::I64, frames, WAY.oldest_at);
    let entered = code.load(types::I64, own, WAY.entered_monitors_at);
    let own_slots = code.load(types::I64, own, WAY.own_slots_at);
    let held = code.load(types::I32, own, WAY.held_monitor_at);
    let held = code.builder.ins().uextend(types::I64, held);
    let any = code.builder.ins().bor(entered, own_slots);
    let any = code.builder.ins().bor(any, held);
    let any = code.builder.ins().icmp_imm_s(IntCC::NotEqual, any, 0);
    let is_first = code.builder.ins().icmp(IntCC::Equal, own, oldest);
    let in_the_way = code.builder.ins().bor(any, is_first);
    let by_the_vm = code.builder.create_block();
    code.builder.set_cold_block(by_the_vm);
    let goes = code.builder.create_block();
    code.builder
        .ins()
        .brif(in_the_way, by_the_vm, &[], goes, &[]);
    code.builder.switch_to_block(goes);

    if slots > 0 {
        let of_the_caller = code.load(types::I64, caller, WAY.slots_at);
        let top = code.load(types::I32, caller, WAY.top_at);
        let top_in_bytes = code.builder.ins().uextend(types::I64, top);
        let top_in_bytes = code
            .builder
            .ins()
            .imul_imm_s(top_in_bytes, Slot::BYTES as i64);
        let place = code.builder.ins().iadd(of_the_caller, top_in_bytes);
        for slot in 0..slots {
            let held = code.slot(code.of_the_stack(first + slot));
            code.write_at(place, slot, held);
        }
        let top = code.builder.ins().iadd_imm_s(top, slots as i64);
        code.store(top, caller, WAY.top_at);
    }
    let no_pc = code
        .builder
        .ins()
        .iconst(types::I32, i64::from(WAY.no_pc as i32));
    code.store(no_pc, caller, WAY.ex_pc_at);
    code.store(own, frames, WAY.next_at);
    let used = code.load(types::I64, frames, WAY.stack_used_at);
    let stack_bytes = code.of_the_method.stack_bytes as i64;
    let used = code.builder.ins().iadd_imm_s(used, -stack_bytes);
    code.store(used, frames, WAY.stack_used_at);
    let returned = code.builder.ins().iconst(types::I64, RETURNED);
    code.builder.ins().return_(&[returned]);

    code.builder.switch_to_block(by_the_vm);
}

/// Writes the call `call`, an `invokestatic` or an `invokespecial`, by the constant `called`, at
/// `pc`, which the method runs with an operand stack of `depth` slots. Returns whether it did: a
/// call that is not made here goes by the VM.
pub(super) fn call(
    code: &mut Code<'_, '_>,
    call: Call,
    called: &'static MethodRef,
    pc: usize,
    depth: usize,
) -> bool {
    let special = call == Call::Special;
    if !can_make_calls(code) || !matches!(call, Call::Static | Call::Special) {
        return false;
    }
    let Some((method, chunks)) = method_to_have_inside(called, special) else {
        return false;
    };
    if !can_be_called(method, chunks) {
        return false;
    }
    let is_a_constructor = || {
        let target = called.of_special();
        target.is_some_and(|target| target.is_a_constructor())
    };
    let asks_for_null = special && !is_a_constructor();
    code.write_back(depth);
    let before = code.known.clone();
    let by_the_vm = code.builder.create_block();
    let on = code.builder.create_block();
    call_of(
        code,
        method,
        chunks,
        asks_for_null,
        (pc, depth),
        (by_the_vm, on),
        BYTES_OF_A_CALL,
    );

    // something was in the way
    code.builder.switch_to_block(by_the_vm);
    code.known.clone_from(&before);
    code.call(call, called, pc, depth);
    code.builder.ins().jump(on, &[]);
    code.builder.switch_to_block(on);
    code.goes_on_after_a_call(before);
    true
}

/// [`call`] for `invokevirtual` and `invokeinterface`: the code asks the object for its class, and
/// makes the call of the method that this class has, if it is one of those that the instruction has
/// run ([`methods_of_objects`]): the class tells it, or the number that a table has for the class
/// where there are many. The VM makes the call for every other object, and for null, which throws.
pub(super) fn call_on_an_object(
    code: &mut Code<'_, '_>,
    call: Call,
    called: &'static MethodRef,
    pc: usize,
    depth: usize,
) -> bool {
    if !can_make_calls(code) || !matches!(call, Call::Virtual | Call::Interface) {
        return false;
    }
    let met = methods_of_objects(called);
    let chunks = met.chunks;
    let methods = met.methods.into_iter();
    let methods: Vec<_> = methods
        .filter(|(_, method)| can_be_called(method, chunks))
        .take(MOST_METHODS)
        .collect();
    if methods.is_empty() {
        return false;
    }
    let bytes = match call {
        Call::Interface => BYTES_OF_A_CALL_BY_AN_INTERFACE,
        _ => BYTES_OF_A_CALL,
    };
    code.write_back(depth);
    let by_the_vm = code.builder.create_block();
    let on = code.builder.create_block();

    let reference = code.value_of(code.of_the_stack(depth - chunks));
    let before = code.known.clone();
    // the operand stack is in the frame, as it was before the call: the code can leave
    code.has_put = false;
    let is_known = code.known.words(reference).is_some();
    if !is_known {
        let is_null = code.builder.ins().icmp_imm_s(IntCC::Equal, reference, 0);
        let is_an_object = code.builder.create_block();
        code.builder
            .ins()
            .brif(is_null, by_the_vm, &[], is_an_object, &[]);
        code.builder.switch_to_block(is_an_object);
    }
    let (_, described_by) = code.object_of(reference, &mut None, pc, depth);
    if !is_known {
        let instance = code.to_an_object.kind_of_an_instance;
        let is_no_instance = code.is_not_of_the_kind(described_by, instance);
        let asks_its_class = code.builder.create_block();
        code.builder
            .ins()
            .brif(is_no_instance, by_the_vm, &[], asks_its_class, &[]);
        code.builder.switch_to_block(asks_its_class);
    }
    let told = code.told_of_the_method(described_by, met.told_by);
    for (its, method) in methods {
        let is_it = code
            .builder
            .ins()
            .icmp_imm_s(IntCC::Equal, told, its as i64);
        let calls = code.builder.create_block();
        let another = code.builder.create_block();
        code.builder.ins().brif(is_it, calls, &[], another, &[]);
        code.builder.switch_to_block(calls);
        call_of(
            code,
            method,
            chunks,
            false,
            (pc, depth),
            (by_the_vm, on),
            bytes,
        );
        code.builder.switch_to_block(another);
    }
    code.builder.ins().jump(by_the_vm, &[]);

    code.builder.switch_to_block(by_the_vm);
    code.known.clone_from(&before);
    code.call(call, called, pc, depth);
    code.builder.ins().jump(on, &[]);
    code.builder.switch_to_block(on);
    code.goes_on_after_a_call(before);
    true
}

/// What tells the methods that the code makes a call on an object by `called` of by itself, as
/// [`call_on_an_object`] writes them.
pub(super) fn told_to_call(
    called: &'static MethodRef,
) -> impl Iterator<Item = (ToldBy, u64, usize)> {
    let met = methods_of_objects(called);
    let methods = met.methods.into_iter();
    methods
        .filter(move |(_, method)| can_be_called(method, met.chunks))
        .take(MOST_METHODS)
        .map(move |(its, method)| (met.told_by, its, std::ptr::from_ref(method) as usize))
}

/// Whether the code makes the frames of its calls: not with a collection at every poll, where the
/// VM counts each call.
fn can_make_calls(code: &Code<'_, '_>) -> bool {
    !code.stress && !code.of_the_method.by_the_vm
}

/// Whether the code can make a frame of `method` for a call with `chunks` chunks of arguments.
fn can_be_called(method: &FrameMethod, chunks: usize) -> bool {
    let to_clear = method.locals().checked_sub(chunks);
    to_clear.is_some_and(|to_clear| to_clear <= MOST_TO_CLEAR)
}

/// Writes the call of `method` with the `chunks` chunks on top of the operand stack, which is in the
/// frame, for the instruction of `bytes` bytes at `pc`. The code goes on at `on` when the method
/// has returned, and at `by_the_vm`, with nothing done, if something is in the way.
fn call_of(
    code: &mut Code<'_, '_>,
    method: &'static FrameMethod,
    chunks: usize,
    asks_for_null: bool,
    (pc, depth): (usize, usize),
    (by_the_vm, on): (Block, Block),
    bytes: usize,
) {
    let locals = method.locals();
    let count = locals + method.operand_stack_slots();
    let to_clear = locals - chunks;
    let first_argument = code.of_the_stack(depth - chunks);
    let stack_bytes = frame_bytes(locals, method.operand_stack_slots());

    let (frames, next) = code.frames_and_the_next();
    let caller = code
        .builder
        .ins()
        .iadd_imm_s(next, -i64::from(WAY.bytes_of_a_frame));
    let slots = code
        .builder
        .ins()
        .iadd_imm_s(code.first_slot, i64::from(frame::slot_at(first_argument)));

    // what can be in the way, all of it asked before anything is done
    let mut in_the_way: Vec<Value> = Vec::new();
    let asked = code.load(types::I8, code.stop_flag, 0);
    let flag = code.number(types::I64, overfull_flag() as usize);
    let overfull = code.load(types::I8, flag, 0);
    let either = code.builder.ins().bor(asked, overfull);
    in_the_way.push(code.builder.ins().icmp_imm_s(IntCC::NotEqual, either, 0));
    let end = code.load(types::I64, frames, WAY.end_at);
    in_the_way.push(code.builder.ins().icmp(IntCC::Equal, next, end));
    let used = code.load(types::I64, frames, WAY.stack_used_at);
    let used = code.builder.ins().iadd_imm_s(used, stack_bytes as i64);
    let limit = code.load(types::I64, frames, WAY.stack_limit_at);
    in_the_way.push(
        code.builder
            .ins()
            .icmp(IntCC::UnsignedGreaterThan, used, limit),
    );
    let own_slots = code.load(types::I64, caller, WAY.own_slots_at);
    in_the_way.push(code.builder.ins().icmp_imm_s(IntCC::NotEqual, own_slots, 0));
    let slots_end = code
        .builder
        .ins()
        .iadd_imm_s(slots, (count * Slot::BYTES) as i64);
    let room_end = code.load(types::I64, frames, WAY.room_end_at);
    in_the_way.push(
        code.builder
            .ins()
            .icmp(IntCC::UnsignedGreaterThan, slots_end, room_end),
    );
    let stack = code.builder.ins().get_stack_pointer(types::I64);
    let machine_limit = code.load(types::I64, code.context, WAY.machine_stack_limit_at);
    in_the_way.push(
        code.builder
            .ins()
            .icmp(IntCC::UnsignedLessThan, stack, machine_limit),
    );
    let kept = code.number(types::I64, method.jit().where_the_code_is() as usize);
    let compiled = code
        .builder
        .ins()
        .atomic_load(types::I64, Code::flags(), kept);
    in_the_way.push(code.builder.ins().icmp_imm_s(IntCC::Equal, compiled, 0));
    if asks_for_null {
        let object = code.value_of(first_argument);
        in_the_way.push(code.builder.ins().icmp_imm_s(IntCC::Equal, object, 0));
    }
    let any = in_the_way
        .into_iter()
        .reduce(|one, other| code.builder.ins().bor(one, other));
    let goes = code.builder.create_block();
    let left = code.builder.create_block();
    code.builder.set_cold_block(left);
    code.builder
        .ins()
        .brif(any.expect("there are some"), by_the_vm, &[], goes, &[]);

    // the caller is past the call, with the place of the call noted, and the arguments are gone
    code.builder.switch_to_block(goes);
    let next_pc = pc + bytes;
    let place = code.number(types::I64, next_pc);
    code.store(place, caller, WAY.pc_at);
    let place = code.number(types::I32, pc);
    for at in [WAY.ex_pc_at, WAY.bci_at] {
        code.store(place, caller, at);
    }
    let top = code.number(types::I32, first_argument);
    code.store(top, caller, WAY.top_at);
    // the frame of the method, at its start
    let none = code.number(types::I64, 0);
    let bytecode = method.code();
    for (what, at) in [
        (std::ptr::from_ref(method) as usize, WAY.method_at),
        (bytecode.as_ptr() as usize, WAY.bytecode_at),
        (bytecode.len(), WAY.bytecode_length_at),
    ] {
        let what = code.number(types::I64, what);
        code.store(what, next, at);
    }
    for at in [WAY.pc_at, WAY.own_slots_at, WAY.entered_monitors_at] {
        code.store(none, next, at);
    }
    code.store(slots, next, WAY.slots_at);
    let locals_of_it = code.number(types::I32, locals);
    for at in [WAY.locals_at, WAY.top_at] {
        code.store(locals_of_it, next, at);
    }
    let count = code.number(types::I32, count);
    code.store(count, next, WAY.slot_count_at);
    let zero = code.number(types::I32, 0);
    for at in [WAY.bci_at, WAY.held_monitor_at] {
        code.store(zero, next, at);
    }
    let no_pc = code
        .builder
        .ins()
        .iconst(types::I32, i64::from(WAY.no_pc as i32));
    code.store(no_pc, next, WAY.ex_pc_at);
    let no_note = code.number(types::I8, 0);
    code.store(no_note, next, WAY.way_in_at);
    for local in 0..to_clear {
        code.store(none, slots, frame::slot_at(chunks + local));
    }
    let after = code
        .builder
        .ins()
        .iadd_imm_s(next, i64::from(WAY.bytes_of_a_frame));
    code.store(after, frames, WAY.next_at);
    code.store(used, frames, WAY.stack_used_at);

    let entry = code.load(types::I64, compiled, WAY.entry_at);
    let call_of_the_code = code.builder.ins().call_indirect(
        code.of_the_code,
        entry,
        &[code.context, slots, code.stop_flag, none],
    );
    let gone = code.builder.inst_results(call_of_the_code)[0];
    let has_returned = code.builder.ins().icmp_imm_s(IntCC::Equal, gone, RETURNED);
    code.builder.ins().brif(has_returned, on, &[], left, &[]);

    // the code of the method left in another way: the VM looks where the frames are
    code.builder.switch_to_block(left);
    let (signature, address) = (code.of_calls[0].0, back_from_a_call as *const () as usize);
    let back = code.number(types::I64, address);
    let next_pc = code.number(types::I64, next_pc);
    let back =
        code.builder
            .ins()
            .call_indirect(signature, back, &[code.context, next, next_pc, none]);
    let gone = code.builder.inst_results(back)[0];
    let is_on = code.builder.ins().icmp_imm_s(IntCC::NotEqual, gone, LEFT);
    code.builder.ins().brif(is_on, on, &[], code.leave, &[]);
}

impl Code<'_, '_> {
    /// Writes `held`, a slot, to the one that is `slot` slots after `place`.
    fn write_at(&mut self, place: Value, slot: usize, held: Held) {
        let of_the_code = std::mem::replace(&mut self.first_slot, place);
        self.write_slot(slot, held);
        self.first_slot = of_the_code;
    }
}
