use crate::vm::error::{Error, Result};
use crate::vm::heap::java_instance::JavaInstance::{Base, Class};
use crate::vm::heap::object_size;
use crate::vm::helper::is_reference;
use crate::vm::method_area::field::FieldValue;
use crate::vm::method_area::java_class::JavaClass;
use crate::vm::method_area::loaded_classes::CLASSES;
use derive_new::new;
use getset::CopyGetters;
use indexmap::IndexMap;
use serde::Serialize;
use std::sync::Arc;

pub type ClassName = String;
pub type FieldNameType = String;

#[derive(Debug, Serialize, Clone, new)]
pub(crate) struct JavaInstanceBase {
    klass_id: usize,
    /// What the instance takes of the heap, the same for every instance of its class
    /// ([`JavaClass::instance_size`]).
    size: u64,
    fields: IndexMap<ClassName, IndexMap<FieldNameType, FieldValue>>,
}

#[derive(Debug, Serialize, Clone, new, CopyGetters)]
pub(crate) struct JavaInstanceClass {
    instance: JavaInstanceBase,
    #[getset(get_copy = "pub")]
    mirror_klass_id: usize,
}

#[derive(Debug, Serialize, Clone)]
pub(crate) enum JavaInstance {
    Base(JavaInstanceBase),
    Class(JavaInstanceClass),
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct Array {
    type_name: String,
    data: Vec<u8>,
}

impl Array {
    pub fn new(type_name: &str, len: i32) -> Self {
        Self {
            type_name: type_name.to_string(),
            data: Self::allocate_data(type_name, len as usize),
        }
    }

    fn allocate_data(type_name: &str, len: usize) -> Vec<u8> {
        vec![0; len * Self::bytes_size(type_name)]
    }

    /// What an array of `length` elements of the type `type_name` takes of the heap
    /// ([`object_size`]).
    pub(crate) fn size_of(type_name: &str, length: usize) -> u64 {
        object_size::of_array(Self::bytes_size(type_name) as u64, length as u64)
    }

    /// What this array takes of the heap.
    pub(crate) fn size(&self) -> u64 {
        object_size::of_array(1, self.data.len() as u64)
    }

    fn bytes_size(type_name: &str) -> usize {
        match type_name {
            "[B" => 1,
            "[C" => 2,
            "[D" => 8,
            "[F" => 4,
            "[I" => 4,
            "[J" => 8,
            "[S" => 2,
            "[Z" => 1,
            _ => 4,
        }
    }

    pub fn new_with_values(type_name: &str, array: &[i32]) -> Self {
        let size = Self::bytes_size(type_name);
        let converted_arr: Vec<u8> = array
            .iter()
            .flat_map(|&value| {
                let bytes = value.to_ne_bytes();
                if cfg!(target_endian = "big") {
                    bytes[4 - size..4].to_vec()
                } else {
                    bytes[0..size].to_vec()
                }
            })
            .collect();

        Self {
            type_name: type_name.to_string(),
            data: converted_arr,
        }
    }

    pub fn get_value(&self, index: i32) -> Result<Vec<i32>> {
        let size = Self::bytes_size(&self.type_name);
        let offset = index as usize * size;

        self.get_value_by_raw_offset(offset, size)
    }

    pub fn get_value_by_raw_offset(&self, offset: usize, size: usize) -> Result<Vec<i32>> {
        let src = self.data.get(offset..offset + size)
            .ok_or_else(|| Error::new_execution(&format!(
                "get_value_by_raw_offset: offset out of bounds: offset={offset}, size={size}, data_len={}",
                self.data.len()
            )))?;

        match size {
            1 => Ok(vec![src[0] as i8 as i32]),
            2 => {
                let bytes: [u8; 2] = src.try_into()?;
                let value = if self.type_name == "[C" {
                    u16::from_ne_bytes(bytes) as i32
                } else {
                    i16::from_ne_bytes(bytes) as i32
                };
                Ok(vec![value])
            }
            4 => {
                let bytes: [u8; 4] = src.try_into()?;
                Ok(vec![i32::from_ne_bytes(bytes)])
            }
            8 => {
                let bytes: [u8; 8] = src.try_into()?;
                let (high, low) = bytes.split_at(4);
                let high = i32::from_ne_bytes(high.try_into()?);
                let low = i32::from_ne_bytes(low.try_into()?);
                if cfg!(target_endian = "big") {
                    Ok(vec![high, low])
                } else {
                    Ok(vec![low, high])
                }
            }
            _ => Err(Error::new_execution(&format!("Invalid size: {size}"))),
        }
    }

