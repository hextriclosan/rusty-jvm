use crate::vm::commons::tables::HashMap;
use crate::vm::helper::undecorate;
use once_cell::sync::Lazy;

pub(crate) static PRIMITIVE_TYPE_BY_CODE: Lazy<HashMap<&'static str, &'static str>> =
    Lazy::new(|| {
        let mut map = HashMap::default();
        map.insert("B", "byte");
        map.insert("C", "char");
        map.insert("D", "double");
        map.insert("F", "float");
        map.insert("I", "int");
        map.insert("J", "long");
        map.insert("S", "short");
        map.insert("Z", "boolean");
        map.insert("V", "void");
        map
    });

pub(crate) static PRIMITIVE_CODE_BY_TYPE: Lazy<HashMap<&'static str, &'static str>> =
    Lazy::new(|| {
        PRIMITIVE_TYPE_BY_CODE
            .iter()
            .map(|(k, v)| (*v, *k))
            .collect()
    });

/// Whether `class_name` is the name that the VM has for a primitive type, or for `void`: what
/// Java calls it, `int`. No class has such a name, where one can be called `I`.
pub(crate) fn is_primitive_type(class_name: &str) -> bool {
    PRIMITIVE_CODE_BY_TYPE.contains_key(class_name)
}

/// The name that the VM has for the type of `descriptor`: `int` for `I`, `java/lang/String` for
/// `Ljava/lang/String;`, and an array has its descriptor for a name.
pub(crate) fn name_of_type(descriptor: &str) -> &str {
    match PRIMITIVE_TYPE_BY_CODE.get(descriptor) {
        Some(primitive) => primitive,
        None => undecorate(descriptor),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_name_the_type_of_a_descriptor() {
        assert_eq!(name_of_type("I"), "int");
        assert_eq!(name_of_type("V"), "void");
        assert_eq!(name_of_type("LI;"), "I");
        assert_eq!(name_of_type("Ljava/lang/String;"), "java/lang/String");
        assert_eq!(name_of_type("[[I"), "[[I");
    }

    #[test]
    fn should_tell_a_primitive_type_from_a_class_named_by_its_letter() {
        assert!(is_primitive_type("int"));
        assert!(is_primitive_type("void"));
        assert!(!is_primitive_type("I"));
        assert!(!is_primitive_type("[I"));
    }
}
