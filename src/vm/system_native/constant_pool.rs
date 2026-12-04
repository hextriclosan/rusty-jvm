use crate::vm::error::{Error, Result};
use crate::vm::execution_engine::string_pool_helper::StringPoolHelper;
use crate::vm::heap::heap::HEAP;
use crate::vm::helper::klass;
use crate::vm::method_area::java_class::JavaClass;
use jclassmodel::constant_pool::{ConstantPool, ConstantPoolLookup};
use std::sync::Arc;

/// JDK 25 passes the constant pool holder to every `ConstantPool.*0` native explicitly, while JDK 26+
/// drops that parameter and the natives read it from the (VM-injected) `constantPoolOop` field.
pub(crate) const CONSTANT_POOL_OOP: &str = "constantPoolOop";

/// `jdk.internal.reflect.ConstantPool.getUTF8At0(I)Ljava/lang/String;` (JDK 26+)
pub(crate) fn get_utf8_at0(this: i32, index: i32) -> Result<i32> {
    get_utf8_at0_with_oop(this, constant_pool_oop(this)?, index)
}

/// `jdk.internal.reflect.ConstantPool.getSize0()I` (JDK 26+)
pub(crate) fn get_size0(this: i32) -> Result<i32> {
    get_size0_with_oop(this, constant_pool_oop(this)?)
}

/// `jdk.internal.reflect.ConstantPool.getTagAt0(I)B` (JDK 26+)
pub(crate) fn get_tag_at0(this: i32, index: i32) -> Result<i8> {
    get_tag_at0_with_oop(this, constant_pool_oop(this)?, index)
}

/// `jdk.internal.reflect.ConstantPool.getUTF8At0(Ljava/lang/Object;I)Ljava/lang/String;` (JDK 25)
pub(crate) fn get_utf8_at0_with_oop(_this: i32, oop_ref: i32, index: i32) -> Result<i32> {
    let utf8 = constant_at(oop_ref, index, "utf8", ConstantPool::get_utf8)?;
    let string_ref = StringPoolHelper::get_string(&utf8)?;

    Ok(string_ref)
}

/// `jdk.internal.reflect.ConstantPool.getSize0(Ljava/lang/Object;)I` (JDK 25)
pub(crate) fn get_size0_with_oop(_this: i32, oop_ref: i32) -> Result<i32> {
    let klass = extract_java_class(oop_ref)?;
    Ok(klass.constant_pool().len() as i32)
}

/// `jdk.internal.reflect.ConstantPool.getTagAt0(Ljava/lang/Object;I)B` (JDK 25)
pub(crate) fn get_tag_at0_with_oop(_this: i32, oop_ref: i32, index: i32) -> Result<i8> {
    let klass = extract_java_class(oop_ref)?;

    let tag = klass
        .constant_pool()
        .tag_at(index as usize)
        .ok_or_else(|| {
            Error::new_constant_pool(&format!(
                "error getting tag by cpool index={index} in {}",
                klass.this_class_name()
            ))
        })?;

    Ok(tag.as_u8() as i8)
}

/// `jdk.internal.reflect.ConstantPool.getIntAt0(I)I` (JDK 26+)
pub(crate) fn get_int_at0(this: i32, index: i32) -> Result<i32> {
    get_int_at0_with_oop(this, constant_pool_oop(this)?, index)
}

/// `jdk.internal.reflect.ConstantPool.getLongAt0(I)J` (JDK 26+)
pub(crate) fn get_long_at0(this: i32, index: i32) -> Result<i64> {
    get_long_at0_with_oop(this, constant_pool_oop(this)?, index)
}

/// `jdk.internal.reflect.ConstantPool.getFloatAt0(I)F` (JDK 26+)
pub(crate) fn get_float_at0(this: i32, index: i32) -> Result<f32> {
    get_float_at0_with_oop(this, constant_pool_oop(this)?, index)
}

/// `jdk.internal.reflect.ConstantPool.getDoubleAt0(I)D` (JDK 26+)
pub(crate) fn get_double_at0(this: i32, index: i32) -> Result<f64> {
    get_double_at0_with_oop(this, constant_pool_oop(this)?, index)
}

/// `jdk.internal.reflect.ConstantPool.getIntAt0(Ljava/lang/Object;I)I` (JDK 25)
pub(crate) fn get_int_at0_with_oop(_this: i32, oop_ref: i32, index: i32) -> Result<i32> {
    constant_at(oop_ref, index, "int", ConstantPool::get_integer)
}

/// `jdk.internal.reflect.ConstantPool.getLongAt0(Ljava/lang/Object;I)J` (JDK 25)
pub(crate) fn get_long_at0_with_oop(_this: i32, oop_ref: i32, index: i32) -> Result<i64> {
    constant_at(oop_ref, index, "long", ConstantPool::get_long)
}

/// `jdk.internal.reflect.ConstantPool.getFloatAt0(Ljava/lang/Object;I)F` (JDK 25)
pub(crate) fn get_float_at0_with_oop(_this: i32, oop_ref: i32, index: i32) -> Result<f32> {
    constant_at(oop_ref, index, "float", ConstantPool::get_float)
}

/// `jdk.internal.reflect.ConstantPool.getDoubleAt0(Ljava/lang/Object;I)D` (JDK 25)
pub(crate) fn get_double_at0_with_oop(_this: i32, oop_ref: i32, index: i32) -> Result<f64> {
    constant_at(oop_ref, index, "double", ConstantPool::get_double)
}

/// The constant at `index` of the pool `oop_ref` holds, read by `get`, which answers `None`
/// unless the entry is the `kind` of constant it reads.
fn constant_at<T>(
    oop_ref: i32,
    index: i32,
    kind: &str,
    get: impl Fn(&ConstantPool, u16) -> Option<T>,
) -> Result<T> {
    let klass = extract_java_class(oop_ref)?;
    pool_index(index)
        .and_then(|index| get(klass.constant_pool(), index))
        .ok_or_else(|| {
            Error::new_constant_pool(&format!(
                "error getting {kind} by cpool index={index} in {}",
                klass.this_class_name()
            ))
        })
}

/// `index` as a constant pool numbers its entries, or `None` when no pool can have an entry
/// there. Narrowing it unchecked would wrap it into the pool, onto some other entry.
fn pool_index(index: i32) -> Option<u16> {
    u16::try_from(index).ok()
}

fn constant_pool_oop(this: i32) -> Result<i32> {
    Ok(HEAP.get_object_field_value(
        this,
        "jdk/internal/reflect/ConstantPool",
        CONSTANT_POOL_OOP,
    )?[0])
}

fn extract_java_class(constant_pool_oop_ref: i32) -> Result<Arc<JavaClass>> {
    let clazz_ref = constant_pool_oop_ref; // oop_ref is actually clazz_ref (so far)
    klass(clazz_ref)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_keep_an_index_a_pool_can_have() {
        assert_eq!(Some(0), pool_index(0));
        assert_eq!(Some(7), pool_index(7));
        assert_eq!(Some(u16::MAX), pool_index(65535));
    }

    /// 65543 and -65529 would both become 7 if they were narrowed unchecked.
    #[test]
    fn should_reject_an_index_no_pool_can_have() {
        assert_eq!(None, pool_index(65536));
        assert_eq!(None, pool_index(65543));
        assert_eq!(None, pool_index(-65529));
        assert_eq!(None, pool_index(-1));
    }
}
