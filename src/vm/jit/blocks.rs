//! The code of a method as the compiler takes it: cut into blocks, with the ways in and the
//! depth of the operand stack at every instruction (`docs/jit.md` §4.1).
//!
//! - **A block** is a run of instructions that the method gets into at its first one only, and
//!   goes through to its last. The code is cut where a branch goes to and after an instruction
//!   that goes elsewhere: a branch, a switch, a return, `athrow`. It is cut where an exception
//!   handler starts, and after a call.
//! - **A way in** is an instruction where the interpreter loop can enter the compiled code of
//!   the method, as the frame alone tells everything there: the first instruction, the head of
//!   a loop, the instruction after a call, and the first instruction of a handler. A return
//!   and an `athrow` are none, wherever they are: code that is entered there does nothing but
//!   leave, and the loop does that one instruction for less.
//! - **The depth** is how many slots the operand stack has when the method is about to run an
//!   instruction. It is the same on every way to the instruction, or the method is not
//!   compiled: compiled code knows of each value where its slot is.
//!
//! Nothing here names the code generator. The walk over the instructions is the one that the
//! map of the reference locals goes by (`execution_engine::bytecode`).

use crate::vm::execution_engine::bytecode::{go_on_from, Instructions, Way};
use crate::vm::execution_engine::opcode::*;
use std::fmt;

/// What the blocks need of the constants of the class of a method: how many slots the values
/// take that an instruction moves by a constant. A value takes one slot, and two if it is a
/// `long` or a `double`.
pub(crate) trait Constants {
    /// How many slots a value of the field takes that the constant `index` names.
    fn field_slots(&self, index: u16) -> Option<usize>;

    /// How many slots the arguments of the method take that the constant `index` names,
    /// without the object it is called on, and how many its result takes: none for `void`.
    fn call_slots(&self, index: u16) -> Option<(usize, usize)>;

    /// The same for the call site of an `invokedynamic` that the constant `index` names.
    fn dynamic_call_slots(&self, index: u16) -> Option<(usize, usize)>;
}

/// Where a handler of the exception table of a method starts.
pub(crate) type HandlerStart = usize;

/// A run of instructions that is entered at its first one only.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Block {
    /// Where its first instruction starts.
    pub(crate) start: usize,
    /// Where the block after it starts: the length of the code, for the last one.
    pub(crate) end: usize,
    /// How many slots the operand stack has when the method gets to the block. `None` for a
    /// block that the method does not get to, as far as its code tells.
    pub(crate) depth: Option<usize>,
}

/// Why a method is not compiled.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Refused {
    /// The code has `jsr` or `ret`, at this pc.
    Subroutine(usize),
    /// The code cannot be followed from the instruction at this pc: it is cut short, or it
    /// goes to where no instruction starts.
    NotFollowed(usize),
    /// The instruction at this pc has a constant that does not tell how many slots it moves.
    NoConstant(usize),
    /// The instruction at this pc takes more off the operand stack than is on it.
    StackUnderflow(usize),
    /// The operand stack would have more slots after the instruction at this pc than the
    /// method has for it.
    StackOverflow(usize),
    /// Two ways lead to the instruction at this pc, with these two depths of the operand
    /// stack.
    DepthsDisagree(usize, usize, usize),
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refused::Subroutine(pc) => write!(f, "a subroutine at {pc}"),
            Refused::NotFollowed(pc) => write!(f, "the code cannot be followed from {pc}"),
            Refused::NoConstant(pc) => write!(f, "no constant for the instruction at {pc}"),
            Refused::StackUnderflow(pc) => {
                write!(
                    f,
                    "the instruction at {pc} takes more than the operand stack has"
                )
            }
            Refused::StackOverflow(pc) => {
                write!(
                    f,
                    "the operand stack has no room for what the instruction at {pc} puts on it"
                )
            }
            Refused::DepthsDisagree(pc, one, other) => write!(
                f,
                "the operand stack has {one} slots at {pc} on one way and {other} on another"
            ),
        }
    }
}

/// The blocks of a method, its ways in, and the depth of its operand stack at every
/// instruction.
#[derive(Debug)]
pub(crate) struct Blocks {
    /// In the order of the code.
    blocks: Vec<Block>,
    /// Where the instructions start that are ways in, in the order of the code.
    ways_in: Vec<usize>,
    /// The number of the block that starts at each of `ways_in`, in the same order.
    blocks_of_ways_in: Vec<usize>,
    instructions: Instructions,
    /// The depth of the operand stack at each instruction, by the number of the instruction,
    /// or [`NOT_REACHED`].
    depths: Vec<u32>,
}

/// The depth at an instruction that the method does not get to.
const NOT_REACHED: u32 = u32::MAX;

/// The ways through a method found so far: the depth of the operand stack at each instruction
/// that one of them leads to, and the instructions that are still to be followed on from.
struct Ways {
    /// By the number of the instruction.
    depths: Vec<u32>,
    to_follow: Vec<usize>,
}

