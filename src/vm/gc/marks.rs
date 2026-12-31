//! The marking of a collection: which objects can be reached from the roots.
//!
//! The marks are a bit for every reference. Who finds an object sets its bit, and has the object to
//! go on from: to read its references, and to mark what they refer to. On a heap with many
//! objects some threads of the VM's own do this together ([`Marks::follow`]), as nothing else runs
//! in the pause. Each has a list of the objects that it is to go on from. One that has none left
//! takes some from a pool, which the others give to while somebody waits there. All are done when
//! all of them wait.
//!
//! A bit is set in one step, so one of the threads that find an object at the same time has it,
//! and no object is gone on from twice. What the threads find is the same whichever finds what.

use super::references::{self, Referent, ReferentField, SoftReferences, Strength};
use crate::vm::commons::together::together;
use crate::vm::error::{Error, Result};
use crate::vm::heap::heap::HEAP;
use crate::vm::heap::java_instance::{HeapValue, JavaInstance};
use parking_lot::{Condvar, Mutex};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::OnceLock;

/// Where a reference the collector follows comes from: for what to say of one that leads nowhere.
#[derive(Clone, Copy)]
pub(super) enum Origin {
    /// A root, of the kind named.
    Root(&'static str),
    /// A field or an element of the object referred to.
    Object(i32),
}

/// An object that was found, whose references are to be followed, with where the reference to it
/// came from.
type Found = (i32, Origin);

/// What the collector has to know of the instances of a class to follow their references. A
/// class has its fields for good, so this is found out once, and kept with the layout of the class.
#[derive(Debug)]
pub(crate) struct Traced {
    /// The words that hold a reference ([`JavaInstance::reference_words`]), but for the referent
    /// of a reference object.
    fields: Box<[usize]>,
    /// For a class of reference objects, how they hold their referents and where the field is
    /// ([`references::referent_field`]).
    referent: Option<ReferentField>,
}

impl Traced {
    /// That of the class `instance` is one of.
    fn of(instance: &JavaInstance) -> Self {
        let mut fields = instance.reference_words().to_vec();
        let referent = references::referent_field(instance);
        if let Some(ReferentField { place, .. }) = referent {
            fields.retain(|field| *field != place);
        }
        Self {
            fields: fields.into(),
            referent,
        }
    }
}

/// The objects found so far, and the ones whose own references are yet to be followed.
pub(super) struct Marks {
    /// A bit for every reference given out so far, set for the objects found.
    found: Box<[AtomicU64]>,
    /// The objects found whose references are yet to be followed.
    pending: Vec<Found>,
    /// What this collection makes of soft references.
    soft: SoftReferences,
    /// Whether the referents of reference objects are set aside as they are found. They are not
    /// once the collector goes on from the objects to be finalized: a reference object that
    /// only such an object refers to holds its referent like any object holds a field.
    setting_aside: bool,
    /// The reference objects found whose referents were set aside.
    aside: Aside,
}

/// The reference objects whose referents were set aside instead of followed, each with its
/// referent.
#[derive(Default)]
struct Aside {
    /// The weak ones, and the soft ones if soft references do not keep their referents.
    weak: Vec<(i32, i32)>,
    /// The references of objects with a finalizer that were not handed over yet.
    to_finalize: Vec<(i32, i32)>,
    phantom: Vec<(i32, i32)>,
    /// How many soft references were found whose referents were followed.
    soft_kept: usize,
}

impl Aside {
    /// Adds what another thread set aside.
    fn add(&mut self, other: Aside) {
        self.weak.extend(other.weak);
        self.to_finalize.extend(other.to_finalize);
        self.phantom.extend(other.phantom);
        self.soft_kept += other.soft_kept;
    }

