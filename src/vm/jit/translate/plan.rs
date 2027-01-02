//! What a method is like that the code of its callers has inside, as it is found before anything of
//! it is written (`inside.rs`): which of its blocks are written, what it calls, where the code can
//! give up on it, and where it needs its frame.
//!
//! The plan goes over the instructions once. Every branch of such a method goes forward, so each
//! block comes after all that go to it, and what is known at its start is what every way to it
//! agrees on.

use super::known::known;
use super::{calls_at_every_poll, frames, waits_for_what_is_not_found};
use crate::vm::execution_engine::bytecode::{go_on_from, instruction_length};
use crate::vm::execution_engine::opcode::*;
use crate::vm::heap::java_instance::ClassKey;
use crate::vm::heap::layout::Kind;
use crate::vm::jit::blocks::{moved, Blocks, Constants};
use crate::vm::jit::runtime::{
    class_of_a_cast, given_by_a_call_site, has_met_a_class, is_get_class, layout_of_new,
    loaded_constant, method_of_the_class, method_to_have_inside, methods_of_objects,
    notes_a_finalizer, ToldBy,
};
use crate::vm::method_area::call_site_refs::Given;
use crate::vm::method_area::java_class::Refs;
use crate::vm::method_area::method_refs::MethodRef;
use crate::vm::stack::stack_frame::FrameMethod;
use cranelift_codegen::ir::{types, Type};
use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::hash::{Hash, Hasher};
use std::rc::Rc;

/// How many bytes of code a method has at the most, its cold blocks not counted, for the code of
/// its callers to have its instructions. A method that reads a field and returns it has five.
const MOST_BYTES: usize = 80;

/// How many methods the code has inside one another at the most, for one call: the method of
/// the call, a method that it calls, and so on.
pub(super) const MOST_DEEP: usize = 8;

/// How many bytes of code the methods of one call have at the most, all of them together, their
/// cold blocks not counted.
const MOST_BYTES_OF_A_CALL: usize = 200;

/// How many frames the code makes at the most on one way through the methods of one call, for the
/// calls and the other instructions that need one. Each costs a third of a call. Where more are
/// needed, the call is made, with one frame for all of them.
const MOST_FRAMES: usize = 2;

/// How many methods are looked at for one call at the most, those that are not to have inside among
/// them. A method that calls many others, each of which calls many, has no end of them.
const MOST_LOOKED_AT: usize = 32;

/// What is known of an object that a method inside has: an argument, or one that it made.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Fact {
    /// Whether it refers to an object for sure: a read or a write of a field of it cannot fail.
    pub(super) checked: bool,
    /// The class of the object, if it is known.
    pub(super) class: Option<ClassKey>,
}

/// What a slot of a method inside holds, as the plan follows it: the argument of that number,
/// counted in slots, the object that the method made by the `new` of that number, counted after the
/// arguments, or anything else.
type Slot = Option<usize>;

/// What the plan knows where an instruction runs.
#[derive(Clone, Debug, PartialEq, Eq)]
struct State {
    /// The locals of the method, and its operand stack after them.
    slots: Vec<Slot>,
    /// Of each argument and of each object that the method makes, what is known by now.
    facts: Vec<Fact>,
    /// Whether anything was written on a way to here, or called: the call cannot be made again
    /// from its start.
    written: bool,
    /// How many frames were made on a way to here, at the most.
    frames: usize,
}

impl State {
    /// What is known where this way and the way `other` meet.
    fn meet(&mut self, other: &State) {
        for (slot, other) in self.slots.iter_mut().zip(&other.slots) {
            if slot != other {
                *slot = None;
            }
        }
        for (fact, other) in self.facts.iter_mut().zip(&other.facts) {
            fact.checked &= other.checked;
            fact.class = fact.class.filter(|class| other.class == Some(*class));
        }
        self.written |= other.written;
        self.frames = self.frames.max(other.frames);
    }

    fn pop(&mut self, count: usize) {
        self.slots.truncate(self.slots.len().saturating_sub(count));
    }

    fn push(&mut self, count: usize) {
        self.slots.extend(std::iter::repeat_n(None, count));
    }

    /// What the slot holds that is `below` slots below the top of the operand stack.
    fn below_the_top(&self, below: usize) -> Slot {
        let at = self.slots.len().checked_sub(below + 1)?;
        self.slots[at]
    }

    fn fact(&self, slot: Slot) -> Fact {
        slot.map(|argument| self.facts[argument])
            .unwrap_or_default()
    }

    /// Notes that what `slot` holds refers to an object: an instruction has asked.
    fn is_checked(&mut self, slot: Slot) {
        if let Some(argument) = slot {
            self.facts[argument].checked = true;
        }
    }
}

