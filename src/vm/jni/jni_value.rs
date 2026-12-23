use crate::vm::helper::{i64_to_vec, vec_to_i64};
use crate::vm::jni::handles;
use crate::vm::stack::stack_value::StackValue;
use jni_sys::{jboolean, jbyte, jchar, jdouble, jfloat, jint, jlong, jobject, jshort, jvalue};

pub trait JNIValue: Default {
    /// The value for native code, from how the VM holds it. An object comes as a new local
    /// reference to it.
    fn from_vec(v: &[i32]) -> Self;
    /// The value as the VM holds it, from native code. A reference comes as the object it is to.
    fn to_vec(&self) -> Vec<i32>;
    /// The value as the variadic calls of `variadic.c` return it. Like HotSpot's `JavaValue`, a
    /// value narrower than `jint` comes widened into `i`, so a method returning a `short` gives
    /// `CallIntMethod` the same value as `CallShortMethod`.
    fn to_jvalue(&self) -> jvalue;
}

/// A `jvalue` with `set` applied to it, and every byte that `set` leaves zero.
fn jvalue_with(set: impl FnOnce(&mut jvalue)) -> jvalue {
    let mut value = jvalue { j: 0 };
    set(&mut value);
    value
}

impl JNIValue for jobject {
    fn from_vec(v: &[i32]) -> Self {
        handles::new_local(v[0])
    }

    fn to_vec(&self) -> Vec<i32> {
        vec![handles::resolve(*self)]
    }

    fn to_jvalue(&self) -> jvalue {
        jvalue_with(|value| value.l = *self)
    }
}

impl JNIValue for jboolean {
    fn from_vec(v: &[i32]) -> Self {
        v[0] != 0
    }

    fn to_vec(&self) -> Vec<i32> {
        vec![if *self { 1 } else { 0 }]
    }

    fn to_jvalue(&self) -> jvalue {
        jvalue_with(|value| value.i = *self as jint)
    }
}

impl JNIValue for jbyte {
    fn from_vec(v: &[i32]) -> Self {
        v[0] as jbyte
    }

    fn to_vec(&self) -> Vec<i32> {
        vec![*self as i32]
    }

    fn to_jvalue(&self) -> jvalue {
        jvalue_with(|value| value.i = *self as jint)
    }
}

impl JNIValue for jchar {
    fn from_vec(v: &[i32]) -> Self {
        v[0] as jchar
    }

    fn to_vec(&self) -> Vec<i32> {
        vec![*self as i32]
    }

    fn to_jvalue(&self) -> jvalue {
        jvalue_with(|value| value.i = *self as jint)
    }
}

impl JNIValue for jshort {
    fn from_vec(v: &[i32]) -> Self {
        v[0] as jshort
    }

    fn to_vec(&self) -> Vec<i32> {
        vec![*self as i32]
    }

    fn to_jvalue(&self) -> jvalue {
        jvalue_with(|value| value.i = *self as jint)
    }
}

impl JNIValue for jint {
    fn from_vec(v: &[i32]) -> Self {
        v[0] as jint
    }

    fn to_vec(&self) -> Vec<i32> {
        vec![(*self)]
    }

    fn to_jvalue(&self) -> jvalue {
        jvalue_with(|value| value.i = *self)
    }
}

impl JNIValue for jlong {
    fn from_vec(v: &[i32]) -> Self {
        vec_to_i64(v)
    }

    fn to_vec(&self) -> Vec<i32> {
        i64_to_vec(*self)
    }

    fn to_jvalue(&self) -> jvalue {
        jvalue_with(|value| value.j = *self)
    }
}

impl JNIValue for jfloat {
    fn from_vec(v: &[i32]) -> Self {
        let value: i32 = JNIValue::from_vec(v);
        f32::from_bits(value as u32)
    }

    fn to_vec(&self) -> Vec<i32> {
        vec![self.to_bits() as i32]
    }

    fn to_jvalue(&self) -> jvalue {
        jvalue_with(|value| value.f = *self)
    }
}

impl JNIValue for jdouble {
    fn from_vec(v: &[i32]) -> Self {
        let value: i64 = JNIValue::from_vec(v);
        f64::from_bits(value as u64)
    }

    fn to_vec(&self) -> Vec<i32> {
        StackValue::to_vec(&(self.to_bits() as i64))
    }

    fn to_jvalue(&self) -> jvalue {
        jvalue_with(|value| value.d = *self)
    }
}

impl JNIValue for () {
    fn from_vec(_v: &[i32]) -> Self {}

    fn to_vec(&self) -> Vec<i32> {
        vec![]
    }

    fn to_jvalue(&self) -> jvalue {
        jvalue_with(|_| ())
    }
}
