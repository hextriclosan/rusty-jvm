use crate::vm::error::{Error, Result};
use crate::vm::execution_engine::executor::Executor;
use crate::vm::execution_engine::string_pool_helper::StringPoolHelper;
use crate::vm::heap::heap::HEAP;
use crate::vm::helper::{clazz_ref, receiver_only_chunks, ref_arg_chunks, undecorate};
use crate::vm::method_area::field_refs::FieldRefs;
use crate::vm::method_area::loaded_classes::CLASSES;
use crate::vm::method_area::reference_locals::ReferenceLocals;
use crate::vm::stack::slot::Slot;
use crate::vm::stack::stack_frame::{ExceptionTable, StackFrame};
use derive_new::new;
use getset::{CopyGetters, Getters};
use jclassmodel::attributes::LocalVariableInfo;
use jclassmodel::modifiers::MethodModifier;
use jdescriptor::MethodDescriptor;
use once_cell::sync::OnceCell;
use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

#[derive(Debug)]
pub(crate) struct JavaMethod {
    method_descriptor: MethodDescriptor,
    class_name: Arc<String>,
    name_signature: Arc<String>,
    code_context: Option<CodeContext>,
    native: bool,

    reflection_ref: OnceCell<i32>,
    exceptions: Vec<String>,
    access_flags: i32,
    name: String,
    annotation_default_raw: Option<Vec<u8>>,
    annotations_raw: Option<Vec<u8>>,
    runtime_visible_annotations: HashSet<String>,
    /// The generic signature of the method, present only when its declaration uses generics.
    signature: Option<String>,
    slot: i32,
    /// Which of this method's argument chunks are references — see [`JavaMethod::arg_ref_chunks`].
    arg_ref_chunks: OnceCell<Vec<bool>>,
    /// Which of this method's locals hold a reference at each of its instructions, for its
    /// frames to list their roots by. Made at the first call; `None` inside if there is no telling
    /// what a call sets the locals to.
    reference_locals: OnceCell<Option<Arc<ReferenceLocals>>>,
    /// Whether this is the constructor of `java.lang.Object`, at whose return an object is
    /// registered for finalization.
    object_constructor: bool,
    /// The fields the instructions of this method's class were found to mean, for its frames to
    /// look them up in ([`FieldRefs`]). Fetched at the first call; `None` inside if the class is
    /// not to be had by its name.
    field_refs: OnceCell<Option<&'static FieldRefs>>,
}

#[derive(Debug, new, Getters, CopyGetters)]
pub(crate) struct CodeContext {
    #[get_copy = "pub"]
    max_stack: u16,
    #[get_copy = "pub"]
    max_locals: u16,
    #[get = "pub"]
    bytecode: Arc<Vec<u8>>,
    #[get = "pub"]
    line_numbers: Arc<BTreeMap<u16, u16>>,
    #[get = "pub"]
    exception_table: Arc<ExceptionTable>,
    /// `LocalVariableTable` entries (empty unless compiled with `javac -g`), used to render source
    /// variable names in helpful `NullPointerException` messages (JEP 358).
    #[get = "pub"]
    local_variable_table: Arc<Vec<LocalVariableInfo>>,
}

impl JavaMethod {
    pub fn new(
        method_descriptor: MethodDescriptor,
        class_name: &str,
        name_signature: &str,
        code_context: Option<CodeContext>,
        native: bool,
        exceptions: Vec<String>,
        access_flags: i32,
        name: &str,
        annotation_default_raw: Option<Vec<u8>>,
        annotations_raw: Option<Vec<u8>>,
        runtime_visible_annotations: HashSet<String>,
        signature: Option<String>,
        slot: i32,
    ) -> Self {
        Self {
            method_descriptor,
            class_name: Arc::new(class_name.to_string()),
            name_signature: Arc::new(name_signature.to_string()),
            code_context,
            native,
            reflection_ref: OnceCell::new(),
            exceptions,
            access_flags,
            name: name.to_string(),
            annotation_default_raw,
            annotations_raw,
            runtime_visible_annotations,
            signature,
            slot,
            arg_ref_chunks: OnceCell::new(),
            reference_locals: OnceCell::new(),
            object_constructor: class_name == "java/lang/Object" && name == "<init>",
            field_refs: OnceCell::new(),
        }
    }

    pub fn new_stack_frame(&self) -> Result<StackFrame> {
        match &self.code_context {
            Some(context) => {
                let reference_locals = self.reference_locals.get_or_init(|| {
                    let arguments = self.arg_ref_chunks().ok()?;
                    Some(Arc::new(ReferenceLocals::new(arguments)))
                });
                let frame = StackFrame::new(
                    Arc::clone(&self.name_signature),
                    context.max_locals() as usize,
                    context.max_stack() as usize,
                    Arc::clone(context.bytecode()),
                    Arc::clone(&self.class_name),
                    Arc::clone(context.line_numbers()),
                    Arc::clone(context.exception_table()),
                );
                let field_refs = self.field_refs.get_or_init(|| {
                    let class = CLASSES.get(&self.class_name).ok()?;
                    Some(class.field_refs())
                });
                let frame = frame
                    .with_reference_locals(reference_locals.clone())
                    .with_field_refs(*field_refs);
                Ok(if self.object_constructor {
                    frame.of_the_object_constructor()
                } else {
                    frame
                })
            }
            None => Err(Error::new_execution(&format!(
                "Code context is missing for {}.{}",
                self.class_name, self.name_signature
            ))),
        }
    }