    /// Puts each list in the order of the references: which thread found what is chance, and the
    /// program can see in which order its references are cleared.
    fn sort(&mut self) {
        for list in [&mut self.weak, &mut self.to_finalize, &mut self.phantom] {
            list.sort_unstable();
        }
    }
}

/// The place of the bit of `reference` in `found`, if it is one that was ever given out.
fn bit(found: &[AtomicU64], reference: i32) -> Option<(&AtomicU64, u64)> {
    let index = usize::try_from(reference).ok()?;
    Some((found.get(index / 64)?, 1 << (index % 64)))
}

/// Marks the object `reference` refers to as found, and puts it on `pending` if this found it, with
/// `origin`. Null refers to none.
fn reach(found: &[AtomicU64], pending: &mut Vec<Found>, reference: i32, origin: Origin) {
    if reference == 0 {
        return;
    }
    if let Some((word, bit)) = bit(found, reference) {
        let is_marked = |word: u64| word & bit != 0;
        if is_marked(word.load(Ordering::Relaxed))
            || is_marked(word.fetch_or(bit, Ordering::Relaxed))
        {
            return;
        }
    }
    // one that was never given out goes on the list too, to be reported with the rest
    pending.push((reference, origin));
}

impl Marks {
    /// For a heap whose references are all below `next_reference`, and a collection that makes
    /// of soft references what `soft` says.
    pub(super) fn new(next_reference: i32, soft: SoftReferences) -> Self {
        let words = next_reference.max(0) as usize / 64 + 1;
        Self {
            found: (0..words).map(|_| AtomicU64::new(0)).collect(),
            pending: Vec::new(),
            soft,
            setting_aside: true,
            aside: Aside::default(),
        }
    }

    /// Whether the object `reference` refers to was found.
    pub(super) fn has(&self, reference: i32) -> bool {
        bit(&self.found, reference)
            .is_some_and(|(word, bit)| word.load(Ordering::Relaxed) & bit != 0)
    }

    /// Marks the object `reference` refers to as found, by way of `origin`. Null refers to none.
    pub(super) fn reach(&mut self, reference: i32, origin: Origin) {
        reach(&self.found, &mut self.pending, reference, origin);
    }

    /// How many soft references were found whose referents were followed.
    pub(super) fn soft_kept(&self) -> usize {
        self.aside.soft_kept
    }

    /// Follows the references of every object found, and of those found on the way, until there
    /// is none left, with `threads` threads at the most. Returns what all the objects found take of
    /// the heap together, in bytes.
    ///
    /// The referent of a reference object is not followed but set aside, unless the reference is
    /// a soft one and soft references keep their referents.
    pub(super) fn follow(&mut self, threads: usize) -> Result<u64> {
        let pending = std::mem::take(&mut self.pending);
        // few objects to start from are few to find, as a rule: what is found from the objects to
        // be finalized
        let threads = if pending.len() < GIVEN { 1 } else { threads };
        let pool = Pool::of(pending);
        let marks = &*self;
        let follow = || {
            pool.joins();
            let mut follower = Follower::of(marks);
            follower.run(&pool);
            (follower.size, follower.aside, follower.failed)
        };
        let followers = together(threads, follow);
        let mut size = 0;
        for (its_size, aside, failed) in followers {
            if let Some(error) = failed {
                return Err(error);
            }
            size += its_size;
            self.aside.add(aside);
        }
        self.aside.sort();
        Ok(size)
    }

    /// The weak references whose referents are garbage, with everything followed: see
    /// [`garbage_of`](Self::garbage_of).
    pub(super) fn garbage_of_weak(&self) -> Vec<i32> {
        self.garbage_of(&self.aside.weak)
    }

    /// The same for the phantom references.
    pub(super) fn garbage_of_phantom(&self) -> Vec<i32> {
        self.garbage_of(&self.aside.phantom)
    }

    /// Those of the reference objects `set_aside`, each with its referent, whose referents were
    /// not found any other way: with everything followed, those referents are garbage.
    fn garbage_of(&self, set_aside: &[(i32, i32)]) -> Vec<i32> {
        set_aside
            .iter()
            .filter(|(_, referent)| !self.has(*referent))
            .map(|(reference, _)| *reference)
            .collect()
    }

