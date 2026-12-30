//! The attributes of a class file that `jclassmodel` does not have in its model of a class: the
//! annotations of the parameters of a method, and the components of a record.
//!
//! The JDK parses annotations itself, so the VM gives it the bytes of an attribute
//! `RuntimeVisible…Annotations` (JVMS §4.7.16 to §4.7.20) as they are. They are read here from
//! the class file, by a walk over its constant pool, its fields, its methods and its own
//! attributes that looks at nothing else.

use crate::vm::error::{Error, Result};

const PARAMETER_ANNOTATIONS: usize = 0;
const RECORD: usize = 1;
const SIGNATURE: usize = 2;
const ANNOTATIONS: usize = 3;
const TYPE_ANNOTATIONS: usize = 4;

/// The names of the attributes that are read here, by the constants above.
const NAMES: [&[u8]; 5] = [
    b"RuntimeVisibleParameterAnnotations",
    b"Record",
    b"Signature",
    b"RuntimeVisibleAnnotations",
    b"RuntimeVisibleTypeAnnotations",
];

/// What the class file has in the attributes that are read here.
#[derive(Debug, Default, PartialEq)]
pub(super) struct RawAttributes {
    /// The annotations of the parameters of each method, in the order of the methods. It is
    /// empty for a class file that does not name the attribute, as most do.
    pub(super) parameter_annotations: Vec<Option<Vec<u8>>>,
    /// The components of a record, in the order of its declaration. `None` for a class without
    /// the attribute `Record`.
    pub(super) record_components: Option<Vec<RecordComponent>>,
}

/// A component of a record (JVMS §4.7.30). A name, a descriptor and a signature are indexes in
/// the constant pool of the class.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct RecordComponent {
    pub(crate) name: u16,
    pub(crate) descriptor: u16,
    pub(crate) signature: Option<u16>,
    pub(crate) annotations: Option<Vec<u8>>,
    pub(crate) type_annotations: Option<Vec<u8>>,
}

pub(super) fn raw_attributes(bytecode: &[u8]) -> Result<RawAttributes> {
    ClassFile { bytecode, at: 0 }
        .raw_attributes()
        .ok_or_else(|| Error::new_execution("the class file ends before its attributes do"))
}

/// A class file, or a part of it, read from its start to its end.
struct ClassFile<'a> {
    bytecode: &'a [u8],
    at: usize,
}

impl<'a> ClassFile<'a> {
    fn raw_attributes(mut self) -> Option<RawAttributes> {
        self.take(8)?; // the magic number and the version
        let names = self.indexes_of_names()?;
        let mut found = RawAttributes::default();
        if names[PARAMETER_ANNOTATIONS].is_none() && names[RECORD].is_none() {
            return Some(found);
        }

        self.take(6)?; // the flags, the class and its superclass
        let interfaces = self.u2()?;
        self.take(2 * usize::from(interfaces))?;
        for _field in 0..self.u2()? {
            self.take(6)?; // the flags, the name and the descriptor
            self.attributes(&names)?;
        }
        for _method in 0..self.u2()? {
            self.take(6)?;
            let [parameter_annotations, ..] = self.attributes(&names)?;
            if names[PARAMETER_ANNOTATIONS].is_some() {
                let bytes = parameter_annotations.map(<[u8]>::to_vec);
                found.parameter_annotations.push(bytes);
            }
        }
        if let Some(record) = self.attributes(&names)?[RECORD] {
            let mut record = ClassFile {
                bytecode: record,
                at: 0,
            };
            let components = (0..record.u2()?).map(|_component| record.component(&names));
            found.record_components = Some(components.collect::<Option<_>>()?);
        }
        Some(found)
    }

