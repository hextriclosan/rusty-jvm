//! Which of a method's local variables hold a reference, instruction by instruction.
//!
//! A slot of a frame says of itself whether its bits are a reference
//! ([`Slot`](crate::vm::stack::slot::Slot)). That is not yet whether the method can still get at
//! what it refers to. A variable declared in a loop is out of the method's reach once the loop is
//! over, and its slot goes on holding the last object until something else is stored there, or
//! the method returns.
//!
//! The map of a method tells, for each of its instructions, the locals that hold a reference **on
//! every way to that instruction**: the references among the arguments of the call, and whatever
//! an `astore` wrote, for as long as no other store wrote there. A local that holds a reference
//! on one way and a number, or nothing yet, on another is none. Code that passes verification
//! reads no such local (JVMS §4.10), so the object it happens to refer to is held by the frame
//! for nothing, and the collector does not take the slot for a root.
//!
//! HotSpot's interpreter knows the roots of its frames the same way (`GenerateOopMap`), and the
//! two agree on what a method still holds. It is not liveness: a variable that is set on every
//! way and never read again holds its object, as it does there.

use crate::vm::execution_engine::bytecode::{instruction_length, pad, read_i16, read_i32};
use crate::vm::execution_engine::opcode::*;
use crate::vm::stack::stack_frame::ExceptionTable;
use std::sync::OnceLock;

/// The locals of one method that hold a reference at each of its instructions. Worked out when
/// first asked for, which is when a frame of the method is first on a stack as its roots are
/// listed: most methods are never asked.
#[derive(Debug)]
pub(crate) struct ReferenceLocals {
    /// Which of the locals a call sets are references: the receiver and the arguments, slot by
    /// slot.
    arguments: Box<[bool]>,
    /// `None` inside if the code of the method is not to be made out, which leaves the slots'
    /// own word for it.
    map: OnceLock<Option<Map>>,
}

impl ReferenceLocals {
    /// Those of a method whose calls set the locals `arguments` tells of to references.
    pub(crate) fn new(arguments: &[bool]) -> Self {
        Self {
            arguments: arguments.into(),
            map: OnceLock::new(),
        }
    }

    /// The locals that hold a reference when the method is at the instruction at `bci`: about to
    /// run it, or in the middle of it. `code` is the method's, `handlers` its exception table and
    /// `locals` how many locals it has.
    ///
    /// `None` if there is no telling, and every slot has to be taken at its own word: the code is
    /// not to be made out, or the method gets to no such instruction as far as its code tells.
    pub(crate) fn at(
        &self,
        bci: usize,
        code: &[u8],
        handlers: &ExceptionTable,
        locals: usize,
    ) -> Option<References<'_>> {
        let map = self.map.get_or_init(|| {
            let handlers: Vec<Handler> = handlers
                .records()
                .iter()
                .map(|record| Handler {
                    from: record.start_pc() as usize,
                    to: record.end_pc() as usize,
                    at: record.handler_pc() as usize,
                })
                .collect();
            Map::of(code, &handlers, locals, &self.arguments)
        });
        map.as_ref()?.at(bci)
    }
}

/// The locals that hold a reference at one instruction, a bit each.
#[derive(Debug, Clone, Copy)]
pub(crate) struct References<'a>(&'a [u64]);

impl References<'_> {
    /// Whether the local at `index` holds a reference on every way to the instruction.
    pub(crate) fn holds(&self, index: usize) -> bool {
        self.0
            .get(index / 64)
            .is_some_and(|word| word >> (index % 64) & 1 == 1)
    }
}

/// An entry of a method's exception table: the handler at `at` takes what is thrown from `from`
/// up to, but not at, `to`.
struct Handler {
    from: usize,
    to: usize,
    at: usize,
}

/// Marks the code a method does not get to, in place of where the bits of its locals are.
const UNKNOWN: u32 = u32::MAX;