    /// Finds the objects with a finalizer that nothing but their final references refer to, and
    /// marks them as found after all, for [`follow`](Self::follow) to go on from: they stay on
    /// the heap until they are finalized, with what they refer to. Returns their final
    /// references.
    ///
    /// Which objects those are is settled before any of them is gone on from. Of two that refer
    /// to each other, both are to be finalized.
    pub(super) fn keep_for_finalization(&mut self) -> Vec<i32> {
        let to_finalize = std::mem::take(&mut self.aside.to_finalize);
        let garbage: Vec<(i32, i32)> = to_finalize
            .into_iter()
            .filter(|(_, referent)| !self.has(*referent))
            .collect();
        self.setting_aside = false;
        for &(reference, referent) in &garbage {
            self.reach(referent, Origin::Object(reference));
        }
        garbage
            .into_iter()
            .map(|(reference, _)| reference)
            .collect()
    }
}

/// How many objects a thread gives to the pool at a time, and has to have twice of to give any.
const GIVEN: usize = 256;

/// The objects that are to be gone on from by whoever has none left.
struct Pool {
    state: Mutex<OfThePool>,
    /// Signalled when the pool gets objects, and when all are done.
    changed: Condvar,
    /// How many threads wait for objects, for the others to look at with no lock.
    waiting: AtomicUsize,
}

struct OfThePool {
    pieces: Vec<Vec<Found>>,
    /// How many threads work, those that wait among them.
    threads: usize,
    done: bool,
}

impl Pool {
    /// A pool of the objects `pending`.
    fn of(pending: Vec<Found>) -> Self {
        Self {
            state: Mutex::new(OfThePool {
                pieces: pending.chunks(GIVEN).map(<[Found]>::to_vec).collect(),
                threads: 0,
                done: false,
            }),
            changed: Condvar::new(),
            waiting: AtomicUsize::new(0),
        }
    }

    /// One more thread works. If all who came before it are done by then, there is nothing left for
    /// it.
    fn joins(&self) {
        self.state.lock().threads += 1;
    }

    fn ends_if_all_wait(&self, state: &mut OfThePool) {
        if self.waiting.load(Ordering::Relaxed) == state.threads && state.pieces.is_empty() {
            state.done = true;
            self.changed.notify_all();
        }
    }

    /// Gives a part of `pending` to a thread that waits, if one does and there is enough of it.
    fn give(&self, pending: &mut Vec<Found>) {
        if pending.len() < 2 * GIVEN || self.waiting.load(Ordering::Relaxed) == 0 {
            return;
        }
        // the first ones were found first, and have the most behind them
        let given: Vec<Found> = pending.drain(..GIVEN).collect();
        self.state.lock().pieces.push(given);
        self.changed.notify_one();
    }

    /// Takes objects out of the pool, and waits for some if there are none. `None` when nobody has
    /// any left.
    fn take(&self) -> Option<Vec<Found>> {
        let mut state = self.state.lock();
        if let Some(piece) = state.pieces.pop() {
            return Some(piece);
        }
        self.waiting.fetch_add(1, Ordering::Relaxed);
        self.ends_if_all_wait(&mut state);
        let taken = loop {
            if state.done {
                break None;
            }
            if let Some(piece) = state.pieces.pop() {
                break Some(piece);
            }
            self.changed.wait(&mut state);
        };
        if taken.is_some() {
            self.waiting.fetch_sub(1, Ordering::Relaxed);
        }
        taken
    }
}

/// One of the threads that follow references, with what it found.
struct Follower<'a> {
    marks: &'a Marks,
    pending: Vec<Found>,
    aside: Aside,
    /// What the objects that it went on from take of the heap, in bytes.
    size: u64,
    /// The error of the first reference that it found to lead to no object.
    failed: Option<Error>,
}

impl<'a> Follower<'a> {
    fn of(marks: &'a Marks) -> Self {
        Self {
            marks,
            pending: Vec::new(),
            aside: Aside::default(),
            size: 0,
            failed: None,
        }
    }

    /// Goes on from objects until no thread has any.
    fn run(&mut self, pool: &Pool) {
        let mut references = Vec::new();
        while let Some(mut taken) = pool.take() {
            self.pending.append(&mut taken);
            while let Some((reference, origin)) = self.pending.pop() {
                if let Err(error) = self.go_on_from(reference, origin, &mut references) {
                    // that is a fault of the VM, and the collection fails: what there is to
                    // find besides is found all the same, for the others to come to an end
                    self.failed.get_or_insert(error);
                }
                pool.give(&mut self.pending);
            }
        }
    }

