//! The methods the instructions of a class call, found once.
//!
//! An `invoke` instruction names its method by an index into the constant pool of its class,
//! where the name of a class, the name of a method and its descriptor are. Reading them out
//! copies the three, a fourth text puts two of them together, and the method is then found by
//! them: a class by its name, and a method of it by its signature. But the answer is the same
//! every time the instruction runs:
//!
//! - `invokestatic` and `invokespecial` call the one method the names stand for, whatever
//!   they are run on;
//! - `invokevirtual` and `invokeinterface` call what the class of the object they are run on
//!   has for the names, and an instruction is run on objects of one class, or of a few, nearly
//!   every time.
//!
//! So what is read is kept here, by the index of the constant and with what was found for it,
//! for every later run of any instruction of the class that means it. No class is ever
//! unloaded and none comes by other methods, so what was found once is found for good.

use crate::vm::commons::tables::HashMap;
use crate::vm::error::{Error, Result};
use crate::vm::heap::java_instance::ClassKey;
use crate::vm::helper::{argument_length, ref_arg_chunks};
use crate::vm::method_area::java_method::JavaMethod;
use crate::vm::stack::stack_frame::FrameMethod;
use jdescriptor::MethodDescriptor;
use once_cell::race::OnceBox;
use parking_lot::{Mutex, RwLock};
use std::collections::hash_map::Entry;
use std::ops::Deref;
use std::sync::atomic::{AtomicI32, AtomicPtr, Ordering};
use std::sync::{Arc, OnceLock};

/// What the constants of one class were found to call. There is one of these for each class
/// whose code ran, and it lives as long as the VM does, as the class does.
#[derive(Debug)]
pub(crate) struct MethodRefs {
    /// For each constant of the class, which of `found` is its own; [`NO_METHOD`] for one that
    /// names no method. One constant in ten names a method, and this is a quarter of what a
    /// place in `found` takes.
    numbers: Box<[u16]>,
    /// What was read for each constant that names a method, once an instruction called by it.
    found: Box<[OnceBox<MethodRef>]>,
}

/// The number of a constant that names no method. A class has fewer constants than this, so no
/// constant that does name one comes to have it.
const NO_METHOD: u16 = u16::MAX;

impl MethodRefs {
    /// For a class with `constants` constants, of which those at `of_methods` name a method.
    pub(crate) fn new(constants: usize, of_methods: impl IntoIterator<Item = usize>) -> Self {
        let mut numbers = vec![NO_METHOD; constants].into_boxed_slice();
        let mut next = 0;
        for index in of_methods {
            if let Some(number) = numbers.get_mut(index).filter(|_| next < NO_METHOD) {
                *number = next;
                next += 1;
            }
        }
        Self {
            numbers,
            found: (0..next).map(|_| OnceBox::new()).collect(),
        }
    }

    /// The method the constant at `index` names: as it was kept, or else as `read` reads it,
    /// which is then kept. Two threads may read it at the same time, and both read the same;
    /// neither waits for the other.
    pub(crate) fn get_or_read(
        &self,
        index: u16,
        read: impl FnOnce() -> Result<MethodRef>,
    ) -> Result<&MethodRef> {
        let kept = self
            .numbers
            .get(usize::from(index))
            .and_then(|number| self.found.get(usize::from(*number)));
        match kept {
            Some(kept) => kept.get_or_try_init(|| read().map(Box::new)),
            // the constant names no method, and `read` says so
            None => Err(read().err().unwrap_or_else(|| {
                Error::new_constant_pool(&format!("The constant at index {index} names no method"))
            })),
        }
    }

    /// The method the constant at `index` names, if it was read and is kept: for whoever only
    /// goes by what was found, as the just-in-time compiler does.
    pub(crate) fn kept(&self, index: u16) -> Option<&MethodRef> {
        let number = self.numbers.get(usize::from(index))?;
        self.found.get(usize::from(*number))?.get()
    }
}

/// How many classes a constant keeps the method of at hand. Nearly every instruction is run on
/// objects of one class or of two; the classes after these are kept too, a lock and a hash away.
const FIRST_CLASSES: usize = 2;

