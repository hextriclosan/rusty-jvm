use crate::vm::commons::tables::{DashMap, HashMap};
use crate::vm::error::{Error, Result};
use crate::vm::execution_engine::dynamic_constant;
use crate::vm::execution_engine::executor::Executor;
use crate::vm::execution_engine::static_init::StaticInit;
use crate::vm::execution_engine::string_pool_helper::StringPoolHelper;
use crate::vm::heap::heap::HEAP;
use crate::vm::helper::{clazz_ref, i64_to_vec, vec_to_i64};
use crate::vm::method_area::asking_loader::asking_loader;
use crate::vm::method_area::boxes::{self, Primitive};
use crate::vm::method_area::instance_checker::InstanceChecker;
use crate::vm::method_area::java_class::JavaClass;
use crate::vm::method_area::loaded_classes::CLASSES;
use crate::vm::method_area::primitives_helper::name_of_type;
use crate::vm::method_area::raw_attributes::DynamicConstant;
use crate::vm::stack::slot::Slot;
use crate::vm::system_native::method_handle_natives::types::ReferenceKind;
use jclassmodel::constant_pool::{ConstantPoolLookup, ConstantTag};
use std::sync::RwLock;

type CPoolIndex = u16;
/// A resolved constant, cached as the chunks it occupies.
///
/// `ldc2_w` constants are `long`/`double`, whose two halves are stored as [`LdcConstant::Int`]
/// because only their raw bits are ever read back ([`LdcResolutionManager::constants_to_i64`]).
type Value = Vec<LdcConstant>;

/// A resolved constant-pool constant, with enough of its kind kept to serve every consumer.
///
/// `ldc` needs to know only whether the result is a reference, which a [`Slot`] would express. A
/// bootstrap argument needs more: passed to a bootstrap method it is an `Object`, so a numeric
/// constant has to be boxed first — and `Integer` and `Float` box differently while being
/// indistinguishable once both are 32 raw bits. Collapsing them early is what made primitive
/// bootstrap arguments reach `[Ljava/lang/Object;` as bare bits.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum LdcConstant {
    Int(i32),
    Float(f32),
    /// A `String`, `Class`, `MethodType` or `MethodHandle` entry, already resolved to a heap
    /// reference, or the object that a bootstrap method computed.
    Reference(i32),
}

impl LdcConstant {
    /// The operand-stack slot this constant occupies, tagged when it is a reference.
    pub(crate) fn slot(&self) -> Slot {
        match self {
            LdcConstant::Int(value) => Slot::Value(*value),
            LdcConstant::Float(value) => Slot::Value(value.to_bits() as i32),
            LdcConstant::Reference(reference) => Slot::Ref(*reference),
        }
    }

    /// The raw 32 bits, for callers that only move the value around.
    pub(crate) fn raw(&self) -> i32 {
        self.slot().value()
    }
}

#[derive(Debug, Default)]
pub struct LdcResolutionManager {
    cache: RwLock<HashMap<String, HashMap<CPoolIndex, Value>>>,
    /// What the dynamic constants threw that could not be computed, by the class and the index.
    failures: DashMap<(Box<str>, CPoolIndex), i32>,
}

impl LdcResolutionManager {
    /// The objects the constants resolved so far are: strings, classes, method types and method
    /// handles, which the cache may be the only one to hold. So are the errors of those that
    /// could not be computed.
    pub(crate) fn references(&self) -> Result<Vec<i32>> {
        Ok(self
            .cache
            .read()?
            .values()
            .flat_map(|constants| constants.values().flatten())
            .filter_map(|constant| match constant {
                LdcConstant::Reference(reference) => Some(*reference),
                _ => None,
            })
            .chain(self.failures.iter().map(|failure| *failure))
            .collect())
    }

