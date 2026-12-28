//! The boxes of primitive values: the eight classes of `java.lang` that hold one.
//!
//! Where Java takes an `Object`, a primitive value goes in a box: an `int` in an `Integer`.
//! A call by reflection takes its arguments so and gives its result so, and a method handle
//! does it with a value that its type converts. There the VM opens and makes the boxes itself.
//!
//! - A box is **opened** by a read of its field `value`, whose word is found once
//!   ([`KnownField`]). The class of the box tells the type of the value. A wrapper knows the
//!   id of its class from the first box of it, so no class is loaded to tell that an object
//!   is not a box.
//! - A box is **made** by the `valueOf` of its class, as `javac` makes one. It gives the one
//!   box that the class keeps for a small value (JLS §5.1.7), so it is a run of Java code.
//!   The method is found once, when its class is initialized.
//!
//! A value out of a box goes as a value of its own type or of a wider one (JLS §5.1.2), and
//! of no other type.

use crate::vm::error::{Error, Result};
use crate::vm::execution_engine::executor::Executor;
use crate::vm::execution_engine::static_init::StaticInit;
use crate::vm::heap::heap::HEAP;
use crate::vm::heap::java_instance::ClassKey;
use crate::vm::method_area::java_method::JavaMethod;
use crate::vm::method_area::known_field::KnownField;
use crate::vm::method_area::loaded_classes::CLASSES;
use crate::vm::stack::stack_value::StackValueKind;
use jdescriptor::TypeDescriptor;
use once_cell::sync::OnceCell;
use std::sync::Arc;

/// A primitive type that has values: each one but `void`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Primitive {
    Boolean,
    Byte,
    Char,
    Short,
    Int,
    Long,
    Float,
    Double,
}

impl Primitive {
    /// The primitive type `descriptor` is of; `None` for a class, an array and `void`.
    pub(crate) fn of(descriptor: &TypeDescriptor) -> Option<Self> {
        Some(match descriptor {
            TypeDescriptor::Boolean => Primitive::Boolean,
            TypeDescriptor::Byte => Primitive::Byte,
            TypeDescriptor::Char => Primitive::Char,
            TypeDescriptor::Short => Primitive::Short,
            TypeDescriptor::Integer => Primitive::Int,
            TypeDescriptor::Long => Primitive::Long,
            TypeDescriptor::Float => Primitive::Float,
            TypeDescriptor::Double => Primitive::Double,
            TypeDescriptor::Void | TypeDescriptor::Array(..) | TypeDescriptor::Object(_) => {
                return None
            }
        })
    }

    /// The primitive type whose values the class `class_name` boxes; `None` for any other
    /// class.
    pub(crate) fn boxed_by(class_name: &str) -> Option<Self> {
        let wrapper = WRAPPERS.iter().find(|wrapper| wrapper.class == class_name);
        wrapper.map(|wrapper| wrapper.of)
    }

    /// The type as a descriptor has it.
    pub(crate) fn descriptor(self) -> TypeDescriptor {
        match self {
            Primitive::Boolean => TypeDescriptor::Boolean,
            Primitive::Byte => TypeDescriptor::Byte,
            Primitive::Char => TypeDescriptor::Char,
            Primitive::Short => TypeDescriptor::Short,
            Primitive::Int => TypeDescriptor::Integer,
            Primitive::Long => TypeDescriptor::Long,
            Primitive::Float => TypeDescriptor::Float,
            Primitive::Double => TypeDescriptor::Double,
        }
    }

    /// The class that boxes the values of the type.
    pub(crate) fn wrapper_class(self) -> &'static str {
        self.wrapper().class
    }

    fn wrapper(self) -> &'static Wrapper {
        &WRAPPERS[self as usize]
    }

    /// Whether a value of the type goes as one of the type `to`: the types are the same, or
    /// a widening primitive conversion takes the first to the second (JLS §5.1.2).
    pub(crate) fn widens_to(self, to: Primitive) -> bool {
        use Primitive::*;
        match (self, to) {
            _ if self == to => true,
            (Byte, Short) => true,
            (Byte | Short | Char, Int) => true,
            (Byte | Short | Char | Int, Long) => true,
            (Byte | Short | Char | Int | Long, Float) => true,
            (Byte | Short | Char | Int | Long | Float, Double) => true,
            _ => false,
        }
    }

    /// Whether a value of the type takes a whole word of an object, and two chunks of a frame.
    fn is_wide(self) -> bool {
        matches!(self, Primitive::Long | Primitive::Double)
    }

    /// The value of the type that has the bits `bits`: the lower half of them for a type
    /// that is not wide.
    fn value_of_bits(self, bits: i64) -> StackValueKind {
        match self {
            Primitive::Long => StackValueKind::I64(bits),
            Primitive::Double => StackValueKind::F64(f64::from_bits(bits as u64)),
            Primitive::Float => StackValueKind::F32(f32::from_bits(bits as u32)),
            _ => StackValueKind::I32(bits as i32),
        }
    }
}

