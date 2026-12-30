use num_enum::TryFromPrimitive;

#[allow(non_camel_case_types)]
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, TryFromPrimitive)]
pub enum ReferenceKind {
    REF_getField = 1,
    REF_getStatic = 2,
    REF_putField = 3,
    REF_putStatic = 4,
    REF_invokeVirtual = 5,
    REF_invokeStatic = 6,
    REF_invokeSpecial = 7,
    REF_newInvokeSpecial = 8,
    REF_invokeInterface = 9,
}

const LOOKUP_CLASS_NAME: &str = "java/lang/invoke/MethodHandles$Lookup";

impl ReferenceKind {
    pub fn to_findmethod_signature(
        &self,
    ) -> crate::vm::error::Result<(&'static str, &'static str)> {
        let signature = match &self {
            ReferenceKind::REF_invokeStatic =>
                "findStatic:(Ljava/lang/Class;Ljava/lang/String;Ljava/lang/invoke/MethodType;)Ljava/lang/invoke/MethodHandle;",
            ReferenceKind::REF_invokeInterface | ReferenceKind::REF_invokeVirtual =>
                "findVirtual:(Ljava/lang/Class;Ljava/lang/String;Ljava/lang/invoke/MethodType;)Ljava/lang/invoke/MethodHandle;",
            ReferenceKind::REF_newInvokeSpecial =>
                "findConstructor:(Ljava/lang/Class;Ljava/lang/invoke/MethodType;)Ljava/lang/invoke/MethodHandle;",
            ReferenceKind::REF_getField =>
                "findGetter:(Ljava/lang/Class;Ljava/lang/String;Ljava/lang/Class;)Ljava/lang/invoke/MethodHandle;",
            ReferenceKind::REF_getStatic =>
                "findStaticGetter:(Ljava/lang/Class;Ljava/lang/String;Ljava/lang/Class;)Ljava/lang/invoke/MethodHandle;",
            ReferenceKind::REF_putField =>
                "findSetter:(Ljava/lang/Class;Ljava/lang/String;Ljava/lang/Class;)Ljava/lang/invoke/MethodHandle;",
            ReferenceKind::REF_putStatic =>
                "findStaticSetter:(Ljava/lang/Class;Ljava/lang/String;Ljava/lang/Class;)Ljava/lang/invoke/MethodHandle;",
            // the caller that the method is called for is the last argument
            ReferenceKind::REF_invokeSpecial =>
                "findSpecial:(Ljava/lang/Class;Ljava/lang/String;Ljava/lang/invoke/MethodType;Ljava/lang/Class;)Ljava/lang/invoke/MethodHandle;",
        };

        Ok((LOOKUP_CLASS_NAME, signature))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_have_a_way_to_find_the_handle_of_every_kind() {
        use ReferenceKind::*;
        // the method of `Lookup` that finds a handle of each kind, and how many arguments it
        // takes
        let expected = [
            (REF_getField, "findGetter", 3),
            (REF_getStatic, "findStaticGetter", 3),
            (REF_putField, "findSetter", 3),
            (REF_putStatic, "findStaticSetter", 3),
            (REF_invokeVirtual, "findVirtual", 3),
            (REF_invokeStatic, "findStatic", 3),
            (REF_invokeSpecial, "findSpecial", 4),
            (REF_newInvokeSpecial, "findConstructor", 2),
            (REF_invokeInterface, "findVirtual", 3),
        ];
        for (kind, name, arguments) in expected {
            let (class_name, signature) = kind.to_findmethod_signature().unwrap();
            assert_eq!(class_name, "java/lang/invoke/MethodHandles$Lookup");
            let (found_name, descriptor) = signature.split_once(':').unwrap();
            assert_eq!(found_name, name, "{kind:?}");
            let (taken, returned) = descriptor.split_once(')').unwrap();
            assert_eq!(taken.matches(';').count(), arguments, "{kind:?}");
            assert_eq!(returned, "Ljava/lang/invoke/MethodHandle;", "{kind:?}");
        }
    }

    #[test]
    fn should_tell_a_kind_by_its_number_in_a_class_file() {
        for number in 1..=9u8 {
            assert_eq!(ReferenceKind::try_from(number).unwrap() as u8, number);
        }
        assert!(ReferenceKind::try_from(0u8).is_err());
        assert!(ReferenceKind::try_from(10u8).is_err());
    }
}