    pub fn resolve_ldc(&self, current_class_name: &str, cpoolindex: u16) -> Result<LdcConstant> {
        if let Some(Some(value)) = self
            .cache
            .read()?
            .get(current_class_name)
            .map(|map| map.get(&cpoolindex))
        {
            return Ok(value[0]);
        }

        let java_class = CLASSES.get(current_class_name)?;
        let constant_pool = java_class.constant_pool();

        // The entry's kind is settled here, where the constant pool still says what it is, and
        // travels with the value from now on.
        let result = if let Some(value) = constant_pool.get_integer(cpoolindex) {
            LdcConstant::Int(value)
        } else if let Some(value) = constant_pool.get_float(cpoolindex) {
            LdcConstant::Float(value)
        } else if let Some(value) = constant_pool.get_string(cpoolindex) {
            LdcConstant::Reference(StringPoolHelper::get_string(&value)?)
        } else if let Some(class_name) = constant_pool.get_class_name(cpoolindex) {
            LdcConstant::Reference(clazz_ref(&class_name)?)
        } else if let Some(method_type) = constant_pool.get_method_type(cpoolindex) {
            LdcConstant::Reference(build_methodtype_ref(&method_type)?)
        } else if let Some((reference_kind, class_name, name, descriptor)) =
            constant_pool.get_method_handle(cpoolindex)
        {
            LdcConstant::Reference(resolve_method_handle(
                current_class_name,
                ReferenceKind::try_from(reference_kind)?,
                &class_name,
                &name,
                &descriptor,
            )?)
        } else if let Some(constant) = java_class.dynamic_constant(cpoolindex) {
            let value = self.resolve_dynamic(&java_class, cpoolindex, constant)?;
            return Self::first(&value, cpoolindex);
        } else {
            return Err(Error::new_constant_pool(&format!(
                "Error resolving ldc: {}",
                cpoolindex
            )));
        };

        // Two threads may resolve a constant at the same time, each to an object of its own.
        // The first one is kept, for good, and both go on with it: what a thread goes on with
        // is what the collector is told of ([`references`](Self::references)), and what an
        // instruction keeps for its later runs.
        let kept = self.keep(current_class_name, cpoolindex, vec![result])?;
        Self::first(&kept, cpoolindex)
    }

    /// Keeps `value` for the constant if nothing is kept for it yet. Returns what is.
    fn keep(&self, current_class_name: &str, cpoolindex: u16, value: Value) -> Result<Value> {
        let mut cache = self.cache.write()?;
        let kept = cache
            .entry(current_class_name.to_string())
            .or_insert_with(HashMap::default)
            .entry(cpoolindex)
            .or_insert(value);
        Ok(kept.clone())
    }

    fn first(value: &Value, cpoolindex: u16) -> Result<LdcConstant> {
        value.first().copied().ok_or_else(|| {
            Error::new_constant_pool(&format!("Nothing kept for the constant {cpoolindex}"))
        })
    }

    /// The value of a constant that a bootstrap method computes (JVMS §5.4.3.6).
    ///
    /// The method runs once: its value is kept as that of any other constant, and an error that
    /// is a `LinkageError` is thrown again at each later load. If threads compute the constant at
    /// the same moment, all of them go on with the value, or the error, that is kept first.
    fn resolve_dynamic(
        &self,
        java_class: &JavaClass,
        cpoolindex: u16,
        constant: &DynamicConstant,
    ) -> Result<Value> {
        let class_name = java_class.this_class_name();
        let of_the_constant = (class_name.as_str().into(), cpoolindex);
        if let Some(failure) = self.failures.get(&of_the_constant).map(|failure| *failure) {
            return Err(Error::uncaught_exception(failure));
        }
        let error = match dynamic_constant::link(java_class, cpoolindex, constant) {
            Ok(value) => return self.keep(class_name, cpoolindex, value),
            Err(error) => error,
        };
        if let Some(thrown) = error.throwable_ref() {
            let thrown_class = HEAP.get_instance_name(thrown)?;
            if InstanceChecker::checkcast(&thrown_class, "java/lang/LinkageError")? {
                let kept = *self.failures.entry(of_the_constant).or_insert(thrown);
                return Err(Error::uncaught_exception(kept));
            }
        }
        Err(error)
    }