impl Ways {
    /// One more way to the instruction of the number `index`, on which the operand stack has
    /// `depth` slots there. The first way there has the instruction followed on from. Any
    /// other has to come with the same depth.
    fn lead(
        &mut self,
        index: usize,
        depth: usize,
        instructions: &Instructions,
    ) -> Result<(), Refused> {
        let at = &mut self.depths[index];
        if *at == NOT_REACHED {
            *at = depth as u32;
            self.to_follow.push(index);
            Ok(())
        } else if *at as usize == depth {
            Ok(())
        } else {
            Err(Refused::DepthsDisagree(
                instructions.starts()[index],
                *at as usize,
                depth,
            ))
        }
    }
}

/// How many slots the exception takes that a handler starts with on its operand stack.
const EXCEPTION: usize = 1;

impl Blocks {
    /// Those of a method with the code `code`, whose exception handlers start at `handlers`,
    /// whose operand stack has `max_stack` slots and whose class has the constants
    /// `constants`. `Err` with the reason if the method is not to be compiled.
    pub(crate) fn of(
        code: &[u8],
        handlers: &[HandlerStart],
        max_stack: usize,
        constants: &impl Constants,
    ) -> Result<Self, Refused> {
        let instructions = Instructions::of(code)
            .ok_or_else(|| Refused::NotFollowed(code.len().saturating_sub(1)))?;
        let index_of = |target: usize, from: usize| {
            instructions
                .index_of(target)
                .ok_or(Refused::NotFollowed(from))
        };

        // Where the code is cut, and which of those places are ways in.
        let count = instructions.starts().len();
        let mut starts_a_block = vec![false; count];
        let mut is_a_way_in = vec![false; count];
        if count > 0 {
            starts_a_block[0] = true;
            is_a_way_in[0] = true;
        }
        for &handler in handlers {
            let index = index_of(handler, handler)?;
            starts_a_block[index] = true;
            is_a_way_in[index] = true;
        }
        for (index, &pc) in instructions.starts().iter().enumerate() {
            let op = code[pc];
            if is_of_a_subroutine(code, pc) {
                return Err(Refused::Subroutine(pc));
            }
            let mut goes_elsewhere = matches!(op, IRETURN..=RETURN | ATHROW);
            let mut cut = Ok(());
            go_on_from(code, pc, |target, way| {
                if way == Way::Branch {
                    goes_elsewhere = true;
                    match index_of(target, pc) {
                        Ok(target_index) => {
                            starts_a_block[target_index] = true;
                            // a branch that goes back is the round of a loop
                            if target <= pc {
                                is_a_way_in[target_index] = true;
                            }
                        }
                        Err(refused) => cut = Err(refused),
                    }
                }
                Some(())
            })
            .ok_or(Refused::NotFollowed(pc))?;
            cut?;
            let after_a_call = is_a_call(op);
            if (goes_elsewhere || after_a_call) && index + 1 < count {
                starts_a_block[index + 1] = true;
                if after_a_call {
                    is_a_way_in[index + 1] = true;
                }
            }
        }

        // Code that is entered at a return or at an `athrow` does nothing but leave: the loop
        // does that instruction itself, for less than it takes to enter the code and leave.
        for (index, &pc) in instructions.starts().iter().enumerate() {
            if matches!(code[pc], IRETURN..=RETURN | ATHROW) {
                is_a_way_in[index] = false;
            }
        }

        // The depth of the operand stack at each instruction, on every way to it.
        let mut ways = Ways {
            depths: vec![NOT_REACHED; count],
            to_follow: Vec::new(),
        };
        if count > 0 {
            ways.lead(0, 0, &instructions)?;
        }
        for &handler in handlers {
            ways.lead(index_of(handler, handler)?, EXCEPTION, &instructions)?;
        }
        while let Some(index) = ways.to_follow.pop() {
            let pc = instructions.starts()[index];
            let (taken, put) = moved(code, pc, constants).ok_or(Refused::NoConstant(pc))?;
            let depth = (ways.depths[index] as usize)
                .checked_sub(taken)
                .ok_or(Refused::StackUnderflow(pc))?
                + put;
            if depth > max_stack {
                return Err(Refused::StackOverflow(pc));
            }
            let mut led = Ok(());
            let followed = go_on_from(code, pc, |target, _| {
                led = index_of(target, pc)
                    .and_then(|target| ways.lead(target, depth, &instructions));
                led.is_ok().then_some(())
            });
            led?;
            followed.ok_or(Refused::NotFollowed(pc))?;
        }
        let depths = ways.depths;

        let block_starts: Vec<usize> = (0..count).filter(|index| starts_a_block[*index]).collect();
        let blocks: Vec<Block> = block_starts
            .iter()
            .enumerate()
            .map(|(number, &index)| Block {
                start: instructions.starts()[index],
                end: block_starts
                    .get(number + 1)
                    .map_or(code.len(), |next| instructions.starts()[*next]),
                depth: (depths[index] != NOT_REACHED).then_some(depths[index] as usize),
            })
            .collect();
        let ways_in: Vec<usize> = (0..count)
            .filter(|index| is_a_way_in[*index])
            .map(|index| instructions.starts()[index])
            .collect();
        // a way in starts a block: the code is cut at each of them
        let blocks_of_ways_in = ways_in
            .iter()
            .map(|pc| {
                blocks
                    .binary_search_by_key(pc, |block| block.start)
                    .expect("a way in starts a block")
            })
            .collect();
        Ok(Self {
            blocks,
            ways_in,
            blocks_of_ways_in,
            instructions,
            depths,
        })
    }

