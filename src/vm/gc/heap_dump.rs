//! The dump of the heap to a file, and the count of its objects by class.
//!
//! The file is of the format HPROF, version 1.0.2, which the tools for the heap of HotSpot read:
//! Eclipse MAT, VisualVM and others. It is a header, and then records that each start with a tag,
//! a time and their length:
//!
//! ```text
//! names ── loaded classes ── stacks of the threads ── segments of the heap ── end
//!                                                     │
//!                                                     └─ classes with their static fields and the
//!                                                        types of the others, roots, instances, arrays
//! ```
//!
//! An object goes by its reference, and a class by that of its `java.lang.Class`, which is in the
//! file as the class and not as an instance. Numbers have their highest byte first on every machine.

use super::roots;
use crate::vm::error::Result;
use crate::vm::heap::heap::HEAP;
use crate::vm::heap::java_instance::{Array, ArrayType, HeapValue, JavaInstance};
use crate::vm::method_area::java_class::JavaClass;
use crate::vm::method_area::loaded_classes::CLASSES;
use crate::vm::method_area::primitives_helper::is_primitive_type;
use crate::vm::safepoint::{self, StoppedWorld};
use crate::vm::stack::stack_frames_util::{FramePlace, StackElement};
use jdescriptor::TypeDescriptor;
use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufWriter, Write};
use std::path::Path;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

const HEADER: &[u8] = b"JAVA PROFILE 1.0.2\0";

/// How many bytes a reference and the number of a name take.
const ID_BYTES: u32 = 4;

/// The tags of the records.
mod tag {
    pub(super) const NAME: u8 = 0x01;
    pub(super) const LOADED_CLASS: u8 = 0x02;
    pub(super) const FRAME: u8 = 0x04;
    pub(super) const TRACE: u8 = 0x05;
    pub(super) const SEGMENT: u8 = 0x1c;
    pub(super) const END: u8 = 0x2c;
}

/// The tags of what is in a segment.
mod part {
    pub(super) const ROOT: u8 = 0xff;
    pub(super) const ROOT_OF_A_FRAME: u8 = 0x03;
    pub(super) const ROOT_CLASS: u8 = 0x05;
    pub(super) const ROOT_THREAD: u8 = 0x08;
    pub(super) const CLASS: u8 = 0x20;
    pub(super) const INSTANCE: u8 = 0x21;
    pub(super) const ARRAY_OF_OBJECTS: u8 = 0x22;
    pub(super) const ARRAY_OF_PRIMITIVES: u8 = 0x23;
}

/// The number of the trace that has no frames: of every object, as nobody noted where it was made.
const NO_TRACE: u32 = 1;

/// A segment is written when it has this many bytes. It ends with a whole object.
const SEGMENT_BYTES: usize = 1 << 20;

/// The most bytes of the elements of an array: the length of a segment is a number of 32 bits.
const MOST_OF_AN_ARRAY: usize = u32::MAX as usize - 1024;

/// Writes the heap to the new file `path`, and returns how many bytes it has. If `live` is set, the
/// garbage is collected first. A file that is there is an error, unless `overwrite` is set.
///
/// The world is stopped while the file is written.
pub(crate) fn dump(path: &Path, live: bool, overwrite: bool) -> Result<u64> {
    let mut options = OpenOptions::new();
    options.write(true);
    match overwrite {
        true => options.create(true).truncate(true),
        false => options.create_new(true),
    };
    let file = safepoint::blocking(|| options.open(path))?;
    if live {
        super::collect(super::Cause::HeapDump)?;
    }
    let written = {
        let world = safepoint::stop_the_world();
        write(&file, &world)
    };
    if written.is_err() {
        // half a dump is of no use, and a tool takes it for a whole one
        let _ = fs::remove_file(path);
    }
    written?;
    Ok(file.metadata()?.len())
}

