//! What the code has in registers beside the operand stack that is not in the frame: copies of
//! slots of the frame, and where the objects are that it has been to.
//!
//! The same object is asked for again and again: a method that reads three fields of `this` has the
//! reference on its operand stack three times. The way from a reference to its object is some
//! twenty machine instructions, with the checks that the object is there and has the field. So
//! the code goes it once:
//!
//! - **A slot of the frame** that was read or written stays in its register, beside the frame.
//!   Nobody but the code writes a local, so the copy of a local is good until the code writes the
//!   local. The next read gives the same value of the code generator.
//! - **An object** is known by that value, the reference: where it is, what describes it, and how
//!   many words it has at the least. An object never moves, and is not freed while a frame has a
//!   reference to it. The code has a reference only from the frame, so the object is there for as
//!   long as the code can ask.
//! - **The object of the method**, `this`, is found where the code is entered, if the method never
//!   writes its first local. It is not null, and it has the fields of the class of the method.
//!
//! What the code knows holds where it is written and where the code goes on from there. Where
//! two ways meet, the code has what it knew before they parted ([`Code::known`] is kept and put
//! back), and where a block of the method starts, what it knew where it was entered.

use super::{Code, Held};
use crate::vm::commons::tables::HashMap;
use crate::vm::stack::slot::Slot;
use cranelift_codegen::ir::{types, InstBuilder, Value};

/// What the code knows where it is written.
#[derive(Clone, Default)]
pub(super) struct Known {
    /// What slots of the frame hold, each in a register too: by the slot.
    copies: HashMap<usize, Held>,
    /// The value of a slot that the code has whole, 32 bits, by the 64 bits of the slot.
    values: HashMap<Value, Value>,
    /// What the slot of a reference has: where its object is, or null if it is null.
    read: HashMap<Value, Value>,
    /// Where the object of a reference is that is not null.
    objects: HashMap<Value, Value>,
    /// What describes an object, by where the object is.
    described: HashMap<Value, Value>,
    /// How many words an object has at the least, by its reference: it is an instance then, and
    /// the reference is not null.
    words: HashMap<Value, usize>,
}

impl Known {
    /// What the frame has in the slot `slot`, if a register has it too.
    pub(super) fn copy(&self, slot: usize) -> Option<Held> {
        self.copies.get(&slot).copied()
    }

    /// Notes that the slot `slot` of the frame holds `held`, which is in a register.
    pub(super) fn note_a_copy(&mut self, slot: usize, held: Held) {
        self.copies.insert(slot, held);
    }

    /// Forgets the slot `slot` of the frame: it is to hold something else.
    pub(super) fn forget_the_slot(&mut self, slot: usize) {
        self.copies.remove(&slot);
    }

    /// Forgets the slots of the frame from `first` on.
    pub(super) fn forget_from(&mut self, first: usize) {
        self.copies.retain(|slot, _| *slot < first);
    }

    pub(super) fn value_of_the_whole(&self, whole: Value) -> Option<Value> {
        self.values.get(&whole).copied()
    }

    pub(super) fn note_the_value(&mut self, whole: Value, value: Value) {
        self.values.insert(whole, value);
    }

    /// Notes that `reference` is that of an instance with `words` words at the least.
    pub(super) fn note_an_instance(&mut self, reference: Value, words: usize) {
        let known = self.words.entry(reference).or_default();
        *known = words.max(*known);
    }

    /// How many words the object of `reference` has at the least, if it is known as an instance.
    pub(super) fn words(&self, reference: Value) -> Option<usize> {
        self.words.get(&reference).copied()
    }

    pub(super) fn read(&self, reference: Value) -> Option<Value> {
        self.read.get(&reference).copied()
    }

    pub(super) fn note_what_was_read(&mut self, reference: Value, object: Value) {
        self.read.insert(reference, object);
    }

    pub(super) fn object(&self, reference: Value) -> Option<Value> {
        self.objects.get(&reference).copied()
    }

    pub(super) fn note_the_object(&mut self, reference: Value, object: Value) {
        self.objects.insert(reference, object);
    }
}

impl Code<'_, '_> {
    /// Finds the object of the method where the code is entered, for all that is written after it:
    /// it is in the first local, which the method never writes, and has `words` words at the
    /// least.
    pub(super) fn find_this(&mut self, words: usize) {
        self.slot(0);
        let reference = self.value_of(0);
        self.known.note_an_instance(reference, words);
        self.object_at(reference, &mut None, 0, 0);
    }

    /// Notes that the instruction that is written left a reference to a new instance with `words`
    /// words in the slot `slot` of the frame.
    pub(super) fn note_a_new_instance(&mut self, slot: usize, words: usize) {
        self.known.forget_the_slot(slot);
        let value = self.value_of(slot);
        let tag = Slot::TAG_OF_A_REFERENCE;
        self.known.note_a_copy(slot, Held::Tagged { tag, value });
        self.known.note_an_instance(value, words);
    }

    /// What describes the object at `object`: 64 bits, the first of the object. It never changes.
    pub(super) fn what_describes(&mut self, object: Value) -> Value {
        if let Some(described_by) = self.known.described.get(&object) {
            return *described_by;
        }
        let described_by = self
            .builder
            .ins()
            .load(types::I64, Self::flags(), object, 0);
        self.known.described.insert(object, described_by);
        described_by
    }

    /// What describes the instance that `reference` refers to. The code leaves at the instruction
    /// at `pc`, with an operand stack of `depth` slots, where there is no instance: the reference
    /// is null, or that of an array.
    pub(super) fn instance_of(&mut self, reference: Value, pc: usize, depth: usize) -> Value {
        let mut leaving = None;
        let object = self.object_at(reference, &mut leaving, pc, depth);
        let described_by = self.what_describes(object);
        if self.known.words(reference).is_none() {
            let instance = self.to_an_object.kind_of_an_instance;
            let is_no_instance = self.is_not_of_the_kind(described_by, instance);
            self.leave_by(&mut leaving, is_no_instance, pc, depth);
            self.known.note_an_instance(reference, 0);
        }
        described_by
    }

    /// Has the code know what it knew before a call, after which it goes on, whichever way the call
    /// was made: the operand stack is another.
    pub(super) fn goes_on_after_a_call(&mut self, before: Known) {
        self.known = before;
        self.forget_the_stack();
    }

    /// Forgets what registers have of the operand stack in the frame: a function of the VM may
    /// have written it.
    pub(super) fn forget_the_stack(&mut self) {
        let first = self.slots.of_the_frame(0);
        self.known.forget_from(first);
    }
}
