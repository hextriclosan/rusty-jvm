//! A call of a small method as the instructions of the method, in the code that calls it.
//!
//! A call makes a frame, runs the method in it, and takes the frame away: some 150 machine
//! instructions with nothing of the method in them. Most of what Java calls is small, and calls
//! what is small itself. So where the code of a method calls such a one, it has the instructions
//! of the method in itself, and those of what the method calls, and no frame is made
//! (`docs/jit.md` §4.4).
//!
//! **It is a try, until it writes.** Nothing of a method that has no frame can be seen by the VM,
//! so the instructions inside are those that need no VM. Where they come to anything else, the
//! code gives up: it makes the call that it stands for, with a frame, from the start. That is
//! right as long as the instructions have only read. So a method is planned before any of it is
//! written (`plan.rs`), and the plan sees to it that **nothing can give up after the first write**.
//!
//! What the code gives up at:
//!
//! - a check that fails: a null reference, an index with no element, a division by zero, an
//!   object that cannot be cast. The call is made, and the method throws in its frame;
//! - an object of a class that the call on it had not met when the code was made;
//! - a **cold** block: one that ends in a throw, or that names what no instruction has found yet,
//!   as it never ran.
//!
//! What a method inside is like:
//!
//! - it is one that the code can tell: that of an `invokestatic` or of an `invokespecial`, or
//!   the method of a class of object that an `invokevirtual` or an `invokeinterface` has met, if
//!   it has met one class or two. It is no native method and no `synchronized` one;
//! - its branches go forward: it has no loop, so there is nothing to poll for;
//! - what is not cold of it is short, with the methods that it has inside itself;
//! - every instruction that is not cold has machine code that calls no function of the VM which
//!   looks at a frame.
//!
//! **What cannot fail.** A constructor writes its fields one after the other. Each write asks for
//! the object first, and could fail for null; but the object is the one that the method was
//! called on, and is no null. The plan follows the arguments of the method through its locals and
//! its operand stack (`plan.rs`), and knows of each whether it was asked for, and of what class it
//! is, if that is known. A call on an object of a known class needs no question either.
//!
//! **Its locals are the arguments, where they are.** The arguments of the call are on the
//! operand stack of the frame of the caller, in registers mostly. The instructions of the
//! method count their slots from there ([`Slots::inside`](crate::vm::jit::frame::Slots)): its
//! locals are those slots, and its operand stack is above them. So they are written by the
//! functions that write every instruction, and what they put is in registers. Where a block ends,
//! each slot goes to a variable of the code generator, and the next block has it from there
//! ([`Meeting`]): nothing of a method inside is ever written to a frame.
//!
//! The constructor of `Object` is such a method. Where it returns, the interpreter notes an
//! object of a class with a finalizer. No object has one until a class that declares a
//! finalizer is loaded, which a flag tells. Once the flag is set, the code asks the class of the
//! object, and gives up for one with a finalizer.

use super::plan::{plan_a_call, plan_on_an_object, stores_to, Asks, Fact, Plan, Returns, Within};
use super::registers::Known;
use super::{
    frames, goes_on_to_the_next, in_machine_code, known, Call, Code, Flow, Held, TheBlocks,
};
use crate::vm::execution_engine::bytecode::instruction_length;
use crate::vm::execution_engine::opcode::*;
use crate::vm::jit::runtime::{finalizer_declared_flag, notes_a_finalizer, words_of_this};
use crate::vm::method_area::method_refs::MethodRef;
use crate::vm::stack::slot::Slot;
use cranelift_codegen::ir::condcodes::IntCC;
use cranelift_codegen::ir::{types, Block, BlockArg, InstBuilder, Value};
use cranelift_frontend::Variable;
use std::collections::HashMap;

/// How many bytes of code the code of one method has inside at the most, of all its calls. A call
/// after that is made.
const MOST_BYTES_OF_A_METHOD: usize = 2000;

/// The call that the instructions which are written are inside of.
pub(super) struct Inside {
    /// The piece of code that makes the call that the instructions stand for.
    pub(super) gives_up: Block,
    /// Whether the code goes there from anywhere.
    pub(super) is_used: bool,
}

