//! What a method is like that the code of its callers has inside, as it is found before anything of
//! it is written (`inside.rs`): which of its blocks are written, what it calls, and whether the
//! code can give up on it.
//!
//! The plan goes over the instructions once. Every branch of such a method goes forward, so each
//! block comes after all that go to it, and what is known at its start is what every way to it
//! agrees on.

use super::known::known;
use super::waits_for_what_is_not_found;
use crate::vm::execution_engine::bytecode::{go_on_from, instruction_length};
use crate::vm::execution_engine::opcode::*;
use crate::vm::heap::layout::Kind;
use crate::vm::jit::blocks::{moved, Blocks, Constants};
use crate::vm::jit::runtime::{
    class_of_a_cast, has_met_a_class, is_get_class, loaded_constant, method_of_a_call,
    method_of_the_class, method_to_have_inside, methods_of_objects, notes_a_finalizer, ToldBy,
};
use crate::vm::method_area::java_class::Refs;
use crate::vm::method_area::method_refs::MethodRef;
use crate::vm::stack::stack_frame::FrameMethod;
use cranelift_codegen::ir::{types, Type};
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::rc::Rc;

/// How many bytes of code a method has at the most, its cold blocks not counted, for the code of
/// its callers to have its instructions. A method that reads a field and returns it has five.
const MOST_BYTES: usize = 80;

/// How many methods the code has inside one another at the most, for one call: the method of
/// the call, a method that it calls, and so on.
const MOST_DEEP: usize = 8;

/// How many bytes of code the methods of one call have at the most, all of them together, their
/// cold blocks not counted.
const MOST_BYTES_OF_A_CALL: usize = 200;

/// What is known of an argument of a method inside.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Fact {
    /// Whether it refers to an object for sure: a read or a write of a field of it cannot fail.
    pub(super) checked: bool,
    /// The class of the object, if it is known.
    pub(super) class: Option<usize>,
}

/// What a slot of a method inside holds, as the plan follows it: the argument of that number,
/// counted in slots, or anything else.
type Slot = Option<usize>;

/// What the plan knows where an instruction runs.
#[derive(Clone, Debug, PartialEq, Eq)]
struct State {
    /// The locals of the method, and its operand stack after them.
    slots: Vec<Slot>,
    /// Of each argument, what is known by now.
    facts: Vec<Fact>,
    /// Whether anything was written on a way to here.
    written: bool,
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
    /// Of each block, whether its instructions are written. The code gives up where it comes to
    /// any other block.
    pub(super) written: Vec<bool>,
    /// The calls of the method that are written as what they call, by the instruction.
    pub(super) calls: HashMap<usize, Within>,
    /// How many bytes of code are written, with those of the methods that the method calls.
    pub(super) bytes: usize,
    /// Whether the code can give up.
    pub(super) gives_up: bool,
    /// Whether it writes what the program has.
    writes: bool,
    /// The argument that the method returns, if it returns the same one on every way.
    returns: Slot,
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
    }
}

/// How a call of a method inside is written.
pub(super) struct Within {
    pub(super) asks: Asks,
    /// The methods that it can run: one, or several, each with what tells it.
    pub(super) plans: Vec<(u64, Plan)>,
}

impl Within {
    /// Hashes what the call is written as: another plan of the same call, made when the
    /// interpreter has met more, has another hash.
    pub(super) fn hash(&self, into: &mut impl Hasher) {
        self.asks.hash(into);
        for (told, plan) in &self.plans {
            told.hash(into);
            plan.hash(into);
        }
    }
}

/// What the code asks of the object of a call before it goes on with a method inside.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Asks {
    /// Nothing: there is no object, or it is known what it is.
    Nothing,
    /// Whether it is null.
    ForNull,
    /// Which method it has. The code gives up for an object that has none of those of the plan.
    ForTheMethod(ToldBy),
}

#[cfg(test)]
thread_local! {
    /// For the unit tests of the calls: the methods that are called by the code that this thread
    /// makes, and never inside it, each by where it is.
    pub(in crate::vm::jit) static IS_CALLED: std::cell::RefCell<std::collections::HashSet<usize>> =
        std::cell::RefCell::default();
}

