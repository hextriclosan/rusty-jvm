use crate::vm::commons::tables::{HashMap, IndexMap, IndexSet};
use crate::vm::error::{Error, Result};
use crate::vm::execution_engine::invoke_dynamic_runner::InvokeDynamicRunner;
use crate::vm::gc::finalization;
use crate::vm::heap::layout::{Kind, Layout, WORD_BYTES};
use crate::vm::heap::object_size;
use crate::vm::method_area::call_site_refs::CallSiteRefs;
use crate::vm::method_area::class_refs::ClassRefs;
use crate::vm::method_area::constant_refs::ConstantRefs;
use crate::vm::method_area::field::{FieldInfo, FieldValue};
use crate::vm::method_area::field_refs::FieldRefs;
use crate::vm::method_area::java_method::{CodeContext, JavaMethod};
use crate::vm::method_area::loaded_classes::CLASSES;
use crate::vm::method_area::lookup;
use crate::vm::method_area::method_refs::MethodRefs;
use crate::vm::method_area::raw_attributes::{DynamicConstant, RawAttributes, RecordComponent};
use crate::vm::stack::stack_frame::ExceptionTable;
use crate::vm::system_native::dispatcher::is_intrinsic;
use getset::{CopyGetters, Getters};
use jclassmodel::attributes::Attributes;
use jclassmodel::constant_pool::ConstantPoolLookup;
use jclassmodel::constant_pool::{ConstantPool, ConstantTag};
use jclassmodel::modifiers::{ClassModifier, NestedClassModifier};
use jclassmodel::{
    ClassFileVersion, ClassModel, ConstantValue, EnclosingMethodInfo, FieldModel, MethodModel,
};
use jdescriptor::TypeDescriptor;
use once_cell::sync::OnceCell;
use parking_lot::ReentrantMutex;
use std::cell::RefCell;
use std::iter::repeat;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};

pub const STATIC_FIELDS_START: i64 = i32::MAX as i64;

/// A class's fields, split the ways [`JavaClass`] stores them: metadata for every field, values
/// for the static ones with the constants some of them start from, and the names of the instance
/// ones.
struct BuiltFields {
    info: IndexMap<String, Arc<FieldInfo>>,
    static_values: IndexMap<String, Arc<FieldValue>>,
    static_constants: Vec<(String, ConstantValue)>,
    instance_fields: IndexSet<String>,
}

#[derive(Debug, Getters, CopyGetters)]
pub(crate) struct JavaClass {
    methods: IndexMap<String, Arc<JavaMethod>>,
    fields_info: IndexMap<String, Arc<FieldInfo>>,
    static_fields: IndexMap<String, Arc<FieldValue>>,
    /// The static fields that carry a `ConstantValue` attribute, in class file order, with the
    /// value each of them is set to when the class is initialized (JVMS §5.5, step 6).
    #[get = "pub"]
    static_constants: Vec<(String, ConstantValue)>,
    /// The names of the instance fields this class declares, in the order of the class file.
    /// Their values are in the instances, a word each ([`JavaClass::layout`]).
    instance_fields: IndexSet<String>,
    #[get = "pub"]
    constant_pool: ConstantPool,
    #[get = "pub"]
    attributes: Attributes,
    #[get = "pub"]
    this_class_name: String,
    #[get = "pub"]
    external_name: String,
    #[get = "pub"]
    parent: Option<String>,
    #[get = "pub"]
    interfaces: IndexSet<String>,
    #[get_copy = "pub"]
    class_modifiers: ClassModifier,
    /// Modifiers from this class's own `InnerClasses` record, present only when it is nested.
    /// The only place `private`, `protected` and `static` are recorded for a nested class; the
    /// `ClassFile`'s own `access_flags` structurally cannot express them.
    #[get_copy = "pub"]
    nested_class_modifiers: Option<NestedClassModifier>,

    #[get = "pub"]
    static_fields_init_state: Arc<ReentrantMutex<InitState>>,