/// A constant that names a method, read out of the pool, and the methods found for it so far.
#[derive(Debug)]
pub(crate) struct MethodRef {
    /// The class the constant names.
    class_name: Box<str>,
    /// The name of the method and its descriptor, as a method is found by: `name:descriptor`.
    signature: Box<str>,
    /// Whether the constant is one of a method of an interface (JVMS §4.4.2), the only kind
    /// `invokeinterface` may call by.
    of_interface: bool,
    /// How many chunks of the operand stack the arguments take as the descriptor of the
    /// constant has them. The object the method is called on is not counted.
    argument_chunks: usize,
    /// Which of those chunks hold a reference. A method of a polymorphic signature has no
    /// descriptor that tells: only the constant that calls it has the types of the call.
    argument_references: Box<[bool]>,
    /// The descriptor of the constant as types, made the first time a call goes by them. Only
    /// a call of a method of a polymorphic signature does: every other method has its own, so
    /// most constants have none of these.
    types_of_the_call: OnceBox<MethodDescriptor>,
    /// The `MethodType` object of those types, once a call of a method handle by this constant
    /// asked for it: zero until then, and [`NO_TYPE_OF_THE_CALL`] if it could not be made.
    /// The table that it comes from holds the object for good (`MethodTypes`): this is a copy
    /// of its reference, and no root.
    type_of_the_call: AtomicI32,
    /// What `invokestatic` calls, kept once the class of it is initialized: from then on there
    /// is nothing left to do before the call.
    of_static: OnceLock<Target>,
    /// What `invokespecial` calls.
    of_special: OnceLock<Target>,
    /// What `invokevirtual` and `invokeinterface` call on an object, by the class of the
    /// object: for the first classes they were run on, in the order they came.
    of_first_classes: [OnceLock<(ClassKey, Arc<JavaMethod>)>; FIRST_CLASSES],
    /// The same for the classes that came after. Made for the first of them: few constants are
    /// called by on objects of so many classes, though the ones that are, are called by a lot.
    of_later_classes: OnceBox<LaterClasses>,
}

/// What a constant keeps that is called by on objects of more classes than it has at hand.
#[derive(Debug)]
struct LaterClasses {
    by_class: RwLock<HashMap<ClassKey, Arc<JavaMethod>>>,
    /// The methods that the constant calls on objects of all its classes, each once, with how many
    /// of the classes have it.
    methods: RwLock<Vec<(Arc<JavaMethod>, usize)>>,
    /// For compiled code: what it finds for a class, by the place of the class ([`ClassKey::place`]).
    /// Two classes with the same place take it from each other: whoever finds another class there
    /// asks the VM.
    places: Box<[AtomicPtr<Found>]>,
    /// What the places have had, by the class. It stays for good: code can be about to read it.
    found: Mutex<HashMap<usize, Box<Found>>>,
}

/// How many places [`LaterClasses::places`] has. It is a power of two. Of the calls on objects of
/// many classes that a Minecraft server makes in a tick, one in ten thousand finds another class.
pub(crate) const PLACES_OF_CLASSES: usize = 128;

/// What compiled code finds for the class of an object.
#[derive(Debug)]
#[repr(C)]
pub(crate) struct Found {
    /// Where what describes the instances of the class is ([`ClassKey::address`]).
    class: usize,
    /// The method that the constant calls on an object of it.
    method: Option<&'static FrameMethod>,
}

// A build without the feature `jit` has nothing that makes code of them.
#[cfg_attr(not(feature = "jit"), allow(dead_code))]
impl Found {
    /// Where the two are, in bytes from the start.
    pub(crate) const CLASS_AT: usize = std::mem::offset_of!(Found, class);
    pub(crate) const METHOD_AT: usize = std::mem::offset_of!(Found, method);
}

/// What a place has that no class has taken: nothing that describes an object is there.
static NOTHING_FOUND: Found = Found {
    class: usize::MAX,
    method: None,
};

impl LaterClasses {
    fn new() -> Self {
        let nothing = std::ptr::from_ref(&NOTHING_FOUND).cast_mut();
        Self {
            by_class: RwLock::default(),
            methods: RwLock::default(),
            places: (0..PLACES_OF_CLASSES)
                .map(|_| AtomicPtr::new(nothing))
                .collect(),
            found: Mutex::default(),
        }
    }

    /// Notes that objects of one more class have the method `method`.
    fn note(&self, method: &Arc<JavaMethod>) {
        let mut methods = self.methods.write();
        let known = methods.iter_mut().find(|(of, _)| Arc::ptr_eq(of, method));
        match known {
            Some((_, classes)) => *classes += 1,
            None => methods.push((Arc::clone(method), 1)),
        }
    }