/// How a method is had inside, as it is known before anything of it is written.
pub(super) struct Plan {
    pub(super) method: &'static FrameMethod,
    /// How many slots its arguments take.
    pub(super) arguments: usize,
    pub(super) blocks: Rc<Blocks>,
    /// What is written of each block.
    pub(super) written: Vec<Part>,
    /// The calls of the method that are written as what they call, by the instruction.
    pub(super) calls: HashMap<usize, Within>,
    /// The instructions that are done in a frame of the method, which the code makes for them, with
    /// what each leaves on the operand stack.
    pub(super) in_a_frame: BTreeMap<usize, Returns>,
    /// The instructions where the code leaves if a check fails, with the frame of the method made,
    /// as something is written by then.
    pub(super) leaves: BTreeSet<usize>,
    /// How many bytes of code are written, with those of the methods that the method calls.
    pub(super) bytes: usize,
    /// Whether the code can give up.
    pub(super) gives_up: bool,
    /// Whether the code makes the frame of the method anywhere, or that of one it calls.
    makes_frames: bool,
    /// Whether it writes what the program has, or calls what can.
    writes: bool,
    /// How many frames are made on the way to a return, at the most, with those before the call.
    frames: usize,
    /// The argument that the method returns, if it returns the same one on every way.
    returns: Slot,
}

/// What is written of a block of a method inside.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Part {
    /// Nothing: the code gives up where it comes to the block.
    Nothing,
    /// Its instructions.
    All,
    /// That the code leaves at its start, with the frame of the method made.
    ItsLeave,
}

impl Plan {
    /// Hashes what the instructions of the method are written as.
    fn hash(&self, into: &mut impl Hasher) {
        std::ptr::from_ref(self.method).hash(into);
        self.written.hash(into);
        for pc in 0..self.method.code().len() {
            if let Some(within) = self.calls.get(&pc) {
                within.hash(into);
            }
        }
        for pc in self.in_a_frame.keys() {
            pc.hash(into);
            if let Some(called) = self.called_on_an_object(*pc) {
                frames::hash_told_to_call(called, into);
            }
        }
    }

    /// The constant that the instruction at `pc` calls by on an object, if it does.
    fn called_on_an_object(&self, pc: usize) -> Option<&'static MethodRef> {
        let code = self.method.code();
        let (INVOKEVIRTUAL | INVOKEINTERFACE) = code[pc] else {
            return None;
        };
        let index = u16::from_be_bytes([code[pc + 1], code[pc + 2]]);
        self.method.refs()?.methods().kept(index)
    }

    /// How many frames the code has at the most beside that of the method it is the code of, where
    /// it makes those of this method and of what the method calls, and where their slots end, if
    /// the first local of the method is the slot `first` of the frame.
    fn room(&self, first: usize) -> (usize, usize) {
        let bottom = first + self.method.locals();
        let own = (1, bottom + self.method.operand_stack_slots());
        let of_calls = self.calls.iter().map(|(pc, within)| {
            let depth = self.blocks.depth_at(*pc).unwrap_or_default();
            let (frames, slots) = within.room(bottom + depth);
            (frames + 1, slots)
        });
        of_calls.fold(own, |(frames, slots), (more, further)| {
            (frames.max(more), slots.max(further))
        })
    }
}

/// How a call of a method inside is written.
pub(super) struct Within {
    pub(super) asks: Asks,
    /// Whether the code makes the call in a frame for an object that has none of the methods of the
    /// plan. Otherwise it gives up for one.
    pub(super) calls_for_others: bool,
    /// What each slot of the arguments holds.
    pub(super) arguments: Vec<Argument>,
    /// How many frames are made on the way to after the call, at the most, as [`Plan::frames`].
    frames: usize,
    /// The methods that it can run: one, or several, each with what tells it.
    pub(super) plans: Vec<(u64, Plan)>,
}

impl Within {
    /// Hashes what the call is written as: another plan of the same call, made when the
    /// interpreter has met more, has another hash.
    pub(super) fn hash(&self, into: &mut impl Hasher) {
        (self.asks, self.calls_for_others).hash(into);
        for (told, plan) in &self.plans {
            told.hash(into);
            plan.hash(into);
        }
    }

    /// Whether the code makes a frame anywhere in the call.
    pub(super) fn makes_frames(&self) -> bool {
        self.calls_for_others || self.plans.iter().any(|(_, plan)| plan.makes_frames)
    }

    /// [`Plan::room`] of the methods of a call, for which the operand stack is as deep as up to the
    /// slot `top`.
    pub(super) fn room(&self, top: usize) -> (usize, usize) {
        let first = top - self.arguments.len();
        let of_plans = self.plans.iter().map(|(_, plan)| plan.room(first));
        of_plans.fold((0, top), |(frames, slots), (more, further)| {
            (frames.max(more), slots.max(further))
        })
    }
}