/// How the slots of a method inside get from the end of a block to the blocks after it: each in a
/// variable of the code generator, which finds what a block gets of it from the blocks before.
#[derive(Default)]
pub(super) struct Meeting {
    /// The variables of a slot of the operand stack of the frame: that of its 32 bits, and that
    /// of the 64 bits that start there.
    variables: HashMap<(usize, bool), Variable>,
    /// What the slots of the method hold at the end of the block that ended last.
    at_the_end: Vec<Shape>,
    /// What they hold at the start of each block, by its first instruction, as the blocks that
    /// went there by now agree.
    at_the_start: HashMap<usize, Vec<Shape>>,
}

/// What a slot of a method inside holds, for whoever has it from a variable. Whether a value is a
/// reference is told by who takes it: none of these ever gets to a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shape {
    /// Nothing that is taken: not the same on every way.
    Nothing,
    /// 32 bits.
    Narrow,
    /// The low half of 64 bits, which the next slot has the high half of.
    Low,
    High,
}

/// Writes the call `call` at `pc` by `called` as the instructions of the method that it runs, if
/// that is one to have inside. The method that calls runs the instruction with an operand stack of
/// `depth` slots. Returns whether it did: if not, nothing is changed, and the call is to be made as
/// any other.
pub(super) fn translate(
    code: &mut Code<'_, '_>,
    call: Call,
    called: &'static MethodRef,
    pc: usize,
    depth: usize,
) -> bool {
    if !crate::vm::jit::policy::inlines() {
        return false;
    }
    let on_an_object = matches!(call, Call::Virtual | Call::Interface);
    let chunks = called.argument_chunks() + usize::from(call != Call::Static);
    let (Some(arguments_at), Some(returns)) =
        (depth.checked_sub(chunks), Returns::by(called.signature()))
    else {
        return false;
    };
    let within = plan_from_the_outside(call, called);
    let bytes = |within: &Within| {
        within
            .plans
            .iter()
            .map(|(_, plan)| plan.bytes)
            .sum::<usize>()
    };
    let has_room = |within: &Within| code.bytes_inside + bytes(within) <= MOST_BYTES_OF_A_METHOD;
    let Some(within) = within.filter(has_room) else {
        return false;
    };
    code.bytes_inside += bytes(&within);

    // what the code has of the operand stack before the call, the arguments among it
    let before = code.held.clone();
    let known_before = code.known.clone();
    let calls_a_function = code.calls_a_function;
    let gives_up = code.builder.create_block();
    code.inside = Some(Inside {
        gives_up,
        is_used: false,
    });
    write_a_call(code, &within, returns, pc, depth);
    let is_used = code.inside.take().is_some_and(|inside| inside.is_used);
    if !is_used {
        return true;
    }

    // both ways go on after the call, with what it returned in a register
    let after = code.builder.create_block();
    let returned = returns
        .bits()
        .map(|bits| code.builder.append_block_param(after, bits));
    let top = code.of_the_stack(arguments_at);
    go_on_with(code, returns, top, after);

    // the call, with the operand stack as it was before it: what the method returns is on the
    // operand stack of the frame
    code.builder.switch_to_block(gives_up);
    code.held = before.clone();
    code.known.clone_from(&known_before);
    if on_an_object {
        if !frames::call_on_an_object(code, call, called, pc, depth) {
            code.call(call, called, pc, depth);
        }
    } else {
        code.builder.set_cold_block(gives_up);
        code.call(call, called, pc, depth);
        // a call that is hardly ever made: the instruction counts as machine code
        code.calls_a_function = calls_a_function;
    }
    go_on_with(code, returns, top, after);

    code.builder.switch_to_block(after);
    code.held = before;
    code.held.truncate(arguments_at);
    code.known = known_before;
    code.known.forget_from(top);
    put(code, returns, top, returned);
    true
}