    /// The object that a constant is as a static argument of a bootstrap method: the constant
    /// itself, or the box of a number.
    pub(crate) fn resolve_static_argument(
        &self,
        current_class_name: &str,
        cpoolindex: u16,
    ) -> Result<i32> {
        let java_class = CLASSES.get(current_class_name)?;
        let of = match java_class.constant_pool().tag_at(usize::from(cpoolindex)) {
            Some(ConstantTag::Integer) => Some(Primitive::Int),
            Some(ConstantTag::Float) => Some(Primitive::Float),
            Some(ConstantTag::Long) => Some(Primitive::Long),
            Some(ConstantTag::Double) => Some(Primitive::Double),
            // a `boolean` and an `int` are the same 32 bits, and their boxes are not
            Some(ConstantTag::Dynamic) => match java_class.dynamic_constant_name(cpoolindex) {
                Some((_, descriptor)) => Primitive::of(&descriptor.parse()?),
                None => None,
            },
            _ => None,
        };
        let value = match of {
            Some(Primitive::Long) => self.resolve_ldc2_w(current_class_name, cpoolindex)?.into(),
            Some(Primitive::Double) => {
                let bits = self.resolve_ldc2_w(current_class_name, cpoolindex)?;
                f64::from_bits(bits as u64).into()
            }
            _ => match self.resolve_ldc(current_class_name, cpoolindex)? {
                LdcConstant::Int(value) => value.into(),
                LdcConstant::Float(value) => value.into(),
                LdcConstant::Reference(reference) => return Ok(reference),
            },
        };
        match of {
            Some(of) => boxes::boxed(of, value),
            None => Err(Error::new_constant_pool(&format!(
                "The constant {cpoolindex} of {current_class_name} is of no type"
            ))),
        }
    }

    pub fn resolve_ldc2_w(&self, current_class_name: &str, cpoolindex: u16) -> Result<i64> {
        if let Some(Some(value)) = self
            .cache
            .read()?
            .get(current_class_name)
            .map(|map| map.get(&cpoolindex))
        {
            return Ok(Self::constants_to_i64(value));
        }

        let java_class = CLASSES.get(current_class_name)?;
        let constant_pool = java_class.constant_pool();

        let result = if let Some(value) = constant_pool.get_long(cpoolindex) {
            value
        } else if let Some(value) = constant_pool.get_double(cpoolindex) {
            Self::double_to_int(value)
        } else if let Some(constant) = java_class.dynamic_constant(cpoolindex) {
            let value = self.resolve_dynamic(&java_class, cpoolindex, constant)?;
            return Ok(Self::constants_to_i64(&value));
        } else {
            return Err(Error::new_constant_pool(&format!(
                "Error resolving ldc: {}",
                cpoolindex
            )));
        };

        self.cache
            .write()?
            .entry(current_class_name.to_string())
            .or_insert_with(HashMap::default)
            .insert(
                cpoolindex,
                i64_to_vec(result)
                    .into_iter()
                    .map(LdcConstant::Int)
                    .collect(),
            );

        Ok(result)
    }

    /// `ldc2_w` constants are always `long`/`double`, stored as their two raw halves.
    fn constants_to_i64(constants: &[LdcConstant]) -> i64 {
        let raw = constants.iter().map(LdcConstant::raw).collect::<Vec<_>>();
        vec_to_i64(&raw)
    }

    fn double_to_int(value: f64) -> i64 {
        value.to_bits() as i64
    }
}

/// The `MethodType` objects that the VM keeps, one for a descriptor: of the types that a place
/// in the code calls `MethodHandle.invoke` with. Such a place compares the type of each handle
/// it calls with its own, so its own has to be there for as long as the place is.
///
/// The JDK has one `MethodType` object for a type for as long as somebody holds it, and this
/// table holds what it has for good. So a type is the type of a call if it is the same object.
#[derive(Debug, Default)]
pub(crate) struct MethodTypes {
    by_descriptor: DashMap<Box<str>, i32>,
}

impl MethodTypes {
    /// The `MethodType` of `descriptor`: the one that is kept, or else the one that the Java
    /// code of the JDK makes for it, which is kept from then on.
    pub(crate) fn of(&self, descriptor: &str) -> Result<i32> {
        self.of_or(descriptor, || build_methodtype_ref(descriptor))
    }

    /// The `MethodType` that is kept for `descriptor`, or else what `make` makes, which is
    /// kept from then on. `make` runs with no lock of the table held: it runs Java. If two
    /// threads make one at the same moment, the first to keep its own is kept, for both.
    fn of_or(&self, descriptor: &str, make: impl FnOnce() -> Result<i32>) -> Result<i32> {
        if let Some(kept) = self.kept(descriptor) {
            return Ok(kept);
        }
        let made = make()?;
        Ok(*self.by_descriptor.entry(descriptor.into()).or_insert(made))
    }

