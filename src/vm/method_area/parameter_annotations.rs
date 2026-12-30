//! The annotations of the parameters of a method, as the class file has them.
//!
//! `java.lang.reflect.Executable` parses them itself, so the VM gives it the bytes of the
//! attribute `RuntimeVisibleParameterAnnotations` (JVMS §4.7.18) as they are. `jclassmodel`
//! has no such bytes in its model of a method. They are read here from the class file, by a
//! walk over its constant pool, its fields and its methods that looks at nothing else.

use crate::vm::error::{Error, Result};

const ATTRIBUTE: &[u8] = b"RuntimeVisibleParameterAnnotations";

/// The bytes of the attribute for each method of the class file `bytecode`, in the order of
/// its methods. It is empty for a class file that does not name the attribute, as most do.
pub(super) fn parameter_annotations(bytecode: &[u8]) -> Result<Vec<Option<Vec<u8>>>> {
    ClassFile { bytecode, at: 0 }
        .parameter_annotations()
        .ok_or_else(|| Error::new_execution("the class file ends before its methods do"))
}

/// A class file, read from its start to its end.
struct ClassFile<'a> {
    bytecode: &'a [u8],
    at: usize,
}

impl<'a> ClassFile<'a> {
    fn parameter_annotations(mut self) -> Option<Vec<Option<Vec<u8>>>> {
        self.take(8)?; // the magic number and the version
        let Some(name) = self.index_of_attribute()? else {
            return Some(Vec::new());
        };

        self.take(6)?; // the flags, the class and its superclass
        let interfaces = self.u2()?;
        self.take(2 * interfaces)?;
        for _field in 0..self.u2()? {
            self.member(name)?;
        }
        (0..self.u2()?).map(|_method| self.member(name)).collect()
    }

    /// Walks over the constant pool. Gives the index that the name of the attribute has in it,
    /// or `Some(None)` if the pool does not have the name.
    fn index_of_attribute(&mut self) -> Option<Option<usize>> {
        let count = self.u2()?;
        let mut found = None;
        let mut index = 1;
        while index < count {
            let tag = self.take(1)?[0];
            match tag {
                1 => {
                    let length = self.u2()?;
                    if self.take(length)? == ATTRIBUTE {
                        found = Some(index);
                    }
                }
                // a class, a string, a method type, a module, a package
                7 | 8 | 16 | 19 | 20 => {
                    self.take(2)?;
                }
                15 => {
                    self.take(3)?; // a method handle
                }
                // a long and a double, each of which takes two indexes
                5 | 6 => {
                    self.take(8)?;
                    index += 1;
                }
                // a number, a member, a name and type, a dynamic constant or call
                _ => {
                    self.take(4)?;
                }
            }
            index += 1;
        }
        Some(found)
    }

    /// Walks over a field or a method. Gives the bytes of its attribute with the name at the
    /// index `name`, or `Some(None)` if it has no such attribute.
    fn member(&mut self, name: usize) -> Option<Option<Vec<u8>>> {
        self.take(6)?; // the flags, the name and the descriptor
        let mut found = None;
        for _attribute in 0..self.u2()? {
            let attribute_name = self.u2()?;
            let length = u32::from_be_bytes(self.take(4)?.try_into().ok()?);
            let bytes = self.take(usize::try_from(length).ok()?)?;
            if attribute_name == name {
                found = Some(bytes.to_vec());
            }
        }
        Some(found)
    }

    fn u2(&mut self) -> Option<usize> {
        let bytes = self.take(2)?.try_into().ok()?;
        Some(usize::from(u16::from_be_bytes(bytes)))
    }

    fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        let end = self.at.checked_add(count)?;
        let bytes = self.bytecode.get(self.at..end)?;
        self.at = end;
        Some(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn utf8(text: &[u8]) -> Vec<u8> {
        let mut entry = vec![1];
        entry.extend((text.len() as u16).to_be_bytes());
        entry.extend(text);
        entry
    }

    /// A field or a method with the given attributes, each with the index of its name.
    fn member(attributes: &[(u16, &[u8])]) -> Vec<u8> {
        let mut member = vec![0; 6];
        member.extend((attributes.len() as u16).to_be_bytes());
        for (name, bytes) in attributes {
            member.extend(name.to_be_bytes());
            member.extend((bytes.len() as u32).to_be_bytes());
            member.extend(*bytes);
        }
        member
    }

    /// A class file with a long at the indexes 1 and 2 of its constant pool, `name` at 3, one
    /// interface, the given fields and the given methods.
    fn class_file(name: &[u8], fields: &[Vec<u8>], methods: &[Vec<u8>]) -> Vec<u8> {
        let mut file = vec![0; 8];
        file.extend(4u16.to_be_bytes());
        file.push(5);
        file.extend([0; 8]);
        file.extend(utf8(name));
        file.extend([0; 6]);
        file.extend([0, 1, 0, 0]);
        for members in [fields, methods] {
            file.extend((members.len() as u16).to_be_bytes());
            members.iter().for_each(|member| file.extend(member));
        }
        file.extend([0, 0]);
        file
    }

    #[test]
    fn should_give_the_bytes_of_each_method() {
        let file = class_file(
            ATTRIBUTE,
            &[member(&[(9, &[1, 2, 3])])],
            &[
                member(&[]),
                member(&[(9, &[7; 5]), (3, &[1, 0, 0])]),
                member(&[(3, &[2, 0, 0, 0, 0])]),
            ],
        );

        assert_eq!(
            vec![None, Some(vec![1, 0, 0]), Some(vec![2, 0, 0, 0, 0])],
            parameter_annotations(&file).unwrap()
        );
    }

    #[test]
    fn should_give_nothing_for_a_class_file_that_does_not_name_the_attribute() {
        let file = class_file(
            b"RuntimeVisibleAnnotations",
            &[],
            &[member(&[(3, &[1, 0, 0])])],
        );

        assert!(parameter_annotations(&file).unwrap().is_empty());
    }

    #[test]
    fn should_fail_on_a_class_file_that_ends_too_early() {
        let file = class_file(ATTRIBUTE, &[], &[member(&[(3, &[1, 0, 0])])]);

        assert!(parameter_annotations(&file[..file.len() - 4]).is_err());
    }
}