    /// Builds a synthetic stack frame for this native method so it appears on the thread's stack
    /// chain while it executes (native methods carry no `code_context`, hence no `new_stack_frame`),
    /// holding `args` so its reference arguments stay visible as roots for the duration.
    pub fn new_native_stack_frame(&self, args: Vec<Slot>) -> StackFrame {
        StackFrame::new_native(
            Arc::clone(&self.name_signature),
            Arc::clone(&self.class_name),
            args,
        )
    }

    pub fn get_method_descriptor(&self) -> &MethodDescriptor {
        &self.method_descriptor
    }

    /// The method's code (bytecode, local-variable table, …), or `None` for native/abstract methods.
    pub fn code_context(&self) -> Option<&CodeContext> {
        self.code_context.as_ref()
    }

    pub fn is_native(&self) -> bool {
        self.native
    }

    pub fn class_name(&self) -> &str {
        &self.class_name
    }

    /// The `Method` or `Constructor` of this method, made on first use.
    ///
    /// It is made before the cell is touched, not inside it: making it runs Java, and a thread
    /// that waited on the cell meanwhile could not be stopped for a garbage collection. If two
    /// threads make one at once, the first to finish wins and the other's is garbage.
    pub fn reflection_ref(&self) -> Result<i32> {
        if let Some(reference) = self.reflection_ref.get() {
            return Ok(*reference);
        }
        let made = self.init_reflection_ref()?;
        Ok(*self.reflection_ref.get_or_init(|| made))
    }

    /// The `Method` or `Constructor` of this method, if it has been made: an object only the VM
    /// holds.
    pub(crate) fn made_reflection_ref(&self) -> Option<i32> {
        self.reflection_ref.get().copied()
    }

    fn init_reflection_ref(&self) -> Result<i32> {
        if self.name == "<init>" {
            self.construct_constructor()
        } else {
            self.construct_method()
        }
    }

    /// Invokes
    /// ```java
    /// Method(Class<?> declaringClass,
    ///     String name,
    ///     Class<?>[] parameterTypes,
    ///     Class<?> returnType,
    ///     Class<?>[] exceptionTypes,
    ///     int modifiers,
    ///     int slot,
    ///     String signature,
    ///     byte[] annotations,
    ///     byte[] parameterAnnotations,
    ///     byte[] annotationDefault);
    /// ```
    fn construct_method(&self) -> Result<i32> {
        let declaring_class_ref = clazz_ref(self.class_name())?;

        let name_ref = StringPoolHelper::get_string(&self.name)?;

        let parameter_type_clazz_refs = self
            .method_descriptor
            .parameter_types()
            .iter()
            .map(|t| t.to_string())
            .map(|t| clazz_ref(undecorate(&t)))
            .collect::<Result<Vec<_>>>()?;
        let parameter_type_refs =
            HEAP.create_array_with_values("[Ljava/lang/Class;", &parameter_type_clazz_refs);

        let return_type = self.method_descriptor.return_type().to_string();
        let return_type_ref = clazz_ref(&return_type)?;

        let exception_type_clazz_refs = self
            .exceptions
            .iter()
            .map(|exception_type| clazz_ref(exception_type))
            .collect::<Result<Vec<_>>>()?;
        let exception_type_refs =
            HEAP.create_array_with_values("[Ljava/lang/Class;", &exception_type_clazz_refs);

        let modifiers = self.access_flags;

        let slot = self.slot;

        let signature_ref = self.generic_signature_ref()?;

        let annotations = self
            .annotations_raw
            .as_ref()
            .map(|annotations_raw| HEAP.create_byte_array(annotations_raw))
            .unwrap_or(0);

        let parameter_annotations = 0; // todo: implement me
        let annotation_default = self
            .annotation_default_raw
            .as_ref()
            .map(|annotation_default_raw| HEAP.create_byte_array(annotation_default_raw))
            .unwrap_or(0);

        let args = &[
            declaring_class_ref.into(),
            name_ref.into(),
            parameter_type_refs.into(),
            return_type_ref.into(),
            exception_type_refs.into(),
            modifiers.into(),
            slot.into(),
            signature_ref.into(),
            annotations.into(),
            parameter_annotations.into(),
            annotation_default.into(),
        ];

        let method_ref = Executor::invoke_args_constructor(
            "java/lang/reflect/Method",
            "<init>:(Ljava/lang/Class;Ljava/lang/String;[Ljava/lang/Class;Ljava/lang/Class;[Ljava/lang/Class;IILjava/lang/String;[B[B[B)V",
            args,
            None
        )?;

        Ok(method_ref)
    }

