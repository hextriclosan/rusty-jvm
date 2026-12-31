//! What `jclassmodel` does not have in its model of a class: the annotations of the parameters
//! of a method, the components of a record, and the dynamic constants of the constant pool.
//!
//! The JDK parses annotations itself, so the VM gives it the bytes of an attribute
//! `RuntimeVisible…Annotations` (JVMS §4.7.16 to §4.7.20) as they are. They are read here from
//! the class file, by a walk over its constant pool, its fields, its methods and its own
//! attributes that looks at nothing else.

use crate::vm::commons::tables::HashMap;
use crate::vm::error::{Error, Result};

const PARAMETER_ANNOTATIONS: usize = 0;
const RECORD: usize = 1;
const SIGNATURE: usize = 2;
const ANNOTATIONS: usize = 3;
const TYPE_ANNOTATIONS: usize = 4;
const BOOTSTRAP_METHODS: usize = 5;

/// The names of the attributes that are read here, by the constants above.
const NAMES: [&[u8]; 6] = [
    b"RuntimeVisibleParameterAnnotations",
    b"Record",
    b"Signature",
    b"RuntimeVisibleAnnotations",
    b"RuntimeVisibleTypeAnnotations",
    b"BootstrapMethods",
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
    /// The dynamic constants, by their index in the constant pool.
    pub(super) dynamic_constants: HashMap<u16, DynamicConstant>,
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

/// A constant that a bootstrap method computes (JVMS §4.4.10), with the entry of the attribute
/// `BootstrapMethods` that it names. Each number is an index in the constant pool of the class.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct DynamicConstant {
    pub(crate) name_and_type: u16,
    /// The method handle of the bootstrap method.
    pub(crate) bootstrap_method: u16,
    /// The static arguments of the bootstrap method.
    pub(crate) arguments: Vec<u16>,
}

/// What a walk over the constant pool finds.
struct Constants {
    /// The index that each of [`NAMES`] has.
    names: [Option<u16>; NAMES.len()],
    /// For each dynamic constant its index, the number of its entry in `BootstrapMethods`, and
    /// the index of its name and type.
    dynamic: Vec<(u16, u16, u16)>,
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
        let Constants { names, dynamic } = self.constants()?;
        let mut found = RawAttributes::default();
        if names[PARAMETER_ANNOTATIONS].is_none() && names[RECORD].is_none() && dynamic.is_empty()
        {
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
        let of_class = self.attributes(&names)?;
        if let Some(record) = of_class[RECORD] {
            let mut record = ClassFile {
                bytecode: record,
                at: 0,
            };
            let components = (0..record.u2()?).map(|_component| record.component(&names));
            found.record_components = Some(components.collect::<Option<_>>()?);
        }
        if let Some(bootstrap_methods) =
            of_class[BOOTSTRAP_METHODS].filter(|_| !dynamic.is_empty())
        {
            let bootstrap_methods = ClassFile {
                bytecode: bootstrap_methods,
                at: 0,
            }
            .bootstrap_methods()?;
            let constants = dynamic
                .into_iter()
                .filter_map(|(index, number, name_and_type)| {
                    let (bootstrap_method, arguments) =
                        bootstrap_methods.get(usize::from(number))?;
                    let constant = DynamicConstant {
                        name_and_type,
                        bootstrap_method: *bootstrap_method,
                        arguments: arguments.clone(),
                    };
                    Some((index, constant))
                });
            found.dynamic_constants = constants.collect();
        }
        Some(found)
    }

    /// Walks over the constant pool.
    fn constants(&mut self) -> Option<Constants> {
        let count = self.u2()?;
        let mut names = [None; NAMES.len()];
        let mut dynamic = Vec::new();
        let mut index = 1;
        while index < count {
            let tag = self.take(1)?[0];
            match tag {
                1 => {
                    let length = self.u2()?;
                    let text = self.take(usize::from(length))?;
                    if let Some(name) = NAMES.iter().position(|name| *name == text) {
                        names[name] = Some(index);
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
                17 => dynamic.push((index, self.u2()?, self.u2()?)),
                // a number, a member, a name and type, a dynamic call
                _ => {
                    self.take(4)?;
                }
            }
            index += 1;
        }
        Some(Constants { names, dynamic })
    }

    /// Walks over the attribute `BootstrapMethods` (JVMS §4.7.23): the method handle of each
    /// bootstrap method and its static arguments.
    fn bootstrap_methods(&mut self) -> Option<Vec<(u16, Vec<u16>)>> {
        (0..self.u2()?)
            .map(|_method| {
                let handle = self.u2()?;
                let arguments = (0..self.u2()?).map(|_argument| self.u2());
                Some((handle, arguments.collect::<Option<_>>()?))
            })
            .collect()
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
    fn should_give_the_dynamic_constants() {
        let bootstrap_methods = [
            [0, 2].as_slice(),
            &[0, 40, 0, 0],
            &[0, 41, 0, 2, 0, 42, 0, 43],
        ]
        .concat();
        // the constants 4 to 7: two that a bootstrap method computes, a call that is no
        // constant, and one that names an entry that the attribute has not
        let entries = [
            [17, 0, 1, 0, 50],
            [17, 0, 0, 0, 51],
            [18, 0, 0, 0, 52],
            [17, 0, 2, 0, 53],
        ];
        let mut file = class_file(
            &[NAMES[BOOTSTRAP_METHODS]],
            &[],
            &[member(&[])],
            &[(3, &bootstrap_methods)],
        );
        // the constant pool: its size, a long, and the name of the attribute
        let end = 8 + 2 + 9 + 3 + NAMES[BOOTSTRAP_METHODS].len();
        file.splice(end..end, entries.concat());
        file.splice(8..10, [0, 8]);

        let found = raw_attributes(&file).unwrap();

        let constants = [
            (
                4,
                DynamicConstant {
                    name_and_type: 50,
                    bootstrap_method: 41,
                    arguments: vec![42, 43],
                },
            ),
            (
                5,
                DynamicConstant {
                    name_and_type: 51,
                    bootstrap_method: 40,
                    arguments: vec![],
                },
            ),
        ];
        assert_eq!(HashMap::from_iter(constants), found.dynamic_constants);
        assert!(found.parameter_annotations.is_empty());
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