/// What a slot of the arguments of a call holds, as the descriptor of the method says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Argument {
    /// 32 bits that are no reference.
    Value,
    Reference,
    /// The first half of a `long` or of a `double`, and the second.
    Low,
    High,
}

/// What the arguments are of a call of a method with the name and the descriptor `signature`, which
/// is called on an object if `on_an_object` is set.
fn arguments_by(signature: &str, on_an_object: bool) -> Option<Vec<Argument>> {
    let (_, descriptor) = signature.split_once('(')?;
    let (mut descriptor, _) = descriptor.split_once(')')?;
    let mut arguments = Vec::new();
    arguments.extend(on_an_object.then_some(Argument::Reference));
    while let Some(first) = descriptor.chars().next() {
        let of_one = descriptor.trim_start_matches('[');
        let is_an_array = of_one.len() < descriptor.len();
        let length = match of_one.starts_with('L') {
            true => of_one.find(';')? + 1,
            false => 1,
        };
        match first {
            _ if is_an_array || first == 'L' => arguments.push(Argument::Reference),
            'J' | 'D' => arguments.extend([Argument::Low, Argument::High]),
            _ => arguments.push(Argument::Value),
        }
        descriptor = of_one.get(length..)?;
    }
    Some(arguments)
}

/// What the code asks of the object of a call before it goes on with a method inside.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Asks {
    /// Nothing: there is no object, or it is known what it is.
    Nothing,
    /// Whether it is null.
    ForNull,
    /// Which method it has.
    ForTheMethod(ToldBy),
}

#[cfg(test)]
thread_local! {
    /// For the unit tests of the calls: the methods that are called by the code that this thread
    /// makes, and never inside it, each by where it is.
    pub(in crate::vm::jit) static IS_CALLED: std::cell::RefCell<std::collections::HashSet<usize>> =
        std::cell::RefCell::default();
}

/// Where a call is that is planned: what the code has done by then, and what it may still do.
#[derive(Clone, Copy, Debug)]
pub(super) struct Before<'a> {
    /// How many methods the call is inside of.
    deep: usize,
    /// How many bytes of code the methods of the call may have, all of them together.
    bytes: usize,
    /// As the [`State`] has them.
    written: bool,
    frames: usize,
    /// How many methods were looked at by now.
    looked_at: &'a Cell<usize>,
}

impl<'a> Before<'a> {
    /// Before a call of the method of the code, for which `looked_at` methods were looked at.
    pub(super) fn a_call(looked_at: &'a Cell<usize>) -> Self {
        Before {
            deep: 0,
            bytes: MOST_BYTES_OF_A_CALL,
            written: false,
            frames: 0,
            looked_at,
        }
    }
}