    /// Has compiled code find `method` for the class `class`.
    fn have_the_code_find(&self, class: ClassKey, method: &'static FrameMethod) {
        let mut found = self.found.lock();
        let found = found.entry(class.address()).or_insert_with(|| {
            Box::new(Found {
                class: class.address(),
                method: Some(method),
            })
        });
        // what the place leads to is written by now, for whoever reads the place
        let found = std::ptr::from_ref(&**found).cast_mut();
        self.places[class.place(PLACES_OF_CLASSES)].store(found, Ordering::Release);
    }
}

/// The one method an instruction calls whatever it is run on.
#[derive(Debug)]
pub(crate) struct Target {
    method: Arc<JavaMethod>,
    /// How many chunks of the operand stack the arguments take as the descriptor of the method
    /// itself has them, the object it is called on not counted.
    argument_chunks: usize,
    /// Whether the method is a constructor.
    constructor: bool,
}

impl Target {
    pub(crate) fn new(method: Arc<JavaMethod>) -> Result<Self> {
        let argument_chunks = argument_chunks(method.get_method_descriptor())?;
        let constructor = method.name() == "<init>";
        Ok(Self {
            method,
            argument_chunks,
            constructor,
        })
    }

    /// Whether the method is a constructor: `invokespecial` calls it on the object that `new`
    /// just made, or on the one that is constructed, and neither is null.
    pub(crate) fn is_a_constructor(&self) -> bool {
        self.constructor
    }

    pub(crate) fn method(&self) -> &JavaMethod {
        &self.method
    }

    pub(crate) fn argument_chunks(&self) -> usize {
        self.argument_chunks
    }
}

/// The method an instruction calls on an object of some class.
#[derive(Debug)]
pub(crate) enum Implementation<'a> {
    /// Kept at hand by the constant, with one of the first classes.
    AtHand(&'a JavaMethod),
    /// Had together with whoever else has it: kept with a later class, or only just found.
    Shared(Arc<JavaMethod>),
}

impl Deref for Implementation<'_> {
    type Target = JavaMethod;

    fn deref(&self) -> &JavaMethod {
        match self {
            Implementation::AtHand(method) => method,
            Implementation::Shared(method) => method,
        }
    }
}

/// How many chunks of the operand stack the arguments of `descriptor` take.
fn argument_chunks(descriptor: &MethodDescriptor) -> Result<usize> {
    let chunks = argument_length(descriptor.parameter_types())?;
    usize::try_from(chunks).map_err(|_| {
        Error::new_execution(&format!("{chunks} chunks of arguments in a descriptor"))
    })
}

/// What a constant keeps where the `MethodType` object of its call could not be made. No
/// object has this reference.
const NO_TYPE_OF_THE_CALL: i32 = -1;

impl MethodRef {
    /// The constant that names the method `method_name` of the descriptor `descriptor` in the
    /// class `class_name`, with nothing found for it yet.
    pub(crate) fn new(
        class_name: String,
        method_name: &str,
        descriptor: &str,
        of_interface: bool,
    ) -> Result<Self> {
        let parsed: MethodDescriptor = descriptor.parse()?;
        let argument_chunks = argument_chunks(&parsed)?;
        let argument_references = ref_arg_chunks(&parsed, false)?.into_boxed_slice();
        debug_assert_eq!(argument_references.len(), argument_chunks);
        Ok(Self {
            class_name: class_name.into(),
            signature: format!("{method_name}:{descriptor}").into(),
            of_interface,
            argument_chunks,
            argument_references,
            types_of_the_call: OnceBox::new(),
            type_of_the_call: AtomicI32::new(0),
            of_static: OnceLock::new(),
            of_special: OnceLock::new(),
            of_first_classes: Default::default(),
            of_later_classes: OnceBox::new(),
        })
    }

    pub(crate) fn class_name(&self) -> &str {
        &self.class_name
    }

    pub(crate) fn signature(&self) -> &str {
        &self.signature
    }

    /// Which chunks of the arguments hold a reference, as the descriptor of the constant has
    /// them, in the order they are passed. The object the method is called on is not counted.
    pub(crate) fn argument_references(&self) -> &[bool] {
        &self.argument_references
    }

    /// The types a call by this constant is written with: its descriptor, read into types the
    /// first time they are asked for, and kept. A call of a method of a polymorphic signature
    /// goes by them at every call, since the method has no types of its own.
    pub(crate) fn types_of_the_call(&self) -> Result<&MethodDescriptor> {
        self.types_of_the_call.get_or_try_init(|| {
            let (_, descriptor) = self.signature.split_once(':').ok_or_else(|| {
                Error::new_execution(&format!(
                    "no descriptor in the signature {}",
                    self.signature
                ))
            })?;
            Ok(Box::new(descriptor.parse()?))
        })
    }