    fn kept(&self, descriptor: &str) -> Option<i32> {
        self.by_descriptor.get(descriptor).map(|kept| *kept)
    }

    /// The objects that the table keeps: roots of the collector.
    pub(crate) fn references(&self) -> Vec<i32> {
        self.by_descriptor.iter().map(|kept| *kept).collect()
    }
}

/// Builds a reference to a `java.lang.invoke.MethodType` object from a method descriptor string.
///
/// # Arguments
///
/// * `descriptor` - A string slice representing the method descriptor (e.g., "(Ljava/lang/String;)V").
///
/// # Returns
///
/// Returns a `Result<i32>` containing the reference to the created `MethodType` object,
/// or an error if the operation fails.
pub fn build_methodtype_ref(descriptor: &str) -> Result<i32> {
    let string_ref = StringPoolHelper::get_string(descriptor)?;
    let method_type_ref = Executor::invoke_static_method(
        "java/lang/invoke/MethodType",
        "fromMethodDescriptorString:(Ljava/lang/String;Ljava/lang/ClassLoader;)Ljava/lang/invoke/MethodType;",
        &[string_ref.into(), asking_loader().into()],
    )?[0];
    Ok(method_type_ref)
}

/// Resolves a method handle for a given method or field in the JVM.
///
/// # Parameters
/// - `current_class_name`: The name of the class from which the resolution is initiated.
/// - `reference_kind`: The kind of reference (e.g., method invocation, field access) as defined by `ReferenceKind`.
/// - `class_name_to_lookup_in`: The name of the class in which to look up the method or field.
/// - `method_or_field_to_lookup_for`: The name of the method or field to resolve.
/// - `method_or_field_descriptor`: The descriptor string of the method or field (e.g., type signature).
///
/// # Returns
/// Returns `Result<i32>` containing a reference to the resolved method handle object on success,
/// or an error if the resolution fails.
pub fn resolve_method_handle(
    current_class_name: &str,
    reference_kind: ReferenceKind,
    class_name_to_lookup_in: &str,
    method_or_field_to_lookup_for: &str,
    method_or_field_descriptor: &str,
) -> Result<i32> {
    let (lookup_class_name, method_name_lookup_for) = reference_kind.to_findmethod_signature()?;
    let new_lookup = build_lookup_for_class(current_class_name)?;
    let refc = clazz_ref(class_name_to_lookup_in)?;
    let method_name_ref = StringPoolHelper::get_string(method_or_field_to_lookup_for)?;

    let args = match reference_kind {
        ReferenceKind::REF_invokeStatic
        | ReferenceKind::REF_invokeInterface
        | ReferenceKind::REF_invokeVirtual => {
            let method_type_ref = build_methodtype_ref(method_or_field_descriptor)?;
            vec![refc.into(), method_name_ref.into(), method_type_ref.into()]
        }
        ReferenceKind::REF_newInvokeSpecial => {
            let method_type_ref = build_methodtype_ref(method_or_field_descriptor)?;
            vec![refc.into(), method_type_ref.into()]
        }
        ReferenceKind::REF_getField
        | ReferenceKind::REF_getStatic
        | ReferenceKind::REF_putField
        | ReferenceKind::REF_putStatic => {
            let field_type_ref = clazz_ref(name_of_type(method_or_field_descriptor))?;
            vec![refc.into(), method_name_ref.into(), field_type_ref.into()]
        }
        // a method that is called as `invokespecial` calls it from the class of the constant
        ReferenceKind::REF_invokeSpecial => {
            let method_type_ref = build_methodtype_ref(method_or_field_descriptor)?;
            let caller_ref = clazz_ref(current_class_name)?;
            vec![
                refc.into(),
                method_name_ref.into(),
                method_type_ref.into(),
                caller_ref.into(),
            ]
        }
    };
    let method_handle_ref = Executor::invoke_non_static_method(
        lookup_class_name,
        method_name_lookup_for,
        new_lookup,
        &args,
    )?[0];
    Ok(method_handle_ref)
}