/// Plans `method`, whose arguments `facts` tells of, one for each slot, for a call at `before`.
/// `None` if the method is not one to have inside.
fn plan(method: &'static FrameMethod, facts: &[Fact], before: Before) -> Option<Plan> {
    #[cfg(test)]
    if IS_CALLED.with_borrow(|called| called.contains(&(std::ptr::from_ref(method) as usize))) {
        return None;
    }
    let looked_at = before.looked_at.get();
    before.looked_at.set(looked_at + 1);
    let bytecode = method.code();
    // the cold blocks count for nothing, but there is an end to what is looked at
    let too_long = bytecode.len() > 8 * MOST_BYTES;
    if looked_at >= MOST_LOOKED_AT
        || before.deep >= MOST_DEEP
        || method.locals() < facts.len()
        || too_long
    {
        return None;
    }
    let refs = method.refs()?;
    let blocks = Rc::new(blocks_of(method, refs)?);
    let cold = cold_blocks(bytecode, &blocks, refs);
    if cold.first() != Some(&false) {
        return None;
    }
    let not_cold = blocks
        .blocks()
        .iter()
        .zip(&cold)
        .filter(|(_, cold)| !**cold);
    let own: usize = not_cold.map(|(block, _)| block.end - block.start).sum();
    if own > MOST_BYTES || own > before.bytes {
        return None;
    }

    let mut plan = Plan {
        method,
        arguments: facts.len(),
        blocks: Rc::clone(&blocks),
        written: vec![Part::Nothing; blocks.blocks().len()],
        calls: HashMap::new(),
        in_a_frame: BTreeMap::new(),
        leaves: BTreeSet::new(),
        bytes: own,
        gives_up: false,
        makes_frames: false,
        writes: false,
        frames: before.frames,
        returns: None,
    };
    let mut starts: Vec<Option<State>> = vec![None; blocks.blocks().len()];
    let mut slots: Vec<Slot> = (0..facts.len()).map(Some).collect();
    slots.resize(method.locals(), None);
    let mut facts = facts.to_vec();
    let instances = instances_made(bytecode);
    facts.resize(facts.len() + instances.len(), Fact::default());
    let at_the_start = State {
        slots,
        facts,
        written: before.written,
        frames: before.frames,
    };
    if notes_a_finalizer(method) {
        plan.can_fail(0, &at_the_start);
    }
    starts[0] = Some(at_the_start);
    let mut returned: Option<Slot> = None;

    for (number, block) in blocks.blocks().iter().enumerate() {
        let Some(mut state) = starts[number].take() else {
            continue;
        };
        plan.written[number] = Part::All;
        let (mut pc, mut last) = (block.start, block.start);
        while pc < block.end {
            let length = instruction_length(bytecode, pc)?;
            let mut run = Run {
                plan: &mut plan,
                state: &mut state,
                refs,
                before,
                instances: &instances,
            };
            run.instruction(pc)?;
            (last, pc) = (pc, pc + length);
        }
        if matches!(bytecode[last], IRETURN..=RETURN) {
            let of_this_way = match bytecode[last] {
                ARETURN => state.below_the_top(0),
                _ => None,
            };
            // what the method made itself is nothing that its caller knows
            let of_this_way = of_this_way.filter(|slot| *slot < plan.arguments);
            let same = returned.is_none_or(|returned| returned == of_this_way);
            returned = Some(of_this_way.filter(|_| same));
            plan.frames = plan.frames.max(state.frames);
            continue;
        }
        let (taken, _) = moved(bytecode, last, &Found(refs)).unwrap_or_default();
        if is_a_branch(bytecode[last]) {
            state.pop(taken);
        }
        go_on_from(bytecode, last, |target, _| {
            // a way back is a loop
            let to = blocks
                .number_of_block_at(target)
                .filter(|_| target > last)?;
            if cold[to] {
                // the call is made again from the start, if nothing is written by then
                match state.written {
                    true => {
                        plan.written[to] = Part::ItsLeave;
                        plan.makes_frames = true;
                    }
                    false => plan.gives_up = true,
                }
                return Some(());
            }
            match &mut starts[to] {
                Some(met) => met.meet(&state),
                none => *none = Some(state.clone()),
            }
            Some(())
        })?;
    }
    plan.returns = returned?;
    Some(plan)
}

/// Where the code `bytecode` has a `new`.
fn instances_made(bytecode: &[u8]) -> Vec<usize> {
    let mut instances = Vec::new();
    let mut pc = 0;
    while let Some(length) = instruction_length(bytecode, pc) {
        if bytecode[pc] == NEW {
            instances.push(pc);
        }
        pc += length;
    }
    instances
}

/// The blocks of `method`: by what the interpreter has found of its constants, and where an
/// instruction that never ran names one that is not found, by the constants as they are read out of
/// the class.
fn blocks_of(method: &'static FrameMethod, refs: &'static Refs) -> Option<Blocks> {
    let found = Found(refs);
    if let Ok(blocks) = Blocks::of(method.code(), &[], method.operand_stack_slots(), &found) {
        return Some(blocks);
    }
    // the methods of a unit test are of no class that is loaded
    if cfg!(test) {
        return None;
    }
    crate::vm::jit::blocks_of(method).ok()
}

/// Plans the call by `called` of a method that is known whatever the object is: an `invokestatic`,
/// or an `invokespecial` if `special` is set. `facts` tells of its arguments, and `before` is as for
/// [`plan`].
pub(super) fn plan_a_call(
    called: &'static MethodRef,
    special: bool,
    facts: &[Fact],
    before: Before<'_>,
) -> Option<Within> {
    let (method, chunks) = method_to_have_inside(called, special)?;
    let arguments = arguments_by(called.signature(), special)?;
    if chunks != facts.len() || chunks != arguments.len() {
        return None;
    }
    let asks = match special && !facts[0].checked {
        true => Asks::ForNull,
        false => Asks::Nothing,
    };
    let mut facts = facts.to_vec();
    if special {
        facts[0].checked = true;
    }
    let plan = plan(method, &facts, before)?;
    Some(Within {
        asks,
        calls_for_others: false,
        arguments,
        frames: plan.frames,
        plans: vec![(0, plan)],
    })
}

/// How many methods of a call on an object the code has inside at the most.
const MOST_METHODS: usize = 2;

