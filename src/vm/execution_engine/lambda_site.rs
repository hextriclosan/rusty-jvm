//! What the call site of a lambda gives: found once, where the call site is linked
//! ([`call_site_refs`](crate::vm::method_area::call_site_refs)).

use crate::vm::error::Result;
use crate::vm::execution_engine::opcode::*;
use crate::vm::execution_engine::static_init::StaticInit;
use crate::vm::heap::layout::{Field, Kind};
use crate::vm::method_area::call_site_refs::{Captured, Given};
use crate::vm::method_area::java_class::JavaClass;
use crate::vm::system_native::method_handle_natives::invocation::{
    constant_of, constructor_called_by,
};
use jclassmodel::constant_pool::ConstantPoolLookup;
use std::sync::Arc;

/// The class whose bootstrap methods link the call sites of lambdas.
const LAMBDA_METAFACTORY: &str = "java/lang/invoke/LambdaMetafactory";

/// What a call site gives that a bootstrap method of the class `bootstrap_class` linked to the
/// method handle `handle_ref`, and whose arguments take `chunks` chunks of the operand stack.
///
/// Only the call site of a lambda is looked at: of its handle it is known that the object it
/// returns is the same each time, or that the constructor it calls is of a class of its own.
pub(super) fn given_by(bootstrap_class: &str, handle_ref: i32, chunks: usize) -> Result<Given> {
    if bootstrap_class != LAMBDA_METAFACTORY {
        return Ok(Given::ByTheHandle);
    }
    if chunks == 0 {
        let object = constant_of(handle_ref)?;
        return Ok(object.map_or(Given::ByTheHandle, Given::Object));
    }
    let Some((class, constructor)) = constructor_called_by(handle_ref)? else {
        return Ok(Given::ByTheHandle);
    };
    let Some(code) = constructor.code_context() else {
        return Ok(Given::ByTheHandle);
    };
    let layout = class.layout()?;
    let field = |index| declared_field(&class, index);
    let fields = stores_of(code.bytecode(), field, |index| {
        calls_the_object_constructor(&class, index)
    });
    let captured = fields
        .filter(|_| !layout.has_finalizer())
        .and_then(|fields| Captured::new(layout, chunks, fields));
    let Some(captured) = captured else {
        return Ok(Given::ByTheHandle);
    };
    // the handle initializes the class at its first call, which there is none of now
    StaticInit::initialize_java_class(&class)?;
    Ok(Given::Instance(Arc::new(captured)))
}

/// The field that the constant at `index` of `class` names, if the class declares it itself.
fn declared_field(class: &JavaClass, index: u16) -> Option<Field> {
    let (of_class, name, _) = class.constant_pool().get_full_field_info(index)?;
    let layout = class.layout().ok()?;
    layout.declared_field(&of_class, &name)
}

/// Whether the constant at `index` of `class` is the constructor of `java.lang.Object`.
fn calls_the_object_constructor(class: &JavaClass, index: u16) -> bool {
    let called = class.constant_pool().get_full_method_info(index);
    called.is_some_and(|(of_class, name, descriptor)| {
        of_class == "java/lang/Object" && name == "<init>" && descriptor == "()V"
    })
}

/// The fields that a constructor with the code `code` writes, each with the chunk of the
/// arguments that it takes its value from, if the constructor does nothing else:
///
/// ```text
/// aload_0; invokespecial Object.<init>
/// aload_0; <load of an argument>; putfield     for each field
/// return
/// ```
///
/// `field` finds the field of a constant, and `is_of_object` whether a constant is the
/// constructor of `java.lang.Object`. `None` for a constructor with any other code.
fn stores_of(
    code: &[u8],
    field: impl Fn(u16) -> Option<Field>,
    is_of_object: impl Fn(u16) -> bool,
) -> Option<Vec<(usize, Field)>> {
    let [ALOAD_0, INVOKESPECIAL, high, low, rest @ ..] = code else {
        return None;
    };
    if !is_of_object(u16::from_be_bytes([*high, *low])) {
        return None;
    }
    let mut rest = rest;
    let mut stores = Vec::new();
    loop {
        rest = match rest {
            [RETURN] => return Some(stores),
            [ALOAD_0, rest @ ..] => rest,
            _ => return None,
        };
        let (loaded, local, after) = load(rest)?;
        let [PUTFIELD, high, low, after @ ..] = after else {
            return None;
        };
        let field = field(u16::from_be_bytes([*high, *low]))?;
        // the arguments come after the object, which is the first local
        if field.kind != loaded {
            return None;
        }
        stores.push((local.checked_sub(1)?, field));
        rest = after;
    }
}