fn write(file: &File, world: &StoppedWorld) -> Result<()> {
    let classes = CLASSES.all();
    let mut dump = Dump::new(BufWriter::new(file), &classes)?;
    for class in &classes {
        dump.loaded_class(class)?;
    }
    for reference in 1..HEAP.next_reference() {
        HEAP.inspect(reference, |object| match object {
            HeapValue::Arr(array) => dump.make_sure_of(array.array_type()),
            HeapValue::Object(_) => Ok(()),
        })
        .transpose()?;
    }
    let threads = world.threads();
    for (number, thread) in threads.iter().enumerate() {
        dump.trace(number as u32, &thread.frames)?;
    }

    for class in &classes {
        dump.class(class)?;
    }
    for (number, thread) in threads.iter().enumerate() {
        dump.roots_of_a_thread(number as u32, thread.thread_ref, &thread.roots)?;
    }
    for (_, references) in roots::all(world, 1)? {
        for reference in references {
            dump.root(reference)?;
        }
    }
    for reference in 1..HEAP.next_reference() {
        HEAP.inspect(reference, |object| match object {
            HeapValue::Object(instance) => dump.instance(reference, instance),
            HeapValue::Arr(array) => dump.array(reference, array),
        })
        .transpose()?;
    }
    dump.end()?;
    Ok(())
}

/// The number that the format has for the type of a field or of an element, and how many bytes a
/// value of it takes.
fn type_of(descriptor: &TypeDescriptor) -> (u8, usize) {
    match descriptor {
        TypeDescriptor::Boolean => (4, 1),
        TypeDescriptor::Char => (5, 2),
        TypeDescriptor::Float => (6, 4),
        TypeDescriptor::Double => (7, 8),
        TypeDescriptor::Byte => (8, 1),
        TypeDescriptor::Short => (9, 2),
        TypeDescriptor::Integer => (10, 4),
        TypeDescriptor::Long => (11, 8),
        TypeDescriptor::Object(_) | TypeDescriptor::Array(..) | TypeDescriptor::Void => {
            (2, ID_BYTES as usize)
        }
    }
}

/// The same for the elements of the arrays of primitives of the name `name`, as `[I`.
fn type_of_elements(name: &str) -> (u8, usize) {
    match name {
        "[Z" => (4, 1),
        "[C" => (5, 2),
        "[F" => (6, 4),
        "[D" => (7, 8),
        "[B" => (8, 1),
        "[S" => (9, 2),
        "[I" => (10, 4),
        _ => (11, 8),
    }
}

/// The name of a field or of a method without its type.
fn bare(name: &str) -> &str {
    name.split(':').next().unwrap_or_default()
}

/// The lowest `bytes` bytes of `value`, the highest of them first.
fn put(to: &mut Vec<u8>, value: u64, bytes: usize) {
    to.extend_from_slice(&value.to_be_bytes()[8 - bytes..]);
}

/// A dump that is being written.
struct Dump<'a, W: Write> {
    to: W,
    names: HashMap<String, u32>,
    /// The number of each class by its name: that of its `Class` object, or one that no object has
    /// for a class of arrays that has none yet.
    classes: HashMap<String, Loaded>,
    by_name: HashMap<&'a str, &'a Arc<JavaClass>>,
    /// Where the fields of the instances of a class are: the word and the size of each, in the order
    /// of the format, which has the fields of the class itself before those of the class above it.
    fields: HashMap<usize, Box<[(usize, usize)]>>,
    frames: u32,
    /// What goes in the next segment.
    segment: Vec<u8>,
}

/// What a class is known by in the file.
#[derive(Debug, Clone, Copy)]
struct Loaded {
    id: u32,
    serial: u32,
}

impl<'a, W: Write> Dump<'a, W> {
    fn new(mut to: W, classes: &'a [Arc<JavaClass>]) -> io::Result<Self> {
        let since_1970 = SystemTime::now().duration_since(UNIX_EPOCH);
        to.write_all(HEADER)?;
        to.write_all(&ID_BYTES.to_be_bytes())?;
        let millis = since_1970.unwrap_or_default().as_millis() as u64;
        to.write_all(&millis.to_be_bytes())?;
        let by_name = classes
            .iter()
            .map(|class| (class.this_class_name().as_str(), class));
        let mut dump = Self {
            to,
            names: HashMap::new(),
            classes: HashMap::new(),
            by_name: by_name.collect(),
            fields: HashMap::new(),
            frames: 0,
            segment: Vec::new(),
        };
        // the trace that has no frames, of no thread
        let trace = [NO_TRACE, 0, 0].map(u32::to_be_bytes).concat();
        dump.record(tag::TRACE, &trace)?;
        Ok(dump)
    }

    fn record(&mut self, tag: u8, body: &[u8]) -> io::Result<()> {
        self.to.write_all(&[tag])?;
        // the time since the header, which nobody reads
        self.to.write_all(&0u32.to_be_bytes())?;
        self.to.write_all(&(body.len() as u32).to_be_bytes())?;
        self.to.write_all(body)
    }

