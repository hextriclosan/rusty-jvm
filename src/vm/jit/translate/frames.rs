//! The frame of a call, made and taken away by machine code: a call of a method that is known when
//! the code is made, and the returns (`docs/jit.md` §4.4).
//!
//! The code does to the frames what `StackFrames::new_frame_of_a_call` and `exit_frame` do. It
//! looks first whether anything is in the way that only the VM can do, and goes the way of the VM
//! then, by the function that a call and a return go by otherwise: nothing is done by that time.
//!
//! | In the way of a call | In the way of a return |
//! |---|---|
//! | the thread is asked to stop, or has to look at the heap | the frame has had a monitor |
//! | the Java stack and the machine stack have no room for the frame, or not much | it is the first frame of a run |
//! | the slots of the caller are not in the memory of the thread | the slots of the frame are not |
//! | the method has no code yet | |
//! | the object of the call is null | |
//!
//! The first two are one comparison: of how far up its stacks the thread would be with the limit that
//! its safepoint has for it, which every call is past while the VM has to see the calls
//! (`Safepoint::limit_of_calls`). A frame says by one flag whether anything is in the way of its
//! return (`left_to_the_vm`), and most of a new frame is a copy of what its method keeps
//! (`FrameMethod::FRAME_AT_ITS_START_AT`).

use super::inside::{MethodInside, MOST_SLOTS};
use super::plan::MOST_DEEP;
use super::{frame, Call, Code, Held};
use crate::vm::execution_engine::opcode::*;
use crate::vm::execution_engine::thread_stack::MACHINE_STACK_SHIFT;
use crate::vm::jit::runtime::{
    back_from_a_call, method_to_have_inside, methods_of_objects, words_of_this, MethodsOfObjects,
    ToldBy, LEFT, RETURNED, WAY_TO_THE_FRAMES as WAY,
};
use crate::vm::method_area::method_refs::MethodRef;
use crate::vm::stack::slot::Slot;
use crate::vm::stack::stack_frame::FrameMethod;
use cranelift_codegen::ir::condcodes::IntCC;
use cranelift_codegen::ir::{types, Block, BlockArg, InstBuilder, Value};
use cranelift_frontend::FunctionBuilder;
use std::hash::{DefaultHasher, Hash, Hasher};

/// The most locals beside its arguments that a method has for its frame to be made here: each is
/// cleared by an instruction of its own.
const MOST_TO_CLEAR: usize = 16;

/// How many bytes an `invokestatic` is, and an `invokespecial`.
const BYTES_OF_A_CALL: usize = 3;

/// How many bytes an `invokeinterface` is.
const BYTES_OF_A_CALL_BY_AN_INTERFACE: usize = 5;