    /// The `MethodType` object of the types a call by this constant is written with, if a call
    /// asked for it before: `Some(None)` if it could not be made then, and `None` if no call
    /// asked yet.
    #[cfg_attr(optimized, inline(always))]
    pub(crate) fn type_of_the_call(&self) -> Option<Option<i32>> {
        match self.type_of_the_call.load(Ordering::Relaxed) {
            0 => None,
            NO_TYPE_OF_THE_CALL => Some(None),
            kept => Some(Some(kept)),
        }
    }

    /// Keeps `method_type_ref` as the `MethodType` object of the types a call by this
    /// constant is written with, or that there is none to be had. Whoever keeps an object has
    /// it from the table that holds it for good, where there is one object for a descriptor:
    /// two threads keep the same one.
    pub(crate) fn keep_type_of_the_call(&self, method_type_ref: Option<i32>) {
        self.type_of_the_call.store(
            method_type_ref.unwrap_or(NO_TYPE_OF_THE_CALL),
            Ordering::Relaxed,
        );
    }

    pub(crate) fn is_of_interface(&self) -> bool {
        self.of_interface
    }

    pub(crate) fn argument_chunks(&self) -> usize {
        self.argument_chunks
    }

    /// What `invokestatic` calls by this constant, if it was kept.
    pub(crate) fn of_static(&self) -> Option<&Target> {
        self.of_static.get()
    }

    /// Keeps `target` as what `invokestatic` calls by this constant, and gives back what is
    /// kept. It is for the caller to see that the class is initialized by then, since nobody
    /// looks after this.
    pub(crate) fn keep_of_static(&self, target: Target) -> &Target {
        self.of_static.get_or_init(|| target)
    }

    /// What `invokespecial` calls by this constant, if it was kept.
    pub(crate) fn of_special(&self) -> Option<&Target> {
        self.of_special.get()
    }

    /// Keeps `target` as what `invokespecial` calls by this constant, and gives back what is
    /// kept.
    pub(crate) fn keep_of_special(&self, target: Target) -> &Target {
        self.of_special.get_or_init(|| target)
    }