    /// The number of `name`, which is in the file from here on.
    fn name(&mut self, name: &str) -> io::Result<u32> {
        if let Some(id) = self.names.get(name) {
            return Ok(*id);
        }
        let id = self.names.len() as u32 + 1;
        self.names.insert(name.to_string(), id);
        self.record(tag::NAME, &[&id.to_be_bytes(), name.as_bytes()].concat())?;
        Ok(id)
    }

    /// Notes that `class` is loaded. A primitive type is none: its `Class` is an instance.
    fn loaded_class(&mut self, class: &JavaClass) -> io::Result<()> {
        match class.mirror_clazz_ref() {
            Ok(id) if !is_primitive_type(class.this_class_name()) => {
                self.loaded(class.this_class_name(), id as u32)
            }
            _ => Ok(()),
        }
    }

    fn loaded(&mut self, name: &str, id: u32) -> io::Result<()> {
        let serial = self.classes.len() as u32 + 1;
        self.classes.insert(name.to_string(), Loaded { id, serial });
        let name = self.name(name)?;
        let body = [serial, id, NO_TRACE, name].map(u32::to_be_bytes).concat();
        self.record(tag::LOADED_CLASS, &body)
    }

    /// Makes sure that the class of the arrays `of` is in the file: the program can have such arrays
    /// before it has the class.
    fn make_sure_of(&mut self, of: &ArrayType) -> io::Result<()> {
        if self.classes.contains_key(of.name()) {
            return Ok(());
        }
        // above every reference there can be
        let id = u32::MAX - self.classes.len() as u32;
        self.loaded(of.name(), id)?;
        let object = self.id_of("java/lang/Object");
        self.class_of(id, object, 0, &[], &[])
    }

    fn id_of(&self, class_name: &str) -> u32 {
        self.classes.get(class_name).map_or(0, |class| class.id)
    }

    /// Writes the frames of the thread `thread`, the newest first as the format has them.
    fn trace(&mut self, thread: u32, frames: &[FramePlace]) -> io::Result<()> {
        let first = self.frames + 1;
        for place in frames.iter().rev() {
            let frame = StackElement::at(*place);
            let (class_name, method) = (frame.method().class_name(), frame.method().method_name());
            let source = self.by_name.get(class_name);
            let source = source.and_then(|class| class.source_file().clone());
            let source = match source {
                Some(source) => self.name(&source)?,
                None => 0,
            };
            let (name, descriptor) = method.split_once(':').unwrap_or((method, ""));
            let (name, descriptor) = (self.name(name)?, self.name(descriptor)?);
            let line = match (frame.is_native(), frame.line_number()) {
                (true, _) => -3,
                (false, 0) => -1,
                (false, line) => i32::from(line),
            };
            self.frames += 1;
            let serial = self.classes.get(class_name).map_or(0, |class| class.serial);
            let body = [self.frames, name, descriptor, source, serial, line as u32];
            self.record(tag::FRAME, &body.map(u32::to_be_bytes).concat())?;
        }
        let count = self.frames + 1 - first;
        let mut body = vec![trace_of(thread), thread + 1, count];
        body.extend(first..=self.frames);
        let body: Vec<u8> = body.into_iter().flat_map(u32::to_be_bytes).collect();
        self.record(tag::TRACE, &body)
    }

    /// Writes the class with its static fields and what its instances have.
    fn class(&mut self, class: &JavaClass) -> io::Result<()> {
        let name = class.this_class_name();
        let Some(&Loaded { id, .. }) = self.classes.get(name) else {
            return Ok(());
        };
        let above = class.parent().as_ref().map_or(0, |above| self.id_of(above));
        let mut static_fields = Vec::new();
        for (name, descriptor, value) in class.declared_static_fields() {
            let (code, bytes) = type_of(descriptor);
            static_fields.push((self.name(bare(name))?, code, value.word(), bytes));
        }
        let mut fields = Vec::new();
        for (name, descriptor) in class.declared_instance_fields() {
            fields.push((self.name(bare(&name))?, type_of(descriptor).0));
        }
        let size = match class.instance_size() {
            Ok(size) if !name.starts_with('[') && !class.is_interface() => size as u32,
            _ => 0,
        };
        self.class_of(id, above, size, &static_fields, &fields)
    }