/// Plans the call `call` by `called` of the method that is compiled, which knows nothing of the
/// arguments.
pub(super) fn plan_from_the_outside(call: Call, called: &'static MethodRef) -> Option<Within> {
    let chunks = called.argument_chunks() + usize::from(call != Call::Static);
    let facts = vec![Fact::default(); chunks];
    match call {
        Call::Static | Call::Special => plan_a_call(called, call == Call::Special, &facts, 1),
        Call::Virtual | Call::Interface => plan_on_an_object(called, &facts, false, 1),
    }
}

/// Goes on at the block `after` with what is returned by a method that returns `returns`, which is
/// in the slot `top`.
fn go_on_with(code: &mut Code<'_, '_>, returns: Returns, top: usize, after: Block) {
    let returned = match returns {
        Returns::Nothing => None,
        Returns::Value | Returns::Reference => Some(code.value_of(top)),
        Returns::Wide => Some(code.long_of(top)),
    };
    let returned: Vec<BlockArg> = returned.into_iter().map(BlockArg::Value).collect();
    code.builder.ins().jump(after, &returned);
}

/// Puts what a method returned in the slot `top`.
fn put(code: &mut Code<'_, '_>, returns: Returns, top: usize, returned: Option<Value>) {
    match (returns, returned) {
        (Returns::Value, Some(value)) => code.put_value(top, value),
        (Returns::Reference, Some(reference)) => code.put_reference(top, reference),
        (Returns::Wide, Some(value)) => code.put_long(top, value),
        _ => {}
    }
}

/// Writes the call `within` at `pc`, of the method whose instructions are written, which has `depth`
/// slots on its operand stack. After it, what the call returned is where its first argument was.
fn write_a_call(
    code: &mut Code<'_, '_>,
    within: &Within,
    returns: Returns,
    pc: usize,
    depth: usize,
) {
    // a method has a local for each slot of its arguments
    let chunks = within.plans[0].1.arguments;
    let arguments_at = depth - chunks;
    let done = code.builder.create_block();
    let returned = returns
        .bits()
        .map(|bits| code.builder.append_block_param(done, bits));
    let held_below = code.slots.above_the_bottom(code.of_the_stack(arguments_at));
    let held_below = held_below.expect("the arguments are on the operand stack");

    let mut known = code.known.clone();
    match within.asks {
        Asks::Nothing => write(code, &within.plans[0].1, arguments_at, done),
        Asks::ForNull => {
            let object = code.value_of(code.of_the_stack(arguments_at));
            let is_null = code.builder.ins().icmp_imm_s(IntCC::Equal, object, 0);
            code.leave_if(is_null, pc, depth);
            known.clone_from(&code.known);
            write(code, &within.plans[0].1, arguments_at, done);
        }
        Asks::ForTheMethod(told_by) => {
            let before = code.held.clone();
            let reference = code.value_of(code.of_the_stack(arguments_at));
            let described_by = code.instance_of(reference, pc, depth);
            let told = code.told_of_the_method(described_by, told_by);
            known.clone_from(&code.known);
            for (its, plan) in &within.plans {
                let has_inside = code.builder.create_block();
                let is_of_another = code.builder.create_block();
                let is_it = code
                    .builder
                    .ins()
                    .icmp_imm_s(IntCC::Equal, told, *its as i64);
                code.builder
                    .ins()
                    .brif(is_it, has_inside, &[], is_of_another, &[]);
                code.builder.switch_to_block(has_inside);
                code.held.clone_from(&before);
                code.known.clone_from(&known);
                write(code, plan, arguments_at, done);
                code.builder.switch_to_block(is_of_another);
            }
            let gives_up = code.gives_up().expect("the call is one inside");
            code.builder.ins().jump(gives_up, &[]);
        }
    }

    code.builder.switch_to_block(done);
    code.held.truncate(held_below);
    code.known = known;
    let top = code.of_the_stack(arguments_at);
    put(code, returns, top, returned);
}