/// A class whose instances box the values of a primitive type.
struct Wrapper {
    of: Primitive,
    class: &'static str,
    /// The field of a box that holds its value.
    value: KnownField,
    /// The static method that gives the box of a value, by its name and its descriptor.
    value_of: &'static str,
    /// The id of the class, known from the first box of it that was opened.
    klass_id: OnceCell<usize>,
    /// The method `value_of` names, kept once the class is initialized.
    boxing: OnceCell<Arc<JavaMethod>>,
}

/// The wrappers, in the order of [`Primitive`].
static WRAPPERS: [Wrapper; 8] = [
    Wrapper::new(
        Primitive::Boolean,
        "java/lang/Boolean",
        "valueOf:(Z)Ljava/lang/Boolean;",
    ),
    Wrapper::new(
        Primitive::Byte,
        "java/lang/Byte",
        "valueOf:(B)Ljava/lang/Byte;",
    ),
    Wrapper::new(
        Primitive::Char,
        "java/lang/Character",
        "valueOf:(C)Ljava/lang/Character;",
    ),
    Wrapper::new(
        Primitive::Short,
        "java/lang/Short",
        "valueOf:(S)Ljava/lang/Short;",
    ),
    Wrapper::new(
        Primitive::Int,
        "java/lang/Integer",
        "valueOf:(I)Ljava/lang/Integer;",
    ),
    Wrapper::new(
        Primitive::Long,
        "java/lang/Long",
        "valueOf:(J)Ljava/lang/Long;",
    ),
    Wrapper::new(
        Primitive::Float,
        "java/lang/Float",
        "valueOf:(F)Ljava/lang/Float;",
    ),
    Wrapper::new(
        Primitive::Double,
        "java/lang/Double",
        "valueOf:(D)Ljava/lang/Double;",
    ),
];

impl Wrapper {
    const fn new(of: Primitive, class: &'static str, value_of: &'static str) -> Self {
        Self {
            of,
            class,
            value: KnownField::new(class, "value"),
            value_of,
            klass_id: OnceCell::new(),
            boxing: OnceCell::new(),
        }
    }

    /// The wrapper that the class of the id `klass_id` is, if it is one. The first time a
    /// class is asked about, its name tells; after that, a wrapper is known by its id.
    fn of_class(klass_id: usize) -> Result<Option<&'static Wrapper>> {
        let known = |wrapper: &&Wrapper| wrapper.klass_id.get() == Some(&klass_id);
        if let Some(wrapper) = WRAPPERS.iter().find(known) {
            return Ok(Some(wrapper));
        }

        let klass = CLASSES.get_by_id(klass_id)?;
        let named = |wrapper: &&Wrapper| wrapper.class == klass.this_class_name().as_str();
        let wrapper = WRAPPERS.iter().find(named);
        if let Some(wrapper) = wrapper {
            // another thread can have set it in the meantime, to the same id
            let _ = wrapper.klass_id.set(klass_id);
        }
        Ok(wrapper)
    }

    /// The value in the box `reference` refers to, which is of this class.
    fn value_in(&self, reference: i32) -> Result<StackValueKind> {
        let bits = if self.of.is_wide() {
            self.value.long(reference)?
        } else {
            self.value.int(reference)? as i64
        };
        Ok(self.of.value_of_bits(bits))
    }

    /// The method that makes a box, with its class initialized (JVMS §5.5).
    ///
    /// The method is kept only when the class is initialized for good. Until then each call
    /// asks for the initialization again, so a thread waits while another thread runs the
    /// initializer. The class is made ready before the method goes in its cell, and not in
    /// the initializer of the cell: an initializer of a class is Java code.
    fn boxing(&self) -> Result<Arc<JavaMethod>> {
        if let Some(kept) = self.boxing.get() {
            return Ok(Arc::clone(kept));
        }

        let klass = CLASSES.get(self.class)?;
        StaticInit::initialize_java_class(&klass)?;
        let found = klass.get_method(self.value_of)?;
        if StaticInit::is_initialized(&klass) {
            let _ = self.boxing.set(Arc::clone(&found));
        }
        Ok(found)
    }
}