    /// What `invokevirtual` and `invokeinterface` call by this constant on an object of the
    /// class `class`, if it was kept.
    ///
    /// Each call of a virtual method asks: it is a part of the handler, and of the function
    /// that compiled code calls for such a call. As a function of its own, which it became
    /// with the second of the two that ask, it cost a call by the interpreter 11 to 20
    /// machine instructions.
    #[cfg_attr(optimized, inline(always))]
    pub(crate) fn of_class(&self, class: ClassKey) -> Option<Implementation<'_>> {
        for kept in &self.of_first_classes {
            // they fill from the first on, and the later classes come after the last
            let (of, method) = kept.get()?;
            if *of == class {
                return Some(Implementation::AtHand(method));
            }
        }
        let later = self.of_later_classes.get()?.by_class.read();
        later
            .get(&class)
            .map(|method| Implementation::Shared(Arc::clone(method)))
    }

    /// The first classes of object that this constant was called on, each with the method of the
    /// class, however many it has met since.
    pub(crate) fn of_the_first_classes(&self) -> [Option<(ClassKey, &JavaMethod)>; FIRST_CLASSES] {
        std::array::from_fn(|number| {
            let (class, method) = self.of_first_classes[number].get()?;
            Some((*class, &**method))
        })
    }

    /// Keeps `method` as what is called by this constant on an object of the class `class`.
    pub(crate) fn keep_of_class(&self, class: ClassKey, method: &Arc<JavaMethod>) {
        for kept in &self.of_first_classes {
            let (of, _) = kept.get_or_init(|| (class, Arc::clone(method)));
            if *of == class {
                return;
            }
        }
        let later = self.of_later_classes.get_or_init(|| {
            let later = LaterClasses::new();
            for (_, method) in self.of_first_classes.iter().filter_map(OnceLock::get) {
                later.note(method);
            }
            Box::new(later)
        });
        let is_new = match later.by_class.write().entry(class) {
            Entry::Occupied(_) => false,
            Entry::Vacant(place) => {
                place.insert(Arc::clone(method));
                true
            }
        };
        if is_new {
            later.note(method);
        }
    }

    /// For a constant that was called on objects of more classes than it has at hand: the methods
    /// that it calls, each with how many classes have it, and where the table is that compiled code
    /// finds the method of a class in ([`LaterClasses::places`]), which stays there for good.
    pub(crate) fn of_many_classes(&self) -> Option<(usize, Vec<(Arc<JavaMethod>, usize)>)> {
        let later = self.of_later_classes.get()?;
        let methods = later.methods.read().clone();
        Some((later.places.as_ptr() as usize, methods))
    }

    /// Has compiled code find `method`, which is called by this constant on an object of the class
    /// `class`, from now on: it looked for the class in the table, and found another there, or none.
    pub(crate) fn have_the_code_find(&self, class: ClassKey, method: &'static FrameMethod) {
        if let (Some(later), ClassKey::Instance(_)) = (self.of_later_classes.get(), class) {
            later.have_the_code_find(class, method);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn method(class_name: &str, name: &str, descriptor: &str) -> Arc<JavaMethod> {
        Arc::new(JavaMethod::new(
            descriptor.parse().unwrap(),
            class_name,
            &format!("{name}:{descriptor}"),
            None,
            false,
            Vec::new(),
            0,
            name,
            None,
            None,
            HashSet::new(),
            None,
            0,
        ))
    }

    fn method_ref(descriptor: &str) -> MethodRef {
        MethodRef::new("Shape".to_string(), "area", descriptor, false).unwrap()
    }

    /// Whether `implementation` is the very method `method`.
    fn is(implementation: Option<Implementation>, method: &Arc<JavaMethod>) -> bool {
        implementation.is_some_and(|found| std::ptr::eq(&*found, &**method))
    }

    #[test]
    fn should_have_the_code_find_the_methods_of_many_classes() {
        let called = method_ref("()D");
        let [one, other] = ["Circle", "Square"].map(|class| method(class, "area", "()D"));
        // each class has a place of its own
        let class = |number: usize| ClassKey::Instance(number << ClassKey::BITS_BELOW_A_PLACE);
        called.keep_of_class(class(3), &one);
        called.keep_of_class(class(4), &other);
        // two classes are at hand, and the code asks for nothing else
        assert!(called.of_many_classes().is_none());
        let [of_one, of_other] = [&one, &other].map(|method| method.frame_method());
        called.have_the_code_find(class(3), of_one);

        called.keep_of_class(class(5), &one);
        called.keep_of_class(class(5), &one);
        called.keep_of_class(class(6), &one);
        let (table, methods) = called.of_many_classes().unwrap();
        let methods: Vec<_> = methods
            .iter()
            .map(|(method, classes)| (method.class_name(), *classes))
            .collect();
        assert_eq!(methods, [("Circle", 3), ("Square", 1)]);

        // SAFETY: the table is there for as long as the constant is, and so is what it leads to.
        let places = unsafe {
            std::slice::from_raw_parts(table as *const AtomicPtr<Found>, PLACES_OF_CLASSES)
        };
        // what the code finds: the method, if the place is that of the class
        let found = |number: usize| {
            let class = class(number);
            let found = places[class.place(PLACES_OF_CLASSES)].load(Ordering::Acquire);
            let found = unsafe { &*found };
            let method = found.method.filter(|_| found.class == class.address());
            method.map(std::ptr::from_ref)
        };
        // nothing until the code has asked
        assert_eq!(found(3), None);
        called.have_the_code_find(class(3), of_one);
        called.have_the_code_find(class(4), of_other);
        assert_eq!(found(3), Some(std::ptr::from_ref(of_one)));
        assert_eq!(found(4), Some(std::ptr::from_ref(of_other)));
        assert_eq!(found(5), None);

        // a class with the same place takes it, and gives it back when asked
        called.have_the_code_find(class(4 + PLACES_OF_CLASSES), of_one);
        assert_eq!(found(4), None);
        assert_eq!(
            found(4 + PLACES_OF_CLASSES),
            Some(std::ptr::from_ref(of_one))
        );
        called.have_the_code_find(class(4), of_other);
        assert_eq!(found(4), Some(std::ptr::from_ref(of_other)));
        // and the object of an array has no place
        called.have_the_code_find(ClassKey::Array(std::ptr::null::<u8>() as usize), of_one);
    }

    #[test]
    fn should_keep_the_method_type_of_a_call_once_it_was_asked_for() {
        let invoke = method_ref("(ILjava/lang/String;)J");
        // no call asked yet
        assert_eq!(invoke.type_of_the_call(), None);

        invoke.keep_type_of_the_call(Some(4711));
        assert_eq!(invoke.type_of_the_call(), Some(Some(4711)));
        // of this constant alone
        assert_eq!(
            method_ref("(ILjava/lang/String;)J").type_of_the_call(),
            None
        );
    }

    #[test]
    fn should_keep_that_the_method_type_of_a_call_could_not_be_made() {
        let invoke = method_ref("(Lno/such/Class;)V");
        invoke.keep_type_of_the_call(None);
        // asked, and none: a call does not ask for it again
        assert_eq!(invoke.type_of_the_call(), Some(None));
    }

    #[test]
    fn should_read_the_types_of_a_call_once() {
        let read = method_ref("(Lp/Cell;IJ)Ljava/lang/String;");
        assert!(
            read.types_of_the_call.get().is_none(),
            "not before a call asks"
        );

        let types = read.types_of_the_call().unwrap();
        let expected: MethodDescriptor = "(Lp/Cell;IJ)Ljava/lang/String;".parse().unwrap();
        assert_eq!(*types, expected);
        assert_eq!(types.parameter_types().len(), 3);
        // the same types the next time, and not read again
        let again = read.types_of_the_call().unwrap();
        assert!(std::ptr::eq(types, again));

        // each constant has its own
        let other = method_ref("()V");
        assert_eq!(
            other.types_of_the_call().unwrap().parameter_types().len(),
            0
        );
        assert_eq!(*read.types_of_the_call().unwrap(), expected);
    }

    #[test]
    fn should_keep_which_arguments_of_a_constant_are_references() {
        // a chunk for each argument, and two for a long and for a double
        let read = method_ref("(IJLjava/lang/String;D[[IZ)Ljava/lang/Object;");
        assert_eq!(
            read.argument_references(),
            [false, false, false, true, false, false, true, false]
        );
        assert_eq!(read.argument_references().len(), read.argument_chunks());

        // the object the method is called on is not counted, nor what the method returns
        assert_eq!(
            method_ref("()Ljava/lang/Object;").argument_references(),
            [false; 0]
        );
        assert_eq!(
            method_ref("(Ljava/lang/Object;)V").argument_references(),
            [true]
        );
    }

    #[test]
    fn should_read_a_constant() {
        let read = MethodRef::new(
            "Shape".to_string(),
            "area",
            "(IJLjava/lang/String;D)I",
            true,
        )
        .unwrap();
        assert_eq!(read.class_name(), "Shape");
        assert_eq!(read.signature(), "area:(IJLjava/lang/String;D)I");
        assert!(read.is_of_interface());
        // a long and a double take two chunks each
        assert_eq!(read.argument_chunks(), 6);
        assert_eq!(method_ref("()V").argument_chunks(), 0);
        assert!(!method_ref("()V").is_of_interface());

        assert!(MethodRef::new("Shape".to_string(), "area", "not a descriptor", false).is_err());
    }

    #[test]
    fn should_keep_what_was_read_for_a_constant() {
        let refs = MethodRefs::new(10, [3, 4, 9]);

        let read = refs.get_or_read(3, || Ok(method_ref("(I)I"))).unwrap();
        assert_eq!(read.signature(), "area:(I)I");
        // it is read once: the same is given the next time, and nothing is read for it
        let again = refs
            .get_or_read(3, || panic!("read a second time"))
            .unwrap();
        assert!(std::ptr::eq(read, again));
        // each constant has its own
        let other = refs.get_or_read(4, || Ok(method_ref("(J)J"))).unwrap();
        assert_eq!(other.signature(), "area:(J)J");
        let last = refs.get_or_read(9, || Ok(method_ref("(D)D"))).unwrap();
        assert_eq!(last.signature(), "area:(D)D");
        assert_eq!(
            refs.get_or_read(3, || panic!()).unwrap().signature(),
            "area:(I)I"
        );
        assert_eq!(
            refs.get_or_read(4, || panic!()).unwrap().signature(),
            "area:(J)J"
        );
    }

    #[test]
    fn should_have_a_place_for_the_constants_that_name_a_method_only() {
        let refs = MethodRefs::new(1_000, [7, 300, 999]);
        assert_eq!(refs.numbers.len(), 1_000);
        assert_eq!(refs.found.len(), 3);
        // a class that calls nothing keeps nothing
        assert!(MethodRefs::new(1_000, []).found.is_empty());
    }

    #[test]
    fn should_keep_nothing_that_could_not_be_read() {
        let refs = MethodRefs::new(10, [3]);
        let failed = refs.get_or_read(3, || Err(Error::new_constant_pool("no such constant")));
        assert!(failed.is_err());
        // and reads it the next time
        let read = refs.get_or_read(3, || Ok(method_ref("(I)I"))).unwrap();
        assert_eq!(read.signature(), "area:(I)I");
    }

    #[test]
    fn should_keep_nothing_for_a_constant_that_names_no_method() {
        let refs = MethodRefs::new(4, [2]);
        // what the reading says is what is told
        let failed = refs.get_or_read(1, || Err(Error::new_constant_pool("it is a string")));
        assert!(format!("{:?}", failed.unwrap_err()).contains("it is a string"));
        // and a reading that found a method all the same is not believed
        assert!(refs.get_or_read(1, || Ok(method_ref("()V"))).is_err());
        // nor is there anything for a constant the class has not
        assert!(refs.get_or_read(4, || Ok(method_ref("()V"))).is_err());
        assert!(refs
            .get_or_read(u16::MAX, || Ok(method_ref("()V")))
            .is_err());
        assert!(MethodRefs::new(0, [])
            .get_or_read(0, || Ok(method_ref("()V")))
            .is_err());
        // a method said to be at a constant the class has not is left out
        assert!(MethodRefs::new(4, [4, 17]).found.is_empty());
    }

    #[test]
    fn should_keep_the_one_method_of_a_static_and_of_a_special_call() {
        let read = method_ref("(IJ)I");
        assert!(read.of_static().is_none());
        assert!(read.of_special().is_none());

        let first = method("Shape", "area", "(IJ)I");
        let kept = read.keep_of_static(Target::new(Arc::clone(&first)).unwrap());
        assert!(std::ptr::eq(kept.method(), &*first));
        assert_eq!(kept.argument_chunks(), 3);
        // the two kinds of call have a method each
        assert!(read.of_special().is_none());
        let special = method("Shape", "area", "(IJ)I");
        read.keep_of_special(Target::new(Arc::clone(&special)).unwrap());
        assert!(std::ptr::eq(read.of_special().unwrap().method(), &*special));
        assert!(std::ptr::eq(read.of_static().unwrap().method(), &*first));

        // what was kept first stays
        let late = read.keep_of_static(Target::new(method("Other", "area", "(IJ)I")).unwrap());
        assert!(std::ptr::eq(late.method(), &*first));
    }

    #[test]
    fn should_count_the_arguments_of_a_target_by_its_own_descriptor() {
        // a method found by its name alone has not the descriptor of the constant
        let placeholder = method(
            "Handle",
            "invoke",
            "([Ljava/lang/Object;)Ljava/lang/Object;",
        );
        assert_eq!(Target::new(placeholder).unwrap().argument_chunks(), 1);
    }

    #[test]
    fn should_tell_the_classes_that_a_constant_keeps_at_hand() {
        let read = method_ref("(I)I");
        let classes = |read: &MethodRef| -> Option<Vec<ClassKey>> {
            if read.of_many_classes().is_some() {
                return None;
            }
            let at_hand = read.of_the_first_classes();
            Some(at_hand.iter().flatten().map(|(class, _)| *class).collect())
        };
        assert_eq!(classes(&read), Some(vec![]));

        let first = method("Square", "area", "(I)I");
        read.keep_of_class(ClassKey::Instance(7), &first);
        assert_eq!(classes(&read), Some(vec![ClassKey::Instance(7)]));
        let [Some((_, kept)), None] = read.of_the_first_classes() else {
            panic!("one class is at hand");
        };
        assert!(std::ptr::eq(kept, &*first));
        // the same class again changes nothing
        read.keep_of_class(ClassKey::Instance(7), &method("Other", "area", "(I)I"));
        assert_eq!(classes(&read), Some(vec![ClassKey::Instance(7)]));

        // a second class is at hand too, with its method
        let second = method("Circle", "area", "(I)I");
        read.keep_of_class(ClassKey::Array(64), &second);
        let both = vec![ClassKey::Instance(7), ClassKey::Array(64)];
        assert_eq!(classes(&read), Some(both));
        let [_, Some((_, kept))] = read.of_the_first_classes() else {
            panic!("two classes are at hand");
        };
        assert!(std::ptr::eq(kept, &*second));

        // with a third the constant has met more classes than it keeps at hand
        read.keep_of_class(ClassKey::Instance(9), &method("Line", "area", "(I)I"));
        assert!(read.of_many_classes().is_some());
    }

    #[test]
    fn should_tell_a_constructor_from_every_other_method() {
        let constructor = Target::new(method("Shape", "<init>", "(I)V")).unwrap();
        assert!(constructor.is_a_constructor());
        for (name, descriptor) in [("area", "(IJ)I"), ("init", "()V"), ("<clinit>", "()V")] {
            let target = Target::new(method("Shape", name, descriptor)).unwrap();
            assert!(!target.is_a_constructor(), "{name}");
        }
    }

    #[test]
    fn should_keep_a_method_for_every_class() {
        let read = method_ref("(I)I");
        let count = FIRST_CLASSES + 40;
        let classes: Vec<ClassKey> = (0..count).map(ClassKey::Instance).collect();
        let methods: Vec<Arc<JavaMethod>> = (0..count)
            .map(|class| method(&format!("Shape{class}"), "area", "(I)I"))
            .collect();
        assert!(read.of_class(classes[0]).is_none());

        for (class, method) in classes.iter().zip(&methods) {
            read.keep_of_class(*class, method);
            assert!(is(read.of_class(*class), method));
        }
        // the first of them are at hand, and the rest are shared
        for (number, (class, method)) in classes.iter().zip(&methods).enumerate() {
            let found = read.of_class(*class).unwrap();
            assert!(std::ptr::eq(&*found, &**method));
            assert_eq!(
                matches!(found, Implementation::AtHand(_)),
                number < FIRST_CLASSES
            );
        }
        assert!(read.of_class(ClassKey::Instance(count)).is_none());
    }

    #[test]
    fn should_make_nothing_for_later_classes_before_one_comes() {
        let read = method_ref("(I)I");
        for class in 0..FIRST_CLASSES {
            read.keep_of_class(ClassKey::Instance(class), &method("Shape", "area", "(I)I"));
        }
        assert!(read.of_later_classes.get().is_none());
        assert!(read.of_class(ClassKey::Instance(FIRST_CLASSES)).is_none());
    }

    #[test]
    fn should_keep_a_class_once() {
        let read = method_ref("(I)I");
        let square = method("Square", "area", "(I)I");
        read.keep_of_class(ClassKey::Instance(7), &square);
        read.keep_of_class(ClassKey::Instance(7), &method("Other", "area", "(I)I"));
        assert!(is(read.of_class(ClassKey::Instance(7)), &square));
        // it took one place, and left the others
        assert!(read.of_first_classes[1].get().is_none());
        // an array is not the instance of the same number
        assert!(read.of_class(ClassKey::Array(7)).is_none());

        // and so with a later class, once the rest of the first have come
        for class in 101..100 + FIRST_CLASSES {
            read.keep_of_class(ClassKey::Instance(class), &method("Shape", "area", "(I)I"));
        }
        assert!(read.of_later_classes.get().is_none());
        let line = method("Line", "area", "(I)I");
        read.keep_of_class(ClassKey::Array(7), &line);
        read.keep_of_class(ClassKey::Array(7), &method("Other", "area", "(I)I"));
        assert!(is(read.of_class(ClassKey::Array(7)), &line));
        assert_eq!(
            read.of_later_classes.get().unwrap().by_class.read().len(),
            1
        );
    }

    #[test]
    fn should_keep_the_same_for_threads_that_find_at_once() {
        let refs = MethodRefs::new(8, [5]);
        let classes: Vec<(ClassKey, Arc<JavaMethod>)> = (0..FIRST_CLASSES + 6)
            .map(|class| {
                let method = method(&format!("Shape{class}"), "area", "(I)I");
                (ClassKey::Instance(class), method)
            })
            .collect();
        std::thread::scope(|scope| {
            for thread in 0..8 {
                let (refs, classes) = (&refs, &classes);
                scope.spawn(move || {
                    for round in 0..2_000 {
                        let read = refs.get_or_read(5, || Ok(method_ref("(I)I"))).unwrap();
                        let (class, method) = &classes[(round + thread) % classes.len()];
                        if read.of_class(*class).is_none() {
                            read.keep_of_class(*class, method);
                        }
                        assert!(is(read.of_class(*class), method));
                    }
                });
            }
        });
        let read = refs.get_or_read(5, || panic!()).unwrap();
        for (class, method) in &classes {
            assert!(is(read.of_class(*class), method));
        }
    }
}