/// Writes the instructions of the method of `plan`, for a call whose arguments start at the slot
/// `arguments_at` of the operand stack of the method that calls. The method goes on at `done` where
/// it returns, with what it returns, and nothing goes on after what is written.
fn write(code: &mut Code<'_, '_>, plan: &Plan, arguments_at: usize, done: Block) {
    // the code has each argument in a register: a store to a local writes no frame
    for argument in 0..plan.arguments {
        let slot = code.of_the_stack(arguments_at + argument);
        let held = code.slot(slot);
        code.hold(slot, held);
    }

    let method = plan.method;
    let bytecode = method.code();
    let inside = code.inside.as_mut().expect("the call is one inside");
    // the code goes there where it comes to a block that is not written
    inside.is_used |= plan.gives_up;
    let gives_up = inside.gives_up;
    let of_blocks = (plan.written.iter().enumerate())
        .map(|(number, written)| match (number, written) {
            (0, _) => None,
            (_, true) => Some(code.builder.create_block()),
            (_, false) => Some(gives_up),
        })
        .collect();
    let slots = code.slots.inside(arguments_at, method.locals());
    let slots = std::mem::replace(&mut code.slots, slots);
    let refs = std::mem::replace(&mut code.refs, method.refs());
    let blocks = TheBlocks::OfAMethodInside(plan.blocks.clone());
    let blocks = std::mem::replace(&mut code.blocks, blocks);
    let of_blocks = std::mem::replace(&mut code.of_blocks, of_blocks);
    let bytecode_before = std::mem::replace(&mut code.bytecode, bytecode);
    let at_the_start = std::mem::take(&mut code.meeting.at_the_start);

    if let Some(words) = words_of_this(method) {
        let this = code.locals(0, 1).expect("a method on an object has it");
        let this = code.value_of(this);
        code.known.note_an_instance(this, words);
    }
    if notes_a_finalizer(method) {
        give_up_for_a_finalizer(code);
    }
    // the arguments that the method never writes are in the same registers in all of its blocks
    let first = code.slots.first_above_the_bottom();
    let held = (first..first + plan.arguments).map(|at| code.held.get(at).copied().flatten());
    let mut arguments: Vec<_> = held.collect();
    let mut pc = 0;
    while let Some(length) = instruction_length(bytecode, pc) {
        for (local, held) in arguments.iter_mut().enumerate() {
            *held = held.filter(|_| !stores_to(bytecode, pc, local));
        }
        pc += length;
    }
    let mut known = Known::default();
    for (number, block) in plan.blocks.blocks().iter().enumerate() {
        if !plan.written[number] {
            continue;
        }
        if number > 0 {
            let of_block = code.of_blocks[number].expect("a block that is written has code");
            code.builder.switch_to_block(of_block);
            code.known.clone_from(&known);
            code.start_a_block_inside(block.start, &arguments);
        }
        write_a_block(code, plan, (block.start, block.end), done);
        if number == 0 {
            // every other block comes after the first
            known.clone_from(&code.known);
        }
    }

    code.slots = slots;
    code.refs = refs;
    code.blocks = blocks;
    code.of_blocks = of_blocks;
    code.bytecode = bytecode_before;
    code.meeting.at_the_start = at_the_start;
}

/// Has the code give up at the constructor of `Object`, whose locals are those of the method that is
/// written, if the object is one to be finalized: the interpreter notes such an object where the
/// constructor returns. Until a class that declares a finalizer is loaded, no object is one, and one
/// look at a flag tells it. From then on the class of the object is asked.
fn give_up_for_a_finalizer(code: &mut Code<'_, '_>) {
    let flag = finalizer_declared_flag() as usize;
    let flag = code.builder.ins().iconst(types::I64, flag as i64);
    let declared = code.builder.ins().load(types::I8, Code::flags(), flag, 0);
    let asks = code.builder.create_block();
    let goes_on = code.builder.create_block();
    code.builder.ins().brif(declared, asks, &[], goes_on, &[]);

    code.builder.switch_to_block(asks);
    let object = code.locals(0, 1).expect("a constructor has its object");
    let object = code.value_of(object);
    let known = code.known.clone();
    let (_, described_by) = code.object_of(object, &mut None, 0, 0);
    let at = code.to_an_object.has_finalizer_at;
    let has_finalizer = code
        .builder
        .ins()
        .load(types::I8, Code::flags(), described_by, at);
    code.leave_if(has_finalizer, 0, 0);
    code.builder.ins().jump(goes_on, &[]);

    code.builder.switch_to_block(goes_on);
    code.known = known;
}