    fn class_of(
        &mut self,
        id: u32,
        above: u32,
        size: u32,
        static_fields: &[(u32, u8, u64, usize)],
        fields: &[(u32, u8)],
    ) -> io::Result<()> {
        let to = &mut self.segment;
        to.push(part::ROOT_CLASS);
        put(to, id.into(), 4);

        to.push(part::CLASS);
        // the class above, and its loader, signers, domain and two that are reserved
        for number in [id, NO_TRACE, above, 0, 0, 0, 0, 0, size] {
            put(to, number.into(), 4);
        }
        // no constants
        put(to, 0, 2);
        put(to, static_fields.len() as u64, 2);
        for &(name, code, value, bytes) in static_fields {
            put(to, name.into(), 4);
            to.push(code);
            put(to, value, bytes);
        }
        put(to, fields.len() as u64, 2);
        for &(name, code) in fields {
            put(to, name.into(), 4);
            to.push(code);
        }
        self.end_a_full_segment()
    }

    fn root(&mut self, reference: i32) -> io::Result<()> {
        if reference != 0 {
            self.segment.push(part::ROOT);
            put(&mut self.segment, reference as u64, 4);
        }
        self.end_a_full_segment()
    }

    fn roots_of_a_thread(
        &mut self,
        thread: u32,
        thread_ref: i32,
        references: &[i32],
    ) -> io::Result<()> {
        let to = &mut self.segment;
        if thread_ref != 0 {
            to.push(part::ROOT_THREAD);
            for number in [thread_ref as u32, thread + 1, trace_of(thread)] {
                put(to, number.into(), 4);
            }
        }
        for reference in references.iter().filter(|reference| **reference != 0) {
            to.push(part::ROOT_OF_A_FRAME);
            // of no frame that is known
            for number in [*reference as u32, thread + 1, u32::MAX] {
                put(to, number.into(), 4);
            }
        }
        self.end_a_full_segment()
    }

    fn instance(&mut self, reference: i32, instance: &JavaInstance) -> io::Result<()> {
        let class_id = instance.klass_id();
        let Ok(class) = CLASSES.by_id(class_id) else {
            return Ok(());
        };
        let mirrored = instance.mirrored_klass_id();
        let mirrored = mirrored.and_then(|mirrored| CLASSES.by_id(mirrored).ok());
        if mirrored.is_some_and(|class| self.id_of(class.this_class_name()) == reference as u32) {
            // it is in the file as the class
            return Ok(());
        }
        if !self.fields.contains_key(&class_id) {
            let fields = self.fields_of(class);
            self.fields.insert(class_id, fields);
        }
        let id = self.id_of(class.this_class_name());
        let fields = &self.fields[&class_id];
        let bytes: usize = fields.iter().map(|(_, bytes)| bytes).sum();
        let to = &mut self.segment;
        to.push(part::INSTANCE);
        for number in [reference as u32, NO_TRACE, id, bytes as u32] {
            put(to, number.into(), 4);
        }
        for &(word, bytes) in fields {
            put(to, instance.load(word).unwrap_or(0), bytes);
        }
        self.end_a_full_segment()
    }

    fn fields_of(&self, class: &JavaClass) -> Box<[(usize, usize)]> {
        let mut classes = vec![class];
        while let Some(above) = classes.last().and_then(|class| class.parent().as_deref()) {
            let Some(above) = self.by_name.get(above) else {
                break;
            };
            classes.push(above);
        }
        // a block has the fields of the class at the top first, after its header
        let mut word = 1;
        let mut by_class = Vec::new();
        for class in classes.iter().rev() {
            let fields = class.declared_instance_fields();
            let fields = fields.map(|(_, descriptor)| {
                word += 1;
                (word - 1, type_of(descriptor).1)
            });
            by_class.push(fields.collect::<Vec<_>>());
        }
        by_class.into_iter().rev().flatten().collect()
    }

    fn array(&mut self, reference: i32, array: &Array) -> io::Result<()> {
        let of = array.array_type();
        let id = self.id_of(of.name());
        let to = &mut self.segment;
        let (code, bytes) = match of.holds_references() {
            true => (0, ID_BYTES as usize),
            false => type_of_elements(of.name()),
        };
        let length = (array.get_length() as usize).min(MOST_OF_AN_ARRAY / bytes);
        to.push(match of.holds_references() {
            true => part::ARRAY_OF_OBJECTS,
            false => part::ARRAY_OF_PRIMITIVES,
        });
        for number in [reference as u32, NO_TRACE, length as u32] {
            put(to, number.into(), 4);
        }
        match of.holds_references() {
            true => put(to, id.into(), 4),
            false => to.push(code),
        }
        to.reserve(length * bytes);
        for index in 0..length {
            put(to, array.load_at(index * bytes, bytes).unwrap_or(0), bytes);
        }
        self.end_a_full_segment()
    }