    /// Where the fields of the instances of this class are. See [`JavaClass::layout`].
    layout: OnceCell<&'static Layout>,
    /// What the instructions of this class were found to mean. See [`JavaClass::refs`].
    refs: OnceCell<&'static Refs>,
    instance_size: OnceCell<u64>,
    /// Whether the instances of this class are finalized. See [`JavaClass::has_finalizer`].
    has_finalizer: OnceCell<bool>,
    vtable: OnceCell<IndexMap<String, Arc<JavaMethod>>>,
    #[get = "pub"]
    declaring_class: Option<String>,
    #[get = "pub"]
    annotations_raw: Option<Vec<u8>>,
    #[get = "pub"]
    enclosing_method: Option<EnclosingMethodInfo>,
    #[get = "pub"]
    source_file: Option<String>,
    /// The generic signature of the class, present only when its declaration uses generics.
    #[get = "pub"]
    signature: Option<String>,
    /// The components of a record, `None` for a class that is not one.
    #[get = "pub(crate)"]
    record_components: Option<Vec<RecordComponent>>,
    /// The constants that a bootstrap method computes, by their index in the constant pool.
    dynamic_constants: HashMap<u16, DynamicConstant>,
    /// The version of the class file, `None` for a class that has none: a primitive type or a
    /// class of arrays.
    #[get_copy = "pub(crate)"]
    class_file_version: Option<ClassFileVersion>,
    #[get = "pub"]
    invoke_dynamic_runner: InvokeDynamicRunner,
    mirror_clazz_ref: OnceLock<i32>,
    /// Whether the JDK defined the class as a hidden one. See [`JavaClass::is_hidden`].
    hidden: AtomicBool,
    /// The host of the nest of this class, once it is known. See [`JavaClass::nest_host`].
    nest_host: OnceCell<String>,
    /// Whether the class is initialized, which it then is for good. See
    /// [`JavaClass::is_initialized`].
    initialized: AtomicBool,
}

/// What the instructions of one class were found to mean: the fields they read and write, the
/// methods they call, the classes they make instances of and cast to, the constants they load,
/// and what their call sites give. The frames of the class have it at hand.
#[derive(Debug)]
pub(crate) struct Refs {
    fields: FieldRefs,
    methods: MethodRefs,
    classes: ClassRefs,
    constants: ConstantRefs,
    call_sites: CallSiteRefs,
}

impl Refs {
    /// For a unit test: of a class with `constants` constants, each of which can name a field,
    /// a class or a method. Nothing is found yet.
    #[cfg(test)]
    pub(crate) fn for_a_test(constants: usize) -> &'static Self {
        Box::leak(Box::new(Self {
            fields: FieldRefs::new(constants, constants),
            methods: MethodRefs::new(constants, 0..constants),
            classes: ClassRefs::new(constants, 0..constants),
            constants: ConstantRefs::new(constants, []),
            call_sites: CallSiteRefs::new(0..constants),
        }))
    }

    /// For a unit test of the compiler: [`Self::for_a_test`], of a class whose instructions
    /// load the constants `loads`, each with whether it is a `long` or a `double`.
    #[cfg(all(test, feature = "jit"))]
    pub(crate) fn for_a_test_that_loads(
        constants: usize,
        loads: impl IntoIterator<Item = (usize, bool)>,
    ) -> &'static Self {
        Box::leak(Box::new(Self {
            fields: FieldRefs::new(constants, constants),
            methods: MethodRefs::new(constants, 0..constants),
            classes: ClassRefs::new(constants, 0..constants),
            constants: ConstantRefs::new(constants, loads),
            call_sites: CallSiteRefs::new(0..constants),
        }))
    }

    pub(crate) fn classes(&self) -> &ClassRefs {
        &self.classes
    }

    pub(crate) fn constants(&self) -> &ConstantRefs {
        &self.constants
    }

    pub(crate) fn call_sites(&self) -> &CallSiteRefs {
        &self.call_sites
    }

    pub(crate) fn fields(&self) -> &FieldRefs {
        &self.fields
    }

    pub(crate) fn methods(&self) -> &MethodRefs {
        &self.methods
    }
}

#[derive(Debug, Default)]
pub struct InitState {
    inner_state: RefCell<InnerState>,
    /// For an [`InnerState::Erroneous`] class, the description of what its initialization died
    /// of, as HotSpot words the cause of every later `NoClassDefFoundError`: the exception, and
    /// the thread it was thrown in.
    failure: RefCell<Option<String>>,
}

impl InitState {
    pub fn set_inner_state(&self, new_state: InnerState) {
        *self.inner_state.borrow_mut() = new_state;
    }

    pub fn get_inner_state(&self) -> InnerState {
        *self.inner_state.borrow()
    }

    pub fn set_failure(&self, description: String) {
        *self.failure.borrow_mut() = Some(description);
    }