/// Plans the call by `called` on an object, as [`plan_a_call`]: with the instructions of the methods
/// that it has run, those that the most classes have first. For any other object the code gives up, if
/// the call is one of the method of the code. In a method inside it does so only if the call has met
/// no other object, and makes the call in a frame otherwise.
pub(super) fn plan_on_an_object(
    called: &'static MethodRef,
    facts: &[Fact],
    before: Before<'_>,
) -> Option<Within> {
    let met = methods_of_objects(called);
    let arguments = arguments_by(called.signature(), true)?;
    if met.chunks != facts.len() || met.chunks != arguments.len() {
        return None;
    }
    let told_by = met.told_by;
    let count = met.methods.len();
    let plans: Vec<_> = (met.methods.into_iter())
        .filter_map(|(told, method)| {
            let class = ClassKey::Instance(told as usize);
            let class = (told_by == ToldBy::TheClass).then_some(class);
            Some((told, plan_for_an_object(method, class, facts, before)?))
        })
        .take(MOST_METHODS)
        .collect();
    if plans.is_empty() {
        return None;
    }
    let is_inside = before.deep > 0;
    let has_others = is_inside && !(met.all && plans.len() == count);
    // the call for an object of another method is made in the frames of those that it is inside of
    let of_others = before.frames + if has_others { before.deep } else { 0 };
    if of_others > MOST_FRAMES {
        return None;
    }
    let frames = plans.iter().map(|(_, plan)| plan.frames);
    Some(Within {
        asks: Asks::ForTheMethod(told_by),
        calls_for_others: has_others || before.written,
        arguments,
        frames: frames.fold(of_others, usize::max),
        plans,
    })
}

/// Plans `method` for a call on an object of the class `class`, if that is known.
fn plan_for_an_object(
    method: &'static FrameMethod,
    class: Option<ClassKey>,
    facts: &[Fact],
    before: Before<'_>,
) -> Option<Plan> {
    let mut facts = facts.to_vec();
    *facts.first_mut()? = Fact {
        checked: true,
        class,
    };
    plan(method, &facts, before)
}

impl Plan {
    /// Notes that a check of the instruction at `pc` can fail, which the method comes to with
    /// `state`: the code gives up then, or leaves in a frame of the method if something is written.
    fn can_fail(&mut self, pc: usize, state: &State) {
        match state.written {
            true => {
                self.leaves.insert(pc);
                self.makes_frames = true;
            }
            false => self.gives_up = true,
        }
    }
}

/// The instructions of a method while they are planned.
struct Run<'a> {
    plan: &'a mut Plan,
    state: &'a mut State,
    refs: &'static Refs,
    before: Before<'a>,
    /// Where the method has a `new`.
    instances: &'a [usize],
}