/// Constructs a new `java/lang/invoke/MethodHandles$Lookup` object for the specified class.
///
/// This function performs the following steps:
/// 1. Retrieves the `MethodHandles$Lookup` class from the method area.
/// 2. Ensures the class is initialized.
/// 3. Accesses the static `IMPL_LOOKUP` field of the class.
/// 4. Invokes the non-static `in` method on the `IMPL_LOOKUP` object, passing the target class.
///
/// # Parameters
/// - `current_class_name`: The name of the class for which the lookup object should be constructed.
///
/// # Returns
/// Returns `Result<i32>` containing a reference to the new `MethodHandles$Lookup` object on success,
/// or an error if any step fails.
fn build_lookup_for_class(current_class_name: &str) -> Result<i32> {
    let lookup_klass = CLASSES.get("java/lang/invoke/MethodHandles$Lookup")?;
    StaticInit::initialize_java_class(&lookup_klass)?;
    let impl_lookup = lookup_klass
        .static_field("IMPL_LOOKUP")
        .ok_or_else(|| Error::new_execution("Error getting IMPL_LOOKUP field"))?;

    let impl_lookup_ref = impl_lookup.raw_value()?[0];

    let current_clazz = clazz_ref(current_class_name)?;

    let new_lookup = Executor::invoke_non_static_method(
        "java/lang/invoke/MethodHandles$Lookup",
        "in:(Ljava/lang/Class;)Ljava/lang/invoke/MethodHandles$Lookup;",
        impl_lookup_ref,
        &[current_clazz.into()],
    )?[0];
    Ok(new_lookup)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_keep_one_method_type_for_a_descriptor() {
        let types = MethodTypes::default();
        assert_eq!(types.of_or("(I)I", || Ok(41)).unwrap(), 41);
        // kept: nothing is made the next time
        let made_again = || -> Result<i32> { panic!("made again") };
        assert_eq!(types.of_or("(I)I", made_again).unwrap(), 41);
        assert_eq!(types.of_or("(J)I", || Ok(42)).unwrap(), 42);
        assert_eq!(types.of_or("(I)I", || Ok(99)).unwrap(), 41);

        let mut kept = types.references();
        kept.sort_unstable();
        assert_eq!(kept, vec![41, 42]);
    }

    #[test]
    fn should_keep_no_method_type_that_could_not_be_made() {
        let types = MethodTypes::default();
        let failed = types.of_or("(X)I", || Err(Error::new_execution("no such class")));
        assert!(failed.is_err());
        assert!(types.references().is_empty());
        // and makes it the next time it is asked for
        assert_eq!(types.of_or("(X)I", || Ok(7)).unwrap(), 7);
    }

    #[test]
    fn should_keep_the_first_of_two_method_types_made_at_the_same_moment() {
        let types = MethodTypes::default();
        // another thread keeps its own while this one makes one
        let made = types.of_or("()V", || {
            assert_eq!(types.of_or("()V", || Ok(5)).unwrap(), 5);
            Ok(6)
        });
        assert_eq!(made.unwrap(), 5);
        assert_eq!(types.references(), vec![5]);
    }

    /// The distinction the old `i32` representation lost. Both are 32 bits, but one boxes as
    /// `Integer` and the other as `Float`, so collapsing them makes correct boxing impossible.
    #[test]
    fn should_keep_int_and_float_constants_distinct() {
        let one_as_int = LdcConstant::Int(1);
        let one_as_float = LdcConstant::Float(1.0);

        assert_ne!(one_as_int, one_as_float);
        assert_ne!(one_as_int.raw(), one_as_float.raw());
    }

    #[test]
    fn should_place_numeric_constants_in_untagged_slots() {
        assert_eq!(LdcConstant::Int(7).slot(), Slot::Value(7));
        assert_eq!(
            LdcConstant::Float(1.5).slot(),
            Slot::Value(1.5f32.to_bits() as i32)
        );
    }

    #[test]
    fn should_place_resolved_references_in_tagged_slots() {
        assert_eq!(LdcConstant::Reference(9).slot(), Slot::Ref(9));
    }

    /// `ldc` pushes a float as its bit pattern, so the round trip has to be exact.
    #[test]
    fn should_round_trip_a_float_through_its_slot() {
        for value in [0.0f32, -1.5, f32::MIN, f32::MAX, f32::NAN] {
            let bits = LdcConstant::Float(value).slot().value();
            let restored = f32::from_bits(bits as u32);
            assert_eq!(restored.to_bits(), value.to_bits());
        }
    }
}