    pub fn failure(&self) -> Option<String> {
        self.failure.borrow().clone()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum InnerState {
    #[default]
    NotInitialized,
    Initializing,
    Initialized,
    /// Initialization failed, this time or any time before: the class is unusable, and every
    /// attempt to initialize it fails with a `NoClassDefFoundError` (JVMS §5.5).
    Erroneous,
}

impl JavaClass {
    /// Builds a class from its resolved class-file view, adding the runtime state (field values,
    /// initialization state, vtable and offset caches) that the class file itself cannot describe.
    ///
    /// `raw_attributes` are those of the class file that the view does not have.
    pub(super) fn from_model(model: ClassModel, raw_attributes: RawAttributes) -> Result<Self> {
        let ClassModel {
            version,
            nested_class_modifiers,
            name,
            external_name,
            super_class_name,
            interfaces,
            modifiers,
            methods,
            fields,
            declaring_class,
            annotations_raw,
            enclosing_method,
            source_file,
            signature,
            constant_pool,
            attributes,
        } = model;

        let built_fields = Self::build_fields(fields, &name)?;
        let methods = Self::build_methods(methods, raw_attributes.parameter_annotations, &name);
        if methods
            .get(finalization::FINALIZE)
            .is_some_and(|method| finalization::finalizes(method))
        {
            finalization::declared();
        }

        let class = Self::assemble(
            methods,
            built_fields.info,
            built_fields.static_values,
            built_fields.static_constants,
            built_fields.instance_fields,
            constant_pool,
            attributes,
            name,
            external_name,
            super_class_name,
            interfaces.into_iter().collect(),
            modifiers,
            nested_class_modifiers,
            declaring_class,
            annotations_raw,
            enclosing_method,
            source_file,
            signature,
        );
        Ok(Self {
            record_components: raw_attributes.record_components,
            dynamic_constants: raw_attributes.dynamic_constants,
            class_file_version: Some(version),
            ..class
        })
    }

    /// Builds a class the VM invents rather than loads: primitives (`int`, `void`, …) and array
    /// classes. They have no class file, so they carry no methods, fields, constant pool or
    /// attributes.
    pub fn synthetic(
        this_class_name: String,
        external_name: String,
        parent: Option<String>,
        interfaces: IndexSet<String>,
    ) -> Self {
        Self::assemble(
            IndexMap::default(),
            IndexMap::default(),
            IndexMap::default(),
            Vec::new(),
            IndexSet::default(),
            ConstantPool::empty(),
            Attributes::empty(),
            this_class_name,
            external_name,
            parent,
            interfaces,
            ClassModifier::Public | ClassModifier::Final | ClassModifier::Abstract,
            None,
            None,
            None,
            None,
            None,
            None,
        )
    }

    fn build_methods(
        methods: Vec<MethodModel>,
        parameter_annotations: Vec<Option<Vec<u8>>>,
        class_name: &str,
    ) -> IndexMap<String, Arc<JavaMethod>> {
        let mut method_by_signature = IndexMap::default();

        let parameter_annotations = parameter_annotations.into_iter().chain(repeat(None));
        for (method, parameter_annotations) in methods.into_iter().zip(parameter_annotations) {
            // Polymorphic-signature natives have no fixed descriptor, so they are keyed by bare name.
            let key = if method.is_polymorphic_signature() {
                method.name.clone()
            } else {
                method.name_signature.clone()
            };

            // Read before `code` is moved out of `method` below. An intrinsic keeps its code, but
            // calls to it dispatch to its built-in native.
            let is_native = method.is_native() || is_intrinsic(class_name, &method.name_signature);

            let code_context = method.code.map(|code| {
                CodeContext::new(
                    code.max_stack,
                    code.max_locals,
                    Arc::new(code.bytecode),
                    Arc::new(code.line_numbers),
                    Arc::new(ExceptionTable::new(code.exception_table)),
                    Arc::new(code.local_variable_table),
                )
            });

            method_by_signature.insert(
                key,
                Arc::new(
                    JavaMethod::new(
                        method.descriptor,
                        class_name,
                        &method.name_signature,
                        code_context,
                        is_native,
                        method.exceptions,
                        method.modifiers.bits() as i32,
                        &method.name,
                        method.annotation_default_raw,
                        method.annotations_raw,
                        method.runtime_visible_annotations,
                        method.signature,
                        method_by_signature.len() as i32, // God, forgive me, this is a hack to get the method index
                    )
                    .with_parameters(method.parameters, parameter_annotations),
                ),
            );
        }

        method_by_signature
    }

    fn build_fields(fields: Vec<FieldModel>, class_name: &str) -> Result<BuiltFields> {
        let mut info = IndexMap::default();
        let mut instance_fields = IndexSet::default();
        let mut static_values = IndexMap::default();
        let mut static_constants = Vec::new();
        for field in fields {
            let is_static = field.is_static();
            info.insert(
                field.name.clone(),
                Arc::new(FieldInfo::new(
                    field.descriptor.clone(),
                    field.modifiers.bits(),
                    class_name.to_string(),
                    field.name.clone(),
                    field.signature,
                    field.annotations_raw,
                )),
            );
            if let Some(constant_value) = field.constant_value {
                static_constants.push((field.name.clone(), constant_value));
            }
            if is_static {
                let is_volatile = info[&field.name].is_volatile();
                let value = FieldValue::new(field.descriptor)?.of_a_volatile_field(is_volatile);
                static_values.insert(field.name, Arc::new(value));
            } else {
                instance_fields.insert(field.name);
            }
        }

        Ok(BuiltFields {
            info,
            static_values,
            static_constants,
            instance_fields,
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn assemble(
        methods: IndexMap<String, Arc<JavaMethod>>,
        fields_info: IndexMap<String, Arc<FieldInfo>>,
        static_fields: IndexMap<String, Arc<FieldValue>>,
        static_constants: Vec<(String, ConstantValue)>,
        instance_fields: IndexSet<String>,
        constant_pool: ConstantPool,
        attributes: Attributes,
        this_class_name: String,
        external_name: String,
        parent: Option<String>,
        interfaces: IndexSet<String>,
        class_modifiers: ClassModifier,
        nested_class_modifiers: Option<NestedClassModifier>,
        declaring_class: Option<String>,
        annotations_raw: Option<Vec<u8>>,
        enclosing_method: Option<EnclosingMethodInfo>,
        source_file: Option<String>,
        signature: Option<String>,
    ) -> Self {
        Self {
            methods,
            fields_info,
            static_fields,
            static_constants,
            instance_fields,
            constant_pool,
            attributes,
            this_class_name,
            external_name,
            parent,
            interfaces,
            class_modifiers,
            nested_class_modifiers,
            static_fields_init_state: Arc::default(),
            layout: OnceCell::new(),
            refs: OnceCell::new(),
            instance_size: OnceCell::new(),
            has_finalizer: OnceCell::new(),
            vtable: OnceCell::new(),
            declaring_class,
            annotations_raw,
            enclosing_method,
            source_file,
            signature,
            record_components: None,
            dynamic_constants: HashMap::default(),
            class_file_version: None,
            invoke_dynamic_runner: InvokeDynamicRunner::default(),
            mirror_clazz_ref: OnceLock::default(),
            hidden: AtomicBool::new(false),
            nest_host: OnceCell::new(),
            initialized: AtomicBool::new(false),
        }
    }

    /// Notes that the class is initialized: its initializer ran, and threw nothing. It is for
    /// the one that initialized it to say so, with the state of the class in hand.
    pub(crate) fn note_initialized(&self) {
        self.initialized.store(true, Ordering::Release);
    }

    /// Whether the class is initialized, which it then is for good: one load tells, with no
    /// lock taken. Until it is, the state of the class tells more, behind its lock
    /// (`static_fields_init_state`): whether a thread is in its initializer, or it failed.
    #[cfg_attr(optimized, inline(always))]
    pub(crate) fn is_initialized(&self) -> bool {
        self.initialized.load(Ordering::Acquire)
    }

    /// Notes that the class is a hidden one: what defines it does so before it hands the
    /// class out, so no frame of the class is there before.
    pub(crate) fn mark_hidden(&self) {
        self.hidden.store(true, Ordering::Relaxed);
    }

    /// Whether the class is a hidden one (`Lookup.defineHiddenClass`): the class of a lambda,
    /// and the classes that the JDK makes for method handles. No other class names it, and a
    /// stack trace has no frame of it.
    pub(crate) fn is_hidden(&self) -> bool {
        self.hidden.load(Ordering::Relaxed)
    }

    /// Puts the class in the nest that `host` is the host of: a hidden class gets the nest of
    /// the class that defined it, which its class file cannot name. What defines the class does
    /// so before it hands the class out.
    pub(crate) fn join_nest_of(&self, host: String) {
        self.nest_host.get_or_init(|| host);
    }

    /// The name of the class that is the host of the nest of this class (JVMS §5.4.4). It is the
    /// class itself, if its class file names no host, if that host is not there, or if the host
    /// does not name this class as a member.
    pub(crate) fn nest_host(&self) -> Result<&str> {
        if let Some(host) = self.nest_host.get() {
            return Ok(host);
        }
        // before the cell is filled: a class is loaded here
        let host = self
            .attributes
            .get_nest_host(&self.constant_pool)?
            .filter(|host| self.is_member_of(host))
            .unwrap_or_else(|| self.this_class_name.clone());
        Ok(self.nest_host.get_or_init(|| host))
    }

    fn is_member_of(&self, host: &str) -> bool {
        CLASSES
            .get(host)
            .and_then(|host| host.nest_members())
            .is_ok_and(|members| members.contains(&self.this_class_name))
    }

    /// The names of the classes that the class file has as the other members of the nest of
    /// this class. Such a class is a member only if this class is its host too
    /// ([`JavaClass::nest_host`]).
    pub(crate) fn nest_members(&self) -> Result<Vec<String>> {
        let members = self.attributes.get_nest_members(&self.constant_pool)?;
        Ok(members.unwrap_or_default())
    }

    pub fn is_interface(&self) -> bool {
        self.class_modifiers.contains(ClassModifier::Interface)
    }

    /// Modifiers as `Class.getModifiers()` reports them, which are `java.lang.reflect.Modifier`
    /// bits rather than the class file's `access_flags`.
    ///
    /// A nested class records its real `private`, `protected` and `static` only in the
    /// `InnerClasses` entry describing it, so those flags *replace* the class file's own when
    /// present, matching HotSpot's `InstanceKlass::compute_modifier_flags`. ACC_SUPER and
    /// ACC_MODULE are then stripped, since neither is a `Modifier` bit.
    pub fn reflection_modifiers(&self) -> u16 {
        /// `JVM_ACC_WRITTEN_FLAGS`: everything below ACC_MODULE (0x8000).
        const WRITTEN_FLAGS: u16 = 0x7FFF;

        let bits = self
            .nested_class_modifiers
            .map(|modifiers| modifiers.bits())
            .unwrap_or_else(|| self.class_modifiers.bits());

        bits & !ClassModifier::Super.bits() & WRITTEN_FLAGS
    }

    /// Every object this class keeps alive from outside the heap: its mirror, what its static
    /// fields of a reference type refer to, the `Field`, `Method` and `Constructor` objects made
    /// of its members, and the call sites its `invokedynamic` instructions are linked to.
    pub(crate) fn roots(&self) -> Result<Vec<i32>> {
        let mut roots = Vec::new();
        roots.extend(self.mirror_clazz_ref.get().copied());
        for value in self.static_fields.values() {
            if value.kind() == Kind::Reference {
                roots.push(value.reference()?);
            }
        }
        roots.extend(
            self.fields_info
                .values()
                .filter_map(|field| field.made_reflection_ref()),
        );
        roots.extend(
            self.methods
                .values()
                .filter_map(|method| method.made_reflection_ref()),
        );
        roots.extend(self.invoke_dynamic_runner.references());
        Ok(roots)
    }

    pub fn static_field(&self, field_name: &str) -> Option<Arc<FieldValue>> {
        self.static_fields.get(field_name).map(Arc::clone)
    }

    pub fn field_info(&self, field_name: &str) -> Option<&Arc<FieldInfo>> {
        self.fields_info.get(field_name)
    }

    pub fn instance_field_descriptor(
        &self,
        instance_field_name_type: &str,
    ) -> Option<&TypeDescriptor> {
        if !self.instance_fields.contains(instance_field_name_type) {
            return None;
        }
        let field_info = self.fields_info.get(instance_field_name_type)?;

        Some(field_info.type_descriptor())
    }

    pub fn put_instance_field_descriptor(
        &mut self,
        name: String,
        type_descriptor: TypeDescriptor,
        flags: u16,
        class_name: &str,
    ) -> Result<Option<Arc<FieldInfo>>> {
        self.instance_fields.insert(name.clone());

        Ok(self.fields_info.insert(
            name.clone(),
            Arc::new(FieldInfo::new(
                type_descriptor,
                flags,
                class_name.to_string(),
                name,
                None,
                None,
            )),
        ))
    }

    pub fn get_field_offset(&self, fully_qualified_field_name: &str) -> Result<i64> {
        self.find_field_offset(fully_qualified_field_name)?
            .ok_or_else(|| {
                Error::new_execution(&format!(
                    "Failed to get offset by name {fully_qualified_field_name}"
                ))
            })
    }

    /// Like [`Self::get_field_offset`], but yields `None` when there is no such instance field.
    ///
    /// The offset of an instance field is that of its word from the start of the block of an
    /// instance ([`Layout`]): eight for the first field, which comes after the header. Every
    /// field has a word of its own, so the JDK's sub-word Unsafe ops
    /// (`compareAndSetBoolean`/`Byte`/`Short`/`Char`, which word-align the offset via
    /// `offset & ~3` and mask in a byte) operate on the intended field and on no neighbour.
    pub fn find_field_offset(&self, fully_qualified_field_name: &str) -> Result<Option<i64>> {
        let Some((class_name, field_name)) = fully_qualified_field_name.rsplit_once('.') else {
            return Ok(None);
        };
        let field = self.layout()?.declared_field(class_name, field_name);
        Ok(field.map(|field| field.word as i64 * WORD_BYTES))
    }

    pub fn get_static_field_offset(&self, field_name: &str) -> Result<i64> {
        let offset = self.static_fields.get_index_of(field_name).ok_or_else(|| {
            Error::new_execution(&format!(
                "Failed to get static field offset by name {field_name}"
            ))
        })?;
        let real_offset = STATIC_FIELDS_START + offset as i64;
        Ok(real_offset)
    }

    /// The name and value of the static field at `offset`.
    fn static_field_at(&self, offset: i64) -> Result<(&String, &Arc<FieldValue>)> {
        let real_offset = offset - STATIC_FIELDS_START; // adjust offset to match the index in static_fields
        self.static_fields
            .get_index(real_offset as usize)
            .ok_or_else(|| {
                Error::new_execution(&format!("Failed to get static field by offset {offset}"))
            })
    }

    pub fn get_static_field_info_by_offset(&self, offset: i64) -> Result<&Arc<FieldInfo>> {
        let (field_name, _) = self.static_field_at(offset)?;
        self.fields_info.get(field_name).ok_or_else(|| {
            Error::new_execution(&format!(
                "Failed to get field info for static field {}.{field_name}",
                self.this_class_name
            ))
        })
    }

    pub fn get_static_field_by_offset(&self, offset: i64) -> Result<Arc<FieldValue>> {
        let (_field_name, field_value) = self.static_field_at(offset)?;
        Ok(Arc::clone(field_value))
    }

    /// The declared type of the static field at `offset`.
    ///
    /// [`Self::get_static_field_by_offset`] yields only the value, which is raw `i32` chunks with
    /// nothing to say whether they are a reference. Callers that put such a value on an operand
    /// stack need this to tag it.
    pub fn get_static_field_descriptor_by_offset(&self, offset: i64) -> Result<&TypeDescriptor> {
        self.get_static_field_info_by_offset(offset)
            .map(|field_info| field_info.type_descriptor())
    }

    pub fn get_field_name_by_offset(&self, offset: i64) -> Result<(String, String)> {
        // A sub-word Unsafe op may pass an offset into the word of its field, or one it has
        // aligned (`offset & ~3`): either divides back to the word.
        usize::try_from(offset / WORD_BYTES)
            .ok()
            .and_then(|word| self.layout().ok()?.field_at(word))
            .map(|(class_name, field_name)| (class_name.to_string(), field_name.to_string()))
            .ok_or_else(|| {
                Error::new_execution(&format!(
                    "Failed to get field name by offset {offset} in the layout of {}",
                    self.this_class_name
                ))
            })
    }

    pub fn get_method_full(&self, full_signature: &str) -> Option<(usize, Arc<JavaMethod>)> {
        self.methods
            .get_full(full_signature)
            .map(|(index, _key, method)| (index, Arc::clone(method)))
            .or_else(|| {
                // we have not found the method by full signature, let's treat it as polymorphic signature method and try to find it by method name only
                self.methods
                    .get_full(full_signature.split(':').next()?)
                    .map(|(index, _key, method)| (index, Arc::clone(method)))
            })
    }

    pub fn try_get_method(&self, full_signature: &str) -> Option<Arc<JavaMethod>> {
        self.get_method_full(full_signature)
            .map(|(_index, method)| Arc::clone(&method))
    }

    pub fn get_method(&self, full_signature: &str) -> Result<Arc<JavaMethod>> {
        self.get_method_full(full_signature)
            .map(|(_index, method)| Arc::clone(&method))
            .ok_or_else(|| {
                Error::new_execution(&format!(
                    "Method {full_signature} not found in {}",
                    self.this_class_name
                ))
            })
    }

    pub fn get_method_by_index(&self, method_index: i64) -> Result<Arc<JavaMethod>> {
        self.method_by_index(method_index).cloned()
    }

    /// The method at `method_index` among those the class declares, where it is in the class:
    /// for a look at it that keeps nothing of it.
    pub(crate) fn method_by_index(&self, method_index: i64) -> Result<&Arc<JavaMethod>> {
        usize::try_from(method_index)
            .ok()
            .and_then(|index| self.methods.get_index(index))
            .map(|(_key, method)| method)
            .ok_or_else(|| {
                Error::new_execution(&format!("Failed to get method by index {method_index}"))
            })
    }

    pub fn get_fields_info(&self) -> Vec<Arc<FieldInfo>> {
        self.fields_info
            .values()
            .map(Arc::clone)
            .collect::<Vec<_>>()
    }

    pub fn get_methods(&self) -> impl Iterator<Item = (&String, &Arc<JavaMethod>)> {
        self.methods.iter()
    }

    /// Where the fields of the instances of this class are: worked out when it is first asked
    /// for, and kept for as long as the VM runs, as the class is.
    pub(crate) fn layout(&self) -> Result<&'static Layout> {
        self.layout
            .get_or_try_init(|| {
                let (klass_id, _, _) = CLASSES.get_full(&self.this_class_name)?;
                let classes = lookup::lookup_class_with_those_above(&self.this_class_name)?;
                let fields = classes.iter().map(|class| {
                    let declared = class.declared_instance_fields().collect();
                    (class.this_class_name.clone(), declared)
                });
                let layout = Layout::new(klass_id, self.instance_size()?, fields)
                    .with_finalizer(self.has_finalizer()?);
                Ok(&*Box::leak(Box::new(layout)))
            })
            .copied()
    }

    /// The constant at `index` of the constant pool, if a bootstrap method computes it.
    pub(crate) fn dynamic_constant(&self, index: u16) -> Option<&DynamicConstant> {
        self.dynamic_constants.get(&index)
    }

    /// The name and the descriptor of the constant at `index` of the constant pool, if a
    /// bootstrap method computes it.
    pub(crate) fn dynamic_constant_name(&self, index: u16) -> Option<(String, String)> {
        let constant = self.dynamic_constant(index)?;
        self.constant_pool.get_name_and_type(constant.name_and_type)
    }

    /// What the instructions of this class were found to mean, by the index of the constant
    /// that names each: the fields of `getfield`, `putfield`, `getstatic` and `putstatic`, the
    /// methods of the `invoke` instructions, the classes of `new`, `checkcast` and
    /// `instanceof`, and what `ldc` loads. Kept for as long as the VM runs, as the class is.
    pub(crate) fn refs(&self) -> &'static Refs {
        self.refs.get_or_init(|| {
            let constants = self.constant_pool.len();
            let of_methods = (0..constants).filter(|index| {
                let tag = self.constant_pool.tag_at(*index);
                matches!(
                    tag,
                    Some(ConstantTag::Methodref | ConstantTag::InterfaceMethodref)
                )
            });
            let of_fields = (0..constants)
                .filter(|index| self.constant_pool.tag_at(*index) == Some(ConstantTag::Fieldref))
                .count();
            let of_classes = (0..constants)
                .filter(|index| self.constant_pool.tag_at(*index) == Some(ConstantTag::Class));
            // what `ldc` can load, each with whether it is of two chunks, which `ldc2_w` loads
            let of_loads = (0..constants).filter_map(|index| {
                use ConstantTag::*;
                match self.constant_pool.tag_at(index)? {
                    Integer | Float | String | Class | MethodHandle | MethodType => {
                        Some((index, false))
                    }
                    Long | Double => Some((index, true)),
                    Dynamic => {
                        let (_, descriptor) = self.dynamic_constant_name(index as u16)?;
                        Some((index, matches!(descriptor.as_str(), "J" | "D")))
                    }
                    _ => None,
                }
            });
            let of_call_sites = (0..constants).filter(|index| {
                self.constant_pool.tag_at(*index) == Some(ConstantTag::InvokeDynamic)
            });
            Box::leak(Box::new(Refs {
                fields: FieldRefs::new(constants, of_fields),
                methods: MethodRefs::new(constants, of_methods),
                classes: ClassRefs::new(constants, of_classes),
                constants: ConstantRefs::new(constants, of_loads),
                call_sites: CallSiteRefs::new(of_call_sites),
            }))
        })
    }

    /// The instance fields this class declares, each with its type, in the order of the class
    /// file.
    pub(crate) fn declared_instance_fields(
        &self,
    ) -> impl Iterator<Item = (String, &TypeDescriptor)> {
        self.instance_fields.iter().filter_map(|name| {
            let descriptor = self.instance_field_descriptor(name)?;
            Some((name.clone(), descriptor))
        })
    }

    /// The static fields this class declares, each with its type and its value, in the order of the
    /// class file.
    pub(crate) fn declared_static_fields(
        &self,
    ) -> impl Iterator<Item = (&str, &TypeDescriptor, &FieldValue)> {
        self.static_fields.iter().filter_map(|(name, value)| {
            let info = self.fields_info.get(name)?;
            Some((name.as_str(), info.type_descriptor(), &**value))
        })
    }

    /// What an instance of this class takes of the heap, in bytes: its header and its fields,
    /// those the classes above this one declare included ([`object_size`]).
    pub(crate) fn instance_size(&self) -> Result<u64> {
        self.instance_size
            .get_or_try_init(|| {
                lookup::lookup_instance_fields_size(&self.this_class_name)
                    .map(object_size::of_instance)
            })
            .copied()
    }

    /// Whether the instances of this class are finalized: it declares a `finalize()` with
    /// anything in it, or inherits one. A `finalize()` that does nothing, as the one of `Object`,
    /// is none, and a class that overrides an inherited one with it has none either.
    pub(crate) fn has_finalizer(&self) -> Result<bool> {
        self.has_finalizer
            .get_or_try_init(|| match self.methods.get(finalization::FINALIZE) {
                Some(method) => Ok(finalization::finalizes(method)),
                None => match &self.parent {
                    Some(parent) => CLASSES.get(parent)?.has_finalizer(),
                    None => Ok(false),
                },
            })
            .copied()
    }

    /// What the instance fields this class declares take of an instance of it, in bytes.
    pub(crate) fn declared_instance_fields_size(&self) -> u64 {
        self.instance_fields
            .iter()
            .filter_map(|field_name| self.instance_field_descriptor(field_name))
            .map(object_size::of_field)
            .sum()
    }

    pub fn vtable(&self) -> Result<&IndexMap<String, Arc<JavaMethod>>> {
        self.vtable
            .get_or_try_init(|| lookup::build_vtable(self.this_class_name()))
    }

    pub fn inject_mirror_clazz_ref(&self, mirror_class_ref: i32) -> Result<()> {
        self.mirror_clazz_ref.set(mirror_class_ref).map_err(|e| {
            Error::new_execution(&format!(
                "{}: attempt to re-initialize mirror_clazz_ref {} -> {}",
                self.this_class_name, e, mirror_class_ref
            ))
        })
    }

    pub fn mirror_clazz_ref(&self) -> Result<i32> {
        self.mirror_clazz_ref.get().copied().ok_or_else(|| {
            Error::new_execution(&format!(
                "{}: mirror_clazz_ref is not initialized",
                self.this_class_name
            ))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_have_nothing_found_for_a_class_of_a_test_until_it_is_noted() {
        use crate::vm::heap::layout::{Field, Kind};

        let refs = Refs::for_a_test(4);
        assert_eq!(refs.fields().get(3), None);
        let field = Field {
            word: 2,
            kind: Kind::Wide,
        };
        refs.fields().note(3, field, false);
        assert_eq!(refs.fields().get(3), Some(field));
        // and a constant that the class does not have names nothing
        assert_eq!(refs.fields().get(4), None);
    }

    #[test]
    fn should_be_hidden_only_once_it_is_marked() {
        let name = "Shape/0x0000000000000001".to_string();
        let class = JavaClass::synthetic(name.clone(), name, None, IndexSet::default());
        assert!(!class.is_hidden());

        class.mark_hidden();
        assert!(class.is_hidden());
        class.mark_hidden();
        assert!(class.is_hidden());
    }

    #[test]
    fn should_be_the_host_of_its_nest_unless_it_joined_another() {
        let class = |name: &str| {
            JavaClass::synthetic(
                name.to_string(),
                name.to_string(),
                None,
                IndexSet::default(),
            )
        };

        // a name with a dollar makes no nest
        let alone = class("Shape$Side");
        assert_eq!(alone.nest_host().unwrap(), "Shape$Side");
        assert!(alone.nest_members().unwrap().is_empty());

        let mate = class("Side/0x0000000000000001");
        mate.join_nest_of("Shape".to_string());
        assert_eq!(mate.nest_host().unwrap(), "Shape");
    }

    #[test]
    fn should_say_that_it_is_initialized_only_once_it_is_told_so() {
        let name = "Shape".to_string();
        let class = JavaClass::synthetic(name.clone(), name, None, IndexSet::default());
        assert!(!class.is_initialized());

        class.note_initialized();
        assert!(class.is_initialized());
        // for good
        class.note_initialized();
        assert!(class.is_initialized());

        // each class for itself
        let other = "Square".to_string();
        let other = JavaClass::synthetic(other.clone(), other, None, IndexSet::default());
        assert!(!other.is_initialized());
    }

    #[test]
    fn should_have_no_method_at_an_index_it_has_none_at() {
        let name = "Shape".to_string();
        let class = JavaClass::synthetic(name.clone(), name, None, IndexSet::default());
        // a class of no methods has none at any index, and an index is not below zero
        for index in [0, 1, -1, i64::MAX, i64::MIN] {
            assert!(class.method_by_index(index).is_err(), "index {index}");
            assert!(class.get_method_by_index(index).is_err(), "index {index}");
        }
    }
}