impl Run<'_> {
    /// Takes the instruction at `pc` into the plan. `None` if the method is not one to have inside
    /// for it. What a branch or a return takes off the operand stack stays there.
    fn instruction(&mut self, pc: usize) -> Option<()> {
        let bytecode = self.plan.method.code();
        let op = bytecode[pc];
        let index = || {
            let (high, low) = (*bytecode.get(pc + 1)?, *bytecode.get(pc + 2)?);
            Some(u16::from_be_bytes([high, low]))
        };
        if let Some((kind, local)) = named_local(bytecode, pc) {
            return self.local(kind, local);
        }
        let (taken, put) = match op {
            _ if is_a_branch(op) || matches!(op, IRETURN..=RETURN) => return Some(()),
            INVOKESTATIC | INVOKESPECIAL | INVOKEVIRTUAL | INVOKEINTERFACE => {
                return self.call(pc, op, index()?);
            }
            _ => moved(bytecode, pc, &Found(self.refs))?,
        };
        let state = &mut *self.state;
        match op {
            DUP => {
                let same = state.below_the_top(0);
                state.slots.push(same);
                return Some(());
            }
            NOP..=SIPUSH | POP..=SWAP | I2L..=DCMPG => {}
            NEW => {
                let layout = layout_of_new(self.refs, index()?)?;
                let number = self.instances.iter().position(|at| *at == pc)?;
                let made = self.plan.arguments + number;
                state.facts[made] = Fact {
                    checked: true,
                    class: Some(ClassKey::of_layout(layout)),
                };
                state.slots.push(Some(made));
                // where the heap has no room, it is collected with the frame of the method there
                self.plan.makes_frames = true;
                return Some(());
            }
            INVOKEDYNAMIC => match given_by_a_call_site(self.refs, index()?)? {
                Given::Object(_) => {}
                // where the heap has no room, the code leaves
                Given::Instance(_) if !calls_at_every_poll() => self.can_fail(pc),
                _ => return None,
            },
            NEWARRAY | ANEWARRAY => self.in_a_frame(pc, Returns::Reference)?,
            IDIV | LDIV | IREM | LREM => self.can_fail(pc),
            IADD..=LXOR => {}
            LDC => {
                let index = u16::from(*bytecode.get(pc + 1)?);
                loaded_constant(self.refs, index)?;
            }
            LDC_W | LDC2_W => {
                loaded_constant(self.refs, index()?)?;
            }
            GETSTATIC => {
                self.refs.fields().static_at(index()?)?;
            }
            PUTSTATIC => {
                self.refs.fields().static_at(index()?)?;
                self.writes();
            }
            GETFIELD | PUTFIELD => {
                self.refs.fields().get(index()?)?;
                let object = state.below_the_top(taken.checked_sub(1)?);
                if !state.fact(object).checked {
                    self.can_fail(pc);
                    self.state.is_checked(object);
                }
                if op == PUTFIELD {
                    self.writes();
                }
            }
            IALOAD..=SALOAD | ARRAYLENGTH => self.can_fail(pc),
            IASTORE..=SASTORE => {
                self.can_fail(pc);
                self.writes();
            }
            CHECKCAST | INSTANCEOF => {
                class_of_a_cast(self.refs, index()?)?;
                self.can_fail(pc);
                if op == CHECKCAST {
                    return Some(());
                }
            }
            _ => return None,
        }
        self.state.pop(taken);
        self.state.push(put);
        Some(())
    }

    /// A load of the local `local`, a store to it, or an `iinc` of it, by the kind of the
    /// instruction, `kind`: that of its form which has the local in a byte.
    fn local(&mut self, kind: u8, local: usize) -> Option<()> {
        let state = &mut *self.state;
        let wide = matches!(kind, LLOAD | DLOAD | LSTORE | DSTORE);
        let slots = 1 + usize::from(wide);
        if local + slots > self.plan.method.locals() {
            return None;
        }
        match kind {
            ALOAD => {
                let held = state.slots[local];
                state.slots.push(held);
            }
            ILOAD..=DLOAD => state.push(slots),
            IINC => {}
            _ => {
                let held = state.below_the_top(0).filter(|_| kind == ASTORE);
                state.pop(slots);
                state.slots[local..local + slots].fill(held);
            }
        }
        Some(())
    }

    /// The call at `pc`, by the instruction `op` and the constant at `index`.
    fn call(&mut self, pc: usize, op: u8, index: u16) -> Option<()> {
        let special = op == INVOKESPECIAL;
        let on_an_object = matches!(op, INVOKEVIRTUAL | INVOKEINTERFACE);
        let called = self.refs.methods().kept(index)?;
        let chunks = called.argument_chunks() + usize::from(op != INVOKESTATIC);
        let returns = Returns::by(called.signature())?;
        if op == INVOKESTATIC && known(Some(self.refs), index).is_some() {
            self.state.pop(chunks);
            self.state.push(returns.slots());
            return Some(());
        }
        if op == INVOKEVIRTUAL && is_get_class(called) {
            self.can_fail(pc);
            self.state.pop(chunks);
            self.state.push(returns.slots());
            return Some(());
        }

        let arguments_at = self.state.slots.len().checked_sub(chunks)?;
        let arguments = self.state.slots[arguments_at..].to_vec();
        let facts: Vec<Fact> = arguments
            .iter()
            .map(|slot| self.state.fact(*slot))
            .collect();
        let before = Before {
            deep: self.before.deep + 1,
            bytes: self.before.bytes.saturating_sub(self.plan.bytes),
            written: self.state.written,
            frames: self.state.frames,
            looked_at: self.before.looked_at,
        };
        let within = match on_an_object {
            false => plan_a_call(called, special, &facts, before),
            true => self.on_an_object(called, &facts, before),
        };
        let mut returned = None;
        match within {
            Some(within) => {
                returned = self.have_inside(pc, &within, &arguments);
                self.plan.calls.insert(pc, within);
            }
            None => self.in_a_frame(pc, returns)?,
        }
        if op != INVOKESTATIC {
            self.state.is_checked(arguments[0]);
        }
        self.state.pop(chunks);
        match returns {
            Returns::Reference => self.state.slots.push(returned),
            _ => self.state.push(returns.slots()),
        }
        Some(())
    }

    /// Takes the call `within` at `pc` into the plan, of a method that is inside as well. Returns
    /// what it returns, if it is one of its `arguments`.
    fn have_inside(&mut self, pc: usize, within: &Within, arguments: &[Slot]) -> Slot {
        // the question that the call starts with, and what is asked inside
        match within.asks {
            Asks::Nothing => {}
            Asks::ForTheMethod(_) if within.calls_for_others => self.writes(),
            _ => self.can_fail(pc),
        }
        let plans = || within.plans.iter().map(|(_, plan)| plan);
        self.plan.gives_up |= plans().any(|plan| plan.gives_up);
        self.plan.makes_frames |= within.makes_frames();
        self.plan.bytes += plans().map(|plan| plan.bytes).sum::<usize>();
        if plans().any(|plan| plan.writes) {
            self.writes();
        }
        self.state.frames = self.state.frames.max(within.frames);

        let of_one_class = within.asks == Asks::ForTheMethod(ToldBy::TheClass);
        let goes_on_for_it_only = of_one_class && !within.calls_for_others;
        if let ([(class, _)], true, Some(Some(argument))) =
            (&within.plans[..], goes_on_for_it_only, arguments.first())
        {
            self.state.facts[*argument].class = Some(ClassKey::Instance(*class as usize));
        }
        let first = within.plans[0].1.returns;
        let same = plans().all(|plan| plan.returns == first);
        let all = same && !within.calls_for_others;
        first.filter(|_| all).and_then(|slot| arguments[slot])
    }

    /// Plans a call on an object by `called`. If the class of the object is known, it runs the one
    /// method, and otherwise those that the call has met.
    fn on_an_object(
        &self,
        called: &'static MethodRef,
        facts: &[Fact],
        before: Before<'_>,
    ) -> Option<Within> {
        let Some(class) = facts[0].class else {
            return plan_on_an_object(called, facts, before);
        };
        let method = method_of_the_class(called, class)?;
        let plan = plan_for_an_object(method, Some(class), facts, before)?;
        Some(Within {
            asks: Asks::Nothing,
            calls_for_others: false,
            arguments: arguments_by(called.signature(), true)?,
            frames: plan.frames,
            plans: vec![(0, plan)],
        })
    }

    /// Has the instruction at `pc` done in a frame of the method, which leaves `returns` on the
    /// operand stack. `None` if the code makes more frames on this way than the call is worth.
    fn in_a_frame(&mut self, pc: usize, returns: Returns) -> Option<()> {
        // the frames of the methods that this one is inside of are made with it
        self.state.frames += self.before.deep + 1;
        if self.state.frames > MOST_FRAMES {
            return None;
        }
        self.plan.in_a_frame.insert(pc, returns);
        self.plan.makes_frames = true;
        self.writes();
        Some(())
    }

    /// Notes that a check of the instruction at `pc` can fail.
    fn can_fail(&mut self, pc: usize) {
        self.plan.can_fail(pc, self.state);
    }

    fn writes(&mut self) {
        self.state.written = true;
        self.plan.writes = true;
    }
}