    pub fn set_value(&mut self, index: i32, value: Vec<i32>) -> Result<()> {
        let size = Self::bytes_size(&self.type_name);
        let offset = index as usize * size;

        self.set_array_value_by_raw_offset(offset, value, size)
    }

    pub fn set_array_value_by_raw_offset(
        &mut self,
        offset: usize,
        value: Vec<i32>,
        size: usize,
    ) -> Result<()> {
        let data_len = self.data.len();
        match size {
            1..=4 => {
                let bytes = value[0].to_ne_bytes();
                let slice = if cfg!(target_endian = "big") {
                    &bytes[4 - size..]
                } else {
                    &bytes[..size]
                };
                self.data
                    .get_mut(offset..offset + size)
                    .ok_or_else(|| Error::new_execution(&format!(
                        "set_array_value_by_raw_offset: offset out of bounds (offset={offset}, size={size}, data_len={data_len})"
                    )))?
                    .copy_from_slice(slice);
            }
            8 => {
                let mut buf = [0u8; 8];
                if cfg!(target_endian = "big") {
                    buf[..4].copy_from_slice(&value[0].to_ne_bytes());
                    buf[4..].copy_from_slice(&value[1].to_ne_bytes());
                } else {
                    buf[..4].copy_from_slice(&value[1].to_ne_bytes());
                    buf[4..].copy_from_slice(&value[0].to_ne_bytes());
                }

                self.data
                    .get_mut(offset..offset + 8)
                    .ok_or_else(|| Error::new_execution(&format!(
                        "set_array_value_by_raw_offset: offset out of bounds (offset={offset}, size=8, data_len={data_len})"
                    )))?
                    .copy_from_slice(&buf);
            }
            _ => return Err(Error::new_execution(&format!("Invalid size: {size}"))),
        }

        Ok(())
    }

    pub fn set_entire_value(&mut self, value: Array) -> Result<()> {
        self.data = value.data;
        Ok(())
    }

    pub fn get_entire_value(&self) -> Vec<Vec<i32>> {
        let size = Self::bytes_size(&self.type_name);
        let mut result = Vec::new();
        for i in 0..self.data.len() / size {
            let value = self.get_value(i as i32).unwrap();
            result.push(value);
        }
        result
    }

    /// Whether the elements are references: the array is one of objects or of arrays.
    pub(crate) fn holds_references(&self) -> bool {
        matches!(self.type_name.as_bytes().get(1), Some(b'L' | b'['))
    }

    /// The objects the elements refer to, null ones included as zero; nothing for an array of
    /// primitives.
    pub(crate) fn references(&self) -> impl Iterator<Item = i32> + '_ {
        let elements: &[u8] = if self.holds_references() {
            &self.data
        } else {
            &[]
        };
        elements
            .chunks_exact(4)
            .map(|chunk| i32::from_ne_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]))
    }

    pub fn get_length(&self) -> i32 {
        let size = Self::bytes_size(&self.type_name);
        let length = self.data.len() / size;
        length as i32
    }

    pub fn type_name(&self) -> &str {
        &self.type_name
    }

    pub fn raw_data(&self) -> &Vec<u8> {
        &self.data
    }

    pub fn raw_data_mut(&mut self) -> &mut Vec<u8> {
        &mut self.data
    }
}

#[derive(Debug, Serialize, Clone)]
pub(crate) enum HeapValue {
    Object(JavaInstance),
    Arr(Array),
}

impl HeapValue {
    /// What the object takes of the heap, in bytes ([`object_size`]).
    pub(crate) fn size(&self) -> u64 {
        match self {
            HeapValue::Object(instance) => instance.size(),
            HeapValue::Arr(array) => array.size(),
        }
    }
}

