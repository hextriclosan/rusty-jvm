use jdescriptor::TypeDescriptor;
use libffi::middle::Arg;
use std::ffi::c_void;

#[derive(Clone, Copy)]
pub(super) enum ArgStorage {
    I32(i32),
    I64(i64),
    F32(f32),
    F64(f64),
    I8(i8),
    I16(i16),
    U16(u16),
    U8(u8),
    Ptr(*mut c_void),
}

impl ArgStorage {
    pub(super) fn as_arg(&self) -> Arg<'_> {
        match self {
            ArgStorage::I32(v) => Arg::new(v),
            ArgStorage::I64(v) => Arg::new(v),
            ArgStorage::F32(v) => Arg::new(v),
            ArgStorage::F64(v) => Arg::new(v),
            ArgStorage::I8(v) => Arg::new(v),
            ArgStorage::I16(v) => Arg::new(v),
            ArgStorage::U16(v) => Arg::new(v),
            ArgStorage::U8(v) => Arg::new(v),
            ArgStorage::Ptr(v) => Arg::new(v),
        }
    }
}

/// Puts the arguments of a native method in `storage` as libffi takes them, from `args` as the
/// VM holds them and their `types`: the receiver of an instance method first, and then one for
/// each type. A reference becomes what `to_reference` makes of it. `storage` has room for just
/// these.
pub(super) fn fill_args(
    storage: &mut [ArgStorage],
    args: &[i32],
    types: &[TypeDescriptor],
    is_static: bool,
    to_reference: impl Fn(i32) -> *mut c_void,
) {
    let mut storage = Filled { storage, filled: 0 };

    let mut i = 0;

    if !is_static {
        let obj_ref = args[i];
        i += 1;
        storage.push(ArgStorage::Ptr(to_reference(obj_ref)));
    }

    // todo: rework by analogy to StackValue/StackValueKind
    for t in types {
        match t {
            TypeDescriptor::Integer => {
                let v = args[i];
                storage.push(ArgStorage::I32(v));
                i += 1;
            }

            TypeDescriptor::Float => {
                let v = f32::from_bits(args[i] as u32);
                storage.push(ArgStorage::F32(v));
                i += 1;
            }

            TypeDescriptor::Byte => {
                storage.push(ArgStorage::I8(args[i] as i8));
                i += 1;
            }

            TypeDescriptor::Short => {
                storage.push(ArgStorage::I16(args[i] as i16));
                i += 1;
            }

            TypeDescriptor::Char => {
                storage.push(ArgStorage::U16(args[i] as u16));
                i += 1;
            }

            TypeDescriptor::Boolean => {
                storage.push(ArgStorage::U8(args[i] as u8));
                i += 1;
            }

            TypeDescriptor::Long => {
                let low = args[i] as u32;
                let high = args[i + 1] as u32;
                let v = ((high as u64) << 32 | (low as u64)) as i64;

                storage.push(ArgStorage::I64(v));
                i += 2;
            }

            TypeDescriptor::Double => {
                let low = args[i] as u32;
                let high = args[i + 1] as u32;
                let bits = (high as u64) << 32 | low as u64;

                storage.push(ArgStorage::F64(f64::from_bits(bits)));
                i += 2;
            }

            TypeDescriptor::Object(_) | TypeDescriptor::Array(_, _) => {
                storage.push(ArgStorage::Ptr(to_reference(args[i])));
                i += 1;
            }

            TypeDescriptor::Void => unreachable!(),
        }
    }
}

/// Room for the arguments, filled from its start on.
struct Filled<'a> {
    storage: &'a mut [ArgStorage],
    filled: usize,
}

impl Filled<'_> {
    fn push(&mut self, argument: ArgStorage) {
        self.storage[self.filled] = argument;
        self.filled += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The arguments in the order of the descriptor, each as wide as its type, the receiver of
    /// an instance method before them.
    #[test]
    fn should_put_every_argument_in_its_place() {
        let types: Vec<TypeDescriptor> = [
            "I",
            "J",
            "F",
            "D",
            "B",
            "S",
            "C",
            "Z",
            "Ljava/lang/Object;",
            "[I",
        ]
        .iter()
        .map(|descriptor| descriptor.parse().unwrap())
        .collect();
        let long = 0x1_0000_0005_i64;
        let double = (-1.5f64).to_bits();
        // as the VM holds them: a value of two chunks is the lower one first
        let args = [
            77, // the receiver
            -7,
            long as i32,
            (long >> 32) as i32,
            2.5f32.to_bits() as i32,
            double as i32,
            (double >> 32) as i32,
            -128,
            -32768,
            0xffff,
            1,
            41,
            42,
        ];
        let to_reference = |reference: i32| (reference as usize + 1000) as *mut c_void;

        let mut storage = [ArgStorage::I32(0); 11];
        fill_args(&mut storage, &args, &types, false, to_reference);
        assert!(matches!(storage[0], ArgStorage::Ptr(receiver) if receiver as usize == 1077));
        assert!(matches!(storage[1], ArgStorage::I32(-7)));
        assert!(matches!(storage[2], ArgStorage::I64(value) if value == long));
        assert!(matches!(storage[3], ArgStorage::F32(value) if value == 2.5));
        assert!(matches!(storage[4], ArgStorage::F64(value) if value == -1.5));
        assert!(matches!(storage[5], ArgStorage::I8(-128)));
        assert!(matches!(storage[6], ArgStorage::I16(-32768)));
        assert!(matches!(storage[7], ArgStorage::U16(0xffff)));
        assert!(matches!(storage[8], ArgStorage::U8(1)));
        assert!(matches!(storage[9], ArgStorage::Ptr(object) if object as usize == 1041));
        assert!(matches!(storage[10], ArgStorage::Ptr(array) if array as usize == 1042));

        // a static method has no receiver, and its arguments start where that would be
        let mut storage = [ArgStorage::I32(0); 10];
        fill_args(&mut storage, &args[1..], &types, true, to_reference);
        assert!(matches!(storage[0], ArgStorage::I32(-7)));
        assert!(matches!(storage[9], ArgStorage::Ptr(array) if array as usize == 1042));
    }
}