    /// Marks what the object `reference` refers to, by way of `references`, a list for that alone.
    fn go_on_from(
        &mut self,
        reference: i32,
        origin: Origin,
        references: &mut Vec<i32>,
    ) -> Result<()> {
        references.clear();
        let size = &mut self.size;
        let referent = HEAP
            .inspect(reference, |object| {
                *size += object.size();
                references_of(object, references)
            })
            .ok_or_else(|| dangling(reference, origin))??;
        for &found in &*references {
            self.reach(found, reference);
        }
        let Some(Referent { strength, object }) = referent.filter(|referent| referent.object != 0)
        else {
            return Ok(()); // no reference object, or cleared, or made of nothing
        };
        let set_aside = match strength {
            _ if !self.marks.setting_aside => {
                self.reach(object, reference);
                return Ok(());
            }
            Strength::Soft if self.marks.soft == SoftReferences::Kept => {
                self.aside.soft_kept += 1;
                self.reach(object, reference);
                return Ok(());
            }
            Strength::Soft | Strength::Weak => &mut self.aside.weak,
            Strength::Final => &mut self.aside.to_finalize,
            Strength::Phantom => &mut self.aside.phantom,
        };
        set_aside.push((reference, object));
        Ok(())
    }

    fn reach(&mut self, reference: i32, by: i32) {
        reach(
            &self.marks.found,
            &mut self.pending,
            reference,
            Origin::Object(by),
        );
    }
}

/// Adds to `found` every reference `object` holds for the collector to follow, null ones included
/// as zero. The referent of a reference object is not among them: it is returned.
fn references_of(object: HeapValue<'_>, found: &mut Vec<i32>) -> Result<Option<Referent>> {
    match object {
        HeapValue::Arr(array) => {
            found.extend(array.references());
            Ok(None)
        }
        HeapValue::Object(instance) => {
            let traced: &OnceLock<Traced> = instance.traced();
            references_by(instance, traced.get_or_init(|| Traced::of(instance)), found)
        }
    }
}

/// [`references_of`] for an instance of a class of which `traced` tells.
fn references_by(
    instance: &JavaInstance,
    traced: &Traced,
    found: &mut Vec<i32>,
) -> Result<Option<Referent>> {
    instance.references(&traced.fields, found)?;
    let Some(field) = traced.referent else {
        return Ok(None);
    };
    let object = instance.reference_at(field.place)?;
    // A final reference that was handed over holds its object like any field does, until
    // the object is finalized and the reference cleared.
    if field.strength == Strength::Final && instance.reference_at(field.next)? != 0 {
        found.push(object);
        return Ok(None);
    }
    Ok(Some(Referent {
        strength: field.strength,
        object,
    }))
}