/// The load of a local that `code` starts with: what it loads, the local, and the code after it.
fn load(code: &[u8]) -> Option<(Kind, usize, &[u8])> {
    let (op, rest) = code.split_first()?;
    let kind_of = |op: u8| match op {
        ILOAD | FLOAD => Some(Kind::Narrow),
        LLOAD | DLOAD => Some(Kind::Wide),
        ALOAD => Some(Kind::Reference),
        _ => None,
    };
    match *op {
        ILOAD..=ALOAD => {
            let (local, rest) = rest.split_first()?;
            Some((kind_of(*op)?, usize::from(*local), rest))
        }
        // four forms of each of the five, with the local in the instruction
        ILOAD_0..=ALOAD_3 => {
            let form = op - ILOAD_0;
            Some((kind_of(ILOAD + form / 4)?, usize::from(form % 4), rest))
        }
        WIDE => {
            let [op, high, low, rest @ ..] = rest else {
                return None;
            };
            let local = usize::from(u16::from_be_bytes([*high, *low]));
            Some((kind_of(*op)?, local, rest))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const REFERENCE: Field = Field {
        word: 1,
        kind: Kind::Reference,
    };
    const LONG: Field = Field {
        word: 2,
        kind: Kind::Wide,
    };
    const INT: Field = Field {
        word: 3,
        kind: Kind::Narrow,
    };

    fn stores(code: &[u8]) -> Option<Vec<(usize, Field)>> {
        let field = |index| match index {
            1 => Some(REFERENCE),
            2 => Some(LONG),
            3 => Some(INT),
            _ => None,
        };
        stores_of(code, field, |index| index == 9)
    }

    #[test]
    fn should_read_the_stores_of_the_constructor_of_a_lambda() {
        let code = [
            ALOAD_0,
            INVOKESPECIAL,
            0,
            9,
            ALOAD_0,
            ALOAD_1,
            PUTFIELD,
            0,
            1,
            ALOAD_0,
            LLOAD_2,
            PUTFIELD,
            0,
            2,
            ALOAD_0,
            ILOAD,
            4,
            PUTFIELD,
            0,
            3,
            RETURN,
        ];
        assert_eq!(
            stores(&code),
            Some(vec![(0, REFERENCE), (1, LONG), (3, INT)])
        );
        // a local that takes two bytes
        let code = [
            ALOAD_0,
            INVOKESPECIAL,
            0,
            9,
            ALOAD_0,
            WIDE,
            ALOAD,
            1,
            1,
            PUTFIELD,
            0,
            1,
            RETURN,
        ];
        assert_eq!(stores(&code), Some(vec![(256, REFERENCE)]));
        assert_eq!(
            stores(&[ALOAD_0, INVOKESPECIAL, 0, 9, RETURN]),
            Some(vec![])
        );
    }

    #[test]
    fn should_refuse_a_constructor_that_does_something_else() {
        // it calls another constructor
        assert_eq!(stores(&[ALOAD_0, INVOKESPECIAL, 0, 8, RETURN]), None);
        let with = |rest: &[u8]| {
            let mut code = vec![ALOAD_0, INVOKESPECIAL, 0, 9];
            code.extend(rest);
            stores(&code)
        };
        // a field that it does not declare, the object itself as a value, a value of another
        // kind than the field, a constant as a value, no return, and one too early
        assert_eq!(with(&[ALOAD_0, ALOAD_1, PUTFIELD, 0, 4, RETURN]), None);
        assert_eq!(with(&[ALOAD_0, ALOAD_0, PUTFIELD, 0, 1, RETURN]), None);
        assert_eq!(with(&[ALOAD_0, ILOAD_1, PUTFIELD, 0, 1, RETURN]), None);
        assert_eq!(with(&[ALOAD_0, ICONST_1, PUTFIELD, 0, 3, RETURN]), None);
        assert_eq!(with(&[ALOAD_0, ALOAD_1, PUTFIELD, 0, 1]), None);
        assert_eq!(with(&[RETURN, RETURN]), None);
        assert_eq!(stores(&[]), None);
    }
}
