//! What the `invokedynamic` instructions of a class give, where that can be told without a call
//! of the method handle of the call site.
//!
//! Most such instructions are lambdas and references to methods. The bootstrap method of those,
//! `LambdaMetafactory`, makes a class for the call site, and one of two method handles:
//!
//! - **A lambda that captures nothing** is one object, which the handle returns each time.
//! - **A lambda that captures something** is a new object each time: the handle calls a
//!   constructor, which does nothing but write its arguments to the fields of the object.
//!
//! So the instruction is a constant, or a `new` with a store for each argument, and that is what
//! is kept here, by the index of the constant that names the call site. A call site is linked
//! once and for good (JVMS §5.4.3.6), and so is what it gives.
//!
//! An object that is kept here is held for the collector by the method handle of the call site,
//! which has it in a final field, and which the
//! [runner](crate::vm::execution_engine::invoke_dynamic_runner::InvokeDynamicRunner) holds for
//! good.

use crate::vm::heap::java_instance::JavaInstance;
use crate::vm::heap::layout::{Field, Kind, Layout};
use std::sync::{Arc, OnceLock};

/// What an `invokedynamic` gives.
#[derive(Debug, Clone)]
pub(crate) enum Given {
    /// The object of this reference, each time.
    Object(i32),
    /// A new object each time, with the arguments in its fields.
    Instance(Arc<Captured>),
    /// What the method handle of the call site returns: it has to be called.
    ByTheHandle,
}

/// The objects of a lambda that captures something.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Captured {
    klass: LayoutOf,
    /// How many chunks of the operand stack the arguments take.
    chunks: usize,
    /// For each field that is written, the first chunk of its argument, counted from the first
    /// argument, and where the field is.
    fields: Box<[(usize, Field)]>,
}

/// The layout of a class, which there is one of.
#[derive(Debug, Clone, Copy)]
struct LayoutOf(&'static Layout);

impl PartialEq for LayoutOf {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self.0, other.0)
    }
}

impl Eq for LayoutOf {}

impl Captured {
    /// Of objects of the layout `layout`, made of arguments of `chunks` chunks, which go to
    /// `fields`. `None` if a field is to have a chunk that no argument has.
    pub(crate) fn new(
        layout: &'static Layout,
        chunks: usize,
        fields: Vec<(usize, Field)>,
    ) -> Option<Self> {
        let has_all = fields
            .iter()
            .all(|(first, field)| first + chunks_of(field.kind) <= chunks);
        has_all.then(|| Self {
            klass: LayoutOf(layout),
            chunks,
            fields: fields.into(),
        })
    }

    pub(crate) fn layout(&self) -> &'static Layout {
        self.klass.0
    }

    pub(crate) fn chunks(&self) -> usize {
        self.chunks
    }

    // A build without the feature `jit` has nothing that makes code of them.
    #[cfg_attr(not(feature = "jit"), allow(dead_code))]
    pub(crate) fn fields(&self) -> &[(usize, Field)] {
        &self.fields
    }

    /// A new object, with the arguments `arguments` in its fields: as they are on the operand
    /// stack, the lower half of a `long` or a `double` first.
    pub(crate) fn instance(&self, arguments: &[i32]) -> Option<Box<JavaInstance>> {
        let instance = JavaInstance::new(self.layout());
        for (first, field) in &self.fields {
            let lower = u64::from(*arguments.get(*first)? as u32);
            let word = match field.kind {
                Kind::Wide => u64::from(*arguments.get(first + 1)? as u32) << 32 | lower,
                Kind::Narrow | Kind::Reference => lower,
            };
            instance.store(field.word, word)?;
        }
        Some(instance)
    }
}

/// How many chunks an argument takes that goes to a field of the kind `kind`.
fn chunks_of(kind: Kind) -> usize {
    match kind {
        Kind::Wide => 2,
        Kind::Narrow | Kind::Reference => 1,
    }
}