impl JavaInstance {
    pub fn set_field_value(
        &mut self,
        class_name: &str,
        field_name_type: &str,
        value: Vec<i32>,
    ) -> Result<()> {
        self.lookup_for_field_mut(class_name, field_name_type)
            .map(|v| v.set_raw_value(value))
            .ok_or_else(|| {
                Error::new_execution(&format!(
                    "error setting value for instance field {class_name}.{field_name_type}"
                ))
            })?
    }

    pub fn get_field_value(&self, class_name: &str, field_name_type: &str) -> Result<Vec<i32>> {
        self.lookup_for_field(class_name, field_name_type)
            .map(|v| v.raw_value())
            .ok_or(Error::new_execution(&format!(
                "error getting instance field value {class_name}.{field_name_type}"
            )))?
    }

    fn lookup_for_field(
        &self,
        starting_from_class_name: &str,
        field_name_type: &str,
    ) -> Option<&FieldValue> {
        let instance = self.get_instance();
        match instance.fields.get_index_of(starting_from_class_name) {
            Some(start_index) => instance
                .fields
                .iter()
                .take(start_index + 1)
                .rev()
                .find_map(|(_, map)| map.get(field_name_type)),
            None => None,
        }
    }

    fn get_instance(&self) -> &JavaInstanceBase {
        match self {
            Base(instance) => instance,
            Class(class_instance) => &class_instance.instance,
        }
    }

    fn get_instance_mut(&mut self) -> &mut JavaInstanceBase {
        match self {
            Base(ref mut instance) => instance,
            Class(ref mut class_instance) => &mut class_instance.instance,
        }
    }

    fn lookup_for_field_mut(
        &mut self,
        starting_from_class_name: &str,
        field_name_type: &str,
    ) -> Option<&mut FieldValue> {
        let instance = self.get_instance_mut();
        match instance.fields.get_index_of(starting_from_class_name) {
            Some(start_index) => instance
                .fields
                .iter_mut()
                .take(start_index + 1)
                .rev()
                .find_map(|(_, map)| map.get_mut(field_name_type)),
            None => None,
        }
    }

    pub fn klass(&self) -> Result<Arc<JavaClass>> {
        let instance = self.get_instance();
        CLASSES.get_by_id(instance.klass_id)
    }

    /// What the instance takes of the heap, in bytes ([`object_size`]).
    pub(crate) fn size(&self) -> u64 {
        self.get_instance().size
    }

    /// The id of the class this is an instance of. A class mirror is an instance of
    /// `java.lang.Class`, whatever class it mirrors.
    pub(crate) fn klass_id(&self) -> usize {
        self.get_instance().klass_id
    }

    /// Where the fields of a reference type are in an instance of this one's class: for each, the
    /// place of its declaring class among the classes the instance has fields of, and its own
    /// place among the fields of that class. The same for every instance of the class.
    pub(crate) fn reference_fields(&self) -> Result<Vec<(usize, usize)>> {
        let mut places = Vec::new();
        for (class_index, (class_name, fields)) in self.get_instance().fields.iter().enumerate() {
            let class = CLASSES.get(class_name)?;
            for (field_index, field_name) in fields.keys().enumerate() {
                let descriptor = class.instance_field_descriptor(field_name).ok_or_else(|| {
                    Error::new_execution(&format!(
                        "instance field {class_name}.{field_name} has no descriptor"
                    ))
                })?;
                if is_reference(descriptor) {
                    places.push((class_index, field_index));
                }
            }
        }
        Ok(places)
    }

    /// Whether the instance is one of the class `class_name`, or of a class below it.
    pub(crate) fn is_instance_of(&self, class_name: &str) -> bool {
        self.get_instance().fields.contains_key(class_name)
    }

    /// Where the field `field_name` that the class `class_name` declares is in the instance, as
    /// [`reference_fields`](Self::reference_fields) tells the place of a field; `None` if the
    /// instance has no such field.
    pub(crate) fn field_place(
        &self,
        class_name: &str,
        field_name: &str,
    ) -> Option<(usize, usize)> {
        let (class_index, _, fields) = self.get_instance().fields.get_full(class_name)?;
        Some((class_index, fields.get_index_of(field_name)?))
    }