    /// The blocks, in the order of the code.
    pub(crate) fn blocks(&self) -> &[Block] {
        &self.blocks
    }

    /// Where the instructions start at which the loop can enter the code, in the order of
    /// the code.
    pub(crate) fn ways_in(&self) -> &[usize] {
        &self.ways_in
    }

    /// The number of the block that the loop enters the code at for a frame that is at `pc`
    /// with an operand stack of `depth` slots. `None` if `pc` is no way in, and for a frame
    /// with another depth than the code goes by at that instruction.
    ///
    /// The loop asks at every call and at every return, so the answer is one search among the
    /// ways in, which are few.
    pub(crate) fn way_in_at(&self, pc: usize, depth: usize) -> Option<usize> {
        let way = self.ways_in.binary_search(&pc).ok()?;
        let number = self.blocks_of_ways_in[way];
        (self.blocks[number].depth == Some(depth)).then_some(number)
    }

    /// The number of the block that starts at `pc`, among the blocks in the order of the
    /// code. `None` if no block starts there, or the method does not get to it.
    pub(crate) fn number_of_block_at(&self, pc: usize) -> Option<usize> {
        let number = self
            .blocks
            .binary_search_by_key(&pc, |block| block.start)
            .ok()?;
        self.blocks[number].depth.map(|_| number)
    }

    /// How many slots the operand stack has when the method is about to run the instruction
    /// at `pc`. `None` if no instruction starts there, or the method does not get to it.
    ///
    /// Machine code for an instruction goes by it, to know the slot of each value.
    pub(crate) fn depth_at(&self, pc: usize) -> Option<usize> {
        let depth = *self.depths.get(self.instructions.index_of(pc)?)?;
        (depth != NOT_REACHED).then_some(depth as usize)
    }
}

/// Whether the instruction at `pc` is one of a subroutine: `jsr`, `jsr_w` or `ret`.
fn is_of_a_subroutine(code: &[u8], pc: usize) -> bool {
    match code[pc] {
        JSR | JSR_W | RET => true,
        WIDE => code.get(pc + 1) == Some(&RET),
        _ => false,
    }
}

/// Whether `op` calls a method: the frame of the method that is called is then on top, and the
/// loop comes back to the instruction after the call.
fn is_a_call(op: u8) -> bool {
    matches!(op, INVOKEVIRTUAL..=INVOKEDYNAMIC)
}