/// Writes the block of the method of `plan` from the instruction at `start` to the one before `end`.
fn write_a_block(code: &mut Code<'_, '_>, plan: &Plan, (start, end): (usize, usize), done: Block) {
    let bytecode = plan.method.code();
    let depth_at = |pc: usize| plan.blocks.depth_at(pc).expect("the plan went there");
    let mut pc = start;
    while pc < end {
        let length = instruction_length(bytecode, pc).expect("the plan went over it");
        let (op, next) = (bytecode[pc], pc + length);
        let operands = &bytecode[pc + 1..next];
        let depth = depth_at(pc);
        let top = |slots: usize| code.of_the_stack(depth - slots);
        let returned = match op {
            IRETURN | FRETURN => Some((Returns::Value, top(1))),
            ARETURN => Some((Returns::Reference, top(1))),
            LRETURN | DRETURN => Some((Returns::Wide, top(2))),
            RETURN => Some((Returns::Nothing, top(0))),
            _ => None,
        };
        if let Some((returns, top)) = returned {
            go_on_with(code, returns, top, done);
            return;
        }
        let above = code.slots.above_the_bottom(top(0));
        code.start_an_instruction(above.expect("a method inside is on the operand stack"));

        if let Some(within) = plan.calls.get(&pc) {
            let index = u16::from_be_bytes([operands[0], operands[1]]);
            let called = code.refs.and_then(|refs| refs.methods().kept(index));
            let returns = called.and_then(|called| Returns::by(called.signature()));
            write_a_call(
                code,
                within,
                returns.expect("the plan has read it"),
                pc,
                depth,
            );
        } else {
            // a `goto` and a switch do not go on to the block after them
            let goes_on = next == end && goes_on_to_the_next(op);
            let otherwise = code.block_at(next).filter(|_| goes_on);
            let known = match op {
                INVOKESTATIC => {
                    let index = u16::from_be_bytes([operands[0], operands[1]]);
                    known::known(code.refs, index)
                }
                _ => None,
            };
            let flow = match known {
                Some(known) => {
                    known::translate(code, known, depth);
                    Some(Flow::On)
                }
                None => in_machine_code(code, op, operands, pc, depth, otherwise),
            };
            match flow {
                Some(Flow::On) => {}
                Some(Flow::Ended) => {
                    if otherwise.is_some() {
                        code.goes_to_inside(next);
                    }
                    return;
                }
                None => {
                    // the plan has let through what has no machine code: no code is made
                    code.has_failed = true;
                    let gives_up = code.gives_up().expect("the call is one inside");
                    code.builder.ins().jump(gives_up, &[]);
                    return;
                }
            }
        }
        pc = next;
    }
    // the block goes on to the one after it
    code.end_a_block(depth_at(end));
    code.goes_to_inside(end);
    let next = code.block_at(end).expect("a block starts there");
    code.builder.ins().jump(next, &[]);
}

impl Code<'_, '_> {
    /// Where the code makes the call that the instructions which are written stand for, if they are
    /// those of a method inside. Whoever asks goes there.
    pub(super) fn gives_up(&mut self) -> Option<Block> {
        let inside = self.inside.as_mut()?;
        inside.is_used = true;
        Some(inside.gives_up)
    }