/// What [`ReferenceLocals`] works out. Instructions that follow each other mostly hold the same
/// locals, so the map keeps the places where they change, not every instruction.
#[derive(Debug)]
struct Map {
    /// How many words the bits of the locals take.
    words: usize,
    /// Where the locals change, in the order of the code: at which instruction, and where in
    /// `bits` they are from there on, or [`UNKNOWN`].
    changes: Vec<(u32, u32)>,
    bits: Vec<u64>,
}

impl Map {
    fn at(&self, bci: usize) -> Option<References<'_>> {
        let after = self
            .changes
            .partition_point(|(start, _)| *start as usize <= bci);
        let (_, offset) = *self.changes.get(after.checked_sub(1)?)?;
        if offset == UNKNOWN {
            return None;
        }
        Some(References(&self.bits[offset as usize..][..self.words]))
    }

    /// Follows every way through `code` from its first instruction, a call having set the locals
    /// `arguments` tells of to references, and keeps for each instruction the locals that hold a
    /// reference on all the ways to it.
    ///
    /// `None` for code it cannot follow: with a subroutine (`jsr` and `ret`, which no compiler has
    /// emitted since Java 6, and whose return addresses an `astore` stores like references), or
    /// with an instruction that is cut short, leads nowhere or stores to a local there is none of.
    fn of(code: &[u8], handlers: &[Handler], locals: usize, arguments: &[bool]) -> Option<Self> {
        if code.is_empty() || locals == 0 {
            return None;
        }
        let instructions = Instructions::of(code)?;
        let words = locals.div_ceil(64);
        let mut ways = Ways::new(instructions.starts.len(), words);

        let mut at_first = vec![0; words];
        for (local, _) in arguments.iter().enumerate().filter(|(_, is)| **is) {
            set(&mut at_first, local, locals)?;
        }
        ways.lead(0, &at_first);

        let mut held = vec![0; words];
        while let Some(index) = ways.next() {
            let pc = instructions.starts[index];
            let op = code[pc];
            held.copy_from_slice(ways.held_at(index));

            // What is thrown here gets to its handler with the locals as they are before the
            // instruction: none of those that throw stores to a local.
            if throws(op) {
                for handler in handlers {
                    if (handler.from..handler.to).contains(&pc) {
                        ways.lead(instructions.index_of(handler.at)?, &held);
                    }
                }
            }

            match Store::of(code, pc) {
                Some(Store::Reference(local)) => set(&mut held, local, locals)?,
                Some(Store::Number(local)) => clear(&mut held, local, locals)?,
                Some(Store::WideNumber(local)) => {
                    clear(&mut held, local, locals)?;
                    clear(&mut held, local + 1, locals)?;
                }
                None => {}
            }

            let next = pc + instruction_length(code, pc)?;
            let to = |offset: i32| {
                let target = usize::try_from(pc as i64 + i64::from(offset)).ok()?;
                instructions.index_of(target)
            };
            match op {
                JSR | JSR_W | RET => return None,
                WIDE if code.get(pc + 1) == Some(&RET) => return None,
                IFEQ..=IF_ACMPNE | IFNULL | IFNONNULL => {
                    ways.lead(to(i32::from(read_i16(code, pc + 1)?))?, &held);
                    ways.lead(instructions.index_of(next)?, &held);
                }
                GOTO => ways.lead(to(i32::from(read_i16(code, pc + 1)?))?, &held),
                GOTO_W => ways.lead(to(read_i32(code, pc + 1)?)?, &held),
                TABLESWITCH => {
                    let operands = pc + 1 + pad(pc + 1);
                    ways.lead(to(read_i32(code, operands)?)?, &held);
                    let low = read_i32(code, operands + 4)?;
                    let high = read_i32(code, operands + 8)?;
                    for case in 0..=i64::from(high) - i64::from(low) {
                        let offset = read_i32(code, operands + 12 + case as usize * 4)?;
                        ways.lead(to(offset)?, &held);
                    }
                }
                LOOKUPSWITCH => {
                    let operands = pc + 1 + pad(pc + 1);
                    ways.lead(to(read_i32(code, operands)?)?, &held);
                    let pairs = read_i32(code, operands + 4)?.max(0) as usize;
                    for pair in 0..pairs {
                        let offset = read_i32(code, operands + 8 + pair * 8 + 4)?;
                        ways.lead(to(offset)?, &held);
                    }
                }
                IRETURN..=RETURN | ATHROW => {}
                _ => ways.lead(instructions.index_of(next)?, &held),
            }
        }

        let mut map = Map {
            words,
            changes: Vec::new(),
            bits: Vec::new(),
        };
        for (index, start) in instructions.starts.iter().enumerate() {
            let last = map.changes.last().map(|(_, offset)| *offset);
            let offset = if !ways.reached[index] {
                UNKNOWN
            } else {
                let held = ways.held_at(index);
                match last {
                    Some(offset)
                        if offset != UNKNOWN && &map.bits[offset as usize..][..words] == held =>
                    {
                        offset
                    }
                    _ => {
                        map.bits.extend_from_slice(held);
                        u32::try_from(map.bits.len() - words).ok()?
                    }
                }
            };
            if last != Some(offset) {
                map.changes.push((u32::try_from(*start).ok()?, offset));
            }
        }
        // and nothing is known of what is past the end of the code
        if map.changes.last().is_some_and(|(_, last)| *last != UNKNOWN) {
            map.changes.push((u32::try_from(code.len()).ok()?, UNKNOWN));
        }
        Some(map)
    }
}