/// What a return has to know of the method of the code.
#[derive(Clone, Copy, Debug)]
pub(in crate::vm::jit) struct OfTheMethod {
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
            by_the_vm: method.is_the_object_constructor(),
            words_of_this: words_of_this(method),
        }
    }

    /// Of a method whose frames are left to the VM: a test stops the code at a return.
    #[cfg(test)]
    pub(in crate::vm::jit) const BY_THE_VM: OfTheMethod = OfTheMethod {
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

    /// Takes the frames away that [`make`] made, by what it returned.
    pub(super) fn take_the_frames_away(&mut self, frames: Value, next: Value) {
        self.store(next, frames, WAY.next_at);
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
    let in_the_way = code.load(types::I8, own, WAY.left_to_the_vm_at);
    let by_the_vm = code.builder.create_block();
    code.builder.set_cold_block(by_the_vm);
    let goes = code.builder.create_block();
    code.builder
        .ins()
        .brif(in_the_way, by_the_vm, &[], goes, &[]);
    code.builder.switch_to_block(goes);

    // the first locals are where the arguments were, on the operand stack of the caller
    let place = code.first_slot;
    for slot in 0..slots {
        let held = code.slot(code.of_the_stack(first + slot));
        code.write_at(place, slot, held);
    }
    code.store(own, frames, WAY.next_at);
    let returned = RETURNED - slots as i64;
    let returned = code.builder.ins().iconst(types::I64, returned);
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
        Callee::Known(method),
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
/// makes the call of the method that this class has, if the instruction has run it
/// ([`methods_of_objects`]). Of one class or two the code has the method in itself. Where there are
/// more, a table has the method for the class, and the code calls whatever it finds there. The VM
/// makes the call for every other object, and for null, which throws.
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
    let methods = methods_to_call(&met);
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
    let calls = |code: &mut Code<'_, '_>, is_it: Value, method: Callee| {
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
    };
    match met.told_by {
        ToldBy::TheClass => {
            for (its, method) in methods {
                let is_it = code
                    .builder
                    .ins()
                    .icmp_imm_s(IntCC::Equal, told, its as i64);
                calls(code, is_it, Callee::Known(method));
            }
        }
        // zero if the table has no method for the class
        ToldBy::ATable(_) => calls(code, told, Callee::Found(told)),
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

/// The methods that the code makes a call on an object of by itself, each with what tells it. Where a
/// table tells them the code calls any, and these say that there is one.
fn methods_to_call(met: &MethodsOfObjects) -> Vec<(u64, &'static FrameMethod)> {
    let can_be_called = |method: &FrameMethod| match met.told_by {
        ToldBy::TheClass => can_be_called(method, met.chunks),
        ToldBy::ATable(_) => true,
    };
    let methods = met.methods.iter().copied();
    methods
        .filter(|(_, method)| can_be_called(method))
        .collect()
}

/// Hashes what the code of a call on an object by `called` depends on, as [`call_on_an_object`] writes
/// it: the methods of one class or two, in any order, or the table, which is the same whatever
/// methods come to it.
pub(super) fn hash_told_to_call(called: &'static MethodRef, into: &mut impl Hasher) {
    let met = methods_of_objects(called);
    let methods = methods_to_call(&met);
    if let (ToldBy::ATable(_), false) = (met.told_by, methods.is_empty()) {
        return met.told_by.hash(into);
    }
    let told = methods.into_iter().map(|(its, method)| {
        let mut hasher = DefaultHasher::new();
        (met.told_by, its, std::ptr::from_ref(method) as usize).hash(&mut hasher);
        hasher.finish()
    });
    told.fold(0, |all, one| all ^ one).hash(into);
}

/// Writes where the code is entered whether the stacks have no room for the frames of methods inside,
/// as many as the code ever makes at once (`inside.rs`): not zero then, or if the slots of the frame
/// are not in the memory of the thread. `first_slot` is where the first slot of the frame is.
pub(super) fn has_no_room_for_frames(
    builder: &mut FunctionBuilder<'_>,
    [context, first_slot, stop_flag]: [Value; 3],
) -> Value {
    let flags = Code::flags();
    let write = builder.ins();
    let frames = write.load(types::I64, flags, context, WAY.frames_at);
    let next = builder.ins().load(types::I64, flags, frames, WAY.next_at);
    let own_slots = WAY.own_slots_at - WAY.bytes_of_a_frame;
    let own_slots = builder.ins().load(types::I64, flags, next, own_slots);
    let has_own = builder.ins().icmp_imm_s(IntCC::NotEqual, own_slots, 0);
    let most = MOST_DEEP * WAY.bytes_of_a_frame as usize + MOST_SLOTS * Slot::BYTES;
    let place = builder.ins().iadd(next, first_slot);
    let place = builder.ins().iadd_imm_s(place, most as i64);
    let machine_stack = builder.ins().get_stack_pointer(types::I64);
    let shift = i64::from(MACHINE_STACK_SHIFT);
    let machine_stack = builder.ins().ushr_imm_u(machine_stack, shift);
    let place = builder.ins().isub(place, machine_stack);
    // the limit that holds also while the thread is asked to stop: the code can run for long
    let limit = WAY.usual_limit_at;
    let limit = builder.ins().load(types::I64, flags, stop_flag, limit);
    let past = builder.ins().icmp(IntCC::SignedGreaterThan, place, limit);
    builder.ins().bor(past, has_own)
}

/// Writes the frames of `methods`, each called by the one before it and the first by the method of
/// the code: each is past its call, but for the last. Their slots are written. Returns where the
/// frames of the run are told, and where the next frame went before.
pub(super) fn make(code: &mut Code<'_, '_>, methods: &[MethodInside]) -> (Value, Value) {
    let (frames, next) = code.frames_and_the_next();
    let bytes = WAY.bytes_of_a_frame;
    let mut first_of_the_caller = 0;
    for (number, inside) in methods.iter().enumerate() {
        let own = number as i32 * bytes;
        let top = inside.first_local - first_of_the_caller;
        is_past_a_call(
            code,
            (next, own - bytes),
            (inside.called_at, inside.goes_on_at, top),
        );
        let first_slot = i64::from(frame::slot_at(inside.first_local));
        let slots = code.builder.ins().iadd_imm_s(code.first_slot, first_slot);
        let method = code.number(types::I64, std::ptr::from_ref(inside.method) as usize);
        starts(code, method, (next, own), slots);
        let number = code.number(types::I8, number + 1);
        code.store(number, next, own + WAY.inside_at);
        first_of_the_caller = inside.first_local;
    }
    let bytes = i64::from(bytes) * methods.len() as i64;
    let after = code.builder.ins().iadd_imm_s(next, bytes);
    code.store(after, frames, WAY.next_at);
    (frames, next)
}

/// Writes to the frame that is `at` bytes after `frames` that it is past the call at `pc`, and goes on
/// at `next_pc`: the arguments are gone, and the operand stack ends at the slot `top` of the frame.
fn is_past_a_call(
    code: &mut Code<'_, '_>,
    (frames, at): (Value, i32),
    (pc, next_pc, top): (usize, usize, usize),
) {
    let place = code.number(types::I64, next_pc);
    code.store(place, frames, at + WAY.pc_at);
    let place = code.number(types::I64, pc | pc << 32);
    code.store(place, frames, at + WAY.bci_at);
    let top = code.number(types::I32, top);
    code.store(top, frames, at + WAY.top_at);
}

/// Writes a frame of the method at `method` at its start, `at` bytes after `frames`, with its slots at `slots`. It
/// owns nothing, as the place of it says already.
fn starts(code: &mut Code<'_, '_>, method: Value, (frames, at): (Value, i32), slots: Value) {
    for word in (0..FrameMethod::BYTES_THAT_ARE_COPIED as i32).step_by(16) {
        let words = code.load(types::I128, method, WAY.frame_at_its_start_at + word);
        code.store(words, frames, at + word);
    }
    code.store(slots, frames, at + WAY.slots_at);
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

/// The method of a call, for [`call_of`].
#[derive(Clone, Copy)]
enum Callee {
    /// The code is made for this one.
    Known(&'static FrameMethod),
    /// The code found where it is. It asks the method for what a frame of it has.
    Found(Value),
}

/// Writes the call of `method` with the `chunks` chunks on top of the operand stack, which is in the
/// frame, for the instruction of `bytes` bytes at `pc`. The code goes on at `on` when the method
/// has returned, and at `by_the_vm`, with nothing done, if something is in the way.
fn call_of(
    code: &mut Code<'_, '_>,
    method: Callee,
    chunks: usize,
    asks_for_null: bool,
    (pc, depth): (usize, usize),
    (by_the_vm, on): (Block, Block),
    bytes: usize,
) {
    let first_argument = code.of_the_stack(depth - chunks);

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
    // how far up the two stacks are with the frame (`thread_stack::limit_of_calls_by_code`)
    let (the_method, bytes_of_locals, bytes_of_slots) = match method {
        Callee::Known(method) => {
            let bytes = (method.locals() + method.operand_stack_slots()) * Slot::BYTES;
            let method = code.number(types::I64, std::ptr::from_ref(method) as usize);
            (method, None, code.number(types::I64, bytes))
        }
        Callee::Found(method) => {
            let bytes = |code: &mut Code<'_, '_>, at| {
                let slots = code.load(types::I64, method, at);
                let bytes_of_a_slot = Slot::BYTES.trailing_zeros();
                code.builder
                    .ins()
                    .ishl_imm_u(slots, i64::from(bytes_of_a_slot))
            };
            let of_locals = bytes(code, WAY.locals_at);
            let of_the_stack = bytes(code, WAY.operand_stack_at);
            let of_both = code.builder.ins().iadd(of_locals, of_the_stack);
            (method, Some(of_locals), of_both)
        }
    };
    let place = code.builder.ins().iadd(next, slots);
    let place = code.builder.ins().iadd(place, bytes_of_slots);
    let machine_stack = code.builder.ins().get_stack_pointer(types::I64);
    let machine_stack = code
        .builder
        .ins()
        .ushr_imm_u(machine_stack, i64::from(MACHINE_STACK_SHIFT));
    let place = code.builder.ins().isub(place, machine_stack);
    let of_the_frame = i64::from(WAY.bytes_of_a_frame);
    let place = code.builder.ins().iadd_imm_s(place, of_the_frame);
    let limit = code.load(types::I64, code.stop_flag, WAY.limit_of_calls_at);
    in_the_way.push(
        code.builder
            .ins()
            .icmp(IntCC::SignedGreaterThan, place, limit),
    );
    let own_slots = code.load(types::I64, caller, WAY.own_slots_at);
    in_the_way.push(code.builder.ins().icmp_imm_s(IntCC::NotEqual, own_slots, 0));
    // what is read by the pointer was written before the pointer: no order is asked for
    let compiled = code.load(types::I64, the_method, WAY.compiled_at);
    in_the_way.push(code.builder.ins().icmp_imm_s(IntCC::Equal, compiled, 0));
    if asks_for_null {
        let object = code.value_of(first_argument);
        in_the_way.push(code.builder.ins().icmp_imm_s(IntCC::Equal, object, 0));
    }
    let left = code.builder.create_block();
    code.builder.set_cold_block(left);
    for is_in_the_way in in_the_way {
        let goes = code.builder.create_block();
        code.builder
            .ins()
            .brif(is_in_the_way, by_the_vm, &[], goes, &[]);
        code.builder.switch_to_block(goes);
    }

    // the caller is past the call, with the place of the call noted, and the arguments are gone
    let next_pc = pc + bytes;
    let top = first_argument - code.slots.first_of_the_method();
    is_past_a_call(code, (caller, 0), (pc, next_pc, top));
    starts(code, the_method, (next, 0), slots);
    let none = code.number(types::I64, 0);
    match (method, bytes_of_locals) {
        (Callee::Known(method), _) => {
            for local in chunks..method.locals() {
                code.store(none, slots, frame::slot_at(local));
            }
        }
        (Callee::Found(_), bytes_of_locals) => {
            let bytes_of_locals = bytes_of_locals.expect("the method was asked");
            code.clear(slots, frame::slot_at(chunks), bytes_of_locals);
        }
    }
    let after = code
        .builder
        .ins()
        .iadd_imm_s(next, i64::from(WAY.bytes_of_a_frame));
    code.store(after, frames, WAY.next_at);

    let entry = code.load(types::I64, compiled, WAY.entry_at);
    let call_of_the_code = code.builder.ins().call_indirect(
        code.of_the_code,
        entry,
        &[code.context, slots, code.stop_flag, none],
    );
    let gone = code.builder.inst_results(call_of_the_code)[0];
    let has_returned = code
        .builder
        .ins()
        .icmp_imm_s(IntCC::SignedLessThanOrEqual, gone, RETURNED);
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
    /// Writes a loop that clears the slots from `first` bytes after `slots` to `end` bytes after it:
    /// the locals of a method that are no arguments. Most methods have none, or a few.
    fn clear(&mut self, slots: Value, first: i32, end: Value) {
        let end = self.builder.ins().iadd(slots, end);
        let first = self.builder.ins().iadd_imm_s(slots, i64::from(first));
        let asks = self.builder.create_block();
        let at = self.builder.append_block_param(asks, types::I64);
        let clears = self.builder.create_block();
        let done = self.builder.create_block();
        self.builder.ins().jump(asks, &[BlockArg::Value(first)]);

        self.builder.switch_to_block(asks);
        let is_before = self.builder.ins().icmp(IntCC::UnsignedLessThan, at, end);
        self.builder.ins().brif(is_before, clears, &[], done, &[]);

        self.builder.switch_to_block(clears);
        let none = self.number(types::I64, 0);
        self.store(none, at, 0);
        let next = self.builder.ins().iadd_imm_s(at, Slot::BYTES as i64);
        self.builder.ins().jump(asks, &[BlockArg::Value(next)]);

        self.builder.switch_to_block(done);
    }

    /// Writes `held`, a slot, to the one that is `slot` slots after `place`.
    fn write_at(&mut self, place: Value, slot: usize, held: Held) {
        let of_the_code = std::mem::replace(&mut self.first_slot, place);
        self.write_slot(slot, held);
        self.first_slot = of_the_code;
    }
}