/// The error of a reference that leads to no object.
fn dangling(reference: i32, origin: Origin) -> Error {
    let holder = match origin {
        Origin::Root(kind) => format!("a root ({kind})"),
        Origin::Object(holder) => match HEAP.get_instance_name(holder) {
            Ok(class_name) => format!("the object {holder}, a {class_name},"),
            Err(_) => format!("the object {holder}"),
        },
    };
    Error::new_execution(&format!(
        "garbage collection: {holder} refers to {reference}, which is no object on the heap"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_mark_each_object_once() {
        let mut marks = Marks::new(200, SoftReferences::Kept);
        assert!(!marks.has(7));

        marks.reach(7, Origin::Root("test"));
        marks.reach(7, Origin::Object(1));
        marks.reach(130, Origin::Object(7));

        assert!(marks.has(7));
        assert!(marks.has(130));
        assert!(!marks.has(8));
        assert_eq!(marks.pending.len(), 2);
    }

    #[test]
    fn should_mark_no_object_for_null() {
        let mut marks = Marks::new(200, SoftReferences::Kept);
        marks.reach(0, Origin::Root("test"));
        assert!(!marks.has(0));
        assert!(marks.pending.is_empty());
    }

    #[test]
    fn should_list_what_was_never_a_reference_without_marking_it() {
        let mut marks = Marks::new(10, SoftReferences::Kept);
        marks.reach(-1, Origin::Root("test"));
        marks.reach(100_000, Origin::Root("test"));

        assert!(!marks.has(-1));
        assert!(!marks.has(100_000));
        // both wait to be followed, which is where they are found to lead nowhere
        assert_eq!(marks.pending.len(), 2);
    }

    #[test]
    fn should_tell_the_references_whose_referents_were_not_found() {
        let mut marks = Marks::new(200, SoftReferences::Kept);
        marks.reach(7, Origin::Root("test"));
        // three reference objects, of which the first refers to what was found some other way
        marks.aside.weak = vec![(20, 7), (21, 8), (22, 150)];

        assert_eq!(marks.garbage_of_weak(), vec![21, 22]);
    }

    #[test]
    fn should_keep_what_is_to_be_finalized_and_all_it_takes_along() {
        let mut marks = Marks::new(200, SoftReferences::Kept);
        marks.reach(7, Origin::Root("test"));
        marks.pending.clear();
        // Three objects with a finalizer, by their final references: the first is found some
        // other way. A weak and a phantom reference refer to the second.
        marks.aside.to_finalize = vec![(30, 7), (31, 8), (32, 9)];
        marks.aside.weak = vec![(40, 8)];
        marks.aside.phantom = vec![(41, 8), (42, 60)];

        // the weak reference is cleared before the object is kept for its finalizer
        assert_eq!(marks.garbage_of_weak(), vec![40]);
        assert_eq!(marks.keep_for_finalization(), vec![31, 32]);

        // the two are found after all, to be gone on from by way of their references
        assert!(marks.has(8) && marks.has(9));
        let gone_on_from: Vec<i32> = marks.pending.iter().map(|(object, _)| *object).collect();
        assert_eq!(gone_on_from, vec![8, 9]);
        // and what is found from here on holds its referent like any object
        assert!(!marks.setting_aside);
        // the phantom reference to an object that is to be finalized stays as it is
        assert_eq!(marks.garbage_of_phantom(), vec![42]);
        // nothing is handed over a second time by the same collection
        assert!(marks.keep_for_finalization().is_empty());
    }

    /// What the collector reads off `reference`, a reference object of a class with the field
    /// `field` and nothing besides: the references to follow, and the referent set aside.
    fn read_off(reference: &JavaInstance, field: ReferentField) -> (Vec<i32>, Option<Referent>) {
        let traced = Traced {
            fields: Box::new([]),
            referent: Some(field),
        };
        let mut found = Vec::new();
        let referent = references_by(reference, &traced, &mut found).unwrap();
        (found, referent)
    }

    #[test]
    fn should_set_the_referent_of_a_reference_object_aside() {
        use references::testing::reference_object;
        let weak = reference_object(&["java/lang/ref/WeakReference"], 7);
        let field = references::referent_field(&weak).unwrap();
        let set_aside = Referent {
            strength: Strength::Weak,
            object: 7,
        };
        assert_eq!(read_off(&weak, field), (vec![], Some(set_aside)));
    }

    #[test]
    fn should_follow_the_referent_of_a_final_reference_once_it_was_handed_over() {
        use references::testing::{reference_object, set_next, FINALIZER};
        let finalizer = reference_object(&FINALIZER, 7);
        let field = references::referent_field(&finalizer).unwrap();
        assert_eq!(field.strength, Strength::Final);

        // not handed over yet: the object is the reference's to keep or to give up
        let set_aside = Referent {
            strength: Strength::Final,
            object: 7,
        };
        assert_eq!(read_off(&finalizer, field), (vec![], Some(set_aside)));

        // handed over, which its `next` tells: it holds the object like any field would
        set_next(&finalizer, 99);
        assert_eq!(read_off(&finalizer, field), (vec![7], None));

        // a weak reference on a queue is none the stronger for it
        let weak = reference_object(&["java/lang/ref/WeakReference"], 7);
        set_next(&weak, 99);
        let field = references::referent_field(&weak).unwrap();
        assert!(read_off(&weak, field).1.is_some());
    }

    #[test]
    fn should_fail_on_a_root_that_leads_to_no_object() {
        let mut marks = Marks::new(HEAP.next_reference(), SoftReferences::Kept);
        marks.reach(i32::MAX, Origin::Root("test"));

        let error = marks.follow(1).unwrap_err();

        assert_eq!(
            error.to_string(),
            "Execution Error: garbage collection: a root (test) refers to 2147483647, which is no \
             object on the heap"
        );
    }

    #[test]
    fn should_name_the_object_that_refers_to_no_object() {
        let holder = HEAP.create_array_with_values("[Ljava/lang/Object;", &[0, i32::MAX]);
        let mut marks = Marks::new(HEAP.next_reference(), SoftReferences::Kept);
        marks.reach(holder, Origin::Root("test"));

        let error = marks.follow(1).unwrap_err();

        assert_eq!(
            error.to_string(),
            format!(
                "Execution Error: garbage collection: the object {holder}, a [Ljava/lang/Object;, \
                 refers to 2147483647, which is no object on the heap"
            )
        );
    }

    /// A tree of arrays of objects: `width` arrays in each, `deep` levels of them, and in the last
    /// ones arrays of numbers. Returns its root, and how many arrays it is.
    fn tree(width: usize, deep: usize) -> (i32, usize) {
        if deep == 0 {
            return (HEAP.create_array("[I", 1), 1);
        }
        let below: Vec<_> = (0..width).map(|_| tree(width, deep - 1)).collect();
        let references: Vec<i32> = below.iter().map(|(root, _)| *root).collect();
        let all = below.iter().map(|(_, count)| count).sum::<usize>() + 1;
        let root = HEAP.create_array_with_values("[Ljava/lang/Object;", &references);
        (root, all)
    }

    #[test]
    fn should_find_the_same_with_any_number_of_threads() {
        // as many roots as are given to a thread at a time, and more, each with a tree below it
        let trees: Vec<_> = (0..300).map(|_| tree(4, 3)).collect();
        // one array that refers to all of them, for one thread to have much at once
        let roots: Vec<i32> = trees.iter().map(|(root, _)| *root).collect();
        let all = HEAP.create_array_with_values("[Ljava/lang/Object;", &roots);
        let count: usize = trees.iter().map(|(_, count)| count).sum();

        let marked = |threads: usize| {
            let mut marks = Marks::new(HEAP.next_reference(), SoftReferences::Kept);
            marks.reach(all, Origin::Root("test"));
            for root in &roots {
                marks.reach(*root, Origin::Root("test"));
            }
            let size = marks.follow(threads).unwrap();
            let found: u32 = (marks.found.iter())
                .map(|word| word.load(Ordering::Relaxed).count_ones())
                .sum();
            assert_eq!(found as usize, count + 1, "{threads}");
            size
        };
        let size = marked(1);
        for threads in [2, 3, 8, 8, 8] {
            assert_eq!(marked(threads), size, "{threads}");
        }
    }

    #[test]
    fn should_come_to_an_end_when_a_thread_finds_what_is_no_object() {
        let mut marks = Marks::new(HEAP.next_reference(), SoftReferences::Kept);
        for _ in 0..1_000 {
            let array = HEAP.create_array_with_values("[Ljava/lang/Object;", &[0, i32::MAX]);
            marks.reach(array, Origin::Root("test"));
        }
        assert!(marks.follow(4).is_err());
    }

    #[test]
    fn should_have_what_was_set_aside_in_the_order_of_the_references() {
        let mut aside = Aside {
            weak: vec![(5, 1), (9, 2)],
            phantom: vec![(8, 1)],
            soft_kept: 2,
            ..Aside::default()
        };
        aside.add(Aside {
            weak: vec![(7, 1), (2, 2)],
            to_finalize: vec![(4, 4)],
            soft_kept: 3,
            ..Aside::default()
        });
        aside.sort();
        assert_eq!(aside.weak, [(2, 2), (5, 1), (7, 1), (9, 2)]);
        assert_eq!(aside.to_finalize, [(4, 4)]);
        assert_eq!(aside.phantom, [(8, 1)]);
        assert_eq!(aside.soft_kept, 5);
    }
}