/// Of each block, whether it is cold: it ends in a throw, or names what no instruction has found
/// yet, as it never ran, or goes on to cold blocks only.
fn cold_blocks(bytecode: &[u8], blocks: &Blocks, refs: &'static Refs) -> Vec<bool> {
    let mut cold = vec![false; blocks.blocks().len()];
    for (number, block) in blocks.blocks().iter().enumerate().rev() {
        let (mut pc, mut last, mut waits) = (block.start, block.start, false);
        while pc < block.end {
            let Some(length) = instruction_length(bytecode, pc) else {
                break;
            };
            let operands = &bytecode[pc + 1..(pc + length).min(bytecode.len())];
            waits |= has_not_run(refs, bytecode[pc], operands);
            (last, pc) = (pc, pc + length);
        }
        let mut goes_on = !matches!(bytecode[last], IRETURN..=RETURN | ATHROW);
        let _ = go_on_from(bytecode, last, |target, _| {
            let to = blocks.number_of_block_at(target);
            // a way back is not looked at yet, and counts as one that is not cold
            goes_on &= to.is_some_and(|to| target > last && cold[to]);
            Some(())
        });
        cold[number] = waits || bytecode[last] == ATHROW || goes_on;
    }
    cold
}

/// Whether the instruction `op` has never run, as what it names tells.
fn has_not_run(refs: &'static Refs, op: u8, operands: &[u8]) -> bool {
    if waits_for_what_is_not_found(Some(refs), op, operands) {
        return true;
    }
    let (INVOKEVIRTUAL | INVOKEINTERFACE, [high, low, ..]) = (op, operands) else {
        return false;
    };
    let called = refs.methods().kept(u16::from_be_bytes([*high, *low]));
    !called.is_some_and(has_met_a_class)
}

/// Whether the instruction `op` is a branch or a switch.
fn is_a_branch(op: u8) -> bool {
    matches!(
        op,
        IFEQ..=IF_ACMPNE | IFNULL | IFNONNULL | GOTO | GOTO_W | TABLESWITCH | LOOKUPSWITCH
    )
}