/// What the call sites of one class give, each once it is linked. There is one of these for each
/// class whose code ran, and it lives as long as the VM does, as the class does.
#[derive(Debug)]
pub(crate) struct CallSiteRefs {
    /// By the index of the constant, in order: most classes have none, or a few.
    sites: Box<[(u16, OnceLock<Given>)]>,
}

impl CallSiteRefs {
    /// For a class with a constant for a call site at each of `indexes`, which are in order.
    pub(crate) fn new(indexes: impl IntoIterator<Item = usize>) -> Self {
        let sites = indexes
            .into_iter()
            .map(|index| (index as u16, OnceLock::new()));
        Self {
            sites: sites.collect(),
        }
    }

    fn site(&self, index: u16) -> Option<&OnceLock<Given>> {
        let at = self.sites.binary_search_by_key(&index, |(index, _)| *index);
        Some(&self.sites[at.ok()?].1)
    }

    /// What the call site that the constant at `index` names gives. `None` if it is not linked
    /// yet, and for a constant that names none.
    pub(crate) fn get(&self, index: u16) -> Option<&Given> {
        self.site(index)?.get()
    }

    /// Keeps `given` for the constant at `index`. What is kept stays: of two threads that link
    /// a call site at once, both come with what the first one linked it to.
    pub(crate) fn keep(&self, index: u16, given: Given) {
        if let Some(site) = self.site(index) {
            let _ = site.set(given);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vm::heap::layout::testing::layout;

    const CLASS: &str = "Lambda";

    fn of_three_fields() -> &'static Layout {
        let fields: &[(&str, &str)] = &[
            ("arg$1", "Ljava/lang/Object;"),
            ("arg$2", "J"),
            ("arg$3", "I"),
        ];
        layout(990_300, 40, &[(CLASS, fields)])
    }

    fn field(name: &str) -> Field {
        of_three_fields().declared_field(CLASS, name).unwrap()
    }

    #[test]
    fn should_keep_what_a_call_site_gives() {
        let refs = CallSiteRefs::new([3, 7, 300]);
        assert!(refs.get(7).is_none());
        refs.keep(7, Given::Object(41));
        refs.keep(300, Given::ByTheHandle);
        assert!(matches!(refs.get(7), Some(Given::Object(41))));
        assert!(matches!(refs.get(300), Some(Given::ByTheHandle)));
        assert!(refs.get(3).is_none());
        // the first one stays
        refs.keep(7, Given::Object(42));
        assert!(matches!(refs.get(7), Some(Given::Object(41))));
        // a constant that names no call site keeps nothing
        refs.keep(4, Given::Object(1));
        assert!(refs.get(4).is_none());
        let none = CallSiteRefs::new([]);
        none.keep(0, Given::Object(1));
        assert!(none.get(0).is_none());
    }

    #[test]
    fn should_make_an_object_with_the_arguments_in_its_fields() {
        let fields = vec![
            (0, field("arg$1")),
            (1, field("arg$2")),
            (3, field("arg$3")),
        ];
        let captured = Captured::new(of_three_fields(), 4, fields).unwrap();
        let instance = captured
            .instance(&[77, 0x89AB_CDEF_u32 as i32, 0x0123_4567, -5])
            .unwrap();
        assert_eq!(instance.load(field("arg$1").word), Some(77));
        assert_eq!(
            instance.load(field("arg$2").word),
            Some(0x0123_4567_89AB_CDEF)
        );
        // the upper half of a narrow field is zero
        assert_eq!(instance.load(field("arg$3").word), Some(0xFFFF_FFFB));
        // and none of fewer arguments than it takes
        assert!(captured.instance(&[77, 1, 2]).is_none());
    }

    #[test]
    fn should_refuse_a_field_that_no_argument_is_for() {
        let of = of_three_fields();
        assert!(Captured::new(of, 1, vec![(0, field("arg$1"))]).is_some());
        assert!(Captured::new(of, 1, vec![(1, field("arg$1"))]).is_none());
        // a `long` takes two chunks
        assert!(Captured::new(of, 1, vec![(0, field("arg$2"))]).is_none());
        assert!(Captured::new(of, 2, vec![(0, field("arg$2"))]).is_some());
    }
}