/// Where the instructions of a method start.
struct Instructions {
    /// In the order of the code.
    starts: Vec<usize>,
    /// For every byte of the code, which of `starts` it is, or [`UNKNOWN`] for one inside an
    /// instruction.
    indexes: Vec<u32>,
}

impl Instructions {
    /// `None` if the last of them is cut short.
    fn of(code: &[u8]) -> Option<Self> {
        let mut instructions = Instructions {
            starts: Vec::new(),
            indexes: vec![UNKNOWN; code.len()],
        };
        let mut pc = 0;
        while pc < code.len() {
            instructions.indexes[pc] = u32::try_from(instructions.starts.len()).ok()?;
            instructions.starts.push(pc);
            pc += instruction_length(code, pc)?;
        }
        Some(instructions)
    }

    /// Which instruction starts at `pc`, `None` if none does.
    fn index_of(&self, pc: usize) -> Option<usize> {
        let index = *self.indexes.get(pc)?;
        (index != UNKNOWN).then_some(index as usize)
    }
}

/// The ways through a method found so far: what the locals hold at each instruction on all of
/// those that lead there, and the instructions that are still to be followed on from.
struct Ways {
    words: usize,
    /// The locals that hold a reference at each instruction, `words` words each.
    held: Vec<u64>,
    reached: Vec<bool>,
    queued: Vec<bool>,
    queue: Vec<usize>,
}

impl Ways {
    fn new(instructions: usize, words: usize) -> Self {
        Ways {
            words,
            held: vec![0; instructions * words],
            reached: vec![false; instructions],
            queued: vec![false; instructions],
            queue: Vec::new(),
        }
    }

    fn held_at(&self, index: usize) -> &[u64] {
        &self.held[index * self.words..][..self.words]
    }

    /// One more way to the instruction `index`, on which the locals hold `held`. What they hold
    /// there on every way is the less for it, or the same; if it is the less, or this is the
    /// first way there, the instruction is to be followed on from (again).
    fn lead(&mut self, index: usize, held: &[u64]) {
        let there = &mut self.held[index * self.words..][..self.words];
        let mut changed = !self.reached[index];
        if changed {
            there.copy_from_slice(held);
            self.reached[index] = true;
        } else {
            for (there, held) in there.iter_mut().zip(held) {
                changed |= *there & *held != *there;
                *there &= *held;
            }
        }
        if changed && !self.queued[index] {
            self.queued[index] = true;
            self.queue.push(index);
        }
    }

