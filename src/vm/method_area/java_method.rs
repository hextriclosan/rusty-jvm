use crate::vm::error::{Error, Result};
use crate::vm::execution_engine::executor::Executor;
use crate::vm::execution_engine::string_pool_helper::StringPoolHelper;
use crate::vm::heap::heap::HEAP;
use crate::vm::helper::{clazz_ref, receiver_only_chunks, ref_arg_chunks};
use crate::vm::method_area::asking_loader::for_class;
use crate::vm::method_area::loaded_classes::CLASSES;
use crate::vm::method_area::primitives_helper::name_of_type;
use crate::vm::method_area::reference_locals::ReferenceLocals;
use crate::vm::stack::stack_frame::{ExceptionTable, FrameMethod};
use crate::vm::system_native::dispatcher::native_call::NativeCall;
use derive_new::new;
use getset::{CopyGetters, Getters};
use jclassmodel::attributes::LocalVariableInfo;
use jclassmodel::modifiers::MethodModifier;
use jclassmodel::ParameterInfo;
use jdescriptor::MethodDescriptor;
use once_cell::race::OnceBox;
use once_cell::sync::OnceCell;
use std::collections::BTreeMap;
use std::collections::HashSet;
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
    /// The parameters that the class file names, if it was compiled by `javac -parameters`.
    parameters: Vec<ParameterInfo>,
    /// Raw `RuntimeVisibleParameterAnnotations` bytes, for reflection to parse.
    parameter_annotations_raw: Option<Vec<u8>>,
    runtime_visible_annotations: HashSet<String>,
    /// The generic signature of the method, present only when its declaration uses generics.
    signature: Option<String>,
    slot: i32,
    /// Which of this method's argument chunks are references — see [`JavaMethod::arg_ref_chunks`].
    arg_ref_chunks: OnceCell<Vec<bool>>,
    /// Whether this is the constructor of `java.lang.Object`, at whose return an object is
    /// registered for finalization.
    object_constructor: bool,
    /// What the frames of this method have of it, each by a reference to this ([`FrameMethod`]).
    /// Made at the first call.
    frame_method: OnceCell<&'static FrameMethod>,
    /// Whether this is a `@PolymorphicSignature` method: see
    /// [`JavaMethod::is_polymorphic_signature`].
    polymorphic_signature: bool,
    /// What the calls of this method have in common, if it is a native one ([`NativeCall`]).
    /// Made when it is first called, or bound by `RegisterNatives`.
    native_call: OnceBox<NativeCall>,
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
        // asked of every call of a native method, and so looked up here, once
        let polymorphic_signature = runtime_visible_annotations
            .contains("Ljava/lang/invoke/MethodHandle$PolymorphicSignature;");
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
            parameters: Vec::new(),
            parameter_annotations_raw: None,
            runtime_visible_annotations,
            signature,
            slot,
            arg_ref_chunks: OnceCell::new(),
            object_constructor: class_name == "java/lang/Object" && name == "<init>",
            frame_method: OnceCell::new(),
            polymorphic_signature,
            native_call: OnceBox::new(),
        }
    }

    /// The method with what the class file has of its parameters beside the descriptor.
    pub(super) fn with_parameters(
        mut self,
        parameters: Vec<ParameterInfo>,
        parameter_annotations_raw: Option<Vec<u8>>,
    ) -> Self {
        self.parameters = parameters;
        self.parameter_annotations_raw = parameter_annotations_raw;
        self
    }

    /// The parameters that the class file names: none if it was compiled without
    /// `javac -parameters`.
    pub(crate) fn parameters(&self) -> &[ParameterInfo] {
        &self.parameters
    }

    /// For a unit test of the just-in-time compiler: the method with `frame_method` as what
    /// its frames have of it, where the test made that by itself, for a class that no table
    /// of classes has.
    #[cfg(all(test, feature = "jit"))]
    pub(crate) fn with_frame_method(self, frame_method: &'static FrameMethod) -> Self {
        self.frame_method
            .set(frame_method)
            .expect("no frame of the method was made yet");
        self
    }

    /// [`Self::frame_method`] of a method that has code, for a frame that runs it.
    ///
    /// Every call of a method with code asks. What the first call made is at hand, and the
    /// look at it is a part of who asks: as a function that is called, it took a call 19
    /// machine instructions.
    #[cfg_attr(optimized, inline(always))]
    pub(crate) fn frame_method_of_code(&self) -> Result<&'static FrameMethod> {
        match self.frame_method.get() {
            Some(made) if self.code_context.is_some() => Ok(made),
            _ => self.frame_method_of_code_at_first(),
        }
    }

    /// [`Self::frame_method_of_code`] where nothing is at hand yet: at the first call of the
    /// method, and for a method with no code, which fails.
    #[cold]
    #[inline(never)]
    fn frame_method_of_code_at_first(&self) -> Result<&'static FrameMethod> {
        if self.code_context.is_none() {
            return Err(Error::new_execution(&format!(
                "Code context is missing for {}.{}",
                self.class_name, self.name_signature
            )));
        }
        Ok(self.frame_method())
    }

    /// What the frames of this method have of it: of its code, if it has any, and of a native
    /// method otherwise.
    pub(crate) fn frame_method(&self) -> &'static FrameMethod {
        self.frame_method.get_or_init(|| {
            let name = Arc::clone(&self.name_signature);
            let class_name = Arc::clone(&self.class_name);
            let Some(context) = &self.code_context else {
                return FrameMethod::native(name, class_name).kept();
            };
            // which of the locals hold a reference at each of the instructions, for the frames
            // to list their roots by: not to be told if there is no telling what a call sets
            // the locals to
            let reference_locals = self.arg_ref_chunks().ok().map(ReferenceLocals::new);
            // the fields the instructions of the class were found to mean, and the methods they
            // were found to call: none if the class is not to be had by its name
            let refs = CLASSES.get(&self.class_name).ok().map(|class| class.refs());
            let method = FrameMethod::new(
                name,
                class_name,
                context.max_locals() as usize,
                context.max_stack() as usize,
                Arc::clone(context.bytecode()),
                Arc::clone(context.line_numbers()),
                Arc::clone(context.exception_table()),
            )
            .with_reference_locals(reference_locals)
            .with_refs(refs)
            .called_on_an_object(!self.is_static());
            if self.object_constructor {
                method.of_the_object_constructor().kept()
            } else {
                method.kept()
            }
        })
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

    /// A new `Method` or `Constructor` of this method, which nothing else holds, like the one
    /// HotSpot's `Reflection::new_method` makes.
    pub(crate) fn new_reflection_ref(&self) -> Result<i32> {
        self.init_reflection_ref()
    }

    fn init_reflection_ref(&self) -> Result<i32> {
        if self.name == "<init>" {
            for_class(self.class_name(), || self.construct_constructor())
        } else {
            for_class(self.class_name(), || self.construct_method())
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
            .map(|t| clazz_ref(name_of_type(&t)))
            .collect::<Result<Vec<_>>>()?;
        let parameter_type_refs =
            HEAP.create_array_with_values("[Ljava/lang/Class;", &parameter_type_clazz_refs);

        let return_type = self.method_descriptor.return_type().to_string();
        let return_type_ref = clazz_ref(name_of_type(&return_type))?;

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

        let parameter_annotations = self
            .parameter_annotations_raw
            .as_ref()
            .map(|raw| HEAP.create_byte_array(raw))
            .unwrap_or(0);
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
            .map(|t| clazz_ref(name_of_type(&t)))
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

        let parameter_annotations = self
            .parameter_annotations_raw
            .as_ref()
            .map(|raw| HEAP.create_byte_array(raw))
            .unwrap_or(0);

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
    ///
    /// Every call asks, and reads what the first call found as a part of itself.
    #[cfg_attr(optimized, inline(always))]
    pub fn arg_ref_chunks(&self) -> Result<&[bool]> {
        match self.arg_ref_chunks.get() {
            Some(found) => Ok(found),
            None => self.arg_ref_chunks_at_first(),
        }
    }

    /// [`Self::arg_ref_chunks`] at the first call, which finds them.
    #[cold]
    #[inline(never)]
    fn arg_ref_chunks_at_first(&self) -> Result<&[bool]> {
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

    /// Whether the method has no code: a class below the one that declares it gives the code.
    pub fn is_abstract(&self) -> bool {
        MethodModifier::from_bits_truncate(self.access_flags as u16)
            .contains(MethodModifier::Abstract)
    }

    pub fn is_private(&self) -> bool {
        MethodModifier::from_bits_truncate(self.access_flags as u16)
            .contains(MethodModifier::Private)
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
        self.polymorphic_signature
    }

    /// What the calls of this method, a native one, have in common: made the first time it is
    /// asked for.
    pub(crate) fn native_call(&self) -> &NativeCall {
        self.native_call
            .get_or_init(|| Box::new(NativeCall::new(&self.class_name, &self.name_signature)))
    }

    /// [`Self::native_call`], if it was ever asked for.
    pub(crate) fn made_native_call(&self) -> Option<&NativeCall> {
        self.native_call.get()
    }

    /// Whether the method carries the runtime-visible annotation of type `descriptor`
    /// (`Ljdk/internal/reflect/CallerSensitive;`).
    pub fn has_annotation(&self, descriptor: &str) -> bool {
        self.runtime_visible_annotations.contains(descriptor)
    }
}