    fn end_a_full_segment(&mut self) -> io::Result<()> {
        match self.segment.len() >= SEGMENT_BYTES {
            true => self.end_the_segment(),
            false => Ok(()),
        }
    }

    fn end_the_segment(&mut self) -> io::Result<()> {
        let mut segment = std::mem::take(&mut self.segment);
        self.record(tag::SEGMENT, &segment)?;
        segment.clear();
        // not the memory that one large array took
        segment.shrink_to(2 * SEGMENT_BYTES);
        self.segment = segment;
        Ok(())
    }

    fn end(&mut self) -> io::Result<()> {
        self.end_the_segment()?;
        self.record(tag::END, &[])?;
        self.to.flush()
    }
}

/// The number of the trace of the thread `thread`.
fn trace_of(thread: u32) -> u32 {
    NO_TRACE + 1 + thread
}

/// How many objects of a class there are, and what they take of the heap.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct OfClass {
    /// The name of the class as the VM has it.
    pub(crate) name: String,
    pub(crate) count: u64,
    pub(crate) bytes: u64,
}

/// The objects of the heap by their class, the class that takes the most first. If `live` is set,
/// the garbage is collected before.
pub(crate) fn histogram(live: bool) -> Result<Vec<OfClass>> {
    if live {
        super::collect(super::Cause::HeapInspection)?;
    }
    let mut instances: HashMap<usize, (u64, u64)> = HashMap::new();
    let mut arrays: HashMap<&'static str, (u64, u64)> = HashMap::new();
    {
        let _world = safepoint::stop_the_world();
        for reference in 1..HEAP.next_reference() {
            HEAP.inspect(reference, |object| {
                let (count, bytes) = match object {
                    HeapValue::Object(instance) => {
                        instances.entry(instance.klass_id()).or_default()
                    }
                    HeapValue::Arr(array) => arrays.entry(array.array_type().name()).or_default(),
                };
                *count += 1;
                *bytes += object.size();
            });
        }
    }
    let of_class = |name: String, (count, bytes)| OfClass { name, count, bytes };
    let mut all = Vec::new();
    for (id, counted) in instances {
        all.push(of_class(
            CLASSES.by_id(id)?.this_class_name().clone(),
            counted,
        ));
    }
    all.extend(
        arrays
            .into_iter()
            .map(|(name, counted)| of_class(name.to_string(), counted)),
    );
    sort(&mut all);
    Ok(all)
}

fn sort(all: &mut [OfClass]) {
    all.sort_by(|one, other| {
        let by_bytes = other.bytes.cmp(&one.bytes);
        by_bytes.then_with(|| one.name.cmp(&other.name))
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_write_the_highest_byte_first() {
        let mut bytes = Vec::new();
        put(&mut bytes, 0x0102_0304_0506_0708, 8);
        put(&mut bytes, 0xffff_0a0b, 2);
        put(&mut bytes, 5, 1);
        assert_eq!(bytes, [1, 2, 3, 4, 5, 6, 7, 8, 0x0a, 0x0b, 5]);
    }

    #[test]
    fn should_start_with_the_header_and_write_a_name_once() {
        let mut file = Vec::new();
        let (first, again, other) = {
            let mut dump = Dump::new(&mut file, &[]).unwrap();
            let first = dump.name("count").unwrap();
            (first, dump.name("count").unwrap(), dump.name("x").unwrap())
        };
        assert_eq!(first, again);
        assert_ne!(first, other);
        assert!(file.starts_with(HEADER));
        // the size of an id and the time, and then the trace with no frames
        let records = &file[HEADER.len() + 12..];
        assert_eq!(records[0], tag::TRACE);
        let names = &records[9 + 12..];
        assert_eq!(names[..9], [tag::NAME, 0, 0, 0, 0, 0, 0, 0, 9]);
        assert_eq!(&names[13..18], b"count");
        assert_eq!(names.len(), 18 + 9 + 4 + 1);
    }

    #[test]
    fn should_have_the_class_that_takes_the_most_first() {
        let of = |name: &str, bytes| OfClass {
            name: name.to_string(),
            count: 1,
            bytes,
        };
        let mut all = [of("b", 8), of("c", 16), of("a", 8)];
        sort(&mut all);
        assert_eq!(all.map(|class| class.name), ["c", "a", "b"]);
    }
}