/// The local that the instruction at `pc` names, if it is a load, a store or an `iinc`, and the
/// opcode of its form that has the local in a byte.
fn named_local(bytecode: &[u8], pc: usize) -> Option<(u8, usize)> {
    let operand = |at: usize| bytecode.get(pc + at).copied().map(usize::from);
    let of_the_short_form = |op: u8, first: u8, kind: u8| {
        let number = op - first;
        (kind + number / 4, usize::from(number % 4))
    };
    match bytecode[pc] {
        WIDE => Some((
            bytecode.get(pc + 1).copied()?,
            operand(2)? << 8 | operand(3)?,
        )),
        op @ (ILOAD..=ALOAD | ISTORE..=ASTORE | IINC) => Some((op, operand(1)?)),
        op @ ILOAD_0..=ALOAD_3 => Some(of_the_short_form(op, ILOAD_0, ILOAD)),
        op @ ISTORE_0..=ASTORE_3 => Some(of_the_short_form(op, ISTORE_0, ISTORE)),
        _ => None,
    }
}

/// Whether the instruction at `pc` writes the local `local`.
pub(super) fn stores_to(bytecode: &[u8], pc: usize, local: usize) -> bool {
    named_local(bytecode, pc).is_some_and(|(kind, first)| {
        let slots = 1 + usize::from(matches!(kind, LSTORE | DSTORE));
        let stores = matches!(kind, ISTORE..=ASTORE | IINC);
        stores && (first..first + slots).contains(&local)
    })
}

/// What a method returns, by its descriptor.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Returns {
    /// Nothing: it is `void`.
    Nothing,
    /// A value of one slot that is no reference.
    Value,
    /// A reference.
    Reference,
    /// A `long` or a `double`.
    Wide,
}

impl Returns {
    /// What a method with the name and the descriptor `signature` returns, as `sum:(I)J`
    /// has them. `None` if that is no name with a descriptor.
    pub(super) fn by(signature: &str) -> Option<Self> {
        let (_, returned) = signature.rsplit_once(')')?;
        Some(match returned.as_bytes().first()? {
            b'V' => Returns::Nothing,
            b'J' | b'D' => Returns::Wide,
            b'L' | b'[' => Returns::Reference,
            b'Z' | b'B' | b'C' | b'S' | b'I' | b'F' => Returns::Value,
            _ => return None,
        })
    }

    /// How many slots of the operand stack what is returned takes.
    pub(super) fn slots(self) -> usize {
        match self {
            Returns::Nothing => 0,
            Returns::Value | Returns::Reference => 1,
            Returns::Wide => 2,
        }
    }

    /// The type of the value that the code has what is returned as, if anything is returned.
    pub(super) fn bits(self) -> Option<Type> {
        match self {
            Returns::Nothing => None,
            Returns::Value | Returns::Reference => Some(types::I32),
            Returns::Wide => Some(types::I64),
        }
    }
}

/// What the blocks of a method ask of the constants of its class, by what the interpreter
/// has found of them (`refs`): a field takes the slots that it was found to take, and a call
/// those of the method that was read for it. A field that is not found has no code yet, nor
/// has a call by a constant that no instruction has read.
struct Found(&'static Refs);

impl Constants for Found {
    fn field_slots(&self, index: u16) -> Option<usize> {
        let fields = self.0.fields();
        let of_an_instance = fields.get(index).map(|field| field.kind);
        let kind = of_an_instance.or_else(|| fields.static_at(index).map(|field| field.kind()))?;
        Some(match kind {
            Kind::Wide => 2,
            _ => 1,
        })
    }

    fn call_slots(&self, index: u16) -> Option<(usize, usize)> {
        let called = self.0.methods().kept(index)?;
        let returns = Returns::by(called.signature())?;
        Some((called.argument_chunks(), returns.slots()))
    }

    fn dynamic_call_slots(&self, index: u16) -> Option<(usize, usize)> {
        match given_by_a_call_site(self.0, index)? {
            Given::Object(_) => Some((0, 1)),
            Given::Instance(captured) => Some((captured.chunks(), 1)),
            Given::ByTheHandle => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Argument::{High, Low, Reference, Value};
    use super::*;

    #[test]
    fn should_tell_what_each_slot_of_the_arguments_holds() {
        let of = |signature: &str, on_an_object| arguments_by(signature, on_an_object);
        assert_eq!(of("none:()V", false), Some(vec![]));
        assert_eq!(of("none:()V", true), Some(vec![Reference]));
        assert_eq!(
            of("all:(ZLjava/lang/String;J[I[[Ljava/lang/Object;DF)J", true),
            Some(vec![
                Reference, Value, Reference, Low, High, Reference, Reference, Low, High, Value
            ])
        );
        assert_eq!(of("[J:([J)V", false), Some(vec![Reference]));
        // what is no descriptor
        assert_eq!(of("none", false), None);
        assert_eq!(of("cut:(Ljava/lang/String)V", false), None);
    }
}