/// How many slots the instruction at `pc` takes off the operand stack, and how many it puts on
/// it. `None` if a constant of the instruction does not tell.
pub(super) fn moved(code: &[u8], pc: usize, constants: &impl Constants) -> Option<(usize, usize)> {
    let op = code[pc];
    let constant = || Some(u16::from(*code.get(pc + 1)?) << 8 | u16::from(*code.get(pc + 2)?));
    Some(match op {
        NOP | IINC | GOTO | GOTO_W | RETURN => (0, 0),
        ACONST_NULL..=ICONST_5 | FCONST_0..=FCONST_2 | BIPUSH | SIPUSH | LDC | LDC_W => (0, 1),
        LCONST_0 | LCONST_1 | DCONST_0 | DCONST_1 | LDC2_W => (0, 2),
        ILOAD | FLOAD | ALOAD | ILOAD_0..=ILOAD_3 | FLOAD_0..=FLOAD_3 | ALOAD_0..=ALOAD_3 => {
            (0, 1)
        }
        LLOAD | DLOAD | LLOAD_0..=LLOAD_3 | DLOAD_0..=DLOAD_3 => (0, 2),
        IALOAD | FALOAD | AALOAD | BALOAD | CALOAD | SALOAD => (2, 1),
        LALOAD | DALOAD => (2, 2),
        ISTORE
        | FSTORE
        | ASTORE
        | ISTORE_0..=ISTORE_3
        | FSTORE_0..=FSTORE_3
        | ASTORE_0..=ASTORE_3 => (1, 0),
        LSTORE | DSTORE | LSTORE_0..=LSTORE_3 | DSTORE_0..=DSTORE_3 => (2, 0),
        IASTORE | FASTORE | AASTORE | BASTORE | CASTORE | SASTORE => (3, 0),
        LASTORE | DASTORE => (4, 0),
        POP => (1, 0),
        POP2 => (2, 0),
        DUP => (1, 2),
        DUP_X1 => (2, 3),
        DUP_X2 => (3, 4),
        DUP2 => (2, 4),
        DUP2_X1 => (3, 5),
        DUP2_X2 => (4, 6),
        SWAP => (2, 2),
        IADD | FADD | ISUB | FSUB | IMUL | FMUL | IDIV | FDIV | IREM | FREM => (2, 1),
        LADD | DADD | LSUB | DSUB | LMUL | DMUL | LDIV | DDIV | LREM | DREM => (4, 2),
        INEG | FNEG => (1, 1),
        LNEG | DNEG => (2, 2),
        ISHL | ISHR | IUSHR | IAND | IOR | IXOR => (2, 1),
        LSHL | LSHR | LUSHR => (3, 2),
        LAND | LOR | LXOR => (4, 2),
        I2L | I2D | F2L | F2D => (1, 2),
        I2F | F2I | I2B | I2C | I2S => (1, 1),
        L2I | L2F | D2I | D2F => (2, 1),
        L2D | D2L => (2, 2),
        LCMP | DCMPL | DCMPG => (4, 1),
        FCMPL | FCMPG => (2, 1),
        IFEQ..=IFLE | IFNULL | IFNONNULL | TABLESWITCH | LOOKUPSWITCH => (1, 0),
        IF_ICMPEQ..=IF_ACMPNE => (2, 0),
        IRETURN | FRETURN | ARETURN | ATHROW | MONITORENTER | MONITOREXIT => (1, 0),
        LRETURN | DRETURN => (2, 0),
        GETSTATIC => (0, constants.field_slots(constant()?)?),
        PUTSTATIC => (constants.field_slots(constant()?)?, 0),
        GETFIELD => (1, constants.field_slots(constant()?)?),
        PUTFIELD => (1 + constants.field_slots(constant()?)?, 0),
        INVOKEVIRTUAL | INVOKESPECIAL | INVOKEINTERFACE => {
            let (arguments, result) = constants.call_slots(constant()?)?;
            (1 + arguments, result)
        }
        INVOKESTATIC => constants.call_slots(constant()?)?,
        INVOKEDYNAMIC => constants.dynamic_call_slots(constant()?)?,
        NEW => (0, 1),
        NEWARRAY | ANEWARRAY | ARRAYLENGTH | CHECKCAST | INSTANCEOF => (1, 1),
        MULTIANEWARRAY => (usize::from(*code.get(pc + 3)?), 1),
        WIDE => match *code.get(pc + 1)? {
            ILOAD | FLOAD | ALOAD => (0, 1),
            LLOAD | DLOAD => (0, 2),
            ISTORE | FSTORE | ASTORE => (1, 0),
            LSTORE | DSTORE => (2, 0),
            IINC => (0, 0),
            _ => return None,
        },
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Constants that tell the same of every index: a field of one slot, a call that takes
    /// `self.0` slots and gives `self.1`.
    struct Same(usize, usize);

    impl Constants for Same {
        fn field_slots(&self, _: u16) -> Option<usize> {
            Some(1)
        }

        fn call_slots(&self, _: u16) -> Option<(usize, usize)> {
            Some((self.0, self.1))
        }

        fn dynamic_call_slots(&self, _: u16) -> Option<(usize, usize)> {
            Some((self.0, self.1))
        }
    }

    /// Constants of which the index tells: a field of `index` slots, a call that takes the
    /// upper byte of the index and gives the lower one.
    struct ByIndex;

    impl Constants for ByIndex {
        fn field_slots(&self, index: u16) -> Option<usize> {
            (1..=2).contains(&index).then_some(usize::from(index))
        }

        fn call_slots(&self, index: u16) -> Option<(usize, usize)> {
            Some((usize::from(index >> 8), usize::from(index & 0xff)))
        }

        fn dynamic_call_slots(&self, index: u16) -> Option<(usize, usize)> {
            self.call_slots(index)
        }
    }

    fn blocks(code: &[u8], handlers: &[usize]) -> Blocks {
        Blocks::of(code, handlers, 8, &Same(1, 1)).unwrap()
    }

    fn starts(blocks: &Blocks) -> Vec<usize> {
        blocks.blocks().iter().map(|block| block.start).collect()
    }

    fn depths(blocks: &Blocks, code: &[u8]) -> Vec<Option<usize>> {
        let instructions = Instructions::of(code).unwrap();
        instructions
            .starts()
            .iter()
            .map(|pc| blocks.depth_at(*pc))
            .collect()
    }

    #[test]
    fn should_take_straight_code_for_one_block() {
        // iload_0, iload_1, iadd, ireturn
        let code = [ILOAD_0, ILOAD_1, IADD, IRETURN];
        let blocks = blocks(&code, &[]);
        assert_eq!(
            blocks.blocks(),
            [Block {
                start: 0,
                end: 4,
                depth: Some(0)
            }]
        );
        assert_eq!(blocks.ways_in(), [0]);
        assert_eq!(depths(&blocks, &code), [Some(0), Some(1), Some(2), Some(1)]);
        // no instruction starts past the end, and none inside an instruction
        assert_eq!(blocks.depth_at(4), None);
        let code = [BIPUSH, 7, IRETURN];
        assert_eq!(blocks_of(&code).depth_at(1), None);
    }

    fn blocks_of(code: &[u8]) -> Blocks {
        blocks(code, &[])
    }

    #[test]
    fn should_tell_the_number_of_a_block_and_whether_it_starts_at_a_way_in() {
        //  0 iload_0             ← the head of the loop
        //  1 ifle 10
        //  4 iinc 0 -1
        //  7 goto 0
        // 10 return
        // 11 return              no way leads here
        let code = [
            ILOAD_0, IFLE, 0, 9, IINC, 0, 0xff, GOTO, 0xff, 0xf9, RETURN, RETURN,
        ];
        let blocks = blocks_of(&code);
        assert_eq!(starts(&blocks), [0, 4, 10, 11]);
        // a block has its number by where it starts, in the order of the code
        assert_eq!(blocks.number_of_block_at(0), Some(0));
        assert_eq!(blocks.number_of_block_at(4), Some(1));
        assert_eq!(blocks.number_of_block_at(10), Some(2));
        // none starts in the middle of a block, in an instruction or past the end
        for pc in [1, 2, 5, 7, 12, 100] {
            assert_eq!(blocks.number_of_block_at(pc), None, "{pc}");
        }
        // and a block that the method does not get to has no code to go to
        assert_eq!(blocks.number_of_block_at(11), None);

        // the start of the method and the head of its loop are one instruction here
        assert_eq!(blocks.ways_in(), [0]);
        assert_eq!(blocks.way_in_at(0, 0), Some(0));
        for pc in [1, 4, 7, 10, 11, 12] {
            assert_eq!(blocks.way_in_at(pc, 0), None, "{pc}");
        }
    }

    #[test]
    fn should_find_the_block_of_a_way_in_for_a_frame_with_the_depth_of_the_code() {
        //  0 invokestatic #0x0001       ()I
        //  3 istore_0                   ← after the call, with its value on the operand stack
        //  4 iload_0
        //  5 ifle 8                     → 8
        //  8 return
        let code = [INVOKESTATIC, 0, 1, ISTORE_0, ILOAD_0, IFLE, 0, 3, RETURN];
        let blocks = Blocks::of(&code, &[], 8, &ByIndex).unwrap();
        assert_eq!(starts(&blocks), [0, 3, 8]);
        assert_eq!(blocks.ways_in(), [0, 3]);
        // the loop enters at the block that starts at the way in
        assert_eq!(blocks.way_in_at(0, 0), Some(0));
        assert_eq!(blocks.way_in_at(3, 1), Some(1));
        // a frame with another depth than the code goes by is not entered
        assert_eq!(blocks.way_in_at(0, 1), None);
        assert_eq!(blocks.way_in_at(3, 0), None);
        assert_eq!(blocks.way_in_at(3, 2), None);
        // and none is where a block starts that is no way in, or where no block starts
        for pc in [1, 4, 5, 8, 9, 100] {
            assert_eq!(blocks.way_in_at(pc, 0), None, "{pc}");
        }
    }

    #[test]
    fn should_take_no_return_and_no_athrow_for_a_way_in() {
        // a method that returns at once has no way in: its code would be entered to leave
        let returns_at_once = blocks_of(&[RETURN]);
        assert_eq!(starts(&returns_at_once), [0]);
        assert!(returns_at_once.ways_in().is_empty());
        assert_eq!(returns_at_once.way_in_at(0, 0), None);

        //  0 nop
        //  1 return
        //  2 athrow                     ← a handler that throws on what it caught
        let throws_on = blocks(&[NOP, RETURN, ATHROW], &[2]);
        assert_eq!(starts(&throws_on), [0, 2]);
        assert_eq!(throws_on.ways_in(), [0]);
        assert_eq!(throws_on.way_in_at(2, 1), None);

        //  0 invokestatic #0x0001       ()I
        //  3 ireturn                    ← after the call: the method hands on what it got
        let code = [INVOKESTATIC, 0, 1, IRETURN];
        let hands_on = Blocks::of(&code, &[], 8, &ByIndex).unwrap();
        // the code is cut after the call as after any other, and a branch could go there
        assert_eq!(starts(&hands_on), [0, 3]);
        assert_eq!(hands_on.number_of_block_at(3), Some(1));
        assert_eq!(hands_on.ways_in(), [0]);
        assert_eq!(hands_on.way_in_at(3, 1), None);

        // each kind of return, after a call that gives a value of its slots
        for (op, slots) in [
            (IRETURN, 1),
            (LRETURN, 2),
            (FRETURN, 1),
            (DRETURN, 2),
            (ARETURN, 1),
        ] {
            let code = [INVOKESTATIC, 0, slots, op];
            let blocks = Blocks::of(&code, &[], 8, &ByIndex).unwrap();
            assert_eq!(blocks.ways_in(), [0], "{op}");
        }
    }

    #[test]
    fn should_cut_the_code_at_a_branch_and_where_it_goes() {
        //  0 iload_0
        //  1 ifeq 8            → 8
        //  4 iconst_1
        //  5 goto 9            → 9
        //  8 iconst_2
        //  9 ireturn
        let code = [ILOAD_0, IFEQ, 0, 7, ICONST_1, GOTO, 0, 4, ICONST_2, IRETURN];
        let blocks = blocks_of(&code);
        assert_eq!(starts(&blocks), [0, 4, 8, 9]);
        assert_eq!(
            blocks.blocks()[1],
            Block {
                start: 4,
                end: 8,
                depth: Some(0)
            }
        );
        // the value of the expression is on the operand stack where the two ways meet
        assert_eq!(blocks.blocks()[3].depth, Some(1));
        // no way in but the first instruction: nothing goes back, and nothing is called
        assert_eq!(blocks.ways_in(), [0]);
        assert_eq!(
            depths(&blocks, &code),
            [Some(0), Some(1), Some(0), Some(1), Some(0), Some(1)]
        );
    }

    #[test]
    fn should_have_no_depth_for_code_that_no_way_leads_to() {
        //  0 goto 4            → 4
        //  3 nop               nothing gets here
        //  4 return
        let code = [GOTO, 0, 4, NOP, RETURN];
        let blocks = blocks_of(&code);
        assert_eq!(
            blocks.blocks(),
            [
                Block {
                    start: 0,
                    end: 3,
                    depth: Some(0)
                },
                Block {
                    start: 3,
                    end: 4,
                    depth: None
                },
                Block {
                    start: 4,
                    end: 5,
                    depth: Some(0)
                },
            ]
        );
        assert_eq!(blocks.depth_at(3), None);
    }

    #[test]
    fn should_take_the_head_of_a_loop_for_a_way_in() {
        //  0 iconst_0
        //  1 istore_1
        //  2 iload_1           ← the head of the loop
        //  3 iload_0
        //  4 if_icmpge 13      → 13
        //  7 iinc 1 1
        // 10 goto 2            → 2, back
        // 13 return
        let code = [
            ICONST_0, ISTORE_1, ILOAD_1, ILOAD_0, IF_ICMPGE, 0, 9, IINC, 1, 1, GOTO, 0xff, 0xf8,
            RETURN,
        ];
        let blocks = blocks_of(&code);
        assert_eq!(starts(&blocks), [0, 2, 7, 13]);
        assert_eq!(blocks.ways_in(), [0, 2]);
        assert_eq!(blocks.depth_at(2), Some(0));
        assert_eq!(blocks.depth_at(4), Some(2));
        assert_eq!(blocks.depth_at(13), Some(0));
    }

    #[test]
    fn should_take_a_branch_to_itself_for_a_loop() {
        // 0 goto 0
        let code = [GOTO, 0, 0];
        let blocks = blocks_of(&code);
        assert_eq!(starts(&blocks), [0]);
        assert_eq!(blocks.ways_in(), [0]);
    }

    #[test]
    fn should_cut_the_code_at_every_case_of_a_switch() {
        //  0 iload_0
        //  1 tableswitch, default 28, low 1, high 2: 24, 26   (operands from 4 to 24)
        // 24 iconst_1
        // 25 ireturn
        // 26 iconst_2
        // 27 ireturn
        // 28 iconst_0
        // 29 ireturn
        let mut code = vec![ILOAD_0, TABLESWITCH, 0, 0];
        for number in [27, 1, 2, 23, 25] {
            code.extend_from_slice(&i32::to_be_bytes(number));
        }
        code.extend_from_slice(&[ICONST_1, IRETURN, ICONST_2, IRETURN, ICONST_0, IRETURN]);
        let blocks = blocks_of(&code);
        assert_eq!(starts(&blocks), [0, 24, 26, 28]);
        assert_eq!(blocks.ways_in(), [0]);
        for case in [24, 26, 28] {
            assert_eq!(blocks.depth_at(case), Some(0));
            assert_eq!(blocks.depth_at(case + 1), Some(1));
        }

        //  0 iload_0
        //  1 lookupswitch, default 21, 1 pair: 7 → 20   (operands from 4)
        // 20 return   21 return
        let mut code = vec![ILOAD_0, LOOKUPSWITCH, 0, 0];
        for number in [20, 1, 7, 19] {
            code.extend_from_slice(&i32::to_be_bytes(number));
        }
        code.extend_from_slice(&[RETURN, RETURN]);
        let blocks = blocks_of(&code);
        assert_eq!(starts(&blocks), [0, 20, 21]);
        assert_eq!(blocks.depth_at(20), Some(0));
        assert_eq!(blocks.depth_at(21), Some(0));
    }

    #[test]
    fn should_take_a_handler_for_a_way_in_with_the_exception_on_its_stack() {
        //  0 aload_0
        //  1 invokevirtual #7     (one argument slot, one of result)
        //  4 pop
        //  5 return
        //  6 astore_1            ← the handler
        //  7 return
        let code = [ALOAD_0, INVOKEVIRTUAL, 0, 7, POP, RETURN, ASTORE_1, RETURN];
        let blocks = Blocks::of(&code, &[6], 8, &Same(0, 1)).unwrap();
        // after the call, after the return, and at the handler
        assert_eq!(starts(&blocks), [0, 4, 6]);
        assert_eq!(blocks.ways_in(), [0, 4, 6]);
        assert_eq!(blocks.depth_at(4), Some(1));
        assert_eq!(blocks.depth_at(6), Some(1));
        assert_eq!(blocks.depth_at(7), Some(0));
    }

    #[test]
    fn should_take_the_instruction_after_each_call_for_a_way_in() {
        //  0 invokestatic #0x0001       ()I
        //  3 invokestatic #0x0102       (I)J
        //  6 invokedynamic #0x0200 0 0  (J)V
        // 11 aconst_null
        // 12 invokeinterface #0x0001 1 0   ()I on the object
        // 17 ireturn                    after a call as well, and no way in: it only leaves
        let code = [
            INVOKESTATIC,
            0,
            1,
            INVOKESTATIC,
            1,
            2,
            INVOKEDYNAMIC,
            2,
            0,
            0,
            0,
            ACONST_NULL,
            INVOKEINTERFACE,
            0,
            1,
            1,
            0,
            IRETURN,
        ];
        let blocks = Blocks::of(&code, &[], 8, &ByIndex).unwrap();
        assert_eq!(starts(&blocks), [0, 3, 6, 11, 17]);
        assert_eq!(blocks.ways_in(), [0, 3, 6, 11]);
        assert_eq!(
            depths(&blocks, &code),
            [Some(0), Some(1), Some(2), Some(0), Some(1), Some(1)]
        );
    }

    #[test]
    fn should_count_the_slots_that_an_instruction_moves() {
        let moved = |code: &[u8]| moved(code, 0, &ByIndex);
        // a long and a double take two slots, anything else one
        assert_eq!(moved(&[LCONST_0]), Some((0, 2)));
        assert_eq!(moved(&[DLOAD_2]), Some((0, 2)));
        assert_eq!(moved(&[LADD]), Some((4, 2)));
        assert_eq!(moved(&[LSHL]), Some((3, 2)));
        assert_eq!(moved(&[LCMP]), Some((4, 1)));
        assert_eq!(moved(&[DASTORE]), Some((4, 0)));
        assert_eq!(moved(&[DUP2_X2]), Some((4, 6)));
        assert_eq!(moved(&[I2L]), Some((1, 2)));
        assert_eq!(moved(&[D2F]), Some((2, 1)));
        assert_eq!(moved(&[LRETURN]), Some((2, 0)));
        assert_eq!(moved(&[LDC2_W, 0, 9]), Some((0, 2)));
        assert_eq!(moved(&[LDC, 9]), Some((0, 1)));
        // by the constant: a field of one slot and of two, calls with and without an object
        assert_eq!(moved(&[GETSTATIC, 0, 2]), Some((0, 2)));
        assert_eq!(moved(&[PUTSTATIC, 0, 1]), Some((1, 0)));
        assert_eq!(moved(&[GETFIELD, 0, 2]), Some((1, 2)));
        assert_eq!(moved(&[PUTFIELD, 0, 2]), Some((3, 0)));
        assert_eq!(moved(&[INVOKESTATIC, 3, 2]), Some((3, 2)));
        assert_eq!(moved(&[INVOKEVIRTUAL, 3, 0]), Some((4, 0)));
        assert_eq!(moved(&[INVOKESPECIAL, 0, 0]), Some((1, 0)));
        assert_eq!(moved(&[INVOKEINTERFACE, 2, 1, 3, 0]), Some((3, 1)));
        assert_eq!(moved(&[INVOKEDYNAMIC, 2, 1, 0, 0]), Some((2, 1)));
        // by its own operand
        assert_eq!(moved(&[MULTIANEWARRAY, 0, 9, 3]), Some((3, 1)));
        assert_eq!(moved(&[WIDE, LLOAD, 1, 0]), Some((0, 2)));
        assert_eq!(moved(&[WIDE, ASTORE, 1, 0]), Some((1, 0)));
        assert_eq!(moved(&[WIDE, IINC, 1, 0, 0, 1]), Some((0, 0)));
        // a constant that tells nothing, and an instruction that there is none of
        assert_eq!(moved(&[GETFIELD, 0, 9]), None);
        assert_eq!(moved(&[0xfe]), None);
        assert_eq!(moved(&[JSR, 0, 3]), None);
    }

    #[test]
    fn should_know_the_slots_of_every_instruction_but_those_of_a_subroutine() {
        for op in NOP..=JSR_W {
            let code = [op, 0, 1, 1, 0, 0];
            let known = moved(&code, 0, &Same(1, 1)).is_some();
            let of_a_subroutine = matches!(op, JSR | JSR_W | RET);
            assert_eq!(known, !of_a_subroutine && op != WIDE, "{op}");
        }
    }

    #[test]
    fn should_refuse_a_method_with_a_subroutine() {
        // 0 jsr 4   3 return   4 astore_1   5 ret 1
        let code = [JSR, 0, 4, RETURN, ASTORE_1, RET, 1];
        assert_eq!(
            Blocks::of(&code, &[], 8, &Same(1, 1)).unwrap_err(),
            Refused::Subroutine(0)
        );
        let code = [RETURN, WIDE, RET, 0, 1];
        assert_eq!(
            Blocks::of(&code, &[], 8, &Same(1, 1)).unwrap_err(),
            Refused::Subroutine(1)
        );
        let code = [NOP, JSR_W, 0, 0, 0, 5, RETURN];
        assert_eq!(
            Blocks::of(&code, &[], 8, &Same(1, 1)).unwrap_err(),
            Refused::Subroutine(1)
        );
    }

    #[test]
    fn should_refuse_a_method_where_two_ways_disagree_on_the_depth() {
        //  0 iload_0
        //  1 ifeq 5            → 5, with nothing on the stack
        //  4 iconst_1          and on to 5, with one slot
        //  5 return
        let code = [ILOAD_0, IFEQ, 0, 4, ICONST_1, RETURN];
        let refused = Blocks::of(&code, &[], 8, &Same(1, 1)).unwrap_err();
        assert!(
            matches!(
                refused,
                Refused::DepthsDisagree(5, 0, 1) | Refused::DepthsDisagree(5, 1, 0)
            ),
            "{refused:?}"
        );
        assert!(refused.to_string().contains("at 5"));

        // a handler that code gets to with nothing on its stack
        //  0 nop   1 return
        let code = [NOP, RETURN];
        assert_eq!(
            Blocks::of(&code, &[1], 8, &Same(1, 1)).unwrap_err(),
            Refused::DepthsDisagree(1, 1, 0)
        );
    }

    #[test]
    fn should_refuse_code_that_takes_more_than_the_stack_has_or_puts_too_much_on_it() {
        let code = [POP, RETURN];
        assert_eq!(
            Blocks::of(&code, &[], 8, &Same(1, 1)).unwrap_err(),
            Refused::StackUnderflow(0)
        );
        let code = [ICONST_0, IADD, RETURN];
        assert_eq!(
            Blocks::of(&code, &[], 8, &Same(1, 1)).unwrap_err(),
            Refused::StackUnderflow(1)
        );
        let code = [ICONST_0, ICONST_0, ICONST_0, RETURN];
        assert_eq!(
            Blocks::of(&code, &[], 2, &Same(1, 1)).unwrap_err(),
            Refused::StackOverflow(2)
        );
        assert!(Blocks::of(&code, &[], 3, &Same(1, 1)).is_ok());
    }

    #[test]
    fn should_refuse_code_that_cannot_be_followed() {
        // cut short
        let code = [ILOAD_0, SIPUSH, 0];
        assert!(matches!(
            Blocks::of(&code, &[], 8, &Same(1, 1)).unwrap_err(),
            Refused::NotFollowed(_)
        ));
        // a branch into an instruction, and one past the end
        let code = [GOTO, 0, 4, SIPUSH, 0, 0, RETURN];
        assert_eq!(
            Blocks::of(&code, &[], 8, &Same(1, 1)).unwrap_err(),
            Refused::NotFollowed(0)
        );
        let code = [GOTO, 0, 9, RETURN];
        assert_eq!(
            Blocks::of(&code, &[], 8, &Same(1, 1)).unwrap_err(),
            Refused::NotFollowed(0)
        );
        // a handler where no instruction starts
        let code = [SIPUSH, 0, 0, RETURN];
        assert_eq!(
            Blocks::of(&code, &[1], 8, &Same(1, 1)).unwrap_err(),
            Refused::NotFollowed(1)
        );
        // a constant that does not tell
        let code = [GETSTATIC, 0, 9, RETURN];
        assert_eq!(
            Blocks::of(&code, &[], 8, &ByIndex).unwrap_err(),
            Refused::NoConstant(0)
        );
        // code that runs off its end
        let code = [ICONST_0];
        assert_eq!(
            Blocks::of(&code, &[], 8, &Same(1, 1)).unwrap_err(),
            Refused::NotFollowed(0)
        );
    }

    #[test]
    fn should_have_no_block_for_no_code() {
        let blocks = blocks_of(&[]);
        assert!(blocks.blocks().is_empty());
        assert!(blocks.ways_in().is_empty());
        assert_eq!(blocks.depth_at(0), None);
    }
}