/// The value in the box `reference` refers to, with its type. `None` if the object is not a
/// box, or `reference` is null.
pub(crate) fn opened(reference: i32) -> Result<Option<(Primitive, StackValueKind)>> {
    let Some(ClassKey::Instance(klass_id)) = HEAP.class_key(reference) else {
        return Ok(None);
    };
    let Some(wrapper) = Wrapper::of_class(klass_id)? else {
        return Ok(None);
    };
    let value = wrapper.value_in(reference)?;
    Ok(Some((wrapper.of, value)))
}

/// The value in the box `reference` refers to, as a value of the type `to`. `None` if the
/// object is not a box of a value that goes as one of that type, or `reference` is null.
pub(crate) fn unboxed(reference: i32, to: Primitive) -> Result<Option<StackValueKind>> {
    Ok(match opened(reference)? {
        Some((of, value)) if of.widens_to(to) => Some(widened(value, to)),
        _ => None,
    })
}

/// `value`, of a primitive type that [widens to](Primitive::widens_to) the type `to`, as a
/// value of that type.
///
/// A `boolean`, a `byte`, a `char` and a `short` are an `int` in a frame already, with the
/// sign that the type gives them. So only a step to `long`, `float` or `double` changes the
/// value.
pub(crate) fn widened(value: StackValueKind, to: Primitive) -> StackValueKind {
    match (value, to) {
        (StackValueKind::I32(int), Primitive::Long) => StackValueKind::I64(int as i64),
        (StackValueKind::I32(int), Primitive::Float) => StackValueKind::F32(int as f32),
        (StackValueKind::I32(int), Primitive::Double) => StackValueKind::F64(int as f64),
        (StackValueKind::I64(long), Primitive::Float) => StackValueKind::F32(long as f32),
        (StackValueKind::I64(long), Primitive::Double) => StackValueKind::F64(long as f64),
        (StackValueKind::F32(float), Primitive::Double) => StackValueKind::F64(float as f64),
        (value, _) => value,
    }
}