    /// Ends a block of the method whose instructions are written, after which its operand stack has
    /// `depth` slots. The operand stack of a frame goes to the frame, for whichever block comes
    /// next. The locals and the operand stack of a method inside go to variables.
    pub(super) fn end_a_block(&mut self, depth: usize) {
        if self.inside.is_none() {
            self.write_back(depth);
            return;
        }
        let first = self.slots.first_above_the_bottom();
        let end = self.slots.above_the_bottom(self.of_the_stack(depth));
        let end = end.expect("a method inside is on the operand stack");
        let held = |code: &Self, at: usize| code.held.get(at).copied().flatten();
        let mut shapes = Vec::with_capacity(end - first);
        for at in first..end {
            let Some(here) = held(self, at) else {
                shapes.push(Shape::Nothing);
                continue;
            };
            let value = self.value_of(self.slots.of_the_frame(at));
            let variable = self.variable(at, false);
            self.builder.def_var(variable, value);
            let next = held(self, at + 1).filter(|_| at + 1 < end);
            shapes.push(match (here, next) {
                (
                    Held::Half { of, high: false },
                    Some(Held::Half {
                        of: of_the_next,
                        high: true,
                    }),
                ) if of == of_the_next => {
                    let variable = self.variable(at, true);
                    self.builder.def_var(variable, of);
                    Shape::Low
                }
                _ if shapes.last() == Some(&Shape::Low) => Shape::High,
                _ => Shape::Narrow,
            });
        }
        self.meeting.at_the_end = shapes;
    }

    /// Notes that the block of a method inside that ended last goes to the instruction at `target`,
    /// which starts with what that block ended with.
    pub(super) fn goes_to_inside(&mut self, target: usize) {
        if self.inside.is_none() {
            return;
        }
        let ended = self.meeting.at_the_end.clone();
        match self.meeting.at_the_start.get_mut(&target) {
            Some(met) => meet(met, &ended),
            None => {
                self.meeting.at_the_start.insert(target, ended);
            }
        }
    }

    /// Starts the block of a method inside whose first instruction is at `start`: its slots are in
    /// the variables, but for the `arguments` that the method never writes, which are where they
    /// were at its start.
    fn start_a_block_inside(&mut self, start: usize, arguments: &[Option<Held>]) {
        let first = self.slots.first_above_the_bottom();
        self.held.truncate(first);
        self.held.resize(first, None);
        let shapes = self.meeting.at_the_start.remove(&start);
        let mut wide = None;
        for (at, shape) in shapes.unwrap_or_default().into_iter().enumerate() {
            let at = first + at;
            let held = match shape {
                Shape::Nothing => None,
                Shape::Narrow => {
                    let variable = self.variable(at, false);
                    Some(Held::Tagged {
                        tag: Slot::TAG_OF_A_VALUE,
                        value: self.builder.use_var(variable),
                    })
                }
                Shape::Low => {
                    let variable = self.variable(at, true);
                    let of = self.builder.use_var(variable);
                    wide = Some(of);
                    Some(Held::Half { of, high: false })
                }
                Shape::High => wide.take().map(|of| Held::Half { of, high: true }),
            };
            self.held.push(held);
        }
        for (held, argument) in self.held[first..].iter_mut().zip(arguments) {
            *held = argument.or(*held);
        }
    }

    /// The variable of the slot `at` of the operand stack of the frame: of the 64 bits that start
    /// there if `wide` is set, and of its 32 bits otherwise.
    fn variable(&mut self, at: usize, wide: bool) -> Variable {
        let of = if wide { types::I64 } else { types::I32 };
        let variables = &mut self.meeting.variables;
        *variables
            .entry((at, wide))
            .or_insert_with(|| self.builder.declare_var(of))
    }
}

/// What the slots hold where a way with `met` and one with `ended` meet, which goes to `met`. Every
/// slot has its 32 bits in a variable, so a wide value of one way and the halves of one of the
/// other meet as halves.
fn meet(met: &mut [Shape], ended: &[Shape]) {
    for (met, ended) in met.iter_mut().zip(ended) {
        *met = match (*met, *ended) {
            (one, other) if one == other => one,
            (Shape::Nothing, _) | (_, Shape::Nothing) => Shape::Nothing,
            _ => Shape::Narrow,
        };
    }
    // a half of a pair whose other half is none any more
    for at in 0..met.len() {
        let before = at.checked_sub(1).map(|before| met[before]);
        let after = met.get(at + 1).copied();
        met[at] = match met[at] {
            Shape::Low if after != Some(Shape::High) => Shape::Narrow,
            Shape::High if before != Some(Shape::Low) => Shape::Narrow,
            shape => shape,
        };
    }
}