    /// Walks over the constant pool. Gives the index that each of [`NAMES`] has in it.
    fn indexes_of_names(&mut self) -> Option<[Option<u16>; NAMES.len()]> {
        let count = self.u2()?;
        let mut indexes = [None; NAMES.len()];
        let mut index = 1;
        while index < count {
            let tag = self.take(1)?[0];
            match tag {
                1 => {
                    let length = self.u2()?;
                    let text = self.take(usize::from(length))?;
                    if let Some(name) = NAMES.iter().position(|name| *name == text) {
                        indexes[name] = Some(index);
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
        Some(indexes)
    }

    /// Walks over a component of a record.
    fn component(&mut self, names: &[Option<u16>; NAMES.len()]) -> Option<RecordComponent> {
        let name = self.u2()?;
        let descriptor = self.u2()?;
        let attributes = self.attributes(names)?;
        let signature = match attributes[SIGNATURE] {
            Some(index) => Some(u16::from_be_bytes(index.try_into().ok()?)),
            None => None,
        };
        Some(RecordComponent {
            name,
            descriptor,
            signature,
            annotations: attributes[ANNOTATIONS].map(<[u8]>::to_vec),
            type_annotations: attributes[TYPE_ANNOTATIONS].map(<[u8]>::to_vec),
        })
    }

    /// Walks over a table of attributes. Gives the bytes of those that have one of `names`.
    fn attributes(
        &mut self,
        names: &[Option<u16>; NAMES.len()],
    ) -> Option<[Option<&'a [u8]>; NAMES.len()]> {
        let mut found = [None; NAMES.len()];
        for _attribute in 0..self.u2()? {
            let attribute_name = Some(self.u2()?);
            let length = u32::from_be_bytes(self.take(4)?.try_into().ok()?);
            let bytes = self.take(usize::try_from(length).ok()?)?;
            if let Some(name) = names.iter().position(|name| *name == attribute_name) {
                found[name] = Some(bytes);
            }
        }
        Some(found)
    }

    fn u2(&mut self) -> Option<u16> {
        Some(u16::from_be_bytes(self.take(2)?.try_into().ok()?))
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

    /// The given attributes, each with the index of its name.
    fn attributes(attributes: &[(u16, &[u8])]) -> Vec<u8> {
        let mut table = (attributes.len() as u16).to_be_bytes().to_vec();
        for (name, bytes) in attributes {
            table.extend(name.to_be_bytes());
            table.extend((bytes.len() as u32).to_be_bytes());
            table.extend(*bytes);
        }
        table
    }

    /// A field or a method with the given attributes.
    fn member(of_member: &[(u16, &[u8])]) -> Vec<u8> {
        [vec![0; 6], attributes(of_member)].concat()
    }

    /// A class file with a long at the indexes 1 and 2 of its constant pool, `names` from 3,
    /// one interface, and the given fields, methods and attributes.
    fn class_file(
        names: &[&[u8]],
        fields: &[Vec<u8>],
        methods: &[Vec<u8>],
        of_class: &[(u16, &[u8])],
    ) -> Vec<u8> {
        let mut file = vec![0; 8];
        file.extend((3 + names.len() as u16).to_be_bytes());
        file.push(5);
        file.extend([0; 8]);
        names.iter().for_each(|name| file.extend(utf8(name)));
        file.extend([0; 6]);
        file.extend([0, 1, 0, 0]);
        for members in [fields, methods] {
            file.extend((members.len() as u16).to_be_bytes());
            members.iter().for_each(|member| file.extend(member));
        }
        file.extend(attributes(of_class));
        file
    }

    #[test]
    fn should_give_the_bytes_of_each_method() {
        let file = class_file(
            &[NAMES[PARAMETER_ANNOTATIONS]],
            &[member(&[(9, &[1, 2, 3])])],
            &[
                member(&[]),
                member(&[(9, &[7; 5]), (3, &[1, 0, 0])]),
                member(&[(3, &[2, 0, 0, 0, 0])]),
            ],
            &[],
        );

        let found = raw_attributes(&file).unwrap();

        assert_eq!(
            vec![None, Some(vec![1, 0, 0]), Some(vec![2, 0, 0, 0, 0])],
            found.parameter_annotations
        );
        assert_eq!(None, found.record_components);
    }

    #[test]
    fn should_give_nothing_for_a_class_file_that_does_not_name_the_attributes() {
        let file = class_file(
            &[NAMES[ANNOTATIONS]],
            &[],
            &[member(&[(3, &[1, 0, 0])])],
            &[(3, &[0, 0])],
        );

        assert_eq!(RawAttributes::default(), raw_attributes(&file).unwrap());
    }

    #[test]
    fn should_give_the_components_of_a_record() {
        let mut record = vec![0, 2];
        record.extend([0, 20, 0, 21]);
        record.extend(attributes(&[]));
        record.extend([0, 22, 0, 23]);
        record.extend(attributes(&[
            (4, &[0, 24]),
            (5, &[1]),
            (6, &[2]),
            (30, &[3]),
        ]));
        let names = [RECORD, SIGNATURE, ANNOTATIONS, TYPE_ANNOTATIONS].map(|name| NAMES[name]);
        // The attribute `Signature` of the class is not one of a component.
        let file = class_file(&names, &[], &[member(&[])], &[(4, &[0, 9]), (3, &record)]);

        let found = raw_attributes(&file).unwrap();

        assert_eq!(
            Some(vec![
                RecordComponent {
                    name: 20,
                    descriptor: 21,
                    ..Default::default()
                },
                RecordComponent {
                    name: 22,
                    descriptor: 23,
                    signature: Some(24),
                    annotations: Some(vec![1]),
                    type_annotations: Some(vec![2]),
                },
            ]),
            found.record_components
        );
        assert!(found.parameter_annotations.is_empty());
    }

    #[test]
    fn should_give_a_record_without_components() {
        let file = class_file(&[NAMES[RECORD]], &[], &[], &[(3, &[0, 0])]);

        let found = raw_attributes(&file).unwrap();

        assert_eq!(Some(Vec::new()), found.record_components);
    }

    #[test]
    fn should_fail_on_a_class_file_that_ends_too_early() {
        let file = class_file(
            &[NAMES[PARAMETER_ANNOTATIONS]],
            &[],
            &[member(&[(3, &[1, 0, 0])])],
            &[],
        );

        assert!(raw_attributes(&file[..file.len() - 4]).is_err());
    }
}