    /// Invokes
    /// ```java
    /// Constructor(Class<T> declaringClass,
    ///     Class<?>[] parameterTypes,
    ///     Class<?>[] checkedExceptions,
    ///     int modifiers,
    ///     int slot,
    ///     String signature,
    ///     byte[] annotations,
    ///     byte[] parameterAnnotations);
    /// ```
    fn construct_constructor(&self) -> Result<i32> {
        let declaring_class_ref = clazz_ref(self.class_name())?;

        let parameter_type_clazz_refs = self
            .method_descriptor
            .parameter_types()
            .iter()
            .map(|t| t.to_string())
            .map(|t| clazz_ref(undecorate(&t)))
            .collect::<Result<Vec<_>>>()?;
        let parameter_type_refs =
            HEAP.create_array_with_values("[Ljava/lang/Class;", &parameter_type_clazz_refs);

        let exception_type_clazz_refs = self
            .exceptions
            .iter()
            .map(|exception_type| clazz_ref(exception_type))
            .collect::<Result<Vec<_>>>()?;
        let checked_exception_type_refs =
            HEAP.create_array_with_values("[Ljava/lang/Class;", &exception_type_clazz_refs);

        let modifiers = self.access_flags;

        let slot = self.slot;

        let signature_ref = self.generic_signature_ref()?;

        let annotations = self
            .annotations_raw
            .as_ref()
            .map(|annotations_raw| HEAP.create_byte_array(annotations_raw))
            .unwrap_or(0);

        let parameter_annotations = 0; // todo: implement me

        let args = &[
            declaring_class_ref.into(),
            parameter_type_refs.into(),
            checked_exception_type_refs.into(),
            modifiers.into(),
            slot.into(),
            signature_ref.into(),
            annotations.into(),
            parameter_annotations.into(),
        ];

        let method_ref = Executor::invoke_args_constructor(
            "java/lang/reflect/Constructor",
            "<init>:(Ljava/lang/Class;[Ljava/lang/Class;[Ljava/lang/Class;IILjava/lang/String;[B[B)V",
            args,
            None
        )?;

        Ok(method_ref)
    }

    /// The `signature` argument of a reflective `Method` or `Constructor`: the generic signature
    /// of the method, or `null` when its declaration uses no generics. The descriptor must not
    /// stand in for it, or reflection would take every method for a generic one.
    fn generic_signature_ref(&self) -> Result<i32> {
        match &self.signature {
            Some(signature) => StringPoolHelper::get_string(signature),
            None => Ok(0),
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn access_flags(&self) -> i32 {
        self.access_flags
    }

    pub fn name_signature(&self) -> &str {
        &self.name_signature
    }

    /// Which of this method's argument chunks are references, in the order a caller collects them:
    /// receiver first for an instance method, then each parameter, `long` and `double` contributing
    /// two chunks each.
    ///
    /// Cached because it is a fixed property of the descriptor, and every call would otherwise walk
    /// the parameter list again to rediscover it.
    ///
    /// A `@PolymorphicSignature` method reports only its receiver: its declared descriptor is a
    /// placeholder that says nothing about the parameters, so the rest stay untagged unless a caller
    /// has the call site's own descriptor to work from.
    pub fn arg_ref_chunks(&self) -> Result<&[bool]> {
        self.arg_ref_chunks
            .get_or_try_init(|| {
                if self.is_polymorphic_signature() {
                    Ok(receiver_only_chunks(!self.is_static()))
                } else {
                    ref_arg_chunks(&self.method_descriptor, !self.is_static())
                }
            })
            .map(Vec::as_slice)
    }

    pub fn is_static(&self) -> bool {
        MethodModifier::from_bits_truncate(self.access_flags as u16)
            .contains(MethodModifier::Static)
    }

    /// Whether a virtual call of this method can select only the method itself, as nothing can
    /// override it: it is private, final or a constructor.
    pub fn is_never_overridden(&self) -> bool {
        MethodModifier::from_bits_truncate(self.access_flags as u16)
            .intersects(MethodModifier::Private | MethodModifier::Final)
            || self.name == "<init>"
    }

    /// Whether the method is declared `synchronized`, and so holds its receiver's monitor, or its
    /// class's for a static method, for as long as it runs (JVMS §2.11.10).
    pub fn is_synchronized(&self) -> bool {
        MethodModifier::from_bits_truncate(self.access_flags as u16)
            .contains(MethodModifier::Synchronized)
    }

    /// Whether this is a `@PolymorphicSignature` intrinsic (`MethodHandle.invoke*`, `VarHandle`
    /// accessors).
    ///
    /// Such a method's declared descriptor is a placeholder — `(Object[])Object` — rather than the
    /// types at any particular call site, so it must not be used to reason about argument or return
    /// values. Only the resolved `MethodType` knows those.
    pub fn is_polymorphic_signature(&self) -> bool {
        self.has_annotation("Ljava/lang/invoke/MethodHandle$PolymorphicSignature;")
    }

    /// Whether the method carries the runtime-visible annotation of type `descriptor`
    /// (`Ljdk/internal/reflect/CallerSensitive;`).
    pub fn has_annotation(&self, descriptor: &str) -> bool {
        self.runtime_visible_annotations.contains(descriptor)
    }
}