    /// What the field of a reference type at `place` refers to, zero for none.
    pub(crate) fn reference_at(&self, place: (usize, usize)) -> Result<i32> {
        let mut found = Vec::with_capacity(1);
        self.references(&[place], &mut found)?;
        Ok(found[0])
    }

    /// Adds to `found` what the fields at `places` refer to, null ones included as zero.
    pub(crate) fn references(
        &self,
        places: &[(usize, usize)],
        found: &mut Vec<i32>,
    ) -> Result<()> {
        let fields = &self.get_instance().fields;
        for &(class_index, field_index) in places {
            let field = fields
                .get_index(class_index)
                .and_then(|(_, fields)| fields.get_index(field_index))
                .map(|(_, field)| field)
                .ok_or_else(|| Error::new_execution("an instance lacks a field of its class"))?;
            found.push(field.reference()?);
        }
        Ok(())
    }

    pub fn instance_name(&self) -> Result<String> {
        self.klass().map(|klass| klass.this_class_name().clone()) // fixme!!! cloning string
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_tell_the_references_of_an_array_of_objects() {
        let array = Array::new_with_values("[Ljava/lang/String;", &[7, 0, 300_000]);
        assert!(array.holds_references());
        assert_eq!(array.references().collect::<Vec<_>>(), vec![7, 0, 300_000]);

        let nested = Array::new_with_values("[[I", &[9]);
        assert!(nested.holds_references());
        assert_eq!(nested.references().collect::<Vec<_>>(), vec![9]);
    }

    #[test]
    fn should_size_an_array_by_its_elements() {
        for (type_name, length, size) in [
            ("[B", 0, 16),
            ("[B", 100, 120),
            ("[C", 3, 24),
            ("[I", 10, 56),
            ("[J", 10, 96),
            ("[Ljava/lang/Object;", 10, 56),
            ("[[D", 1, 24),
        ] {
            assert_eq!(Array::size_of(type_name, length), size, "{type_name}");
            assert_eq!(
                HeapValue::Arr(Array::new(type_name, length as i32)).size(),
                size,
                "{type_name}"
            );
        }
    }

    #[test]
    fn should_take_the_size_of_an_instance_from_its_class() {
        let instance = Base(JavaInstanceBase::new(0, 24, IndexMap::new()));
        assert_eq!(instance.size(), 24);
        assert_eq!(HeapValue::Object(instance).size(), 24);
    }

    #[test]
    fn should_find_a_field_by_the_class_that_declares_it() {
        let field = |descriptor: &str| FieldValue::new(descriptor.parse().unwrap()).unwrap();
        let fields = IndexMap::from([
            ("java/lang/Object".to_string(), IndexMap::new()),
            (
                "Parent".to_string(),
                IndexMap::from([
                    ("count".to_string(), field("I")),
                    ("name".to_string(), field("Ljava/lang/String;")),
                ]),
            ),
            (
                "Child".to_string(),
                IndexMap::from([("name".to_string(), field("Ljava/lang/Object;"))]),
            ),
        ]);
        let mut instance = Base(JavaInstanceBase::new(0, 24, fields));
        instance.set_field_value("Parent", "name", vec![7]).unwrap();
        instance.set_field_value("Child", "name", vec![9]).unwrap();

        assert!(instance.is_instance_of("Parent"));
        assert!(instance.is_instance_of("java/lang/Object"));
        assert!(!instance.is_instance_of("Stranger"));

        assert_eq!(instance.field_place("Parent", "name"), Some((1, 1)));
        assert_eq!(instance.field_place("Child", "name"), Some((2, 0)));
        assert_eq!(instance.field_place("Child", "count"), None);
        assert_eq!(instance.field_place("Stranger", "name"), None);

        assert_eq!(instance.reference_at((1, 1)).unwrap(), 7);
        assert_eq!(instance.reference_at((2, 0)).unwrap(), 9);
        assert!(instance.reference_at((2, 5)).is_err());
    }

    #[test]
    fn should_take_no_element_of_a_primitive_array_for_a_reference() {
        for type_name in ["[I", "[J", "[B", "[C", "[Z", "[S", "[F", "[D"] {
            let array = Array::new(type_name, 2);
            assert!(!array.holds_references(), "{type_name}");
            assert_eq!(array.references().count(), 0, "{type_name}");
        }
    }
}