    /// An instruction to follow on from, `None` when every way has been followed.
    fn next(&mut self) -> Option<usize> {
        let index = self.queue.pop()?;
        self.queued[index] = false;
        Some(index)
    }
}

/// What an instruction stores to a local.
#[derive(Debug, PartialEq)]
enum Store {
    /// A reference, to the local of this index.
    Reference(usize),
    /// An `int` or a `float`.
    Number(usize),
    /// A `long` or a `double`, which takes the next local as well.
    WideNumber(usize),
}

impl Store {
    /// What the instruction at `pc` stores to a local, `None` if it stores to none.
    fn of(code: &[u8], pc: usize) -> Option<Store> {
        let op = *code.get(pc)?;
        let narrow = |first: u8| usize::from(op - first);
        Some(match op {
            ASTORE => Store::Reference(usize::from(*code.get(pc + 1)?)),
            ISTORE | FSTORE => Store::Number(usize::from(*code.get(pc + 1)?)),
            LSTORE | DSTORE => Store::WideNumber(usize::from(*code.get(pc + 1)?)),
            ASTORE_0..=ASTORE_3 => Store::Reference(narrow(ASTORE_0)),
            ISTORE_0..=ISTORE_3 => Store::Number(narrow(ISTORE_0)),
            FSTORE_0..=FSTORE_3 => Store::Number(narrow(FSTORE_0)),
            LSTORE_0..=LSTORE_3 => Store::WideNumber(narrow(LSTORE_0)),
            DSTORE_0..=DSTORE_3 => Store::WideNumber(narrow(DSTORE_0)),
            WIDE => {
                let local = usize::from(*code.get(pc + 2)?) << 8 | usize::from(*code.get(pc + 3)?);
                match *code.get(pc + 1)? {
                    ASTORE => Store::Reference(local),
                    ISTORE | FSTORE => Store::Number(local),
                    LSTORE | DSTORE => Store::WideNumber(local),
                    _ => return None,
                }
            }
            _ => return None,
        })
    }
}

/// Whether an exception may be thrown at the instruction `op`, which then gets to the handlers
/// around it. The instructions are those HotSpot takes for throwing (`Bytecodes::can_trap`), less
/// the ones it rules out for a method whose monitors are in order: a return and `monitorexit`.
///
/// One instruction too few here does no harm. A handler that is got to from elsewhere finds its
/// slots saying for themselves that they hold no reference; all it can come to is an object held
/// for longer.
fn throws(op: u8) -> bool {
    matches!(
        op,
        LDC | LDC_W
            | LDC2_W
            | IALOAD..=SALOAD
            | IASTORE..=SASTORE
            | IDIV
            | LDIV
            | IREM
            | LREM
            | GETSTATIC..=INVOKEDYNAMIC
            | NEW
            | NEWARRAY
            | ANEWARRAY
            | ARRAYLENGTH
            | ATHROW
            | CHECKCAST
            | INSTANCEOF
            | MONITORENTER
            | MULTIANEWARRAY
    )
}

/// Notes in `held` that the local `index`, one of `locals`, holds a reference. `None` if there is
/// no such local.
fn set(held: &mut [u64], index: usize, locals: usize) -> Option<()> {
    (index < locals).then(|| held[index / 64] |= 1 << (index % 64))
}