/// Plans `method`, whose arguments `facts` tells of, one for each slot, as the method number
/// `deep` of those inside one another. `None` if the method is not one to have inside.
pub(super) fn plan(method: &'static FrameMethod, facts: &[Fact], deep: usize) -> Option<Plan> {
    #[cfg(test)]
    if IS_CALLED.with_borrow(|called| called.contains(&(std::ptr::from_ref(method) as usize))) {
        return None;
    }
    let bytecode = method.code();
    // the cold blocks count for nothing, but there is an end to what is looked at
    let too_long = bytecode.len() > 8 * MOST_BYTES;
    if deep > MOST_DEEP || method.locals() < facts.len() || too_long {
        return None;
    }
    let refs = method.refs()?;
    let blocks = Rc::new(blocks_of(method, refs)?);
    let cold = cold_blocks(bytecode, &blocks, refs);
    if cold.first() != Some(&false) {
        return None;
    }

    let mut plan = Plan {
        method,
        arguments: facts.len(),
        blocks: Rc::clone(&blocks),
        written: vec![false; blocks.blocks().len()],
        calls: HashMap::new(),
        bytes: 0,
        gives_up: notes_a_finalizer(method),
        writes: false,
        returns: None,
    };
    let mut starts: Vec<Option<State>> = vec![None; blocks.blocks().len()];
    let mut slots: Vec<Slot> = (0..facts.len()).map(Some).collect();
    slots.resize(method.locals(), None);
    starts[0] = Some(State {
        slots,
        facts: facts.to_vec(),
        written: false,
    });
    let mut returned: Option<Slot> = None;

    for (number, block) in blocks.blocks().iter().enumerate() {
        let Some(mut state) = starts[number].take() else {
            continue;
        };
        plan.written[number] = true;
        plan.bytes += block.end - block.start;
        let (mut pc, mut last) = (block.start, block.start);
        while pc < block.end {
            let length = instruction_length(bytecode, pc)?;
            let mut run = Run {
                plan: &mut plan,
                state: &mut state,
                refs,
                deep,
            };
            run.instruction(pc)?;
            (last, pc) = (pc, pc + length);
        }
        if matches!(bytecode[last], IRETURN..=RETURN) {
            let of_this_way = match bytecode[last] {
                ARETURN => state.below_the_top(0),
                _ => None,
            };
            let same = returned.is_none_or(|returned| returned == of_this_way);
            returned = Some(of_this_way.filter(|_| same));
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
                // the call is made again from the start: nothing may be written by then
                plan.gives_up = true;
                return (!state.written).then_some(());
            }
            match &mut starts[to] {
                Some(met) => met.meet(&state),
                none => *none = Some(state.clone()),
            }
            Some(())
        })?;
    }
    plan.returns = returned?;
    let own: usize = blocks
        .blocks()
        .iter()
        .zip(&plan.written)
        .filter(|(_, written)| **written)
        .map(|(block, _)| block.end - block.start)
        .sum();
    (own <= MOST_BYTES && plan.bytes <= MOST_BYTES_OF_A_CALL).then_some(plan)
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
/// or an `invokespecial` if `special` is set. `facts` tells of its arguments, and `deep` is as for
/// [`plan`].
pub(super) fn plan_a_call(
    called: &'static MethodRef,
    special: bool,
    facts: &[Fact],
    deep: usize,
) -> Option<Within> {
    let (method, chunks) = method_to_have_inside(called, special)?;
    if chunks != facts.len() {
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
    let plan = plan(method, &facts, deep)?;
    Some(Within {
        asks,
        plans: vec![(0, plan)],
    })
}

/// How many methods of a call on an object the code has inside at the most.
const MOST_METHODS: usize = 2;

/// Plans the call by `called` on an object, as [`plan_a_call`]: with the instructions of the methods
/// that it has run, those that the most classes have first. If `all` is set, only a call all of
/// whose methods are to have inside is planned: otherwise the code gives up for the others.
pub(super) fn plan_on_an_object(
    called: &'static MethodRef,
    facts: &[Fact],
    all: bool,
    deep: usize,
) -> Option<Within> {
    let met = methods_of_objects(called);
    if met.chunks != facts.len() || (all && !(met.all && met.methods.len() <= MOST_METHODS)) {
        return None;
    }
    let told_by = met.told_by;
    let count = met.methods.len();
    let plans: Vec<_> = (met.methods.into_iter())
        .filter_map(|(told, method)| {
            let class = (told_by == ToldBy::TheClass).then_some(told as usize);
            Some((told, plan_for_an_object(method, class, facts, deep)?))
        })
        .take(MOST_METHODS)
        .collect();
    if plans.is_empty() || (all && plans.len() < count) {
        return None;
    }
    Some(Within {
        asks: Asks::ForTheMethod(told_by),
        plans,
    })
}

/// Plans `method` for a call on an object of the class `class`, if that is known.
fn plan_for_an_object(
    method: &'static FrameMethod,
    class: Option<usize>,
    facts: &[Fact],
    deep: usize,
) -> Option<Plan> {
    let mut facts = facts.to_vec();
    *facts.first_mut()? = Fact {
        checked: true,
        class,
    };
    plan(method, &facts, deep)
}

/// The instructions of a method while they are planned.
struct Run<'a> {
    plan: &'a mut Plan,
    state: &'a mut State,
    refs: &'static Refs,
    deep: usize,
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
            IDIV | LDIV | IREM | LREM => self.can_give_up()?,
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
                    self.can_give_up()?;
                    self.state.is_checked(object);
                }
                if op == PUTFIELD {
                    self.writes();
                }
            }
            IALOAD..=SALOAD | ARRAYLENGTH => self.can_give_up()?,
            // the store of a reference asks whether the array takes it, and goes by the handler
            IASTORE..=SASTORE if op != AASTORE => {
                self.can_give_up()?;
                self.writes();
            }
            CHECKCAST | INSTANCEOF => {
                class_of_a_cast(self.refs, index()?)?;
                self.can_give_up()?;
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
        let known = (op == INVOKESTATIC).then(|| known(Some(self.refs), index));
        let called = match on_an_object || known.flatten().is_some() {
            true => self.refs.methods().kept(index)?,
            false => method_of_a_call(self.refs, index, special)?,
        };
        let chunks = called.argument_chunks() + usize::from(op != INVOKESTATIC);
        let returns = Returns::by(called.signature())?;
        if known.flatten().is_some() {
            self.state.pop(chunks);
            self.state.push(returns.slots());
            return Some(());
        }
        if op == INVOKEVIRTUAL && is_get_class(called) {
            self.can_give_up()?;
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
        let within = match on_an_object {
            false => plan_a_call(called, special, &facts, self.deep + 1)?,
            true => self.on_an_object(called, &facts)?,
        };
        // the question that the call starts with, and what is asked inside
        if within.asks != Asks::Nothing || within.plans.iter().any(|(_, plan)| plan.gives_up) {
            self.can_give_up()?;
        }
        if within.plans.iter().any(|(_, plan)| plan.writes) {
            self.writes();
        }
        if op != INVOKESTATIC {
            self.state.is_checked(arguments[0]);
        }
        let of_one_class = within.asks == Asks::ForTheMethod(ToldBy::TheClass);
        if let ([(class, _)], true, Some(Some(argument))) =
            (&within.plans[..], of_one_class, arguments.first())
        {
            // the code goes on for an object of this class only
            self.state.facts[*argument].class = Some(*class as usize);
        }
        self.plan.bytes += within
            .plans
            .iter()
            .map(|(_, plan)| plan.bytes)
            .sum::<usize>();
        let first = within.plans[0].1.returns;
        let same = within.plans.iter().all(|(_, plan)| plan.returns == first);
        let returned = first.filter(|_| same).and_then(|slot| arguments[slot]);
        self.state.pop(chunks);
        match returns {
            Returns::Reference => self.state.slots.push(returned),
            _ => self.state.push(returns.slots()),
        }
        self.plan.calls.insert(pc, within);
        Some(())
    }

    /// Plans a call on an object by `called`. If the class of the object is known, it runs the one
    /// method, and otherwise those that the call has met, all of them methods to have inside.
    fn on_an_object(&self, called: &'static MethodRef, facts: &[Fact]) -> Option<Within> {
        let deep = self.deep + 1;
        let Some(class) = facts[0].class else {
            return plan_on_an_object(called, facts, true, deep);
        };
        let method = method_of_the_class(called, class)?;
        let plan = plan_for_an_object(method, Some(class), facts, deep)?;
        Some(Within {
            asks: Asks::Nothing,
            plans: vec![(0, plan)],
        })
    }

    /// Notes that the code can give up at the instruction: `None` if something is written by then.
    fn can_give_up(&mut self) -> Option<()> {
        self.plan.gives_up = true;
        (!self.state.written).then_some(())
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
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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

    fn dynamic_call_slots(&self, _: u16) -> Option<(usize, usize)> {
        None
    }
}