/// A box of `value`, which is of the type `of`: what the `valueOf` of the wrapper gives.
pub(crate) fn boxed(of: Primitive, value: StackValueKind) -> Result<i32> {
    let wrapper = of.wrapper();
    let made = Executor::invoke_method(&wrapper.boxing()?, &[value])?;
    made.first().copied().ok_or_else(|| {
        Error::new_execution(&format!("{}.valueOf returned nothing", wrapper.class))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use jdescriptor::MethodDescriptor;

    const ALL: [Primitive; 8] = [
        Primitive::Boolean,
        Primitive::Byte,
        Primitive::Char,
        Primitive::Short,
        Primitive::Int,
        Primitive::Long,
        Primitive::Float,
        Primitive::Double,
    ];

    fn told(value: StackValueKind) -> String {
        format!("{value:?}")
    }

    #[test]
    fn should_have_a_wrapper_for_each_primitive_type() {
        for primitive in ALL {
            // the table is read by the number of the type
            let wrapper = primitive.wrapper();
            assert_eq!(wrapper.of, primitive);
            assert_eq!(primitive.wrapper_class(), wrapper.class);
            assert_eq!(Primitive::boxed_by(wrapper.class), Some(primitive));
            assert_eq!(Primitive::of(&primitive.descriptor()), Some(primitive));

            // its valueOf takes a value of the type and gives a box of the class
            let (name, descriptor) = wrapper.value_of.split_once(':').unwrap();
            assert_eq!(name, "valueOf");
            let descriptor: MethodDescriptor = descriptor.parse().unwrap();
            assert_eq!(descriptor.parameter_types(), &[primitive.descriptor()]);
            assert_eq!(
                descriptor.return_type(),
                &TypeDescriptor::Object(wrapper.class.to_string())
            );
        }
    }

    #[test]
    fn should_tell_a_primitive_type_from_what_has_no_box() {
        assert_eq!(Primitive::of(&TypeDescriptor::Void), None);
        let string = TypeDescriptor::Object("java/lang/String".to_string());
        assert_eq!(Primitive::of(&string), None);
        let ints = TypeDescriptor::Array(Box::new(TypeDescriptor::Integer), 1);
        assert_eq!(Primitive::of(&ints), None);

        assert_eq!(Primitive::boxed_by("java/lang/Number"), None);
        assert_eq!(Primitive::boxed_by("java/lang/Object"), None);
        assert_eq!(Primitive::boxed_by("Integer"), None);
        assert_eq!(Primitive::boxed_by("I"), None);
    }

    #[test]
    fn should_widen_only_as_java_does() {
        // JLS §5.1.2: a row is the type of the value, in the order of `ALL`, and a column
        // the type that is asked for
        let goes = [
            "Z.......", // boolean
            ".B.SIJFD", // byte
            "..C.IJFD", // char
            "...SIJFD", // short
            "....IJFD", // int
            ".....JFD", // long
            "......FD", // float
            ".......D", // double
        ];
        for (from, row) in ALL.into_iter().zip(goes) {
            for (to, cell) in ALL.into_iter().zip(row.chars()) {
                assert_eq!(from.widens_to(to), cell != '.', "{from:?} to {to:?}");
            }
        }
    }

    #[test]
    fn should_give_a_value_as_one_of_a_wider_type() {
        use StackValueKind::*;
        assert_eq!(told(widened(I32(-5), Primitive::Long)), "I64(-5)");
        assert_eq!(told(widened(I32(97), Primitive::Double)), "F64(97.0)");
        // an int and a long have more digits than a float holds
        assert_eq!(
            told(widened(I32(16_777_217), Primitive::Float)),
            "F32(16777216.0)"
        );
        assert_eq!(
            told(widened(I64(i64::MAX), Primitive::Float)),
            told(F32(9.223_372e18))
        );
        assert_eq!(
            told(widened(I64((1 << 53) + 1), Primitive::Double)),
            "F64(9007199254740992.0)"
        );
        assert_eq!(told(widened(F32(1.25), Primitive::Double)), "F64(1.25)");

        // the same type, and a step between types that an int holds: the value as it is
        assert_eq!(told(widened(I32(-1), Primitive::Int)), "I32(-1)");
        assert_eq!(told(widened(I32(-1), Primitive::Short)), "I32(-1)");
        assert_eq!(
            told(widened(I64(1 << 40), Primitive::Long)),
            "I64(1099511627776)"
        );
        assert_eq!(told(widened(F64(0.5), Primitive::Double)), "F64(0.5)");
        assert_eq!(told(widened(F32(0.5), Primitive::Float)), "F32(0.5)");
    }

    #[test]
    fn should_read_a_value_out_of_the_bits_of_a_word() {
        assert_eq!(told(Primitive::Int.value_of_bits(-7)), "I32(-7)");
        assert_eq!(told(Primitive::Byte.value_of_bits(-128)), "I32(-128)");
        assert_eq!(told(Primitive::Char.value_of_bits(0xFFFF)), "I32(65535)");
        assert_eq!(told(Primitive::Boolean.value_of_bits(1)), "I32(1)");
        // what is above the lower half of the word is not of a narrow value
        let int_in_a_word = 0xFFFF_FFFF_u32 as i64;
        assert_eq!(told(Primitive::Int.value_of_bits(int_in_a_word)), "I32(-1)");
        let float_in_a_word = 2.5_f32.to_bits() as i64;
        assert_eq!(
            told(Primitive::Float.value_of_bits(float_in_a_word)),
            "F32(2.5)"
        );

        assert_eq!(
            told(Primitive::Long.value_of_bits(i64::MIN)),
            "I64(-9223372036854775808)"
        );
        let double_in_a_word = (-0.125_f64).to_bits() as i64;
        assert_eq!(
            told(Primitive::Double.value_of_bits(double_in_a_word)),
            "F64(-0.125)"
        );

        assert!(Primitive::Long.is_wide() && Primitive::Double.is_wide());
        let narrow = ALL.into_iter().filter(|primitive| !primitive.is_wide());
        assert_eq!(narrow.count(), 6);
    }
}