/// Notes in `held` that the local `index`, one of `locals`, holds no reference. `None` if there is
/// no such local.
fn clear(held: &mut [u64], index: usize, locals: usize) -> Option<()> {
    (index < locals).then(|| held[index / 64] &= !(1 << (index % 64)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use jclassmodel::exception_table::ExceptionTableRecord;
    use jclassmodel::CatchType;

    /// The locals `code` holds a reference in at `bci`, `None` if there is no telling.
    fn held(
        code: &[u8],
        handlers: &[Handler],
        locals: usize,
        arguments: &[bool],
        bci: usize,
    ) -> Option<Vec<usize>> {
        let map = Map::of(code, handlers, locals, arguments)?;
        let references = map.at(bci)?;
        Some(
            (0..locals)
                .filter(|local| references.holds(*local))
                .collect(),
        )
    }

    /// [`held`] for code with no handlers.
    fn held_plainly(
        code: &[u8],
        locals: usize,
        arguments: &[bool],
        bci: usize,
    ) -> Option<Vec<usize>> {
        held(code, &[], locals, arguments, bci)
    }

    #[test]
    fn should_start_with_the_references_among_the_arguments() {
        let arguments = [true, false, true];
        assert_eq!(held_plainly(&[RETURN], 4, &arguments, 0), Some(vec![0, 2]));
        assert_eq!(held_plainly(&[RETURN], 4, &[], 0), Some(vec![]));
    }

    #[test]
    fn should_hold_what_an_astore_wrote_until_another_store_writes_there() {
        #[rustfmt::skip]
        let code = [
            ACONST_NULL,   // 0
            ASTORE_1,      // 1
            ACONST_NULL,   // 2
            ASTORE, 2,     // 3
            ICONST_0,      // 5
            ISTORE_1,      // 6
            FCONST_0,      // 7
            FSTORE, 2,     // 8
            RETURN,        // 10
        ];
        let at = |bci| held_plainly(&code, 3, &[true], bci);
        assert_eq!(at(0), Some(vec![0]));
        assert_eq!(at(2), Some(vec![0, 1]));
        assert_eq!(at(5), Some(vec![0, 1, 2]));
        assert_eq!(at(7), Some(vec![0, 2]));
        assert_eq!(at(10), Some(vec![0]));
    }

    #[test]
    fn should_take_both_locals_of_a_long_or_a_double_for_numbers() {
        #[rustfmt::skip]
        let code = [
            ACONST_NULL, ASTORE_1,   // 0
            ACONST_NULL, ASTORE_2,   // 2
            ACONST_NULL, ASTORE_3,   // 4
            ACONST_NULL, ASTORE, 4,  // 6
            LCONST_0, LSTORE_1,      // 9
            DCONST_0, DSTORE, 3,     // 11
            RETURN,                  // 14
        ];
        let at = |bci| held_plainly(&code, 5, &[], bci);
        assert_eq!(at(9), Some(vec![1, 2, 3, 4]));
        assert_eq!(at(11), Some(vec![3, 4]));
        assert_eq!(at(14), Some(vec![]));
    }

    #[test]
    fn should_follow_a_wide_store_to_a_local_past_the_first_word() {
        #[rustfmt::skip]
        let code = [
            ACONST_NULL,             // 0
            WIDE, ASTORE, 1, 16,     // 1: local 272
            ICONST_0,                // 5
            WIDE, ISTORE, 1, 16,     // 6
            RETURN,                  // 10
        ];
        let at = |bci| held_plainly(&code, 300, &[true], bci);
        assert_eq!(at(1), Some(vec![0]));
        assert_eq!(at(5), Some(vec![0, 272]));
        assert_eq!(at(10), Some(vec![0]));
    }

    #[test]
    fn should_not_hold_after_a_loop_what_is_declared_in_it() {
        // for (int i = ...; i != 0; i--) { Object o = null; }
        #[rustfmt::skip]
        let code = [
            ICONST_0,          // 0
            ISTORE_1,          // 1
            ILOAD_1,           // 2: the head of the loop
            IFEQ, 0, 11,       // 3: to 14
            ACONST_NULL,       // 6
            ASTORE_2,          // 7
            IINC, 1, 255,      // 8
            GOTO, 0xff, 0xf7,  // 11: to 2
            RETURN,            // 14
        ];
        let at = |bci| held_plainly(&code, 3, &[true], bci);
        // in the round it is set in, from where it is set
        assert_eq!(at(6), Some(vec![0]));
        assert_eq!(at(8), Some(vec![0, 2]));
        assert_eq!(at(11), Some(vec![0, 2]));
        // not at the head, which the first round gets to without it, nor after the loop
        assert_eq!(at(2), Some(vec![0]));
        assert_eq!(at(14), Some(vec![0]));
    }

    #[test]
    fn should_hold_after_a_branch_only_what_both_of_its_ways_set() {
        #[rustfmt::skip]
        let both = [
            ILOAD_0,           // 0
            IFEQ, 0, 8,        // 1: to 9
            ACONST_NULL,       // 4
            ASTORE_1,          // 5
            GOTO, 0, 5,        // 6: to 11
            ACONST_NULL,       // 9
            ASTORE_1,          // 10
            RETURN,            // 11
        ];
        assert_eq!(held_plainly(&both, 2, &[false], 11), Some(vec![1]));

        let mut one = both;
        (one[9], one[10]) = (NOP, NOP);
        assert_eq!(held_plainly(&one, 2, &[false], 6), Some(vec![1]));
        assert_eq!(held_plainly(&one, 2, &[false], 11), Some(vec![]));
    }

    #[test]
    fn should_take_every_case_of_a_switch_for_a_way() {
        #[rustfmt::skip]
        let table = [
            ACONST_NULL,       // 0
            ASTORE_1,          // 1
            ILOAD_0,           // 2
            TABLESWITCH,       // 3, with its operands at 4
            0, 0, 0, 24,       //    default: to 27
            0, 0, 0, 0,        //    from 0
            0, 0, 0, 1,        //    to 1
            0, 0, 0, 21,       //    0: to 24
            0, 0, 0, 23,       //    1: to 26
            ACONST_NULL,       // 24
            ASTORE_2,          // 25
            NOP,               // 26
            RETURN,            // 27
        ];
        let at = |bci| held_plainly(&table, 3, &[false], bci);
        assert_eq!(at(24), Some(vec![1]));
        // one case comes here with the local set, the other without
        assert_eq!(at(26), Some(vec![1]));
        assert_eq!(at(27), Some(vec![1]));

        #[rustfmt::skip]
        let lookup = [
            ACONST_NULL,       // 0
            ASTORE_1,          // 1
            ILOAD_0,           // 2
            LOOKUPSWITCH,      // 3, with its operands at 4
            0, 0, 0, 19,       //    default: to 22
            0, 0, 0, 1,        //    one pair
            0, 0, 0, 5,        //    5:
            0, 0, 0, 17,       //       to 20
            ICONST_0,          // 20
            ISTORE_1,          // 21
            RETURN,            // 22
        ];
        let at = |bci| held_plainly(&lookup, 2, &[false], bci);
        assert_eq!(at(20), Some(vec![1]));
        assert_eq!(at(22), Some(vec![]));
    }

    /// A static method that calls, sets a local, and calls again.
    #[rustfmt::skip]
    const CALLS: [u8; 11] = [
        INVOKESTATIC, 0, 1,    // 0
        ACONST_NULL,           // 3
        ASTORE_1,              // 4
        INVOKESTATIC, 0, 1,    // 5
        RETURN,                // 8
        ASTORE_2,              // 9: a handler
        RETURN,                // 10
    ];

    #[test]
    fn should_get_to_a_handler_with_the_locals_of_what_throws() {
        // around both calls: the first throws with the local unset
        let around_both = [Handler {
            from: 0,
            to: 8,
            at: 9,
        }];
        assert_eq!(held(&CALLS, &around_both, 3, &[], 9), Some(vec![]));
        assert_eq!(held(&CALLS, &around_both, 3, &[], 10), Some(vec![2]));

        // From where the local is set, which is before it holds anything. Nothing throws there
        // but the second call, though, and that finds it set.
        let from_the_store = [Handler {
            from: 3,
            to: 8,
            at: 9,
        }];
        assert_eq!(held(&CALLS, &from_the_store, 3, &[], 9), Some(vec![1]));
        assert_eq!(held(&CALLS, &from_the_store, 3, &[], 10), Some(vec![1, 2]));
    }

    #[test]
    fn should_not_tell_of_code_the_method_does_not_get_to() {
        // the handler, with nothing around it
        assert_eq!(held(&CALLS, &[], 3, &[], 8), Some(vec![1]));
        assert_eq!(held(&CALLS, &[], 3, &[], 9), None);
        assert_eq!(held(&CALLS, &[], 3, &[], 10), None);

        let code = [GOTO, 0, 4, NOP, RETURN];
        assert_eq!(held_plainly(&code, 1, &[true], 0), Some(vec![0]));
        assert_eq!(held_plainly(&code, 1, &[true], 3), None);
        assert_eq!(held_plainly(&code, 1, &[true], 4), Some(vec![0]));
        // nor of what is past its end
        assert_eq!(held_plainly(&code, 1, &[true], 5), None);
        assert_eq!(held_plainly(&[RETURN, NOP], 1, &[true], 1), None);
        assert_eq!(held_plainly(&[RETURN, NOP], 1, &[true], 2), None);
    }

    #[test]
    fn should_not_make_out_code_it_cannot_follow() {
        let map = |code: &[u8], locals, arguments: &[bool]| {
            Map::of(code, &[], locals, arguments).is_some()
        };
        assert!(map(&[RETURN], 1, &[true]));
        // no code, no locals
        assert!(!map(&[], 1, &[true]));
        assert!(!map(&[RETURN], 0, &[]));
        // a subroutine
        assert!(!map(&[JSR, 0, 4, RETURN, RET, 1], 2, &[]));
        assert!(!map(&[JSR_W, 0, 0, 0, 6, RETURN, RET, 1], 2, &[]));
        assert!(!map(&[WIDE, RET, 0, 1], 2, &[]));
        // an instruction cut short, and code that runs off its end
        assert!(!map(&[SIPUSH, 0], 1, &[]));
        assert!(!map(&[NOP], 1, &[]));
        // a branch into the middle of an instruction, and one out of the code
        assert!(!map(&[GOTO, 0, 4, SIPUSH, 0, 0, RETURN], 1, &[]));
        assert!(!map(&[GOTO, 0, 9, RETURN], 1, &[]));
        assert!(!map(&[GOTO, 0xff, 0xff, RETURN], 1, &[]));
        // a store to a local there is none of, and an argument in one
        assert!(!map(&[ACONST_NULL, ASTORE_3, RETURN], 2, &[]));
        assert!(!map(&[LCONST_0, LSTORE_1, RETURN], 2, &[]));
        assert!(!map(&[RETURN], 1, &[false, true]));
        // a handler that is nowhere
        let nowhere = [Handler {
            from: 0,
            to: 3,
            at: 20,
        }];
        assert!(Map::of(&CALLS, &nowhere, 3, &[]).is_none());
    }

    #[test]
    fn should_work_the_map_out_when_first_asked() {
        let handlers =
            ExceptionTable::new(vec![ExceptionTableRecord::new(0, 8, 9, CatchType::Any)]);
        let locals = ReferenceLocals::new(&[]);
        assert!(locals.map.get().is_none());

        let at = |bci| {
            let references = locals.at(bci, &CALLS, &handlers, 3)?;
            Some(
                (0..3)
                    .filter(|local| references.holds(*local))
                    .collect::<Vec<_>>(),
            )
        };
        assert_eq!(at(5), Some(vec![1]));
        assert_eq!(at(9), Some(vec![]));
        assert_eq!(at(10), Some(vec![2]));
        assert!(locals.map.get().is_some());

        // and leave it at that where there is nothing to work out
        let locals = ReferenceLocals::new(&[]);
        assert!(locals.at(0, &[JSR, 0, 3, RETURN], &handlers, 3).is_none());
        assert!(locals.at(3, &[JSR, 0, 3, RETURN], &handlers, 3).is_none());
    }
}
